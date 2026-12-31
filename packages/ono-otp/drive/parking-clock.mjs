import { alarm, answer, change, end, features, minute, pending, project, setting, team } from "./parking-world.mjs";

const tick = 5 * minute;

export function make(seed) {
  const a = team();
  const ids = [a.worker, a.open(a.projectId), a.open(a.projectId)];
  const refusal = ids.map((_, i) => ["Never", "ForNow", "Always"][Math.floor(seed / 3 ** i) % 3]);
  for (const id of ids) change(a, {
    ready: true, report: { turn: id, state: "done", summary: "result", at: a.clock },
    lastTurn: 0, done: { turn: id, read: true, prompted: true, sequence: 0, through: 0 },
  }, id);
  alarm(a);
  let scheduled = true;
  const map = fn => ids.map((id, i) => [i, fn(a.state.sessions.get(id), i)]);
  return {
    step(action, [i]) {
      const id = ids[i];
      scheduled = action === "the_alarm_comes";
      switch (action) {
        case "time_passes": a.clock += tick; break;
        case "the_alarm_comes": alarm(a); break;
        case "the_host_goes": a.offline(); break;
        case "the_host_comes": a.online("h", features); break;
        case "a_tab_is_closed": end(a, "normal", id); break;
        case "a_park_is_refused": answer(a, pending(a, "agents_park", id), "busy"); break;
        case "the_reason_goes_away": refusal[i] = "Never"; break;
        case "the_setting_is_turned":
          setting(a, !project(a).parkWhenDone);
          a.must({ type: "activity", host: "h", sessions: [] });
          break;
        case "something_comes_up":
        case "it_is_out_of_the_way":
          a.must({ type: "composer_refusal", session: id, refused: action === "something_comes_up" });
          break;
        default: throw new Error(action);
      }
      return true;
    },
    snapshot() {
      // Compare overdue deadlines by rank. Absolute OTP deadlines are never rounded or reordered.
      const overdue = [...new Set(ids.map(id => a.state.sessions.get(id).parkAt).filter(at => at < a.clock))]
        .sort((l, r) => r - l);
      // The runtime keeps an earlier alarm until it fires. Only then is the next alarm fully observable.
      return {
        ...(scheduled && { alarm: a.alarmAt === Infinity ? "None" : { Some: (a.alarmAt - a.clock) / tick } }),
        online: a.state.hosts.get("h").online, wanted: project(a).parkWhenDone,
        refusal: map((_, i) => refusal[i]),
        free: map(s => !a.state.refusals.has(s.id)),
        tab: map(s => s.compute === "parked" ? "IsClosed" : s.compute === "parking" ? "IsClosing" : "IsOpen"),
        clock: map(s => s.parkAt === undefined ? "Stopped" : s.parkAt === Infinity ? "GivenUp"
          : { Runs: s.parkAt < a.clock ? -1 - overdue.indexOf(s.parkAt) : (s.parkAt - a.clock) / tick }),
      };
    },
  };
}
