//! The redactor as it was in f060f79, word for word. Only its table of tokens is not
//! repeated, since it is still the same, and it says where the secrets are instead of
//! writing the text without them. What it took out has to stay out, so the tests compare
//! with it. It is slow, and has to stay as it is.

use super::TOKENS;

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
];
/// After these it has to look like nothing else.
const VAGUE_NAMES: &[&str] = &["token", "credential", "creds", "auth", "key", "passphrase"];

#[derive(Debug, Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
    /// Only its surroundings gave it away, so it has to be looked for elsewhere too.
    named: bool,
}

/// How many secrets are also taken out where nothing else marks them.
const MOST_ECHOES: usize = 256;

pub(super) fn hidden(text: &str) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    private_keys(text, &mut spans);
    tokens(text, &mut spans);
    json_web_tokens(text, &mut spans);
    url_passwords(text, &mut spans);
    authorizations(text, &mut spans);
    named_values(text, &mut spans);
    let named: Vec<_> = spans.iter().filter(|s| s.named).copied().collect();
    for span in named.into_iter().take(MOST_ECHOES) {
        let secret = &text[span.from..span.to];
        spans.extend(text.match_indices(secret).map(|(from, _)| Span {
            from,
            to: from + secret.len(),
            ..span
        }));
    }
    spans.iter().map(|span| (span.from, span.to)).collect()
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
            if to - from >= 16 && is_random(&text[from..to], 3.0) {
                spans.push(Span {
                    from,
                    to,
                    named: true,
                });
            }
        }
    }
}

/// `api_key = "…"`, `"clientSecret": "…"`, `PASSWORD=…` and the like.
fn named_values(text: &str, spans: &mut Vec<Span>) {
    let lower = text.to_ascii_lowercase();
    let mut look = |names: &[&str], least: usize, entropy: f64| {
        for name in names {
            for (at, _) in lower.match_indices(name) {
                let Some((from, to)) = value_after(text, at + name.len()) else {
                    continue;
                };
                let value = &text[from..to];
                if value.len() >= least && !is_placeholder(value) && is_random(value, entropy) {
                    spans.push(Span {
                        from,
                        to,
                        named: true,
                    });
                }
            }
        }
    };
    look(SURE_NAMES, 8, 2.5);
    look(VAGUE_NAMES, 16, 3.5);
}

/// The value that is assigned to a name whose last known part ends here.
fn value_after(text: &str, name: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let is_quote = |b: u8| matches!(b, b'"' | b'\'' | b'`' | b'\\');
    let name = run(text, name, |b| is_word(b) || b == b'-' || b == b'.');
    let sign = run(text, name, |b| {
        is_quote(b) || matches!(b, b' ' | b'\t' | b']')
    });
    let value = run(text, sign, |b| matches!(b, b'=' | b':' | b'>'));
    if value == sign || value - sign > 3 || sign - name > 5 {
        return None;
    }
    let from = run(text, value, |b| is_quote(b) || matches!(b, b' ' | b'\t'));
    let is_quoted = from > value && is_quote(bytes[from - 1]);
    let to = run(text, from, |b| {
        b.is_ascii_graphic()
            && !is_quote(b)
            && (is_quoted || !matches!(b, b',' | b';' | b')' | b'}' | b']' | b'<' | b'>' | b'&'))
    });
    Some((from, to))
}

/// It says where the secret is, and is not the secret.
fn is_placeholder(value: &str) -> bool {
    value.starts_with(['$', '{', '<', '%', '[', '('])
        || value.contains(['(', '{', '['])
        || value
            .bytes()
            .all(|b| matches!(b, b'*' | b'x' | b'X' | b'.'))
}

fn is_random(value: &str, least: f64) -> bool {
    value.bytes().any(|b| b.is_ascii_digit()) && entropy(value) >= least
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
