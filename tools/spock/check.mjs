#!/usr/bin/env node
// Run drive tests and check specs. Pass paths to check only those specs, or
// --drives-only and paths to run only those drive tests. For one spec, pass
// --model-shard INDEX/COUNT before its path to check one 1-based partition.
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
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

/** Read the reserved model declarations independently of the bounded check reports. */
function declaredModels(spec) {
  const source = readFileSync(resolve(root, spec), "utf8");
  const trivia = /\/\/[^\n]*|\/\*|"(?:\\.|[^"\\\r\n])*"|'(?:\\.|[^'\\\r\n])*'/g;
  const commentMarks = /\/\*|\*\//g;
  const code = [];
  let from = 0;
  for (let token; (token = trivia.exec(source)) !== null;) {
    code.push(source.slice(from, token.index));
    if (token[0] === "/*") {
      // A block comment can nest. Inside it, only comment markers are special.
      commentMarks.lastIndex = trivia.lastIndex;
      let depth = 1;
      while (depth > 0) {
        const mark = commentMarks.exec(source);
        if (!mark) throw new Error(`${spec}: unterminated block comment`);
        depth += mark[0] === "/*" ? 1 : -1;
      }
      trivia.lastIndex = commentMarks.lastIndex;
    }
    from = trivia.lastIndex;
  }
  code.push(source.slice(from));
  // A declaration is "model NAME {". Test blocks refer to models as "model = NAME".
  const names = [...code.join(" ").matchAll(/\bmodel\s+([A-Za-z_][A-Za-z0-9_]*)\s*\{/g)].map(([, name]) => name);
  const declared = new Set(names);
  if (declared.size !== names.length) throw new Error(`${spec}: duplicate model declarations`);
  return declared;
}

/** Spock emits discovery reports even when the one-state cap stops the checks. */
function modelsIn(spec) {
  const { stdout, stderr, error, signal, status } = spawnSync(spock, ["check", "--no-cache", "--json", "--max-distinct", "1", spec], options);
  if (error) throw error;
  if (signal) throw new Error(`${spec}: model discovery terminated by ${signal}`);
  if (modelShard && status !== 0 && status !== 150) {
    throw new Error(`${spec}: model discovery exited with status ${status}: ${stderr.trim()}`);
  }
  const reports = parse(stdout);
  const models = reports.map(({ model }) => model);
  if (!models.length) throw new Error(`no models found in ${spec}: ${stderr}`);
  if (!modelShard) return models;

  const source = resolve(root, spec);
  if (reports.some(report => typeof report.model !== "string" || typeof report.spec !== "string" || resolve(root, report.spec) !== source)) {
    throw new Error(`${spec}: invalid model discovery row`);
  }
  const reported = new Set(models);
  if (reported.size !== models.length) throw new Error(`${spec}: duplicate model names`);
  const declared = declaredModels(spec);
  const missing = [...declared.difference(reported)].sort();
  const unknown = [...reported.difference(declared)].sort();
  if (missing.length || unknown.length) {
    throw new Error(`${spec}: model discovery mismatch (missing: ${missing.join(", ") || "none"}; unknown: ${unknown.join(", ") || "none"})`);
  }
  // 150 is Spock's error status. Only the bounded-search stop is expected here.
  const capped = report => report.outcome?.kind === "error" &&
    /^stopped after \d+ distinct states \(limit 1\)$/.test(report.outcome.message);
  if (status === 150 && (!reports.some(capped) ||
      reports.some(report => !capped(report) && (report.passed !== true || report.expectation_matched !== true)))) {
    throw new Error(`${spec}: model discovery exit 150 was not a complete bounded result`);
  }
  if (declared.size < modelShard.count) throw new Error(`${spec}: fewer models than shards`);

  // Partition the same declarations on every runner, regardless of report order.
  return [...declared].sort().filter((_, offset) => offset % modelShard.count === modelShard.index - 1);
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
