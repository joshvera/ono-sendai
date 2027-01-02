import assert from "node:assert/strict";
import { test } from "node:test";
import { cases } from "../drive/team-plans.mjs";

for (const [name, run] of Object.entries(cases)) {
  test(name, () => {
    for (const [claim, observed] of Object.entries(run())) assert.equal(observed, true, claim);
  });
}

