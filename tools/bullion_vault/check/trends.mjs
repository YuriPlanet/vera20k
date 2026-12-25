// Exercise the compiled market over multiple wraps of its eight-minute graph.
import { writeFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { market, cfg } from './market-host.mjs';

const rate = (m) => Number(m.get('TRRate'));
const sample = (m, n) => Number((m.get('TRHistory' + Math.floor(n / 8)) >> BigInt((n % 8) * 8)) & 255n);
const globals = cfg.vars.filter((v) => v.scope === 'global').map((v) => v.name);
const state = (m) => globals.map((v) => m.get(v));
const round = (n) => +n.toFixed(5);

// Running every frame and stepping between seconds must produce the same path.
const slow = market(73455),
  fast = market(73455);
slow.tick(1);
fast.tick(1);
for (let sec = 1; sec <= 1200; sec++) {
  slow.tick(sec * 60);
  fast.nextSecond();
  assert.deepEqual(state(slow), state(fast));
}

const markets = 1024,
  seconds = 1200;
let changes = 0,
  continues = 0,
  consecutive = 0,
  larger = 0,
  peak = 0,
  sum = 0,
  edges = 0,
  lo = 50,
  hi = 0;
let periods = 0,
  follow = 0,
  rising = 0,
  falling = 0,
  offers = 0;
const examples = [];
for (let j = 0; j < markets; j++) {
  const seed = (Math.imul(0x9e3779b1, j + 1) ^ 0x4970f35d) >>> 0;
  const m = market(seed);
  m.tick(1);
  const history = Array.from({ length: 120 }, (_, i) => sample(m, i));
  assert.equal(history.at(-1), rate(m));
  assert(history.every((r) => r >= 0 && r <= 50));
  const rates = [rate(m)];
  let direction = 0;
  for (let sec = 1; sec <= seconds; sec++) {
    const before = m.get('TRDemand');
    m.nextSecond();
    const r = rate(m),
      diff = r - rates.at(-1);
    rates.push(r);
    if (diff) {
      assert.equal(m.get('TRDemand'), before);
      const d = Math.sign(diff);
      changes++;
      if (direction) {
        consecutive++;
        if (direction === d) continues++;
      }
      direction = d;
      if (Math.abs(diff) > 4) larger++;
      peak = Math.max(peak, Math.abs(diff));
    }
    sum += r;
    if (r === 0 || r === 50) edges++;
    lo = Math.min(lo, r);
    hi = Math.max(hi, r);
    if (m.get('TRListed') === BigInt(sec)) offers++;
    if (sec % 4 === 0) {
      const ix = (sec / 4 - 1) % 120;
      assert.equal(sample(m, ix), r);
      history[ix] = r;
    }
    if (sec % 480 === 0)
      assert.deepEqual(
        history,
        Array.from({ length: 120 }, (_, i) => sample(m, i))
      );
    if (sec % 20 === 0 && sec >= 40) {
      const recent = rates[sec - 20] - rates[sec - 40],
        next = r - rates[sec - 20];
      if (next * recent !== 0) {
        periods++;
        if (next * recent > 0) follow++;
      }
      if (next > 0) rising++;
      if (next < 0) falling++;
    }
  }
  if (j < 3)
    examples.push(
      rates
        .slice(0, 481)
        .filter((_, i) => i % 4 === 0)
        .map((v) => v / 10)
    );
}
const total = seconds * markets;
const results = {
  markets,
  seconds,
  mean: round(sum / total / 10),
  low: lo / 10,
  high: hi / 10,
  edgeShare: round(edges / total),
  changes,
  avgSeconds: round(total / changes),
  maxStep: peak / 10,
  largerShare: round(larger / changes),
  sameDirection: round(continues / consecutive),
  sameDirection20: round(follow / periods),
  upShare20: round(rising / (rising + falling)),
  newOffersPerMin: round((offers / total) * 60),
};
console.log('Rate history', JSON.stringify(results));
assert(Math.abs(results.mean - 2.5) < 0.05);
assert.equal(lo, 0);
assert.equal(hi, 50);
assert(results.edgeShare < 0.05);
assert(peak <= 8 && results.largerShare > 0.03 && results.largerShare < 0.13);
assert(results.avgSeconds > 3 && results.avgSeconds < 7);
assert(results.sameDirection > 0.6 && results.sameDirection < 0.8);
assert(results.sameDirection20 > 0.54 && results.sameDirection20 < 0.75);
assert(Math.abs(results.upShare20 - 0.5) < 0.03);
if (process.argv[2]) writeFileSync(process.argv[2], JSON.stringify({ ...results, examples }, null, 2) + '\n');
