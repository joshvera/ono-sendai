// Drives `driven_account` in specs/role-change-otp.spock against real `transition` with a real
// `caller`, two hosts, and a resumed tab. The verdict is computed independently from the real
// states before and after, the real speaker, and what the viewer would have changed.
import { Draft } from "#otp/draft";
import { ORCHESTRATOR, storedIn } from "#otp/holders";
import { addTab, tabOf, workerOfCommand } from "#otp/tabs";
import { transition } from "#otp/transition";
import { prepare, World } from "./world.ts";

const AGENTS = ["Boss", "Member", "By", "Far", "Guest"];
const ROLES = ["Orch", "Build"];
const MAC = "mac";
const LINUX = "linux";
const HOSTS = { Mac: MAC, Linux: LINUX };
const MODES = { Archiving: "archive", Erasing: "erase" };
const FROM_MODE = { archive: "Archiving", erase: "Erasing" };
const ANSWERS = {
  forbidden: "Forbidden",
  archived: "Archived",
  session_ended: "SessionEnded",
  not_a_member: "NotMember",
  session_in_other_project: "InOther",
  orchestrator_protected: "Protected",
  invalid_argument: "Invalid",
  already_managed: "Managed",
};

const some = value => value === null ? "None" : { Some: value };

function speakerOf(from) {
  if (from === "Viewer") return { kind: "Anyone" };
  if (from === "Token") return { kind: "Nobody" };
  const [host, tab] = from.Speaks;
  if (host === "Mac" && tab === "BossTab") return { kind: "Agent", agent: "Boss" };
  if (host === "Mac" && tab === "MemberTab") return { kind: "Agent", agent: "Member" };
  if (host === "Mac" && tab === "ByTab") return { kind: "Agent", agent: "By" };
  if (host === "Linux" && tab === "FarTab") return { kind: "Agent", agent: "Far" };
  return { kind: "Nobody" };
}

function holds(obs, role, agent) {
  return obs.roles[role].held === agent && !obs.archived && obs.life[agent] === "Live";
}

function hasSay(obs, who, role, leaves) {
  if (who.kind === "Anyone") return true;
  if (who.kind === "Nobody") return false;
  return holds(obs, "Orch", who.agent) || (leaves && holds(obs, role, who.agent));
}

function touches(before, next, role) {
  const was = before.roles[role];
  const now = next.roles[role];
  const closes = was.held !== null && before.life[was.held] === "Live" && next.life[was.held] !== "Live";
  return was.held !== now.held || was.last !== now.last || closes
    || (!before.archived && next.archived && (was.held !== null || was.last !== null));
}

function touchesWithoutSay(before, next, who) {
  return ROLES.some(role => {
    const nobodyGetsIt = !AGENTS.some(agent => holds(next, role, agent));
    return touches(before, next, role) && !hasSay(before, who, role, nobodyGetsIt);
  });
}

function isSameObs(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function roleAccount() {
  const w = new World();
  w.online(MAC, ["adopt"]);
  w.online(LINUX, ["adopt"]);
  const mine = w.project("Mine");
  const other = w.project("Other");
  w.command({ name: "projects_update", args: { projectId: mine, workerRoles: { build: "Build" } } });
  const boss = w.open(mine, MAC);
  const member = w.open(mine, MAC);
  const by = w.open(mine, MAC);
  const far = w.open(other, LINUX);
  w.promote(mine, boss);
  w.command({ name: "projects_role", args: { projectId: mine, role: "build", session: member } });

  // Member was resumed before this starts: OldTab was its first tab, MemberTab is its current tab.
  const oldTab = member;
  const memberTab = "member-tab";
  {
    const draft = new Draft(w.state, { now: w.clock, inputId: "resume-member", mailboxLimit: 50 });
    addTab(draft, member, memberTab);
    w.state = draft.next;
  }

  const guest = "guest";
  w.must({
    type: "found",
    host: MAC,
    agents: [{ session: guest, harness: "codex", workspace: `file://${MAC}/w`, label: null }],
  });

  const ids = { Boss: boss, Member: member, By: by, Far: far, Guest: guest };
  const byId = new Map(AGENTS.map(agent => [ids[agent], agent]));
  const tabs = { BossTab: boss, OldTab: oldTab, MemberTab: memberTab, ByTab: by, FarTab: far };
  const erasedPlace = new Map();
  let events = 0;
  let lastAnswer = "Quiet";
  let lastVerdict = "Fine";

  const callerOf = from => {
    if (from === "Viewer") return "viewer";
    if (from === "Token") return "mcp";
    const [host, tab] = from.Speaks;
    return { host: HOSTS[host], tab: tabs[tab] };
  };

  const lifeOf = (agent, state) => {
    const id = ids[agent];
    const session = state.sessions.get(id);
    if (!session) return agent === "Guest" && !erasedPlace.has("Guest") ? "Live" : "Gone";
    if (session.ended) return "Ended";
    if (session.archived) {
      const pending = [...state.pendingHostCommands.values()].find(
        entry => entry.command.name === "agents_delete" && workerOfCommand(entry) === id,
      );
      if (!pending) throw new Error(`archived live session ${agent} without pending delete`);
      return { Closing: FROM_MODE[pending.command.args.mode] };
    }
    return "Live";
  };

  const observeState = (state, fallbackPlace = null) => {
    const project = state.projects.get(mine);
    const newProject = [...state.projects.values()].find(p => p.id !== mine && p.id !== other);
    const place = Object.fromEntries(AGENTS.map(agent => {
      const session = state.sessions.get(ids[agent]);
      if (!session) {
        return [agent, erasedPlace.get(agent) ?? fallbackPlace?.[agent] ?? "Unadopted"];
      }
      const pid = session.assignment.projectId;
      const where = pid === mine ? "Mine"
        : pid === other ? "Other"
        : pid === null ? "Nowhere"
        : newProject && pid === newProject.id ? "New"
        : null;
      if (!where) throw new Error(`unexpected project ${pid} for ${agent}`);
      return [agent, where];
    }));
    const life = Object.fromEntries(AGENTS.map(agent => [agent, lifeOf(agent, state)]));
    const { held, last } = storedIn(project);
    const roles = {
      Orch: {
        held: held.has(ORCHESTRATOR) ? byId.get(held.get(ORCHESTRATOR)) : null,
        last: last.has(ORCHESTRATOR) ? byId.get(last.get(ORCHESTRATOR)) : null,
      },
      Build: {
        held: held.has("build") ? byId.get(held.get("build")) : null,
        last: last.has("build") ? byId.get(last.get("build")) : null,
      },
    };
    return {
      place,
      life,
      roles,
      archived: project.archived === true,
      has_build: Object.hasOwn(project.workerRoles ?? {}, "build"),
      created: newProject !== undefined,
    };
  };

  const toCommand = cmd => {
    if (cmd === "Shelve") return { name: "projects_update", args: { projectId: mine, archived: true } };
    if ("Give" in cmd) {
      const [role, to] = cmd.Give;
      const session = to === "None" ? null : ids[to.Some];
      if (role === "Orch") return { name: "projects_orchestrate", args: { projectId: mine, session } };
      return { name: "projects_role", args: { projectId: mine, role: "build", session } };
    }
    if ("Move" in cmd) {
      const [batch, to] = cmd.Move;
      const projectId = to === "Nowhere" ? null : to === "Mine" ? mine : undefined;
      if (projectId === undefined) throw new Error(`unexpected Move target: ${to}`);
      return {
        name: "projects_move",
        args: { projectId, sessions: batch.map(a => ids[a]) },
      };
    }
    if ("Create" in cmd) {
      return { name: "projects_create", args: { name: "New", sessions: cmd.Create.map(a => ids[a]) } };
    }
    if ("Delete" in cmd) {
      const [agent, mode] = cmd.Delete;
      return { name: "agents_delete", args: { agentId: ids[agent], mode: MODES[mode] } };
    }
    if ("Patch" in cmd) {
      const { restores, drops } = cmd.Patch;
      return {
        name: "projects_update",
        args: {
          projectId: mine,
          ...(restores && { archived: false }),
          ...(drops && { workerRoles: { build: null } }),
        },
      };
    }
    if ("Adopt" in cmd) {
      return {
        name: "agents_adopt",
        args: { host: MAC, agentId: guest, projectId: mine, orchestrator: cmd.Adopt.orchestrator },
      };
    }
    throw new Error(`unknown command ${JSON.stringify(cmd)}`);
  };

  const isAsked = (obs, cmd) => {
    if (cmd === "Shelve") return true;
    if ("Give" in cmd) {
      const [, to] = cmd.Give;
      return to === "None" || obs.life[to.Some] !== "Gone";
    }
    if ("Move" in cmd) return cmd.Move[0].every(agent => obs.life[agent] !== "Gone");
    if ("Create" in cmd) return !obs.created && cmd.Create.every(agent => obs.life[agent] !== "Gone");
    if ("Delete" in cmd) {
      const life = obs.life[cmd.Delete[0]];
      return life === "Live" || life === "Ended";
    }
    if ("Patch" in cmd) return !cmd.Patch.drops || obs.has_build;
    if ("Adopt" in cmd) return true;
    throw new Error(`unknown command ${JSON.stringify(cmd)}`);
  };

  const steps = {
    command(from, cmd) {
      const beforeState = w.state;
      const before = observeState(beforeState);
      if (!isAsked(before, cmd)) return false;

      const raw = toCommand(cmd);
      const tried = transition(
        beforeState,
        prepare({ type: "command", command: raw, caller: "viewer" }),
        { now: w.clock + w.tick, inputId: "judge", mailboxLimit: 50 },
      );
      const would = observeState(tried.ok ? tried.value.state : beforeState, before.place);

      w.caller = callerOf(from);
      const ok = w.send({ type: "command", command: raw });
      const answer = ok ? "Accepted" : ANSWERS[w.refused];
      if (!answer) throw new Error(`unexpected refusal code: ${w.refused}`);
      if (ok && typeof cmd === "object" && "Adopt" in cmd) {
        const adoptCmd = w.effects.find(effect => effect.type === "host_command" && effect.command.name === "agents_adopt");
        if (adoptCmd) {
          w.must({ type: "host_result", request: adoptCmd.request, session: adoptCmd.session, result: { type: "ok" } });
        }
      }
      for (const agent of AGENTS) {
        if (!w.state.sessions.has(ids[agent]) && before.place[agent] !== "Unadopted") {
          erasedPlace.set(agent, before.place[agent]);
        }
      }
      const after = observeState(w.state, before.place);

      const who = speakerOf(from);
      const lacks = typeof cmd === "object" && "Give" in cmd
        ? !hasSay(before, who, cmd.Give[0], cmd.Give[1] === "None")
        : typeof cmd === "object" && "Adopt" in cmd
          ? cmd.Adopt.orchestrator && !hasSay(before, who, "Orch", false)
          : touchesWithoutSay(before, would, who);
      const verdict = answer !== "Accepted" && !isSameObs(before, after) ? "Torn"
        : touchesWithoutSay(before, after, who) || (answer === "Accepted" && lacks) ? "Wronged"
        : answer === "Forbidden" && !lacks ? "Overruled"
        : "Fine";

      lastAnswer = answer;
      lastVerdict = verdict;
      return true;
    },

    end(agent) {
      if (agent !== "Boss" && agent !== "Member") return false;
      const session = w.state.sessions.get(ids[agent]);
      if (!session || session.ended || session.archived) return false;
      w.must({
        type: "event",
        event: {
          id: `ev${++events}`,
          session: tabOf(session),
          sequence: session.sequence + 1,
          event: { type: "ended", reason: "normal", stranded: false, evidence: null },
        },
      });
      lastAnswer = "Quiet";
      return true;
    },

    closed(agent, ok) {
      const session = w.state.sessions.get(ids[agent]);
      if (!session || session.ended || !session.archived) return false;
      const pending = [...w.state.pendingHostCommands.values()].find(
        entry => entry.command.name === "agents_delete" && workerOfCommand(entry) === ids[agent],
      );
      if (!pending) return false;
      const beforePlace = observeState(w.state).place[agent];
      if (!ok) {
        w.must({
          type: "host_result",
          request: pending.request,
          session: pending.session,
          result: { type: "failed", reason: "busy" },
        });
      } else {
        w.must({
          type: "host_result",
          request: pending.request,
          session: pending.session,
          result: { type: "ok" },
        });
        const afterConfirm = w.state.sessions.get(ids[agent]);
        if (afterConfirm && !afterConfirm.ended) {
          w.must({
            type: "event",
            event: {
              id: `ev${++events}`,
              session: tabOf(afterConfirm),
              sequence: afterConfirm.sequence + 1,
              event: { type: "ended", reason: "normal", stranded: false, evidence: null },
            },
          });
        }
        if (!w.state.sessions.has(ids[agent])) erasedPlace.set(agent, beforePlace);
      }
      lastAnswer = "Quiet";
      return true;
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(`unknown action ${action}`);
      return steps[action](...args);
    },
    snapshot() {
      const obs = observeState(w.state);
      return {
        place: AGENTS.map(agent => [agent, obs.place[agent]]),
        life: AGENTS.map(agent => [agent, obs.life[agent]]),
        roles: ROLES.map(role => [role, { held: some(obs.roles[role].held), last: some(obs.roles[role].last) }]),
        archived: obs.archived,
        has_build: obs.has_build,
        created: obs.created,
        answer: lastAnswer,
        verdict: lastVerdict,
      };
    },
  };
}
