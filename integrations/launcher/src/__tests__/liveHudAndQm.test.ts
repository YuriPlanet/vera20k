import { describe, expect, it } from 'vitest';
import type { LocalMapEntry } from '../backend/tauriBridge';
import {
  buildQuickMatchPoolItems,
  computeLiveHudModel,
  formatElapsedMmSs,
  formatQmSearchWindowLabel,
  selectQuickMatchLocalMaps,
  wrapPoolIndex,
  type FeaturedPoolSeed,
  type LiveHudSnapshotInput,
} from '../features/liveHudAndQm';

function baseHudInput(overrides: Partial<LiveHudSnapshotInput> = {}): LiveHudSnapshotInput {
  return {
    lang: 'en',
    planetView: false,
    topSection: 'library',
    subTab: 'maps',
    isLiveOnline: true,
    onlineConnected: true,
    inOnlineRoom: false,
    demoRoomJoined: true,
    roomName: "Halvor's_game",
    mapName: 'Little Big Lake',
    seatedCount: 4,
    maxUsers: 8,
    humanCount: 4,
    readyCount: 3,
    qmSearching: false,
    onlineQmInQueue: false,
    qmElapsedSec: 0,
    ...overrides,
  };
}

function makeLocalMap(overrides: Partial<LocalMapEntry>): LocalMapEntry {
  return {
    name: 'Tourney Two',
    filename: 'tn02.map',
    path: '/maps/tn02.map',
    maxPlayers: 2,
    theater: 'TEMPERATE',
    sizeBytes: 98_000,
    modifiedEpochMs: 1_700_000_000_000,
    source: 'vera-maps',
    ...overrides,
  };
}

describe('liveHudAndQm — timers, phases & Live HUD model', () => {
  it('formats MM:SS timers and OS search-window phases across EN / DE / zh-CN', () => {
    expect(formatElapsedMmSs(0)).toBe('00:00');
    expect(formatElapsedMmSs(59)).toBe('00:59');
    expect(formatElapsedMmSs(125)).toBe('02:05');
    expect(formatElapsedMmSs(-12)).toBe('00:00');

    expect(formatQmSearchWindowLabel(15, 'en')).toContain('60%');
    expect(formatQmSearchWindowLabel(75, 'en')).toContain('Expanded');
    expect(formatQmSearchWindowLabel(15, 'de')).toContain('60-%');
    expect(formatQmSearchWindowLabel(75, 'de')).toContain('Erweitertes');
    expect(formatQmSearchWindowLabel(15, 'zh-CN')).toContain('60%');
    expect(formatQmSearchWindowLabel(75, 'zh-CN')).toContain('放宽');
  });

  it('hides Live HUD pill in Orbit View, when idle, or when already on the active Room / QM screen', () => {
    // Live Tauri mode without an actual online room must NOT leak demoRoomJoined
    expect(computeLiveHudModel(baseHudInput({ inOnlineRoom: false, demoRoomJoined: true }))).toEqual({
      visible: false,
    });

    // Orbit View hides pill even while in a live room
    expect(computeLiveHudModel(baseHudInput({ inOnlineRoom: true, planetView: true }))).toEqual({
      visible: false,
    });

    // Viewing the Room Studio hides the Room pill (non-redundant)
    expect(
      computeLiveHudModel(baseHudInput({ inOnlineRoom: true, topSection: 'multiplayer', subTab: 'room' }))
    ).toEqual({ visible: false });

    // Viewing Quick Match hides the QM pill (non-redundant)
    expect(
      computeLiveHudModel(baseHudInput({ qmSearching: true, topSection: 'multiplayer', subTab: 'quickmatch' }))
    ).toEqual({ visible: false });
  });

  it('computes Active Room & All-Ready states and Quick Match Queue pill across languages', () => {
    const partial = computeLiveHudModel(
      baseHudInput({ inOnlineRoom: true, seatedCount: 5, maxUsers: 8, humanCount: 4, readyCount: 3 })
    );
    expect(partial.visible).toBe(true);
    if (partial.visible && partial.kind === 'room') {
      expect(partial.tone).toBe('room');
      expect(partial.allReady).toBe(false);
      expect(partial.rosterText).toBe('5/8');
      expect(partial.readyText).toBe('3/4 Ready');
    }

    const readyDe = computeLiveHudModel(
      baseHudInput({
        lang: 'de',
        inOnlineRoom: true,
        seatedCount: 4,
        maxUsers: 8,
        humanCount: 4,
        readyCount: 4,
      })
    );
    expect(readyDe.visible).toBe(true);
    if (readyDe.visible && readyDe.kind === 'room') {
      expect(readyDe.tone).toBe('ready');
      expect(readyDe.allReady).toBe(true);
      expect(readyDe.readyText).toBe('ALLE BEREIT');
    }

    const qmZh = computeLiveHudModel(
      baseHudInput({ lang: 'zh-CN', qmSearching: true, qmElapsedSec: 84 })
    );
    expect(qmZh.visible).toBe(true);
    if (qmZh.visible && qmZh.kind === 'qm') {
      expect(qmZh.timerText).toBe('01:24');
      expect(qmZh.phaseText).toBe('宽窗口');
      expect(qmZh.cancelLabel).toBe('取消');
    }
  });
});

describe('liveHudAndQm — Quick Match 1v1 Map-Pool Showcase', () => {
  const featuredSeeds: FeaturedPoolSeed[] = [
    {
      id: 'tourneyb',
      name: 'Tournament Map B',
      scenario: 'TN02T2.MAP',
      theater: 'Temperate',
      capacity: 2,
      sizeLabel: '96 KB',
      previewSrc: '/assets/maps/veralive.jpg',
      spawns: [
        { n: 1, x: 24, y: 30 },
        { n: 2, x: 76, y: 70 },
      ],
    },
    {
      id: 'tourofegypt',
      name: 'Tour of Egypt',
      scenario: 'EGYPT.MAP',
      theater: 'Desert',
      capacity: 4,
      sizeLabel: '134 KB',
      previewSrc: '/assets/maps/desert.jpg',
      spawns: [],
    },
  ];

  it('falls back to featured pool seeds when no local 2P maps exist and wraps indices cleanly', () => {
    const res = buildQuickMatchPoolItems({
      localMaps: [makeLocalMap({ maxPlayers: 8, name: 'Big 8P' })],
      hdPreviews: {},
      cardPreviews: {},
      featuredSeeds,
      formatBytesFn: (b) => `${Math.round(b / 1024)} KB`,
      theaterFallbackFn: () => null,
    });
    expect(res.source).toBe('featured');
    expect(res.totalPoolCount).toBe(2);
    expect(res.items.map((i) => i.name)).toEqual(['Tournament Map B', 'Tour of Egypt']);

    expect(wrapPoolIndex(-1, 5)).toBe(4);
    expect(wrapPoolIndex(5, 5)).toBe(0);
    expect(wrapPoolIndex(2, 0)).toBe(0);
  });

  it('showcases local 2P maps in deterministic alphabetical order regardless of async HD completion', () => {
    const mZulu = makeLocalMap({ name: 'Zulu Duel', path: '/maps/zulu.map' });
    const mAlpha = makeLocalMap({ name: 'Alpha Duel', path: '/maps/alpha.map' });
    const res = buildQuickMatchPoolItems({
      localMaps: [mZulu, mAlpha],
      hdPreviews: {
        '/maps/zulu.map': {
          sha256: 'a'.repeat(64),
          dataUrl: 'data:image/png;base64,HD=',
          markers: [
            { n: 1, x: 20, y: 30 },
            { n: 2, x: 80, y: 70 },
          ],
          cached: true,
        },
      },
      cardPreviews: {},
      featuredSeeds,
      formatBytesFn: (b) => `${Math.round(b / 1024)} KB`,
      theaterFallbackFn: () => '/fallback.jpg',
    });
    expect(res.source).toBe('local');
    expect(res.totalPoolCount).toBe(2);
    // Strict alphabetical order: Zulu completing HD first never shuffles Alpha out of index 0
    expect(res.items.map((i) => i.name)).toEqual(['Alpha Duel', 'Zulu Duel']);
    expect(res.items[0].previewSrc).toBe('/fallback.jpg');
    expect(res.items[1].previewSrc).toBe('data:image/png;base64,HD=');
    expect(res.items[1].spawns).toHaveLength(2);
  });

  it('excludes ephemeral generated RMG maps and maps whose preview markers show != 2 spawns from 1v1 Quick Match', () => {
    const genuine2p = makeLocalMap({ name: '[2] Ancient Dune', path: '/maps/2_ancient_dune.map' });
    const mislabeled5p = makeLocalMap({
      name: '(Kecodon)(Evilneon)(rm0)(MCP) shitpostXL',
      filename: '(Kecodon)(Evilneon)(rm0)(MCP)_shitpostXL.map',
      path: '/maps/shitpostXL.map',
      maxPlayers: 2,
    });
    const generated2p = makeLocalMap({
      name: 'Random Duel',
      path: '/gen/random.yrm',
      source: 'generated',
    });
    const network2p = makeLocalMap({
      name: 'Downloaded Room Map',
      path: '/net/room.map',
      source: 'network-maps',
    });
    const campaignFixture2p = makeLocalMap({
      name: 'ZDepth Fixture',
      path: '/ra2/zdepth.map',
      source: 'retail-loose',
      quickMatchEligible: false,
    });
    const cardMislabeled5p = makeLocalMap({
      name: 'Card Five Spawns',
      path: '/maps/card5.map',
      maxPlayers: 2,
    });

    const selected = selectQuickMatchLocalMaps({
      localMaps: [mislabeled5p, generated2p, network2p, campaignFixture2p, cardMislabeled5p, genuine2p],
      hdPreviews: {
        '/maps/shitpostXL.map': {
          sha256: 'b'.repeat(64),
          dataUrl: 'data:image/png;base64,HD=',
          markers: [
            { n: 1, x: 10, y: 20 },
            { n: 2, x: 80, y: 50 },
            { n: 3, x: 12, y: 40 },
            { n: 4, x: 15, y: 70 },
            { n: 5, x: 14, y: 55 },
          ],
          cached: true,
        },
        '/maps/card5.map': {
          sha256: 'c'.repeat(64),
          dataUrl: 'data:image/png;base64,HD=',
          markers: [],
          cached: true,
        },
      },
      cardPreviews: {
        '/maps/card5.map': {
          path: '/maps/card5.map',
          sha256: 'c'.repeat(64),
          kind: 'hd',
          dataUrl: 'data:image/png;base64,CARD=',
          markers: [
            { n: 1, x: 10, y: 20 },
            { n: 2, x: 80, y: 50 },
            { n: 3, x: 12, y: 40 },
          ],
        },
      },
    });

    expect(selected.map((m) => m.path)).toEqual(['/maps/2_ancient_dune.map']);

    const pool = buildQuickMatchPoolItems({
      localMaps: [mislabeled5p, generated2p, genuine2p],
      hdPreviews: {
        '/maps/shitpostXL.map': {
          sha256: 'b'.repeat(64),
          dataUrl: 'data:image/png;base64,HD=',
          markers: [
            { n: 1, x: 10, y: 20 },
            { n: 2, x: 80, y: 50 },
            { n: 3, x: 12, y: 40 },
            { n: 4, x: 15, y: 70 },
            { n: 5, x: 14, y: 55 },
          ],
          cached: true,
        },
      },
      cardPreviews: {},
      featuredSeeds,
      formatBytesFn: (b) => `${Math.round(b / 1024)} KB`,
      theaterFallbackFn: () => null,
    });
    expect(pool.totalPoolCount).toBe(1);
    expect(pool.items.map((i) => i.name)).toEqual(['[2] Ancient Dune']);
  });
});
