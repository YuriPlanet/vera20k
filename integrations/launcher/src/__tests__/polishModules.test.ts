import { describe, expect, it } from 'vitest';
import {
  buildMapPreviewLookupIndex,
  lookupMapEntriesByName,
  normalizeMapLookupKey,
  resolveNamedMapPreview,
  safeOnlinePreviewUrl,
} from '../features/mapPreviewLookup';
import {
  buildCampaignUiGroups,
  detectCampaignFaction,
  getCampaignFactionStyle,
  getMissionFlavor,
  loadCampaignMedals,
  normalizeProbeCampaigns,
  renderCampaignMedalBadgeHtml,
  resolveLocalizedMissionBriefing,
  resolveLocalizedMissionName,
  saveCampaignMedal,
} from '../features/campaignMeta';
import { COMMANDER_AVATARS, avatarLabel } from '../features/avatars';
import { AUDIO_CUE_SPECS, getAudioCueLabel } from '../features/audioCues';
import { BUILTIN_SKIRMISH_PRESETS, presetLabel } from '../features/presets';
import { buildDiscordRoomInviteText, buildDiscordSeedInviteText } from '../features/invites';
import { computePreflightStatus, renderPreflightBannerHtml, type PreflightEngineSnapshot } from '../features/preflight';
import { openPostMatchModal } from '../features/postMatch';
import {
  ALL_FLAG_CODES,
  renderFlagSvg,
  resolveChatLangFlagCode,
  resolveCountryFlagCode,
  uiLangFlagCode,
} from '../features/flags';
import { CHAT_TRANSLATION_LANGUAGES } from '../features/rmgAndChat';
import { I18N, UI_LANG_OPTIONS } from '../i18n/translations';
import type { EngineExitEvent, LocalMapEntry, OnlineCatalogMap, ProbeCampaign } from '../backend/tauriBridge';

const sampleLocal: LocalMapEntry = {
  path: '/Maps/tour_of_egypt.yrm',
  filename: 'tour_of_egypt.yrm',
  name: '(4) Tour of Egypt',
  maxPlayers: 4,
  theater: 'Desert',
  sizeBytes: 120000,
  source: 'vera-maps',
  modifiedEpochMs: 1700000000000,
};

const shaA = 'a'.repeat(64);
const shaB = 'b'.repeat(64);

const sampleOnline: OnlineCatalogMap[] = [
  {
    sha256: shaA,
    name: '[4] Bay of Pigs Deluxe',
    fileName: 'bay_of_pigs_deluxe.map',
    players: 4,
    byteLength: 88000,
    categories: ['small'],
    installed: false,
    previewUrl: `https://lobby.vera20k.org/v1/library/previews/${shaA}.png`,
  },
  {
    sha256: shaB,
    name: 'Tour of Egypt',
    fileName: 'tour_of_egypt.yrm',
    players: 4,
    byteLength: 120000,
    categories: ['small'],
    installed: true,
  },
];

describe('mapPreviewLookup', () => {
  it('normalizes map names and matches exact, stem, and player-prefix variants', () => {
    expect(normalizeMapLookupKey('tour_of_egypt.yrm')).toBe('tour of egypt');
    const idx = buildMapPreviewLookupIndex([sampleLocal], sampleOnline);

    expect(lookupMapEntriesByName('Tour of Egypt', idx).localMap?.path).toBe(sampleLocal.path);
    expect(lookupMapEntriesByName('tour_of_egypt.map', idx).localMap?.path).toBe(sampleLocal.path);
    expect(lookupMapEntriesByName('Bay of Pigs Deluxe', idx).onlineMap?.sha256).toBe(shaA);
    expect(lookupMapEntriesByName('bay_of_pigs_deluxe.map', idx).onlineMap?.sha256).toBe(shaA);
    expect(lookupMapEntriesByName('Unknown Custom Arena', idx)).toEqual({ localMap: null, onlineMap: null });

    // Unstripped exact map name beats an alphabetically earlier player-count prefixed variant
    const twoPlayerVariant: LocalMapEntry = {
      ...sampleLocal,
      path: '/Maps/2_tour_of_egypt.yrm',
      filename: '2_tour_of_egypt.yrm',
      name: '(2) Tour of Egypt',
      maxPlayers: 2,
    };
    const exactMatchMap: LocalMapEntry = {
      ...sampleLocal,
      path: '/Maps/tour_of_egypt_exact.yrm',
      filename: 'tour_of_egypt_exact.yrm',
      name: 'Tour of Egypt',
      maxPlayers: 4,
    };
    const priorityIdx = buildMapPreviewLookupIndex([twoPlayerVariant, exactMatchMap], sampleOnline);
    expect(lookupMapEntriesByName('Tour of Egypt', priorityIdx).localMap?.path).toBe('/Maps/tour_of_egypt_exact.yrm');
  });

  it('prefers local HD cache, then local card thumb (when !fullSize), then web HD preview, then fallback', () => {
    const idx = buildMapPreviewLookupIndex([sampleLocal], sampleOnline);

    // 1. Web preview for online-only map
    const webRes = resolveNamedMapPreview({
      rawMapName: 'Bay of Pigs Deluxe',
      index: idx,
      hdPreviews: {},
      mapCardPreviews: {},
      hdPreviewLoading: new Set(),
      onlinePreviewFailed: new Set(),
      lobbyUrl: 'https://lobby.vera20k.org',
      fallbackArt: '/assets/maps/urban.webp',
    });
    expect(webRes.isWeb).toBe(true);
    expect(webRes.src).toBe(`https://lobby.vera20k.org/v1/library/previews/${shaA}.png`);
    expect(webRes.spawns).toEqual([]);

    // 2. Failed web preview falls back cleanly
    const failedRes = resolveNamedMapPreview({
      rawMapName: 'Bay of Pigs Deluxe',
      index: idx,
      hdPreviews: {},
      mapCardPreviews: {},
      hdPreviewLoading: new Set(),
      onlinePreviewFailed: new Set([shaA]),
      lobbyUrl: 'https://lobby.vera20k.org',
      fallbackArt: '/assets/maps/urban.webp',
    });
    expect(failedRes.isWeb).toBe(false);
    expect(failedRes.src).toBe('/assets/maps/urban.webp');

    // 3. Full-size skips downscaled card thumb in favor of full-res web preview
    const fullRes = resolveNamedMapPreview({
      rawMapName: 'Tour of Egypt',
      index: idx,
      hdPreviews: {},
      mapCardPreviews: {
        [sampleLocal.path]: { path: sampleLocal.path, sha256: shaB, kind: 'hd', dataUrl: 'data:image/png;base64,THUMB', markers: [] },
      },
      hdPreviewLoading: new Set(),
      onlinePreviewFailed: new Set(),
      lobbyUrl: 'https://lobby.vera20k.org',
      fallbackArt: '/assets/maps/urban.webp',
      fullSize: true,
    });
    expect(fullRes.isWeb).toBe(true);
    expect(fullRes.src).toBe(`https://lobby.vera20k.org/v1/library/previews/${shaB}.png`);

    // 4. Local full HD render takes highest precedence even at fullSize
    const localHdRes = resolveNamedMapPreview({
      rawMapName: 'Tour of Egypt',
      index: idx,
      hdPreviews: {
        [sampleLocal.path]: { sha256: shaB, dataUrl: 'data:image/png;base64,FULLHD', markers: [{ n: 1, x: 20, y: 30 }], cached: true },
      },
      mapCardPreviews: {},
      hdPreviewLoading: new Set(),
      onlinePreviewFailed: new Set(),
      lobbyUrl: 'https://lobby.vera20k.org',
      fallbackArt: '/assets/maps/urban.webp',
      fullSize: true,
    });
    expect(localHdRes.isWeb).toBe(false);
    expect(localHdRes.isLiveHd).toBe(true);
    expect(localHdRes.onlineSha).toBeNull();
    expect(localHdRes.src).toBe('data:image/png;base64,FULLHD');
    expect(localHdRes.spawns).toEqual([{ n: 1, x: 20, y: 30 }]);

    // Non-web failed fallback must also clear onlineSha so local errors cannot blacklist online SHAs
    expect(failedRes.onlineSha).toBeNull();
    expect(webRes.onlineSha).toBe(shaA);

    // Rejects non-http(s) URLs
    expect(
      safeOnlinePreviewUrl({ ...sampleOnline[0], previewUrl: 'javascript:alert(1)', sha256: 'bad' }, 'https://lobby.vera20k.org')
    ).toBeNull();
  });
});

describe('campaignMeta', () => {
  it('detects Allied, Soviet, and Yuri factions and resolves mission flavor metadata', () => {
    expect(detectCampaignFaction('ALL1', 'ALL01UMD.MAP')).toBe('allied');
    expect(detectCampaignFaction('SOV1', 'SOV06LMD.MAP')).toBe('soviet');
    expect(detectCampaignFaction('YUR1', 'YUR01UMD.MAP')).toBe('yuri');

    expect(getCampaignFactionStyle('soviet').badgeEn).toBe('SOVIET CAMPAIGN');
    expect(getCampaignFactionStyle('soviet').bannerArt).toBe('/assets/campaign/factions/soviet.webp');
    expect(getCampaignFactionStyle('allied').crestSvg).toContain('<svg');
    expect(getCampaignFactionStyle('allied').bannerArt).toBe('/assets/campaign/factions/allied.webp');
    expect(getCampaignFactionStyle('yuri').bannerArt).toBe('/assets/campaign/factions/yuri.webp');
    expect(getCampaignFactionStyle('neutral').bannerArt).toBe('/assets/campaign/factions/neutral.webp');

    const egypt = getMissionFlavor('ALL04DMD.MAP');
    expect(egypt.locationEn).toContain('Egypt');
    expect(egypt.theater).toBe('Desert');
    expect(egypt.art).toBe('/assets/campaign/theaters/desert.webp');
    expect(egypt.briefingEn.length).toBeGreaterThan(20);

    // Real retail YR Soviet Mission 2 is SOV02SMD.MAP (Snow / Black Forest)
    const dejaVu = getMissionFlavor('SOV02SMD.MAP');
    expect(dejaVu.locationEn).toContain('Black Forest');
    expect(dejaVu.theater).toBe('Snow');
    expect(dejaVu.art).toBe('/assets/campaign/missions/sov02smd.webp');
    expect(dejaVu.briefingZh.length).toBeGreaterThan(10);

    const moon = getMissionFlavor('SOV06LMD.MAP');
    expect(moon.theater).toBe('Lunar');
    expect(moon.art).toBe('/assets/campaign/theaters/lunar.webp');

    const transylvania = getMissionFlavor('SOV07TMD.MAP');
    expect(transylvania.theater).toBe('Temperate');
    expect(transylvania.art).toBe('/assets/campaign/missions/sov07tmd.webp');

    const sydney = getMissionFlavor('ALL05UMD.MAP');
    expect(sydney.theater).toBe('Urban');
    expect(sydney.art).toBe('/assets/campaign/missions/all05umd.webp');

    const seattle = getMissionFlavor('ALL03UMD.MAP');
    expect(seattle.theater).toBe('Urban');
    expect(seattle.art).toBe('/assets/campaign/missions/all03umd.webp');

    // All 14 retail campaign missions resolve to unique artwork
    const retailMissionArts = [
      'ALL01UMD', 'ALL02UMD', 'ALL03UMD', 'ALL04DMD', 'ALL05UMD', 'ALL06UMD', 'ALL07SMD',
      'SOV01UMD', 'SOV02SMD', 'SOV03UMD', 'SOV04DMD', 'SOV05UMD', 'SOV06LMD', 'SOV07TMD',
    ].map((id) => getMissionFlavor(`${id}.MAP`).art);
    expect(new Set(retailMissionArts).size).toBe(14);

    // Directory-prefixed mod scenarios still resolve cleanly
    const prefixed = getMissionFlavor('campaigns/mod/ALL04DMD.MAP');
    expect(prefixed.locationEn).toContain('Egypt');

    const unknownSnow = getMissionFlavor('campaigns/custom/CUS01SMD.MAP');
    expect(unknownSnow.theater).toBe('Snow');
    expect(unknownSnow.art).toBe('/assets/campaign/theaters/snow.webp');

    // Non-retail mod scenario filenames do not fabricate fake theater labels and inherit faction banner fallback
    const foehnStyle = getCampaignFactionStyle('foehn');
    const modScenario = getMissionFlavor('MO_A08.MAP', foehnStyle.fallbackArt);
    expect(modScenario.isKnownRetail).toBe(false);
    expect(modScenario.theater).toBeNull();
    expect(modScenario.locationEn).toBe('');
    expect(modScenario.art).toBe('/assets/campaign/factions/foehn.webp');

    expect(detectCampaignFaction('FOE01', 'FOE01.MAP', 'Foehn 01')).toBe('foehn');
    expect(detectCampaignFaction('EPS01', 'EPS01.MAP', 'Epsilon 01')).toBe('epsilon');
    expect(detectCampaignFaction('Challenges', undefined, 'Challenges')).toBe('neutral');
    expect(detectCampaignFaction('SOVEREIGN', 'VALLEY.MAP', 'Fall of Wall')).toBe('neutral');
    expect(foehnStyle.badgeEn).toBe('FOEHN CAMPAIGN');
    expect(foehnStyle.bannerArt).toBe('/assets/campaign/factions/foehn.webp');
    expect(getCampaignFactionStyle('epsilon').badgeEn).toBe('EPSILON CAMPAIGN');
    expect(getCampaignFactionStyle('epsilon').bannerArt).toBe('/assets/campaign/factions/epsilon.webp');
  });

  it('repairs truncated retail SOV1/ALL1 probe chains from probed debug_only follow-ups without touching mods', () => {
    const truncatedRetail: ProbeCampaign[] = [
      {
        id: 'ALL1',
        scenario: 'ALL01UMD.MAP',
        name: 'Operation: Time Lapse',
        debug_only: false,
        missions: [
          { scenario: 'ALL01UMD.MAP', name: 'Operation: Time Lapse', briefing: 'Allied 1' },
          { scenario: 'ALL02UMD.MAP', name: 'Operation: Hollywood and Vain', briefing: 'Allied 2' },
        ],
      },
      {
        id: 'SOV1',
        scenario: 'SOV01UMD.MAP',
        name: 'Operation: Time Shift',
        debug_only: false,
        missions: [{ scenario: 'SOV01UMD.MAP', name: 'Operation: Time Shift', briefing: 'Soviet 1' }],
      },
      {
        id: 'SOV02',
        scenario: 'SOV02SMD.MAP',
        name: 'Operation: Deja Vu',
        debug_only: true,
        missions: [
          { scenario: 'SOV02SMD.MAP', name: 'Operation: Deja Vu', briefing: 'Soviet 2' },
          { scenario: 'SOV03UMD.MAP', name: 'Operation: Brain Wash', briefing: 'Soviet 3' },
        ],
      },
      {
        id: 'SOV04',
        scenario: 'SOV04DMD.MAP',
        name: 'Operation: Romanov on the Run',
        debug_only: true,
        missions: [
          { scenario: 'SOV04DMD.MAP', name: 'Operation: Romanov on the Run', briefing: 'Soviet 4' },
          { scenario: 'SOV05UMD.MAP', name: 'Operation: Escape Velocity', briefing: 'Soviet 5' },
          { scenario: 'SOV06LMD.MAP', name: 'Operation: To The Moon', briefing: 'Soviet 6' },
          { scenario: 'SOV07TMD.MAP', name: 'Operation: Head Games', briefing: 'Soviet 7' },
        ],
      },
    ];

    const normalized = normalizeProbeCampaigns(truncatedRetail);
    expect(normalized.map((c) => c.id)).toEqual(['ALL1', 'SOV1']);
    expect(normalized[0].missions?.map((m) => m.scenario)).toEqual(['ALL01UMD.MAP', 'ALL02UMD.MAP']);
    expect(normalized[1].missions?.map((m) => m.scenario)).toEqual([
      'SOV01UMD.MAP',
      'SOV02SMD.MAP',
      'SOV03UMD.MAP',
      'SOV04DMD.MAP',
      'SOV05UMD.MAP',
      'SOV06LMD.MAP',
      'SOV07TMD.MAP',
    ]);
    expect(normalized[1].missions?.[5].briefing).toBe('Soviet 6');

    // BATTLEMD.INI mod reusing [ALL1]/[SOV1] with custom scenarios must NOT pull in inherited retail debug entries,
    // and debug_only ALL01/SOV01 entries must never be merged.
    const modWithInheritedRetailDebug: ProbeCampaign[] = [
      {
        id: 'SOV1',
        scenario: 'MOD_S01.MAP',
        name: 'Mod Soviet 01',
        debug_only: false,
        missions: [{ scenario: 'MOD_S01.MAP', name: 'Mod Soviet 01', briefing: 'Custom mod' }],
      },
      {
        id: 'SOV01',
        scenario: 'SOV01DEBUG.MAP',
        name: 'Debug 01',
        debug_only: true,
        missions: [{ scenario: 'SOV01DEBUG.MAP', name: 'Debug 01', briefing: '' }],
      },
      {
        id: 'SOV02',
        scenario: 'SOV02SMD.MAP',
        name: 'Operation: Deja Vu',
        debug_only: true,
        missions: [{ scenario: 'SOV02SMD.MAP', name: 'Operation: Deja Vu', briefing: 'Retail 2' }],
      },
    ];
    const modNormalized = normalizeProbeCampaigns(modWithInheritedRetailDebug);
    expect(modNormalized).toHaveLength(1);
    expect(modNormalized[0].missions?.map((m) => m.scenario)).toEqual(['MOD_S01.MAP']);

    // All-debug_only probe arrays return intact without duplicating merged missions across tabs.
    const allDebug: ProbeCampaign[] = [
      { id: 'SOV1', scenario: 'SOV01UMD.MAP', name: 'S1', debug_only: true, missions: [{ scenario: 'SOV01UMD.MAP', name: 'S1', briefing: '' }] },
      { id: 'SOV02', scenario: 'SOV02SMD.MAP', name: 'S2', debug_only: true, missions: [{ scenario: 'SOV02SMD.MAP', name: 'S2', briefing: '' }] },
    ];
    const allDebugNormalized = normalizeProbeCampaigns(allDebug);
    expect(allDebugNormalized).toHaveLength(2);
    expect(allDebugNormalized[0].missions?.map((m) => m.scenario)).toEqual(['SOV01UMD.MAP']);

    // Blank camp.scenario with empty missions must not synthesize an empty mission row.
    const blankLead: ProbeCampaign[] = [
      { id: 'SOV1', scenario: '   ', name: 'Broken', debug_only: false, missions: [] },
      { id: 'SOV02', scenario: 'SOV02SMD.MAP', name: 'S2', debug_only: true, missions: [{ scenario: 'SOV02SMD.MAP', name: 'S2', briefing: '' }] },
    ];
    expect(normalizeProbeCampaigns(blankLead)[0].missions).toEqual([]);
  });

  it('groups flat single-mission mod catalogs (e.g. Mental Omega) into clean faction/track tabs while keeping retail YR intact', () => {
    const flatModCampaigns: ProbeCampaign[] = [
      ...Array.from({ length: 10 }, (_, i) => ({
        id: `A${String(i + 1).padStart(2, '0')}`,
        scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
        name: `Allied ${String(i + 1).padStart(2, '0')}: Mission ${i + 1}`,
        missions: [
          {
            scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
            name: `Allied ${String(i + 1).padStart(2, '0')}: Mission ${i + 1}`,
            briefing: `Allied briefing ${i + 1}`,
          },
        ],
      })),
      {
        id: 'S01',
        scenario: 'MO_S01.MAP',
        name: 'Soviet 01: Red Dawn',
        missions: [{ scenario: 'MO_S01.MAP', name: 'Soviet 01: Red Dawn', briefing: 'Soviet briefing' }],
      },
      {
        id: 'E01',
        scenario: 'MO_E01.MAP',
        name: 'Epsilon 01: Mind Games',
        missions: [{ scenario: 'MO_E01.MAP', name: 'Epsilon 01: Mind Games', briefing: 'Epsilon briefing' }],
      },
      {
        id: 'F01',
        scenario: 'MO_F01.MAP',
        name: 'Foehn 01: Rising Tide',
        missions: [{ scenario: 'MO_F01.MAP', name: 'Foehn 01: Rising Tide', briefing: 'Foehn briefing' }],
      },
      {
        id: 'SP01',
        scenario: 'ALL_SP01.MAP',
        name: 'Special Ops 01: Covert Strike',
        missions: [{ scenario: 'ALL_SP01.MAP', name: 'Special Ops 01: Covert Strike', briefing: 'SpecOps briefing' }],
      },
      {
        id: 'CH01',
        scenario: 'SOV_CH01.MAP',
        name: 'Challenge 01: Iron Curtain',
        missions: [{ scenario: 'SOV_CH01.MAP', name: 'Challenge 01: Iron Curtain', briefing: 'Challenge briefing' }],
      },
    ];

    const grouped = buildCampaignUiGroups(flatModCampaigns, {
      alliedTag: 'ALLIED FORCES',
      sovietTag: 'SOVIET UNION',
      lang: 'en',
    });
    expect(grouped.map((g) => g.label)).toEqual([
      'Allied',
      'Soviet',
      'Epsilon',
      'Foehn',
      'Special Ops',
      'Challenges',
    ]);
    expect(grouped[0].missions.length).toBe(10);
    expect(grouped[0].faction).toBe('allied');
    expect(grouped[2].faction).toBe('epsilon');
    expect(grouped[3].faction).toBe('foehn');
    expect(grouped[4].faction).toBe('neutral');
    expect(grouped[5].faction).toBe('neutral');
    expect(grouped[0].isGroupedFlatList).toBe(true);

    // Colliding flat-group slugs receive unique IDs so every tab stays selectable
    const colliding: ProbeCampaign[] = [
      { id: 'R1', scenario: 'R1.MAP', name: 'Red & Blue 01: First', missions: [{ scenario: 'R1.MAP', name: 'Red & Blue 01: First', briefing: '' }] },
      { id: 'R2', scenario: 'R2.MAP', name: 'Red & Blue 02: Second', missions: [{ scenario: 'R2.MAP', name: 'Red & Blue 02: Second', briefing: '' }] },
      { id: 'R3', scenario: 'R3.MAP', name: 'Red-Blue 01: Third', missions: [{ scenario: 'R3.MAP', name: 'Red-Blue 01: Third', briefing: '' }] },
      { id: 'R4', scenario: 'R4.MAP', name: 'Red-Blue 02: Fourth', missions: [{ scenario: 'R4.MAP', name: 'Red-Blue 02: Fourth', briefing: '' }] },
      { id: 'R5', scenario: 'R5.MAP', name: 'Red-Blue 03: Fifth', missions: [{ scenario: 'R5.MAP', name: 'Red-Blue 03: Fifth', briefing: '' }] },
    ];
    const colGroups = buildCampaignUiGroups(colliding, {
      alliedTag: 'ALLIED FORCES',
      sovietTag: 'SOVIET UNION',
      lang: 'en',
    });
    expect(colGroups.map((g) => g.id)).toEqual(['group:red-blue', 'group:red-blue-2']);

    // Flat group labels localize cleanly in zh-CN while preserving canonical English-slug IDs
    const groupedZh = buildCampaignUiGroups(flatModCampaigns, {
      alliedTag: '盟军阵营',
      sovietTag: '苏军阵营',
      lang: 'zh-CN',
    });
    expect(groupedZh.map((g) => g.id)).toEqual([
      'group:allied',
      'group:soviet',
      'group:epsilon',
      'group:foehn',
      'group:special-ops',
      'group:challenges',
    ]);
    expect(groupedZh.map((g) => g.label)).toEqual([
      '盟军',
      '苏军',
      '厄普西隆',
      '焚风',
      '特别行动',
      '挑战任务',
    ]);

    // CJK-prefixed flat mod campaigns normalize to canonical English-slug IDs and preserve core/neutral factions
    const cjkFlatMod: ProbeCampaign[] = [
      { id: 'ZH_A1', scenario: 'A1.MAP', name: '盟军 01：破晓行动', missions: [{ scenario: 'A1.MAP', name: '盟军 01：破晓行动', briefing: '' }] },
      { id: 'ZH_S1', scenario: 'S1.MAP', name: '苏军 01：红色风暴', missions: [{ scenario: 'S1.MAP', name: '苏军 01：红色风暴', briefing: '' }] },
      { id: 'ZH_E1', scenario: 'E1.MAP', name: '厄普西隆 01：精神控制', missions: [{ scenario: 'E1.MAP', name: '厄普西隆 01：精神控制', briefing: '' }] },
      { id: 'ZH_F1', scenario: 'F1.MAP', name: '焚风 01：起风之日', missions: [{ scenario: 'F1.MAP', name: '焚风 01：起风之日', briefing: '' }] },
      { id: 'ZH_SP1', scenario: 'SP1.MAP', name: '特别行动：隐蔽突袭', missions: [{ scenario: 'SP1.MAP', name: '特别行动：隐蔽突袭', briefing: '' }] },
      { id: 'ZH_SP2', scenario: 'SP2.MAP', name: '特别行动：午夜救援', missions: [{ scenario: 'SP2.MAP', name: '特别行动：午夜救援', briefing: '' }] },
      { id: 'ZH_CH1', scenario: 'CH1.MAP', name: '挑战任务：铁幕试炼', missions: [{ scenario: 'CH1.MAP', name: '挑战任务：铁幕试炼', briefing: '' }] },
    ];
    const cjkGroups = buildCampaignUiGroups(cjkFlatMod, {
      alliedTag: '盟军阵营',
      sovietTag: '苏军阵营',
      lang: 'zh-CN',
    });
    expect(cjkGroups.map((g) => g.id)).toEqual([
      'group:allied',
      'group:soviet',
      'group:epsilon',
      'group:foehn',
      'group:special-ops',
      'group:challenges',
    ]);
    expect(cjkGroups.find((g) => g.id === 'group:special-ops')?.faction).toBe('neutral');
    expect(cjkGroups.find((g) => g.id === 'group:allied')?.faction).toBe('allied');

    // German, Thai, Vietnamese, and CJK split-mission (`01A`) prefixes normalize cleanly to canonical English-slug IDs
    const multiLangFlatMod: ProbeCampaign[] = [
      { id: 'DE_A1', scenario: 'A1.MAP', name: 'Alliierte: Prolog', missions: [{ scenario: 'A1.MAP', name: 'Alliierte: Prolog', briefing: '' }] },
      { id: 'DE_SP1', scenario: 'SP1.MAP', name: 'Spezialeinsätze: Schatten', missions: [{ scenario: 'SP1.MAP', name: 'Spezialeinsätze: Schatten', briefing: '' }] },
      { id: 'TH_A1', scenario: 'TH1.MAP', name: 'สัมพันธมิตร 01: เริ่มต้น', missions: [{ scenario: 'TH1.MAP', name: 'สัมพันธมิตร 01: เริ่มต้น', briefing: '' }] },
      { id: 'VI_SP1', scenario: 'VI1.MAP', name: 'Đặc nhiệm: Đột kích', missions: [{ scenario: 'VI1.MAP', name: 'Đặc nhiệm: Đột kích', briefing: '' }] },
      { id: 'ZH_A1A', scenario: 'ZH1A.MAP', name: '盟军 01A：前哨战', missions: [{ scenario: 'ZH1A.MAP', name: '盟军 01A：前哨战', briefing: '' }] },
    ];
    const multiLangGroups = buildCampaignUiGroups(multiLangFlatMod, {
      alliedTag: 'ALLIED FORCES',
      sovietTag: 'SOVIET UNION',
      lang: 'en',
    });
    expect(multiLangGroups.map((g) => g.id)).toEqual(['group:allied', 'group:special-ops']);
    expect(multiLangGroups[0].missions.length).toBe(3);
    expect(multiLangGroups[1].missions.length).toBe(2);
  });

  it('localizes retail YR mission titles and briefings while preserving live CJK probe text and custom mods', () => {
    const all01 = getMissionFlavor('ALL01UMD.MAP');
    expect(all01.nameZh).toBe('行动：时间流逝');
    expect(all01.briefingZh).toContain('目标 1：占领发电厂，为时间机器供电');

    // Older engine returning English retail strings gets full Chinese fallback
    const englishProbeMission = {
      scenario: 'ALL01UMD.MAP',
      name: 'Operation: Time Lapse',
      briefing: "It's only a matter of time...\n\nObjective 1: Capture Power Plants",
    };
    expect(resolveLocalizedMissionName(englishProbeMission, all01, 'en')).toBe('Operation: Time Lapse');
    expect(resolveLocalizedMissionName(englishProbeMission, all01, 'zh-CN')).toBe('行动：时间流逝');
    expect(resolveLocalizedMissionName(englishProbeMission, all01, 'th')).toBe('ปฏิบัติการ: เวลาที่หายไป');
    expect(resolveLocalizedMissionName(englishProbeMission, all01, 'vi')).toContain('Dấu Mốc Thời Gian');
    expect(resolveLocalizedMissionBriefing(englishProbeMission, all01, 'zh-CN', 'hint')).toContain(
      '目标 3：摧毁恶魔岛上的心灵控制器'
    );
    expect(resolveLocalizedMissionBriefing(englishProbeMission, all01, 'en', 'hint')).toContain(
      'Objective 1: Capture Power Plants'
    );

    // Live `--probe --lang zh-CN` or Chinese CSF strings pass through verbatim
    const cjkProbeMission = {
      scenario: 'ALL01UMD.MAP',
      name: '自定义中文任务标题',
      briefing: '自定义中文任务简报内容',
    };
    expect(resolveLocalizedMissionName(cjkProbeMission, all01, 'zh-CN')).toBe('自定义中文任务标题');
    expect(resolveLocalizedMissionBriefing(cjkProbeMission, all01, 'zh-CN', 'hint')).toBe(
      '自定义中文任务简报内容'
    );

    // Custom mod reusing ALL01UMD.MAP with a different English mission title (even with `Objective 1:`) stays untouched
    const hijackedModMission = {
      scenario: 'ALL01UMD.MAP',
      name: 'Operation: Mod Overhaul',
      briefing: 'Defend the custom mod fortress.\n\nObjective 1: Destroy the base.',
    };
    expect(resolveLocalizedMissionName(hijackedModMission, all01, 'zh-CN')).toBe(
      'Operation: Mod Overhaul'
    );
    expect(resolveLocalizedMissionBriefing(hijackedModMission, all01, 'zh-CN', 'hint')).toBe(
      'Defend the custom mod fortress.\n\nObjective 1: Destroy the base.'
    );
    expect(resolveLocalizedMissionBriefing(hijackedModMission, all01, 'de', 'hint')).toBe(
      'Defend the custom mod fortress.\n\nObjective 1: Destroy the base.'
    );
    // Custom mod reusing ALL01UMD.MAP with empty name and non-empty briefing is also preserved
    expect(
      resolveLocalizedMissionBriefing(
        { scenario: 'ALL01UMD.MAP', name: '', briefing: 'Custom untitled mod briefing.' },
        all01,
        'zh-CN',
        'hint'
      )
    ).toBe('Custom untitled mod briefing.');

    // Partial engine i18n (e.g. Thai retail title + English retail briefing) still falls back cleanly to Thai briefing
    expect(
      resolveLocalizedMissionBriefing(
        {
          scenario: 'ALL01UMD.MAP',
          name: 'ปฏิบัติการ: เวลาที่หายไป',
          briefing: "It's only a matter of time...\n\nObjective 1: Capture Power Plants",
        },
        all01,
        'th',
        'hint'
      )
    ).toBe(all01.briefingTh);

    // Genuine German retail CSF briefing on SOV02SMD (`Operation: Deja Vu`) must not be overwritten by 1-line summary
    const sov02 = getMissionFlavor('SOV02SMD.MAP');
    const germanCsfBriefing =
      'Die Zeitmaschine hat uns zurückgebracht.\n\nZiel 1: Zerstören Sie Einsteins Labor.';
    expect(
      resolveLocalizedMissionBriefing(
        { scenario: 'SOV02SMD.MAP', name: 'Operation: Deja Vu', briefing: germanCsfBriefing },
        sov02,
        'de',
        'hint'
      )
    ).toBe(germanCsfBriefing);
    // Whereas an English retail briefing on SOV02SMD in German still upgrades to German fallback
    expect(
      resolveLocalizedMissionBriefing(
        {
          scenario: 'SOV02SMD.MAP',
          name: 'Operation: Deja Vu',
          briefing: 'Destroy Einstein laboratory.\n\nObjective 1: Destroy the Chronosphere.',
        },
        sov02,
        'de',
        'hint'
      )
    ).toBe(sov02.briefingDe);

    // SOV04UMD.MAP aliases cleanly to SOV04DMD (Casablanca, Morocco)
    const sov04Alias = getMissionFlavor('SOV04UMD.MAP');
    expect(sov04Alias.isKnownRetail).toBe(true);
    expect(sov04Alias.nameZh).toBe('行动：逃亡的洛马诺夫');
    expect(sov04Alias.theater).toBe('Desert');

    // Switching back to English or German from Chinese/Vietnamese retail probe text translates cleanly instead of leaking CJK
    const zhRetailProbeMission = {
      scenario: 'ALL01UMD.MAP',
      name: '行动：时间流逝',
      briefing: '尤里让恶魔岛上的心灵控制器重新启动只是时间问题。\n\n目标 1：占领发电厂，为时间机器供电',
    };
    expect(resolveLocalizedMissionName(zhRetailProbeMission, all01, 'en')).toBe('Operation: Time Lapse');
    expect(resolveLocalizedMissionBriefing(zhRetailProbeMission, all01, 'en', 'hint')).toBe(all01.briefingEn);
    expect(resolveLocalizedMissionName(zhRetailProbeMission, all01, 'de')).toBe(all01.nameDe);
    expect(resolveLocalizedMissionBriefing(zhRetailProbeMission, all01, 'de', 'hint')).toBe(all01.briefingDe);

    // German accented `Déjà-vu` does not false-positive as Vietnamese diacritics under `lang === 'vi'`
    const sov02DeAccented = {
      scenario: 'SOV02SMD.MAP',
      name: 'Operation: Déjà-vu',
      briefing: 'Die Zeitmaschine hat uns zurückgebracht.\n\nZiel 1: Zerstören Sie Einsteins Labor.',
    };
    expect(resolveLocalizedMissionName(sov02DeAccented, getMissionFlavor('SOV02SMD.MAP'), 'vi')).toBe(
      getMissionFlavor('SOV02SMD.MAP').nameVi
    );
    expect(resolveLocalizedMissionBriefing(sov02DeAccented, getMissionFlavor('SOV02SMD.MAP'), 'vi', 'hint')).toBe(
      getMissionFlavor('SOV02SMD.MAP').briefingVi
    );

    // Live localized Latin-script retail briefings for new languages (es/pt-BR/tr/sv) are preserved rather than clobbered with English
    const esRetailMission = {
      scenario: 'ALL01UMD.MAP',
      name: 'Operation: Time Lapse',
      briefing: 'Yuri está a punto de reactivar su Dominador Psíquico.\n\nObjetivo 1: Captura las plantas de energía.',
    };
    expect(resolveLocalizedMissionBriefing(esRetailMission, all01, 'es', 'hint')).toBe(esRetailMission.briefing);
    expect(resolveLocalizedMissionBriefing(esRetailMission, all01, 'pt-BR', 'hint')).toBe(esRetailMission.briefing);
    expect(resolveLocalizedMissionBriefing(esRetailMission, all01, 'tr', 'hint')).toBe(esRetailMission.briefing);
    expect(resolveLocalizedMissionBriefing(esRetailMission, all01, 'sv', 'hint')).toBe(esRetailMission.briefing);

    // Cyrillic, Hangul, and Arabic retail briefings fall back cleanly when the launcher is switched to English or German
    for (const foreignBriefing of [
      'Юрий готовит Психический Доминатор.\n\nЗадача 1: Захватите электростанции.',
      '유리가 사이킥 도미네이터를 가동하려 합니다.\n\n목표 1: 발전소를 점령하세요.',
      'يوري على وشك تشغيل المسيطر النفسي.\n\nالهدف 1: استولِ على محطات الطاقة.',
    ]) {
      const m = { scenario: 'ALL01UMD.MAP', name: 'Operation: Time Lapse', briefing: foreignBriefing };
      expect(resolveLocalizedMissionBriefing(m, all01, 'en', 'hint')).toBe(all01.briefingEn);
      expect(resolveLocalizedMissionBriefing(m, all01, 'de', 'hint')).toBe(all01.briefingDe);
    }

    // Missing retail country INI IDs and Yuri's Army alias map to flags
    expect(resolveCountryFlagCode('Africans')).toBe('ly');
    expect(resolveCountryFlagCode('Arabs')).toBe('iq');
    expect(resolveCountryFlagCode('Confederation')).toBe('cu');
    expect(resolveCountryFlagCode("Yuri's Army")).toBe('yuri');
  });

  it('tracks highest cleared difficulty medal without downgrading and handles malformed storage safely', () => {
    let medals = saveCampaignMedal({}, 'all01umd.map', 0);
    expect(medals['ALL01UMD.MAP']).toBe(0);
    medals = saveCampaignMedal(medals, 'ALL01UMD.MAP', 2);
    expect(medals['ALL01UMD.MAP']).toBe(2);
    medals = saveCampaignMedal(medals, 'ALL01UMD.MAP', 1); // must not downgrade Brutal -> Normal
    expect(medals['ALL01UMD.MAP']).toBe(2);

    expect(renderCampaignMedalBadgeHtml(2, 'en')).toContain('Brutal');
    expect(renderCampaignMedalBadgeHtml(2, 'de')).toContain('Brutal');
    expect(renderCampaignMedalBadgeHtml(1, 'de')).toContain('Mittel');
    expect(renderCampaignMedalBadgeHtml(0, 'de')).toContain('Leicht');
    expect(renderCampaignMedalBadgeHtml(2, 'zh-CN')).toContain('冷酷通关');
    expect(renderCampaignMedalBadgeHtml(1, 'zh-CN')).toContain('中等通关');
    expect(renderCampaignMedalBadgeHtml(0, 'zh-CN')).toContain('简单通关');
    expect(renderCampaignMedalBadgeHtml(undefined, 'en')).toBe('');

    // German campaign badges & mission flavors
    expect(getCampaignFactionStyle('allied').badgeDe).toBe('ALLIIERTE KAMPAGNE');
    expect(getCampaignFactionStyle('soviet').badgeDe).toBe('SOWJET-KAMPAGNE');
    const dejaVuDe = getMissionFlavor('SOV02SMD.MAP');
    expect(dejaVuDe.locationDe).toContain('Schwarzwald');
    expect(dejaVuDe.briefingDe.length).toBeGreaterThan(20);

    // German avatar, audio cue, preset, invite, and preflight localization
    expect(avatarLabel(COMMANDER_AVATARS[1], 'de')).toBe('Chrono-Legionär');
    expect(COMMANDER_AVATARS.every((a) => a.labelEn && a.labelZh && a.labelDe && a.labelTh && a.labelVi)).toBe(true);
    const commissar = COMMANDER_AVATARS.find((a) => a.id === 'red-commissar')!;
    expect(avatarLabel(commissar, 'de')).toBe('Rote Kommissarin');
    expect(avatarLabel(commissar, 'zh-CN')).toBe('赤色政委');
    const desolator = COMMANDER_AVATARS.find((a) => a.id === 'desolator')!;
    expect(avatarLabel(desolator, 'de')).toBe('Verwüster');
    expect(avatarLabel(desolator, 'zh-CN')).toBe('辐射工兵');
    const psiAdept = COMMANDER_AVATARS.find((a) => a.id === 'psi-adept')!;
    expect(avatarLabel(psiAdept, 'de')).toBe('Psi-Adept');
    expect(avatarLabel(psiAdept, 'zh-CN')).toBe('心灵使徒');
    expect(getAudioCueLabel('matchFound', 'de').label).toContain('Schnelles Spiel');
    expect(Object.values(AUDIO_CUE_SPECS).every((s) => s.labelDe.length > 0 && s.descDe.length > 0)).toBe(true);
    expect(presetLabel(BUILTIN_SKIRMISH_PRESETS[0], 'de')).toBe('Turnier-Standard');
    expect(
      buildDiscordRoomInviteText({
        roomName: 'EU 2v2',
        mapName: 'Heck',
        playersCount: 2,
        maxPlayers: 4,
        lang: 'de',
      })
    ).toContain('Tritt meiner VERA20k-Lobby bei');
    expect(
      buildDiscordSeedInviteText({
        label: 'Arctic',
        shareCode: 'VR1-4P-42',
        players: 4,
        lang: 'de',
      })
    ).toContain('VERA20k-Zufallskarten-Seed');
    const pfSnap: PreflightEngineSnapshot = {
      veraBin: null,
      ra2Dir: null,
      ra2Valid: false,
      versionStr: null,
      liveProbeJson: null,
      retailArchives: [],
      running: null,
      backdropMode: 'full',
      backdropPaused: false,
    };
    const pfStatus = computePreflightStatus(pfSnap, null, 'de');
    expect(pfStatus.items[0].detail).toBe('Programmdatei nicht festgelegt');
    expect(renderPreflightBannerHtml('de', pfSnap, true, false)).toContain('VERA20k');
    const pfStatusEn = computePreflightStatus(pfSnap, null, 'en');
    expect(pfStatusEn.items[2].detail).toBe('Retail YR');
    expect(pfStatusEn.items[2].detail).not.toMatch(/vanilla/i);

    // Post-match summary modal labels unmodded launches as Retail Yuri's Revenge (never Vanilla)
    let postMatchHtml = '';
    const sampleExit: EngineExitEvent = {
      pid: 42,
      mode: 'skirmish',
      label: 'Tour of Egypt',
      runDir: '/tmp/run',
      exitCode: 0,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 125,
      frames: 1875,
      watch: false,
      logTail: null,
    };
    const postMatchCtx = {
      lang: 'en' as const,
      isTauri: false,
      veraBin: null,
      veraDataDir: null,
      versionStr: null,
      rulesDigest: null,
      openModal: (html: string) => {
        postMatchHtml = html;
        const el = document.createElement('div');
        el.innerHTML = html;
        return el;
      },
      closeModal: () => {},
      showToast: () => {},
      onWatchReplay: () => {},
      onRematch: () => {},
      onOpenFolder: async () => {},
      onExportDiagZip: async () => null,
    };
    openPostMatchModal(sampleExit, { mode: 'skirmish', mapName: 'Tour of Egypt', modFolder: null, startedEpochMs: 1700000000000 }, null, postMatchCtx);
    expect(postMatchHtml).toContain("Retail Yuri's Revenge");
    expect(postMatchHtml).not.toMatch(/vanilla/i);
    openPostMatchModal(sampleExit, { mode: 'skirmish', mapName: 'Tour of Egypt', modFolder: 'MentalOmega', startedEpochMs: 1700000000000 }, null, postMatchCtx);
    expect(postMatchHtml).toContain('MentalOmega');

    // Inline SVG flags: all 23 codes valid XML with zero id="", localized CSF labels, prototype-key & XSS safe
    expect(uiLangFlagCode('en')).toBe('us');
    expect(uiLangFlagCode('zh-CN')).toBe('cn');
    expect(uiLangFlagCode('zh-TW')).toBe('tw');
    expect(uiLangFlagCode('de')).toBe('de');
    expect(uiLangFlagCode('es')).toBe('es');
    expect(uiLangFlagCode('pt-BR')).toBe('br');
    expect(uiLangFlagCode('ru')).toBe('ru');
    expect(uiLangFlagCode('ko')).toBe('kr');
    expect(uiLangFlagCode('ar')).toBe('sa');
    expect(uiLangFlagCode('th')).toBe('th');
    expect(uiLangFlagCode('vi')).toBe('vn');
    expect(uiLangFlagCode('tr')).toBe('tr');
    expect(uiLangFlagCode('sv')).toBe('se');
    expect(resolveChatLangFlagCode('en')).toBe('us');
    expect(resolveChatLangFlagCode('pt-br')).toBe('br');
    expect(resolveChatLangFlagCode('vi')).toBe('vn');
    expect(resolveCountryFlagCode('Great Britain')).toBe('gb');
    const coverFlag = renderFlagSvg('us', { cover: true, className: 'opacity-90' });
    const coverOpenTag = coverFlag.slice(0, coverFlag.indexOf('>') + 1);
    expect(coverOpenTag).toContain('data-flag-icon="us"');
    expect(coverOpenTag).toContain('viewBox="0 0 720 480"');
    expect(coverOpenTag).toContain('preserveAspectRatio="xMidYMid slice"');
    expect(coverOpenTag).toContain('class="w-full h-full block opacity-90"');
    expect(coverOpenTag).not.toContain('width="');
    expect(coverOpenTag).not.toContain('height="');
    // Cover flags delegate sheen to 24-bit CSS .lang-flag-gloss rather than double-stacking vector sheen
    expect(coverOpenTag).not.toContain('vera-flag');
    expect(coverFlag).not.toContain('vera-flag-sheen');
    // Genuine 50-star US flag vector has exact 50 closed 5-point star subpaths in its white star path and ~41% canton width
    const usStarPathMatch = coverFlag.match(/<path fill="#fff" d="([^"]+)"/);
    expect(usStarPathMatch).not.toBeNull();
    const starSubpaths = (usStarPathMatch![1].match(/M\d/g) || []).length;
    expect(starSubpaths).toBe(50);
    expect(coverFlag).toContain('M0 0h295.2v258.5H0z');
    // Chinese flag canton stars have >= 10% top optical clearance (never jammed into the top button bezel)
    const cnCover = renderFlagSvg('cn', { cover: true });
    const cnCoords = Array.from(cnCover.matchAll(/,(\d+\.\d+)/g)).map((m) => Number(m[1]));
    expect(cnCoords.length).toBeGreaterThanOrEqual(50);
    expect(Math.min(...cnCoords)).toBeGreaterThanOrEqual(48);
    const defaultUsFlag = renderFlagSvg('us');
    const defaultUsOpenTag = defaultUsFlag.slice(0, defaultUsFlag.indexOf('>') + 1);
    expect(defaultUsOpenTag).toContain('width="18" height="12" preserveAspectRatio="xMidYMid slice"');
    expect(defaultUsOpenTag).toContain('vera-flag');
    expect(defaultUsFlag).toContain('class="vera-flag-sheen" pointer-events="none"');
    expect(getAudioCueLabel('matchFound', 'th').label).toContain('จับคู่ด่วน');
    expect(getAudioCueLabel('matchFound', 'vi').label).toContain('Đấu Nhanh');
    expect(presetLabel(BUILTIN_SKIRMISH_PRESETS[0], 'th')).toBe('มาตรฐานแข่งขัน');
    expect(presetLabel(BUILTIN_SKIRMISH_PRESETS[0], 'vi')).toBe('Tiêu Chuẩn Giải Đấu');
    for (const code of ALL_FLAG_CODES) {
      const svg = renderFlagSvg(code);
      expect(svg).toContain(`data-flag-icon="${code}"`);
      expect(svg).not.toMatch(/\bid=/);
      expect(svg).not.toContain('url(#');
      expect(svg).not.toContain('<use');
      const wrap = document.createElement('div');
      wrap.innerHTML = svg;
      const svgEl = wrap.querySelector('svg');
      expect(svgEl, `SVG DOM parse for ${code}`).not.toBeNull();
      const lastChild = svgEl!.lastElementChild;
      expect(lastChild?.tagName.toLowerCase(), `Topmost sheen group for ${code}`).toBe('g');
      expect(lastChild?.classList.contains('vera-flag-sheen'), `Topmost paint order for ${code}`).toBe(true);
    }
    for (const country of [
      'Random',
      'America',
      'Korea',
      'France',
      'Germany',
      'Great Britain',
      'Libya',
      'Iraq',
      'Cuba',
      'Russia',
      'Yuri',
      'Deutschland',
      'Amerika',
      'Großbritannien',
      'Juri',
      '德国',
      'Americans',
      'อเมริกา',
      'เยอรมนี',
      'อังกฤษ',
      'รัสเซีย',
      'ยูริ',
      'Mỹ',
      'Đức',
      'Anh Quốc',
      'Hàn Quốc',
      'Nga',
    ]) {
      expect(resolveCountryFlagCode(country), `Country ${country} should map to a flag`).not.toBeNull();
    }
    for (const opt of UI_LANG_OPTIONS) {
      for (const [enKey, locLabel] of Object.entries(I18N[opt.code].countries)) {
        const expectedFlag = resolveCountryFlagCode(enKey);
        expect(resolveCountryFlagCode(locLabel), `Country ${opt.code}:${locLabel} should map to ${expectedFlag}`).toBe(
          expectedFlag
        );
      }
    }
    expect(resolveCountryFlagCode('Pacific Front')).toBeNull();
    expect(resolveCountryFlagCode('constructor')).toBeNull();
    expect(resolveCountryFlagCode('toString')).toBeNull();
    expect(resolveCountryFlagCode('__proto__')).toBeNull();
    expect(resolveChatLangFlagCode('constructor')).toBeNull();
    expect(resolveChatLangFlagCode('__proto__')).toBeNull();
    expect(renderFlagSvg('<script>alert(1)</script>')).toBe('');
    const titled = renderFlagSvg('de', { title: 'Deutsch <"x">', className: 'extra"cls' });
    expect(titled).toContain('role="img" aria-label="Deutsch &lt;&quot;x&quot;&gt;"');
    expect(titled).toContain('<title>Deutsch &lt;&quot;x&quot;&gt;</title>');
    expect(titled).not.toContain('aria-hidden="true"');
    expect(titled).toContain('extra&quot;cls');
    for (const cl of CHAT_TRANSLATION_LANGUAGES) {
      const code = resolveChatLangFlagCode(cl.tag);
      expect(code, `Chat lang ${cl.tag} should map to a flag`).not.toBeNull();
      expect(renderFlagSvg(code)).toContain(`data-flag-icon="${code}"`);
    }

    // Malformed localStorage payloads never throw
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem('vera20k.campaignMedals.v1', '{broken-json');
      expect(loadCampaignMedals()).toEqual({});
      window.localStorage.setItem('vera20k.campaignMedals.v1', JSON.stringify({ 'all01umd.map': 2, bad: 99 }));
      expect(loadCampaignMedals()).toEqual({ 'ALL01UMD.MAP': 2 });
      window.localStorage.removeItem('vera20k.campaignMedals.v1');
    } else {
      expect(loadCampaignMedals()).toEqual({});
    }
  });
});
