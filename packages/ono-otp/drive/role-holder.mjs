import { instructionsFor } from "#otp/assignment";
import { recipient } from "#otp/draft";
import { project as projectOf } from "#otp/queries";
import { transition } from "#otp/transition";
import { upgrade } from "#otp/upgrade";
import { NAMES, some, Three } from "./three.mjs";
import { prepare } from "./world.ts";

const ROLES = { Orchestrator: "orchestrator", Custom: "custom" };
const CUSTOM = "c".repeat(4_000);
const SHORT = "Lead.";
/** It fits alone, and not beside `CUSTOM`. */
const LONG = "o".repeat(5_000);

const HOLDERS = [null, "One", "Two"];
/** Who has been given what, and whether One has ended since or the project been archived. A seed chooses one. */
const IN_USE = HOLDERS.flatMap(lead => HOLDERS.flatMap(custom => [true, false].flatMap(isShort => [false, true].flatMap(ended =>
  [false, true].map(archived => ({ lead, custom, isShort, ended, archived }))))))
  .filter(({ lead, custom, isShort, ended }) => isShort || lead === null || lead !== custom || (ended && lead === "One"));

/** What an older ono-worker can have left behind. A seed chooses one. */
const LEFT = [false, true].flatMap(erased => [false, true].flatMap(moved => [false, true].flatMap(fits =>
  [{}, { defined: true }, { defined: true, given: true }, { defined: true, given: true, both: true }].map(more => ({ erased, moved, fits, ...more })))));

/** `role_holder` in specs/custom-worker-roles.spock, against the sessions, the project and the answers of ono-otp. */
export function roleHolder({ model, seed }) {
  const three = new Three({ orchestratorInstructions: SHORT, workerRoles: { custom: CUSTOM } });
  const { w, projectId } = three;
  const must = did => { if (!did) throw new Error(`the start was refused: ${w.refused}`); };
  const role = (session, more = {}) => three.command("projects_role", { projectId, role: "custom", session, ...more });
  const isDefined = () => Object.hasOwn(three.project.workerRoles ?? {}, "custom");
  const fits = () => three.project.orchestratorInstructions === SHORT;

  if (model === "role_holder_in_use") {
    const { lead, custom, isShort, ended, archived } = IN_USE[seed % IN_USE.length];
    if (lead) must(three.command("projects_orchestrate", { projectId, session: three.ids[lead] }));
    if (custom) must(role(three.ids[custom]));
    if (ended) must(three.end("One"));
    if (!isShort) must(three.update({ orchestratorInstructions: LONG }));
    if (archived) must(three.update({ archived: true }));
  }
  if (model === "role_holder_from_an_old_state") {
    must(role(three.ids.One) && three.end("One"));
    three.store({ roleBindings: { custom: three.ids.One } });
    w.state = upgrade(w.state);
  }
  if (model === "role_holder_after_a_rollback") {
    const { erased, moved, defined, given, both, fits: isShort } = LEFT[seed % LEFT.length];
    must(role(three.ids.One) && three.end("One"));
    const { lastHolders } = three.project;
    // Where an erased session was before does not matter, and the spec says nowhere.
    if (moved || erased) must(three.move_out("One"));
    if (erased) must(three.erase("One"));
    must(three.update({ orchestratorInstructions: isShort ? SHORT : LONG, workerRoles: { custom: defined ? CUSTOM : null } }));
    if (given) {
      const { project } = three;
      const roles = both ? ["orchestrator"] : ["custom"];
      three.storeTold("Two", { role: both ? "orchestrator" : "worker", instructions: instructionsFor(project, roles) });
    }
    three.store({ lastHolders, ...(given && { roleBindings: { custom: three.ids.Two } }), ...(both && { orchestrator: { session: three.ids.Two } }) });
    w.state = upgrade(w.state);
  }

  /** Whom `projects_get` names. */
  const named = name => {
    const answer = projectOf(w.state, { projectId });
    const { orchestrator, roleBindings } = answer.value.project;
    return name === "orchestrator" ? orchestrator === "vacant" ? null : orchestrator.session : roleBindings?.[name] ?? null;
  };
  /**
   * Who gets what is for the orchestrator. A prompt to a session is for the role as well if that session holds it, so anybody else
   * whose prompt goes there is named instead. The prompts are tried on a state that is thrown away.
   */
  const mail = () => {
    const reader = recipient(w.state, { orchestratorOf: projectId });
    const asked = NAMES.filter(name => three.status(name) === "Running").filter(name => {
      const args = { agentId: three.ids[name], requestId: "try", text: "Hello.", delivery: "followUp" };
      const tried = transition(w.state, prepare({ type: "command", command: { name: "agents_prompt", args } }),
        { now: w.clock, inputId: "try", mailboxLimit: 50 });
      if (!tried.ok) return false;
      const { mailbox, inFlight } = tried.value.state;
      return [...mailbox, ...inFlight.map(sent => sent.mail)].some(({ message, target }) => message.includes("try") && "orchestratorOf" in target);
    }).map(name => three.ids[name]);
    return asked.find(id => id !== reader) ?? reader;
  };
  const told = name => {
    if (!three.isAlive(name)) return [];
    const { role: its, instructions } = three.session(name).assignment;
    return [...its === "orchestrator" ? ["Orchestrator"] : [], ...instructions.includes(CUSTOM) ? ["Custom"] : []];
  };

  const steps = {
    give(which, name) {
      const session = three.ids[name];
      if (three.status(name) !== "Running" || !three.isMember(name) || named(ROLES[which]) === session) return false;
      return which === "Orchestrator" ? three.command("projects_orchestrate", { projectId, session })
        : role(session, { expectedSession: named("custom") });
    },
    take_away() {
      const { roleBindings, lastHolders } = three.project;
      if (!roleBindings?.custom && !lastHolders?.custom) return false;
      return role(null, { expectedSession: named("custom") });
    },
    change_texts: () => three.update({ orchestratorInstructions: fits() ? LONG : SHORT }),
    archive_project: () => !three.project.archived && three.update({ archived: true }),
    bring_project_back: () => three.project.archived && three.update({ archived: false }),
    delete_role: () => isDefined() && three.update({ workerRoles: { custom: null } }),
    define_role: () => !isDefined() && three.update({ workerRoles: { custom: CUSTOM } }),
  };
  const shared = ["end", "delete", "deletion_fails", "erase", "move_out", "move_in", "wake", "restart", "never_opened"];

  return {
    three,
    step(action, args) {
      if (steps[action]) return steps[action](...args);
      if (!shared.includes(action)) throw new Error(`unknown action ${action}`);
      return three[action](...args);
    },
    snapshot: () => ({
      status: NAMES.map(name => [name, three.status(name)]),
      members: three.members(),
      archived: three.project.archived,
      defined: isDefined(),
      ...three.stored(ROLES),
      told: NAMES.map(name => [name, told(name)]),
      fits: fits(),
      resumes: some(three.resumes),
      named: Object.entries(ROLES).map(([key, name]) => [key, some(three.nameOf(named(name)))]),
      mail: some(three.nameOf(mail())),
      // ono-worker can start anew after any step, and reads what is stored through this.
      is_settled: upgrade(w.state) === w.state,
    }),
  };
}
