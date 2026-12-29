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