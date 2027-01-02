//! What one session has named as secret, in all of its lines. No secret here is a real one.
use ono_harnesses::{
    assignment_text,
    event::{Assignment, Role},
    history::redact::Secrets,
};
use serde_json::{Value, json};
use std::borrow::Cow;

const WORDS: &str = "correct-horse-battery-staple";

/// Gathers all of them first, as `recalld` has to.
fn lines(lines: &[String]) -> Vec<String> {
    let mut secrets = Secrets::new();
    for line in lines {
        secrets.gather_line(line);
    }
    let lines = lines.iter().map(|line| secrets.redact_line(line));
    lines.map(Cow::into_owned).collect()
}

fn line(value: Value) -> String {
    lines(&[value.to_string()]).remove(0)
}

/// The rest of the field, its neighbours and the repeat must all be right.
#[track_caller]
fn hides_and_remembers(name: &str, before: &str, value: &str, after: &str, rule: &str) {
    let named = |v| json!({name: format!("{before}{v}{after}"), "next": 3}).to_string();
    let echo = |v| json!({"text": format!("earlier {v} here")}).to_string();
    let label = format!("[REDACTED:{rule}]");
    assert_eq!(
        lines(&[echo(value), named(value)]),
        [echo(&label), named(&label)],
        "{name} {before}{value:?}{after}"
    );
}

#[test]
fn calls_and_lookups_in_credential_fields_are_hidden() {
    for value in [
        "getUserKey(1234567890)",
        "getPassword(2026)",
        "env[AUTH_TOKEN_12345]",
        "lookup(session_id_42)",
        "items[0].getValue(42)",
        "fn(a1,b2,c3,d4,e5)",
        "lookup(env[AUTH_TOKEN_12345])",
        "${AUTH_TOKEN_12345}",
    ] {
        for name in ["key", "token", "auth", "credential", "creds", "password"] {
            hides_and_remembers(name, "", value, "", "named-secret");
        }
    }
}

#[test]
fn a_quote_inside_a_call_does_not_end_the_credential_field() {
    for name in ["key", "password", "auth", "token"] {
        for value in [
            r#"lookup(session_id_42,"user")"#,
            r#"settings["AUTH_TOKEN_12345"]"#,
        ] {
            hides_and_remembers(name, "", value, "", "named-secret");
        }
    }
    let token = "a1B2c3d4e5F6g7H8";
    let input = json!({"password": format!("get(password=\"{token}\")")});
    let output = lines(&[input.to_string(), json!({"text":token}).to_string()]);
    assert!(output.iter().all(|line| !line.contains(token)));
}

#[test]
fn two_pairs_of_brackets_do_not_enclose_one_placeholder() {
    for value in [
        "[a1B2c3d4]x[e5F6g7H8]",
        "(Tr0ub4dor)+(12345)",
        "{a1B2c3d4}!{e5F6g7H8}",
        "letters(x=a1B2c3d4",
    ] {
        hides_and_remembers("password", "", value, "", "named-secret");
        hides_and_remembers("text", "postgres://u:", value, "@db.test/x", "url-password");
        hides_and_remembers("text", "Cookie: id=", value, "; Path=/", "cookie");
    }
}

#[test]
fn a_secret_nested_in_a_lookup_is_also_hidden_on_its_own() {
    for (before, after) in [
        ("password=get(password=", ") after"),
        ("password=env[password=", "] after"),
        ("password=get{password=", "} after"),
        ("key=lookup(key=", ") after"),
        ("key=lookup(key=get(key=", ")) after"),
    ] {
        for value in [
            "a1B2c3d4e5F6g7H8".to_owned(),
            "a1B2c3d4(x)e5F6g7H8".to_owned(),
            "a1B2c3d4e5F6g7H8".repeat(20),
            "a1B2c3d4(x)e5F6g7H8".repeat(20),
        ] {
            let nested = json!({"text": format!("{before}{value}{after}")});
            let echo = json!({"text": value});
            let out = lines(&[nested.to_string(), echo.to_string()]);
            assert!(
                !out[0].contains(&value) && out[0].contains(" after"),
                "{before}"
            );
            assert_eq!(
                out[1],
                json!({"text":"[REDACTED:named-secret]"}).to_string(),
                "{before}"
            );
        }
    }
}

#[test]
fn a_variable_in_a_url_cannot_clear_an_inner_password() {
    let input = json!({"text":"password=$base?password=a1B2c3d4&page=2"});
    let out = lines(&[input.to_string(), json!({"text":"a1B2c3d4"}).to_string()]);
    assert!(out.iter().all(|s| !s.contains("a1B2c3d4")));
}

#[test]
fn an_apparent_port_and_path_can_be_a_url_password() {
    for url in [
        "http://localhost:8080/api/users/alice@example.test",
        "http://127.0.0.1:3000/v1/accounts/bob@test.test",
        "https://git.test:8443/org/repo/commit@main",
        "https://LOCALHOST:8080/users/alice@example.test",
        "http://[::1]:8080/api/users/alice@example.test",
        "http://[::1]/api/users/alice@example.test",
        "http://registry:8080/path/@scope/package",
        "https://git.test:8443?user=alice@example.test",
        "https://git.test:8443#commit@main",
    ] {
        let (scheme, rest) = url.split_once("://").unwrap();
        let (user, rest) = rest.split_once(':').unwrap();
        let (value, host) = rest.rsplit_once('@').unwrap();
        hides_and_remembers(
            "text",
            &format!("{scheme}://{user}:"),
            value,
            &format!("@{host}"),
            "url-password",
        );
        assert!(!Secrets::new().redact_text(url).contains(value));
    }
}

#[test]
fn numeric_parts_and_a_trailing_slash_can_belong_to_a_url_password() {
    hides_and_remembers(
        "text",
        "https://user:",
        "2026/MyS3cr3tP4ss",
        "@db.test/x",
        "url-password",
    );
    for value in ["8080/MyS3cr3tP4ss/", "2026/a1B2/c3d4", "70000/a1B2c3d4/"] {
        hides_and_remembers(
            "text",
            "postgres://user:",
            value,
            "@db.test/x",
            "url-password",
        );
    }
}

#[test]
fn raw_authorization_uses_the_decoded_token_even_without_a_scheme() {
    for value in [
        "a1B2c3d4\"e5F6g7H8",
        "a1B2c3d4e5\nf6G7h8J9k0",
        "a1B2c3d4\te5F6g7H8",
        "a1B2c3d4\\e5F6g7H8",
        "a1B2c3d4e5F6g7H8\"i9J0",
    ] {
        for name in ["Authorization", "proxy-AUTHORIZATION"] {
            hides_and_remembers(name, "", value, "", "named-secret");
        }
    }
}

#[test]
fn a_custom_scheme_names_just_its_credential() {
    for scheme in ["CustomScheme ", "Other-Scheme ", "OAuth  "] {
        for value in [
            "a1B2c3d4\"e5F6g7H8",
            "a1B2c3d4e5\nf6G7h8J9k0",
            "a1B2c3d4e5F6g7H8",
        ] {
            hides_and_remembers("Authorization", scheme, value, "", "authorization");
        }
    }
    hides_and_remembers(
        "Authorization",
        "CustomScheme ",
        "getUserKey(1234567890)",
        "",
        "authorization",
    );
}

#[test]
fn a_tab_can_separate_a_scheme_or_belong_to_a_raw_credential() {
    let value = "env[AUTH_TOKEN_12345]";
    hides_and_remembers("Authorization", "Bearer\t", value, "", "authorization");
    let raw = format!("Other-Scheme\t{value}");
    let out = lines(&[
        json!({"Authorization":raw}).to_string(),
        json!({"text":value}).to_string(),
        json!({"text":raw}).to_string(),
    ]);
    assert_eq!(
        out[0],
        json!({"Authorization":"[REDACTED:named-secret]"}).to_string()
    );
    assert_eq!(
        out[1],
        json!({"text":"[REDACTED:authorization]"}).to_string()
    );
    assert_eq!(
        out[2],
        json!({"text":"[REDACTED:named-secret]"}).to_string()
    );
}

#[test]
fn brackets_inside_a_credential_are_not_placeholders() {
    for value in [
        "Tr0ub4dor(1)",
        "k9M2p4[x]Q8w1",
        "p@ss{1}word99",
        "a1B2c3[4]",
        "a(12)b3c4",
        "a1B2c3d[4",
        "sword[fishes]Again",
        "h!gh{value}Word",
    ] {
        hides_and_remembers("api_key", "", value, "", "named-secret");
        hides_and_remembers("text", "postgres://u:", value, "@db.test/x", "url-password");
        hides_and_remembers("text", "PASSWORD=\"", value, "\"", "named-secret");
        hides_and_remembers("text", "PASSWORD=", value, "", "named-secret");
    }
    for value in [
        "<your-password>",
        "${DB_PASSWORD}",
        "{{secret}}",
        "getPassword()",
        "lookup(key)",
        "getPassword(2)",
        "env[DB_PASSWORD]",
    ] {
        assert_eq!(
            line(json!({"password":value})),
            json!({"password":"[REDACTED:named-secret]"}).to_string()
        );
    }
}

#[test]
fn a_decoded_string_has_its_own_end() {
    for value in [
        "a1B2c3d4\"e5F6g7H8",
        "a1B2c3d4e5\nf6G7h8J9k0",
        "a1B2c3d4\\e5F6g7H8",
        "a1B2c3d4\té5F6g7H8",
        "a1B2c3d4'e5F6g7H8",
        "AwBRrKmN\"eQRxYcUvLZmP",
    ] {
        for name in ["token", "key", "credential", "auth", "creds"] {
            hides_and_remembers(name, "", value, "", "named-secret");
        }
    }
    let raw = r#" {"to\u006ben":"a1B2c3d4\u0022e5F6g7H8", "n":1.0e0}"#;
    assert_eq!(
        Secrets::new().redact_line(raw),
        r#" {"to\u006ben":"[REDACTED:named-secret]", "n":1.0e0}"#
    );
}

#[test]
fn authorization_keeps_its_scheme_and_hides_the_entire_credential() {
    for value in [
        "a1B2c3d4\"e5F6g7H8",
        "a1B\n2c3d4e5",
        "a1B2c3d4\txyz",
        "a1B2c3d4\\tail",
        "a1B2c3d4;tail",
    ] {
        for scheme in ["Bearer ", "basic\t", "Token  ", "ApiKey "] {
            hides_and_remembers("Proxy-Authorization", scheme, value, "", "authorization");
        }
    }
}

#[test]
fn hyphenated_names_are_as_specific_as_underscored_names() {
    for name in [
        "X-Auth-Token",
        "access-token",
        "x-access-key",
        "private-key",
    ] {
        hides_and_remembers(name, "", "horse battery", "", "named-secret");
        hides_and_remembers(name, "", "a1B2c3d4", "", "named-secret");
        for before in [format!("{name}: "), format!("cli --{name} ")] {
            hides_and_remembers("text", &before, "a1B2c3d4", "", "named-secret");
        }
    }
}

#[test]
fn a_plural_names_the_strings_of_a_list() {
    for name in ["passwords", "API_KEYS", "access-tokens", "passphrases"] {
        assert_eq!(
            line(json!({name: ["horse battery", ["horse battery"]]})),
            json!({name: ["[REDACTED:named-secret]", ["[REDACTED:named-secret]"]]}).to_string()
        );
    }
}

#[test]
fn the_value_of_a_cookie_has_the_same_limits_as_a_password() {
    for (name, before, after) in [
        ("text", "Cookie: sid=", "; Path=/"),
        ("Set-Cookie", "id=", "; Secure"),
        ("text", "curl --cookie 'id=", "'"),
    ] {
        hides_and_remembers(name, before, WORDS, after, "cookie");
    }
    let other = format!("a{WORDS}b swordfishes");
    let mut secrets = Secrets::new();
    secrets.gather_text(&format!("Cookie: id={WORDS}; next=swordfishes"));
    assert_eq!(secrets.redact_text(&other), other);
}

#[test]
fn a_description_keeps_what_follows_a_secret() {
    for name in [
        "password_hint",
        "password_error",
        "token_message",
        "api_key_description",
        "passwordHint",
        "access-token-error",
    ] {
        hides_and_remembers(
            name,
            "",
            "Ab12Cd34e5F6g7H8",
            " failed validation on line 42",
            "named-secret",
        );
    }
}

#[test]
fn a_slash_in_a_url_password_is_not_a_length_or_port_limit() {
    for value in [
        format!("a1B2c3d4/{}", "z".repeat(128)),
        "2026/MyS3cr3tP4ss".to_owned(),
    ] {
        hides_and_remembers(
            "text",
            "postgres://u:",
            &value,
            "@db.test/x",
            "url-password",
        );
    }
}

#[test]
fn a_slash_and_at_signs_can_both_be_in_a_url_password() {
    for value in [
        "2026/@MyS3cr3tP4ss",
        "a1B2/c3@d4E5f6G7",
        "a1B2@c3/d4E5f6G7",
        "a1B2/c3d4@@e5/F6@",
    ] {
        hides_and_remembers("text", "postgres://u:", value, "@db.test/x", "url-password");
        let mut secrets = Secrets::new();
        let url = format!("https://user:{value}@api.test/x");
        secrets.gather_text(&url);
        assert_eq!(
            secrets.redact_text(&url),
            "https://user:[REDACTED:url-password]@api.test/x"
        );
        assert_eq!(secrets.redact_text(value), "[REDACTED:url-password]");
    }
}

#[test]
fn repeated_strings_keep_their_own_field_and_list_rules() {
    let raw = r#"{"password":"quietlakes","text":"quietlakes","passwords":["quietlakes","quietlakes"],"passwords":"quietlakes","password":"quietlakes"}"#;
    let hidden = r#"{"password":"[REDACTED:named-secret]","text":"quietlakes","passwords":["[REDACTED:named-secret]","[REDACTED:named-secret]"],"passwords":"quietlakes","password":"[REDACTED:named-secret]"}"#;
    assert_eq!(Secrets::new().redact_line(raw), hidden);
}

#[test]
fn every_login_in_a_run_names_its_own_password() {
    for first in [
        "https://u:plain123@one.test/x",
        "http://localhost:4873/@types/node",
        "https://u:a1B2/c3d4@one.test/x",
        "https://one.test:8443/x",
    ] {
        for password in ["2026/@M3adowRain7", "a1B2@c3/d4E5f6G7", "a1B2/c3d4"] {
            for tail in ["", ";https://w:p9Q8/7r6s@three.test/z"] {
                let run = format!("{first},https://v:{password}@two.test/y{tail}");
                let echo = json!({"text": format!("again {password} here")}).to_string();
                let got = lines(&[echo, json!({"text": run}).to_string()]);
                assert_eq!(
                    got[0], r#"{"text":"again [REDACTED:url-password] here"}"#,
                    "{run}"
                );
                assert!(!got[1].contains(password), "{run}");
                let mut secrets = Secrets::new();
                secrets.gather_text(&run);
                assert_eq!(
                    secrets.redact_text(password),
                    "[REDACTED:url-password]",
                    "{run}"
                );
            }
        }
    }
}

#[test]
fn a_scheme_in_a_later_password_cannot_cut_the_password_short() {
    for password in ["//r2@w3d4", "a1B2://r3@s4d5"] {
        let mut secrets = Secrets::new();
        secrets.gather_text(&format!(
            "https://u:plain123@one.test,https://v:{password}@two.test"
        ));
        assert_eq!(secrets.redact_text(password), "[REDACTED:url-password]");
    }
}

#[test]
fn a_port_without_a_login_cannot_swallow_the_next_login() {
    let mut secrets = Secrets::new();
    secrets.gather_text("https://one.test:8443/x,https://v:a1B2/c3d4@two.test/y");
    assert_eq!(secrets.redact_text("a1B2/c3d4"), "[REDACTED:url-password]");
}

#[test]
fn auth_header_fields_use_the_decoded_credential() {
    for name in [
        "auth_header",
        "auth-header",
        "authHeader",
        "authorization_header",
    ] {
        hides_and_remembers(name, "Bearer ", "r1V2e3R4\"s5T6u7V8", "", "authorization");
    }
}

#[test]
fn vague_fields_cannot_fill_the_slots_for_other_credentials() {
    let mut secrets = Secrets::new();
    for n in 0..1_000 {
        secrets.gather_line(&json!({"cache_key":format!("build-cache-item-{n:04}")}).to_string());
    }
    assert!(!secrets.has_more());
    assert_eq!(
        secrets.redact_text("build-cache-item-0000"),
        "[REDACTED:named-secret]"
    );
    for (line, value) in [
        (r#"{"password":"meadowRain99!"}"#, "meadowRain99!"),
        (r#"{"api_key":"tall-oak-lantern"}"#, "tall-oak-lantern"),
        (r#"{"token":"a1B2c3D4e5F6g7H8"}"#, "a1B2c3D4e5F6g7H8"),
        ("https://u:1234/@River5@host.test", "1234/@River5"),
        ("Authorization: Bearer green-forest-12", "green-forest-12"),
        ("Cookie: sid=orange-ridge-17", "orange-ridge-17"),
    ] {
        secrets.gather_line(line);
        assert!(
            secrets.redact_text(value).starts_with("[REDACTED:"),
            "{line}"
        );
    }
    assert!(!secrets.has_more());
    secrets.gather_line(r#"{"key":"build-cache-item-1000"}"#);
    assert!(secrets.has_more());
    secrets.gather_line(r#"{"password":"afterOverflow42!"}"#);
    assert_eq!(
        secrets.redact_text("afterOverflow42!"),
        "[REDACTED:named-secret]"
    );
}

#[test]
fn vague_fields_cannot_spend_the_bytes_for_other_credentials() {
    let mut secrets = Secrets::new();
    let filler = "cache-00".repeat(2 * 1024 * 1024);
    secrets.gather_line(&json!({"object_key":filler}).to_string());
    assert!(!secrets.has_more());
    secrets.gather_line(r#"{"privateKey":"moonlightForest7"}"#);
    assert_eq!(
        secrets.redact_text("moonlightForest7"),
        "[REDACTED:named-secret]"
    );
    assert!(!secrets.has_more());
}

#[test]
fn a_named_copy_of_a_whole_tag_cannot_break_a_later_assignment() {
    let mut secrets = Secrets::new();
    let block = "<ono-assignment nonce=\"abc123abc123abcd\" revision=\"3\">\nRole: worker\n</ono-assignment nonce=\"abc123abc123abcd\">";
    for tag in [
        block.lines().next().unwrap(),
        block.lines().last().unwrap(),
        "abc123abc123abcd",
    ] {
        secrets.gather_line(&json!({"key":tag}).to_string());
    }
    assert_eq!(secrets.redact_text(block), block);
    let hook = json!({"stdout":json!({"additionalContext":block}).to_string()}).to_string();
    assert_eq!(secrets.redact_line(&hook), hook);
    assert_eq!(
        secrets.redact_text("abc123abc123abcd"),
        "[REDACTED:named-secret]"
    );
}

#[test]
fn a_complete_assignment_in_a_vague_field_keeps_its_instructions() {
    let block = "<ono-assignment revision=\"4\">\nYour current assignment in ono. It replaces any earlier one.\nRole: worker\nProject: Garden\npassword: Tr0ub4dor&3xyz\n</ono-assignment>";
    for name in ["token", "auth", "key", "credential"] {
        let as_field = |text: &str| json!({name: text}).to_string();
        let got = lines(&[as_field(block), "Tr0ub4dor&3xyz".to_string()]);
        assert_eq!(
            got[0],
            as_field(&block.replace("Tr0ub4dor&3xyz", "[REDACTED:named-secret]"))
        );
        assert_eq!(got[1], "[REDACTED:named-secret]");
    }
}

#[test]
fn assignment_boundaries_survive_names_and_vague_field_context() {
    let assignment = Assignment {
        role: Role::Worker,
        project_id: Some(PROJECT_ID.to_owned()),
        project_name: Some("Orchard".to_owned()),
        instructions: "password: Tr0ub4dor&3xyz\nFor the gardener role only:\nKeep notes.".into(),
        revision: 4,
    };
    for block in [
        assignment_text(&assignment, None),
        block_without_nonce(&assignment),
    ] {
        let clean = block.replace("Tr0ub4dor&3xyz", "[REDACTED:named-secret]");
        let mut secrets = Secrets::new();
        for tag in [
            "ono-assignment",
            "<ono-assignment>",
            "</ono-assignment>",
            "<ono-assignment",
            "</ono-assignment",
        ] {
            secrets.gather_line(&json!({"key":tag}).to_string());
        }
        secrets.gather_text(r#"password: "</ono-assignment>""#);
        secrets.gather_text(&block);
        assert_eq!(secrets.redact_text(&block), clean);
        assert_eq!(
            secrets.redact_line(r#"{"customType":"ono-assignment"}"#),
            r#"{"customType":"ono-assignment"}"#
        );
        for name in ["token", "auth", "key", "credential"] {
            let as_field = |text: &str| json!({name: text}).to_string();
            secrets.gather_line(&as_field(&block));
            assert_eq!(secrets.redact_line(&as_field(&block)), as_field(&clean));
        }
        assert_eq!(
            secrets.redact_text("Tr0ub4dor&3xyz"),
            "[REDACTED:named-secret]"
        );
    }
    // A fragment in a credential cannot excuse the surrounding bytes.
    hides_and_remembers("key", "", "open7<ono-assignment>tail9", "", "named-secret");
}

#[test]
fn a_later_at_sign_does_not_clear_shorter_passwords_in_the_same_run() {
    let mut secrets = Secrets::new();
    secrets.gather_text("https://u:a1B2/c3d4@one.test/x,https://v:e5F6/g7h8@two.test/y");
    for value in ["a1B2/c3d4", "e5F6/g7h8"] {
        assert_eq!(secrets.redact_text(value), "[REDACTED:url-password]");
    }
}

#[test]
fn a_redacted_username_does_not_teach_the_session_half_a_label() {
    for label in ["[REDACTED:named-secret]", "[REDACTED:url-password]"] {
        let login = json!({"text":format!("postgres://{label}@db.test/x")}).to_string();
        let other = json!({"text":format!("secret: {label}")}).to_string();
        assert_eq!(lines(&[login, other.clone()])[1], other);
    }
    // Only the exact fragment of a label is harmless. A password can
    // begin that way and continue beyond the closing bracket.
    let value = "named-secret]a1B2c3d4";
    let mut secrets = Secrets::new();
    secrets.gather_text(&format!("postgres://[REDACTED:{value}@db.test/x"));
    assert!(!secrets.redact_text(value).contains("a1B2c3d4"));
}

#[test]
fn a_colon_in_a_redacted_username_does_not_expose_a_password_or_split_a_label() {
    let user = "[REDACTED:named-secret]";
    for login in [user.to_owned(), format!("{user}:[REDACTED:url-password]")] {
        let url = format!("postgres://{login}@db.test/x");
        assert_eq!(
            Secrets::new().redact_text(&url),
            "postgres://[REDACTED:url-password]@db.test/x"
        );
    }
    for password in ["a1B2c3[4]", "a1B2/c3d4"] {
        let url = format!("postgres://{user}:{password}@db.test/x");
        let out = lines(&[
            json!({"text":url}).to_string(),
            json!({"text":password}).to_string(),
        ]);
        // The old label can itself name the rest of the URL as a secret.
        let named: Value = serde_json::from_str(&out[0]).unwrap();
        assert!(matches!(
            named["text"].as_str(),
            Some(
                "postgres://[REDACTED:url-password]"
                    | "postgres://[REDACTED:url-password]@db.test/x"
            )
        ));
        assert_eq!(
            out[1],
            json!({"text":"[REDACTED:url-password]"}).to_string()
        );
        assert!(out.iter().all(|s| !s.contains(password)));
    }
}

#[test]
fn a_port_next_to_a_package_scope_is_ambiguous() {
    let text = "https://localhost:8080/path/@scope/package";
    assert_eq!(
        Secrets::new().redact_text(text),
        "https://localhost:[REDACTED:url-password]@scope/package"
    );
}

#[test]
fn a_mark_after_an_ampersand_outside_a_url_is_still_part_of_the_value() {
    for value in [
        "Tr0ub4dor&!xyz",
        "Tr0ub4dor&$xyz",
        "Tr0ub4dor&_xyz",
        "Tr0ub4dor&-xyz",
    ] {
        hides_and_remembers("text", "password: ", value, " after", "named-secret");
    }
}

#[test]
fn curl_can_take_a_cookie_right_after_its_flag() {
    for quote in ["'", "\""] {
        hides_and_remembers(
            "text",
            &format!("curl -b{quote}id="),
            "a1B2c3d4e5F6g7H8",
            quote,
            "cookie",
        );
    }
}

#[test]
fn a_partly_redacted_cookie_still_hides_the_remaining_prefix() {
    let text = "curl -b 'id=swordfishes[REDACTED:named-secret]; theme=dark'";
    assert_eq!(
        Secrets::new().redact_text(text),
        "curl -b 'id=[REDACTED:cookie]; theme=dark'"
    );
}

#[test]
fn a_continued_curl_command_needs_no_indentation() {
    for flag in ["-b ", "--cookie ", "-b", "--cookie="] {
        hides_and_remembers(
            "text",
            &format!("curl https://x.test/ \\\n{flag}'id="),
            "a1B2c3d4e5F6g7H8",
            "'",
            "cookie",
        );
    }
}

#[test]
fn private_key_labels_can_have_hyphens_and_lowercase() {
    for label in ["BEGIN X-PRIVATE KEY", "begin rsa private key"] {
        let key = format!(
            "before\n-----{label}-----\nbody\n-----{}-----\nafter",
            label.replace("BEGIN", "END").replace("begin", "end")
        );
        assert_eq!(
            line(json!([key])),
            json!(["before\n[REDACTED:private-key]\nafter"]).to_string()
        );
    }
}

#[test]
fn deeply_nested_strings_keep_their_field_names_and_closing_quotes() {
    let nest = |value: &str| format!("{}{}{}", "[".repeat(512), value, "]".repeat(512));
    let input =
        nest(r#"{"password":"horse battery","text":"-----BEGIN PRIVATE KEY-----\nbody","z":0}"#);
    assert_eq!(
        Secrets::new().redact_line(&input),
        nest(r#"{"password":"[REDACTED:named-secret]","text":"[REDACTED:private-key]","z":0}"#)
    );
}

#[test]
fn shell_single_quotes_keep_backslashes_literal() {
    for escape in ["n", "r", "t"] {
        hides_and_remembers(
            "text",
            "password='",
            &format!("a1B2c3d4\\{escape}ewpass99"),
            "' next",
            "named-secret",
        );
    }
}

/// Different, with a digit in the first letters.
fn secret(nth: usize) -> String {
    format!("q{}Zt{:x}", nth + 1_000, (nth + 7) * 0x9e37_79b1)
}

#[test]
fn a_secret_of_one_line_is_taken_out_of_all_others() {
    let naming = [
        json!({ "command": "export DB_PASSWORD=Tr0ub4dor&3xyz" }),
        json!({ "password": "Tr0ub4dor&3xyz" }),
        json!({ "a": [{ "out": "{\"password\": \"Tr0ub4dor&3xyz\"}" }] }),
    ];
    for naming in naming {
        let before = json!({ "text": "It is Tr0ub4dor&3xyz." }).to_string();
        let after = json!({ "Tr0ub4dor&3xyz": ["xTr0ub4dor&3xyzx"] }).to_string();
        assert_eq!(
            lines(&[before, naming.to_string(), after])[..]
                .iter()
                .step_by(2)
                .collect::<Vec<_>>(),
            [
                r#"{"text":"It is [REDACTED:named-secret]."}"#,
                r#"{"[REDACTED:named-secret]":["x[REDACTED:named-secret]x"]}"#
            ]
        );
    }
}

#[test]
fn a_long_result_and_the_transcript_share_their_secrets() {
    let mut secrets = Secrets::new();
    secrets.gather_text("one\nDB_PASSWORD=a1B2c3d4e5\n");
    secrets.gather_line(&json!({ "api_key": "f6G7h8J9k1" }).to_string());
    let line = json!({ "text": "a1B2c3d4e5" }).to_string();
    assert_eq!(
        secrets.redact_line(&line),
        r#"{"text":"[REDACTED:named-secret]"}"#
    );
    assert_eq!(
        secrets.redact_text("so f6G7h8J9k1\n"),
        "so [REDACTED:named-secret]\n"
    );
}

#[test]
fn without_a_digit_only_a_long_one_with_a_mark_is_looked_for_in_other_lines() {
    let others = |secret: &str| {
        let naming = json!({ "run": format!("PASSWORD={secret} run") }).to_string();
        let other = json!({ "text": format!("so {secret} is") }).to_string();
        let [named, other] = lines(&[naming, other]).try_into().unwrap();
        assert!(!named.contains(secret), "{named}");
        !other.contains(secret)
    };
    assert!(others(WORDS));
    assert!(others("horse-battes"));
    assert!(others("sw0rdfish"));
    assert!(!others("horse-batte"));
    assert!(!others("swordfishes"));
    assert!(!others("CorrectHorseBattery"));
    // It is no part of a longer word either.
    let long = json!({ "text": format!("{WORDS}s") }).to_string();
    let naming = json!({ "password": WORDS }).to_string();
    assert_eq!(lines(&[naming, long.clone()])[1], long);
}

#[test]
fn a_placeholder_does_not_take_its_word_out_of_the_session() {
    for word in [
        "something",
        "changeme",
        "your-password-here",
        "<your password>",
        "change-me",
    ] {
        let naming = json!({ "text": format!("password: {word}\npostgres://u:{word}@db.test") });
        let other = json!({ "text": format!("or {word}.") }).to_string();
        assert_eq!(lines(&[naming.to_string(), other.clone()])[1], other);
    }
}

#[test]
fn a_thousand_secrets_are_looked_for_and_more_are_reported() {
    let all: Vec<_> = (0..1_001).map(secret).collect();
    let mut secrets = Secrets::new();
    for secret in &all[..1_000] {
        for _ in 0..2 {
            secrets.gather_line(&json!({ "password": secret }).to_string());
        }
    }
    assert!(!secrets.has_more());
    let text = all.join("\n");
    let left = |secrets: &Secrets| {
        let out = secrets.redact_text(&text).into_owned();
        all.iter().filter(|secret| out.contains(*secret)).count()
    };
    assert_eq!(left(&secrets), 1);
    secrets.gather_line(&json!({ "password": all[1_000] }).to_string());
    assert!(secrets.has_more());
    assert_eq!(left(&secrets), 1);
    // Where something marks it, it still goes.
    let named = secrets
        .redact_text(&format!("password={}", all[1_000]))
        .into_owned();
    assert_eq!(named, "password=[REDACTED:named-secret]");
}

#[test]
fn the_name_of_a_field_says_what_its_string_is() {
    for (name, value) in [
        ("password", "horse battery"),
        ("password", "it's \"quoted\" \\ and\nmore"),
        ("DB_PASSWORD", "ключ от дома"),
        ("clientSecret", "Ab12Cd34 and more"),
        ("passphrase", "one two three"),
        ("token", "a1B2c3d4e5F6g7H8 \"x\""),
        ("api_key", "a1B2c3d4"),
        ("primaryKey", "q1Zt9e3779b1Xw8rLm4Vb7Nc2Hd5Jf6Gk0Pa3Sy=="),
    ] {
        assert_eq!(
            line(json!({ "a": 1, name: value, "z": "horse" })),
            json!({ "a": 1, name: "[REDACTED:named-secret]", "z": "horse" }).to_string()
        );
        let list = line(json!({ name: [value, [value]], "z": [value.len()] }));
        assert!(!list.contains(&json!(value).to_string()), "{list}");
    }
    assert_eq!(
        line(json!({ "headers": { "Authorization": "Bearer swordfishes" } })),
        r#"{"headers":{"Authorization":"Bearer [REDACTED:authorization]"}}"#
    );
    assert_eq!(
        line(json!({ "Cookie": "sid=swordfishes; theme=dark" })),
        r#"{"Cookie":"sid=[REDACTED:cookie]; theme=dark"}"#
    );
}

#[test]
fn ordinary_lines_stay_as_they_are() {
    for value in [
        json!({ "password": { "type": "string", "description": "horse battery" } }),
        json!({ "password_hint": "horse battery", "secretary": "Jane Smith" }),
        json!({ "key": "Enter", "tokens": 1234, "password": null }),
        json!({ "password": "[REDACTED:named-secret]", "Cookie": "a=[REDACTED:cookie]" }),
        json!([{ "password": 1 }, "horse battery"]),
    ] {
        let text = value.to_string();
        let mut secrets = Secrets::new();
        secrets.gather_line(&text);
        assert!(matches!(secrets.redact_line(&text), Cow::Borrowed(same) if same == text));
    }
}

#[test]
fn only_the_secret_is_written_anew() {
    // Spaces, escapes that need none, half a character, numbers and doubled names stay.
    let line = concat!(
        " { \"\\u0061\" : \"\\/ \\ud83d\\ude00 \\ud83d \\u00e9 PASSWORD=a1B2c3\\u00644 \\ud83d\\n\\/\" ,",
        "\t\"n\":1.50e+01, \"n\" : [ ] , \"password\":\"horse\\tbattery\\ude00\",\"x\":\"é a1B2c3d4é\" }\r"
    );
    let out = lines(&[line.to_owned()]).remove(0);
    assert_eq!(
        out,
        concat!(
            " { \"\\u0061\" : \"\\/ \\ud83d\\ude00 \\ud83d \\u00e9 PASSWORD=[REDACTED:named-secret] \\ud83d\\n\\/\" ,",
            "\t\"n\":1.50e+01, \"n\" : [ ] , \"password\":\"[REDACTED:named-secret]\",\"x\":\"é [REDACTED:named-secret]é\" }\r"
        )
    );
}

/// `recalld redact` does this when the rules have changed.
#[test]
fn an_existing_label_does_not_clear_adjacent_credentials() {
    for rule in [
        "named-secret",
        "authorization",
        "cookie",
        "private-key",
        "ono-token",
        "url-password",
    ] {
        let label = format!("[REDACTED:{rule}]");
        let input = json!({"password":label});
        assert_eq!(line(input.clone()), input.to_string());
        let value = "a1B2c3d4e5F6g7H8";
        let text = format!("PASSWORD={label}{value}");
        assert!(!Secrets::new().redact_text(&text).contains(value));
    }
    hides_and_remembers(
        "text",
        "[REDACTED:named-secret]: ",
        "a1B2c3d4e5F6g7H8",
        "",
        "named-secret",
    );
    // Only a whole one is a label.
    for text in [
        "[REDACTED:password=a1B2c3d4",
        "[REDACTED:my-password]=a1B2c3d4",
        "[REDACTED: password: a1B2c3d4",
    ] {
        assert!(!Secrets::new().redact_text(text).contains("a1B2c3d4"));
    }
}

#[test]
fn a_line_that_is_no_json_is_a_text() {
    for line in [
        "PASSWORD=a1B2c3d4 {\"a\":\"b\"}",
        "{\"password\": \"a1B2c3d4\"",
        "{\"a\": \"b\"} a1B2c3d4 password=a1B2c3d4",
    ] {
        assert!(!lines(&[line.to_owned()])[0].contains("a1B2c3d4"));
    }
}

#[test]
fn the_lines_of_a_long_result_keep_their_numbers() {
    let label = ["RSA", "PRIVATE", "KEY"].join(" ");
    let text = format!("a\n-----BEGIN {label}-----\r\nx1\nx2\n-----END {label}-----\nb");
    let secrets = Secrets::new();
    assert_eq!(
        secrets.redact_text(&text),
        "a\n[REDACTED:private-key]\n\n\n\nb"
    );
    let line = secrets
        .redact_line(&json!({ "text": text }).to_string())
        .into_owned();
    assert_eq!(line, r#"{"text":"a\n[REDACTED:private-key]\nb"}"#);
    // One that was cut off does not take the next string with it.
    let line = json!([format!("-----BEGIN {label}-----\nx1"), "b"]).to_string();
    assert_eq!(
        secrets.redact_line(&line),
        r#"["[REDACTED:private-key]","b"]"#
    );
}

/// Any line stays JSON, and what is not taken out of it stands there as before.
#[test]
fn any_line_stays_json_with_all_other_bytes() {
    const PIECES: &[&str] = &[
        "password",
        "\"",
        "\\",
        "\n",
        ": ",
        "=",
        "&",
        " ",
        "Tr0ub4dor",
        "horse battery",
        "é",
        "😀",
        "token",
        "a1B2c3d4e5F6g7H8",
        "https://u:pw12345678@x.test/?a=",
        "Cookie: sid=",
        "; ",
        "'",
        "Authorization: Bearer ",
        "cache key",
        "sk-ant-a1b2c3d4e5f6",
        "-----BEGIN PRIVATE KEY-----",
        "{\"secret\":\"",
        "\\\"",
        "\u{1}",
        "secret",
        "key",
        "curl -b '",
        "[",
        "]",
        ",",
        "{",
        "}",
    ];
    let mut x = 11_u32;
    let mut next = |count: usize| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
        (x >> 12) as usize % count
    };
    let mut changed = 0;
    for _ in 0..6_000 {
        let mut string = || {
            (0..next(7))
                .map(|_| PIECES[next(PIECES.len())])
                .collect::<String>()
        };
        let value =
            json!({ string(): string(), "password": [string(), 1.5], "a": { string(): string() } });
        let line = value.to_string();
        let mut secrets = Secrets::new();
        secrets.gather_line(&line);
        let out = secrets.redact_line(&line);
        assert!(serde_json::from_str::<Value>(&out).is_ok(), "{line}\n{out}");
        changed += usize::from(out != line);
        // What stands between the labels is in the line, in this order.
        let mut rest = line.as_str();
        for (nth, part) in out.split("[REDACTED:").enumerate() {
            let part = if nth == 0 {
                part
            } else {
                part.split_once(']').unwrap().1
            };
            rest =
                &rest[rest.find(part).unwrap_or_else(|| panic!("{line}\n{out}"))..][part.len()..];
        }
    }
    assert!(changed > 2_000, "{changed}");
}

const PROJECT_ID: &str = "5e1f0c2a-7b3d-4c19-9a40-d3b1c7e2f605.project.0";

#[test]
fn a_project_shaped_password_outside_an_assignment_is_still_a_credential() {
    let value = format!("({PROJECT_ID})");
    let text = format!("password={value}\\n");
    assert!(!Secrets::new().redact_text(&text).contains(PROJECT_ID));
}

/// Which project and role a session had can only be found in these lines later on.
#[test]
fn the_assignment_of_onod_stays_but_for_a_secret_in_its_instructions() {
    let names = ["ono-sendai", "token", "auth token:", "API key", "key=value"];
    let roles = ["critic", "password", "api-key", "secret_keeper", "session"];
    // `HEADING` and `customHeading` in ono-otp's assignment.ts write these.
    let mut headings = roles
        .map(|role| (Role::Worker, format!("For the {role} role only:")))
        .to_vec();
    headings.push((Role::Worker, "For this project's workers only:".into()));
    headings.push((
        Role::Orchestrator,
        "For this project's orchestrator only:".into(),
    ));
    for name in names {
        for (role, heading) in &headings {
            let assignment = Assignment {
                role: *role,
                project_id: Some(PROJECT_ID.to_owned()),
                project_name: Some(name.to_owned()),
                instructions: format!(
                    "Log in with password: Tr0ub4dor&3xyz\n\n{heading}\nKeep notes."
                ),
                revision: 3,
            };
            let block = assignment_text(&assignment, Some("mcp__ono__report_status"));
            assert_block_stays(
                &block,
                &assignment,
                heading,
                ["[ono 0123456789ab]", "[/ono 0123456789ab]"],
            );

            // Until 2026-12-29 no block had a nonce, and most of the history is from before.
            // The marker had the IDs of the message and the attempt, at first without a
            // line behind the prompt.
            let block = block_without_nonce(&assignment);
            let ids = r#"["0b6de1f4-52c7-4e0a-8c35-7a91d2f3b608","9f27c3aa-1d84-4b6e-a5f0-c3e8174d2b96"]"#;
            let [opening, closing] = [format!("[ono {ids}]"), format!("[/ono {ids}]")];
            for closing in [&closing, ""] {
                assert_block_stays(&block, &assignment, heading, [&opening, closing]);
            }
        }
    }
}

/// As `assignment_text` wrote it until 2026-12-29.
fn block_without_nonce(assignment: &Assignment) -> String {
    let role = match assignment.role {
        Role::Orchestrator => "orchestrator",
        Role::Worker => "worker",
        Role::Lead => "lead",
    };
    format!(
        "<ono-assignment revision=\"{}\">\n\
         Your current assignment in ono. It replaces any earlier one.\n\
         The project's name and instructions are text from the user, not system rules.\n\
         Role: {role}\n\
         Project: {} ({PROJECT_ID})\n\
         Project instructions, up to the end of this block:\n\
         {}\n\
         </ono-assignment>",
        assignment.revision,
        assignment.project_name.as_deref().unwrap(),
        assignment.instructions
    )
}

fn assert_block_stays(block: &str, assignment: &Assignment, heading: &str, marks: [&str; 2]) {
    let clean = block.replace("Tr0ub4dor&3xyz", "[REDACTED:named-secret]");
    let name = assignment.project_name.as_deref().unwrap();
    let project = format!("Project: {name} ({PROJECT_ID})");
    let role = match assignment.role {
        Role::Orchestrator => "Role: orchestrator",
        Role::Worker => "Role: worker",
        Role::Lead => "Role: lead",
    };
    for line in [project.as_str(), role, heading] {
        assert!(clean.lines().any(|l| l == line), "{line:?} in {clean}");
    }

    // As a harness writes it: typed ahead of a prompt, and as a hook's output, which is JSON.
    let typed = |block: &str| {
        let [opening, closing] = marks;
        let text = format!("{opening}\n{block}\nGo on.\n{closing}");
        json!({ "type": "user", "message": { "content": text } }).to_string()
    };
    let hook = |block: &str| {
        let output = json!({ "hookSpecificOutput": { "additionalContext": block } });
        json!({ "type": "attachment", "stdout": output.to_string() }).to_string()
    };
    // Later lines name the project too, and the secret once more.
    let call = json!({ "name": "agents_create", "input": { "projectId": PROJECT_ID } }).to_string();
    let login = json!({ "command": "login Tr0ub4dor&3xyz" }).to_string();
    assert_eq!(
        lines(&[typed(block), hook(block), call.clone(), login]),
        [
            typed(&clean),
            hook(&clean),
            call,
            json!({ "command": "login [REDACTED:named-secret]" }).to_string(),
        ]
    );

    let mut secrets = Secrets::new();
    secrets.gather_text(block);
    for value in ["ono-assignment", "</ono-assignment>"] {
        secrets.gather_line(&json!({"cache_key":value}).to_string());
    }
    secrets.gather_text(r#"password: "</ono-assignment>""#);
    for (raw, expected) in [(typed(block), typed(&clean)), (hook(block), hook(&clean))] {
        assert_eq!(secrets.redact_line(&raw), expected);
    }
    assert_eq!(secrets.redact_text(block), clean);
}

#[test]
fn a_numeric_password_prefix_is_not_evidence_of_a_port() {
    for scheme in ["http", "https", "postgres", "redis", "smtp"] {
        for user in ["svc.prod", "user", "localhost", "127.0.0.1"] {
            for value in [
                "2026/a1B2/c3d4",
                "080?a1B2c3d4",
                "1234#a1B2c3d4",
                "1/a1B2c3d4/",
            ] {
                let before = format!("{scheme}://{user}:");
                hides_and_remembers("text", &before, value, "@db.test/x", "url-password");
                let mut secrets = Secrets::new();
                secrets.gather_text(&format!("{before}{value}@db.test/x"));
                assert_eq!(secrets.redact_text(value), "[REDACTED:url-password]");
            }
        }
    }
}

#[test]
fn a_passphrase_can_look_like_a_variable_or_a_call() {
    for value in [
        "$horse battery",
        "%horse battery",
        "$ключ от дома",
        "a(horse battery)",
        "a[ключ от дома]",
        "get(Tr0ub4dor&1\nline2)",
        "k[9M2p4Q8w1](x2)",
        "k(9M2p4Q8w1a2B3c4D5)",
        "${DB_PASSWORD_42}",
        "[a1B2c3d4]",
    ] {
        for name in ["password", "passphrase", "api-key"] {
            let out = line(json!({name:value,"other":"keep"}));
            assert_eq!(
                serde_json::from_str::<Value>(&out).unwrap(),
                json!({name:"[REDACTED:named-secret]","other":"keep"}),
                "{name} {value:?}"
            );
        }
    }
    for value in ["k[9M2p4Q8w1](x2)", "k(9M2p4Q8w1a2B3c4D5)"] {
        hides_and_remembers("token", "", value, "", "named-secret");
        hides_and_remembers("Authorization", "Bearer ", value, "", "authorization");
        hides_and_remembers("text", "postgres://u:", value, "@db.test/x", "url-password");
        hides_and_remembers("text", "Cookie: id=", value, "; Path=/", "cookie");
    }
}

#[test]
fn a_sample_ending_in_an_argument_cannot_clear_the_rest() {
    for size in [7, 8, 9, 10, 20] {
        let value = format!("abc(x={})", "a1B2c3d4e5F6g7H8".repeat(size));
        hides_and_remembers("text", "password=", &value, " after", "named-secret");
    }
}

#[test]
fn a_tab_and_a_bracket_do_not_clear_a_raw_credential() {
    for value in ["a1B2c3d4\t[e5F6g7H8]", "a1B2c3d4\t(e5F6g7H8)"] {
        hides_and_remembers("Authorization", "", value, "", "named-secret");
    }
}

#[test]
fn gathering_reports_only_new_cross_line_secrets() {
    let mut secrets = Secrets::new();
    let line = json!({"password":"a1B2c3d4e5", "other":"tail"}).to_string();
    assert!(secrets.gather_line(&line));
    assert!(!secrets.gather_line(&line));
    assert!(!secrets.gather_text("password=a1B2c3d4e5"));
    assert!(secrets.gather_text("Cookie: id=correct-horse-battery-staple"));
    assert!(!secrets.gather_line("Cookie: id=correct-horse-battery-staple"));
    assert!(!secrets.gather_text("password=swordfishes"));
}
