import { isDeepStrictEqual } from "node:util";
import { eventually, team } from "./worker.mjs";

async function storedTeam(t, archived, options) {
  const { worker: cloud, onod, project: { id: projectId }, boss, crew: [member] } = await team(t, 1, options);
  await cloud.change("projects", projectId, project => ({
    ...project, archived,
    workerRoles: { eng: "Engineering.", research: "Research." },
    roleBindings: { eng: boss.session },
    team: { orchestrator: "eng", leads: {
      eng: { vacantSince: null, toldVacant: false },
      research: { vacantSince: 1, toldVacant: false },
    } },
  }));
  await cloud.connect(onod);
  const read = () => cloud.tool("projects_get", { projectId });
  const { teamDigest } = await read();
  const removal = { name: "projects_team_set", arguments: { projectId, digest: teamDigest, team: null } };
  return { cloud, onod, projectId, boss, member, read, removal };
}

export async function token_and_viewer(t, options) {
  const { cloud, boss, removal, read } = await storedTeam(t, true, options);
  const before = await cloud.stored("projects");
  const { result } = await cloud.rpc("tools/call", {
    ...removal, caller: "viewer", _meta: { host: "mac", session: boss.session },
  }, undefined, { "ono-principal": JSON.stringify({ account: "vera", role: "viewer" }) });
  const token_refused = result.structuredContent.error?.code === "forbidden"
    && isDeepStrictEqual(await cloud.stored("projects"), before);
  if (!token_refused) return { token_refused, viewer_removes_archived: false, no_team_is_noop: false };

  await cloud.asViewer(removal.name, removal.arguments);
  const [stored] = await cloud.stored("projects");
  const view = await read();
  const viewer_removes_archived = stored.team === undefined
    && stored.orchestrator.session === boss.session && view.project.archived === true;
  await cloud.tool(removal.name, { ...removal.arguments, digest: view.teamDigest });
  return { token_refused, viewer_removes_archived, no_team_is_noop: isDeepStrictEqual(await cloud.stored("projects"), [stored]) };
}

export async function verified_tab(t, options) {
  const { cloud, onod, projectId, boss, member, removal, read } = await storedTeam(t, false, options);
  const closeCount = onod.closes.length;
  await cloud.asViewer("projects_role", { projectId, role: "eng", session: member.agentId });
  const handedOver = await cloud.stored("projects");
  if (handedOver[0].roleBindings.eng !== member.session) throw new Error("fixture handover did not assign the orchestrator");

  let count = 0;
  const ask = async (session, host = onod, project = projectId, change = removal) => {
    const request = "team-removal-" + ++count;
    const closes = host.closes.length;
    host.say({ type: "role_change", session, project, request, change });
    return eventually(() => host.heard.find(r => r.type === "role_change_result" && r.request === request)
      ?? (host.closes.length > closes ? { closed: host.closes.at(-1) } : null));
  };
  const former = await ask(boss.session);
  if (former.closed !== undefined) return { socket_survives: false, wire_close: former.closed };
  const forbidden = reply => typeof reply.error === "string" && reply.error.includes("forbidden");
  const wrongTab = reply => typeof reply.error === "string" && /current tab|specified project/.test(reply.error);
  const former_refused = forbidden(former);
  const invalid_tab_refused = wrongTab(await ask("missing"));
  const wrong_host_refused = wrongTab(await ask(member.session, await cloud.host("linux")));
  const wrong_project_refused = wrongTab(await ask(member.session, onod, "elsewhere"))
    && forbidden(await ask(member.session, onod, projectId, {
      ...removal, arguments: { ...removal.arguments, projectId: "elsewhere" },
    }));
  const refusals_preserve_state = isDeepStrictEqual(await cloud.stored("projects"), handedOver);
  const applied = await ask(member.session);
  const [after] = await cloud.stored("projects");
  return { former_refused, invalid_tab_refused, wrong_host_refused, wrong_project_refused, refusals_preserve_state,
    socket_survives: onod.closes.length === closeCount,
    orchestrator_removes: applied.error === null && (await read()).project.team === undefined
      && after.orchestrator.session === member.session };
}
