// SPDX-License-Identifier: GPL-3.0-only
// Offline F1d evidence checker and non-GUI capture helper. This never sends
// gameplay orders and does not replace the required trusted-GUI mouse test.
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

export const CAPTURE_SCHEMA = 'vera20k.spatial.f1d.capture.v1';
export const REPORT_SCHEMA = 'vera20k.spatial.f1d.acceptance.v1';

const idOf = value => value === undefined || value === null ? null : String(value);
const sameRect = (a, b) => !!a && !!b && ['x', 'y', 'width', 'height'].every(k => a[k] === b[k]);

/** Parse only the spatial-preview lines needed for the F1d evidence check. */
export function parseGuiLog(text) {
    const out = { firstRequests: [], firstVerifiedViews: [], submitted: [], admitted: [], failures: [] };
    for (const raw of String(text).split(/\r?\n/)) {
        let m;
        if ((m = raw.match(/spatial first view request: \((\d+), (\d+)\) (\d+)x(\d+); local map (\d+)x(\d+)/))) {
            out.firstRequests.push({ x: Number(m[1]), y: Number(m[2]), width: Number(m[3]), height: Number(m[4]),
                localMap: { width: Number(m[5]), height: Number(m[6]) } });
        }
        if ((m = raw.match(/spatial native preview received first verified view: server tick (\d+), actors (\d+), local tick remains (\d+)/))) {
            out.firstVerifiedViews.push({ serverTick: Number(m[1]), actors: Number(m[2]), localTick: Number(m[3]) });
        }
        if ((m = raw.match(/spatial order submitted: client_order_id (\d+), observed tick (\d+), order (\{.*\})\s*$/))) {
            try {
                out.submitted.push({ clientOrderId: Number(m[1]), observedTick: Number(m[2]), order: JSON.parse(m[3]) });
            } catch {
                out.failures.push('unparseable spatial order submitted line');
            }
        }
        if ((m = raw.match(/spatial order admitted: client_order_id (\d+), observed tick (\d+), admission tick (\d+), sequence (\d+); execution awaits a verified view/))) {
            out.admitted.push({ clientOrderId: Number(m[1]), observedTick: Number(m[2]),
                admissionTick: Number(m[3]), sequence: Number(m[4]) });
        }
        if (/spatial preview stopped:|spatial preview start failed:|spatial order refused:|spatial order was not submitted:|spatial order not supported:/.test(raw))
            out.failures.push(raw.trim().slice(0, 512));
    }
    return out;
}

export function evaluateF1d({ before, after, guiLog }) {
    const log = typeof guiLog === 'string' ? parseGuiLog(guiLog) : guiLog;
    if (!log) throw new Error('gui log text or parsed log is required');
    const checks = [];
    const add = (id, ok, detail) => checks.push({ id, ok: Boolean(ok), detail });
    const bstate = before?.state ?? {}, astate = after?.state ?? {};
    const bview = before?.view ?? {}, aview = after?.view ?? {};
    const bob = bstate.observation ?? {}, aob = astate.observation ?? {};
    const bunits = Array.isArray(bob.units) ? bob.units : [], aunits = Array.isArray(aob.units) ? aob.units : [];
    const bactorRows = Array.isArray(bview.actors?.upsert) ? bview.actors.upsert : [];
    const aactorRows = Array.isArray(aview.actors?.upsert) ? aview.actors.upsert : [];
    const beforeMcvs = bunits.filter(u => u.type_name === 'AMCV');
    const mcv = beforeMcvs[0];
    const mcvId = idOf(mcv?.id);
    const firstReq = log.firstRequests[0];
    const firstVerified = log.firstVerifiedViews[0];
    const submitted = log.submitted[0];
    const admitted = log.admitted[0];

    add('capture_schema', before?.schema === CAPTURE_SCHEMA && after?.schema === CAPTURE_SCHEMA,
        'both captures are F1d capture schema v1');
    add('states_running', bstate.phase === 'running' && astate.phase === 'running',
        { before: bstate.phase ?? null, after: astate.phase ?? null });
    add('captures_are_full_snapshots', bview.baseline === null && aview.baseline === null,
        { before: bview.baseline ?? null, after: aview.baseline ?? null });
    add('same_map_dimensions', aview.map_width === bview.map_width
        && aview.map_height === bview.map_height && bob.map_width === bview.map_width
        && bob.map_height === bview.map_height && aob.map_width === bview.map_width
        && aob.map_height === bview.map_height,
        { before: [bview.map_width, bview.map_height], after: [aview.map_width, aview.map_height],
          state: [bob.map_width, bob.map_height] });
    add('map_and_rules_identity_stable', bview.map_source_sha256 === aview.map_source_sha256
        && bview.rules_hash === aview.rules_hash && /^[0-9a-f]{64}$/i.test(aview.map_source_sha256 ?? '')
        && /^[0-9a-f]{16}$/i.test(aview.rules_hash ?? ''), 'map_source_sha256 and rules_hash are unchanged');
    add('capture_rect_same', sameRect(bview.rect, aview.rect),
        { before: bview.rect ?? null, after: aview.rect ?? null });
    add('gui_single_first_view_request', log.firstRequests.length === 1 && !!firstReq
        && firstReq.localMap.width === bview.map_width
        && firstReq.localMap.height === bview.map_height,
        { count: log.firstRequests.length, request: firstReq ?? null,
          note: 'the capture rectangle may differ from the GUI camera rectangle; both are bounded views' });
    add('gui_first_verified_view', log.firstVerifiedViews.length === 1 && !!firstVerified
        && firstVerified.localTick === 0 && firstVerified.actors > 0,
        firstVerified ?? null);
    add('before_one_owned_mcv_visible', beforeMcvs.length === 1 && !!mcvId
        && bactorRows.some(a => idOf(a.id) === mcvId && a.type_name === 'AMCV' && a.owned === true)
        && mcv?.owner === bob.house?.name,
        { count: beforeMcvs.length, id: mcvId, owner: mcv?.owner ?? null, house: bob.house?.name ?? null });
    add('before_has_no_yard', !bunits.some(u => u.type_name === 'GACNST')
        && !bactorRows.some(a => a.type_name === 'GACNST'), 'no construction yard before the deploy');
    add('gui_one_deploy_for_that_mcv', log.submitted.length === 1 && !!submitted
        && submitted.order?.action === 'deploy' && idOf(submitted.order?.unit) === mcvId,
        submitted ? { clientOrderId: submitted.clientOrderId, observedTick: submitted.observedTick, order: submitted.order } : null);
    add('gui_one_matching_admission_receipt', log.admitted.length === 1 && !!admitted && !!submitted
        && admitted.clientOrderId === submitted.clientOrderId && admitted.observedTick === submitted.observedTick
        && admitted.admissionTick >= admitted.observedTick && admitted.sequence >= 1,
        admitted ?? null);
    add('order_after_first_view', !!firstVerified && !!submitted && !!admitted
        && firstVerified.serverTick <= submitted.observedTick && submitted.observedTick <= admitted.admissionTick,
        { firstViewTick: firstVerified?.serverTick ?? null, observedTick: submitted?.observedTick ?? null,
          admissionTick: admitted?.admissionTick ?? null });
    add('no_spatial_failure_lines', log.failures.length === 0, log.failures.slice(0, 4));
    add('after_view_tick_after_admission', !!admitted && aview.tick >= admitted.admissionTick
        && aob.tick >= admitted.admissionTick,
        { viewTick: aview.tick ?? null, stateTick: aob.tick ?? null, admissionTick: admitted?.admissionTick ?? null });
    add('after_mcv_removed_in_state_and_view', !aunits.some(u => idOf(u.id) === mcvId)
        && !aactorRows.some(a => idOf(a.id) === mcvId),
        { stateHasMcv: aunits.some(u => idOf(u.id) === mcvId), viewHasMcv: aactorRows.some(a => idOf(a.id) === mcvId) });
    const stateYards = aunits.filter(u => u.type_name === 'GACNST');
    const viewYards = aactorRows.filter(a => a.type_name === 'GACNST' && a.owned === true && a.category === 'Structure');
    const yard = viewYards[0];
    add('after_new_owned_construction_yard', stateYards.length >= 1 && viewYards.length >= 1
        && !!yard && stateYards.some(u => idOf(u.id) === idOf(yard.id))
        && yard.owner === bob.house?.name && stateYards.some(u => u.owner === bob.house?.name),
        { stateYardIds: stateYards.map(u => idOf(u.id)), viewYard: yard ?? null, house: bob.house?.name ?? null });
    add('after_build_option_gapowr', Array.isArray(aview.build_options)
        && aview.build_options.some(o => o.type_name === 'GAPOWR'),
        (aview.build_options ?? []).map(o => o.type_name));

    return {
        schema: REPORT_SCHEMA,
        ok: checks.every(check => check.ok),
        checks,
        observations: {
            rect: aview.rect ?? null,
            mcv: mcv ? { id: mcvId, type: mcv.type_name, owner: mcv.owner, x: mcv.x, y: mcv.y, health: mcv.health } : null,
            order: submitted ? { clientOrderId: submitted.clientOrderId, observedTick: submitted.observedTick,
                admissionTick: admitted?.admissionTick ?? null, sequence: admitted?.sequence ?? null } : null,
            yard: yard ? { id: idOf(yard.id), type: yard.type_name, owner: yard.owner, x: yard.x, y: yard.y, health: yard.health } : null,
            afterTick: aview.tick ?? null,
        },
        note: 'Offline evidence check only: it does not replace the required native GUI mouse selection, Deploy, screenshot, and human CUA gate.',
    };
}

function address() {
    const value = process.env.VERA20K_SPATIAL_PREVIEW_ADDR ?? '';
    const token = process.env.VERA20K_SPATIAL_PREVIEW_TOKEN ?? '';
    const port = Number(value.match(/^127\.0\.0\.1:(\d{1,5})$/)?.[1]);
    if (!Number.isInteger(port) || port < 1 || port > 65535 || !/^[0-9a-f]{64}$/i.test(token))
        throw new Error('Set VERA20K_SPATIAL_PREVIEW_ADDR and VERA20K_SPATIAL_PREVIEW_TOKEN locally first.');
    return { port, token };
}

function sanitize(text, token) {
    return String(text ?? '').split(token).join('[redacted]').replace(/[\x00-\x1f\x7f]/g, ' ').slice(0, 512);
}

async function request(port, token, path, body) {
    const response = await fetch(`http://127.0.0.1:${port}${path}`, {
        headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
        redirect: 'error', signal: AbortSignal.timeout(15000),
        ...(body === undefined ? {} : { method: 'POST', body: JSON.stringify(body) }),
    });
    let data;
    try { data = await response.json(); } catch { throw new Error(`${path} HTTP ${response.status}: non-JSON reply`); }
    if (!response.ok) throw new Error(`${path} HTTP ${response.status}: ${sanitize(data?.error ?? 'unknown error', token)}`);
    return data;
}

function chooseRect(state) {
    const obs = state?.observation;
    const mcv = obs?.units?.find(u => u.type_name === 'AMCV');
    if (!obs || !Number.isInteger(obs.map_width) || !Number.isInteger(obs.map_height) || !mcv)
        throw new Error('cannot choose a capture rectangle without map dimensions and a viewer AMCV');
    const width = Math.min(64, obs.map_width), height = Math.min(64, obs.map_height);
    const clamp = (n, max) => Math.max(0, Math.min(n, max));
    return { x: clamp(mcv.x - Math.floor(width / 2), obs.map_width - width),
        y: clamp(mcv.y - Math.floor(height / 2), obs.map_height - height), width, height };
}

function parseRect(text) {
    const values = text.split(',').map(Number);
    if (values.length !== 4 || values.some(n => !Number.isInteger(n) || n < 0))
        throw new Error('--rect wants x,y,width,height');
    const [x, y, width, height] = values;
    if (width < 1 || height < 1 || width * height > 4096) throw new Error('invalid capture rectangle');
    return { x, y, width, height };
}

async function capture(outPath, args) {
    if (!outPath) throw new Error('usage: f1d_acceptance.mjs capture OUT.json [--from CAPTURE.json] [--rect x,y,width,height]');
    const { port, token } = address();
    let rect = null; let from = null;
    for (let i = 0; i < args.length; i++) {
        if (args[i] === '--rect') rect = parseRect(args[++i]);
        else if (args[i] === '--from') from = args[++i];
        else throw new Error(`unknown capture option: ${args[i]}`);
    }
    if (from && args.includes('--rect')) throw new Error('use either --from or --rect');
    if (from) { const previous = JSON.parse(await readFile(from, 'utf8')); rect = previous?.view?.rect ?? null; }
    const state = await request(port, token, '/state');
    if (!rect) rect = chooseRect(state);
    const view = await request(port, token, '/view', { rect, baseline: null });
    const capture = { schema: CAPTURE_SCHEMA, captured_at: new Date().toISOString(), state, view };
    await writeFile(outPath, JSON.stringify(capture, null, 2) + '\n', 'utf8');
    const mcv = state.observation?.units?.find(u => u.type_name === 'AMCV');
    console.log(JSON.stringify({ event: 'f1d_capture', out: outPath, phase: state.phase, tick: view.tick,
        rect: view.rect, house: state.observation?.house?.name, mcv: mcv ? { id: idOf(mcv.id), x: mcv.x, y: mcv.y } : null,
        actors: view.actors?.upsert?.length, build_options: view.build_options?.map(o => o.type_name) }));
}

async function main() {
    const [command, ...args] = process.argv.slice(2);
    if (command === 'capture') { await capture(args[0], args.slice(1)); return; }
    if (command === 'check') {
        const [beforePath, afterPath, logPath, reportPath] = args;
        if (!beforePath || !afterPath || !logPath)
            throw new Error('usage: f1d_acceptance.mjs check BEFORE.json AFTER.json GUI.log [REPORT.json]');
        const report = evaluateF1d({
            before: JSON.parse(await readFile(beforePath, 'utf8')),
            after: JSON.parse(await readFile(afterPath, 'utf8')),
            guiLog: await readFile(logPath, 'utf8'),
        });
        const body = JSON.stringify(report, null, 2) + '\n';
        if (reportPath) await writeFile(reportPath, body, 'utf8');
        process.stdout.write(body);
        process.exitCode = report.ok ? 0 : 1;
        return;
    }
    throw new Error('usage: f1d_acceptance.mjs capture ... | check ...');
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
    main().catch(error => { console.error(String(error?.message ?? error)); process.exitCode = 2; });
}