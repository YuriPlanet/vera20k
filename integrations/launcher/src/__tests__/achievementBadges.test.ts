import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
  ACHIEVEMENT_DEFS,
  ACHIEVEMENTS_STORAGE_KEY,
  MAX_PINNED_BADGES,
  PROFILE_SHOWCASE_BADGE_COUNT,
  TOTAL_RETAIL_CAMPAIGN_MISSIONS,
  achievementCategoryLabel,
  achievementDesc,
  achievementName,
  achievementTierLabel,
  createEmptyAchievementRecord,
  evaluateAchievements,
  formatAchievementProgressText,
  loadAchievementRecord,
  lookupCampaignScenarioMedal,
  lookupMapMastery,
  normalizeMapMasteryKey,
  normalizeMapNameKey,
  normalizeMapPathKey,
  recordCampaignVictory,
  recordLauncherAchievementAction,
  recordOnlineVictory,
  recordSkirmishVictory,
  renderAchievementBadgeSvg,
  renderMapMasteryPipsHtml,
  saveAchievementRecord,
  selectProfileShowcaseBadges,
  summarizeAchievements,
  syncAchievementUnlocks,
  togglePinnedAchievement,
  type AchievementEvalContext,
} from '../features/achievementBadges';
import { UI_LANG_OPTIONS, type UiLang } from '../i18n/translations';

function emptyCtx(overrides: Partial<AchievementEvalContext> = {}): AchievementEvalContext {
  return {
    campaignMedals: {},
    favoriteMapCount: 0,
    rmgHistoryCount: 0,
    onlineWins: 0,
    onlineOs: null,
    onlineAccountKey: null,
    allowPersistOnline: false,
    ...overrides,
  };
}

describe('achievementBadges feature module', () => {
  const storageMap = new Map<string, string>();
  const mockLocalStorage = {
    getItem: (k: string) => (storageMap.has(k) ? storageMap.get(k)! : null),
    setItem: (k: string, v: string) => {
      storageMap.set(k, String(v));
    },
    removeItem: (k: string) => {
      storageMap.delete(k);
    },
    clear: () => {
      storageMap.clear();
    },
  };
  let prevWindow: unknown;

  beforeEach(() => {
    storageMap.clear();
    prevWindow = (globalThis as Record<string, unknown>).window;
    (globalThis as Record<string, unknown>).window = { localStorage: mockLocalStorage };
  });

  afterEach(() => {
    if (prevWindow === undefined) {
      delete (globalThis as Record<string, unknown>).window;
    } else {
      (globalThis as Record<string, unknown>).window = prevWindow;
    }
  });

  it('defines 24 unique badges with complete 13-language metadata', () => {
    expect(ACHIEVEMENT_DEFS).toHaveLength(24);
    const ids = new Set(ACHIEVEMENT_DEFS.map((d) => d.id));
    expect(ids.size).toBe(24);
    const langs: UiLang[] = UI_LANG_OPTIONS.map((o) => o.code);
    for (const def of ACHIEVEMENT_DEFS) {
      expect(def.target).toBeGreaterThan(0);
      for (const lang of langs) {
        expect(achievementName(def, lang).trim().length).toBeGreaterThan(0);
        expect(achievementDesc(def, lang).trim().length).toBeGreaterThan(0);
        expect(achievementTierLabel(def.tier, lang).trim().length).toBeGreaterThan(0);
        expect(achievementCategoryLabel(def.category, lang).trim().length).toBeGreaterThan(0);
      }
    }
  });

  it('normalizes map mastery keys across paths, slash-containing display names, and rejects prototype keys', () => {
    expect(normalizeMapMasteryKey('C:\\RA2\\Maps\\Heck_Freezes_Over.yrm')).toBe('heck freezes over');
    expect(normalizeMapMasteryKey('/opt/vera20k/maps/Tour-of-Egypt.MAP')).toBe('tour of egypt');
    expect(normalizeMapPathKey('/maps/Bay_Of_Pigs.yrm')).toBe('bay of pigs');
    // Display names containing slashes must NOT truncate to the trailing digit
    expect(normalizeMapNameKey('Heck Freezes Over (4/8)')).toBe('heck freezes over 4 8');
    expect(normalizeMapNameKey('Bay of Pigs (2/4/6/8)')).toBe('bay of pigs 2 4 6 8');
    expect(normalizeMapMasteryKey('Heck Freezes Over (4/8)')).toBe('heck freezes over 4 8');
    expect(normalizeMapMasteryKey('Bay of Pigs (2/4/6/8)')).toBe('bay of pigs 2 4 6 8');
    expect(normalizeMapMasteryKey('__proto__')).toBe('');
    expect(normalizeMapMasteryKey('constructor')).toBe('');
    expect(normalizeMapMasteryKey('prototype')).toBe('');
    expect(normalizeMapMasteryKey('   ')).toBe('');

    // Slash-containing map display names must never merge across unrelated maps
    let rec = createEmptyAchievementRecord();
    rec = recordSkirmishVictory(rec, {
      mapPath: '/maps/heck48.yrm',
      mapName: 'Heck Freezes Over (4/8)',
      durationSeconds: 420,
    });
    expect(lookupMapMastery(rec, ['Bay of Pigs (2/4/6/8)'])).toBeNull();
    expect(lookupMapMastery(rec, ['Heck Freezes Over (4/8)'])?.wins).toBe(1);
  });

  it('loads gracefully from corrupt, partial, or oversized localStorage payloads', () => {
    window.localStorage.setItem(ACHIEVEMENTS_STORAGE_KEY, '{broken json');
    expect(loadAchievementRecord()).toEqual(createEmptyAchievementRecord());

    window.localStorage.setItem(
      ACHIEVEMENTS_STORAGE_KEY,
      JSON.stringify({
        skirmishWins: -5,
        fastWins: 2.9,
        pinnedIds: ['first_blood', 'not_real', 'blitzkrieg', 'brutal_slayer', 'pure_steel'],
        unlockedAt: { first_blood: 1700000000000, fake_id: 999, blitzkrieg: -1 },
        mapMastery: {
          __proto__: { wins: 99, displayName: 'Evil' },
          heck: { wins: 2, brutalWins: 5, fastWins: 1, bestWinSec: 240, displayName: 'Heck Freezes Over' },
          zero: { wins: 0, displayName: 'Empty' },
        },
      })
    );
    const loaded = loadAchievementRecord();
    expect(loaded.skirmishWins).toBe(0);
    expect(loaded.fastWins).toBe(2);
    expect(loaded.pinnedIds).toEqual(['first_blood', 'blitzkrieg', 'brutal_slayer']);
    expect(loaded.unlockedAt).toEqual({ first_blood: 1700000000000 });
    expect(Object.keys(loaded.mapMastery)).toEqual(['heck']);
    expect(loaded.mapMastery.heck.brutalWins).toBe(2); // clamped to wins
    expect(loaded.mapMastery.heck.bestWinSec).toBe(240);
  });

  it('tracks skirmish victories, combat conditions, and per-map mastery aliases', () => {
    let rec = createEmptyAchievementRecord();
    rec = recordSkirmishVictory(rec, {
      mapPath: '/maps/heck.yrm',
      mapName: 'Heck Freezes Over',
      durationSeconds: 312,
      enemyAiCount: 3,
      enemyBrutalCount: 1,
      superweapons: false,
      nowMs: 1700000001000,
    });

    expect(rec.skirmishWins).toBe(1);
    expect(rec.skirmishBrutalWins).toBe(1);
    expect(rec.skirmishOutnumberedWins).toBe(1);
    expect(rec.skirmishNoSwWins).toBe(1);
    expect(rec.fastWins).toBe(1);
    expect(rec.marathonWins).toBe(0);

    // Matches by file path, filename, or display name
    const masteryByFile = lookupMapMastery(rec, ['heck.yrm']);
    const masteryByName = lookupMapMastery(rec, ['Heck Freezes Over']);
    expect(masteryByFile).not.toBeNull();
    expect(masteryByName?.wins).toBe(1);
    expect(masteryByName?.brutalWins).toBe(1);
    expect(masteryByName?.fastWins).toBe(1);
    expect(masteryByName?.bestWinSec).toBe(312);

    // Second victory on same map via display name updates existing entry & best time
    rec = recordSkirmishVictory(rec, {
      mapName: 'Heck Freezes Over',
      durationSeconds: 2100,
      enemyAiCount: 1,
      enemyBrutalCount: 0,
      superweapons: true,
      nowMs: 1700000002000,
    });
    expect(rec.marathonWins).toBe(1);
    const updated = lookupMapMastery(rec, ['heck.yrm']);
    expect(updated?.wins).toBe(2);
    expect(updated?.bestWinSec).toBe(312);

    const synced = syncAchievementUnlocks(rec, emptyCtx(), 1700000002000);
    const ids = synced.newlyUnlocked.map((b) => b.def.id);
    expect(ids).toEqual(
      expect.arrayContaining([
        'first_blood',
        'brutal_slayer',
        'blitzkrieg',
        'outnumbered',
        'pure_steel',
        'marathon_commander',
      ])
    );
    // Sub-second duration (< 0.5s) does NOT record fastWin or bestWinSec: 0
    const subSecRec = recordSkirmishVictory(createEmptyAchievementRecord(), {
      mapPath: '/maps/quick.yrm',
      mapName: 'Quick Test',
      durationSeconds: 0.4,
    });
    expect(subSecRec.fastWins).toBe(0);
    expect(lookupMapMastery(subSecRec, ['quick.yrm'])?.bestWinSec).toBeNull();

    // Online marathon / blitz victory duration tracking
    const onlineMar = recordOnlineVictory(createEmptyAchievementRecord(), { durationSeconds: 1850 });
    expect(onlineMar.marathonWins).toBe(1);
    expect(onlineMar.fastWins).toBe(0);
  });

  it('evaluates authentic retail YR campaign scenario theater codes and launcher vault actions', () => {
    let rec = createEmptyAchievementRecord();
    rec = recordCampaignVictory(rec, { durationSeconds: 280 });
    rec = recordLauncherAchievementAction(rec, 'replay_watched');
    rec = recordLauncherAchievementAction(rec, 'rmg_generated');
    rec = recordLauncherAchievementAction(rec, 'online_map_downloaded');

    const ctx = emptyCtx({
      campaignMedals: {
        'missions/ALL01UMD.MAP': 2,
        'ALL02UMD.MAP': 1,
        'ALL03UMD.MAP': 2,
        'ALL04DMD.MAP': 1,
        'ALL05UMD.MAP': 2,
        'ALL06UMD.MAP': 2,
        'ALL07SMD.MAP': 2,
        'SOV01UMD.MAP': 1,
        'SOV02SMD.MAP': 1,
        'SOV03UMD.MAP': 1,
        'SOV04DMD.MAP': 1,
        'SOV05UMD.MAP': 1,
        'SOV06LMD.MAP': 1,
        'SOV07TMD.MAP': 2,
      },
      favoriteMapCount: 5,
    });

    const evaluated = evaluateAchievements(rec, ctx);
    const unlockedIds = new Set(evaluated.filter((e) => e.unlocked).map((e) => e.def.id));
    expect(unlockedIds.has('campaign_first')).toBe(true);
    expect(unlockedIds.has('allied_liberator')).toBe(true);
    expect(unlockedIds.has('soviet_conqueror')).toBe(true);
    expect(unlockedIds.has('campaign_brutal_one')).toBe(true);
    expect(unlockedIds.has('campaign_brutal_five')).toBe(true);
    expect(unlockedIds.has('map_collector')).toBe(true);
    expect(unlockedIds.has('war_correspondent')).toBe(true);
    expect(unlockedIds.has('world_forge')).toBe(true);
    expect(unlockedIds.has('supply_drop')).toBe(true);

    const summary = summarizeAchievements(evaluated, rec, ctx.campaignMedals);
    expect(summary.alliedCampaignClears).toBe(7);
    expect(summary.sovietCampaignClears).toBe(7);
    expect(summary.campaignBrutalCount).toBe(6);
  });

  it('scopes online achievement unlocks per account and never leaks across sign-out, guest, or account switches', () => {
    let rec = createEmptyAchievementRecord();
    const demoCtx = emptyCtx({
      onlineWins: 142,
      onlineOs: 42.5,
      onlineAccountKey: null,
      allowPersistOnline: false,
    });
    const evaluatedDemo = evaluateAchievements(rec, demoCtx);
    expect(evaluatedDemo.find((b) => b.def.id === 'high_command')?.unlocked).toBe(true);

    const syncDemo = syncAchievementUnlocks(rec, demoCtx, 1700000003000);
    expect(syncDemo.changed).toBe(false);
    expect(syncDemo.newlyUnlocked).toHaveLength(0);
    expect(loadAchievementRecord().onlineUnlockedByAccount).toEqual({});

    // Account A earns ranked online badges and pins officer_commission
    const acctACtx = emptyCtx({
      onlineWins: 14,
      onlineOs: 28.4,
      onlineAccountKey: 'https://lobby.vera20k.org::alpha',
      allowPersistOnline: true,
    });
    const syncA = syncAchievementUnlocks(rec, acctACtx, 1700000004000);
    expect(syncA.changed).toBe(true);
    expect(syncA.newlyUnlocked.map((b) => b.def.id)).toEqual(
      expect.arrayContaining(['online_debut', 'online_veteran', 'officer_commission'])
    );
    rec = syncA.record;
    rec = togglePinnedAchievement(rec, 'officer_commission', true).record;

    // Reload from localStorage: Account A retains its online unlock & pin
    const reloaded = loadAchievementRecord();
    expect(reloaded.onlineUnlockedByAccount['https://lobby.vera20k.org::alpha']?.officer_commission).toBe(
      1700000004000
    );
    const evalA = evaluateAchievements(reloaded, acctACtx);
    expect(evalA.find((b) => b.def.id === 'officer_commission')?.unlocked).toBe(true);
    expect(evalA.find((b) => b.def.id === 'officer_commission')?.pinned).toBe(true);

    // Signed out / Guest sees zero online unlocks and no leaked pin from Account A
    const signedOutEval = evaluateAchievements(reloaded, emptyCtx());
    expect(signedOutEval.find((b) => b.def.id === 'online_debut')?.unlocked).toBe(false);
    expect(signedOutEval.find((b) => b.def.id === 'officer_commission')?.unlocked).toBe(false);
    expect(signedOutEval.find((b) => b.def.id === 'officer_commission')?.pinned).toBe(false);

    // Brand-new Account B (0 wins, unranked) sees zero online unlocks and no leaked pin
    const acctBEval = evaluateAchievements(
      reloaded,
      emptyCtx({
        onlineWins: 0,
        onlineOs: null,
        onlineAccountKey: 'https://lobby.vera20k.org::beta',
        allowPersistOnline: true,
      })
    );
    expect(acctBEval.find((b) => b.def.id === 'officer_commission')?.unlocked).toBe(false);
    expect(acctBEval.find((b) => b.def.id === 'officer_commission')?.pinned).toBe(false);
  });

  it('enforces pinning rules: unlocked-only, max 3 slots, and clean unpinning', () => {
    let rec = createEmptyAchievementRecord();
    expect(togglePinnedAchievement(rec, 'first_blood', false).status).toBe('locked');

    const ids = ['first_blood', 'blitzkrieg', 'brutal_slayer', 'pure_steel'];
    for (const id of ids.slice(0, MAX_PINNED_BADGES)) {
      const res = togglePinnedAchievement(rec, id, true);
      expect(res.status).toBe('pinned');
      rec = res.record;
    }
    expect(rec.pinnedIds).toHaveLength(MAX_PINNED_BADGES);
    expect(togglePinnedAchievement(rec, 'pure_steel', true).status).toBe('full');

    const unpin = togglePinnedAchievement(rec, 'blitzkrieg', true);
    expect(unpin.status).toBe('unpinned');
    expect(unpin.record.pinnedIds).toEqual(['first_blood', 'brutal_slayer']);
    saveAchievementRecord(unpin.record);
    expect(loadAchievementRecord().pinnedIds).toEqual(['first_blood', 'brutal_slayer']);

    // Stale locked IDs in pinnedIds are pruned when unlockedIds set is supplied
    const withStale = { ...rec, pinnedIds: ['high_command', 'first_blood', 'blitzkrieg'] };
    const prunedPin = togglePinnedAchievement(
      withStale,
      'brutal_slayer',
      true,
      new Set(['first_blood', 'blitzkrieg', 'brutal_slayer'])
    );
    expect(prunedPin.status).toBe('pinned');
    expect(prunedPin.record.pinnedIds).toEqual(['first_blood', 'blitzkrieg', 'brutal_slayer']);
  });

  it('renders unique SVG gradient IDs and XSS-safe map mastery pips', () => {
    const def = ACHIEVEMENT_DEFS[0];
    const svg1 = renderAchievementBadgeSvg(def, true, 48, { lang: 'en' });
    const svg2 = renderAchievementBadgeSvg(def, false, 48, { lang: 'de' });
    const id1 = svg1.match(/id="(ach\d+)-rim"/)?.[1];
    const id2 = svg2.match(/id="(ach\d+)-rim"/)?.[1];
    expect(id1).toBeTruthy();
    expect(id2).toBeTruthy();
    expect(id1).not.toBe(id2);

    const pipHtml = renderMapMasteryPipsHtml(
      {
        key: 'heck',
        displayName: 'Heck <script>alert(1)</script>',
        aliases: ['heck'],
        wins: 3,
        brutalWins: 1,
        fastWins: 1,
        bestWinSec: 295,
        lastWonAt: 1700000000000,
      },
      'en'
    );
    expect(pipHtml).toContain('data-map-mastery-pip');
    expect(pipHtml).toContain('★');
    expect(pipHtml).toContain('×3');
    expect(pipHtml).toContain('⚡');
    expect(pipHtml).not.toContain('<script>');

    const osItem = evaluateAchievements(
      createEmptyAchievementRecord(),
      emptyCtx({ onlineOs: 22.3 })
    ).find((b) => b.def.id === 'officer_commission')!;
    expect(formatAchievementProgressText(osItem)).toBe('22.3 / 25.0 OS');
  });

  it('selects 6 accomplishment-focused profile showcase badges in priority order', () => {
    expect(TOTAL_RETAIL_CAMPAIGN_MISSIONS).toBe(14);
    expect(PROFILE_SHOWCASE_BADGE_COUNT).toBe(6);

    // 1. Fresh offline player (0 unlocked, 0 progress): curated single-player milestones, zero multiplayer
    const emptyRec = createEmptyAchievementRecord();
    const emptyEval = evaluateAchievements(emptyRec, emptyCtx());
    const freshPick = selectProfileShowcaseBadges(emptyEval, emptyRec.pinnedIds);
    expect(freshPick.map((b) => b.def.id)).toEqual([
      'first_blood',
      'campaign_first',
      'cartographer_3',
      'brutal_slayer',
      'allied_liberator',
      'soviet_conqueror',
    ]);
    expect(freshPick.every((b) => b.def.category !== 'multiplayer')).toBe(true);

    // 2. Preview / online-only player: unlocked badges first, remaining slots filled with non-multiplayer goals
    //    (locked multiplayer progress like high_command does not crowd out single-player milestones)
    const onlineOnlyEval = evaluateAchievements(
      emptyRec,
      emptyCtx({ onlineWins: 31, onlineOs: 34.8 })
    );
    const onlinePick = selectProfileShowcaseBadges(onlineOnlyEval, []);
    expect(onlinePick.map((b) => b.def.id)).toEqual([
      'officer_commission',
      'online_veteran',
      'online_debut',
      'first_blood',
      'campaign_first',
      'cartographer_3',
    ]);

    // 3. Pinned unlocked badges lead in pin order, followed by highest-tier unlocked (non-MP winning ties)
    //    and non-MP in-progress badges ahead of 0% defaults
    let mixedRec = recordSkirmishVictory(emptyRec, {
      mapPath: '/maps/heck.yrm',
      mapName: 'Heck',
      durationSeconds: 300,
      enemyBrutalCount: 1,
      nowMs: 1700000001000,
    });
    mixedRec = recordSkirmishVictory(mixedRec, {
      mapPath: '/maps/egypt.yrm',
      mapName: 'Tour of Egypt',
      durationSeconds: 600,
      nowMs: 1700000002000,
    });
    mixedRec = { ...mixedRec, pinnedIds: ['first_blood'] };
    const mixedEval = evaluateAchievements(mixedRec, emptyCtx());
    const mixedPick = selectProfileShowcaseBadges(mixedEval, mixedRec.pinnedIds);
    expect(mixedPick[0].def.id).toBe('first_blood');
    expect(mixedPick[0].pinned).toBe(true);
    // Remaining unlocked gold badges (brutal_slayer, blitzkrieg) precede in-progress cartographer_3 (2/3 = 67%)
    expect(mixedPick.slice(1, 3).map((b) => b.def.id)).toEqual(['brutal_slayer', 'blitzkrieg']);
    expect(mixedPick[3].def.id).toBe('cartographer_3');
    expect(mixedPick[3].progressPct).toBe(67);
    expect(mixedPick).toHaveLength(6);

    // 4. Stale pinned online badge IDs do not leak when signed out / guest (locked)
    const signedOutWithOnlinePin = selectProfileShowcaseBadges(emptyEval, ['officer_commission', 'high_command']);
    expect(signedOutWithOnlinePin.every((b) => b.def.category !== 'multiplayer')).toBe(true);
    expect(signedOutWithOnlinePin.some((b) => b.def.id === 'officer_commission')).toBe(false);

    // 5. lookupCampaignScenarioMedal normalizes path/.MAP extensions and returns highest difficulty
    expect(
      lookupCampaignScenarioMedal(
        { 'all01umd.map': 1, 'maps/ALL01UMD.MAP': 2, SOV02SMD: 0 },
        'ALL01UMD'
      )
    ).toBe(2);
    expect(lookupCampaignScenarioMedal({ SOV02SMD: 0 }, 'SOV02SMD')).toBe(0);
    expect(lookupCampaignScenarioMedal({ SOV02SMD: 0 }, 'SOV03UMD')).toBeUndefined();
  });
});
