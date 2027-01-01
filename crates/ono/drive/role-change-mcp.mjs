// Real, long-lived `ono mcp handoff` driven over stdio for `change_role`.
// The fake Unix socket plays `onod` (replies Done, Refused, ROLE_UNCERTAIN, hangs up,
// observes EOF on cancellation, or disappears when stopped).
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { createInterface } from "node:readline";
import { resolve } from "node:path";

process.chdir(resolve(import.meta.dirname, "../../.."));
const binary = process.argv[2] ?? execFileSync("cargo",
  ["build", "--offline", "--locked", "-p", "ono", "--bin", "ono", "--message-format=json"], { encoding: "utf8" })
  .trim().split("\n").map(line => JSON.parse(line)).find(item => item.executable && item.target.name === "ono").executable;

const ROLE_UNCERTAIN = "Unknown outcome. Check the project before trying again.";
const CHANGE = {
  name: "projects_role",
  arguments: { projectId: "forecast", role: "build", session: "mac:next" },
};

const dir = mkdtempSync("/tmp/role-mcp-");
const socket = dir + "/daemon";

let server = null;
let child = null;
let stdoutLines = null;
let pendingReply = null;
let nextId = 0;

// Active IPC connection accepted by fake onod for the in-flight call.
let currentConn = null;
let currentConnClosed = null;
let extraConnections = [];
let onConnAccepted = null;
let state = null;

function openServer() {
  if (server) return Promise.resolve();
  if (existsSync(socket)) rmSync(socket, { force: true });
  return new Promise((resolveListen, rejectListen) => {
    const s = createServer(conn => {
      let eofResolved = false;
      let resolveEof;
      const eofPromise = new Promise(r => { resolveEof = r; });
      const markEof = () => {
        if (!eofResolved) {
          eofResolved = true;
          resolveEof(true);
        }
      };
      conn.on("end", markEof);
      conn.on("close", markEof);
      conn.on("error", markEof);
      createInterface({ input: conn }).once("line", line => {
        const req = JSON.parse(line);
        if (req.type !== "change_role") {
          throw new Error(`unexpected IPC request for change_role (no status probe allowed): ${line}`);
        }
        state.connections++;
        if (currentConn === null) {
          currentConn = conn;
          currentConnClosed = eofPromise;
          if (onConnAccepted) {
            const cb = onConnAccepted;
            onConnAccepted = null;
            cb();
          }
        } else {
          // A broken client retried after hangup or opened a second connection.
          extraConnections.push(conn);
          conn.end();
        }
      });
    });
    s.once("error", rejectListen);
    s.listen(socket, () => {
      server = s;
      resolveListen();
    });
  });
}

async function closeServer() {
  if (currentConn) {
    currentConn.destroy();
    currentConn = null;
    currentConnClosed = null;
  }
  for (const c of extraConnections.splice(0)) c.destroy();
  if (server) {
    const s = server;
    server = null;
    s.close();
    await once(s, "close");
  }
  if (existsSync(socket)) rmSync(socket, { force: true });
}

async function stopChild() {
  if (child && child.exitCode === null) {
    const done = once(child, "exit");
    child.stdin.end();
    await done;
  }
  child = null;
  stdoutLines = null;
  pendingReply = null;
}

function nextStdoutLine() {
  if (!pendingReply) pendingReply = stdoutLines.next();
  return pendingReply;
}

function takeReply(expectedId) {
  const p = nextStdoutLine();
  pendingReply = null;
  return p.then(({ value, done }) => {
    if (done) throw new Error("ono mcp handoff exited unexpectedly");
    const msg = JSON.parse(value);
    if (msg.id !== expectedId || !msg.result) {
      throw new Error(`unexpected JSON-RPC reply for id ${expectedId}: ${value}`);
    }
    return msg.result;
  });
}

function classify(result) {
  const text = result.content?.[0]?.text ?? "";
  if (!result.isError && text === "Role change accepted.") return "Done";
  if (result.isError && text === ROLE_UNCERTAIN) return "Unsure";
  if (result.isError) return "Refused";
  throw new Error(`unexpected tool reply: ${JSON.stringify(result)}`);
}

const delay = ms => new Promise(r => setTimeout(r, ms));

async function waitForConnection(ms) {
  if (currentConn) return true;
  return new Promise(r => {
    const timer = setTimeout(() => {
      onConnAccepted = null;
      r(false);
    }, ms);
    onConnAccepted = () => {
      clearTimeout(timer);
      r(true);
    };
  });
}

async function step(action) {
  switch (action) {
    case "toggle_daemon": {
      if (state.in_flight) return false;
      if (state.socket_up) {
        await closeServer();
        state.socket_up = false;
      } else {
        await openServer();
        state.socket_up = true;
      }
      return true;
    }
    case "ask": {
      if (state.in_flight) return false;
      const id = ++nextId;
      state.connections = 0;
      state.client_left = false;
      state.onod_saw_eof = false;
      state.worker = "NotThere";
      state.heard = "Nothing";
      currentConn = null;
      currentConnClosed = null;
      child.stdin.write(JSON.stringify({
        jsonrpc: "2.0",
        method: "tools/call",
        id,
        params: { name: "change_role", arguments: CHANGE },
      }) + "\n");
      if (!state.socket_up) {
        const res = await takeReply(id);
        state.heard = classify(res);
        state.in_flight = false;
        return true;
      }
      const connected = await waitForConnection(3000);
      if (!connected) throw new Error("ono mcp handoff did not connect to onod socket");
      state.in_flight = true;
      return true;
    }
    case "reply_done": {
      if (!state.in_flight || state.client_left) return false;
      const conn = currentConn;
      currentConn = null;
      currentConnClosed = null;
      conn.end(JSON.stringify({ type: "done" }) + "\n");
      const res = await takeReply(nextId);
      state.in_flight = false;
      state.worker = "Applied";
      state.heard = classify(res);
      return true;
    }
    case "reply_denied": {
      if (!state.in_flight || state.client_left) return false;
      const conn = currentConn;
      currentConn = null;
      currentConnClosed = null;
      conn.end(JSON.stringify({ type: "error", message: "forbidden" }) + "\n");
      const res = await takeReply(nextId);
      state.in_flight = false;
      state.worker = "Denied";
      state.heard = classify(res);
      return true;
    }
    case "reply_unknown": {
      if (!state.in_flight || state.client_left) return false;
      const conn = currentConn;
      currentConn = null;
      currentConnClosed = null;
      conn.end(JSON.stringify({ type: "error", message: ROLE_UNCERTAIN }) + "\n");
      const res = await takeReply(nextId);
      state.in_flight = false;
      state.worker = "Broke";
      state.heard = classify(res);
      return true;
    }
    case "hang_up": {
      if (!state.in_flight || state.client_left) return false;
      const conn = currentConn;
      currentConn = null;
      currentConnClosed = null;
      conn.end();
      const res = await takeReply(nextId);
      // Give any broken retry a moment to arrive if it raced with stdout.
      await delay(20);
      state.in_flight = false;
      state.worker = "Broke";
      state.heard = classify(res);
      return true;
    }
    case "cancel": {
      if (!state.in_flight || state.client_left) return false;
      const conn = currentConn;
      const closed = currentConnClosed;
      child.stdin.write(JSON.stringify({
        jsonrpc: "2.0",
        method: "notifications/cancelled",
        params: { requestId: nextId },
      }) + "\n");
      const sawEof = await Promise.race([
        closed,
        delay(250).then(() => false),
      ]);
      currentConn = null;
      currentConnClosed = null;
      if (!sawEof) {
        // Release the thread on a mutated build so we can finish observing and diverge cleanly.
        conn.end(JSON.stringify({ type: "done" }) + "\n");
      } else {
        conn.destroy();
      }
      // Check that no JSON-RPC response arrives for the cancelled call.
      const raced = await Promise.race([
        nextStdoutLine().then(() => true),
        delay(40).then(() => false),
      ]);
      if (raced) {
        // Unexpected reply for cancelled call: consume it and surface via heard.
        const res = await takeReply(nextId);
        state.heard = classify(res);
      } else {
        state.heard = "Unheard";
      }
      state.in_flight = false;
      state.client_left = true;
      state.onod_saw_eof = sawEof;
      return true;
    }
    default:
      throw new Error(`unknown action: ${action}`);
  }
}

try {
  for await (const line of createInterface({ input: process.stdin })) {
    const input = JSON.parse(line);
    if (input.op === "quit") break;
    let outcome = "took";
    if (input.op === "reset") {
      await stopChild();
      await closeServer();
      await openServer();
      child = spawn(binary, ["mcp", "handoff"], {
        env: { ...process.env, ONO_SOCKET: socket },
        stdio: ["pipe", "pipe", "inherit"],
      });
      stdoutLines = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
      pendingReply = null;
      nextId = 0;
      state = {
        socket_up: true,
        in_flight: false,
        client_left: false,
        onod_saw_eof: false,
        connections: 0,
        worker: "NotThere",
        heard: "Nothing",
      };
    } else {
      const action = input.action.split("::").at(-1);
      const took = await step(action);
      outcome = took ? "took" : "refused";
    }
    console.log(JSON.stringify({ outcome, state }));
  }
} finally {
  await stopChild();
  await closeServer();
  rmSync(dir, { recursive: true, force: true });
}
