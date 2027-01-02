// Real account transitions shared by the recovery walks and their regression tests.
import { decode, encode } from "../../ono-worker/src/store.ts";
import { upgrade } from "#otp/upgrade";
import { tabOf } from "#otp/tabs";
import { alarm, answer, change, end, features, finish, finished, parked, pending, read, ready, say, setting, team, worker } from "./parking-world.mjs";

export const reload = a => { a.state = upgrade(decode(encode(a.state))); };
export function reconnect(a, knows = features) {
  a.offline();
  reload(a);
  a.online("h", knows);
}

export const wake = (a, agentId = a.worker) => a.run("agents_wake", { agentId });
export const opening = a => pending(a, "agents_wake");
export const erase = (a, agentId) => a.command({ name: "agents_delete", args: { agentId, mode: "erase" } });

/** An ended worker with two tabs, its ended successor, and the worker now on the conversation. */
export function chain() {
  const a = parked();
  const first = a.worker;
  wake(a);
  answer(a, opening(a));
  ready(a);
  const alias = tabOf(worker(a));
  end(a);
  wake(a);
  const middle = a.sent("host_command")[0];
  answer(a, middle);
  end(a, "normal", middle.session);
  const create = { projectId: a.projectId, idempotencyKey: "successor", sessionId: middle.session };
  a.command({ name: "agents_create", args: create });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  finish(a);
  read(a);
  a.pass(5);
  return { a, first, alias, middle: middle.session, create };
}

/** The subscription survives under the role of the supervisor's project. */
export function transfer(a, on = ["failed"]) {
  const other = a.project("Forest");
  const reader = a.open(other);
  const lead = a.open(other);
  a.command({ name: "agents_supervise", args: { supervisor: lead, worker: a.worker, on, delivery: "steer" } });
  end(a, "normal", lead);
  return { other, reader };
}

export const group = (a, name) =>
  a.command({ name: "projects_update", args: { projectId: a.projectId, placement: { group: name } } });

export function split() {
  const a = team();
  const neighbor = a.worker;
  a.command({ name: "agents_create", args: {
    idempotencyKey: "split", projectId: a.projectId, harness: "claude", workspace: "file://h/w",
    placement: { splitWith: neighbor },
  } });
  a.worker = a.response.session.id;
  answer(a, pending(a, "agents_create"));
  a.command({ name: "projects_update", args: { projectId: a.projectId, workerRoles: { checks: "verify" } } });
  a.command({ name: "projects_role", args: { projectId: a.projectId, role: "checks", session: a.worker } });
  end(a, "normal", neighbor);
  finish(a);
  read(a);
  a.pass(5);
  end(a);
  group(a, "Updated");
  return a;
}

// Before parking, ono-worker processed these events normally but left the new fields in the stored row untouched.
// Preserve those fields across the intervening inputs and use the actual upgrade path on the way back.
export function older(a, events) {
  const { done, opening, parkAt } = worker(a);
  for (const event of events) say(a, event);
  change(a, { done, opening, parkAt });
  reload(a);
}

export const block = [
  { type: "blocked", on: "permission", record: null }, { type: "unblocked", record: null }, { type: "ready" },
];
export const late = (a, session) => a.must({ type: "clear_failed", key: { session, attempt: "typed" } });

export const questions = a => a.state.mailbox.filter(m => m.source.worker === a.worker && m.source.kind === "blocked");

export function oldFailure(a) {
  const held = questions(a);
  answer(a, opening(a), "missing");
  // The previous worker recorded the failure but left the question in the mailbox.
  a.state = { ...a.state, mailbox: [...held, ...a.state.mailbox] };
  reload(a);
}


// Each walk observes state and effects of the real transition. A refused command is an
// observable result here. Disabled actions have their own guards in the models.
function family() {
  const { a, first, alias, middle, create } = chain();
  const names = { First: first, Alias: alias, Middle: middle };
  let refused = false, opened = false, replayed = false;
  return {
    step(action, [arg]) {
      const before = a.state.sessions.size;
      refused = false;
      replayed = false;
      switch (action) {
        case "create_from":
          refused = !a.run("agents_create", { sessionId: names[arg], projectId: a.projectId, idempotencyKey: "another" });
          break;
        case "wake_first": refused = !wake(a, first); break;
        case "restore_first": refused = !a.send({ type: "restart", session: first }); break;
        case "repeat_create":
          a.command({ name: "agents_create", args: create });
          replayed = !a.response.created && a.response.session.id === a.worker;
          break;
        case "erase_middle": erase(a, middle); break;
        case "close": end(a); break;
        case "resume": if (!wake(a)) return false; break;
        case "answer":
          answer(a, opening(a), arg ? undefined : "missing");
          if (arg) ready(a);
          break;
        case "reconnect": reconnect(a); break;
        default: throw new Error(action);
      }
      opened = a.state.sessions.size > before;
      return true;
    },
    snapshot() {
      const s = worker(a);
      return {
        phase: s.ended ? "Ended" : { parking: "Closing", parked: "Parked", resuming: "Opening" }[s.compute] ?? "Attached",
        middle: a.state.sessions.has(middle),
        live: [...a.state.sessions.values()].filter(t => t.id !== a.orchestrator && !t.ended).length,
        refused, opened, replayed,
      };
    },
  };
}

function returning() {
  const a = split();
  group(a, "Grove");
  const { other, reader } = transfer(a);
  a.ready(reader);
  const role = () => [...a.state.supervisions.values()].find(s => s.worker === a.worker && s.target.orchestratorOf === other);
  const place = p => p?.splitWith ? "Beside" : p?.group;
  let sent = "Beside";
  return {
    step(action) {
      switch (action) {
        case "change_group": group(a, "Lake"); break;
        case "only_completions": {
          a.command({ name: "agents_unsupervise", args: { supervisionId: role().id } });
          const lead = a.open(other);
          a.command({ name: "agents_supervise", args: { supervisor: lead, worker: a.worker, on: ["completed"] } });
          end(a, "normal", lead);
          break;
        }
        case "give_the_role": a.promote(other, reader); break;
        case "open": if (!wake(a)) return false; break;
        case "question": say(a, block[0]); break;
        case "allow": say(a, block[1]); break;
        case "ok": answer(a, opening(a)); break;
        case "ready": ready(a); break;
        case "refusal": answer(a, opening(a), "missing"); break;
        case "load_old_failure": oldFailure(a); break;
        case "end": end(a); break;
        case "clear_failure": {
          // The model supplies a matching dirty attempt. Include a stale stored hold for a gone
          // tab so the drive distinguishes the tab guard from the active-attempt guard.
          const session = tabOf(worker(a));
          const uncleared = a.state.uncleared;
          a.state = { ...a.state, uncleared: [...uncleared, { state: "dirty", key: { session: worker(a).id, attempt: "typed" } }] };
          late(a, session);
          a.state = { ...a.state, uncleared };
          break;
        }
        case "reconnect": reconnect(a); break;
        default: throw new Error(action);
      }
      const open = a.sent("host_command").find(p => p.command.name === "agents_wake");
      if (action === "open" || (action === "reconnect" && opening(a))) sent = place(open?.placement) ?? "Missing";
      return true;
    },
    snapshot() {
      const s = worker(a);
      const failures = a.state.mailbox.filter(m => m.source.worker === s.id && m.source.kind === "failed");
      const once = project => failures.filter(m => m.target.orchestratorOf === project).length === 1;
      const awaiting = s.blocks.size ? "Question" : "Pending";
      const stage = s.ended ? "Over" : s.compute === "resuming" ? opening(a) ? awaiting : "Accepted"
        : s.compute !== "parked" ? "Awake" : tabOf(s) !== s.id ? "TooSoon" : failures.length ? "Refused" : "Asleep";
      return {
        stage, sent, project: place(a.state.projects.get(a.projectId).placement), stored: place(s.placement),
        standing: questions(a).length > 0,
        clear_failed: a.state.failedClears.has(s.id),
        interested: role()?.on.includes("failed"), holder: a.state.projects.get(other).orchestrator.session === reader,
        own: once(a.projectId), other: once(other),
        reading: a.state.inFlight.some(p => p.key.session === reader && p.mail.source.type === "wake"
          && failures.some(m => p.mail.source.events.includes(m.source.eventId))),
      };
    },
  };
}

function result() {
  const a = finished();
  setting(a, false);
  a.command({ name: "agents_unsupervise", args: { worker: a.worker } });
  const offset = worker(a).sequence - 1;
  let checked = false, interrupted = false;
  return {
    step(action) {
      switch (action) {
        case "rollback": older(a, block); interrupted = true; break;
        case "load": reload(a); break;
        case "ready_again": ready(a); break;
        case "enable_and_wait":
          setting(a, true);
          alarm(a);
          a.pass(5);
          checked = true;
          break;
        default: throw new Error(action);
      }
      return true;
    },
    snapshot() {
      const s = worker(a);
      return {
        sequence: s.sequence - offset, through: s.done ? s.done.through - offset : 0,
        interrupted, checked, closing: !!pending(a, "agents_park"),
      };
    },
  };
}

export const make = (_, model) => ({ family, return: returning, result })[model]();
