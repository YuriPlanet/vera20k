import type { HdMapPreview, LocalMapEntry, MapCardPreview } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';
import type { SpawnPoint } from './teamTools';

export interface LiveHudSnapshotInput {
  lang: UiLang;
  planetView: boolean;
  topSection: string;
  subTab: string;
  isLiveOnline: boolean;
  onlineConnected: boolean;
  qmSearching: boolean;
  onlineQmInQueue: boolean;
  qmElapsedSec: number;
}

/** The launcher's native part fails a Quick Match step with this when the player has gone somewhere
 * else since. There is then nothing to report, and the new place is not to be left. */
export const QUICK_MATCH_GAVE_WAY = 'gave_way';

export type LiveHudModel =
  | { visible: false }
  | {
      visible: true;
      kind: 'qm';
      label: string;
      timerText: string;
      phaseText: string;
      jumpTitle: string;
      cancelLabel: string;
      cancelTitle: string;
    };

export function formatElapsedMmSs(elapsedSec: number): string {
  const clamped = Math.max(0, Math.floor(Number.isFinite(elapsedSec) ? elapsedSec : 0));
  const mins = String(Math.floor(clamped / 60)).padStart(2, '0');
  const secs = String(clamped % 60).padStart(2, '0');
  return `${mins}:${secs}`;
}

export function formatQmSearchWindowLabel(elapsedSec: number, lang: UiLang): string {
  const sec = Math.max(0, Math.floor(Number.isFinite(elapsedSec) ? elapsedSec : 0));
  if (sec < 60) {
    return pickLang(
      lang,
      '60% Win-Chance OS Window · Tight Match',
      '60% 胜率 OS 窗口 · 精准匹配',
      '60-%-Siegeschance-Fenster · Präzise Suche',
      'ช่วงโอกาสชนะ 60% ตาม OS · จับคู่แม่นยำ',
      'Khung OS 60% cơ hội thắng · Ghép chuẩn xác'
    );
  }
  return pickLang(
    lang,
    'Expanded OS Window · Priority Pairing',
    '已放宽 OS 窗口 · 优先配对',
    'Erweitertes OS-Fenster · Priorisierte Paarung',
    'ขยายช่วง OS แล้ว · จับคู่ลำดับสำคัญ',
    'Đã mở rộng khung OS · Ưu tiên ghép cặp'
  );
}

export function computeLiveHudModel(input: LiveHudSnapshotInput): LiveHudModel {
  if (input.planetView) {
    return { visible: false };
  }

  const inQm = input.qmSearching || (input.isLiveOnline && input.onlineConnected && input.onlineQmInQueue);
  const onQmScreen = input.topSection === 'multiplayer' && input.subTab === 'quickmatch';

  if (inQm && !onQmScreen) {
    return {
      visible: true,
      kind: 'qm',
      label: pickLang(input.lang, '1v1 Queue', '1v1 匹配中', '1v1-Suche', 'คิว 1v1', 'Hàng chờ 1v1'),
      timerText: formatElapsedMmSs(input.qmElapsedSec),
      phaseText:
        input.qmElapsedSec >= 60
          ? pickLang(input.lang, 'Wide OS', '宽窗口', 'Weit', 'ช่วงกว้าง', 'Khung rộng')
          : pickLang(input.lang, 'Tight OS', '精准', 'Präzise', 'แม่นยำ', 'Chuẩn xác'),
      jumpTitle: pickLang(
        input.lang,
        'Open Ranked Quick Match',
        '打开排位快速匹配页面',
        'Ranglisten-Schnellspiel öffnen',
        'เปิดหน้าจับคู่ด่วนจัดอันดับ',
        'Mở trang Đấu Nhanh Xếp Hạng'
      ),
      cancelLabel: pickLang(input.lang, 'Cancel', '取消', 'Abbrechen', 'ยกเลิก', 'Hủy'),
      cancelTitle: pickLang(
        input.lang,
        'Cancel Quick Match Queue',
        '取消快速匹配排队',
        'Schnellspiel-Warteschlange abbrechen',
        'ยกเลิกคิวจับคู่ด่วน',
        'Hủy hàng chờ Đấu Nhanh'
      ),
    };
  }

  return { visible: false };
}

export interface FeaturedPoolSeed {
  id: string;
  name: string;
  scenario: string;
  theater: string;
  capacity: number;
  sizeLabel: string;
  previewSrc: string;
  spawns: SpawnPoint[];
}

export interface QuickMatchPoolItem {
  key: string;
  kind: 'local' | 'featured';
  name: string;
  subtitle: string;
  theater: string;
  maxPlayers: number;
  previewSrc: string | null;
  spawns: SpawnPoint[];
  localEntry: LocalMapEntry | null;
  featuredId: string | null;
}

export const QM_SHOWCASE_MAX_ITEMS = 8;

/**
 * Selects the deterministic 1v1 (2-player) Quick Match local map pool shared by
 * both the Quick Match showcase and paired match setup (`seed % count`).
 *
 * Excludes non-2P maps, ephemeral locally generated RMG maps, and any map whose
 * rendered spawn markers contradict a 2-player layout (e.g. a 5-spawn map whose
 * metadata claimed 2P).
 */
export function selectQuickMatchLocalMaps(opts: {
  localMaps: readonly LocalMapEntry[];
  hdPreviews?: Record<string, HdMapPreview | undefined>;
  cardPreviews?: Record<string, MapCardPreview | undefined>;
}): LocalMapEntry[] {
  return opts.localMaps
    .filter((m) => {
      if (m.quickMatchEligible === false) return false;
      if (m.maxPlayers !== 2) return false;
      if (m.source === 'generated' || m.source === 'network-maps') return false;
      const hdMarkers = opts.hdPreviews?.[m.path]?.markers;
      const cardMarkers = opts.cardPreviews?.[m.path]?.markers;
      const markers = hdMarkers && hdMarkers.length > 0 ? hdMarkers : cardMarkers;
      if (markers && markers.length > 0 && markers.length !== 2) return false;
      return true;
    })
    .slice()
    .sort((a, b) => {
      const nameDiff = (a.name || a.filename).localeCompare(b.name || b.filename, undefined, {
        sensitivity: 'base',
        numeric: true,
      });
      if (nameDiff !== 0) return nameDiff;
      return a.path.localeCompare(b.path);
    });
}

export function buildQuickMatchPoolItems(opts: {
  localMaps: readonly LocalMapEntry[];
  hdPreviews: Record<string, HdMapPreview | undefined>;
  cardPreviews: Record<string, MapCardPreview | undefined>;
  featuredSeeds: readonly FeaturedPoolSeed[];
  formatBytesFn: (bytes: number) => string;
  theaterFallbackFn: (theater: string) => string | null;
}): { items: QuickMatchPoolItem[]; totalPoolCount: number; source: 'local' | 'featured' } {
  const local2p = selectQuickMatchLocalMaps({
    localMaps: opts.localMaps,
    hdPreviews: opts.hdPreviews,
    cardPreviews: opts.cardPreviews,
  });

  if (local2p.length > 0) {
    const slice = local2p.slice(0, QM_SHOWCASE_MAX_ITEMS);
    return {
      source: 'local',
      totalPoolCount: local2p.length,
      items: slice.map((m) => {
        const hd = opts.hdPreviews[m.path];
        const card = opts.cardPreviews[m.path];
        const previewSrc = hd?.dataUrl || card?.dataUrl || opts.theaterFallbackFn(m.theater);
        const spawns = hd?.markers?.length ? hd.markers : card?.markers || [];
        return {
          key: `local:${m.path}`,
          kind: 'local',
          name: m.name || m.filename,
          subtitle: `${m.filename} · ${opts.formatBytesFn(m.sizeBytes)}`,
          theater: m.theater,
          maxPlayers: m.maxPlayers,
          previewSrc,
          spawns,
          localEntry: m,
          featuredId: null,
        };
      }),
    };
  }

  return {
    source: 'featured',
    totalPoolCount: opts.featuredSeeds.length,
    items: opts.featuredSeeds.slice(0, QM_SHOWCASE_MAX_ITEMS).map((f) => ({
      key: `featured:${f.id}`,
      kind: 'featured',
      name: f.name,
      subtitle: `${f.scenario} · ${f.sizeLabel}`,
      theater: f.theater,
      maxPlayers: f.capacity,
      previewSrc: f.previewSrc,
      spawns: f.spawns,
      localEntry: null,
      featuredId: f.id,
    })),
  };
}

export function wrapPoolIndex(index: number, length: number): number {
  if (length <= 0) return 0;
  const mod = index % length;
  return mod < 0 ? mod + length : mod;
}
