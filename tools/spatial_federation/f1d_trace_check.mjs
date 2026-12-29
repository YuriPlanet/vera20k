// SPDX-License-Identifier: GPL-3.0-only
// Offline evidence checker. Never grants gameplay authority or a milestone pass.
import { readFileSync, statSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const SCHEMA = 'vera20k.spatial.f1d.trace.v1';
const stages = [
  ['native_input_received', 'gui_input'],
  ['selection_changed', 'gui_selection'],
  ['native_command_generated', 'gui_command'],
  ['spatial_order_submitted', 'client_transport'],
  ['server_order_queued', 'server_admission'],
  ['native_order_executed', 'native_commit'],
  ['verified_replica_applied', 'client_replica'],
  ['presentation_actor_observed', 'client_render'],
];
const u64max = 18446744073709551615n;
const uint = x => typeof x === 'string' && /^(0|[1-9]\d{0,19})$/.test(x)
  && BigInt(x) <= u64max;
const positive = x => uint(x) && x !== '0';
const key = x => typeof x === 'string' && /^[A-Za-z0-9_.:-]{1,128}$/.test(x);
const le = (a, b) => BigInt(a) <= BigInt(b);

export function checkTrace(records, sessionId, traceId) {
  const invalid = reason => ({ status: 'INVALID', reason });
  if (!key(sessionId) || !key(traceId)) return invalid('invalid target identity');
  const found = new Map();
  let mode, actor, clientOrderId;
  for (const r of records) {
    if (!r || typeof r !== 'object' || Array.isArray(r) || r.schema !== SCHEMA
      || !key(r.session_id) || !key(r.trace_id)) return invalid('invalid trace record or schema');
    if (r.session_id !== sessionId || r.trace_id !== traceId) continue;
    if (!['native_gui', 'fixture', 'protocol'].includes(r.evidence_mode)
      || (mode !== undefined && r.evidence_mode !== mode)) return invalid('invalid or mixed evidence mode');
    mode = r.evidence_mode;
    if (r.event === 'trace_aborted') return invalid('attempt aborted');
    const stage = stages.find(([name]) => name === r.event);
    if (!stage || r.source !== stage[1] || found.has(r.event)) return invalid('unknown stage, source mismatch or duplicate');
    if (!positive(r.actor_id) || (actor !== undefined && actor !== r.actor_id))
      return invalid('invalid or inconsistent MCV identity');
    actor = r.actor_id;
    if (r.client_order_id !== undefined) {
      if (!positive(r.client_order_id) || (clientOrderId !== undefined && clientOrderId !== r.client_order_id))
        return invalid('invalid or inconsistent client order identity');
      clientOrderId = r.client_order_id;
    }
    found.set(r.event, r);
  }
  if (clientOrderId !== undefined && [...found.values()].some(r => r.client_order_id !== clientOrderId))
    return invalid('mixed legacy and correlated trace records');
  const get = index => found.get(stages[index][0]);
  const [input, selection, command, submit, queued, executed, replica, render] =
    stages.map((_, index) => get(index));
  // Validate even partial traces; do not let missing events hide contradictions.
  if (input && (input.action !== 'select_mcv' || !key(input.input_id))) return invalid('invalid selection input');
  if (selection && (!key(selection.input_id) || selection.selected !== true)) return invalid('invalid selection');
  if (input && selection && input.input_id !== selection.input_id) return invalid('selection input mismatch');
  if (command && (command.command !== 'DeployMcv' || !key(command.input_id)
      || !key(command.selection_input_id) || command.input_id === command.selection_input_id
      || !['d_key', 'self_click'].includes(command.action))) return invalid('invalid deploy ingress');
  if (selection && command && selection.input_id !== command.selection_input_id) return invalid('deploy selection mismatch');
  if (submit && (submit.command !== 'DeployMcv' || submit.accepted !== true
      || !uint(submit.observed_tick))) return invalid('invalid client submit');
  if (queued && (queued.command !== 'DeployMcv' || queued.receipt !== 'queued'
      || !uint(queued.admission_tick) || !positive(queued.sequence)
      || !key(queued.native_ticket))) return invalid('invalid admission');
  if (submit && queued && !le(submit.observed_tick, queued.admission_tick)) return invalid('admission predates view');
  if (executed && (executed.command !== 'DeployMcv' || executed.outcome !== 'applied'
      || !key(executed.native_ticket) || !uint(executed.commit_tick)
      || !positive(executed.result_actor_id) || executed.result_actor_id === actor))
    return invalid('missing committed native conversion');
  if (queued && executed && (queued.native_ticket !== executed.native_ticket
      || !le(queued.admission_tick, executed.commit_tick))) return invalid('execution does not match admission');
  if (executed?.receiver_tick !== undefined &&
      (!uint(executed.receiver_tick) || !le(executed.receiver_tick, executed.commit_tick)
       || (queued && !le(queued.admission_tick, executed.receiver_tick))))
    return invalid('receiver tick outside admission/commit interval');
  if (executed && (replica?.native_ticket !== undefined && replica.native_ticket !== executed.native_ticket
      || render?.native_ticket !== undefined && render.native_ticket !== executed.native_ticket))
    return invalid('client result ticket does not match native commit');
  if (replica?.native_ticket !== undefined && render?.native_ticket !== undefined
      && replica.native_ticket !== render.native_ticket) return invalid('client result tickets disagree');
  if (replica && (replica.verified !== true || !uint(replica.replica_tick)
      || !positive(replica.revision) || !positive(replica.result_actor_id)
      || replica.result_actor_id === actor || replica.local_tick !== '0')) return invalid('invalid replica');
  if (executed && replica && (executed.result_actor_id !== replica.result_actor_id
      || !le(executed.commit_tick, replica.replica_tick))) return invalid('replica does not contain committed result');
  if (render && (render.presented !== true || !key(render.render_frame_id)
      || !positive(render.revision) || !uint(render.replica_tick)
      || !positive(render.result_actor_id) || render.result_actor_id === actor
      || render.local_tick !== '0')) return invalid('invalid presentation');
  if (replica && render && (replica.revision !== render.revision
      || replica.replica_tick !== render.replica_tick
      || replica.result_actor_id !== render.result_actor_id)) return invalid('presentation does not match replica');
  if (executed && render && (executed.result_actor_id !== render.result_actor_id
      || !le(executed.commit_tick, render.replica_tick))) return invalid('presentation does not match committed result');

  const missing = stages.map(([name]) => name).filter(name => !found.has(name));
  if (missing.length) return { status: 'INCOMPLETE', missing, evidence_mode: mode ?? null };
  return {
    status: mode === 'native_gui' ? 'TRACE_COMPLETE' : 'NON_GUI_COMPLETE',
    evidence_mode: mode, session_id: sessionId, trace_id: traceId,
    actor_id: actor, result_actor_id: executed.result_actor_id,
    sequence: queued.sequence, commit_tick: executed.commit_tick,
  };
}

function main(args) {
  const [sessionId, traceId, ...paths] = args;
  if (!sessionId || !traceId || paths.length === 0) {
    throw new Error('usage: node f1d_trace_check.mjs SESSION_ID TRACE_ID trace.ndjson [trace.ndjson ...]');
  }
  const records = [];
  let bytes = 0;
  for (const path of paths) {
    bytes += statSync(path).size;
    if (bytes > 16 * 1024 * 1024) throw new Error('trace input exceeds 16 MiB budget');
    for (const line of readFileSync(path, 'utf8').split(/\r?\n/)) {
      if (!line.trim()) continue;
      if (Buffer.byteLength(line) > 16 * 1024) throw new Error('trace row exceeds 16 KiB budget');
      records.push(JSON.parse(line));
    }
  }
  const result = checkTrace(records, sessionId, traceId);
  console.log(JSON.stringify(result));
  return { TRACE_COMPLETE: 0, INVALID: 1, INCOMPLETE: 2, NON_GUI_COMPLETE: 3 }[result.status];
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try { process.exitCode = main(process.argv.slice(2)); }
  catch (error) {
    // Do not echo raw trace rows (which may contain unintended secrets).
    console.error(JSON.stringify({ status: 'INVALID', reason: 'cannot read or parse trace input' }));
    process.exitCode = 1;
  }
}
