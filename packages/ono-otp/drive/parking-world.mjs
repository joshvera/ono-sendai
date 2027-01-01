import { Account, completed } from "../test/helpers.mjs";
import { tabOf } from "#otp/tabs";

export const features = ["park", "effort", "names"];
export const minute = 60_000;
export const worker = a => a.state.sessions.get(a.worker);
export const project = a => a.state.projects.get(a.projectId);

export function setting(a, parkWhenDone) {
  const projects = new Map(a.state.projects).set(a.projectId, { ...project(a), parkWhenDone });
  a.state = { ...a.state, projects };
}

export function team() {
  const a = Account.team();
  a.tick = 0;
  a.online("h", features);
  setting(a, true);
  return a;
}

export function change(a, fields, id = a.worker) {
  const sessions = new Map(a.state.sessions).set(id, { ...a.state.sessions.get(id), ...fields });
  a.state = { ...a.state, sessions };
}

export function say(a, event, id = a.worker) {
  const session = a.state.sessions.get(id);
  const tab = tabOf(session);
  const sequence = session.sequence + 1;
  const name = tab + ":" + sequence;
  a.must({ type: "event", event: { id: name, session: tab, sequence, event } });
  return name;
}

export const end = (a, reason = "normal", id) => say(a, { type: "ended", reason, stranded: false, evidence: null }, id);
export const ready = a => say(a, { type: "ready" });
export const alarm = a => a.must({ type: "alarm" });
export const pending = (a, name, id = a.worker) => [...a.state.pendingHostCommands.values()]
  .find(p => p.command.name === name && (p.worker ?? p.session) === id);
export const answer = (a, { session, request }, reason) => a.must({
  type: "host_result", session, request, result: reason ? { type: "failed", reason } : { type: "ok" },
});

export function finish(a, { prompt = true, quiet = false, late = false, report = "done", outcome = {}, requestId = "job" + a.state.submissions.size } = {}) {
  ready(a);
  let key;
  if (prompt) {
    a.command({ name: "agents_prompt", args: { agentId: a.worker, requestId, text: "check", quiet } });
    key = a.delivery().key;
  }
  const turn = say(a, { type: "working" });
  if (key) {
    if (late) a.answer(key, { type: "delivered" });
    else a.must({ type: "turn_linked", key, turn });
    a.must({ type: "confirmed", key, gateOpen: false });
  }
  if (report) say(a, { type: "reported", state: report, summary: "result", turn });
  say(a, { ...completed(turn), ...outcome });
  ready(a);
  return { turn, key };
}

export function read(a, reader = a.orchestrator) {
  a.gather();
  a.ready(reader);
  a.answer(a.delivery().key, { type: "delivered" });
}

export function finished() {
  const a = team();
  finish(a);
  read(a);
  return a;
}

export function parking() {
  const a = finished();
  a.pass(5);
  return a;
}

export function parked() {
  const a = parking();
  end(a);
  return a;
}
