import assert from "node:assert/strict";
import { test } from "node:test";
import { token_and_viewer, verified_tab } from "./support/team-removal.mjs";

test("team removal refuses an account token and preserves archived rollback for the viewer", async t => {
  const observed = await token_and_viewer(t);
  assert.deepEqual(observed, { token_refused: true, viewer_removes_archived: true, no_team_is_noop: true });
});

test("team removal over a live host socket requires the current orchestrator in its own project", async t => {
  const observed = await verified_tab(t);
  assert.deepEqual(observed, { former_refused: true, invalid_tab_refused: true, wrong_host_refused: true,
    wrong_project_refused: true, refusals_preserve_state: true, socket_survives: true, orchestrator_removes: true });
});
