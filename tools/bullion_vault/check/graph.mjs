// Verify the rendered Treasury chart in the dialog and wide drawer.
// Each tile joins two samples. The marker and the ledger use the live rate.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { Game } from './client-host.mjs';
import { market, cfg } from './market-host.mjs';

const m = market(761);
m.tick(1);
let paths = 0;
function panel(docked, width, height) {
  const g = new Game({ w: 1440, h: 900, side: 168, bar: 32 });

  for (const v of cfg.vars) g.vars.set(v.name, m.get(v.name, v.scope === 'house' ? 1n : 0n));
  g.store.set('treasuryDock', [+docked, 36, 60, width, height, 400, width].join(','));
  g.now = 0;
  g.start();
  g.select(77n);
  g.frame(2);
  return g;
}
function expectTrace(g, docked, values) {
  const visible = [...g.nodes.values()].filter((n) => n.Visible);
  // The thin command bar joint shares the chart background color.
  const box = visible.find((n) => n.art === 'Q8.png' && n.Width >= 120);
  assert(box, 'Chart background missing');
  const tight = docked || box.Height < 86;
  const left = box.X + (tight ? 6 : 34),
    right = box.X + box.Width - 9;
  const top = box.Y + (tight ? 7 : 12),
    bottom = box.Y + box.Height - (docked ? 9 : 17);
  const x = (i) => left + Math.round(((right - left) * i) / 120);
  const y = (i) => {
    const v = i === 0 || i === 120 ? values[i] : 0.5 * values[i] + 0.25 * (values[i - 1] + values[i + 1]);
    return bottom - Math.round(((bottom - top) * v) / 50);
  };
  const tile = (n) => Number(n.art?.match(/^Q(\d+)\.png$/)?.[1]);
  const pieces = visible.filter((n) => tile(n) >= 47);
  assert.equal(pieces.length, 120, 'Each interval must be drawn');
  for (const [i, n] of pieces.entries()) {
    assert(existsSync('../../data/Mods/BullionVault/' + n.art), 'Missing chart tile ' + n.art);
    const y0 = y(i),
      y1 = y(i + 1),
      slope = (tile(n) - 47) % 25;
    assert.equal(n.X, x(i));
    assert.equal(n.X + n.Width, x(i + 1));
    assert.equal(n.Y, Math.min(y0, y1) - 1);
    assert.equal(n.Height, Math.abs(y0 - y1) + 3);
    assert.equal(slope === 0 ? 0 : slope % 2 === 1 ? 1 : -1, Math.sign(y1 - y0));
  }
  const dot = visible.find((n) => n.art === 'Q10.png' && n.Width === 5 && n.Height === 5);
  assert.deepEqual([dot.X + 2, dot.Y + 2], [right, y(120)]);
  assert(
    visible.some((n) => n.label === '+' + (values[120] / 10).toFixed(1) + '%'),
    'Ledger rate mismatch'
  );

  paths++;
}
for (const [docked, width, height] of [
  [false, 430, 307],
  [false, 480, 352],
  [false, 600, 368],
  [false, 548, 414],
  [false, 808, 478],
  [false, 920, 740],
  [true, 656, 160],
  [true, 700, 160],
  [true, 720, 160],
]) {
  const g = panel(docked, width, height);
  for (const part of [1, 7, 8, 119, 120, 121, 239, 240, 241]) {
    const arr = Array.from({ length: 121 }, (_, i) => {
      if (part === 1 || part === 7) return part === 1 ? 0 : 50;
      if (part === 119) return i === 60 ? 50 : 0;
      if (part === 120) return i === 120 ? 0 : 50;
      return (i * i + part * i + 7) % 51;
    });
    const packed = Array(15).fill(0n);
    for (let i = 0; i < 120; i++) {
      const k = (part + i) % 120;
      packed[k >> 3] |= BigInt(arr[i]) << BigInt((k % 8) * 8);
    }
    packed.forEach((v, i) => g.vars.set('TRHistory' + i, v));
    g.vars.set('TRRate', BigInt(arr[120]));
    g.now = part * 240;
    g.frame();
    expectTrace(g, docked, arr);
    // Between chart samples only the live rate changes.
    arr[120] = 50 - arr[120];
    g.vars.set('TRRate', BigInt(arr[120]));
    g.now += 60;
    g.frame();
    expectTrace(g, docked, arr);
  }
}
console.log('OK light smoothing, chart rollover, exact endpoints and ledger, ' + paths + ' traces.');
