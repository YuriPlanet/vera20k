// Exercise both checked-in modules. No game assets or SDK installation required.
import assert from 'node:assert/strict';
import { market, A, B, site, cfg } from './check/market-host.mjs';
import { Game } from './check/client-host.mjs';
import './check/game.mjs';
import './check/graph.mjs';

const other = site + 1n;
const LEND = 1,
  BORROW = 2,
  SELL = 3,
  REPAY = 4,
  MATURE = 5,
  PAID = 6,
  OVERDUE = 7;
const STALE = 8,
  FUNDS = 9,
  FULL = 10,
  REJECT = 11;

// The airfield shares the mod message channel with Treasury trades.
{
  const m = market();
  const flight = (load, ...ids) => {
    const b = Buffer.alloc(2 + 4 * ids.length);
    b[0] = 70;
    b[1] = load;
    ids.forEach((id, index) => b.writeUInt32LE(Number(id), 2 + index * 4));
    m.send(A, b);
  };
  flight(1, site);
  assert.equal(m.get('FlightNext', site), 0n);
  m.env.types.set(site, 23);
  m.env.types.set(other, 24);
  flight(1, site, other);
  assert.equal(m.get('FlightNext', site), 1n);
  assert.equal(m.get('FlightNext', other), 0n);
  m.owners.set(other, A);
  flight(2, site, other);
  assert.equal(m.get('FlightNext', site), 2n);
  assert.equal(m.get('FlightNext', other), 2n);
  flight(3, site);
  assert.equal(m.get('FlightRecall', site), 1n);
  assert.equal(m.get('FlightNext', site), 2n);
  assert.equal(m.get('FlightRecall', other), 0n);
  flight(99, site);
  m.send(A, Buffer.from([70, 1, 77, 0, 0]));
  assert.equal(m.get('FlightNext', site), 2n);
  m.env.health = 0;
  flight(1, site);
  assert.equal(m.get('FlightNext', site), 2n);
  m.env.health = 150;
  flight(0, site);
  assert.equal(m.get('FlightNext', site), 0n);
  assert.equal(m.receipts.length, 0);
}
console.log('PASS loadout, recall, flight ownership and malformed orders');

// Install a controlled pair at par. Interest rates are tenths of a point.
function offer(m, row, loan = false) {
  const e =
    (BigInt(2401 + row) << 32n) | BigInt((loan ? 124 : 105) | (4 << 7) | (1 << 11) | (loan ? 8192 : 0) | 16384);
  m.set('TRQuote' + row, e);
  return e;
}
function fresh() {
  const m = market(12345, 40000n);
  m.tick(1);
  m.set('TRRate', 25);
  m.set('TRDemand', 0);
  for (let i = 0; i < 6; i++) offer(m, i, Boolean(i % 2));
  return m;
}
function trade(m, row, who = A, bank = who === A ? site : other) {
  return m.order(who, row % 2 ? BORROW : LEND, m.get('TRQuote' + row), 5000, bank);
}
{
  const { productionDecision, env } = fresh();
  assert.equal(productionDecision(A), 0);
  env.airfields = [
    { owner: A, type: 20 },
    { owner: B, type: 21 },
  ];
  assert.equal(productionDecision(A), undefined);
  assert.equal(productionDecision(B), undefined);
  assert.equal(productionDecision(B, 0), 0);
  for (const props of [{ 3: 0 }, { 12: 19 }, { 184: 1 }, { 239: 0 }]) {
    env.airfields[0].props = props;
    assert.equal(productionDecision(A), 0);
  }
  env.airfields = [
    { owner: B, type: 20 },
    { owner: A, type: 22 },
  ];
  assert.equal(productionDecision(A), 0);
}
console.log('PASS both Allied airfields, ownership, construction, other radar and native veto');
{
  const m = fresh();
  const held = m.get('TRQuote0');
  const before = m.money.get(A);
  m.send(A, Buffer.alloc(13));
  assert.equal(m.receipts.length, 0);
  assert.equal(trade(m, 0, A, other), REJECT);
  m.env.construction = true;
  assert.equal(trade(m, 0), REJECT);
  m.env.construction = false;
  m.env.refuse = true;
  assert.equal(trade(m, 0), FUNDS);
  m.env.refuse = false;
  assert.equal(m.order(A, LEND, held, 4999), STALE);
  assert.equal(m.order(A, BORROW, held, 5000), STALE);
  assert.equal(m.get('TRCounter'), 0n);
  assert.equal(m.money.get(A), before);
  assert.equal(m.lifts.length, 0);
  assert.equal(trade(m, 0), LEND);
  assert.equal(trade(m, 0), STALE);
  assert.equal(m.order(A, REPAY, held, 5000), STALE);
  assert.equal(m.order(B, SELL, held, 5000), STALE);
  for (let i = 1; i < 6; i++) assert.equal(trade(m, i), i % 2 ? BORROW : LEND);
  assert.equal(trade(m, 0), FULL);
  assert.equal(m.get('TRActive', A), 6n);
  assert.equal(m.money.get(A), before);
  assert.equal(trade(m, 0, B), LEND);
  assert.equal(m.get('TRActive', B), 1n);
  m.set('TRQuote0', held + (1n << 35n));
  assert.equal(m.order(B, SELL, held, 5000), SELL);
  assert.equal(m.order(B, LEND, held, 5000), STALE);
}
console.log('PASS forged, stale, duplicate, rejected and full-book orders and independent wallets');
{
  const m = fresh();
  m.owners.set(other, A);
  assert.equal(trade(m, 0), LEND);
  assert.equal(trade(m, 1, A, other), BORROW);
  assert.deepEqual(m.lifts, [site, other]);
  m.owners.set(site, B);
  m.tick(12);
  assert.equal(trade(m, 2, A, site), REJECT);
  assert.equal(trade(m, 0, B, site), LEND);
  assert.deepEqual(m.lifts, [site, other]);
  assert.equal(m.get('TRActive', A), 2n);
  assert.equal(m.get('TRActive', B), 1n);
  m.restart();
  m.tick(90);
  assert.equal(trade(m, 1, B, site), BORROW);
  assert.deepEqual(m.lifts, [site, other]);
  m.tick(91);
  m.set('TRRate', 25);
  m.set('TRDemand', 0);
  assert.equal(trade(m, 2, B, site), LEND);
  assert.deepEqual(m.lifts, [site, other, site]);
  assert.equal(cfg.vars.find((v) => v.name === 'TCLiftUntil').scope, 'object');
  assert.equal(m.get('TCLiftUntil', site), 181n);
  assert.equal(m.get('TCLiftUntil', other), 91n);
  // The original owner's contracts outlive both banks.
  m.owners.set(other, B);
  m.tick(3 * 3600 + 120);
  assert.equal(m.get('TRActive', A), 0n);
  assert.equal(m.get('TRActive', B), 0n);
  assert.equal(m.get('TRCounter'), 0n);
  assert.equal(m.money.get(A), 40000n + 1575n - 1860n);
  assert.equal(m.money.get(B), 40000n + 3150n - 1860n);
  assert(m.receipts.some((r) => r.owner === A && r.code === MATURE));
}
{
  const m = fresh();
  m.env.health = 375;
  assert.equal(trade(m, 0), LEND);
  m.env.health = 376;
  m.env.blockLift = true;
  assert.equal(trade(m, 1), BORROW);
  assert.deepEqual(m.lifts, []);
  m.env.blockLift = false;
  assert.equal(trade(m, 2), LEND);
  assert.deepEqual(m.lifts, [site]);
}
console.log('PASS bank capture, shared lift, separate sites, damage, saved cooldown and settlement after loss');
{
  const m = fresh();
  m.money.set(A, 0n);
  assert.equal(trade(m, 0), FUNDS);
  assert.equal(trade(m, 1), BORROW);
  m.money.set(A, 0n);
  m.tick(3 * 3600 + 60);
  assert.equal(m.receipts.at(-1).code, OVERDUE);
  assert.equal(m.get('TRActive', A), 1n);
  m.money.set(A, 5000n);
  m.nextSecond();
  assert.equal(m.money.get(A), 0n);
  m.money.set(A, 2000n);
  m.nextSecond();
  assert.equal(m.receipts.at(-1).code, PAID);
  assert.equal(m.money.get(A), 140n);
  assert.equal(m.get('TRCounter'), 0n);
  m.money.set(A, 2147483647n);
  const row = Array.from({ length: 6 }, (_, i) => i).find((i) => (m.get('TRQuote' + i) & 8192n) !== 0n);
  const bond = m.get('TRQuote' + row);
  const face = [1000, 1500, 2500, 3500, 5000, 6500, 7500, 10000, 12500][Number((bond >> 7n) & 15n)];
  assert.equal(m.order(A, BORROW, bond, face), FUNDS);
  assert.equal(m.get('TRCounter'), 0n);
}
console.log('PASS insufficient credits, arrears, recovery, and cash overflow');

// The wallet settles once a second. Holdings must include interest since
// that settlement, even when only half of the first second has elapsed.
{
  const m = fresh();
  assert.equal(trade(m, 1), BORROW);
  m.tick(31);
  const g = new Game({ cash: 5004, now: 1 });
  for (const v of cfg.vars) g.vars.set(v.name, m.get(v.name, v.scope === 'house' ? A : 0n));
  g.start();
  g.select(site);
  g.frame();
  const nodes = () => [...g.nodes.values()].filter((n) => n.Visible);
  const control = (label) => {
    const t = nodes().find((n) => n.label === label);
    assert(t, label);
    return nodes().find(
      (n) =>
        n.kind === g.BTN && t.X + 2 >= n.X && t.X + 2 < n.X + n.Width && t.Y + 4 >= n.Y && t.Y + 4 < n.Y + n.Height
    );
  };
  const tab = control('Holdings (1)');
  g.click(tab.X + 6, tab.Y + 6);
  g.now = 31;
  g.frame();
  assert(
    nodes().some((n) => n.label === '~$5,005'),
    'missing accrued interest'
  );
  assert(!control('Repay').Enabled);
  m.money.set(A, 5005n);
  const loan = m.get('TRBook0', A);
  assert.equal(m.order(A, REPAY, loan, 1000), STALE);
  assert.equal(m.money.get(A), 5005n);
  assert.equal(m.order(A, REPAY, loan, 5005), REPAY);
  assert.equal(m.money.get(A), 0n);
  assert.equal(m.notices.at(-1).readInt32LE(5), 5005);
}
{
  const m = fresh();
  assert.equal(trade(m, 0), LEND);
  m.tick(31);
  const before = m.money.get(A);
  assert.equal(m.order(A, SELL, m.get('TRBook0', A), 5000), SELL);
  assert.equal(m.money.get(A) - before, 5004n);
  assert.equal(m.notices.at(-1).readInt32LE(5), 5004);
}
console.log('PASS mid-second interest, affordability, stale payoff and settlement receipts');

// Outdated clients must never spend credits through the retired order.
{
  const m = fresh();
  const balance = m.money.get(A);
  assert.equal(m.order(A, 12, 0n, 575, site), REJECT);
  assert.equal(m.money.get(A), balance);
  assert.equal(m.get('TRActive', A), 0n);
}
console.log('PASS retired order leaves credits and contracts unchanged');
