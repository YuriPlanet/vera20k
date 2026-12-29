// SPDX-License-Identifier: GPL-3.0-only
// Private loopback HTTP adapter, separated from CLI startup for contract tests.
import { createServer } from 'node:http';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { parseSafeJson } from './backend.mjs';
import { ViewStream, ViewStreamV2 } from './view.mjs';

const key = value => typeof value === 'string' && /^[A-Za-z0-9_.:-]{1,128}$/.test(value);
const positiveU64 = value => typeof value === 'string' && /^[1-9]\d{0,19}$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;
const canonicalU64 = value => value === '0' || positiveU64(value);
const safeTick = value => typeof value === 'string' && /^(0|[1-9]\d{0,15})$/.test(value) && BigInt(value) <= 0x1fffffffffffffn;
const safeLabel = value => typeof value === 'string' && value.length > 0 && value.length <= 128 && !/[\u0000-\u001f\u007f]/.test(value);
const ORDER_KEYS = {
  deploy: ['action', 'unit'],
  move: ['action', 'unit', 'x', 'y'],
  attack: ['action', 'target', 'unit'],
  stop: ['action', 'unit'],
  build: ['action', 'type_name'],
  place: ['action', 'type_name', 'x', 'y'],
  place_held: ['action', 'product', 'type_name', 'x', 'y'],
  place_mobile: ['action', 'category'],
};
const PRODUCTION_CATEGORIES = new Set(['Building', 'Defense', 'Infantry', 'Vehicle', 'Aircraft', 'Ship']);

function canonicalValue(value) {
  if (Array.isArray(value)) return value.map(canonicalValue);
  if (value && typeof value === 'object') {
    const out = {};
    for (const name of Object.keys(value).sort()) out[name] = canonicalValue(value[name]);
    return out;
  }
  return value;
}
function validateOrder(order) {
  if (!order || typeof order !== 'object' || Array.isArray(order) || !Object.hasOwn(ORDER_KEYS, order.action)) {
    throw new Error('invalid or unsupported order payload');
  }
  const expected = ORDER_KEYS[order.action];
  if (Object.keys(order).sort().join(',') !== expected.join(',')) throw new Error('invalid order payload fields');
  const id = field => { if (!positiveU64(order[field])) throw new Error('invalid order actor identity'); };
  const cell = field => { if (!Number.isInteger(order[field]) || order[field] < 0 || order[field] > 65535) throw new Error('invalid order cell'); };
  const typeName = () => { if (!safeLabel(order.type_name)) throw new Error('invalid order type identity'); };
  switch (order.action) {
    case 'deploy': case 'stop': id('unit'); break;
    case 'move': id('unit'); cell('x'); cell('y'); break;
    case 'attack': id('unit'); id('target'); break;
    case 'build': typeName(); break;
    case 'place': typeName(); cell('x'); cell('y'); break;
    case 'place_held': typeName(); id('product'); cell('x'); cell('y'); break;
    case 'place_mobile':
      if (!PRODUCTION_CATEGORIES.has(order.category) || ['Building', 'Defense'].includes(order.category)) {
        throw new Error('invalid place_mobile category');
      }
      break;
  }
  return order;
}
function validateAdmission(request) {
  if (!request || typeof request !== 'object' || Array.isArray(request)) throw new Error('invalid admission request');
  const keys = Object.keys(request).sort().join(',');
  if (keys !== 'client_order_id,observed_tick,order' && keys !== 'client_order_id,observed_tick,order,trace') {
    throw new Error('invalid admission request fields');
  }
  if (!positiveU64(request.client_order_id)) throw new Error('invalid client order identity');
  if (!safeTick(request.observed_tick)) throw new Error('invalid observed tick');
  validateOrder(request.order);
  return request;
}

function tracedDeploy(request, session) {
  const trace = request.trace;
  if (!key(session) || !trace || typeof trace !== 'object' || Array.isArray(trace) ||
      Object.keys(trace).sort().join(',') !== 'actor_id,client_order_id,evidence_mode,session_id,trace_id' ||
      trace.session_id !== session || !key(trace.trace_id) ||
      !['native_gui', 'fixture', 'protocol'].includes(trace.evidence_mode) ||
      !positiveU64(trace.actor_id) || !positiveU64(trace.client_order_id) ||
      request.cmd !== 'order' || request.order?.action !== 'deploy' ||
      request.order?.unit !== trace.actor_id ||
      Object.keys(request).sort().join(',') !== 'cmd,order,trace' ||
      Object.keys(request.order).sort().join(',') !== 'action,unit') {
    throw new Error('invalid or disabled spatial trace metadata');
  }
  return { trace, native: { cmd: 'traced_deploy', unit: trace.actor_id } };
}

function tracedOrder(order, trace, session) {
  if (!key(session) || !trace || typeof trace !== 'object' || Array.isArray(trace) ||
      Object.keys(trace).sort().join(',') !== 'actor_id,client_order_id,evidence_mode,session_id,trace_id' ||
      trace.session_id !== session || !key(trace.trace_id) ||
      !['native_gui', 'fixture', 'protocol'].includes(trace.evidence_mode) ||
      !positiveU64(trace.actor_id) || !positiveU64(trace.client_order_id) ||
      order.action !== 'deploy' || order.unit !== trace.actor_id) {
    throw new Error('invalid or disabled spatial trace metadata');
  }
  return { trace, native: { cmd: 'traced_deploy', unit: trace.actor_id } };
}

export function createGateway(clock, token = randomBytes(32).toString('hex'), {
  traceSession = process.env.VERA20K_SPATIAL_TRACE_SESSION,
  traceSink = row => console.info('spatial_f1d_trace ' + JSON.stringify(row)),
  sessionId = randomBytes(16).toString('hex'),
  maxAdmissions = 256,
} = {}) {
  if (!Number.isInteger(maxAdmissions) || maxAdmissions < 1 || maxAdmissions > 4096) {
    throw new Error('invalid admission cache bound');
  }
  const views = new ViewStream(clock);
  // Bounded diagnostic join only; no gameplay decision reads this map.
  const admissions = new Map();
  const publishResults = (raw, tick) => {
    if (!Array.isArray(raw) || raw.length > 32 || !Number.isSafeInteger(tick) || tick < 0) return [];
    if (new Set(raw.map(r => r?.native_ticket)).size !== raw.length) return [];
    const outcomes = [];
    const seen = new Set();
    for (const r of raw) {
      const a = admissions.get(r?.native_ticket);
      if (!a || seen.has(r.native_ticket) || r.actor_id !== a.trace.actor_id ||
          !positiveU64(r.result_actor_id) || r.result_actor_id === r.actor_id ||
          typeof r.receiver_tick !== 'string' || !/^(0|[1-9]\d{0,19})$/.test(r.receiver_tick) ||
          typeof r.commit_tick !== 'string' || !/^(0|[1-9]\d{0,19})$/.test(r.commit_tick) ||
          BigInt(r.receiver_tick) < BigInt(a.tick) || BigInt(r.receiver_tick) > BigInt(r.commit_tick) ||
          BigInt(r.commit_tick) > BigInt(tick)) continue;
      seen.add(r.native_ticket);
      const outcome = { ...a.trace, native_ticket: r.native_ticket,
        result_actor_id: r.result_actor_id, receiver_tick: r.receiver_tick,
        commit_tick: r.commit_tick, admission_tick: String(a.tick), sequence: String(a.sequence) };
      // A changed result for the same ticket is not a second success.
      const identity = JSON.stringify(outcome);
      if (a.outcome && a.outcome !== identity) continue;
      if (!a.outcome) {
        a.outcome = identity;
        try {
          traceSink({ schema: 'vera20k.spatial.f1d.trace.v1', ...outcome,
            event: 'native_order_executed', source: 'native_commit',
            command: 'DeployMcv', outcome: 'applied' });
        } catch { /* evidence sink is not gameplay authority */ }
      }
      outcomes.push(outcome);
    }
    return outcomes;
  };
  const viewsV2 = new ViewStreamV2(clock, { sessionId, publish: publishResults });
  const admittedOrders = new Map();
  let highestOrderId = 0n;
  const admitV2 = async (request) => {
    validateAdmission(request);
    const { order, client_order_id: clientOrderId, observed_tick: observedTick } = request;
    const fingerprint = JSON.stringify(canonicalValue({ order, trace: request.trace ?? null }));
    const existing = admittedOrders.get(clientOrderId);
    if (existing) {
      if (existing.fingerprint !== fingerprint) throw new Error('order identity conflict');
      return existing.promise;
    }
    const id = BigInt(clientOrderId);
    if (id <= highestOrderId) throw new Error('order identity expired or replayed');
    highestOrderId = id;
    if (admittedOrders.size >= maxAdmissions) admittedOrders.delete(admittedOrders.keys().next().value);
    const promise = (async () => {
      let native;
      const trace = request.trace ?? null;
      if (trace) native = tracedOrder(order, trace, traceSession).native;
      else native = { cmd: 'order', order };
      const result = await clock.submitAdmitted(native, observedTick);
      if (result?.event === 'error' && result.fatal === false) {
        return { event: 'error', fatal: false, message: String(result.message ?? 'order refused') };
      }
      if (trace) {
        if (result?.event !== 'traced_queued' || !key(result.native_ticket) ||
            !Number.isSafeInteger(result.tick) || result.tick < 0 ||
            !Number.isSafeInteger(result.sequence) || result.sequence < 1) {
          throw new Error('invalid native admitted receipt');
        }
        if (admissions.size >= 32) admissions.delete(admissions.keys().next().value);
        admissions.set(result.native_ticket, { trace, tick: result.tick, sequence: result.sequence, outcome: null });
        try {
          traceSink({ schema: 'vera20k.spatial.f1d.trace.v1', ...trace,
            event: 'server_order_queued', source: 'server_admission',
            command: 'DeployMcv', receipt: 'queued', admission_tick: String(result.tick),
            sequence: String(result.sequence), native_ticket: result.native_ticket });
        } catch { /* diagnostics must not change an admitted order's response */ }
        return { event: 'queued', tick: result.tick, sequence: result.sequence };
      }
      if (result?.event !== 'queued' || !Number.isSafeInteger(result.tick) || result.tick < 0 ||
          !Number.isSafeInteger(result.sequence) || result.sequence < 1) {
        throw new Error('invalid native admitted receipt');
      }
      return { event: 'queued', tick: result.tick, sequence: result.sequence };
    })();
    admittedOrders.set(clientOrderId, { fingerprint, promise });
    return promise;
  };
  const authorized = req => {
    const provided = Buffer.from(req.headers.authorization ?? '');
    const expected = Buffer.from(`Bearer ${token}`);
    return provided.length === expected.length && timingSafeEqual(provided, expected);
  };
  const checkSession = (req, required) => {
    const provided = req.headers['x-spatial-session'];
    if (provided === undefined && !required) return;
    if (provided !== viewsV2.sessionId) {
      const error = new Error('spatial session mismatch');
      error.status = 403;
      throw error;
    }
  };
  const send = (res, code, body) => { res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' }); res.end(JSON.stringify(body)); };
  const server = createServer({ requestTimeout: 5000, headersTimeout: 5000, maxHeaderSize: 8192 }, async (req, res) => {
    if (!authorized(req)) { send(res, 401, { error: 'unauthorized' }); return; }
    if (req.method === 'GET' && req.url === '/state') {
      const state = clock.status();
      publishResults(state.observation?.trace_results, state.observation?.tick);
      send(res, 200, state); return;
    }
    if (req.method === 'GET' && req.url === '/handshake') {
      try { send(res, 200, await viewsV2.handshake()); }
      catch (error) {
        const message = String(error?.message ?? 'unknown gateway error')
          .split(token).join('[redacted]').replace(/[\x00-\x1f\x7f]/g, ' ').slice(0, 512);
        send(res, 400, { error: message });
      }
      return;
    }
    const routes = ['/request', '/view', '/view_v2', '/request_v2', '/handshake'];
    if (req.method !== 'POST' || !routes.includes(req.url)) { send(res, 404, { error: 'not found' }); return; }
    let request;
    try {
      let size = 0; const chunks = [];
      for await (const chunk of req) {
        size += chunk.length;
        if (size > 60 * 1024) { req.destroy(); return; }
        chunks.push(chunk);
      }
      request = parseSafeJson(Buffer.concat(chunks).toString('utf8'));
      let result;
      if (req.url === '/handshake') {
        if (!request || typeof request !== 'object' || Array.isArray(request) || Object.keys(request).length !== 0) {
          throw new Error('invalid handshake request');
        }
        result = await viewsV2.handshake();
      } else if (req.url === '/view_v2') {
        checkSession(req, true);
        result = await viewsV2.poll(request);
      } else if (req.url === '/request_v2') {
        checkSession(req, true);
        result = await admitV2(request);
      } else if (req.url === '/view') {
        checkSession(req, false);
        result = await views.poll(request);
        const outcomes = publishResults(result.trace_results, result.tick);
        delete result.trace_results;
        if (outcomes.length) result.trace_outcomes = outcomes;
      } else if (request && Object.hasOwn(request, 'trace')) {
        checkSession(req, false);
        const { trace, native } = tracedDeploy(request, traceSession);
        result = await clock.submit(native);
        if (result.event === 'traced_queued') {
          if (admissions.size >= 32) admissions.delete(admissions.keys().next().value);
          admissions.set(result.native_ticket, { trace, tick: result.tick, sequence: result.sequence, outcome: null });
          // The ticket comes from native CLI, sequence from MatchClock.
          // GUI provenance is client-asserted, not authenticated by this log.
          try {
            traceSink({ schema: 'vera20k.spatial.f1d.trace.v1', ...trace,
              event: 'server_order_queued', source: 'server_admission',
              command: 'DeployMcv', receipt: 'queued', admission_tick: String(result.tick),
              sequence: String(result.sequence), native_ticket: result.native_ticket });
          } catch { /* diagnostics must not change an admitted order's response */ }
          result = { event: 'queued', tick: result.tick, sequence: result.sequence };
        }
      } else {
        checkSession(req, false);
        // The diagnostic native request is not a public HTTP command.
        if (request?.cmd === 'traced_deploy') throw new Error('unsupported client request');
        result = await clock.submit(request);
      }
      send(res, 200, result);
    } catch (error) {
      // Do not log Authorization, request payloads, or unbounded worker text.
      const message = String(error?.message ?? 'unknown gateway error')
        .split(token).join('[redacted]').replace(/[\x00-\x1f\x7f]/g, ' ').slice(0, 512);
      const { phase, observation } = clock.status();
      const r = request?.rect;
      const rect = r && ['x', 'y', 'width', 'height'].every(k => Number.isSafeInteger(r[k]))
        ? { x: r.x, y: r.y, width: r.width, height: r.height } : undefined;
      console.error(JSON.stringify({ event: 'spatial_gateway_rejected', route: req.url,
        phase, tick: observation?.tick, map_width: observation?.map_width,
        map_height: observation?.map_height, rect, error: message }));
      const status = Number.isInteger(error?.status) ? error.status : error?.recoverable ? 409 : 400;
      if (!res.destroyed) send(res, status, { error: message });
    }
  });
  server.maxConnections = 16;
  return { server, token, sessionId: viewsV2.sessionId };
}
