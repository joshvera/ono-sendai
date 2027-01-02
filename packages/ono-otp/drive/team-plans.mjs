import { isDeepStrictEqual } from "node:util";
import { project } from "../src/queries.ts";
import { Account } from "../test/helpers.mjs";

const proposed = { orchestrator: "eng", leads: ["research", "eng"] };

function change(account, fields) {
  const current = account.state.projects.get(account.projectId);
  account.state = { ...account.state, projects: new Map(account.state.projects).set(current.id, { ...current, ...fields }) };
}

function seeded({ archived = false, vacant = false, lastOrchestrator = false } = {}) {
  const account = Account.team();
  const { orchestrator, worker, projectId } = account;
  change(account, {
    archived,
    // A stale copy must never be used while there is a team.
    orchestrator: { session: worker },
    workerRoles: { eng: "Engineering.", research: "Research.", audit: "Audit.", triage: "Triage." },
    roleBindings: { ...(!lastOrchestrator && { eng: orchestrator }), ...(!vacant && { research: worker }), audit: worker },
    lastHolders: { triage: worker, ...(lastOrchestrator && { eng: orchestrator }), ...(vacant && { research: worker }) },
    team: { orchestrator: "eng", leads: { eng: { vacantSince: null, toldVacant: false },
      research: { vacantSince: vacant ? 1 : null, toldVacant: false } } },
  });
  account.state = { ...account.state, sessions: new Map(account.state.sessions).set(orchestrator,
    { ...account.state.sessions.get(orchestrator), belongs: { project: projectId, lead: "research" } }) };
  return account;
}

const snapshot = account => project(account.state, { projectId: account.projectId }).value;
const setTeam = (account, digest, team = null) => account.run("projects_team_set", { projectId: account.projectId, digest, team });

function result(account, digest, team) {
  const before = account.state;
  const saved = structuredClone(before);
  const ok = setTeam(account, digest, team);
  return { ok, error: account.error, unchanged: account.state === before && isDeepStrictEqual(account.state, saved)
    && account.effects.length === 0 };
}

const noOp = ({ ok, unchanged }) => ok && unchanged;
const refused = ({ ok, unchanged, error }, field) => !ok && unchanged && error?.code === "invalid_argument" && error.field === field;

function queue(account, lead, attempted = false) {
  if (attempted) account.ready(account.worker);
  if (!account.prompt(account.worker, "req")) throw new Error("could not queue fixture prompt");
  const key = attempted ? account.delivery().key : null;
  if (key) account.must({ type: "unresolved", key });
  const named = { leadOf: account.projectId, lead };
  const retarget = mail => mail.source.type === "prompt" && mail.source.requestId === "req" ? { ...mail, target: named } : mail;
  account.state = { ...account.state, mailbox: account.state.mailbox.map(retarget),
    unresolved: account.state.unresolved.map(pending => ({ ...pending, mail: retarget(pending.mail) })) };
  return key;
}

export const cases = {
  digest_and_disabled() {
    const legacy = Account.team();
    const none = snapshot(legacy).teamDigest;
    const account = seeded();
    const first = snapshot(account);
    const plan = first.teamDigest;
    change(account, { instructions: "New text.", team: { ...first.project.team, leads: {
      research: { vacantSince: 9, toldVacant: true }, eng: { vacantSince: null, toldVacant: false },
    } } });
    const same = snapshot(account).teamDigest;
    change(account, { team: { ...snapshot(account).project.team, orchestrator: "research" } });
    return {
      compared: typeof none === "string" && typeof plan === "string" && none !== plan && same === plan
        && snapshot(account).teamDigest !== plan,
      unchanged: noOp(result(legacy, none)) && refused(result(legacy, none, proposed), "team")
        && refused(result(account, snapshot(account).teamDigest, proposed), "team"),
      stored: first.project.orchestrator?.session === account.orchestrator,
    };
  },
  rejects_stale_plans() {
    const account = seeded();
    const stale = snapshot(account).teamDigest;
    change(account, { team: { ...snapshot(account).project.team, orchestrator: "research" } });
    const edit = result(account, stale, proposed);
    const remove = result(account, stale);
    return { stale_edit: refused(edit, "digest"), stale_remove: refused(remove, "digest") };
  },
  same_plan_is_noop() {
    const account = seeded();
    return { no_op: noOp(result(account, snapshot(account).teamDigest, proposed)) };
  },
  holder_can_change_under_a_plan() {
    const account = seeded();
    account.offline();
    queue(account, "research");
    const plan = snapshot(account).teamDigest;
    const roleChanged = account.run("projects_role", { projectId: account.projectId, role: "research", session: null });
    const denied = result(account, plan);
    return {
      same_digest: roleChanged && typeof plan === "string" && snapshot(account).teamDigest === plan,
      refused: refused(denied, "team") && denied.error.reason.includes("research"),
      prompt_waits: account.state.mailbox.some(({ source, target }) => source.requestId === "req" && target.lead === "research"),
    };
  },
  removes_archived_atomically() {
    const account = seeded({ archived: true });
    const old = account.state;
    const { projectId, orchestrator, worker } = account;
    const digest = snapshot(account).teamDigest;
    const removed = setTeam(account, digest);
    const stored = account.state.projects.get(projectId);
    const supervision = [...account.state.supervisions.values()].some(link =>
      link.worker === worker && link.target.orchestratorOf === projectId);
    const removalRevision = account.state.revision;
    const archivedProjection = snapshot(account).project.orchestrator === "vacant";
    const restored = account.run("projects_update", { projectId, archived: false });
    return {
      removed: removed && stored.team === undefined && stored.archived && removalRevision === old.revision + 1
        && snapshot(account).teamDigest === snapshot(Account.team()).teamDigest,
      holders: archivedProjection && restored && stored.orchestrator?.session === orchestrator
        && snapshot(account).project.orchestrator?.session === orchestrator
        && isDeepStrictEqual(stored.roleBindings, old.projects.get(projectId).roleBindings),
      preserved: isDeepStrictEqual(stored.workerRoles, old.projects.get(projectId).workerRoles)
        && isDeepStrictEqual(stored.lastHolders, old.projects.get(projectId).lastHolders)
        && account.state.sessions.get(orchestrator).belongs === undefined && supervision,
    };
  },
  restores_last_orchestrator() {
    const account = seeded({ archived: true, lastOrchestrator: true, vacant: true });
    const removed = setTeam(account, snapshot(account).teamDigest);
    const stored = account.state.projects.get(account.projectId);
    return { restored_last: removed && stored.orchestrator === "vacant"
      && stored.lastHolders.orchestrator === account.orchestrator && stored.lastHolders.eng === account.orchestrator
      && stored.lastHolders.research === account.worker };
  },
  does_not_redirect_an_attempt() {
    const account = seeded({ vacant: true });
    const attempt = queue(account, "research", true);
    account.offline();
    const removed = setTeam(account, snapshot(account).teamDigest);
    return { same_tab: removed && account.state.unresolved[0]?.mail.target.session === account.worker
      && isDeepStrictEqual(account.state.unresolved[0]?.key, attempt)
      && !account.state.mailbox.some(({ message }) => message === attempt.message)
      && account.status("req") === "unconfirmed"
      && account.sent("deliver").length === 0 };
  },
  role_api_obeys_stored_team() {
    const account = seeded();
    const { projectId, worker, orchestrator } = account;
    const before = account.state;
    const secondLead = account.run("projects_orchestrate", { projectId, session: worker, mode: "promote" });
    const unassign = account.run("projects_role", { projectId, role: "eng", session: null });
    const erase = account.run("projects_update", { projectId, workerRoles: { eng: null } });
    const unchanged = before === account.state;
    const next = account.open(projectId);
    const took = account.run("projects_role", { projectId, role: "eng", session: next });
    const shown = snapshot(account).project;
    return { protected: !secondLead && !unassign && !erase && unchanged,
      alias: took && shown.orchestrator?.session === next && shown.roleBindings.eng === next
        && shown.roleBindings.research === worker && shown.roleBindings.eng !== orchestrator };
  },
};

