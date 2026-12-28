// =========================================================================
// VERA20k Quick Team Setup & Bulk Seat Actions
// Ported faithfully from vera20k `src/ui/team_tools.rs` and
// `src/ui/skirmish_shell/state/team_starts.rs` so Skirmish and Online Rooms
// share identical team presets, OS/strength balancing, hue-circle team
// colors, distance-based team starts, and bulk seat actions.
// =========================================================================

import type { StockRoomMode } from '../state/catalog';

/** Matches YR spawn.ini `[HouseHandicaps]` (`0` = Brutal/Hard, `1` = Normal/Medium, `2` = Easy, `3` = VERA AI). */
export type AiDifficultyCode = 0 | 1 | 2 | 3;

export type SeatActionId =
  | 'fill-easy'
  | 'fill-normal'
  | 'fill-hard'
  | 'fill-vera'
  | 'fill-random'
  | 'add-4-ai'
  | 'add-8-ai'
  | 'close-all'
  | 'open-closed'
  | 'remove-ai';

export type TeamPresetId =
  | 'players-vs-ai'
  | 'ai-teams-2'
  | 'ai-teams-3'
  | 'ai-teams-4'
  | 'free-for-all';

export type TeamToolId = 'starts' | 'colors' | 'balance' | TeamPresetId;
export const TEAM_SIDE_PRESETS = ['west-east', 'north-south'] as const;
export type TeamSidePreset = typeof TEAM_SIDE_PRESETS[number];
export type SkirmishTeamToolId = TeamToolId | TeamSidePreset;

export type ToolRefusal =
  | 'two-teams-needed'
  | 'no-players'
  | 'no-ai'
  | 'few-ai-2'
  | 'few-ai-3'
  | 'few-ai-4'
  | 'no-free-team'
  | 'mode-needs-teams'
  | 'map-starts-needed'
  | 'starts-aligned';

export interface TeamSeatView {
  isAi: boolean;
  /** `>= 0` for Team A/B/..., `-1` for No Team (FFA). */
  team: number;
}

export interface SeatCounts {
  open: number;
  closed: number;
  ai: number;
  closable: boolean;
  aiAllowed: boolean;
}

export interface SeatActionItem {
  id: SeatActionId;
  enabled: boolean;
}

export interface ColorEntry {
  index: number;
  hex: string;
}

export interface SpawnPoint {
  /** 1-based waypoint number shown on the map preview. */
  n: number;
  /** Horizontal percentage `[0..100]` or cell coordinate. */
  x: number;
  /** Vertical percentage `[0..100]` or cell coordinate. */
  y: number;
}

export const TEAM_PRESET_IDS: readonly TeamPresetId[] = [
  'players-vs-ai',
  'ai-teams-2',
  'ai-teams-3',
  'ai-teams-4',
  'free-for-all',
];

const RETAIL_COLOR_COUNT = 8;
const HUES = 255;
const TRY_EVERY_SEATING_UP_TO = 8;

/** How Balance weighs a seat in Skirmish (matching VERA20k `team_menus.rs`):
 *  human = 3 (Hard), Brutal/Hard = 3, Medium/Normal = 2, Easy = 1. */
export function skirmishSeatStrength(isAi: boolean, aiDifficulty: number): number {
  if (!isAi) return 3;
  if (aiDifficulty === 2) return 1;
  if (aiDifficulty === 1) return 2;
  return 3;
}

/** Draws a random AI difficulty (`0` Brutal, `1` Medium, `2` Easy). */
export function drawRandomDifficulty(rand: () => number = Math.random): AiDifficultyCode {
  const bucket = Math.floor(Math.max(0, Math.min(0.999999, rand())) * 3);
  if (bucket === 0) return 2;
  if (bucket === 1) return 1;
  return 0;
}

/** Shared by room and offline bulk actions. Random keeps the original difficulty mix. */
export function fillDifficulty(action: SeatActionId): AiDifficultyCode {
  switch (action) {
    case 'fill-easy': return 2;
    case 'fill-hard': return 0;
    case 'fill-vera': return 3;
    case 'fill-random': return drawRandomDifficulty();
    default: return 1;
  }
}

/** Maps launcher AI difficulty code (`0/1/2/3`) to VERA20k v4 protocol `AiDifficulty` enum string. */
export function aiDifficultyToWireName(diff: number | undefined): 'Easy' | 'Normal' | 'Hard' | 'Vera' {
  if (diff === 3) return 'Vera';
  if (diff === 0) return 'Hard';
  if (diff === 2) return 'Easy';
  return 'Normal';
}

/** Parses VERA20k v4 protocol `AiDifficulty` wire string back to launcher code (`0/1/2/3`). */
export function wireNameToAiDifficulty(raw: unknown): AiDifficultyCode {
  const s = String(raw ?? '').trim().toLowerCase();
  if (s === 'hard' || s === 'brutal' || s === '0') return 0;
  if (s === 'easy' || s === '2') return 2;
  if (s === 'vera' || s === '3') return 3;
  return 1;
}

/** Synthetic OpenSkill rating for AI seats based on difficulty (for room OS balance). */
export function aiDifficultyToOs(diff: AiDifficultyCode): number {
  if (diff === 0 || diff === 3) return 26;
  if (diff === 2) return 14;
  return 20;
}

/** Distinct team indices (`>= 0`) currently in use, sorted ascending. */
export function teamsInUse(seats: readonly TeamSeatView[]): number[] {
  const seen = new Set<number>();
  for (const s of seats) {
    if (s.team >= 0) seen.add(s.team);
  }
  return [...seen].sort((a, b) => a - b);
}

/** Bulk Seat Actions list with enabled flags (matching VERA20k `seat_actions`). */
export function getSeatActions(counts: SeatCounts): SeatActionItem[] {
  const items: SeatActionItem[] = [];
  if (counts.open > 0) {
    items.push(
      { id: 'fill-easy', enabled: counts.aiAllowed },
      { id: 'fill-normal', enabled: counts.aiAllowed },
      { id: 'fill-hard', enabled: counts.aiAllowed },
      { id: 'fill-vera', enabled: counts.aiAllowed },
      { id: 'fill-random', enabled: counts.aiAllowed }
    );
    if (counts.closable) {
      items.push({ id: 'close-all', enabled: true });
    }
  }
  if (counts.closed > 0) {
    items.push({ id: 'open-closed', enabled: true });
  }
  if (counts.ai > 0) {
    items.push({ id: 'remove-ai', enabled: true });
  }
  return items;
}

/**
 * Computes per-seat team assignments for a Quick Team Preset (`null` = keep existing team,
 * `-1` = No Team / FFA), or returns a `ToolRefusal` explaining why the preset is unavailable.
 */
export function computePresetTeams(
  preset: TeamPresetId,
  seats: readonly TeamSeatView[],
  mustAlly: boolean,
  maxTeams: number
): { ok: true; teams: (number | null)[] } | { ok: false; refusal: ToolRefusal } {
  const players = seats.filter((s) => !s.isAi).length;
  const ais = seats.length - players;

  if (preset === 'free-for-all') {
    if (mustAlly) return { ok: false, refusal: 'mode-needs-teams' };
    return { ok: true, teams: seats.map(() => -1) };
  }

  if (preset === 'players-vs-ai') {
    if (players === 0) return { ok: false, refusal: 'no-players' };
    if (ais === 0) return { ok: false, refusal: 'no-ai' };
    if (maxTeams < 2) return { ok: false, refusal: 'no-free-team' };
    return {
      ok: true,
      teams: seats.map((s) => (s.isAi ? 1 : 0)),
    };
  }

  const count = preset === 'ai-teams-2' ? 2 : preset === 'ai-teams-3' ? 3 : 4;
  if (ais < count) {
    const refusal: ToolRefusal =
      count === 2 ? 'few-ai-2' : count === 3 ? 'few-ai-3' : 'few-ai-4';
    return { ok: false, refusal };
  }
  if (count > maxTeams) {
    return { ok: false, refusal: 'no-free-team' };
  }

  let dealt = 0;
  const basePerTeam = Math.floor(ais / count);
  const remainder = ais % count;
  const teams = seats.map((s) => {
    if (!s.isAi) return null;
    let assigned = count - 1;
    for (let team = 0; team < count; team++) {
      const through = team + 1;
      if (dealt < through * basePerTeam + Math.min(through, remainder)) {
        assigned = team;
        break;
      }
    }
    dealt++;
    return assigned;
  });

  return { ok: true, teams };
}

/**
 * Solo presets sort the occupied pins on the preview, where x grows to the right
 * and y grows down. Preserve the first claim on each actual waypoint. Fill any
 * remaining seats from the outer edges, counting existing picks on each side.
 * Once the starts are known, Team A gets the left or top half (and the odd seat).
 */
export function planTeamSides(
  tool: TeamSidePreset,
  spawns: readonly SpawnPoint[],
  picks: readonly number[],
  maxTeams: number
): { ok: true; starts: number[]; teams: number[] } | { ok: false; refusal: ToolRefusal } {
  if (maxTeams < 2) return { ok: false, refusal: 'no-free-team' };
  if (picks.length < 2) return { ok: false, refusal: 'no-ai' };

  const byNumber = new Map(spawns.map((p) => [p.n, p]));
  if (
    spawns.length < picks.length || byNumber.size !== spawns.length ||
    spawns.some(({ n, x, y }) => !Number.isSafeInteger(n) || n < 1 || !Number.isFinite(x) || !Number.isFinite(y))
  ) {
    return { ok: false, refusal: 'map-starts-needed' };
  }
  const axis = tool === 'west-east' ? 'x' : 'y';
  const cross = axis === 'x' ? 'y' : 'x';
  const compare = (a: SpawnPoint, b: SpawnPoint) =>
    a[axis] - b[axis] || a[cross] - b[cross] || a.n - b.n;
  const ordered = [...spawns].sort(compare);
  const taken = new Set<number>();
  const kept = picks.map((n) => {
    const pin = byNumber.get(n);
    if (!pin || taken.has(n)) return null;
    taken.add(n);
    return pin;
  });

  const teamASize = Math.ceil(picks.length / 2);
  const takenOnA = ordered.slice(0, Math.ceil(ordered.length / 2)).filter((p) => taken.has(p.n)).length;
  const free = ordered.filter((p) => !taken.has(p.n));
  const missing = picks.length - taken.size;
  const fromA = Math.min(missing, Math.max(0, teamASize - takenOnA));
  const fromB = missing - fromA;
  const fill = [...free.slice(0, fromA), ...free.slice(free.length - fromB)];
  let next = 0;
  const assigned = kept.map((pin) => pin ?? fill[next++]);
  // A tie across the midpoint can put every seat on one edge. Move only
  // an automatically filled seat when an opposite edge is still free.
  const coordinate = assigned[0][axis];
  if (assigned.every((pin) => pin[axis] === coordinate)) {
    const auto = kept.indexOf(null);
    const opposite = ordered[0][axis] === coordinate ? ordered[ordered.length - 1] : ordered[0];
    if (auto < 0 || opposite[axis] === coordinate) return { ok: false, refusal: 'starts-aligned' };
    assigned[auto] = opposite;
  }
  const sorted = [...assigned].sort(compare);
  const teamA = new Set(sorted.slice(0, teamASize).map((p) => p.n));
  const starts = assigned.map((p) => p.n);
  return { ok: true, starts, teams: starts.map((n) => teamA.has(n) ? 0 : 1) };
}

/** Computes unavailability refusals for all Quick Team Setup menu items. */
export function getTeamToolRefusals(
  seats: readonly TeamSeatView[],
  mustAlly: boolean,
  maxTeams: number
): Record<TeamToolId, ToolRefusal | null> {
  const activeTeams = teamsInUse(seats);
  const result: Record<TeamToolId, ToolRefusal | null> = {
    starts: seats.length < 2 ? 'no-ai' : null,
    colors: activeTeams.length < 2 ? 'two-teams-needed' : null,
    balance: seats.length < 2 ? 'no-ai' : maxTeams < 2 ? 'no-free-team' : null,
    'players-vs-ai': null,
    'ai-teams-2': null,
    'ai-teams-3': null,
    'ai-teams-4': null,
    'free-for-all': null,
  };
  for (const preset of TEAM_PRESET_IDS) {
    const check = computePresetTeams(preset, seats, mustAlly, maxTeams);
    result[preset] = check.ok ? null : check.refusal;
  }
  return result;
}

/**
 * Balances `ratings` across `teamCount` teams (`0..teamCount-1`), keeping team sizes within 1,
 * minimizing max-minus-min rating spread, and breaking ties by keeping as many seats on their
 * `current` team as possible. Matches VERA20k `team_tools::balance_teams`.
 */
export function balanceTeams(
  ratings: readonly number[],
  current: readonly (number | null)[],
  teamCount: number
): number[] {
  const n = ratings.length;
  if (teamCount <= 0 || n === 0) return [];
  if (teamCount === 1) return Array(n).fill(0);

  const sizes = Array.from(
    { length: teamCount },
    (_, team) => Math.floor(n / teamCount) + (team < n % teamCount ? 1 : 0)
  );

  // Exact optimal search for 2 teams up to 16 seats
  if (teamCount === 2 && n <= 16) {
    const totalMasks = 1 << n;
    let bestSpread = Infinity;
    let bestKept = -1;
    let bestMask = 0;

    for (let mask = 0; mask < totalMasks; mask++) {
      // Count bits set (team 1 count)
      let ones = 0;
      let tmp = mask;
      while (tmp) {
        tmp &= tmp - 1;
        ones++;
      }
      const onA = n - ones;
      if (onA !== sizes[0] && onA !== sizes[1]) continue;

      let sum0 = 0;
      let sum1 = 0;
      let kept = 0;
      for (let i = 0; i < n; i++) {
        const team = (mask >> i) & 1;
        if (team === 0) sum0 += ratings[i];
        else sum1 += ratings[i];
        if (current[i] === team) kept++;
      }
      const spread = Math.abs(sum0 - sum1);
      if (spread < bestSpread - 1e-9 || (Math.abs(spread - bestSpread) <= 1e-9 && kept > bestKept)) {
        bestSpread = spread;
        bestKept = kept;
        bestMask = mask;
      }
    }

    return Array.from({ length: n }, (_, i) => (bestMask >> i) & 1);
  }

  // Greedy strongest-first onto weakest team with room
  const order = Array.from({ length: n }, (_, i) => i).sort(
    (a, b) => ratings[b] - ratings[a] || a - b
  );
  const teams = Array<number>(n).fill(0);
  const sums = Array<number>(teamCount).fill(0);
  const filled = Array<number>(teamCount).fill(0);

  for (const seat of order) {
    let bestTeam = 0;
    let bestSum = Infinity;
    let bestSame = false;
    for (let team = 0; team < teamCount; team++) {
      if (filled[team] >= sizes[team]) continue;
      const same = current[seat] === team;
      if (
        sums[team] < bestSum - 1e-9 ||
        (Math.abs(sums[team] - bestSum) <= 1e-9 && same && !bestSame)
      ) {
        bestTeam = team;
        bestSum = sums[team];
        bestSame = same;
      }
    }
    teams[seat] = bestTeam;
    sums[bestTeam] += ratings[seat];
    filled[bestTeam]++;
  }

  return teams;
}

/** Converts `#RRGGBB` hex string to VERA20k `[0..254]` HSV hue integer (0 = red). */
export function hexToHue255(hex: string): number {
  const clean = hex.replace(/^#/, '').trim();
  const full =
    clean.length === 3
      ? clean
          .split('')
          .map((ch) => ch + ch)
          .join('')
      : clean;
  if (full.length !== 6) return 0;
  const r = parseInt(full.slice(0, 2), 16) / 255;
  const g = parseInt(full.slice(2, 4), 16) / 255;
  const b = parseInt(full.slice(4, 6), 16) / 255;
  if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b)) return 0;

  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  if (delta < 1e-6) return 0;

  let h = 0;
  if (max === r) h = ((g - b) / delta) % 6;
  else if (max === g) h = (b - r) / delta + 2;
  else h = (r - g) / delta + 4;

  const norm = ((h / 6) % 1 + 1) % 1;
  return Math.round(norm * HUES) % HUES;
}

function modEuclid(a: number, m: number): number {
  return ((a % m) + m) % m;
}

function hueGap(a: number, b: number): number {
  const gap = modEuclid(a - b, 2 * HUES);
  return Math.min(gap, 2 * HUES - gap);
}

interface HueCircle {
  colors: { index: number; hue: number }[];
  ranges: [number, number][];
}

function middleHue(colors: { index: number; hue: number }[], start: number, len: number): number {
  const places = colors.length;
  const first = colors[start % places].hue;
  const last = colors[(start + Math.max(1, len) - 1) % places].hue;
  return 2 * first + modEuclid(last - first, HUES);
}

function buildHueCircle(listed: readonly ColorEntry[], count: number): HueCircle {
  const colors = listed
    .map((c) => ({ index: c.index, hue: hexToHue255(c.hex) % HUES }))
    .sort((a, b) => a.hue - b.hue || a.index - b.index);
  const places = colors.length;
  if (places === 0 || count <= 0) {
    return { colors, ranges: [] };
  }
  const lengths = Array.from(
    { length: count },
    (_, team) => Math.floor(places / count) + (team < places % count ? 1 : 0)
  );
  const firstLen = lengths[0] ?? 0;
  let bestStart = 0;
  let bestGap = Infinity;
  for (let start = 0; start < places; start++) {
    const gap = hueGap(middleHue(colors, start, firstLen), 0);
    if (gap < bestGap) {
      bestGap = gap;
      bestStart = start;
    }
  }
  let place = bestStart;
  const ranges: [number, number][] = lengths.map((len) => {
    const range: [number, number] = [place, len];
    place = (place + len) % places;
    return range;
  });
  return { colors, ranges };
}

/**
 * Hue-circle Team Colors (exact port of VERA20k `colors_by_team`):
 * partitions lobby colors into contiguous hue ranges per team (warm vs cool for 2 teams),
 * preferring the 8 retail colors while every team fits, then expanding to the full palette.
 */
export function computeColorsByTeam(
  listed: readonly ColorEntry[],
  seatTeams: readonly number[],
  teamCount: number
): (number | null)[] {
  if (teamCount <= 0 || listed.length === 0) {
    return seatTeams.map(() => null);
  }
  const players = Array<number>(teamCount).fill(0);
  for (const team of seatTeams) {
    if (team >= 0 && team < teamCount) {
      players[team]++;
    }
  }

  const fits = (circle: HueCircle): boolean =>
    circle.ranges.length === teamCount &&
    circle.ranges.every(([, len], idx) => players[idx] <= len);

  const retailEight = listed.filter((c) => c.index >= 0 && c.index < RETAIL_COLOR_COUNT);
  const eightCircle = buildHueCircle(retailEight, teamCount);
  const circle = fits(eightCircle) ? eightCircle : buildHueCircle(listed, teamCount);
  const places = circle.colors.length;
  if (places === 0) return seatTeams.map(() => null);

  const taken = Array<boolean>(places).fill(false);
  const given: number[][] = Array.from({ length: circle.ranges.length }, () => []);

  // Pass 1: spread each team across its own hue range
  for (let t = 0; t < circle.ranges.length; t++) {
    const [start, len] = circle.ranges[t];
    const wanted = Math.min(players[t], len);
    for (let p = 0; p < wanted; p++) {
      const place = (start + Math.floor(((2 * p + 1) * len) / (2 * wanted))) % places;
      taken[place] = true;
      given[t].push(place);
    }
  }

  // Pass 2: spill over to nearest free hue around the circle
  for (let t = 0; t < circle.ranges.length; t++) {
    const [start, len] = circle.ranges[t];
    const mid = middleHue(circle.colors, start, len);
    while (given[t].length < players[t]) {
      let bestPlace = -1;
      let bestDist = Infinity;
      for (let place = 0; place < places; place++) {
        if (taken[place]) continue;
        const dist = hueGap(2 * circle.colors[place].hue, mid);
        if (dist < bestDist) {
          bestDist = dist;
          bestPlace = place;
        }
      }
      if (bestPlace < 0) break;
      taken[bestPlace] = true;
      given[t].push(bestPlace);
    }
  }

  // Pass 3: if more players than palette colors, teammates share their team's own colors
  for (let t = 0; t < circle.ranges.length; t++) {
    const [start, len] = circle.ranges[t];
    const distinct = given[t].length;
    for (let p = distinct; p < players[t]; p++) {
      const place =
        distinct === 0
          ? (start + Math.floor(len / 2)) % places
          : given[t][p % distinct];
      given[t].push(place);
    }
  }

  const next = Array<number>(teamCount).fill(0);
  return seatTeams.map((team) => {
    if (team < 0 || team >= teamCount) return null;
    const place = given[team]?.[next[team]];
    if (place === undefined) return null;
    next[team]++;
    return circle.colors[place].index;
  });
}

/**
 * Picks an unused color index from `palette` (preferring YR's first 8 retail colors while any
 * of those are free, then expanding across the full palette). Prevents duplicate-color launch errors.
 */
export function pickFreeColorIndex(
  usedColorIndices: Iterable<number>,
  palette: readonly ColorEntry[],
  preferredOffset = 0
): number {
  if (palette.length === 0) return 0;
  const used = new Set(usedColorIndices);
  const retail = palette.filter((c) => c.index >= 0 && c.index < RETAIL_COLOR_COUNT);
  const pools = retail.length > 0 ? [retail, palette] : [palette];

  for (const pool of pools) {
    const len = pool.length;
    if (len === 0) continue;
    const start = modEuclid(preferredOffset, len);
    for (let i = 0; i < len; i++) {
      const candidate = pool[(start + i) % len];
      if (!used.has(candidate.index)) {
        return candidate.index;
      }
    }
  }

  return palette[modEuclid(preferredOffset, palette.length)].index;
}

// =========================================================================
// Distance-Based Team Starts (port of VERA20k `team_starts.rs`)
// =========================================================================

function allied(teams: readonly number[], a: number, b: number): boolean {
  return teams[a] >= 0 && teams[a] === teams[b];
}

function compareLex(a: readonly number[], b: readonly number[]): number {
  const len = Math.min(a.length, b.length);
  for (let i = 0; i < len; i++) {
    const diff = a[i] - b[i];
    if (Math.abs(diff) > 1e-6) return diff > 0 ? 1 : -1;
  }
  return a.length - b.length;
}

function computeMargins(
  apart: readonly (readonly number[])[],
  teams: readonly number[],
  seating: readonly number[]
): number[] {
  const margins: number[] = [];
  for (let a = 0; a < seating.length; a++) {
    let nearestAlly = Infinity;
    let nearestEnemy = Infinity;
    for (let b = 0; b < seating.length; b++) {
      if (b === a) continue;
      const dist = apart[seating[a]][seating[b]];
      if (allied(teams, a, b)) {
        if (dist < nearestAlly) nearestAlly = dist;
      } else {
        if (dist < nearestEnemy) nearestEnemy = dist;
      }
    }
    if (nearestEnemy !== Infinity) {
      margins.push(nearestEnemy - (nearestAlly === Infinity ? 0 : nearestAlly));
    }
  }
  margins.sort((x, y) => x - y);
  return margins;
}

function firstGuessStarts(
  spawns: readonly SpawnPoint[],
  teams: readonly number[],
  fixedIdx: readonly (number | null)[]
): (number | null)[] {
  const distSq = (idx: number, bx: number, by: number): number => {
    const dx = spawns[idx].x - bx;
    const dy = spawns[idx].y - by;
    return dx * dx + dy * dy;
  };

  // Group seats by team; FFA seats (-1) are each their own group
  const groups: number[][] = [];
  for (let seat = 0; seat < teams.length; seat++) {
    const tm = teams[seat];
    if (tm >= 0) {
      const existing = groups.find((g) => teams[g[0]] === tm);
      if (existing) {
        existing.push(seat);
        continue;
      }
    }
    groups.push([seat]);
  }
  // Largest team first (stable sort keeps seat order for ties)
  groups.sort((a, b) => b.length - a.length);

  const taken = Array<boolean>(spawns.length).fill(false);
  const assigned: (number | null)[] = fixedIdx.slice();
  for (const idx of fixedIdx) {
    if (idx !== null) taken[idx] = true;
  }

  const count = Math.max(1, spawns.length);
  const midX = spawns.reduce((acc, s) => acc + s.x, 0) / count;
  const midY = spawns.reduce((acc, s) => acc + s.y, 0) / count;

  for (const group of groups) {
    let anchor: number | null = null;
    for (const seat of group) {
      if (assigned[seat] !== null) {
        anchor = assigned[seat];
        break;
      }
    }

    for (const seat of group) {
      if (assigned[seat] !== null) continue;
      let picked: number | null = null;
      if (anchor !== null) {
        // Nearest free start to the team's anchor
        let bestDist = Infinity;
        for (let idx = 0; idx < spawns.length; idx++) {
          if (taken[idx]) continue;
          const d = distSq(idx, spawns[anchor].x, spawns[anchor].y);
          if (d < bestDist) {
            bestDist = d;
            picked = idx;
          }
        }
      } else {
        const takenIndices: number[] = [];
        for (let idx = 0; idx < spawns.length; idx++) {
          if (taken[idx]) takenIndices.push(idx);
        }
        if (takenIndices.length === 0) {
          // Farthest from map middle
          let bestDist = -1;
          for (let idx = 0; idx < spawns.length; idx++) {
            const d = distSq(idx, midX, midY);
            if (d > bestDist) {
              bestDist = d;
              picked = idx;
            }
          }
        } else {
          // Farthest minimum distance from every already-taken start
          let bestMinDist = -1;
          for (let idx = 0; idx < spawns.length; idx++) {
            if (taken[idx]) continue;
            let minD = Infinity;
            for (const tk of takenIndices) {
              const d = distSq(idx, spawns[tk].x, spawns[tk].y);
              if (d < minD) minD = d;
            }
            if (minD > bestMinDist) {
              bestMinDist = minD;
              picked = idx;
            }
          }
        }
      }

      if (picked !== null) {
        taken[picked] = true;
        assigned[seat] = picked;
        if (anchor === null) anchor = picked;
      }
    }
  }

  return assigned;
}

/**
 * Assigns map start positions so teammates start close together and enemy teams start
 * as far apart as the map permits (exact port of VERA20k `starts_by_team`).
 * Returns 1-based `SpawnPoint.n` per seat, or `null` if beyond map capacity.
 */
export function computeStartsByTeam(
  spawns: readonly SpawnPoint[],
  seatTeams: readonly number[],
  fixedStarts: readonly (number | null)[] = []
): (number | null)[] {
  if (spawns.length === 0 || seatTeams.length === 0) {
    return seatTeams.map(() => null);
  }

  // Resolve 1-based fixed starts into unique indices in `spawns`
  const usedFixed = new Set<number>();
  const fixedIdx: (number | null)[] = seatTeams.map((_, seat) => {
    const wanted = fixedStarts[seat];
    if (!wanted || wanted <= 0) return null;
    const idx = spawns.findIndex((sp) => sp.n === wanted);
    if (idx < 0 || usedFixed.has(idx)) return null;
    usedFixed.add(idx);
    return idx;
  });

  const guess = firstGuessStarts(spawns, seatTeams, fixedIdx);
  const seatedIndices: number[] = [];
  const seatedTeams: number[] = [];
  const kept: (number | null)[] = [];
  const seating: number[] = [];

  for (let seat = 0; seat < seatTeams.length; seat++) {
    const startIdx = guess[seat];
    if (startIdx !== null) {
      seatedIndices.push(seat);
      seatedTeams.push(seatTeams[seat]);
      kept.push(fixedIdx[seat]);
      seating.push(startIdx);
    }
  }

  const apart: number[][] = spawns.map((a) =>
    spawns.map((b) => Math.hypot(a.x - b.x, a.y - b.y))
  );

  if (spawns.length <= TRY_EVERY_SEATING_UP_TO && seatedIndices.length > 1) {
    let bestScore = computeMargins(apart, seatedTeams, seating);
    let bestSeating = seating.slice();
    const used = Array<boolean>(spawns.length).fill(false);
    for (const k of kept) {
      if (k !== null) used[k] = true;
    }
    const current: number[] = [];

    const search = (depth: number): void => {
      if (depth === seatedTeams.length) {
        const tried = computeMargins(apart, seatedTeams, current);
        if (compareLex(tried, bestScore) > 0) {
          bestScore = tried;
          bestSeating = current.slice();
        }
        return;
      }
      const fixed = kept[depth];
      if (fixed !== null) {
        current.push(fixed);
        search(depth + 1);
        current.pop();
        return;
      }
      for (let start = 0; start < spawns.length; start++) {
        if (used[start]) continue;
        used[start] = true;
        current.push(start);
        search(depth + 1);
        current.pop();
        used[start] = false;
      }
    };

    search(0);
    for (let i = 0; i < seating.length; i++) seating[i] = bestSeating[i];
  } else if (seatedIndices.length > 1) {
    // Hill-climbing improvement for >8-player maps (mirrors `team_starts::improve`)
    let score = computeMargins(apart, seatedTeams, seating);
    let improved = true;
    let guard = 0;
    while (improved && guard < 128) {
      improved = false;
      guard++;
      for (let a = 0; a < seating.length; a++) {
        if (kept[a] !== null) continue;
        for (let b = a + 1; b < seating.length; b++) {
          if (kept[b] !== null || allied(seatedTeams, a, b)) continue;
          const tmp = seating[a];
          seating[a] = seating[b];
          seating[b] = tmp;
          const tried = computeMargins(apart, seatedTeams, seating);
          if (compareLex(tried, score) > 0) {
            score = tried;
            improved = true;
          } else {
            seating[b] = seating[a];
            seating[a] = tmp;
          }
        }
        for (let start = 0; start < spawns.length; start++) {
          if (seating.includes(start)) continue;
          const held = seating[a];
          seating[a] = start;
          const tried = computeMargins(apart, seatedTeams, seating);
          if (compareLex(tried, score) > 0) {
            score = tried;
            improved = true;
          } else {
            seating[a] = held;
          }
        }
      }
    }
  }

  const assigned: (number | null)[] = seatTeams.map(() => null);
  for (let i = 0; i < seatedIndices.length; i++) {
    assigned[seatedIndices[i]] = spawns[seating[i]].n;
  }
  return assigned;
}

/** Preserve native row order when compacting gaps. New players follow in source order. */
export function byRoomRow(a: { rawSlotIndex?: number }, b: { rawSlotIndex?: number }): number {
  return (a.rawSlotIndex ?? Number.MAX_SAFE_INTEGER) - (b.rawSlotIndex ?? Number.MAX_SAFE_INTEGER);
}

/** The lowest human row leads a numbered start. AIs and Cooperative partners stay independent. */
export function roomStartOwners<T extends { isAi: boolean; start: number; rawSlotIndex?: number }>(
  seats: readonly T[], mode: StockRoomMode
): T[] {
  if (!mode.shared_start_positions || mode.class === 'Cooperative') return [...seats];
  const leaders = new Map<number, T>();
  for (const seat of seats) {
    if (seat.isAi || seat.start <= 0) continue;
    const leader = leaders.get(seat.start);
    if (!leader || byRoomRow(seat, leader) < 0) leaders.set(seat.start, seat);
  }
  return seats.filter((seat) => seat.isAi || seat.start <= 0 || leaders.get(seat.start) === seat);
}

/** Counts minimum map start waypoints needed (`occupied_teams + unteamed`), matching VERA20k `teams.rs:284-314`. */
export function countStartsNeeded(seatTeams: readonly number[]): number {
  const teams = new Set<number>();
  let unteamed = 0;
  for (const tm of seatTeams) {
    if (tm >= 0) teams.add(tm);
    else unteamed += 1;
  }
  return teams.size + unteamed;
}

/**
 * Over-capacity team start assignment (exact port of VERA20k `teams::team_starts` + `shared_bases`).
 * When `seatTeams.length <= spawns.length`, delegates to `computeStartsByTeam`.
 * When `seatTeams.length > spawns.length`, allocates `spawns.length` bases proportionally to teams
 * (at least 1 per occupied team and 1 per unteamed seat), clusters bases spatially by team, and
 * deals teammates round-robin across their team's assigned bases.
 */
export function computeSharedTeamStarts(
  spawns: readonly SpawnPoint[],
  seatTeams: readonly number[],
  fixedStarts: readonly (number | null)[] = []
): (number | null)[] {
  if (spawns.length === 0 || seatTeams.length === 0) {
    return seatTeams.map(() => null);
  }
  if (seatTeams.length <= spawns.length) {
    return computeStartsByTeam(spawns, seatTeams, fixedStarts);
  }

  const teamMembers = new Map<number, number[]>();
  const unteamedSeats: number[] = [];
  seatTeams.forEach((tm, idx) => {
    if (tm >= 0) {
      const list = teamMembers.get(tm) || [];
      list.push(idx);
      teamMembers.set(tm, list);
    } else {
      unteamedSeats.push(idx);
    }
  });

  const sortedTeams = [...teamMembers.keys()].sort((a, b) => a - b);
  const minNeeded = sortedTeams.length + unteamedSeats.length;
  if (minNeeded > spawns.length) {
    // More distinct factions/solos than authored waypoints: assign unique starts up to spawns.length, rest Auto.
    return computeStartsByTeam(spawns, seatTeams, fixedStarts);
  }

  const teamBases = new Map<number, number>();
  for (const tm of sortedTeams) teamBases.set(tm, 1);
  let remaining = spawns.length - minNeeded;
  while (remaining > 0 && sortedTeams.length > 0) {
    let bestTeam = sortedTeams[0];
    let bestRatio = -1;
    for (const tm of sortedTeams) {
      const players = teamMembers.get(tm)!.length;
      const bases = teamBases.get(tm)!;
      if (bases >= players) continue;
      const ratio = players / bases;
      if (ratio > bestRatio) {
        bestRatio = ratio;
        bestTeam = tm;
      }
    }
    if (bestRatio < 0) break;
    teamBases.set(bestTeam, (teamBases.get(bestTeam) || 1) + 1);
    remaining -= 1;
  }

  const baseTeams: number[] = [];
  for (const tm of sortedTeams) {
    const count = teamBases.get(tm) || 1;
    for (let i = 0; i < count; i++) baseTeams.push(tm);
  }
  for (let i = 0; i < unteamedSeats.length; i++) baseTeams.push(-1);

  const baseSpawns = computeStartsByTeam(spawns, baseTeams);
  const assigned: (number | null)[] = seatTeams.map(() => null);

  let cursor = 0;
  for (const tm of sortedTeams) {
    const count = teamBases.get(tm) || 1;
    const allocated = baseSpawns.slice(cursor, cursor + count).filter((n): n is number => n !== null);
    cursor += count;
    const members = teamMembers.get(tm)!;
    members.forEach((seatIdx, i) => {
      assigned[seatIdx] = allocated.length > 0 ? allocated[i % allocated.length] : null;
    });
  }
  unteamedSeats.forEach((seatIdx) => {
    assigned[seatIdx] = baseSpawns[cursor++] ?? null;
  });

  return assigned;
}

/** Synthesizes evenly spaced ring spawn points when a local map's HD preview hasn't loaded yet. */
export function buildFallbackSpawns(count: number): SpawnPoint[] {
  const n = Math.max(2, Math.min(30, Math.floor(count)));
  return Array.from({ length: n }, (_, i) => {
    const angle = (i / n) * Math.PI * 2 - Math.PI / 2;
    return {
      n: i + 1,
      x: 50 + Math.cos(angle) * 38,
      y: 50 + Math.sin(angle) * 38,
    };
  });
}
