// The shipped Worker with a clock that can run faster or stand still, and an alarm that a test can break.
import { env } from "cloudflare:workers";
import worker, { Account as Shipped } from "../../src/index.ts";

const { start, speed } = JSON.parse(env.CLOCK);
const real = Date.now.bind(Date);
// At speed zero the test advances time and workerd delivers due alarms.
let elapsed = 0;
Date.now = () => Math.floor(start + (real() - start) * speed + elapsed);
const realTime = at => Math.ceil(start + (at - start) / speed);

export class Account extends Shipped {
  #failures = 0;
  #lastPing = null;

  constructor(ctx, bindings) {
    const { storage } = ctx;
    const setAlarm = storage.setAlarm.bind(storage);
    if (speed !== 0) storage.setAlarm = at => setAlarm(realTime(at));
    // Ninety seconds are soon over. The host is taken to have sent its ping, until a test stops that.
    ctx.getWebSocketAutoResponseTimestamp = () => new Date(this.#lastPing ?? Date.now());
    super(ctx, bindings);
  }

  async alarm() {
    const { storage } = this.ctx;
    if (this.#failures > 0) {
      this.#failures -= 1;
      storage.transactionSync = () => { throw new Error("the disk is full"); };
    }
    try {
      await super.alarm();
    } finally {
      delete storage.transactionSync;
    }
  }

  async advance(ms) {
    if (speed !== 0) throw new Error("the clock is running");
    elapsed += ms;
    const at = await this.ctx.storage.getAlarm();
    if (at !== null && at <= Date.now()) await this.ctx.storage.setAlarm(real());
  }

  /** How it is once the runtime has given up on an alarm. */
  loseAlarm() { return this.ctx.storage.deleteAlarm(); }
  failAlarms(count) { this.#failures = count; }
  /** As when a laptop goes to sleep: the socket stays open. */
  stopPings() { this.#lastPing = Date.now(); }
}

export default {
  ...worker,
  async fetch(request, bindings, ctx) {
    const [, call, argument] = /^\/test\/(advance|loseAlarm|failAlarms|stopPings)\/(\d+)$/.exec(new URL(request.url).pathname) ?? [];
    if (call === undefined) return worker.fetch(request, bindings, ctx);
    await bindings.ACCOUNTS.get(bindings.ACCOUNTS.idFromName("vera"))[call](Number(argument));
    return new Response();
  },
};
