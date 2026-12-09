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
  inOnlineRoom: boolean;
  demoRoomJoined: boolean;
  roomName: string;
  mapName: string;
  seatedCount: number;
  maxUsers: number;
  humanCount: number;
  readyCount: number;
  qmSearching: boolean;
  onlineQmInQueue: boolean;
  qmElapsedSec: number;
}

export type LiveHudModel =
  | { visible: false }
  | {
      visible: true;
      kind: 'room';
      tone: 'room' | 'ready';
      roomName: string;
      mapName: string;
      rosterText: string;
      readyText: string;
      allReady: boolean;
      jumpTitle: string;
    }
  | {
      visible: true;
      kind: 'qm';
      tone: 'qm';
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

  const inActiveRoom = input.isLiveOnline
    ? input.onlineConnected && input.inOnlineRoom
    : input.demoRoomJoined;
  const onRoomScreen = input.topSection === 'multiplayer' && input.subTab === 'room';

  if (inActiveRoom && !onRoomScreen) {
    const humans = Math.max(0, input.humanCount);
    const ready = Math.max(0, Math.min(humans, input.readyCount));
    const allReady = humans >= 2 && ready >= humans;
    const rosterText = `${Math.max(0, input.seatedCount)}/${Math.max(2, input.maxUsers)}`;
    const readyText = allReady
      ? pickLang(input.lang, 'ALL READY', '全部就绪', 'ALLE BEREIT', 'พร้อมครบทุกคน', 'SẴN SÀNG ĐỦ')
      : pickLang(
          input.lang,
          `${ready}/${humans} Ready`,
          `${ready}/${humans} 已准备`,
          `${ready}/${humans} Bereit`,
          `${ready}/${humans} พร้อม`,
          `${ready}/${humans} Sẵn sàng`
        );
    return {
      visible: true,
      kind: 'room',
      tone: allReady ? 'ready' : 'room',
      roomName:
        input.roomName ||
        pickLang(input.lang, 'Active Room', '当前房间', 'Aktiver Raum', 'ห้องปัจจุบัน', 'Phòng hiện tại'),
      mapName: input.mapName,
      rosterText,
      readyText,
      allReady,
      jumpTitle: pickLang(
        input.lang,
        'Return to Active Room',
        '点击返回当前房间',
        'Zurück zum aktiven Raum',
        'กลับไปยังห้องปัจจุบัน',
        'Quay lại phòng hiện tại'
      ),
    };
  }

  const inQm = input.qmSearching || (input.isLiveOnline && input.onlineConnected && input.onlineQmInQueue);
  const onQmScreen = input.topSection === 'multiplayer' && input.subTab === 'quickmatch';

  if (inQm && !onQmScreen) {
    return {
      visible: true,
      kind: 'qm',
      tone: 'qm',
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
