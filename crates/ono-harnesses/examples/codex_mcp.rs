//! Run doctor's Codex lookup on equivalent TOML configurations.
use ono_harnesses::{
    event::Harness,
    mcp::{self, McpServer},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
};

const URL: &str = "https://ono.test/mcp";

#[derive(Clone, Copy, Deserialize, Serialize)]
enum Form {
    Header,
    Inline,
    Nested,
    Multiline,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Reset,
    Step { args: (Form, bool, bool) },
    Quit,
}

#[derive(Serialize)]
struct State {
    form: Form,
    points_here: bool,
    enabled: bool,
    found: &'static str,
}

#[derive(Serialize)]
struct Reply {
    outcome: &'static str,
    state: State,
}

fn inspect(
    file: &Path,
    form: Form,
    points_here: bool,
    enabled: bool,
) -> Result<State, Box<dyn std::error::Error>> {
    let address = if points_here {
        URL
    } else {
        "https://old.test/mcp"
    };
    let args = format!(r##"args = ["a\"#,b", "{address}"]"##);
    let env = format!("env = {{ TARGET = '{URL}', NOTE = 'enabled = false' }}");
    let fields = format!("{{ {args}, {env}, enabled = {enabled} }}");
    let text = match form {
        Form::Header => format!("[mcp_servers.ono]\n{args}\n{env}\nenabled = {enabled}"),
        Form::Inline => format!("mcp_servers.ono = {fields}"),
        Form::Nested => format!("mcp_servers = {{ ono = {fields} }}"),
        Form::Multiline => format!(
            r#"instructions = """Say "hi""""
[mcp_servers.ono]
url = '''
{address}'''
enabled = {enabled}"#
        ),
    };
    fs::write(file, text)?;
    let found = match mcp::find(Harness::Codex, file, URL)? {
        McpServer::Present => "Present",
        McpServer::Disabled => "Disabled",
        McpServer::Elsewhere => "Elsewhere",
        McpServer::Absent => "Absent",
    };
    Ok(State {
        form,
        points_here,
        enabled,
        found,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("ono-codex-mcp-{}.toml", std::process::id()));
    fs::File::create_new(&file)?;
    let result = run(&file);
    fs::remove_file(file)?;
    result
}

fn run(file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let (form, here, enabled) = match serde_json::from_str(&line?)? {
            Request::Reset => (Form::Header, false, true),
            Request::Step { args } => args,
            Request::Quit => break,
        };
        let state = inspect(file, form, here, enabled)?;
        println!(
            "{}",
            serde_json::to_string(&Reply {
                outcome: "took",
                state
            })?
        );
    }
    Ok(())
}
