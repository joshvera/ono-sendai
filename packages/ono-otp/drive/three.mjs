import { storedIn } from "#otp/holders";
import { World } from "./world.ts";

export const some = value => value === null ? "None" : { Some: value };
export const NAMES = ["One", "Two", "Third"];

/** Three sessions and one project of ono-otp, for `role_holder` and `role_texts` in specs/custom-worker-roles.spock. */
export class Three {
  w = new World();
  ids = { One: null, Two: null, Third: null };
  /** Whose conversation Third goes on with. */
  resumes = null;
  /** What ono-otp does not keep of a session that is erased. */
  #erased = new Map();
  #ends = 0;

  constructor(texts) {
    this.w.online();
    this.projectId = this.w.project("p");
    this.update(texts);
    this.ids.One = this.w.open(this.projectId);
    this.ids.Two = this.w.open(this.projectId);
  }

  get project() {
    return this.w.state.projects.get(this.projectId);
  }

  session(name) {
    return this.w.state.sessions.get(this.ids[name]);
  }

  /** Of the sessions only a Third that never opened is forgotten here. The spec never has that name where one that is gone is stored. */
  nameOf(id) {
    return id === null || id === undefined ? null : NAMES.find(name => this.ids[name] === id) ?? "Third";
  }

  status(name) {
    const session = this.session(name);
    if (!session) return this.#erased.has(name) ? "Erased" : "Unborn";
    return session.ended ? "Ended" : session.archived ? "Closing" : "Running";
  }

  isAlive(name) {
    return ["Running", "Closing"].includes(this.status(name));
  }

  isMember(name) {
    return this.session(name) ? this.session(name).assignment.projectId === this.projectId : this.#erased.get(name) === true;
  }

  members() {
    return NAMES.filter(name => this.isMember(name));
  }

  /** What is stored of these roles: `{ held, last }`, by the names of the spec. */
  stored(roles) {
    const { held, last } = storedIn(this.project);
    const read = from => Object.entries(roles).map(([role, name]) => [role, some(this.nameOf(from.get(name)))]);
    return { held: read(held), last: read(last) };
  }

  command(name, args) {
    return this.w.send({ type: "command", command: { name, args } });
  }

  update(fields) {
    return this.command("projects_update", { projectId: this.projectId, ...fields });
  }

  // ─── Steps of both models ──────────────────────────────────────────────────

  end(name) {
    if (!this.isAlive(name)) return false;
    const event = { type: "ended", reason: "normal", stranded: false, evidence: null };
    return this.w.send({ type: "event", event: this.w.event(this.ids[name], `end${++this.#ends}`, event) });
  }

  delete(name) {
    return this.status(name) === "Running" && this.command("agents_delete", { agentId: this.ids[name], mode: "archive" });
  }

  deletion_fails(name) {
    return this.status(name) === "Closing" && this.#fails(name, "agents_delete");
  }

  erase(name) {
    if (this.status(name) !== "Ended") return false;
    const wasMember = this.isMember(name);
    if (!this.command("agents_delete", { agentId: this.ids[name], mode: "erase" })) return false;
    this.#erased.set(name, wasMember);
    return true;
  }

  move_out(name) {
    return this.session(name) !== undefined && this.isMember(name) && this.command("projects_move", { sessions: [this.ids[name]], projectId: null });
  }

  move_in(name) {
    return this.isAlive(name) && !this.isMember(name) && this.command("projects_move", { sessions: [this.ids[name]], projectId: this.projectId });
  }

  wake(name) {
    if (this.status(name) !== "Ended" || this.status("Third") !== "Unborn") return false;
    return this.command("agents_wake", { agentId: this.ids[name] }) && this.#opened(name);
  }

  restart(name) {
    const third = this.status("Third");
    if (this.status(name) !== "Ended" || !(third === "Unborn" || (this.resumes === name && third === "Running"))) return false;
    return this.w.send({ type: "restart", session: this.ids[name] }) && this.#opened(name);
  }

  /** onod says so before it has said anything else of that tab. */
  never_opened() {
    if (!this.isAlive("Third") || !this.#fails("Third", "agents_wake")) return false;
    this.ids.Third = null;
    this.resumes = null;
    return true;
  }

  #opened(name) {
    const next = [...this.w.state.sessions.values()].find(({ resumedFrom, ended }) => resumedFrom === this.ids[name] && !ended);
    this.ids.Third = next?.id ?? null;
    this.resumes = name;
    return true;
  }

  #fails(name, command) {
    const session = this.ids[name];
    const pending = [...this.w.state.pendingHostCommands.values()].find(other => other.session === session && other.command.name === command);
    if (!pending) return false;
    return this.w.send({ type: "host_result", request: pending.request, session, result: { type: "failed", reason: "no" } });
  }

  // ─── What another ono-worker has stored ────────────────────────────────────

  /** Puts what is stored of the project in place of what is there. */
  store(fields) {
    const { lastHolders: _last, roleBindings: _bindings, ...rest } = this.project;
    this.w.state = { ...this.w.state, projects: new Map(this.w.state.projects).set(this.projectId, { ...rest, ...fields }) };
  }

  /** What an older one has told a session. */
  storeTold(name, assignment) {
    const session = this.session(name);
    this.w.state = {
      ...this.w.state, sessions: new Map(this.w.state.sessions).set(session.id, { ...session, assignment: { ...session.assignment, ...assignment } }),
    };
  }
}
