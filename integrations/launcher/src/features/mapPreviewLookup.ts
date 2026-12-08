import type {
  HdMapPreview,
  LocalMapEntry,
  MapCardPreview,
  OnlineCatalogMap,
} from '../backend/tauriBridge';

export interface NamedMapPreviewResult {
  src: string;
  fallbackSrc: string;
  isWeb: boolean;
  isLiveHd: boolean;
  isLoading: boolean;
  onlineSha: string | null;
  onlineMap: OnlineCatalogMap | null;
  localMap: LocalMapEntry | null;
  spawns: { n: number; x: number; y: number }[];
  sha: string | null;
}

export interface MapPreviewLookupIndex {
  localByExact: Map<string, LocalMapEntry>;
  localByNorm: Map<string, LocalMapEntry>;
  onlineByExact: Map<string, OnlineCatalogMap>;
  onlineByNorm: Map<string, OnlineCatalogMap>;
}

/**
 * Strips common RA2/YR map extensions and normalizes spacing/punctuation for
 * resilient cross-source map matching (room_summary.map, replays, online catalog).
 */
export function stripMapFileExt(raw: string): string {
  return raw.trim().replace(/\.(map|yrm|mpr|mmx|yro)$/i, '');
}

export function normalizeMapLookupKey(raw: string | null | undefined): string {
  const base = stripMapFileExt(String(raw || '')).toLowerCase();
  if (!base) return '';
  return base
    .replace(/[_-]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/**
 * Strips leading player-count prefixes like `[4] `, `(6) `, `4P ` ONLY as a
 * secondary normalized key so `Tour of Egypt` can match `(4) Tour of Egypt`
 * when no exact title collision exists.
 */
function stripPlayerCountPrefix(norm: string): string {
  return norm.replace(/^(?:\[\d+\]|\(\d+\)|\d+p)\s+/i, '').trim();
}

export function safeOnlinePreviewUrl(om: OnlineCatalogMap, lobbyUrl: string): string | null {
  const raw = (om.previewUrl || '').trim();
  if (raw && /^https?:\/\//i.test(raw)) return raw;
  const sha = (om.sha256 || '').trim().toLowerCase();
  if (!/^[a-f0-9]{64}$/.test(sha)) return null;
  const base = (lobbyUrl || 'https://lobby.vera20k.org').trim().replace(/\/+$/, '');
  if (!/^https?:\/\//i.test(base)) return null;
  return `${base}/v1/library/previews/${sha}.png`;
}

export function buildMapPreviewLookupIndex(
  localMaps: readonly LocalMapEntry[],
  onlineMaps: readonly OnlineCatalogMap[]
): MapPreviewLookupIndex {
  const localByExact = new Map<string, LocalMapEntry>();
  const localByNorm = new Map<string, LocalMapEntry>();
  const onlineByExact = new Map<string, OnlineCatalogMap>();
  const onlineByNorm = new Map<string, OnlineCatalogMap>();

  const putUnique = <T>(map: Map<string, T>, key: string, value: T) => {
    if (key && !map.has(key)) map.set(key, value);
  };

  // Pass 1: exact and unstripped normalized keys take priority
  for (const lm of localMaps) {
    const exactName = lm.name.trim().toLowerCase();
    const exactFile = lm.filename.trim().toLowerCase();
    const exactStem = stripMapFileExt(lm.filename).toLowerCase();
    putUnique(localByExact, exactName, lm);
    putUnique(localByExact, exactFile, lm);
    putUnique(localByExact, exactStem, lm);

    const normName = normalizeMapLookupKey(lm.name);
    const normFile = normalizeMapLookupKey(lm.filename);
    putUnique(localByNorm, normName, lm);
    putUnique(localByNorm, normFile, lm);
  }
  // Pass 2: stripped player-count prefix fallbacks only fill unused keys
  for (const lm of localMaps) {
    const strippedName = stripPlayerCountPrefix(normalizeMapLookupKey(lm.name));
    if (strippedName && strippedName.length >= 4) {
      putUnique(localByNorm, strippedName, lm);
    }
  }

  // Pass 1: exact and unstripped normalized keys take priority
  for (const om of onlineMaps) {
    const exactName = om.name.trim().toLowerCase();
    const exactFile = om.fileName.trim().toLowerCase();
    const exactStem = stripMapFileExt(om.fileName).toLowerCase();
    putUnique(onlineByExact, exactName, om);
    putUnique(onlineByExact, exactFile, om);
    putUnique(onlineByExact, exactStem, om);

    const normName = normalizeMapLookupKey(om.name);
    const normFile = normalizeMapLookupKey(om.fileName);
    putUnique(onlineByNorm, normName, om);
    putUnique(onlineByNorm, normFile, om);
  }
  // Pass 2: stripped player-count prefix fallbacks only fill unused keys
  for (const om of onlineMaps) {
    const strippedName = stripPlayerCountPrefix(normalizeMapLookupKey(om.name));
    if (strippedName && strippedName.length >= 4) {
      putUnique(onlineByNorm, strippedName, om);
    }
  }

  return { localByExact, localByNorm, onlineByExact, onlineByNorm };
}

export function lookupMapEntriesByName(
  rawMapName: string | null | undefined,
  index: MapPreviewLookupIndex
): { localMap: LocalMapEntry | null; onlineMap: OnlineCatalogMap | null } {
  const raw = (rawMapName || '').trim();
  if (!raw) return { localMap: null, onlineMap: null };

  const lower = raw.toLowerCase();
  const stem = stripMapFileExt(raw).toLowerCase();
  const norm = normalizeMapLookupKey(raw);
  const stripped = stripPlayerCountPrefix(norm);

  const localMap =
    index.localByExact.get(lower) ||
    index.localByExact.get(stem) ||
    index.localByNorm.get(norm) ||
    (stripped.length >= 4 ? index.localByNorm.get(stripped) : undefined) ||
    null;

  const onlineMap =
    index.onlineByExact.get(lower) ||
    index.onlineByExact.get(stem) ||
    index.onlineByNorm.get(norm) ||
    (stripped.length >= 4 ? index.onlineByNorm.get(stripped) : undefined) ||
    null;

  return { localMap, onlineMap };
}

export interface ResolveNamedMapPreviewParams {
  rawMapName: string | null | undefined;
  index: MapPreviewLookupIndex;
  hdPreviews: Record<string, HdMapPreview>;
  mapCardPreviews: Record<string, MapCardPreview>;
  hdPreviewLoading: ReadonlySet<string>;
  onlinePreviewFailed: ReadonlySet<string>;
  lobbyUrl: string;
  fallbackArt: string;
  fallbackSpawns?: { n: number; x: number; y: number }[];
  theaterFallbackArt?: (theater: string) => string;
  fullSize?: boolean;
}

/**
 * Resolves the highest-fidelity available map preview for an arbitrary map name:
 * 1. Local full HD render cache (`hdPreviews`)
 * 2. Local cached card thumbnail (`mapCardPreviews`, when `!fullSize`)
 * 3. Live web HD preview from `lobby.vera20k.org` (`onlineMap`)
 * 4. Local theater fallback (if matched locally) or stock fallback art
 */
export function resolveNamedMapPreview(params: ResolveNamedMapPreviewParams): NamedMapPreviewResult {
  const {
    rawMapName,
    index,
    hdPreviews,
    mapCardPreviews,
    hdPreviewLoading,
    onlinePreviewFailed,
    lobbyUrl,
    fallbackArt,
    fallbackSpawns = [],
    theaterFallbackArt,
    fullSize = false,
  } = params;

  const { localMap, onlineMap } = lookupMapEntriesByName(rawMapName, index);
  const localFallback = localMap && theaterFallbackArt ? theaterFallbackArt(localMap.theater) : fallbackArt;

  if (localMap) {
    const hd = hdPreviews[localMap.path];
    if (hd?.dataUrl) {
      return {
        src: hd.dataUrl,
        fallbackSrc: localFallback,
        isWeb: false,
        isLiveHd: true,
        isLoading: false,
        onlineSha: null,
        onlineMap,
        localMap,
        spawns: hd.markers.length > 0 ? hd.markers : fallbackSpawns,
        sha: hd.sha256,
      };
    }
    if (!fullSize) {
      const card = mapCardPreviews[localMap.path];
      if (card?.dataUrl) {
        return {
          src: card.dataUrl,
          fallbackSrc: localFallback,
          isWeb: false,
          isLiveHd: card.kind === 'hd',
          isLoading: false,
          onlineSha: null,
          onlineMap,
          localMap,
          spawns: card.markers.length > 0 ? card.markers : fallbackSpawns,
          sha: card.sha256,
        };
      }
    }
  }

  if (onlineMap && !onlinePreviewFailed.has(onlineMap.sha256)) {
    const webUrl = safeOnlinePreviewUrl(onlineMap, lobbyUrl);
    if (webUrl) {
      return {
        src: webUrl,
        fallbackSrc: localFallback,
        isWeb: true,
        isLiveHd: true,
        isLoading: false,
        onlineSha: onlineMap.sha256,
        onlineMap,
        localMap,
        spawns: [],
        sha: onlineMap.sha256,
      };
    }
  }

  if (localMap) {
    const card = mapCardPreviews[localMap.path];
    if (card?.dataUrl) {
      return {
        src: card.dataUrl,
        fallbackSrc: localFallback,
        isWeb: false,
        isLiveHd: card.kind === 'hd',
        isLoading: hdPreviewLoading.has(localMap.path),
        onlineSha: null,
        onlineMap,
        localMap,
        spawns: card.markers.length > 0 ? card.markers : fallbackSpawns,
        sha: card.sha256,
      };
    }
    return {
      src: localFallback,
      fallbackSrc: localFallback,
      isWeb: false,
      isLiveHd: false,
      isLoading: hdPreviewLoading.has(localMap.path),
      onlineSha: null,
      onlineMap,
      localMap,
      spawns: fallbackSpawns,
      sha: onlineMap?.sha256 || null,
    };
  }

  return {
    src: fallbackArt,
    fallbackSrc: fallbackArt,
    isWeb: false,
    isLiveHd: false,
    isLoading: false,
    onlineSha: null,
    onlineMap: null,
    localMap: null,
    spawns: fallbackSpawns,
    sha: null,
  };
}
