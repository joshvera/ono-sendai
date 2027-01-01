// Drive-only Worker entry for specs/role-change-worker.spock: exposes deterministic pause-gate
// and tab-resume endpoints without adding any test seams to shipped source files.
import worker, { Account } from "../src/index.ts";

export { Account };

export default {
  ...worker,
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    const match = /^\/test\/([^/]+)\/(resume|gate-status|gate-release)$/.exec(url.pathname);
    if (!match) return worker.fetch(request, env, ctx);
    const [, account, action] = match;
    const stub = env.ACCOUNTS.get(env.ACCOUNTS.idFromName(account));
    if (action === "resume") {
      const { workerId, nextTab } = await request.json();
      await stub.driveResume(workerId, nextTab);
      return Response.json({ ok: true });
    }
    if (action === "gate-status") return Response.json(await stub.driveGateStatus());
    return Response.json(await stub.driveGateRelease());
  },
};
