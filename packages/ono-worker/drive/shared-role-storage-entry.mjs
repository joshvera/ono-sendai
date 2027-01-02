// A later release can leave these rows. Exercise the shipped constructor and Store on disk
// without exposing a seed or inventory endpoint in production.
import { roleInventory } from "ono-otp/upgrade";
import { roleText } from "ono-otp/holders";
import { Account as Shipped } from "../src/account.ts";
import { Store, decode, encode } from "../src/store.ts";

export class Account extends Shipped {
  async fetch(request) {
    const store = new Store(this.ctx.storage);
    const state = store.load();
    if (request.method === "POST") {
      store.commit(state, decode(await request.text()), { fired: false, asked: [] });
      return new Response();
    }
    const inventory = new Map();
    const texts = new Map();
    for (const [id, project] of state.projects) {
      inventory.set(id, roleInventory(state, project));
      texts.set(id, roleText(project, "research", state.roles));
    }
    return new Response(encode({ state, inventory, texts }));
  }
}

export default {
  fetch: (request, env) => env.ACCOUNTS.getByName("vera").fetch(request),
};
