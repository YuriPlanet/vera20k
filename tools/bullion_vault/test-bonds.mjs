// Exercise both checked-in modules. No game assets or SDK installation required.
import assert from 'node:assert/strict';
import { market, A, B, site, cfg } from './check/market-host.mjs';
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
