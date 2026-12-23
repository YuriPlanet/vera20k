import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import http from 'node:http';
import dgram from 'node:dgram';
import { once } from 'node:events';
import WebSocket, { WebSocketServer } from 'ws';
import { createGateway, gatewayOptionsFromEnv, LIMITS, LOBBY_RELAYS_PATH, LOBBY_TRUSTS_MS, normalizeLobbyPath, publicRelayEndpoint, RELAY_RETIRED_MS } from './server.mjs';

const origin = 'https://game.example';
const listen = server => new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
// Resolves once `done()` holds, checked on each relay datagram, or after `ms`.
const until = (udp, done, ms) => new Promise(resolve => {
  const check = () => { if (done()) finish(); };
  const finish = () => { clearTimeout(timer); udp.off('message', check); resolve(); };
  const timer = setTimeout(finish, ms);
  udp.on('message', check);
  check();
});

// `lobbyRelays(body)` answers the gateway's own reads of the lobby's relays,
// kept in `reads`: { status, relays }, or 'hold' to leave the read unanswered.
async function fixture(t, { otherRelays = [], lobbyRelays = () => ({ status: 404 }), ...extra } = {}) {
  const udp = dgram.createSocket('udp4');
  udp.bind(0, '127.0.0.1');
  await once(udp, 'listening');
  const requests = [];
  const reads = [];
  // Responses to /v1/hold wait here until the test ends them.
  const held = [];
  const upstream = http.createServer((req, res) => {
    const chunks = [];
    req.on('data', bytes => chunks.push(bytes));
    req.on('end', () => {
      if (req.url === '/v1/hold') { held.push(res); return; }
      if (req.url === LOBBY_RELAYS_PATH) {
        const body = JSON.parse(Buffer.concat(chunks));
        reads.push({ method: req.method, key: req.headers['vera-gateway-key'], address: req.headers['vera-client-address'], body });
        const answer = lobbyRelays(body);
        if (answer === 'hold') { held.push(res); return; }
        res.writeHead(answer.status, { 'content-type': 'application/json' });
        res.end(answer.text ?? JSON.stringify(answer.status === 200 ? { relays: answer.relays } : { error: { code: 'not_found' } }));
        return;
      }
      requests.push({ path: req.url, method: req.method, auth: req.headers.authorization,
        build: req.headers['vera-build'], federation: req.headers['vera-relay-federation'],
        cookie: req.headers.cookie, address: req.headers['vera-client-address'],
        key: req.headers['vera-gateway-key'], body: Buffer.concat(chunks) });
      if (req.url === '/v1/oversize') { res.end(Buffer.alloc(LIMITS.responseBytes + 1)); return; }
      res.writeHead(409, { 'content-type': 'application/json' });
      res.end(Buffer.from('{"error":{"code":"map_pending"}}'));
    });
  });
  await listen(upstream);
  const relay = `127.0.0.1:${udp.address().port}`;
  const options = { lobby: `http://127.0.0.1:${upstream.address().port}`, allowHttp: true,
    relays: [relay, ...otherRelays], origins: [origin], ...extra };
  const serverSockets = [];
  const emit = WebSocketServer.prototype.emit;
  t.mock.method(WebSocketServer.prototype, 'emit', function (event, ...args) {
    if (event === 'connection') serverSockets.push(args[0]);
    return emit.call(this, event, ...args);
  });
  const gateway = createGateway(options);
  await listen(gateway.server);
  t.after(async () => {
    await gateway.close();
    await new Promise(resolve => { upstream.close(resolve); upstream.closeAllConnections(); });
    udp.close();
  });
  const base = `http://127.0.0.1:${gateway.server.address().port}`;
  const connect = (path, headers) => {
    const ws = new WebSocket(`${base.replace('http:', 'ws:')}${path}`, { origin, headers });
    t.after(() => ws.terminate());
    return ws;
  };
  const socket = async (channel = 'primary', headers = {}) => {
    const ws = connect(`/game/${channel}/${relay}`, headers);
    await once(ws, 'open');
    return ws;
  };
  return { udp, relay, options, gateway, requests, reads, held, base, connect, socket, serverSockets };
}

test('lobby HTTP remains byte-for-byte, bounded and restricted to its configured upstream', { timeout: 10000 }, async t => {
  const { base, options, requests } = await fixture(t);
  assert.equal(gatewayOptionsFromEnv({}).lobby, 'https://lobby.vera20k.org');
  assert.throws(() => createGateway({ ...options, lobby: 'http://remote.example', allowHttp: true }), /HTTPS/);
  assert.throws(() => createGateway({ ...options, lobby: 'https://user:password@lobby.example' }), /HTTPS/);
  const body = '{ "request_id": "7", "payload": {"text":"中文"} }';
  const response = await fetch(`${base}/v1/commands?after=2`, {
    method: 'POST', headers: { origin, authorization: 'Bearer test-token', 'vera-build': '0.3.6:ab:0000',
      cookie: 'must-not-forward=1' }, body,
  });
  assert.equal(response.status, 409);
  assert.equal(response.headers.get('access-control-allow-origin'), origin);
  assert.equal(await response.text(), '{"error":{"code":"map_pending"}}');
  // Without the lobby key the gateway names no client address.
  assert.deepEqual(requests[0], { path: '/v1/commands?after=2', method: 'POST', auth: 'Bearer test-token',
    build: '0.3.6:ab:0000', federation: undefined, cookie: undefined, address: undefined, key: undefined, body: Buffer.from(body) });
  // What a browser game's sign-in sends (sign_in_headers in the game).
  const signIn = 'Content-Type, Vera-Version, Vera-Build, Vera-Relay-Federation, Vera-Quick-Match, Vera-Host-Handover, ' +
    'Vera-Watch-AI, Vera-All-Games, Vera-Password-Watch, Vera-Language, Vera-Changes';
  const preflight = await fetch(`${base}/v1/sessions`, { method: 'OPTIONS', headers: {
    origin, 'access-control-request-method': 'POST', 'access-control-request-headers': signIn,
  } });
  assert.equal(preflight.status, 204);
  assert.ok(preflight.headers.get('access-control-allow-headers').split(', ').includes('vera-relay-federation'));
  assert.match(preflight.headers.get('access-control-allow-headers'), /^authorization, content-type, vera-version/);
  assert.equal((await fetch(`${base}/v1/events`, { headers: { origin: 'https://foreign.example' } })).status, 403);
  // The lobby trusts this header only from the gateway itself.
  assert.equal((await fetch(`${base}/v1/events`, { method: 'OPTIONS', headers: {
    origin, 'access-control-request-method': 'POST', 'access-control-request-headers': 'vera-client-address',
  } })).status, 403);
  assert.equal((await fetch(`${base}/v1/commands`, { method: 'POST', body: Buffer.alloc(LIMITS.requestBytes + 1) })).status, 413);
  assert.equal(requests.length, 1);
  await assert.rejects(async () => { const oversized = await fetch(`${base}/v1/oversize`); await oversized.arrayBuffer(); });
});

test('the gateway forwards federation only when the signing-in game advertises it', { timeout: 10000 }, async t => {
  const { base, requests } = await fixture(t);
  for (const extra of [{ 'Vera-Relay-Federation': '1' }, {}]) {
    const response = await fetch(base + '/v1/sessions', {
      method: 'POST', headers: { origin, 'content-type': 'application/json', ...extra }, body: '{}',
    });
    assert.equal(response.status, 409); // The upstream fixture's response.
  }
  assert.deepEqual(requests.map(request => request.federation), ['1', undefined]);
});

test('with the lobby key, the lobby learns each player\'s own address, which requests cannot name', { timeout: 10000 }, async t => {
  const lobbyKey = 'k'.repeat(32);
  const { base, options, requests } = await fixture(t, { lobbyKey, clientIpHeader: 'x-forwarded-for' });
  assert.throws(() => createGateway({ ...options, lobbyKey: 'short' }), /32 characters/);
  assert.equal(gatewayOptionsFromEnv({ VERA_GATEWAY_KEY: lobbyKey }).lobbyKey, lobbyKey);
  const response = await fetch(`${base}/v1/events`, { headers: { origin, 'x-forwarded-for': '10.0.0.1, 203.0.113.7',
    'vera-client-address': '192.0.2.1', 'vera-gateway-key': 'x'.repeat(32) } });
  assert.equal(response.status, 409);
  assert.deepEqual([requests[0].address, requests[0].key], ['203.0.113.7', lobbyKey]);
});

test('each WS channel has a stable isolated UDP port, preserves binary boundaries and releases the port', { timeout: 10000 }, async t => {
  const { udp, socket } = await fixture(t);
  const ports = new Set();
  udp.on('message', (data, peer) => {
    ports.add(peer.port);
    udp.send(data, peer.port, peer.address);
  });
  const first = await socket('primary');
  const alternate = await socket('alternate');
  const second = await socket('primary');
  // Includes all byte values and exceeds the relay's datagram maximum.
  const payload = Buffer.from(Array.from({ length: 2048 }, (_, index) => index & 255));
  for (const ws of [first, alternate, second]) {
    const received = once(ws, 'message');
    ws.send(payload);
    const [data, binary] = await received;
    assert.equal(binary, true);
    assert.deepEqual(data, payload);
  }
  assert.equal(ports.size, 3);
  const messages = [];
  const twoReceived = new Promise(resolve => first.on('message', data => {
    messages.push(data); if (messages.length === 2) resolve();
  }));
  first.send(Buffer.from([0, 255]));
  first.send(Buffer.from([1]));
  await twoReceived;
  assert.deepEqual(messages, [Buffer.from([0, 255]), Buffer.from([1])]);
  assert.equal(ports.size, 3);
  for (const ws of [first, alternate, second]) {
    const closed = once(ws, 'close');
    ws.close();
    await closed;
  }
  // A fresh socket can bind each exact old source port after channel cleanup.
  // The gateway's side of a WebSocket can close just after the client's, so
  // each port gets up to a second.
  for (const port of ports) {
    for (let attempt = 1; ; attempt++) {
      const rebound = dgram.createSocket('udp4');
      try {
        rebound.bind(port, '127.0.0.1');
        await once(rebound, 'listening');
        rebound.close();
        break;
      } catch (error) {
        try { rebound.close(); } catch {}
        if (error.code !== 'EADDRINUSE' || attempt === 50) throw error;
        await new Promise(resolve => setTimeout(resolve, 20));
      }
    }
  }
});

const refused = ws => new Promise((resolve, reject) => {
  ws.on('open', () => reject(new Error('upgrade accepted')));
  ws.on('error', error => (/403/.test(error.message) ? resolve() : reject(error)));
});

test('a signed, originless lobby probe uses only its current listed primary route', { timeout: 10000 }, async t => {
  const lobbyKey = 'g'.repeat(32), now = 100000;
  const { base, udp, relay } = await fixture(t, { lobbyKey, now: () => now * 1000, otherRelays: ['127.0.0.1:1'] });
  const primary = '/game/primary/' + relay;
  const sign = (path, at) => at + '.' + createHmac('sha256', lobbyKey)
    .update('VERA20k relay probe v1\0' + path + '\0' + at).digest('hex');
  const connect = (path, signature, origin) => {
    const ws = new WebSocket(base.replace('http:', 'ws:') + path, { origin, headers: { 'vera-relay-probe': signature } });
    t.after(() => ws.terminate());
    return ws;
  };
  const signed = sign(primary, now);
  await refused(connect(primary, signed, 'https://other.example'));
  await refused(connect(primary, 'bad'));
  await refused(connect(primary, sign(primary, now - 31)));
  await refused(connect(primary, sign(primary, now + 31)));
  await refused(connect('/game/primary/127.0.0.1:1', signed));
  for (const path of ['/game/alternate/' + relay, '/game/primary/127.0.0.1:2'])
    await refused(connect(path, sign(path, now)));
  const ws = connect(primary, signed);
  await once(ws, 'open');
  const arrived = once(udp, 'message');
  ws.send(Buffer.from([1, 2]));
  const [message, rinfo] = await arrived;
  assert.deepEqual([...message], [1, 2]);
  udp.send(Buffer.from([3]), rinfo.port, rinfo.address);
  assert.deepEqual([...(await once(ws, 'message'))[0]], [3]);
});

test('each socket reaches the listed relay its grant names; others are refused', { timeout: 10000 }, async t => {
  const other = dgram.createSocket('udp4');
  other.bind(0, '127.0.0.1');
  await once(other, 'listening');
  t.after(() => other.close());
  const second = `127.0.0.1:${other.address().port}`;
  const { udp, relay, options, connect, socket } = await fixture(t, { otherRelays: [second] });
  assert.deepEqual(gatewayOptionsFromEnv({ VERA_RELAYS: `${relay}, ${second}` }).relays, [relay, second]);
  for (const relays of [[], ['relay.example'], ['relay.example:0'], ['127.0.0.01:5000'], ['127.0.0.1:0']]) {
    assert.throws(() => createGateway({ ...options, relays }), /VERA_RELAYS/);
  }
  const seen = [[], []];
  udp.on('message', data => seen[0].push(data[0]));
  other.on('message', data => seen[1].push(data[0]));
  (await socket()).send(Buffer.from([1]));
  const alternate = connect(`/game/alternate/${second}`);
  await once(alternate, 'open');
  alternate.send(Buffer.from([2]));
  await until(other, () => seen[1].length === 1, 2000);
  await until(udp, () => seen[0].length === 1, 2000);
  assert.deepEqual(seen, [[1], [2]]);
  for (const path of ['/game/primary', '/game/primary/127.0.0.1:9', `/game/primary/${relay}?target=127.0.0.1:9`]) {
    await refused(connect(path));
  }
});

test('a relay listed by hostname admits the addresses it resolves to, and for a while those it moved from', { timeout: 10000 }, async t => {
  const other = dgram.createSocket('udp4');
  other.bind(0, '127.0.0.1');
  await once(other, 'listening');
  t.after(() => other.close());
  const port = other.address().port;
  const named = `Relay.Example.test:${port}`;
  let answer = ['127.0.0.1'];
  let clock = 1_000_000;
  const asked = [];
  const resolve = async host => { asked.push(host); if (answer instanceof Error) throw answer; return answer; };
  const { connect, gateway } = await fixture(t, { otherRelays: [named], resolve, now: () => clock });
  assert.deepEqual(gatewayOptionsFromEnv({ VERA_RELAYS: `127.0.0.1:5000, ${named}` }).relays, ['127.0.0.1:5000', named]);
  await gateway.ready;
  assert.deepEqual(asked, ['relay.example.test']);
  const seen = [];
  other.on('message', data => seen.push(data[0]));
  const path = `/game/primary/127.0.0.1:${port}`;
  const first = connect(path);
  await once(first, 'open');
  first.send(Buffer.from([7]));
  await until(other, () => seen.length === 1, 2000);
  assert.deepEqual(seen, [7]);
  await refused(connect('/game/primary/127.0.0.1:9'));
  await refused(connect(`/game/primary/${named}`));

  // A failed lookup or unroutable answer changes nothing.
  answer = new Error('SERVFAIL');
  await gateway.refreshRelays();
  await once(connect(path), 'open');
  answer = ['0.0.0.0', '224.0.0.1'];
  await gateway.refreshRelays();
  await once(connect(path), 'open');
  await refused(connect(`/game/primary/0.0.0.0:${port}`));

  // The relay moves: its new address is admitted, its old one until RELAY_RETIRED_MS passes.
  answer = ['198.51.100.7'];
  await gateway.refreshRelays();
  await once(connect(`/game/alternate/198.51.100.7:${port}`), 'open');
  await once(connect(path), 'open');
  clock += RELAY_RETIRED_MS;
  // Expiration takes effect immediately on routeOf even before a sweep.
  await refused(connect(path));
  await gateway.refreshRelays();
  await refused(connect(path));
  answer = ['127.0.0.1'];
  await gateway.refreshRelays();
  await once(connect(path), 'open');
});

test('hostname refresh coalesces overlapping lookups, supports hostname-only lists and keeps shared IPs admitted', { timeout: 10000 }, async t => {
  const other = dgram.createSocket('udp4');
  other.bind(0, '127.0.0.1');
  await once(other, 'listening');
  t.after(() => other.close());
  const port = other.address().port;
  const first = `a.example.test:${port}`;
  const second = `b.example.test:${port}`;
  let clock = 1_000_000;
  let calls = 0;
  let release;
  const zone = { 'a.example.test': ['127.0.0.1'], 'b.example.test': ['127.0.0.1'] };
  const resolve = async host => {
    calls++;
    if (release) await release;
    return zone[host];
  };
  const gateway = createGateway({
    lobby: 'http://127.0.0.1:1', allowHttp: true, relays: [first, second], origins: [origin],
    resolve, now: () => clock,
  });
  assert.throws(() => createGateway({
    lobby: 'http://127.0.0.1:1', allowHttp: true, relays: [first], legacyRelay: first, origins: [origin],
    resolve: async () => ['127.0.0.1'],
  }), /VERA_LEGACY_RELAY/);
  await listen(gateway.server);
  t.after(() => gateway.close());
  await gateway.ready;
  assert.equal(calls, 2);

  // Overlapping refreshes coalesce into a single in-flight pass.
  let unblock;
  release = new Promise(r => { unblock = r; });
  const p1 = gateway.refreshRelays();
  const p2 = gateway.refreshRelays();
  assert.equal(p1, p2);
  unblock();
  await p1;
  release = null;
  assert.equal(calls, 4);

  // One hostname moves away, but the other still points to 127.0.0.1: it stays admitted past RELAY_RETIRED_MS.
  zone['a.example.test'] = ['198.51.100.8'];
  await gateway.refreshRelays();
  clock += RELAY_RETIRED_MS + 1000;
  await gateway.refreshRelays();
  const ws = new WebSocket(`ws://127.0.0.1:${gateway.server.address().port}/game/primary/127.0.0.1:${port}`, { origin });
  await once(ws, 'open');
  ws.close();
});

test('with the lobby key, the gateway reads the relays the lobby names and forwards to them', { timeout: 10000 }, async t => {
  const other = dgram.createSocket('udp4');
  other.bind(0, '127.0.0.1');
  await once(other, 'listening');
  t.after(() => other.close());
  const added = `127.0.0.1:${other.address().port}`;
  const lobbyKey = 'k'.repeat(32);
  let clock = 1_000_000;
  let answer = { status: 404 };
  const { relay, base, gateway, connect, reads, requests, held } = await fixture(t, {
    lobbyKey, now: () => clock, lobbyRelays: () => answer, retryMs: 60_000,
  });
  // The first read finds no endpoint, as with a lobby from before it gave the relays: nothing changes.
  await gateway.ready;
  assert.deepEqual(reads, [{ method: 'POST', key: lobbyKey, address: undefined, body: { relays: [relay] } }]);
  await refused(connect(`/game/primary/${added}`));

  // The lobby names every relay it knows. The gateway admits the public ones (and, from a loopback
  // lobby, loopback ones) and says so at once.
  answer = { status: 200, relays: [relay, added, '10.0.0.1:5000', '198.51.100.7:5000', 'relay.example.test:5000', '0.0.0.0:5000', 7] };
  reads.length = 0;
  await gateway.refreshRelays();
  assert.deepEqual(reads.map(read => read.body.relays), [[relay], [relay, added, '198.51.100.7:5000']]);
  const seen = [];
  other.on('message', data => seen.push(data[0]));
  const ws = connect(`/game/alternate/${added}`);
  await once(ws, 'open');
  ws.send(Buffer.from([9]));
  await until(other, () => seen.length === 1, 2000);
  assert.deepEqual(seen, [9]);
  for (const path of ['/game/primary/10.0.0.1:5000', '/game/primary/relay.example.test:5000', '/game/primary/0.0.0.0:5000']) {
    await refused(connect(path));
  }
  // An answer that admits nothing new is not told back.
  reads.length = 0;
  await gateway.refreshRelays();
  assert.equal(reads.length, 1);

  // A failed read changes nothing.
  const stray = '198.51.100.99:5000';
  for (const failed of [{ status: 503 }, { status: 500, text: JSON.stringify({ relays: [stray] }) }, { status: 200, text: 'not json' },
    { status: 200, text: '{"relays":"x"}' }, { status: 200, text: JSON.stringify({ relays: Array(5000).fill(stray) }) }]) {
    answer = failed;
    await gateway.refreshRelays();
    await once(connect(`/game/primary/${added}`), 'open');
    await refused(connect(`/game/primary/${stray}`));
  }
  // A relay the lobby no longer names stays admitted for RELAY_RETIRED_MS, so its matches can reconnect.
  answer = { status: 200, relays: [relay] };
  await gateway.refreshRelays();
  await once(connect(`/game/primary/${added}`), 'open');
  clock += RELAY_RETIRED_MS - LOBBY_TRUSTS_MS;
  reads.length = 0;
  await gateway.refreshRelays();
  assert.deepEqual(reads.map(read => read.body.relays), [[relay, added, '198.51.100.7:5000']]);
  // Once it would drop one before the lobby stops going by a read, it no longer names it.
  clock += 1;
  reads.length = 0;
  await gateway.refreshRelays();
  assert.deepEqual(reads.map(read => read.body.relays), [[relay]]);
  await once(connect(`/game/primary/${added}`), 'open');
  clock += LOBBY_TRUSTS_MS;
  await refused(connect(`/game/primary/${added}`));

  // It names at most 64 addresses, those it forwards to without end before those it retired.
  answer = { status: 200, relays: [relay, '203.0.113.9:5000'] };
  await gateway.refreshRelays();
  answer = { status: 200, relays: [...Array(70).keys()].map(index => `198.51.100.${index + 1}:5000`) };
  reads.length = 0;
  await gateway.refreshRelays();
  assert.equal(reads.length, 2);
  assert.deepEqual(reads[0].body.relays, [relay, '203.0.113.9:5000']);
  assert.deepEqual(reads[1].body.relays, [relay, ...answer.relays.slice(0, 63)]);

  // Browsers cannot send the gateway's read, however they spell its path. The path goes
  // out as written, as fetch would not send it.
  for (const path of [
    LOBBY_RELAYS_PATH,
    '/v1/gateway',
    '/v1/gateway/',
    '/v1/gateway?x=1',
    '/v1/GATEWAY/relays',
    '/v1/%67ateway/relays',
    '/v1//gateway/relays',
    '/v1/gateway%2frelays',
    '/v1/gateway%2Frelays',
    '/v1/gateway%5crelays',
    '/v1/gateway%00/relays',
    '/v1/x/../gateway/relays',
    '/v1/x/%2e%2e/gateway/relays',
    '/v1/./gateway/relays',
    '/v1/%2e/gateway/relays',
    '/v1/%ZZ/relays',
    '/v1/gateway/other',
  ]) {
    const status = await new Promise((resolve, reject) => {
      const request = http.request(`${base}/`, { path, method: 'POST', headers: { origin, 'content-type': 'application/json' } },
        response => { response.resume(); resolve(response.statusCode); });
      request.on('error', reject);
      request.end('{"relays":[]}');
    });
    assert.equal(status, 404, path);
  }
  assert.deepEqual([requests.length, reads.length], [0, 2]);

  // Closing ends a read the lobby has not answered.
  answer = 'hold';
  const pending = gateway.refreshRelays();
  for (let wait = 0; wait < 200 && held.length === 0; wait++) await sleep(10);
  assert.equal(held.length, 1);
  await gateway.close();
  assert.equal(await Promise.race([pending.then(() => 'ended'), sleep(1000).then(() => 'still reading')]), 'ended');
});

test('a failed read of the lobby\'s relays is tried again soon, four times', { timeout: 10000 }, async t => {
  const lobbyKey = 'k'.repeat(32);
  const added = '198.51.100.7:5000';
  let failures = 2;
  const { relay, gateway, reads } = await fixture(t, { lobbyKey, retryMs: 10,
    lobbyRelays: () => (failures-- > 0 ? { status: 429 } : { status: 200, relays: [relay, added] }) });
  await gateway.ready;
  for (let wait = 0; wait < 200 && reads.length < 4; wait++) await sleep(10);
  // Two refused, the third answered, the fourth names what it brought.
  assert.deepEqual(reads.map(read => read.body.relays), [[relay], [relay], [relay], [relay, added]]);
  // An answer starts the count again: a later failure gets four more tries.
  failures = 10;
  reads.length = 0;
  await gateway.refreshRelays();
  for (let wait = 0; wait < 200 && reads.length < 5; wait++) await sleep(10);
  // A fifth try would come 160 ms after the fourth.
  await sleep(400);
  assert.equal(reads.length, 5);

  // Each try waits twice as long as the one before: 50, 100, 200 and 400 ms here.
  const down = await fixture(t, { lobbyKey, retryMs: 50, lobbyRelays: () => ({ status: 503 }) });
  await down.gateway.ready;
  await sleep(250);
  assert.ok(down.reads.length <= 4, `${down.reads.length} reads after 250 ms`);
  for (let wait = 0; wait < 300 && down.reads.length < 5; wait++) await sleep(10);
  await sleep(100);
  assert.equal(down.reads.length, 5, 'the first read and four more');
});

test('the lobby can name only public relays, and loopback ones only from a local lobby', () => {
  for (const address of ['8.8.8.8:5000', '172.15.0.1:5000', '172.32.0.1:5000', '100.63.0.1:5000', '100.128.0.1:5000',
    '192.0.2.1:5000', '192.0.1.1:5000', '198.17.0.1:5000', '198.20.0.1:5000', '169.253.0.1:5000', '223.255.255.255:5000']) {
    assert.ok(publicRelayEndpoint(address), address);
  }
  for (const address of ['127.0.0.1:5000', '10.1.2.3:5000', '172.16.0.1:5000', '172.31.255.255:5000', '192.168.1.1:5000',
    '100.64.0.1:5000', '100.127.255.255:5000', '169.254.169.254:80', '192.0.0.1:5000', '198.18.0.1:5000', '198.19.255.255:5000',
    '0.1.2.3:5000', '224.0.0.1:5000', '255.255.255.255:5000', '8.8.8.8:0', '08.8.8.8:5000', 'relay.example.test:5000', 5000, null]) {
    assert.equal(publicRelayEndpoint(address), null, String(address));
  }
  assert.deepEqual(publicRelayEndpoint('127.0.0.1:5000', true), { host: '127.0.0.1', port: 5000 });
  assert.equal(publicRelayEndpoint('10.0.0.1:5000', true), null);
});

test('a named legacy relay takes the bare channel paths of an older bundle', { timeout: 10000 }, async t => {
  const other = dgram.createSocket('udp4');
  other.bind(0, '127.0.0.1');
  await once(other, 'listening');
  t.after(() => other.close());
  const second = `127.0.0.1:${other.address().port}`;
  const { udp, relay, options, connect } = await fixture(t, { otherRelays: [second], legacyRelay: second });
  assert.equal(gatewayOptionsFromEnv({ VERA_LEGACY_RELAY: ` ${second} ` }).legacyRelay, second);
  assert.equal(gatewayOptionsFromEnv({ VERA_LEGACY_RELAY: '' }).legacyRelay, undefined);
  for (const legacyRelay of ['127.0.0.1:9', 'relay.example:5000']) {
    assert.throws(() => createGateway({ ...options, legacyRelay }), /VERA_LEGACY_RELAY/);
  }
  const seen = [[], []];
  udp.on('message', data => seen[0].push(data[0]));
  other.on('message', data => seen[1].push(data[0]));
  const primary = connect('/game/primary');
  const alternate = connect('/game/alternate');
  await Promise.all([once(primary, 'open'), once(alternate, 'open')]);
  primary.send(Buffer.from([1]));
  alternate.send(Buffer.from([2]));
  await until(other, () => seen[1].length === 2, 2000);
  assert.deepEqual([seen[0], seen[1].sort()], [[], [1, 2]]);
  for (const path of ['/game/primary/', '/game/other', `/game/primary?target=${relay}`]) {
    await refused(connect(path));
  }
});

test('one network holds at most a tenth of the game sockets and of the lobby exchanges', { timeout: 10000 }, async t => {
  const { base, relay, held, connect, socket, serverSockets } = await fixture(t, { clientIpHeader: 'x-forwarded-for' });
  const from = address => ({ 'x-forwarded-for': address });
  // Every IPv6 /64 of one /48 counts toward that /48's share.
  const own = [];
  for (let i = 0; i < LIMITS.networkConnections; i++) own.push(await socket('primary', from(`2001:db8:1:${i}::1`)));
  await refused(connect(`/game/primary/${relay}`, from('2001:db8:1:ffff::1')));
  // A closed socket gives its place back.
  const released = once(serverSockets[0], 'close');
  own[0].close();
  await released;
  await socket('primary', from('2001:db8:1:ffff::1'));
  await socket('primary', from('2001:db8:2::1'));
  // A request the configured proxy did not name is refused.
  await refused(connect(`/game/primary/${relay}`));
  const exchanges = Array.from({ length: LIMITS.networkRequests },
    () => fetch(`${base}/v1/hold`, { headers: from('203.0.113.7') }));
  while (held.length < LIMITS.networkRequests) await sleep(5);
  assert.equal((await fetch(`${base}/v1/events`, { headers: from('203.0.113.7') })).status, 503);
  assert.equal((await fetch(`${base}/v1/events`, { headers: from('203.0.113.8') })).status, 409);
  assert.equal((await fetch(`${base}/v1/events`)).status, 403);
  for (const res of held) res.end('{}');
  for (const response of await Promise.all(exchanges)) assert.equal(response.status, 200);
});

test('without a client address header, loopback peers are a local proxy or test and are not capped', { timeout: 10000 }, async t => {
  const { socket } = await fixture(t);
  for (let i = 0; i <= LIMITS.networkConnections; i++) await socket();
});

test('each listed web origin is answered under its own name; others stay refused', { timeout: 10000 }, async t => {
  const second = 'https://second.example';
  const { relay, base, options } = await fixture(t, { origins: [origin, second], lanSignal: { iceServers: [] } });
  assert.throws(() => createGateway({ ...options, origins: [] }), /VERA_WEB_ORIGIN/);
  assert.throws(() => createGateway({ ...options, origins: [origin, 'second.example'] }), /VERA_WEB_ORIGIN: "second.example"/);
  assert.deepEqual(gatewayOptionsFromEnv({ VERA_WEB_ORIGIN: `${origin}, ${second}` }).origins, [origin, second]);
  for (const site of [origin, second]) {
    const response = await fetch(`${base}/v1/events`, { headers: { origin: site } });
    assert.equal(response.headers.get('access-control-allow-origin'), site);
    const preflight = await fetch(`${base}/v1/sessions`, { method: 'OPTIONS', headers: {
      origin: site, 'access-control-request-method': 'POST', 'access-control-request-headers': 'vera-build',
    } });
    assert.equal(preflight.status, 204);
    assert.equal(preflight.headers.get('access-control-allow-origin'), site);
    for (const path of [`/game/primary/${relay}`, '/lan/signal']) {
      const ws = new WebSocket(`${base.replace('http:', 'ws:')}${path}`, { origin: site });
      t.after(() => ws.terminate());
      await once(ws, 'open');
    }
  }
  const foreign = { origin: 'https://foreign.example' };
  assert.equal((await fetch(`${base}/v1/events`, { headers: foreign })).status, 403);
  await once(new WebSocket(`${base.replace('http:', 'ws:')}/lan/signal`, foreign), 'error');
});

test('WS rejects foreign origins, text and oversized messages', { timeout: 10000 }, async t => {
  const { relay, base, socket } = await fixture(t);
  const foreign = new WebSocket(`${base.replace('http:', 'ws:')}/game/primary/${relay}`, { origin: 'https://foreign.example' });
  await once(foreign, 'error');
  const text = await socket();
  let closed = once(text, 'close');
  text.send('not a datagram');
  await closed;
  const oversized = await socket();
  closed = once(oversized, 'close');
  oversized.send(Buffer.alloc(2049));
  const [code] = await closed;
  assert.equal(code, 1009);
});

for (const lanSignal of [undefined, { iceServers: [] }]) {
  test(`malformed upgrade URLs are rejected with LAN signaling ${lanSignal ? 'on' : 'off'}`, { timeout: 10000 }, async t => {
    const { base, udp, socket, gateway } = await fixture(t, { lanSignal });
    // Fail synchronously if the callback throws, before opening an upgraded socket
    // that the failed callback would leave outside the gateway's cleanup registry.
    assert.doesNotThrow(() => gateway.server.emit('upgrade',
      { url: 'http://[', headers: {} }, { end() {} }, Buffer.alloc(0)));
    const response = await new Promise((resolve, reject) => {
      // Node accepts this HTTP request target, but the WHATWG URL parser rejects it.
      const request = http.get(base, {
        path: 'http://[', headers: { connection: 'Upgrade', upgrade: 'websocket' },
      }, resolve);
      request.on('error', reject);
      request.setTimeout(2000, () => request.destroy(new Error('Upgrade rejection timed out')));
    });
    const chunks = [];
    for await (const chunk of response) chunks.push(chunk);
    assert.equal(response.statusCode, 400);
    assert.equal(response.headers.connection, 'close');
    assert.equal(Buffer.concat(chunks).length, 0);

    // The same gateway must still carry real game datagrams after the rejection.
    udp.on('message', (data, peer) => udp.send(data, peer.port, peer.address));
    const game = await socket();
    const echoed = once(game, 'message');
    const payload = Buffer.from([1, 2, 3]);
    game.send(payload);
    assert.deepEqual((await echoed)[0], payload);
    if (lanSignal) {
      const signaling = new WebSocket(`${base.replace('http:', 'ws:')}/lan/signal`, { origin });
      t.after(() => signaling.terminate());
      const [welcome] = await once(signaling, 'message');
      assert.equal(JSON.parse(welcome.toString()).type, 'welcome');
    }
  });
}

test('datagrams past a connection budget or full queue are lost while the connection stays open', { timeout: 10000 }, async t => {
  const { udp, socket } = await fixture(t);
  const flood = await socket();
  // Small messages overrun both the bounded queue and the one-second budget.
  for (let i = 0; i <= LIMITS.packetsPerSecond; i++) flood.send(Buffer.from([1]));
  await sleep(1100);
  assert.equal(flood.readyState, WebSocket.OPEN);
  let marked = false;
  udp.on('message', data => { if (data[0] === 2) marked = true; });
  flood.send(Buffer.from([2]));
  await until(udp, () => marked, 2000);
  assert.equal(marked, true);
});

test('connections spending the aggregate budget cannot take a steady connection\'s share', { timeout: 10000 }, async t => {
  const { udp, socket } = await fixture(t);
  const ports = new Map();
  const steadyPackets = [];
  udp.on('message', (data, peer) => {
    if (!ports.has(data[0])) ports.set(data[0], peer.port);
    if (data[0] === 0) steadyPackets.push(data);
  });
  const steady = await socket();
  // One more flooder than the aggregate needs, so its budget is spent in full.
  const count = LIMITS.totalPacketsPerSecond / LIMITS.packetsPerSecond + 1;
  const flooders = await Promise.all(Array.from({ length: count }, () => socket()));
  let flooded = 0;
  for (const ws of flooders) ws.on('message', () => { flooded += 1; });
  // The first window records each connection's traffic: four steady datagrams.
  for (let i = 0; i < 4; i++) steady.send(Buffer.from([0]));
  flooders.forEach((ws, index) => ws.send(Buffer.from([index + 1])));
  await until(udp, () => ports.size === count + 1 && steadyPackets.length === 4, 2000);
  await sleep(1100);
  // Next window the relay floods every flooder past its own budget.
  const targets = flooders.map((_, index) => ports.get(index + 1));
  for (let sent = 0; sent < LIMITS.packetsPerSecond; sent += 32) {
    for (const port of targets) for (let i = 0; i < 32; i++) udp.send(Buffer.from([9]), port, '127.0.0.1');
    await new Promise(resolve => setImmediate(resolve));
  }
  const spare = LIMITS.totalPacketsPerSecond - 4;
  const deadline = Date.now() + 500;
  while (flooded < spare && Date.now() < deadline) await sleep(5);
  for (let i = 0; i < 4; i++) steady.send(Buffer.from([0]));
  await until(udp, () => steadyPackets.length === 8, 500);
  assert.equal(steadyPackets.length, 8);
  // The flooders spent all the rest, and every connection stays open.
  assert.equal(flooded, spare);
  for (const ws of [steady, ...flooders]) assert.equal(ws.readyState, WebSocket.OPEN);
});


test('Pong replies obey the output cap before any game datagram', { timeout: 10000 }, async t => {
  const { socket, udp, serverSockets } = await fixture(t);
  const client = await socket();
  const payload = Buffer.alloc(125, 42);
  const normal = once(client, 'pong');
  client.ping(payload);
  assert.deepEqual((await normal)[0], payload);
  const peer = serverSockets[0];
  t.mock.getter(peer, 'bufferedAmount', () => LIMITS.wsQueueBytes);
  const pongs = t.mock.method(peer, 'pong');
  const handled = once(peer, 'ping');
  const closed = once(client, 'close');
  client.ping(payload);
  await handled;
  assert.equal(pongs.mock.callCount(), 0);
  await closed;
  udp.on('message', (data, address) => udp.send(data, address.port, address.address));
  const healthy = await socket('alternate');
  const echoed = once(healthy, 'message');
  healthy.send(Buffer.from([7]));
  assert.deepEqual((await echoed)[0], Buffer.from([7]));
});

test('control frame rates are bounded per connection and gateway without spending datagram credit', { timeout: 10000 }, async t => {
  t.mock.method(performance, 'now', () => 0);
  const { socket, udp, serverSockets } = await fixture(t);
  const flood = await socket();
  const peer = serverSockets[0];
  const pongs = t.mock.method(peer, 'pong');
  const closed = once(flood, 'close');
  const count = LIMITS.controlFramesPerSecond;
  let seen = 0;
  const handled = new Promise(resolve => peer.on('ping', () => { if (++seen === count + 1) resolve(); }));
  for (let i = 0; i <= count; i++) flood.ping(Buffer.from([1]));
  await handled;
  assert.equal(pongs.mock.callCount(), count);
  await closed;

  // Spend the rest of the shared control allowance without overrunning any peer.
  const peers = (LIMITS.totalControlFramesPerSecond - count) / count;
  let steady;
  for (let i = 0; i < peers; i++) {
    steady = await socket();
    const server = serverSockets.at(-1);
    let received = 0;
    const done = new Promise(resolve => server.on('ping', () => { if (++received === count) resolve(); }));
    for (let frame = 0; frame < count; frame++) steady.ping(Buffer.from([2]));
    await done;
  }
  const extra = await socket('alternate');
  const extraServer = serverSockets.at(-1);
  const extraPongs = t.mock.method(extraServer, 'pong');
  const extraHandled = once(extraServer, 'ping');
  const extraClosed = once(extra, 'close');
  extra.ping(Buffer.from([3]));
  await extraHandled;
  assert.equal(extraPongs.mock.callCount(), 0);
  await extraClosed;
  udp.on('message', (data, address) => udp.send(data, address.port, address.address));
  const echoed = once(steady, 'message');
  steady.send(Buffer.from([9]));
  assert.deepEqual((await echoed)[0], Buffer.from([9]));
});

test('heartbeats obey the output cap but not the shared control allowance', { timeout: 10000 }, async t => {
  t.mock.method(performance, 'now', () => 0);
  const ticks = [];
  const interval = setInterval;
  t.mock.method(globalThis, 'setInterval', (callback, delay, ...args) => {
    if (delay === 30000) ticks.push(callback);
    return interval(callback, delay, ...args);
  });
  const { socket, udp, serverSockets } = await fixture(t);
  udp.on('message', (data, address) => udp.send(data, address.port, address.address));
  const quiet = await socket();
  let echoed = once(quiet, 'message');
  quiet.send(Buffer.from([1]));
  await echoed;
  const peer = serverSockets[0];
  // Other connections spend the whole shared control allowance, each within its own.
  const count = LIMITS.controlFramesPerSecond;
  for (let i = 0; i < LIMITS.totalControlFramesPerSecond / count; i++) {
    const flood = await socket();
    const server = serverSockets.at(-1);
    let received = 0;
    const done = new Promise(resolve => server.on('ping', () => { if (++received === count) resolve(); }));
    for (let frame = 0; frame < count; frame++) flood.ping(Buffer.from([2]));
    await done;
  }
  const pings = t.mock.method(peer, 'ping');
  const answered = once(peer, 'pong');
  ticks[0]();
  assert.equal(pings.mock.callCount(), 1);
  await answered;
  assert.equal(quiet.readyState, WebSocket.OPEN);

  const slow = await socket();
  echoed = once(slow, 'message');
  slow.send(Buffer.from([3]));
  await echoed;
  const slowServer = serverSockets.at(-1);
  t.mock.getter(slowServer, 'bufferedAmount', () => LIMITS.wsQueueBytes);
  const slowPings = t.mock.method(slowServer, 'ping');
  const slowClosed = once(slow, 'close');
  ticks.at(-1)();
  assert.equal(slowPings.mock.callCount(), 0);
  await slowClosed;
});

test('normalizeLobbyPath rejects encoded/double-slash gateway bypasses and forwards normalized paths', () => {
  for (const blocked of [
    '/v1/gateway',
    '/v1/gateway/',
    '/v1/gateway/relays',
    '/v1/GATEWAY/relays',
    '/v1/%67ateway/relays',
    '/v1//gateway/relays',
    '/v1/gateway%2frelays',
    '/v1/gateway%5crelays',
    '/v1/gateway%00/relays',
    '/v1/x/../gateway/relays',
    '/v1/x/%2e%2e/gateway/relays',
    '/v1/%ZZ/rooms',
    '/v1/rooms\\sub',
    '/v2/rooms',
    '/v1/',
  ]) {
    assert.equal(normalizeLobbyPath(blocked), null, blocked);
  }
  assert.equal(normalizeLobbyPath('/v1/rooms?limit=10'), '/v1/rooms?limit=10');
  assert.equal(normalizeLobbyPath('/v1/x/../rooms?a=1'), '/v1/rooms?a=1');
  // Double-encoded %2567 stays double-encoded so upstream never decodes it to `gateway`.
  assert.equal(normalizeLobbyPath('/v1/%2567ateway/relays'), '/v1/%2567ateway/relays');
});
