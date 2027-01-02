// Fixture only. The read has no transition. Compare what a reconnect would emit
// on either side of it without applying either connection.
import { transition } from "ono-otp/transition";
import { todayRoleIssues } from "../../ono-otp/src/role-downgrade.ts";
import { Account as Shipped } from "../src/account.ts";
import { Machine } from "../src/machine.ts";
import { Store, decode, encode } from "../src/store.ts";

function replay(state) {
  const reconnect = transition(state, { type: "connection", host: { id: "h", online: true } },
    { now: 100000, mailboxLimit: 50, inputId: "reconnect" });
  if (!reconnect.ok) throw new Error(reconnect.error.code);
  return reconnect.value.effects;
}

export class Account extends Shipped {
  async fetch(request) {
    const store = new Store(this.ctx.storage);
    const machine = new Machine(store);
    if (request.method === "POST") {
      store.commit(machine.state, decode(await request.text()), { fired: false, asked: [] });
      return new Response();
    }
    if (request.method === "PUT") {
      const result = machine.apply(decode(await request.text()), () => {});
      if (!result.ok) throw new Error(result.error.code);
      return new Response(encode(result.value.effects));
    }
    const { state } = machine;
    const before = encode(state);
    const effects = replay(state);
    const report = todayRoleIssues(state);
    return new Response(encode({ report, state, effects, unchanged: before === encode(state)
      && encode(effects) === encode(replay(state)), alarm: await this.ctx.storage.getAlarm() }));
  }
}

export default {
  fetch: (request, env) => env.ACCOUNTS.getByName("vera").fetch(request),
};
