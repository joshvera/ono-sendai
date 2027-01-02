// `ono restart` (RFD 0010, and RFD 0018 for the roles). onod closes the tab, and this puts the conversation and the roles back in one step.
import type { Project, RestartAnswer, RestartedRole, Session, State } from "./contract";
import { ASSIGNMENT_LIMIT, fitsFor, whatFits } from "#otp/assignment";
import { wake } from "#otp/agents";
import { invalid, leadTarget, notFound, sameTarget, type Draft, type Refusal } from "#otp/draft";
import { given, holderOf, inOrder, isLead, ORCHESTRATOR, rolesLastOf, rolesOf, rolesStoredFor } from "#otp/holders";
import { promote, setProject, takesLead, tell, unsupervise } from "#otp/roles";
import { conversationOwner } from "#otp/tabs";

const projectOf = ({ projects }: Pick<State, "projects">, { assignment: { projectId } }: Session): Project | undefined =>
  projectId === null ? undefined : projects.get(projectId);

/** Where its roles are, and why this session cannot be restarted. It changes nothing. */
export function restartable(state: State, id: string): RestartAnswer {
  const session = state.sessions.get(id);
  if (!session) return { successor: null, role: "unknown", error: "There is no such session." };
  const project = projectOf(state, session);
  const holder = holderOf(state, session.assignment.projectId, ORCHESTRATOR);
  const role = rolesOf(state, session).length > 0 ? "same" as const : holder === null ? "vacant" as const : "other" as const;
  const beside = session.placement?.splitWith;
  const error = session.ended ? "It has ended."
    : session.compute ? "This worker has no available tab. Wake it first."
    // Nobody holds a role there, so this has to come before the next one.
    : !project || project.archived ? "Its project is archived or gone."
    : role !== "same" ? "It does not hold the orchestrator or a custom worker role of its project."
    : session.adoption !== null ? "A person started this agent, so ono does not know how to resume it."
    // Ending a session gives such an attempt up and sends the prompt again, which only a person may decide.
    // Mail from before it had the role names the session, and would be cancelled with it.
    : [...state.mailbox, ...state.inFlight.map(({ mail }) => mail)].some(({ source, target }) =>
      source.type === "prompt" && "session" in target && target.session === id) ? "A prompt for this session alone is on its way to it."
    : state.unresolved.some(({ key }) => key.session === id) ? "A prompt to it waits for a person's decision: see `ono settle`."
    : beside !== undefined && state.sessions.get(beside)?.ended !== null ? "Its tab was beside one that is gone, so it cannot be opened there again."
    : null;
  return { successor: null, role, error };
}

/** The project in which this session can be given a role, or null. */
const givesRoles = (project: Project | undefined, { archived, assignment }: Session): Project | null =>
  project && !project.archived && !archived && assignment.projectId === project.id ? project : null;

/** Of the roles that the old session had last, those that its successor can be told of beside what it has. */
const givesBack = (project: Project, old: string, successor: string) =>
  project.team ? teamRoles(project, project.team.orchestrator, rolesStoredFor(project, successor), rolesLastOf(project, old)) :
  whatFits(project, rolesStoredFor(project, successor), rolesLastOf(project, old));

/** Choose one lead before fitting plain roles. If it cannot fit, no other lead takes its place (RFD 0020 §2). */
function teamRoles(project: Project, orchestrator: string, held: readonly string[], waiting: readonly string[]) {
  const plain = waiting.filter(role => !isLead(project, role));
  if (held.some(role => isLead(project, role))) return whatFits(project, held, plain);
  // rolesLastOf is in name order. The orchestrator's lead also brings the orchestrator's instructions.
  const lead = waiting.includes(orchestrator) ? orchestrator : waiting.find(role => isLead(project, role));
  if (!lead) return whatFits(project, held, plain);
  const withLead = lead === orchestrator ? [...held, ORCHESTRATOR, lead] : [...held, lead];
  if (!fitsFor(project, withLead)) return whatFits(project, held, plain);
  return [lead, ...whatFits(project, withLead, plain)];
}

const named = (roles: readonly string[]) => roles.map(role => `"${role}"`).join(", ");
const fitError = (roles: readonly string[]) =>
  `What the new session is told would not fit in ${ASSIGNMENT_LIMIT} characters with ${named(roles)} as well. Shorten a text or take another role away from it, then restart it once more.`;

/** Only an identified, no-team orchestrator may be recovered with projects_orchestrate. */
export type RestartResult = RestartAnswer & { recovery?: "worker_guided" | "orchestrator" };

/** After an answer: how the step that restored it came out. */
export function restored(state: State, id: string): RestartResult {
  const old = state.sessions.get(id);
  if (!old) return { successor: null, role: "unknown", error: "There is no such session." };
  const project = projectOf(state, old);
  const owner = conversationOwner(state, id, id);
  const successor = owner?.compute ? undefined : owner;
  const waiting = rolesLastOf(project, id);
  const holds = successor ? rolesOf(state, successor) : [];
  const roles = inOrder([ORCHESTRATOR, ...Object.keys(project?.workerRoles ?? {})]).map((role): RestartedRole => ({
    role, waits: waiting.includes(role),
    holder: holds.includes(role) ? "new" : holderOf(state, project?.id ?? null, role) === null ? "vacant" : "other",
  }));
  // What it was told last says so, unless it ended while its role was suspended.
  const isOrchestrators = old.assignment.role === "orchestrator" || holds.includes(ORCHESTRATOR)
    || waiting.includes(project?.team?.orchestrator ?? ORCHESTRATOR);
  const role = isOrchestrators ? roles[0]?.holder ?? "vacant" : holds.length > 0 ? "new" : waiting.length > 0 ? "vacant" : "other";
  const recovery = isOrchestrators && successor && givesRoles(project, successor) && !project?.team
    ? "orchestrator" : "worker_guided";
  return { successor: successor?.id ?? null, role, error: whyNot(state, old, successor, role, waiting), recovery, ...(project && { roles }) };
}

function whyNot(
  state: State, old: Session, successor: Session | undefined, role: RestartAnswer["role"], waiting: readonly string[],
): string | null {
  if (!successor) return "The conversation was not opened again.";
  const project = projectOf(state, old);
  const open = givesRoles(project, successor);
  if (!open) {
    return project?.archived ? "Its project is archived, so it was reopened as a worker. Restart it once more when the project is back."
      : "The new session is in no project, in another one, or being deleted, so it was reopened as a worker.";
  }
  const member = leadTarget(state, successor);
  const vacantLeads = waiting.filter(role => isLead(open, role));
  // An affiliated successor can receive only plain roles. A refused lead costs it no text.
  const back = member && vacantLeads.length > 0
    ? whatFits(open, rolesStoredFor(open, successor.id), waiting.filter(role => !isLead(open, role)))
    : givesBack(open, old.id, successor.id);
  const excluded = waiting.filter(other => !back.includes(other));
  if (vacantLeads.length > 0) {
    const held = rolesStoredFor(open, successor.id).find(role => isLead(open, role));
    const fill = `Use projects_role to fill ${named(vacantLeads)}.`;
    const plain = excluded.filter(role => !isLead(open, role));
    const advice = `${fill}${plain.length ? " " + fitError(plain) : ""}`;
    if (held) return `The new session already holds the lead "${held}". ${advice}`;
    if (member) return `The new session already belongs to "${member.lead}". ${advice}`;
  }
  if (excluded.length > 0) return fitError(excluded);
  if (back.length > 0) return `It is still the last holder of ${named(back)}. Restart it once more.`;
  switch (role) {
    case "new": return null;
    case "vacant":
      return "Nobody has the role now, but somebody had it since, or ono was updated in between. So it was reopened as a worker.";
    default:
      return old.assignment.role === "orchestrator" ? "Another session has the role now, so it was reopened as a worker."
        : "It is not the last holder of any role, so it was reopened as a worker.";
  }
}

/**
 * Wakes the conversation of a session that has ended, unless somebody has already, and gives the new session each role of which the old one
 * is still the last holder, as far as they fit. Its own assignment does not say which: that says `worker` if it ended while they were
 * suspended. It is all one step. Asking again changes nothing, or gives what could not be given before.
 */
export function restart(draft: Draft, id: string): Refusal {
  const old = draft.next.sessions.get(id);
  if (!old) return notFound("session", id);
  if (old.compute) return invalid("session", "This worker has no available tab. Wake it first.");
  if (!old.ended) return invalid("session", "Only a session that has ended can be restored.");
  let successor = conversationOwner(draft.next, id, id);
  if (successor?.compute) return invalid("session", "This worker has no available tab. Wake it first.");
  const member = leadTarget(draft.next, successor);
  if (!successor) {
    const refusal = wake(draft, { name: "agents_wake", args: { agentId: id } });
    if (refusal) return refusal;
    successor = conversationOwner(draft.next, id, id);
  }
  const project = successor && givesRoles(projectOf(draft.next, old), successor);
  if (!successor || !project) return undefined;
  const back = givesBack(project, id, successor.id);
  if (back.length === 0) return undefined;
  // A fresh wake can relinquish the affiliation it just inherited. An existing member keeps it.
  const roles = member && back.some(role => isLead(project, role))
    ? whatFits(project, rolesStoredFor(project, successor.id), rolesLastOf(project, id).filter(role => !isLead(project, role)))
    : back;
  if (roles.length === 0) return undefined;
  if (roles.some(role => isLead(project, role))) takesLead(draft, project.id, successor.id);
  setProject(draft, given(project, roles.filter(role => role !== ORCHESTRATOR), successor.id));
  if (roles.includes(ORCHESTRATOR)) {
    // A wake supervises for the role, which this session is about to hold itself.
    const role = { orchestratorOf: project.id };
    unsupervise(draft, ({ worker, target }) => worker === successor.id && sameTarget(target, role));
    promote(draft, project.id, successor.id);
  } else tell(draft, successor.id);
  draft.next.revision += 1;
  return undefined;
}
