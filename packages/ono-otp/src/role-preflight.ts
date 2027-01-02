// RFD 0021 §§3,5. Sizing only, for a valid name and nonblank text. This read
// neither authorizes a write nor reserves the snapshot for a later change.
import { roleSize } from "#otp/assignment";
import type { Commands, State } from "./contract";
import { projectProblems, ROLE, roleProblems } from "#otp/role-limits";

type Definition = Pick<Commands["roles_set"]["args"], "role" | "text">;

export function rolePreflight(state: State, { role, text }: Definition) {
  const first = new Map([[role, { text }]]);
  const size = roleSize({}, [role], first);
  // Even an empty map means activation already happened. In that case check
  // returns against the actual account, without simulating a replacement.
  const roles = state.roles ?? first;
  const activation: string[] | null = state.roles === undefined ? [] : null;
  const returns = [];
  for (const project of state.projects.values()) {
    if (project.archived) {
      const next = { ...project, archived: false };
      returns.push({ projectId: project.id, name: project.name, problems: [
        ...projectProblems(next, project),
        ...roleProblems(state, project, next, roles, "return"),
      ] });
    } else if (activation) {
      activation.push(...projectProblems(project), ...roleProblems(state, project, project, roles, "activation"));
    }
  }
  return { candidate: { role, size, excess: Math.max(0, size - ROLE) }, activation, returns };
}
