// Observe the actual assignment effects (including removal) and assembled wakes.
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  closed_in_preview: ["records", 'book.status === "closed" || !roles.some', '!roles.some'],
  preview_without_inbox: ["records", '!features?.includes("inbox") || ', "!features || "],
  preview_without_records: ["records", ' || !features.includes("records")', ""],
  silent_transfer: ["roles", "changed && (preview", "false && (preview"],
  stale_holder: ["roles", " || preview(draft.before, id)", ""],
};
const fault = process.argv[2];
if (fault) patch(fault, faults[fault]);
const { Desk } = await import("../../ono-otp/drive/inbox.mjs");
const { Draft } = await import("../../ono-otp/src/draft.ts");
const { assemble } = await import("../../ono-otp/src/wakes.ts");
const { answerInbox } = await import("../src/inbox.ts");
const { featuresOf } = await import("../src/protocol.ts");

function decoration(text) {
  if (text === undefined) return "Absent";
  if (!text.includes("rain")) return text.includes("ono_handoff") ? "Broken" : "Bare";
  const counts = /Waiting in the inbox: (\d+). Tasks with a record: (\d+)/.exec(text);
  if (!counts || !text.includes("ono_handoff.pending")) return "Broken";
  return ({ "00": "IdleList", "10": "Waiting", "01": "RecordOnly", "11": "WaitingAndRecord" })[counts[1] + counts[2]] ?? "Broken";
}

let d;
const current = () => d.w.state.projects.get(d.project).roleBindings.eng;
function reconnect(to) {
  d.w.online("h", featuresOf(({ Both: "adopt,inbox,records", RecordsOnly: "adopt,records", InboxOnly: "adopt,inbox" })[to]));
}
function view(former) {
  const { w } = d;
  const features = w.state.hosts.get("h").features;
  const holder = current();
  const draft = new Draft(w.state, { inputId: "wake", now: w.clock, mailboxLimit: 50 });
  const wake = assemble(draft, holder, [{
    delivery: "followUp", message: "m", target: { session: holder }, createdAt: 0,
    text: "weather\ncheck", source: { type: "signal", kind: "failed", worker: d.ops, eventId: "event" },
  }], w.clock);
  if (!wake?.text.includes("weather") || d.wrong) throw new Error("invalid prefix");
  const instructions = id => w.effects.find(e => e.type === "assign" && e.session === id)?.assignment.instructions;
  return {
    first: holder === d.eng, closed: d.book().status === "closed", recorded: w.state.recordHeads.size === 1,
    peer: !features.includes("inbox") ? "RecordsOnly" : features.includes("records") ? "Both" : "InboxOnly",
    wake: decoration(wake.text), assigned: decoration(former && instructions(holder)),
    cleared: !!former && instructions(former) === "",
  };
}

for await (const line of createInterface({ input: process.stdin })) {
  const { op, action, args } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    d = new Desk();
    d.update({ workerRoles: { eng: " " } }); // blank text, not a deletion
    reconnect("Both");
    console.log(JSON.stringify({ state: view() }));
    continue;
  }
  let former;
  const { w, project } = d;
  switch (action.split("::").at(-1)) {
    case "transfer":
      former = current();
      d.assign("eng", former === d.eng ? d.worker : d.eng);
      break;
    case "close_task":
      d.write(d.lead, { kind: "close", head: d.book().head, challenges: [], deliveries: [] });
      break;
    case "save_record": {
      const session = current();
      const head = { task: "rain", owner: "eng", operation: "a".repeat(64), record: "b".repeat(64),
        request: "c".repeat(64), revision: 1 };
      const query = { kind: "record", session, head, previous: null, ordinary: false, offer: null };
      answerInbox(w.state, "h", { project, session, query }, input => w.must(input) || { ok: true, value: { response: w.response } });
      break;
    }
    case "reconnect": reconnect(args[0]); break;
    default: throw new Error(action);
  }
  console.log(JSON.stringify({ outcome: "took", state: view(former) }));
}
