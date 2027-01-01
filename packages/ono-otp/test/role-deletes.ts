import type { HostCommand, Lifecycle, Project, Session, State } from "#otp/contract";
import { World } from "#drive/world";

export const ENDED: Lifecycle = { type: "ended", reason: "normal", stranded: false, evidence: null };
export type PendingHostCommand = State["pendingHostCommands"] extends ReadonlyMap<string, infer T> ? T : never;

export interface Fixture {
  w: World;
  projectId: string;
  lead: string;
  worker: string;
  askDelete: (mode: "archive" | "erase") => HostCommand;
  hostCommands: () => HostCommand[];
  hostResult: (request: string, ok: boolean, tab?: string) => void;
  endWorker: (id?: string) => void;
  session: () => Session | undefined;
  project: () => Project | undefined;
  pendingHostCommand: (request: string) => PendingHostCommand | undefined;
  restorePendingHostCommand: (request: string, pending: PendingHostCommand) => void;
  setWorkerTabs: (tabs: readonly string[]) => void;
}

export function setup(): Fixture {
  const w = new World();
  w.online();
  const projectId = w.project("Ono");
  const lead = w.open(projectId);
  const worker = w.open(projectId);
  w.promote(projectId, lead);
  w.command({ name: "projects_update", args: { projectId, workerRoles: { build: "Build" } } });
  w.command({ name: "projects_role", args: { projectId, role: "build", session: worker } });
  let events = 0;

  const hostCommands = (): HostCommand[] =>
    w.effects.filter((effect): effect is HostCommand => effect.type === "host_command");

  const askDelete = (mode: "archive" | "erase"): HostCommand => {
    w.command({ name: "agents_delete", args: { agentId: worker, mode } });
    const sent = hostCommands()[0];
    if (!sent) throw new Error("expected a host_command effect for live agents_delete");
    return sent;
  };

  const hostResult = (request: string, ok: boolean, tab = worker): void => {
    w.must({
      type: "host_result",
      request,
      session: tab,
      result: ok ? { type: "ok" } : { type: "failed", reason: "busy" },
    });
  };

  const endWorker = (id = `ev${++events}`): void => {
    w.hears(worker, id, ENDED);
  };

  const pendingHostCommand = (request: string): PendingHostCommand | undefined =>
    w.state.pendingHostCommands.get(request);

  const restorePendingHostCommand = (request: string, pending: PendingHostCommand): void => {
    w.state = {
      ...w.state,
      pendingHostCommands: new Map([[request, pending]]),
    };
  };

  const setWorkerTabs = (tabs: readonly string[]): void => {
    const current = w.state.sessions.get(worker);
    if (!current) throw new Error("expected worker session");
    w.state = {
      ...w.state,
      sessions: new Map(w.state.sessions).set(worker, { ...current, tabs }),
    };
  };

  return {
    w,
    projectId,
    lead,
    worker,
    askDelete,
    hostCommands,
    hostResult,
    endWorker,
    session: () => w.state.sessions.get(worker),
    project: () => w.state.projects.get(projectId),
    pendingHostCommand,
    restorePendingHostCommand,
    setWorkerTabs,
  };
}
