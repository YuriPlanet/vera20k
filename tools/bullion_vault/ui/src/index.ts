import {
  ClickEvent,
  HoverEvent,
  Client,
  ClientEvent,
  ClientEventRecord,
  ClientVar,
  DismissEvent,
  Find,
  Local,
  Mission,
  NO_HANDLE,
  NO_ID,
  NameKind,
  Node,
  NotifyEvent,
  NotifyName,
  Prop,
  SelectionChangedEvent,
  Op,
  Status,
  Storage,
  Techno,
  TypeRef,
  Ui,
  lastStatus,
  onClientEvent,
  onRender,
  onStart,
} from '@vera20k/sdk/client';
import {
  SLOTS,
  MINUTE,
  TICKS,
  SCALE,
  LEND,
  BORROW,
  SELL,
  REPAY,
  MATURE,
  PAID,
  OVERDUE,
  STALE,
  FUNDS,
  FULL,
  REJECT,
  rates,
  books,
  starts,
  flows,
  history,
  id,
  listed,
  face,
  fixed,
  term,
  debt,
  quote,
  owed,
  MAX_FLOAT,
  floats,
} from '../../terms';
import { A } from './assets';
import { Holds, Pen, Shelf, say, OWN, STRETCH } from './draw';
const DRAG_STARTED = <ClientEvent>10,
  DRAG_MOVED = <ClientEvent>11,
  DRAG_ENDED = <ClientEvent>12;
const rateVar = new ClientVar('TRRate'),
  clockVar = new ClientVar('TRClock'),
  demandVar = new ClientVar('TRDemand'),
  ready = new ClientVar('TRStarted');
const result = new NotifyName('TRResult');
const offers = new Array<ClientVar>(),
  contracts = new Array<ClientVar>(),
  startsAt = new Array<ClientVar>(),
  dueVars = new Array<ClientVar>(),
  hist = new Array<ClientVar>();
const list = new StaticArray<i64>(6),
  book = new StaticArray<i64>(6),
  bought = new StaticArray<i32>(6),
  balance = new StaticArray<i64>(6);
const plot = new StaticArray<i64>(15),
  rows = new StaticArray<i64>(6),
  prices = new StaticArray<i32>(6),
  ops = new StaticArray<i32>(6);
for (let j = 0; j < 6; j++) {
  offers.push(new ClientVar(rates[j]));
  contracts.push(new ClientVar(books[j]));
  startsAt.push(new ClientVar(starts[j]));
  dueVars.push(new ClientVar(flows[j]));
}
for (let j = 0; j < 15; j++) hist.push(new ClientVar(history[j]));
let kind: TypeRef = NO_HANDLE,
  center: Techno = NO_HANDLE;
const picked = Find.objects().where(Prop.Selected, Op.Eq, 1);
const selection = new StaticArray<Techno>(2),
  none = new StaticArray<Techno>(0);
let now = 0,
  settled = 0,
  count = 0,
  rate = 0,
  demand = 0,
  cash: i64 = 0,
  historyAt = -1;
let portfolio = false,
  marked = 0,
  pending = 0,
  sentAt = 0;
let queue = NO_ID,
  bonus = NO_ID,
  warning = NO_ID;
const order = new Uint8Array(17);
const YELLOW = 0xf8fc00,
  WHITE = 0xffffff,
  BLUE = 0xa9e7ff,
  ICE = 0xd3e5fa,
  RED = 0xff9c78,
  GREEN = 0x78e897,
  GREY = 0x869dbb;
const BASE = 0,
  TOP = 1,
  ROW = 2,
  HN = 8,
  HS = 9,
  HW = 10,
  HE = 11,
  HNW = 12,
  HNE = 13,
  HSW = 14,
  HSE = 15,
  CLOSE = 16,
  TURN = 17,
  MARKET = 18,
  HELD = 19,
  TRADE = 20,
  EMPTY = TRADE + SLOTS;
const MOVE = 1,
  LIFT = 2,
  LEFT = 3,
  RIGHT = 4,
  GROW = 5,
  N = 8,
  S = 16,
  W = 32,
  E = 64;
const EDGES: StaticArray<i32> = [N, S, W, E, N | W, N | E, S | W, S | E];
const under = new Shelf(554, 98),
  over = new Shelf(12, 3),
  holds = new Holds(EMPTY + 1);
function standing(site: Techno, me: i64): bool {
  return (
    site != NO_HANDLE &&
    Client.get(site, Prop.Owner) == me &&
    Client.get(site, Prop.Health) > 0 &&
    Client.get(site, Prop.OnMap) == 1 &&
    Client.get(site, Prop.UnderConstruction) == 0 &&
    Client.get(site, Prop.Mission) != Mission.Selling
  );
}
function read(me: i64): bool {
  if (ready.get() == 0 || lastStatus() != Status.Ok) return false;
  rate = <i32>rateVar.get();
  settled = <i32>clockVar.get();
  demand = <i32>demandVar.get();
  cash = Client.get(me, Prop.Money);
  count = 0;
  for (let i = 0; i < 6; i++) {
    list[i] = offers[i].get();
    const b = contracts[i].get(me);
    if (lastStatus() != Status.Ok || !list[i]) return false;
    if (!b) continue;
    const tick = <i32>startsAt[i].get(me);
    let at = count;
    while (at > 0 && bought[at - 1] > tick) {
      book[at] = book[at - 1];
      bought[at] = bought[at - 1];
      balance[at] = balance[at - 1];
      at--;
    }
    book[at] = b;
    bought[at] = tick;
    balance[at] = dueVars[i].get(me);
    count++;
  }
  if (historyAt != now / 240) {
    for (let i = 0; i < 15; i++) plot[i] = hist[i].get();
    historyAt = now / 240;
  }
  return true;
}
function own(sig: i32): bool {
  for (let i = 0; i < count; i++) if (id(book[i]) == sig) return true;
  return false;
}
function pct(n: i32, plus: bool = false): Pen {
  return say(plus ? '+' : '')
    .num(n / 10)
    .s('.')
    .num(n % 10)
    .s('%');
}
function show(on: bool): void {
  if (on == open) return;
  if (on && !known) view();
  open = on;
  how = 0;
  held = -1;
  drop = false;
  hot = -1;
  dirty = true;
}
function transact(i: i32): void {
  if (center == NO_HANDLE || pending != 0 || !open || i < 0 || i >= 6 || !rows[i]) return;
  const op = ops[i];
  if (op == 0) {
    if (!portfolio) {
      portfolio = true;
      marked = id(rows[i]);
      dirty = true;
    }
    return;
  }
  if (op < 0) return;
  order[0] = <u8>op;
  store<i64>(order.dataStart + 1, center);
  store<i32>(order.dataStart + 9, id(rows[i]));
  store<i32>(order.dataStart + 13, prices[i]);
  if (Client.sendMessage(order) == Status.Ok) {
    pending = id(rows[i]);
    sentAt = now;
  }
  dirty = true;
}
const MINW = 430,
  MAXW = 920,
  MINH = 307,
  MAXH = 740,
  STRIP = 418,
  COMPACT = 448,
  WIDE = 720,
  WITH_CHART = 656,
  RISE = 160;
let ox = 0,
  oy = 0,
  vw = 856,
  vh = 736,
  open = false,
  small = true,
  known = false;
let wx = 0,
  wy = 0,
  ww = 480,
  wh = 352,
  dx = 0,
  dw = COMPACT;
let how = 0,
  held = -1,
  hot = -1,
  px = 0,
  py = 0,
  fx = 0,
  fy = 0,
  fw = 0,
  fh = 0,
  kx = 0,
  kw = 0,
  drop = false;
// Clamping the visible window on a smaller screen must not overwrite the
// player's last drag. Zero size follows the lower-right default.
let savedX = 0,
  savedY = 0,
  savedW = 0,
  savedH = 0;
let dirty = true,
  drawn = -999;
function clamp(v: i32, a: i32, b: i32): i32 {
  return max(a, min(b, v));
}
function place(w: i32, h: i32, x: i32, y: i32): void {
  ww = min(vw, clamp(w, MINW, MAXW));
  wh = min(vh, clamp(h, MINH, MAXH));
  wx = clamp(x, ox, ox + vw - ww);
  wy = clamp(y, oy, oy + vh - wh);
}
// Keep the six native command slots clear. If a full ledger won't fit
// beside them, the drawer sits just above the bar.
const GAP = 6;
let hud = 2,
  depth = 0,
  startDepth = 0,
  beside = true,
  preferredWidth = 0;
function jointWidth(): i32 {
  return (5 * hud + 1) / 2;
}
function bottom(): i32 {
  return GAP + 16 * hud;
}
function blankSpace(): i32 {
  return vw - 170 * hud - jointWidth() - 2;
}
function drawerWidth(): i32 {
  // Zero keeps the default responsive until the player resizes the drawer.
  if (preferredWidth != 0) return preferredWidth;
  return blankSpace() >= WITH_CHART ? WIDE : COMPACT;
}
function layoutWindow(): void {
  if (savedW > 0 && savedH > 0) {
    place(savedW, savedH, savedX, savedY);
    return;
  }
  const wide = blankSpace() >= WITH_CHART,
    w = wide ? 600 : 480,
    h = wide ? 368 : 352,
    margin = wide ? 18 : 12;
  place(w, h, ox + vw - w - margin, oy + vh - h - margin);
}
function onRail(): bool {
  return depth > GAP;
}
function rightLimit(): i32 {
  return ox + vw - (onRail() ? 0 : GAP);
}
function dockMax(): i32 {
  return min(MAXW, onRail() ? blankSpace() : vw - 2 * GAP);
}
function slide(x: i32, w: i32): void {
  const limit = dockMax();
  dw = clamp(w, min(STRIP, limit), limit);
  dx = onRail() ? rightLimit() - dw : clamp(x, ox + GAP, rightLimit() - dw);
}
function layoutDrawer(x: i32): void {
  depth = beside && blankSpace() >= STRIP ? bottom() : 0;
  slide(x, drawerWidth());
}
function dock(): void {
  beside = true;
  layoutDrawer(ox + vw);
}
function stripY(): i32 {
  return oy + vh - RISE - GAP + depth;
}
function take(what: i32, x: i32, y: i32): void {
  how = what;
  startDepth = depth;
  px = x;
  py = y;
  fx = wx;
  fy = wy;
  fw = ww;
  fh = wh;
  kx = dx;
  kw = dw;
}
function pull(x: i32, y: i32): void {
  const mx = x - px,
    my = y - py;
  if (how == LEFT || how == RIGHT) {
    const limit = dockMax();
    const room = how == LEFT ? kx + kw - ox - (onRail() ? 0 : GAP) : rightLimit() - kx;
    const w = clamp(kw + (how == LEFT ? -mx : mx), min(STRIP, limit), min(limit, room));
    if (w != dw) preferredWidth = max(STRIP, w);
    slide(how == LEFT ? kx + kw - w : kx, w);
    return;
  }
  if (how == GROW) {
    if (my < -30) {
      small = false;
      place(max(MINW, kw), MINH, kx, oy + vh);
      take(N, x, wy);
    }
    return;
  }
  if (how == LIFT) {
    if (startDepth + my < -40) {
      small = false;
      place(fw, fh, x - fw / 2, y - 24);
      take(MOVE, x, y);
      return;
    }
    depth = blankSpace() >= STRIP ? clamp(startDepth + my, 0, bottom()) : 0;
    slide(kx + mx, drawerWidth());
    return;
  }
  if (how == MOVE) {
    place(fw, fh, fx + mx, fy + my);
    drop = fy + my + fh > oy + vh + 24;
    if (drop) dock();
    return;
  }
  let l = fx,
    t = fy,
    r = fx + fw,
    b = fy + fh;
  if (how & E) r = clamp(r + mx, l + MINW, min(ox + vw, l + MAXW));
  if (how & W) l = clamp(l + mx, max(ox, r - MAXW), r - MINW);
  if (how & S) b = max(t + MINH, min(min(oy + vh, t + MAXH), b + my));
  if (how & N) t = min(b - MINH, max(max(oy, b - MAXH), t + my));
  if (b - t < MINH) b = t + MINH;
  if (b > oy + vh) {
    t -= b - oy - vh;
    b = oy + vh;
  }
  if (t < oy) {
    b += oy - t;
    t = oy;
  }
  place(r - l, b - t, l, t);
}
function letGo(): void {
  if (how == LIFT) {
    if (blankSpace() >= STRIP) beside = depth * 2 >= bottom();
    layoutDrawer(dx);
  }
  if (drop) {
    small = true;
    dock();
    layoutWindow();
  } else if (!small) {
    savedX = wx;
    savedY = wy;
    savedW = ww;
    savedH = wh;
  }
  how = 0;
  held = -1;
  drop = false;
  remember();
}
function remember(): void {
  say(!small ? '0,' : beside ? '1,' : '2,')
    .num(savedX)
    .s(',')
    .num(savedY)
    .s(',')
    .num(savedW)
    .s(',')
    .num(savedH)
    .s(',')
    .num(dx)
    .s(',')
    .num(preferredWidth)
    .store('treasuryDock');
}
function recall(): void {
  const v = Storage.readString('treasuryDock').split(',');
  if (v.length == 7) {
    small = v[0] != '0';
    beside = v[0] != '2';
    savedX = I32.parseInt(v[1]);
    savedY = I32.parseInt(v[2]);
    savedW = I32.parseInt(v[3]);
    savedH = I32.parseInt(v[4]);
    const savedWidth = I32.parseInt(v[6]);
    preferredWidth = savedWidth == 0 ? 0 : clamp(savedWidth, STRIP, MAXW);
    layoutDrawer(I32.parseInt(v[5]));
  } else dock();
  layoutWindow();
}
let field: Node = NO_HANDLE,
  repair: Node = NO_HANDLE;
function view(): void {
  if (field == NO_HANDLE) field = Ui.find('Battlefield');
  if (field == NO_HANDLE) return;
  const x = <i32>Client.get(field, Prop.X),
    y = <i32>Client.get(field, Prop.Y),
    w = <i32>Client.get(field, Prop.Width),
    h = <i32>Client.get(field, Prop.Height);
  if (w < STRIP || h < MINH) return;
  if (repair == NO_HANDLE) repair = Ui.find('Repair');
  const bh = repair == NO_HANDLE ? 31 : <i32>Client.get(repair, Prop.Height);
  const scale = bh >= 54 ? 4 : bh >= 39 ? 3 : 2;
  if (known && x == ox && y == oy && w == vw && h == vh && hud == scale) return;
  ox = x;
  oy = y;
  vw = w;
  vh = h;
  hud = scale;
  if (!known) {
    known = true;
    recall();
  } else {
    if (how == 0) layoutWindow();
    else place(ww, wh, wx, wy);
    layoutDrawer(beside ? ox + vw : dx);
  }
  dirty = true;
}

function border(x: i32, y: i32, w: i32, h: i32): void {
  const rim = 5;
  under.pic(A.BG, x + rim, y + rim, w - 2 * rim, h - 2 * rim);
  under.pic(A.TL, x, y, rim, rim);
  under.pic(A.TR, x + w - rim, y, rim, rim);
  under.pic(A.BL, x, y + h - rim, rim, rim);
  under.pic(A.BR, x + w - rim, y + h - rim, rim, rim);
  under.pic(A.T, x + rim, y, w - 2 * rim, rim);
  under.pic(A.B, x + rim, y + h - rim, w - 2 * rim, rim);
  under.pic(A.L, x, y + rim, rim, h - 2 * rim);
  under.pic(A.R, x + w - rim, y + rim, rim, h - 2 * rim);
}
function key(
  i: i32,
  art: i32,
  x: i32,
  y: i32,
  w: i32,
  h: i32,
  label: Pen,
  live: bool = true,
  ink: i32 = YELLOW
): void {
  holds.press(i, art, x, y, w, h, live, STRETCH);
  if (label.n > 0) under.stamp(label, x + w / 2, y + (h - 9) / 2, live ? ink : GREY, 1);
}
function tabs(x: i32, y: i32, w: i32, h: i32): void {
  key(MARKET, portfolio ? A.OFF : A.ON, x, y, w, h, say('Market'), true, portfolio ? ICE : YELLOW);
  key(
    HELD,
    portfolio ? A.ON : A.OFF,
    x + w + 3,
    y,
    w + 23,
    h,
    say('Holdings (').num(count).s(')'),
    true,
    portfolio ? YELLOW : ICE
  );
}
// Chart filtering is display-only. The live point and ledger always use TRRate.
const samples = new StaticArray<i32>(121);
function readGraph(): void {
  const head = historyAt % 120;
  for (let i = 0; i < 120; i++) {
    const ix = (head + i) % 120;
    const v = <i32>((plot[ix / 8] >> ((ix % 8) * 8)) & 127);
    samples[i] = v > MAX_FLOAT ? rate : v;
  }
  samples[120] = rate;
}
// Lightly smooth only interior points. Both ends retain the exact samples.
function graphY(i: i32, top: i32, bottom: i32): i32 {
  const weighted = i == 0 || i == 120 ? 4 * samples[i] : samples[i - 1] + 2 * samples[i] + samples[i + 1];
  return bottom - ((bottom - top) * weighted + 2 * MAX_FLOAT) / (4 * MAX_FLOAT);
}
function segment(x: i32, y: i32, endX: i32, endY: i32, base: i32): void {
  const dx = endX - x,
    dy = abs(endY - y);
  const pitch = dx < 3 ? 0 : dx < 6 ? 1 : 2;
  const size = dy <= 8 ? dy : dy <= 10 ? 9 : dy <= 15 ? 10 : dy <= 22 ? 11 : 12;
  const tile = size == 0 ? 0 : 2 * size - (endY > y ? 1 : 0);
  const fill = max(y, endY) + 2;
  under.pic(A.FILL, x, fill, dx, base - fill);
  under.pic(A.STROKE0 + 25 * pitch + tile, x, min(y, endY) - 1, dx, dy + 3);
}

function graph(x: i32, y: i32, w: i32, h: i32, tiny: bool): void {
  under.box(A.RIM, x - 1, y - 1, w + 2, h + 2);
  under.pic(A.DARK, x, y, w, h);
  const compact = tiny || h < 86,
    l = x + (compact ? 6 : 34),
    r = x + w - 9,
    t = y + (compact ? 7 : 12),
    b = y + h - (tiny ? 9 : 17);
  for (let i = 0; i <= 8; i++) under.pic(A.GRID, l + ((r - l) * i + 4) / 8, t, 1, b - t + 2);
  for (let j = 0; j <= 5; j++) {
    const yy = b - ((b - t) * j + 2) / 5;
    under.pic(A.GRID, l, yy, r - l, 1);
    if (!compact && j > 0) under.text(say().num(j).s('%'), l - 5, yy - 4, GREY, 2);
  }
  readGraph();
  let lastX = l,
    lastY = graphY(0, t, b);
  for (let i = 1; i <= 120; i++) {
    const xx = l + ((r - l) * i + 60) / 120,
      yy = graphY(i, t, b);
    segment(lastX, lastY, xx, yy, b);
    lastX = xx;
    lastY = yy;
  }
  under.pic(A.LINE, r - 2, lastY - 2, 5, 5);

  if (!tiny) {
    under.text(say('8 min ago'), l, b + 5, ICE);
    under.text(say('Floating rate history'), x + w / 2, b + 5, ICE, 1);
    under.text(say('Now'), r, b + 5, ICE, 2);
  }
}
enum Layout {
  Window,
  Compact,
  Wide,
}
function ledger(x: i32, y: i32, w: i32, h: i32, layout: Layout): void {
  const dock = layout != Layout.Window,
    tight = w < 450;
  const head = layout == Layout.Compact ? 18 : layout == Layout.Wide ? 20 : 22,
    rh = (h - head) / 6,
    pad = dock ? 6 : 8;
  const bw = layout == Layout.Wide ? 78 : dock ? 70 : w < 520 ? 72 : 82,
    bx = x + w - bw - pad;
  const nh = min(dock ? 18 : 32, rh - (dock ? 4 : 6)),
    nw = (nh * 5 + 1) / 3,
    base = x + nw + 2 * pad,
    span = bx - base;
  // Reserve the widest string in each column before distributing the remaining space.
  const fw = tight ? 32 : 54,
    vw = tight ? 46 : 68,
    tw = tight ? 32 : 46;
  const free = span - 37 - fw - vw - tw;
  const ca = base + 37 + free / 5,
    cb = base + 37 + fw + (2 * free) / 5;
  const cf = base + 37 + fw + vw + (3 * free) / 5,
    cc = base + 37 + fw + vw + tw + (4 * free) / 5;
  if (!dock) under.box(A.EDGE, x - 1, y - 1, w + 2, h + 2);
  under.pic(A.TOP, x, y, w, head - 1);
  under.pic(A.EDGE, x, y + head - 1, w, 1);
  const ty = y + (head - 9) / 2;
  under.text(say('Price'), ca, ty, YELLOW, 2);
  under.text(say(tight ? 'Fixed' : 'Fixed rate'), cb, ty, YELLOW, 2);
  under.text(say(tight ? 'Floating' : 'Floating rate'), cf, ty, YELLOW, 2);
  under.text(say(portfolio ? (tight ? 'Left' : 'Time left') : 'Term'), cc, ty, YELLOW, 2);
  for (let i = 0; i < 6; i++) {
    const e = portfolio ? (i < count ? book[i] : 0) : list[i];
    const a = y + head + ((h - head) * i + 3) / 6,
      b = y + head + ((h - head) * (i + 1) + 3) / 6,
      cy = (a + b) / 2;
    const loan = debt(e),
      sel = marked != 0 && id(e) == marked,
      hit = hot == ROW + i || hot == TRADE + i;
    const fresh = !portfolio && listed(e) >= 0 && now / TICKS - listed(e) < 3 && !own(id(e));
    under.pic(sel ? A.SEL : hit ? A.HOT : i % 2 == 0 ? A.EVEN : A.ODD, x, a, w, b - a - 1);
    under.pic(A.RULE, x, b - 1, w, 1);
    rows[i] = e;
    ops[i] = -1;
    if (e == 0) continue;
    if (sel || hit) under.pic(A.LINE, x, a, 2, b - a - 1);
    if (fresh) {
      under.pic(A.GOLD, x, a, w, 1);
      under.pic(A.GOLD, x, b - 1, w, 1);
      under.pic(A.NEW, x + pad, cy - 8, nw, 16);
      under.text(say('NEW'), x + pad + nw / 2, cy - 5, YELLOW, 1);
    } else under.pic(dock ? (loan ? A.SMALLR : A.SMALLB) : loan ? A.BILLR : A.BILLB, x + pad, cy - nh / 2, nw, nh);
    const rem = term(e) * MINUTE - (portfolio ? now - bought[i] : 0),
      late = rem <= 0;
    const price =
      loan && portfolio ? owed(e, balance[i], bought[i], settled, now, rate) : quote(e, rate, demand, rem);
    prices[i] = price;
    const viewHeld = !portfolio && own(id(e)),
      full = !portfolio && !viewHeld && count == 6;
    const poor = !viewHeld && (portfolio ? loan : !loan) && cash < price;
    const action = portfolio ? (loan ? REPAY : SELL) : loan ? BORROW : LEND;
    ops[i] = viewHeld ? 0 : late || poor || full ? -1 : action;
    const label = viewHeld
      ? 'Held'
      : full
        ? 'Full'
        : portfolio
          ? loan
            ? 'Repay'
            : 'Sell'
          : loan
            ? 'Borrow'
            : 'Lend';
    const usable = ops[i] >= 0 && pending == 0;
    under.text(say(loan && portfolio && !late ? '~' : '').money(price), ca, cy - 5, WHITE, 2);
    under.text(late ? say('-') : pct(fixed(e)), cb, cy - 5, loan ? RED : GREEN, 2);
    const variable = floats(e);
    under.text(
      !variable ? say('None') : late ? say('Yes') : pct(rate, true),
      cf,
      cy - 5,
      variable ? BLUE : GREY,
      2
    );
    under.text(
      late
        ? say('DUE')
        : portfolio
          ? say().clock((rem + 59) / 60)
          : say()
              .num(term(e))
              .s(' min'),
      cc,
      cy - 5,
      late ? RED : ICE,
      2
    );
    holds.put(ROW + i, x, a, bx - x, b - a);
    const bh = min(dock ? 20 : 26, b - a - 3);
    key(
      TRADE + i,
      dock ? (loan ? A.DR : A.DB) : loan ? A.RED : A.BLUE,
      bx,
      a + (b - a - bh) / 2,
      bw,
      bh,
      say(label),
      usable
    );
  }
  if (portfolio && count == 0) {
    under.text(say('No bonds held'), x + w / 2, y + head + rh * 2, ICE, 1);
    key(EMPTY, A.BLUE, x + w / 2 - 54, y + head + rh * 3, 108, 22, say('View market'));
  }
}
function windowed(): void {
  const x = wx,
    y = wy,
    w = ww,
    h = wh;
  border(x, y, w, h);
  holds.put(BASE, x, y, w, h);
  holds.put(TOP, x + 5, y + 5, w - 10, 30);
  const tabW = w >= 540 ? 68 : 60;
  under.pic(A.HEAD, x + 5, y + 5, w - 10, 30);
  under.pic(A.EVEN, x + 11, y + 8, 121, 24);
  under.text(say('Treasury'), x + 71, y + 15, YELLOW, 1);
  tabs(x + w - 96 - 2 * tabW, y + 8, tabW, 24);
  holds.press(TURN, A.DOWN, x + w - 59, y + 8, 23, 24, true, STRETCH);
  holds.press(CLOSE, A.CLOSE, x + w - 33, y + 8, 23, 24, true, STRETCH);
  const chartH = max(86, (h - 54) / 3);
  ledger(x + 9, y + 40, w - 18, h - 57 - chartH, Layout.Window);
  graph(x + 9, y + h - 12 - chartH, w - 18, chartH, false);
  holds.put(HN, x, y, w, 8);
  holds.put(HS, x, y + h - 9, w, 9);
  holds.put(HW, x, y, 9, h);
  holds.put(HE, x + w - 9, y, 9, h);
  holds.put(HNW, x, y, 18, 10);
  holds.put(HNE, x + w - 18, y, 18, 10);
  holds.put(HSW, x, y + h - 18, 18, 18);
  holds.put(HSE, x + w - 20, y + h - 18, 20, 18);
  under.pic(A.GRIP, x + w - 13, y + h - 13, 10, 10);
}
// The joint occupies only the unused part of the native bar. It never
// receives input, even when showing the prospective drop position.
function joint(layer: Shelf, x: i32): void {
  if (depth != bottom()) return;
  const y = oy + vh,
    w = jointWidth(),
    h = 16 * hud,
    line = hud / 2;
  layer.pic(A.TOP, x - w, y, w, h);
  layer.pic(A.GRAB, x - w + line, y + hud, line, h - 2 * hud);
  layer.pic(A.DARK, x - 2 * line, y + hud, line, h - 2 * hud);
}
function docked(): void {
  const x = dx,
    w = dw,
    y = stripY(),
    wide = w >= WITH_CHART;
  joint(under, x);
  under.pic(A.DOCK, x, y, w, RISE);
  holds.put(BASE, x, y, w, RISE);
  holds.put(HN, x + 5, y, w - 10, 20);
  holds.put(HW, x, y, 5, RISE);
  if (!onRail()) holds.put(HE, x + w - 5, y, 5, RISE);

  // The entire chart is a drag surface. Keep the controls and their hit
  // boxes in that column so the last offer uses the full row beside them.
  const controls = wide ? min(244, w - STRIP - 4) : w,
    footer = y + (wide ? 128 : 134),
    buttonH = wide ? 24 : 21,
    buttonY = footer + (wide ? 3 : 2);
  if (wide) {
    graph(x + 3, y + 3, controls - 6, 123, true);
    holds.put(TOP, x + 5, y + 1, controls - 5, RISE - 2);
    ledger(x + controls + 2, y + 1, w - controls - 5, RISE - 2, Layout.Wide);
  } else {
    ledger(x + 2, y + 1, w - 5, RISE - 28, Layout.Compact);
    holds.put(TOP, x + 5, footer, w - 10, 25);
    under.pic(A.EDGE, x + 1, footer - 1, w - 2, 1);
  }
  tabs(x + 6, buttonY, wide ? 68 : 60, buttonH);
  holds.press(TURN, A.UP, x + controls - 56, buttonY, 23, buttonH, true, STRETCH);
  holds.press(CLOSE, A.CLOSE, x + controls - 30, buttonY, 23, buttonH, true, STRETCH);
  under.pic(A.RIM, x, y, w, 1);
  under.pic(A.EDGE, x, y + 1, 1, RISE - 1);
  under.pic(A.EDGE, x + w - 1, y + 1, 1, RISE - 1);
}
function draw(): void {
  if (open) {
    if (small) docked();
    else windowed();
    if (drop) {
      const y = stripY();
      joint(over, dx);
      over.pic(A.DROP, dx, y, dw, RISE);
      over.box(A.LINE, dx, y, dw, RISE);
      over.stamp(say('Release to dock Treasury'), dx + dw / 2, y + 75, WHITE, 1);
    }
  }
  under.done();
  over.done();
  holds.done(how != 0 ? held : -1);
  dirty = false;
  drawn = now;
}
onStart((): void => {
  const ref = Client.lookup(NameKind.TechnoType, 'VTRDC');
  if (ref == NO_ID) {
    Client.log('Treasury type not present');
    return;
  }
  kind = TypeRef.make(NameKind.TechnoType, ref);
  queue = Client.lookup(NameKind.Sound, 'MenuBuild');
  bonus = Client.lookup(NameKind.Sound, 'Bonus');
  warning = Client.lookup(NameKind.Sound, 'GenericBeep');
  holds.warm();
  under.makePics();
  holds.add(false, true);
  holds.add(false, true);
  for (let i = 0; i < 6; i++) holds.add(true, true);
  for (let i = 0; i < 8; i++) holds.add(false, true);
  holds.button(A.CLOSE);
  holds.button(A.DOWN);
  holds.button(A.ON);
  holds.button(A.OFF);
  for (let i = 0; i < SLOTS + 1; i++) holds.button(A.BLUE);
  Node.set(holds.at(BASE), Prop.Dismissable, 2);
  under.makeWords();
  over.makePics();
  over.makeWords();
  Client.log('Treasury rates ready');
});
// A large map can exhaust a search page before any selected object is
// found. Inspect one page per render and restart when selection changes.
let scanning = false;
let after: i64 = 0,
  selected: Techno = NO_HANDLE;
onClientEvent(ClientEvent.SelectionChanged, (_: SelectionChangedEvent): void => {
  scanning = true;
  after = 0;
  selected = NO_HANDLE;
});
function scanSelection(me: i64): void {
  const page = Client.findPage(picked, selection, after);
  if (lastStatus() != Status.Ok || page.count > 1 || (page.count == 1 && selected != NO_HANDLE)) {
    scanning = false;
    selected = NO_HANDLE;
    return;
  }
  if (page.count == 1) selected = selection[0];
  after = page.next;
  scanning = after != 0;
  if (scanning || selected == NO_HANDLE) return;
  if (Client.get(selected, Prop.Type) != kind || !standing(selected, me)) return;
  center = selected;
  show(true);
}
function dismiss(): void {
  if (!open) return;
  // Clear only a confirmed single-bank selection. Another unit may be active.
  if (!scanning && selected == center && Client.get(center, Prop.Selected) != 0) Local.select(none, false);
  scanning = false;
  selected = NO_HANDLE;
  show(false);
}
onClientEvent(ClientEvent.Hover, (e: HoverEvent): void => {
  const i = holds.find(e.node);
  if (e.entered) hot = i;
  else if (hot == i) hot = -1;
  dirty = true;
});
onClientEvent(DRAG_STARTED, (e: ClientEventRecord): void => {
  held = holds.find(e.node);
  if (held < 0) return;
  const x = e.id,
    y = e.value,
    edgeHit = held >= HN && held <= HSE;
  if (!small) take(edgeHit ? EDGES[held - HN] : MOVE, x, y);
  else
    take(held == HW ? LEFT : held == HE ? RIGHT : held == HN && depth == 0 && y < stripY() + 4 ? GROW : LIFT, x, y);
  dirty = true;
});
onClientEvent(DRAG_MOVED, (e: ClientEventRecord): void => {
  if (how != 0) {
    pull(e.id, e.value);
    dirty = true;
  }
});
onClientEvent(DRAG_ENDED, (_: ClientEventRecord): void => {
  if (how != 0) {
    letGo();
    dirty = true;
  }
});
onClientEvent(ClientEvent.Click, (e: ClickEvent): void => {
  const i = holds.find(e.node);
  dirty = true;
  if (i == CLOSE) dismiss();
  else if (i == TURN) {
    small = !small;
    if (small) dock();
    hot = -1;
    remember();
  } else if (i == MARKET || i == EMPTY) {
    portfolio = false;
    marked = 0;
  } else if (i == HELD) {
    portfolio = true;
    marked = 0;
  } else if (i >= ROW && i < ROW + 6) {
    const sig = id(rows[i - ROW]);
    marked = marked == sig ? 0 : sig;
  } else if (i >= TRADE && i < TRADE + 6) transact(i - TRADE);
});
onClientEvent(ClientEvent.Dismiss, (e: DismissEvent): void => {
  if (e.node == holds.at(BASE)) dismiss();
});
function sound(n: i32): void {
  if (n != NO_ID) Local.playSound(n, NO_HANDLE);
}
onClientEvent(ClientEvent.Notify, (e: NotifyEvent): void => {
  if (e.fromMap || !result.is(e) || e.dataLen != 9) return;
  const code = <i32>e.dataAt(0),
    sig = load<i32>(e.dataPtr + 1);
  if (code <= REPAY || code >= STALE) pending = 0;
  if (code == LEND || code == BORROW) {
    marked = sig;
    sound(queue);
  } else if (code == MATURE || code == PAID || code == SELL || code == REPAY) {
    if (marked == sig) marked = 0;
    sound(bonus);
    if (code == MATURE) Local.showMessage('Treasury: Bond principal returned.', 0xa9e7ff);
    if (code == PAID) Local.showMessage('Treasury: Loan repaid.', 0xa9e7ff);
  } else {
    sound(warning);
    Local.showMessage(
      code == OVERDUE
        ? 'Treasury: Unpaid loan. Future income covers it.'
        : code == STALE
          ? 'Treasury: Quote changed. Select again.'
          : code == FULL
            ? 'Treasury: All six slots are occupied.'
            : code == FUNDS
              ? 'Treasury: Not enough credits.'
              : 'Treasury: Order rejected.',
      0xffbd60
    );
  }
  dirty = true;
});
onRender((_dt: f32, _alpha: f32): void => {
  if (kind == NO_HANDLE) return;
  const me = Client.viewer();
  now = Client.frame();
  if (me == NO_HANDLE) return;
  if (scanning) scanSelection(me);
  if (pending != 0 && now - sentAt >= TICKS * 5) {
    pending = 0;
    dirty = true;
  }
  if (open) {
    view();
    if (!standing(center, me)) show(false);
  }
  if (!open) {
    if (dirty) draw();
    return;
  }
  if (!known || (!dirty && now - drawn < 10 && now >= drawn)) return;
  if (!read(me)) show(false);
  draw();
});
