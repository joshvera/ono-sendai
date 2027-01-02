import type { Command } from "./contract";
import { invalid, type Draft, type Refusal } from "#otp/draft";
import { isValidRoleName, roleSize } from "#otp/assignment";
import { cleared, isDefined } from "#otp/holders";
import { roleDigest } from "#otp/queries";
import { ACCOUNT_ROLES } from "#otp/request";
import { checkAccountEdit } from "#otp/role-changes";
import { projectProblems, ROLE, roleProblems } from "#otp/role-limits";
import { setProject, tell } from "#otp/roles";
import { roleInventory } from "#otp/upgrade";

type Edit = Extract<Command, { name: "roles_set" | "roles_remove" }>;

export function editRole(draft: Draft, command: Edit): Refusal {
  if (!ACCOUNT_ROLES) return invalid("role", "Account role editing is disabled.");
  const denied = checkAccountEdit(draft);
  if (denied) return denied;
  const { role, digest } = command.args;
  if (!isValidRoleName(role)) return invalid("role", "Expected a custom role name.");
  const { before } = draft;
  const existing = before.roles?.get(role);
  if (existing ? digest !== roleDigest(existing.text) : digest !== undefined || command.name === "roles_remove") {
    return invalid("digest", "Role changed. Read roles_list and edit the current text.");
  }
  const roles = new Map(before.roles);
  if (command.name === "roles_remove") {
    const blocked: string[] = [];
    for (const session of before.sessions.values()) {
      if (!session.ended && session.worksAs === role) blocked.push("session " + session.id);
    }
    for (const project of before.projects.values()) {
      const use = roleInventory(before, project).get(role);
      if (!use) continue;
      const local = isDefined(project, role);
      if (use.lead || (!local && (use.holder || use.tasks.length))) {
        blocked.push(project.name);
      } else if (!local && use.last) setProject(draft, cleared(project, role));
    }
    if (blocked.length) return invalid("role", "Role is required in " + blocked.join(", "));
    roles.delete(role);
  } else {
    const { text } = command.args;
    if (!text.trim()) return invalid("text", "Expected nonempty role instructions.");
    roles.set(role, { text });
    const size = roleSize({}, [role], roles);
    const problems = size > ROLE ? [role + " exceeds " + ROLE + " by " + (size - ROLE)] : [];
    for (const project of before.projects.values()) {
      if (!before.roles && project.archived) continue;
      if (!before.roles) problems.push(...projectProblems(project));
      problems.push(...roleProblems(before, project, project, roles, before.roles ? "account" : "activation"));
    }
    if (problems.length) return invalid("text", problems.join(". "));
  }
  draft.next.roles = roles;
  draft.next.revision += 1;
  if (command.name === "roles_set") {
    for (const project of before.projects.values()) {
      if (project.archived || isDefined(project, role)) continue;
      const use = roleInventory(before, project).get(role);
      if (!use) continue;
      const recipients = new Set(use.workers);
      if (use.holder && !use.suspended) recipients.add(use.holder);
      for (const id of recipients) tell(draft, id);
    }
  }
}
