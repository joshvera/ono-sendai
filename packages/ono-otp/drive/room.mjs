import { aboutOf, address } from "#otp/signals";
import { completed, World } from "./world.ts";

/**
 * Characters for one unit of the spec, whose wake has six. All lines are cut to whole units, so six and the heading and the last lines fit
 * into the 1,500 of compose.ts, and seven do not.
 */
const UNIT = 215;
const SAYS = { done: '; worker says done: ""', blocked: '; worker says blocked: ""', failed: '; worker says failed: ""' };

/**
 * One wake about three workers, from their events to its text. By rank, the harness saw a failure, a completion that asked a question or left
 * subagents, or a plain completion that has just come.
 */
export function room() {
  const w = new World();
  w.tick = 0;
  w.clock = 86_400_000;
  w.online();
  const project = w.project("p");
  const boss = w.open(project);
  w.promote(project, boss);
  let events = 0;
  const waiting = [], workers = [];
  /** Which of two that are alike in the spec, in turns. */
  const either = values => values[events % 2];
  const tells = ({ rank, size, extra }, place) => {
    const id = w.open(project);
    const own = [];
    const hears = event => {
      own.push(`e/${++events}`);
      w.hears(id, own.at(-1), event);
    };
    const reports = turn => {
      if (extra === "None") return undefined;
      const state = extra.Some.is_trouble ? either(["blocked", "failed"]) : "done";
      const summary = String(place).repeat(extra.Some.size * UNIT - SAYS[state].length);
      hears({ type: "reported", turn, state, summary });
      return summary;
    };
    const line = `\n- ${rank === 0 ? "failed" : "completed"} ${address(aboutOf(w.state.sessions.get(id)), id)}: `;
    /** Its turn has a name so long that the line has this many units. */
    const turnFor = words => "t".repeat(size * UNIT - line.length - words.length);
    if (rank === 0 && extra === "None") {
      hears({ ...completed(turnFor("turn  failed with an error")), outcome: "errored" });
      return { own };
    }
    if (rank === 0) {
      // What the harness saw is told without a report. The turn before has one.
      const summary = reports("a");
      hears(completed("a"));
      hears({ ...completed(turnFor("turn a completed; turn  failed with an error")), outcome: "errored" });
      return { own, summary };
    }
    const [more, words] = either([[{ asked: true }, " (asked a question)"], [{ subagents: "unknown" }, " (subagents: unknown)"]]);
    const turn = turnFor(rank === 1 ? `turn  completed${words}` : "turn  completed");
    const summary = reports(turn);
    hears({ ...completed(turn), ...(rank === 1 && more) });
    return { own, summary };
  };

  let wake = "NotYet", text = "", named = [];
  const places = isIt => workers.flatMap((worker, place) => isIt(worker) ? [place] : []);
  return {
    step(action, [rank, size, extra]) {
      if (action === "worker_tells") {
        if (waiting.length >= 3 || ![1, 3, 7].includes(size)) return false;
        waiting.push({ rank, size, extra });
        workers.push(tells(waiting.at(-1), waiting.length - 1));
        return true;
      }
      if (wake !== "NotYet" || waiting.length < 3) return false;
      w.hears(boss, "ready", { type: "ready" });
      const sent = w.effects.find(({ type }) => type === "deliver");
      wake = sent ? "Told" : "Held";
      if (!sent) return true;
      ({ text } = sent.delivery);
      named = w.state.inFlight[0].mail.source.events;
      return true;
    },
    snapshot: () => ({
      waiting, wake,
      shown: places(({ own }) => own.some(id => named.includes(id))),
      with_report: places(({ summary }) => summary !== undefined && text.includes(`"${summary}"`)),
      says_left_out: /\nReports left out for length: \d+\. /.test(text),
    }),
  };
}
