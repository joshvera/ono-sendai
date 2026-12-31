// Guarded reuses the whole A1 fixture. Only the caller changes. The observations below describe what the step actually did.
import { roleHolder } from "./role-holder.mjs";
import { some } from "./three.mjs";
import { HOST } from "./world.ts";

const called = new Set(["give", "take_away", "delete", "move_out", "archive_project", "erase", "delete_role"]);
const read = (entries, key) => new Map(entries).get(key)?.Some;

export function fromAbove(repeat) {
  const roles = roleHolder({});
  const { three } = roles;
  const observe = (before, actor, given) => {
    const now = roles.snapshot();
    const other = before.held.map(([r]) => r).filter(r => actor && read(before.named, r) !== actor
      && !(r === "Custom" && read(before.named, "Orchestrator") === actor));
    const lost = (field, r) => read(before[field], r) && read(before[field], r) !== read(now[field], r);
    const [role, target] = given;
    const self = !!actor && actor === target;
    const above = role === "Custom" && target === read(before.named, "Orchestrator");
    return {
      roles: now,
      gave_itself: self && !above,
      orchestrator_gave_itself: self && above,
      robbed_by: some(other.some(r => lost("held", r) || lost("named", r)) ? new Map(before.status).get(actor) : null),
      wiped: other.some(r => lost("last", r)),
      held_up: now.archived && !before.archived && other.some(r => read(before.last, r)),
      filled_by_agent: some(actor && role && !read(before.named, role) ? role : null),
    };
  };
  let state = observe(roles.snapshot(), null, []);
  return {
    step(action, args) {
      const by = called.has(action) ? args[0] : "User";
      const rest = called.has(action) ? args.slice(1) : args;
      if (by.Agent && !three.isAlive(by.Agent)) return false;
      if (by.TokenOnly && three.status(by.TokenOnly) === "Unborn") return false;
      three.w.caller = by === "User" ? "viewer" : by.Agent ? { host: HOST, tab: three.ids[by.Agent] } : "mcp";
      if (!roles.step(action, rest)) {
        // A refusal must leave every observable field alone.
        state = { ...state, roles: roles.snapshot() };
        return false;
      }
      // Two requests can implement one Closing. A failure while the other is pending
      // must still project to Closing. Only the last failure is deletion_fails.
      if (repeat && action === "delete") {
        const [name] = rest;
        three.w.caller = "viewer";
        if (!three.command("agents_delete", { agentId: three.ids[name], mode: "archive" }) || !three.deletion_fails(name)) {
          throw new Error("could not fail the first of two deletes");
        }
      }
      state = observe(state.roles, by.Agent ?? by.TokenOnly, action === "give" ? rest : []);
      return true;
    },
    snapshot: () => state,
  };
}
