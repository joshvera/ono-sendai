// A host names tabs, the web names workers. Read the answer from transition's state and effects,
// including the command and assignment the host actually received.
import { tabOf, tabsOf, workerOf } from "#otp/tabs";
import { alarm, answer, change, end, features, finish, minute, pending, project, read, ready, say, team, worker } from "./parking-world.mjs";

const endings = ["Done", "Unsaid", "Asked", "Troubled", "Failure", "ByHand", "DoneQuietly", "Never"];
const names = { parking: "Parking", parked: "Parked", resuming: "Resuming" };

function due(a) {
  a.clock += 5 * minute;
  alarm(a);
}

function result(a, last) {
  if (last === "Never") return ready(a);
  finish(a, {
    prompt: last !== "ByHand", quiet: last === "DoneQuietly",
    report: last === "Unsaid" ? null : last === "Troubled" ? "blocked" : "done",
    outcome: last === "Asked" ? { asked: true } : last === "Failure" ? { outcome: "errored" } : {},
  });
}

const ask = a => say(a, { type: "blocked", on: "permission", record: null });
const edit = a => a.command({ name: "projects_update", args: { projectId: a.projectId, instructions: "changed" } });
const remove = a => a.command({ name: "agents_delete", args: { agentId: a.worker, mode: "archive" } });
const promote = a => a.run("projects_orchestrate", { projectId: a.projectId, session: a.worker });
const move = a => a.run("projects_move", { projectId: null, sessions: [a.worker] });
const create = a => a.run("agents_create", { idempotencyKey: "another", sessionId: tabOf(worker(a)), harness: "claude", workspace: "file://h/w" });

export function make(seed, model) {
  const a = team();
  const variant = model === "results" ? seed % 11 : 0;
  const last = endings[variant] ?? "Done";
  const helper = variant === 8;
  if (variant === 9) change(a, { adoption: "done" });
  if (variant === 10) change(a, { harness: "codex" });
  const lead = model === "results" ? a.open(a.projectId) : null;
  if (lead) a.command({ name: "agents_supervise", args: { worker: a.worker, supervisor: lead } });
  if (helper) a.command({ name: "agents_supervise", args: { worker: a.open(a.projectId), supervisor: a.worker } });
  let shared = false, echo = false, turnedAway = false, assigned = 0;
  let initial = true, replay;
  const observe = () => {
    const tab = tabOf(worker(a));
    const effect = a.sent("assign").find(e => e.session === tab);
    if (effect) assigned = Number(effect.assignment.instructions.includes("changed"));
  };

  function pair(first, second, fails) {
    due(a);
    if (!a.prompt(a.worker, first)) return false;
    end(a);
    const open = pending(a, "agents_wake");
    if (!open || !a.prompt(a.worker, second)) return false;
    answer(a, open, fails ? "missing" : undefined);
    if (!fails) ask(a);
    return true;
  }

  function trial(which, mail) {
    if (which === "Promote") {
      promote(a);
      // Isolate the role from the independent rule about helpers.
      a.command({ name: "agents_unsupervise", args: { supervisor: a.worker } });
    }
    if (which === "Leave") move(a);
    if (which === "OlderHost") a.online();
    if (which === "InFlightMail") {
      a.prompt(a.worker, mail, "turn");
      ready(a);
    }
    if (which === "StaleReport") {
      finish(a, { report: null, requestId: mail });
      read(a);
    }
    due(a);
    if (["Promote", "Leave", "OlderHost", "InFlightMail", "StaleReport"].includes(which)) return true;
    const park = pending(a, "agents_park");
    if (!park || park.command.args.after !== worker(a).sequence) return false;
    switch (which) {
      case "Accepted": answer(a, park); return true;
      case "Crashed": end(a, "crashed"); return true;
      case "NewTurn": say(a, { type: "working" }); end(a); return true;
      case "Downgraded": a.online(); return true;
      case "Alive": a.online(); ready(a); return true;
      case "DeleteClosing": remove(a); end(a); return true;
      case "EditClosing": edit(a); observe(); return true;
    }
    const previous = end(a);
    switch (which) {
      case "Closed": return true;
      case "TryPromote": promote(a); return true;
      case "TryMove": move(a); return true;
      case "TryCreate": shared = create(a); return true;
    }
    assigned = null;
    if (!a.run("agents_wake", { agentId: a.worker })) return false;
    const open = a.sent("host_command")[0];
    if (!open || open.session !== tabOf(worker(a)) || open.resumedFrom !== a.worker) return false;
    observe();
    switch (which) {
      case "Opening": return true;
      case "EditOpening": edit(a); observe(); return true;
      case "Reconnect": {
        a.offline();
        a.online("h", features);
        const again = a.sent("host_command")[0];
        replay = tabsOf(worker(a)).indexOf(again?.session);
        return again?.resumedFrom === open.resumedFrom && again.request === open.request;
      }
      case "Refused": answer(a, open, "missing"); return true;
      case "Deleted": {
        remove(a);
        const del = pending(a, "agents_delete");
        answer(a, open, "missing");
        answer(a, del);
        return true;
      }
    }
    answer(a, open);
    if (which === "EarlyEnd" || which === "TryAlias") {
      end(a, "crashed");
      if (which === "TryAlias") shared = create(a);
      return true;
    }
    if (which === "Question") { ask(a); return true; }
    ready(a);
    switch (which) {
      case "Awake": due(a); return true;
      case "OldEnd": {
        const event = { id: previous, sequence: 6, session: a.worker, event: { type: "ended", reason: "normal", evidence: null, stranded: false } };
        if (!a.send({ type: "event", event })) return false;
        echo = !a.sent("ack_event").some(e => e.session === a.worker && e.id === previous);
        return true;
      }
      case "Holds":
        a.must({ type: "tab_holds", host: "h", holds: [{ state: "held", key: { session: open.session, hold: "text" } }] });
        turnedAway = !a.send({ type: "clear", clear: { session: a.worker, hold: "text" } })
          || a.sent("clear")[0]?.clear.session !== open.session;
        return true;
      case "ClosedByHand": end(a); return true;
      case "Typed":
      case "Browser":
      case "Terminal": {
        if (!a.prompt(a.worker, mail)) return false;
        const key = a.sent("deliver")[0]?.delivery;
        if (key?.session !== open.session) return false;
        if (which === "Typed") { end(a); return true; }
        a.must({ type: "unresolved", key });
        const session = which === "Browser" ? a.worker : workerOf(a.state, key.session)?.id;
        turnedAway = !a.send({ type: "settle", settle: { ...key, session, action: "read" } })
          || a.sent("settle")[0]?.settle.session !== key.session;
        return true;
      }
      default: throw new Error(which);
    }
  }

  function post(id) {
    const submission = [...a.state.submissions.values()].find(s => s.id === id);
    if (!submission) return "Unsent";
    if (submission.status === "failed") return "Failed";
    if (worker(a).ended && ["cancelled", "unconfirmed"].includes(submission.status)) return "Dropped";
    if (submission.status === "unconfirmed") return "Unconfirmed";
    if (submission.status === "delivered") return submission.turn ? "Taken" : "Decided";
    return a.state.inFlight.some(p => p.mail.source.requestId === id) ? "InFlight" : "Queued";
  }

  return {
    step(action, args) {
      initial = false;
      result(a, last);
      if (!["Never", "DoneQuietly"].includes(last)) {
        read(a);
        if (lead && args[0]) read(a, lead);
      }
      switch (action) {
        case "check_result": due(a); return true;
        case "check_trial": return trial(...args);
        case "check_pair": return pair(...args);
        default: throw new Error(action);
      }
    },
    snapshot() {
      const s = worker(a);
      if (!s) return { otp: { compute: "Over" } };
      const del = pending(a, "agents_delete");
      const kind = s.adoption ? "Adopted" : s.harness === "claude" ? "Claude" : "OtherHarness";
      const compute = s.ended ? "Over" : names[s.compute] ?? "Attached";
      const command = pending(a, "agents_park") ? "Park" : pending(a, "agents_wake") ? "Open" : "NoCommand";
      const otp = { kind, compute, command, tab: replay ?? tabsOf(s).length - 1, archived: s.archived, asks: s.blocks.size > 0 };
      if (initial) return { real: { last, extra: kind === "OtherHarness" ? "Unseen" : "Nothing" }, otp: { ...otp, helper } };
      if (model === "results") return { otp };
      const messages = model === "pairs" ? ["m1", "m2"] : ["m1"];
      return {
        shared, echo, turned_away: turnedAway,
        ...(model === "changes" && { onod: { assigned: assigned === null ? "None" : { Some: assigned } } }),
        otp: {
          ...otp, member: s.assignment.projectId !== null, orchestrator: project(a).orchestrator.session === a.worker,
          deleting: del ? { Some: tabsOf(s).indexOf(del.session) } : "None",
          ...(s.assignment.projectId && s.assignment.role !== "orchestrator" && {
            supervised: [...a.state.supervisions.values()].some(link => link.worker === a.worker),
          }),
          mail: messages.map(m => [m, post(m)]),
          told: a.state.mailbox.some(({ source, target }) => target.orchestratorOf === a.projectId
            && source.kind === "failed" && source.worker === a.worker && source.lines.some(line => line.detail.includes("could not reopen"))),
        },
      };
    },
  };
}
