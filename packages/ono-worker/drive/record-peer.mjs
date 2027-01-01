// Wire peer for record_protocol.rs. Keep one account alive across calls.
// Only the transport, scheduling and explicit rollback are supplied here.
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  record_after_transfer: ["records", "holderOf(state, project, owner) !== who.id", "false"],
  record_for_old_offer: ["records", " || book.accepted !== offer", ""],
  competing_head_ignored: ["records", "(old?.record ?? null) !== previous || (old?.revision ?? 0) + 1 !== head.revision", "false"],
  ignores_close: ["records", 'book.status === "closed" || !book.accepted', "!book.accepted"],
  missing_offer_accepted: ["records", " || book.accepted !== offer", " || (offer !== null && book.accepted !== offer)"],
};
const fault = process.argv[2];
if (fault) patch(fault, faults[fault]);
const { Desk } = await import("../../ono-otp/drive/inbox.mjs");
const { parseHostMessage, featuresOf } = await import("../src/protocol.ts");
const { answerInbox } = await import("../src/inbox.ts");
const { tasks } = await import("../../ono-otp/src/inbox.ts");
const { holderOf } = await import("../../ono-otp/src/holders.ts");

let d, before, initialOffer;
function send(session, query) {
  const { w, project } = d;
  const message = parseHostMessage(JSON.stringify({ type: "inbox", request: "ask", session, project, query }));
  return answerInbox(w.state, "h", message, input => w.send(input)
    ? { ok: true, value: { response: w.response } } : { ok: false, error: w.error });
}
function handle({ op, query, session, moved }) {
  if (op === "reset") {
    d = new Desk();
    d.w.online("h", featuresOf("adopt,inbox,records"));
    return { project: d.project, eng: d.eng, lead: d.lead, worker: d.worker };
  }
  const { w, project, eng, lead, worker } = d;
  const book = () => tasks(w.state, project).get("task");
  const holder = () => holderOf(w.state, project, "eng");
  const against = () => ({ head: book().head, challenges: [] });
  switch (op) {
    case "query": {
      if (!moved) return send(session, query);
      const state = w.state;
      w.command({ name: "projects_move", args: { sessions: [session], projectId: null } });
      const result = send(session, query);
      w.state = state;
      return result;
    }
    case "save":
      before = w.state;
      initialOffer = book().accepted;
      break;
    case "forget_head": w.state = before; break;
    case "pass_role": d.assign("eng", worker); break;
    case "amend":
      d.write(lead, { kind: "amend", ...against() }, { task: "task" });
      d.write(holder(), { kind: "accept", ...against() }, { task: "task" });
      break;
    case "close_book":
      d.write(holder(), { kind: "result", ...against(), offer: book().accepted, deliveries: [] }, { task: "task" });
      d.write(lead, { kind: "close", ...against(), deliveries: [] }, { task: "task" });
      break;
    case "snapshot": {
      const answer = send(eng, { kind: "heads", task: "task" });
      if (answer.kind !== "heads") throw new Error(JSON.stringify(answer));
      return {
        heads: answer.heads, owns: holder() === eng,
        book: book().status === "closed" ? "Withdrawn" : book().accepted === initialOffer ? "Original" : "Replaced",
      };
    }
    default: throw new Error(op);
  }
  if (d.wrong) throw new Error("inbox transition failed: " + JSON.stringify(w.error));
  return null;
}
for await (const line of createInterface({ input: process.stdin })) {
  console.log(JSON.stringify(handle(JSON.parse(line))));
}
