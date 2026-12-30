//! Takes secrets out of a text before it leaves the machine. The shapes are those of
//! `recall`'s redactor, which has gitleaks' rules: tokens that give themselves away, and
//! values that a name such as `api_key` stands before. It is a net and no proof.

use std::collections::HashSet;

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
    "privatekey",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "accesskey",
    "access_token",
    "accesstoken",
    "auth_token",
    "authtoken",
    "passphrase",
    PASS,
];
/// `SMTP_PASS`. In small letters, or with more behind it, it is about something else.
const PASS: &str = "_pass";
/// After these it has to look like nothing else.
const VAGUE_NAMES: &[&str] = &["token", "credential", "creds", "auth", "key"];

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
/// What stands after such a name and is no secret, or one that everybody knows. The
/// rest of the text may need the word.
const USUAL: &[&str] = &[
    "anything",
    "change-me",
    "change_me",
    "changeme",
    "credentials",
    "disabled",
    "incorrect",
    "keychain",
    "localhost",
    "optional",
    "passphrase",
    "password",
    "passwords",
    "placeholder",
    "plaintext",
    "postgres",
    "postgresql",
    "required",
    "something",
    "undefined",
    "username",
    "whatever",
];

/// What a cookie has beside its value.
const COOKIE_ATTRIBUTES: &[&str] = &[
    "domain", "expires", "max-age", "path", "priority", "samesite", "version",
];
/// Cookies with these at the end of their names are a login.
const SESSION_COOKIES: &[&str] = &[
    "session",
    "sessionid",
    "session_id",
    "session-id",
    "sessid",
    "sid",
];

#[derive(Debug, Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
    rule: &'static str,
    /// Only its surroundings gave it away, so it has to be looked for elsewhere too.
    named: bool,
}

/// How many different secrets are also taken out where nothing else marks them.
const MOST_ECHOES: usize = 256;

pub(super) fn redact(text: &str) -> String {
    let mut spans = vec![];
    private_keys(text, &mut spans);
    tokens(text, &mut spans);
    json_web_tokens(text, &mut spans);
    url_passwords(text, &mut spans);
    authorizations(text, &mut spans);
    named_values(text, &mut spans);
    cookies(text, &mut spans);
    session_cookies(text, &mut spans);
    let mut seen = HashSet::new();
    let named = spans.iter().filter(|s| s.named);
    let named: Vec<_> = named
        .filter(|s| seen.insert(&text[s.from..s.to]))
        .copied()
        .collect();
    for span in named.into_iter().take(MOST_ECHOES) {
        let secret = &text[span.from..span.to];
        if is_usual(secret) {
            continue;
        }
        // One of letters alone can also be a part of other words.
        let is_whole = !has_digit(secret);
        let found = text.match_indices(secret).map(|(from, _)| Span {
            from,
            to: from + secret.len(),
            ..span
        });
        spans.extend(found.filter(|found| {
            !is_whole || (begins_word(text, found.from) && ends_word(text, found.to))
        }));
    }
    spans.sort_by_key(|span| (span.from, std::cmp::Reverse(span.to)));

    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for span in spans {
        if span.from >= done {
            out.push_str(&text[done..span.from]);
            out.push_str("[REDACTED:");
            out.push_str(span.rule);
            out.push(']');
        }
        done = done.max(span.to);
    }
    out.push_str(&text[done..]);
    out
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}
/// Where the run of these bytes ends. They are all ASCII, so it is between characters.
fn run(text: &str, from: usize, is_part: impl Fn(u8) -> bool) -> usize {
    let rest = &text.as_bytes()[from..];
    from + rest.iter().position(|b| !is_part(*b)).unwrap_or(rest.len())
}
fn begins_word(text: &str, at: usize) -> bool {
    at == 0 || !is_word(text.as_bytes()[at - 1])
}

fn ends_word(text: &str, at: usize) -> bool {
    text.as_bytes().get(at).is_none_or(|b| !is_word(*b))
}
fn is_quote(byte: u8) -> bool {
    matches!(byte, b'"' | b'\'' | b'`' | b'\\')
}

fn tokens(text: &str, spans: &mut Vec<Span>) {
    for token in TOKENS {
        for start in token.starts {
            for (from, _) in text.match_indices(start) {
                if token.alone && !begins_word(text, from) {
                    continue;
                }
                let begin = from + start.len();
                let also = token.also.as_bytes();
                let to = run(text, begin, |b| {
                    b.is_ascii_alphanumeric() || also.contains(&b)
                });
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
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    for (from, _) in text.match_indices(BEGIN) {
        let label = from + BEGIN.len();
        let to = run(text, label, |b| {
            b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' '
        });
        if !text[label..to].contains("PRIVATE KEY") {
            continue;
        }
        // A key that was cut off is still one.
        let close = text[to..].find(END).map(|at| to + at + END.len());
        let to = close.map_or(text.len(), |at| {
            text[at..]
                .find("-----")
                .map_or(text.len(), |end| at + end + 5)
        });
        spans.push(Span {
            from,
            to,
            rule: "private-key",
            named: false,
        });
    }
}

fn json_web_tokens(text: &str, spans: &mut Vec<Span>) {
    let part = |from| run(text, from, |b| is_word(b) || b == b'-');
    for (from, _) in text.match_indices("eyJ") {
        let header = part(from);
        if header - from < 12 || !text[header..].starts_with('.') {
            continue;
        }
        let claims = part(header + 1);
        if claims - header <= 10 {
            continue;
        }
        let to = run(text, claims, |b| is_word(b) || b == b'-' || b == b'.');
        spans.push(Span {
            from,
            to,
            rule: "jwt",
            named: false,
        });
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
        let Some((user, password)) = login.split_once(':') else {
            continue;
        };
        if password.is_empty() || is_placeholder(password) {
            continue;
        }
        let from = begin + user.len() + 1;
        spans.push(Span {
            from,
            to: from + password.len(),
            rule: "url-password",
            named: password.len() >= 8,
        });
    }
}

fn authorizations(text: &str, spans: &mut Vec<Span>) {
    let lower = text.to_ascii_lowercase();
    for scheme in ["bearer ", "basic "] {
        for (at, _) in lower.match_indices(scheme) {
            if !begins_word(text, at) {
                continue;
            }
            let from = at + scheme.len();
            let to = run(text, from, |b| is_word(b) || b"-.~+/=".contains(&b));
            let value = &text[from..to];
            let looks_random = value.len() >= 16 && (is_random(value, 3.0) || is_jumbled(value));
            let is_secret = looks_random
                || (value.len() >= 8
                    && !is_usual(value)
                    && !is_variable(value)
                    && follows_authorization(&lower[..at]));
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

/// `lower` ends with the header's name and what is between it and its value.
fn follows_authorization(lower: &str) -> bool {
    let name = lower.trim_end_matches(['"', '\'', '`', '\\', ' ']);
    name.strip_suffix(':').is_some_and(|name| {
        name.trim_end_matches(['"', '\'', '`', '\\', ' '])
            .ends_with("authorization")
    })
}

/// `api_key = "…"`, `"clientSecret": "…"`, `PASSWORD=…` and the like.
fn named_values(text: &str, spans: &mut Vec<Span>) {
    let lower = text.to_ascii_lowercase();
    let mut look = |names: &[&str], is_sure: bool, least: usize, entropy: f64| {
        for name in names {
            for (at, _) in lower.match_indices(name) {
                let end = at + name.len();
                let is_pass = text[at..end] == *"_PASS" && ends_word(text, end);
                if *name == PASS && !is_pass {
                    continue;
                }
                let Some(found) = assigned(text, at, end) else {
                    continue;
                };
                let value = &text[found.from..found.to];
                if value.len() < least || is_placeholder(value) {
                    continue;
                }
                let is_secret = if found.sign == Sign::Space {
                    !found.is_described(text, end)
                        && !is_path(value)
                        && (is_random(value, entropy) || found.is_literal(text))
                } else {
                    is_random(value, entropy)
                        || is_jumbled(value)
                        || (is_sure && !found.is_described(text, end) && found.is_literal(text))
                };
                if is_secret {
                    spans.push(Span {
                        from: found.from,
                        to: found.to,
                        rule: "named-secret",
                        named: true,
                    });
                }
            }
        }
    };
    look(SURE_NAMES, true, 8, 2.5);
    look(VAGUE_NAMES, false, 16, 3.5);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// `NAME=value`, with nothing around the sign.
    Tight,
    Colon,
    Other,
    /// `--name value`
    Space,
}

/// A value and the name that it is assigned to.
struct Assigned {
    /// Of the whole name: `PROD_PASSWORD_2` and not only `PASSWORD`.
    begin: usize,
    name: usize,
    sign: Sign,
    from: usize,
    to: usize,
    is_quoted: bool,
}

/// How far a name is followed back, and a type to the value behind it.
const NEAR: usize = 64;

fn is_name_part(byte: u8) -> bool {
    is_word(byte) || byte == b'-' || byte == b'.'
}

/// The value that is assigned to a name with a known part from `at` to `end`.
fn assigned(text: &str, at: usize, end: usize) -> Option<Assigned> {
    let bytes = text.as_bytes();
    let before = bytes[..at].iter().rev().take(NEAR);
    let begin = at - before.take_while(|b| is_name_part(**b)).count();
    let name = run(text, end, is_name_part);
    let is_between = |b| is_quote(b) || matches!(b, b' ' | b'\t');
    // Bold text has its stars before or behind the colon.
    let equals = run(text, name, |b| is_between(b) || matches!(b, b']' | b'*'));
    let value = run(text, equals, |b| matches!(b, b'=' | b':' | b'>'));
    let is_flag = text[begin..].starts_with("--");
    let sign = match &text[equals..value] {
        "" if is_flag && equals > name && bytes.get(value) != Some(&b'-') => Sign::Space,
        "" => return None,
        "=" if equals == name && bytes.get(value) != Some(&b' ') => Sign::Tight,
        ":" => Sign::Colon,
        _ => Sign::Other,
    };
    if value - equals > 3 || equals - name > 5 {
        return None;
    }
    let after = match sign {
        Sign::Colon => behind_type(text, value).unwrap_or(value),
        Sign::Space => name,
        Sign::Tight | Sign::Other => value,
    };
    let after = if text[after..].starts_with("**") {
        after + 2
    } else {
        after
    };
    let from = run(text, after, is_between);
    let is_quoted = from > after && is_quote(bytes[from - 1]);
    let to = run(text, from, |b| {
        b.is_ascii_graphic()
            && !is_quote(b)
            && (is_quoted || !matches!(b, b',' | b';' | b')' | b'}' | b']' | b'<' | b'>' | b'&'))
    });
    // The end of a sentence. What is as short as a password can be stays whole.
    let is_stop = !is_quoted && to > from + 8 && bytes[to - 1] == b'.';
    Some(Assigned {
        begin,
        name,
        sign,
        from,
        to: to - usize::from(is_stop),
        is_quoted,
    })
}

/// `: &'static str = "…"`: where the value begins, if a type is between.
fn behind_type(text: &str, colon: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let near = &bytes[colon..bytes.len().min(colon + NEAR)];
    let length = near.iter().position(|b| {
        !is_word(*b)
            && !matches!(
                b,
                b' ' | b'&' | b'<' | b'>' | b'\'' | b':' | b'.' | b'?' | b'|'
            )
    })?;
    let has_type = near[..length].iter().any(|b| is_word(*b));
    let quote = run(text, colon + length + 1, |b| b == b' ');
    let is_value =
        near[..=length].ends_with(b" =") && bytes.get(quote).is_some_and(|b| is_quote(*b));
    (has_type && is_value).then_some(quote)
}

impl Assigned {
    /// The last word of the name says that the value is about the secret.
    fn is_described(&self, text: &str, known: usize) -> bool {
        let rest = &text[known..self.name];
        let word = rest.rsplit(['_', '-', '.']).next().unwrap_or(rest);
        let hump = word.rfind(|c: char| c.is_ascii_uppercase());
        let word = match hump {
            Some(at) if word.contains(|c: char| c.is_ascii_lowercase()) => &word[at..],
            _ => word,
        };
        DESCRIPTIONS.contains(&word.to_ascii_lowercase().as_str())
    }

    /// Whether the value itself stands here, and not a variable, a type or a sentence.
    /// Only for names that are sure: this does not ask if it looks random.
    fn is_literal(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        let value = &text[self.from..self.to];
        let is_about = names_a_secret(value);
        if is_path(value) || is_usual(value) || is_variable(value) {
            return false;
        }
        // `settings.password`, also as the key of a text that is shown.
        if is_about && value.contains('.') && value.bytes().all(is_name_part) {
            return false;
        }
        let next = bytes.get(self.to).copied();
        if self.is_quoted {
            // Prose that quotes code: "It checks the password: `validateLogin`".
            let is_code = bytes[self.from - 1] == b'`' && (is_about || is_name_in_code(value));
            // Without the other quote it is the first word of a sentence.
            return !is_code && next.is_some_and(is_quote);
        }
        if self.sign == Sign::Tight {
            let name = &text[self.begin..self.name];
            let is_shouted = !name.contains(|c: char| c.is_ascii_lowercase());
            let is_in_url = self.begin > 0 && matches!(bytes[self.begin - 1], b'?' | b'&');
            if is_shouted || is_in_url || name.starts_with("--") {
                return true;
            }
        }
        if has_shape_of_password(value) {
            return true;
        }
        let is_plain = value.bytes().all(|b| b.is_ascii_lowercase());
        if !is_plain || is_about {
            return false;
        }
        match self.sign {
            // Not an argument of a call.
            Sign::Tight => !matches!(next, Some(b',' | b')')),
            // A line of a config. `Password: unchanged` is what somebody says of one.
            Sign::Colon => {
                let is_first = || {
                    let before = text[..self.begin].bytes().rev();
                    before
                        .take_while(|b| *b != b'\n')
                        .all(|b| matches!(b, b' ' | b'\t' | b'-'))
                };
                let is_last = next.is_none_or(|b| matches!(b, b'\n' | b'\r'));
                is_last && !value.ends_with("ed") && is_first()
            }
            Sign::Other | Sign::Space => false,
        }
    }
}

/// `Cookie: a=…; b=…`, `Set-Cookie: a=…; Path=/`, `document.cookie = "a=…"`, and what
/// `curl` has for them.
fn cookies(text: &str, spans: &mut Vec<Span>) {
    let bytes = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    // A name in a header that was read is not the beginning of another one.
    let mut done = 0;
    for (at, name) in lower.match_indices("cookie") {
        if at < done {
            continue;
        }
        if let Some(found) = assigned(text, at, at + name.len()) {
            let first = run(text, found.from, |b| {
                is_quote(b) || matches!(b, b'[' | b' ')
            });
            done = cookie_pairs(text, first, spans);
        }
    }
    done = 0;
    for (at, flag) in text.match_indices("-b ") {
        if at >= done && (at == 0 || bytes[at - 1].is_ascii_whitespace()) {
            let first = run(text, at + flag.len(), |b| is_quote(b) || b == b' ');
            done = cookie_pairs(text, first, spans);
        }
    }
}

/// The header says that they are cookies, so a value need not look like a secret. A
/// short one is a setting. Gives where they end.
fn cookie_pairs(text: &str, mut at: usize, spans: &mut Vec<Span>) -> usize {
    let bytes = text.as_bytes();
    loop {
        let name = run(text, at, |b| is_word(b) || b"!#$%&*+-.^|~".contains(&b));
        if name == at {
            return at;
        }
        let label = text[at..name].to_ascii_lowercase();
        let mut end = name;
        if bytes.get(name) == Some(&b'=') {
            if COOKIE_ATTRIBUTES.contains(&label.as_str()) {
                // A date has spaces and a comma.
                end = run(text, name, |b| {
                    !is_quote(b) && !matches!(b, b';' | b'\n' | b'\r')
                });
            } else {
                let from = run(text, name + 1, is_quote);
                let to = cookie_end(text, from);
                let value = &text[from..to];
                if value.len() >= 8 && !is_no_cookie(value) {
                    spans.push(Span {
                        from,
                        to,
                        rule: "cookie",
                        named: is_random(value, 3.0) || is_jumbled(value),
                    });
                }
                end = if from > name + 1 {
                    run(text, to, is_quote)
                } else {
                    to
                };
            }
        }
        let next = run(text, end, |b| {
            is_quote(b) || matches!(b, b' ' | b';' | b',')
        });
        let between = &text[end..next];
        let goes_on = if between.bytes().any(is_quote) {
            // The next of a list of headers. After a `;` it is another command.
            between.contains(',') && !between.contains(';')
        } else {
            between.contains(';')
        };
        if !goes_on {
            return end;
        }
        at = next;
    }
}

/// `sessionid=…` where no header stands before it. A session of an agent has a UUID,
/// and that is no secret.
fn session_cookies(text: &str, spans: &mut Vec<Span>) {
    let bytes = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    for name in SESSION_COOKIES {
        let mut done = 0;
        for (at, _) in lower.match_indices(name) {
            let sign = at + name.len();
            let is_inside = *name == "sid" && at > 0 && bytes[at - 1].is_ascii_alphanumeric();
            if at < done || is_inside || bytes.get(sign) != Some(&b'=') {
                continue;
            }
            let from = run(text, sign + 1, is_quote);
            let to = run(&text[..cookie_end(text, from)], from, |b| {
                !matches!(b, b'&' | b',' | b')')
            });
            let value = &text[from..to];
            if is_path(value) {
                // Its query can have one.
                continue;
            }
            done = to;
            if value.len() >= 16
                && !is_no_cookie(value)
                && (is_random(value, 3.0) || is_jumbled(value))
                && !has_uuid(value)
            {
                spans.push(Span {
                    from,
                    to,
                    rule: "cookie",
                    named: true,
                });
            }
        }
    }
}

/// A comma is only its end if nothing comes right after it.
fn cookie_end(text: &str, from: usize) -> usize {
    let is_part = |b: u8| b.is_ascii_graphic() && !is_quote(b) && b != b';';
    let bytes = text.as_bytes();
    let mut to = from;
    loop {
        to = run(text, to, |b| is_part(b) && b != b',');
        let next = bytes.get(to + 1).copied();
        if bytes.get(to) != Some(&b',') || !next.is_some_and(is_part) {
            return to;
        }
        to += 1;
    }
}

fn is_no_cookie(value: &str) -> bool {
    let bytes = value.as_bytes();
    // `%7B` begins an encoded value and no template.
    let is_encoded =
        bytes.len() > 2 && bytes[0] == b'%' && bytes[1..3].iter().all(u8::is_ascii_hexdigit);
    (is_placeholder(value) && !is_encoded) || is_usual(value) || is_variable(value)
}

fn has_uuid(value: &str) -> bool {
    value.as_bytes().windows(36).any(|part| {
        part.iter().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
    })
}

/// It says where the secret is, and is not the secret.
fn is_placeholder(value: &str) -> bool {
    value.starts_with(['$', '{', '<', '%', '[', '('])
        || value.contains(['(', '{', '['])
        || value
            .bytes()
            .all(|b| matches!(b, b'*' | b'x' | b'X' | b'.'))
}

fn is_usual(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("your") || USUAL.contains(&lower.as_str())
}

/// `DATABASE_PASSWORD`, which names what holds the secret.
fn is_variable(value: &str) -> bool {
    value.contains('_') && value.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
}

/// `validateLogin`, `next_login` or `Session`.
fn is_name_in_code(value: &str) -> bool {
    value.bytes().all(is_word) && value.contains(|c: char| c == '_' || c.is_ascii_uppercase())
}

fn names_a_secret(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    SURE_NAMES.iter().any(|name| lower.contains(name))
}

fn is_path(value: &str) -> bool {
    ["/", "./", "../", "~/"]
        .iter()
        .any(|start| value.starts_with(start))
        || value.contains("://")
        || (value.contains('/') && value.bytes().all(|b| is_name_part(b) || b == b'/'))
}

/// No name in code has this shape: `correct-horse-battery-staple`, `P@ssword`.
fn has_shape_of_password(value: &str) -> bool {
    let value = value.trim_start_matches(['@', '!', ':', '#']);
    let value = value.trim_end_matches(['!', '?', '.', ':']);
    let has_mark = value.contains(['@', '$', '^', '~']) && !value.contains(['/', '=', '|']);
    let is_word = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphabetic());
    has_mark || (value.split('-').count() >= 3 && value.split('-').all(is_word))
}

fn has_digit(value: &str) -> bool {
    value.bytes().any(|b| b.is_ascii_digit())
}

fn is_random(value: &str, least: f64) -> bool {
    has_digit(value) && entropy(value) >= least
}

/// Random letters: more capitals than `aNameLikeThis` has, some of them side by side,
/// and not in blocks as in `XMLHttpRequest`.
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
    length >= 16
        && count(u8::is_ascii_uppercase) >= least
        && count(u8::is_ascii_lowercase) >= length / 5
        && pairs(|one, other| one != other) >= least
        && pairs(|one, other| one && other) >= length / 12
        && entropy(value) >= 3.0
}

/// Shannon's, in bits for each byte.
fn entropy(value: &str) -> f64 {
    let mut counts = [0_u32; 256];
    for byte in value.bytes() {
        counts[usize::from(byte)] += 1;
    }
    let length = value.len() as f64;
    let parts = counts.iter().filter(|count| **count > 0);
    parts
        .map(|count| f64::from(*count) / length)
        .map(|share| -share * share.log2())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks random and is always the same. No secret stands in this file as a whole, or
    /// a scan of the repository would find it.
    fn randomish(seed: u32, length: usize) -> String {
        const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            char::from(LETTERS[(x >> 16) as usize % LETTERS.len()])
        };
        (0..length).map(|_| next()).collect()
    }

    #[track_caller]
    fn hides(before: &str, secret: &str, after: &str) {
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
            "API_KEY=${API_KEY_2}",
            "See https://example.test/a:b@c and git@github.com:ono/x1.git",
            "a commit 0a1b2c3d4e5f60718293a4b5c6d7e8f901234567",
            "task-based risk-free sk-short AKIA",
            "ключ: значение, 鍵: 値",
            "",
        ] {
            assert_eq!(redact(text), text);
        }
    }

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
        const WORDS: &str = "correct-horse-battery-staple";
        const WORD: &str = "swordfishes";
        for (before, secret, after) in [
            // An environment, a shell and a flag.
            ("PROD_PASSWORD=", WORDS, ""),
            ("PROD_PASSWORD=", WORD, "\nnext"),
            ("export DB_SECRET=", "CorrectHorse", " && run"),
            ("SSH_PASSPHRASE=", WORDS, ""),
            ("SMTP_PASS=", WORD, ""),
            ("SMTP_PASS=", "sw0rdfishes", ""),
            ("login --password=", WORD, " --verbose"),
            ("login --password ", WORDS, " --verbose"),
            ("login --password '", WORD, "'"),
            ("Set `DB_PASSWORD=", WORD, "` first."),
            ("Set DB_PASSWORD=", WORD, "."),
            // Configs.
            ("password: ", WORDS, "\nuser: me"),
            ("db:\n  password: ", WORD, "\n  user: me"),
            ("- DB_PASSWORD: ", WORD, ""),
            ("password = ", WORDS, ""),
            ("host=db user=me password=", WORD, " port=1"),
            ("{\"password\": \"", WORD, "\"}"),
            ("{\\\"password\\\":\\\"", WORD, "\\\"}"),
            ("{\"clientSecret\":\"", WORDS, "\"}"),
            ("password: ", "P@sswordy", ""),
            ("https://x.test/?a=b&access_token=", WORD, "&c=d"),
            // Code.
            ("const password = '", WORD, "';"),
            ("connect(user=\"me\", password=\"", WORD, "\")"),
            ("const API_KEY: &str = \"", WORDS, "\";"),
            ("const API_KEY: &'static str = \"", WORD, "\";"),
            ("const password: string = \"", WORD, "\";"),
            // Markdown.
            ("**Password:** ", WORDS, ""),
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
            hides("curl -H 'Authorization: Bearer ", &secret, "'");
            hides("Bearer ", &secret, "");
        }
        hides(
            "Authorization: Bearer ",
            "correct-horse-battery-staple",
            "\n",
        );
    }

    #[test]
    fn a_typed_or_bold_name_still_marks_its_value() {
        let secret = randomish(5, 32);
        hides("const API_KEY: &str = \"", &secret, "\";");
        hides("const secret: string = '", &secret, "';");
        hides("**Password:** ", &secret, "");
        hides("**API_KEY**: ", &secret, "");
        hides("login --password ", &secret, "");
    }

    #[test]
    fn the_first_and_last_marks_of_a_short_password_count() {
        for secret in ["*ab12cde", "ab12cde.", "**ab12cdef"] {
            assert!(!redact(&format!("PASSWORD={secret}")).contains("ab12cde"));
        }
        hides("Bearer ", "your-0a1b2c3d4e5f6789", "");
    }

    #[test]
    fn a_password_of_letters_is_taken_out_everywhere_but_not_inside_words() {
        assert_eq!(
            redact("PASSWORD=swordfish\nLog in with swordfish, not swordfishes."),
            "PASSWORD=[REDACTED:named-secret]\n\
             Log in with [REDACTED:named-secret], not swordfishes."
        );
        // Everybody's default password is also a word that the text needs.
        assert_eq!(
            redact("postgres://postgres:postgres@localhost/x runs postgres"),
            "postgres://postgres:[REDACTED:url-password]@localhost/x runs postgres"
        );
    }

    #[test]
    fn a_secret_that_is_repeated_leaves_room_for_the_others() {
        let (one, other) = (randomish(8, 32), randomish(9, 32));
        let many = format!("SECRET={one}\n").repeat(MOST_ECHOES);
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
            "Set-Cookie: sid=1; Path=/; Domain=example.test; HttpOnly; SameSite=Strict",
            "Set-Cookie: sid=1; Expires=Wed, 30 Dec 2026 10:00:00 GMT; Secure\nnext: line",
            "curl -H 'Cookie: sid=1; other=2' https://x.test/a",
            "curl 'https://x.test/a' -b 'sid=1; other=2' --compressed",
            "curl --cookie \"sid=1\" https://x.test/a",
            "{\"Cookie\": \"sid=1; other=2\", \"Accept\": \"text/html\"}",
            "{\\\"set-cookie\\\":[\\\"sid=1; Path=/\\\",\\\"other=2; Path=/\\\"]}",
            "'set-cookie': ['sid=1; Path=/', 'other=2; Secure']",
            "document.cookie = \"sid=1; path=/\";",
            "Cookie: sid=\"1\"; other=2",
            "Cookie: __Host-sid=1; connect.sid=2",
            "Cookie: sid=%7B1; other=s%3A2",
        ] {
            let filled = |one: &str, two: &str| {
                form.replace("=1", &format!("={one}"))
                    .replace("=\"1\"", &format!("=\"{one}\""))
                    .replace("%7B1", &format!("%7B{one}"))
                    .replace("=2", &format!("={two}"))
                    .replace("%3A2", &format!("%3A{two}"))
            };
            let out = redact(&filled(&one, &two));
            let hidden = filled(GONE, GONE)
                .replace("%7B[", "[")
                .replace("s%3A[", "[");
            assert_eq!(out, hidden);
        }
        // The header says that it is one, whatever it looks like.
        hides("Cookie: sid=", "swordfishes", "; a=b");
        hides("Cookie: sid=", "550e8400-e29b-41d4-a716-446655440000", "");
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
    fn code_about_secrets_stays_as_it_is() {
        keeps(&[
            "password = getPassword()",
            "password = newPassword;",
            "const password = user.password;",
            "this.password = this.#password;",
            "password: user?.password,",
            "connect(user=user, password=password)",
            "connect(password=db_password, port=1)",
            "client(\n    password=settings.password\n)",
            "password: string;",
            "password: SecretString,",
            "    api_key: SecretStr\n    name: str",
            "accessToken: string | undefined;",
            "secret: string|null",
            "password: SecureString?",
            "password: Option<SecretString>,",
            "password: secrecy::SecretString,",
            "fn login(user: &str, password: &str) -> Result<Session>",
            "if password == other_password {",
            "password !== confirmation",
            "const { password, accessToken } = credentials;",
            "apiKey: process.env.ANTHROPIC_API_KEY,",
            "api_key_env: \"ANTHROPIC_API_KEY\"",
            "secret: \"DATABASE_PASSWORD\"",
            "password: ${{ secrets.DEPLOY_PASSWORD }}",
            "PASSWORD=$(pass show db)",
            "PASSWORD=\"$DB_PASSWORD\"",
            "API_KEY=your-api-key-here",
            "PASSWORD=<your password>",
            "PASSWORD=changeme",
            "PASSWORD_FILE=/run/secrets/db",
            "PRIVATE_KEY=~/.ssh/deploy",
            "private_key: ./certs/server.pem",
            "secretName: my-app-tls-cert",
            "passwordField = \"password-input\"",
            "password: \"auth.password.label\"",
            "<input type=\"password\" name=\"password\" autocomplete=\"current-password\">",
            "Authorization: Bearer <token>",
            "Authorization: Bearer YOUR_ACCESS_TOKEN",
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
            "Cookie: session=${SESSION}",
            "let cookie = format!(\"ono_session={token}; HttpOnly; Path=/\");",
            "Cookie: the browser sends it with each request.",
            "const cookie = parseCookie(request.headers.cookie);",
            "cookies: true",
            "cookie: Cookie;",
            "git checkout -b fix/redactor-gaps",
            "curl -b cookies.txt https://x.test/a",
            "curl -b \"$JAR\"; NAME=ordinary-value-here",
            "claude --session-id=550e8400-e29b-41d4-a716-446655440000",
            "session=block:550e8400-e29b-41d4-a716-446655440000",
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
            "The password: whoever has it can log in.",
            "The secret: user-provided values are never kept.",
            "Tests: first_pass: optimizer, tests_passed: everything",
            "\"password\": \"Enter your password\"",
            "\"password\": \"Required\"",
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
