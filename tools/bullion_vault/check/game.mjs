// Drive the two shipped Treasury modules through their actual event and packet interfaces.
import { Game } from './client-host.mjs';
import { market, A, B, cfg } from './market-host.mjs';
import assert from 'node:assert/strict';
const { get, money, notices, send, tick, clock } = market();
tick(60);
const g = new Game({ w: 1024, h: 768, side: 252, bar: 48 });

function sync() {
  for (const v of cfg.vars) g.vars.set(v.name, get(v.name, v.scope === 'house' ? A : 0n));
  g.cash = Number(money.get(A));
  g.now = clock();
  for (const b of notices.splice(0)) g.notify('TRResult', b);
}
sync();
g.start();
const visible = () => [...g.nodes.values()].filter((n) => n.Visible);
const has = (s) => visible().some((n) => n.label === s);
const handle = (h) => visible().find((n) => n.Draggable && n.Height === h);
function button(label) {
  for (const n of visible())
    if (n.label === label) {
      const b = g.at(n.X + 4, n.Y + 4, (x) => g.takes(x));
      if (b && b.kind === g.BTN) return b;
    }
  throw Error('No enabled button ' + label + ' among ' + [...new Set(visible().map((x) => x.label))].join(' '));
}
function press(n) {
  assert(n);
  g.click(n.X + Math.floor(n.Width / 2), n.Y + Math.floor(n.Height / 2));
}
function key(label) {
  press(button(label));
}
function icon(k) {
  press(visible().find((n) => n.art === 'Q' + k + '.png' && n.kind === g.BTN));
}
function closed(game) {
  assert(
    ![...game.nodes.values()].some((n) => n.Visible && (n.art || n.label || game.takes(n))),
    'Treasury appeared or captured input without a single Treasury selection'
  );
}
g.frame(180);
closed(g);
g.select(78n);
g.frame();
closed(g);
g.select(77n, 78n);
g.frame();
closed(g);
g.owner = B;
g.select(77n);
g.frame();
closed(g);
g.owner = A;
g.frame(60);
closed(g);
g.select();
g.frame();
closed(g);
g.select(77n);
g.frame(2);
assert(has('Market'), g.log.toString());
function activeNodes(game) {
  return [...game.nodes.values()].filter((n) => n.Visible);
}
const gripFor = (game) => activeNodes(game).find((n) => n.Draggable && n.Height === 24);
function dragGrip(game, dx, dy) {
  const grip = gripFor(game);
  assert(grip, 'Drawer grip missing');
  const x = grip.X + Math.floor(grip.Width / 2) + (grip.Width < 326 ? 31 : 0),
    y = grip.Y + 12;
  assert.equal(game.at(x, y, (n) => game.takes(n))?.i, grip.i, 'Grip hidden by a control');
  game.drag(x, y, x + dx, y + dy);
}
function checkBar(game, raised = false) {
  const nodes = activeNodes(game),
    s = game.bar / 32;
  const right = game.ox + game.vw,
    bar = game.oy + game.vh;
  const available = game.vw - 368 * s - 2;
  const seated = !raised && available >= 204;
  const stop = nodes.find((n) => n.art === 'Q46.png');
  const base = nodes.find((n) => n.Draggable && n.Height === 160);
  assert(base);
  assert.equal(!!stop, seated, 'Incorrect end cap');
  assert.equal(base.Y + base.Height, seated ? bar + game.bar : bar - 6);
  if (seated) {
    assert.equal(base.X + base.Width, right, 'Drawer is not against sidebar');
    assert.equal(stop.Y, bar);
    assert.equal(stop.Width, 28 * s);
    assert.equal(stop.Height, game.bar);
    assert.equal(stop.X + stop.Width, base.X);
    assert(!game.takes(stop));
    assert(stop.X >= game.ox + 340 * s, 'End cap covers command icons');
  }
  for (const n of nodes) {
    const bottom = n.Y + Math.max(n.Height, n.label ? 10 : 0);
    assert(n.X >= game.ox && n.X + n.Width <= right && bottom <= bar + game.bar, 'Outside the play area');
    if (bottom > bar) assert(seated && n.X >= stop.X, 'Toolbar overlap');
    if (bottom > bar && game.takes(n)) assert(n.X >= base.X, 'Treasury steals command input');
  }
  for (let i = 0; i < 6; i++) {
    const command = game.at(game.ox + (54 + i * 52) * s, bar + game.bar / 2, (n) => game.takes(n));
    assert.equal(command, null, 'Covered command key ' + i);
  }
  for (const name of ['Market', 'Holdings (0)', 'Price', 'Term']) {
    assert(
      nodes.some((n) => n.label === name),
      'Missing label ' + name
    );
  }
  const rates = nodes.filter((n) => ['Float', 'Floating', 'Floating rate'].includes(n.label));
  assert.equal(rates.length, 1);
  assert.equal(rates[0].Y, nodes.find((n) => n.label === 'Price').Y);
  const quotes = Array.from({ length: 6 }, (_, i) => game.vars.get('TRQuote' + i));
  const fixedOnly = quotes.filter((q) => (q & 16384n) !== 0n).length;
  const bonus = '+' + (Number(game.vars.get('TRRate')) / 10).toFixed(1) + '%';
  assert.equal(nodes.filter((n) => n.label === 'None').length, fixedOnly);
  assert.equal(nodes.filter((n) => n.label === bonus).length, 6 - fixedOnly);
  const buttons = nodes.filter((n) => n.kind === game.BTN);
  assert.equal(buttons.length, 10);
  const bills = nodes.filter((n) => ['Q33.png', 'Q34.png'].includes(n.art)).sort((a, b) => a.Y - b.Y);
  assert.equal(bills.length, 6);
  bills.forEach((n, i) => assert.equal(n.art, quotes[i] & 8192n ? 'Q34.png' : 'Q33.png'));
  for (const b of buttons)
    if (b.Enabled) {
      assert.equal(
        game.at(b.X + (b.Width >> 1), b.Y + (b.Height >> 1), (q) => game.takes(q))?.i,
        b.i,
        'Overlapping button ' + b.art
      );
    }
  return base;
}
const sizes = [
  [640, 1],
  [740, 1],
  [742, 1],
  [800, 1],
  [1024, 1],
  [1024, 1.5],
  [1280, 2],
  [1920, 2],
];
for (const [width, scale] of sizes) {
  const screen = new Game({ w: width, h: 768, bar: 32 * scale, side: 168 * scale, now: g.now });
  screen.vars = new Map(g.vars);
  screen.start();
  closed(screen);
  screen.select(77n);
  screen.frame(2);
  checkBar(screen);
  const left = activeNodes(screen).find((n) => n.Draggable && n.Width === 5);
  screen.drag(left.X + 1, left.Y + 30, 10, left.Y + 30);
  checkBar(screen);
  dragGrip(screen, -30, -screen.bar - 6);
  checkBar(screen, true);
  dragGrip(screen, -60, 0);
  checkBar(screen, true);
  dragGrip(screen, 0, screen.bar + 6);
  checkBar(screen);
  dragGrip(screen, 0, -screen.bar - 80);
  assert(activeNodes(screen).some((n) => n.label === 'Floating rate history'));
  assert(!activeNodes(screen).some((n) => n.art === 'Q46.png'));
}
const changing = new Game({ w: 1920, h: 1080, bar: 64, side: 336, now: g.now });
changing.vars = new Map(g.vars);
changing.start();
changing.select(77n);
changing.frame(2);
for (const [width, scale] of [
  [1920, 2],
  [1024, 1.5],
  [640, 1],
  [1024, 1],
  [1920, 2],
]) {
  changing.vw = width - 168 * scale;
  changing.bar = 32 * scale;
  changing.vh = changing.h - changing.bar;
  changing.frame(2);
  const base = checkBar(changing);
  if (width === 1920) assert.equal(base.Width, 418);
}
console.log('OK shorter bar, native command clearance, raised fallback, grip, resize and scale changes');
checkBar(g);
dragGrip(g, 0, -140);
assert(handle(34));
assert(has('Floating rate history'));
const h = handle(34);
g.drag(h.X + 37, h.Y + 16, 295, 665, 8, true);
assert(has('Release to dock Treasury'));
const ghost = visible().find((n) => n.art === 'Q12.png');
assert(ghost);
assert.equal(ghost.X + ghost.Width, g.vw);
assert.equal(ghost.Y + ghost.Height, g.h);
g.up();
assert(gripFor(g));
assert.equal(g.store.get('treasuryDock').split(',')[0], '1');
checkBar(g);

const resumed = new Game({ w: 1024, h: 768, side: 252, bar: 48, now: g.now });
resumed.store = new Map(g.store);
resumed.vars = new Map(g.vars);
resumed.start();
resumed.frame(180);
closed(resumed);
resumed.select(77n);
resumed.frame(2);
assert(gripFor(resumed));
checkBar(resumed);
const baseId = activeNodes(resumed).find((n) => n.Dismissable === 2).i;
resumed.send(3, baseId + 5000);
resumed.frame(2);
assert(gripFor(resumed), 'a map popup dismissed Treasury');
assert.deepEqual(resumed.selected, [77n]);
resumed.send(3, baseId);
resumed.frame(2);
closed(resumed);
assert.deepEqual(resumed.selected, []);
resumed.select(77n);
resumed.frame(2);
resumed.select(78n);
resumed.frame();
resumed.send(3, baseId);
resumed.frame(2);
closed(resumed);
assert.deepEqual(resumed.selected, [78n]);
resumed.selectionPages = [[77n], [], [78n]];
resumed.select(77n, 78n);
resumed.frame(3);
closed(resumed);
resumed.selectionPages = [[], [], [77n]];
resumed.select(77n);
resumed.frame(2);
closed(resumed);
resumed.frame();
assert(gripFor(resumed), 'selected bank on a later page was missed');
console.log(
  'OK closed at startup with default or docked layout, unrelated selections ignored, Escape preserves other units'
);
dragGrip(g, 0, -160);
assert(handle(34));
assert(has('Floating rate history'));
// Lifting from the right edge uses all available room to the right.
const title = handle(34);
assert(!visible().some((n) => n.art === 'Q16.png' || n.art === 'Q17.png'));
assert.equal(title.X + title.Width + 9, g.vw);
const startX = title.X,
  startY = title.Y;
const gripX = title.X + Math.floor(title.Width / 2) - 45,
  gripY = title.Y + 16;
g.drag(gripX, gripY, gripX - 20, gripY - 12);
assert.equal(handle(34).X, startX - 20);
assert.equal(handle(34).Y, startY - 12);
const bottomRight = () => visible().find((n) => n.Draggable && n.Width === 20 && n.Height === 18);
g.drag(title.X + 32, title.Y + 16, title.X - 86, title.Y - 70);
const corner = bottomRight();
assert(corner.X + 60 < g.vw);
const width = handle(34).Width;
g.drag(corner.X + 6, corner.Y + 7, corner.X + 60, corner.Y + 47);
assert(handle(34).Width > width);
icon(43);
assert(gripFor(g));
checkBar(g);
icon(42);
assert(handle(34));
icon(41);
g.frame(12);
assert(!has('Market'));
closed(g);
assert(!visible().some((n) => g.takes(n)), 'Closed Treasury catches clicks');
assert.deepEqual(g.selected, []);
g.select(77n);
g.frame(2);
assert(has('Market'));
assert(!gripFor(g));
console.log(
  'OK drag, 160 px dock, lift, resize, arrow toggle, native icons clear, close and reopen by building selection'
);
function dispatch(b, expected) {
  send(A, b);
  assert.equal(notices.at(-1)?.[0], expected);
  sync();
  g.frame(3);
}
function trade(label, mode) {
  key(label);
  const packet = g.sent.shift();
  assert(packet, label);
  assert.equal(packet.mode, mode);
  assert.equal(packet.site, 77);
  tick(Math.max(g.now, clock()));
  dispatch(packet.data, mode);
  return packet.data;
}
trade('Borrow', 2);
assert(money.get(A) > 10000n);
const before = money.get(A);
const lend = trade('Lend', 1);
const after = money.get(A);
assert(after < before);
assert.equal(get('TRActive', A), 2n);
dispatch(lend, 8);
assert.equal(money.get(A), after);
icon(43);
key('Holdings (2)');
trade('Sell', 3);
trade('Repay', 4);
assert.equal(get('TRActive', A), 0n);
console.log('OK borrow, lend, reject duplicate, sell and repay from dock');
key('Market');
trade('Lend', 1);
const opening = money.get(A),
  quotes = Array.from({ length: 6 }, (_, i) => get('TRQuote' + i));
const bond = get('TRBook0', A),
  seconds = Number((bond >> 11n) & 3n) * 180;
const principal = [1000, 1500, 2500, 3500, 5000, 6500, 7500, 10000, 12500][Number((bond >> 7n) & 15n)];
const end = Number(get('TRStart0', A)) + seconds * 60;
let accrued = 0,
  prev = clock();
const rates = new Set();
while (clock() < end) {
  const r = Number(get('TRRate'));
  rates.add(r);
  tick(clock() + 60 - (clock() % 60));
  accrued += (Math.min(clock(), end) - prev) * principal * (Number(bond & 127n) + ((bond & 16384n) === 0n ? r : 0));
  prev = clock();
}
assert(rates.size > 1);
assert(quotes.some((e, i) => e !== get('TRQuote' + i)));
assert.equal(get('TRActive', A), 0n);
assert.equal(notices.at(-1)[0], 5);
assert.equal(money.get(A) - opening, BigInt(principal + Math.floor(accrued / 3600000)));
console.log('OK dynamic offers, variable-rate payments, principal returned at maturity.');
