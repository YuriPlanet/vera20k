import { test } from 'node:test';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { NativeBackend, MatchClock, parseSafeJson } from './backend.mjs';
const fixture = fileURLToPath(new URL('./test/fixture-worker.mjs', import.meta.url));
function clock(t, args = [], opts = {}) {
  const backend = new NativeBackend(process.execPath, [fixture, ...args], { timeoutMs: 1000 });
  const match = new MatchClock(backend, { intervalMs: 8, ...opts });
  t.after(() => match.stop()); return match;
}
async function until(predicate) {
  for (let i = 0; i < 200; i++) { if (predicate()) return; await sleep(5); }
  assert.fail('timed out waiting for match');
}
test('native child starts and ticks without a client, serializes orders and queries', async t => {
  const match = clock(t);
  await match.start({ map: 'test.map', seed: 0 });
  await until(() => match.status().observation.tick >= 6);
  const before = match.status().observation.tick;
  const [one, two, refusal, options] = await Promise.all([
    match.submit({ cmd: 'order', order: { action: 'move' } }),
    match.submit({ cmd: 'order', order: { action: 'stop' } }),
    match.submit({ cmd: 'order', order: { action: 'reject' } }),
    match.submit({ cmd: 'build_options' }),
  ]);
  assert.equal(one.sequence, 1); assert.equal(two.sequence, 2); assert.equal(one.tick, two.tick);
  assert.equal(refusal.fatal, false); assert.equal(options.event, 'build_options');
  await until(() => match.status().observation.tick > before);
  await assert.rejects(match.submit({ cmd: 'tick', ticks: 100 }), /unsupported/);
  await assert.rejects(match.submit({ cmd: 'quit' }), /unsupported/);
});
test('finite match retains final state and rejects further orders', async t => {
  const match = clock(t, ['--max-ticks', '7']); await match.start();
  await until(() => match.status().phase === 'finished');
  assert.equal(match.status().observation.tick, 7); assert.equal(match.status().finish_reason, 'tick_limit');
  await assert.rejects(match.submit({ cmd: 'order' }), /not running/);
});
test('startup identity mismatch fails closed', async t => {
  const match = clock(t); await assert.rejects(match.start({ map: 'wrong.map' }), /identity/);
  assert.equal(match.status().phase, 'faulted');
});
test('worker crash faults the match without a false commit', async t => {
  const match = clock(t, ['--mode', 'crash']); await match.start();
  await until(() => match.status().phase === 'faulted'); assert.equal(match.status().observation.tick, 0);
});
test('unexpected tick advancement is rejected', async t => {
  const match = clock(t, ['--mode', 'wrong-tick']); await match.start();
  await until(() => match.status().phase === 'faulted'); assert.equal(match.status().observation.tick, 0);
});
test('queue is bounded and stops reject pending requests', async t => {
  const match = clock(t, [], { maxQueue: 1 }); await match.start();
  const queued = match.submit({ cmd: 'build_options' });
  const check = assert.rejects(queued, /stopped/);
  await assert.rejects(match.submit({ cmd: 'build_options' }), /queue full/);
  match.stop(); await check;
});
test('unresponsive worker startup times out', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'hang'], { timeoutMs: 100 });
  t.after(() => backend.stop()); await assert.rejects(backend.ready, /timeout/);
});

test('unsafe u64 JSON numbers fail rather than alias entity identities', () => {
  assert.throws(() => parseSafeJson('{"id":9007199254740993}'), /unsafe/);
  assert.equal(parseSafeJson('{"id":9007199254740991}').id, Number.MAX_SAFE_INTEGER);
});


test('view query shares the authoritative clock and does not advance it', async t => {
  const match = clock(t); await match.start();
  const rect = { x: 0, y: 0, width: 8, height: 8 };
  const [view, order] = await Promise.all([
    match.submit({ cmd: 'view', rect }), match.submit({ cmd: 'order', order: { action: 'deploy', unit: '18446744073709551615' } }),
  ]);
  assert.equal(view.view.tick, order.tick);
  assert.deepEqual(view.view.rect, rect);
});
test('uncommitted native view is refused and faults the backend', async t => {
  const match = clock(t, ['--mode', 'wrong-view']); await match.start();
  await assert.rejects(match.submit({ cmd: 'view', rect: { x: 0, y: 0, width: 8, height: 8 } }), /invalid native command receipt/);
  assert.equal(match.status().phase, 'faulted');
  assert.equal(match.status().observation.tick, 0);
});

test('held foundation query shares the native clock without an admission sequence', async t => {
  const match = clock(t); await match.start();
  const query = { cmd: 'placement_held', product: '9007199254740995',
    type_name: 'GAPOWR', x: 85, y: 28 };
  const [preview, order] = await Promise.all([
    match.submit(query), match.submit({ cmd: 'order', order: { action: 'move' } }),
  ]);
  assert.deepEqual(preview, { event: 'placement_held', tick: order.tick,
    product: query.product, type_name: query.type_name, x: query.x, y: query.y, preview: null });
  assert.equal(order.sequence, 1);
});
test('held foundation query rejects a response stamped at a different native tick', async t => {
  const match = clock(t, ['--mode', 'wrong-preview']); await match.start();
  await assert.rejects(match.submit({ cmd: 'placement_held', product: '1421',
    type_name: 'GAPOWR', x: 85, y: 28 }), /invalid native command receipt/);
  assert.equal(match.status().phase, 'faulted');
});
