import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ViewStream, validRect } from './view.mjs';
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
