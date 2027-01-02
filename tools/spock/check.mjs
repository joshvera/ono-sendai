#!/usr/bin/env node
// Run drive tests and check specs. Pass paths to check only those specs, or
// --drives-only and paths to run only those drive tests. For one spec, pass
// --model-shard INDEX/COUNT before its path to check one 1-based partition.
import { execFileSync, spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { runGroup } from "../test-group.mjs";
import { checkReports } from "./check-spock-reports.mjs";
import { drives, specs } from "./discover.mjs";
import { ensureSpock } from "./ensure-spock.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const paths = process.argv.slice(2);
let modelShard;
if (paths[0] === "--model-shard") {
  const [, shard] = paths.splice(0, 2);
  const match = /^([1-9]\d*)\/([1-9]\d*)$/.exec(shard);
  if (!match) throw new Error(`invalid model shard: ${shard}`);
  const index = Number(match[1]);
  const count = Number(match[2]);
  if (!Number.isSafeInteger(count) || index > count) throw new Error(`invalid model shard: ${shard}`);
  if (paths.length !== 1 || paths[0].startsWith("-")) throw new Error("model sharding requires exactly one spec");
  modelShard = { index, count };
}

const spock = ensureSpock();
const drivesOnly = paths[0] === "--drives-only";
if (!paths.length || drivesOnly) {
  const selected = paths.length > 1 ? paths.slice(1) : drives;
  for (const model of selected) {
    console.log(`Testing ${model}`);
    // The CI drive job allows 30 minutes. Include every mutant's descendants.
    const status = await runGroup(spock, ["test", model], 30 * 60_000, root);
    if (status !== 0) process.exit(status);
  }
  if (drivesOnly) process.exit(0);
}

const options = { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 };
const parse = output => output.split("\n").filter(Boolean).map(line => JSON.parse(line));

/** Every model in the file. Spock has no command for that, but it reports each one that it stops at this limit. */
function modelsIn(spec) {
  const { stdout, stderr, error, signal } = spawnSync(spock, ["check", "--no-cache", "--json", "--max-distinct", "1", spec], options);
  if (error) throw error;
  if (signal) throw new Error(`${spec}: model discovery terminated by ${signal}`);
  const models = parse(stdout).map(({ model }) => model);
  if (!models.length) throw new Error(`no models found in ${spec}: ${stderr}`);
  if (!modelShard) return models;

  if (new Set(models).size !== models.length) throw new Error(`${spec}: duplicate model names`);
  if (models.length < modelShard.count) throw new Error(`${spec}: fewer models than shards`);
  // Every runner sees the same order even if discovery returns its rows in a different order.
  return models.sort().filter((_, offset) => offset % modelShard.count === modelShard.index - 1);
}

/** One at a time: side by side, the large models of delivery.spock and role-timer.spock need 17 GiB, and CI swaps. */
function check(spec, model) {
  let output;
  try {
    output = execFileSync(spock, ["check", "--no-cache", "--json", "--model", model, spec], options);
  } catch (error) {
    if (error.stdout) process.stderr.write(error.stdout);
    throw error;
  }
  const reports = parse(output);
  if (reports.length !== 1 || reports[0].model !== model) throw new Error(`${spec}: ${model} was not checked`);
  const [{ expected, distinct, depth }] = reports;
  console.log(`${model.padEnd(38)} ${String(distinct).padStart(12)} states  depth ${String(depth).padStart(2)}  ${expected}`);
  return output.trim();
}

const output = (paths.length ? paths : specs)
  .flatMap(spec => modelsIn(spec).map(model => check(spec, model)))
  .join("\n");
const { total, safe } = checkReports(output);
console.log(`${total} expectations matched: ${safe} models checked in full, ${total - safe} expected counterexamples.`);
