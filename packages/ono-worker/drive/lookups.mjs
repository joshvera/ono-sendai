// Drives the shipped ono-worker in workerd through specs/handoff-lookups.spock. spock test starts it with the name of the
// model and, for a control, the rule to break.
//
// The driver has the two hosts with their tabs (test/support/onod.ts), and the MCP client that moves and archives agents. Every look-up
// goes over the connection of a host, as onod sends it.
import { createInterface } from "node:readline";
import { breaking } from "../test/support/breaking.mjs";
import { Onod } from "../test/support/onod.ts";
import { accessFor, bundled, eventually, Worker } from "../test/support/worker.mjs";

/** What agents_submission does for everybody else, for these submissions. */
const makesRecords = of => `for (const { key, status, turn, outcome, agentId, requestId } of state.submissions.values()) {
      if (status === "delivered" && turn && outcome && ${of}) this.#machine.issue(key.session, turn, requestId, outcome);
    }`;
const ASKED = 'asked.wanted.some(one => one.tool === "agents_submission" && one.agentId.endsWith(":" + agentId))';
const ACCOUNT = "ono-worker/src/account.ts", LOOKUP = "ono-worker/src/lookup.ts";
const CHECK = "if (!worker || worker.ended || worker.archived || worker.assignment.projectId !== asked.project) return null;";
// [source file, expression that occurs once, replacement]
const broken = {
  an_ended_session_is_answered: [ACCOUNT, "!worker || worker.ended || worker.archived", "!worker || worker.archived"],
  an_archived_session_is_answered: [ACCOUNT, "!worker || worker.ended || worker.archived", "!worker || worker.ended"],
  any_host_asks_for_any_session: [ACCOUNT, "return worker?.host === host ? worker : undefined;", "return worker;"],
  a_session_asks_about_any_project: [ACCOUNT, "worker.archived || worker.assignment.projectId !== asked.project", "worker.archived"],
  any_agent_is_known: [LOOKUP, "return session?.assignment.projectId === this.#project ?", "return session ?"],
  // The agent is asked for in its own project, and only for its prompts.
  any_prompt_is_known: [LOOKUP, "await callTool(otp,", `await callTool(one.tool !== "agents_submission" ? otp
      : new OneProject(state, state.sessions.get(one.agentId.slice(one.agentId.indexOf(":") + 1))?.assignment.projectId ?? project),`],
  whoever_has_ended_is_unknown: [LOOKUP, "session?.assignment.projectId === this.#project ?", "session?.assignment.projectId === this.#project && !session.ended ?"],
  a_look_up_makes_a_record: [ACCOUNT, "return lookUp(state, asked);", `${makesRecords(ASKED)}\n    return lookUp(state, asked);`],
  a_look_up_comes_before_the_check: [ACCOUNT, CHECK, `${CHECK.replace("return null;", "{")}\n    ${makesRecords(ASKED)}\n    return null;\n    }`],
};

const [model, fault] = process.argv.slice(2);
if (!["look_ups", "look_ups_by_one_who_stays"].includes(model)) throw new Error("unknown model " + model);
const askerStays = model === "look_ups_by_one_who_stays";
if (fault !== undefined && !broken[fault]) throw new Error("unknown control " + fault);
const script = await bundled("../../src/index.ts", fault === undefined ? [] : [breaking(fault, broken[fault])]);

const cleanups = [];
// Each run has an account of its own.
const ACCOUNTS = 1_000;
const HOSTS = ["mac", "linux"];
let worker, accounts = [];
async function nextAccount() {
  if (!accounts.length) {
    for (const cleanup of cleanups.splice(0)) await cleanup();
    accounts = Array.from({ length: ACCOUNTS }, (_, n) => "a" + n);
    worker = await Worker.start({ after: cleanup => cleanups.push(cleanup) }, { access: accessFor(accounts, HOSTS), script });
  }
  return accounts.pop();
}

const LIVES = { unavailable: "Ended", archived: "Archived", idle: "Lives", working: "Lives" };
const REQUEST = "the-prompt";

async function begin() {
  const account = await nextAccount();
  const tool = (name, args) => worker.tool(name, args, account);
  const onods = { Mac: new Onod("mac"), Linux: new Onod("linux") };
  await Promise.all(Object.values(onods).map(onod => worker.connect(onod, account)));

  const projects = {};
  for (const name of ["Mine", "Other"]) projects[name] = (await tool("projects_create", { name, instructions: "" })).project.id;
  const open = async (name, host, project) => {
    const { agent: { id } } = await tool("agents_create", {
      idempotencyKey: "create-" + name, harness: "claude-code", workspace: `file://${onods[host].host}/w`, name, projectId: projects[project],
    });
    const tab = onods[host].tab(id.slice(id.indexOf(":") + 1));
    tab.ready();
    return { tab, onod: onods[host], project, life: "Lives", hasFinished: false };
  };
  const agents = {
    Asker: await open("asker", "Mac", "Mine"), Mate: await open("mate", "Mac", "Mine"), Far: await open("far", "Linux", "Other"),
  };
  const heard = onod => eventually(() => onod.unacknowledged.length === 0, "every event to be stored");
  await Promise.all(Object.values(onods).map(heard));

  const addressOf = who => agents[who]?.tab.agentId ?? "mac:nobody";
  const nameOf = project => Object.keys(projects).find(name => projects[name] === project) ?? project;
  const wantedBy = question => {
    if (question === "WhatProject") return { tool: "projects_get" };
    const [[kind, who]] = Object.entries(question);
    return kind === "WhichAgent" ? { tool: "agents_get", agentId: addressOf(who) }
      : { tool: "agents_submission", agentId: addressOf(who), submissionId: REQUEST };
  };
  const said = (answers, { agentId }) => {
    if (answers === null) return "Refused";
    if (answers.length !== 1) throw new Error("another number of answers: " + JSON.stringify(answers));
    const [{ error, project, agent, submission }] = answers;
    if (error) return { unknownAgent: "UnknownAgent", unknownSubmission: "UnknownPrompt" }[error.code] ?? error.code;
    if (project) return { IsProject: nameOf(project.id) };
    if ((agent?.id ?? submission.agentId) !== agentId) throw new Error("about another agent: " + JSON.stringify(answers));
    return agent ? { IsAgent: LIVES[agent.status] ?? agent.status } : submission.state === "completed" ? "HasFinished" : submission.state;
  };

  let requests = 0, answer = "Silence", hasStored = false;
  const steps = {
    async moves(who, to) {
      const agent = agents[who];
      const project = to === "None" ? null : to.Some;
      if (!agent || agent.project === project) return false;
      await tool("projects_move", { sessions: [agent.tab.agentId], projectId: project === null ? null : projects[project] });
      agent.project = project;
    },
    async finishes_a_prompt(who) {
      const agent = agents[who];
      if (!agent || who === "Asker" || agent.life !== "Lives" || agent.hasFinished) return false;
      const { tab, onod } = agent;
      await tool("agents_prompt", { agentId: tab.agentId, requestId: REQUEST, text: "build it" });
      await eventually(() => tab.turn !== null, "the prompt to be taken");
      tab.finish();
      await heard(onod);
      agent.hasFinished = true;
    },
    async ends(who) {
      const agent = agents[who];
      if (!agent || !["Lives", "Leaves"].includes(agent.life)) return false;
      if (agent.life === "Leaves") agent.onod.carryOut(agent.closing);
      else agent.tab.end();
      await heard(agent.onod);
      agent.life = agent.life === "Leaves" ? "Archived" : "Ended";
    },
    async is_archived(who) {
      const agent = agents[who];
      if (!agent || !["Lives", "Ended"].includes(agent.life)) return false;
      const { onod, tab } = agent;
      const stays = who === "Asker" && agent.life === "Lives";
      const closes = agent.life === "Lives";
      onod.answers = !stays;
      const asked = tool("agents_delete", { agentId: tab.agentId, mode: "archive" });
      if (closes) {
        agent.closing = await eventually(() => onod.heard.find(({ type, session, command }) =>
          type === "host_command" && session === tab.session && command.name === "agents_delete"), "the order to close the tab");
      }
      if (stays) {
        // Its answer comes when the tab is closed. Nobody waits for that here.
        asked.catch(() => {});
        onod.answers = true;
      } else {
        await asked;
        await eventually(() => tab.ended, "the tab to close");
        await heard(onod);
      }
      agent.life = stays ? "Leaves" : "Archived";
    },
    async asks(host, by, of, question) {
      if (by === "Mate") return false;
      const onod = onods[host];
      const wanted = wantedBy(question);
      const request = `look-${++requests}`;
      const before = JSON.stringify(await worker.everything(account));
      onod.say({ type: "look_up", request, session: agents[by]?.tab.session ?? "nobody", project: projects[of], wanted: [wanted] });
      const { answers } = await eventually(() => onod.heard.find(message =>
        message.type === "look_up_result" && message.request === request), "an answer");
      answer = said(answers, wanted);
      hasStored = JSON.stringify(await worker.everything(account)) !== before;
    },
  };

  return {
    async step(action, args) {
      if (!steps[action]) throw new Error("unknown action " + action);
      if (askerStays && action !== "asks" && args[0] === "Asker") return false;
      const took = await steps[action](...args) !== false;
      if (took && action !== "asks") [answer, hasStored] = ["Silence", false];
      return took;
    },
    snapshot: () => ({ answer, has_stored: hasStored }),
    end() {
      for (const onod of Object.values(onods)) onod.disconnect();
    },
  };
}

let now = null;
for await (const line of createInterface({ input: process.stdin })) {
  const request = JSON.parse(line);
  if (request.op === "quit") break;
  let outcome;
  if (request.op === "reset") {
    now?.end();
    now = await begin();
  } else outcome = await now.step(request.action.split("::").pop(), request.args) ? "took" : "refused";
  console.log(JSON.stringify({ outcome, state: now.snapshot() }));
}
now?.end();
for (const cleanup of cleanups) await cleanup();
