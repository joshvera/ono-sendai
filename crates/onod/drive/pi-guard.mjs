// Spock stdio driver for `crates/ono-harnesses/src/extension.ts` (`pi_guard`).
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const source = readFileSync(
  resolve(import.meta.dirname, "../../ono-harnesses/src/extension.ts"),
  "utf8",
);

async function makeRig() {
  const dir = mkdtempSync(join(tmpdir(), "ono-pi-guard-drive-"));
  const ono = join(dir, "ono");
  writeFileSync(ono, `#!${process.execPath}\nprocess.stdin.resume();\n`);
  chmodSync(ono, 0o755);
  const extPath = join(dir, "extension.ts");
  writeFileSync(extPath, source.replace('"__ONO__"', () => JSON.stringify(ono)));

  process.env.ONO_AUTO_COMPACT_TOKENS = "150000";
  const { default: install } = await import(`${extPath}?t=${Date.now()}-${Math.random()}`);
  const handlers = new Map();
  install({
    on: (event, handler) =>
      handlers.set(event, [...(handlers.get(event) ?? []), handler]),
  });

  let usage = "Unknown";
  let pending = null;
  let staleQueue = [];
  let compactCalls = 0;
  let settleDropCount = 0;
  let settleFailCount = 0;
  let probing = null;
  let sawDouble = false;
  let sawStaleClear = false;
  let stuckAfterSettle = false;
  let stuckAfterStart = false;
  let triggersWithoutProgress = 0;

  const tokensOf = u =>
    u === "Unknown" ? null : u === "BelowLimit" ? 100_000 : 160_000;

  const ctx = {
    cwd: dir,
    sessionManager: { getSessionId: () => "c", getSessionFile: () => undefined },
    isIdle: () => true,
    getContextUsage: () => ({
      tokens: tokensOf(usage),
      contextWindow: 200_000,
      percent: null,
    }),
    compact: opts => {
      if (probing) {
        probing(opts);
        return;
      }
      compactCalls += 1;
      if (pending !== null) sawDouble = true;
      pending = opts;
    },
  };

  const emit = async (event, payload = {}) => {
    for (const handler of handlers.get(event) ?? []) {
      await handler({ type: event, ...payload }, ctx);
    }
  };

  const view = () => ({
    usage,
    compacting: pending !== null,
    triggers_without_progress: Math.min(triggersWithoutProgress, 2),
    saw_double_trigger: sawDouble,
    saw_stale_gen_clear: sawStaleClear,
    stuck_after_settle: stuckAfterSettle,
    stuck_after_start: stuckAfterStart,
  });

  return {
    cleanup: () => rmSync(dir, { recursive: true, force: true }),
    view,
    async step(action, args = []) {
      switch (action) {
        case "PiGuard::set_usage": {
          usage = args[0];
          if (usage === "BelowLimit") {
            triggersWithoutProgress = 0;
          } else if (usage === "Unknown") {
            // Unknown usage must never trigger compaction or clear a retry block.
            const before = compactCalls;
            await emit("agent_settled", { aborted: false });
            if (compactCalls > before) triggersWithoutProgress += 1;
          }
          break;
        }
        case "PiGuard::maybe_compact": {
          const before = compactCalls;
          await emit("message_end", {
            message: { role: "assistant", stopReason: "stop" },
          });
          await emit("agent_settled", { aborted: false });
          if (compactCalls > before) triggersWithoutProgress += 1;
          break;
        }
        case "PiGuard::settle_compact": {
          const dropped = Boolean(args[0]);
          if (pending === null) return "took";
          const current = pending;
          pending = null;
          if (dropped) {
            const mode = settleDropCount++ % 2;
            usage = "BelowLimit";
            triggersWithoutProgress = 0;
            if (mode === 0) {
              current.onComplete?.({});
            } else {
              await emit("session_compact");
              staleQueue.push(current);
            }
            // Probe that activeGen and blockedUntilBelow were cleared.
            let probeOpts = null;
            probing = opts => { probeOpts = opts; };
            usage = "AtOrAboveLimit";
            await emit("agent_settled", { aborted: false });
            probing = null;
            if (probeOpts === null) {
              stuckAfterSettle = true;
            } else {
              usage = "BelowLimit";
              probeOpts.onComplete?.({});
            }
            usage = "BelowLimit";
          } else {
            const savedUsage = usage;
            const mode = settleFailCount++ % 4;
            if (mode === 0) {
              current.onError?.(new Error("fail"));
            } else if (mode === 1) {
              current.onComplete?.({});
            } else if (mode === 2) {
              await emit("session_compact_failed");
              staleQueue.push(current);
            } else {
              await emit("session_compact");
              staleQueue.push(current);
            }
            // Verify onError/no-op -> null usage (agent_settled) -> 160_000 does NOT retry.
            if (savedUsage === "AtOrAboveLimit") {
              usage = "Unknown";
              await emit("agent_settled", { aborted: false });
              usage = "AtOrAboveLimit";
              const before = compactCalls;
              await emit("agent_settled", { aborted: false });
              if (compactCalls > before) triggersWithoutProgress += 1;
              usage = savedUsage;
            }
            // Probe that activeGen was cleared (not stuck) after settling.
            if (pending === null) {
              let probeOpts = null;
              probing = opts => { probeOpts = opts; };
              usage = "BelowLimit";
              await emit("agent_settled", { aborted: false });
              usage = "AtOrAboveLimit";
              await emit("agent_settled", { aborted: false });
              probing = null;
              if (probeOpts === null) {
                stuckAfterSettle = true;
              } else if (savedUsage === "BelowLimit") {
                usage = "BelowLimit";
                probeOpts.onComplete?.({});
              } else if (mode === 0 || mode === 2 || savedUsage === "AtOrAboveLimit") {
                probeOpts.onError?.(new Error("probe-restore"));
              } else {
                usage = "BelowLimit";
                probeOpts.onComplete?.({});
              }
              usage = savedUsage;
            }
          }
          break;
        }
        case "PiGuard::session_start": {
          if (pending !== null) staleQueue.push(pending);
          pending = null;
          usage = "Unknown";
          triggersWithoutProgress = 0;
          await emit("session_start");
          // Probe that session_start cleared activeGen and blockedUntilBelow.
          let probeOpts = null;
          probing = opts => { probeOpts = opts; };
          usage = "AtOrAboveLimit";
          await emit("agent_settled", { aborted: false });
          probing = null;
          if (probeOpts === null) {
            stuckAfterStart = true;
          } else {
            usage = "BelowLimit";
            probeOpts.onComplete?.({});
          }
          usage = "Unknown";
          break;
        }
        case "PiGuard::stale_callback": {
          if (staleQueue.length === 0) return "took";
          const old = staleQueue.shift();
          old.onComplete?.({});
          old.onError?.(new Error("stale"));
          // Verify activeGen stays intact if a newer compaction is in flight
          // (including after session_compact / session_compact_failed / session_start).
          if (pending !== null) {
            const savedUsage = usage;
            let cleared = false;
            probing = () => { cleared = true; };
            usage = "AtOrAboveLimit";
            await emit("agent_settled", { aborted: false });
            probing = null;
            usage = savedUsage;
            if (cleared) sawStaleClear = true;
          }
          break;
        }
        default:
          return "refused";
      }
      return "took";
    },
  };
}

let rig = null;
const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  if (!line.trim()) continue;
  const req = JSON.parse(line);
  if (req.op === "reset") {
    rig?.cleanup();
    rig = await makeRig();
    process.stdout.write(JSON.stringify({ outcome: "took", state: rig.view() }) + "\n");
  } else if (req.op === "step") {
    const outcome = await rig.step(req.action, req.args);
    process.stdout.write(JSON.stringify({ outcome, state: rig.view() }) + "\n");
  } else if (req.op === "quit") {
    rig?.cleanup();
    break;
  }
}
