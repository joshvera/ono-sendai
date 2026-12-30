import { callTool } from "../../ono-mcp/src/index.ts";
import { parseHostMessage } from "../../ono-worker/src/protocol.ts";
import { agents } from "#otp/queries";
import { completed, World } from "./world.ts";

const SAID = { Done: "done", Blocked: "blocked", Failed: "failed" };
const FLAWS = {
  HostileText: { state: "blocked", summary: "1\u001b[2K" },
  UnknownState: { state: "paused", summary: "1" },
};
const some = value => value === null ? "None" : { Some: value };

/** Turns, the log and the connection belong to the driver. The rest is read through ono-mcp, or from ono-otp's state. */
export function reports() {
  const w = new World();
  w.online();
  const project = w.project("p");
  const boss = w.open(project);
  const worker = w.open(project);
  w.promote(project, boss);
  let turn = 0, works = false, events = 0, isConnected = true, last = {};
  let woken = null;
  const sent = [];

  const session = (id = worker) => w.state.sessions.get(id);
  // One that waits takes in what completes later.
  const signals = () => w.state.mailbox.flatMap(({ source }) => source.lines?.map(({ eventId }) => eventId) ?? [source.eventId]).length;

  /** As text, since a refusal by the parser closes the connection of the whole host. */
  const says = event => {
    const before = { ...session(), signals: signals() };
    try {
      w.must(parseHostMessage(JSON.stringify({ type: "event", event })));
    } catch {
      isConnected = false;
    }
    last = {
      is_acknowledged: w.effects.some(({ type, id }) => type === "ack_event" && id === event.id),
      is_turn: session().lastTurn !== before.lastTurn, is_sign_of_life: session().silence !== before.silence,
      is_told: signals() !== before.signals,
    };
  };
  const hears = (event, id = `e/${++events}`) => {
    const logged = w.event(worker, id, event);
    says(logged);
    return logged;
  };

  const otp = { query: async (name, args) => {
    if (name === "agents_list") return agents(w.state, args);
    if (name === "agents_get") return { ok: true, value: session(args.agentId) };
    throw new Error(name);
  } };
  const tool = async (name, args) => {
    const { result } = await callTool(otp, { name, arguments: args });
    if (result.isError) throw new Error(JSON.stringify(result));
    return result.structuredContent;
  };
  const reportOf = async id => (await tool("agents_get", { agentId: `h:${id}` })).agent.report;
  const read = report => report === undefined ? null : {
    turn: Number(report.turnId.split("/")[1]), said: Object.keys(SAID).find(name => SAID[name] === report.state), n: Number.parseInt(report.summary, 10),
  };

  const steps = {
    turn_begins() {
      if (session().ended || turn >= 3) return false;
      works = true;
      hears({ type: "working" }, `t/${++turn}`);
    },
    turn_ends() {
      if (!works) return false;
      works = false;
      hears(completed(`t/${turn}`));
    },
    reports(of, said) {
      if (session().ended || of > turn || sent.length >= 4) return false;
      sent.push(hears({ type: "reported", turn: `t/${of}`, state: SAID[said], summary: String(sent.length + 1) }));
    },
    reports_badly(flaw) {
      if (!works) return false;
      hears({ type: "reported", turn: `t/${turn}`, ...FLAWS[flaw] });
    },
    sends_a_report_again(n) {
      if (n > sent.length) return false;
      says(sent[n - 1]);
    },
    session_ends() {
      if (session().ended || turn === 0) return false;
      works = false;
      hears({ type: "ended", reason: "normal", stranded: false, evidence: null });
    },
    is_opened_again() {
      if (!session().ended || woken !== null) return false;
      w.command({ name: "agents_wake", args: { agentId: worker } });
      woken = [...w.state.sessions.values()].find(({ resumedFrom }) => resumedFrom === worker).id;
      last = {};
    },
  };

  return {
    step(action, args) {
      if (!steps[action]) throw new Error(action);
      return steps[action](...args) !== false;
    },
    async snapshot() {
      const listed = (await tool("agents_list", {})).agents;
      return {
        turn, works, ended: session().ended !== null, sent: sent.length,
        shown: some(read(await reportOf(worker))), is_listed: listed.some(agent => "report" in agent),
        is_woken: woken !== null, woken_has_one: woken !== null && await reportOf(woken) !== undefined, is_connected: isConnected,
        is_acknowledged: false, is_turn: false, is_sign_of_life: false, is_told: false, ...last,
      };
    },
  };
}
