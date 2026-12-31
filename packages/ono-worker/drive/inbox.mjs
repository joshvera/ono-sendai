// RFD 0017. Use the same desk as handoff-commits, and go through the
// host parser, account query handler, persisted transition and effects.
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const broken = {
  drops_note_on_downgrade: ["inbox", "if (!id || !draft.online(id) || !draft.knows(id, \"inbox\")) continue;", "if (!id || !draft.online(id) || !draft.knows(id, \"inbox\")) { if (draft.next.hosts.get(\"h\").features) draft.next.inboxHints = new Map(); continue; }"],
  retry_rearms_hint: ["inbox", "return receipt(state, saved);", "return receipt({ ...state, inboxHints: new Map([[saved.digest, { project, role: saved.write.home, digest }]]) }, saved);"],
  transfer_keeps_original_address: ["inbox", "message: draft.id(\"wake\"), session: id, attempt:", "message: draft.id(\"wake\"), session: [...draft.next.sessions.keys()][1], attempt:"],
  greets_legacy: ["host", "host.features.includes(\"inbox\") ? [...KNOWN, \"inbox\"] : KNOWN", "[...KNOWN, \"inbox\"]"],
  no_inbox_handshake: ["host", "host.features.includes(\"inbox\") ? [...KNOWN, \"inbox\"] : KNOWN", "KNOWN"],
  reads_after_move: ["inbox", "|| session.assignment.projectId !== project || !state.projects.has(project)", "|| !state.projects.has(project)"],
  reads_other_host: ["inbox", "session.host !== host || session.ended", "session.ended"],
  reads_old_tab: ["tabs", "owner && tabOf(owner) === tab ? owner : undefined", "owner"],
  reads_after_end: ["inbox", "|| session.ended || session.archived", "|| session.archived"],
  reads_archived: ["inbox", "|| session.archived || session.adoption", "|| session.adoption"],
  reads_neighbor: ["inbox", "entry.project !== project || (only", "(only"],
  reads_uncommitted: ["inbox", "else if (book.entries.has(query.digest)) found.push(view(name, book, query.digest));", "else found.push(view(name, book));"],
  digest_reads_whole_task: ["inbox", "found.push(view(name, book, query.digest));", "found.push(view(name, book));"],
  drops_entry: ["inbox", "if (query.kind === \"task\") found.push(view(name, book));", "if (query.kind === \"task\") found.push(view(name, book, book.head));"],
  omits_addressed: ["inbox", "some(q => q.to === role)", "some(() => false)"],
  forgets_answer: ["inbox", "e.write.kind === \"challenge\" && e.role === role", "false"],
  omits_offering: ["inbox", "|| book.offering === role) return true;", ") return true;"],
  omits_delivery: ["inbox", "if (book.home === role && book.deliveries.size > 0) return true;", ""],
  omits_return: ["inbox", "waiting_for: waitsFor(book)", "waiting_for: book.home"],
  oldest_closed: ["inbox", "for (const e of closed.reverse())", "for (const e of closed)"],
  all_roles_see_closed: ["inbox", "if (book && visible(book, query.role)) {", "if (book) {"],
  only_with_hint: ["inbox", "book.status !== \"closed\" && visible(book, query.role)", "state.inboxHints.size && book.status !== \"closed\" && visible(book, query.role)"],
  loses_second_role: ["inbox", "visible(book, query.role)) found.push", "visible(book, rolesOf(state, session)[0] ?? query.role)) found.push"],
  mixed_wire_answer: ["ono-worker/src/inbox", "if (Object.keys(record(value, at)).some(k => !Object.hasOwn(parsed, k))) throw new Malformed(at);", ""],
  loses_previous: ["ono-worker/src/inbox", "previous: digest(from.previous, at)", "previous: digest(from.offer, at)"],
  loses_conversation: ["ono-worker/src/inbox", "tab: session, project, first, conversation, task", "tab: session, project, first, conversation: session, task"],
  hints_when_busy: ["inbox", "!draft.next.sessions.get(id)?.ready || draft.next.inFlight.some", "draft.next.inFlight.some"],
  hint_to_old_host: ["inbox", " || !draft.knows(id, \"inbox\")", ""],
  hints_to_last_holder: ["inbox", "const id = holderOf(draft.next, note.project, note.role);", "const id = holderOf(draft.next, note.project, note.role) ?? [...draft.next.sessions.values()].find(s => s.ready)?.id;"],
  hint_to_old_holder: ["inbox", "const id = holderOf(draft.next, note.project, note.role);", "const id = [...draft.next.sessions.values()].find(s => s.assignment.projectId === note.project)?.id;"],
  one_hint_per_entry: ["inbox", "if (sent.has(id)) continue;", ""],
  hint_leaks_digest: ["inbox", "text: \"Your inbox changed.", "text: note.digest + \"Your inbox changed."],
  settles_hint_by_hand: ["mailbox", "draft.settle(key, \"release\");", "draft.settle(key, \"resend\");"],
  retry_wakes: ["inbox", "if (sent.size) draft.next.inboxHints = notes;", ""],
  hint_holds_mail: ["inbox", "sent.add(id);", "sent.add(id); draft.next.sessions = new Map(draft.next.sessions).set(id, { ...draft.next.sessions.get(id), ready:false });"],
  hints_suspended: ["holders", "&& suspension(project, session) === null;", ";"],
  no_immediate_hint: ["transition", "    hint(fresh);", ""],
  overtakes_mail: ["transition", "  dispatch(draft);\n  hint(draft);", "  hint(draft);\n  dispatch(draft);"],
};
const sequence = process.argv[2] === "sequence";
const fault = process.argv[sequence ? 3 : 2];
if (fault) patch(fault, broken[fault]);
const { Desk } = await import("../../ono-otp/drive/inbox.mjs");
const { featuresOf, parseHostMessage } = await import("../src/protocol.ts");
const { answerInbox } = await import("../src/inbox.ts");

function probe(which) {
  const d = new Desk();
  const { w, lead, eng, ops, worker, project, first } = d;
  const offer = first.digest;
  const task = { kind: "task", task: first.task };
  const online = (host = "h", header = "adopt,inbox") => w.online(host, featuresOf(header));
  const ready = session => w.hears(session, "gate-" + session, { type: "ready" });
  const prompt = () => w.command({ name: "agents_prompt", args: { agentId: eng, requestId: "more", text: "go" } });
  const hints = () => w.effects.filter(e => e.type === "deliver" && e.delivery.text.includes("inbox"));
  const question = () => d.write(ops, { kind: "challenge", as: "ops", target: offer });
  const answer = () => d.write(lead, { kind: "answer", challenges: [question()] });
  const amend = { kind: "amend", head: offer, challenges: [] };
  function ask(query, session = worker, id = project, host = "h") {
    if (d.wrong) throw new Error(which + ": refused setup");
    const message = parseHostMessage(JSON.stringify({ type: "inbox", request: "ask", session, project: id, query }));
    return answerInbox(w.state, host, message, input => w.send(input)
      ? { ok: true, value: { response: w.response } } : { ok: false, error: w.error });
  }
  function commit({ tab, task, operation, digest, first, conversation, write }) {
    return ask({ kind: "commit", task, operation, digest, first, conversation, write }, tab);
  }
  function list(role, session, check = t => t.task === first.task) {
    const result = ask({ kind: "list", role }, session);
    if (result.kind !== "snapshot") return "Refusal";
    return result.tasks.some(check) ? "Open" : "Empty";
  }

  switch (which) {
    case "Legacy": case "Modern":
      online("h", which === "Legacy" ? "adopt" : "adopt,inbox");
      return w.effects.some(e => e.type === "hello" && e.features.includes("inbox")) ? "Advertised" : "Quiet";
    case "Member": case "Foreign": case "OldTab": case "Ended": case "Archived":
    case "OtherProject": case "Missing": case "One": case "All": {
      d.write(lead, amend);
      online();
      let host = "h", id = project, query = task;
      if (which === "Foreign") online(host = "neighbor");
      if (which === "OldTab") d.newTab(worker);
      if (which === "Ended") d.end(worker);
      if (which === "Archived") w.command({ name: "agents_delete", args: { agentId: worker, mode: "archive" } });
      if (which === "Member" || which === "OtherProject") {
        const other = w.project("Lake");
        w.command({ name: "projects_move", args: { sessions: [worker], projectId: other } });
        if (which === "OtherProject") id = other;
      }
      if (which === "One" || which === "Missing")
        query = { kind: "entry", digest: which === "One" ? offer : "f".repeat(64) };
      const result = ask(query, worker, id, host);
      if (result.kind === "refused") return "Refusal";
      if (!result.tasks.length) return "Empty";
      const entries = result.tasks[0].entries;
      if (entries.length === 1) return entries[0].digest === offer ? "Single" : "Empty";
      return entries.length === 2 && entries[0].digest === offer && entries[1].position === 2 ? "History" : "Empty";
    }
    case "Address": case "Returned": case "Late": {
      const head = d.write(eng, { kind: "accept", head: offer, challenges: [] });
      d.write(eng, { kind: "result", head, offer, challenges: [], deliveries: [] });
      if (which === "Address") d.write(ops, { kind: "challenge", as: "ops", target: head });
      if (which === "Late") d.write(worker, { kind: "deliver", offer });
      online();
      if (which === "Returned") return list("research", lead, t => t.waiting_for === "research");
      return list("eng", eng, t => which === "Address" ? t.questions[0]?.to === "eng" : t.deliveries.length === 1);
    }
    case "Asked":
      answer();
      online();
      return list("ops", ops, t => t.entries.at(-1)?.write.kind === "answer" && !t.questions.length);
    case "Waiting":
      online();
      return list("research", lead, t => t.waiting_for === "eng");
    case "Bystander":
      d.write(lead, { kind: "close", head: offer, challenges: [], deliveries: [] });
      online();
      return list("ops", ops);
    case "Recent": {
      const tasks = Array.from({ length: 11 }, (_, i) => "rain-" + i);
      const offers = tasks.map(task => d.write(lead, first.write, { task }));
      for (const [i, head] of [...offers.entries()].reverse())
        d.write(lead, { kind: "close", head, challenges: [], deliveries: [] }, { task: tasks[i] });
      online();
      const closed = ask({ kind: "list", role: "eng" }).tasks.filter(t => t.status === "closed");
      return closed.length === 10 && closed.every((t, i) => t.task === tasks[i]) ? "Ten" : "History";
    }
    case "Multi":
      d.write(lead, { ...first.write, home: "ops" }, { task: "wind" });
      d.assign("ops", eng);
      online();
      return list("eng", eng) === "Open" ? list("ops", eng, t => t.task === "wind") : "Empty";
    case "BadWrite": {
      const call = d.call(lead, { kind: "answer", challenges: [question()], deliveries: [] });
      online();
      return commit(call).kind === "refused" ? "Refusal" : "Written";
    }
    case "Correction": {
      const previous = d.write(worker, { kind: "deliver", offer });
      const call = d.call(worker, { kind: "deliver", offer, previous });
      online();
      const receipt = commit(call);
      const open = ask(task).tasks[0].deliveries;
      return receipt.kind === "written" && open.length === 1 && open[0] === call.digest ? "Written" : "Refusal";
    }
    case "Vouched": {
      const call = d.call(eng, { kind: "accept", head: offer, challenges: [] }, { first: "ancestor" });
      online();
      const receipt = commit(call);
      const entry = [...w.state.inbox.values()].at(-1);
      return receipt.digest === call.digest && receipt.position === 2 && entry.first === call.first
        && entry.conversation === call.conversation ? "Written" : "Refusal";
    }
  }

  if (which === "Suspended") d.update({ archived: true });
  if (which === "Vacant") d.assign("eng", null);
  if (which === "Moved") d.assign("eng", worker);
  if (which === "Merge") {
    answer();
    d.assign("ops", eng);
  }
  if (which === "Overlap") prompt();
  online("h", which === "Unaware" ? "adopt" : "adopt,inbox");
  if (which !== "Pending") ready(which === "Moved" ? worker : eng);
  const sent = hints();
  if (["Pending", "Unaware", "Vacant", "Suspended", "Overlap"].includes(which)) return sent.length ? "Hint" : "Quiet";
  if (!sent.length) return "Quiet";
  if (sent.length > 1) return "Many";
  const { session, message, attempt, text } = sent[0].delivery;
  switch (which) {
    case "Moved": return session === worker ? "Hint" : "Quiet";
    case "Merge": return "Hint";
    case "Private": return text.includes(offer) || text.includes(first.task) ? "Leaked" : "Hint";
    case "WithoutHints": return list("eng", eng);
    case "Abandon":
      w.must({ type: "unresolved", key: { session, message, attempt } });
      return !w.state.unresolved.length && w.effects.some(e => e.type === "settle" && e.settle.action === "release")
        ? "Released" : "Held";
    case "Repeat":
      commit(first);
      if (hints().length) return "Hint";
      w.hears(eng, "again", { type: "ready" });
      return hints().length ? "Hint" : "Quiet";
    case "Dropped":
      prompt();
      return w.effects.some(e => e.type === "deliver" && e.delivery.text.includes("go")) ? "Free" : "Held";
    case "Arrival":
      commit(d.call(lead, amend));
      return hints().length ? "Hint" : "Quiet";
    default: throw new Error(which);
  }
}

// Keep the desk between steps. An assignment or handshake can deliver a
// note; a replay must never recreate one, even after it changed hands.
class Sequence {
  desk = new Desk();
  event = 0;

  state() {
    const { w, eng, worker, project } = this.desk;
    const who = id => id === eng ? "FirstTab" : id === worker ? "SecondTab" : "NoReader";
    const sent = w.effects.filter(e => e.type === "deliver");
    if (sent.length > 1) throw new Error("more than one hint");
    return {
      pending: w.state.inboxHints.size !== 0, sent: who(sent[0]?.delivery.session),
      first: w.state.sessions.get(eng).ready, second: w.state.sessions.get(worker).ready,
      owner: who(w.state.projects.get(project).roleBindings.eng),
      modern: w.state.hosts.get("h").features?.includes("inbox") ?? false,
    };
  }

  step(event) {
    const d = this.desk;
    const { w, eng, worker, first } = d;
    switch (event) {
      case "ReadyOne": case "ReadyTwo":
        w.hears(event === "ReadyOne" ? eng : worker, "ready-" + ++this.event, { type: "ready" });
        break;
      case "Transfer": d.assign("eng", this.state().owner === "FirstTab" ? worker : eng); break;
      case "Upgrade": case "Downgrade": w.online("h", featuresOf(event === "Upgrade" ? "adopt,inbox" : "adopt")); break;
      case "Edit":
        w.must({ type: "inbox", call: d.call(d.lead, { kind: "amend", head: d.book().head, challenges: [] }) });
        break;
      case "Retry": w.must({ type: "inbox", call: first }); break;
      default: throw new Error(event);
    }
    return this.state();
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
    const state = sequence ? history.step(input.args[0]) : { seen: probe(input.args[0].slice(1)) };
    console.log(JSON.stringify({ outcome: "took", state }));
  }
}
