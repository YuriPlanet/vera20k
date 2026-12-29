// Protocol fixture only: no native simulation or gameplay evidence.
import { createInterface } from 'node:readline';
const args = process.argv.slice(2);
const opt = (name, fallback) => args.includes(name) ? args[args.indexOf(name) + 1] : fallback;
let tick = 0;
let deployPending = false, deployed = false, traceTicket = 0;
let traceResult = null;
const mcvId = "18446744073709551615";
const house = { name: "Home", credits: 10000, spent_credits: 0, power_output: 0, power_drain: 0 };
const roster = [{ seat_index: 0, house_key: "Home", house_name: "Home", controller: "human", observer: false }];
const seat = { house_key: "Home", house_name: "Home", observer: false, can_issue_orders: true };
const mode = opt('--mode', 'normal');
const limit = Number(opt('--max-ticks', '10000'));
const obs = () => ({ tick, binary_frame: tick, state_hash: tick.toString(16).padStart(16, '0'), map_width: 512, map_height: 512, units: [], contacts: [], factories: [], ...(traceResult ? { trace_results: [traceResult] } : {}) });
const emit = event => console.log(JSON.stringify(event));
if (mode === 'hang') setInterval(() => {}, 1000);
else {
  emit({ event: 'ready', schema: 'vera20k.play.v1', map: opt('--map', 'test.map'), seed: Number(opt('--seed', '0')), observation: obs() });
  for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
    const req = JSON.parse(line);
    if (req.cmd === 'tick') {
      if (mode === 'crash') process.exit(7);
      const wasPending = deployPending;
      if (deployPending) { deployed = true; deployPending = false; }
      tick = Math.min(limit, tick + req.ticks + (mode === 'wrong-tick' ? 1 : 0));
      if (wasPending && traceTicket) traceResult = { native_ticket: `n${traceTicket}`, actor_id: mcvId, result_actor_id: '9007199254740993', receiver_tick: String(tick), commit_tick: String(tick) };
      if (tick === limit) { emit({ event: 'finished', reason: 'tick_limit', observation: obs() }); break; }
      emit({ event: 'state', observation: obs() });
    } else if (req.cmd === 'traced_deploy') {
      if (mode !== 'deploy-view' || req.unit !== mcvId || deployed || deployPending)
        emit({ event: 'error', fatal: false, message: 'fixture refused deploy' });
      else { deployPending = true; emit({ event: 'traced_queued', tick, native_ticket: `n${++traceTicket}` }); }
    } else if (req.cmd === 'order') {
      if (req.order?.action === 'reject') emit({ event: 'error', fatal: false, message: 'fixture refusal' });
      else if (mode === 'deploy-view') {
        if (req.order?.action !== 'deploy' || req.order?.unit !== mcvId || deployed || deployPending) emit({ event: 'error', fatal: false, message: 'fixture refused deploy' });
        else { deployPending = true; emit({ event: 'queued', tick }); }
      } else emit({ event: 'queued', tick });
    } else if (req.cmd === 'view') {
      const r = req.rect;
      const inside = r.x <= 1 && r.x + r.width > 1 && r.y <= 1 && r.y + r.height > 1;
      const actors = mode === 'deploy-view' && inside ? [{ id: deployed ? '9007199254740993' : mcvId, owner_key: 'Multi1', owner: 'Home', owned: true, type_name: deployed ? 'GACNST' : 'AMCV', category: deployed ? 'Structure' : 'Unit', x: 1, y: 1, world: [384,384,0], level: 0, facing: 0, health: 100 }] : [];
      emit({ event: 'view', view: { schema: 'vera20k.spatial.view.v1', tick: tick + (mode === 'wrong-view' ? 1 : 0), binary_frame: tick, map_width: 512, map_height: 512, map_source_sha256: 'a'.repeat(64), rules_hash: 'b'.repeat(16), rect: req.rect, house, factories: [], build_options: deployed ? [{ type_name: "GAPOWR", category: "Building", cost: 800 }] : [], roster, seat, actors, cells: [], ...(traceResult ? { trace_results: [traceResult] } : {}) } });
    } else if (req.cmd === 'placement_held') {
      // Protocol fixture only; these are not native placement results.
      emit({ event: 'placement_held', tick: tick + (mode === 'wrong-preview' ? 1 : 0),
        product: req.product, type_name: req.type_name, x: req.x, y: req.y,
        preview: null });
    } else if (req.cmd === 'build_options') emit({ event: 'build_options', options: [] });
    else emit({ event: 'error', fatal: false, message: 'fixture unsupported' });
  }
}
