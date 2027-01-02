//! Takes secrets out of a text before it leaves the machine. The shapes are those of
//! `recall`'s redactor, which has gitleaks' rules: tokens that give themselves away, and
//! values that a name such as `api_key` stands before. It is a net and no proof.
//!
//! What is here has always been taken out. `more` only adds to it: it cannot take a span
//! back, so a new rule there never shows what an older one hid. Nothing here or there may
//! read the same bytes again for each match, since a line can have 16 MiB.
//!
//! `Secrets` has what one session has named as secret, and takes it out of its other lines
//! too. See section 3 of docs/rfds/RFD0015-recalld.md.

mod known;
mod line;
mod more;

#[cfg(test)]
mod before;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod monotonic;

use known::{Known, is_for_all};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// The version of the rules. Each change of a rule raises it, so that it is known what was
/// redacted by older ones.
pub const RULES: u32 = 6;

/// Letters and digits, and these as well.
struct Token {
    rule: &'static str,
    starts: &'static [&'static str],
    also: &'static str,
    least: usize,
    /// The start is short enough to come up inside a word.
    alone: bool,
    /// Names in code have the same shape. A token also has a digit or a capital.
    mixed: bool,
}

const fn token(
    rule: &'static str,
    starts: &'static [&'static str],
    also: &'static str,
    least: usize,
) -> Token {
    Token {
        rule,
        starts,
        also,
        least,
        alone: false,
        mixed: false,
    }
}
const fn alone(token: Token) -> Token {
    Token {
        alone: true,
        ..token
    }
}

const fn mixed(token: Token) -> Token {
    Token {
        mixed: true,
        ..token
    }
}

const TOKENS: &[Token] = &[
    // Our own, for agents, viewers and hosts.
    mixed(token("ono-token", &["ono_"], "_-", 32)),
    token(
        "github-token",
        &["ghp_", "gho_", "ghs_", "ghu_", "ghr_"],
        "",
        16,
    ),
    token("github-token", &["github_pat_"], "_", 16),
    token(
        "gitlab-token",
        &["glpat-", "gldt-", "glrt-", "glcbt-", "glptt-"],
        "_-",
        16,
    ),
    token("anthropic-key", &["sk-ant-"], "_-", 10),
    token(
        "openai-key",
        &["sk-proj-", "sk-svcacct-", "sk-admin-", "sk-or-v1-"],
        "_-",
        16,
    ),
    alone(token("secret-key", &["sk-"], "", 32)),
    token("linear-token", &["lin_api_", "lin_oauth_"], "", 16),
    token("aws-key-id", &["AKIA", "ASIA", "ABIA", "ACCA"], "", 16),
    token(
        "slack-token",
        &[
            "xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-", "xoxe-", "xoxe.", "xapp-",
        ],
        "-.",
        10,
    ),
    token("slack-webhook", &["hooks.slack.com/services/"], "/", 20),
    alone(token("google-key", &["AIza"], "_-", 30)),
    alone(token("google-token", &["ya29."], "_-", 20)),
    token("npm-token", &["npm_"], "", 30),
    token("pypi-token", &["pypi-AgE"], "_-", 40),
    alone(token("hugging-face-token", &["hf_", "api_org_"], "", 30)),
    token(
        "stripe-key",
        &[
            "sk_live_", "sk_test_", "rk_live_", "rk_test_", "sk_prod_", "whsec_",
        ],
        "+/=",
        10,
    ),
    alone(token("sendgrid-key", &["SG."], "_-.", 40)),
    token(
        "digitalocean-token",
        &["dop_v1_", "doo_v1_", "dor_v1_"],
        "",
        32,
    ),
    token(
        "shopify-token",
        &["shpat_", "shpca_", "shppa_", "shpss_"],
        "",
        32,
    ),
    token("docker-token", &["dckr_pat_", "dckr_oat_"], "_-", 20),
    token("vault-token", &["hvs.", "hvb."], "_-", 20),
    token("tailscale-key", &["tskey-"], "-", 16),
    token("neon-key", &["napi_"], "", 30),
    token("planetscale-token", &["pscale_"], "_-.=", 30),
    token("databricks-token", &["dapi"], "-", 32),
    token("supabase-token", &["sbp_", "sb_secret_"], "_-", 20),
    alone(token("groq-key", &["gsk_"], "", 40)),
    alone(token("replicate-token", &["r8_"], "", 30)),
    token("figma-token", &["figd_"], "_-", 30),
    token("grafana-token", &["glc_", "glsa_"], "_+/=", 30),
    token("1password-token", &["ops_eyJ"], "+/=", 100),
    token("age-key", &["AGE-SECRET-KEY-1"], "", 50),
];

/// A value after one of these is a secret if it looks at all random.
const SURE_NAMES: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "private_key",
    "private-key",
    "privatekey",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "access-key",
    "accesskey",
    "access_token",
    "access-token",
    "accesstoken",
    "auth_token",
    "auth-token",
    "authtoken",
];
/// After these it has to look like nothing else.
const VAGUE_NAMES: &[&str] = &["token", "credential", "creds", "auth", "key", "passphrase"];

#[derive(Debug, Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
    rule: &'static str,
    /// Only its surroundings gave it away, so it has to be looked for elsewhere too.
    named: bool,
}

impl Span {
    fn covers(&self, text: &str) -> bool {
        self.from == 0 && self.to == text.len()
    }
}

/// How many different secrets are also taken out where nothing else marks them: those of a
/// session everywhere in it, and those of a text in that text.
const MOST: usize = 1_000;
/// Nothing shorter has a secret: `://a:b@`.
const SHORTEST: usize = 7;
/// How long they can be together. One of a whole line has room.
const MOST_BYTES: usize = 16 * 1024 * 1024;

/// What one session has named as secret. In memory only, and without `Debug`. All lines
/// have to be gathered before the first is redacted, or what a later one names stays in it.
#[derive(Default)]
pub struct Secrets {
    known: Known,
    credentials: Budget,
    vague: Budget,
    has_more: bool,
}

// A vague field gets the same protection but cannot spend the room
// reserved for passwords, URLs, headers, cookies or random values.
#[derive(Default)]
struct Budget {
    count: usize,
    bytes: usize,
}

impl Secrets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the session has named more than are looked for.
    pub fn has_more(&self) -> bool {
        self.has_more
    }

    /// A line of JSON. Any other is taken for a text.
    /// Returns true only when the set used to redact other lines grew.
    pub fn gather_line(&mut self, line: &str) -> bool {
        let before = self.known.count();
        match line::strings(line) {
            Some(strings) => {
                for string in strings {
                    let text = string.text();
                    self.gather(&text, &string.marked(&text));
                }
            }
            None => return self.gather_text(line),
        }
        self.known.count() != before
    }

    /// The whole of a long result.
    /// Returns true only when the set used to redact other lines grew.
    pub fn gather_text(&mut self, text: &str) -> bool {
        let before = self.known.count();
        self.gather(text, &marked(text));
        self.known.count() != before
    }

    fn gather(&mut self, text: &str, marked: &Marked) {
        // The older rules end some values too early. Of `a1B2c3d4&x=y` nobody can say which
        // end is right, so both are looked for, and they are one secret.
        let named = marked
            .more
            .iter()
            .chain(&marked.old)
            .filter(|span| span.named)
            // A URL username can be a label. Keep main's same-text
            // echoes, but never teach the session just the label's tail.
            .filter(|s| {
                !text[..s.from].ends_with(LABEL) || !is_label(&text[s.from - LABEL.len()..s.to])
            });
        let vague =
            |span: &Span| marked.vague_field && span.from == 0 && span.rule == "named-secret";
        let mut whole = HashMap::new();
        for span in named.clone() {
            let to = whole.entry(span.from).or_insert(span.to);
            *to = span.to.max(*to);
        }
        // A decoded field can also extend a match in more. Give the
        // longest interpretation priority and charge each prefix once.
        for span in named.clone().filter(|s| whole.get(&s.from) == Some(&s.to)) {
            self.add(&text[span.from..span.to], span.rule, false, vague(span));
        }
        for span in named.filter(|s| whole.get(&s.from) != Some(&s.to)) {
            let secret = &text[span.from..span.to];
            match whole.get(&span.from) {
                Some(to) if self.known.has(&text[span.from..*to]) => {
                    self.add(secret, span.rule, true, vague(span));
                }
                _ => self.add(secret, span.rule, false, vague(span)),
            }
        }
    }

    fn add(&mut self, secret: &str, rule: &'static str, prefix: bool, vague: bool) {
        if !is_for_all(secret) || is_assignment_marker(secret) || self.known.has(secret) {
            return;
        }
        // A second possible end needs bytes but not another slot.
        let budget = if vague {
            &mut self.vague
        } else {
            &mut self.credentials
        };
        if budget.bytes + secret.len() > MOST_BYTES || (!prefix && budget.count == MOST) {
            self.has_more = true;
            return;
        }
        budget.count += usize::from(!prefix);
        budget.bytes += secret.len();
        self.known.add(secret, rule, more::has_digit(secret));
    }

    /// Only what has to go is written anew. All other bytes stay, and JSON stays JSON.
    pub fn redact_line<'a>(&self, line: &'a str) -> Cow<'a, str> {
        let Some(strings) = line::strings(line) else {
            return self.redact_text(line);
        };
        let mut out = String::new();
        let mut done = 0;
        // A list of similar objects often repeats both the field name
        // and the value. Only the writer can reuse spans: during gathering
        // the set of known secrets can change at every string.
        let mut recent = [None, None];
        for string in strings {
            let key = string.context();
            let last = &mut recent[usize::from(key.1.is_some())];
            let spans = match last {
                Some((previous, spans)) if *previous == key => spans,
                _ => {
                    let text = string.text();
                    let spans = self.spans(&text, string.marked(&text));
                    &mut last.insert((key, spans)).1
                }
            };
            let mut places = string.places();
            for (from, to, rule) in merged(spans) {
                out.push_str(&line[done..places.of(from)]);
                push_label(&mut out, rule);
                done = places.of(to);
            }
        }
        if done == 0 {
            return Cow::Borrowed(line);
        }
        out.push_str(&line[done..]);
        Cow::Owned(out)
    }

    /// The line feeds of what is taken out stay, so that no line gets another number.
    pub fn redact_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let spans = self.spans(text, marked(text));
        if spans.is_empty() {
            return Cow::Borrowed(text);
        }
        Cow::Owned(without(text, &spans, true))
    }

    fn spans(&self, text: &str, marked: Marked) -> Vec<Span> {
        let mut spans = with_echoes(text, marked);
        if spans.first().is_some_and(|span| span.covers(text)) {
            return spans;
        }
        let known = self.known.find(text);
        if !known.is_empty() {
            spans.extend(known);
            sort(&mut spans);
        }
        spans
    }
}

pub(super) fn redact(text: &str) -> String {
    without(text, &spans(text), false)
}

/// The text without these, which are in order.
fn without(text: &str, spans: &[Span], keeps_line_feeds: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (from, to, rule) in merged(spans) {
        out.push_str(&text[done..from]);
        push_label(&mut out, rule);
        if keeps_line_feeds {
            let line_feeds = text[from..to].bytes().filter(|b| *b == b'\n').count();
            out.extend(std::iter::repeat_n('\n', line_feeds));
        }
        done = to;
    }
    out.push_str(&text[done..]);
    out
}

const LABEL: &str = "[REDACTED:";

/// An exact label is already hidden. A label next to other bytes, or before
/// an assignment, cannot vouch for those bytes.
fn is_label(value: &str) -> bool {
    value.starts_with(LABEL)
        && value.find(']') == Some(value.len() - 1)
        && is_in_label(value, LABEL.len())
}

fn is_in_label(text: &str, at: usize) -> bool {
    const OTHERS: &[&str] = &[
        "authorization",
        "cookie",
        "jwt",
        "named-secret",
        "private-key",
        "url-password",
    ];
    let is_part = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-';
    // No rule has a longer name, and a label can be without its end.
    const LONGEST: usize = 24;
    let before = text.as_bytes()[..at].iter().rev().take(LONGEST);
    let from = at - before.take_while(|b| is_part(b)).count();
    if !text[..from].ends_with(LABEL) {
        return false;
    }
    let behind = text.as_bytes()[from..].iter().take(LONGEST);
    let to = from + behind.take_while(|b| is_part(b)).count();
    let rule = &text[from..to];
    let mut rules = TOKENS.iter().map(|token| token.rule);
    text[to..].starts_with(']') && (OTHERS.contains(&rule) || rules.any(|other| other == rule))
}

fn push_label(out: &mut String, rule: &str) {
    out.push_str(LABEL);
    out.push_str(rule);
    out.push(']');
}

/// Spans in order, with those that overlap as one, which has the rule of the first.
fn merged(spans: &[Span]) -> impl Iterator<Item = (usize, usize, &'static str)> {
    let mut spans = spans.iter().peekable();
    std::iter::from_fn(move || {
        let first = spans.next()?;
        let mut to = first.to;
        while let Some(next) = spans.next_if(|next| next.from < to) {
            to = to.max(next.to);
        }
        Some((first.from, to, first.rule))
    })
}

/// What something in the text itself marks.
#[derive(Default)]
struct Marked {
    /// By the rules of this file, and by those of `more`.
    old: Vec<Span>,
    more: Vec<Span>,
    vague_field: bool,
}

/// All that has to go, in order.
fn spans(text: &str) -> Vec<Span> {
    with_echoes(text, marked(text))
}

fn marked(text: &str) -> Marked {
    let marks = Marks::of(text);
    if marks.is_empty() || text.len() < SHORTEST {
        return Marked::default();
    }
    let lower = text.to_ascii_lowercase();
    let mut old = vec![];
    if marks.has(Marks::PRIVATE_KEY) {
        private_keys(&lower, &mut old);
    }
    tokens(text, marks, &mut old);
    if marks.has(Marks::JWT) {
        json_web_tokens(text, &mut old);
    }
    if marks.has(Marks::URL) {
        url_passwords(text, &mut old);
    }
    authorizations(text, &lower, marks, &mut old);
    named_values(text, &lower, marks, &mut old);
    let more = more::spans(text, &lower, &old, marks);
    Marked {
        old,
        more,
        vague_field: false,
    }
}

// These names are also the boundaries of blocks and Pi's entry type.
// The field itself still goes. A credential with other bytes still echoes.
fn is_assignment_marker(value: &str) -> bool {
    let name = value.strip_suffix('>').unwrap_or(value);
    matches!(
        name,
        "ono-assignment" | "<ono-assignment" | "</ono-assignment" | "/ono-assignment"
    )
}

fn with_echoes(text: &str, Marked { old, more, .. }: Marked) -> Vec<Span> {
    if old.is_empty() && more.is_empty() {
        return vec![];
    }
    // Gathering uses every interpretation. When writing a whole field,
    // no echo can extend its cover. Keep the first rule as in merged().
    if let Some(span) = old.iter().chain(&more).find(|span| span.covers(text)) {
        return vec![*span];
    }
    let mut known = Known::default();
    for (found, is_old) in [(&old, true), (&more, false)] {
        let mut seen = HashSet::new();
        let named = found.iter().filter(|span| span.named);
        let different = named.filter(|span| seen.insert(&text[span.from..span.to]));
        for span in different.take(MOST) {
            let secret = &text[span.from..span.to];
            // Letters alone can also be a part of other words.
            if !is_assignment_marker(secret) && (is_old || !more::is_usual(secret)) {
                known.add(secret, span.rule, is_old || more::has_digit(secret));
            }
        }
    }
    let mut spans = old;
    spans.extend(known.find(text));
    spans.extend(more);
    sort(&mut spans);
    spans
}

fn sort(spans: &mut [Span]) {
    spans.sort_by_key(|span| (span.from, std::cmp::Reverse(span.to)));
}

/// Which rules can find something in a text at all. A line has many short strings, and each
/// rule would look through each of them.
#[derive(Clone, Copy)]
struct Marks(u64);

impl Marks {
    const PRIVATE_KEY: &str = "-----BEGIN ";
    const JWT: &str = "eyJ";
    const URL: &str = "://";
    const COOKIE: &str = "cookie";
    const CURL: &str = "curl";

    /// By three bytes, the bits of all that begins with them and that a rule looks for.
    const TABLE: [u64; 1 << 15] = {
        let mut table = [0; 1 << 15];
        let mut nth = 0;
        while nth < TOKENS.len() {
            Self::add(&mut table, TOKENS[nth].starts);
            nth += 1;
        }
        let others = [
            Self::PRIVATE_KEY,
            Self::JWT,
            Self::URL,
            Self::COOKIE,
            Self::CURL,
        ];
        Self::add(&mut table, &others);
        Self::add(&mut table, more::SCHEMES);
        Self::add(&mut table, SURE_NAMES);
        Self::add(&mut table, VAGUE_NAMES);
        Self::add(&mut table, more::OTHER_NAMES);
        table
    };

    const fn add(table: &mut [u64; 1 << 15], all: &[&str]) {
        let mut nth = 0;
        while nth < all.len() {
            let bytes = all[nth].as_bytes();
            let at = Self::index(bytes[0], bytes[1], bytes[2]);
            table[at] |= Self::bit(at);
            nth += 1;
        }
    }

    /// Of 5 bits of each, so that capitals and small letters are the same.
    const fn index(one: u8, two: u8, three: u8) -> usize {
        ((one & 31) as usize) << 10 | ((two & 31) as usize) << 5 | (three & 31) as usize
    }

    /// Some share one, and then both are looked for.
    const fn bit(index: usize) -> u64 {
        1 << (index % 61)
    }

    fn of(text: &str) -> Self {
        static TABLE: [u64; 1 << 15] = Marks::TABLE;
        let threes = text.as_bytes().windows(3);
        Self(threes.fold(0, |marks, b| marks | TABLE[Self::index(b[0], b[1], b[2])]))
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether the text can have this, which has to be in the table.
    fn has(self, wanted: &str) -> bool {
        let bytes = wanted.as_bytes();
        self.0 & Self::bit(Self::index(bytes[0], bytes[1], bytes[2])) != 0
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}
/// Where the run of these bytes ends. They are all ASCII, so it is between characters.
fn run(text: &str, from: usize, is_part: impl Fn(u8) -> bool) -> usize {
    let rest = &text.as_bytes()[from..];
    from + rest.iter().position(|b| !is_part(*b)).unwrap_or(rest.len())
}
/// The last run that was read. One that is asked for from inside it has the same end.
#[derive(Default)]
struct LastRun(Option<(usize, usize)>);

impl LastRun {
    fn end(&mut self, from: usize, read: impl FnOnce(usize) -> usize) -> usize {
        match self.0 {
            Some((first, end)) if first <= from && from <= end => end,
            _ => {
                let end = read(from);
                self.0 = Some((from, end));
                end
            }
        }
    }
}

fn begins_word(text: &str, at: usize) -> bool {
    at == 0 || !is_word(text.as_bytes()[at - 1])
}

fn tokens(text: &str, marks: Marks, spans: &mut Vec<Span>) {
    for token in TOKENS {
        for start in token.starts {
            if !marks.has(start) || text.len() < start.len() + token.least {
                continue;
            }
            let mut done = 0;
            for (from, _) in text.match_indices(start) {
                let begin = from + start.len();
                // Inside the last one, and so taken out with it or no token either.
                if begin <= done || (token.alone && !begins_word(text, from)) {
                    continue;
                }
                let also = token.also.as_bytes();
                let to = run(text, begin, |b| {
                    b.is_ascii_alphanumeric() || also.contains(&b)
                });
                done = to;
                let is_mixed = || {
                    let mut bytes = text[begin..to].bytes();
                    bytes.any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
                };
                if to - begin >= token.least && (!token.mixed || is_mixed()) {
                    spans.push(Span {
                        from,
                        to,
                        rule: token.rule,
                        named: false,
                    });
                }
            }
        }
    }
}

fn private_keys(text: &str, spans: &mut Vec<Span>) {
    const BEGIN: &str = "-----begin ";
    const END: &str = "-----end ";
    // Where the last end that was looked for begins, and where it is over.
    let mut last = None;
    for (from, _) in text.match_indices(BEGIN) {
        let label = from + BEGIN.len();
        // A single hyphen can join words. A fence (possibly another BEGIN) ends the label.
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b' ';
        let mut to = run(text, label, word);
        while text[to..].starts_with('-') && !text[to..].starts_with("--") {
            to = run(text, to + 1, word);
        }
        if !text[label..to].contains("private key") {
            continue;
        }
        // A key that was cut off is still one.
        let find = |from: usize, mark: &str| Some(from + text[from..].find(mark)?);
        let (end, to) = last.filter(|(end, _)| *end >= to).unwrap_or_else(|| {
            let end = find(to, END);
            let over = end.and_then(|at| find(at + END.len(), "-----"));
            (
                end.unwrap_or(text.len()),
                over.map_or(text.len(), |at| at + 5),
            )
        });
        last = Some((end, to));
        spans.push(Span {
            from,
            to,
            rule: "private-key",
            named: false,
        });
        if to == text.len() {
            return;
        }
    }
}

fn json_web_tokens(text: &str, spans: &mut Vec<Span>) {
    let part = |from| run(text, from, |b| is_word(b) || b == b'-');
    let mut done = 0;
    for (from, _) in text.match_indices("eyJ") {
        if from < done {
            continue;
        }
        let header = part(from);
        done = header;
        if header - from < 12 || !text[header..].starts_with('.') {
            continue;
        }
        let claims = part(header + 1);
        if claims - header <= 10 {
            continue;
        }
        let to = run(text, claims, |b| is_word(b) || b == b'-' || b == b'.');
        done = to;
        spans.push(Span {
            from,
            to,
            rule: "jwt",
            named: false,
        });
    }
}

/// The first colon can belong to a replacement label in the username.
/// In that case cover the whole label (never half a label) and look for
/// repeats of both the original reading and the password after the label.
fn url_login(login: &str, begin: usize, spans: &mut Vec<Span>) {
    let to = begin + login.len();
    for (i, (at, _)) in login.match_indices(':').enumerate() {
        let label = is_in_label(login, at + 1);
        if label && i == 0 {
            spans.push(Span {
                from: begin,
                to,
                rule: "url-password",
                named: false,
            });
        }
        if label && i > 0 {
            continue;
        }
        let password = &login[at + 1..];
        if !password.is_empty() && !is_label(password) {
            spans.push(Span {
                from: begin + at + 1,
                to,
                rule: "url-password",
                named: password.len() >= 8,
            });
        }
        if !label {
            break;
        }
    }
}

/// `scheme://user:password@host`
fn url_passwords(text: &str, spans: &mut Vec<Span>) {
    for (at, _) in text.match_indices("://") {
        let begin = at + 3;
        let end = run(text, begin, |b| {
            !b.is_ascii_whitespace() && !matches!(b, b'/' | b'"' | b'\'' | b'`' | b'<' | b'>')
        });
        let Some((login, _)) = text[begin..end].rsplit_once('@') else {
            continue;
        };
        url_login(login, begin, spans);
    }
}

fn authorizations(text: &str, lower: &str, marks: Marks, spans: &mut Vec<Span>) {
    for scheme in ["bearer ", "basic "] {
        if !marks.has(scheme) {
            continue;
        }
        for (at, _) in lower.match_indices(scheme) {
            if !begins_word(text, at) {
                continue;
            }
            let from = at + scheme.len();
            let to = run(text, from, |b| is_word(b) || b"-.~+/=".contains(&b));
            if to - from >= 16 && Counts::of(&text[from..to]).is_random(3.0) {
                spans.push(Span {
                    from,
                    to,
                    rule: "authorization",
                    named: true,
                });
            }
        }
    }
}

/// `api_key = "…"`, `"clientSecret": "…"`, `PASSWORD=…` and the like.
fn named_values(text: &str, lower: &str, marks: Marks, spans: &mut Vec<Span>) {
    let mut look = |names: &[&str], least: usize, entropy: f64| {
        for known in names {
            if !marks.has(known) || text.len() <= known.len() + least {
                continue;
            }
            let (mut last_name, mut last_value) = (LastRun::default(), LastRun::default());
            let mut names: Vec<_> = lower
                .match_indices(known)
                .map(|(at, _)| last_name.end(at + known.len(), |from| run(text, from, is_name)))
                .collect();
            names.dedup();
            let values = names.into_iter();
            let values = values.filter_map(|name| value_after(text, name, &mut last_value));
            let mut values: Vec<_> = values.filter(|(from, to)| to - from >= least).collect();
            // From the last to the first, since a value can have others at its end.
            let mut counts = Counts::default();
            values.reverse();
            values.retain(|(from, to)| {
                counts.read(text, *from, *to);
                !is_placeholder(&text[*from..*to], &counts) && counts.is_random(entropy)
            });
            spans.extend(values.into_iter().rev().map(|(from, to)| Span {
                from,
                to,
                rule: "named-secret",
                named: true,
            }));
        }
    };
    look(SURE_NAMES, 8, 2.5);
    look(VAGUE_NAMES, 16, 3.5);
}

fn is_name(byte: u8) -> bool {
    is_word(byte) || byte == b'-' || byte == b'.'
}
fn is_quote(byte: u8) -> bool {
    matches!(byte, b'"' | b'\'' | b'`' | b'\\')
}

/// The value that is assigned to the name that ends here.
fn value_after(text: &str, name: usize, last: &mut LastRun) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let sign = run(text, name, |b| {
        is_quote(b) || matches!(b, b' ' | b'\t' | b']')
    });
    let value = run(text, sign, |b| matches!(b, b'=' | b':' | b'>'));
    if value == sign || value - sign > 3 || sign - name > 5 {
        return None;
    }
    let from = run(text, value, |b| is_quote(b) || matches!(b, b' ' | b'\t'));
    let is_part = |b: u8| b.is_ascii_graphic() && !is_quote(b);
    let to = if from > value && is_quote(bytes[from - 1]) {
        run(text, from, is_part)
    } else {
        last.end(from, |from| {
            run(text, from, |b| {
                is_part(b) && !matches!(b, b',' | b';' | b')' | b'}' | b']' | b'<' | b'>' | b'&')
            })
        })
    };
    Some((from, to))
}

/// It says where the secret is, and is not the secret.
fn is_placeholder(value: &str, counts: &Counts) -> bool {
    value.starts_with(['$', '{', '<', '%', '[', '('])
        || counts.sum(b"({[") > 0
        || counts.sum(b"*xX.") as usize == value.len()
}

/// How often a value has each byte. All the values with the same end take no longer to
/// count than the longest, if that comes last.
struct Counts {
    of: [u32; 256],
    from: usize,
    to: usize,
}

impl Default for Counts {
    fn default() -> Self {
        Self {
            of: [0; 256],
            from: 0,
            to: 0,
        }
    }
}

impl Counts {
    fn of(value: &str) -> Self {
        let mut counts = Self::default();
        counts.read(value, 0, value.len());
        counts
    }

    fn read(&mut self, text: &str, from: usize, to: usize) {
        if self.to != to || self.from < from {
            *self = Self {
                from: to,
                to,
                ..Self::default()
            };
        }
        for byte in &text.as_bytes()[from..self.from] {
            self.of[usize::from(*byte)] += 1;
        }
        self.from = from;
    }

    fn sum(&self, bytes: &[u8]) -> u32 {
        bytes.iter().map(|b| self.of[usize::from(*b)]).sum()
    }

    fn is_random(&self, least: f64) -> bool {
        self.sum(b"0123456789") > 0 && self.entropy() >= least
    }

    /// Shannon's, in bits for each byte.
    fn entropy(&self) -> f64 {
        let length = (self.to - self.from) as f64;
        let parts = self.of.iter().filter(|count| **count > 0);
        parts
            .map(|count| f64::from(*count) / length)
            .map(|share| -share * share.log2())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Looks random and is always the same. No secret stands in this file as a whole, or
    /// a scan of the repository would find it.
    pub(super) fn randomish(seed: u32, length: usize) -> String {
        const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            char::from(LETTERS[(x >> 16) as usize % LETTERS.len()])
        };
        (0..length).map(|_| next()).collect()
    }

    #[track_caller]
    pub(super) fn hides(before: &str, secret: &str, after: &str) {
        let out = redact(&format!("{before}{secret}{after}"));
        assert!(!out.contains(secret), "{before}…{after} shows the secret");
        assert!(out.contains("[REDACTED:"), "{out}");
        assert!(out.ends_with(after), "{out}");
    }

    #[test]
    fn a_token_that_gives_itself_away_is_taken_out_wherever_it_stands() {
        for token in TOKENS {
            for start in token.starts {
                let secret = format!("{start}{}", randomish(7, token.least.max(36)));
                hides("before ", &secret, " after");
                hides("é", &secret, "é");
                hides("", &secret, "");
            }
        }
        let jwt = format!(
            "eyJ{}.eyJ{}.{}",
            randomish(1, 20),
            randomish(2, 40),
            randomish(3, 43)
        );
        hides("token ", &jwt, " after");
    }

    #[test]
    fn a_token_of_ono_is_taken_out_and_a_name_that_begins_like_one_is_not() {
        // As `onod`'s `Token::random` makes it, and `ono-worker`'s `token` script.
        let bytes = randomish(9, 32).into_bytes();
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let base64url = format!(
            "{}-{}_{}",
            randomish(1, 20),
            randomish(2, 10),
            randomish(3, 11)
        );
        assert_eq!((hex.len(), base64url.len()), (64, 43));
        for secret in [format!("ono_{hex}"), format!("ono_{base64url}")] {
            hides("", &secret, "");
            // What `ono local token` says.
            hides(
                "with this token. It is not shown again:\n\n  ",
                &secret,
                "\n",
            );
            // A line break in quoted JSON is a letter before it.
            hides("{\"text\":\"\\n", &secret, "\\n\"}");
        }
        let name = "ono_adopt_of_an_adopted_agent_waits_for_the_worker_only";
        assert_eq!(redact(name), name);
    }

    #[test]
    fn a_private_key_is_taken_out_also_if_its_end_is_missing() {
        let label = ["RSA", "PRIVATE", "KEY"].join(" ");
        let body = [randomish(1, 64), randomish(2, 64)].join("\n");
        let key = format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----");
        assert_eq!(
            redact(&format!("a\n{key}\nb")),
            "a\n[REDACTED:private-key]\nb"
        );
        assert_eq!(redact(&key[..key.len() - 40]), "[REDACTED:private-key]");
        let public = key.replace("PRIVATE", "PUBLIC");
        assert_eq!(redact(&public), public);
    }

    #[test]
    fn a_value_is_taken_out_because_of_its_name_and_then_everywhere() {
        let secret = randomish(5, 32);
        hides("API_KEY=", &secret, "\nnext");
        hides("{\"clientSecret\": \"", &secret, "\"}");
        hides("{\\\"access_token\\\":\\\"", &secret, "\\\"}");
        hides("password: '", &secret, "'");
        hides("token => ", &secret, "");
        hides("curl -H 'Authorization: Bearer ", &secret, "'");
        hides("postgres://me:", &secret, "@db.test/x");
        let twice = format!("SECRET={secret}\nand then {secret} again");
        assert!(!redact(&twice).contains(&secret));
    }

    #[test]
    fn ordinary_text_stays_as_it_is() {
        for text in [
            "The key idea: a token is only read once.",
            "password = os.environ[\"DB_PASSWORD_2\"]",
            "let token = self.next_token();",
            "See https://example.test/a:b@c and git@github.com:ono/x1.git",
            "a commit 0a1b2c3d4e5f60718293a4b5c6d7e8f901234567",
            "task-based risk-free sk-short AKIA",
            "ключ: значение, 鍵: 値",
            "",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    /// Every byte that the redactor of f060f79 took out is still taken out, and the text
    /// that comes out is the rest.
    #[track_caller]
    fn hides_what_it_always_did(text: &str) {
        let mut is_left = vec![true; text.len()];
        for span in spans(text) {
            is_left[span.from..span.to].fill(false);
        }
        for (from, to) in before::hidden(text) {
            let is_hidden = !is_left[from..to].contains(&true);
            assert!(is_hidden, "shows {:?} of {text:?}", &text[from..to]);
        }
        let rest = text.bytes().zip(is_left).filter(|(_, is_left)| *is_left);
        let rest: Vec<_> = rest.map(|(byte, _)| byte).collect();
        let out = redact(text);
        let mut parts = out.split("[REDACTED:");
        let mut shown = parts.next().unwrap().to_owned();
        parts.for_each(|part| shown.push_str(part.split_once(']').unwrap().1));
        assert_eq!(shown.as_bytes(), rest, "{text:?}");
    }

    #[test]
    fn what_was_once_taken_out_still_is() {
        // Each of these was shown by a version that had replaced the old rules.
        for text in [
            "password: MyS3cr3tP4ss user = \"alice\"",
            "password: 'MyS3cr3tP4ss' env = 'prod'",
            "api_key: X9k2M7p4Q1w8 | label = \"prod\"",
            "password: Ab12Cd34Ef56 = \"verified\"",
            "API_KEY=your-0a1b2c3d4e5f6789\nEcho: your-0a1b2c3d4e5f6789",
            "Authorization: Bearer your-0a1b2c3d4e5f6789\nLater: your-0a1b2c3d4e5f6789",
            "postgres://u:YourS3cr3tP4ss!@db.test/x\nEcho: YourS3cr3tP4ss!",
            "PASSWORD=**a1B2c3",
            "PASSWORD=**a1B2c3d",
            "PASSWORD=**ab12cdef",
            "token=**a1B2c3d4e5F6g7",
            "token=A1b2C3d4E5f6G7h.",
            "key: A1b2C3d4E5f6G7h.",
            "password=aa1122bb3.",
            "postgres://u:correct-horse-battery@db.test/x\n{\"out\":\"\\ncorrect-horse-battery\\n\"}",
            "postgres://u:!secretpass@db.test/x\nfoo!secretpass",
            "postgres://postgres:postgres@localhost/x runs postgres",
        ] {
            hides_what_it_always_did(text);
            assert_ne!(redact(text), text);
        }
    }

    const NAMES: &[&str] = &[
        "password",
        "PASSWORD",
        "db_passwd",
        "clientSecret",
        "Api-Key",
        "auth_token",
        "token",
        "key",
        "AUTH",
        "passphrase",
        "SMTP_PASS",
        "password_file",
        "session",
        "--password",
        "**Password",
        "Cookie",
        "Authorization",
    ];
    const SIGNS: &[&str] = &[
        "=",
        ":",
        ": ",
        " = ",
        " => ",
        " ",
        "**: ",
        ":** ",
        "\": \"",
        "\\\": \\\"",
        "=\"",
        ": '",
        ": `",
        ": &str = \"",
        "=**",
        ": Bearer ",
        "]=",
        "=\\",
    ];
    const VALUES: &[&str] = &[
        "MyS3cr3tP4ss",
        "a1B2c3d4",
        "a1B2c3d4e5F6g7H8",
        "aa1122bb3",
        "correct-horse-battery",
        "swordfishes",
        "your-0a1b2c3d4e5f6789",
        "Ab12",
        "aBcDeFgHiJkLmNoPqRsTuVwX",
        "xxxxxxxx",
        "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
        "wJa1rXUt/K7MDENG",
        "$2a$10$AbCdEfGh",
        "string",
    ];
    const TAILS: &[&str] = &[
        "",
        ".",
        "\"",
        "'",
        "\\\"",
        "&3xyz",
        "&c=d",
        ", b",
        ";",
        ")",
        "**",
        "é9",
        " user = \"alice\"",
        " = 'prod'",
        "\\n",
        "\n",
        "(x)",
        "@db.test/x",
    ];
    const OTHERS: &[&str] = &[
        "Bearer ",
        "basic ",
        "postgres://u:",
        "://",
        "@",
        "Cookie: sid=",
        "curl -b '",
        "; ",
        "&",
        ",",
        "/",
        "{",
        "[",
        "<",
        "%",
        "$",
        "*",
        "é",
        "鍵",
        "ono_",
        "sk-",
        "ghp_",
        "eyJ",
        ".",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----END ",
        "-----",
        "\t",
        "\r\n",
        "  ",
    ];

    #[test]
    fn it_hides_at_least_what_it_always_did_in_any_text() {
        let marks = NAMES.iter().flat_map(|n| SIGNS.iter().map(move |s| (n, s)));
        for (nth, (name, sign)) in marks.enumerate() {
            for (value, tail) in VALUES
                .iter()
                .flat_map(|v| TAILS.iter().map(move |t| (v, t)))
            {
                // A quarter of them, and each with another name.
                if (nth + value.len() + tail.len()) % 4 == 0 {
                    hides_what_it_always_did(&format!("{name}{sign}{value}{tail}\\n{value}x"));
                }
            }
        }
        let mut x = 7_u32;
        let mut next = |count: usize| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            (x >> 12) as usize % count
        };
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..3 + next(14) {
                let pieces = [NAMES, SIGNS, VALUES, TAILS, OTHERS][next(5)];
                text.push_str(pieces[next(pieces.len())]);
            }
            hides_what_it_always_did(&text);
        }
    }

    #[test]
    fn more_secrets_than_have_an_echo_are_the_same_ones_as_ever() {
        let secrets: Vec<_> = (0..400).map(|seed| randomish(seed * 77, 20)).collect();
        let assigned: Vec<_> = secrets
            .iter()
            .map(|s| format!("key={s} secret: {s}"))
            .collect();
        hides_what_it_always_did(&[assigned, secrets].concat().join("\n"));
    }

    #[test]
    fn both_ends_of_one_value_fit_the_byte_limit_or_report_more() {
        let mut secrets = Secrets::new();
        let prefix = "Ab12Cd34".repeat(10);
        let line = format!("PASSWORD={prefix}&tail");
        secrets.credentials.bytes = MOST_BYTES - prefix.len() - "&tail".len();
        secrets.gather_text(&line);
        assert_eq!(secrets.redact_text(&line[9..]), "[REDACTED:named-secret]");
        assert!(secrets.has_more());
        assert_eq!(secrets.redact_text(&prefix), prefix);
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "says something only of a release build")]
    fn shared_prefixes_do_not_make_a_long_text_slow() {
        let mut secrets = Secrets::new();
        let prefix = "a1".repeat(32);
        for nth in 0..MOST {
            secrets.gather_text(&format!("PASSWORD={prefix}Z{nth:04}"));
        }
        assert_eq!(secrets.credentials.count, MOST);
        let text = prefix.repeat(1024 * 1024 / prefix.len());
        let sentence = "The key of the session is a token. ";
        let ordinary = sentence.repeat(20 * text.len() / sentence.len());
        let took = |text: &str| {
            let start = Instant::now();
            assert!(matches!(secrets.redact_text(text), Cow::Borrowed(_)));
            start.elapsed()
        };
        let limit = (0..3).map(|_| took(&ordinary)).min().unwrap();
        let time = took(&text);
        println!("1 MiB of shared prefixes: {time:?}, 20 MiB ordinary: {limit:?}");
        assert!(time < limit, "{time:?} vs {limit:?}");
        assert_eq!(
            secrets.redact_text(&format!("{prefix}Z0999")),
            "[REDACTED:named-secret]"
        );

        // Every fourth byte ends 1,000 possible phrases. None starts a word.
        let mut phrases = Secrets::new();
        for nth in 0..MOST {
            phrases.gather_text(&format!("Cookie: id={}a-", "a-ab".repeat(nth + 3)));
        }
        assert_eq!(phrases.credentials.count, MOST);
        let text = format!("x{}", "a-ab".repeat(256 * 1024));
        let start = Instant::now();
        assert_eq!(phrases.redact_text(&text), text);
        let time = start.elapsed();
        println!("1 MiB with nested phrases: {time:?}");
        assert!(time < limit, "{time:?} vs {limit:?}");
    }

    // Measure only this thread. Wall time charges pauses to whichever input was
    // running, and process CPU time would include the other tests in this binary.
    #[cfg(all(
        target_pointer_width = "64",
        any(target_os = "linux", target_os = "macos")
    ))]
    fn took(text: &str) -> Duration {
        fn cpu_time() -> Duration {
            #[repr(C)]
            struct Timespec {
                seconds: i64,
                nanos: i64,
            }
            unsafe extern "C" {
                fn clock_gettime(id: i32, time: *mut Timespec) -> i32;
            }
            #[cfg(target_os = "macos")]
            const CLOCK_THREAD_CPUTIME_ID: i32 = 16;
            #[cfg(target_os = "linux")]
            const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
            let mut time = Timespec {
                seconds: 0,
                nanos: 0,
            };
            // SAFETY: time is a writable struct timespec on these two 64-bit targets.
            let status = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut time) };
            assert_eq!(status, 0, "{}", std::io::Error::last_os_error());
            Duration::new(
                time.seconds.try_into().unwrap(),
                time.nanos.try_into().unwrap(),
            )
        }
        let start = cpu_time();
        std::hint::black_box(redact(text));
        cpu_time() - start
    }

    #[cfg(not(all(
        target_pointer_width = "64",
        any(target_os = "linux", target_os = "macos")
    )))]
    fn took(text: &str) -> Duration {
        let start = std::time::Instant::now();
        std::hint::black_box(redact(text));
        start.elapsed()
    }

    /// Quadrupling the text should stay well below the sixteenfold cost of a quadratic scan.
    #[test]
    fn no_text_takes_longer_than_its_length_says() {
        // Each value goes on to the same spaces, and none of them is taken out.
        let long = format!("password:{}", "a".repeat(130));
        let with_end = [("x ", long.as_str(), " ")];
        let repeated = [
            ("", "password="),
            ("", "password=get(password="),
            ("", "key=items[0].lookup(key="),
            ("", "PASSWORD="),
            ("", "password"),
            ("", "password:a&"),
            ("", "password='password=\""),
            ("password=a1b2c3d4", "&password-"),
            ("password=a1b2c3d4", ";a"),
            ("password=\"a1b2c3d4", "'password="),
            ("password", " "),
            ("", "key="),
            ("", "--key "),
            ("", "key: a = "),
            ("", "session=a,b"),
            ("", "session=/a&"),
            ("", "cookie"),
            ("", "cookie="),
            ("", "cookie: a=b"),
            ("cookie: [\"a=b", "\", \"a=b"),
            ("cookie: a=b", "; a"),
            ("cookie: a=b", "&a=b"),
            ("", "curl -b a=b"),
            ("", "curl=\"x -b \"a=1',"),
            ("", "curl=\"x --cookie \"a=1',"),
            // Each cookie would go on over all the others, if its quote did not end it.
            ("curl ", "-b 'x=\";y=\\\""),
            ("curl ", "-b \"a=1 -b '"),
            ("", "Authorization: Bearer "),
            ("", "bearer\t"),
            ("", "a://b:c/"),
            ("", "ono_"),
            ("", "sk-ant-"),
            ("", "eyJ"),
            ("", "eyJaaaaaaaaaaaa."),
            ("", "-----BEGIN PRIVATE KEY-----"),
            (
                "-----BEGIN PRIVATE KEY----- -----END ",
                "-----BEGIN PRIVATE KEY",
            ),
        ];
        let repeated = repeated.map(|(before, part)| (before, part, ""));
        for (before, part, after) in repeated.into_iter().chain(with_end) {
            let text = |length: usize| {
                // An end shares the length with the parts, so that four times is four times.
                let each = if after.is_empty() { length } else { length / 2 };
                let (parts, end) = (part.repeat(each / part.len()), after.repeat(each));
                format!("{before}{parts}{end}")
            };
            let mut one = text(8 * 1024);
            // Step by step, so that it also fails soon.
            for _ in 0..3 {
                let four = text(one.len() * 4);
                let took_four = || (0..4).map(|_| took(&one)).sum::<Duration>();
                let mut best = (took_four(), took(&four));
                for _ in 0..5 {
                    if best.1 >= best.0 * 2 {
                        best = (best.0.min(took_four()), best.1.min(took(&four)));
                    }
                }
                let length = four.len();
                assert!(
                    best.1 < best.0 * 2,
                    "{before:?}, {part:?}, {length}: {best:?}"
                );
                one = four;
            }
        }
    }

    // The timing test below exercises this with a megabyte of fields.
    // Keep one interval per fully hidden string even when the session and
    // the string itself also find copies inside it.
    #[test]
    fn a_fully_hidden_field_needs_only_one_span() {
        let input = r#"{"private-key":"private-key","password":"a1B2c3d4"}"#;
        let mut secrets = Secrets::new();
        secrets.gather_line(input);
        for value in line::strings(input).unwrap().skip(1).step_by(2) {
            let text = value.text();
            let spans = secrets.spans(&text, value.marked(&text));
            assert!(
                matches!(spans.as_slice(), [span] if span.from == 0 && span.to == text.len()),
                "redundant spans for a fully covered field: {spans:?}"
            );
        }
        assert_eq!(secrets.redact_text("a1B2c3d4"), "[REDACTED:named-secret]");
    }

    /// What a rule looks for, again and again, may take at most 20 times as long as ordinary
    /// text of the same length: 4 MB as a text, and 1 MB in a line of JSON as one string, as
    /// many, and as fields. It is compared with 20 times the ordinary text, so that a busy
    /// machine slows both. The best of some tries counts, if the first comes near the limit.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "says something only of a release build")]
    fn no_beginning_of_a_rule_makes_a_long_text_slow() {
        const MB: usize = 1024 * 1024;
        const MOST_TIMES: usize = 20;
        // It has words that the rules look for, or it would hardly be looked at.
        const ORDINARY: &str = "The key of the session is a token, which basically nobody has \
            to pass on. See https://x.test/a for the cookies, or ask the author of the skill \
            for its credentials. ";
        type Form = (usize, fn(&str, usize) -> String);
        const FORMS: [Form; 4] = [
            (4 * MB, |part, length| part.repeat(length / part.len())),
            (MB, |part, length| {
                format!("{{\"text\":\"{}\"}}", part.repeat(length / part.len()))
            }),
            (MB, |part, length| {
                let each = format!("\"{part}\",");
                format!("[{}0]", each.repeat(length / each.len()))
            }),
            (MB, |part, length| {
                let each = format!("\"{part}\":\"{part}\",");
                format!("{{{}\"a\":0}}", each.repeat(length / each.len()))
            }),
        ];
        let took = |text: &str| {
            let start = Instant::now();
            let mut secrets = Secrets::new();
            secrets.gather_line(text);
            std::hint::black_box(secrets.redact_line(text));
            start.elapsed()
        };
        let mut parts: Vec<String> = [
            "token:",
            "-----BEGIN ",
            "-----BEGIN PRIVATE KEY-----",
            "eyJ",
            "eyJaaaaaaaaaaaa.",
            "bearer ",
            "basic ",
            "apikey ",
            "token ",
            "://",
            "a://b:c/",
            "a://b:c@",
            "a://b:c/@d@",
            "cookie",
            "cookie: a=b; ",
            "curl -b a=b ",
            "?a=",
            "&",
            "?password=a1b2c3d4&",
            "a1B2c3d4&password=",
            "password: a1B2c3d4 ",
            "password=get(password=",
            "key=items[0].lookup(key=",
            "cache key",
            "public key: ",
            "[REDACTED:key",
            "[REDACTED:named-secret]=",
        ]
        .map(String::from)
        .into();
        parts.extend(
            TOKENS
                .iter()
                .flat_map(|t| t.starts)
                .map(|s| (*s).to_owned()),
        );
        let names = [SURE_NAMES, VAGUE_NAMES, more::OTHER_NAMES].concat();
        parts.extend(
            names
                .iter()
                .flat_map(|n| [(*n).to_owned(), format!("{n}=")]),
        );
        let ordinary = [4 * MB, MB].map(|length| {
            let text = FORMS[0].1(ORDINARY, length * MOST_TIMES);
            (0..3).map(|_| took(&text)).min().unwrap()
        });
        println!("{MOST_TIMES} times ordinary text: {ordinary:?}");
        let is_done = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            let mut slowest = vec![];
            loop {
                let nth = is_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(part) = parts.get(nth) else {
                    return slowest;
                };
                for (form, (length, make)) in FORMS.iter().enumerate() {
                    let text = make(part, *length);
                    let mut best = (took(&text), ordinary[usize::from(form > 0)]);
                    for _ in 0..5 {
                        if best.0 > best.1 * 6 / 10 {
                            let ordinary = took(&FORMS[0].1(ORDINARY, length * MOST_TIMES));
                            best = (best.0.min(took(&text)), best.1.min(ordinary));
                        }
                    }
                    let times = best.0.as_secs_f64() / best.1.as_secs_f64();
                    slowest.push((times * MOST_TIMES as f64, form, part.as_str(), best.0));
                }
            }
        };
        let mut slowest: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..3).map(|_| scope.spawn(work)).collect();
            let found = threads
                .into_iter()
                .flat_map(|thread| thread.join().unwrap());
            found.collect()
        });
        slowest.sort_by(|one, other| other.0.total_cmp(&one.0));
        println!("the slowest of {}: {:#?}", slowest.len(), &slowest[..8]);
        for part in ["password=", "token:", "key", "eyJ", "sk-ant-", "xoxb-"] {
            let row = slowest.iter().find(|one| one.1 == 0 && one.2 == part);
            println!("4 MB of {part}: {row:?}");
        }
        assert!(slowest[0].0 <= MOST_TIMES as f64, "{:?}", slowest[0]);
    }
}
