// What onod asks for an agent that reads the record of a task (RFD 0017). The answers are those of ono-mcp's tools, with only the
// fields that `crates/ono-handoff/src/replies.rs` reads: no instructions, names or folders.
import { callTool } from "ono-mcp";
import type { Otp } from "ono-otp/contract";
import { isRecord } from "#worker/parse";
import type { LookUp, Wanted } from "#worker/protocol";

type Fields = Record<string, unknown>;

/** Those that are there. Whatever is missing stays missing, so that ono-handoff can tell. */
const pick = (from: unknown, ...names: readonly string[]): unknown =>
  isRecord(from) ? Object.fromEntries(names.filter(name => name in from).map(name => [name, from[name]])) : from;

const each = (from: unknown, change: (value: unknown) => unknown): unknown =>
  isRecord(from) ? Object.fromEntries(Object.entries(from).map(([name, value]) => [name, change(value)])) : from;

const seat = (from: unknown) => pick(from, "id", "host");

function trimmed(tool: Wanted["tool"], said: Fields): Fields {
  if ("error" in said) return { error: pick(said.error, "code") };
  switch (tool) {
    case "projects_get": {
      const { revision, project } = said;
      if (!isRecord(project)) return {};
      const { id, orchestrator, roleBindings, workerRoles } = project;
      return { revision, project: {
        id, orchestrator: seat(orchestrator), roleBindings: each(roleBindings, seat),
        // Which roles there are. What they are told is not for this.
        workerRoles: each(workerRoles, () => true),
      } };
    }
    case "agents_get": return { agent: pick(said.agent, "id", "status") };
    case "agents_submission": {
      const { submission } = said;
      if (!isRecord(submission)) return {};
      const { error } = submission;
      return { submission: {
        ...Object.fromEntries(["agentId", "requestId", "delivery", "state"].map(name => [name, submission[name]])),
        ...(error !== undefined && { error: pick(error, "code") }),
      } };
    }
  }
}

function argumentsOf(wanted: Wanted, projectId: string): Fields {
  if (wanted.tool === "projects_get") return { projectId };
  const { tool: _tool, ...args } = wanted;
  return args;
}

export async function lookUp(otp: Otp, { project, wanted }: LookUp): Promise<Fields[]> {
  const answers: Fields[] = [];
  for (const one of wanted) {
    const outcome = await callTool(otp, { name: one.tool, arguments: argumentsOf(one, project) });
    // A malformed call has no code that ono-handoff knows, so it reads as an answer that cannot be understood.
    answers.push(outcome.ok ? trimmed(one.tool, outcome.result.structuredContent) : { error: { code: "malformed" } });
  }
  return answers;
}
