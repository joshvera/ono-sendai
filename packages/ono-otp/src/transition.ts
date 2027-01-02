import * as parking from "#otp/parking";
import type { Command, Input, State, Transition } from "./contract";
import { adopt } from "#otp/adoption";
import * as agents from "#otp/agents";
import { schedule, wake } from "#otp/alarm";
import { Draft, notFound, submissionKey, type Refusal } from "#otp/draft";
import { ingest } from "#otp/events";
import { publish } from "#otp/records";
import { commit, hint } from "#otp/inbox";
import * as host from "#otp/host";
import { dispatch } from "#otp/mailbox";
import { pruneTurns } from "#otp/outcomes";
import { restart } from "#otp/restart";
import { submission } from "#otp/queries";
import { ACCOUNT_ROLES } from "#otp/request";
import { editRole } from "#otp/account-roles";
import * as projects from "#otp/projects";
import { waitsOn } from "#otp/queued";
import * as stuck from "#otp/stuck";
import { answerToOlder, fromHost, refusalTo, toHost } from "#otp/tabs";
import * as timers from "#otp/timers";
import { setTeam } from "#otp/teams";
import * as waiting from "#otp/waiting";

export const empty: State = {
  recordHeads: new Map(), inbox: new Map(), inboxHints: new Map(),
  revision: 0, hosts: new Map(), found: new Map(), projects: new Map(), sessions: new Map(), supervisions: new Map(), timers: new Map(),
  unplaced: new Map(), origins: new Map(), records: new Map(), endedTurns: new Map(), seenEvents: new Set(), submissions: new Map(), creations: new Map(), mailbox: [], inFlight: [],
  unresolved: [], uncleared: [], stops: [], pendingHostCommands: new Map(), pendingSettles: [],
  pendingClears: [], failedClears: new Map(), clearSeqs: new Map(), refusals: new Map(), pendingConfirmations: [], retained: [],
  past: [], runs: new Map(), doubts: new Map(), windows: new Map(), stuck: new Map(), toldWaits: new Map(), catchingUp: new Map(),
};

/** Pure: the caller persists the state, then carries out the effects in order. */
export const transition: Transition = (state, input, context) => {
  if (input.type === "record") return publish(state, input.call);
  if (input.type === "inbox") {
    const written = commit(state, input.call);
    if (!written.ok || written.value.state === state) return written;
    const fresh = new Draft(written.value.state, context);
    hint(fresh);
    parking.check(fresh);
    schedule(fresh, false);
    return { ok: true, value: {
      state: fresh.next, effects: fresh.effects.map(effect => toHost(fresh, effect)), response: written.value.response,
    } };
  }
  if (ACCOUNT_ROLES && state.roles) {
    const id = input.type === "restart" ? input.session
      : input.type === "command" && input.command.name === "agents_wake" ? input.command.args.agentId : undefined;
    const project = id && state.sessions.get(id)?.assignment.projectId;
    if (project && state.projects.get(project)?.archived) return { ok: false, error: { code: "archived" } };
  }
  const draft = new Draft(state, context, input.type === "command" ? input.caller : undefined);
  const heard = fromHost(state, input);
  const error = heard ? apply(draft, heard) : undefined;
  if (error) return { ok: false, error: refusalTo(input, error) };
  if (input.type === "command" && input.command.name === "projects_team_set" && draft.next.projects === state.projects) {
    return { ok: true, value: { state, effects: [] } };
  }
  // Repair edits on a dormant project are storage-only. Do not drain unrelated queues or arrange a wake.
  if (ACCOUNT_ROLES && state.roles && input.type === "command" && input.command.name === "projects_update") {
    const id = input.command.args.projectId;
    if (state.projects.get(id)?.archived && draft.next.projects.get(id)?.archived) {
      return { ok: true, value: { state: draft.next, effects: [] } };
    }
  }
  // First of all, since it changes what waits, and for whom: a prompt opens a tab, or it fails and somebody is to be told.
  parking.resume(draft);
  // Before anything is sent, so that no alert is sent that is over. dispatch then gives up on attempts that are too old.
  stuck.sync(draft);
  dispatch(draft);
  hint(draft);
  stuck.sync(draft);
  waiting.tidy(draft);
  pruneTurns(draft);
  parking.check(draft);
  if (input.type === "command" && input.command.name === "agents_prompt") {
    const { agentId, requestId } = input.command.args;
    const found = submission(draft.next, agentId, requestId);
    if (!found.ok) return found;
    draft.response = {
      submission: found.value, duplicate: submission(state, agentId, requestId).ok,
      waitsBehind: waiting.waitsBehind(draft.next, submissionKey(agentId, requestId)),
      waitsOn: waitsOn(draft.next, agentId, requestId),
    };
  }
  schedule(draft, input.type === "alarm");
  const effects = [...(heard ? [] : answerToOlder(input)), ...draft.effects.map(effect => toHost(draft, effect))];
  return { ok: true, value: { state: draft.next, effects, ...(draft.response && { response: draft.response }) } };
};

function apply(draft: Draft, input: Exclude<Input, { type: "inbox" | "record" }>): Refusal {
  switch (input.type) {
    case "command": return run(draft, input.command);
    case "connection": return host.connect(draft, input.host);
    case "event": return ingest(draft, input.event);
    case "reply": return host.reply(draft, input.key, input.result);
    case "unresolved": return host.unresolved(draft, input.key);
    case "settle": return host.settle(draft, input.settle);
    case "clear": return host.clear(draft, input.clear);
    case "restart": return restart(draft, input.session);
    case "alarm":
      wake(draft);
      return undefined;
    default: return host.report(draft, input);
  }
}

function run(draft: Draft, command: Command): Refusal {
  switch (command.name) {
    case "roles_set":
    case "roles_remove": return editRole(draft, command);
    case "projects_create": return projects.create(draft, command.args);
    case "projects_update": return projects.update(draft, command.args);
    case "projects_team_set": return setTeam(draft, command.args);
    case "projects_move": return projects.move(draft, command.args);
    case "projects_orchestrate": return projects.orchestrate(draft, command.args);
    case "projects_role": return projects.assignRole(draft, command.args);
    case "projects_timer_set": return timers.set(draft, command.args);
    case "projects_timer_cancel": return timers.cancel(draft, command.args);
    case "agents_create": return agents.create(draft, command);
    case "agents_adopt": return adopt(draft, command.args);
    case "agents_update": return agents.update(draft, command.args);
    case "agents_configure": return agents.configure(draft, command);
    case "agents_prompt": return agents.prompt(draft, command.args);
    case "agents_cancel": return agents.cancel(draft, command.args);
    case "agents_delete": return agents.remove(draft, command);
    case "agents_wake": return agents.wake(draft, command);
    case "agents_supervise": return agents.watch(draft, command.args);
    case "agents_unsupervise": return agents.unwatch(draft, command.args);
    case "elicitation_create": {
      const { host: named, sessionId } = command.args;
      const target = named ?? (sessionId === undefined ? undefined : draft.next.sessions.get(sessionId)?.host);
      if (target === undefined) {
        return sessionId === undefined ? notFound("host", "") : notFound("session", sessionId);
      }
      const known = draft.next.hosts.get(target);
      if (!known) return notFound("host", target);
      if (!known.online) return { code: "unavailable", reason: `Host ${target} is offline.` };
      draft.effects.push({ type: "elicit", host: target, command });
      return undefined;
    }
  }
}
