// What the drives with the shipped ono have in common: the real `assess`, and the conversation with `spock test`.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { commandFor } from "./mutant.mjs";

/** examples/handoff_facts.rs with the crate, or with the copy that has this fault. It answers one question after the other. */
export function crateWith(fault) {
  const { command, args, options } = commandFor(fault, "handoff_facts", ["assess"]);
  const crate = spawn(command, args, { ...options, stdio: ["pipe", "pipe", "inherit"] });
  const answers = createInterface({ input: crate.stdout })[Symbol.asyncIterator]();
  return {
    async assess(question) {
      crate.stdin.write(`${JSON.stringify(question)}\n`);
      const { value, done } = await answers.next();
      if (done) throw new Error("the crate does not answer");
      return JSON.parse(value);
    },
    end: () => crate.stdin.end(),
  };
}

/** Does what Spock asks for, until it has enough. A run has its `steps` by name, and a `view` of what the spec calls its state. */
export async function serve(begin) {
  let run;
  for await (const line of createInterface({ input: process.stdin })) {
    const { op, seed, action, args = [] } = JSON.parse(line);
    if (op === "quit") break;
    let answer;
    try {
      if (op === "reset") run = begin(seed);
      else await run.steps[action.split("::").at(-1)](...args);
      answer = { outcome: "took", state: await run.view() };
    } catch (error) {
      answer = { error: `${action ?? op}: ${error.stack}` };
    }
    console.log(JSON.stringify(answer));
  }
}
