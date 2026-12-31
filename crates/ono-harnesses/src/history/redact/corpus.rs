//! An invented corpus shared with drive/baselines.mjs. Keep the order stable.
//! Text exercises agents_history. Pairs exercise both directions of a session
//! (a JSON string before the line that gives it a name).
use serde_json::json;

#[derive(Debug)]
pub enum Input {
    Text(String),
    Lines([String; 2]),
}

pub fn corpus() -> Vec<Input> {
    let mut cases = Vec::new();
    let mut pair = |key: &str, value: &str, echo: &str| {
        cases.push(Input::Lines([
            json!({"text": format!("echo {echo} here")}).to_string(),
            json!({key: value, "next": 3}).to_string(),
        ]));
    };
    for value in [
        "$horse battery",
        "%horse battery",
        "$ключ от дома",
        "a(horse battery)",
        "a[ключ от дома]",
        "get(Tr0ub4dor&1\nline2)",
        "k[9M2p4Q8w1](x2)",
        "a1B2c3d4\t[e5F6g7H8]",
        "k(9M2p4Q8w1a2B3c4D5)",
        "a1B2c3d4\"e5F6g7H8",
        "lookup(session_id_42,\"user\")",
        "items[0].getValue(42)",
        "[a1B2c3d4]x[e5F6g7H8]",
        "a1B2c3d4e5F6g7H8",
        "horse battery staple",
    ] {
        for key in [
            "password",
            "token",
            "Authorization",
            "access-key",
            "cacheKey",
        ] {
            pair(key, value, value);
        }
        for scheme in ["Bearer ", "CustomScheme\t"] {
            pair("Authorization", &format!("{scheme}{value}"), value);
        }
    }
    for key in ["password", "credential", "auth", "key", "passphrase"] {
        for (open, close) in [("(", ")"), ("[", "]"), ("{", "}"), ("<", ">")] {
            for head in ["a", "get", "items[0].read", "$", "%"] {
                let value = format!("{head}{open}a1B2c3d4e5F6g7H8{close}");
                pair(key, &value, &value);
            }
        }
    }
    for prefix in ["", "Bearer ", "CustomScheme\t"] {
        let echo = "k[9M2p4Q8w1](x2)";
        for tail in [" and more", "\nabc", "\"escaped"] {
            pair("Authorization", &format!("{prefix}{echo}{tail}"), echo);
        }
    }
    pair(
        "text",
        "postgres://[REDACTED:named-secret]:a1B2/c3d4@db.test",
        "a1B2/c3d4",
    );
    pair(
        "text",
        "[REDACTED:named-secret]: a1B2c3d4e5F6g7H8",
        "a1B2c3d4e5F6g7H8",
    );
    // A wider match must not forget a shorter repeated credential.
    for (before, value, suffix) in [
        ("Authorization: Basic ", "r4Nd0m12", "&other=thing"),
        ("Authorization: Basic ", "a1B2c3d4!yz=1234.", "&other=thing"),
        (
            "password=$base?password=",
            "a1B2c3d4]f6Yx!(hello)",
            "&end=abc",
        ),
        ("password=$base?password=", "secretalpha", "&end=abc"),
        (
            "postgres://[REDACTED:named-secret]:",
            "ab1234:5678/xyz",
            "@db.test",
        ),
        ("Cookie: id=", "k[9M2p4Q8w1](x2)", "#; Secure"),
        ("curl -b 'id=", "k[9M2p4Q8w1](x2)", "(hello)'"),
        ("SESSION=", "g7H8i9J0k1L2m3N4", "&other=thing"),
        ("key=", "t7R8i9O0p1ëu2Y3t4R5", "&other=thing"),
        ("password=", "a1B2c3d4]f6Yx!", "&other=thing"),
        ("password=$base?password=", "swordfishes", "&end=abc"),
        (
            "password=$base?password=",
            "a1B2c3d4&foo=bar",
            ";field=next",
        ),
        (
            "postgres://[REDACTED:named-secret]:",
            "g7H8i9J0k1L2",
            "@db.test",
        ),
    ] {
        cases.push(Input::Text(format!(
            "{before}{value}{suffix}\necho {value}"
        )));
    }
    // Group URLs by component width so many cases share each frozen
    // interval. The order and the bytes depend on the inputs alone.
    for json_line in [false, true] {
        for scheme in ["http", "https", "postgres", "redis", "smtp"] {
            for split in ["?", "#", "/", "/x/", "/@"] {
                for users in [["agent", "ab.cd"], ["localhost", "127.0.0.1"]] {
                    for user in users {
                        for port in ["1", "080", "2026", "65535", "65536"] {
                            let body = &"a1B2c3d4e5F6g7H8"[..18 - port.len() - split.len()];
                            let value = format!("{port}{split}{body}");
                            let url = format!("{scheme}://{user}:{value}@db.test/x");
                            cases.push(if json_line {
                                Input::Lines([
                                    json!({"text":value}).to_string(),
                                    json!({"text":url}).to_string(),
                                ])
                            } else {
                                Input::Text(format!("{url}\\necho {value}"))
                            });
                        }
                    }
                }
            }
        }
    }
    for text in [
        "postgres://alice.smith:2026/MyS3cr3tP4ss@db.test/x",
        "https://user:2026?MyS3cr3tP4ss@api.test/x",
        "https://git.test:8443#commit@main",
        "http://[::1]:8080/api/users/alice@example.test",
        "http://registry:8080/path/@scope/package",
        "password: $horse battery",
        "Authorization: Bearer k[9M2p4Q8w1](x2)",
        "Cookie: session=k[9M2p4Q8w1](x2)",
        "password=get(password=a1B2c3d4) after",
        "key=lookup(key=a1B2c3d4e5F6g7H8) after",
        "password=get(password=a1B2c3d4(x)e5F6g7H8) after",
        "password=env[password=a1B2c3d4] after",
        "password=abc(x=12345678) password=xyz(12345678)",
        "password: a1B2c3d4&foo=bar echo a1B2c3d4",
    ] {
        cases.push(Input::Text(text.to_owned()));
    }
    for value in [
        "k[9M2p4Q8w1](x2)".into(),
        "env[AUTH_TOKEN_12345]".into(),
        "abc(x=a1B2c3d4)".into(),
        "a1B2c3d4&suffix=42".into(),
        "a1B2c3d4e5F6g7H8".into(),
        "qwerty-2026/abc".into(),
        "x1Qy8FZc8pJ5Vt7Nm44B".into(),
        "a1B2c3d4/x@x".into(),
        format!("abc(x={})", "a1B2c3d4e5F6g7H8".repeat(10)),
    ] {
        for (before, after) in [
            ("password=", ""),
            ("password=get(password=", ") after"),
            ("password=$base?password=", "&page=2"),
            ("password=\"", "\""),
            ("Authorization: Bearer ", ""),
            ("postgres://user:", "@db.test/x"),
            ("Cookie: id=", "; Path=/"),
            ("curl -b 'sid=", "'"),
            ("cache key: ", ""),
            ("publicKey=", ""),
            ("[REDACTED:named-secret]: ", ""),
            ("key=", ""),
            ("api-key: ", ""),
            ("token=", ""),
            ("secret: ", ""),
        ] {
            cases.push(Input::Text(format!("{before}{value}{after}\necho {value}")));
        }
    }
    // agents_history also receives JSON as plain text, with the backslashes
    // still in it. Replay that API independently of decoded session strings.
    let raw: Vec<_> = cases
        .iter()
        .filter_map(|input| match input {
            Input::Lines([_, named]) => Some(Input::Text(named.clone())),
            Input::Text(_) => None,
        })
        .collect();
    cases.extend(raw);
    // A label need not teach the whole session its suffix. Main still
    // covers a stand-alone copy of it in the very same text.
    for rule in ["named-secret", "url-password", "authorization"] {
        cases.push(Input::Text(format!(
            "https://[REDACTED:{rule}]@db.test/x echo {rule}]"
        )));
    }
    cases
}
