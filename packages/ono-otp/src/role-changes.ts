// RFD 0018 §4, FromAbove. In a batch even the orchestrator can move. Authority and
// the roles at stake both come from the state before the whole command.
import type { Project } from "./contract";
import type { Draft, Refusal } from "#otp/draft";
import { holderOf, ORCHESTRATOR, storedIn } from "#otp/holders";
import { workerOf } from "#otp/tabs";

export function checkChange({ before, caller }: Draft, project: string | null, role: string, to: string | null): Refusal {
  if (caller === "viewer") return undefined;
  if (caller && typeof caller === "object") {
    const actor = workerOf(before, caller.tab);
    if (actor && actor.host === caller.host && !actor.ended) {
      if (holderOf(before, project, ORCHESTRATOR) === actor.id) return undefined;
      if (to === null && holderOf(before, project, role) === actor.id) return undefined;
    }
  }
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
