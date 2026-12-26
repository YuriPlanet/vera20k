import {
  Action,
  Event,
  Every,
  Find,
  GlobalVar,
  House,
  HouseVar,
  Mission,
  NO_HANDLE,
  Op,
  ProductionAllowedDecision,
  Prop,
  Rules,
  Status,
  Techno,
  Trigger,
  TypeRef,
  frame,
  get,
  lastStatus,
  onFrame,
  onMessage,
  onScenarioStart,
  random,
} from '@vera20k/sdk';
import { TRRate, TRDemand, TRClock, TRListed, TRStarted, TRCounter, TRActive, TCLiftUntil, FlightNext, FlightRecall } from './generated/vars';
import { TRResult } from './generated/notify';
import {
  TICKS,
  MINUTE,
  SLOTS,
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
  issue,
  id,
  listed,
  face,
  fixed,
  size,
  term,
  debt,
  quote,
  MAX_FLOAT,
  MID_FLOAT,
  floats,
  baseRate,
  coupon,
  accrued,
  owed,
} from '../../terms';
const offers = new Array<GlobalVar>(),
  chart = new Array<GlobalVar>();
const book = new Array<HouseVar>(),
  start = new Array<HouseVar>(),
  flow = new Array<HouseVar>();
for (let i = 0; i < SLOTS; i++) {
  offers.push(new GlobalVar(rates[i]));
  book.push(new HouseVar(books[i]));
  start.push(new HouseVar(starts[i]));
  flow.push(new HouseVar(flows[i]));
}
for (let i = 0; i < 15; i++) chart.push(new GlobalVar(history[i]));
const houses = new StaticArray<i64>(256),
  all = Find.houses(),
  order = new StaticArray<i32>(6);
const msg = new Uint8Array(9);
function tell(me: House, reason: i32, sig: i32 = 0, amount: i32 = 0): void {
  msg[0] = <u8>reason;
  store<i32>(msg.dataStart + 1, sig);
  store<i32>(msg.dataStart + 5, amount);
  TRResult.send(me, msg);
}
// RADAR also includes the Soviet radar and Yuri's Psychic Radar. Keep the
// native country, tech level and build limit checks, then narrow this one
// building to a completed Allied airfield. The US uses a separate HQ type.
const airfields = Find.objects()
  .where(Prop.OnMap, Op.Eq, 1)
  .where(Prop.Health, Op.Gt, 0)
  .where(Prop.UnderConstruction, Op.Eq, 0)
  .where(Prop.Mission, Op.Ne, Mission.Selling);
let alliedHQ: TypeRef = NO_HANDLE;
let americanHQ: TypeRef = NO_HANDLE;

function hasAirfield(me: House, kind: TypeRef): bool {
  return kind != NO_HANDLE && airfields.ownedBy(me).ofType(kind).first() != NO_HANDLE;
}

function requireAirfield(d: ProductionAllowedDecision): void {
  // Repeat a native refusal explicitly so direct orders and the sidebar agree.
  if (d.native == 0 || (!hasAirfield(d.house, alliedHQ) && !hasAirfield(d.house, americanHQ))) {
    d.setResult(0);
  }
}

onScenarioStart((): void => {
  const center = Rules.technoType('VTRDC');
  if (center == NO_HANDLE) return;
  alliedHQ = Rules.technoType('GAAIRC');
  americanHQ = Rules.technoType('AMRADR');
  Trigger.on(Event.ProductionAllowed).bind(center).decideSync(requireAirfield);
});

function validCenter(me: House, site: Techno): bool {
  if (me == NO_HANDLE || site == NO_HANDLE || House.isDefeated(me) || lastStatus() != Status.Ok) return false;
  const type = Rules.technoType('VTRDC');
  if (type == NO_HANDLE || Techno.typeRef(site) != type || Techno.owner(site) != me) return false;
  if (Techno.health(site) <= 0 || get(site, Prop.OnMap) != 1) return false;
  if (get(site, Prop.UnderConstruction) != 0 || lastStatus() != Status.Ok) return false;
  const mission = Techno.mission(site);
  return lastStatus() == Status.Ok && mission != Mission.Selling && mission != Mission.Construction;
}

function runLift(site: Techno, now: i32): void {
  // Each bank keeps its own trip, even across a capture. Damaged banks
  // keep trading with the cage parked. Neither case changes the transaction.
  if (now >= TCLiftUntil.get(site) && 2 * Techno.health(site) > get(site, Prop.Strength)) {
    const lift = Rules.anim('VTLIFT');
    if (lift >= 0 && Action.attachAnim(site, lift) == Status.Ok) {
      TCLiftUntil.set(site, now + 90);
    }
  }
}

// Bit zero chooses the direction, bit one chooses a floating component.
function kind(e: i64): i32 {
  return (debt(e) ? 1 : 0) | (floats(e) ? 2 : 0);
}
function create(r: i32, sec: i32, category: i32): void {
  const loan = (category & 1) != 0,
    variable = (category & 2) != 0;
  let mask = 0;
  for (let i = 0; i < SLOTS; i++) {
    const b = offers[i].get();
    if (b) mask |= 1 << size(b);
  }
  let n = random(0, 8);
  while ((mask & (1 << n)) != 0) n = (n + 1) % 9;
  const center = baseRate(loan, variable);
  let f = center + random(-3, 3);
  for (let i = 0; i < SLOTS; i++)
    if (fixed(offers[i].get()) == f) {
      f = f == center + 3 ? center - 3 : f + 1;
      i = -1;
    }
  offers[r].set(issue(sec, r, f, n, random(1, 3), loan, variable));
}
// The chart holds one sample every four seconds. Compare the current rate
// with the sample 17-20 seconds ago so the trend and the chart cannot drift apart.
const SAMPLE_SECONDS = 4,
  HISTORY_SAMPLES = 120,
  TREND_SAMPLES = 5;
function nextRate(rate: i32, past: i32): i32 {
  if (random(0, 99) >= 22) return rate;
  // A recent rise favours another rise. Farther from the midpoint the pull
  // back gets stronger. Neither direction is guaranteed, even at the edges.
  const momentum = min(36, max(-36, (rate - past) * 10));
  const up = min(92, max(8, 50 + momentum + 2 * (MID_FLOAT - rate)));
  const direction = random(0, 99) < up ? 1 : -1;
  // Rates are tenths of one percentage point. Occasionally take a larger step.
  const step = random(0, 99) < 8 ? random(5, 8) : random(1, 4);
  return min(MAX_FLOAT, max(0, rate + direction * step));
}
function startRates(): void {
  // Build the opening history forwards using the same steps as live play.
  const recent = new StaticArray<i32>(TREND_SAMPLES);
  let rate = MID_FLOAT,
    packed: i64 = 0;
  for (let i = 0; i < HISTORY_SAMPLES; i++) {
    const slot = i % TREND_SAMPLES;
    const past = i < TREND_SAMPLES ? MID_FLOAT : recent[slot];
    for (let j = 0; j < SAMPLE_SECONDS; j++) rate = nextRate(rate, past);
    recent[slot] = rate;
    packed |= (<i64>rate) << ((i % 8) * 8);
    if (i % 8 == 7) {
      chart[i / 8].set(packed);
      packed = 0;
    }
  }
  TRRate.set(rate);
}
function advanceRate(sec: i32, old: i32): i32 {
  const sample = (sec - 1) / SAMPLE_SECONDS;
  const ago = (sample + HISTORY_SAMPLES - TREND_SAMPLES) % HISTORY_SAMPLES;
  const past = <i32>((chart[ago / 8].get() >> ((ago % 8) * 8)) & 255);
  const rate = nextRate(old, past);
  if (rate != old) TRRate.set(rate);
  if (sec % SAMPLE_SECONDS == 0) {
    const ix = sample % HISTORY_SAMPLES,
      k = ix / 8,
      shift = (ix % 8) * 8;
    chart[k].set((chart[k].get() & ~((<i64>255) << shift)) | ((<i64>rate) << shift));
  }
  return rate;
}

function begin(now: i32): void {
  // Shuffle one of each contract and two unconstrained offers.
  for (let i = 0; i < SLOTS; i++) order[i] = i < 4 ? i : random(0, 3);
  for (let i = SLOTS - 1; i >= 0; i--) {
    const j = i == 0 ? 0 : random(0, i);
    create(i, -random(9, 117), order[j]);
    order[j] = order[i];
  }
  startRates();
  TRClock.set(now);
  TRListed.set(-8);
  TRStarted.set(1);
}
const weights = new StaticArray<i32>(6);
function update(sec: i32): void {
  const old = <i32>TRRate.get();
  const r = advanceRate(sec, old);
  // A demand shock on the same tick could hide or reverse the rate move.
  // Consume the same draw so the rest of the market follows the same path.
  if (random(0, 99) < 17) {
    const shock = random(-8, 8);
    if (r == old) TRDemand.set(min(26, max(-26, (<i32>TRDemand.get() * 83) / 100 + shock)));
  }
  const quiet = sec - <i32>TRListed.get();
  if (quiet < 3 || random(0, 999) >= min(360, 53 + abs(old - r) * 11 + max(0, quiet - 10) * 7)) return;
  let sum = 0;
  for (let i = 0; i < SLOTS; i++) {
    weights[i] = min(300, max(0, sec - listed(offers[i].get()) - 6));
    sum += weights[i];
  }
  if (sum == 0) return;
  let dart = random(0, sum - 1),
    ix = 0;
  while (ix < 5 && dart >= weights[ix]) {
    dart -= weights[ix];
    ix++;
  }
  // Keep at least one fixed and one floating offer on each side.
  let represented = 0;
  for (let i = 0; i < SLOTS; i++) if (i != ix) represented |= 1 << kind(offers[i].get());
  create(ix, sec, represented == 15 ? random(0, 3) : kind(offers[ix].get()));
  TRListed.set(sec);
}
function moveCash(me: House, delta: i32): bool {
  if (delta == 0) return true;
  const balance = House.money(me);
  return (
    lastStatus() == Status.Ok &&
    balance + delta >= 0 &&
    balance + delta <= 2147483647 &&
    Action.addMoney(me, delta) == Status.Ok
  );
}
function clear(me: House, i: i32): void {
  book[i].set(me, 0);
  start[i].set(me, 0);
  flow[i].set(me, 0);
  TRActive.set(me, TRActive.get(me) - 1);
  TRCounter.set(TRCounter.get() - 1);
}
function pay(me: House, i: i32, prev: i32, now: i32, r: i32): void {
  const b = book[i].get(me),
    loan = debt(b);
  const end = <i32>start[i].get(me) + term(b) * MINUTE;
  let amount = accrued(b, flow[i].get(me), <i32>start[i].get(me), prev, now, r);
  const value = <i32>(amount / SCALE);
  const paid = loan ? min(value, <i32>max<i64>(0, House.money(me))) : value;
  if (paid > 0 && moveCash(me, loan ? -paid : paid)) amount -= <i64>paid * SCALE;
  if (now >= end && amount < SCALE) {
    clear(me, i);
    tell(me, loan ? PAID : MATURE, id(b), face(b));
    return;
  }
  flow[i].set(me, amount);
  if (loan && prev < end && now >= end) tell(me, OVERDUE, id(b), <i32>(amount / SCALE));
}
function service(me: House, prev: i32, now: i32, r: i32): void {
  if (TRActive.get(me) <= 0) return;
  let loans = 0;
  for (let i = 0; i < SLOTS; i++) {
    const b = book[i].get(me);
    if (b == 0) continue;
    if (!debt(b)) {
      pay(me, i, prev, now, r);
      continue;
    }
    let j = loans;
    while (j > 0 && start[order[j - 1]].get(me) > start[i].get(me)) {
      order[j] = order[j - 1];
      j--;
    }
    order[j] = i;
    loans++;
  }
  for (let j = 0; j < loans; j++) pay(me, order[j], prev, now, r);
}
function refresh(now: i32): void {
  if (TRStarted.get() == 0) {
    begin(now);
    return;
  }
  const prev = <i32>TRClock.get();
  if (now / TICKS <= prev / TICKS) return;
  const r = <i32>TRRate.get();
  if (TRCounter.get() > 0) {
    let after: i64 = 0;
    do {
      const p = all.page(houses, after);
      if (lastStatus() != Status.Ok) return;
      after = p.next;
      for (let k = 0; k < p.count; k++) service(houses[k], prev, now, r);
    } while (after != 0);
  }
  TRClock.set(now);
  update(now / TICKS);
}
onFrame(new Every(1), (): void => {
  refresh(frame());
});
onMessage((me: House, data: Uint8Array): void => {
  // One order for a flight, followed by its aircraft creation numbers.
  // The panel sends AA, ground, bomb or recall through the mod command stream.
  if (data.length >= 6 && data.length % 4 == 2 && data[0] == 70) {
    const order = data[1];
    if (order > 3 || me == NO_HANDLE || House.isDefeated(me) || lastStatus() != Status.Ok) return;
    const harrier = Rules.technoType('ORCA'), eagle = Rules.technoType('BEAG');
    for (let i = 2; i < data.length; i += 4) {
      const jet = <i64>load<u32>(data.dataStart + i);
      if (jet == NO_HANDLE || Techno.owner(jet) != me || lastStatus() != Status.Ok) continue;
      const kind = Techno.typeRef(jet);
      if (kind == NO_HANDLE || (kind != harrier && kind != eagle)) continue;
      if (Techno.health(jet) <= 0 || get(jet, Prop.OnMap) != 1 || lastStatus() != Status.Ok) continue;
      if (order == 3) FlightRecall.set(jet, 1);
      else FlightNext.set(jet, order);
    }
    return;
  }
  if (data.length != 17 || me == NO_HANDLE) return;
  const op = <i32>data[0],
    fingerprint = load<i32>(data.dataStart + 9),
    quoted = load<i32>(data.dataStart + 13);
  const site = load<i64>(data.dataStart + 1);
  if ((op != LEND && op != BORROW && op != SELL && op != REPAY) || !validCenter(me, site)) {
    tell(me, REJECT);
    return;
  }
  const now = frame();
  refresh(now);
  const r = <i32>TRRate.get(),
    d = <i32>TRDemand.get();
  let empty = -1,
    held = -1;
  for (let j = 0; j < SLOTS; j++) {
    const b = book[j].get(me);
    if (!b && empty < 0) empty = j;
    if (b && id(b) == fingerprint) held = j;
  }
  if (op == LEND || op == BORROW) {
    if (empty < 0) {
      tell(me, FULL);
      return;
    }
    const row = (fingerprint & 7) - 1;
    if (row < 0 || row >= 6 || held >= 0) {
      tell(me, STALE);
      return;
    }
    const e = offers[row].get();
    if (!e || id(e) != fingerprint || debt(e) != (op == BORROW)) {
      tell(me, STALE);
      return;
    }
    const cost = quote(e, r, d, term(e) * MINUTE);
    if (cost != quoted) {
      tell(me, STALE);
      return;
    }
    if (!moveCash(me, debt(e) ? cost : -cost)) {
      tell(me, FUNDS);
      return;
    }
    book[empty].set(me, e);
    start[empty].set(me, now);
    flow[empty].set(me, 0);
    TRActive.set(me, TRActive.get(me) + 1);
    TRCounter.set(TRCounter.get() + 1);
    runLift(site, now);
    tell(me, op, fingerprint, cost);
    return;
  }
  if (held < 0) {
    tell(me, STALE);
    return;
  }
  const e = book[held].get(me),
    end = <i32>start[held].get(me) + term(e) * MINUTE;
  if (debt(e) != (op == REPAY) || end <= now) {
    tell(me, STALE);
    return;
  }
  const prev = <i32>TRClock.get(),
    at = <i32>start[held].get(me);
  const unpaid = flow[held].get(me);
  let cost: i32;
  if (op == REPAY) {
    cost = owed(e, unpaid, at, prev, now, r);
    // Interest continues in transit. Never accept an estimate farther away
    // than one settlement interval, or below the unpaid principal.
    const interval = <i32>((<i64>face(e) * coupon(e, r) * TICKS + SCALE - 1) / SCALE);
    if (quoted < face(e) || abs(<i64>quoted - cost) > interval) {
      tell(me, STALE);
      return;
    }
  } else {
    const price = quote(e, r, d, end - now);
    if (abs(<i64>quoted - price) > 1) {
      tell(me, STALE);
      return;
    }
    cost = price + <i32>(accrued(e, unpaid, at, prev, now, r) / SCALE);
  }
  if (!moveCash(me, debt(e) ? -cost : cost)) {
    tell(me, FUNDS);
    return;
  }
  clear(me, held);
  runLift(site, now);
  tell(me, op, fingerprint, cost);
});
