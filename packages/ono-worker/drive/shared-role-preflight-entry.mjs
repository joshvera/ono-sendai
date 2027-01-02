// Test bundle only. Seed later rows beside the shipped Account. A reconnect
// computes observable effects for comparison without committing the transition.
import { transition } from "ono-otp/transition";
import { rolePreflight } from "../../ono-otp/src/role-preflight.ts";
import shipped, { Account as Shipped } from "../src/index.ts";
import { Store, decode, encode } from "../src/store.ts";

const fixture = request => new URL(request.url).pathname === "/test/preflight";
export class Account extends Shipped {
  async fetch(request) {
    if (!fixture(request)) return super.fetch(request);
    const store = new Store(this.ctx.storage);
    const state = store.load();
    if (request.method === "POST") {
      store.commit(state, decode(await request.text()), { fired: false, asked: [] });
      return new Response();
    }
    const report = request.method === "PUT" ? rolePreflight(state, decode(await request.text())) : undefined;
    const replay = transition(state, { type: "connection", host: { id: "h", online: true } },
      { now: 100000, mailboxLimit: 50, inputId: "reconnect" });
    if (!replay.ok) throw new Error(replay.error.code);
    return new Response(encode({ state, report, effects: replay.value.effects, alarm: await this.ctx.storage.getAlarm() }));
  }
}

export default {
  fetch: (request, env) => fixture(request) ? env.ACCOUNTS.getByName("vera").fetch(request) : shipped.fetch(request, env),
};
