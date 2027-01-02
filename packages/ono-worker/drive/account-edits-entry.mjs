// A-only fixture. Load a later snapshot into the shipped Store, then restart before any tool call.
import shipped, { Account as Shipped } from "../src/index.ts";
import { Store, decode, encode } from "../src/store.ts";

const fixture = request => new URL(request.url).pathname === "/test/account-edits";
export class Account extends Shipped {
  async fetch(request) {
    if (!fixture(request)) return super.fetch(request);
    const store = new Store(this.ctx.storage);
    const before = store.load();
    if (request.method === "GET") return new Response(encode(before));
    store.commit(before, decode(await request.text()), { fired: false, asked: [] });
    return new Response();
  }
}
export default {
  fetch: (request, env) => fixture(request) ? env.ACCOUNTS.getByName("vera").fetch(request) : shipped.fetch(request, env),
};
