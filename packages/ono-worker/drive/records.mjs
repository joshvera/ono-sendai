// Exercise the production parser, feature negotiation, account transition
// and role changes, with real inbox entries between record operations.
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const mutations = {
  accepts_invalid_task: ["ono-worker/src/inbox", "!scope.test(parsed.head.task) || ", ""],
  advertises_heads_to_legacy: ["host", '&& host.features.includes("records")', ""],
  omits_heads_capability: ["host", 'records ? [...features, "records"] : features', "features"],
  heads_for_other_host: ["records", "who.host !== host || ", ""],
  heads_outside_project: ["records", " || who.assignment.projectId !== project", ""],
  takes_another_session: ["records", " || who.id !== call.session", ""],
  loses_committed_head: ["records", "if (saved) heads.push(saved.head);", ""],
  record_after_transfer: ["records", "holderOf(state, project, owner) !== who.id", "false"],
  renames_record_owner: ["records", "old && old.owner !== owner", "false"],
  record_ignores_parent: ["records", "(old?.record ?? null) !== previous || ", ""],
  record_skips_revision: ["records", " || (old?.revision ?? 0) + 1 !== head.revision", ""],
  rechecks_role_on_retry: ["records", "return reply(written);", 'return refuse("role");'],
  changes_request_at_head: ["records", "old.request !== request", "false"],
  record_on_waiting_offer: ["records", "if (book && (book.status", "if (book?.accepted && (book.status"],
  record_after_close: ["records", 'book.status === "closed" || !book.accepted', "!book.accepted"],
  record_for_old_offer: ["records", " || book.accepted !== offer", ""],
  demands_inbox_for_all: ["records", "!book && offer !== null", "!book"],
  takes_unoffered_start: ["records", "!book && offer !== null", "false"],
  refuses_accepted_start: ["records", "book.accepted !== offer", "true"],
  omits_holder_tasks: ["tabs", "summary + assignment.instructions", "assignment.instructions"],
  loses_record_count: ["records", "records += 1;", ""],
  loses_waiting_count: ["records", "if (waiting && roles.includes(waiting))", "if (false)"],
  truncates_instructions: ["tabs", "if (!fitsShared({ name, instructions }))", "if (false)"],
  loses_tasks_on_wake: ["wakes", "preview(next, session) + wake.text", "wake.text"],
};
const sequence = process.argv[2] === "sequence";
const fault = process.argv[sequence ? 3 : 2];
if (fault) patch(fault, mutations[fault]);
const { Desk } = await import("../../ono-otp/drive/inbox.mjs");
const { Draft } = await import("../../ono-otp/src/draft.ts");
const { assemble } = await import("../../ono-otp/src/wakes.ts");
const { featuresOf, parseHostMessage } = await import("../src/protocol.ts");
const { answerInbox } = await import("../src/inbox.ts");
const id = n => n.toString(16).padStart(64, "0");

function send(d, query, tab = d.eng, host = "h") {
  const { w, project } = d;
  const message = parseHostMessage(JSON.stringify({ type: "inbox", request: "ask", session: tab, project, query }));
  return answerInbox(w.state, host, message, input => w.send(input)
    ? { ok: true, value: { response: w.response } } : { ok: false, error: w.error });
}

function probe(which) {
  const d = new Desk();
  const { w, lead, eng, worker, project, first } = d;
  const features = featuresOf(which === "ALegacy" ? "adopt,inbox" : "adopt,inbox,records");
  w.online("h", features);
  const hello = w.effects.find(e => e.type === "hello");
  if (which === "ALegacy" || which === "AModern") return hello.features.includes("records") ? "Advertised" : "Quiet";
  const ask = (query, tab = eng, host = "h") => {
    const answer = send(d, query, tab, host);
    switch (answer.kind) {
      case "recorded": return answer.request === query.head.request ? "Written" : "Missing";
      case "changed": return "Stale";
      case "refused": return "Denied";
      case "heads": return answer.heads.length === 1 && answer.heads[0].record === id(12) && answer.session === eng ? "Single" : "Empty";
      default: throw new Error(answer.kind);
    }
  };
  const head = { task: first.task, owner: "eng", request: id(10), operation: id(11), record: id(12), revision: 1 };
  const initial = { kind: "record", session: eng, head, previous: null, ordinary: false, offer: null };
  const start = { ...initial, ordinary: true, offer: first.digest };
  const heads = { kind: "heads", task: first.task };
  const accept = () => d.write(eng, { kind: "accept", head: d.book().head, challenges: [] });
  const elsewhere = { ...start, head: { ...head, task: "snow" } };
  switch (which) {
    case "AForeign": w.online("elsewhere", features); return ask(heads, eng, "elsewhere");
    case "AMoved": return ask(heads, w.open(null));
    case "AScope": return ask({ ...initial, head: { ...head, task: "two words" } });
    case "AOldTab": return ask({ ...initial, session: worker });
    case "ARole": d.assign("eng", worker); return ask(initial);
    case "AWaiting": return ask(start);
    case "AAccepted": accept(); return ask(start);
    case "AOther":
      accept();
      d.write(lead, { kind: "amend", head: d.book().head, challenges: [] });
      accept();
      return ask(start);
    case "AClosed":
      accept();
      d.write(eng, { kind: "result", offer: first.digest, head: d.book().head, deliveries: [], challenges: [] });
      d.write(lead, { kind: "close", head: d.book().head, deliveries: [], challenges: [] });
      return ask(start);
    case "AIndependent": return ask({ ...elsewhere, offer: null });
    case "APhantom": return ask(elsewhere);
    case "ACount":
    case "AWaitingCount":
    case "AFull":
    case "APreview": {
      const instructions = "z".repeat(7880);
      if (which === "AFull") d.update({ instructions });
      if (which === "ACount" && ask(initial) !== "Written") return "Empty";
      d.assign("eng", worker);
      const told = w.effects.find(e => e.type === "assign" && e.session === worker)?.assignment.instructions ?? "";
      if (which === "ACount") return told.includes("Tasks with a record: 1") && told.includes("pending") ? "Single" : "Empty";
      if (which === "AWaitingCount") return told.includes("Waiting in the inbox: 1") && told.includes("Tasks with a record: 0") ? "Single" : "Empty";
      if (which === "AFull") return told.includes(instructions) && told.includes("Build") && told.length <= 8000 ? "Single" : "Empty";
      return w.effects.some(e => e.type === "assign" && e.session === worker
        && e.assignment.instructions.includes(first.task) && !e.assignment.instructions.includes(first.digest)) ? "Single" : "Empty";
    }
    case "AWake": {
      const draft = new Draft(w.state, { inputId: "wake", now: w.clock, mailboxLimit: 50 });
      const wake = assemble(draft, eng, [{
        delivery: "followUp", message: "m", target: { session: eng }, createdAt: 0,
        text: "weather\ncheck", source: { type: "signal", kind: "failed", worker, eventId: "event" },
      }], w.clock);
      return wake?.text.includes(first.task) && wake.text.includes("weather") ? "Single" : "Empty";
    }
  }
  if (ask(initial) !== "Written") throw new Error("setup failed");
  const next = { ...head, revision: 2, request: id(20), operation: id(21), record: id(22) };
  const later = { ...initial, previous: head.record, head: next };
  switch (which) {
    case "AReader": return ask(heads);
    case "AOwner": d.assign("ops", eng); return ask({ ...later, head: { ...next, owner: "ops" } });
    case "AParent": return ask({ ...later, previous: id(0) });
    case "ARevision": return ask({ ...later, head: { ...next, revision: 3 } });
    case "ARepeat": d.assign("eng", worker); return ask(initial);
    case "AReused": return ask({ ...initial, head: { ...head, request: id(19) } });
    default: throw new Error(which);
  }
}

class Sequence {
  desk = new Desk();
  constructor() {
    this.desk.w.online("h", featuresOf("adopt,inbox,records"));
  }

  state(seen = "Quiet") {
    const d = this.desk;
    const { w, project, first, eng } = d;
    const answer = send(d, { kind: "heads", task: first.task });
    if (answer.kind !== "heads" || answer.heads.length > 1 || d.wrong) throw new Error("invalid state");
    const record = answer.heads[0]?.record;
    const head = !record ? "Blank" : record === id(12) ? "Began" : record === id(22) ? "Competed"
      : record === id(32) ? "Advanced" : "Missing";
    return {
      seen, head, holds: w.state.projects.get(project).roleBindings.eng === eng,
      accepted: d.book().accepted === first.digest,
    };
  }

  step(event) {
    const d = this.desk;
    const { eng, worker, first } = d;
    const { holds, accepted } = this.state();
    if (event === "Transfer") {
      d.assign("eng", holds ? worker : eng);
      return this.state();
    }
    if (event === "Accept") {
      if (!accepted) d.write(holds ? eng : worker, { kind: "accept", head: d.book().head, challenges: [] });
      return this.state();
    }
    const n = event === "Begin" ? 10 : event === "Compete" ? 20 : 30;
    const head = {
      task: first.task, owner: "eng", request: id(n), operation: id(n + 1),
      record: id(n + 2), revision: event === "Advance" ? 2 : 1,
    };
    const answer = send(d, {
      kind: "record", session: eng, head, previous: event === "Advance" ? id(12) : null,
      ordinary: event === "Begin", offer: event === "Begin" ? first.digest : null,
    });
    return this.state(answer.kind === "recorded" && answer.request === head.request ? "Written"
      : answer.kind === "changed" ? "Stale" : answer.kind === "refused" ? "Denied" : "Missing");
  }
}

let history;
for await (const line of createInterface({ input: process.stdin })) {
  const input = JSON.parse(line);
  if (input.op === "quit") break;
  if (input.op === "reset") {
    if (sequence) history = new Sequence();
    console.log(JSON.stringify({ state: sequence ? history.state() : { seen: "Quiet" } }));
  } else {
    const state = sequence ? history.step(input.args[0]) : { seen: probe(input.args[0]) };
    console.log(JSON.stringify({ outcome: "took", state }));
  }
}
