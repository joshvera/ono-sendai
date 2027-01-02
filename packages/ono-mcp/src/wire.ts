import type { Effort, Harness, Report, Session, ShownProject, Submission, WaitsOn } from "ono-otp/contract";
import { ROLE_ASSIGNMENTS } from "ono-otp/request";
import { sessionStatus, SILENT_AFTER_MINUTES } from "ono-otp/queries";

export const HARNESSES = ["claude-code", "codex", "agy", "pi"] as const;
export type WireHarness = (typeof HARNESSES)[number];

/** The levels that all four harnesses know. */
export const EFFORTS = ["low", "medium", "high", "xhigh", "max"] as const satisfies readonly Effort[];

export function toHarness(harness: WireHarness): Harness {
  return harness === "claude-code" ? "claude" : harness;
}

export function fromHarness(harness: Harness): WireHarness {
  return harness === "claude" ? "claude-code" : harness;
}

export function address(host: string, id: string): string {
  return `${host}:${id}`;
}

export function parseAddress(raw: string): { host: string; id: string } | null {
  const separator = raw.indexOf(":");
  if (separator <= 0 || separator === raw.length - 1) return null;
  return { host: raw.slice(0, separator), id: raw.slice(separator + 1) };
}

export function wireAgent(session: Session) {
  const id = address(session.host, session.id);
  return {
    id,
    sessionId: id,
    createdAt: session.createdAt,
    name: session.name,
    ...(ROLE_ASSIGNMENTS && session.worksAs !== undefined && { role: session.worksAs }),
    ...(session.emoji === "" ? {} : { emoji: session.emoji }),
    harness: fromHarness(session.harness),
    status: sessionStatus(session),
    workspace: wireWorkspace(session),
    requested: session.requested,
  };
}

export function wireReport({ state, summary, turn, at }: Report) {
  return { state, summary, turnId: turn, reportedAt: at };
}

function wireWorkspace({ host, workspace }: Session): string {
  if (/^file:\/\//i.test(workspace)) return workspace;
  return `file://${host}${workspace.startsWith("/") ? "" : "/"}${workspace}`;
}

export function wireRef(session: Session) {
  return { id: address(session.host, session.id), host: session.host, hostId: session.host, sessionId: session.id };
}

/** null is never. A project that nobody has set it for has ono-otp's own limit. */
const silentAfter = ({ silentAfterMinutes: own }: ShownProject) => own === undefined ? SILENT_AFTER_MINUTES : own;

// Whoever holds a role is one of the members. A vacant custom role has no key: clients cannot read a null there.
export function wireProject(project: ShownProject, members: readonly Session[]) {
  const { orchestrator } = project;
  const holder = orchestrator === "vacant" ? undefined : members.find(({ id }) => id === orchestrator.session);
  const roleBindings = Object.fromEntries(Object.entries(project.roleBindings ?? {}).flatMap(([role, sessionId]) => {
    const bound = members.find(({ id }) => id === sessionId);
    return bound ? [[role, wireRef(bound)]] : [];
  }));
  return {
    id: project.id,
    name: project.name,
    icon: project.icon,
    instructions: project.instructions,
    orchestratorInstructions: project.orchestratorInstructions ?? "",
    workerInstructions: project.workerInstructions ?? "",
    workerRoles: project.workerRoles ?? {},
    roleBindings,
    pinned: project.pinned,
    archived: project.archived,
    silentAfterMinutes: silentAfter(project),
    orchestrator: holder ? wireRef(holder) : "vacant",
    sessions: members.map(wireRef),
  };
}

export function wireWaitsOn(waits: WaitsOn | null) {
  return waits?.reason === "turn" ? { reason: waits.reason, turnId: waits.turn, ahead: waits.ahead } : waits;
}

export function wireSubmission(host: string, agentId: string, submission: Submission) {
  const { id, requestId, delivery, createdAt, updatedAt } = submission;
  return { id: address(host, id), quiet: submission.quiet ?? false, agentId, requestId, delivery, createdAt, updatedAt, ...submissionState(submission) };
}

export type RefusalState = Extract<Submission, { status: "busy" }>["state"];

export function refusalMessage(state: RefusalState): string {
  return state === "dirty"
    ? "The tab was held for an earlier delivery (dirty). Its composer may be empty."
    : `The agent could not take a turn (${state}).`;
}

type WireState = { state: "queued" | "cancelled" | "running" | "completed" | "failed"; error?: { code: string; message: string } };

/** With its type, so that a new status cannot be left out. */
function submissionState(submission: Submission): WireState {
  switch (submission.status) {
    case "queued":
    case "cancelled":
      return { state: submission.status };
    case "delivered":
      if (submission.outcome === "completed") return { state: "completed" };
      if (submission.outcome !== null) {
        return { state: "failed", error: {
          code: submission.outcome, message: "the prompt was taken; do not resend blindly",
        } };
      }
      if (submission.turn === null) {
        return { state: "running", error: { code: "not_linked", message: "No turn has been linked yet." } };
      }
      return { state: "running" };
    case "busy":
      return { state: "failed", error: { code: "busy", message: refusalMessage(submission.state) } };
    // RFD 0014, section 5: its worker had no tab, and none could be opened.
    case "failed":
      return { state: "failed", error: { code: "not_reopened", message: `${submission.reason}. Nothing was typed, so it is safe to send again.` } };
    // Not terminal, and not safe to resend: the text may already be in the tab.
    case "unconfirmed":
      return {
        state: "running",
        error: { code: "unconfirmed", message: "Delivery could not be confirmed. A person has to decide in the viewer; do not resend." },
      };
  }
}
