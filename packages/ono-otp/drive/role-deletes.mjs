// Drives `deletes` in specs/role-change-otp.spock against real `transition` (host.ts and agents.ts).
// The driver keeps only what it asked and heard (`told`, `by_hand`, `wiped`); everything else is read
// directly from ono-otp's state.
import { workerOfCommand } from "#otp/tabs";
import { World } from "./world.ts";

const DELETES = 3;
const REQS = Array.from({ length: DELETES }, (_, r) => r);
const MODES = { Archiving: "archive", Erasing: "erase" };
const FROM_MODE = { archive: "Archiving", erase: "Erasing" };

export function roleDeletes() {
  const w = new World();
  w.online();
  const project = w.project("Ono");
  const lead = w.open(project);
  const worker = w.open(project);
  w.promote(project, lead);
  w.command({ name: "projects_update", args: { projectId: project, workerRoles: { build: "Build" } } });
  w.command({ name: "projects_role", args: { projectId: project, role: "build", session: worker } });

  const requests = new Array(DELETES).fill(null);
  const told = new Array(DELETES).fill("Unasked");
  let by_hand = false;
  let wiped = false;
  let events = 0;

  const session = () => w.state.sessions.get(worker);
  const projectState = () => w.state.projects.get(project);

  const steps = {
    ask(r, mode) {
      const s = session();
      if (!s || s.ended || told[r] !== "Unasked") return false;
      for (let q = 0; q < r; q++) if (told[q] === "Unasked") return false;
      w.command({ name: "agents_delete", args: { agentId: worker, mode: MODES[mode] } });
      const cmd = w.effects.find(effect => effect.type === "host_command");
      if (!cmd) throw new Error("agents_delete on live session produced no host_command");
      requests[r] = cmd.request;
      told[r] = { Waiting: mode };
      return true;
    },
    delete_ended(mode) {
      const s = session();
      if (!s || !s.ended) return false;
      w.command({ name: "agents_delete", args: { agentId: worker, mode: MODES[mode] } });
      if (mode === "Erasing") wiped = true;
      else by_hand = true;
      return true;
    },
    end() {
      const s = session();
      if (!s || s.ended) return false;
      w.hears(worker, `ev${++events}`, { type: "ended", reason: "normal", stranded: false, evidence: null });
      return true;
    },
    answer(r, ok) {
      if (told[r] === "Unasked") return false;
      const request = requests[r];
      w.must({
        type: "host_result",
        request,
        session: worker,
        result: ok ? { type: "ok" } : { type: "failed", reason: "busy" },
      });
      if (typeof told[r] === "object" && "Waiting" in told[r]) {
        told[r] = ok ? { Done: told[r].Waiting } : "Failed";
      }
      return true;
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(`unknown action ${action}`);
      return steps[action](...args);
    },
    snapshot() {
      const s = session();
      const p = projectState();
      const known = new Set(requests.filter(id => id !== null));
      const deletes = [...w.state.pendingHostCommands.values()].filter(
        entry => entry.command.name === "agents_delete" && workerOfCommand(entry) === worker,
      );
      const stored = REQS.map(r => {
        const id = requests[r];
        const entry = id === null ? undefined : w.state.pendingHostCommands.get(id);
        if (!entry || entry.command.name !== "agents_delete") return [r, "NotStored"];
        const mode = FROM_MODE[entry.command.args.mode];
        return [r, entry.confirmed ? { Certain: mode } : { Unanswered: mode }];
      });
      const extra = deletes.filter(entry => !known.has(entry.request));
      if (extra.length > 1) throw new Error(`duplicate manual archive marks stored: ${extra.length}`);
      if (extra.length === 1 && (!extra[0].confirmed || extra[0].command.args.mode !== "archive")) {
        throw new Error(`unexpected extra pending delete: ${JSON.stringify(extra[0])}`);
      }
      const role = p.roleBindings?.build === worker ? "Held"
        : p.lastHolders?.build === worker ? "Last"
        : "Nobody";
      return {
        session: !s ? "Erased" : s.ended ? "Over" : "Running",
        archived: s?.archived === true,
        role,
        stored,
        mark: extra.length === 1,
        told: REQS.map(r => [r, told[r]]),
        by_hand,
        wiped,
      };
    },
  };
}
