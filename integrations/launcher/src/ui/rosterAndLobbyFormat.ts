import { DEFAULT_UI_LANG, I18N, pickLang, type UiLang } from "../i18n/translations";
import type {
  LobbyChannelSummary,
  LobbyMatchSummary,
  LocalMapEntry,
  ProbeCampaign,
} from "../backend/tauriBridge";
import { normalizeProbeCampaigns } from "../features/campaignMeta";
import { resetRoomReports } from "../features/roomReadiness";
import { resolveCountryFlagCode } from "../features/flags";
import {
  LOBBY_COLORS,
  OBSERVER_COLOR_INDEX,
  getLobbyColor,
  getLobbyColorHex,
  resolveOnlineGameModeForEdition,
} from "../features/onlineCompat";
import {
  RANK_BADGES,
  badgeFromIndex,
  badgeFromOs,
  resolveRankBadge,
} from "../features/rankBadges";
import {
  buildFallbackSpawns,
  getSeatActions,
  getTeamToolRefusals,
  pickFreeColorIndex,
  skirmishSeatStrength,
  TEAM_PRESET_IDS,
  TEAM_SIDE_PRESETS,
  planTeamSides,
  type SkirmishTeamToolId,
  type ColorEntry,
  type SeatActionId,
  type SeatActionItem,
  type SeatCounts,
  type SpawnPoint,
  type TeamPresetId,
  type TeamSeatView,
  type TeamToolId,
  type ToolRefusal,
} from "../features/teamTools";
import {
  COUNTRIES,
  MAPS,
  PLAYER_COLORS,
  PROBE_COLOR_HEX,
  STANDING_BOT_LOBBY_ID,
  getStockRoomModeById,
  type PreviewSlot,
  type RoomSummary,
} from "../state/catalog";
import { recordRecentMap, scheduleSkirmishPersist } from "../state/persistence";
import {
  L,
  esc,
  getActiveRoomMode,
  isLiveOnline,
  mapText,
  state,
  tr,
} from "../state/store";
import { formatElapsedFromEpoch } from "./dom";
import {
  ensureHdPreview,
  findMatchingLocalMapForFeatured,
  getFeaturedMapPreview,
} from "./mapPreviews";

export function badgeNameFromIndex(idx: number | null | undefined, rank?: number | null, os?: number | null): string {
  if (typeof idx === 'number' && Number.isFinite(idx) && idx >= 0) {
    return badgeFromIndex(idx).nameEn;
  }
  if (typeof os === 'number' && Number.isFinite(os)) {
    return badgeFromOs(os, rank).nameEn;
  }
  return RANK_BADGES[0].nameEn;
}

export function lookupLadderEntry(name: string): { os: number; rank: number; wins: number; losses: number; badge: string } | null {
  if (!name) return null;
  const exact = state.online.ladderMap[name];
  if (exact) return exact;
  const lower = name.toLowerCase();
  for (const [k, v] of Object.entries(state.online.ladderMap)) {
    if (k.toLowerCase() === lower) return v;
  }
  return null;
}

export function setLadderEntry(
  name: string,
  entry: { os: number; rank: number; wins: number; losses: number; badge: string }
): void {
  if (!name) return;
  const lower = name.toLowerCase();
  for (const k of Object.keys(state.online.ladderMap)) {
    if (k !== name && k.toLowerCase() === lower) {
      delete state.online.ladderMap[k];
    }
  }
  state.online.ladderMap[name] = entry;
}

export const profileRuntime = { myProfileRequestSeq: 0 };

export function resetLiveUserLadderStats(): void {
  state.user.os = 0;
  state.user.rank = 0;
  state.user.wins = 0;
  state.user.losses = 0;
  state.user.badge = '';
}

export function resetOnlineLadderAndProfileState(): void {
  profileRuntime.myProfileRequestSeq += 1;
  state.online.ladderMap = {};
  state.online.ladderRequestedNames.clear();
  state.online.pendingLadderNames.clear();
  state.online.ladderSeason = null;
  state.online.myProfile = null;
  state.online.myProfileLoadedFor = null;
  state.online.myProfileLoading = false;
}

export function isGenericRosterPlaceholder(name: string | null | undefined): boolean {
  const n = (name || '').trim();
  if (!n) return true;
  if (/^(host|forming|open|ranked|unranked|vera online|vera 20000 online|vera 20 000 online|vera relay|vera20k|verabot|system|matchbot|ai)$/i.test(n)) return true;
  if (/^player\s+\d+$/i.test(n)) return true;
  if (/^vera\s+ai\b/i.test(n)) return true;
  if (/^\+\d+\b/.test(n)) return true;
  if (/^\d+\s+(players?|seated)\b/i.test(n)) return true;
  if (/^(reopens|open\s+slot|join\s+to\s+view)\b/i.test(n)) return true;
  return false;
}

export function localizeGenericRosterLabel(name: string): string {
  const n = name.trim();
  if (!n) return name;
  if (n === 'Open') return L('Open', '开放', 'Offen', 'ว่าง', 'Mở');
  if (n === 'Forming') return L('Forming', '组建中', 'Bildet sich', 'กำลังจัดทีม', 'Đang lập');
  if (n === 'Ranked') return L('Ranked', '排位', 'Rangliste', 'จัดอันดับ', 'Xếp hạng');
  const seatedMatch = /^(\+?\d+)\s+seated$/i.exec(n);
  if (seatedMatch) {
    return L(
      `${seatedMatch[1]} seated`,
      `${seatedMatch[1]} 人就座`,
      `${seatedMatch[1]} besetzt`,
      `นั่งแล้ว ${seatedMatch[1]} คน`,
      `${seatedMatch[1]} đã ngồi`
    );
  }
  const reopensMatch = /^Reopens\s+(.+)$/i.exec(n);
  if (reopensMatch) {
    return L(
      `Reopens ${reopensMatch[1]}`,
      `预计 ${reopensMatch[1]} 重开`,
      `Öffnet ${reopensMatch[1]}`,
      `เปิดอีกครั้ง ${reopensMatch[1]}`,
      `Mở lại ${reopensMatch[1]}`
    );
  }
  return name;
}

export const DEMO_ROOM_NAME_LOCALIZATIONS: Record<string, { th: string; vi: string }> = {
  'Friday Night 4v4 — Balanced by OS!': {
    th: 'ศุกร์หรรษา 4v4 — สมดุลทีมตาม OS!',
    vi: '4v4 Tối Thứ Sáu — Tự cân bằng theo OS!',
  },
  'Playing on BRUTAL difficulty — Need 1 more!': {
    th: 'ร่วมมือต้าน AI โหดเหี้ยม — ขาดอีก 1 คน!',
    vi: 'Phòng thủ AI Tàn Khốc — Cần thêm 1 người!',
  },
  'Pro 1v1 Bo3 — No Yuri — OS 25+': {
    th: 'ศึกโปร 1v1 Bo3 — งดเล่นยูริ — OS 25+',
    vi: 'Đấu giải 1v1 Bo3 — Cấm Yuri — OS 25+',
  },
  '30-PLAYER ARCTIC CHAOS!! GOGOGOGO': {
    th: 'มหาศึกอาร์กติก 30 ผู้เล่น!! รีบเข้ามาเลย',
    vi: 'ĐẠI CHIẾN BẮC CỰC 30 NGƯỜI!! VÀO NGAY',
  },
  '2v2v2v2 Naval & Air — Need 3 more!': {
    th: 'ศึกทางเรือและอากาศ 2v2v2v2 — ขาดอีก 3 คน!',
    vi: 'Hải & Không chiến 2v2v2v2 — Cần thêm 3 người!',
  },
  'Private Scrim — Clan YR Practice': {
    th: 'ห้องซ้อมทีมส่วนตัว — ฝึกกลยุทธ์ YR',
    vi: 'Đấu tập nội bộ — Luyện chiến thuật YR',
  },
  'Mental Omega 3.3.6 — 2v2 Chill': {
    th: 'Mental Omega 3.3.6 — 2v2 สบายๆ',
    vi: 'Mental Omega 3.3.6 — 2v2 Giải trí',
  },
  'LIVE Grand Finals — Kironix vs HaoJun': {
    th: 'ถ่ายทอดสดรอบชิงชนะเลิศ — Kironix ปะทะ HaoJun',
    vi: 'TRỰC TIẾP Chung Kết Tổng — Kironix vs HaoJun',
  },
  'LIVE Mega 4v4 Showmatch (0s Live)': {
    th: 'ถ่ายทอดสดศึกโชว์แมตช์ 4v4 (สด 0 วินาที)',
    vi: 'TRỰC TIẾP Showmatch 4v4 (0 giây trễ)',
  },
  'Late Night 6-Player FFA (Queue open)': {
    th: 'ตะลุมบอนรอบดึก 6 ผู้เล่น (เปิดรับคิว)',
    vi: 'FFA 6 Người Đêm Khuya (Mở hàng chờ)',
  },
};

export const DEMO_RULE_TAG_LOCALIZATIONS: Record<string, { th: string; vi: string }> = {
  'Official YR 1.001 Pin': { th: 'กติกามาตรฐาน YR 1.001', vi: 'Chuẩn YR 1.001 chính thức' },
  'No Harv Auto-Attack': { th: 'ไม่โจมตีรถแร่อัตโนมัติ', vi: 'Không tự bắn xe vàng' },
  'Terrain Deform': { th: 'พื้นดินยุบตัวตามแรงระเบิด', vi: 'Biến dạng địa hình' },
  'Watch: 2m Delay': { th: 'ชมสด: ดีเลย์ 2 นาที', vi: 'Xem: Trễ 2 phút' },
  'Custom Library Map (428 KB)': { th: 'แผนที่จากคลังออนไลน์ (428 KB)', vi: 'Bản đồ thư viện online (428 KB)' },
  'Brutal VERA AI': { th: 'VERA AI โหดเหี้ยม', vi: 'VERA AI Tàn khốc' },
  'Watch: Live': { th: 'ชมสด: เรียลไทม์', vi: 'Xem: Trực tiếp' },
  'No Yuri': { th: 'งดฝ่ายยูริ', vi: 'Cấm phe Yuri' },
  'Short Game': { th: 'เกมสั้น', vi: 'Đấu nhanh' },
  'Superweapons Off': { th: 'ปิดซูเปอร์เวปอน', vi: 'Tắt siêu vũ khí' },
  'Superweapons On': { th: 'เปิดซูเปอร์เวปอน', vi: 'Bật siêu vũ khí' },
  '90 FPS Fast': { th: 'ความเร็วสูง 90 FPS', vi: 'Tốc độ cao 90 FPS' },
  'MCV Repacks': { th: 'พับรถฐาน MCV ได้', vi: 'Thu gọn được MCV' },
  'Password Required': { th: 'ต้องใช้รหัสผ่าน', vi: 'Yêu cầu mật khẩu' },
  'In Progress': { th: 'กำลังแข่งขัน', vi: 'Đang diễn ra' },
  'Watching Off': { th: 'ปิดการเข้าชม', vi: 'Tắt khán giả' },
  'Mod: Mental Omega 3.3.6': { th: 'ม็อด: Mental Omega 3.3.6', vi: 'Mod: Mental Omega 3.3.6' },
  'Ares On': { th: 'เปิดส่วนเสริม Ares', vi: 'Bật Ares' },
  'Phobos On': { th: 'เปิดส่วนเสริม Phobos', vi: 'Bật Phobos' },
  'Relay Watch Stream': { th: 'สตรีมชมสดผ่านรีเลย์', vi: 'Luồng xem qua Relay' },
  '120s Competitive Delay': { th: 'ดีเลย์แข่งขัน 120 วินาที', vi: 'Độ trễ thi đấu 120 giây' },
  'Full Map Fog Reveal': { th: 'เปิดหมอกทั้งแผนที่', vi: 'Mở toàn bộ sương mù' },
  '0s Live Delay': { th: 'ถ่ายทอดสดไร้ดีเลย์ 0 วินาที', vi: 'Trực tiếp 0 giây trễ' },
  'Tab switches player POV': { th: 'กด Tab สลับมุมมองผู้เล่น', vi: 'Nhấn Tab đổi góc nhìn' },
  'Click Queue to join automatically when reopened': {
    th: 'คลิกต่อคิวเพื่อเข้าร่วมอัตโนมัติเมื่อจบแมตช์นี้',
    vi: 'Nhấn Xếp hàng để tự động vào khi phòng mở lại',
  },
};

export function localizeRoomTitle(name: string, nameZh: string, nameDe?: string): string {
  const mapped = DEMO_ROOM_NAME_LOCALIZATIONS[name];
  return pickLang(state.lang, name, nameZh, nameDe ?? name, mapped?.th ?? name, mapped?.vi ?? name);
}

export function localizeRoomRules(rules: string[], rulesZh: string[], rulesDe?: string[]): string[] {
  if (state.lang === 'en') return rules;
  if (state.lang === 'zh-CN') return rulesZh;
  if (state.lang === 'de') return rulesDe ?? rules;
  return rules.map((tag) => {
    const mapped = DEMO_RULE_TAG_LOCALIZATIONS[tag];
    if (state.lang === 'th') return mapped?.th ?? tag;
    if (state.lang === 'vi') return mapped?.vi ?? tag;
    return pickLang(state.lang, tag, tag, tag);
  });
}

export function localizePreviewTeamTitle(title: string, titleZh: string, titleDe?: string): string {
  if (state.lang === 'zh-CN' || state.lang === 'de' || state.lang === 'en') {
    return pickLang(state.lang, title, titleZh, titleDe ?? title, title, title);
  }
  const trimmed = title.trim();
  const teamMatch = /^Team\s+(\d+)(\s*\([^)]+\))?$/i.exec(trimmed);
  if (teamMatch) {
    return `${tr().room.teamTitle(Number(teamMatch[1]))}${teamMatch[2] || ''}`;
  }
  const multiTeamMatch = /^Team\s+(\d+)\s*&\s*(\d+)$/i.exec(trimmed);
  if (multiTeamMatch) {
    return `${tr().room.teamTitle(Number(multiTeamMatch[1]))} & ${multiTeamMatch[2]}`;
  }
  if (/^(Spectators|Watchers):?$/i.test(trimmed)) {
    return tr().room.spectators.replace(/[:：]\s*$/, '');
  }
  if (/^Defenders:?$/i.test(trimmed)) {
    return L('Defenders', '防守方', 'Verteidiger', 'ฝ่ายป้องกัน', 'Phe phòng thủ');
  }
  if (/^Invaders\s*\(AI\):?$/i.test(trimmed)) {
    return L('Invaders (AI)', '进攻方 (AI)', 'Angreifer (KI)', 'ฝ่ายบุก (AI)', 'Phe tấn công (AI)');
  }
  if (/^Match Status:?$/i.test(trimmed)) {
    return L('Match Status', '对局状态', 'Match-Status', 'สถานะแมตช์', 'Trạng thái trận');
  }
  if (/^Rematch Room:?$/i.test(trimmed)) {
    return L('Rematch Room', '续房状态', 'Revanche-Raum', 'ห้องนัดถัดไป', 'Phòng tái đấu');
  }
  if (/^Next Queue:?$/i.test(trimmed)) {
    return L('Next Queue', '下一局排队', 'Nächste Warteschlange', 'คิวรอบถัดไป', 'Hàng chờ ván sau');
  }
  if (/^Players:?$/i.test(trimmed)) {
    return L('Players', '玩家', 'Spieler', 'ผู้เล่น', 'Người chơi');
  }
  if (/^Challengers:?$/i.test(trimmed)) {
    return L('Challengers', '挑战者', 'Herausforderer', 'ผู้ท้าชิง', 'Phe thách đấu');
  }
  if (/^VERA AI\b/i.test(trimmed)) {
    return trimmed.replace(/Brutal/gi, tr().engineUi.diffBrutal);
  }
  return trimmed;
}

export function localizePreviewOdds(odds: string, oddsZh: string, oddsDe?: string): string {
  if (state.lang === 'zh-CN' || state.lang === 'de' || state.lang === 'en') {
    return pickLang(state.lang, odds, oddsZh, oddsDe ?? odds, odds, odds);
  }
  return odds
    .replace(/\bTeam\s+(\d+)\b/gi, (_, n) => tr().room.teamTitle(Number(n)))
    .replace(/\b(\d+)\s+Teams forming\b/gi, (_, n) =>
      L(`${n} Teams forming`, `${n} 支队伍组队中`, `${n} Teams in Aufstellung`, `กำลังจัด ${n} ทีม`, `Đang lập ${n} đội`)
    )
    .replace(/\bTeams forming\b/gi, L('Teams forming', '队伍组建中', 'Teams bilden sich', 'กำลังจัดทีม', 'Đang lập đội'))
    .replace(/\bWaiting for challenger\b/gi, L('Waiting for challenger', '等待挑战者', 'Wartet auf Herausforderer', 'รอผู้ท้าชิง', 'Đang chờ người thách đấu'))
    .replace(/\bPassword protected\b/gi, L('Password protected', '密码保护', 'Passwortgeschützt', 'ล็อกรหัสผ่าน', 'Có mật khẩu'))
    .replace(/\bMatch in play\b/gi, L('Match in play', '对局进行中', 'Match läuft', 'กำลังแข่งขัน', 'Trận đang diễn ra'))
    .replace(/\bAuto-join queue open\b/gi, L('Auto-join queue open', '开放自动续房排队', 'Auto-Beitritt-Warteschlange offen', 'เปิดคิวเข้าร่วมอัตโนมัติ', 'Mở hàng chờ tự động vào'))
    .replace(/\b(\d+)\s+open seats\b/gi, (_, n) =>
      L(`${n} open seats`, `剩余 ${n} 个空位`, `${n} Plätze frei`, `ว่าง ${n} ที่นั่ง`, `còn ${n} ghế trống`)
    )
    .replace(/\bUnranked\b/gi, L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'))
    .replace(/\bRanked\b/gi, L('Ranked', '排位赛', 'Rangliste', 'จัดอันดับ', 'Xếp hạng'))
    .replace(/\bCasual\b/gi, L('Casual', '休闲局', 'Locker', 'ทั่วไป', 'Giải trí'))
    .replace(/\bCo-op\b/gi, tr().gameModes[3]);
}

export function resolvePlayerBadgeForDisplay(
  name: string,
  explicitBadge?: string | number | null,
  osHint?: number | null,
  rankHint?: number | null
): string | null {
  if (isGenericRosterPlaceholder(name)) return null;
  if (typeof explicitBadge === 'number' && Number.isFinite(explicitBadge) && explicitBadge >= 0) {
    return badgeFromIndex(explicitBadge).nameEn;
  }
  if (typeof explicitBadge === 'string' && explicitBadge.trim() && explicitBadge.trim().toUpperCase() !== 'AI') {
    return resolveRankBadge(explicitBadge).nameEn;
  }
  const lad = lookupLadderEntry(name);
  if (lad?.badge) return resolveRankBadge(lad.badge).nameEn;
  const selfName = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
  const selfHasLiveBadge = !isLiveOnline() || (state.online.connected && !state.user.isGuest && Boolean(state.user.badge));
  if (selfName && name.toLowerCase() === selfName.toLowerCase() && !state.user.isGuest && selfHasLiveBadge && state.user.badge) {
    return resolveRankBadge(state.user.badge).nameEn;
  }
  if (!isLiveOnline()) {
    const demo = state.onlinePlayers.find((p) => p.name.toLowerCase() === name.toLowerCase());
    if (demo?.badge) return resolveRankBadge(demo.badge).nameEn;
  }
  if (typeof osHint === 'number' && Number.isFinite(osHint)) {
    return badgeFromOs(osHint, rankHint).nameEn;
  }
  return null;
}

export function lobbyHostLabel(): string {
  return state.online.lobbyUrl.replace(/^https?:\/\//i, '').replace(/\/+$/, '') || 'lobby.vera20k.org';
}


export function guessFeaturedMapId(mapName: string | undefined | null): string {
  const s = (mapName || '').toLowerCase();
  if (s.includes('heck')) return 'heck';
  if (s.includes('bay') || s.includes('pig')) return 'bayofpigs';
  if (s.includes('egypt')) return 'tourofegypt';
  if (s.includes('tourney') || s.includes('tn02') || s.includes('b ')) return 'tourneyb';
  if (s.includes('arctic')) return 'arctic30';
  if (s.includes('survival')) return 'survival5';
  if (s.includes('country')) return 'countryswing';
  if (s.includes('pacific')) return 'southpacific';
  return 'heck';
}

/** In a room's `flags`: it has a password. */
export const CHANNEL_KEYED = 0x100;

export function mapLiveChannelToRoom(ch: LobbyChannelSummary): RoomSummary {
  const rawMap = ch.room_summary?.map || '';
  const mapId = guessFeaturedMapId(rawMap || ch.name);
  const teams = ch.room_summary?.teams || [];
  const fmt =
    teams.length >= 2 && teams.every((n) => n > 0)
      ? teams.join('v')
      : ch.max_users === 2
        ? '1v1'
        : `${ch.max_users}P`;
  const locked = Boolean(ch.flags & CHANNEL_KEYED);
  const ranked = ch.tournament > 0;
  const liveRttMs = state.online.stats?.rttMs;
  const ping = ch.ping > 0 ? ch.ping : liveRttMs != null && liveRttMs > 0 ? liveRttMs : null;
  const title = ch.name || rawMap || `Room ${ch.id.slice(0, 6)}`;
  const isMyActiveRoom =
    state.online.room.inRoom &&
    ((ch.id && state.online.room.channelId === ch.id) ||
      (ch.name && state.online.room.channelName === ch.name));
  let previewTeams: { title: string; titleZh: string; titleDe?: string; slots: (PreviewSlot | null)[] }[];
  if (isMyActiveRoom && state.activeRoom.seats.length > 0) {
    const teamA: PreviewSlot[] = [];
    const teamB: PreviewSlot[] = [];
    state.activeRoom.seats.forEach((s, idx) => {
      const col = getColorByIndex(s.colorIdx);
      const slot: PreviewSlot = {
        name: s.name,
        os: s.os,
        badge: s.isAi ? null : s.badge || lookupLadderEntry(s.name)?.badge || null,
        color: col.hex,
      };
      if (state.activeRoom.teamsCount >= 2 ? s.team === 0 : idx % 2 === 0) teamA.push(slot);
      else teamB.push(slot);
    });
    const obsSlots: PreviewSlot[] = state.activeRoom.spectators.map((sp) => ({
      name: sp.name,
      os: sp.os,
      badge: lookupLadderEntry(sp.name)?.badge || null,
      color: '#94A3B8',
    }));
    previewTeams = [
      { title: 'Team A', titleZh: '队伍 A', titleDe: 'Team A', slots: teamA },
      { title: 'Team B', titleZh: '队伍 B', titleDe: 'Team B', slots: teamB },
      { title: 'Observers', titleZh: '观战位', titleDe: 'Zuschauer', slots: obsSlots },
    ];
  } else {
    const teamCountA = teams[0] ?? Math.ceil(ch.users / 2);
    const teamCountB = teams[1] ?? Math.max(0, ch.users - teamCountA);
    const obsCount = ch.room_summary?.observers ?? 0;
    previewTeams = [
      {
        title: 'Team A',
        titleZh: '队伍 A',
        titleDe: 'Team A',
        slots:
          teamCountA > 0
            ? [{ name: `${teamCountA} seated`, os: null, color: PLAYER_COLORS[0].hex }]
            : [null],
      },
      {
        title: 'Team B',
        titleZh: '队伍 B',
        titleDe: 'Team B',
        slots:
          teamCountB > 0
            ? [{ name: `${teamCountB} seated`, os: null, color: PLAYER_COLORS[1].hex }]
            : [null],
      },
      {
        title: 'Observers',
        titleZh: '观战位',
        titleDe: 'Zuschauer',
        slots:
          obsCount > 0
            ? [{ name: `${obsCount} seated`, os: null, color: '#94A3B8' }]
            : [null],
      },
    ];
  }
  return {
    id: ch.id,
    status: 'open',
    mapId,
    rawMapName: rawMap || undefined,
    name: title,
    nameZh: title,
    nameDe: title,
    host: isMyActiveRoom && state.online.room.hostName
      ? state.online.room.hostName
      : ch.room_summary?.forming
        ? 'Forming'
        : ranked
          ? 'Ranked'
          : 'Open',
    format: fmt,
    mode: ranked ? 'Ranked' : 'Battle',
    users: ch.users,
    maxUsers: ch.max_users || 8,
    ping,
    region: 'VERA',
    locked,
    ranked,
    watching: 'Allowed',
    otherVersion: Boolean(ch.other_version),
    version: ch.version ?? null,
    mod: null,
    odds: `${ch.users}/${ch.max_users} seated`,
    oddsZh: `已就座 ${ch.users}/${ch.max_users}`,
    oddsDe: `${ch.users}/${ch.max_users} besetzt`,
    rules: [
      rawMap ? `Map: ${rawMap}` : 'Standard Map',
      ch.room_summary?.computers ? `AI Players: ${ch.room_summary.computers}` : 'Human Players',
      ch.room_summary?.observers ? `Observers: ${ch.room_summary.observers}` : 'Cloudflare Relay v4',
    ],
    rulesZh: [
      rawMap ? `地图：${rawMap}` : '标准地图',
      ch.room_summary?.computers ? `电脑数量：${ch.room_summary.computers}` : '玩家对战',
      ch.room_summary?.observers ? `观战位：${ch.room_summary.observers}` : 'Cloudflare 中继协议 v4',
    ],
    rulesDe: [
      rawMap ? `Karte: ${rawMap}` : 'Standardkarte',
      ch.room_summary?.computers ? `KI-Spieler: ${ch.room_summary.computers}` : 'Menschliche Spieler',
      ch.room_summary?.observers ? `Zuschauer: ${ch.room_summary.observers}` : 'Cloudflare-Relay v4',
    ],
    previewTeams,
  };
}

export function mapLiveMatchToRoom(m: LobbyMatchSummary, status: 'watch' | 'running'): RoomSummary {
  const rawMap = m.map || m.room_summary?.map || '';
  const mapId = guessFeaturedMapId(rawMap || m.name);
  const players = m.names || [];
  const half = Math.max(1, Math.ceil(players.length / 2));
  const teamA: PreviewSlot[] = players.slice(0, half).map((name, i) => {
    const lad = lookupLadderEntry(name);
    return {
      name,
      os: lad?.os ?? null,
      badge: lad?.badge ?? null,
      color: PLAYER_COLORS[i % PLAYER_COLORS.length].hex,
    };
  });
  const teamB: PreviewSlot[] = players.slice(half).map((name, i) => {
    const lad = lookupLadderEntry(name);
    return {
      name,
      os: lad?.os ?? null,
      badge: lad?.badge ?? null,
      color: PLAYER_COLORS[(i + half) % PLAYER_COLORS.length].hex,
    };
  });
  const teams = m.room_summary?.teams || [];
  const fmt =
    teams.length >= 2 && teams.every((n) => n > 0)
      ? teams.join('v')
      : `${m.players || players.length || 2}P`;
  const title = m.name || rawMap || `Match ${m.match_id.slice(0, 6)}`;
  return {
    id: m.match_id,
    roomId: m.room_id?.trim() || null,
    status,
    mapId,
    rawMapName: rawMap || undefined,
    name: title,
    nameZh: title,
    nameDe: title,
    host: players[0] || 'VERA Relay',
    format: fmt,
    mode: m.mode || 'Battle',
    users: m.players ?? players.length,
    maxUsers: m.players ?? Math.max(2, players.length),
    watchers: m.watchers ?? 0,
    maxWatchers: m.max_watchers ?? 16,
    delaySeconds: m.delay_seconds ?? 0,
    elapsed: formatElapsedFromEpoch(m.since),
    ping:
      state.online.stats?.rttMs != null && state.online.stats.rttMs > 0
        ? state.online.stats.rttMs
        : null,
    region: 'VERA',
    locked: Boolean(m.keyed),
    ranked: false,
    watching: status === 'watch' ? 'Live Relay' : m.other_version ? 'Other Version' : 'Private',
    otherVersion: Boolean(m.other_version),
    version: m.version ?? null,
    mod: null,
    odds: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} watching` : 'In Progress',
    oddsZh: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} 观战中` : '对战进行中',
    oddsDe: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} schauen zu` : 'Läuft',
    rules: [
      rawMap ? `Map: ${rawMap}` : status === 'watch' ? 'Live Relay Match' : 'Match in Progress',
      `Mode: ${m.mode || 'Battle'}`,
      status === 'watch'
        ? m.delay_seconds
          ? `Delay: ${m.delay_seconds}s`
          : 'Real-Time (0s delay)'
        : m.other_version
          ? m.version
            ? `Other Version (v${m.version})`
            : 'Other Version'
          : m.keyed
            ? 'Password Required'
            : 'In Progress',
      ...(status === 'watch' && m.keyed ? ['Password Required'] : []),
    ],
    rulesZh: [
      rawMap ? `地图：${rawMap}` : status === 'watch' ? '直播中继对局' : '进行中的对局',
      `模式：${localizeGameModeLabel(m.mode || 'Battle', 'zh-CN')}`,
      status === 'watch'
        ? m.delay_seconds
          ? `延迟：${m.delay_seconds}秒`
          : '实时零延迟'
        : m.other_version
          ? m.version
            ? `不同版本 (v${m.version})`
            : '不同版本'
          : m.keyed
            ? '需要密码'
            : '对战进行中',
      ...(status === 'watch' && m.keyed ? ['需要密码'] : []),
    ],
    rulesDe: [
      rawMap ? `Karte: ${rawMap}` : status === 'watch' ? 'Live-Relay-Match' : 'Laufendes Match',
      `Modus: ${localizeGameModeLabel(m.mode || 'Battle', 'de')}`,
      status === 'watch'
        ? m.delay_seconds
          ? `Verzögerung: ${m.delay_seconds} s`
          : 'Echtzeit (0 s Verzögerung)'
        : m.other_version
          ? m.version
            ? `Andere Version (v${m.version})`
            : 'Andere Version'
          : m.keyed
            ? 'Passwort erforderlich'
            : 'Läuft',
      ...(status === 'watch' && m.keyed ? ['Passwort erforderlich'] : []),
    ],
    previewTeams: [
      { title: 'Team A', titleZh: '队伍 A', titleDe: 'Team A', slots: teamA },
      { title: 'Team B', titleZh: '队伍 B', titleDe: 'Team B', slots: teamB },
      { title: 'Observers', titleZh: '观战位', titleDe: 'Zuschauer', slots: [] },
    ],
  };
}


export function clearLiveRoomState(): void {
  const rm = state.online.room;
  rm.inRoom = false;
  rm.channelName = '';
  rm.channelId = '';
  rm.isHost = false;
  rm.members = [];
  resetRoomReports(rm);
  rm.hostOptions = null;
  rm.unpublished = null;
  rm.officialMapFileName = null;
  rm.mapUploadFailed = null;
  rm.officialRuleset = null;
  rm.roomEdition = 'yr';
  rm.roomProbe = null;
  rm.visitingLobby = false;
  rm.visitLobbyPending = false;
  rm.startPending = false;
  rm.rejectedMatchId = null;
  rm.isQuickMatch = false;
  rm.tournament = null;
  rm.qmAutoStarted = false;
  rm.stagingDigest = '';
  rm.randomMapMeta = null;
  rm.seed = 4242;
  rm.seedFromHostOptions = false;
  rm.autoReady = true;
  rm.startSuppressedAutoReady = false;
  state.activeRoom.joined = false;
  state.activeRoom.optionsTab = 'options';
  state.activeRoom.closedSeats = 0;
  state.activeRoom.queue = [];
  state.activeRoom.spectatorQueue = [];
  state.chatChannel = 'lobby';
  if (state.subTab === 'room') state.subTab = 'lobbies';
}

export function resolveStandingBotLobbyMap(): LocalMapEntry | null {
  const heck = findMatchingLocalMapForFeatured('heck');
  if (heck) return heck;
  if (state.skirmish.mapPath) {
    const sk = state.localMaps.find((m) => m.path === state.skirmish.mapPath);
    if (sk) return sk;
  }
  return state.localMaps[0] || null;
}

export function buildStandingBotLobby(): RoomSummary {
  const localMap = resolveStandingBotLobbyMap();
  const maxPlayers = localMap ? Math.max(2, localMap.maxPlayers || 8) : 8;
  const format =
    maxPlayers === 2
      ? '1v1'
      : maxPlayers <= 8 && maxPlayers % 2 === 0
        ? `${maxPlayers / 2}v${maxPlayers / 2}`
        : `${maxPlayers}P`;
  const title = L(
    'VERA 20000 Open Lobby',
    'VERA 20000 开放房间',
    'VERA 20000 Offene Lobby',
    'ห้องเปิด VERA 20000',
    'Phòng mở VERA 20000'
  );
  const odds = L(
    'Bot Host · Join to take over as Host',
    '机器人房主 · 加入即可接管房主',
    'Bot-Host · Beitreten & Host übernehmen',
    'โฮสต์บอท · เข้าร่วมเพื่อรับช่วงโฮสต์',
    'Chủ phòng Bot · Vào để làm chủ phòng'
  );
  const rules = [
    L(
      'VeraBOT holds this lobby open — join to take over as Host',
      'VeraBOT 托管此开放房间 — 加入即可立即接管成为房主',
      'VeraBOT hält diese Lobby offen — beitreten, um als Host zu übernehmen',
      'VeraBOT เปิดห้องนี้รอไว้ — เข้าร่วมเพื่อรับช่วงเป็นโฮสต์ได้ทันที',
      'VeraBOT giữ phòng này mở — vào phòng để nhận quyền chủ phòng ngay'
    ),
    L(
      'Official Ruleset · Ranked',
      '官方规则 · 排位赛',
      'Offizielles Regelwerk · Rangliste',
      'กติกาทางการ · จัดอันดับ',
      'Luật chính thức · Xếp hạng'
    ),
    L(
      'Live Watching Enabled',
      '已开启实时观战',
      'Live-Zuschauen aktiviert',
      'เปิดการรับชมสดแล้ว',
      'Đã bật xem trực tiếp'
    ),
  ];
  return {
    id: STANDING_BOT_LOBBY_ID,
    status: 'open',
    mapId: localMap ? guessFeaturedMapId(localMap.name) : 'heck',
    rawMapName: localMap ? localMap.name : undefined,
    name: title,
    nameZh: title,
    nameDe: title,
    host: 'VeraBOT',
    format,
    mode: 'Battle',
    users: 1,
    maxUsers: maxPlayers,
    ping:
      state.online.stats?.rttMs != null && state.online.stats.rttMs > 0
        ? state.online.stats.rttMs
        : null,
    region: 'VERA',
    locked: false,
    ranked: true,
    watching: 'Live',
    mod: null,
    odds,
    oddsZh: odds,
    oddsDe: odds,
    rules,
    rulesZh: rules,
    rulesDe: rules,
    previewTeams: [
      {
        title: 'Team 1',
        titleZh: '队伍 1',
        titleDe: 'Team 1',
        slots: [{ name: 'VeraBOT', os: null, color: '#38BDF8' }, null],
      },
      {
        title: 'Team 2',
        titleZh: '队伍 2',
        titleDe: 'Team 2',
        slots: [null, null],
      },
      {
        title: 'Spectators',
        titleZh: '观战位',
        titleDe: 'Zuschauer',
        slots: [null],
      },
    ],
    isBotTakeover: true,
  };
}

export function getDisplayLobbies(): RoomSummary[] {
  if (!isLiveOnline()) return state.rooms;
  const openRooms = state.online.liveChannels.map(mapLiveChannelToRoom);
  const watchRooms = state.online.liveMatches.map((m) => mapLiveMatchToRoom(m, 'watch'));
  const watchIds = new Set(watchRooms.map((w) => w.id));
  const runningRooms = state.online.liveRunning
    .filter((m) => !watchIds.has(m.match_id))
    .map((m) => mapLiveMatchToRoom(m, 'running'));
  const liveLobbies = [...openRooms, ...watchRooms, ...runningRooms];
  if (
    state.online.connected &&
    !state.online.initialSnapshotPending &&
    !state.online.room.inRoom &&
    liveLobbies.length === 0
  ) {
    return [buildStandingBotLobby()];
  }
  return liveLobbies;
}


export function countryLabelToIndex(label: string): number {
  const clean = (label || '').trim();
  const canon = canonicalStockCountryKey(clean) || clean;
  if (!canon || canon === 'Random') return -2; // Random
  const probeCountries = getSelectableCountries();
  const lowClean = clean.toLowerCase();
  const found = probeCountries.find(
    (c) =>
      c.label.trim().toLowerCase() === lowClean ||
      canonicalStockCountryKey(c.label) === canon ||
      (!state.user.activeMod && c.name && canonicalStockCountryKey(c.name) === canon)
  );
  if (found) return found.index;
  if (state.user.activeMod && !state.online.room.isQuickMatch && state.engine.liveProbeJson?.countries) {
    return -2;
  }
  const idx = COUNTRIES.indexOf(canon as (typeof COUNTRIES)[number]);
  return idx > 0 ? idx - 1 : -2;
}

export function countryIndexToLabel(index: number, isRandom?: boolean): string {
  if (isRandom || index < 0) return 'Random';
  const probeCountries = getSelectableCountries();
  const found = probeCountries.find((c) => c.index === index);
  if (found) {
    const canonFromLabel = canonicalStockCountryKey(found.label);
    if (canonFromLabel && COUNTRIES.includes(canonFromLabel as (typeof COUNTRIES)[number])) {
      return canonFromLabel;
    }
    if (
      found.name &&
      (!state.user.activeMod ||
        !found.label.trim() ||
        found.label.trim().toLowerCase() === found.name.trim().toLowerCase())
    ) {
      const canonFromName = canonicalStockCountryKey(found.name);
      if (canonFromName && COUNTRIES.includes(canonFromName as (typeof COUNTRIES)[number])) {
        return canonFromName;
      }
    }
    return found.label;
  }
  return COUNTRIES[index + 1] || 'America';
}

export function speedLabelToCode(label: string): number {
  if (label.startsWith('90')) return 8;
  if (label.startsWith('45')) return 1;
  if (label.startsWith('30')) return 2;
  if (label.startsWith('20')) return 3;
  if (label.startsWith('15')) return 4;
  if (label.startsWith('12')) return 5;
  if (label.startsWith('10')) return 6;
  return 0; // 60 FPS (Fast)
}

export function speedCodeToLabel(code: number): string {
  if (code === 8) return '90 FPS (VERA)';
  if (code === 1) return '45 FPS';
  if (code === 2) return '30 FPS';
  if (code === 3) return '20 FPS';
  if (code === 4) return '15 FPS';
  if (code === 5) return '12 FPS';
  if (code === 6) return '10 FPS';
  return '60 FPS (Fast)';
}


export function isCountryBannedInRoom(country: string): boolean {
  if (state.online.room.isQuickMatch) {
    return false;
  }
  const canon = canonicalStockCountryKey(country) || country;
  if (state.online.room.inRoom && state.online.room.roomEdition === 'ra2' && canon === 'Yuri') {
    return true;
  }
  const bans = state.activeRoom.options.bans;
  if (bans.yuri && canon === 'Yuri') return true;
  if (bans.france && canon === 'France') return true;
  return false;
}

export function enforceRoomBansOnSeats(): void {
  const r = state.activeRoom;
  for (const s of r.seats) {
    if (isCountryBannedInRoom(s.country)) {
      s.country = 'Random';
    }
  }
}

export function setActiveRoomGameMode(modeId: number): void {
  const r = state.activeRoom;
  const onlineMode = resolveOnlineGameModeForEdition(
    modeId,
    state.engine.liveProbeJson,
    state.online.room.roomEdition
  );
  const mode = getStockRoomModeById(onlineMode.id);
  r.gameModeId = onlineMode.id;
  r.modeId = onlineMode.id;
  r.mode = mode.name;
  state.online.room.localMapProbe = null;
  state.online.room.localMapProbeModeId = null;
  r.allowSpectators = mode.observers_allowed;
  if (mode.requires_bases) r.options.bases = true;
  if (!onlineMode.allowsAi) {
    r.seats = r.seats.filter((s) => !s.isAi);
  }
  if (onlineMode.class === 'FreeForAll') {
    r.teamsCount = 0;
    r.seats.forEach((s) => {
      s.team = 0;
    });
  } else if (onlineMode.class === 'Cooperative') {
    r.teamsCount = 0;
    r.allowSpectators = false;
    r.maxUsers = Math.min(r.maxUsers, 2);
    if (r.seats.length > 2) {
      const humans = r.seats.filter((s) => !s.isAi).slice(0, 2);
      const ais = r.seats.filter((s) => s.isAi).slice(0, Math.max(0, 2 - humans.length));
      r.seats = [...humans, ...ais];
    }
  } else if (onlineMode.must_ally && r.teamsCount < 2) {
    r.teamsCount = 2;
    r.seats.forEach((s, i) => {
      s.team = i % 2;
    });
  } else if (r.teamsCount === 0 && onlineMode.id !== 2) {
    r.teamsCount = 2;
    r.seats.forEach((s, i) => {
      s.team = i % 2;
    });
  }
  r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
  r.revision++;
}

export function resolveDefaultRoomMapPath(): string | null {
  if (state.online.room.localMapPath) return state.online.room.localMapPath;
  if (state.online.room.isQuickMatch) return null;
  const featured = findMatchingLocalMapForFeatured(state.activeRoom.mapId);
  if (featured) return featured.path;
  if (state.skirmish.mapPath) return state.skirmish.mapPath;
  return state.localMaps[0]?.path || null;
}

export function computeRoomOdds(): ReturnType<typeof estimateRoomOdds> {
  const estimate = estimateRoomOdds();
  const { inRoom, isQuickMatch, rankedByLobby } = state.online.room;
  if (!isLiveOnline() || !inRoom || isQuickMatch) return estimate;
  // A local estimate can describe the teams but cannot promise ladder credit.
  if (rankedByLobby == null) return estimate.ranked ? { ...estimate, ranked: false, reason: '' } : estimate;
  return {
    ...estimate,
    ranked: rankedByLobby,
    reason: rankedByLobby
      ? L('Ranked', '排位赛', 'Rangliste', 'จัดอันดับ', 'Xếp hạng')
      : L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'),
  };
}

function estimateRoomOdds(): {
  label: string;
  ranked: boolean;
  reason: string;
  split?: [number, number];
  teamIndices?: [number, number];
} {
  const r = state.activeRoom;
  if (r.teamsCount === 0) {
    const ranked = r.ranked && !r.seats.some(s => s.isAi);
    return {
      label: tr().room.ffa,
      ranked,
      reason: ranked
        ? L('Ranked FFA', '排位混战', 'Ranglisten-FFA', 'ตะลุมบอนจัดอันดับ', 'FFA Xếp hạng')
        : L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'),
    };
  }
  const sums = Array(r.teamsCount).fill(0);
  const counts = Array(r.teamsCount).fill(0);
  for (const s of r.seats) {
    if (s.team >= 0 && s.team < r.teamsCount) {
      sums[s.team] += s.os ?? 16.67;
      counts[s.team]++;
    }
  }
  const active = counts.map((c, i) => ({ i, c, s: sums[i] })).filter((t) => t.c > 0);
  if (active.length < 2) {
    return {
      label: L('Waiting for opponents', '等待对手加入', 'Wartet auf Gegner', 'รอคู่ต่อสู้เข้าร่วม', 'Đang chờ đối thủ'),
      ranked: false,
      reason: L('Teams forming', '队伍组建中', 'Teams werden gebildet', 'กำลังจัดทีม', 'Đang lập đội'),
    };
  }
  const hasAi = r.seats.some((s) => s.isAi);
  const equal = active.every((t) => t.c === active[0].c);
  if (active.length === 2) {
    const p1 = Math.max(12, Math.min(88, Math.round(100 / (1 + Math.exp(-(active[0].s - active[1].s) / 14)))));
    const p2 = 100 - p1;
    const ok = r.ranked && !hasAi && equal && p1 >= 20 && p2 >= 20;
    return {
      label: `${tr().room.teamTitle(active[0].i + 1)} ${p1}% · ${tr().room.teamTitle(active[1].i + 1)} ${p2}%`,
      ranked: ok,
      reason: ok
        ? L('Ranked', '排位赛', 'Rangliste', 'จัดอันดับ', 'Xếp hạng')
        : hasAi
          ? L('Unranked (AI)', '非排位（含 AI）', 'Ungewertet (KI)', 'ไม่จัดอันดับ (มี AI)', 'Không xếp hạng (AI)')
          : !equal
            ? L('Uneven teams', '各队人数不等', 'Ungleiche Teams', 'จำนวนสมาชิกทีมไม่เท่ากัน', 'Số người mỗi đội chưa cân')
            : L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'),
      split: [p1, p2],
      teamIndices: [active[0].i, active[1].i],
    };
  }
  const tot = active.reduce((a, b) => a + b.s, 0) || 1;
  return {
    label: active.map((t) => `${L('T', '队', 'T', 'ทีม ', 'Đ')}${t.i + 1} ${Math.round((t.s / tot) * 100)}%`).join(' · '),
    ranked: r.ranked && !hasAi && equal,
    reason:
      r.ranked && !hasAi && equal
        ? L('Ranked', '排位赛', 'Rangliste', 'จัดอันดับ', 'Xếp hạng')
        : L('Unranked', '非排位赛', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng'),
  };
}


export const STOCK_COUNTRY_ALIAS_TO_CANONICAL: Record<string, string> = {
  random: 'Random',
  zufällig: 'Random',
  随机: 'Random',
  สุ่ม: 'Random',
  'ngẫu nhiên': 'Random',

  america: 'America',
  americans: 'America',
  usa: 'America',
  'united states': 'America',
  amerika: 'America',
  美国: 'America',
  อเมริกา: 'America',
  สหรัฐอเมริกา: 'America',
  mỹ: 'America',
  'hoa kỳ': 'America',

  korea: 'Korea',
  alliance: 'Korea',
  'south korea': 'Korea',
  韩国: 'Korea',
  เกาหลี: 'Korea',
  เกาหลีใต้: 'Korea',
  'hàn quốc': 'Korea',

  france: 'France',
  french: 'France',
  frankreich: 'France',
  法国: 'France',
  ฝรั่งเศส: 'France',
  pháp: 'France',

  germany: 'Germany',
  germans: 'Germany',
  deutschland: 'Germany',
  德国: 'Germany',
  เยอรมนี: 'Germany',
  đức: 'Germany',

  'great britain': 'Great Britain',
  britain: 'Great Britain',
  british: 'Great Britain',
  uk: 'Great Britain',
  großbritannien: 'Great Britain',
  grossbritannien: 'Great Britain',
  英国: 'Great Britain',
  อังกฤษ: 'Great Britain',
  สหราชอาณาจักร: 'Great Britain',
  'anh quốc': 'Great Britain',
  'vương quốc anh': 'Great Britain',
  anh: 'Great Britain',

  libya: 'Libya',
  africans: 'Libya',
  libyen: 'Libya',
  利比亚: 'Libya',
  ลิเบีย: 'Libya',

  iraq: 'Iraq',
  arabs: 'Iraq',
  irak: 'Iraq',
  伊拉克: 'Iraq',
  อิรัก: 'Iraq',
  irắc: 'Iraq',

  cuba: 'Cuba',
  confederation: 'Cuba',
  kuba: 'Cuba',
  古巴: 'Cuba',
  คิวบา: 'Cuba',

  russia: 'Russia',
  russians: 'Russia',
  soviet: 'Russia',
  russland: 'Russia',
  苏俄: 'Russia',
  俄罗斯: 'Russia',
  รัสเซีย: 'Russia',
  โซเวียต: 'Russia',
  nga: 'Russia',
  'liên xô': 'Russia',

  yuri: 'Yuri',
  yuricountry: 'Yuri',
  "yuri's army": 'Yuri',
  juri: 'Yuri',
  尤里: 'Yuri',
  ยูริ: 'Yuri',
};

export function canonicalStockCountryKey(raw: string | null | undefined): string | null {
  const key = (raw || '').trim().toLowerCase();
  if (!key) return null;
  if (Object.prototype.hasOwnProperty.call(STOCK_COUNTRY_ALIAS_TO_CANONICAL, key)) {
    return STOCK_COUNTRY_ALIAS_TO_CANONICAL[key];
  }
  return null;
}

export function resolveSkirmishCountryFlag(
  c: { name?: string; label: string } | null | undefined
): ReturnType<typeof resolveCountryFlagCode> {
  if (!c) return resolveCountryFlagCode('Random');
  const fromLabel = resolveCountryFlagCode(c.label);
  if (fromLabel) return fromLabel;
  const cleanLabel = (c.label || '').trim();
  const cleanName = (c.name || '').trim();
  if (
    cleanName &&
    (!cleanLabel ||
      cleanLabel.toLowerCase() === cleanName.toLowerCase() ||
      (!state.user.activeMod && /[^\x00-\x7f]/.test(cleanLabel)))
  ) {
    return resolveCountryFlagCode(cleanName);
  }
  return null;
}

export function localizeCountryLabel(label: string, rawName?: string): string {
  const cleanLabel = (label || '').trim();
  const dict = tr().countries;
  const fromLabel = canonicalStockCountryKey(cleanLabel);
  if (fromLabel && Object.prototype.hasOwnProperty.call(dict, fromLabel)) {
    return dict[fromLabel];
  }
  const cleanName = (rawName || '').trim();
  if (cleanName && (!cleanLabel || cleanLabel.toLowerCase() === cleanName.toLowerCase())) {
    const fromName = canonicalStockCountryKey(cleanName);
    if (fromName && Object.prototype.hasOwnProperty.call(dict, fromName)) {
      return dict[fromName];
    }
  }
  return cleanLabel || cleanName;
}

export function localizeGameModeLabel(rawMode: string | null | undefined, lang: UiLang = state.lang): string {
  const clean = (rawMode || '').trim();
  const bundle = I18N[lang] || I18N[DEFAULT_UI_LANG];
  const gm = bundle.gameModes;
  if (!clean) return gm[1];
  const low = clean.toLowerCase();
  if (low === 'battle' || low === 'gui:battle') return gm[1] || clean;
  if (low === 'free for all' || low === 'freeforall' || low === 'ffa' || low === 'gui:freeforall') return gm[2] || clean;
  if (low === 'cooperative' || low === 'co-op' || low === 'coop' || low === 'gui:cooperative') return gm[3] || clean;
  if (low === 'unholy alliance' || low === 'unholy' || low === 'gui:unholyalliance') return gm[4] || clean;
  if (low === 'megawealth' || low === 'gui:megawealth') return gm[5] || clean;
  if (low === 'duel' || low === 'gui:duel') return gm[6] || clean;
  if (low === 'meat grinder' || low === 'meatgrind' || low === 'gui:meatgrind') return gm[7] || clean;
  if (low === 'naval war' || low === 'navalwar' || low === 'gui:navalwar') return gm[8] || clean;
  if (low === 'team game' || low === 'teamgame' || low === 'gui:teamgame') return gm[9] || clean;
  if (low === 'quick match' || low === 'quickmatch') return bundle.subNav.quickmatch;
  const teamFmt = /^(\d+v\d+)\s+team$/i.exec(clean);
  if (teamFmt) {
    return pickLang(
      lang,
      `${teamFmt[1]} Team`,
      `${teamFmt[1]} 组队`,
      `${teamFmt[1]} Team`,
      `${teamFmt[1]} ทีม`,
      `${teamFmt[1]} Đội`
    );
  }
  const skirmFmt = /^(\d+v\d+)\s+skirmish$/i.exec(clean);
  if (skirmFmt) {
    return pickLang(
      lang,
      `${skirmFmt[1]} Skirmish`,
      `${skirmFmt[1]} 对战`,
      `${skirmFmt[1]} Gefecht`,
      `${skirmFmt[1]} ศึกประลอง`,
      `${skirmFmt[1]} Giao tranh`
    );
  }
  const qmFmt = /^(\d+v\d+)\s+quick match$/i.exec(clean);
  if (qmFmt) {
    return `${qmFmt[1]} ${bundle.subNav.quickmatch}`;
  }
  return clean;
}

export function localizeDemoReplayPlayers(raw: string): string {
  const clean = raw.trim();
  const vsMatch = /^vs\s+(.+)$/i.exec(clean);
  if (vsMatch) {
    return L(`vs ${vsMatch[1]}`, `对战 ${vsMatch[1]}`, `vs ${vsMatch[1]}`, `พบ ${vsMatch[1]}`, `đấu ${vsMatch[1]}`);
  }
  const mixedMatch = /^(\d+)\s+humans\s*·\s*(\d+)\s+AI$/i.exec(clean);
  if (mixedMatch) {
    return L(
      `${mixedMatch[1]} humans · ${mixedMatch[2]} AI`,
      `${mixedMatch[1]} 名玩家 · ${mixedMatch[2]} 名电脑`,
      `${mixedMatch[1]} Spieler · ${mixedMatch[2]} KI`,
      `ผู้เล่น ${mixedMatch[1]} คน · AI ${mixedMatch[2]}`,
      `${mixedMatch[1]} người · ${mixedMatch[2]} AI`
    );
  }
  const humansMatch = /^(\d+)\s+humans$/i.exec(clean);
  if (humansMatch) {
    return L(
      `${humansMatch[1]} humans`,
      `${humansMatch[1]} 名玩家`,
      `${humansMatch[1]} Spieler`,
      `ผู้เล่น ${humansMatch[1]} คน`,
      `${humansMatch[1]} người chơi`
    );
  }
  return clean;
}

export function localizeDemoReplayDate(raw: string): string {
  const clean = raw.trim();
  const todayMatch = /^Today,\s*(.+)$/i.exec(clean);
  if (todayMatch) {
    return L(
      `Today, ${todayMatch[1]}`,
      `今天 ${todayMatch[1]}`,
      `Heute, ${todayMatch[1]}`,
      `วันนี้ ${todayMatch[1]}`,
      `Hôm nay, ${todayMatch[1]}`
    );
  }
  if (/^Yesterday$/i.test(clean)) {
    return L('Yesterday', '昨天', 'Gestern', 'เมื่อวาน', 'Hôm qua');
  }
  const decMatch = /^Dec\s+(\d+)$/i.exec(clean);
  if (decMatch) {
    return L(
      `Dec ${decMatch[1]}`,
      `12 月 ${decMatch[1]} 日`,
      `${decMatch[1]}. Dez.`,
      `${decMatch[1]} ธ.ค.`,
      `${decMatch[1]} Th12`
    );
  }
  return clean;
}

export function getSelectableCountries(): { index: number; name?: string; label: string }[] {
  const probed = state.engine.liveProbeJson?.countries?.filter((c) => c.selectable);
  if (probed && (probed.length > 0 || state.user.activeMod)) {
    return probed.map((c) => ({ index: c.index, name: c.name, label: c.label || c.name }));
  }
  return [
    { index: 0, name: 'Americans', label: 'America' },
    { index: 1, name: 'Alliance', label: 'Korea' },
    { index: 2, name: 'French', label: 'France' },
    { index: 3, name: 'Germans', label: 'Germany' },
    { index: 4, name: 'British', label: 'Great Britain' },
    { index: 5, name: 'Africans', label: 'Libya' },
    { index: 6, name: 'Arabs', label: 'Iraq' },
    { index: 7, name: 'Confederation', label: 'Cuba' },
    { index: 8, name: 'Russians', label: 'Russia' },
    { index: 9, name: 'YuriCountry', label: 'Yuri' },
  ];
}

export function getSelectableColors(): {
  index: number;
  name: string;
  nameZh?: string;
  nameDe?: string;
  nameTh?: string;
  nameVi?: string;
  hex: string;
}[] {
  const probed = state.engine.liveProbeJson?.colors;
  if (probed && probed.length > 0) {
    const mapped = probed
      .filter((c) => c.index !== OBSERVER_COLOR_INDEX)
      .slice(0, 30)
      .map((c) => {
        const known = LOBBY_COLORS.find((lc) => lc.index === c.index);
        return {
          index: c.index,
          name: c.name || known?.name || 'Gold',
          nameZh: known?.nameZh,
          nameDe: known?.nameDe,
          nameTh: known?.nameTh,
          nameVi: known?.nameVi,
          hex: PROBE_COLOR_HEX[c.name] || known?.hex || getLobbyColorHex(c.index),
        };
      });
    if (mapped.length >= 30) return mapped;
    const seen = new Set(mapped.map((m) => m.index));
    for (const lc of LOBBY_COLORS) {
      if (!seen.has(lc.index)) {
        mapped.push({
          index: lc.index,
          name: lc.name,
          nameZh: lc.nameZh,
          nameDe: lc.nameDe,
          nameTh: lc.nameTh,
          nameVi: lc.nameVi,
          hex: lc.hex,
        });
      }
    }
    return mapped;
  }
  return LOBBY_COLORS.map((c) => ({
    index: c.index,
    name: c.name,
    nameZh: c.nameZh,
    nameDe: c.nameDe,
    nameTh: c.nameTh,
    nameVi: c.nameVi,
    hex: c.hex,
  }));
}

export function getRoomColorPalette(): {
  index: number;
  name: string;
  nameZh?: string;
  nameDe?: string;
  nameTh?: string;
  nameVi?: string;
  hex: string;
}[] {
  return getSelectableColors();
}

export function getColorByIndex(colorIdx: number): {
  index: number;
  name: string;
  nameZh?: string;
  nameDe?: string;
  nameTh?: string;
  nameVi?: string;
  hex: string;
} {
  const palette = getSelectableColors();
  const found = palette.find((c) => c.index === colorIdx);
  if (found) return found;
  const fallback = getLobbyColor(colorIdx);
  return {
    index: fallback.index,
    name: fallback.name,
    nameZh: fallback.nameZh,
    nameDe: fallback.nameDe,
    nameTh: fallback.nameTh,
    nameVi: fallback.nameVi,
    hex: fallback.hex,
  };
}

export function getColorLabel(col: {
  index?: number;
  name: string;
  nameZh?: string;
  nameDe?: string;
  nameTh?: string;
  nameVi?: string;
}): string {
  const known =
    typeof col.index === 'number'
      ? LOBBY_COLORS.find((lc) => lc.index === col.index)
      : LOBBY_COLORS.find((lc) => lc.name.toLowerCase() === col.name.toLowerCase());
  const dictVal = tr().colors[col.name];
  return L(
    col.name,
    col.nameZh ?? known?.nameZh ?? dictVal ?? col.name,
    col.nameDe ?? known?.nameDe ?? dictVal ?? col.name,
    col.nameTh ?? known?.nameTh ?? dictVal ?? col.name,
    col.nameVi ?? known?.nameVi ?? dictVal ?? col.name
  );
}

export function getSkirmishMaxSeats(): number {
  const engineMax = state.engine.liveProbeJson?.max_offline_houses;
  return typeof engineMax === 'number' && engineMax >= 2 ? Math.min(120, engineMax) : 120;
}

export function getSkirmishMapWaypoints(selectedMap?: LocalMapEntry): number {
  const hdCount = selectedMap?.path ? state.hdPreviews[selectedMap.path]?.markers?.length || 0 : 0;
  if (hdCount >= 2) return hdCount;
  return selectedMap?.maxPlayers && selectedMap.maxPlayers >= 2 ? selectedMap.maxPlayers : 8;
}

export function getSkirmishMaxTeams(): number {
  return 15;
}

export function deduplicateSkirmishColors(): void {
  const sk = state.skirmish;
  if (sk.seats.length > 8) return;
  const palette: ColorEntry[] = getSelectableColors().map((c) => ({ index: c.index, hex: c.hex }));
  const used = new Set<number>();
  sk.seats.forEach((s, idx) => {
    if (used.has(s.colorIndex)) {
      s.colorIndex = pickFreeColorIndex(used, palette, idx);
    }
    used.add(s.colorIndex);
  });
}

export function clampSkirmishSeatsToMap(mapWaypoints: number): void {
  const sk = state.skirmish;
  // A map can expose starts 1 and 4 even though it has just two pins.
  const markers = state.hdPreviews[sk.mapPath]?.markers;
  const validStarts = markers?.length ? new Set(markers.map((pin) => pin.n)) : null;
  const maxSeats = getSkirmishMaxSeats();
  const maxTeams = getSkirmishMaxTeams();
  // Never delete seats when switching to a smaller map — only enforce the 120-house engine ceiling.
  if (sk.seats.length > maxSeats) {
    const human = sk.seats.find((s) => !s.isAi);
    const ais = sk.seats.filter((s) => s.isAi).slice(0, Math.max(0, maxSeats - (human ? 1 : 0)));
    sk.seats = human ? [human, ...ais] : ais;
  }
  const distinctTeams = [...new Set(sk.seats.map((s) => s.team).filter((t) => t >= 0))].sort((a, b) => a - b);
  const needsTeamRemap = distinctTeams.some((t) => t >= maxTeams);
  const teamMap = new Map<number, number>();
  if (needsTeamRemap) {
    distinctTeams.forEach((t, idx) => {
      teamMap.set(t, idx % maxTeams);
    });
  }
  for (const s of sk.seats) {
    if (validStarts ? !validStarts.has(s.start) : s.start > mapWaypoints) s.start = 0;
    if (needsTeamRemap && s.team >= 0) {
      s.team = teamMap.get(s.team) ?? 0;
    }
  }
  deduplicateSkirmishColors();
}

export function setSkirmishMapPath(mapPath: string): void {
  state.skirmish.mapPath = mapPath;
  if (mapPath) {
    ensureHdPreview(mapPath);
    const matched = state.localMaps.find((m) => m.path === mapPath);
    clampSkirmishSeatsToMap(getSkirmishMapWaypoints(matched));
  }
  scheduleSkirmishPersist();
}

export function getActiveRoomSpawns(): SpawnPoint[] {
  const r = state.activeRoom;
  const localPath = state.online.room.localMapPath;
  if (localPath && state.hdPreviews[localPath]?.markers?.length) {
    return state.hdPreviews[localPath].markers;
  }
  const m = MAPS[r.mapId] || MAPS.heck;
  const prev = getFeaturedMapPreview(m);
  if (prev.spawns.length > 0) {
    return prev.spawns;
  }
  return buildFallbackSpawns(Math.min(r.maxUsers, m.capacity || 8));
}

export function formatToolRefusal(refusal: ToolRefusal): string {
  const r = tr().teamTools.refusals;
  switch (refusal) {
    case 'two-teams-needed':
      return r.twoTeamsNeeded;
    case 'no-players':
      return r.noPlayers;
    case 'no-ai':
      return r.noAi;
    case 'few-ai-2':
      return r.fewAi(2);
    case 'few-ai-3':
      return r.fewAi(3);
    case 'few-ai-4':
      return r.fewAi(4);
    case 'no-free-team':
      return r.noFreeTeam;
    case 'mode-needs-teams':
      return r.modeNeedsTeams;
    case 'map-starts-needed':
      return r.mapStartsNeeded;
    case 'starts-aligned':
      return r.startsAligned;
  }
}

export function formatTeamToolLabel(tool: SkirmishTeamToolId, refusal: ToolRefusal | null): string {
  const tt = tr().teamTools;
  let base: string;
  switch (tool) {
    case 'starts':
      base = tt.teamStarts;
      break;
    case 'colors':
      base = tt.teamColors;
      break;
    case 'balance':
      base = tt.balanceTeams;
      break;
    case 'players-vs-ai':
      base = tt.playersVsAi;
      break;
    case 'ai-teams-2':
      base = tt.aiTeamsN(2);
      break;
    case 'ai-teams-3':
      base = tt.aiTeamsN(3);
      break;
    case 'ai-teams-4':
      base = tt.aiTeamsN(4);
      break;
    case 'west-east':
      base = tt.westEast;
      break;
    case 'north-south':
      base = tt.northSouth;
      break;
    case 'free-for-all':
      base = tt.freeForAll;
      break;
  }
  return refusal ? `${base} (${formatToolRefusal(refusal)})` : base;
}

export function formatSeatActionLabel(action: SeatActionId): string {
  const tt = tr().teamTools;
  switch (action) {
    case 'fill-easy':
      return tt.fillEasyAi;
    case 'fill-normal':
      return tt.fillNormalAi;
    case 'fill-hard':
      return tt.fillHardAi;
    case 'fill-vera':
      return tt.fillVeraAi;
    case 'fill-random':
      return tt.fillRandomAi;
    case 'add-4-ai':
      return tt.add4Ai;
    case 'add-8-ai':
      return tt.add8Ai;
    case 'close-all':
      return tt.closeAllOpen;
    case 'open-closed':
      return tt.openClosed;
    case 'remove-ai':
      return tt.removeAllAi;
  }
}

export function renderTeamMenuOptionsHtml(
  seats: readonly TeamSeatView[],
  mustAlly: boolean,
  maxTeams: number,
  includeCoreTools = true,
  skirmish?: { picks: readonly number[]; spawns: readonly SpawnPoint[] }
): string {
  const tt = tr().teamTools;
  const refusals = getTeamToolRefusals(seats, mustAlly, maxTeams);
  const option = (tool: SkirmishTeamToolId, ref: ToolRefusal | null) =>
    `<option value="${tool}" ${ref ? 'disabled' : ''}>${esc(formatTeamToolLabel(tool, ref))}</option>`;
  const opt = (tool: TeamToolId) => option(tool, refusals[tool]);
  const sides = skirmish ? TEAM_SIDE_PRESETS.map((tool) => {
    const plan = planTeamSides(tool, skirmish.spawns, skirmish.picks, maxTeams);
    return option(tool, plan.ok ? null : plan.refusal);
  }).join('') : '';
  // The list shows its full name, as VERA's own Skirmish page and rooms do.
  return `
    <option value="" selected disabled>${esc(tt.quickTeamSetup)}</option>
    ${includeCoreTools ? `${opt('starts')}${opt('colors')}${opt('balance')}` : ''}
    <optgroup label="${esc(tt.quickTeamsHeading)}">
      ${TEAM_PRESET_IDS.map(opt).join('')}
      ${sides}
    </optgroup>
  `;
}

export function renderSeatMenuOptionsHtml(
  counts: SeatCounts,
  extraActions: readonly SeatActionItem[] = []
): string {
  const tt = tr().teamTools;
  const items = [...getSeatActions(counts)];
  if (extraActions.length > 0) {
    const removeIdx = items.findIndex((i) => i.id === 'remove-ai');
    if (removeIdx >= 0) items.splice(removeIdx, 0, ...extraActions);
    else items.push(...extraActions);
  }
  // The list shows its full name, as VERA's own Skirmish page and rooms do.
  return `
    <option value="" selected disabled>${esc(tt.bulkSeatActions)}</option>
    ${items
      .map(
        (item) =>
          `<option value="${item.id}" ${item.enabled ? '' : 'disabled'}>${esc(formatSeatActionLabel(item.id))}</option>`
      )
      .join('')}
  `;
}

// The team bar's lists always show their name, so each is as wide as that name rather than its
// longest action (see .name-sized-select): the bar keeps its size as seats fill, close and open.
export function renderNameSizedSelectHtml(id: string, name: string, optionsHtml: string): string {
  return `<span class="name-sized-select"><span class="name-sized-select-name text-xs" aria-hidden="true">${esc(name)}</span><select id="${id}" class="inline-select h-7 pl-2 text-xs text-[#9ac4ec] cursor-pointer" title="${esc(name)}">${optionsHtml}</select></span>`;
}

export function nextAiNumber(existingNames: readonly string[]): number {
  let maxNum = 0;
  for (const name of existingNames) {
    const m = name.match(/#(\d+)/);
    if (m) maxNum = Math.max(maxNum, Number(m[1]) || 0);
  }
  return maxNum + 1;
}


export function getProbeCampaigns(): ProbeCampaign[] {
  const raw = state.engine.liveProbeJson?.campaigns;
  if (raw && raw.length > 0) {
    return normalizeProbeCampaigns(raw);
  }
  return [
    {
      id: 'ALL1',
      scenario: 'ALL01UMD.MAP',
      name: L(
        'Allied Campaign · Operation: Time Lapse',
        '盟军战役 · 行动：时间流逝',
        'Alliierte Kampagne · Operation: Zeitraffer'
      ,
        'แคมเปญสัมพันธมิตร · ปฏิบัติการ: เวลาที่หายไป',
        'Chiến dịch Đồng Minh · Chiến dịch: Time Lapse (Dấu Mốc Thời Gian)'
      ),
      missions: [
        { scenario: 'ALL01UMD.MAP', name: 'Operation: Time Lapse', briefing: '' },
        { scenario: 'ALL02UMD.MAP', name: 'Operation: Hollywood and Vain', briefing: '' },
        { scenario: 'ALL03UMD.MAP', name: 'Operation: Power Play', briefing: '' },
        { scenario: 'ALL04DMD.MAP', name: 'Operation: Tomb Raided', briefing: '' },
        { scenario: 'ALL05UMD.MAP', name: 'Operation: Clones Down Under', briefing: '' },
        { scenario: 'ALL06UMD.MAP', name: 'Operation: Trick or Treaty', briefing: '' },
        { scenario: 'ALL07SMD.MAP', name: 'Operation: Brain Dead', briefing: '' },
      ],
    },
    {
      id: 'SOV1',
      scenario: 'SOV01UMD.MAP',
      name: L(
        'Soviet Campaign · Operation: Time Shift',
        '苏军战役 · 行动：时空转移',
        'Sowjetische Kampagne · Operation: Zeitverschiebung'
      ,
        'แคมเปญโซเวียต · ปฏิบัติการ: การเลื่อนเวลา',
        'Chiến dịch Liên Xô · Chiến dịch: Time Shift (Thay Đổi Thời Gian)'
      ),
      missions: [
        { scenario: 'SOV01UMD.MAP', name: 'Operation: Time Shift', briefing: '' },
        { scenario: 'SOV02SMD.MAP', name: 'Operation: Deja Vu', briefing: '' },
        { scenario: 'SOV03UMD.MAP', name: 'Operation: Brain Wash', briefing: '' },
        { scenario: 'SOV04DMD.MAP', name: 'Operation: Romanov on the Run', briefing: '' },
        { scenario: 'SOV05UMD.MAP', name: 'Operation: Escape Velocity', briefing: '' },
        { scenario: 'SOV06LMD.MAP', name: 'Operation: To The Moon', briefing: '' },
        { scenario: 'SOV07TMD.MAP', name: 'Operation: Head Games', briefing: '' },
      ],
    },
  ];
}


export function getFilteredLobbies(): RoomSummary[] {
  const f = state.lobbyFilter;
  const q = f.search.trim().toLowerCase();
  return getDisplayLobbies().filter((r) => {
    if (f.category === 'open' && r.status !== 'open') return false;
    if (f.category === 'watch' && r.status !== 'watch') return false;
    if (f.category === 'running' && r.status !== 'running') return false;
    if (f.category === 'ranked' && !r.ranked) return false;
    if (f.hideFull && r.status === 'open' && r.users >= r.maxUsers) return false;
    if (f.hideLocked && r.locked) return false;
    if (q) {
      const m = (r.rawMapName || mapText(r.mapId).name).toLowerCase();
      const rName = localizeRoomTitle(r.name, r.nameZh, r.nameDe).toLowerCase();
      if (!rName.includes(q) && !m.includes(q) && !r.host.toLowerCase().includes(q) && !r.format.toLowerCase().includes(q)) {
        return false;
      }
    }
    return true;
  });
}
