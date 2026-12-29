// SPDX-License-Identifier: GPL-3.0-only
// Private loopback HTTP adapter, separated from CLI startup for contract tests.
import { createServer } from 'node:http';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { parseSafeJson } from './backend.mjs';
import { ViewStream } from './view.mjs';

const key = value => typeof value === 'string' && /^[A-Za-z0-9_.:-]{1,128}$/.test(value);
const positiveU64 = value => typeof value === 'string' && /^[1-9]\d{0,19}$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;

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

export function createGateway(clock, token = randomBytes(32).toString('hex'), {
  traceSession = process.env.VERA20K_SPATIAL_TRACE_SESSION,
  traceSink = row => console.info('spatial_f1d_trace ' + JSON.stringify(row)),
} = {}) {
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
  const authorized = req => {
    const provided = Buffer.from(req.headers.authorization ?? '');
    const expected = Buffer.from(`Bearer ${token}`);
    return provided.length === expected.length && timingSafeEqual(provided, expected);
  };
  const send = (res, code, body) => { res.writeHead(code, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' }); res.end(JSON.stringify(body)); };
  const server = createServer({ requestTimeout: 5000, headersTimeout: 5000, maxHeaderSize: 8192 }, async (req, res) => {
    if (!authorized(req)) { send(res, 401, { error: 'unauthorized' }); return; }
    if (req.method === 'GET' && req.url === '/state') {
      const state = clock.status();
      publishResults(state.observation?.trace_results, state.observation?.tick);
      send(res, 200, state); return;
    }
    if (req.method !== 'POST' || !['/request', '/view'].includes(req.url)) { send(res, 404, { error: 'not found' }); return; }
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
      if (req.url === '/view') {
        result = await views.poll(request);
        const outcomes = publishResults(result.trace_results, result.tick);
        delete result.trace_results;
        if (outcomes.length) result.trace_outcomes = outcomes;
      } else if (request && Object.hasOwn(request, 'trace')) {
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
      if (!res.destroyed) send(res, 400, { error: message });
    }
  });
  server.maxConnections = 16;
  return { server, token };
}
