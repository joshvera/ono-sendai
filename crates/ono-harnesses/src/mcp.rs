//! Whether a harness has ono's MCP server in its own configuration. This only reads.
use crate::{
    event::Harness,
    install::{InstallError, parse, read, resolve},
    trust::dotted_key,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpServer {
    /// One that is turned on has the worker's address, whatever it is called.
    Present,
    /// The one with that address is turned off.
    Disabled,
    /// One is called `ono`, and it has another address.
    Elsewhere,
    Absent,
}

/// The file in which the harness keeps the MCP servers that it has in every folder.
pub fn file(
    harness: Harness,
    config_dir: &Path,
    user_home: &Path,
) -> Result<PathBuf, InstallError> {
    Ok(match harness {
        Harness::Claude => claude_file(config_dir, user_home)?,
        Harness::Codex => config_dir.join("config.toml"),
        Harness::Agy => config_dir.join(".gemini/config/mcp_config.json"),
        Harness::Pi => config_dir.join(".pi/agent/mcp.json"),
    })
}

/// Claude Code keeps `.claude.json` beside its default directory, and in any other.
pub(crate) fn claude_file(config_dir: &Path, user_home: &Path) -> Result<PathBuf, InstallError> {
    let is_default = resolve(config_dir)? == resolve(&user_home.join(".claude"))?;
    Ok(if is_default { user_home } else { config_dir }.join(".claude.json"))
}

/// Whether the harness reaches `endpoint`, the worker's `/mcp`, from `file`.
pub fn find(harness: Harness, file: &Path, endpoint: &str) -> Result<McpServer, InstallError> {
    let text = read(file)?;
    let servers = match harness {
        Harness::Codex => toml_servers(text.as_deref().unwrap_or_default()),
        _ => json_servers(file, text.as_deref())?,
    };
    let endpoint = normal(endpoint);
    let mut found = McpServer::Absent;
    for (name, server) in servers {
        if server.addresses.iter().any(|a| normal(a) == endpoint) {
            if !server.is_off {
                return Ok(McpServer::Present);
            }
            found = McpServer::Disabled;
        } else if name == "ono" && found == McpServer::Absent {
            found = McpServer::Elsewhere;
        }
    }
    Ok(found)
}

/// `localhost` is how a person may write this machine.
fn normal(address: &str) -> String {
    let address = address.trim_end_matches('/');
    address.replacen("http://localhost:", "http://127.0.0.1:", 1)
}

#[derive(Default)]
struct Server {
    /// What can be its address: a URL, or an argument of a program that passes it on.
    addresses: Vec<String>,
    is_off: bool,
}

fn json_servers(file: &Path, text: Option<&str>) -> Result<BTreeMap<String, Server>, InstallError> {
    let root = parse(file, text)?;
    let Some(servers) = root.get("mcpServers").and_then(Value::as_object) else {
        return Ok(BTreeMap::new());
    };
    let server = |entry: &Value| {
        // `agy` calls it `serverUrl`.
        let urls = ["url", "serverUrl"]
            .into_iter()
            .filter_map(|key| entry.get(key));
        let args = entry.get("args").and_then(Value::as_array);
        Server {
            addresses: urls
                .chain(args.into_iter().flatten())
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            is_off: entry.get("enabled") == Some(&Value::Bool(false))
                || entry.get("disabled") == Some(&Value::Bool(true)),
        }
    };
    Ok(servers
        .iter()
        .map(|(name, entry)| (name.clone(), server(entry)))
        .collect())
}

/// Read the table paths relevant to Codex. Headers, dotted keys and inline
/// tables all name the same fields. Never search an arbitrary value for a URL.
fn toml_servers(text: &str) -> BTreeMap<String, Server> {
    let mut servers = BTreeMap::new();
    let mut table = Vec::new();
    for item in items(text.trim_start_matches('\u{feff}'), '\n') {
        if let Some(header) = item.strip_prefix('[') {
            table = match dotted_key(header) {
                Some((key, "]")) => key,
                // Including arrays of tables. Stay outside the root table.
                _ => vec![String::new()],
            };
            if let [root, name, ..] = &table[..]
                && root == "mcp_servers"
            {
                servers.entry(name.clone()).or_default();
            }
        } else {
            assign(&mut servers, &table, item);
        }
    }
    servers
}

fn assign(servers: &mut BTreeMap<String, Server>, table: &[String], item: &str) {
    let Some((key, rest)) = dotted_key(item) else {
        return;
    };
    let Some(value) = rest.strip_prefix('=').map(str::trim) else {
        return;
    };
    let path = [table, &key].concat();
    let Some((root, fields)) = path.split_first() else {
        return;
    };
    if root != "mcp_servers" {
        return;
    }
    if fields.len() <= 1
        && let Some(body) = inside(value, '{', '}')
    {
        for member in items(body, ',') {
            assign(servers, &path, member);
        }
    }
    let Some((name, property)) = fields.split_first() else {
        return;
    };
    let server = servers.entry(name.clone()).or_default();
    let [field] = property else { return };
    match field.as_str() {
        "url" => server.addresses.extend(string(value)),
        "args" => {
            if let Some(list) = inside(value, '[', ']') {
                server.addresses.extend(items(list, ',').filter_map(string));
            }
        }
        "enabled" => server.is_off = value == "false",
        _ => {}
    }
}

fn inside(value: &str, left: char, right: char) -> Option<&str> {
    value.strip_prefix(left)?.strip_suffix(right)
}

fn string(value: &str) -> Option<String> {
    if let Some(literal) = multiline(value, "'''") {
        return Some(literal.to_owned());
    }
    if let Some(basic) = multiline(value, "\"\"\"") {
        return multiline_basic(basic);
    }
    if let Some(literal) = inside(value, '\'', '\'') {
        return Some(literal.to_owned());
    }
    // As with quoted keys in dotted_key, decode basic strings including
    // escaped quotes, backslashes and Unicode escapes.
    serde_json::from_str(value).ok()
}

fn multiline<'a>(value: &'a str, delimiter: &str) -> Option<&'a str> {
    let body = value.strip_prefix(delimiter)?.strip_suffix(delimiter)?;
    // TOML drops just the newline immediately after the opening quotes.
    Some(
        body.strip_prefix("\r\n")
            .or_else(|| body.strip_prefix('\n'))
            .unwrap_or(body),
    )
}

fn multiline_basic(mut body: &str) -> Option<String> {
    let mut text = String::new();
    while let Some((plain, escaped)) = body.split_once('\\') {
        text.push_str(plain);
        // Only an unescaped backslash at the end of the line folds whitespace.
        let rest = escaped.trim_start_matches([' ', '\t']);
        if rest.starts_with('\n') || rest.starts_with("\r\n") {
            body = rest.trim_start_matches([' ', '\t', '\r', '\n']);
            continue;
        }
        let mut chars = escaped.chars();
        let escape = chars.next()?;
        body = chars.as_str();
        text.push(match escape {
            '"' | '\\' => escape,
            'b' => '\u{8}',
            't' => '\t',
            'n' => '\n',
            'f' => '\u{c}',
            'r' => '\r',
            'u' | 'U' => {
                let (hex, tail) = body.split_at_checked(if escape == 'u' { 4 } else { 8 })?;
                body = tail;
                char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
            }
            _ => return None,
        });
    }
    text.push_str(body);
    Some(text)
}

/// Top-level lines of a document, or comma-separated members of a table
/// or array. Comments, quoted delimiters and nested values stay in their scope.
fn items(text: &str, separator: char) -> impl Iterator<Item = &str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' | '\'' => {
                let triple = if c == '"' { "\"\"" } else { "''" };
                let multiline = chars.as_str().starts_with(triple);
                if multiline {
                    chars.nth(1);
                }
                while let Some((_, next)) = chars.next() {
                    if next == '\\' && c == '"' {
                        chars.next();
                    } else if next == c {
                        if !multiline {
                            break;
                        }
                        if chars.as_str().starts_with(triple) {
                            chars.nth(1);
                            // A run of four or five quotes ends with the delimiter.
                            for _ in 0..2 {
                                if chars.as_str().starts_with(c) {
                                    chars.next();
                                }
                            }
                            break;
                        }
                    }
                }
            }
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            '#' => {
                chars.find(|(_, c)| *c == '\n');
                if depth == 0 {
                    parts.push(text[start..at].trim());
                    start = text.len() - chars.as_str().len();
                }
            }
            _ if c == separator && depth == 0 => {
                parts.push(text[start..at].trim());
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(text[start..].trim());
    parts.into_iter().filter(|item| !item.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const URL: &str = "https://ono.test/mcp";

    fn found(harness: Harness, name: &str, text: Option<&str>, endpoint: &str) -> McpServer {
        let file = std::env::temp_dir().join(format!("ono-mcp-{name}-{}", std::process::id()));
        match text {
            Some(text) => fs::write(&file, text).unwrap(),
            None => drop(fs::remove_file(&file)),
        }
        let found = find(harness, &file, endpoint).unwrap();
        drop(fs::remove_file(&file));
        found
    }

    #[test]
    fn a_json_configuration_has_the_server_only_with_the_workers_address() {
        use McpServer::*;
        for (text, expected) in [
            (None, Absent),
            (Some("{}"), Absent),
            (
                Some(r#"{"mcpServers":{"ono":{"url":"https://ono.test/mcp"}}}"#),
                Present,
            ),
            (
                Some(r#"{"mcpServers":{"other":{"serverUrl":"https://ono.test/mcp/"}}}"#),
                Present,
            ),
            (
                Some(
                    r#"{"mcpServers":{"o":{"command":"npx","args":["mcp-remote","https://ono.test/mcp"]}}}"#,
                ),
                Present,
            ),
            (
                Some(r#"{"mcpServers":{"ono":{"url":"https://old.test/mcp"}}}"#),
                Elsewhere,
            ),
            (
                Some(r#"{"mcpServers":{"ono":{"url":"https://ono.test/mcp","enabled":false}}}"#),
                Disabled,
            ),
            // Only for one folder.
            (
                Some(
                    r#"{"projects":{"/a":{"mcpServers":{"ono":{"url":"https://ono.test/mcp"}}}}}"#,
                ),
                Absent,
            ),
        ] {
            assert_eq!(
                found(Harness::Claude, "json", text, URL),
                expected,
                "{text:?}"
            );
        }
    }

    #[test]
    fn codex_only_counts_addresses_and_enabled_of_the_server_itself() {
        use McpServer::*;
        let cases = [
            (
                r#"mcp_servers.ono = { url = "https://old.test/mcp", env = { TARGET = "https://ono.test/mcp" } }"#,
                Elsewhere,
            ),
            (
                r#"mcp_servers = { other = { url = 'https://ono.test/mcp', enabled = false } }"#,
                Disabled,
            ),
            (
                r#"mcp_servers.ono = { args = ['enabled = false', 'https://ono.test/mcp'] }"#,
                Present,
            ),
            (
                r##"mcp_servers.ono.args = ["a\"#,b", "https://ono.test/mcp"]"##,
                Present,
            ),
            (
                r#"mcp_servers.ono.args = ["https://ono.test/mcp\"suffix"]"#,
                Elsewhere,
            ),
            (
                r#"mcp_servers.ono.url = "https://ono.test\u002fmcp""#,
                Present,
            ),
            (
                r#"description = """
[mcp_servers.ono]
url = "https://ono.test/mcp"
"""
[mcp_servers.other]
args = [
  "mcp-remote", # "https://ono.test/mcp"
  "https://other.test/mcp"
]"#,
                Absent,
            ),
            (
                r#"mcp_servers = { 'a.b' = { 'args' = ['a,b}', "https://ono.test/mcp"], "enabled" = false }, ono = { command = 'noop' } }"#,
                Disabled,
            ),
        ];
        let actual = cases.map(|(text, _)| found(Harness::Codex, "inline", Some(text), URL));
        assert_eq!(actual, cases.map(|(_, expected)| expected));
    }

    #[test]
    fn quotes_at_the_end_of_multiline_strings_do_not_hide_the_next_table() {
        for instructions in [
            r#""""Say "hi"""""#,
            r#""""two quotes""""""#,
            "'''it''''",
            "'''two quotes'''''",
        ] {
            let text = format!("instructions = {instructions}\n[mcp_servers.ono]\nurl = '{URL}'");
            assert_eq!(
                found(Harness::Codex, "quotes", Some(&text), URL),
                McpServer::Present,
                "{text}"
            );
        }
    }

    #[test]
    fn codex_reads_multiline_addresses_in_urls_and_arguments() {
        use McpServer::*;
        for (field, expected) in [
            ("url = '''https://ono.test/mcp'''", Present),
            (r#"url = """https://ono.test/mcp""""#, Present),
            (r#"url = """https://ono.test\U0000002fmcp""""#, Present),
            ("args = ['''\r\nhttps://ono.test/mcp''']", Present),
            (
                r#"args = ["""
https://ono.\
   test\u002fmcp"""]
enabled = false"#,
                Disabled,
            ),
            ("url = '''https://ono.test/mcp''''", Elsewhere),
            (r#"url = """https://ono.test/mcp""""""#, Elsewhere),
            ("url = '''https://ono.test/mcp\n'''", Elsewhere),
            (
                r#"url = """https://ono.test/\\
mcp""""#,
                Elsewhere,
            ),
        ] {
            let text = format!("[mcp_servers.ono]\n{field}");
            assert_eq!(
                found(Harness::Codex, "multiline", Some(&text), URL),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn codex_has_the_server_in_any_way_that_toml_writes_it() {
        use McpServer::*;
        for (text, expected) in [
            ("model = \"m\"\n", Absent),
            (
                "[mcp_servers.ono]\nurl = \"https://ono.test/mcp\"\n",
                Present,
            ),
            (
                "[mcp_servers.\"x\"] # mine\nurl='https://ono.test/mcp'\n",
                Present,
            ),
            ("mcp_servers.ono.url = \"https://ono.test/mcp\"\n", Present),
            (
                "[mcp_servers]\nono = { url = \"https://ono.test/mcp\" }\n",
                Present,
            ),
            (
                "[mcp_servers.ono]\ncommand = \"npx\"\nargs = [\n  \"mcp-remote\",\n  \"https://ono.test/mcp\",\n]\n",
                Present,
            ),
            (
                "# [mcp_servers.ono]\n# url = \"https://ono.test/mcp\"\n",
                Absent,
            ),
            (
                "[mcp_servers.ono]\nurl = \"https://old.test/mcp\"\n",
                Elsewhere,
            ),
            (
                "[mcp_servers.ono]\nurl = \"https://ono.test/mcp\"\nenabled = false\n",
                Disabled,
            ),
            // A comment turns nothing off.
            (
                "[mcp_servers.ono]\n#enabled=false\nurl = \"https://ono.test/mcp\" # enabled = false\n# enabled = false\n",
                Present,
            ),
            (
                "[mcp_servers]\nono = { url = \"https://ono.test/mcp\" } # enabled = false\n",
                Present,
            ),
            // Nor does another list of tables, and its address is not the server's.
            (
                "[mcp_servers.ono]\nurl = \"https://ono.test/mcp\"\n[[skills.config]]\nenabled = false\n",
                Present,
            ),
            (
                "[mcp_servers.ono]\nurl = \"https://old.test/mcp\"\n[[x]]\nurl = \"https://ono.test/mcp\"\n",
                Elsewhere,
            ),
            (
                "mcp_servers.ono.args = [\n  \"https://ono.test/mcp\",\n]\n",
                Present,
            ),
            // Another table's address is not the server's.
            (
                "[mcp_servers.a]\ncommand = \"a\"\n[b]\nurl = \"https://ono.test/mcp\"\n",
                Absent,
            ),
        ] {
            assert_eq!(
                found(Harness::Codex, "toml", Some(text), URL),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn the_local_worker_can_be_written_as_localhost() {
        let text = r#"{"mcpServers":{"ono":{"url":"http://localhost:47800/mcp"}}}"#;
        let endpoint = "http://127.0.0.1:47800/mcp";
        assert_eq!(
            found(Harness::Pi, "local", Some(text), endpoint),
            McpServer::Present
        );
    }

    #[test]
    fn claude_keeps_the_file_beside_its_default_directory_only() {
        let home = Path::new("/nonexistent/home");
        for (dir, expected) in [
            (".claude", "/nonexistent/home/.claude.json"),
            ("other", "/nonexistent/home/other/.claude.json"),
        ] {
            let file = file(Harness::Claude, &home.join(dir), home).unwrap();
            assert_eq!(file, Path::new(expected));
        }
    }
}
