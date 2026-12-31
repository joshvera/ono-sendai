#!/usr/bin/env node
// Stands in for Claude Code. It runs the hooks that `ono hooks install` wrote,
// reports to Rex as Claude Code does, and appends what the model would see to
// `agent.jsonl`, or `started.txt` for what its first hook adds. Words in a prompt steer it:
//   HOLD    the turn goes on until the file `finish` exists
//   ASK     until then it keeps running its prompt hook, and notes how long each took
//   LATE    the first prompt hook waits for the file `go`, once `got` says so
//   (a file `swallow` makes it ignore the next Enter once; Ctrl+U empties the composer)
//   NESTED  the agent runs another copy of itself in a shell
//   APPROVE it asks for an approval, and has it once the file `finish` exists
//   RUN     the agent runs the rest of the prompt in a shell
//   REPORT  the agent itself starts the rest of the prompt as an MCP server, and reports through it
//   READ    the same with a tool of its choice: `READ <tool> <arguments without a space> <command>`
//   WRITE   like READ, with Claude Code's PreToolUse hook and the same ID on the call
// Its transcript is as Claude Code writes it, the prompt after its hook and the answer before `done`.
// `/compact` and `/clear` start the conversation again, the second one with a new ID.
import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

const settings = `${process.env.CLAUDE_CONFIG_DIR}/settings.json`;
const hooks = JSON.parse(readFileSync(settings, "utf8")).hooks;
const print = process.argv.includes("--print");
const at = process.argv.indexOf("--session-id");
// Without the option a person has started it.
let session = print ? "nested" : at < 0 ? `own-${process.pid}` : process.argv[at + 1];

const projects = `${process.env.CLAUDE_CONFIG_DIR}/projects/work`;
const transcript = () => `${projects}/${session}.jsonl`;
function write(line) {
  mkdirSync(projects, { recursive: true });
  appendFileSync(transcript(), `${JSON.stringify(line)}\n`);
}

function hook(event, fields) {
  const payload = { hook_event_name: event, session_id: session, transcript_path: transcript(), ...fields };
  const output = hooks[event].flatMap((group) =>
    group.hooks.map(({ command }) => {
      const run = spawnSync("/bin/sh", ["-c", command], { input: JSON.stringify(payload) });
      return run.stdout.toString();
    }),
  );
  return output.join("");
}

const state = (name) => process.stdout.write(`\x1b]7501;state=${name}:app=claude-code\x07`);

// The server ends with its input, and takes back what is not answered by then.
async function call(command, params, answers) {
  const [program, ...args] = command.split(" ");
  const server = spawn(program, args, { stdio: ["pipe", "pipe", "inherit"] });
  server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params })}\n`);
  for await (const line of createInterface({ input: server.stdout })) {
    appendFileSync(answers, `${line}\n`);
    server.stdin.end();
  }
}

const report = command => call(command, {
  name: "report_status",
  arguments: { state: "blocked", summary: "No write access to the release bucket." },
  _meta: { "claudecode/toolUseId": "toolu_1" },
}, "reports.jsonl");

let toolUses = 0;
function read(rest, writing = false) {
  const [name, args, ...command] = rest.split(" ");
  const params = { name, arguments: JSON.parse(args) };
  if (writing) {
    const id = "example-" + ++toolUses;
    const payload = { hook_event_name: "PreToolUse", session_id: session, tool_use_id: id, tool_name: "mcp__ono_handoff__" + name };
    spawnSync(command[0], ["hook", "--harness", "claude", "--event", "PreToolUse"], { input: JSON.stringify(payload) });
    params._meta = { "claudecode/toolUseId": id };
  }
  return call(command.join(" "), params, "reads.jsonl");
}

async function turn(prompt) {
  if (prompt.includes("LATE")) {
    writeFileSync("got", "");
    while (!existsSync("go")) await sleep(5);
  }
  const start = performance.now();
  const promptId = `prompt-${process.pid}-${start}`;
  const context = hook("UserPromptSubmit", { prompt, prompt_id: promptId });
  if (!print) write({ type: "user", origin: { kind: "human" }, promptId, message: { content: prompt } });
  if (prompt.includes("LATE")) {
    writeFileSync("took", `${Math.round(performance.now() - start)}`);
  }
  appendFileSync("agent.jsonl", `${JSON.stringify({ prompt, context })}\n`);
  if (print) return;
  state("working");
  if (prompt.includes("NESTED")) {
    spawnSync("/bin/sh", ["-c", `"${process.argv[1]}" --print; :`]);
  }
  const [, command] = prompt.split("RUN ");
  if (command) spawnSync("/bin/sh", ["-c", command]);
  const [, server] = prompt.split("REPORT ");
  if (server) await report(server);
  const [, reading] = prompt.split("READ ");
  // ono ends its prompts with a line of its own.
  if (reading) await read(reading.split("\n")[0].trim());
  const [, writing] = prompt.split("WRITE ");
  if (writing) await read(writing.split("\n")[0].trim(), true);
  if (prompt.includes("APPROVE")) {
    state("blocked:kind=approval");
    while (!existsSync("finish")) await sleep(20);
    state("working");
  }
  while (prompt.includes("ASK") && !existsSync("finish")) {
    const start = performance.now();
    hook("UserPromptSubmit", { prompt: "again" });
    appendFileSync("hooks.txt", `${Math.round(performance.now() - start)}\n`);
    await sleep(100);
  }
  while (prompt.includes("HOLD") && !existsSync("finish")) await sleep(20);
  // No model answers faster. onod must have a chance to see the turn.
  await sleep(300);
  const content = [{ type: "thinking", thinking: "a private thought" }, { type: "text", text: "ok reply" }];
  write({ type: "assistant", message: { stop_reason: "end_turn", content } });
  state("done");
}

function startAgain(command) {
  if (command === "/clear") session = `cleared-${process.pid}-${performance.now()}`;
  const context = hook("SessionStart", { source: command.slice(1) });
  appendFileSync("agent.jsonl", `${JSON.stringify({ prompt: command, context })}\n`);
}

if (print) {
  await turn("a prompt of the nested agent");
  process.exit(0);
}

// The shell sets the terminal back while the agent is stopped, and writes over its composer.
process.on("SIGCONT", () => {
  process.stdin.setRawMode(false).setRawMode(true);
  draw();
});

// As Claude Code draws its composer, with a sign for a long paste.
function draw() {
  const rule = "─".repeat(40);
  const breaks = typed.split("\n").length - 1;
  const text = breaks > 10 ? `[Pasted text #1 +${breaks} lines]` : typed.replaceAll("\n", "\r\n  ");
  process.stdout.write(`\x1b[2J\x1b[H${rule}\r\n❯\xa0${text}\x1b7\r\n${rule}\x1b8`);
}

let typed = "";
let pasting = false;
process.stdin.setRawMode(true);
process.stdout.write("\x1b[?2004h");
draw();
appendFileSync("started.txt", hook("SessionStart", { source: "startup" }));
state("idle");

for await (const chunk of process.stdin) {
  for (const part of chunk.toString().split(/(\x1b\[20[01]~|\r|\x03|\x0b|\x15|\x7f)/)) {
    if (part === "\x1b[200~") pasting = true;
    else if (part === "\x1b[201~") pasting = false;
    else if (part === "\x03") {
      state("clear");
      process.exit(0);
    }
    else if (part === "\x15") typed = "";
    else if (part === "\x7f") typed = typed.slice(0, -1);
    else if (part === "\x0b") continue;
    else if (part !== "\r") typed += part;
    else if (pasting) typed += "\n";
    else if (existsSync("swallow")) renameSync("swallow", "swallowed");
    else if (typed) {
      const prompt = typed;
      typed = "";
      draw();
      if (prompt === "/compact" || prompt === "/clear") startAgain(prompt);
      else await turn(prompt);
    }
  }
  draw();
}
