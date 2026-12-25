import { sizeMatches, capacityMatches } from '../features/mapBrowser';
import { describe, expect, it } from 'vitest';
import type { LocalMapEntry, OnlineCatalogMap } from '../backend/tauriBridge';
import {
  buildDropOverlayModel,
  classifyDroppedPaths,
  fileBaseName,
  getMapSortOptions,
  isExternalFileDrag,
  isSupportedMapPath,
  isSupportedReplayPath,
  normalizeMapSortMode,
  recordRecentMapList,
  resolveRecentLocalMaps,
  sortLocalMaps,
  sortOnlineMaps,
} from '../features/mapLibraryTools';

function makeLocalMap(overrides: Partial<LocalMapEntry>): LocalMapEntry {
  return {
    name: 'Test Map',
    filename: 'test.map',
    path: '/maps/test.map',
    maxPlayers: 4,
    theater: 'TEMPERATE',
    sizeBytes: 120_000,
    modifiedEpochMs: 1_700_000_000_000,
    source: 'vera-maps',
    ...overrides,
  };
}

function makeOnlineMap(overrides: Partial<OnlineCatalogMap>): OnlineCatalogMap {
  return {
    sha256: 'a'.repeat(64),
    name: 'Online Arena',
    fileName: 'online_arena.map',
    players: 4,
    byteLength: 200_000,
    categories: ['standard'],
    installed: false,
    ...overrides,
  };
}

describe('mapLibraryTools — drop classifier & overlay model', () => {
  it('classifies maps, replays, mixed bundles, folders, and empty input cleanly', () => {
    expect(isSupportedMapPath('/maps/Heck.MAP')).toBe(true);
    expect(isSupportedMapPath('C:\\Maps\\bay.yrm')).toBe(true);
    expect(isSupportedMapPath('/tmp/classic.mpr')).toBe(true);
    expect(isSupportedMapPath('/tmp/match.json.gz')).toBe(false);

    expect(isSupportedReplayPath('/replays/match.json.gz')).toBe(true);
    expect(isSupportedReplayPath('/replays/MATCH.JSON')).toBe(true);
    expect(isSupportedReplayPath('/replays/replay_tick9_70.vrep')).toBe(true);
    expect(isSupportedReplayPath('/maps/heck.map')).toBe(false);

    expect(fileBaseName('/opt/games/RA2/')).toBe('RA2');
    expect(fileBaseName('C:\\Games\\YR\\heck.map')).toBe('heck.map');

    expect(classifyDroppedPaths([])).toEqual({
      maps: [],
      replays: [],
      other: [],
      category: 'empty',
    });

    expect(classifyDroppedPaths(['/maps/a.map', '/maps/b.yrm'])).toEqual({
      maps: ['/maps/a.map', '/maps/b.yrm'],
      replays: [],
      other: [],
      category: 'maps',
    });

    expect(classifyDroppedPaths(['/replays/game1.json.gz'])).toEqual({
      maps: [],
      replays: ['/replays/game1.json.gz'],
      other: [],
      category: 'replay',
    });

    expect(classifyDroppedPaths(['/maps/a.map', '/replays/game1.json.gz', '/tmp/readme.txt'])).toEqual({
      maps: ['/maps/a.map'],
      replays: ['/replays/game1.json.gz'],
      other: ['/tmp/readme.txt'],
      category: 'mixed',
    });

    expect(classifyDroppedPaths(['/Games/RA2'])).toEqual({
      maps: [],
      replays: [],
      other: ['/Games/RA2'],
      category: 'other',
    });
  });

  it('builds localized Orbital Glass overlay models across EN / DE / zh-CN', () => {
    const defEn = buildDropOverlayModel(null, 'en');
    expect(defEn.tone).toBe('default');
    expect(defEn.title).toBe('Drop maps to import · Drop replay to watch');
    expect(defEn.highlightMaps && defEn.highlightReplay && defEn.highlightFolder).toBe(true);

    const defDe = buildDropOverlayModel([], 'de');
    expect(defDe.tone).toBe('default');
    expect(defDe.title).toContain('Karten');
    expect(defDe.title).toContain('Replay');

    const defZh = buildDropOverlayModel([], 'zh-CN');
    expect(defZh.tone).toBe('default');
    expect(defZh.title).toContain('地图');
    expect(defZh.title).toContain('录像');

    const mapsModel = buildDropOverlayModel(['/a/one.map', '/a/two.yrm', '/a/three.mpr'], 'en');
    expect(mapsModel.tone).toBe('maps');
    expect(mapsModel.title).toBe('Drop to Import 3 Maps');
    expect(mapsModel.detail).toBe('one.map · two.yrm (+1 more)');
    expect(mapsModel.highlightMaps).toBe(true);
    expect(mapsModel.highlightReplay).toBe(false);

    const replayModel = buildDropOverlayModel(['/replays/epic_match.json.gz'], 'de');
    expect(replayModel.tone).toBe('replay');
    expect(replayModel.detail).toBe('epic_match.json.gz');
    expect(replayModel.highlightReplay).toBe(true);
    expect(replayModel.highlightMaps).toBe(false);

    const mixedModel = buildDropOverlayModel(['/a/heck.map', '/r/match.json.gz'], 'zh-CN');
    expect(mixedModel.tone).toBe('mixed');
    expect(mixedModel.highlightMaps).toBe(true);
    expect(mixedModel.highlightReplay).toBe(true);
    expect(mixedModel.detail).toBe('heck.map · match.json.gz');

    const folderModel = buildDropOverlayModel(['/Games/CommandAndConquerYR/'], 'en');
    expect(folderModel.tone).toBe('folder');
    expect(folderModel.detail).toBe('CommandAndConquerYR');
    expect(folderModel.highlightFolder).toBe(true);
  });

  it('guards HTML5 drag events to external file drags only', () => {
    expect(isExternalFileDrag(null)).toBe(false);
    expect(isExternalFileDrag({ types: ['text/plain'] } as unknown as DataTransfer)).toBe(false);
    expect(isExternalFileDrag({ types: ['Files'] } as unknown as DataTransfer)).toBe(true);
  });
});

describe('mapLibraryTools — sorting & recently played maps', () => {
  it('provides localized sort options and safe normalization', () => {
    expect(normalizeMapSortMode('players')).toBe('players');
    expect(normalizeMapSortMode('size')).toBe('size');
    expect(normalizeMapSortMode('recent')).toBe('recent');
    expect(normalizeMapSortMode('bogus')).toBe('name');

    expect(getMapSortOptions('en').map((o) => o.id)).toEqual(['name', 'players', 'size', 'recent']);
    expect(getMapSortOptions('de')[3].label).toContain('Zuletzt');
    expect(getMapSortOptions('zh-CN')[3].label).toContain('最近');
  });

  it('records recent maps with deduping, slash normalization, and cap', () => {
    let list = recordRecentMapList([], '/Maps/Heck.map');
    list = recordRecentMapList(list, '/Maps/Bay.yrm');
    list = recordRecentMapList(list, '/maps/heck.map'); // duplicate (case-insensitive)
    expect(list).toEqual(['/maps/heck.map', '/Maps/Bay.yrm']);

    const capped = recordRecentMapList(['/m/1.map', '/m/2.map', '/m/3.map'], '/m/4.map', 3);
    expect(capped).toEqual(['/m/4.map', '/m/1.map', '/m/2.map']);
    expect(recordRecentMapList(capped, '   ', 3)).toEqual(capped);
  });

  it('sorts local maps deterministically by Name, Players, Size, and Recently Played', () => {
    const maps: LocalMapEntry[] = [
      makeLocalMap({ name: 'Zebra Canyon', path: '/maps/zebra.map', maxPlayers: 2, sizeBytes: 500_000 }),
      makeLocalMap({ name: 'Arctic Circle', path: '/maps/arctic.map', maxPlayers: 8, sizeBytes: 150_000 }),
      makeLocalMap({ name: 'Bay of Pigs', path: '/maps/bay.map', maxPlayers: 4, sizeBytes: 300_000 }),
    ];
    const recent = ['/maps/bay.map', '/maps/zebra.map'];

    expect(sortLocalMaps(maps, 'name', recent).map((m) => m.name)).toEqual([
      'Arctic Circle',
      'Bay of Pigs',
      'Zebra Canyon',
    ]);
    expect(sortLocalMaps(maps, 'players', recent).map((m) => m.name)).toEqual([
      'Arctic Circle',
      'Bay of Pigs',
      'Zebra Canyon',
    ]);
    expect(sortLocalMaps(maps, 'size', recent).map((m) => m.name)).toEqual([
      'Zebra Canyon',
      'Bay of Pigs',
      'Arctic Circle',
    ]);
    expect(sortLocalMaps(maps, 'recent', recent).map((m) => m.name)).toEqual([
      'Bay of Pigs',
      'Zebra Canyon',
      'Arctic Circle',
    ]);
    // Pure: original array unchanged
    expect(maps[0].name).toBe('Zebra Canyon');
  });

  it('sorts online maps by Name, Players, Size, and Recently Played via resolved local path', () => {
    const a = makeOnlineMap({ sha256: '1'.repeat(64), name: 'Zephyr', players: 2, byteLength: 900_000 });
    const b = makeOnlineMap({ sha256: '2'.repeat(64), name: 'Alpine', players: 8, byteLength: 120_000 });
    const c = makeOnlineMap({ sha256: '3'.repeat(64), name: 'Canyon', players: 6, byteLength: 400_000 });
    const pathMap = new Map<string, string | null>([
      [a.sha256, null],
      [b.sha256, '/maps/alpine.map'],
      [c.sha256, '/maps/canyon.map'],
    ]);
    const recent = ['/maps/canyon.map', '/maps/alpine.map'];

    expect(sortOnlineMaps([a, b, c], 'name', pathMap, recent).map((m) => m.name)).toEqual([
      'Alpine',
      'Canyon',
      'Zephyr',
    ]);
    expect(sortOnlineMaps([a, b, c], 'players', pathMap, recent).map((m) => m.name)).toEqual([
      'Alpine',
      'Canyon',
      'Zephyr',
    ]);
    expect(sortOnlineMaps([a, b, c], 'size', pathMap, recent).map((m) => m.name)).toEqual([
      'Zephyr',
      'Canyon',
      'Alpine',
    ]);
    expect(sortOnlineMaps([a, b, c], 'recent', pathMap, recent).map((m) => m.name)).toEqual([
      'Canyon',
      'Alpine',
      'Zephyr',
    ]);
  });

  it('resolves existing recent local maps in recency order and skips deleted paths', () => {
    const localMaps = [
      makeLocalMap({ name: 'Heck', path: '/maps/heck.map' }),
      makeLocalMap({ name: 'Bay', path: '/maps/bay.map' }),
      makeLocalMap({ name: 'Snow', path: '/maps/snow.map' }),
    ];
    const resolved = resolveRecentLocalMaps(
      ['/maps/deleted.map', '/maps/snow.map', '/maps/heck.map', '/maps/snow.map'],
      localMaps,
      2
    );
    expect(resolved.map((m) => m.name)).toEqual(['Snow', 'Heck']);
  });
});

it('sorts by battlefield area and leaves unknown dimensions unclassified', () => {
  const huge = makeLocalMap({ dimensions: [160, 160], sizeBytes: 4 });
  const small = makeLocalMap({ dimensions: [79, 80], sizeBytes: 9999 });
  const unknown = makeLocalMap({ sizeBytes: 999999 });
  expect(sortLocalMaps([small, unknown, huge], 'size', [])).toEqual([huge, small, unknown]);
  expect(sizeMatches(unknown, 'all')).toBe(true);
  expect(sizeMatches(unknown, 'small')).toBe(false);
  expect(sizeMatches(small, 'small')).toBe(true);
  expect(sizeMatches(huge, 'huge')).toBe(true);
  expect(capacityMatches(60, '60+')).toBe(true);
  expect(capacityMatches(30, '60+')).toBe(false);
});
