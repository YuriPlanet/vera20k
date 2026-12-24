export const TICKS = 60,
  MINUTE = 3600,
  SLOTS = 6,
  SCALE: i64 = 3600000;
export const LEND = 1,
  BORROW = 2,
  SELL = 3,
  REPAY = 4,
  MATURE = 5,
  PAID = 6,
  OVERDUE = 7,
  STALE = 8,
  FUNDS = 9,
  FULL = 10,
  REJECT = 11;
export const sizes: StaticArray<i32> = [1000, 1500, 2500, 3500, 5000, 6500, 7500, 10000, 12500];
export const rates: StaticArray<string> = ['TRQuote0', 'TRQuote1', 'TRQuote2', 'TRQuote3', 'TRQuote4', 'TRQuote5'];
export const books: StaticArray<string> = ['TRBook0', 'TRBook1', 'TRBook2', 'TRBook3', 'TRBook4', 'TRBook5'];
export const starts: StaticArray<string> = ['TRStart0', 'TRStart1', 'TRStart2', 'TRStart3', 'TRStart4', 'TRStart5'];
export const flows: StaticArray<string> = ['TRFlow0', 'TRFlow1', 'TRFlow2', 'TRFlow3', 'TRFlow4', 'TRFlow5'];
export const history: StaticArray<string> = [
  'TRHistory0',
  'TRHistory1',
  'TRHistory2',
  'TRHistory3',
  'TRHistory4',
  'TRHistory5',
  'TRHistory6',
  'TRHistory7',
  'TRHistory8',
  'TRHistory9',
  'TRHistory10',
  'TRHistory11',
  'TRHistory12',
  'TRHistory13',
  'TRHistory14',
];
// Tenths of one percentage point per game minute.
// Match expected coupons at the midpoint, then compensate the side taking rate risk.
export const MAX_FLOAT = 50,
  MID_FLOAT: i32 = MAX_FLOAT / 2,
  RISK_SPREAD = 2;
const FIXED_ONLY = 1 << 14;
export function floats(e: i64): bool {
  return e != 0 && ((<i32>e) & FIXED_ONLY) == 0;
}
export function baseRate(loan: bool, variable: bool): i32 {
  const target = loan ? 124 : 105;
  return variable ? target - MID_FLOAT + (loan ? -RISK_SPREAD : RISK_SPREAD) : target;
}
export function coupon(e: i64, market: i32): i32 {
  return fixed(e) + (floats(e) ? market : 0);
}
export function fixed(e: i64): i32 {
  return (<i32>e) & 127;
}
export function size(e: i64): i32 {
  return ((<i32>e) >>> 7) & 15;
}
export function face(e: i64): i32 {
  return sizes[size(e)];
}
export function term(e: i64): i32 {
  return (((<i32>e) >>> 11) & 3) * 3;
}
export function debt(e: i64): bool {
  return ((<i32>e) & 8192) != 0;
}
export function id(e: i64): i32 {
  return <i32>(e >>> 32);
}
export function listed(e: i64): i32 {
  return (id(e) >>> 3) - 200;
}
export function issue(second: i32, row: i32, f: i32, a: i32, m: i32, loan: bool, variable: bool): i64 {
  return (
    ((<i64>(((second + 200) << 3) + row + 1)) << 32) |
    (<i64>(f | (a << 7) | (m << 11) | (loan ? 8192 : 0) | (variable ? 0 : FIXED_ONLY)))
  );
}
// Discount the remaining payments at a yield in basis points per game minute.
// One settlement per second, with a partial period for mid-second sales.
// All intermediates fit in i64 even for the longest offer and largest face value.
const UNIT: i64 = 1000000000;
const SECOND_BP: i64 = 10000 * (MINUTE / TICKS);
const FIXED_PASS_THROUGH: i32 = 1; // basis points of yield per 0.1 point in the short rate
function discount(yieldBP: i64, remaining: i32): i64 {
  let periods = remaining / TICKS;
  const part = remaining % TICKS;
  const div = SECOND_BP * TICKS + yieldBP * part;
  let result = (UNIT * SECOND_BP * TICKS + div / 2) / div;
  let factor = (UNIT * SECOND_BP + (SECOND_BP + yieldBP) / 2) / (SECOND_BP + yieldBP);
  while (periods > 0) {
    if (periods & 1) result = (result * factor + UNIT / 2) / UNIT;
    periods >>= 1;
    if (periods) factor = (factor * factor + UNIT / 2) / UNIT;
  }
  return result;
}
export function quote(e: i64, rate: i32, demand: i32, remaining: i32): i32 {
  if (debt(e) || remaining <= 0) return face(e);
  // The short rate can reset every few seconds. Longer fixed yields move
  // less. For floaters, the coupon and the required yield reset together.
  const variable = floats(e);
  const yieldBP = baseRate(false, variable) * 10 + (variable ? rate * 10 : (rate - MID_FLOAT) * FIXED_PASS_THROUGH);
  const spreadBP = coupon(e, rate) * 10 - yieldBP;
  // PV of principal and the coupon annuity, expressed as a fraction of par.
  let value = UNIT;
  if (spreadBP != 0) value += (<i64>spreadBP * (UNIT - discount(yieldBP, remaining))) / yieldBP;
  value += (value * demand * remaining) / (1000 * 9 * MINUTE);
  return <i32>((value * face(e) + UNIT / 2) / UNIT);
}
// Both the client and rules calculate unpaid interest from the last settlement.
// The principal joins the running balance just once when the term ends.
export function accrued(b: i64, balance: i64, at: i32, prev: i32, now: i32, r: i32): i64 {
  const end = at + term(b) * MINUTE;
  const elapsed = max(0, min(now, end) - max(prev, at));
  balance += <i64>elapsed * face(b) * coupon(b, r);
  if (prev < end && end <= now) balance += <i64>face(b) * SCALE;
  return balance;
}
export function owed(b: i64, balance: i64, at: i32, prev: i32, now: i32, r: i32): i32 {
  const principal = now < at + term(b) * MINUTE ? face(b) : 0;
  return principal + <i32>(accrued(b, balance, at, prev, now, r) / SCALE);
}
