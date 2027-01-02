import { isDeepStrictEqual } from "node:util";
import { project } from "../src/queries.ts";
import { Account, completed } from "../test/helpers.mjs";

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

function supervise(account, worker, links) {
  const supervisions = new Map(account.state.supervisions);
  for (const [id, target, options] of links) {
    supervisions.set(id, { id, worker, target, createdAt: 0, updatedAt: 0, ...options });
  }
  account.state = { ...account.state, supervisions };
}

function linksToOrchestrator(account, worker) {
  return [...account.state.supervisions.values()].filter(link =>
    link.worker === worker && link.target.orchestratorOf === account.projectId);
}

const block = { type: "blocked", record: null, on: "permission" };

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
  rollback_checks_current_authority() {
    const denied = caller => {
      const account = seeded();
      account.caller = caller(account);
      const removal = result(account, snapshot(account).teamDigest);
      return !removal.ok && removal.unchanged && removal.error?.code === "forbidden";
    };
    const allowed = seeded();
    allowed.caller = { host: "h", tab: allowed.orchestrator };
    return {
      token_refused: denied(() => "mcp"),
      member_refused: denied(account => ({ host: "h", tab: account.worker })),
      host_refused: denied(account => ({ host: "other", tab: account.orchestrator })),
      orchestrator_removes: setTeam(allowed, snapshot(allowed).teamDigest)
        && snapshot(allowed).project.team === undefined,
    };
  },
  rollback_keeps_newest_attempt() {
    const account = seeded();
    const next = account.open(account.projectId);
    queue(account, "research");
    account.ready(account.worker);
    const older = account.delivery().key;
    account.run("projects_role", { projectId: account.projectId, role: "research", session: next });
    account.ready(next);
    const newer = account.delivery().key;
    account.busy(older, "working");
    const before = account.state.inFlight.find(({ key }) => isDeepStrictEqual(key, older));
    const removed = setTeam(account, snapshot(account).teamDigest);
    const queued = account.state.mailbox.find(({ message }) => message === newer.message);
    const pending = account.state.inFlight.find(({ key }) => isDeepStrictEqual(key, newer));
    const noResend = account.sent("deliver").length === 0;
    account.must({ type: "taken", key: newer });
    return {
      late_busy_observed: older.message === newer.message && older.session !== newer.session
        && before?.refused === true && before.startedAt > (pending?.startedAt ?? Infinity),
      newest_reader: removed && queued?.target.session === next && pending?.mail.target.session === next,
      newest_key_delivers: noResend && account.status("req") === "delivered",
    };
  },
  rollback_drops_self_signal() {
    const account = seeded();
    const { orchestrator, projectId } = account;
    const other = account.open(projectId);
    const research = { leadOf: projectId, lead: "research" };
    supervise(account, orchestrator, [["own-block", research, { on: ["blocked"] }]]);
    supervise(account, other, [["other-block", research, { on: ["blocked"] }]]);
    const ownEvent = account.tell(orchestrator, block);
    const otherEvent = account.tell(other, block);
    const waiting = event => account.state.mailbox.some(({ source }) => source.eventId === event);
    const queuedBefore = waiting(ownEvent) && waiting(otherEvent);
    const removed = setTeam(account, snapshot(account).teamDigest);
    const dropped = !waiting(ownEvent);
    const kept = waiting(otherEvent);
    account.gather();
    account.ready(orchestrator);
    const { key } = account.delivery();
    const wake = account.state.inFlight.find(item => isDeepStrictEqual(item.key, key));
    return {
      self_signal_removed: removed && queuedBefore && dropped,
      only_other_signal_delivered: kept && key.session === orchestrator
        && wake?.mail.source.events.includes(otherEvent) && !wake.mail.source.events.includes(ownEvent),
    };
  },
  rollback_coalesces_supervisions() {
    const account = seeded();
    const { projectId } = account;
    const worker = account.open(projectId);
    const legacy = { orchestratorOf: projectId };
    const [defaultLink] = linksToOrchestrator(account, worker);
    supervise(account, worker, [
      ["once-completed", { leadOf: projectId, lead: "research" }, { on: ["completed"], once: true }],
      [defaultLink.id, legacy, { on: ["blocked"] }],
    ]);
    const removed = setTeam(account, snapshot(account).teamDigest);
    const links = linksToOrchestrator(account, worker);
    const heard = event => account.state.mailbox.some(({ target, source }) => target.orchestratorOf === projectId
      && (source.eventId === event || source.lines?.some(({ eventId }) => eventId === event)));
    const heardBlock = heard(account.tell(worker, block));
    const first = account.tell(worker, completed("first"));
    const second = account.tell(worker, completed("second"));
    return {
      merged_options: removed && links.length === 1 && links[0].id === defaultLink.id && !links[0].once
        && isDeepStrictEqual(new Set(links[0].on), new Set(["blocked", "completed"])),
      still_hears_future_turns: heardBlock && heard(first) && heard(second)
        && linksToOrchestrator(account, worker).length === 1,
    };
  },
  rollback_preserves_compatible_expiry() {
    const exercise = on => {
      const account = seeded();
      const { projectId } = account;
      const worker = account.open(projectId);
      const [existing] = linksToOrchestrator(account, worker);
      supervise(account, worker, [
        [existing.id, existing.target, { on, once: true }],
        ["once-completed", { leadOf: projectId, lead: "research" }, { on: ["completed"], once: true }],
      ]);
      if (!setTeam(account, snapshot(account).teamDigest)) throw new Error("rollback refused");
      const merged = linksToOrchestrator(account, worker);
      account.tell(worker, completed("after-rollback"));
      return { merged, remains: linksToOrchestrator(account, worker).length };
    };
    const matching = exercise(undefined);
    const different = exercise(["blocked"]);
    return {
      same_turn_expires: matching.merged.length === 1 && matching.merged[0].on === undefined
        && matching.merged[0].once === true && matching.remains === 0,
      different_turn_stays: different.merged.length === 1 && !different.merged[0].once && different.remains === 1,
    };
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

