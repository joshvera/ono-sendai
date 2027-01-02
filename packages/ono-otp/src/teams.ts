import { isValidRoleName } from "#otp/assignment";
import type { Commands, Project, TeamPlan } from "./contract";
import { invalid, notFound, type Draft, type Refusal, type Target } from "#otp/draft";
import { isLead, ORCHESTRATOR, storedFor, storedIn, withRoles } from "#otp/holders";
import { teamDigest, teamPlan } from "#otp/queries";
import { leavesLead, setProject, superviseByRole, tell } from "#otp/roles";

export function checkLead(project: Project, role: string, session: string): Refusal {
  if (!project.team || !isLead(project, role)) return undefined;
  const other = Object.keys(project.team.leads).find(lead => lead !== role && storedFor(project, lead) === session);
  return other === undefined ? undefined : invalid("session", 'Session already holds the lead "' + other + '".');
}

function samePlan(stored: Project["team"], proposed: TeamPlan): boolean {
  const current = teamPlan(stored);
  const leads = [...proposed.leads].sort();
  return current !== null && current.orchestrator === proposed.orchestrator
    && current.leads.length === leads.length && current.leads.every((lead, index) => lead === leads[index]);
}

const targetsLead = (target: Target, project: string): target is Extract<Target, { leadOf: string }> =>
  "leadOf" in target && target.leadOf === project;

export function setTeam(draft: Draft, args: Commands["projects_team_set"]["args"]): Refusal {
  const { projectId, digest, team } = args;
  const project = draft.next.projects.get(projectId);
  if (!project) return notFound("project", projectId);
  if (teamDigest(project.team) !== digest) return invalid("digest", "Team changed. Read projects_get and make a new plan.");
  if (team !== null) {
    const leads = new Set(team.leads);
    if (!leads.has(team.orchestrator) || leads.size !== team.leads.length || !team.leads.every(isValidRoleName)) {
      return invalid("team", "A team needs distinct custom lead names and an orchestrator among them.");
    }
    return samePlan(project.team, team) ? undefined : invalid("team", "Team creation and changes are disabled.");
  }
  if (!project.team) return undefined;
  return removeTeam(draft, project, project.team);
}

function removeTeam(draft: Draft, project: Project, team: NonNullable<Project["team"]>): Refusal {
  const { next } = draft;
  const { id } = project;
  const { held, last } = storedIn(project);

  // Mail can be queued and have an outstanding attempt at the same time. Both copies must keep its reader.
  const attempts = new Map<string, string>();
  for (const { key } of [...next.inFlight, ...next.unresolved].sort((a, b) => a.startedAt - b.startedAt)) {
    attempts.set(key.message, key.session);
  }
  const prompts = [...next.mailbox, ...next.retained.map(({ mail }) => mail)];
  const vacant = new Set<string>();
  for (const { source, target, message } of prompts) {
    if (source.type === "prompt" && targetsLead(target, id) && target.lead !== team.orchestrator
      && !attempts.has(message) && !held.has(target.lead)) vacant.add(target.lead);
  }
  if (vacant.size > 0) return invalid("team", "Cancel the waiting prompts or fill these vacant leads first: " + [...vacant].sort().join(", ") + ".");

  const orchestrator = { orchestratorOf: id };
  function retarget<T extends { target: Target }>(mail: T): T {
    return targetsLead(mail.target, id) ? { ...mail, target: orchestrator } : mail;
  }

  function retargetMail<T extends { target: Target; message: string; source: { type: string } }>(mail: T): T {
    if (!targetsLead(mail.target, id)) return mail;
    if (mail.target.lead === team.orchestrator) return retarget(mail);
    const attempted = attempts.get(mail.message);
    const session = mail.source.type === "prompt" ? attempted ?? held.get(mail.target.lead)
      : mail.source.type === "timer" ? attempted : undefined;
    return session === undefined ? retarget(mail) : { ...mail, target: { session } };
  }

  const { team: _team, ...legacy } = project;
  const lastOrchestrator = project.lastHolders?.[ORCHESTRATOR] ?? last.get(team.orchestrator);
  const restored = new Map(last);
  if (!held.has(ORCHESTRATOR) && lastOrchestrator !== undefined) restored.set(ORCHESTRATOR, lastOrchestrator);
  setProject(draft, withRoles(legacy, { held, last: restored }));
  next.mailbox = next.mailbox.map(retargetMail);
  next.inFlight = next.inFlight.map(pending => ({ ...pending, mail: retargetMail(pending.mail) }));
  next.unresolved = next.unresolved.map(pending => ({ ...pending, mail: retargetMail(pending.mail) }));
  next.retained = next.retained.map(item => ({ ...item, mail: retargetMail(item.mail) }));
  next.supervisions = new Map([...next.supervisions].map(([key, link]) => [key, retarget(link)]));
  for (const [session] of next.sessions) leavesLead(draft, session, id);
  for (const lead of Object.keys(team.leads)) {
    const holder = held.get(lead);
    if (lead !== team.orchestrator && holder !== undefined) superviseByRole(draft, holder, id);
    if (holder !== undefined) tell(draft, holder);
  }
  next.revision += 1;
  return undefined;
}

