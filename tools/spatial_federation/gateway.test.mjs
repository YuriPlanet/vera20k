// SPDX-License-Identifier: GPL-3.0-only
// Real HTTP + child process contract; the child is a fixture, NOT game logic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { setTimeout as sleep } from 'node:timers/promises';
import { NativeBackend, MatchClock } from './backend.mjs';
import { createGateway } from './gateway.mjs';

// Undici refuses fetch() to a small set of well-known ports. OS-assigned
// ephemeral ports are normally outside this list, but a host with a wider
// dynamic range can occasionally return one; retry on a fresh port instead of
// making the HTTP contract test flaky. No assertion is relaxed.
const FETCH_BLOCKED_PORTS = new Set([6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080]);
async function listenLoopback(server) {
  for (let attempt = 0; attempt < 32; attempt++) {
    await new Promise((resolve, reject) => {
      const onError = error => { server.off('listening', onListening); reject(error); };
      const onListening = () => { server.off('error', onError); resolve(); };
      server.once('error', onError);
      server.once('listening', onListening);
      server.listen(0, '127.0.0.1');
    });
    if (!FETCH_BLOCKED_PORTS.has(server.address().port)) return;
    await new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
  }
  throw new Error('unable to allocate a fetch-safe loopback port');
}

const fixture = fileURLToPath(new URL('./test/fixture-worker.mjs', import.meta.url));
test('loopback HTTP admission and subsequent committed deployment view are distinct', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'deploy-view'], { timeoutMs: 3000 });
  const match = new MatchClock(backend, { intervalMs: 20 });
  const { server, token } = createGateway(match);
  t.after(() => { match.stop(); server.close(); server.closeAllConnections(); });
  await match.start();
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const rect = { x: 0, y: 0, width: 4, height: 4 };
  const post = async (path, body) => {
    const res = await fetch(url + path, { method: 'POST', headers, body: JSON.stringify(body) });
    assert.equal(res.status, 200); return res.json();
  };
  assert.equal((await fetch(url + '/state')).status, 401);
  const first = await post('/view', { rect, baseline: null });
  assert.equal(first.actors.upsert[0].type_name, 'AMCV');
  const id = first.actors.upsert[0].id;
  assert.equal(id, '18446744073709551615');
  const refused = await post('/request', { cmd: 'order', order: { action: 'deploy', unit: '18446744073709551614' } });
  assert.equal(refused.event, 'error'); assert.equal(refused.fatal, false);
  const queued = await post('/request', { cmd: 'order', order: { action: 'deploy', unit: id } });
  assert.equal(queued.event, 'queued'); assert.equal(queued.sequence, 1);
  let baseline = first.revision, result;
  for (let i = 0; i < 20; i++) {
    const next = await post('/view', { rect, baseline });
    assert.equal(next.baseline, baseline); baseline = next.revision;
    if (next.actors.upsert.some(a => a.type_name === 'GACNST')) { result = next; break; }
    await sleep(10);
  }
  assert.ok(result, 'fixture deploy must appear in a later picture');
  assert.ok(result.tick > queued.tick); assert.deepEqual(result.actors.remove, [id]);
  assert.equal(result.actors.upsert[0].id, '9007199254740993');
  assert.equal(result.build_options[0].type_name, 'GAPOWR');
  // Simulate a lost response: the server must send a fresh view rather than
  // a delta against a baseline the receiver never acknowledged.
  await post('/view', { rect, baseline });
  const reset = await post('/view', { rect, baseline });
  assert.equal(reset.baseline, null); assert.equal(reset.actors.upsert[0].type_name, 'GACNST');
});

test('gateway returns the concrete view rejection without exposing its token', async t => {
  const secret = 'c'.repeat(64);
  const clock = {
    status: () => ({ phase: 'running', observation: { tick: 3, map_width: 512, map_height: 512 } }),
    submit: async () => ({ event: 'error', fatal: false, message: `invalid view rectangle\nBearer ${secret}` }),
  };
  const { server, token } = createGateway(clock, secret);
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const res = await fetch(`http://127.0.0.1:${server.address().port}/view`, {
    method: 'POST', headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ rect: { x: 0, y: 0, width: 64, height: 64 }, baseline: null }),
  });
  assert.equal(res.status, 400);
  assert.deepEqual(await res.json(), { error: 'invalid view rectangle Bearer [redacted]' });
});

test('diagnostic probe reports the server rejection without a GUI or game command', async t => {
  const clock = {
    status: () => ({ phase: 'running', observation: { tick: 3, map_width: 512, map_height: 512,
      house: { name: 'test' }, units: [{ type_name: 'AMCV', x: 100, y: 100 }] } }),
    submit: async request => {
      assert.equal(request.cmd, 'view');
      assert.deepEqual(request.rect, { x: 68, y: 68, width: 64, height: 64 });
      return { event: 'error', fatal: false, message: 'view requires resolved terrain' };
    },
  };
  const { server, token } = createGateway(clock);
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const env = { ...process.env, VERA20K_SPATIAL_PREVIEW_ADDR: `127.0.0.1:${server.address().port}`,
    VERA20K_SPATIAL_PREVIEW_TOKEN: token };
  const script = fileURLToPath(new URL('./diagnose.mjs', import.meta.url));
  await assert.rejects(promisify(execFile)(process.execPath, [script], { env }), error => {
    assert.equal(error.code, 1);
    assert.match(error.stdout, /view requires resolved terrain/);
    assert.ok(!error.stdout.includes(token));
    return true;
  });
});

test('traced native admission keeps exact ids and ordinary receipt shape', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'deploy-view'], { timeoutMs: 3000 });
  const match = new MatchClock(backend, { intervalMs: 20 });
  const rows = [];
  const { server, token } = createGateway(match, undefined, {
    traceSession: 'run-test', traceSink: row => rows.push(row),
  });
  t.after(() => { match.stop(); server.close(); server.closeAllConnections(); });
  await match.start();
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}/request`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const post = body => fetch(url, { method: 'POST', headers, body: JSON.stringify(body) });
  const actor = '18446744073709551615';
  const trace = { session_id: 'run-test', trace_id: 't1', evidence_mode: 'fixture', actor_id: actor, client_order_id: '1' };
  const request = { cmd: 'order', order: { action: 'deploy', unit: actor }, trace };
  // Direct use of the private native command is not exposed via HTTP.
  assert.equal((await post({ cmd: 'traced_deploy', unit: actor })).status, 400);
  assert.equal((await post({ ...request, trace: { ...trace, session_id: 'wrong' } })).status, 400);
  assert.equal((await post({ ...request, trace: { ...trace, actor_id: '1' } })).status, 400);
  assert.equal((await post({ ...request, trace: { ...trace, evidence_mode: 'invented' } })).status, 400);
  assert.equal(rows.length, 0);
  const res = await post(request);
  assert.equal(res.status, 200);
  const receipt = await res.json();
  assert.deepEqual(Object.keys(receipt).sort(), ['event', 'sequence', 'tick']);
  assert.equal(receipt.event, 'queued');
  assert.equal(rows.length, 1);
  assert.deepEqual(rows[0], {
    schema: 'vera20k.spatial.f1d.trace.v1', ...trace,
    event: 'server_order_queued', source: 'server_admission', command: 'DeployMcv',
    receipt: 'queued', admission_tick: String(receipt.tick), sequence: String(receipt.sequence),
    native_ticket: 'n1',
  });
  const refused = await post({ ...request, trace: { ...trace, trace_id: 't2', client_order_id: '2' } });
  assert.equal((await refused.json()).event, 'error');
  assert.equal(rows.length, 1, 'refusal must not emit admission');
});

test('native commit joins the admitted ticket exactly once and reaches view', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'deploy-view'], { timeoutMs: 3000 });
  const match = new MatchClock(backend, { intervalMs: 20 });
  const rows = [];
  const { server, token } = createGateway(match, undefined, {
    traceSession: 'run-test', traceSink: row => rows.push(row),
  });
  t.after(() => { match.stop(); server.close(); server.closeAllConnections(); });
  await match.start();
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const post = async (path, body) => {
    const res = await fetch(url + path, { method: 'POST', headers, body: JSON.stringify(body) });
    assert.equal(res.status, 200); return res.json();
  };
  const actor = '18446744073709551615';
  const trace = { session_id: 'run-test', trace_id: 't1', evidence_mode: 'fixture', actor_id: actor, client_order_id: '1' };
  const receipt = await post('/request', { cmd: 'order', order: { action: 'deploy', unit: actor }, trace });
  assert.equal(receipt.event, 'queued');
  assert.equal(rows.length, 1);
  let view;
  for (let i = 0; i < 20; i++) {
    view = await post('/view', { rect: { x: 0, y: 0, width: 4, height: 4 }, baseline: null });
    if (view.trace_outcomes?.length) break;
    await sleep(10);
  }
  assert.equal(view.trace_outcomes.length, 1);
  const result = view.trace_outcomes[0];
  assert.equal(result.native_ticket, 'n1');
  assert.equal(result.result_actor_id, '9007199254740993');
  assert.equal(result.trace_id, 't1');
  assert.ok(BigInt(result.commit_tick) >= BigInt(result.receiver_tick));
  assert.equal(rows.length, 2);
  assert.equal(rows[1].event, 'native_order_executed');
  assert.equal(rows[1].evidence_mode, 'fixture');
  assert.ok(!Object.hasOwn(view, 'trace_results'));
  await fetch(url + '/state', { headers });
  await post('/view', { rect: { x: 0, y: 0, width: 4, height: 4 }, baseline: null });
  assert.equal(rows.length, 2);
});
test('unknown, duplicate and future commit facts are not execution evidence', async t => {
  let raw = [];
  const rows = [];
  const clock = {
    status: () => ({ phase: 'running', observation: { tick: 10, trace_results: raw } }),
    submit: async () => ({ event: 'traced_queued', tick: 5, sequence: 1, native_ticket: 'n1' }),
  };
  const { server, token } = createGateway(clock, undefined, { traceSession: 's', traceSink: r => rows.push(r) });
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const trace = {session_id:'s', trace_id:'t', evidence_mode:'fixture', actor_id:'1',client_order_id:'1'};
  const r = await fetch(url + '/request', {method:'POST', headers, body:JSON.stringify({cmd:'order',order:{action:'deploy',unit:'1'},trace})});
  assert.equal(r.status, 200); await r.json();
  const valid = {native_ticket:'n1', actor_id:'1',result_actor_id:'2',receiver_tick:'6',commit_tick:'7'};
  for (const invalid of [
    [{...valid,native_ticket:'n2'}], [{...valid,actor_id:'9'}],
    [{...valid,commit_tick:'11'}], [{...valid,receiver_tick:'4'}],
    [valid, {...valid,result_actor_id:'3'}],
  ]) {
    raw = invalid;
    await (await fetch(url+'/state',{headers})).json();
    assert.equal(rows.length,1);
  }
  raw = [valid];
  await (await fetch(url+'/state',{headers})).json();
  assert.equal(rows.length,2);
});

test('placement query and product-bound order preserve exact wire identity', async t => {
  const seen = [];
  const clock = {
    status: () => ({ phase: 'running', observation: { tick: 514 } }),
    submit: async request => {
      seen.push(request);
      if (request.cmd === 'placement') {
        return { event: 'placement', valid: true, in_build_area: true, foundation_visible: true, reason: null };
      }
      return { event: 'queued', tick: 514, sequence: 1 };
    },
  };
  const { server, token } = createGateway(clock);
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}/request`;
  const post = async body => {
    const res = await fetch(url, { method: 'POST', headers: {
      Authorization: `Bearer ${token}`, 'Content-Type': 'application/json',
    }, body: JSON.stringify(body) });
    assert.equal(res.status, 200);
    return res.json();
  };
  const query = { cmd: 'placement', type_name: 'GAPOWR', x: 85, y: 28 };
  const order = { cmd: 'order', order: {
    action: 'place_held', type_name: 'GAPOWR', product: '9007199254740995', x: 85, y: 28,
  } };
  const result = await post(query);
  assert.equal(result.event, 'placement');
  assert.equal(result.sequence, undefined);
  assert.deepEqual(await post(order), { event: 'queued', tick: 514, sequence: 1 });
  assert.deepEqual(seen, [query, order]);
});

const v2AttachRoster = [{ seat_index: 0, house_key: 'Home', house_name: 'Home', controller: 'human', observer: false }];
const v2AttachSeat = { house_key: 'Home', house_name: 'Home', observer: false, can_issue_orders: true };
function v2NativeView(tick, rect, actors = []) {
  return { schema: 'vera20k.spatial.view.v1', tick, binary_frame: tick, map_width: 512, map_height: 512,
    map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16), rect,
    house: { name: 'Home', credits: 10000, spent_credits: 0, power_output: 0, power_drain: 0 },
    factories: [], build_options: [], roster: v2AttachRoster, seat: v2AttachSeat, actors, cells: [] };
}
function v2MockClock({ actors = [], observation = {}, submitAdmitted = null } = {}) {
  let seq = 0;
  const clock = {
    calls: [],
    status() { return { phase: 'running', observation: { tick: 4, map_width: 512, map_height: 512, ...observation } }; },
    async submit() { throw new Error('legacy submit not expected'); },
    async captureView(rect) {
      this.calls.push(rect);
      const rows = rect.width === 1 && rect.height === 1 ? [] : actors;
      return { views: [{ event: 'view', view: v2NativeView(4, rect, rows) }],
        committed_revision: '4', committed_tick: '4', tick: 4, binary_frame: 4 };
    },
    async submitAdmitted(request, observedTick) {
      this.admissionCalls.push({ request, observedTick });
      if (submitAdmitted) return submitAdmitted(request, observedTick, this);
      if (observedTick !== '4') return { event: 'error', fatal: false, message: 'stale observed tick' };
      return { event: 'queued', tick: 4, sequence: ++seq };
    },
  };
  clock.admissionCalls = [];
  return clock;
}

test('v2 handshake binds exact session/roster/committed revision and view_v2 serves committed pages', async t => {
  const backend = new NativeBackend(process.execPath, [fixture, '--mode', 'deploy-view'], { timeoutMs: 3000 });
  const match = new MatchClock(backend, { intervalMs: 20 });
  const { server, token, sessionId } = createGateway(match);
  t.after(() => { match.stop(); server.close(); server.closeAllConnections(); });
  await match.start();
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const auth = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  assert.match(sessionId, /^[0-9a-f]{32}$/);
  const hsResponse = await fetch(url + '/handshake', { method: 'POST', headers: auth, body: '{}' });
  assert.equal(hsResponse.status, 200);
  const hs = await hsResponse.json();
  assert.equal(hs.schema, 'vera20k.spatial.attach.v1');
  assert.equal(hs.view_schema, 'vera20k.spatial.view.v2');
  assert.equal(hs.session_id, sessionId);
  assert.equal(hs.map_source_sha256, 'a'.repeat(64)); assert.equal(hs.rules_hash, 'b'.repeat(16));
  assert.equal(hs.map_width, 512); assert.equal(hs.map_height, 512);
  assert.deepEqual(hs.roster, v2AttachRoster); assert.deepEqual(hs.seat, v2AttachSeat);
  assert.match(hs.committed_revision, /^(0|[1-9]\d{0,15})$/); assert.match(hs.committed_tick, /^(0|[1-9]\d{0,15})$/);
  const rect = { x: 0, y: 0, width: 4, height: 4 };
  const missing = await fetch(url + '/view_v2', { method: 'POST', headers: auth, body: JSON.stringify({ rect, baseline: null }) });
  assert.equal(missing.status, 403);
  const headers = { ...auth, 'X-Spatial-Session': sessionId };
  const response = await fetch(url + '/view_v2', { method: 'POST', headers, body: JSON.stringify({ rect, baseline: null }) });
  assert.equal(response.status, 200);
  const first = await response.json();
  assert.equal(first.schema, 'vera20k.spatial.view.v2');
  assert.equal(first.session_id, sessionId); assert.equal(first.page, 0); assert.equal(first.baseline, null);
  assert.equal(first.header.roster[0].house_key, 'Home');
  assert.equal(first.actors.upsert[0].id, '18446744073709551615');
  assert.ok(BigInt(first.committed_tick) >= BigInt(hs.committed_tick));
  assert.ok(BigInt(first.committed_revision) >= BigInt(hs.committed_revision));
  const next = await (await fetch(url + '/view_v2', {
    method: 'POST', headers, body: JSON.stringify({ rect, baseline: first.revision }),
  })).json();
  assert.equal(next.baseline, first.revision); assert.equal(next.revision, first.revision + 1);
});

test('view_v2 serves bounded 20k-row pages and rejects expired page requests with 409', async t => {
  const rect = { x: 0, y: 0, width: 4, height: 4 };
  const actors = Array.from({ length: 600 }, (_, i) => ({ id: (9007199254740993n + BigInt(i)).toString(),
    owner_key: 'Home', owner: 'Home', owned: true, type_name: 'AMCV', category: 'Unit',
    x: i % 4, y: Math.floor(i / 4) % 4, world: [0, 0, 0], level: 0, facing: 0, health: 100 }));
  const clock = v2MockClock({ actors });
  const { server, token, sessionId } = createGateway(clock, 't'.repeat(64), { sessionId: 'b'.repeat(32) });
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json', 'X-Spatial-Session': sessionId };
  const hs = await (await fetch(url + '/handshake', { method: 'POST', headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }, body: '{}' })).json();
  const first = await (await fetch(url + '/view_v2', { method: 'POST', headers, body: JSON.stringify({ rect, baseline: null }) })).json();
  assert.equal(first.pages, 3);
  const rows = [...first.actors.upsert];
  for (let page = 1; page < first.pages; page++) {
    const reply = await fetch(url + '/view_v2', { method: 'POST', headers, body: JSON.stringify({ revision: first.revision, page }) });
    assert.equal(reply.status, 200);
    const body = await reply.json();
    assert.equal(body.page, page); assert.equal(body.header, undefined);
    rows.push(...body.actors.upsert);
  }
  assert.equal(rows.length, 600); assert.equal(new Set(rows.map(r => r.id)).size, 600);
  const missing = await fetch(url + '/view_v2', { method: 'POST', headers, body: JSON.stringify({ revision: 99, page: 0 }) });
  assert.equal(missing.status, 409);
  assert.match((await missing.json()).error, /expired/);
});

test('request_v2 returns one idempotent receipt, rejects conflicts, stale ticks, wrong sessions, and bounded replay', async t => {
  const clock = v2MockClock({ submitAdmitted: async (request, observedTick) => {
    await sleep(5);
    if (observedTick !== '4') return { event: 'error', fatal: false, message: 'stale observed tick' };
    if (request.cmd !== 'order') return { event: 'traced_queued', tick: 4, native_ticket: 'n1' };
    return { event: 'queued', tick: 4, sequence: ++clock.seq };
  } });
  clock.seq = 0;
  const { server, token, sessionId } = createGateway(clock, 't'.repeat(64), { sessionId: 'c'.repeat(32) });
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const base = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const headers = { ...base, 'X-Spatial-Session': sessionId };
  await (await fetch(url + '/handshake', { method: 'POST', headers: base, body: '{}' })).json();
  const post = async (body, useHeaders = headers) => fetch(url + '/request_v2', { method: 'POST', headers: useHeaders, body: JSON.stringify(body) });
  const actor = '18446744073709551615';
  const order = { action: 'move', unit: actor, x: 1, y: 2 };
  const first = { order, client_order_id: '1', observed_tick: '4' };
  const [a, b] = await Promise.all([post(first), post(first)]);
  assert.equal(a.status, 200); assert.equal(b.status, 200);
  assert.deepEqual(await a.json(), { event: 'queued', tick: 4, sequence: 1 });
  assert.deepEqual(await b.json(), { event: 'queued', tick: 4, sequence: 1 });
  assert.equal(clock.admissionCalls.length, 1, 'concurrent duplicate must share one native admission');
  assert.deepEqual(await (await post(first)).json(), { event: 'queued', tick: 4, sequence: 1 });
  assert.equal(clock.admissionCalls.length, 1);
  const conflict = await post({ ...first, order: { ...order, x: 2 } });
  assert.equal(conflict.status, 400); assert.match((await conflict.json()).error, /conflict/);
  const stale = await post({ order: { action: 'stop', unit: actor }, client_order_id: '2', observed_tick: '3' });
  assert.equal(stale.status, 200); assert.deepEqual(await stale.json(), { event: 'error', fatal: false, message: 'stale observed tick' });
  const third = await post({ order: { action: 'stop', unit: actor }, client_order_id: '3', observed_tick: '4' });
  assert.deepEqual(await third.json(), { event: 'queued', tick: 4, sequence: 2 });
  assert.equal(clock.admissionCalls.length, 3);
  assert.equal((await post(first, base)).status, 403);
  assert.equal((await post({ ...first, client_order_id: '4' }, { ...headers, 'X-Spatial-Session': 'd'.repeat(32) })).status, 403);
  assert.equal((await post({ ...first, client_order_id: 9 })).status, 400);
  assert.equal((await post({ ...first, client_order_id: '5', order: { ...order, extra: 1 } })).status, 400);
  assert.equal((await post({ ...first, client_order_id: '5', order: { ...order, unit: 123 } })).status, 400);
});

test('admission history is bounded without allowing an evicted client order ID to execute again', async t => {
  const clock = v2MockClock({ submitAdmitted: async (request, observedTick) => {
    if (observedTick !== '4') return { event: 'error', fatal: false, message: 'stale observed tick' };
    return { event: 'queued', tick: 4, sequence: ++clock.seq };
  } });
  clock.seq = 0;
  const { server, token, sessionId } = createGateway(clock, 't'.repeat(64), { sessionId: 'e'.repeat(32), maxAdmissions: 2 });
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const base = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const headers = { ...base, 'X-Spatial-Session': sessionId };
  await (await fetch(url + '/handshake', { method: 'POST', headers: base, body: '{}' })).json();
  const send = id => fetch(url + '/request_v2', { method: 'POST', headers, body: JSON.stringify({
    order: { action: 'stop', unit: '42' }, client_order_id: String(id), observed_tick: '4' }) });
  assert.equal((await send(10)).status, 200);
  assert.equal((await send(11)).status, 200);
  const third = await send(12); assert.equal(third.status, 200);
  const calls = clock.admissionCalls.length;
  const old = await send(10);
  assert.equal(old.status, 400);
  assert.match((await old.json()).error, /expired|replayed/);
  assert.equal(clock.admissionCalls.length, calls, 'evicted identity must not reach native admission again');
});

test('request_v2 traced deploy emits one receipt and joins native commit in view_v2 outcomes', async t => {
  const clock = v2MockClock();
  clock.seq = 0;
  clock.traceResults = null;
  clock.captureView = async function(rect) {
    const view = v2NativeView(4, rect, []);
    if (this.traceResults) view.trace_results = this.traceResults;
    return { views: [{ event: 'view', view }], committed_revision: '4', committed_tick: '4', tick: 4, binary_frame: 4 };
  };
  clock.submitAdmitted = async function(request, observedTick) {
    this.admissionCalls.push({ request, observedTick });
    if (request.cmd !== 'traced_deploy' || request.unit !== '18446744073709551615' || observedTick !== '4') {
      return { event: 'error', fatal: false, message: 'fixture refused trace' };
    }
    this.traceResults = [{ native_ticket: 'n1', actor_id: '18446744073709551615',
      result_actor_id: '9007199254740993', receiver_tick: '4', commit_tick: '4' }];
    return { event: 'traced_queued', tick: 4, native_ticket: 'n1', sequence: ++this.seq };
  };
  const rows = [];
  const { server, token, sessionId } = createGateway(clock, 't'.repeat(64), {
    sessionId: 'f'.repeat(32), traceSession: 'run-test', traceSink: row => rows.push(row),
  });
  t.after(() => { server.close(); server.closeAllConnections(); });
  await listenLoopback(server);
  const url = `http://127.0.0.1:${server.address().port}`;
  const base = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const headers = { ...base, 'X-Spatial-Session': sessionId };
  await (await fetch(url + '/handshake', { method: 'POST', headers: base, body: '{}' })).json();
  const trace = { session_id: 'run-test', trace_id: 't1', evidence_mode: 'fixture',
    actor_id: '18446744073709551615', client_order_id: '1' };
  const body = { order: { action: 'deploy', unit: trace.actor_id }, client_order_id: '1', observed_tick: '4', trace };
  const first = await fetch(url + '/request_v2', { method: 'POST', headers, body: JSON.stringify(body) });
  assert.equal(first.status, 200);
  assert.deepEqual(await first.json(), { event: 'queued', tick: 4, sequence: 1 });
  assert.equal(rows.length, 1); assert.equal(rows[0].event, 'server_order_queued');
  assert.equal(rows[0].native_ticket, 'n1');
  const duplicate = await fetch(url + '/request_v2', { method: 'POST', headers, body: JSON.stringify(body) });
  assert.deepEqual(await duplicate.json(), { event: 'queued', tick: 4, sequence: 1 });
  assert.equal(rows.length, 1);
  const page = await (await fetch(url + '/view_v2', { method: 'POST', headers, body: JSON.stringify({
    rect: { x: 0, y: 0, width: 4, height: 4 }, baseline: null,
  }) })).json();
  assert.equal(page.trace_outcomes.length, 1);
  assert.equal(page.trace_outcomes[0].trace_id, 't1');
  assert.equal(page.trace_outcomes[0].native_ticket, 'n1');
  assert.equal(page.trace_outcomes[0].sequence, '1');
  assert.equal(rows.length, 2); assert.equal(rows[1].event, 'native_order_executed');
});
