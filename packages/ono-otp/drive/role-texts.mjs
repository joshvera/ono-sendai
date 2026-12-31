import { storedIn, withRoles } from "#otp/holders";
import { upgrade } from "#otp/upgrade";
import { NAMES, some, Three } from "./three.mjs";

const JOBS = { Lead: "orchestrator", Alpha: "alpha", Beta: "beta" };
const PIECES = ["OfLead", "OfWorkers", "OfAlpha", "OfBeta"];
/** Two of these fit into the 8,000 characters with every heading, and three do not. */
const UNIT = 3_900;
const LIMIT = 2;

/** Every length that the texts can have in the beginning. */
const lengths = [0, 1, 2];
const STARTS = lengths.flatMap(b => lengths.flatMap(a => lengths.flatMap(w => lengths.map(o => ({ OfLead: o, OfWorkers: w, OfAlpha: a, OfBeta: b })))))
  .filter(({ OfWorkers: w, OfAlpha: a, OfBeta: b }) => w + a <= LIMIT && w + b <= LIMIT);

const SESSIONS = [null, "One", "Two"];
/** Who has been given what, beside those lengths. */
const HOLDERS = SESSIONS.flatMap(Lead => SESSIONS.flatMap(Alpha => SESSIONS.map(Beta => ({ Lead, Alpha, Beta }))));
const sum = (text, jobs) => (jobs.includes("Lead") ? text.OfLead : text.OfWorkers)
  + (jobs.includes("Alpha") ? text.OfAlpha : 0) + (jobs.includes("Beta") ? text.OfBeta : 0);
const jobsOf = (held, name) => Object.keys(held).filter(job => held[job] === name);
/** Of what the spec allows only where One has several roles, and all of the texts together would be too long for it. */
const TIGHT = STARTS.flatMap(text => HOLDERS.map(held => ({ text, held })))
  .filter(({ text, held }) => ["One", "Two"].every(name => sum(text, jobsOf(held, name)) <= LIMIT))
  .filter(({ text, held }) => jobsOf(held, "One").length > 1 && Object.values(text).reduce((all, long) => all + long) > LIMIT)
  .flatMap(start => [{}, { ended: true }, { archived: true }].map(more => ({ ...start, ...more })));
/** One could not be told of the rest without the orchestrator's role, since the text for workers is longer. */
const HANDOVER = TIGHT.filter(({ text, held, ended, archived }) =>
  held.Lead === "One" && !ended && !archived && sum(text, jobsOf(held, "One").filter(job => job !== "Lead")) > LIMIT);
const inUse = seed => seed % 2 ? HANDOVER[(seed >> 1) % HANDOVER.length] : TIGHT[(seed >> 1) * 97 % TIGHT.length];

/** A role with an empty text is no role, so that of length 0 has one character. */
const custom = long => long === 0 ? "." : "c".repeat(long * UNIT);
const plain = long => "p".repeat(long * UNIT);
const longOf = text => Math.floor((text ?? "").length / UNIT);

/**
 * `role_texts` in specs/custom-worker-roles.spock, against ono-otp. The steps of an older ono-worker after a rollback are done by hand on what is
 * stored: what this one does with a session, without a word of the roles, and then the roles as the older one leaves them. To go forward
 * again is the real `upgrade`.
 */
export function roleTexts({ model, seed }) {
  // Two seeds that follow each other begin with something quite different.
  const { text: start, held: given, ended = false, archived = false } = model === "role_texts_in_use" ? inUse(seed)
    : { text: STARTS[seed * 97 % STARTS.length], held: {} };
  const three = new Three({
    orchestratorInstructions: plain(start.OfLead), workerInstructions: plain(start.OfWorkers),
    workerRoles: { alpha: custom(start.OfAlpha), beta: custom(start.OfBeta) },
  });
  const { w, projectId, ids } = three;
  const must = did => { if (!did) throw new Error(`the start was refused: ${w.refused}`); };
  let isOld = false, wasOld = false, upgradeDropped = false, keptBack = false;

  const heldBy = id => Object.keys(JOBS).filter(job => storedIn(three.project).held.get(JOBS[job]) === id);
  const holder = job => storedIn(three.project).held.get(JOBS[job]) ?? null;
  const lastOf = job => storedIn(three.project).last.get(JOBS[job]) ?? null;
  /** The custom role that the older one finds. */
  const firstCustom = id => heldBy(id).filter(job => job !== "Lead").slice(0, 1);
  const without = (held, jobs) => new Map([...held].filter(([role]) => !jobs.some(job => JOBS[job] === role)));

  /** A step of the older one. `next` gets who is stored for each role, and says who is after it. */
  const asOld = (step, next = held => held) => {
    const before = w.state;
    const { held, last } = storedIn(three.project);
    three.store(withRoles(three.project, { held: new Map(), last: new Map() }));
    if (!step()) {
      w.state = before;
      return false;
    }
    three.store(withRoles(three.project, { held: next(held), last }));
    return true;
  };
  const either = (step, next) => isOld ? asOld(step, next) : step();
  const promoted = (held, id) => new Map([...without(held, firstCustomIn(held, id)), ["orchestrator", id]]);
  const firstCustomIn = (held, id) => ["Alpha", "Beta"].filter(job => held.get(JOBS[job]) === id).slice(0, 1);
  const jobsIn = (held, id) => Object.keys(JOBS).filter(job => held.get(JOBS[job]) === id);

  const steps = {
    give(job, name) {
      const session = ids[name];
      if (isOld || three.status(name) !== "Running" || !three.isMember(name) || holder(job) === session) return false;
      return job === "Lead" ? three.command("projects_orchestrate", { projectId, session })
        : three.command("projects_role", { projectId, role: JOBS[job], session });
    },
    old_give(job, name) {
      const session = ids[name];
      if (!isOld || three.project.archived || three.status(name) !== "Running" || !three.isMember(name) || holder(job) === session) return false;
      if (job !== "Lead" && heldBy(session).length > 0) return false;
      return asOld(() => true, held => job === "Lead" ? promoted(held, session) : new Map([...held, [JOBS[job], session]]));
    },
    change_text(piece, long) {
      if (texts()[piece] === long) return false;
      const fields = {
        OfLead: { orchestratorInstructions: plain(long) }, OfWorkers: { workerInstructions: plain(long) },
        OfAlpha: { workerRoles: { alpha: custom(long) } }, OfBeta: { workerRoles: { beta: custom(long) } },
      };
      return either(() => three.update(fields[piece]));
    },
    take_away(job) {
      if (job === "Lead" || three.project.archived || (holder(job) === null && (isOld || lastOf(job) === null))) return false;
      return either(() => three.command("projects_role", { projectId, role: JOBS[job], session: null }), held => without(held, [job]));
    },
    end: name => either(() => three.end(name), held => held.get("orchestrator") === ids[name] ? without(held, ["Lead"]) : held),
    delete: name => holder("Lead") !== ids[name] && either(() => three.delete(name)),
    deletion_fails: name => either(() => three.deletion_fails(name)),
    erase: name => either(() => three.erase(name), held => without(held, jobsIn(held, ids[name]))),
    move_out: name => either(() => three.move_out(name),
      held => without(held, [...jobsIn(held, ids[name]).filter(job => job === "Lead"), ...firstCustomIn(held, ids[name])])),
    move_in: name => either(() => three.move_in(name)),
    archive_or_bring_back: () => either(() => three.update({ archived: !three.project.archived })),
    wake: name => either(() => three.wake(name)),
    restart(name) {
      if (isOld || name === "Third") return false;
      const wants = Object.keys(JOBS).filter(job => lastOf(job) === ids[name] && holder(job) === null);
      if (!three.restart(name)) return false;
      const isAble = three.isMember("Third") && !three.project.archived;
      keptBack = isAble && wants.some(job => holder(job) !== ids.Third);
      return true;
    },
    old_restart(name, wasLead) {
      if (!isOld || name === "Third" || three.status(name) !== "Ended" || (!wasLead && (firstCustom(ids[name]).length === 0 || !three.isMember(name)))) return false;
      // Without a word of the roles, `ono restart` is a wake, or nothing if there has been one.
      return asOld(() => three.restart(name), held => {
        if (!three.isMember("Third") || three.project.archived) return held;
        if (wasLead) return held.has("orchestrator") ? held : promoted(held, ids.Third);
        if (jobsIn(held, ids.Third).length > 0) return held;
        return new Map([...held, ...firstCustomIn(held, ids[name]).map(job => [JOBS[job], ids.Third])]);
      });
    },
    never_opened() {
      const { Third } = ids;
      return either(() => three.never_opened(), held => without(held, jobsIn(held, Third)));
    },
    rolls_back() {
      if (wasOld) return false;
      isOld = wasOld = true;
      return true;
    },
    rolls_forward() {
      if (!isOld) return false;
      isOld = false;
      const before = Object.keys(JOBS).filter(job => {
        const name = three.nameOf(holder(job));
        return name !== null && three.isAlive(name) && three.isMember(name);
      });
      w.state = upgrade(w.state);
      upgradeDropped = before.some(job => holder(job) === null);
      return true;
    },
  };

  const texts = () => {
    const { orchestratorInstructions, workerInstructions, workerRoles } = three.project;
    const all = [orchestratorInstructions, workerInstructions, workerRoles.alpha, workerRoles.beta];
    return Object.fromEntries(PIECES.map((piece, at) => [piece, longOf(all[at])]));
  };

  for (const [job, name] of Object.entries(given)) {
    if (name) must(steps.give(job, name));
  }
  if (ended) must(three.end("One"));
  if (archived) must(three.update({ archived: true }));

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(`unknown action ${action}`);
      const before = { upgradeDropped, keptBack };
      upgradeDropped = keptBack = false;
      if (steps[action](...args)) return true;
      ({ upgradeDropped, keptBack } = before);
      return false;
    },
    snapshot: () => ({
      text: Object.entries(texts()),
      status: NAMES.map(name => [name, three.status(name)]),
      members: three.members(),
      archived: three.project.archived,
      ...three.stored(JOBS),
      resumes: some(three.resumes),
      is_old: isOld,
      was_old: wasOld,
      upgrade_dropped: upgradeDropped,
      kept_back: keptBack,
    }),
  };
}
