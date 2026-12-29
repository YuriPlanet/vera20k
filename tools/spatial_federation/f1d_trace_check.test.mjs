// SPDX-License-Identifier: GPL-3.0-only
import test from 'node:test';
import assert from 'node:assert/strict';
import { checkTrace, SCHEMA } from './f1d_trace_check.mjs';

function rows(mode = 'native_gui') {
  const base = { schema: SCHEMA, session_id: 's1', trace_id: 't1',
    evidence_mode: mode, actor_id: '18446744073709551615' };
  const make = (event, source, fields) => ({ ...base, event, source, ...fields });
  return [
    make('native_input_received', 'gui_input', { action: 'select_mcv', input_id: 'i1' }),
    make('selection_changed', 'gui_selection', { input_id: 'i1', selected: true }),
    make('native_command_generated', 'gui_command', { command: 'DeployMcv',
      action: 'd_key', input_id: 'i2', selection_input_id: 'i1' }),
    make('spatial_order_submitted', 'client_transport', { command: 'DeployMcv',
      accepted: true, observed_tick: '300' }),
    make('server_order_queued', 'server_admission', { command: 'DeployMcv',
      receipt: 'queued', admission_tick: '321', sequence: '1', native_ticket: 'q1' }),
    make('native_order_executed', 'native_commit', { command: 'DeployMcv',
      outcome: 'applied', native_ticket: 'q1', commit_tick: '324', result_actor_id: '15385' }),
    make('verified_replica_applied', 'client_replica', { verified: true,
      replica_tick: '330', revision: '7', result_actor_id: '15385', local_tick: '0' }),
    make('presentation_actor_observed', 'client_render', { presented: true,
      render_frame_id: 'r1', replica_tick: '330', revision: '7', result_actor_id: '15385', local_tick: '0' }),
  ];
}
const check = r => checkTrace(r, 's1', 't1');

test('complete causal chain, independent of cross-process log order', () => {
  assert.equal(check(rows().reverse()).status, 'TRACE_COMPLETE');
});
test('fixture and protocol cannot return GUI complete', () => {
  for (const mode of ['fixture', 'protocol']) assert.equal(check(rows(mode)).status, 'NON_GUI_COMPLETE');
});
test('queued only does not prove execution or GUI', () => {
  const r = check([rows()[4]]);
  assert.equal(r.status, 'INCOMPLETE');
  assert.ok(r.missing.includes('native_order_executed'));
});
test('every missing stage independently prevents completion', () => {
  for (let i = 0; i < 8; ++i) assert.equal(check(rows().filter((_, j) => i !== j)).status, 'INCOMPLETE');
});
test('contradictory fields fail closed', () => {
  for (const [i, fields] of [
    [1, { input_id: 'other' }], [2, { input_id: 'i1' }],
    [3, { accepted: false }], [4, { admission_tick: '299' }],
    [4, { sequence: 1 }], [5, { native_ticket: 'q2' }],
    [5, { commit_tick: '320' }], [5, { outcome: 'queued' }],
    [6, { result_actor_id: '15386' }], [6, { replica_tick: '323' }],
    [7, { revision: '8' }], [7, { local_tick: '1' }],
    [7, { presented: false }], [7, { source: 'client_replica' }],
    [7, { evidence_mode: 'fixture' }], [7, { actor_id: '18446744073709551616' }],
  ]) {
    const r = rows(); Object.assign(r[i], fields);
    assert.equal(check(r).status, 'INVALID', JSON.stringify(fields));
  }
});
test('duplicate, wrong session, explicit abort and partial contradiction', () => {
  const r = rows();
  assert.equal(check([...r, r[0]]).status, 'INVALID');
  assert.equal(check(r.map(x => ({ ...x, session_id: 'other' }))).status, 'INCOMPLETE');
  assert.equal(check([...r, { ...r[0], event: 'trace_aborted' }]).status, 'INVALID');
  assert.equal(check([{ ...r[3], accepted: false }]).status, 'INVALID');
});

test('runtime client order identity cannot change or disappear', () => {
  const r = rows().map(x => ({ ...x, client_order_id: '3' }));
  assert.equal(check(r).status, 'TRACE_COMPLETE');
  r[4].client_order_id = '4';
  assert.equal(check(r).status, 'INVALID');
  delete r[4].client_order_id;
  assert.equal(check(r).status, 'INVALID');
});

test('committed receiver and presentation ticket must agree', () => {
  const r = rows();
  r[5].receiver_tick = '322';
  r[6].native_ticket = r[7].native_ticket = 'q1';
  assert.equal(check(r).status, 'TRACE_COMPLETE');
  r[5].receiver_tick = '320';
  assert.equal(check(r).status, 'INVALID');
  r[5].receiver_tick = '322';
  r[7].native_ticket = 'q2';
  assert.equal(check(r).status, 'INVALID');
});
