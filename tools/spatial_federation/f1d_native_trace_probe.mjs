// SPDX-License-Identifier: GPL-3.0-only
// Use ONLY on a fresh isolated native host. Sends one real Deploy command.
import { setTimeout as sleep } from 'node:timers/promises';
const addr = process.env.VERA20K_SPATIAL_PREVIEW_ADDR;
const token = process.env.VERA20K_SPATIAL_PREVIEW_TOKEN;
const session = process.env.VERA20K_SPATIAL_TRACE_SESSION;
const actorArg = process.argv[2];
const id = v => typeof v === 'string' && /^(0|[1-9]\d{0,19})$/.test(v) && BigInt(v) <= 18446744073709551615n
  ? v : Number.isSafeInteger(v) && v >= 0 ? String(v) : null;
const say = (event, data = {}) => console.log(JSON.stringify({ event, evidence_mode: 'protocol', ...data }));
async function main() {
  if (!/^(127\.0\.0\.1):[1-9]\d{0,4}$/.test(addr ?? '') || !token || !session)
    throw new Error('set loopback address, token and trace session first');
  const url = `http://${addr}`;
  const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
  const request = async (path, body) => {
    const res = await fetch(url + path, { method: body ? 'POST' : 'GET', headers,
      ...(body ? { body: JSON.stringify(body) } : {}), signal: AbortSignal.timeout(5000) });
    if (!res.ok) throw new Error(`HTTP ${res.status} at ${path}`);
    return res.json();
  };
  const before = await request('/state');
  const ob = before.observation;
  if (before.phase !== 'running' || !ob || ob.trace_results?.length)
    throw new Error('fresh running native host with no prior trace results required');
  const candidates = (ob.units ?? []).filter(u => ['AMCV','SMCV','PCV'].includes(u.type_name) && id(u.id) !== null);
  const actor = actorArg ? candidates.find(u => id(u.id) === actorArg) : candidates.length === 1 ? candidates[0] : null;
  if (!actor) throw new Error('need exactly one owned starting MCV or an explicit owned MCV id argument');
  const actorId = id(actor.id);
  const trace = { session_id: session, trace_id: 'protocol-deploy-001', evidence_mode: 'protocol',
    actor_id: actorId, client_order_id: '1' };
  say('before', { tick: ob.tick, actor_id: actorId, type_name: actor.type_name });
  const receipt = await request('/request', {cmd:'order',order:{action:'deploy',unit:actorId},trace});
  say('receipt', { receipt });
  if (receipt.event !== 'queued') throw new Error('native admission refused');
  for (let i = 0; i < 120; i++) {
    const state = await request('/state');
    const o = state.observation;
    const result = o?.trace_results?.find(r => r.native_ticket === 'n1' && r.actor_id === actorId &&
      id(r.result_actor_id) !== null && r.result_actor_id !== actorId &&
      id(r.receiver_tick) !== null && id(r.commit_tick) !== null &&
      BigInt(r.receiver_tick) >= BigInt(receipt.tick) &&
      BigInt(r.receiver_tick) <= BigInt(r.commit_tick) && BigInt(r.commit_tick) <= BigInt(o.tick));
    if (result) {
      const live = o.units.find(u => id(u.id) === result.result_actor_id);
      if (live && !o.units.some(u => id(u.id) === actorId)) {
        say('native_protocol_commit_observed', { result, result_type: live.type_name, observed_tick:o.tick });
        return;
      }
    }
    if (state.phase !== 'running') break;
    await sleep(150);
  }
  say('NOT_COVERED', { reason:'no committed matching ticket and live replacement observed' });
  process.exitCode = 2;
}
main().catch(e => {
  // Never print arbitrary response bodies or tokens.
  say('probe_failed', { reason: String(e.message).replaceAll(token || '\0','[redacted]') });
  process.exitCode = 1;
});
