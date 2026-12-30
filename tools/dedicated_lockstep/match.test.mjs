// SPDX-License-Identifier: GPL-3.0-only
import assert from 'node:assert/strict';
import { createHash, createHmac } from 'node:crypto';
import { once } from 'node:events';
import test from 'node:test';
import { createMatch, validateSetup } from './match.mjs';

const key = 'ab'.repeat(32);
const map = Buffer.from('[Map]\nTheater=TEMPERATE\n');
const setup = { players: 1, ai: 1, watchers: 1, speed: 2, seed: 1234, credits: 10000, map };
const launchValue = (text, field) => new RegExp('^' + field + '=(.+)$', 'm').exec(text)?.[1];
function verifyTicket(encoded, version, domain) {
  const bytes = Buffer.from(encoded, 'base64url');
  assert.equal(bytes.length, 98);
  assert.equal(bytes[0], version);
  assert.deepEqual(bytes.subarray(66), createHmac('sha256', Buffer.from(key, 'hex'))
    .update(domain + '\0').update(bytes.subarray(0, 66)).digest());
  return bytes;
}
async function fixture(t, overrides = {}) {
  let time = 1800000000;
  let status = null;
  const match = createMatch({ ...setup, ...overrides }, { key, relayAddress: '127.0.0.1:5000',
    origin: 'http://127.0.0.1:8787', now: () => time, relayStatus: () => status });
  match.server.listen(0, '127.0.0.1');
  await once(match.server, 'listening');
  t.after(() => { match.server.closeAllConnections(); match.server.close(); });
  const url = `http://127.0.0.1:${match.server.address().port}`;
  const invite = name => match.invites.find(entry => entry.filename === name).value;
  async function get(p, path, body) {
    const bearer = path.startsWith('/v1/dedicated/') ? p.token : p.session ?? p.token;
    const response = await fetch(url + path, {
      headers: { Authorization: `Bearer ${bearer}`, 'content-type': 'application/json' },
      ...(body ? { method: 'POST', body: JSON.stringify(body) } : {}),
    });
    return { status: response.status, value: await response.json() };
  }
  const launch = async p => {
    const response = await get(p, '/v1/dedicated/launch');
    assert.equal(response.status, 200);
    p.session = launchValue(response.value.spawn_ini, 'Token');
    assert.ok(p.session && p.session !== p.token);
    return response.value;
  };
  const cmd = (p, operation, request_id, payload = {}, after = 0) => get(p, '/v1/commands', {
    request_id, operation, payload: { match_id: match.matchId, ...payload }, after,
  });
  return { match, invite, get, launch, cmd, url, advance: seconds => { time += seconds; }, relayStatus: value => { status = value; } };
}
test('solo versus AI uses the real ordered-alone certificate, not local solo', async t => {
  const f = await fixture(t);
  const p = f.invite('player-1.json');
  const w = f.invite('watch-1.json');
  const a = await f.launch(p), b = await f.launch(w);
  assert.match(a.spawn_ini, /PlayerCount=1\nSourceIndex=0/);
  assert.match(a.spawn_ini, /AIPlayers=1/);
  assert.match(a.spawn_ini, /Multi2=2/);
  const certificate = launchValue(a.spawn_ini, 'OrderingCertificate');
  const cert = Buffer.from(certificate, 'base64url');
  assert.equal(cert.toString('ascii', 0, 4), 'VO2C');
  assert.equal(cert.readUInt32LE(20), 1);
  assert.equal(cert.readUInt16LE(24), 30);
  assert.equal(cert[34], 3); // disable adaptive slowdown | ordered alone
  assert.deepEqual(cert.subarray(35), createHmac('sha256', Buffer.from(key, 'hex'))
    .update('VERA20k relay ordering certificate v2\0').update(cert.subarray(0, 35)).digest());
  const player = verifyTicket(launchValue(a.spawn_ini, 'Ticket'), 2, 'VERA20k relay ticket v2');
  const watch = verifyTicket(launchValue(b.spawn_ini, 'Ticket'), 3, 'VERA20k relay watch ticket v1');
  assert.deepEqual(player.subarray(1, 17), watch.subarray(1, 17));
  assert.notDeepEqual(player.subarray(42, 58), watch.subarray(42, 58));
  assert.equal(launchValue(b.spawn_ini, 'OrderingCertificate'), certificate);
  assert.equal(a.map_sha256, createHash('sha256').update(map).digest('hex'));
  assert.equal(launchValue(a.spawn_ini, 'ExpectedMapDigest'), a.map_sha256);
  assert.equal(b.role, 'watch');
  assert.equal(a.spawn_ini.split('[Relay]')[0], b.spawn_ini.split('[Relay]')[0]);
  const downloaded = await fetch(f.url + '/v1/dedicated/map', { headers: { Authorization: `Bearer ${w.token}` } });
  assert.deepEqual(Buffer.from(await downloaded.arrayBuffer()), map);
});
test('two native players share one start/timing barrier and watcher does not vote', async t => {
  const f = await fixture(t, { players: 2, ai: 0 });
  const a = f.invite('player-1.json'), b = f.invite('player-2.json'), w = f.invite('watch-1.json');
  const la = await f.launch(a), lb = await f.launch(b);
  await f.launch(w);
  assert.match(lb.spawn_ini, /PlayerCount=2\nSourceIndex=1/);
  assert.match(lb.spawn_ini, /\[Other1\]\nName=Player1\nSide=0\nColor=0\nSourceIndex=0/);
  assert.equal(launchValue(la.spawn_ini, 'OrderingCertificate'), launchValue(lb.spawn_ini, 'OrderingCertificate'));
  assert.deepEqual((await f.cmd(a, 'relay_ready', 'a1')).value.events, []);
  assert.equal((await f.cmd(w, 'relay_ready', 'w1')).status, 403);
  assert.equal((await f.cmd(b, 'relay_ready', 'b1')).value.events[0].kind, 'start_confirmed');
  assert.equal((await f.cmd(b, 'relay_ready', 'b1')).value.events.length, 1);
  assert.equal((await f.cmd(a, 'relay_ready', 'a2')).value.events.length, 1);
  assert.equal((await f.cmd(a, 'latency_ready', 'missing', { pings: [] })).status, 400);
  assert.equal((await f.cmd(a, 'latency_ready', 'self', { pings: [{ source_index: 0, round_trip_ms: 8 }] })).status, 400);
  assert.equal((await f.cmd(a, 'latency_ready', 'a3', { pings: [{ source_index: 1, round_trip_ms: 17 }] })).status, 200);
  f.advance(10);
  const result = await f.cmd(b, 'latency_ready', 'b2', { pings: [{ source_index: 0, round_trip_ms: 20 }] }, 1);
  assert.equal(result.value.events[0].kind, 'timing_confirmed');
  assert.deepEqual(result.value.events[0].payload.pings, [20, 17]);
  assert.equal(result.value.events[0].payload.relay.ordering_certificate, launchValue(la.spawn_ini, 'OrderingCertificate'));
  assert.equal((await f.cmd(b, 'latency_ready', 'b3', { pings: [{ source_index: 0, round_trip_ms: 20 }] }, 1)).value.events.length, 1);
  assert.equal((await f.get(a, '/v1/dedicated/launch')).status, 409);
  assert.equal((await f.get(w, '/v1/dedicated/launch')).status, 200);
});
test('fresh late watcher and renewal keep original certificate and no player access', async t => {
  const f = await fixture(t);
  const a = f.invite('player-1.json'), w = f.invite('watch-1.json');
  const original = await f.launch(a);
  await f.cmd(a, 'relay_ready', 'a1');
  await f.cmd(a, 'latency_ready', 'a2', { pings: [] });
  f.advance(1800);
  const late = await f.launch(w);
  assert.equal(launchValue(late.spawn_ini, 'OrderingCertificate'), launchValue(original.spawn_ini, 'OrderingCertificate'));
  const ticket = verifyTicket(launchValue(late.spawn_ini, 'Ticket'), 3, 'VERA20k relay watch ticket v1');
  assert.equal(ticket.readBigUInt64LE(18), 1800002100n);
  assert.equal((await f.get(w, '/v1/match/resume')).status, 403);
  assert.equal((await f.cmd(w, 'finish', 'w1')).status, 403);
  const renewal = await f.get(w, '/v1/events?after=0');
  assert.equal(renewal.value.events[0].kind, 'watch_renewed');
  assert.equal(renewal.value.events[0].payload.relay.ordering_certificate, launchValue(original.spawn_ini, 'OrderingCertificate'));
  const playerRenewal = await f.cmd(a, 'renew_relay', 'a3', {}, 2);
  assert.equal(playerRenewal.value.events[0].kind, 'relay_renewed');
  assert.equal(playerRenewal.value.events[0].payload.relay.ordering_certificate, launchValue(original.spawn_ini, 'OrderingCertificate'));
  assert.equal((await f.cmd(a, 'finish', 'a4')).status, 200);
  assert.equal((await f.get(w, '/v1/events?after=1')).status, 409);
});
test('reject wrong capability, malformed cursor, conflicting retries, invalid roster and expiry', async t => {
  const f = await fixture(t);
  const a = f.invite('player-1.json');
  await f.launch(a);
  assert.equal((await f.get({ token: 'bad' }, '/v1/events')).status, 401);
  assert.equal((await f.get(a, '/v1/events?after=-1')).status, 400);
  assert.equal((await f.get(a, '/v1/events?after=999999')).status, 400);
  assert.equal((await f.cmd(a, 'latency_ready', 'a1', { pings: [] })).status, 400);
  assert.equal((await f.cmd(a, 'relay_ready', 'a2')).status, 200);
  assert.equal((await f.cmd(a, 'renew_relay', 'a2')).status, 409);
  assert.equal((await f.cmd(a, 'latency_ready', 'a3', { pings: [{ source_index: 2, round_trip_ms: 1 }] })).status, 400);
  assert.throws(() => validateSetup({ ...setup, players: 0 }));
  assert.throws(() => validateSetup({ ...setup, players: 8, ai: 1 }));
  f.advance(86400);
  assert.equal((await f.get(a, '/v1/events')).status, 409);
});

test('explicit reconnect uses the original native seat, timing vector and event cursor only while retained', async t => {
  const f = await fixture(t, { players: 2, ai: 0 });
  const a = f.invite('player-1.json'), b = f.invite('player-2.json'), w = f.invite('watch-1.json');
  const initial = await f.launch(a);
  await f.launch(b);
  const path = '/v1/dedicated/rejoin';
  assert.equal((await f.get(a, path)).status, 409);
  assert.equal((await f.get(w, path)).status, 403);
  await f.cmd(a, 'relay_ready', 'a1');
  await f.cmd(b, 'relay_ready', 'b1');
  await f.cmd(a, 'latency_ready', 'a2', { pings: [{ source_index: 1, round_trip_ms: 21 }] });
  await f.cmd(b, 'latency_ready', 'b2', { pings: [{ source_index: 0, round_trip_ms: 13 }] }, 1);
  assert.equal((await f.get(a, path)).status, 409); // HTTP barrier != native start
  f.relayStatus({ phase: 'running', active: 3, silent: 0 });
  assert.equal((await f.get(a, path)).status, 409); // the old process is still playing
  f.relayStatus({ phase: 'running', active: 3, silent: 2 });
  assert.equal((await f.get(a, path)).status, 409); // a different seat is silent
  f.relayStatus({ phase: 'paused', active: 3, silent: 1 });
  f.advance(15);
  assert.equal((await f.get({ token: a.session }, path)).status, 401);
  assert.equal((await f.get({ token: a.token }, '/v1/match/resume?match_id=' + f.match.matchId)).status, 401);
  const response = await f.get(a, path);
  assert.equal(response.status, 200);
  const resumed = response.value.spawn_ini;
  assert.equal(launchValue(resumed, 'ResumePings'), '13,21');
  assert.equal(launchValue(resumed, 'ResumeCursor'), '2');
  assert.equal(launchValue(resumed, 'PlayerId'), launchValue(initial.spawn_ini, 'PlayerId'));
  assert.equal(launchValue(resumed, 'OrderingCertificate'), launchValue(initial.spawn_ini, 'OrderingCertificate'));
  assert.notEqual(launchValue(resumed, 'Ticket'), launchValue(initial.spawn_ini, 'Ticket'));
  assert.equal((await f.get(a, '/v1/dedicated/launch')).status, 409);
  assert.equal((await f.get(a, path)).status, 409); // replacement still starting
  assert.equal((await f.cmd(a, 'finish', 'stale')).status, 401);
  a.session = launchValue(resumed, 'Token');
  assert.equal((await f.get(a, '/v1/events?after=2')).status, 200);
  f.advance(31);
  f.relayStatus({ phase: 'paused', active: 2, silent: 2 }); // A's native slot retired
  assert.equal((await f.get(a, path)).status, 409);
  await f.cmd(b, 'finish', 'b3');
  assert.equal((await f.get(b, path)).status, 409);
});

test('explicit seat configuration permutes MultiN starts and teams with local SourceIndex', async t => {
  const seats = [
    { name: 'Alpha', country: 0, color: 3, start: 2, team: 1 },
    { name: 'Beta', country: 8, color: 5, start: 0, team: 2 },
    { country: 1, color: 7, start: 1, team: 1, difficulty: 0 },
  ];
  const f = await fixture(t, { players: 2, ai: 1, seats });
  // A later mutation of the administrator's input must not change the match.
  seats[0].start = 9;
  const a = (await f.launch(f.invite('player-1.json'))).spawn_ini;
  const b = (await f.launch(f.invite('player-2.json'))).spawn_ini;
  const w = (await f.launch(f.invite('watch-1.json'))).spawn_ini;
  assert.match(a, /Name=Alpha\nSide=0\nColor=3/);
  assert.match(b, /Name=Beta\nSide=8\nColor=5/);
  assert.match(a, /\[SpawnLocations\]\nMulti1=2\nMulti2=0\nMulti3=1/);
  assert.match(b, /\[SpawnLocations\]\nMulti1=0\nMulti2=2\nMulti3=1/);
  assert.match(a, /\[HouseTeams\]\nMulti1=1\nMulti2=2\nMulti3=1/);
  assert.match(b, /\[HouseTeams\]\nMulti1=2\nMulti2=1\nMulti3=1/);
  assert.match(b, /\[HouseHandicaps\]\nMulti3=0/);
  assert.equal(a.split('[Relay]')[0], w.split('[Relay]')[0]);
  assert.throws(() => validateSetup({ ...setup, seats: [{ name: 'A\n[Relay]' }, {}] }));
  assert.throws(() => validateSetup({ ...setup, seats: [{ start: 1 }, { start: 1 }] }));
  assert.throws(() => validateSetup({ ...setup, seats: [{ color: 1 }, { color: 1 }] }));
  assert.throws(() => validateSetup({ ...setup, seats: [{ team: 0 }, { team: 0 }] }), /one team/);
  assert.doesNotThrow(() => validateSetup({ ...setup, seats: [{ team: 0 }, {}] }));
});

test('same-second timing confirmation extends bootstrap and retries keep the same ticket', async t => {
  const f = await fixture(t);
  const a = f.invite('player-1.json');
  const first = await f.launch(a);
  const expiry = ticket => Buffer.from(ticket, 'base64url').readBigUInt64LE(18);
  assert.equal(expiry(launchValue(first.spawn_ini, 'Ticket')), 1800000120n);
  await f.cmd(a, 'relay_ready', 'ready');
  const timing = await f.cmd(a, 'latency_ready', 'timing', { pings: [] }, 1);
  const confirmed = timing.value.events[0].payload.relay;
  assert.equal(expiry(confirmed.ticket), 1800000300n);
  const retry = await f.cmd(a, 'renew_relay', 'again', {}, 2);
  assert.ok(retry.value.events[0].payload.relay.ticket === confirmed.ticket);
  f.advance(150);
  const renewal = await f.cmd(a, 'renew_relay', 'later', {}, 3);
  assert.equal(expiry(renewal.value.events[0].payload.relay.ticket), 1800000450n);
});

test('all 32 seed bits survive the native signed decimal field', async t => {
  for (const [seed, expected] of [[0, '0'], [0x7fffffff, '2147483647'], [0x80000000, '-2147483648'], [0xffffffff, '-1']]) {
    const f = await fixture(t, { seed });
    for (const name of ['player-1.json', 'watch-1.json']) {
      const launch = await f.launch(f.invite(name));
      assert.equal(launchValue(launch.spawn_ini, 'Seed'), expected);
    }
  }
});
