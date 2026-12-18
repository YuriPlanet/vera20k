import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { I18N, type UiLang } from '../i18n/translations';
import {
  aiDifficultyToWireName,
  wireNameToAiDifficulty,
  aiDifficultyToOs,
  fillDifficulty,
  balanceTeams,
  buildFallbackSpawns,
  computeColorsByTeam,
  computePresetTeams,
  planTeamSides,
  computeSharedTeamStarts,
  computeStartsByTeam,
  countStartsNeeded,
  drawRandomDifficulty,
  getSeatActions,
  getTeamToolRefusals,
  pickFreeColorIndex,
  skirmishSeatStrength,
  type ColorEntry,
  type SpawnPoint,
  type TeamSeatView,
} from '../features/teamTools';

const RETAIL_8: ColorEntry[] = [
  { index: 0, hex: '#FACC15' }, // Gold
  { index: 1, hex: '#EF4444' }, // Crimson / DarkRed
  { index: 2, hex: '#3B82F6' }, // Azure / DarkBlue
  { index: 3, hex: '#22C55E' }, // Emerald / DarkGreen
  { index: 4, hex: '#F97316' }, // Orange
  { index: 5, hex: '#22D3EE' }, // Cyan / DarkSky
  { index: 6, hex: '#A855F7' }, // Violet / Purple
  { index: 7, hex: '#F472B6' }, // Rose / Magenta
];

const EXTENDED_16: ColorEntry[] = [
  ...RETAIL_8,
  { index: 9, hex: '#78000E' },
  { index: 10, hex: '#FC7789' },
  { index: 11, hex: '#FF00A8' },
  { index: 12, hex: '#904E00' },
  { index: 13, hex: '#ABEB00' },
  { index: 14, hex: '#009182' },
  { index: 15, hex: '#00A2D7' },
  { index: 16, hex: '#6C00FF' },
];

describe('VERA20k team & bulk seat tools parity', () => {
  it('computes Quick Team Presets and refusal reasons identically to VERA20k team_tools.rs', () => {
    const seats: TeamSeatView[] = [
      { isAi: false, team: 0 },
      { isAi: true, team: -1 },
      { isAi: true, team: -1 },
      { isAi: true, team: 0 },
      { isAi: true, team: -1 },
      { isAi: true, team: -1 },
    ];

    // 5 AIs split into 2 teams -> 3 on Team A, 2 on Team B; player keeps existing team (null)
    expect(computePresetTeams('ai-teams-2', seats, false, 4)).toEqual({
      ok: true,
      teams: [null, 0, 0, 0, 1, 1],
    });
    // 5 AIs split into 4 teams -> 2, 1, 1, 1
    expect(computePresetTeams('ai-teams-4', seats, false, 4)).toEqual({
      ok: true,
      teams: [null, 0, 0, 1, 2, 3],
    });
    // Refuses when maxTeams is too low or too few AIs
    expect(computePresetTeams('ai-teams-4', seats, false, 3)).toEqual({
      ok: false,
      refusal: 'no-free-team',
    });
    expect(computePresetTeams('ai-teams-4', seats.slice(0, 4), false, 15)).toEqual({
      ok: false,
      refusal: 'few-ai-4',
    });

    // Players vs AI and Free-for-All
    const mixed: TeamSeatView[] = [
      { isAi: true, team: 1 },
      { isAi: false, team: -1 },
      { isAi: true, team: 0 },
    ];
    expect(computePresetTeams('players-vs-ai', mixed, false, 4)).toEqual({
      ok: true,
      teams: [1, 0, 1],
    });
    expect(computePresetTeams('players-vs-ai', [{ isAi: false, team: 0 }], false, 4)).toEqual({
      ok: false,
      refusal: 'no-ai',
    });
    expect(computePresetTeams('free-for-all', mixed, true, 4)).toEqual({
      ok: false,
      refusal: 'mode-needs-teams',
    });
    expect(computePresetTeams('free-for-all', mixed, false, 4)).toEqual({
      ok: true,
      teams: [-1, -1, -1],
    });

    const refusals = getTeamToolRefusals([{ isAi: false, team: 0 }], false, 4);
    expect(refusals.colors).toBe('two-teams-needed');
    expect(refusals.balance).toBe('no-ai');
    expect(refusals['players-vs-ai']).toBe('no-ai');
  });

  it('balances 2-team ratings exhaustively with minimal moves and scales to 3+ teams', () => {
    // Mirrors VERA20k `balance_evens_the_totals`: [3, 3, 2, 1, 1] -> 5 vs 5
    const ratings = [3, 3, 2, 1, 1];
    const current: (number | null)[] = [0, 0, 1, 1, 1];
    const split = balanceTeams(ratings, current, 2);
    const sum = (team: number) =>
      split.reduce((acc, tm, idx) => (tm === team ? acc + ratings[idx] : acc), 0);
    expect(sum(0)).toBe(5);
    expect(sum(1)).toBe(5);
    // Moves at most 2 seats (optimal split keeping most existing assignments)
    const moved = split.filter((tm, idx) => tm !== current[idx]).length;
    expect(moved).toBeLessThanOrEqual(2);

    // 3 teams: strongest-first greedy onto weakest team
    expect(balanceTeams([3, 3, 3, 2, 2, 2], [null, null, null, null, null, null], 3)).toEqual([
      0, 1, 2, 0, 1, 2,
    ]);

    expect(skirmishSeatStrength(false, 1)).toBe(3);
    expect(skirmishSeatStrength(true, 0)).toBe(3);
    expect(skirmishSeatStrength(true, 1)).toBe(2);
    expect(skirmishSeatStrength(true, 2)).toBe(1);
  });

  it('assigns hue-circle Team Colors (warm vs cool for 2 teams, expanding past 8 colors for >8 players)', () => {
    const fourVsFour = computeColorsByTeam(RETAIL_8, [0, 1, 0, 1, 0, 1, 0, 1], 2);
    expect(new Set(fourVsFour).size).toBe(8);
    // Team 0 gets warm hues (Red/Orange/Gold/Rose = indices 0,1,4,7)
    const team0 = new Set([fourVsFour[0], fourVsFour[2], fourVsFour[4], fourVsFour[6]]);
    const team1 = new Set([fourVsFour[1], fourVsFour[3], fourVsFour[5], fourVsFour[7]]);
    expect([...team0].sort()).toEqual([0, 1, 4, 7]);
    expect([...team1].sort()).toEqual([2, 3, 5, 6]);

    // 5v5 with extended 16-color palette expands past retail 8 and keeps all 10 distinct
    const fiveVsFive = computeColorsByTeam(EXTENDED_16, [0, 1, 0, 1, 0, 1, 0, 1, 0, 1], 2);
    expect(new Set(fiveVsFive).size).toBe(10);
    expect(fiveVsFive.some((c) => c !== null && c >= 9)).toBe(true);

    // 4 teams of 2 on retail 8 -> all 8 distinct; 5v5 on only 8 colors -> only allies share, teams disjoint
    const fourTeams = computeColorsByTeam(RETAIL_8, [0, 1, 2, 3, 0, 1, 2, 3], 4);
    expect(new Set(fourTeams).size).toBe(8);
    const shared = computeColorsByTeam(RETAIL_8, [0, 1, 0, 1, 0, 1, 0, 1, 0, 1], 2);
    const t0Shared = new Set(shared.filter((_, idx) => idx % 2 === 0));
    const t1Shared = new Set(shared.filter((_, idx) => idx % 2 === 1));
    expect(t0Shared.size).toBe(4);
    expect(t1Shared.size).toBe(4);
    for (const c of t0Shared) expect(t1Shared.has(c)).toBe(false);
  });

  it('splits the picked map positions, regardless of seat order or waypoint numbers', () => {
    const markers = [
      { n: 1, x: 90, y: 80 }, { n: 2, x: 10, y: 20 },
      { n: 3, x: 10, y: 80 }, { n: 4, x: 90, y: 20 },
    ];
    const picks = [4, 3, 1, 2];
    expect(planTeamSides('west-east', markers, picks, 2)).toEqual({
      ok: true, starts: picks, teams: [1, 0, 1, 0],
    });
    expect(planTeamSides('north-south', markers, picks, 2)).toEqual({
      ok: true, starts: picks, teams: [0, 1, 1, 0],
    });
  });

  it('keeps unique picks and fills Auto, stale and duplicate starts from opposite edges', () => {
    const markers = Array.from({ length: 8 }, (_, i) => ({ n: i + 1, x: 10 * i, y: 50 }));
    const plan = planTeamSides('west-east', markers, [7, 0, 7, 99, 2], 15);
    expect(plan).toEqual({ ok: true, starts: [7, 1, 3, 8, 2], teams: [1, 0, 0, 1, 0] });
    expect(planTeamSides('west-east', [...markers].reverse(), [7, 0, 7, 99, 2], 15)).toEqual(plan);
    expect(planTeamSides('west-east', markers, [0, 0], 2)).toEqual({
      ok: true, starts: [1, 8], teams: [0, 1],
    });
  });

  it('keeps picks on an uneven map and breaks center-line ties by the other axis, then the pin number', () => {
    const markers = [
      { n: 1, x: 90, y: 10 }, { n: 2, x: 50, y: 90 },
      { n: 3, x: 50, y: 10 }, { n: 4, x: 10, y: 90 },
    ];
    const picks = [1, 2, 3, 4];
    expect(planTeamSides('west-east', markers, picks, 2)).toEqual({
      ok: true, starts: picks, teams: [1, 1, 0, 0],
    });
    expect(planTeamSides('west-east', markers, [3, 2], 2)).toEqual({
      ok: false, refusal: 'starts-aligned',
    });
  });

  it('uses the opposite edge for Auto when the fixed middle pin is tied with an edge', () => {
    const markers = [
      { n: 1, x: 10, y: 50 }, { n: 2, x: 90, y: 10 }, { n: 3, x: 90, y: 90 },
    ];
    const rotated = markers.map(({ n, x, y }) => ({ n, x: y, y: x }));
    const expected = { ok: true, starts: [2, 1], teams: [1, 0] };
    expect(planTeamSides('west-east', markers, [2, 0], 2)).toEqual(expected);
    expect(planTeamSides('north-south', rotated, [2, 0], 2)).toEqual(expected);
    expect(planTeamSides('west-east', markers, [2, 3], 2)).toEqual({
      ok: false, refusal: 'starts-aligned',
    });
  });

  it('handles a 120-player map deterministically, including ties on the split axis', () => {
    const markers = Array.from({ length: 120 }, (_, i) => ({
      n: 120 - i, x: (i % 12) * 8, y: Math.floor(i / 12) * 10,
    }));
    const plan = planTeamSides('north-south', markers, Array(120).fill(0), 2);
    expect(plan.ok).toBe(true);
    if (!plan.ok) return;
    expect(new Set(plan.starts).size).toBe(120);
    expect(plan.teams.filter((team) => team === 0)).toHaveLength(60);
    plan.starts.forEach((start, i) => {
      expect(plan.teams[i]).toBe(markers[120 - start].y < 50 ? 0 : 1);
    });
    expect(planTeamSides('north-south', [...markers].reverse(), plan.starts, 2)).toEqual(plan);
  });

  it('refuses unsuitable starts and modes instead of inventing positions', () => {
    const pair = [{ n: 1, x: 10, y: 20 }, { n: 2, x: 90, y: 20 }];
    expect(planTeamSides('west-east', pair, [0], 2)).toEqual({ ok: false, refusal: 'no-ai' });
    expect(planTeamSides('west-east', pair, [0, 0], 0)).toEqual({ ok: false, refusal: 'no-free-team' });
    for (const markers of [[], [pair[0]], [pair[0], pair[0]], [pair[0], { ...pair[1], x: NaN }]]) {
      expect(planTeamSides('west-east', markers, [0, 0], 2)).toEqual({ ok: false, refusal: 'map-starts-needed' });
    }
    expect(planTeamSides('north-south', pair, [0, 0], 2)).toEqual({ ok: false, refusal: 'starts-aligned' });
    expect(planTeamSides('west-east', pair, [0, 0, 0], 2)).toEqual({ ok: false, refusal: 'map-starts-needed' });
  });

  it('clusters teammates close together and separates enemies with distance-based Team Starts', () => {
    // 4-corner map: top-left (#1,#2) vs bottom-right (#3,#4)
    const spawns: SpawnPoint[] = [
      { n: 1, x: 12, y: 15 },
      { n: 2, x: 24, y: 18 },
      { n: 3, x: 76, y: 80 },
      { n: 4, x: 88, y: 84 },
    ];
    // Alternating team seats [0, 1, 0, 1]
    const starts = computeStartsByTeam(spawns, [0, 1, 0, 1]);
    expect(new Set(starts).size).toBe(4);
    const t0 = new Set([starts[0], starts[2]]);
    const t1 = new Set([starts[1], starts[3]]);
    const groupedOnSameSide =
      (t0.has(1) && t0.has(2) && t1.has(3) && t1.has(4)) ||
      (t0.has(3) && t0.has(4) && t1.has(1) && t1.has(2));
    expect(groupedOnSameSide).toBe(true);

    // Fixed start keeps seat 0 pinned to #3 and gathers its teammate at #4
    const pinned = computeStartsByTeam(spawns, [0, 1, 0, 1], [3, null, null, null]);
    expect(pinned[0]).toBe(3);
    expect(pinned[2]).toBe(4);

    // FFA (-1) and seats > spawns: seats past map capacity receive null
    const overflow = computeStartsByTeam(spawns, [-1, -1, -1, -1, -1]);
    expect(overflow.slice(0, 4).every((n) => n !== null)).toBe(true);
    expect(new Set(overflow.slice(0, 4)).size).toBe(4);
    expect(overflow[4]).toBeNull();

    // >8P map (12 spawns) hill-climber assigns 12 distinct starts cleanly
    const ring12 = buildFallbackSpawns(12);
    const assigned12 = computeStartsByTeam(ring12, [0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1]);
    expect(new Set(assigned12).size).toBe(12);
    expect(assigned12.every((n) => n !== null && n >= 1 && n <= 12)).toBe(true);
  });

  it('names Quick Team Setup, Bulk Seat Actions and the quick teams heading as VERA online does', () => {
    // VERA's own names for these lists are in the engine's src/i18n/vera20k.<lang>.ini. The
    // launcher's CI runs only for launcher changes, so if these three engine strings change, this
    // fails on the next launcher PR: copy the new words into teamTools in translations.ts.
    const engineI18n = path.resolve(__dirname, '../../../../src/i18n');
    const keys = {
      quickTeamSetup: 'VERA:QuickTeamSetup',
      bulkSeatActions: 'VERA:BulkSeatActions',
      quickTeamsHeading: 'VERA:QuickTeams',
    } as const;
    for (const lang of Object.keys(I18N) as UiLang[]) {
      const lines = fs.readFileSync(path.join(engineI18n, `vera20k.${lang}.ini`), 'utf8').split(/\r?\n/);
      for (const [field, key] of Object.entries(keys) as [keyof typeof keys, string][]) {
        const line = lines.find((l) => l.startsWith(`${key}=`));
        expect(line, `${lang} ${key}`).toBeDefined();
        // English keeps the launcher's Title Case; the words are VERA's.
        expect(I18N[lang].teamTools[field].toLocaleLowerCase(), `${lang} ${field}`).toBe(
          line!.slice(key.length + 1).trim().toLocaleLowerCase()
        );
      }
    }
  });

  it('returns proper Bulk Seat Actions, free non-duplicate colors, and wire difficulty names', () => {
    // Skirmish (non-closable): open seats + AI present
    expect(
      getSeatActions({ open: 4, closed: 0, ai: 2, closable: false, aiAllowed: true }).map((a) => a.id)
    ).toEqual(['fill-easy', 'fill-normal', 'fill-hard', 'fill-vera', 'fill-random', 'remove-ai']);

    // Room with open + closed + AI seats
    expect(
      getSeatActions({ open: 2, closed: 2, ai: 1, closable: true, aiAllowed: true }).map((a) => a.id)
    ).toEqual([
      'fill-easy',
      'fill-normal',
      'fill-hard',
      'fill-vera',
      'fill-random',
      'close-all',
      'open-closed',
      'remove-ai',
    ]);

    // Free color picker avoids duplicates across all 8 retail colors then uses extended colors
    const used: number[] = [];
    for (let i = 0; i < 12; i++) {
      const next = pickFreeColorIndex(used, EXTENDED_16, i);
      expect(used).not.toContain(next);
      used.push(next);
    }
    expect(used.slice(0, 8).every((c) => c < 8)).toBe(true);

    expect(drawRandomDifficulty(() => 0.1)).toBe(2);
    expect(drawRandomDifficulty(() => 0.5)).toBe(1);
    expect(drawRandomDifficulty(() => 0.9)).toBe(0);
    expect(aiDifficultyToWireName(0)).toBe('Hard');
    expect(aiDifficultyToWireName(1)).toBe('Normal');
    expect(aiDifficultyToWireName(2)).toBe('Easy');
    expect(aiDifficultyToWireName(3)).toBe('Vera');
    expect(wireNameToAiDifficulty('Vera')).toBe(3);
    expect(wireNameToAiDifficulty(3)).toBe(3);
    expect(fillDifficulty('fill-vera')).toBe(3);
    expect(aiDifficultyToOs(3)).toBe(aiDifficultyToOs(0));
    expect(skirmishSeatStrength(true, 3)).toBe(skirmishSeatStrength(true, 0));
  });

  it('allocates over-capacity team seats across shared map bases with computeSharedTeamStarts and countStartsNeeded', () => {
    expect(countStartsNeeded([0, 0, 0, 1, 1, 1])).toBe(2);
    expect(countStartsNeeded([0, 0, 1, 1, -1, -1])).toBe(4);

    // 10 players in 2 teams on a 4-corner map -> each team claims 2 bases on its own side
    const spawns4: SpawnPoint[] = [
      { n: 1, x: 12, y: 15 },
      { n: 2, x: 24, y: 18 },
      { n: 3, x: 76, y: 80 },
      { n: 4, x: 88, y: 84 },
    ];
    const teams10 = [0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
    const shared10 = computeSharedTeamStarts(spawns4, teams10);
    expect(shared10.every((s) => s !== null && s >= 1 && s <= 4)).toBe(true);
    const t0Bases = new Set(shared10.filter((_, i) => teams10[i] === 0));
    const t1Bases = new Set(shared10.filter((_, i) => teams10[i] === 1));
    expect(t0Bases.size).toBe(2);
    expect(t1Bases.size).toBe(2);
    for (const b of t0Bases) expect(t1Bases.has(b)).toBe(false);

    // 6 players in 2 teams on a 2-start map -> each team shares its own single base
    const spawns2: SpawnPoint[] = [
      { n: 1, x: 20, y: 50 },
      { n: 2, x: 80, y: 50 },
    ];
    const shared6 = computeSharedTeamStarts(spawns2, [0, 0, 0, 1, 1, 1]);
    expect(new Set(shared6.slice(0, 3)).size).toBe(1);
    expect(new Set(shared6.slice(3, 6)).size).toBe(1);
    expect(shared6[0]).not.toBe(shared6[3]);
  });
});
