import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ViewStream, ViewStreamV2, validRect } from './view.mjs';
import { parseNativeJson } from './backend.mjs';
const rect = { x: 0, y: 0, width: 2, height: 2 };
const actor = (id, x = 0, health = 100) => ({ id, x, y: 0, health });
const fixture = (tick, actors = [], cells = [], r = rect) => ({ event: 'view', view: {
  schema: 'vera20k.spatial.view.v1', tick, binary_frame: tick, map_width: 512, map_height: 512,
  map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16), rect: r, house: {}, factories: [], build_options: [], actors, cells,
} });
const make = (...events) => new ViewStream({ submit: async () => events.shift() });
test('view patch preserves exact IDs, updates changed actors and removes departed actors', async () => {
  const a = '18446744073709551615', b = '9007199254740993', c = '9007199254740992';
  const oldCell = { x: 0, y: 0, visible: true, revealed: true };
  const newCell = { ...oldCell, visible: false };
  const stream = make(fixture(3, [actor(a), actor(b)], [oldCell]), fixture(6, [actor(a, 1, 90), actor(c)], [newCell]));
  const first = await stream.poll({ rect });
  assert.equal(first.baseline, null); assert.equal(first.actors.upsert.length, 2);
  const second = await stream.poll({ rect, baseline: first.revision });
  assert.equal(second.baseline, first.revision);
  assert.deepEqual(second.actors, { upsert: [actor(a, 1, 90), actor(c)], remove: [b] });
  assert.deepEqual(second.cells, { upsert: [newCell], remove: [] });
});
test('missing baseline or changed rectangle produces a fresh picture', async () => {
  const other = { ...rect, x: 1 };
  const stream = make(fixture(3, [actor('1')]), fixture(3, [actor('1')]), fixture(4, [actor('2', 1)], [], other));
  const first = await stream.poll({ rect });
  const second = await stream.poll({ rect, baseline: 999 });
  assert.equal(second.baseline, null); assert.equal(second.actors.upsert.length, 1);
  const third = await stream.poll({ rect: other, baseline: second.revision });
  assert.equal(third.baseline, null); assert.equal(third.actors.upsert[0].id, '2');
  assert.equal(first.revision + 2, third.revision);
});
test('duplicate identities, invalid rectangle and regressed ticks fail closed', async () => {
  assert.equal(validRect({ x: 0, y: 0, width: 65, height: 64 }), false);
  const stream = make(fixture(3, [actor('1')]), fixture(4, [actor('1'), actor('1')]), fixture(2), fixture(5, [actor('2')]));
  const first = await stream.poll({ rect });
  await assert.rejects(stream.poll({ rect, baseline: first.revision }), /duplicate/);
  await assert.rejects(stream.poll({ rect, baseline: first.revision }), /regressed/);
  const next = await stream.poll({ rect, baseline: first.revision });
  assert.deepEqual(next.actors.remove, ['1']);
});
test('only one in-flight poll can mutate the baseline', async () => {
  let resolve;
  const stream = new ViewStream({ submit: () => new Promise(r => { resolve = r; }) });
  const pending = stream.poll({ rect });
  await assert.rejects(stream.poll({ rect }), /already in progress/);
  resolve(fixture(0)); assert.equal((await pending).revision, 1);
});
test('native parser preserves unsafe numeric IDs without rounding other fields', () => {
  assert.equal(parseNativeJson('{"id":18446744073709551615}').id, '18446744073709551615');
  assert.throws(() => parseNativeJson('{"id":18446744073709551616}'), /unsafe/);
  assert.throws(() => parseNativeJson('{"tick":9007199254740993}'), /unsafe/);
});

test('manifest rejection identifies the failing predicate without consuming a revision', async () => {
  const missingMap = fixture(3); missingMap.view.map_source_sha256 = null;
  const smallMap = fixture(3); smallMap.view.map_width = 1;
  const stream = make(missingMap, smallMap, fixture(3));
  await assert.rejects(stream.poll({ rect }), /map_source_sha256/);
  await assert.rejects(stream.poll({ rect }), /rectangle outside native map/);
  assert.equal((await stream.poll({ rect })).revision, 1);
});

test('ready product identity remains exact in header and disappears when placed', async () => {
  const id = '9007199254740995';
  const ready = fixture(3);
  ready.view.factories = [{ category: 'Building', type_name: 'GAPOWR',
    state: 'Done', progress: 54, queue: [], ready_product_id: id }];
  const placed = fixture(4, [actor(id)]);
  const stream = make(ready, placed);
  const first = await stream.poll({ rect });
  assert.equal(first.factories[0].ready_product_id, id);
  assert.deepEqual(first.actors.upsert, []);
  const next = await stream.poll({ rect, baseline: first.revision });
  assert.deepEqual(next.factories, []);
  assert.equal(next.actors.upsert[0].id, id);
});

const v2Roster = [{ seat_index: 0, house_key: 'Home', house_name: 'Home', controller: 'human', observer: false }];
const v2Seat = { house_key: 'Home', house_name: 'Home', observer: false, can_issue_orders: true };
const v2House = { name: 'Home', credits: 10000, spent_credits: 0, power_output: 0, power_drain: 0 };
function v2View(tick, rect, { actors = [], cells = [], roster = v2Roster, seat = v2Seat, factories = [], trace_results } = {}) {
  return { schema: 'vera20k.spatial.view.v1', tick, binary_frame: tick, map_width: 512, map_height: 512,
    map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16), rect, house: v2House,
    factories, build_options: [], roster, seat, actors, cells,
    ...(trace_results ? { trace_results } : {}) };
}
function v2Snapshot(tick, rect, rows = [], { committedRevision = String(tick), cells = [] } = {}) {
  const actors = rows.map((_, i) => ({ id: (9007199254740993n + BigInt(i)).toString(),
    x: (rect.x + i % rect.width), y: rect.y + (Math.floor(i / rect.width) % rect.height), health: 100 }));
  const view = v2View(tick, rect, { actors, cells });
  return { views: [{ event: 'view', view }], committed_revision: committedRevision,
    committed_tick: String(tick), tick, binary_frame: tick };
}
function tiled20k(tick = 2, committedRevision = '1', rows = null) {
  const tiles = [];
  const byTile = Array.from({ length: 16 }, () => []);
  for (let i = 0; i < 20_000; i++) {
    const t = i % 16, x = (t % 4) * 32, y = Math.floor(t / 4) * 32;
    byTile[t].push({ id: (9007199254740993n + BigInt(i)).toString(),
      x: x + Math.floor(i / 16) % 32, y: y + Math.floor(i / 512) % 32, health: rows ? rows.get((9007199254740993n + BigInt(i)).toString()) ?? 100 : 100 });
  }
  for (let t = 0; t < 16; t++) {
    const rect = { x: (t % 4) * 32, y: Math.floor(t / 4) * 32, width: 32, height: 32 };
    tiles.push({ event: 'view', view: v2View(tick, rect, { actors: byTile[t] }) });
  }
  return { views: tiles, committed_revision: committedRevision, committed_tick: String(tick), tick, binary_frame: tick };
}
const session = 'a'.repeat(32);

test('v2 handshake exposes exact identity, roster, seat and committed revision', async () => {
  const stream = new ViewStreamV2({ captureView: async rect => v2Snapshot(0, rect) }, { sessionId: session });
  const hs = await stream.handshake();
  assert.equal(hs.schema, 'vera20k.spatial.attach.v1');
  assert.equal(hs.view_schema, 'vera20k.spatial.view.v2');
  assert.equal(hs.session_id, session);
  assert.equal(hs.map_source_sha256, 'a'.repeat(64));
  assert.equal(hs.rules_hash, 'b'.repeat(16));
  assert.equal(hs.map_width, 512); assert.equal(hs.map_height, 512);
  assert.equal(hs.committed_revision, '0'); assert.equal(hs.committed_tick, '0');
  assert.deepEqual(hs.roster, v2Roster); assert.deepEqual(hs.seat, v2Seat);
});

test('v2 handshake rejects missing or inconsistent native roster projection', async () => {
  const snapshot = v2Snapshot(0, { x: 0, y: 0, width: 1, height: 1 });
  delete snapshot.views[0].view.roster; delete snapshot.views[0].view.seat;
  const bad = new ViewStreamV2({ captureView: async () => snapshot }, { sessionId: session });
  await assert.rejects(bad.handshake(), /roster or seat/);
  const mismatch = v2Snapshot(0, { x: 0, y: 0, width: 1, height: 1 });
  mismatch.views[0].view.seat = { ...v2Seat, house_key: 'Other' };
  const other = new ViewStreamV2({ captureView: async () => mismatch }, { sessionId: session });
  await assert.rejects(other.handshake(), /roster or seat/);
});

test('v2 dense 20k roster is split into bounded pages without truncation', async () => {
  const rect = { x: 0, y: 0, width: 128, height: 128 };
  const stream = new ViewStreamV2({ captureView: async r => r.width === 1 ? v2Snapshot(0, r) : tiled20k() }, { sessionId: session });
  const hs = await stream.handshake();
  const first = await stream.poll({ rect, baseline: null });
  assert.equal(first.revision, 1); assert.equal(first.baseline, null);
  assert.equal(first.pages, Math.ceil(20_000 / 256));
  assert.ok(first.pages > 1 && first.pages <= 160);
  assert.equal(first.actors.upsert.length, 256);
  assert.equal(first.header.roster.length, 1);
  assert.equal(first.committed_revision, '1'); assert.equal(first.committed_tick, '2');
  assert.ok(BigInt(first.committed_revision) > BigInt(hs.committed_revision));
  const pages = [first];
  for (let page = 1; page < first.pages; page++) {
    const next = await stream.poll({ revision: first.revision, page });
    assert.equal(next.page, page); assert.equal(next.pages, first.pages);
    assert.equal(next.revision, first.revision); assert.equal(next.baseline, null);
    assert.equal(next.committed_revision, '1'); assert.equal(next.committed_tick, '2');
    assert.equal(next.header, undefined);
    pages.push(next);
  }
  const all = pages.flatMap(p => p.actors.upsert);
  assert.equal(all.length, 20_000);
  for (let i = 1; i < all.length; i++) assert.ok(BigInt(all[i - 1].id) < BigInt(all[i].id));
  assert.equal(new Set(all.map(a => a.id)).size, 20_000);
  assert.equal(all[0].id, '9007199254740993');
});

test('v2 delta against the acknowledged snapshot pages only changed and removed rows', async () => {
  const rect = { x: 0, y: 0, width: 4, height: 4 };
  const total = 600;
  let removedId = null;
  let changed = false;
  const baseRows = () => {
    const rows = [];
    for (let i = 0; i < total; i++) rows.push({ id: (9007199254740993n + BigInt(i)).toString(),
      x: i % 4, y: Math.floor(i / 4) % 4, health: changed && i === 0 ? 80 : 100 });
    return rows.filter(row => row.id !== removedId);
  };
  let snapTick = 2, revision = '1';
  const stream = new ViewStreamV2({
    captureView: async r => r.width === 1 ? v2Snapshot(0, r) : {
      views: [{ event: 'view', view: v2View(snapTick, r, { actors: baseRows() }) }],
      committed_revision: revision, committed_tick: String(snapTick), tick: snapTick, binary_frame: snapTick,
    },
  }, { sessionId: session });
  await stream.handshake();
  const first = await stream.poll({ rect, baseline: null });
  assert.equal(first.pages, Math.ceil(total / 256));
  const all = [first];
  for (let page = 1; page < first.pages; page++) all.push(await stream.poll({ revision: first.revision, page }));
  assert.equal(all.flatMap(p => p.actors.upsert).length, total);
  snapTick = 4; revision = '2'; changed = true; removedId = (9007199254740993n + BigInt(total - 1)).toString();
  const delta = await stream.poll({ rect, baseline: first.revision });
  assert.equal(delta.baseline, first.revision); assert.equal(delta.pages, 1);
  assert.equal(delta.actors.upsert.length, 1);
  assert.equal(delta.actors.upsert[0].id, '9007199254740993');
  assert.equal(delta.actors.upsert[0].health, 80);
  assert.deepEqual(delta.actors.remove, [removedId]);
  assert.equal(delta.committed_revision, '2');
});

test('v2 expired or missing pages fail recoverably without mutating the snapshot baseline', async () => {
  const rect = { x: 0, y: 0, width: 2, height: 2 };
  const rows = Array.from({ length: 300 }, (_, i) => ({ id: (1000n + BigInt(i)).toString(), x: i % 2, y: i % 2, health: 10 }));
  let now = 1000;
  const stream = new ViewStreamV2({ captureView: async r => {
    if (r.width === 1) return v2Snapshot(0, r);
    return v2Snapshot(2, r, rows, { committedRevision: '1' });
  } }, { sessionId: session, ttlMs: 10, now: () => now });
  await stream.handshake();
  const first = await stream.poll({ rect, baseline: null });
  assert.equal(first.pages, 2);
  await assert.rejects(stream.poll({ revision: 999, page: 0 }), error => error.recoverable && error.code === 'snapshot_expired');
  now += 20;
  await assert.rejects(stream.poll({ revision: first.revision, page: 1 }), /snapshot expired/);
});

test('v2 tile validation rejects overlapping or incomplete native snapshots', async () => {
  const rect = { x: 0, y: 0, width: 2, height: 2 };
  const duplicate = new ViewStreamV2({ captureView: async () => ({
    views: [{ event: 'view', view: v2View(1, rect) }, { event: 'view', view: v2View(1, rect) }],
    committed_revision: '1', committed_tick: '1', tick: 1, binary_frame: 1,
  }) }, { sessionId: session });
  const partial = new ViewStreamV2({ captureView: async () => ({
    views: [{ event: 'view', view: v2View(1, { x: 0, y: 0, width: 1, height: 2 }) }],
    committed_revision: '1', committed_tick: '1', tick: 1, binary_frame: 1,
  }) }, { sessionId: session });
  await assert.rejects(duplicate.poll({ rect, baseline: null }), /duplicate native view tile/);
  await assert.rejects(partial.poll({ rect, baseline: null }), /do not cover/);
});

test('v2 validates exact u64 IDs and rejects committed-revision drift', async () => {
  const rect = { x: 0, y: 0, width: 2, height: 2 };
  let mode = 'bad-id', revision = '1';
  const stream = new ViewStreamV2({ captureView: async r => {
    if (r.width === 1) return v2Snapshot(0, r);
    if (mode === 'bad-id') {
      return { views: [{ event: 'view', view: v2View(2, r, { actors: [{ id: 9007199254740993, x: 0, y: 0, health: 1 }] }) }],
        committed_revision: '1', committed_tick: '2', tick: 2, binary_frame: 2 };
    }
    if (mode === 'changed-tick') return v2Snapshot(4, r, [1], { committedRevision: revision });
    return v2Snapshot(2, r, [1], { committedRevision: revision });
  } }, { sessionId: session });
  await assert.rejects(stream.poll({ rect, baseline: null }), /invalid actor/);
  mode = 'good';
  const first = await stream.poll({ rect, baseline: null });
  assert.equal(first.header.seat.house_key, 'Home');
  mode = 'changed-tick';
  await assert.rejects(stream.poll({ rect, baseline: first.revision }), /committed revision/);
});
