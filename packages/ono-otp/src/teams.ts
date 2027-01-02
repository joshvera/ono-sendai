import { isValidRoleName } from "#otp/assignment";
import type { Commands, Project, Supervision, TeamPlan } from "./contract";
import { invalid, notFound, type Draft, type Mail, type Pending, type Refusal, type Target } from "#otp/draft";
import { isLead, ORCHESTRATOR, storedFor, storedIn, withRoles } from "#otp/holders";
import { projectTimerRemoval } from "#otp/lead-timer-removal";
import { teamDigest, teamPlan } from "#otp/queries";
import { checkTeamRemoval } from "#otp/role-changes";
import { distinct, includes } from "#otp/silence";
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
  const denied = checkTeamRemoval(draft, projectId);
  if (denied) return denied;
  return removeTeam(draft, project, project.team);
}

function removeTeam(draft: Draft, project: Project, team: NonNullable<Project["team"]>): Refusal {
  const { next } = draft;
  const { id } = project;
  const { held, last } = storedIn(project);

  // Choose once for every copy. A live decision belongs to its reader,
  // even when another tab received a later send before the lead returned.
  const forProject = ({ mail }: Pending) => mail.source.type === "prompt" && targetsLead(mail.target, id);
  const bySend = (a: Pending, b: Pending) => (a.attemptOrder ?? a.startedAt) - (b.attemptOrder ?? b.startedAt);
  const sends = next.inFlight.filter(forProject).sort(bySend);
  const attempts = new Map<string, string>();
  for (const { key } of [...sends, ...next.unresolved.filter(forProject)]) {
    attempts.set(key.message, key.session);
  }
  const prompts = [...next.mailbox, ...next.retained.map(({ mail }) => mail)];
  const vacant = new Set<string>();
  for (const { source, target, message } of prompts) {
    if (source.type === "prompt" && targetsLead(target, id) && target.lead !== team.orchestrator
      && !attempts.has(message) && !held.has(target.lead)) vacant.add(target.lead);
  }
  if (vacant.size > 0) return invalid("team", "Cancel the waiting prompts or fill these vacant leads first: " + [...vacant].sort().join(", ") + ".");

  // Use intact addresses and attempt keys. Silence cleanup below must see the projected mailbox.
  Object.assign(next, projectTimerRemoval(next, id, team.orchestrator));
  const orchestrator = { orchestratorOf: id };
  function retarget<T extends { target: Target }>(mail: T): T {
    return targetsLead(mail.target, id) ? { ...mail, target: orchestrator } : mail;
  }

  function retargetMail<T extends { target: Target; message: string; source: { type: string } }>(mail: T): T {
    if (!targetsLead(mail.target, id)) return mail;
    if (mail.target.lead === team.orchestrator) return retarget(mail);
    const attempted = attempts.get(mail.message);
    const session = mail.source.type === "prompt" ? attempted ?? held.get(mail.target.lead) : undefined;
    return session === undefined ? retarget(mail) : { ...mail, target: { session } };
  }

  const isRetargetedSelfSignal = ({ target, source }: Mail) => targetsLead(target, id)
    && source.type === "signal" && source.worker === held.get(ORCHESTRATOR);

  removeLeadSilences(draft, id, team.orchestrator, held.get(ORCHESTRATOR));
  const { team: _team, ...legacy } = project;
  const lastOrchestrator = project.lastHolders?.[ORCHESTRATOR] ?? last.get(team.orchestrator);
  const restored = new Map(last);
  if (!held.has(ORCHESTRATOR) && lastOrchestrator !== undefined) restored.set(ORCHESTRATOR, lastOrchestrator);
  setProject(draft, withRoles(legacy, { held, last: restored }));
  next.mailbox = next.mailbox.filter(mail => !isRetargetedSelfSignal(mail)).map(retargetMail);
  next.inFlight = next.inFlight.map(pending => ({ ...pending, mail: retargetMail(pending.mail) }));
  next.unresolved = next.unresolved.map(pending => ({ ...pending, mail: retargetMail(pending.mail) }));
  next.retained = next.retained.filter(({ mail }) => !isRetargetedSelfSignal(mail))
    .map(item => ({ ...item, mail: retargetMail(item.mail) }));
  next.supervisions = retargetSupervisions(next.supervisions, id);
  for (const [session] of next.sessions) leavesLead(draft, session, id);
  for (const lead of Object.keys(team.leads)) {
    const holder = held.get(lead);
    if (lead !== team.orchestrator && holder !== undefined) superviseByRole(draft, holder, id);
    if (holder !== undefined) tell(draft, holder);
  }
  // Older readers consult the link. A merged link may name a different lead's
  // prior read, or may have just been created for a former lead.
  const links = new Map(next.supervisions);
  for (const [key, link] of next.supervisions) {
    if (!("orchestratorOf" in link.target) || link.target.orchestratorOf !== id) continue;
    const silence = next.sessions.get(link.worker)?.silence;
    if (!silence) continue;
    const { toldSilence, ...rest } = link;
    const told = includes(silence.told, orchestrator);
    if (told !== (toldSilence === silence.since))
      links.set(key, told ? { ...rest, toldSilence: silence.since } : rest);
  }
  next.supervisions = links;
  next.revision += 1;
  return undefined;
}

/** Only the orchestrator's lead carries its history across removal. Other
 * leads' unread reports move there once, unless that role has already heard.
 * A worker may have moved away, or have readers in more than one project. */
function removeLeadSilences(draft: Draft, id: string, lead: string, holder: string | undefined): void {
  const role = { orchestratorOf: id };
  const previous = { leadOf: id, lead };
  const moved = new Set<string>();
  draft.next.mailbox = draft.next.mailbox.filter(({ target, source }) => {
    if (!targetsLead(target, id) || source.type !== "signal" || source.kind !== "silent") return true;
    const { worker } = source;
    if (worker === holder) return false;
    const silence = draft.next.sessions.get(worker)?.silence;
    if (target.lead !== lead && (moved.has(worker) || includes(silence?.told, previous))) return false;
    moved.add(worker);
    return true;
  });
  const convert = (marks: readonly Target[]) => marks.flatMap(mark =>
    !targetsLead(mark, id) ? [mark] : mark.lead === lead ? [role] : []);
  for (const [worker, { silence }] of draft.next.sessions) {
    if (!silence || (!moved.has(worker) && !silence.told?.some(mark => targetsLead(mark, id)))) continue;
    const readRoles = convert(silence.readRoles ?? []);
    const kept = convert(silence.told ?? []);
    if (moved.has(worker)) kept.push(role);
    const told = distinct(kept).filter(mark => worker !== holder || !("orchestratorOf" in mark)
      || mark.orchestratorOf !== id || includes(readRoles, role));
    draft.session(worker, { silence: { ...silence, told, readRoles } });
  }
}

function retargetSupervisions(links: ReadonlyMap<string, Supervision>, project: string): ReadonlyMap<string, Supervision> {
  const result = new Map(links);
  const byWorker = new Map<string, Supervision[]>();
  for (const link of links.values()) {
    if (targetsLead(link.target, project)) {
      const group = byWorker.get(link.worker) ?? [];
      group.push(link);
      byWorker.set(link.worker, group);
    }
  }
  if (!byWorker.size) return links;

  // Keep the orchestrator link's identity and delivery options if it was already there.
  for (const link of links.values()) {
    if ("orchestratorOf" in link.target && link.target.orchestratorOf === project) {
      byWorker.get(link.worker)?.unshift(link);
    }
  }
  for (const group of byWorker.values()) {
    const [first, ...rest] = group;
    if (first === undefined) continue;
    for (const link of rest) result.delete(link.id);
    const on = group.every(link => link.on !== undefined)
      ? [...new Set(group.flatMap(link => link.on ?? []))] : undefined;
    const hearsCompletion = (link: Supervision) => link.on?.includes("completed") ?? true;
    const once = group.every(link => link.once && hearsCompletion(link) === hearsCompletion(first));
    const { on: _on, once: _once, ...link } = first;
    result.set(first.id, { ...link, target: { orchestratorOf: project }, ...(on && { on }), ...(once && { once }) });
  }
  return result;
}
