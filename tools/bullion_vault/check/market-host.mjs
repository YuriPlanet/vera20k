// Local simulation host for the two Treasury WASM modules. Two independent
// player wallets make it possible to compare the same market path head to head.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
export const cfg = JSON.parse(readFileSync('rules/vera.json', 'utf8'));
export const A = 1n,
  B = 2n,
  site = 77n;
const index = new Map(cfg.vars.map((v, i) => [v.name, i]));
const initial = cfg.vars.map((v) => BigInt(v.initial));
const module = new WebAssembly.Module(readFileSync('../../data/Mods/BullionVault/rules.wasm'));
export function market(seed = 46, credits = 10000n) {
  const slots = new Map([0n, A, B, site, site + 1n].map((scope) => [scope, initial.slice()]));
  const owners = new Map([
      [site, A],
      [site + 1n, B],
    ]),
    lifts = [];
  const env = { types: new Map(), health: 750, construction: false, refuse: false, blockLift: false, airfields: [] };
  let decisionKey;
  const money = new Map([
      [A, credits],
      [B, credits],
    ]),
    notices = [],
    receipts = [];
  const get = (name, s = 0n) => slots.get(s)[index.get(name)];
  const set = (name, value, s = 0n) => {
    assert(index.has(name));
    slots.get(s)[index.get(name)] = BigInt(value);
  };
  let sim,
    now = 0,
    view;
  const mem = () => {
    if (!view || !view.byteLength) view = new DataView(sim.memory.buffer);
    return view;
  };
  function put(p, v) {
    mem().setBigInt64(p, BigInt(v), true);
    return 0;
  }
  const typeRef = (id) => (1n << 48n) | BigInt(id);
  const abi = {
    trigger_create(def, len, out) {
      assert.equal(mem().getInt32(def + 32, true), 1031); // ProductionAllowed
      decisionKey = mem().getInt32(def + 20, true);
      return put(out, 91);
    },
    trigger_bind(trigger, type) {
      assert.equal(trigger, 91n);
      assert.equal(type, typeRef(19));
      return 0;
    },

    frame: () => now,
    random(a, b, out) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      mem().setInt32(out, a + Math.floor(((b - a + 1) * seed) / 4294967296), true);
      return 0;
    },
    log() {},
    lookup(k, p, n, o) {
      const s = Buffer.from(sim.memory.buffer, p, n).toString();
      const id =
        k === 0
          ? { VTRDC: 19, GAAIRC: 20, AMRADR: 21, ORCA: 23, BEAG: 24 }[s]
          : k === 4 && s === 'VTLIFT'
            ? 41
            : k === 15
              ? index.get(s)
              : k === 16
                ? cfg.notify.indexOf(s)
                : -1;
      assert(id >= 0, s);
      mem().setInt32(o, id, true);
      return 0;
    },
    var_get(s, v, p) {
      return put(p, slots.get(s)[v]);
    },
    var_set(s, v, val) {
      slots.get(s)[v] = val;
      return 0;
    },
    get(h, k, p) {
      if (h === A || h === B) return put(p, { 82: money.get(h), 87: 0, 88: +(h === A) }[k]);
      if (h !== site && h !== site + 1n) return 1;
      return put(
        p,
        { 0: typeRef(env.types.get(h) ?? 19), 1: owners.get(h), 3: env.health, 4: 750, 12: 5, 184: +env.construction, 239: 1 }[k]
      );
    },
    find(q, n, ptr, cap, out) {
      if (mem().getInt32(q, true) === 0) {
        // Find.objects
        const type = mem().getBigInt64(q + 24, true),
          owner = mem().getBigInt64(q + 32, true);
        // Interpret the filter clauses used by the airfield query.
        const hit = env.airfields.find((a) => {
          if (a.owner !== owner || typeRef(a.type) !== type) return false;
          const props = { 3: 500, 12: 5, 184: 0, 239: 1, ...a.props };
          for (let pos = q + 64; pos < q + n; pos += 16) {
            const op = mem().getUint8(pos + 1),
              field = mem().getInt32(pos + 4, true);
            const want = Number(mem().getBigInt64(pos + 8, true));
            const got = props[field];
            assert.ok(got !== undefined && [0, 1, 4].includes(op));
            if (!(op === 0 ? got === want : op === 1 ? got !== want : got > want)) return false;
          }
          return true;
        });
        if (hit) put(ptr, 51);
        mem().setInt32(out, hit ? 1 : 0, true);
        return put(out + 8, 0);
      }
      const items = [A, B];
      const len = Math.min(cap, items.length);
      for (let i = 0; i < len; i++) put(ptr + 8 * i, items[i]);
      mem().setInt32(out, len, true);
      put(out + 8, 0);
      return 0;
    },
    action(k, s, p, n, out) {
      if (k === 1003) {
        assert.equal(mem().getInt32(p, true), 41);
        assert.equal(mem().getBigInt64(p + 24, true), 0n);
        if (env.blockLift) return 3;
        lifts.push(s);
        return put(out, 0);
      }
      assert.equal(k, 1015);
      if (env.refuse) return 3;

      const balance = money.get(s) + mem().getBigInt64(p + 16, true);
      assert(balance >= 0n);
      money.set(s, balance);
      return put(out, 0);
    },
    send_notify(h, id, p, n) {
      const data = Buffer.from(new Uint8Array(sim.memory.buffer, p, n));
      if (h === A) notices.push(data);
      receipts.push({ owner: h, code: data[0] });
      return 0;
    },
  };
  function restart() {
    view = undefined;
    sim = new WebAssembly.Instance(module, { 'vera:sim@1.0': abi }).exports;
    sim.vera_init();
    sim.on_scenario_start();
  }
  restart();
  function productionDecision(house, native = 1) {
    const ptr = sim.memory.buffer.byteLength - 256,
      data = mem();
    new Uint8Array(sim.memory.buffer, ptr, 160).fill(0);
    data.setInt32(ptr, decisionKey, true);
    put(ptr + 40, house);
    data.setInt32(ptr + 88, 19, true);
    put(ptr + 120, native);
    put(ptr + 128, native);
    sim.on_decide(ptr, 1);
    return data.getInt32(ptr + 144, true) ? Number(data.getBigInt64(ptr + 136, true)) : undefined;
  }

  function tick(to) {
    while (now < to) {
      now++;
      sim.on_frame();
    }
  }
  // Between whole seconds the module returns immediately if there is no order.
  function nextSecond() {
    now += 60 - (now % 60);
    sim.on_frame();
  }
  function send(who, b) {
    const ptr = sim.memory.buffer.byteLength - 256;
    Buffer.from(sim.memory.buffer, ptr, b.length).set(b);
    sim.on_message(who, ptr, b.length);
  }
  function order(who, mode, bond, price, bank = who === A ? site : site + 1n) {
    const b = Buffer.alloc(17);
    b.writeUInt8(mode);
    b.writeBigInt64LE(bank, 1);
    b.writeInt32LE(Number(bond >> 32n), 9);
    b.writeInt32LE(price, 13);
    send(who, b);
    return receipts.at(-1).code;
  }
  return {
    get,
    set,
    owners,
    lifts,
    env,
    productionDecision,
    restart,
    money,
    notices,
    receipts,
    send,
    order,
    tick,
    nextSecond,
    clock: () => now,
  };
}
