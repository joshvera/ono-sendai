#!/usr/bin/env node
// Find the drive tests and specs, and group them into shards for CI.
// Prints `drives` and `specs` as GitHub step outputs when run directly.
import { globSync, readFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const find = pattern => globSync(pattern, { cwd: root }).sort();

const rustDrives = find("crates/*/drive/*.spock");
// Most of these compile a crate again for each mutant, and all are slow.
const slowSpecDrives = [
  "specs/adoption-and-rename.spock",
  "specs/assignment-block.spock",
  "specs/clear-retry-view.spock",
  "specs/handoff-adapter.spock",
  "specs/handoff-answers.spock",
  "specs/handoff-entries.spock",
  "specs/handoff-inbox-link.spock",
  "specs/handoff-line.spock",
  "specs/handoff-lookups.spock",
  "specs/handoff-reads.spock",
  "specs/handoff-record-link.spock",
  "specs/handoff-recovery.spock",
  "specs/handoff-store.spock",
  "specs/handoff-unconfirmed-start.spock",
  "specs/heavy-guard.spock",
  "specs/heavy-queue.spock",
  "specs/heavy-switch.spock",
  "specs/host-watch.spock",
  "specs/nested-hooks.spock",
  "specs/pr-bundles.spock",
  "specs/pr-watch.spock",
  "specs/recalld.spock",
  "specs/receipt-replay.spock",
  "specs/report-tool.spock",
  "specs/rex-answers.spock",
  "specs/role-change-worker.spock",
  "specs/run-watch.spock",
  "specs/waiting-prompts.spock",
  "specs/wake-batching.spock",
  "specs/assignment-rewind.spock",
];
// These files describe the design only. Some have a separate drive under crates/ or packages/.
// A test added to any of them still runs.
const designOnly = new Set([
  "specs/agy-feedback-banner.spock",
  "specs/agy-start.spock",
  "specs/assignment.spock",
  "specs/background.spock",
  "specs/cancel.spock",
  "specs/clear-retry.spock",
  "specs/closing.spock",
  "specs/composer.spock",
  "specs/delivery.spock",
  "specs/handoff-inbox.spock",
  "specs/history.spock",
  "specs/holds.spock",
  "specs/late-hook.spock",
  "specs/leads-prompts.spock",
  "specs/leads-rollback.spock",
  "specs/leads-timer-decision.spock",
  "specs/leads.spock",
  "specs/many-closed.spock",
  "specs/memories-erasing.spock",
  "specs/memories.spock",
  "specs/open-places.spock",
  "specs/ono-otp.spock",
  "specs/open.spock",
  "specs/orchestrator-autocompact.spock",
  "specs/placement.spock",
  "specs/recalld-roles.spock",
  "specs/restart.spock",
  "specs/resting.spock",
  "specs/role-change-protocol.spock",
  "specs/shared-daemon.spock",
  "specs/slow-close.spock",
  "specs/stop.spock",
  "specs/subagents.spock",
  "specs/ws-backpressure.spock",
]);

export const specs = find("specs/**/*.spock");
function hasTest(file) {
  return /^\s*test\s+\w+\s*\{/m.test(readFileSync(join(root, file), "utf8"));
}

const inline = specs.filter(hasTest);
export const drives = [
  ...find("tools/spock/drive/*.spock"),
  ...inline,
  ...rustDrives,
  ...find("packages/*/drive/*.spock"),
];

// Spock accepts a test run with zero tests.
for (const file of specs) {
  if (!inline.includes(file) && !designOnly.has(file)) {
    throw new Error(`${file} needs a test block or an entry in designOnly`);
  }
}
for (const file of drives) {
  if (!inline.includes(file) && !hasTest(file)) throw new Error(`${file} has no test block`);
}

const sharedRoles = "specs/shared-roles.spock";
const SHARED_ROLE_MODEL_SHARDS = 4;

// Give the largest checks their own runners.
const largeSpecs = [
  "specs/delivery.spock",
  "specs/handoff-answers.spock",
  "specs/handoff-inbox.spock",
  "specs/handoff-record-commit.spock",
  "specs/handoff-recovery.spock",
  "specs/handoff-store.spock",
  "specs/memories.spock",
  "specs/ono-otp.spock",
  "specs/pr-bundles.spock",
  "specs/role-timer.spock",
  sharedRoles,
  "specs/waiting-prompts.spock",
];

// Each takes so long that nothing else fits beside it under the job's time limit.
const aloneDrives = [
  "crates/onod/drive/agy-start.spock",
  "crates/onod/drive/park.spock",
  "crates/onod/drive/report-status.spock",
  "specs/handoff-callers.spock",
  "specs/handoff-late-start.spock",
  "specs/handoff-record-commit.spock",
  "specs/handoff-record-calls.spock",
  "specs/settle.spock",
];

const RUST_DRIVE_SHARDS = 3;
// With three shards, handoff-adapter shared a job with settle that hit 30 minutes. Settle is alone now.
const SLOW_SPEC_DRIVE_SHARDS = 5;
const OTHER_SPEC_SHARDS = 3;

/** Split `files` into at most `count` balanced shards using round-robin. */
function groupShards(files, prefix, count) {
  const groups = Array.from({ length: count }, () => []);
  files.forEach((file, index) => groups[index % count].push(file));
  return groups
    .filter(group => group.length > 0)
    .map((group, index) => ({ name: `${prefix}-${index + 1}`, files: group.join(" ") }));
}

/** Even without the inbox the remaining specs can take 17 of the 20 minutes. */
function shards(files, alone) {
  const rest = files.filter(file => !alone.includes(file));
  return [
    ...files.filter(file => alone.includes(file)).flatMap(file => {
      if (file === sharedRoles) {
        return Array.from({ length: SHARED_ROLE_MODEL_SHARDS }, (_, index) => ({
          name: `shared-roles-${index + 1}`,
          files: file,
          model_shard: `${index + 1}/${SHARED_ROLE_MODEL_SHARDS}`,
        }));
      }
      const name = file.startsWith("crates/")
        ? `${file.split("/")[1]}-${basename(file, ".spock")}`
        : basename(file, ".spock");
      return [{ name, files: file }];
    }),
    ...groupShards(rest, "rest", OTHER_SPEC_SHARDS),
  ];
}

/** Group slow drives into balanced shards so each shares its build cache and CI stays under the runner cap. */
function driveShards(files) {
  const alone = files.filter(file => aloneDrives.includes(file));
  const rust = files.filter(file => rustDrives.includes(file) && !aloneDrives.includes(file));
  const slow = files.filter(file => slowSpecDrives.includes(file));
  const rest = files.filter(file => !aloneDrives.includes(file) && !rustDrives.includes(file) && !slowSpecDrives.includes(file));
  return [
    ...alone.map(file => ({ name: basename(file, ".spock"), files: file })),
    ...groupShards(rust, "rust", RUST_DRIVE_SHARDS),
    ...groupShards(slow, "slow", SLOW_SPEC_DRIVE_SHARDS),
    ...(rest.length ? [{ name: "rest", files: rest.join(" ") }] : []),
  ];
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  console.log(`drives=${JSON.stringify(driveShards(drives))}`);
  console.log(`specs=${JSON.stringify(shards(specs, largeSpecs))}`);
}
