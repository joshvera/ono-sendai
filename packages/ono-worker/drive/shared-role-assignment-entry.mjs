// Supply only the account definitions that a later roles_set leaves on disk.
import shipped, { Account as Shipped } from "../src/index.ts";
import { Store } from "../src/store.ts";

const seed = request => new URL(request.url).pathname === "/test/definitions";

export class Account extends Shipped {
  async fetch(request) {
    if (!seed(request)) return super.fetch(request);
    const roles = new Map(Object.entries(await request.json()).map(([role, text]) => [role, { text }]));
    const store = new Store(this.ctx.storage);
    const before = store.load();
    store.commit(before, { ...before, roles }, { fired: false, asked: [] });
    return new Response();
  }
}

export default {
  fetch: (request, env) => seed(request) ? env.ACCOUNTS.getByName("vera").fetch(request) : shipped.fetch(request, env),
};
