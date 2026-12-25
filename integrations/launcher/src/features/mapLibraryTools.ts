import { mapArea } from './mapBrowser';
import type { LocalMapEntry, OnlineCatalogMap } from '../backend/tauriBridge';
import type { UiLang } from '../i18n/translations';
import { pickLang } from '../i18n/translations';

export type DropCategory = 'empty' | 'maps' | 'replay' | 'mixed' | 'other';
export type DropOverlayTone = 'default' | 'maps' | 'replay' | 'mixed' | 'folder';

export interface DroppedFilesSummary {
  maps: string[];
  replays: string[];
  other: string[];
  category: DropCategory;
}

export interface DropOverlayViewModel {
  tone: DropOverlayTone;
  badge: string;
  title: string;
  subtitle: string;
  detail: string | null;
  highlightMaps: boolean;
  highlightReplay: boolean;
  highlightFolder: boolean;
}

export type MapSortMode = 'name' | 'players' | 'size' | 'recent';

export const MAP_SORT_MODES: readonly MapSortMode[] = ['name', 'players', 'size', 'recent'];
export const MAX_RECENT_MAPS = 20;
const RECENT_MAPS_STORAGE_KEY = 'vera20k_recent_maps_v1';

const MAP_EXTENSIONS = ['.map', '.mpr', '.yrm'] as const;
const REPLAY_EXTENSIONS = ['.vrep', '.json.gz', '.json'] as const;

export function isSupportedMapPath(pathOrName: string): boolean {
  const lower = pathOrName.trim().toLowerCase();
  return MAP_EXTENSIONS.some((ext) => lower.endsWith(ext));
}

export function isSupportedReplayPath(pathOrName: string): boolean {
  const lower = pathOrName.trim().toLowerCase();
  return REPLAY_EXTENSIONS.some((ext) => lower.endsWith(ext));
}

export function fileBaseName(pathOrName: string): string {
  const trimmed = pathOrName.trim().replace(/[\\/]+$/, '');
  if (!trimmed) return '';
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

export function classifyDroppedPaths(paths: readonly string[]): DroppedFilesSummary {
  const maps: string[] = [];
  const replays: string[] = [];
  const other: string[] = [];
  for (const raw of paths) {
    const p = typeof raw === 'string' ? raw.trim() : '';
    if (!p) continue;
    if (isSupportedMapPath(p)) {
      maps.push(p);
    } else if (isSupportedReplayPath(p)) {
      replays.push(p);
    } else {
      other.push(p);
    }
  }
  let category: DropCategory = 'empty';
  if (maps.length > 0 && replays.length > 0) {
    category = 'mixed';
  } else if (maps.length > 0) {
    category = 'maps';
  } else if (replays.length > 0) {
    category = 'replay';
  } else if (other.length > 0) {
    category = 'other';
  }
  return { maps, replays, other, category };
}

function summarizeFileNames(paths: readonly string[], lang: UiLang, maxNames = 2): string | null {
  const names = paths.map(fileBaseName).filter(Boolean);
  if (names.length === 0) return null;
  if (names.length <= maxNames) return names.join(' · ');
  const rest = names.length - maxNames;
  const more = pickLang(
    lang,
    `+${rest} more`,
    `等 ${names.length} 个文件`,
    `+${rest} weitere`,
    `อีก +${rest} ไฟล์`,
    `+${rest} tệp khác`
  );
  return `${names.slice(0, maxNames).join(' · ')} (${more})`;
}

export function buildDropOverlayModel(
  paths: readonly string[] | null | undefined,
  lang: UiLang
): DropOverlayViewModel {
  const summary = classifyDroppedPaths(paths ?? []);
  const defaultHeadline = pickLang(
    lang,
    'Drop maps to import · Drop replay to watch',
    '拖入地图以导入 · 拖入录像以观战',
    'Karten zum Importieren · Replay zum Ansehen ablegen',
    'วางแผนที่เพื่อนำเข้า · วางรีเพลย์เพื่อเข้าชม',
    'Thả bản đồ để nhập · Thả phát lại để xem'
  );

  if (summary.category === 'empty') {
    return {
      tone: 'default',
      badge: pickLang(
        lang,
        'ORBITAL DROP ZONE',
        '轨道拖放区',
        'ORBITALE ABLAGEZONE',
        'พื้นที่ลากวางไฟล์',
        'VÙNG THẢ TỆP QUỸ ĐẠO'
      ),
      title: defaultHeadline,
      subtitle: pickLang(
        lang,
        'Supports .map, .yrm, .mpr maps, .vrep / .json.gz replays, or a retail RA2 / YR folder',
        '支持 .map / .yrm / .mpr 地图、.vrep / .json.gz 录像或原版 RA2 / YR 目录',
        'Unterstützt .map, .yrm, .mpr-Karten, .vrep / .json.gz-Replays oder einen RA2/YR-Ordner',
        'รองรับแผนที่ .map, .yrm, .mpr รีเพลย์ .vrep / .json.gz หรือโฟลเดอร์เกม RA2 / YR ต้นฉบับ',
        'Hỗ trợ bản đồ .map, .yrm, .mpr, phát lại .vrep / .json.gz hoặc thư mục RA2 / YR gốc'
      ),
      detail: null,
      highlightMaps: true,
      highlightReplay: true,
      highlightFolder: true,
    };
  }

  if (summary.category === 'maps') {
    const n = summary.maps.length;
    return {
      tone: 'maps',
      badge: pickLang(lang, 'MAP IMPORT', '导入地图', 'KARTENIMPORT', 'นำเข้าแผนที่', 'NHẬP BẢN ĐỒ'),
      title: pickLang(
        lang,
        n === 1 ? 'Drop to Import 1 Map' : `Drop to Import ${n} Maps`,
        `松开以导入 ${n} 张地图`,
        n === 1 ? 'Ablegen zum Importieren (1 Karte)' : `Ablegen zum Importieren (${n} Karten)`,
        `ปล่อยเมาส์เพื่อนำเข้า ${n} แผนที่`,
        `Thả để nhập ${n} bản đồ`
      ),
      subtitle: pickLang(
        lang,
        'Maps will be copied into VERA20k Maps and selected for Skirmish',
        '地图将复制到 VERA20k Maps 目录并自动选中',
        'Karten werden in den VERA20k-Kartenordner kopiert und im Gefecht ausgewählt',
        'แผนที่จะถูกคัดลอกไปยังโฟลเดอร์ Maps ของ VERA20k และเลือกใช้ในศึกประลองทันที',
        'Bản đồ sẽ được chép vào thư mục Maps của VERA20k và chọn sẵn cho Giao tranh'
      ),
      detail: summarizeFileNames(summary.maps, lang),
      highlightMaps: true,
      highlightReplay: false,
      highlightFolder: false,
    };
  }

  if (summary.category === 'replay') {
    const n = summary.replays.length;
    return {
      tone: 'replay',
      badge: pickLang(
        lang,
        'REPLAY OBSERVER',
        '录像观战',
        'REPLAY-ZUSCHAUER',
        'โหมดชมรีเพลย์',
        'QUAN SÁT PHÁT LẠI'
      ),
      title: pickLang(
        lang,
        'Drop Replay to Watch',
        '松开以观战录像',
        'Replay zum Ansehen ablegen',
        'ปล่อยเมาส์เพื่อดูรีเพลย์',
        'Thả tệp phát lại để xem'
      ),
      subtitle:
        n > 1
          ? pickLang(
              lang,
              `Launches the first replay in Observer mode (${n} selected)`,
              `将以观战模式启动首个录像（共选中 ${n} 个）`,
              `Startet das erste Replay im Zuschauermodus (${n} ausgewählt)`,
              `เปิดรีเพลย์ไฟล์แรกในโหมดผู้ชม (เลือกไว้ ${n} ไฟล์)`,
              `Mở tệp phát lại đầu tiên ở chế độ Quan sát (đã chọn ${n})`
            )
          : pickLang(
              lang,
              'Release to launch VERA20k in Observer mode',
              '松开即可以观战模式启动 VERA20k',
              'Loslassen zum Starten im VERA20k-Zuschauermodus',
              'ปล่อยเมาส์เพื่อเปิด VERA20k ในโหมดผู้ชม',
              'Thả chuột để mở VERA20k ở chế độ Quan sát'
            ),
      detail: summarizeFileNames(summary.replays, lang, 1),
      highlightMaps: false,
      highlightReplay: true,
      highlightFolder: false,
    };
  }

  if (summary.category === 'mixed') {
    const mc = summary.maps.length;
    return {
      tone: 'mixed',
      badge: pickLang(
        lang,
        'MAPS + REPLAY',
        '地图 + 录像',
        'KARTEN + REPLAY',
        'แผนที่ + รีเพลย์',
        'BẢN ĐỒ + PHÁT LẠI'
      ),
      title: pickLang(
        lang,
        'Import Maps & Watch Replay',
        '导入地图并观战录像',
        'Karten importieren & Replay ansehen',
        'นำเข้าแผนที่ & ดูรีเพลย์',
        'Nhập bản đồ & Xem phát lại'
      ),
      subtitle: pickLang(
        lang,
        `${mc} ${mc === 1 ? 'map' : 'maps'} to import · Replay ready to launch`,
        `将导入 ${mc} 张地图 · 随后启动录像观战`,
        `${mc} ${mc === 1 ? 'Karte' : 'Karten'} importieren · Replay startbereit`,
        `นำเข้า ${mc} แผนที่ · พร้อมเปิดรีเพลย์ทันที`,
        `Nhập ${mc} bản đồ · Sẵn sàng mở phát lại`
      ),
      detail: summarizeFileNames([summary.maps[0], summary.replays[0]], lang, 2),
      highlightMaps: true,
      highlightReplay: true,
      highlightFolder: false,
    };
  }

  return {
    tone: 'folder',
    badge: pickLang(
      lang,
      'ASSET DETECTION',
      '目录检测',
      'ORDNERERKENNUNG',
      'ตรวจโฟลเดอร์เกม',
      'NHẬN DIỆN THƯ MỤC'
    ),
    title: pickLang(
      lang,
      'Drop Retail RA2 / YR Folder',
      '拖入原版 RA2 / YR 目录',
      'Original-RA2/YR-Ordner ablegen',
      'วางโฟลเดอร์เกมต้นฉบับ RA2 / YR',
      'Thả thư mục RA2 / YR gốc'
    ),
    subtitle: defaultHeadline,
    detail: summarizeFileNames(summary.other, lang, 1),
    highlightMaps: false,
    highlightReplay: false,
    highlightFolder: true,
  };
}

export function isExternalFileDrag(dt: DataTransfer | null | undefined): boolean {
  if (!dt || !dt.types) return false;
  try {
    return Array.from(dt.types).includes('Files');
  } catch {
    return false;
  }
}

export function extractHtml5DragNames(dt: DataTransfer | null | undefined): string[] {
  if (!dt || !dt.files || dt.files.length === 0) return [];
  const names: string[] = [];
  for (let i = 0; i < dt.files.length; i++) {
    const f = dt.files[i];
    if (f?.name) names.push(f.name);
  }
  return names;
}

export function normalizeMapSortMode(raw: unknown): MapSortMode {
  if (raw === 'name' || raw === 'players' || raw === 'size' || raw === 'recent') {
    return raw;
  }
  return 'name';
}

export function getMapSortOptions(lang: UiLang): Array<{ id: MapSortMode; label: string }> {
  return [
    { id: 'name', label: pickLang(lang, 'Sort: Name', '排序：名称', 'Sortierung: Name', 'เรียง: ชื่อ', 'Xếp: Tên') },
    { id: 'players', label: pickLang(lang, 'Sort: Players', '排序：人数', 'Sortierung: Spieler', 'เรียง: ผู้เล่น', 'Xếp: Số người') },
    { id: 'size', label: pickLang(lang, 'Sort: Size', '排序：大小', 'Sortierung: Größe', 'เรียง: ขนาด', 'Xếp: Kích cỡ') },
    {
      id: 'recent',
      label: pickLang(
        lang,
        'Sort: Recently Played',
        '排序：最近游玩',
        'Sortierung: Zuletzt gespielt',
        'เรียง: เล่นล่าสุด',
        'Xếp: Chơi gần đây'
      ),
    },
  ];
}

export function normalizeMapKey(mapPath: string): string {
  return mapPath.trim().replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

export function recordRecentMapList(
  existing: readonly string[],
  mapPath: string | null | undefined,
  max = MAX_RECENT_MAPS
): string[] {
  const cleaned = typeof mapPath === 'string' ? mapPath.trim() : '';
  if (!cleaned) return [...existing].slice(0, max);
  const targetKey = normalizeMapKey(cleaned);
  const next: string[] = [cleaned];
  const seen = new Set<string>([targetKey]);
  for (const item of existing) {
    const p = typeof item === 'string' ? item.trim() : '';
    if (!p) continue;
    const key = normalizeMapKey(p);
    if (seen.has(key)) continue;
    seen.add(key);
    next.push(p);
    if (next.length >= max) break;
  }
  return next;
}

export function buildRecentRankMap(recentMaps: readonly string[]): Map<string, number> {
  const rank = new Map<string, number>();
  for (let i = 0; i < recentMaps.length; i++) {
    const key = normalizeMapKey(recentMaps[i] || '');
    if (key && !rank.has(key)) {
      rank.set(key, i);
    }
  }
  return rank;
}

function compareNames(a: string, b: string): number {
  return a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
}

export function sortLocalMaps(
  maps: readonly LocalMapEntry[],
  mode: MapSortMode,
  recentMaps: readonly string[]
): LocalMapEntry[] {
  const recentRank = mode === 'recent' ? buildRecentRankMap(recentMaps) : null;
  return [...maps].sort((a, b) => {
    if (mode === 'players') {
      const diff = (b.maxPlayers || 0) - (a.maxPlayers || 0);
      if (diff !== 0) return diff;
    } else if (mode === 'size') {
      const diff = mapArea(b) - mapArea(a) || (b.sizeBytes || 0) - (a.sizeBytes || 0);
      if (diff !== 0) return diff;
    } else if (mode === 'recent' && recentRank) {
      const ra = recentRank.get(normalizeMapKey(a.path)) ?? Number.POSITIVE_INFINITY;
      const rb = recentRank.get(normalizeMapKey(b.path)) ?? Number.POSITIVE_INFINITY;
      if (ra !== rb) return ra - rb;
    }
    const nameDiff = compareNames(a.name || a.filename, b.name || b.filename);
    if (nameDiff !== 0) return nameDiff;
    return a.path.localeCompare(b.path);
  });
}

export function sortOnlineMaps(
  maps: readonly OnlineCatalogMap[],
  mode: MapSortMode,
  localPathBySha: ReadonlyMap<string, string | null>,
  recentMaps: readonly string[]
): OnlineCatalogMap[] {
  const recentRank = mode === 'recent' ? buildRecentRankMap(recentMaps) : null;
  return [...maps].sort((a, b) => {
    if (mode === 'players') {
      const diff = (b.players || 0) - (a.players || 0);
      if (diff !== 0) return diff;
    } else if (mode === 'size') {
      const diff = mapArea(b) - mapArea(a) || (b.byteLength || 0) - (a.byteLength || 0);
      if (diff !== 0) return diff;
    } else if (mode === 'recent' && recentRank) {
      const pa = localPathBySha.get(a.sha256) ?? a.installedPath ?? null;
      const pb = localPathBySha.get(b.sha256) ?? b.installedPath ?? null;
      const ra = pa ? (recentRank.get(normalizeMapKey(pa)) ?? Number.POSITIVE_INFINITY) : Number.POSITIVE_INFINITY;
      const rb = pb ? (recentRank.get(normalizeMapKey(pb)) ?? Number.POSITIVE_INFINITY) : Number.POSITIVE_INFINITY;
      if (ra !== rb) return ra - rb;
    }
    const nameDiff = compareNames(a.name || a.fileName, b.name || b.fileName);
    if (nameDiff !== 0) return nameDiff;
    return a.sha256.localeCompare(b.sha256);
  });
}

export function resolveRecentLocalMaps(
  recentMaps: readonly string[],
  localMaps: readonly LocalMapEntry[],
  limit = 6
): LocalMapEntry[] {
  if (recentMaps.length === 0 || localMaps.length === 0 || limit <= 0) return [];
  const byKey = new Map<string, LocalMapEntry>();
  for (const mp of localMaps) {
    const key = normalizeMapKey(mp.path);
    if (key && !byKey.has(key)) {
      byKey.set(key, mp);
    }
  }
  const out: LocalMapEntry[] = [];
  const seen = new Set<string>();
  for (const raw of recentMaps) {
    const key = normalizeMapKey(raw);
    if (!key || seen.has(key)) continue;
    const hit = byKey.get(key);
    if (!hit) continue;
    seen.add(key);
    out.push(hit);
    if (out.length >= limit) break;
  }
  return out;
}

export function loadLocalRecentMaps(): string[] {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return [];
    const raw = window.localStorage.getItem(RECENT_MAPS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((v): v is string => typeof v === 'string' && v.trim().length > 0)
      .slice(0, MAX_RECENT_MAPS);
  } catch {
    return [];
  }
}

export function saveLocalRecentMaps(list: readonly string[]): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return;
    window.localStorage.setItem(RECENT_MAPS_STORAGE_KEY, JSON.stringify(list.slice(0, MAX_RECENT_MAPS)));
  } catch {
    // Ignore storage quota / privacy mode errors
  }
}
