// Drive the two shipped Treasury modules through their actual event and packet interfaces.
import { Game } from './client-host.mjs';
import { market, A, B, cfg } from './market-host.mjs';
import assert from 'node:assert/strict';
const { get, money, notices, send, tick, clock } = market();
tick(60);
const g = new Game();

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
const titleBar = () => visible().find((n) => n.Draggable && !n.Clickable && n.Height === 30);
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
const drawerFor = (game) => activeNodes(game).find((n) => n.Dismissable === 2 && n.Height === 160);
const chartFor = (game) => activeNodes(game).find((n) => n.art === 'Q8.png' && n.Width >= 120);
function dragDrawer(game, dx, dy) {
  const drawer = drawerFor(game);
  assert(drawer, 'Drawer missing');
  const chart = chartFor(game);
  // Grab the chart, or the open space between the tabs and arrow on the compact drawer.
  const x = chart ? chart.X + (chart.Width >> 1) : drawer.X + (drawer.Width >> 1),
    y = chart ? chart.Y + (chart.Height >> 1) : drawer.Y + drawer.Height - 12;
  assert(game.at(x, y, (n) => game.takes(n))?.Draggable, 'Drawer drag blocked');
  game.drag(x, y, x + dx, y + dy);
  assert(!game.map, 'Drawer drag reached the battlefield');
}
function checkBar(game, raised = false) {
  const nodes = activeNodes(game),
    s = game.bar / 32;
  const right = game.ox + game.vw,
    bar = game.oy + game.vh;
  const seam = Math.round(5 * s);
  const available = game.vw - 340 * s - seam - 2;
  const seated = !raised && available >= 418;
  const joint = nodes.find((n) => n.art === 'Q6.png' && n.Y === bar && n.Height === game.bar);
  const base = drawerFor(game);
  assert(base);
  assert.equal(!!joint, seated, 'Incorrect command bar joint');
  assert(!nodes.some((n) => n.art === 'Q46.png'), 'Old end cap visible');
  assert.equal(base.Y + base.Height, seated ? bar + game.bar : bar - 6);
  if (seated) {
    assert.equal(base.X + base.Width, right, 'Drawer is not against sidebar');
    assert.equal(joint.Width, seam);
    assert.equal(joint.X + joint.Width, base.X);
    assert(!game.takes(joint));
    assert(joint.X >= game.ox + 340 * s, 'Joint covers command icons');
  }
  for (const n of nodes) {
    const bottom = n.Y + Math.max(n.Height, n.label ? 10 : 0);
    assert(n.X >= game.ox && n.X + n.Width <= right && bottom <= bar + game.bar, 'Outside the play area');
    if (bottom > bar) assert(seated && n.X >= joint.X, 'Toolbar overlap');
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
  assert(!nodes.some(n => n.label?.startsWith('Fuel ')), 'Treasury only offers financial orders');
  const wide = base.Width >= 656;
  const chart = chartFor(game);
  assert.equal(!!chart, wide, 'Chart visibility does not follow the available width');
  const actions = buttons.filter((n) => ['Q37.png', 'Q38.png'].includes(n.art));
  assert.equal(actions.length, 6);
  const tabs = buttons.filter((n) => !actions.includes(n));
  for (const action of actions) {
    assert.equal(action.Height, wide ? 20 : 16);
    assert.equal(action.Width, wide ? 78 : 70);
  }
  for (const tab of tabs) {
    if (wide) {
      assert(tab.Y >= chart.Y + chart.Height && tab.X + tab.Width <= chart.X + chart.Width);
    } else assert(actions.every((n) => n.Y + n.Height <= tab.Y), 'Controls over the compact list');
  }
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
  [932, 1],
  [933, 1],
  [1024, 1],
  [1024, 1.5],
  [1170, 1],
  [1171, 1],
  [1280, 2],
  [1440, 1.5],
  [1920, 2],
];
for (const [width, scale] of sizes) {
  const screen = new Game({ w: width, h: 768, bar: 32 * scale, side: 168 * scale, now: g.now });
  screen.vars = new Map(g.vars);
  screen.start();
  closed(screen);
  screen.select(77n);
  screen.frame(2);
  const initial = checkBar(screen);
  if (width === 1024) assert.equal(initial.Width, 448);
  if (width === 1920) assert.equal(initial.Width, 720);
  const seated = initial.Y + 160 === screen.h;
  const left = activeNodes(screen).find((n) => n.Draggable && n.Width === 5);
  screen.drag(left.X + 1, left.Y + 30, 10, left.Y + 30);
  checkBar(screen);
  dragDrawer(screen, -30, seated ? -screen.bar - 6 : 0);
  checkBar(screen, true);
  dragDrawer(screen, -60, 0);
  checkBar(screen, true);
  dragDrawer(screen, 0, screen.bar + 6);
  checkBar(screen);
  dragDrawer(screen, 0, -screen.bar - 80);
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
  assert.equal(base.Width, width === 1920 ? 720 : 448);
}
// A manual resize through the chart breakpoint must survive a new session.
const wideDrawer = drawerFor(changing);
const edgeX = wideDrawer.X + 2,
  edgeY = wideDrawer.Y + 50;
changing.drag(edgeX, edgeY, edgeX + 70, edgeY);
assert.equal(checkBar(changing).Width, 650);
const restored = new Game({ w: 1920, h: 1080, side: 336, bar: 64, now: g.now });
restored.vars = new Map(g.vars);
restored.store = new Map(changing.store);
restored.start();
closed(restored);
restored.select(77n);
restored.frame(2);
assert.equal(checkBar(restored).Width, 650);
const arrow = activeNodes(restored).find((n) => n.art === 'Q42.png');
restored.click(arrow.X + 10, arrow.Y + 10);
const floating = activeNodes(restored).find((n) => n.Dismissable === 2);
function bounds(n) {
  return [n.X, n.Y, n.Width, n.Height];
}
assert.deepEqual(bounds(floating), [restored.vw - 600 - 18, restored.vh - 368 - 18, 600, 368]);
console.log('OK shared corner, native command clearance, raised fallback, drag surfaces, resize and scale changes');
checkBar(g);
icon(42);
const compact = visible().find((n) => n.Dismissable === 2);
assert.deepEqual(bounds(compact), [g.vw - 480 - 12, g.vh - 352 - 12, 480, 352]);
icon(43);
dragDrawer(g, 0, -140);
assert(titleBar());
assert(has('Floating rate history'));
const h = titleBar();
g.drag(h.X + 37, h.Y + 16, 295, 665, 8, true);
assert(has('Release to dock Treasury'));
const ghost = visible().find((n) => n.art === 'Q12.png');
assert(ghost);
assert.equal(ghost.X + ghost.Width, g.vw);
assert.equal(ghost.Y + ghost.Height, g.h);
g.up();
assert(drawerFor(g));
assert.equal(g.store.get('treasuryDock').split(',')[0], '1');
checkBar(g);

const resumed = new Game({ w: 1920, h: 1080, side: 336, bar: 64, now: g.now });
resumed.store = new Map(g.store);
resumed.vars = new Map(g.vars);
resumed.start();
resumed.frame(180);
closed(resumed);
resumed.select(77n);
resumed.frame(2);
assert.equal(checkBar(resumed).Width, 720, 'Saving a layout froze the automatic width');
const baseId = activeNodes(resumed).find((n) => n.Dismissable === 2).i;
resumed.send(3, baseId + 5000);
resumed.frame(2);
assert(drawerFor(resumed), 'a map popup dismissed Treasury');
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
assert(drawerFor(resumed), 'selected bank on a later page was missed');
console.log(
  'OK closed at startup with default or docked layout, unrelated selections ignored, Escape preserves other units'
);
dragDrawer(g, 0, -160);
assert(titleBar());
assert(has('Floating rate history'));
// Lifting from the right edge uses all available room to the right.
const title = titleBar();
assert(!visible().some((n) => n.art === 'Q16.png' || n.art === 'Q17.png'));
assert.equal(title.X + title.Width + 5, g.vw);
const startX = title.X,
  startY = title.Y;
const gripX = title.X + Math.floor(title.Width / 2) - 45,
  gripY = title.Y + 16;
g.drag(gripX, gripY, gripX - 20, gripY - 12);
assert.equal(titleBar().X, startX - 20);
assert.equal(titleBar().Y, startY - 12);
const bottomRight = () => visible().find((n) => n.Draggable && n.Width === 20 && n.Height === 18);
g.drag(title.X + 32, title.Y + 16, title.X - 86, title.Y - 70);
const corner = bottomRight();
assert(corner.X + 60 < g.vw);
const width = titleBar().Width;
g.drag(corner.X + 6, corner.Y + 7, corner.X + 60, corner.Y + 47);
assert(titleBar().Width > width);
const placed = bounds(compact);
const originalWidth = g.vw;
g.vw = 472;
g.frame(2);
assert.equal(compact.Width, g.vw);
// Toggling the drawer in a narrower viewport must not save the clamped window.
icon(43);
checkBar(g);
icon(42);
g.vw = originalWidth;
g.frame(2);
assert.deepEqual(bounds(compact), placed);
icon(43);
assert(drawerFor(g));
checkBar(g);
icon(42);
assert(titleBar());
icon(41);
g.frame(12);
assert(!has('Market'));
closed(g);
assert(!visible().some((n) => g.takes(n)), 'Closed Treasury catches clicks');
assert.deepEqual(g.selected, []);
g.select(77n);
g.frame(2);
assert(has('Market'));
assert(!drawerFor(g));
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
