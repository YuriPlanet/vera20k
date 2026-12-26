import { writeFileSync } from 'node:fs';
// Run from the tools/bullion_vault folder: node check/balance.mjs
// All entry quotes come from the compiled UI and are accepted by the compiled
// rules. Return is net cash (including principal) per amount paid per game minute.
import { Game } from './client-host.mjs';
import { market, A, B, cfg } from './market-host.mjs';
import assert from 'node:assert/strict';
const start = 50000n,
  ui = new Game({ w: 1024, h: 768, side: 168, bar: 32, cash: Number(start) });
let started = false;
function prices(m) {
  for (const v of cfg.vars) if (v.scope === 'global') ui.vars.set(v.name, m.get(v.name));
  if (!started) {
    ui.start();
    ui.select(77n);
    started = true;
  }
  ui.now += 300;
  ui.frame(2);
  const prices = [...ui.nodes.values()]
    .filter((n) => n.Visible && n.label.startsWith('$'))
    .sort((a, b) => a.Y - b.Y);
  return prices.map((n) => Number(n.label.replace(/[$,]/g, '')));
}
const sizes = [1000, 1500, 2500, 3500, 5000, 6500, 7500, 10000, 12500];
function bond(row, idx, mins, coupon, variable, borrow = false) {
  return (
    (BigInt(2401 + row) << 32n) |
    BigInt(coupon | (idx << 7) | ((mins / 3) << 11) | (borrow ? 8192 : 0) | (variable ? 0 : 16384))
  );
}
function offers(m, idx, term, spread, borrow) {
  const pair = [
    bond(0, idx, term, (borrow ? 124 : 105) + spread, false, borrow),
    bond(1, idx, term, (borrow ? 97 : 82) + spread, true, borrow),
  ];
  for (let i = 0; i < 2; i++) m.set('TRQuote' + i, pair[i]);
  return pair;
}
function run(j, mins, borrow) {
  const seed = (Math.imul(j + 1, 0x9e3779b1) ^ Math.imul(mins, 0x85ebca6b) ^ 0x511dc5e9) >>> 0;
  const m = market(seed, start);
  m.tick(1);
  // Give demand and offers time to move before entering the market.
  for (let i = 0; i < 60; i++) m.nextSecond();
  const idx = j % sizes.length,
    spread = (Math.floor(j / sizes.length) % 7) - 3;
  const pair = offers(m, idx, mins, spread, borrow),
    px = prices(m);
  for (const [i, who] of [A, B].entries()) {
    const op = borrow ? 2 : 1;
    assert.equal(m.order(who, op, pair[i], px[i]), op);
    assert.equal(Number(m.money.get(who) - start), (borrow ? 1 : -1) * px[i]);
  }
  let steps = 0;
  for (let i = 0; i < mins * 60; i++) {
    const r = Number(m.get('TRRate'));
    assert(r >= 0 && r <= 50);
    steps += r;
    m.nextSecond();
  }
  for (const [i, who] of [A, B].entries()) {
    assert.equal(m.get('TRActive', who), 0n);
    assert(m.receipts.some((r) => r.owner === who && r.code === (borrow ? 6 : 5)));
    const accrued = (Number(pair[i] & 127n) * mins * 60 + (i ? steps : 0)) * sizes[idx];
    const gross = sizes[idx] + Math.floor(accrued / 60000);
    assert.equal(Number(m.money.get(who) - start), (borrow ? -1 : 1) * (gross - px[i]));
  }
  const returns = [A, B].map((who, i) => (Number(m.money.get(who) - start) * (borrow ? -100 : 100)) / px[i] / mins);
  return [returns[0], returns[1], returns[1] - returns[0]];
}
const average = (a) => a.reduce((s, x) => s + x, 0) / a.length;
const round = (x) => +x.toFixed(5);
function stats(cases) {
  const [fixed, floating, difference] = [0, 1, 2].map((i) => cases.map((p) => p[i]));
  const sd = (a) => {
    const mu = average(a);
    return Math.sqrt(average(a.map((x) => (x - mu) ** 2)));
  };
  return {
    pairs: cases.length,
    fixed: round(average(fixed)),
    floating: round(average(floating)),
    difference: round(average(difference)),
    fixedSD: round(sd(fixed)),
    floatingSD: round(sd(floating)),
    floatingHigher: round(difference.filter((x) => x > 0).length / cases.length),
    SE: round(sd(difference) / Math.sqrt(cases.length)),
  };
}
// Directly observe the UI's rounded prices for every rate, size and coupon spread.
function curve() {
  const m = market(135, start);
  m.tick(1);
  m.set('TRDemand', 0);
  const points = [];
  let samples = 0;
  for (const mins of [3, 6, 9]) {
    for (let i = 0; i < sizes.length; i++)
      for (let delta = -3; delta <= 3; delta++) {
        const face = sizes[i];
        offers(m, i, mins, delta, false);
        let first, last;
        for (let rate = 0; rate <= 50; rate++) {
          m.set('TRRate', rate);
          const px = prices(m);
          if (!rate) first = px;
          if (last) assert(px[0] <= last[0], 'Fixed quote rose with benchmark');
          for (let j = 0; j < 2; j++) {
            // Independent cash-flow PV with high-precision JS numbers.
            const coupon = ((j ? 82 + rate : 105) + delta) / 60000;
            const yieldPerSecond = (j ? 82 + rate : 105 + (rate - 25) / 10) / 60000;
            const discount = (1 + yieldPerSecond) ** (-mins * 60);
            const expected = face * ((coupon * (1 - discount)) / yieldPerSecond + discount);
            assert(Math.abs(px[j] - expected) < 0.501, 'PV differs by more than the credit rounding tolerance');
            samples++;
          }
          if (delta === 0 && face === 5000) points.push({ mins, rate: rate / 10, fixed: px[0], floating: px[1] });
          last = px;
        }
        assert(first[0] > last[0]);
        assert(Math.abs(first[1] - last[1]) <= 0.2 * (first[0] - last[0]) + 1);
      }
  }
  for (let rate = 0; rate <= 50; rate++) {
    const span = points.filter((p) => p.rate === rate / 10);
    const swing = span.map((p) => Math.abs(p.fixed - 5000));
    assert(swing[0] <= swing[1] && swing[1] <= swing[2]);
    assert(span.every((p) => p.floating === 5000));
  }
  return { samples, points };
}
// Inspect each wallet through the local player's Holdings view, including the
// quote actually sent by Sell. The client fixture has one selectable Treasury.
function sellOrder(m, who, contract, timeLeft = '6:00') {
  const game = new Game({ cash: Number(m.money.get(who)) });
  game.now = m.clock();

  for (const v of cfg.vars) game.vars.set(v.name, m.get(v.name, v.scope === 'house' ? who : 0n));
  game.start();
  game.select(77n);
  game.frame(2);
  const visible = () => [...game.nodes.values()].filter((n) => n.Visible);
  function click(label) {
    const text = visible().find((n) => n.label === label);
    assert(text, 'Missing ' + label);
    const btn = game.at(text.X + 4, text.Y + 4, (n) => game.takes(n));
    assert.equal(btn?.kind, game.BTN);
    game.click(btn.X + (btn.Width >> 1), btn.Y + (btn.Height >> 1));
  }
  click('Holdings (1)');
  const labels = visible().map((n) => n.label);
  assert(labels.includes(timeLeft), 'Holdings clock differs from settlement');
  const price = Number(labels.find((t) => t.startsWith('$')).replace(/[$,]/g, ''));
  const floating = (contract & 16384n) === 0n;
  assert(labels.includes(floating ? '8.2%' : '10.5%'));
  assert(labels.includes(floating ? '+' + (Number(m.get('TRRate')) / 10).toFixed(1) + '%' : 'None'));
  click('Sell');
  const packet = game.sent.shift();
  assert.equal(packet.mode, 3);
  assert.equal(packet.offer, Number(contract >> 32n));
  assert.equal(packet.data.readInt32LE(13), price);
  return price;
}
// Check the UI and settlement when selling the same fixed bond at new rates.
// At exactly three minutes, interest is fully settled and six minutes remain.
function sales() {
  const rows = [];
  for (const r of [0, 15, 25, 35, 50]) {
    const m = market(481, start);
    m.tick(60);
    m.set('TRRate', 25);
    m.set('TRDemand', 0);
    const [fixed, floating] = offers(m, 4, 9, 0, false);
    assert.equal(m.order(A, 1, fixed, 5000), 1);
    assert.equal(m.order(B, 1, floating, 5000), 1);
    let rateSum = 0;
    for (let n = 0; n < 180; n++) {
      rateSum += Number(m.get('TRRate'));
      m.nextSecond();
    }
    assert.equal(m.money.get(A), start - 5000n + 1575n);
    assert.equal(m.money.get(B), start - 5000n + BigInt(Math.floor(((82 * 180 + rateSum) * 5000) / 60000)));
    m.set('TRRate', r);
    m.set('TRDemand', 0);
    offers(m, 4, 6, 0, false);
    const [fixedPrice, floatPrice] = prices(m);
    for (const [who, contract, price] of [
      [A, fixed, fixedPrice],
      [B, floating, floatPrice],
    ]) {
      assert.equal(sellOrder(m, who, contract), price);
      const balance = m.money.get(who);
      assert.equal(m.order(who, 3, contract, price + 10), 8, 'Stale sale accepted');
      assert.equal(m.money.get(who), balance);
      assert.equal(m.order(who, 3, contract, price), 3, 'Current sale rejected');
      assert.equal(Number(m.money.get(who) - balance), price);
      assert.equal(m.get('TRActive', who), 0n);
    }
    rows.push([r / 10, fixedPrice, floatPrice]);
  }
  return rows;
}
// These contracts come straight from the generated list. No matching or forced quotes.
function natural(j) {
  const m = market((Math.imul(j + 1, 0x7f4a7c15) ^ 0x21ed91f3) >>> 0, start);
  m.tick(1);
  for (let i = 0; i < 45 + (j % 60); i++) m.nextSecond();
  const items = Array.from({ length: 6 }, (_, i) => m.get('TRQuote' + i));
  const kinds = items.map((b) => Number((b >> 13n) & 3n));
  assert.equal(new Set(kinds).size, 4, 'An offer class disappeared');
  const quotes = prices(m);
  const indices = [kinds.indexOf(2), kinds.indexOf(0)];
  const durations = indices.map((i) => 3 * Number((items[i] >> 11n) & 3n));
  for (const [p, who] of [A, B].entries()) {
    const i = indices[p];
    assert.equal(m.order(who, 1, items[i], quotes[i]), 1);
  }
  for (let i = 0; i < 60 * Math.max(...durations); i++) m.nextSecond();
  const returns = [A, B].map((who, i) => {
    assert.equal(m.get('TRActive', who), 0n);
    return (Number(m.money.get(who) - start) * 100) / quotes[indices[i]] / durations[i];
  });
  return [returns[0], returns[1], returns[1] - returns[0]];
}
// Compare a chart-based choice with always taking the same kind of bond.
// Decide at second 60, with the market and chart both current. Exit one
// game minute later at the price on the Sell button, including interest.
function timing(j) {
  const seed = (Math.imul(j + 1, 0x45d9f3b) ^ 0xe3d28ce2) >>> 0;
  const m = market(seed, start);
  m.tick(1);
  for (let i = 0; i < 60; i++) m.nextSecond();
  const chart = (second) => {
    const ix = second / 4 - 1;
    return Number((m.get('TRHistory' + Math.floor(ix / 8)) >> BigInt(8 * (ix % 8))) & 255n);
  };
  assert.equal(chart(60), Number(m.get('TRRate')));
  const trend = chart(60) - chart(40);
  const choice = trend >= 0 ? 1 : 0;
  const pair = offers(m, 4, 9, 0, false),
    px = prices(m);
  for (const [i, who] of [A, B].entries()) assert.equal(m.order(who, 1, pair[i], px[i]), 1);
  for (let i = 0; i < 60; i++) m.nextSecond();
  const returns = [A, B].map((who, i) => {
    const credit = sellOrder(m, who, pair[i], '8:00');
    assert.equal(m.order(who, 3, pair[i], credit), 3);
    assert.equal(m.get('TRActive', who), 0n);
    return (Number(m.money.get(who) - start) * 100) / px[i];
  });
  return { fixed: returns[0], floating: returns[1], follow: returns[choice], trend };
}
function trading(n) {
  const trades = Array.from({ length: n }, (_, j) => timing(j));
  const mean = (key) => round(average(trades.map((t) => t[key])));
  const falling = trades.filter((t) => t.trend < 0),
    rising = trades.filter((t) => t.trend > 0);
  assert(falling.length > n / 3 && rising.length > n / 3);
  const advantage = (a) => round(average(a.map((t) => t.floating - t.fixed)));
  return {
    pairs: n,
    fixed: mean('fixed'),
    floating: mean('floating'),
    follow: mean('follow'),
    afterRise: advantage(rising),
    afterFall: advantage(falling),
  };
}

const runs = Number(process.argv[2] || 2016);
assert(Number.isInteger(runs) && runs >= 2016 && runs % 252 === 0, 'Use a multiple of 252 (default 2016)');
const results = { curve: curve(), sales: sales() };
console.log('UI quote checks', results.curve.samples, 'Early sales', JSON.stringify(results.sales));
for (const borrow of [false, true]) {
  const name = borrow ? 'Borrow' : 'Lend',
    totals = [];
  results[name] = {};
  for (const term of [3, 6, 9]) {
    const cases = Array.from({ length: borrow ? runs / 4 : runs }, (_, j) => run(j, term, borrow));
    totals.push(...cases);
    const group = stats(cases);
    results[name][term] = group;
    console.log(name, term, JSON.stringify(group));
    if (!borrow) assert(group.difference > 0.1 && group.difference < 0.3, 'Lending premium out of bounds');
  }
  const summary = stats(totals);
  results[name].all = summary;
  console.log(name, 'all', JSON.stringify(summary));
  assert(summary.floatingSD > summary.fixedSD);
  const premium = summary.difference * (borrow ? -1 : 1);
  assert(premium > 0.12 && premium < 0.28, 'Overall variable-rate premium out of bounds');
}
results.natural = stats(Array.from({ length: runs }, (_, i) => natural(i)));
console.log('Native issue mix', JSON.stringify(results.natural));
assert(results.natural.difference > 0.1 && results.natural.difference < 0.3);
results.trading = trading(runs / 4);
console.log('One-minute trades', JSON.stringify(results.trading));
if (process.argv[3]) writeFileSync(process.argv[3], JSON.stringify(results, null, 2) + '\n');
