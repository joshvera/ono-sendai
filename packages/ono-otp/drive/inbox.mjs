// RFD 0017. Only the part on the host (the digest and caller evidence) is supplied here.
import { isDeepStrictEqual } from "node:util";
import { Draft } from "#otp/draft";
import { holderOf } from "#otp/holders";
import { tasks, waitsFor } from "#otp/inbox";
import { addTab } from "#otp/tabs";
import { HOST, World } from "./world.ts";

const id = n => n.toString(16).padStart(64, "0");
const missing = id(0);
const offer = { kind: "offer", as: "research", home: "eng" };
const decide = (...ids) => ({
  kind: "decide", deliveries: ids.map((delivery, i) => ({ delivery, verdict: i ? "sent_back" : "taken" })),
});
const status = { offered: "Offered", accepted: "Accepted", declined: "Declined", returned: "Returned", closed: "ClosedTask" };

export class Desk {
  w = new World();
  n = 0;
  wrong = false;

  constructor() {
    this.w.online();
    this.project = this.w.project("Forecast");
    this.update({ workerRoles: { research: "Ask", eng: "Build", ops: "Check" } });
    this.lead = this.w.open(this.project);
    this.eng = this.w.open(this.project);
    this.ops = this.w.open(this.project);
    this.worker = this.w.open(this.project);
    this.assign("research", this.lead);
    this.assign("eng", this.eng);
    this.assign("ops", this.ops);
    this.first = this.call(this.lead, offer);
    this.wrong = this.submit(this.first) !== "Written";
  }

  update(fields) {
    this.w.command({ name: "projects_update", args: { projectId: this.project, ...fields } });
  }

  assign(role, session) {
    this.w.command({ name: "projects_role", args: { projectId: this.project, role, session } });
  }

  end(session) {
    this.w.hears(session, "end-" + session, { type: "ended", reason: "normal", stranded: false, evidence: null });
  }

  wake(session) {
    this.end(session);
    this.w.command({ name: "agents_wake", args: { agentId: session } });
    return [...this.w.state.sessions.keys()].at(-1);
  }

  newTab(session) {
    // As in test/tabs.test.mjs, no command opens the second tab yet.
    const draft = new Draft(this.w.state, { now: this.w.clock, inputId: "next", mailboxLimit: 50 });
    addTab(draft, session, "second-tab");
    this.w.state = draft.next;
    return "second-tab";
  }

  book() {
    return tasks(this.w.state, this.project).get(this.first.task);
  }

  call(tab, write, extra = {}) {
    const digest = id(++this.n);
    return { tab, host: HOST, project: this.project, first: tab, conversation: "talk-" + tab,
      task: "rain", operation: "op-" + this.n, digest, write, ...extra };
  }

  submit(call) {
    const { project, task, operation, digest } = call;
    const before = this.w.state;
    const prior = [...before.inbox.values()].filter(e => e.project === project && e.task === task);
    const saved = prior.find(e => e.operation === operation);
    if (!this.w.send({ type: "inbox", call })) {
      return this.w.refused === "idempotencyConflict" ? "Collision" : "Refused";
    }
    const position = saved?.position ?? prior.length + 1;
    const expected = { project, task, operation, digest: saved?.digest ?? digest, position };
    if (this.w.effects.length || !isDeepStrictEqual(this.w.response?.receipt, expected)) return "Wrong";
    if (saved) return before === this.w.state ? "SameReceipt" : "Wrong";
    const entry = [...this.w.state.inbox.values()].at(-1);
    return this.w.state.inbox.size === before.inbox.size + 1 && entry?.digest === digest && entry.position === position
      && isDeepStrictEqual(entry.write, call.write) ? "Written" : "Wrong";
  }

  // A failed prefix must itself diverge, even when the last request is refused.
  write(tab, write, extra) {
    const call = this.call(tab, write, extra);
    if (this.submit(call) !== "Written") this.wrong = true;
    return call.digest;
  }

  step(action, [kind, first]) {
    const task = this.book();
    if (task.entries.size >= 6) return false;
    const head = first ? this.first.digest : task.head;
    const challenges = [...task.questions.keys()];
    const deliveries = [...task.deliveries.keys()];
    const against = { head, challenges: [] };
    const send = (tab, write) => this.submit(this.call(tab, write)) === "Written";
    switch (kind) {
      case "Amend": return send(this.lead, { kind: "amend", ...against });
      case "Accept": case "Decline": return send(this.eng, { kind: kind.toLowerCase(), ...against });
      case "Result": return send(this.eng, { kind: "result", ...against, offer: task.accepted ?? missing, deliveries });
      case "Close": return send(this.lead, { kind: "close", head, challenges, deliveries });
      case "Ask": return send(this.ops, { kind: "challenge", as: "ops", target: task.offer.digest });
      case "Reply": return send(this.lead, { kind: "answer", challenges });
      case "Deliver": return send(this.worker, { kind: "deliver", offer: task.offer.digest });
      case "Decide": return send(this.eng, decide(...deliveries));
      default: throw new Error(action + ": " + kind);
    }
  }

  snapshot() {
    const task = this.book();
    const index = digest => task.entries.get(digest)?.position ?? 0;
    const turn = waitsFor(task);
    return {
      status: status[task.status], count: task.entries.size, head: index(task.head),
      turn: turn === task.home ? "Home" : turn === task.offering ? "Offering" : "Nobody",
      offer: index(task.offer.digest), accepted: index(task.accepted),
      questions: task.questions.size, deliveries: task.deliveries.size,
    };
  }
}

export function inbox(model) {
  if (model === "inbox_task") return new Desk();
  if (model === "inbox_race") return race();
  let result = "Refused";
  return {
    step(_action, [p]) {
      const d = new Desk();
      result = attempt(d, p);
      if (d.wrong) result = "Wrong";
      return true;
    },
    snapshot: () => ({ result }),
  };
}

function race() {
  const d = new Desk();
  const { eng, worker, w, first } = d;
  const actors = { East: eng, West: worker };
  const side = id => id === eng ? "East" : id === worker ? "West" : "Vacant";
  const holder = () => holderOf(w.state, d.project, "eng");
  let reply = "Refused";
  return {
    step(action, [who, agrees]) {
      if (action === "transfer") d.assign("eng", holder() === eng ? worker : eng);
      else {
        const write = { kind: agrees ? "accept" : "decline", head: first.digest, challenges: [] };
        reply = d.submit(d.call(actors[who], write, { operation: "decision", digest: id(agrees ? 2 : 3) }));
      }
      return true;
    },
    snapshot() {
      const [, entry] = d.book().entries.values();
      const saved = !entry ? "Undecided" : entry.write.kind === "accept" ? "Agree" : "RefuseWork";
      return { holder: side(holder()), author: entry ? side(entry.session) : "East", saved, reply };
    },
  };
}

// Vary one condition of the last operation. The prefixes use the same account
// commands, transitions and IDs as the multi-step drive above.
function attempt(d, p) {
  const { w, lead, eng, ops, worker, first, project } = d;
  const target = first.digest;
  const against = { head: target, challenges: [] };
  const accept = { kind: "accept", ...against };
  const amend = { kind: "amend", ...against };
  const close = { kind: "close", ...against, deliveries: [] };
  const delivery = { kind: "deliver", offer: target };
  const ask = { kind: "challenge", as: "ops", target };
  const answer = (...challenges) => ({ kind: "answer", challenges });
  const result = head => ({ kind: "result", head, challenges: [], deliveries: [], offer: target });
  const send = (tab, write, extra) => d.submit(d.call(tab, write, extra));
  const deliver = () => d.write(worker, delivery);
  const question = () => d.write(ops, ask);
  const newTask = { task: "snow" };
  const has = (condition) => condition ? "Written" : "Wrong";
  const hinted = (digest, ...roles) => {
    const found = [...w.state.inboxHints.values()].filter(h => h.project === project && h.digest === digest);
    return has(isDeepStrictEqual(found.map(h => h.role).sort(), roles.sort()));
  };

  switch (p) {
    case "PMember": return send(w.open(null), delivery);
    case "POwner":
      d.assign("eng", worker);
      return send(eng, accept);
    case "POtherHost": return send(worker, delivery, { host: "different" });
    case "POldTab":
      d.newTab(worker);
      return send(worker, delivery);
    case "PNewTab": return d.submit({ ...first, tab: d.newTab(lead) });
    case "PEnded":
      d.end(worker);
      return send(worker, delivery);
    case "PArchived":
      w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
      return send(worker, delivery);
    case "PSuspended":
      d.update({ archived: true });
      return send(worker, delivery);
    case "PVacant":
      d.assign("eng", null);
      return send(lead, offer, newTask);
    case "PExisting": return send(lead, offer);
    case "PUndefined": return send(lead, { ...offer, home: "absent" }, newTask);
    case "PSelf": return send(lead, { ...offer, home: "research" }, newTask);
    case "PNamed": return send(lead, { kind: "offer", home: "eng" }, newTask);
    case "PNamedChallenge": return send(ops, { kind: "challenge", target });
    case "POtherName": return send(ops, { ...ask, as: "eng" });
    case "PComposed": {
      d.assign("eng", ops);
      const id = d.write(ops, { ...ask, as: "eng" });
      return has(d.book().questions.get(id)?.from === "eng");
    }
    case "PSameSession":
      d.assign("eng", lead);
      return send(lead, accept, { first: "changed", conversation: "another" });
    case "PLine": return send(eng, accept, { first: first.first });
    case "PTalk": return send(eng, { ...accept, kind: "decline" }, { conversation: first.conversation });
    case "PNoLine": return send(worker, delivery, { first: "" });
    case "PNoTalk": return send(worker, delivery, { conversation: "" });
    case "PEarlier": {
      d.assign("research", ops);
      const head = d.write(ops, amend);
      d.assign("research", lead);
      d.assign("eng", lead);
      return send(lead, { ...accept, head });
    }
    case "POtherOffer": {
      const head = d.write(lead, { ...amend, head: d.write(eng, accept) });
      return send(eng, { ...result(head), offer: head });
    }
    case "PReplay":
      w.command({ name: "projects_move", args: { sessions: [lead], projectId: w.project("Lake") } });
      return d.submit(first);
    case "PConflict": {
      const write = decide(deliver());
      const call = d.call(eng, write);
      if (d.submit(call) !== "Written") return "Wrong";
      const changed = { ...write, deliveries: [{ ...write.deliveries[0], verdict: "sent_back" }] };
      return send(eng, changed, { operation: call.operation });
    }
    case "PSuccessor": return d.submit({ ...first, tab: d.wake(lead) });
    case "PAnotherTask": return send(lead, offer, { ...newTask, operation: first.operation });
    case "PRepeatedHint":
      d.write(lead, amend);
      return d.submit(first);
    case "PText": return send(worker, { ...delivery, text: "Private entry" });
    case "PChallengeSelf": return send(lead, { ...ask, as: "research" });
    case "PQuestionTarget": return send(ops, { ...ask, target: deliver() });
    case "PAnotherRole": return send(eng, { ...accept, challenges: [question()] });
    case "PAddressed": {
      const q = question();
      d.assign("eng", lead);
      const id = d.write(lead, answer(q));
      return has(d.book().entries.get(id)?.role === "research" && !d.book().questions.has(q));
    }
    case "PMissingQuestion": return send(lead, { ...amend, challenges: [missing] });
    case "PSpentQuestion": {
      const q = question();
      d.write(lead, answer(q));
      return send(lead, { ...amend, challenges: [q] });
    }
    case "PAnswersQuestion": {
      const q = question(), other = question();
      d.write(lead, answer(q));
      return has(isDeepStrictEqual([...d.book().questions.keys()], [other]));
    }
    case "PCloseQuestion":
      question();
      return send(lead, close);
    case "PDropHome": case "PDropMaker": case "PDropAsking": case "PDropClosed": {
      const role = p === "PDropMaker" ? "research" : p === "PDropAsking" ? "ops" : "eng";
      if (p === "PDropAsking") question();
      if (p === "PDropClosed") d.write(lead, close);
      d.assign(role, null);
      const args = { projectId: project, workerRoles: { [role]: null } };
      if (w.send({ type: "command", command: { name: "projects_update", args } })) return "Written";
      return w.refused === "invalid_argument" && w.error.reason.includes(first.task) ? "Refused" : "Wrong";
    }
    case "PNotOffer": return send(worker, { ...delivery, offer: d.write(eng, accept) });
    case "PNotOwn": return send(ops, { ...delivery, previous: deliver() });
    case "PSpentDelivery": {
      const previous = deliver();
      d.write(eng, decide(previous));
      return send(worker, { ...delivery, previous });
    }
    case "PCorrected": {
      const previous = deliver();
      const corrected = d.write(worker, { ...delivery, previous });
      return has(isDeepStrictEqual([...d.book().deliveries.keys()], [corrected]) && d.book().entries.has(previous));
    }
    case "PLimit": {
      let previous = deliver();
      for (let i = 1; i < 10; ++i) previous = d.write(worker, { ...delivery, previous });
      return send(worker, { ...delivery, previous });
    }
    case "PNotHome": return send(ops, decide(deliver()));
    case "PMixed": return send(lead, { ...answer(question()), deliveries: decide(deliver()).deliveries });
    case "PBothWays": return send(eng, { ...decide(deliver()), challenges: [question()] });
    case "PEmpty": return send(eng, decide());
    case "PMissingDelivery": return send(eng, decide(missing));
    case "PBadVerdict": return send(eng, { kind: "decide", deliveries: [{ delivery: deliver(), verdict: "maybe" }] });
    case "PResultDelivery": {
      const head = d.write(eng, accept);
      deliver();
      return send(eng, result(head));
    }
    case "PCloseDelivery":
      deliver();
      return send(lead, close);
    case "PPartial": {
      const seen = deliver();
      deliver();
      return send(lead, { ...close, deliveries: [seen] });
    }
    case "PLate":
      d.write(eng, result(d.write(eng, accept)));
      return send(worker, delivery);
    case "PVerdict": return send(eng, decide(deliver(), d.write(ops, delivery)));
    case "PAnswersDelivery": {
      const a = deliver(), b = deliver();
      d.write(eng, decide(a));
      return has(isDeepStrictEqual([...d.book().deliveries.keys()], [b]));
    }
    case "PDuplicate": {
      const a = deliver();
      return send(eng, decide(a, a));
    }
    case "PAuthor": {
      const tab = d.wake(worker);
      w.command({ name: "agents_update", args: { agentId: tab, name: "Juniper" } });
      const digest = d.write(tab, delivery, { first: worker, conversation: "rainfall" });
      w.command({ name: "agents_update", args: { agentId: tab, name: "Maple" } });
      const e = d.book().entries.get(digest);
      return has(e?.session === tab && e.name === "Juniper" && e.resumedFrom === worker
        && e.first === worker && e.conversation === "rainfall");
    }
    case "PHints": {
      const challenges = [question(), d.write(eng, { ...ask, as: "eng" })];
      return hinted(d.write(lead, { ...amend, challenges }), "ops", "eng");
    }
    case "PPing": return hinted(deliver(), "eng");
    case "PHeld": {
      const digest = d.write(ops, delivery);
      return has(d.book().entries.get(digest)?.role === "ops");
    }
    case "PEcho": return hinted(d.write(eng, delivery));
    case "PNoHint": return hinted(d.write(eng, accept));
    case "PNoDecisionHint": return hinted(d.write(eng, decide(deliver())));
    case "PDeclinedHint": return hinted(d.write(eng, { ...accept, kind: "decline" }), "research");
    case "PResultHint": return hinted(d.write(eng, result(d.write(eng, accept))), "research");
    case "PAskedHint": return hinted(question(), "research");
    default: throw new Error("unknown inbox probe " + p);
  }
}
