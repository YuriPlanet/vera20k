// Transport only: every binary WS message is one unchanged UDP datagram to the
// listed relay its upgrade path names, or one the lobby names. Optional LAN
// signaling lives in signal.mjs and never carries game datagrams.
import { createHmac, timingSafeEqual } from 'node:crypto';
import http from 'node:http';
import https from 'node:https';
import dgram from 'node:dgram';
import dns from 'node:dns';
import { fileURLToPath } from 'node:url';
import { WebSocket, WebSocketServer } from 'ws';
import { fairBudget, rateLimit } from './rate_limit.mjs';
import { clientAddress, createSignaling, groupKey, iceServersFromEnv } from './signal.mjs';

export const LIMITS = Object.freeze({
  datagram: 2048, connections: 256, httpRequests: 128,
  // One network's share of connections and httpRequests: about a tenth, as
  // the lobby shares its budgets, in whole players of two game sockets each.
  networkConnections: 24, networkRequests: 12,
  requestBytes: 64 * 1024, responseBytes: 1024 * 1024,
  udpQueuePackets: 256, udpQueueBytes: 256 * 1024, wsQueueBytes: 1024 * 1024,
  packetsPerSecond: 2048, totalPacketsPerSecond: 16384,
  controlFramesPerSecond: 64, totalControlFramesPerSecond: 1024,
});

// The request headers a browser may send: its bearer and body type, and what a
// game says about itself at sign-in (sign_in_headers in the game's
// src/app/shell_wol/live_service/http.rs). The lobby's trust headers, such as
// vera-gateway-key and vera-client-address, come only from this gateway.
const FORWARDED_HEADERS = Object.freeze(['authorization', 'content-type', 'vera-version',
  'vera-build', 'vera-relay-federation', 'vera-quick-match', 'vera-host-handover', 'vera-watch-ai',
  'vera-all-games', 'vera-password-watch', 'vera-language', 'vera-changes']);

// Normalize a browser request path before matching and forwarding it upstream:
// reject malformed %-escapes, encoded separators/NUL, backslashes, and empty
// segments (`//`), resolve dot segments after percent-decoding, block every
// `/v1/gateway` route, and re-encode each segment so upstream routers see the
// exact normalized path we checked.
export function normalizeLobbyPath(requestPath) {
  if (typeof requestPath !== 'string' || !requestPath.startsWith('/v1/')) return null;
  const rawPath = requestPath.split(/[?#]/, 1)[0];
  if (rawPath.includes('//') || rawPath.includes('\\') || /%(?:2f|5c|00)/i.test(rawPath)) {
    return null;
  }
  let parsed;
  try { parsed = new URL(requestPath, 'http://gateway'); } catch { return null; }
  if (parsed.origin !== 'http://gateway') return null;
  let decoded;
  try { decoded = decodeURIComponent(parsed.pathname); } catch { return null; }
  if (decoded.includes('//') || decoded.includes('\\') || decoded.includes('\0')) {
    return null;
  }
  const trailingSlash = decoded.endsWith('/');
  const segments = [];
  for (const part of decoded.split('/').slice(1)) {
    if (part === '' || part === '.') continue;
    if (part === '..') {
      if (segments.length === 0) return null;
      segments.pop();
    } else {
      segments.push(part);
    }
  }
  if (segments[0] !== 'v1' || segments.length < 2) return null;
  if (segments[1].toLowerCase() === 'gateway') return null;
  const normalized = '/' + segments.map(encodeURIComponent).join('/') + (trailingSlash ? '/' : '');
  return normalized + parsed.search;
}

function originUrl(value, allowLocalHttp = false) {
  const url = new URL(value);
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  if ((url.protocol !== 'https:' && !(allowLocalHttp && local && url.protocol === 'http:'))
    || url.username || url.password || url.pathname !== '/' || url.search || url.hash) {
    throw new Error('Expected HTTPS origin; local HTTP requires explicit loopback opt-in');
  }
  return url;
}

// A relay as the lobby's grants and the game write it: dotted IPv4 without
// leading zeros, and a port.
function relayEndpoint(value) {
  const [, host, port] = /^((?:\d{1,3}\.){3}\d{1,3}):(\d{1,5})$/.exec(value) ?? [];
  if (!host || !host.split('.').every(part => String(Number(part)) === part && Number(part) <= 255)
    || String(Number(port)) !== port || Number(port) < 1 || Number(port) > 65535) return null;
  return { host, port: Number(port) };
}

// A relay the lobby names by hostname (services' lobby/relay-hosts.js): the
// lobby's grants carry the IPv4 address it resolved, so the gateway resolves the
// same name and admits those addresses. The last label holds a letter, so no
// IPv4 address reads as one.
const HOSTNAME = /^(?=.{1,253}:)(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z](?:[a-z0-9-]{0,61}[a-z0-9])?:\d{1,5}$/i;
function relayHostname(value) {
  if (typeof value !== 'string' || !HOSTNAME.test(value)) return null;
  const at = value.lastIndexOf(':');
  const port = value.slice(at + 1);
  if (String(Number(port)) !== port || Number(port) < 1 || Number(port) > 65535) return null;
  return { host: value.slice(0, at).toLowerCase(), port: Number(port) };
}

// Canonical dotted IPv4 suitable for a resolved relay: rejects 0.0.0.0/8,
// multicast (224.0.0.0/4) and reserved/broadcast (240.0.0.0/4).
function resolvedRelayEndpoint(value) {
  const endpoint = relayEndpoint(value);
  if (!endpoint) return null;
  const first = Number(endpoint.host.split('.')[0]);
  return first !== 0 && first < 224 ? endpoint : null;
}

// A relay the lobby names is a public unicast IPv4 address, so whoever can
// add relays there cannot point the gateway into a private network or at a
// loopback service: no private (10/8, 172.16/12, 192.168/16), shared
// (100.64/10), loopback, link-local, IETF protocol (192.0.0/24) or
// benchmarking (198.18/15) address. A local development lobby, over loopback
// HTTP, may name loopback relays.
export function publicRelayEndpoint(value, allowLoopback = false) {
  const endpoint = typeof value === 'string' ? resolvedRelayEndpoint(value) : null;
  if (!endpoint) return null;
  const [a, b, c] = endpoint.host.split('.').map(Number);
  if (a === 127) return allowLoopback ? endpoint : null;
  const internal = a === 10 || (a === 100 && b >= 64 && b < 128) || (a === 169 && b === 254)
    || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 192 && b === 0 && c === 0)
    || (a === 198 && (b === 18 || b === 19));
  return internal ? null : endpoint;
}

// How often listed hostnames are resolved again and the lobby's relays read,
// and how long an address a name no longer resolves to, or the lobby no
// longer names, stays admitted, so a running match on it can still reconnect
// after the relay moves or goes.
export const RELAY_REFRESH_MS = 60 * 1000;
export const RELAY_RETIRED_MS = 2 * 60 * 60 * 1000;
const RELAY_RESOLVE_TIMEOUT_MS = 5 * 1000;

// The gateway's own read of the lobby's relays (services' lobby README,
// "Adding a relay"): it names at most LOBBY_RELAYS_SENT addresses it forwards
// to now, under the key it shares with the lobby and without a player's
// address, and hears every relay the lobby knows.
export const LOBBY_RELAYS_PATH = '/v1/gateway/relays';
const LOBBY_RELAYS_SENT = 64;
const LOBBY_READ_TIMEOUT_MS = 5 * 1000;
const LOBBY_READ_BYTES = 64 * 1024;
// The lobby goes by a read for three minutes, so the gateway names no address
// it stops forwarding to sooner.
export const LOBBY_TRUSTS_MS = 3 * 60 * 1000;
// A failed read is tried again after this, then twice and four and eight
// times as long, before the minute's reads take over: a gateway that just
// started has not yet told the lobby what it forwards to, while the lobby may
// still go by what the process before it said.
export const LOBBY_RETRY_MS = 5 * 1000;
const LOBBY_RETRIES = 4;

// One read: the addresses the lobby names, or null when it gives no answer to go by.
function readLobbyRelays(upstream, lobbyKey, forwarding, reads) {
  return new Promise(resolve => {
    let timer;
    let request;
    const finish = value => {
      if (!reads.has(finish)) return;
      reads.delete(finish);
      clearTimeout(timer);
      request?.destroy();
      resolve(value);
    };
    reads.add(finish);
    const body = Buffer.from(JSON.stringify({ relays: forwarding }));
    const client = upstream.protocol === 'https:' ? https : http;
    request = client.request({
      protocol: upstream.protocol, hostname: upstream.hostname.replace(/^\[|\]$/g, ''), port: upstream.port,
      path: LOBBY_RELAYS_PATH, method: 'POST', headers: {
        'accept': 'application/json', 'content-type': 'application/json', 'content-length': body.length,
        'user-agent': 'VERA20k-wasm-gateway', 'vera-gateway-key': lobbyKey,
      },
    }, response => {
      if (response.statusCode !== 200) { finish(null); return; }
      const chunks = [];
      let bytes = 0;
      response.on('data', chunk => {
        bytes += chunk.length;
        if (bytes > LOBBY_READ_BYTES) finish(null); else chunks.push(chunk);
      });
      response.on('end', () => {
        let named = null;
        try { named = JSON.parse(Buffer.concat(chunks).toString('utf8'))?.relays; } catch { /* no answer */ }
        finish(Array.isArray(named) ? named : null);
      });
      response.on('error', () => finish(null));
      response.on('aborted', () => finish(null));
    });
    timer = setTimeout(() => finish(null), LOBBY_READ_TIMEOUT_MS);
    timer.unref?.();
    request.on('error', () => finish(null));
    request.end(body);
  });
}

// The lobby can run one of the game's relay probes without a browser
// origin. Its short-lived signature authorizes this exact primary route.
// The usual route allowlist, connection and traffic limits still apply.
function lobbyProbe(req, key, now) {
  if (!key || req.headers.origin !== undefined || !req.url.startsWith('/game/primary/')) return false;
  const signed = /^(\d{1,12})\.([0-9a-f]{64})$/.exec(req.headers['vera-relay-probe'] ?? '');
  if (!signed || Math.abs(Math.floor(now / 1000) - Number(signed[1])) > 30) return false;
  const mac = createHmac('sha256', key).update('VERA20k relay probe v1\0' + req.url + '\0' + signed[1]).digest();
  return timingSafeEqual(mac, Buffer.from(signed[2], 'hex'));
}

const loopback = address => /^(::ffff:)?127\./.test(address ?? '') || address === '::1';

// Open items per network, at most `maximum` each; an undefined key is not counted.
function shares(maximum) {
  const counts = new Map();
  return {
    full: key => key !== undefined && (counts.get(key) ?? 0) >= maximum,
    take(key) { if (key !== undefined) counts.set(key, (counts.get(key) ?? 0) + 1); },
    release(key) {
      if (key === undefined) return;
      const left = counts.get(key) - 1;
      if (left > 0) counts.set(key, left); else counts.delete(key);
    },
  };
}

export function createGateway({
  lobby, relays, legacyRelay, origins, allowHttp = false, clientIpHeader, lobbyKey, lanSignal,
  resolve, now = () => Date.now(), refreshMs = RELAY_REFRESH_MS, retryMs = LOBBY_RETRY_MS,
}) {
  const upstream = originUrl(lobby, allowHttp);
  let closing = false;
  // Every site that serves the game: a request is answered under its own origin.
  const allowed = new Set((Array.isArray(origins) ? origins : []).map(origin => {
    try { return originUrl(origin, true).origin; }
    catch { throw new Error(`VERA_WEB_ORIGIN: "${origin}" is not an HTTPS origin`); }
  }));
  if (allowed.size === 0) throw new Error('VERA_WEB_ORIGIN lists every web origin that serves the game');
  const listed = Array.isArray(relays) ? relays : [];
  const endpoints = listed.filter(relay => !relayHostname(relay)).map(relay => [relay, relayEndpoint(relay)]);
  const names = [...new Map(listed.map(relayHostname).filter(Boolean).map(name => [`${name.host}:${name.port}`, name])).values()];
  if (listed.length === 0 || endpoints.some(([, endpoint]) => !endpoint)) {
    throw new Error('VERA_RELAYS lists every relay the lobby grants as IPv4:port or hostname:port');
  }
  // Each game route names its channel and relay: /game/primary/203.0.113.1:5000.
  const routes = new Map();
  for (const [relay, endpoint] of endpoints) {
    for (const channel of ['primary', 'alternate']) routes.set(`/game/${channel}/${relay}`, endpoint);
  }
  if (lobbyKey !== undefined && !(typeof lobbyKey === 'string' && lobbyKey.length >= 32)) {
    throw new Error('VERA_GATEWAY_KEY needs at least 32 characters');
  }
  // A listed hostname admits the addresses it resolves to now, and for
  // RELAY_RETIRED_MS those it resolved to before: "ip:port" -> admitted until.
  // With the lobby's key, so do the relays the lobby names, under LOBBY, which
  // no hostname:port can be. A failed lookup or read keeps every address
  // admitted as it was. Overlapping refreshes share one in-flight pass so slow
  // lookups cannot clobber newer ones.
  const resolved = new Map();
  const LOBBY = 'lobby';
  const current = new Map(names.map(name => [`${name.host}:${name.port}`, new Set()]));
  if (lobbyKey) current.set(LOBBY, new Set());
  let ownResolver = null;
  let pendingRefresh = null;
  const lookup = host => (resolve ? resolve(host) : ownResolver.resolve4(host));
  const admit = (name, found) => {
    const retiredUntil = now() + RELAY_RETIRED_MS;
    for (const address of current.get(name)) if (!found.has(address)) resolved.set(address, retiredUntil);
    for (const address of found) resolved.set(address, Infinity);
    current.set(name, found);
  };
  // What the gateway forwards to, as it tells the lobby: the listed addresses,
  // then those admitted without end, then the retired ones it keeps for at
  // least LOBBY_TRUSTS_MS more.
  const forwarding = () => {
    const at = now();
    const admitted = [...resolved].filter(([, until]) => until - at >= LOBBY_TRUSTS_MS).sort(([, a], [, b]) => b - a);
    return [...new Set([...endpoints.map(([relay]) => relay), ...admitted.map(([address]) => address)])]
      .slice(0, LOBBY_RELAYS_SENT);
  };
  const lobbyReads = new Set();
  const localLobby = upstream.protocol === 'http:';
  let retries = 0;
  let retryTimer = null;
  function refreshRelays() {
    if (pendingRefresh) return pendingRefresh;
    pendingRefresh = (async () => {
      await Promise.all(names.map(async ({ host, port }) => {
        let addresses;
        try { addresses = await lookup(host); } catch { return; }
        const found = new Set((Array.isArray(addresses) ? addresses : [])
          .map(ip => `${ip}:${port}`).filter(address => resolvedRelayEndpoint(address)));
        if (found.size === 0) return;
        admit(`${host}:${port}`, found);
      }));
      // The lobby gives a browser player an added relay only once this gateway
      // has named it, so a read that admits an address is told back at once.
      for (let read = 0; lobbyKey && !closing && read < 2; read++) {
        const before = forwarding();
        const named = await readLobbyRelays(upstream, lobbyKey, before, lobbyReads);
        if (closing) break;
        if (!named) {
          if (retries < LOBBY_RETRIES && !retryTimer) {
            retryTimer = setTimeout(() => { retryTimer = null; refreshRelays(); }, retryMs * 2 ** retries++);
            retryTimer.unref?.();
          }
          break;
        }
        retries = 0;
        const found = new Set(named.filter(address => publicRelayEndpoint(address, localLobby)));
        admit(LOBBY, found);
        if ([...found].every(address => before.includes(address))) break;
      }
      // An address another name still resolves to stays admitted without end.
      for (const found of current.values()) for (const address of found) resolved.set(address, Infinity);
      const at = now();
      for (const [address, until] of resolved) if (until <= at) resolved.delete(address);
    })().finally(() => { pendingRefresh = null; });
    return pendingRefresh;
  }
  const routeOf = path => {
    const fixed = routes.get(path);
    if (fixed) return fixed;
    const [, address] = /^\/game\/(?:primary|alternate)\/([^/]+)$/.exec(path) ?? [];
    return address && resolved.get(address) > now() ? relayEndpoint(address) : undefined;
  };
  // A browser bundle from before relay paths opens /game/<channel> alone. While
  // such pages may still be open, an operator names the one relay they reach.
  if (legacyRelay !== undefined) {
    const endpoint = endpoints.find(([relay]) => relay === legacyRelay)?.[1];
    if (!endpoint) throw new Error('VERA_LEGACY_RELAY must be one of VERA_RELAYS (IPv4:port)');
    for (const channel of ['primary', 'alternate']) routes.set(`/game/${channel}`, endpoint);
  }
  const exchanges = new Set();
  const closeSockets = new Map();
  const networkSockets = shares(LIMITS.networkConnections);
  const networkExchanges = shares(LIMITS.networkRequests);
  // A share keys on the IPv6 /48, as the lobby's do. Null when the configured
  // proxy header is missing; undefined, and not counted, for a loopback peer
  // without one: a local proxy or test.
  const networkOf = req => (!clientIpHeader && loopback(req.socket.remoteAddress)
    ? undefined : groupKey(clientAddress(req, clientIpHeader), 3));
  // Combined incoming and outgoing datagrams of every game WebSocket.
  const packets = fairBudget(LIMITS.totalPacketsPerSecond, LIMITS.packetsPerSecond);
  const controls = fairBudget(LIMITS.totalControlFramesPerSecond, LIMITS.controlFramesPerSecond);
  const handshakes = rateLimit(512);
  const signaling = lanSignal
    ? createSignaling({ origins: allowed, clientIpHeader, iceServers: lanSignal.iceServers }) : null;
  const server = http.createServer({ maxHeaderSize: 16384 }, (req, res) => {
    if (closing) { res.writeHead(503).end(); return; }
    const origin = req.headers.origin;
    if (origin && !allowed.has(origin)) { res.writeHead(403).end(); return; }
    if (origin) {
      res.setHeader('Access-Control-Allow-Origin', origin);
      res.setHeader('Vary', 'Origin');
    }
    const requestPath = req.url ?? '';
    // The gateway's own read of the relays is no player's, as the lobby reads its path.
    const forwardPath = normalizeLobbyPath(requestPath);
    if (forwardPath === null) { res.writeHead(404).end(); return; }
    if (req.method === 'OPTIONS') {
      const headers = (req.headers['access-control-request-headers'] ?? '')
        .split(',').map(header => header.trim().toLowerCase()).filter(Boolean);
      if (!origin
        || !['GET', 'POST'].includes(req.headers['access-control-request-method'])
        || headers.some(header => !FORWARDED_HEADERS.includes(header))) {
        res.writeHead(403).end(); return;
      }
      res.writeHead(204, {
        'Access-Control-Allow-Methods': 'GET, POST',
        'Access-Control-Allow-Headers': FORWARDED_HEADERS.join(', '),
        'Access-Control-Max-Age': '600',
        'Vary': 'Origin, Access-Control-Request-Method, Access-Control-Request-Headers',
      }).end();
      return;
    }
    if (!['GET', 'POST'].includes(req.method)) { res.writeHead(405).end(); return; }
    const network = networkOf(req);
    if (network === null) { res.writeHead(403).end(); return; }
    if (exchanges.size >= LIMITS.httpRequests || networkExchanges.full(network)) {
      res.writeHead(503).end(); return;
    }
    let outgoing;
    let incoming;
    let ended = false;
    const chunks = [];
    let bytes = 0;
    const cleanup = () => {
      if (ended) return;
      ended = true;
      exchanges.delete(cleanup);
      networkExchanges.release(network);
      clearTimeout(deadline);
      incoming?.destroy();
      outgoing?.destroy();
    };
    const fail = status => {
      cleanup();
      if (res.headersSent) res.destroy();
      else res.writeHead(status, { 'Connection': 'close' }).end();
    };
    // Absolute deadline also bounds a body that trickles bytes indefinitely.
    const deadline = setTimeout(() => fail(504), 12000);
    deadline.unref();
    exchanges.add(cleanup);
    networkExchanges.take(network);
    res.on('close', cleanup);
    req.on('error', cleanup);
    req.on('aborted', cleanup);
    req.on('data', chunk => {
      if (ended) return;
      bytes += chunk.length;
      if (bytes > LIMITS.requestBytes) fail(413);
      else chunks.push(chunk);
    });
    req.on('end', () => {
      if (ended) return;
      const headers = { 'accept': 'application/json', 'user-agent': 'VERA20k-wasm-gateway' };
      for (const name of FORWARDED_HEADERS) {
        if (req.headers[name]) headers[name] = req.headers[name];
      }
      // The lobby keys its limits on this player's address
      // (docs/en/lobby-protocol.md, Vera-Client-Address).
      const address = lobbyKey && clientAddress(req, clientIpHeader);
      if (address) {
        headers['vera-gateway-key'] = lobbyKey;
        headers['vera-client-address'] = address;
      }
      const client = upstream.protocol === 'https:' ? https : http;
      // Fixed authority; the request contributes only the validated, normalized /v1/ path.
      // Node's request API does not follow redirects or rewrite JSON bodies.
      outgoing = client.request({
        protocol: upstream.protocol, hostname: upstream.hostname.replace(/^\[|\]$/g, ''),
        port: upstream.port, path: forwardPath, method: req.method, headers,
      }, response => {
        if (ended) { response.destroy(); return; }
        incoming = response;
        res.writeHead(response.statusCode, {
          'content-type': response.headers['content-type'] ?? 'application/json',
          'cache-control': 'no-store',
        });
        let received = 0;
        response.on('data', chunk => {
          if (ended) return;
          received += chunk.length;
          if (received > LIMITS.responseBytes) { fail(502); return; }
          if (!res.write(chunk)) response.pause();
        });
        res.on('drain', () => response.resume());
        response.on('end', () => res.end());
        response.on('error', () => fail(502));
        response.on('aborted', () => fail(502));
      });
      outgoing.on('error', () => { if (!ended) fail(502); });
      outgoing.end(Buffer.concat(chunks));
    });
  });
  server.headersTimeout = 15000;
  server.requestTimeout = 15000;
  server.maxConnections = LIMITS.connections + LIMITS.httpRequests;
  const wss = new WebSocketServer({
    noServer: true, maxPayload: LIMITS.datagram, perMessageDeflate: false, autoPong: false,
    maxFragments: 128, maxBufferedChunks: 128, closeTimeout: 1000,
  });
  server.on('upgrade', (req, socket, head) => {
    let url;
    try { url = new URL(req.url ?? '/', 'http://gateway'); }
    catch {
      socket.end('HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n');
      return;
    }
    if (signaling && !closing && url.pathname === '/lan/signal') {
      signaling.upgrade(req, socket, head, url);
      return;
    }
    const relay = routeOf(req.url);
    const network = networkOf(req);
    // Only an admissible upgrade spends the gateway's handshake budget.
    if (closing || !relay || network === null
      || (!allowed.has(req.headers.origin) && !lobbyProbe(req, lobbyKey, now()))
      || networkSockets.full(network) || closeSockets.size >= LIMITS.connections || !handshakes()) {
      socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n');
      return;
    }
    wss.handleUpgrade(req, socket, head, ws => wss.emit('connection', ws, relay, network));
  });
  wss.on('connection', (ws, relay, network) => {
    const udp = dgram.createSocket('udp4');
    const traffic = packets.join();
    const controlTraffic = controls.join();
    const pending = [];
    let pendingBytes = 0;
    let ready = false;
    let sending = false;
    let closed = false;
    let alive = true;
    const finish = () => {
      if (closed) return;
      closed = true;
      closeSockets.delete(ws);
      networkSockets.release(network);
      traffic.leave();
      controlTraffic.leave();
      clearInterval(heartbeat);
      pending.length = 0;
      pendingBytes = 0;
      try { udp.close(); } catch (error) {
        // A failed bind may already have released its handle.
        if (error.code !== 'ERR_SOCKET_DGRAM_NOT_RUNNING') throw error;
      }
      ws.terminate();
    };
    const canQueueControl = bytes => {
      if (closed) return false;
      // bufferedAmount includes framing; reserve the largest unmasked header.
      if (ws.readyState !== WebSocket.OPEN || ws.bufferedAmount + bytes + 10 > LIMITS.wsQueueBytes) {
        finish();
        return false;
      }
      return true;
    };
    const controlWritten = error => { if (error) finish(); };
    // The gateway's own Ping, one per 30 seconds, is not charged to the shared
    // control budget, so connections spending it cannot close a quiet player.
    const heartbeat = setInterval(() => {
      if (!alive || !ready || !canQueueControl(0)) { finish(); return; }
      alive = false;
      ws.ping(undefined, false, controlWritten);
    }, 30000);
    heartbeat.unref();
    closeSockets.set(ws, finish);
    networkSockets.take(network);
    // Reply explicitly: ws automatic Pong otherwise runs before the ping listener.
    // Pongs have their own fair rate budget, separate from game datagrams.
    ws.on('ping', data => {
      if (closed) return;
      if (!controlTraffic.take()) { finish(); return; }
      if (canQueueControl(data.length)) ws.pong(data, false, controlWritten);
    });
    ws.on('pong', () => { alive = true; });
    ws.on('close', finish);
    ws.on('error', finish);
    udp.on('error', finish);
    const flush = () => {
      if (closed || !ready || sending || pending.length === 0) return;
      sending = true;
      const data = pending[0];
      udp.send(data, error => {
        if (closed) return;
        sending = false;
        if (error) { finish(); return; }
        pending.shift();
        pendingBytes -= data.length;
        flush();
      });
    };
    udp.connect(relay.port, relay.host, () => { ready = true; flush(); });
    ws.on('message', (data, binary) => {
      if (closed) return;
      if (!binary || !data.length || data.length > LIMITS.datagram) { finish(); return; }
      // Over budget or behind a full queue the datagram is lost, as UDP would
      // lose it; the game protocol, not the transport, decides recovery.
      if (!traffic.take() || pending.length >= LIMITS.udpQueuePackets
        || pendingBytes + data.length > LIMITS.udpQueueBytes) return;
      pending.push(data);
      pendingBytes += data.length;
      flush();
    });
    udp.on('message', data => {
      if (closed) return;
      if (!data.length || data.length > LIMITS.datagram || ws.readyState !== WebSocket.OPEN) {
        finish(); return;
      }
      if (!traffic.take() || ws.bufferedAmount + data.length > LIMITS.wsQueueBytes) return;
      ws.send(data, { binary: true }, error => { if (error) finish(); });
    });
  });
  // Resolution and reads start only once every option is valid, so a refused
  // configuration leaves no timer, resolver or request behind.
  if (names.length && !resolve) {
    ownResolver = new dns.promises.Resolver({ timeout: RELAY_RESOLVE_TIMEOUT_MS, tries: 2 });
  }
  const refreshes = names.length > 0 || Boolean(lobbyKey);
  const refreshing = refreshes ? refreshRelays() : Promise.resolve();
  const refreshTimer = refreshes ? setInterval(refreshRelays, refreshMs) : null;
  refreshTimer?.unref?.();
  return {
    server,
    // Settles once the first resolution of the listed hostnames, and the first
    // read of the lobby's relays, do.
    ready: refreshing,
    refreshRelays,
    async close() {
      closing = true;
      if (refreshTimer) clearInterval(refreshTimer);
      clearTimeout(retryTimer);
      ownResolver?.cancel();
      for (const finish of lobbyReads) finish(null);
      for (const finish of closeSockets.values()) finish();
      for (const cleanup of exchanges) cleanup();
      signaling?.close();
      wss.close();
      await new Promise(resolve => { server.close(resolve); server.closeAllConnections(); });
    },
  };
}

export function gatewayOptionsFromEnv(env) {
  return {
    lobby: env.VERA_LOBBY_URL ?? 'https://lobby.vera20k.org',
    relays: (env.VERA_RELAYS ?? '').split(',').map(relay => relay.trim()).filter(Boolean),
    legacyRelay: env.VERA_LEGACY_RELAY?.trim() || undefined,
    origins: (env.VERA_WEB_ORIGIN ?? '').split(',').map(origin => origin.trim()).filter(Boolean),
    allowHttp: env.VERA_ALLOW_LOCAL_HTTP === '1',
    clientIpHeader: env.VERA_CLIENT_IP_HEADER?.toLowerCase() || undefined,
    lobbyKey: env.VERA_GATEWAY_KEY || undefined,
    lanSignal: env.VERA_LAN_SIGNAL === '1'
      ? { iceServers: iceServersFromEnv(env.VERA_LAN_STUN) } : undefined,
  };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const gateway = createGateway(gatewayOptionsFromEnv(process.env));
  gateway.server.listen(Number(process.env.PORT ?? 8788), process.env.HOST ?? '127.0.0.1');
  process.once('SIGTERM', () => gateway.close());
  process.once('SIGINT', () => gateway.close());
}
