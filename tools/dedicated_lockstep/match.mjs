// SPDX-License-Identifier: GPL-3.0-only
// A single dedicated match's admission service. The native Rust relay owns
// the clock, command ordering, journal and read-only UDP watch subscriptions.
// No simulation, renderer or command sequencer is implemented here.
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { base64url, relayGrant, watchGrant } from '../spawn/relay_grant.mjs';

const speeds = new Map(JSON.parse(readFileSync(new URL('../../tests/fixtures/lobby/game_contract.json', import.meta.url)))
  .game_speeds.map(({ game_speed, tick_hz }) => [game_speed, tick_hz]));
const MAX_MAP = 16 * 1024 * 1024;
const MAX_BODY = 64 * 1024;
const MAX_EVENTS = 4096;
const MAX_REQUESTS = 4096;
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const token = () => base64url(randomBytes(32));
const nowSeconds = () => Math.floor(Date.now() / 1000);

export function validateSetup({ players, ai, watchers, speed, seed, credits, map, seats }) {
  if (![players, ai, watchers, speed, seed, credits].every(Number.isSafeInteger)
      || players < 1 || ai < 0 || players + ai < 2 || players + ai > 8
      || watchers < 1 || watchers > 16 || !speeds.has(speed)
      || seed < 0 || seed > 0xffffffff || credits < 1000 || credits > 100000
      || !Buffer.isBuffer(map) || !map.length || map.length > MAX_MAP) {
    throw new Error('Invalid match: 1–8 humans, 2–8 total seats, 1–16 watchers, selectable speed, valid seed/credits, and a map <=16 MiB');
  }
  configuredSeats({ players, ai, seats });
}

// The administrator configures shared source rows, never client-relative
// MultiN slots. Omitted starts are native Auto; the engine validates the
// authored map's actual waypoints. Shared starts are deliberately out of scope.
export function configuredSeats({ players, ai, seats }) {
  const count = players + ai;
  if (seats !== undefined && (!Array.isArray(seats) || seats.length !== count)) {
    throw new Error('Expected one seat per human followed by one per AI');
  }
  const names = new Set(), colors = new Set(), starts = new Set();
  const range = (value, low, high) => Number.isSafeInteger(value) && value >= low && value <= high;
  const roster = Array.from({ length: count }, (_, index) => {
    const input = seats === undefined ? {} : seats[index];
    const human = index < players;
    if (!input || typeof input !== 'object' || Array.isArray(input)
        || Object.keys(input).some(key => !['name', 'country', 'color', 'start', 'team', 'difficulty'].includes(key))
        || (human && input.difficulty !== undefined) || (!human && input.name !== undefined)) {
      throw new Error('Invalid seat options');
    }
    const name = human ? input.name ?? `Player${index + 1}` : null;
    const country = input.country ?? index % 2;
    const color = input.color ?? index;
    const start = input.start ?? null;
    const team = input.team ?? null;
    const difficulty = human ? null : input.difficulty ?? 2;
    if ((human && (typeof name !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9_. -]{0,23}$/.test(name)
          || name !== name.trim() || names.has(name.toLowerCase())))
        || !range(country, 0, 9) || !range(color, 0, 7) || colors.has(color)
        || (start !== null && (!range(start, 0, 29) || starts.has(start)))
        || (team !== null && !range(team, 0, 29))
        || (!human && !range(difficulty, 0, 3))) throw new Error('Invalid or duplicate seat assignment');
    if (human) names.add(name.toLowerCase());
    colors.add(color);
    if (start !== null) starts.add(start);
    return { name, country, color, start, team, difficulty };
  });
  if (roster[0].team !== null && roster.every(seat => seat.team === roster[0].team)) {
    throw new Error('Every house is on one team');
  }
  return roster;
}

// This is the existing documented -SPAWN contract, not a second gameplay
// implementation. Every file carries the same source order, seed, map hash,
// AI houses and game speed; only the local view and capability differ.
function spawnIni(setup, source, grant, identity, origin, mapHash) {
  const { players, ai, speed, seed, credits } = setup;
  // Spawn reads signed decimal i32 and then casts the bits back to u32.
  const signedSeed = seed | 0;
  const { seats } = setup;
  const name = index => seats[index].name;
  const side = index => seats[index].country;
  const color = index => seats[index].color;
  const localRows = [source, ...Array.from({ length: players }, (_, index) => index).filter(index => index !== source),
    ...Array.from({ length: ai }, (_, index) => players + index)];
  let text = `[Settings]\nName=${name(source)}\nSide=${side(source)}\nColor=${color(source)}\n`
    + `PlayerCount=${players}\nSourceIndex=${source}\nSeed=${signedSeed}\nGameSpeed=${speed}\n`
    + `Scenario=spawnmap.ini\nExpectedMapDigest=${mapHash}\nSpecialHouseIsAlly=No\nCredits=${credits}\n`
    + (ai ? `AIPlayers=${ai}\n` : '');
  let localIndex = 0;
  for (let index = 0; index < players; index++) {
    if (index === source) continue;
    text += `[Other${++localIndex}]\nName=${name(index)}\nSide=${side(index)}\nColor=${color(index)}\nSourceIndex=${index}\n`;
  }
  if (ai) {
    const rows = Array.from({ length: ai }, (_, index) => players + index);
    text += '[HouseHandicaps]\n' + rows.map(index => `Multi${index + 1}=${seats[index].difficulty}\n`).join('')
      + '[HouseCountries]\n' + rows.map(index => `Multi${index + 1}=${side(index)}\n`).join('')
      + '[HouseColors]\n' + rows.map(index => `Multi${index + 1}=${color(index)}\n`).join('');
  }
  for (const [section, field] of [['SpawnLocations', 'start'], ['HouseTeams', 'team']]) {
    const entries = localRows.flatMap((row, house) => seats[row][field] === null
      ? [] : [`Multi${house + 1}=${seats[row][field]}\n`]);
    if (entries.length) text += `[${section}]\n` + entries.join('');
  }
  return text + `[Relay]\nAddress=${grant.address}\nMatchId=${identity.matchId}\nPlayerId=${identity.id}\n`
    + `Ticket=${grant.ticket}\nPacketKey=${grant.packet_key}\nPayloadKey=${grant.payload_key}\n`
    + `OrderingCertificate=${grant.ordering_certificate}\nServiceUrl=${origin}\nToken=${identity.token}\nAdmissionTimeout=${identity.role === 'watch' ? 180 : 30}\n`;
}

function cursor(value) {
  const n = typeof value === 'string' && /^\d+$/.test(value) ? Number(value) : value;
  if (!Number.isSafeInteger(n) || n < 0 || n >= Number.MAX_SAFE_INTEGER) throw new Error('invalid cursor');
  return n;
}

async function readBody(req) {
  const chunks = [];
  let length = 0;
  for await (const chunk of req) {
    length += chunk.length;
    if (length > MAX_BODY) throw new Error('request too large');
    chunks.push(chunk);
  }
  const value = JSON.parse(Buffer.concat(chunks).toString('utf8'));
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('invalid command');
  return value;
}

export function createMatch(setup, { key, relayAddress, origin, now = nowSeconds, relayStatus = () => null, canLaunch = () => true }) {
  validateSetup(setup);
  // Make the match immutable, including the authored map supplied by the owner.
  setup = { ...setup, map: Buffer.from(setup.map), seats: configuredSeats(setup) };
  const matchId = randomUUID();
  const payloadKey = token();
  const mapHash = sha256(setup.map);
  const created = now();
  const ordering = {
    sources_mask: 2 ** setup.players - 1,
    tick_hz: speeds.get(setup.speed),
    // The relay advances at the nominated rate. Do not globally slow down
    // merely because a receiver is behind. Solo versus AI still uses relay.
    pacing: 'off', alone: setup.players === 1,
  };
  const people = Array.from({ length: setup.players }, (_, source) => ({
    role: 'player', source, id: randomUUID(), matchId, invite: token(),
    ready: false, pings: null, finished: false, events: [], requests: new Map(),
  }));
  const observers = Array.from({ length: setup.watchers }, (_, index) => ({
    role: 'watch', index, id: randomUUID(), matchId, invite: token(),
  }));
  // Invitations are for the launcher only. An in-game bearer cannot rejoin
  // or be used to fetch another profile. Retire it when replacing a client.
  const invitations = new Map([...people, ...observers].map(p => [p.invite, p]));
  const sessions = new Map();
  function openSession(p) {
    sessions.delete(p.token);
    p.token = token();
    sessions.set(p.token, p);
  }
  // Freeze ONE shared certificate, including its original expiration, not a
  // different certificate every ticket renewal. Individual tickets expire.
  const certificate = relayGrant(key, relayAddress, matchId, 0, created,
    people[0].id, 1, payloadKey, 300, ordering).ordering_certificate;
  // Bootstrap for 120 seconds, then 300 on timing confirmation. The relay
  // requires a strictly later expiry for every distinct replacement ticket.
  // Return the identical grant for retries in the same second.
  function grantFor(p, lifetime = 300) {
    const issued = now();
    if (p.lastGrant?.expires === issued + lifetime) return p.lastGrant.grant;
    const grant = p.role === 'watch'
      ? watchGrant(key, relayAddress, matchId, issued, p.id, payloadKey, lifetime, certificate)
      : { ...relayGrant(key, relayAddress, matchId, p.source, issued, p.id, 1, payloadKey, lifetime, ordering),
          ordering_certificate: certificate };
    p.lastGrant = { expires: issued + lifetime, grant };
    return grant;
  }
  const ended = () => people.every(p => p.finished);
  const alive = () => now() < created + 86400;
  const emit = (p, kind, payload) => {
    if (p.events.length >= MAX_EVENTS) throw new Error('match event capacity exhausted');
    p.events.push({ sequence: p.events.length + 1, kind, payload });
  };
  const batch = (p, after) => {
    const events = p.events.slice(Math.min(after, p.events.length), after + 128);
    return { events, cursor: events.at(-1)?.sequence ?? Math.min(after, p.events.length) };
  };
  let startConfirmed = false;
  let timingConfirmed = false;
  let resumePings = null;
  function validPings(p, value) {
    return Array.isArray(value) && value.length === people.length - 1
      && new Set(value.map(item => item?.source_index)).size === value.length
      && value.every(item => item && Number.isSafeInteger(item.source_index)
        && item.source_index !== p.source && item.source_index >= 0 && item.source_index < people.length
        && Number.isSafeInteger(item.round_trip_ms) && item.round_trip_ms >= 0
        && item.round_trip_ms <= 0x7fffffff);
  }
  function command(p, value) {
    const { operation, payload = {}, request_id } = value;
    const after = cursor(value.after ?? 0);
    if (after > p.events.length) return [400, { code: 'invalid_cursor' }];
    if (typeof request_id !== 'string' || !request_id || request_id.length > 128
        || !payload || typeof payload !== 'object' || Array.isArray(payload)) {
      return [400, { code: 'invalid_command' }];
    }
    if (operation !== 'leave' && payload.match_id !== matchId) return [409, { code: 'unknown_match' }];
    // Retain only a fixed-size digest for idempotent retries; do not keep
    // up to MAX_BODY bytes per request in a long-lived match.
    const fingerprint = sha256(JSON.stringify([operation, payload]));
    const prior = p.requests.get(request_id);
    if (prior !== undefined) {
      return prior === fingerprint ? [200, batch(p, after)] : [409, { code: 'request_conflict' }];
    }
    if (p.requests.size >= MAX_REQUESTS) return [429, { code: 'request_limit' }];
    if (p.finished && !['finish', 'leave'].includes(operation)) return [409, { code: 'unknown_match' }];
    switch (operation) {
      case 'relay_ready':
        p.ready = true;
        if (!startConfirmed && people.every(other => other.ready)) {
          startConfirmed = true;
          for (const other of people) emit(other, 'start_confirmed', { match_id: matchId });
        }
        break;
      case 'latency_ready':
        if (!p.ready || !startConfirmed || !validPings(p, payload.pings)) return [400, { code: 'invalid_pings' }];
        if (!timingConfirmed) p.pings = payload.pings;
        if (!timingConfirmed && people.every(other => other.pings !== null)) {
          timingConfirmed = true;
          const pings = people.map(() => 0);
          for (const other of people) for (const peer of other.pings)
            pings[peer.source_index] = Math.max(pings[peer.source_index], peer.round_trip_ms);
          resumePings = pings;
          for (const other of people) emit(other, 'timing_confirmed', { match_id: matchId, pings, relay: grantFor(other) });
        }
        break;
      case 'renew_relay':
        if (!timingConfirmed || !canLaunch()) return [409, { code: 'unknown_match' }];
        emit(p, 'relay_renewed', { match_id: matchId, relay: grantFor(p) });
        break;
      case 'finish':
      case 'leave':
        p.finished = true;
        break;
      default:
        return [400, { code: 'unknown_operation' }];
    }
    p.requests.set(request_id, fingerprint);
    return [200, batch(p, after)];
  }

  const server = createServer({ requestTimeout: 10000, headersTimeout: 5000 }, async (req, res) => {
    const json = (status, value) => {
      res.writeHead(status, { 'content-type': 'application/json', 'cache-control': 'no-store' });
      res.end(JSON.stringify(status >= 400 && value.code ? { error: { code: value.code, message: value.code } } : value));
    };
    try {
      const url = new URL(req.url, 'http://localhost');
      const bearer = /^Bearer ([A-Za-z0-9_-]+)$/.exec(req.headers.authorization ?? '')?.[1];
      const p = (url.pathname.startsWith('/v1/dedicated/') ? invitations : sessions).get(bearer);
      if (!p) return json(401, { code: 'unauthorized' });
      if (!alive()) return json(409, { code: 'unknown_match' });
      if (req.method === 'GET' && url.pathname === '/v1/dedicated/launch') {
        // A join file is issued fresh, so it can be used hours after hosting.
        // There is deliberately no player takeover in this prototype.
        if (!canLaunch() || ended() || (p.role === 'player' && (p.ready || p.finished)))
          return json(409, { code: 'already_started_or_finished' });
        const grant = grantFor(p, p.role === 'watch' ? 300 : 120);
        openSession(p);
        return json(200, { match_id: matchId, role: p.role, map_sha256: mapHash,
          spawn_ini: spawnIni(setup, p.role === 'watch' ? 0 : p.source, grant, p, origin, mapHash) });
      }
      if (req.method === 'GET' && url.pathname === '/v1/dedicated/rejoin') {
        if (p.role !== 'player') return json(403, { code: 'forbidden' });
        // Active includes healthy players. A replacement needs a recent
        // native silence report for this exact seat, including during pause.
        const status = relayStatus();
        const bit = 1 << p.source;
        if (!canLaunch() || p.finished || !resumePings || !status || !['running', 'paused'].includes(status.phase)
            || !(status.active & status.silent & bit) || now() < (p.rejoinUntil ?? 0))
          return json(409, { code: 'rejoin_unavailable' });
        // Reserve the seat while its replacement starts and telemetry catches up.
        p.rejoinUntil = now() + 30;
        openSession(p);
        const spawn = spawnIni(setup, p.source, grantFor(p), p, origin, mapHash);
        return json(200, { match_id: matchId, role: p.role, map_sha256: mapHash,
          spawn_ini: spawn + `ResumePings=${resumePings.join(',')}\nResumeCursor=${p.events.length}\n` });
      }
      if (req.method === 'GET' && url.pathname === '/v1/dedicated/map') {
        res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': setup.map.length, 'cache-control': 'no-store' });
        return res.end(setup.map);
      }
      if (p.role === 'watch') {
        if (req.method !== 'GET' || url.pathname !== '/v1/events') return json(403, { code: 'forbidden' });
        if (ended()) return json(409, { code: 'unknown_match' });
        const sequence = cursor(url.searchParams.get('after') ?? '0') + 1;
        return json(200, { cursor: sequence, events: [{ sequence, kind: 'watch_renewed',
          payload: { match_id: matchId, relay: grantFor(p) } }] });
      }
      if (req.method === 'GET' && url.pathname === '/v1/events') {
        const after = cursor(url.searchParams.get('after') ?? '0');
        if (after > p.events.length) return json(400, { code: 'invalid_cursor' });
        return json(200, batch(p, after));
      }
      if (req.method === 'GET' && url.pathname === '/v1/match/resume') {
        if (!timingConfirmed || !canLaunch() || p.finished || url.searchParams.get('match_id') !== matchId)
          return json(409, { code: 'unknown_match' });
        return json(200, { match_id: matchId, cursor: p.events.length, relay: grantFor(p) });
      }
      if (req.method === 'POST' && url.pathname === '/v1/commands') {
        const body = await readBody(req);
        if (sessions.get(bearer) !== p) return json(401, { code: 'unauthorized' });
        const [status, response] = command(p, body);
        return json(status, response);
      }
      return json(404, { code: 'not_found' });
    } catch {
      if (!res.headersSent && !res.destroyed) json(400, { code: 'invalid_request' });
      else res.destroy();
    }
  });
  const invites = [...people, ...observers].map(p => ({
    filename: p.role === 'watch' ? `watch-${p.index + 1}.json` : `player-${p.source + 1}.json`,
    value: { role: p.role, match_id: matchId, origin, token: p.invite },
  }));
  return { server, invites, matchId, mapHash };
}
