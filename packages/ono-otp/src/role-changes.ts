// RFD 0018 §4, FromAbove. In a batch even the orchestrator can move. Authority and
// the roles at stake both come from the state before the whole command.
import type { Project } from "./contract";
import type { Draft, Refusal } from "#otp/draft";
import { holderOf, ORCHESTRATOR, storedIn } from "#otp/holders";
import { workerOf } from "#otp/tabs";

function verifiedActor({ before, caller }: Draft): string | undefined {
  if (!caller || typeof caller !== "object") return undefined;
  const actor = workerOf(before, caller.tab);
  return actor && actor.host === caller.host && !actor.ended ? actor.id : undefined;
}

function mayOrchestrate({ before, caller }: Draft, project: string | null, actor: string | undefined): boolean {
  return caller === "viewer" || (actor !== undefined && holderOf(before, project, ORCHESTRATOR) === actor);
}

/** Project authority alone never conveys account authority. There is no stored account delegation yet. */
export function checkAccountEdit({ caller }: Draft): Refusal {
  if (caller !== "viewer") return { code: "forbidden", reason: "Only the account owner can edit account roles." };
}

export function checkProjectEdit(draft: Draft, project: string): Refusal {
  if (!mayOrchestrate(draft, project, verifiedActor(draft))) return { code: "forbidden" };
}

export function checkTeamRemoval(draft: Draft, project: string): Refusal {
  if (mayOrchestrate(draft, project, verifiedActor(draft))) return undefined;
  return {
    code: "forbidden",
    reason: "Only the viewer or this project's orchestrator can remove its team. Agents must use change_role through ono mcp handoff.",
  };
}

export function checkChange(draft: Draft, project: string | null, role: string, to: string | null): Refusal {
  const { before } = draft;
  const actor = verifiedActor(draft);
  if (mayOrchestrate(draft, project, actor)) return undefined;
  if (actor !== undefined && to === null && holderOf(before, project, role) === actor) return undefined;
  return {
    code: "forbidden",
    reason: "Only the viewer or this project's orchestrator can change roles. A holder may give up its own role. Agents must use change_role through ono mcp handoff.",
  };
}

/** Moving, deleting or archiving can take several roles away, including a suspended one or one awaiting restart. */
export function checkRemoval(draft: Draft, project: Project, session?: string): Refusal {
  const { held, last } = storedIn(project);
  for (const [role, id] of [...held, ...last]) {
    if (session !== undefined && session !== id) continue;
    const denied = checkChange(draft, project.id, role, null);
    if (denied) return denied;
  }
  return undefined;
}
