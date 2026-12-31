// What onod asks for an agent that reads the record of a task (RFD 0017). The answers are those of ono-mcp's tools, with only the
// fields that `crates/ono-handoff/src/replies.rs` reads: no instructions, names or folders. The rules are
// specs/handoff-lookups.spock. Who may ask is for the caller of `lookUp` to check, before that.
import { callTool } from "ono-mcp";
import type { ContractError, Otp, Queries, Result, State } from "ono-otp/contract";
import * as queries from "ono-otp/queries";
import { waitsOn } from "ono-otp/queued";
import { isRecord } from "#worker/parse";
import type { LookUp, Wanted } from "#worker/protocol";

type Fields = Record<string, unknown>;

const refused: { ok: false; error: ContractError } = {
  ok: false, error: { code: "unsupported", reason: "Here a few things of one project are read, and nothing else." },
};

type Asked = "projects_get" | "agents_get" | "agents_submission";
type Handlers = { [K in keyof Queries]?: (args: Queries[K]["args"]) => Result<Queries[K]["value"]> };

/**
 * One project in one state of ono-otp, and no more than onod can ask about it. It has the state and not the machine, so whatever
 * a tool does with it, nothing is stored. In particular there is no `[ono record]`, which `agents_submission` makes for others.
 */
class OneProject implements Otp {
  readonly #state: State;
  readonly #project: string;

  constructor(state: State, project: string) {
    this.#state = state;
    this.#project = project;
  }

  async query<K extends keyof Queries>(name: K, args: Queries[K]["args"]): Promise<Result<Queries[K]["value"]>> {
    const handlers: Handlers = this.#queries;
    return handlers[name]?.(args) ?? refused;
  }

  async command(): Promise<typeof refused> {
    return refused;
  }

  readonly #queries: Required<Pick<Handlers, Asked>> = {
    projects_get: () => queries.project(this.#state, { projectId: this.#project }),
    agents_get: args => "tab" in args ? refused : this.#member(args.agentId),
    agents_submission: ({ agentId, submissionId }) => {
      const member = this.#member(agentId);
      if (!member.ok) return member;
      const found = queries.submission(this.#state, agentId, submissionId);
      return found.ok ? { ok: true, value: { ...found.value, waitsOn: waitsOn(this.#state, agentId, submissionId) } } : found;
    },
  };

  /**
   * On any host, and also one that has ended or was archived: an open task can name it. One that is not in this project is as unknown
   * as one that was never there, and so are its prompts. Otherwise a record that somebody writes could ask about any agent.
   */
  #member(id: string): Result<Queries["agents_get"]["value"]> {
    const session = this.#state.sessions.get(id);
    return session?.assignment.projectId === this.#project ? { ok: true, value: session }
      : { ok: false, error: { code: "not_found", resource: "session", id } };
  }
}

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

/** All from this one state, however long it takes. */
export async function lookUp(state: State, { project, wanted }: LookUp): Promise<Fields[]> {
  const otp = new OneProject(state, project);
  const answers: Fields[] = [];
  for (const one of wanted) {
    const outcome = await callTool(otp, { name: one.tool, arguments: argumentsOf(one, project) });
    // A malformed call has no code that ono-handoff knows, so it reads as an answer that cannot be understood.
    answers.push(outcome.ok ? trimmed(one.tool, outcome.result.structuredContent) : { error: { code: "malformed" } });
  }
  return answers;
}
