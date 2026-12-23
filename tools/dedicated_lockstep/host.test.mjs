// SPDX-License-Identifier: GPL-3.0-only
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, writeFileSync, existsSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { createInstance, parseRelayStatus } from './host.mjs';

const setup = { players: 1, ai: 1, watchers: 1, speed: 2, seed: 1234, credits: 10000,
  map: Buffer.from('[Map]\nTheater=TEMPERATE\n') };
const stub = (silent = false) => `
  const fs = require('node:fs');
  if (!/^[a-f0-9]{32}$/.test(process.env.VERA_RELAY_LOCAL_MATCH)) process.exit(91);
  console.error('VERA20k relay listening on 127.0.0.1:5000');
  setInterval(() => {
    let value = fs.existsSync('control') ? fs.readFileSync('control', 'utf8') : 'absent 0 1 0 0';
    if (value === 'crash') process.exit(17);
    if (value === 'silent' || ${silent}) return;
    let [phase, head, next, active, ready] = value.split(' ');
    console.error('VERA20k local match phase='+phase+' head='+head+' next='+next+' active='+active+' ready='+ready);
  }, 35);
`;
async function fixture(t, options = {}) {
  const parent = mkdtempSync(join(tmpdir(), 'vera-dedicated-'));
  const root = join(parent, 'instance');
  const probe = createServer().listen(0, '127.0.0.1');
  await once(probe, 'listening');
  const port = probe.address().port;
  await new Promise(resolve => probe.close(resolve));
  const origin = `http://127.0.0.1:${port}`;
  const instance = createInstance(root, { executable: process.execPath,
    listen: { ip: '127.0.0.1', port }, origin, relayAddress: '127.0.0.1:5000', relayBind: '127.0.0.1:5000',
  }, { spawnRelay: (exe, _args, opts) => spawn(exe, ['-e', stub(options.silent)], opts),
    startupMs: options.startupMs ?? 2000, heartbeatMs: options.heartbeatMs ?? 1000 });
  t.after(async () => { await instance.stop(); rmSync(parent, { recursive: true, force: true }); });
  const control = (match, value) => writeFileSync(join(match.status().state, 'control'), value);
  const invite = match => JSON.parse(readFileSync(join(match.status().state, 'player-1.json')));
  const launch = token => fetch(origin + '/v1/dedicated/launch', { headers: { Authorization: 'Bearer ' + token } });
  return { instance, control, invite, launch };
}
const waitUntil = async pred => {
  for (let i = 0; i < 100; i++) { if (pred()) return; await delay(25); }
  assert.fail('condition did not become true');
};
test('relay crash preserves the last observed frame and allows a fresh match on the same service', async t => {
  const f = await fixture(t);
  const first = await f.instance.start(setup);
  assert.equal(await first.ready, true);
  const old = f.invite(first);
  assert.equal((await f.launch(old.token)).status, 200);
  await assert.rejects(f.instance.start(setup), /busy/i);
  f.control(first, 'running 900 26 1 1');
  await waitUntil(() => first.status().frontier?.head === 900);
  f.control(first, 'crash');
  const fault = await first.done;
  assert.equal(fault.phase, 'faulted');
  assert.equal(fault.reason, 'relay_exited');
  assert.deepEqual(fault.exit, { code: 17, signal: null });
  assert.equal(fault.frontier.head, 900);
  const archived = readFileSync(join(fault.state, 'result.json'));
  assert.equal(JSON.parse(archived).closed, true);
  assert.equal(f.instance.status().phase, 'faulted');
  const second = await f.instance.start({ ...setup, seed: 987 });
  assert.equal(await second.ready, true);
  assert.notEqual(second.status().match_id, first.status().match_id);
  assert.notEqual(f.invite(second).token, old.token);
  assert.equal((await f.launch(old.token)).status, 401);
  assert.equal((await f.launch(f.invite(second).token)).status, 200);
  assert.deepEqual(readFileSync(join(fault.state, 'result.json')), archived);
  await f.instance.end();
  assert.equal(second.status().phase, 'stopped');
  assert.equal(second.status().closed, true);
});
test('native terminal receipt stays available until the operator explicitly starts the next game', async t => {
  const f = await fixture(t);
  const first = await f.instance.start(setup);
  assert.equal(await first.ready, true);
  const old = f.invite(first);
  f.control(first, 'running 45 2 1 1');
  await waitUntil(() => first.status().phase === 'running');
  f.control(first, 'finished 90 3 0 1');
  await waitUntil(() => first.status().phase === 'finished');
  assert.equal(first.status().closed, false);
  assert.equal((await f.launch(old.token)).status, 409);
  assert.ok(existsSync(join(first.status().state, 'terminal.json')));
  f.control(first, 'absent 0 1 0 0');
  await delay(120);
  assert.equal(first.status().frontier.head, 90);
  const second = await f.instance.start(setup);
  assert.equal(await second.ready, true);
  assert.equal(first.status().closed, true);
  assert.equal(first.status().reason, 'relay_finished');
  assert.equal((await f.launch(old.token)).status, 401);
});
test('a stale relay binary never distributes invitations, and a lost heartbeat faults the instance', async t => {
  const stale = await fixture(t, { silent: true, startupMs: 300 });
  const first = await stale.instance.start(setup);
  assert.equal(await first.ready, false);
  assert.equal((await first.done).reason, 'relay_startup_timeout');
  assert.equal(existsSync(join(first.status().state, 'player-1.json')), false);
  const f = await fixture(t, { heartbeatMs: 250 });
  const match = await f.instance.start(setup);
  assert.equal(await match.ready, true);
  f.control(match, 'silent');
  assert.equal((await match.done).reason, 'relay_heartbeat_timeout');
});
test('malformed or regressing native frontier fails closed', async t => {
  assert.equal(parseRelayStatus('VERA20k local match phase=running head=999999999999999999999 next=1 active=1 ready=1'), null);
  assert.equal(parseRelayStatus('VERA20k local match phase=running head=5 next=0 active=1 ready=1'), null);
  const f = await fixture(t);
  const match = await f.instance.start(setup);
  assert.equal(await match.ready, true);
  f.control(match, 'running 12 3 1 1');
  await waitUntil(() => match.status().frontier.head === 12);
  f.control(match, 'running 11 3 1 1');
  assert.equal((await match.done).reason, 'relay_frontier_lost');
});
