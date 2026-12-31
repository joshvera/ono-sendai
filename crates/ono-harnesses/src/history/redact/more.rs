//! What is taken out on top: values to their real end, passwords without a digit, more
//! ways to write a name before its value, and cookies.
//!
//! Ambiguous credentials take precedence over code. Free text can still miss:
//! - Without a digit: one word after `password = ` or `--password `, `CorrectHorse` or
//!   `correct_horse` or `word!` after `password: `, a value with a `/`, and a word in
//!   quotes that has letters outside ASCII. They can be a variable, a type, a path or the
//!   label of a field.
//! - The same after `_PASS` and vague names (`token`, `key`), if it is not `is_jumbled`.
//! - After a vague flag such as `--key `: words and numbers, as in `linux-node-20`.
//! - In quotes: what comes after the first space, or after a backslash if the quotes
//!   have one themselves.
//! - Without quotes: what comes after a quote, a backslash, < or >.
//! - In a URL: a password with a quote, a space, `<` or `>`.
//! - A cookie after a space and not after a `;` or `,`, and what `curl` gets on another line,
//!   if no backslash joins them.

use super::{
    Counts, LastRun, Marks, SURE_NAMES, Span, VAGUE_NAMES, begins_word, is_label, is_name,
    is_quote, is_word, run, url_login,
};

const SESSIONS: &[&str] = &["session", "sessid", "sid"];
/// What `authorizations` looks for, and with a space behind it the older rule.
pub(super) const SCHEMES: &[&str] = &["bearer", "basic", "token", "apikey"];
/// What `named_values` looks for beside the names of the older rules.
pub(super) const OTHER_NAMES: &[&str] = &["passphrase", "_pass", "session", "sessid", "sid"];

/// `PASSWORD_FILE` and `secretName` say something about a secret and have none.
const DESCRIPTIONS: &[&str] = &[
    "arn",
    "backend",
    "description",
    "dir",
    "env",
    "error",
    "field",
    "file",
    "format",
    "header",
    "hint",
    "id",
    "input",
    "label",
    "length",
    "manager",
    "message",
    "mode",
    "name",
    "path",
    "placeholder",
    "policy",
    "prefix",
    "prompt",
    "provider",
    "ref",
    "scope",
    "scopes",
    "store",
    "text",
    "title",
    "type",
    "uri",
    "url",
    "var",
];
/// What stands after a name and is no secret, or one that everybody knows. The rest of
/// the text may need the word.
const USUAL: &[&str] = &[
    "anything",
    "authentication",
    "authorization",
    "change-me",
    "change_me",
    "changeme",
    "cleartext",
    "credential",
    "credentials",
    "disabled",
    "incorrect",
    "internal",
    "keychain",
    "localhost",
    "nullable",
    "optional",
    "passphrase",
    "password",
    "passwords",
    "placeholder",
    "plaintext",
    "postgres",
    "postgresql",
    "required",
    "sensitive",
    "something",
    "undefined",
    "username",
    "whatever",
];
/// What a cookie has beside its value, if that can be long.
const COOKIE_ATTRIBUTES: &[&str] = &["domain", "expires", "max-age", "path"];

/// They end a value without quotes, if no more of it comes right after.
const SEPARATORS: [char; 6] = [',', ';', '&', ')', '}', ']'];

/// How far to look around the known part of a name: for the rest of it, a type and the
/// beginning of the value. More would read the same bytes for each match.
const NEAR: usize = 64;
/// How much of a value is looked at to say what it is.
const BEGINNING: usize = 128;

pub(super) fn spans(text: &str, lower: &str, found: &[Span], marks: Marks) -> Vec<Span> {
    let mut spans = vec![];
    let urls = Urls::of(text);
    rests(text, &urls, found, &mut spans);
    if marks.has(Marks::URL) {
        url_passwords(text, &mut spans);
    }
    authorizations(text, lower, marks, &urls, &mut spans);
    named_values(text, lower, marks, &urls, &mut spans);
    if marks.has(Marks::COOKIE) {
        cookies(text, lower, &mut spans);
    }
    if marks.has(Marks::CURL) {
        curl_cookies(text, &mut spans);
    }
    // A closing bracket or an ampersand can be part of a longer
    // credential. Keep the unbalanced reading too, so its shorter echoes
    // stay hidden even when we extend the original match.
    for i in 0..spans.len() {
        let span = spans[i];
        if !span.named || quote_before(text, span.from).is_some() {
            continue;
        }
        let value = &text[span.from..span.to];
        if let Some((n, _)) = value
            .match_indices(SEPARATORS)
            .find(|(n, _)| ends_field(&text[span.from + n + 1..]))
        {
            let to = span.from + n;
            if n >= 8 {
                spans.push(Span { to, ..span });
                let shorter = without_period(text, span.from, to);
                if shorter < to && shorter - span.from >= 8 {
                    spans.push(Span {
                        to: shorter,
                        ..span
                    });
                }
            }
        }
    }
    spans
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Other,
    Authorization,
    Sure,
    Vague,
}

pub(super) fn field_kind(name: &str, marks: Marks, in_list: bool) -> Field {
    let lower = name.to_ascii_lowercase();
    let singular = if in_list {
        lower.strip_suffix('s').unwrap_or(&lower)
    } else {
        &lower
    };
    let header = singular
        .strip_suffix("header")
        .map(|s| s.trim_end_matches(['-', '_']));
    if singular.ends_with("authorization")
        || header.is_some_and(|s| s.ends_with("auth") || s.ends_with("authorization"))
    {
        return Field::Authorization;
    }
    if is_described(name) {
        return Field::Other;
    }
    let matches = |known: &&str| {
        marks.has(known)
            && lower.match_indices(known).any(|(at, _)| {
                let end = at + known.len();
                !goes_on(name, end) || (in_list && &lower[end..] == "s")
            })
    };
    if SURE_NAMES
        .iter()
        .chain(&["_pass", "passphrase"])
        .any(matches)
    {
        Field::Sure
    } else if VAGUE_NAMES.iter().any(matches) {
        Field::Vague
    } else {
        Field::Other
    }
}

// Keep the general budget for credentials that would stand out even
// without a JSON field. A sequence of build numbers is ordinary here.
pub(super) fn strong_value(value: &str) -> bool {
    let sample = beginning(value, 0, value.len());
    sample.len() >= 16
        && (is_jumbled(sample) || (!is_words(sample) && Counts::of(sample).is_random(3.5)))
}

/// JSON already gives us both boundaries, even for a quoted, escaped
/// or multiline value. Punctuation and apparent source code cannot disprove
/// what a credential field says about its contents.
pub(super) fn field(kind: Field, value: &str, spans: &mut Vec<Span>) {
    if kind == Field::Other || value.len() < 8 || is_label(value) {
        return;
    }
    let mut add = |from, rule| {
        // Keep shorter interpretations too. They can occur on their own
        // even when the decoded field has a later closing quote.
        spans.push(Span {
            from,
            to: value.len(),
            rule,
            named: true,
        });
    };
    if kind == Field::Authorization
        && let Some((scheme, rest)) = value.trim_start().split_once([' ', '\t'])
    {
        let credential = rest.trim_start_matches([' ', '\t']);
        let known = SCHEMES.iter().any(|s| scheme.eq_ignore_ascii_case(s));
        if credential.len() >= 8 && scheme.bytes().all(is_name) {
            if !is_label(credential) {
                add(value.len() - credential.len(), "authorization");
            }
            // A tab can be the middle of a raw credential. Keep both
            // readings for an unfamiliar scheme, including both echoes.
            if known || value.trim_start()[scheme.len()..].starts_with(' ') {
                return;
            }
        }
    }
    add(0, "named-secret");
}

/// Where the addresses in a text have their fields. Only there does a `&` end a value.
struct Urls(Vec<(usize, usize)>);

impl Urls {
    fn of(text: &str) -> Self {
        let mut urls: Vec<(usize, usize)> = vec![];
        if !text.contains('&') {
            return Self(urls);
        }
        // `https://x.test/a` and `/a?b=c`
        for (at, _) in text.match_indices(['?', ':']) {
            let rest = &text[at..];
            let has_field = || rest[run(rest, 1, is_name)..].starts_with(['=', '&']);
            let is_one = rest.starts_with("://") || (rest.starts_with('?') && has_field());
            if is_one && urls.last().is_none_or(|(_, end)| at >= *end) {
                let end = run(text, at, |b| b.is_ascii_graphic() && !is_quote(b));
                urls.push((at, end));
            }
        }
        Self(urls)
    }

    // A query in an assignment such as password=$base?password=x&tail=y
    // can also be part of the outer credential. Only its first field can
    // follow the opening question mark, so each run is scanned once.
    fn nested(&self, text: &str, begin: usize) -> bool {
        text[..begin].ends_with('?')
            && self
                .0
                .binary_search_by_key(&(begin - 1), |&(start, _)| start)
                .is_ok()
            && text[..begin]
                .rsplit(|c: char| !c.is_ascii_graphic() || is_quote(c as u8))
                .next()
                .is_some_and(|before| before.contains('='))
    }

    fn has(&self, at: usize) -> bool {
        let behind = self.0.partition_point(|(from, _)| *from < at);
        behind > 0 && at <= self.0[behind - 1].1
    }
}

pub(super) fn is_whole(text: &str, secret: &str, at: usize) -> bool {
    let bytes = text.as_bytes();
    let end = at + secret.len();
    // The `n` of a line break in quoted JSON is no part of the word after it.
    let is_escape = at > 1 && bytes[at - 2] == b'\\' && matches!(bytes[at - 1], b'n' | b'r' | b't');
    let begins = is_escape || begins_word(text, at) || !is_word(bytes[at]);
    begins && (!is_word(bytes[end - 1]) || bytes.get(end).is_none_or(|b| !is_word(*b)))
}

fn quote_before(text: &str, from: usize) -> Option<char> {
    let before = text[..from].chars().next_back();
    before.filter(|c| matches!(c, '"' | '\'' | '`'))
}

fn is_part(c: char) -> bool {
    c.is_ascii_graphic() || c.is_alphanumeric()
}

/// The quote that it began with, or a space.
fn quoted_end(text: &str, from: usize, at: usize, quote: char) -> usize {
    let is_escaped = text[..from - 1].ends_with('\\');
    let mut chars = text[at..].char_indices();
    while let Some((length, c)) = chars.next() {
        let is_end = match c {
            '\\' if quote == '\'' && !is_escaped => false,
            '\\' => {
                let next = chars.next().map(|(_, c)| c);
                is_escaped || next.is_none_or(|c| matches!(c, 'n' | 'r' | 't') || !is_part(c))
            }
            _ => c == quote || !is_part(c),
        };
        if is_end {
            return at + length;
        }
    }
    text.len()
}

fn ends_field(rest: &str) -> bool {
    !rest.starts_with(char::is_alphanumeric)
        || rest[run(rest, 0, is_name)..].starts_with(['=', ':'])
}

/// A separator is a part of the value if more of it comes right after. In `a=b&c=d` that
/// is the next field if it is in a URL, and in `Key<Name>` a type.
fn bare_end(text: &str, at: usize, is_in_url: bool) -> usize {
    bare_until(text, at, is_in_url, text.len())
}

fn bare_until(text: &str, at: usize, is_in_url: bool, limit: usize) -> usize {
    let mut open = [0usize; 3];
    let is_end = |(length, c): &(usize, char)| {
        let rest = &text[at + length + c.len_utf8()..];
        match c {
            '"' | '\'' | '`' | '\\' | '<' | '>' => true,
            '(' | '{' | '[' => {
                if let Some(n) = "({[".find(*c) {
                    open[n] += 1;
                }
                false
            }
            '&' if !is_in_url => rest.is_empty() || rest.starts_with(['&', ' ', '\t', '\n', '\r']),
            // The next cookie can follow an indexed name, as in a=user[id]=...
            ']' if is_in_url && rest.starts_with('=') => true,
            c if SEPARATORS.contains(c) => {
                if let Some(n) = ")}]".find(*c)
                    && open[n] > 0
                {
                    open[n] -= 1;
                    return false;
                }
                ends_field(rest)
            }
            _ => !is_part(*c),
        }
    };
    let end = text[at..limit].char_indices().find(is_end);
    end.map_or(limit, |(length, _)| at + length)
}

/// What was cut off at a separator from a value that was found.
fn rests(text: &str, urls: &Urls, found: &[Span], spans: &mut Vec<Span>) {
    let is_cut = |span: &&Span| matches!(span.rule, "named-secret" | "authorization");
    let mut found: Vec<_> = found.iter().filter(is_cut).collect();
    found.sort_by_key(|span| span.from);
    // Extensions already covered by a longer span need no second scan.
    let mut done = 0;
    for span in found {
        if span.from < done {
            continue;
        }
        let to = match quote_before(text, span.from) {
            Some(quote) => quoted_end(text, span.from, span.to, quote),
            None => bare_end(text, span.to, urls.has(span.from)),
        };
        if to > span.to {
            done = to;
            spans.push(Span { to, ..*span });
        }
    }
}

/// `scheme://user:pass/word@host`. The `/` should be encoded there, and often is not.
fn url_passwords(text: &str, spans: &mut Vec<Span>) {
    let is_part = |b: u8| b.is_ascii_graphic() && !is_quote(b) && !matches!(b, b'<' | b'>');
    let mut examined = 0;
    // A bare :// inside the password does not begin another login.
    let mut logins = text
        .match_indices("://")
        .filter_map(|(at, sign)| {
            let begin = at + sign.len();
            let colon = run(text, begin, |b| {
                is_part(b) && !matches!(b, b'/' | b'@' | b':')
            });
            text[colon..]
                .starts_with(':')
                .then_some((at, begin, colon + 1))
        })
        .peekable();
    while let Some((at, begin, from)) = logins.next() {
        // A scheme can itself be inside a password. Keep the reading
        // across the whole run once, including its first and last @.
        // Repeating it at each scheme would give gathering and the echo
        // table quadratically many bytes, even with a cached last @.
        let first = at >= examined;
        if first {
            examined = run(text, from, is_part);
        }
        let end = logins
            .peek()
            .map_or(examined, |&(next, _, _)| next.min(examined));
        if first && end < examined {
            url_readings(text, begin, from, examined, spans);
        }
        // Each individual login must also teach its own password. These
        // slices are disjoint, even if a port has no @ before the next URL.
        if from < end {
            url_readings(text, begin, from, end, spans);
        }
    }
}

fn url_readings(text: &str, begin: usize, from: usize, end: usize, spans: &mut Vec<Span>) {
    let run = &text[from..end];
    let Some((password, rest)) = run.split_once('@') else {
        return;
    };
    if password.contains('/') && !is_label(password) {
        url_login(&text[begin..from + password.len()], begin, spans);
    }
    if let Some((tail, _)) = rest.rsplit_once('@')
        && (password.contains('/') || tail.contains('/'))
    {
        url_login(
            &text[begin..from + password.len() + 1 + tail.len()],
            begin,
            spans,
        );
    }
}

/// Behind the header's name any value is a secret, and elsewhere random letters are.
fn authorizations(text: &str, lower: &str, marks: Marks, urls: &Urls, spans: &mut Vec<Span>) {
    for scheme in SCHEMES.iter().filter(|scheme| marks.has(scheme)) {
        for (at, _) in lower.match_indices(scheme) {
            let end = at + scheme.len();
            let from = run(text, end, |b| matches!(b, b' ' | b'\t'));
            if from == end || !begins_word(text, at) {
                continue;
            }
            let is_between = |c: char| c.is_ascii() && (is_quote(c as u8) || c == ' ' || c == '\t');
            let name = lower[..at].trim_end_matches(is_between);
            let name = name
                .strip_suffix(':')
                .map(|name| name.trim_end_matches(is_between));
            let has_header = name.is_some_and(|name| name.ends_with("authorization"));
            let to = bare_end(text, from, urls.has(from));
            let value = beginning(text, from, to);
            let is_secret = if has_header {
                is_authorization(value)
            } else {
                *scheme != "token" && is_jumbled(value)
            };
            if is_secret {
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

fn is_authorization(value: &str) -> bool {
    value.len() >= 8 && !is_label(value)
}

/// A value, and the name that it is assigned to.
struct Assigned<'a> {
    text: &'a str,
    /// Of the whole name: `PROD_PASSWORD_2` and not only `PASSWORD`.
    begin: usize,
    name: usize,
    /// Empty in `--name value`.
    sign: &'a str,
    from: usize,
    /// None if the bare value goes beyond the sample.
    to: Option<usize>,
    in_url: bool,
}

/// Only a run of plain characters is independent of the starting bracket depth
/// and URL context. A rejected assignment may be followed by many nested ones,
/// so stop at the sample limit until we know we need the whole value.
fn bare_sample(text: &str, from: usize, in_url: bool, plain: &mut LastRun) -> Option<usize> {
    let start = plain.end(from, |at| {
        run(text, at, |b| is_name(b) || matches!(b, b'=' | b':'))
    });
    // One byte of lookahead for a trailing period.
    let limit = text.ceil_char_boundary((from + BEGINNING + 1).min(text.len()));
    let to = bare_until(text, start.min(limit), in_url, limit);
    (to < limit || limit == text.len()).then(|| without_period(text, from, to))
}

fn without_period(text: &str, from: usize, to: usize) -> usize {
    to - usize::from(text[from..to].ends_with('.'))
}

fn named_values(text: &str, lower: &str, marks: Marks, urls: &Urls, spans: &mut Vec<Span>) {
    for (names, is_sure, least, entropy) in [
        (SURE_NAMES, true, 8, 2.5),
        (&["passphrase"], true, 8, 2.5),
        (&["_pass"], false, 8, 2.5),
        (VAGUE_NAMES, false, 16, 3.5),
        (SESSIONS, false, 16, 3.0),
    ] {
        // A sign or a space is between the name and its value.
        let has_room = |known: &str| text.len() > known.len() + least;
        for known in names
            .iter()
            .filter(|known| marks.has(known) && has_room(known))
        {
            let rule = if names == SESSIONS {
                "cookie"
            } else {
                "named-secret"
            };
            let mut plain = LastRun::default();
            let mut nested: Option<Assigned<'_>> = None;
            let mut done = 0;
            for (at, _) in lower.match_indices(known) {
                let end = at + known.len();
                let name = near(text, end, is_name);
                let rest = &text[end..name];
                let is_session = names == SESSIONS;
                let is_other = match *known {
                    "_pass" => &text[at..name] != "_PASS",
                    "sid" if at > 0 && text.as_bytes()[at - 1].is_ascii_alphanumeric() => true,
                    // An agent's session has a name as well.
                    _ if is_session => {
                        !matches!(&lower[end..name], "" | "id" | "_id" | "-id")
                            || !text[name..].starts_with('=')
                    }
                    _ => false,
                };
                if is_other {
                    continue;
                }
                let begin = at
                    - text.as_bytes()[..at]
                        .iter()
                        .rev()
                        .take(NEAR)
                        .take_while(|b| is_name(**b))
                        .count();
                for (sign, from) in places(text, begin, name) {
                    if from >= done
                        && let Some(inner) = nested.take()
                    {
                        spans.push(inner.span(rule));
                    }
                    let quote = quote_before(text, from);
                    let is_bare = quote.is_none();
                    let in_url = urls.has(from);
                    let to = match quote {
                        Some(q) => Some(quoted_end(text, from, from, q)),
                        None => bare_sample(text, from, in_url, &mut plain),
                    };
                    let value = beginning(text, from, to.unwrap_or(text.len()));
                    if value.len() < least
                        || is_label(value)
                        || is_path(value)
                        || assignment_project(text, from, value)
                    {
                        continue;
                    }
                    let assigned = Assigned {
                        text,
                        begin,
                        name,
                        sign,
                        from,
                        to,
                        in_url,
                    };
                    let is_random = has_digit(value) && Counts::of(value).is_random(entropy);
                    let is_secret = if is_session {
                        (is_random || is_jumbled(value)) && !has_uuid(value)
                    } else {
                        // `--cache-key linux-node-20`
                        let is_one = is_sure || !sign.is_empty() || !is_words(value);
                        (is_random && is_one)
                            || is_jumbled(value)
                            || (is_sure
                                && !goes_on(text, end)
                                && assigned.is_literal(value, is_bare))
                    };
                    if is_secret && (is_session || !is_described(rest)) {
                        if in_url && is_bare && urls.nested(text, begin) {
                            let full = bare_end(text, from, false);
                            spans.push(Span {
                                from,
                                to: without_period(text, from, full),
                                rule,
                                named: true,
                            });
                        }
                        // Hiding the outer expression is not enough. Its arguments
                        // can appear separately, including in an earlier line.
                        // For overlapping long runs only scan the outermost and
                        // innermost values to the end, never every suffix.
                        if from < done && to.is_none() {
                            nested = Some(assigned);
                        } else {
                            let span = assigned.span(rule);
                            done = done.max(span.to);
                            spans.push(span);
                        }
                    }
                }
            }
            if let Some(inner) = nested {
                spans.push(inner.span(rule));
            }
        }
    }
}

/// A project name can itself end in "token:". Only the ID in the project
/// header of an assignment has this grammar. Hooks quote the line feeds.
fn assignment_project(text: &str, from: usize, value: &str) -> bool {
    let Some(id) = value.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    let Some((uuid, number)) = id.split_once(".project.") else {
        return false;
    };
    if uuid.len() != 36
        || !has_uuid(uuid)
        || number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let rest = &text[from + value.len()..];
    let before = &text[..from];
    ["\n", r"\n"].iter().any(|sep| {
        if !rest.starts_with(sep) {
            return false;
        }
        let mut lines = before.rsplit(sep);
        lines
            .next()
            .is_some_and(|line| line.starts_with("Project: "))
            && matches!(lines.next(), Some("Role: worker" | "Role: orchestrator"))
    })
}

/// `secretary` is no name of a secret, and `clientSecretKey` is.
fn goes_on(text: &str, end: usize) -> bool {
    let bytes = text.as_bytes();
    let last = bytes[end - 1];
    bytes.get(end).is_some_and(|next| {
        next.is_ascii_alphabetic() && next.is_ascii_uppercase() == last.is_ascii_uppercase()
    })
}

/// Like `run`, but no further than `NEAR`.
fn near(text: &str, from: usize, is_part: impl Fn(u8) -> bool) -> usize {
    let near = text.as_bytes()[from..].iter().take(NEAR);
    from + near.take_while(|b| is_part(**b)).count()
}

/// The signs after a name, each with the place where a value can begin behind it.
fn places(text: &str, begin: usize, name: usize) -> impl Iterator<Item = (&str, usize)> {
    let is_space = |b: u8| matches!(b, b' ' | b'\t');
    // Bold text has its stars before or behind the colon.
    let is_between = move |b: u8| is_quote(b) || is_space(b) || b == b'*';
    let equals = near(text, name, |b| is_between(b) || b == b']');
    let behind = near(text, equals, |b| matches!(b, b'=' | b':' | b'>'));
    let sign = &text[equals..behind];
    let assigned = (matches!(sign.len(), 1..=3) && equals - name <= 5)
        .then(|| (sign, near(text, behind, is_between)));
    // `--name value`
    let value = near(text, name, |b| is_space(b) || is_quote(b));
    let is_flag = text[begin..].starts_with("--")
        && text[name..].starts_with([' ', '\t'])
        && !text[value..].starts_with(['-', '=', ':']);
    let flag = is_flag.then_some(("", value));
    // `: &'static str = "…"`
    let is_type = |b| is_word(b) || b" &<>':.?|".contains(&b);
    let typed = || {
        let equals = near(text, behind, is_type);
        let after = text[equals..].strip_prefix('=')?;
        let value = near(text, equals + 1, is_space);
        let is_value = text[..equals].ends_with(' ')
            && after[value - equals - 1..].starts_with(['"', '\'', '`']);
        is_value.then_some(("=", value + 1))
    };
    let typed = if sign == ":" { typed() } else { None };
    [assigned, flag, typed].into_iter().flatten()
}

impl Assigned<'_> {
    fn span(&self, rule: &'static str) -> Span {
        Span {
            from: self.from,
            to: self.end(),
            rule,
            named: true,
        }
    }

    fn end(&self) -> usize {
        self.to.unwrap_or_else(|| {
            let to = bare_end(self.text, self.from, self.in_url);
            without_period(self.text, self.from, to)
        })
    }

    /// Whether the value itself stands here, and not a variable, a type or a sentence.
    /// This does not ask if it looks random, so it is only for names that are sure.
    fn is_literal(&self, value: &str, is_bare: bool) -> bool {
        let Self { text, sign, .. } = *self;
        if !is_bare {
            // Prose that quotes code: "It checks the password: `validateLogin`". Without
            // the other quote it is the first word of a sentence.
            let is_code = text[..self.from].ends_with('`')
                && value.bytes().all(is_word)
                && value.contains(|c: char| c == '_' || c.is_ascii_uppercase());
            return !is_code
                && text
                    .as_bytes()
                    .get(self.end())
                    .copied()
                    .is_some_and(is_quote);
        }
        let is_one_word = value.bytes().all(|b| b.is_ascii_lowercase());
        // `current-password`, `auth.password.label` and `dbPassword` name one.
        let lower = value.to_ascii_lowercase();
        let is_name_of_one = SURE_NAMES.iter().any(|name| lower.contains(name)) && !is_one_word;
        if !value.is_ascii() || is_usual(value) || is_variable(value) || is_name_of_one {
            return false;
        }
        if has_mark(value) {
            return true;
        }
        let name = &text[self.begin..self.name];
        let before = &text[..self.begin];
        let is_shell = !name.contains(|c: char| c.is_ascii_lowercase());
        let is_tight = self.from == self.name + sign.len();
        if sign == "=" && is_tight {
            // `user=me password=…`, which are no arguments of a call.
            let follows_field = || {
                let word = before
                    .strip_suffix(' ')
                    .and_then(|b| b.rsplit([' ', '\n']).next());
                word.is_some_and(|word| word.contains('=') && !word.ends_with(','))
            };
            if is_shell || name.starts_with("--") || before.ends_with(['?', '&']) || follows_field()
            {
                return true;
            }
        }
        let has_words = value.split('-').count() >= 3
            && value
                .split('-')
                .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphabetic()));
        if sign.is_empty() {
            return has_words || value.contains(|c: char| c.is_ascii_uppercase());
        }
        // The rest is only for a line of a config.
        let mut line = before.bytes().rev();
        let first = line.find(|b| !matches!(b, b' ' | b'\t' | b'-' | b'*'));
        // Only the first name of a line may read to the end of a rejected bare value.
        let is_line = first.is_none_or(|b| b == b'\n') && {
            let after = text[self.end()..].trim_start_matches([' ', '\t']);
            after.is_empty() || after.starts_with(['\n', '\r', '#'])
        };
        let is_plain = is_one_word && !value.ends_with("ed");
        is_line
            && match sign {
                // "- Password: unchanged" is what somebody says of one.
                ":" => has_words || is_plain,
                "=" => has_words || (is_shell && !value.contains(['.', '_'])),
                _ => false,
            }
    }
}

/// `Cookie: a=…; b=…`, `"set-cookie": ["a=…; Path=/", "b=…"]`, `document.cookie = "a=…"`.
fn cookies(text: &str, lower: &str, spans: &mut Vec<Span>) {
    // A name in a header that was read is not the beginning of another one.
    let mut done = 0;
    for (at, known) in lower.match_indices("cookie") {
        if at < done {
            continue;
        }
        let name = near(text, at + known.len(), is_name);
        if let Some((_, from)) = places(text, name, name).next() {
            let first = near(text, from, |b| {
                is_quote(b) || b.is_ascii_whitespace() || b == b'['
            });
            done = cookie_header(text, first, spans);
        }
    }
}

/// `curl -b 'a=…; b=…'`. Other commands have such a flag too, so it only counts on the line
/// of `curl`, which goes on after a `\`. A `;`, `|` or `&&` begins another command, unless a
/// quote comes after it: then it can be a part of `-H 'Accept: a; b'`.
fn curl_cookies(text: &str, spans: &mut Vec<Span>) {
    let (mut is_line, mut is_curl) = (false, false);
    for (at, b) in text.bytes().enumerate() {
        match b {
            b'c' if text[at..].starts_with("curl") => (is_line, is_curl) = (true, true),
            b'\n' if !text[..at].ends_with('\\') => (is_line, is_curl) = (false, false),
            b';' | b'|' => is_curl = false,
            b'&' if text[at..].starts_with("&&") => is_curl = false,
            b'"' | b'\'' => is_curl = is_line,
            b'-' if is_curl => {
                let rest = &text[at..];
                // A separate argument also works after a joined line or other flags.
                // For attached arguments require a word start, or "-b-b-b..." would
                // scan the same word at every dash.
                let word = text[..at].ends_with([' ', '\t', '\n']);
                let start = if rest.starts_with("-b ")
                    || rest.starts_with("-b\t")
                    || (word && rest.starts_with("-b"))
                {
                    at + 2
                } else if word && rest.starts_with("--cookie=") {
                    at + "--cookie=".len()
                } else if rest.starts_with("--cookie ") || rest.starts_with("--cookie\t") {
                    at + "--cookie".len()
                } else {
                    continue;
                };
                let first = near(text, start, |b| is_quote(b) || matches!(b, b' ' | b'\t'));
                // The cookie ends with its word, which can go on after quotes or with them, as
                // in `'a='b` and `a='b'`. If it ended with the text, each flag would read that.
                let part = match quote_before(text, first) {
                    Some(_) => after_quotes(text, first),
                    None => bare_end(text, first, true),
                };
                let end = bare_end(text, run(text, part, is_quote), true);
                cookie_header(&text[..end], first, spans);
            }
            _ => {}
        }
    }
}

/// Where the quotes are closed that are open at `from`. In `"a \"b\" c"` those inside have
/// more backslashes before them.
fn after_quotes(text: &str, from: usize) -> usize {
    let escapes = |quote: usize| {
        let before = text[..quote].bytes().rev();
        before.take_while(|b| *b == b'\\').count()
    };
    let (quote, open) = (&text[from - 1..from], escapes(from - 1));
    let mut quotes = text[from..].match_indices(quote);
    let close = quotes.find(|(length, _)| escapes(from + length) == open);
    close.map_or(text.len(), |(length, _)| from + length + 1)
}

/// The header says that they are cookies, so a value need not look like a secret. A
/// short one is a setting. Gives how far it has read.
fn cookie_header(text: &str, first: usize, spans: &mut Vec<Span>) -> usize {
    let is_cookie_name = |b: u8| is_word(b) || b"!#$%&*+-.^|~".contains(&b);
    let begins = |at| text[run(text, at, is_cookie_name)..].starts_with('=');
    let (mut at, mut is_cookie) = (first, true);
    if !begins(at) {
        return at;
    }
    loop {
        let sign = run(text, at, |b| {
            !is_quote(b) && !matches!(b, b'=' | b'\n' | b'\r')
        });
        match text.as_bytes().get(sign) {
            Some(b'=') => {
                // A name stands right after a `;` or `,`, or after the last value as in
                // `a=b&c=d`. One after a space is no cookie, unless another header begins.
                let before = &text[at..sign];
                let separated = before.rsplit_once([';', ',']);
                let name = separated.map_or(before, |(_, name)| name.trim_start());
                let is_next = (is_cookie || separated.is_some()) && !name.contains([' ', '\t']);
                is_cookie = is_next || before.to_ascii_lowercase().contains("cookie");
                let from = run(text, sign + 1, is_quote);
                // `a=""; b=c` has nothing in its quotes, and no value begins with a `;`.
                let is_quoted = from > sign + 1 && !text[from..].starts_with(';');
                let quote = quote_before(text, from).filter(|_| is_quoted);
                let to = match quote {
                    Some(quote) => quoted_end(text, from, from, quote),
                    None => bare_end(text, from, true),
                };
                let value = beginning(text, from, to);
                if is_cookie
                    && value.len() >= 8
                    && !COOKIE_ATTRIBUTES.contains(&name.to_ascii_lowercase().as_str())
                    && !is_usual(value)
                    && !is_variable(value)
                    && !is_label(value)
                {
                    spans.push(Span {
                        from,
                        to,
                        rule: "cookie",
                        named: true,
                    });
                }
                at = match quote {
                    Some(quote) => {
                        let close = run(text, to, |b| b != quote as u8 && b != b'\n');
                        run(text, close, |b| b == quote as u8)
                    }
                    None => to,
                };
            }
            // The next of a list of headers, or the end of this one.
            Some(b) if is_quote(*b) => {
                let next = run(text, sign, |b| {
                    is_quote(b) || b.is_ascii_whitespace() || b == b','
                });
                if !text[sign..next].contains(',') || !begins(next) {
                    return sign;
                }
                (at, is_cookie) = (next, true);
            }
            _ => return sign,
        }
    }
}

/// Enough of a value to say what it is.
fn beginning(text: &str, from: usize, to: usize) -> &str {
    &text[from..text.floor_char_boundary(to.min(from + BEGINNING))]
}

pub(super) fn is_usual(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    USUAL.contains(&lower.as_str()) || (lower.starts_with("your") && !has_digit(value))
}

/// `DATABASE_PASSWORD`, which names what holds the secret.
fn is_variable(value: &str) -> bool {
    value.contains('_') && value.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
}

/// `linux-node-20`: each part is a word or a number. A token has both in one part.
fn is_words(value: &str) -> bool {
    value.split(['-', '_', '.']).all(|part| {
        part.bytes().all(|b| b.is_ascii_alphabetic()) || part.bytes().all(|b| b.is_ascii_digit())
    })
}

/// The last word of the name says that the value is about the secret.
fn is_described(rest: &str) -> bool {
    let lower = rest.to_ascii_lowercase();
    let mut words = DESCRIPTIONS.iter().filter(|word| lower.ends_with(*word));
    words.any(|word| {
        let (before, word) = rest.split_at(rest.len() - word.len());
        // `_ID`, `-id` or `KeyID`, and not `VALID`.
        before.bytes().next_back().is_none_or(|b| {
            !b.is_ascii_alphabetic()
                || (b.is_ascii_lowercase() && word.starts_with(|c: char| c.is_ascii_uppercase()))
        })
    })
}

/// Base64 has slashes too, but no other marks, and a long one has all kinds of letters.
fn is_path(value: &str) -> bool {
    let is_base64 = || {
        let has = |is: fn(&u8) -> bool| value.as_bytes().iter().any(is);
        has(u8::is_ascii_digit)
            && has(u8::is_ascii_uppercase)
            && has(u8::is_ascii_lowercase)
            && !value.contains(['.', '-', '_'])
    };
    value.starts_with(['/', '~'])
        || value.contains("://")
        || (value.contains('/') && value.bytes().all(|b| is_name(b) || b == b'/') && !is_base64())
}

/// `P@ssword`: a mark inside a word, which no name in code has.
fn has_mark(value: &str) -> bool {
    let bytes = value.as_bytes();
    let is_inside = |three: &[u8]| {
        three[0].is_ascii_alphanumeric()
            && b"@$^~#!".contains(&three[1])
            && three[2].is_ascii_alphanumeric()
    };
    bytes.windows(3).any(is_inside) && !value.contains(['/', '=', '|'])
}

fn has_uuid(value: &str) -> bool {
    value.as_bytes().windows(36).any(|part| {
        part.iter().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    })
}

pub(super) fn has_digit(value: &str) -> bool {
    value.bytes().any(|b| b.is_ascii_digit())
}

/// Random letters: more capitals than `aNameLikeThis` has, some of them side by side,
/// not in blocks as in `XMLHttpRequest`, and with no other marks than Base64 has. A name
/// in code can still be like that, but `CFDictionaryKeyCallBacks` says that it is one.
fn is_jumbled(value: &str) -> bool {
    let bytes = value.as_bytes();
    let length = bytes.len();
    let count = |is: fn(&u8) -> bool| bytes.iter().filter(|b| is(b)).count();
    let pairs = |is: fn(bool, bool) -> bool| {
        let pairs = bytes.windows(2);
        pairs
            .filter(|two| is(two[0].is_ascii_uppercase(), two[1].is_ascii_uppercase()))
            .count()
    };
    // In a long one, chance has less room.
    let least = if length < 24 {
        length.div_ceil(3)
    } else {
        length / 4
    };
    let is_part = |b: &u8| b.is_ascii_alphanumeric() || b"+/=-".contains(b);
    // Most values have few capitals, so that comes first.
    length >= 16
        && count(u8::is_ascii_uppercase) >= least
        && bytes.iter().all(is_part)
        && count(u8::is_ascii_lowercase) >= length / 5
        && pairs(|one, other| one != other) >= least
        && pairs(|one, other| one && other) >= length / 12
        && Counts::of(value).entropy() >= 3.0
        && {
            let lower = value.to_ascii_lowercase();
            !VAGUE_NAMES.iter().any(|name| lower.contains(name))
        }
}

#[cfg(test)]
mod tests {
    use crate::history::redact::{
        redact,
        tests::{hides, randomish},
    };

    const WORDS: &str = "correct-horse-battery-staple";
    const WORD: &str = "swordfishes";

    /// Like `randomish`, but no digit is in it.
    fn letters(seed: u32, length: usize) -> String {
        let mut text = randomish(seed, length * 2);
        text.retain(|c| c.is_ascii_alphabetic());
        text.truncate(length);
        assert_eq!(text.len(), length);
        text
    }

    #[track_caller]
    fn keeps(texts: &[&str]) {
        for text in texts {
            assert_eq!(redact(text), *text);
        }
    }

    #[test]
    fn a_password_without_a_digit_is_taken_out() {
        for (before, secret, after) in [
            // An environment, a shell and a flag.
            ("PROD_PASSWORD=", WORDS, ""),
            ("PROD_PASSWORD=", WORD, "\nnext"),
            ("PASSWORD = ", WORD, "\nnext"),
            ("export DB_SECRET=", "CorrectHorse", " && run"),
            ("SSH_PASSPHRASE=", WORDS, ""),
            ("login --password=", WORD, " --verbose"),
            ("login --password ", WORDS, " --verbose"),
            ("login --password ", "CorrectHorse", ""),
            ("login --password '", WORD, "'"),
            ("Set `DB_PASSWORD=", WORD, "` first."),
            ("Set DB_PASSWORD=", WORD, "."),
            // Configs.
            ("password: ", WORDS, "\nuser: me"),
            ("password: ", WORD, " # prod\nuser: me"),
            ("db:\n  password: ", WORD, " \n  user: me"),
            ("- DB_PASSWORD: ", WORD, ""),
            ("password = ", WORDS, ""),
            ("host=db user=me password=", "CorrectHorse", " port=1"),
            ("{\"password\": \"", WORD, "\"}"),
            ("{\\\"password\\\":\\\"", WORD, "\\\"}"),
            ("{\"clientSecret\":\"", WORDS, "\"}"),
            ("password: ", "P@sswordy", ""),
            ("password: ", "P#ssword!", "\n"),
            ("https://x.test/?a=b&access_token=", WORD, "&c=d"),
            // Code.
            ("const password = '", WORD, "';"),
            ("connect(user=\"me\", password=\"", WORD, "\")"),
            ("const API_KEY: &str = \"", WORDS, "\";"),
            ("const API_KEY: &'static str = \"", WORD, "\";"),
            ("const password: string = \"", WORD, "\";"),
            // Markdown.
            ("**Password:** ", WORDS, ""),
            ("**Password:** ", WORD, ""),
            ("**Password**: `", WORD, "`"),
        ] {
            hides(before, secret, after);
        }
    }

    #[test]
    fn a_random_value_without_a_digit_is_taken_out() {
        for seed in 1..20 {
            let secret = letters(seed, 32);
            hides("API_KEY=", &secret, "\nnext");
            hides("api_key: ", &secret, "");
            hides("token: \"", &secret, "\"");
            hides("cli --token ", &secret, "");
            hides("curl -H 'Authorization: Bearer ", &secret, "'");
            hides("Bearer ", &secret, "");
        }
    }

    #[test]
    fn a_flag_a_type_and_bold_text_still_mark_a_value() {
        for secret in [randomish(5, 32), randomish(6, 2_000)] {
            hides("const API_KEY: &str = \"", &secret, "\";");
            hides("const secret: string = '", &secret, "';");
            hides("**Password:** ", &secret, "");
            hides("**API_KEY**: ", &secret, "");
            hides("login --password ", &secret, "");
            hides("cli --token ", &secret, " --verbose");
        }
        for secret in [
            "9f8e7d6c-5b4a-3210-fedc-ba9876543210",
            "tok_a1b2c3d4e5f6g7h8",
            "a1b2c3d4.e5f6g7h8",
            "a1b2c3d4-e5f6g7h8-i9j0",
        ] {
            hides("cli --token ", secret, " --verbose");
            hides("cli --key '", secret, "'");
        }
        hides("SMTP_PASS=", "sw0rdfishes", "");
        // Base64 has slashes, and is no path.
        let secret = format!("{}/K7/{}", randomish(8, 13), randomish(9, 20));
        hides("cli --secret-key ", &secret, "");
        hides("JSESSIONID=", &secret, "");
    }

    #[test]
    fn a_value_is_taken_out_to_its_end() {
        for (before, secret, after) in [
            ("password: ", "Tr0ub4dor&3xyz", ""),
            ("password: ", "Ab12Cd34&3xyz", ""),
            ("password: ", "Ab12Cd34&xyz=1", ""),
            ("PASSWORD=", "Ab12Cd34&x:yz&z=1", " next"),
            ("Authorization: Bearer ", "0a1b2c3d4e5f6789&xyz=1", "'"),
            ("Is it so? password: ", "Ab12Cd34&xyz=1", ""),
            ("password: ", "Ab12c&3xyz99", "\nnext"),
            ("password: ", "AbCdEfGh&3xyz", ""),
            ("PASSWORD=", "Ab12,Cd34;3x)y}z]4", " next"),
            ("PASSWORD=", "swordfish&xyz", ""),
            ("password: ", "Ab12Cd34é3xyz", ""),
            ("password: \"", "Ab12Cd34'3x`yz", "\""),
            ("password: \"", "Ab12Cd34\\\"3xyz\\\\4", "\""),
            ("{\\\"password\\\": \\\"", "Ab12Cd34'3xyz", "\\\"}"),
            ("password: \"", "Ab12(Cd34", "\""),
            ("password: ", "$2a$10$AbCdEfGhIjKl", ""),
            ("Authorization: Bearer ", "swordfish&3xyz", "'"),
            ("Bearer ", "0a1b2c3d4e5f6789!@3xyz", " next"),
            ("postgres://user:", "Ab12Cd34/3xyz", "@db.test/x"),
            // And no further.
            (
                "https://x.test/?token=",
                "a1B2c3d4e5F6g7H8",
                "&page=2&user=me",
            ),
            ("GET /login?password=", "Ab12Cd34", "&page=2 HTTP/1.1"),
            ("/login?a&password=", "Ab12Cd34", "&page=2"),
            ("{password: ", "Ab12Cd34", ", user: me}"),
            ("connect(password=", "Ab12Cd34", ");"),
            ("<password>", "Ab12Cd34", "</password>"),
            ("PASSWORD=", "Ab12Cd34", "; run"),
        ] {
            hides(before, secret, after);
        }
        let twice = redact("password: Ab12Cd34&3xyz\nIt was Ab12Cd34&3xyz.");
        assert!(!twice.contains("3xyz"), "{twice}");
    }

    #[test]
    fn a_public_sounding_name_does_not_exempt_a_key() {
        let build = "build-a81b4c5d6e7f80912233445566778899aabbccdd";
        let uuid = "9f8e7d6c-5b4a-3210-fedc-ba9876543210";
        for value in [build, &build[6..], uuid, &randomish(4, 40)] {
            for name in [
                "cache key",
                "Cache-Key",
                "cache_keys",
                "cacheKey",
                "prompt_cache_key",
                "S3_OBJECT_KEY",
                "s3ObjectKey",
                "partitionKey",
                "foreign_key",
                "Idempotency-Key",
                "public key",
                "PUBLIC_KEY",
                "key",
                "deploy key",
                "encryption_key",
                "republic key",
                "unpublicKey",
                "public_key_token",
                "publicSecretKey",
                "private_key",
                "cache_api_key",
                // Azure has its access keys under these names.
                "Primary Key",
                "primaryKey",
                "PRIMARY_KEY",
                "secondaryKey",
            ] {
                hides(&format!("{name}: "), value, "");
                hides(&format!("{{\"{name}\": \""), value, "\"}");
            }
        }
    }

    #[test]
    fn a_password_of_letters_is_taken_out_everywhere_but_not_inside_words() {
        const GONE: &str = "[REDACTED:named-secret]";
        assert_eq!(
            redact("PASSWORD=swordfish\nLog in with swordfish, not swordfishes."),
            format!("PASSWORD={GONE}\nLog in with {GONE}, not swordfishes.")
        );
        // A line break in quoted JSON is a letter before it.
        let quoted = redact("PASSWORD=swordfish\n{\"out\":\"\\nswordfish\\n\"}");
        assert_eq!(
            quoted,
            format!("PASSWORD={GONE}\n{{\"out\":\"\\n{GONE}\\n\"}}")
        );
        assert!(!redact("PASSWORD=!swordfish\nfoo!swordfish").contains("swordfish"));
    }

    #[test]
    fn a_secret_that_is_repeated_leaves_room_for_the_others() {
        let (one, other) = (randomish(8, 32), randomish(9, 32));
        let many = format!("SECRET={one}\n").repeat(super::super::MOST);
        let out = redact(&format!("{many}SECRET={other}\nIt was {other}."));
        assert!(!out.contains(&other));
    }

    #[test]
    fn the_values_of_a_cookie_header_are_taken_out_and_the_rest_of_it_stays() {
        let (one, two) = (randomish(3, 32), letters(4, 24));
        const GONE: &str = "[REDACTED:cookie]";
        for form in [
            "Cookie: sid=1; theme=dark; other=2\nAccept: */*",
            "> cookie: sid=1; other=2",
            "(Cookie: sid=1)",
            "Set-Cookie: sid=1; Path=/; Domain=example.test; HttpOnly; SameSite=Strict",
            "Set-Cookie: sid=1; Expires=Wed, 30 Dec 2026 10:00:00 GMT; Secure\nnext: line",
            "Set-Cookie: sid=1; Path=/, other=2; Max-Age=31536000",
            "Set-Cookie: sid=1; HttpOnly, other=2; HttpOnly",
            "curl -H 'Cookie: sid=1; other=2' https://x.test/a",
            "curl 'https://x.test/a' -b 'sid=1; other=2' --compressed",
            "curl --cookie \"sid=1\" https://x.test/a",
            "curl -b sid=1 https://x.test/a; NAME=ordinary-value",
            "curl 'https://x.test/a' \\\n  -H 'Accept: a; b' \\\n  -b 'sid=1; other=2' \\\n  -L",
            "curl https://x.test/?a=b&c=d -H \"Accept: a|b\" --cookie \"other=2\"",
            "{\"run\": \"curl -H \\\"Accept: a; b\\\" -b \\\"sid=1; other=2\\\" x.test\"}",
            "curl https://x.test/a; curl -b 'sid=1; other=2' https://x.test/b",
            "curl -b 'sid=1', NAME=ordinary-value",
            "curl -b \"a=\\\"b\\\"; other=2\" https://x.test/a",
            "curl -b 'a=\"b' https://x.test/a; curl -b 'other=2' https://x.test/b",
            "{\"Cookie\": \"sid=1; other=2\", \"Accept\": \"text/html\"}",
            "{\\\"set-cookie\\\":[\\\"sid=1; Path=/\\\",\\\"other=2; Path=/\\\"]}",
            "{\n  \"set-cookie\": [\n    \"sid=1; Path=/\",\n    \"other=2; Path=/\"\n  ]\n}",
            "'set-cookie': ['sid=1; Path=/', 'other=2; Secure']",
            "document.cookie = \"sid=1; path=/\";",
            "Cookie: sid=\"1\"; other=2",
            "Cookie: a=\"foo;bar\"; other=2",
            "Cookie: a=\"\"; other=2",
            "Cookie: a=foo bar; other=2",
            "Cookie: a=foo bar=baz, other=2",
            "Cookie: a=b&other=2; user[id]=2",
            "Cookie: a=user[id]=2",
            "Cookie: a=b Set-Cookie: other=2; sid=1",
            "Cookie: __Host-sid=1; connect.sid=2",
        ] {
            let filled = |one: &str, two: &str| {
                form.replace("sid=1", &format!("sid={one}"))
                    .replace("=\"1\"", &format!("=\"{one}\""))
                    .replace("=2", &format!("={two}"))
            };
            assert_eq!(redact(&filled(&one, &two)), filled(GONE, GONE));
            assert_eq!(redact(&filled(GONE, GONE)), filled(GONE, GONE));
        }
        // The header says that it is one, whatever it looks like.
        for secret in [
            WORD,
            "%7Bswordfishes",
            "$2a$10$AbCdEfGhIjKlMn",
            "YourRealCookieVal998877",
            "550e8400-e29b-41d4-a716-446655440000",
        ] {
            hides("Cookie: sid=", secret, "; Path=/");
            // The word goes on after its quotes.
            hides("curl -b 'sid='", secret, " https://x.test/a");
            hides("curl -b 'sid='\"", secret, "\" https://x.test/a");
            hides("curl -b sid='", secret, "' https://x.test/a");
        }
        let again = format!("Cookie: sid={one}\nThe session was {one}.");
        assert!(!redact(&again).contains(&one));
    }

    #[test]
    fn a_session_cookie_is_taken_out_without_its_header() {
        let secret = randomish(6, 32);
        for name in [
            "session",
            "sessionid",
            "JSESSIONID",
            "PHPSESSID",
            "connect.sid",
            "_app_session",
            "__Host-sid",
        ] {
            hides(&format!("It sent {name}="), &secret, " back");
            hides(&format!("{name}="), &letters(7, 32), "; Path=/");
        }
    }

    #[test]
    fn any_value_of_an_authorization_header_is_taken_out() {
        for header in [
            "Authorization: Bearer ",
            "Authorization:\tBearer ",
            "authorization: token ",
            "{\"Authorization\": \"Basic ",
        ] {
            hides(header, WORDS, "\n");
            hides(header, WORD, "\"");
        }
    }

    #[test]
    fn ambiguous_examples_can_be_credentials() {
        for (before, value, after) in [
            (
                "fn encrypt(keys: ",
                "&FixsliceKeys128",
                ", blocks: &BatchBlocks)",
            ),
            ("Cookie: session=", "${SESSION}", ""),
            ("API_KEY=", "${API_KEY_2}", ""),
            ("http://localhost:", "4873/", "@types/node"),
            ("secret: \"", "DATABASE_PASSWORD", "\""),
            ("password: \"", "current-password", "\""),
            ("password = \"", "db_password", "\""),
            ("password: \"", "auth.password.label", "\""),
            ("\"password\": \"", "Contraseña", "\""),
            ("\"password\": \"", "Required", "\""),
            ("PASSWORD=\"", "$DB_PASSWORD", "\""),
            ("password: \"", "<your-password>", "\""),
            ("Authorization: Bearer ", "YOUR_ACCESS_TOKEN", ""),
            ("Authorization: Basic ", "authentication", ""),
        ] {
            hides(before, value, after);
        }
    }

    #[test]
    fn code_about_secrets_stays_as_it_is() {
        keeps(&[
            "password = getPassword()",
            "password = newPassword;",
            "password = credential\n",
            "const password = user.password;",
            "this.password = this.#password;",
            "password: user?.password,",
            "connect(user=user, password=password)",
            "connect(password=db_password, port=1)",
            "connect(password=userpass + suffix)",
            "client(\n    password=credential\n)",
            "client(\n    password=settings.password\n)",
            "password: string;",
            "password: SecretString,",
            "    api_key: SecretStr\n    name: str",
            "accessToken: string | undefined;",
            "secret: string|null",
            "password: SecureString?",
            "password: Option<SecretString>,",
            "password: secrecy::SecretString,",
            "password: NonEmptyString!",
            "key: Option<PayloadU16<NonEmpty>>,",
            "let key = Key::<XChaCha20Poly1305>::generate();",
            "let pkey = LcPtr::<EVP_PKEY>::parse(bytes, EVP_PKEY_X25519)?;",
            "pub const TOKEN_KEY: DISPID_InkCollectorEvent = 5;",
            "key_call_backs: *const CFDictionaryKeyCallBacks,",
            "keyCallBacks: CFDictionaryKeyCallBacks,",
            "fn login(user: &str, password: &str) -> Result<Session>",
            "if password == other_password {",
            "password !== confirmation",
            "const { password, accessToken } = credentials;",
            "apiKey: process.env.ANTHROPIC_API_KEY,",
            "api_key_env: \"ANTHROPIC_API_KEY\"",
            "const SECRET_PREFIX = \"sk_live_\";",
            "secretKeyID = \"my-secret-key-name\"",
            "secretStoreARN = \"arn:aws:secretsmanager\"",
            "passwordFieldURL = \"example.com\"",
            "secretary = \"janesmith\"",
            "const RENDER_PASS: &str = \"geometry\";",
            "BUILD_PASS=production TEST_PASS=succeeded",
            "password: ${{ secrets.DEPLOY_PASSWORD }}",
            "PASSWORD=$(pass show db)",
            "API_KEY=your-api-key-here",
            "PASSWORD=<your password>",
            "PASSWORD=changeme",
            "PASSWORD_FILE=/run/secrets/db",
            "login --password-file /run/secrets/db1 --verbose",
            "PRIVATE_KEY=~/.ssh/deploy",
            "private_key: ./certs/server.pem",
            "secretName: my-app-tls-cert",
            "passwordField = \"password-input\"",
            "<input type=\"password\" name=\"password\" autocomplete=\"current-password\">",
            "tool --cache-key build-linux-stable-release-2",
            "aws s3api get-object --key backup-2026-12-30.tar.gz",
            "cmd --primary-key \"user-account-identifier\"",
            "cli --token \"next_token_of_the_stream\"",
            "The --password argument is read once.",
            "Authorization: Bearer <token>",
            "The bearer authentication-scheme needs a header.",
            "It hashes the password: `validateLogin` does the rest.",
            "It reads the secret: `load_from_disk`, then `client_secret`.",
        ]);
    }

    #[test]
    fn code_about_cookies_and_sessions_stays_as_it_is() {
        keeps(&[
            "Set-Cookie: name=value; Path=/",
            "Cookie: theme=dark; lang=en-US",
            "let cookie = format!(\"ono_session={token}; HttpOnly; Path=/\");",
            "Cookie: the browser sends it with each request.",
            "const cookie = parseCookie(request.headers.cookie);",
            "cookie = read(); other=something",
            "cookies: true",
            "cookie: Cookie;",
            "git checkout -b fix/redactor-gaps",
            "rg -b 'timeout=30000000' config.ini",
            "The word curl appeared earlier.\nLater: rg -b 'timeout=30000000' config.ini",
            "The word \"curl\" isn't new.\nLater: rg -b 'timeout=30000000' config.ini",
            "curl https://x.test/a && grep -b \"version=1.2.3-beta\" Cargo.toml",
            "curl 'https://x.test/a' | rg -b 'timeout=30000000'",
            "curl \"$URL\"; tool --cookie 'theme=dark-and-blue'",
            "Cookie: theme=dark  https://example.com/?redirect=dashboard",
            "Cookie: theme=dark  https://example.com/?a=b&redirect=dashboard",
            "Cookie: theme=dark (see https://example.com/?redirect=dashboard)",
            "Cookie: theme=dark and then x=ordinary_value",
            "Cookie: theme=dark && NAME=ordinary-value",
            "Set-Cookie: theme=dark; Path=/   user=alice_smith",
            "curl -b cookies.txt https://x.test/a",
            "curl -b \"$JAR\"; NAME=ordinary-value-here",
            "claude --session-id=550e8400-e29b-41d4-a716-446655440000",
            "session=block:550e8400-e29b-41d4-a716-446655440000",
            "session=/Users/me/projects/2026/notes",
            "session = sessions.get(sessionId)",
            "const session=await openSession(id);",
            "inside=0a1b2c3d4e5f60718293a4b5c6d7e8f901234567",
        ]);
    }

    #[test]
    fn prose_configs_and_ids_stay_as_they_are() {
        keeps(&[
            "Password: incorrect",
            "- Password: unchanged",
            "- Secret: rotated",
            "password: nullable\nsecret: internal\n",
            "The password: whoever has it can log in.",
            "The password: one-time-use codes expire.",
            "Check password: end-to-end encrypted.",
            "The secret: user-provided values are never kept.",
            "Tests: first_pass: optimizer, tests_passed: everything",
            "\"password\": \"Enter your password\"",
            "\"password\": \"At least 8 characters\"",
            "name: correct-horse-battery-staple",
            "image: registry.test/team/app-server-main",
            "monkey: some-long-ordinary-value",
            "cache-key: build-linux-stable-release",
            "key: getUserNameByIdentifier",
            "keyboard: \"XMLHttpRequestURLs\"",
            "token: next_token_of_the_stream",
            "commit 0a1b2c3d4e5f60718293a4b5c6d7e8f901234567",
            "f060f79 ci: give the agy-start drive its own shard",
            "id: 550e8400-e29b-41d4-a716-446655440000",
            "crates/ono-harnesses/src/history/redact.rs:42",
            "/Users/me/.config/ono/tokens.json",
        ]);
    }
}
