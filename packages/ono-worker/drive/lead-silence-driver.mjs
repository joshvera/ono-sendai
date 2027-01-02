import { AssertionError } from "node:assert";
import { createInterface } from "node:readline";
import { patch } from "../../ono-otp/drive/mutations.mjs";

const faults = {
  missing_deadline: ["silence", "for (const listener of audience(state)) {", "for (const listener of state.supervisions.values()) {"],
  repeat_on_handover: ["silence", "includes(session.silence.told, canonical(state, target))",
    "listener.derived && includes(session.silence.told, canonical(state, target))"],
  erase_prior_read: ["silence", "if (includes(silence.readRoles, role)) return;", ""],
  pending_marked_read: ["upgrade", "return !includes(waiting, mark);", "return true;"],
  ignore_receipt: ["wakes", 'if (unit.kind === "silent") silence.read', "if (false) silence.read"],
  forget_coalesced: ["silence", "if (includes(silence.told, { session })) marks.push({ session });", ""],
  forget_foreign: ["teams", "!targetsLead(mark, id) ? [mark]", "!targetsLead(mark, id) ? []"],
  forget_unread: ["teams", "if (moved.has(worker)) kept.push(role);", ""],
  skip_legacy: ["upgrade", "add(notified, worker, target);", "continue;"],
};
const fault = process.argv[2];
if (fault !== undefined) {
  if (!Object.hasOwn(faults, fault)) throw new Error("unknown silence fault " + fault);
  patch(fault, faults[fault]);
}
const { cases } = await import("./lead-silence.mjs");

let phase = 0;
const empty = { waiting: 0, delivered: 0 };
for await (const line of createInterface({ input: process.stdin })) {
  const { op, action } = JSON.parse(line);
  if (op === "quit") break;
  if (op === "reset") {
    phase = 0;
    console.log(JSON.stringify({ state: { phase, sound: true, ...empty } }));
    continue;
  }
  const name = action.split("::").pop();
  phase++;
  try {
    const observed = cases[name]();
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: true, ...observed } }));
  } catch (error) {
    if (!(error instanceof AssertionError)) throw error;
    console.error(name, error.message);
    console.log(JSON.stringify({ outcome: "took", state: { phase, sound: false, ...empty } }));
  }
}
