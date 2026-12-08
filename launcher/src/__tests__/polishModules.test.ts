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
  renderCampaignMedalBadgeHtml,
  saveCampaignMedal,
} from '../features/campaignMeta';
import { COMMANDER_AVATARS, avatarLabel } from '../features/avatars';
import { AUDIO_CUE_SPECS, getAudioCueLabel } from '../features/audioCues';
import { BUILTIN_SKIRMISH_PRESETS, presetLabel } from '../features/presets';
import { buildDiscordRoomInviteText, buildDiscordSeedInviteText } from '../features/invites';
import { computePreflightStatus, renderPreflightBannerHtml, type PreflightEngineSnapshot } from '../features/preflight';
import {
  ALL_FLAG_CODES,
  renderFlagSvg,
  resolveChatLangFlagCode,
  resolveCountryFlagCode,
  uiLangFlagCode,
} from '../features/flags';
import { CHAT_TRANSLATION_LANGUAGES } from '../features/rmgAndChat';
import type { LocalMapEntry, OnlineCatalogMap, ProbeCampaign } from '../backend/tauriBridge';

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
    expect(getCampaignFactionStyle('allied').crestSvg).toContain('<svg');

    const egypt = getMissionFlavor('ALL04DMD.MAP');
    expect(egypt.locationEn).toContain('Egypt');
    expect(egypt.theater).toBe('Desert');
    expect(egypt.briefingEn.length).toBeGreaterThan(20);

    // Real retail YR Soviet Mission 2 is SOV02SMD.MAP (Snow / Black Forest)
    const dejaVu = getMissionFlavor('SOV02SMD.MAP');
    expect(dejaVu.locationEn).toContain('Black Forest');
    expect(dejaVu.theater).toBe('Snow');
    expect(dejaVu.art).toBe('/assets/maps/snow.webp');
    expect(dejaVu.briefingZh.length).toBeGreaterThan(10);

    // Directory-prefixed mod scenarios still resolve cleanly
    const prefixed = getMissionFlavor('campaigns/mod/ALL04DMD.MAP');
    expect(prefixed.locationEn).toContain('Egypt');

    const unknownSnow = getMissionFlavor('campaigns/custom/CUS01SMD.MAP');
    expect(unknownSnow.theater).toBe('Snow');

    // Non-retail mod scenario filenames do not fabricate fake theater labels
    const modScenario = getMissionFlavor('MO_A08.MAP');
    expect(modScenario.isKnownRetail).toBe(false);
    expect(modScenario.theater).toBeNull();
    expect(modScenario.locationEn).toBe('');

    expect(detectCampaignFaction('FOE01', 'FOE01.MAP', 'Foehn 01')).toBe('foehn');
    expect(detectCampaignFaction('EPS01', 'EPS01.MAP', 'Epsilon 01')).toBe('epsilon');
    expect(detectCampaignFaction('Challenges', undefined, 'Challenges')).toBe('neutral');
    expect(detectCampaignFaction('SOVEREIGN', 'VALLEY.MAP', 'Fall of Wall')).toBe('neutral');
    expect(getCampaignFactionStyle('foehn').badgeEn).toBe('FOEHN CAMPAIGN');
    expect(getCampaignFactionStyle('epsilon').badgeEn).toBe('EPSILON CAMPAIGN');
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

    // Inline SVG flags: all 22 codes valid XML with zero id="", localized CSF labels, prototype-key & XSS safe
    expect(uiLangFlagCode('en')).toBe('us');
    expect(uiLangFlagCode('de')).toBe('de');
    expect(uiLangFlagCode('zh-CN')).toBe('cn');
    expect(uiLangFlagCode('th')).toBe('th');
    expect(uiLangFlagCode('vi')).toBe('vn');
    expect(resolveChatLangFlagCode('en')).toBe('us');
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
