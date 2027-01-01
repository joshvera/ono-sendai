import assert from "node:assert/strict";
import { test } from "node:test";
import { Desk } from "../drive/inbox.mjs";
import { preview } from "#otp/records";

test("closed inbox work never displaces a waiting task in the six-name preview", () => {
  const d = new Desk();
  d.w.online("h", ["adopt", "inbox", "records"]);
  for (let n = 0; n < 6; n++) {
    const task = n === 0 ? d.first.task : "closed-" + n;
    const head = n === 0 ? d.first.digest : d.write(d.lead, d.first.write, { task });
    d.write(d.lead, { kind: "close", head, challenges: [], deliveries: [] }, { task });
  }
  assert.equal(d.wrong, false);
  assert.equal(preview(d.w.state, d.eng), "");
  d.write(d.lead, d.first.write, { task: "urgent" });
  assert.match(preview(d.w.state, d.eng), /Waiting in the inbox: 1.*Check urgent\./);
});

test("a reconnect has to negotiate both tools for the preview", () => {
  const d = new Desk();
  for (const features of [["inbox", "records"], ["records"], ["inbox"], []]) {
    d.w.online("h", ["adopt", ...features]);
    const hello = d.w.effects.find(e => e.type === "hello");
    assert.equal(!!preview(d.w.state, d.eng), hello.features.includes("records"), features.join(","));
  }
});
