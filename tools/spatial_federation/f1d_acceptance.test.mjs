import { test } from 'node:test';
import assert from 'node:assert/strict';
import { CAPTURE_SCHEMA, REPORT_SCHEMA, evaluateF1d, parseGuiLog } from './f1d_acceptance.mjs';

const RECT = { x: 265, y: 131, width: 64, height: 64 };
const MAP = { map_width: 490, map_height: 490, map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16) };
const mcvState = { id: 15109, type_name: 'AMCV', owner: 'Player', category: 'Unit', x: 294, y: 162, health: 1000 };
const mcvView = { id: '15109', owner_key: 'Player', owner: 'Player', owned: true, type_name: 'AMCV',
    category: 'Unit', x: 294, y: 162, world: [75392, 41600, 104], level: 1, facing: 0, health: 1000 };
const yardState = { id: 15385, type_name: 'GACNST', owner: 'Player', category: 'Structure', x: 293, y: 161, health: 1000 };
const yardView = { ...yardState, id: '15385', owner_key: 'Player', owned: true, world: [75136, 41344, 104], level: 1, facing: 0 };
const capture = (tick, units, actors, buildOptions = [], tickState = tick) => ({
    schema: CAPTURE_SCHEMA, captured_at: '2026-12-27T03:30:00Z',
    state: { phase: 'running', observation: { tick: tickState, ...MAP, house: { name: 'Player', credits: 10000 },
        units, contacts: [], factories: [] } },
    view: { revision: 1, baseline: null, schema: 'vera20k.spatial.view.v1', tick, binary_frame: tick, ...MAP,
        rect: RECT, house: { name: 'Player', credits: 10000 }, factories: [], build_options: buildOptions,
        actors: { upsert: actors, remove: [] }, cells: { upsert: [], remove: [] } },
});

const guiLog = [
    '[2026-12-27T03:30:01Z INFO  vera20k::app::match_runtime::spatial_connection] spatial first view request: (265, 131) 64x64; local map 490x490',
    '[2026-12-27T03:30:01Z INFO  vera20k::app::match_runtime::sim_host] spatial native preview received first verified view: server tick 723, actors 14, local tick remains 0',
    '[2026-12-27T03:30:02Z INFO  vera20k::app::match_runtime::sim_host] spatial order submitted: client_order_id 1, observed tick 800, order {"action":"deploy","unit":"15109"}',
    '[2026-12-27T03:30:02Z INFO  vera20k::app::match_runtime::sim_host] spatial order admitted: client_order_id 1, observed tick 800, admission tick 820, sequence 1; execution awaits a verified view',
    '[2026-12-27T03:30:03Z INFO  vera20k::app::match_runtime::sim_host] spatial native preview received first verified view: server tick 900, actors 14, local tick remains 0',
].join('\n');

function fixture() {
    return {
        before: capture(180, [mcvState], [mcvView]),
        after: capture(900, [yardState], [yardView], [{ type_name: 'GAPOWR', category: 'Building', cost: 800 }]),
        guiLog: guiLog.split('\n').slice(0, 4).join('\n'),
    };
}

test('complete F1d captured evidence passes every acceptance check', () => {
    const report = evaluateF1d(fixture());
    assert.equal(report.schema, REPORT_SCHEMA);
    assert.equal(report.ok, true, JSON.stringify(report.checks.filter(c => !c.ok)));
    assert.equal(report.observations.mcv.id, '15109');
    assert.equal(report.observations.yard.id, '15385');
    assert.equal(report.observations.order.admissionTick, 820);
    assert.match(report.note, /does not replace/);
});

test('a valid GUI camera rectangle may differ from the diagnostic capture rectangle', () => {
    const input = fixture();
    input.guiLog = input.guiLog.replace('(265, 131) 64x64', '(262, 130) 64x64');
    const report = evaluateF1d(input);
    assert.equal(report.ok, true, JSON.stringify(report.checks.filter(c => !c.ok)));
});

test('queued receipt without MCV removal and yard is not acceptance', () => {
    const input = fixture();
    input.after = capture(900, [mcvState], [mcvView]);
    const report = evaluateF1d(input);
    assert.equal(report.ok, false);
    assert.equal(report.checks.find(c => c.id === 'after_mcv_removed_in_state_and_view').ok, false);
    assert.equal(report.checks.find(c => c.id === 'after_new_owned_construction_yard').ok, false);
    assert.equal(report.checks.find(c => c.id === 'after_build_option_gapowr').ok, false);
});

test('preview or order failure text disqualifies the evidence', () => {
    const input = fixture();
    input.guiLog += '\n[ERROR vera20k::app::match_runtime::sim_tick_driver] spatial preview stopped: fixture failure';
    const report = evaluateF1d(input);
    assert.equal(report.ok, false);
    assert.equal(report.checks.find(c => c.id === 'no_spatial_failure_lines').ok, false);
});

test('the submitted Deploy must name the observed viewer MCV', () => {
    const input = fixture();
    input.guiLog = input.guiLog.replace('"unit":"15109"', '"unit":"15111"');
    const report = evaluateF1d(input);
    assert.equal(report.ok, false);
    assert.equal(report.checks.find(c => c.id === 'gui_one_deploy_for_that_mcv').ok, false);
});

test('state and view must agree on the construction-yard identity', () => {
    const input = fixture();
    input.after.view.actors.upsert[0].id = '15386';
    const report = evaluateF1d(input);
    assert.equal(report.ok, false);
    assert.equal(report.checks.find(c => c.id === 'after_new_owned_construction_yard').ok, false);
});

test('missing admission receipt is not acceptable', () => {
    const input = fixture();
    input.guiLog = input.guiLog.split('\n').filter(line => !line.includes('spatial order admitted:')).join('\n');
    const report = evaluateF1d(input);
    assert.equal(report.ok, false);
    assert.equal(report.checks.find(c => c.id === 'gui_one_matching_admission_receipt').ok, false);
});

test('the log parser requires the exact submitted, admitted, and first-view fields', () => {
    const parsed = parseGuiLog(guiLog);
    assert.deepEqual(parsed.firstRequests, [{ x: 265, y: 131, width: 64, height: 64,
        localMap: { width: 490, height: 490 } }]);
    assert.deepEqual(parsed.firstVerifiedViews[0], { serverTick: 723, actors: 14, localTick: 0 });
    assert.deepEqual(parsed.submitted, [{ clientOrderId: 1, observedTick: 800, order: { action: 'deploy', unit: '15109' } }]);
    assert.deepEqual(parsed.admitted, [{ clientOrderId: 1, observedTick: 800, admissionTick: 820, sequence: 1 }]);
    assert.deepEqual(parsed.failures, []);
});