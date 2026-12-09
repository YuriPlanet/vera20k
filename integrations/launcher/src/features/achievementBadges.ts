import { pickLang, type UiLang } from '../i18n/translations';
import type { CampaignMedalsMap } from './campaignMeta';

export type AchievementCategory =
  | 'all'
  | 'skirmish'
  | 'campaign'
  | 'maps'
  | 'multiplayer'
  | 'archive';

export type AchievementTier = 'bronze' | 'silver' | 'gold' | 'obsidian';

export type AchievementActionTarget =
  | 'skirmish'
  | 'campaign'
  | 'maps_local'
  | 'maps_online'
  | 'multiplayer'
  | 'replays';

export interface MapMasteryRecord {
  key: string;
  displayName: string;
  aliases: string[];
  wins: number;
  brutalWins: number;
  fastWins: number;
  bestWinSec: number | null;
  lastWonAt: number;
}

export interface AchievementRecord {
  version: 1;
  skirmishWins: number;
  skirmishBrutalWins: number;
  skirmishOutnumberedWins: number;
  skirmishNoSwWins: number;
  fastWins: number;
  marathonWins: number;
  campaignWins: number;
  replaysWatched: number;
  rmgMapsGenerated: number;
  onlineMapsDownloaded: number;
  mapMastery: Record<string, MapMasteryRecord>;
  /** Local (non-account-scoped) sticky unlock timestamps. */
  unlockedAt: Record<string, number>;
  /** Online achievement sticky unlock timestamps scoped by `${lobbyUrl}::${nickname.toLowerCase()}`. */
  onlineUnlockedByAccount: Record<string, Record<string, number>>;
  pinnedIds: string[];
}

export interface AchievementEvalContext {
  campaignMedals: CampaignMedalsMap;
  favoriteMapCount: number;
  rmgHistoryCount: number;
  onlineWins: number;
  onlineOs: number | null;
  /** Canonical `${lobbyUrl}::${nickname.toLowerCase()}` when signed in as a live non-guest account, else null. */
  onlineAccountKey: string | null;
  /** True only when live VERA Online profile data (non-guest) is authoritative. */
  allowPersistOnline: boolean;
}

export interface AchievementDef {
  id: string;
  category: Exclude<AchievementCategory, 'all'>;
  tier: AchievementTier;
  target: number;
  /** Optional formatting style for progress readout. */
  valueFormat?: 'int' | 'os';
  actionTarget: AchievementActionTarget;
  nameEn: string;
  nameZh: string;
  nameDe: string;
  nameTh: string;
  nameVi: string;
  descEn: string;
  descZh: string;
  descDe: string;
  descTh: string;
  descVi: string;
  measure: (record: AchievementRecord, ctx: AchievementEvalContext) => number;
}

export interface EvaluatedAchievement {
  def: AchievementDef;
  current: number;
  target: number;
  progressPct: number;
  unlocked: boolean;
  unlockedAt: number | null;
  pinned: boolean;
}

export interface AchievementSummary {
  total: number;
  unlocked: number;
  pct: number;
  byTier: Record<AchievementTier, { unlocked: number; total: number }>;
  byCategory: Record<Exclude<AchievementCategory, 'all'>, { unlocked: number; total: number }>;
  masteredMapsCount: number;
  brutalMapsCount: number;
  alliedCampaignClears: number;
  sovietCampaignClears: number;
  campaignBrutalCount: number;
}

export interface SkirmishWinEvent {
  mapPath?: string;
  mapName?: string;
  durationSeconds?: number;
  enemyAiCount?: number;
  enemyBrutalCount?: number;
  superweapons?: boolean;
  nowMs?: number;
}

export interface CampaignWinEvent {
  durationSeconds?: number;
  nowMs?: number;
}

export const ACHIEVEMENTS_STORAGE_KEY = 'vera20k.achievements.v1';
export const MAX_PINNED_BADGES = 3;
export const PROFILE_SHOWCASE_BADGE_COUNT = 6;
export const FAST_WIN_MAX_SEC = 360;
export const MARATHON_WIN_MIN_SEC = 1800;

export const ALLIED_RETAIL_SCENARIOS = [
  'ALL01UMD',
  'ALL02UMD',
  'ALL03UMD',
  'ALL04DMD',
  'ALL05UMD',
  'ALL06UMD',
  'ALL07SMD',
] as const;

export const SOVIET_RETAIL_SCENARIOS = [
  'SOV01UMD',
  'SOV02SMD',
  'SOV03UMD',
  'SOV04DMD',
  'SOV05UMD',
  'SOV06LMD',
  'SOV07TMD',
] as const;

export const TOTAL_RETAIL_CAMPAIGN_MISSIONS =
  ALLIED_RETAIL_SCENARIOS.length + SOVIET_RETAIL_SCENARIOS.length;

const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function clampNonNegInt(raw: unknown): number {
  if (typeof raw !== 'number' || !Number.isFinite(raw)) return 0;
  return Math.max(0, Math.floor(raw));
}

function clampPositiveSec(raw: unknown): number | null {
  if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) return null;
  const rounded = Math.round(raw);
  return rounded > 0 ? rounded : null;
}

function cleanNormalizedKey(rawLower: string): string {
  if (!rawLower || FORBIDDEN_KEYS.has(rawLower)) return '';
  const cleaned = rawLower
    .replace(/[\\/_-]+/g, ' ')
    .replace(/[^a-z0-9\u4e00-\u9fff\u0e00-\u0e7f\u00c0-\u024f\u1e00-\u1eff ]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  if (!cleaned || FORBIDDEN_KEYS.has(cleaned)) return '';
  return cleaned;
}

/**
 * Normalizes a filesystem map path or filename (`C:\RA2\Maps\Heck_Freezes_Over.yrm`)
 * by extracting the basename and stripping map extensions before cleaning.
 */
export function normalizeMapPathKey(raw: string | null | undefined): string {
  if (!raw) return '';
  const trimmed = String(raw).trim();
  if (!trimmed) return '';
  const lastSegment = trimmed.split(/[\\/]/).pop() || trimmed;
  const noExt = lastSegment.replace(/\.(yrm|map|mpr|mmx)$/i, '');
  return cleanNormalizedKey(noExt.toLowerCase());
}

/**
 * Normalizes a human-readable map display name (`Heck Freezes Over (4/8)`)
 * without discarding text before `/` separators.
 */
export function normalizeMapNameKey(raw: string | null | undefined): string {
  if (!raw) return '';
  const trimmed = String(raw).trim();
  if (!trimmed) return '';
  const noExt = trimmed.replace(/\.(yrm|map|mpr|mmx)$/i, '');
  return cleanNormalizedKey(noExt.toLowerCase());
}

/**
 * Produces a canonical lowercase key for map mastery matching across
 * local file paths (`C:\...\heck.yrm`), online catalog filenames (`heck.yrm`),
 * and human-readable display names (`Heck Freezes Over (4/8)`).
 */
export function normalizeMapMasteryKey(raw: string | null | undefined): string {
  if (!raw) return '';
  const trimmed = String(raw).trim();
  if (!trimmed) return '';
  const looksLikePath =
    /^[a-zA-Z]:[\\/]/.test(trimmed) ||
    trimmed.startsWith('/') ||
    trimmed.includes('\\') ||
    /\.(yrm|map|mpr|mmx)$/i.test(trimmed);
  return looksLikePath ? normalizeMapPathKey(trimmed) : normalizeMapNameKey(trimmed);
}

export function createEmptyAchievementRecord(): AchievementRecord {
  return {
    version: 1,
    skirmishWins: 0,
    skirmishBrutalWins: 0,
    skirmishOutnumberedWins: 0,
    skirmishNoSwWins: 0,
    fastWins: 0,
    marathonWins: 0,
    campaignWins: 0,
    replaysWatched: 0,
    rmgMapsGenerated: 0,
    onlineMapsDownloaded: 0,
    mapMastery: {},
    unlockedAt: {},
    onlineUnlockedByAccount: {},
    pinnedIds: [],
  };
}

function normalizeCampaignScenarioStem(raw: string): string {
  const leaf = raw.trim().split(/[\\/]/).pop() || raw.trim();
  return leaf.toUpperCase().replace(/\.(MAP|YRM|MPR|MMX)$/i, '');
}

export function lookupCampaignScenarioMedal(
  medals: CampaignMedalsMap,
  scenarioStem: string
): 0 | 1 | 2 | undefined {
  const target = normalizeCampaignScenarioStem(scenarioStem);
  let best: 0 | 1 | 2 | undefined;
  for (const [rawKey, diff] of Object.entries(medals)) {
    if (normalizeCampaignScenarioStem(rawKey) !== target) continue;
    if (best === undefined || diff > best) best = diff;
  }
  return best;
}

function countCampaignClears(medals: CampaignMedalsMap, scenarios: readonly string[]): number {
  let count = 0;
  const keySet = new Set(Object.keys(medals).map(normalizeCampaignScenarioStem));
  for (const sc of scenarios) {
    if (keySet.has(sc)) count += 1;
  }
  return count;
}

function countCampaignTotalMedals(medals: CampaignMedalsMap): number {
  return Object.keys(medals).length;
}

function countCampaignBrutalMedals(medals: CampaignMedalsMap): number {
  return Object.values(medals).filter((d) => d === 2).length;
}

function countUniqueMasteredMaps(record: AchievementRecord): number {
  return Object.values(record.mapMastery).filter((m) => m.wins > 0).length;
}

function maxSingleMapWins(record: AchievementRecord): number {
  let best = 0;
  for (const m of Object.values(record.mapMastery)) {
    if (m.wins > best) best = m.wins;
  }
  return best;
}

function countBrutalMasteredMaps(record: AchievementRecord): number {
  return Object.values(record.mapMastery).filter((m) => m.brutalWins > 0).length;
}

export const ACHIEVEMENT_DEFS: readonly AchievementDef[] = [
  // ── SKIRMISH (6) ────────────────────────────────────────────────────────
  {
    id: 'first_blood',
    category: 'skirmish',
    tier: 'bronze',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'First Deployment',
    nameZh: '首次凯旋',
    nameDe: 'Erster Einsatz',
    nameTh: 'ชัยชนะแรกในสนามรบ',
    nameVi: 'Chiến Công Đầu Tiên',
    descEn: 'Win your first offline Skirmish match.',
    descZh: '赢得你的首场单机遭遇战胜利。',
    descDe: 'Gewinne dein erstes Offline-Gefecht.',
    descTh: 'คว้าชัยชนะศึกประลองออฟไลน์ครั้งแรกของคุณ',
    descVi: 'Giành chiến thắng trận Giao tranh ngoại tuyến đầu tiên.',
    measure: (r) => r.skirmishWins,
  },
  {
    id: 'skirmish_veteran',
    category: 'skirmish',
    tier: 'silver',
    target: 10,
    actionTarget: 'skirmish',
    nameEn: 'Battlefield Veteran',
    nameZh: '百战老兵',
    nameDe: 'Schlachtfeld-Veteran',
    nameTh: 'ทหารผ่านศึกสนามรบ',
    nameVi: 'Cựu Binh Chiến Trường',
    descEn: 'Win 10 offline Skirmish matches.',
    descZh: '累计赢得 10 场单机遭遇战胜利。',
    descDe: 'Gewinne 10 Offline-Gefechte.',
    descTh: 'ชนะศึกประลองออฟไลน์ครบ 10 ครั้ง',
    descVi: 'Giành chiến thắng 10 trận Giao tranh ngoại tuyến.',
    measure: (r) => r.skirmishWins,
  },
  {
    id: 'brutal_slayer',
    category: 'skirmish',
    tier: 'gold',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'Iron Will',
    nameZh: '钢铁意志',
    nameDe: 'Eiserner Wille',
    nameTh: 'เจตจำนงเหล็กกล้า',
    nameVi: 'Ý Chí Sắt Đá',
    descEn: 'Defeat a Brutal AI opponent in Skirmish.',
    descZh: '在单机遭遇战中击败冷酷级 AI 对手。',
    descDe: 'Besiege eine brutale KI in einem Gefecht.',
    descTh: 'เอาชนะศัตรู AI ระดับโหดเหี้ยมในศึกประลอง',
    descVi: 'Đánh bại đối thủ AI Tàn khốc trong Giao tranh.',
    measure: (r) => r.skirmishBrutalWins,
  },
  {
    id: 'blitzkrieg',
    category: 'skirmish',
    tier: 'gold',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'Chrono Blitz',
    nameZh: '闪电突袭',
    nameDe: 'Chrono-Blitz',
    nameTh: 'สายฟ้าแลบโครโน',
    nameVi: 'Đột Kích Thời Không',
    descEn: 'Win a match in 6 minutes or less.',
    descZh: '在 6 分钟或更短时间内赢得一场对局胜利。',
    descDe: 'Gewinne eine Partie in höchstens 6 Minuten.',
    descTh: 'คว้าชัยชนะในแมตช์ภายใน 6 นาทีหรือน้อยกว่า',
    descVi: 'Giành chiến thắng một trận đấu trong tối đa 6 phút.',
    measure: (r) => r.fastWins,
  },
  {
    id: 'outnumbered',
    category: 'skirmish',
    tier: 'obsidian',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'Against All Odds',
    nameZh: '以一敌众',
    nameDe: 'Gegen jede Übermacht',
    nameTh: 'ฝ่าวงล้อมข้าศึก',
    nameVi: 'Địch Đông Ta Ít',
    descEn: 'Win a Skirmish match against 3 or more enemy AI commanders.',
    descZh: '在一场单机遭遇战中击败至少 3 名敌方 AI 指挥官。',
    descDe: 'Gewinne ein Gefecht gegen 3 oder mehr feindliche KI-Kommandanten.',
    descTh: 'ชนะศึกประลองกับผู้บัญชาการ AI ฝ่ายตรงข้ามอย่างน้อย 3 คน',
    descVi: 'Thắng trận Giao tranh trước 3 chỉ huy AI đối địch trở lên.',
    measure: (r) => r.skirmishOutnumberedWins,
  },
  {
    id: 'pure_steel',
    category: 'skirmish',
    tier: 'silver',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'Conventional Warfare',
    nameZh: '常规战争',
    nameDe: 'Konventionelle Kriegsführung',
    nameTh: 'สงครามตามแบบ',
    nameVi: 'Chiến Tranh Quy Ước',
    descEn: 'Win a Skirmish match with Superweapons disabled.',
    descZh: '在禁用超级武器的条件下赢得一场单机遭遇战。',
    descDe: 'Gewinne ein Gefecht mit deaktivierten Superwaffen.',
    descTh: 'ชนะศึกประลองโดยปิดการใช้งานอาวุธมหาประลัย',
    descVi: 'Thắng trận Giao tranh khi tắt Siêu Vũ Khí.',
    measure: (r) => r.skirmishNoSwWins,
  },

  // ── CAMPAIGN (5) ────────────────────────────────────────────────────────
  {
    id: 'campaign_first',
    category: 'campaign',
    tier: 'bronze',
    target: 1,
    actionTarget: 'campaign',
    nameEn: 'Field Promotion',
    nameZh: '战场晋升',
    nameDe: 'Feldbeförderung',
    nameTh: 'เลื่อนยศกลางสมรภูมิ',
    nameVi: 'Thăng Chức Mặt Trận',
    descEn: 'Complete your first Campaign mission.',
    descZh: '完成你的首个战役任务并获得勋章。',
    descDe: 'Schließe deine erste Kampagnenmission ab.',
    descTh: 'ผ่านภารกิจแคมเปญแรกของคุณ',
    descVi: 'Hoàn thành nhiệm vụ Chiến dịch đầu tiên.',
    measure: (r, ctx) => Math.max(r.campaignWins, countCampaignTotalMedals(ctx.campaignMedals)),
  },
  {
    id: 'allied_liberator',
    category: 'campaign',
    tier: 'gold',
    target: 7,
    actionTarget: 'campaign',
    nameEn: 'Chrono Liberator',
    nameZh: '超时空解放者',
    nameDe: 'Chrono-Befreier',
    nameTh: 'ผู้ปลดปล่อยแห่งกาลเวลา',
    nameVi: 'Người Giải Phóng Thời Không',
    descEn: "Clear all 7 Allied Yuri's Revenge campaign missions.",
    descZh: '通关全部 7 关盟军《尤里的复仇》战役任务。',
    descDe: 'Schließe alle 7 alliierten Missionen von Yuris Rache ab.',
    descTh: "พิชิตภารกิจแคมเปญสัมพันธมิตรของ Yuri's Revenge ครบทั้ง 7 ด่าน",
    descVi: "Hoàn thành cả 7 màn Chiến dịch Đồng Minh của Yuri's Revenge.",
    measure: (_r, ctx) => countCampaignClears(ctx.campaignMedals, ALLIED_RETAIL_SCENARIOS),
  },
  {
    id: 'soviet_conqueror',
    category: 'campaign',
    tier: 'gold',
    target: 7,
    actionTarget: 'campaign',
    nameEn: 'Red Dawn',
    nameZh: '红色黎明',
    nameDe: 'Rote Dämmerung',
    nameTh: 'รุ่งอรุณสีชาด',
    nameVi: 'Bình Minh Đỏ',
    descEn: "Clear all 7 Soviet Yuri's Revenge campaign missions.",
    descZh: '通关全部 7 关苏军《尤里的复仇》战役任务。',
    descDe: 'Schließe alle 7 sowjetischen Missionen von Yuris Rache ab.',
    descTh: "พิชิตภารกิจแคมเปญโซเวียตของ Yuri's Revenge ครบทั้ง 7 ด่าน",
    descVi: "Hoàn thành cả 7 màn Chiến dịch Xô Viết của Yuri's Revenge.",
    measure: (_r, ctx) => countCampaignClears(ctx.campaignMedals, SOVIET_RETAIL_SCENARIOS),
  },
  {
    id: 'campaign_brutal_one',
    category: 'campaign',
    tier: 'silver',
    target: 1,
    actionTarget: 'campaign',
    nameEn: 'Command Authority',
    nameZh: '冷酷统帅',
    nameDe: 'Befehlsgewalt',
    nameTh: 'อำนาจสั่งการสูงสุด',
    nameVi: 'Uy Quyền Chỉ Huy',
    descEn: 'Clear any Campaign mission on Brutal difficulty.',
    descZh: '在冷酷难度下通关任意一个战役任务。',
    descDe: 'Schließe eine beliebige Kampagnenmission auf Brutal ab.',
    descTh: 'ผ่านภารกิจแคมเปญใดก็ได้ในระดับความยากโหดเหี้ยม',
    descVi: 'Hoàn thành bất kỳ màn Chiến dịch nào ở độ khó Tàn khốc.',
    measure: (_r, ctx) => countCampaignBrutalMedals(ctx.campaignMedals),
  },
  {
    id: 'campaign_brutal_five',
    category: 'campaign',
    tier: 'obsidian',
    target: 5,
    actionTarget: 'campaign',
    nameEn: 'Supreme Strategist',
    nameZh: '最高战略家',
    nameDe: 'Oberster Stratege',
    nameTh: 'ยอดนักยุทธศาสตร์',
    nameVi: 'Chiến Lược Gia Tối Cao',
    descEn: 'Earn 5 Gold Brutal medals across Campaign missions.',
    descZh: '在战役模式中累计获得 5 枚冷酷金色勋章。',
    descDe: 'Verdiene 5 goldene Brutal-Medaillen in Kampagnenmissionen.',
    descTh: 'สะสมเหรียญทองระดับโหดเหี้ยมครบ 5 เหรียญในโหมดแคมเปญ',
    descVi: 'Đạt 5 huy chương Vàng Tàn khốc trong chế độ Chiến dịch.',
    measure: (_r, ctx) => countCampaignBrutalMedals(ctx.campaignMedals),
  },

  // ── MAP MASTERY (5) ─────────────────────────────────────────────────────
  {
    id: 'cartographer_3',
    category: 'maps',
    tier: 'bronze',
    target: 3,
    actionTarget: 'maps_local',
    nameEn: 'Frontline Scout',
    nameZh: '前线侦察兵',
    nameDe: 'Frontaufklärer',
    nameTh: 'หน่วยลาดตระเวนแนวหน้า',
    nameVi: 'Trinh Sát Tiền Tuyến',
    descEn: 'Win matches on 3 distinct maps in your Collection.',
    descZh: '在 3 张不同的地图上赢得胜利。',
    descDe: 'Gewinne Partien auf 3 verschiedenen Karten.',
    descTh: 'คว้าชัยชนะบนแผนที่ที่แตกต่างกัน 3 แผนที่',
    descVi: 'Thắng trận trên 3 bản đồ khác nhau trong Bộ sưu tập.',
    measure: (r) => countUniqueMasteredMaps(r),
  },
  {
    id: 'cartographer_10',
    category: 'maps',
    tier: 'gold',
    target: 10,
    actionTarget: 'maps_local',
    nameEn: 'World Cartographer',
    nameZh: '世界制图师',
    nameDe: 'Weltkartograf',
    nameTh: 'นักทำแผนที่โลก',
    nameVi: 'Nhà Bản Đồ Thế Giới',
    descEn: 'Win matches on 10 distinct battlefields.',
    descZh: '在 10 张不同的战场上赢得胜利。',
    descDe: 'Gewinne Partien auf 10 verschiedenen Schlachtfeldern.',
    descTh: 'คว้าชัยชนะบนสมรภูมิที่แตกต่างกัน 10 แผนที่',
    descVi: 'Thắng trận trên 10 chiến trường khác nhau.',
    measure: (r) => countUniqueMasteredMaps(r),
  },
  {
    id: 'map_master',
    category: 'maps',
    tier: 'silver',
    target: 3,
    actionTarget: 'maps_local',
    nameEn: 'Sector Mastery',
    nameZh: '战区精通',
    nameDe: 'Sektor-Meisterschaft',
    nameTh: 'ผู้เชี่ยวชาญสมรภูมิ',
    nameVi: 'Tinh Thông Khu Vực',
    descEn: 'Achieve 3 victories on any single map.',
    descZh: '在同一张地图上累计赢得 3 场胜利。',
    descDe: 'Erziele 3 Siege auf einer einzigen Karte.',
    descTh: 'คว้าชัยชนะ 3 ครั้งบนแผนที่เดียวกัน',
    descVi: 'Đạt 3 chiến thắng trên cùng một bản đồ bất kỳ.',
    measure: (r) => maxSingleMapWins(r),
  },
  {
    id: 'brutal_mapper',
    category: 'maps',
    tier: 'obsidian',
    target: 3,
    actionTarget: 'maps_local',
    nameEn: 'Theater Dominator',
    nameZh: '战区霸主',
    nameDe: 'Kriegsschauplatz-Herrscher',
    nameTh: 'ผู้ครองสมรภูมิทุกภูมิภาค',
    nameVi: 'Thống Lĩnh Chiến Trường',
    descEn: 'Defeat Brutal AI on 3 different maps.',
    descZh: '在 3 张不同的地图上击败冷酷 AI。',
    descDe: 'Besiege eine brutale KI auf 3 verschiedenen Karten.',
    descTh: 'เอาชนะ AI ระดับโหดเหี้ยมบนแผนที่ที่ต่างกัน 3 แผนที่',
    descVi: 'Đánh bại AI Tàn khốc trên 3 bản đồ khác nhau.',
    measure: (r) => countBrutalMasteredMaps(r),
  },
  {
    id: 'map_collector',
    category: 'maps',
    tier: 'bronze',
    target: 5,
    actionTarget: 'maps_local',
    nameEn: 'Tactical Atlas',
    nameZh: '战术图集',
    nameDe: 'Taktischer Atlas',
    nameTh: 'สมุดแผนที่ยุทธวิธี',
    nameVi: 'Tập Bản Đồ Chiến Thuật',
    descEn: 'Star 5 favorite maps in your Collection.',
    descZh: '在地图库中星标收藏 5 张喜爱的地图。',
    descDe: 'Markiere 5 Lieblingskarten in deiner Sammlung.',
    descTh: 'ติดดาวแผนที่โปรดครบ 5 แผนที่ในคอลเลกชันของคุณ',
    descVi: 'Gắn sao yêu thích 5 bản đồ trong Bộ sưu tập.',
    measure: (_r, ctx) => ctx.favoriteMapCount,
  },

  // ── ONLINE / MULTIPLAYER (4) ────────────────────────────────────────────
  {
    id: 'online_debut',
    category: 'multiplayer',
    tier: 'bronze',
    target: 1,
    actionTarget: 'multiplayer',
    nameEn: 'Orbital Uplink',
    nameZh: '轨道联机首胜',
    nameDe: 'Orbitaler Erstkontakt',
    nameTh: 'ชัยชนะออนไลน์แรก',
    nameVi: 'Kết Nối Quỹ Đạo',
    descEn: 'Claim your first ranked victory on VERA 20 000 Online.',
    descZh: '在 VERA 20 000 Online 排位对战中赢得首胜。',
    descDe: 'Erziele deinen ersten gewerteten Sieg auf VERA 20 000 Online.',
    descTh: 'คว้าชัยชนะจัดอันดับครั้งแรกบน VERA 20 000 Online',
    descVi: 'Giành chiến thắng xếp hạng đầu tiên trên VERA 20 000 Online.',
    measure: (_r, ctx) => ctx.onlineWins,
  },
  {
    id: 'online_veteran',
    category: 'multiplayer',
    tier: 'silver',
    target: 10,
    actionTarget: 'multiplayer',
    nameEn: 'Ladder Contender',
    nameZh: '天梯劲旅',
    nameDe: 'Ranglisten-Kämpfer',
    nameTh: 'ผู้ท้าชิงตารางอันดับ',
    nameVi: 'Đấu Sĩ Leo Hạng',
    descEn: 'Earn 10 ranked victories on VERA 20 000 Online.',
    descZh: '在 VERA 20 000 Online 累计赢得 10 场排位胜利。',
    descDe: 'Erziele 10 gewertete Siege auf VERA 20 000 Online.',
    descTh: 'คว้าชัยชนะจัดอันดับครบ 10 ครั้งบน VERA 20 000 Online',
    descVi: 'Đạt 10 chiến thắng xếp hạng trên VERA 20 000 Online.',
    measure: (_r, ctx) => ctx.onlineWins,
  },
  {
    id: 'officer_commission',
    category: 'multiplayer',
    tier: 'gold',
    target: 25,
    valueFormat: 'os',
    actionTarget: 'multiplayer',
    nameEn: "Officer's Commission",
    nameZh: '军官授衔',
    nameDe: 'Offizierspatent',
    nameTh: 'สัญญาบัตรนายทหาร',
    nameVi: 'Sắc Phong Sĩ Quan',
    descEn: 'Reach 25.0+ OpenSkill rating on the VERA 20 000 Online ladder.',
    descZh: '在 VERA 20 000 Online 天梯达到 25.0 及以上 OpenSkill 评分。',
    descDe: 'Erreiche eine OpenSkill-Wertung von mindestens 25,0 auf VERA 20 000 Online.',
    descTh: 'ทำคะแนน OpenSkill แตะ 25.0 ขึ้นไปบนตารางอันดับ VERA 20 000 Online',
    descVi: 'Đạt mức điểm OpenSkill từ 25.0 trở lên trên bảng xếp hạng VERA 20 000 Online.',
    measure: (_r, ctx) => (ctx.onlineOs != null && Number.isFinite(ctx.onlineOs) ? Math.max(0, ctx.onlineOs) : 0),
  },
  {
    id: 'high_command',
    category: 'multiplayer',
    tier: 'obsidian',
    target: 40,
    valueFormat: 'os',
    actionTarget: 'multiplayer',
    nameEn: 'High Command',
    nameZh: '最高司令部',
    nameDe: 'Oberkommando',
    nameTh: 'กองบัญชาการสูงสุด',
    nameVi: 'Bộ Tư Lệnh Tối Cao',
    descEn: 'Reach 40.0+ OpenSkill rating (General tier) on VERA 20 000 Online.',
    descZh: '在 VERA 20 000 Online 达到 40.0 及以上 OpenSkill 评分（将军段位）。',
    descDe: 'Erreiche 40,0+ OpenSkill-Wertung (Generalsrang) auf VERA 20 000 Online.',
    descTh: 'ทำคะแนน OpenSkill แตะ 40.0 ขึ้นไป (ระดับนายพล) บน VERA 20 000 Online',
    descVi: 'Đạt 40.0+ điểm OpenSkill (bậc Tướng) trên VERA 20 000 Online.',
    measure: (_r, ctx) => (ctx.onlineOs != null && Number.isFinite(ctx.onlineOs) ? Math.max(0, ctx.onlineOs) : 0),
  },

  // ── COMMANDER & VAULT (4) ───────────────────────────────────────────────
  {
    id: 'war_correspondent',
    category: 'archive',
    tier: 'bronze',
    target: 1,
    actionTarget: 'replays',
    nameEn: 'War Archivist',
    nameZh: '战史观察员',
    nameDe: 'Kriegsarchivar',
    nameTh: 'นักจดหมายเหตุสงคราม',
    nameVi: 'Nhà Lưu Trữ Chiến Sự',
    descEn: 'Watch a match replay in Observer mode.',
    descZh: '在观战模式下观看一场对局录像。',
    descDe: 'Sieh dir ein Match-Replay im Zuschauermodus an.',
    descTh: 'รับชมรีเพลย์การแข่งขันในโหมดผู้สังเกตการณ์',
    descVi: 'Xem lại một bản phát lại trận đấu ở chế độ Quan sát.',
    measure: (r) => r.replaysWatched,
  },
  {
    id: 'world_forge',
    category: 'archive',
    tier: 'bronze',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'World Forge',
    nameZh: '随机战场锻造师',
    nameDe: 'Weltenschmied',
    nameTh: 'ช่างหลอมสมรภูมิ',
    nameVi: 'Kiến Tạo Chiến Trường',
    descEn: 'Generate a battlefield with the Random Map Generator.',
    descZh: '使用随机地图生成器创建一张全新战场。',
    descDe: 'Erzeuge ein Schlachtfeld mit dem Zufallskarten-Generator.',
    descTh: 'สร้างสมรภูมิใหม่ด้วยเครื่องมือสุ่มแผนที่ (RMG)',
    descVi: 'Tạo một bản đồ mới bằng Trình tạo bản đồ ngẫu nhiên.',
    measure: (r, ctx) => Math.max(r.rmgMapsGenerated, ctx.rmgHistoryCount),
  },
  {
    id: 'supply_drop',
    category: 'archive',
    tier: 'bronze',
    target: 1,
    actionTarget: 'maps_online',
    nameEn: 'Orbital Supply',
    nameZh: '轨道空投补给',
    nameDe: 'Orbitaler Nachschub',
    nameTh: 'เสบียงจากวงโคจร',
    nameVi: 'Tiếp Tế Quỹ Đạo',
    descEn: 'Download a verified map from the Online Map Library.',
    descZh: '从在线地图库下载一张经过校验的地图。',
    descDe: 'Lade eine verifizierte Karte aus der Online-Kartenbibliothek herunter.',
    descTh: 'ดาวน์โหลดแผนที่ที่ตรวจสอบแล้วจากคลังแผนที่ออนไลน์',
    descVi: 'Tải xuống một bản đồ đã xác thực từ Thư viện Bản đồ Trực tuyến.',
    measure: (r) => r.onlineMapsDownloaded,
  },
  {
    id: 'marathon_commander',
    category: 'archive',
    tier: 'gold',
    target: 1,
    actionTarget: 'skirmish',
    nameEn: 'War of Attrition',
    nameZh: '持久消耗战',
    nameDe: 'Abnutzungskrieg',
    nameTh: 'สงครามยืดเยื้อ',
    nameVi: 'Cuộc Chiến Tiêu Hao',
    descEn: 'Win a match lasting 30 minutes or longer.',
    descZh: '赢得一场持续 30 分钟及以上的持久战。',
    descDe: 'Gewinne eine Partie, die mindestens 30 Minuten dauert.',
    descTh: 'คว้าชัยชนะในแมตช์ที่ยาวนานตั้งแต่ 30 นาทีขึ้นไป',
    descVi: 'Thắng một trận đấu kéo dài từ 30 phút trở lên.',
    measure: (r) => r.marathonWins,
  },
];

const VALID_BADGE_IDS = new Set(ACHIEVEMENT_DEFS.map((d) => d.id));
const MULTIPLAYER_BADGE_IDS = new Set(
  ACHIEVEMENT_DEFS.filter((d) => d.category === 'multiplayer').map((d) => d.id)
);

export function getAchievementDef(id: string): AchievementDef | undefined {
  return ACHIEVEMENT_DEFS.find((d) => d.id === id);
}

export function achievementName(def: AchievementDef, lang: UiLang): string {
  return pickLang(lang, def.nameEn, def.nameZh, def.nameDe, def.nameTh, def.nameVi);
}

export function achievementDesc(def: AchievementDef, lang: UiLang): string {
  return pickLang(lang, def.descEn, def.descZh, def.descDe, def.descTh, def.descVi);
}

export function achievementTierLabel(tier: AchievementTier, lang: UiLang): string {
  if (tier === 'obsidian') {
    return pickLang(lang, 'Obsidian', '黑曜石', 'Obsidian', 'ออบซิเดียน', 'Hắc Diện');
  }
  if (tier === 'gold') {
    return pickLang(lang, 'Gold', '黄金', 'Gold', 'ทอง', 'Vàng');
  }
  if (tier === 'silver') {
    return pickLang(lang, 'Silver', '白银', 'Silber', 'เงิน', 'Bạc');
  }
  return pickLang(lang, 'Bronze', '青铜', 'Bronze', 'ทองแดง', 'Đồng');
}

export function achievementCategoryLabel(cat: AchievementCategory, lang: UiLang): string {
  if (cat === 'skirmish') {
    return pickLang(lang, 'Skirmish', '遭遇战', 'Gefecht', 'ศึกประลอง', 'Giao tranh');
  }
  if (cat === 'campaign') {
    return pickLang(lang, 'Campaign', '战役', 'Kampagne', 'แคมเปญ', 'Chiến dịch');
  }
  if (cat === 'maps') {
    return pickLang(lang, 'Map Mastery', '地图精通', 'Karten-Meisterschaft', 'เชี่ยวชาญแผนที่', 'Tinh thông bản đồ');
  }
  if (cat === 'multiplayer') {
    return pickLang(lang, 'Online', '在线排位', 'Online', 'ออนไลน์', 'Trực tuyến');
  }
  if (cat === 'archive') {
    return pickLang(lang, 'Vault & Feats', '功勋典藏', 'Archiv & Taten', 'หอเกียรติยศ', 'Kỳ tích');
  }
  return pickLang(lang, 'All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả');
}

export function loadAchievementRecord(): AchievementRecord {
  const empty = createEmptyAchievementRecord();
  try {
    if (typeof window === 'undefined' || !window.localStorage) return empty;
    const raw = window.localStorage.getItem(ACHIEVEMENTS_STORAGE_KEY);
    if (!raw) return empty;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return empty;
    const src = parsed as Record<string, unknown>;

    const mapMastery: Record<string, MapMasteryRecord> = {};
    if (src.mapMastery && typeof src.mapMastery === 'object' && !Array.isArray(src.mapMastery)) {
      for (const [rawKey, rawVal] of Object.entries(src.mapMastery as Record<string, unknown>)) {
        const key = normalizeMapMasteryKey(rawKey);
        if (!key || !rawVal || typeof rawVal !== 'object' || Array.isArray(rawVal)) continue;
        const v = rawVal as Record<string, unknown>;
        const wins = clampNonNegInt(v.wins);
        if (wins <= 0) continue;
        const aliases = Array.isArray(v.aliases)
          ? Array.from(
              new Set(
                v.aliases
                  .map((a) => (typeof a === 'string' ? normalizeMapMasteryKey(a) : ''))
                  .filter(Boolean)
              )
            )
          : [];
        if (!aliases.includes(key)) aliases.unshift(key);
        const displayName =
          typeof v.displayName === 'string' && v.displayName.trim()
            ? v.displayName.trim().slice(0, 120)
            : rawKey;
        mapMastery[key] = {
          key,
          displayName,
          aliases,
          wins,
          brutalWins: Math.min(wins, clampNonNegInt(v.brutalWins)),
          fastWins: Math.min(wins, clampNonNegInt(v.fastWins)),
          bestWinSec: clampPositiveSec(v.bestWinSec),
          lastWonAt: clampNonNegInt(v.lastWonAt),
        };
      }
    }

    const unlockedAt: Record<string, number> = {};
    if (src.unlockedAt && typeof src.unlockedAt === 'object' && !Array.isArray(src.unlockedAt)) {
      for (const [id, ts] of Object.entries(src.unlockedAt as Record<string, unknown>)) {
        if (!VALID_BADGE_IDS.has(id) || MULTIPLAYER_BADGE_IDS.has(id)) continue;
        if (typeof ts === 'number' && Number.isFinite(ts) && ts > 0) {
          unlockedAt[id] = Math.floor(ts);
        }
      }
    }

    const onlineUnlockedByAccount: Record<string, Record<string, number>> = {};
    if (
      src.onlineUnlockedByAccount &&
      typeof src.onlineUnlockedByAccount === 'object' &&
      !Array.isArray(src.onlineUnlockedByAccount)
    ) {
      for (const [acctKey, rawMap] of Object.entries(
        src.onlineUnlockedByAccount as Record<string, unknown>
      )) {
        const cleanAcct = acctKey.trim();
        if (
          !cleanAcct ||
          FORBIDDEN_KEYS.has(cleanAcct) ||
          !rawMap ||
          typeof rawMap !== 'object' ||
          Array.isArray(rawMap)
        ) {
          continue;
        }
        const acctUnlocked: Record<string, number> = {};
        for (const [id, ts] of Object.entries(rawMap as Record<string, unknown>)) {
          if (!MULTIPLAYER_BADGE_IDS.has(id)) continue;
          if (typeof ts === 'number' && Number.isFinite(ts) && ts > 0) {
            acctUnlocked[id] = Math.floor(ts);
          }
        }
        if (Object.keys(acctUnlocked).length > 0) {
          onlineUnlockedByAccount[cleanAcct] = acctUnlocked;
        }
      }
    }

    const pinnedIds: string[] = [];
    if (Array.isArray(src.pinnedIds)) {
      for (const id of src.pinnedIds) {
        if (
          typeof id === 'string' &&
          VALID_BADGE_IDS.has(id) &&
          !pinnedIds.includes(id) &&
          pinnedIds.length < MAX_PINNED_BADGES
        ) {
          pinnedIds.push(id);
        }
      }
    }

    return {
      version: 1,
      skirmishWins: clampNonNegInt(src.skirmishWins),
      skirmishBrutalWins: clampNonNegInt(src.skirmishBrutalWins),
      skirmishOutnumberedWins: clampNonNegInt(src.skirmishOutnumberedWins),
      skirmishNoSwWins: clampNonNegInt(src.skirmishNoSwWins),
      fastWins: clampNonNegInt(src.fastWins),
      marathonWins: clampNonNegInt(src.marathonWins),
      campaignWins: clampNonNegInt(src.campaignWins),
      replaysWatched: clampNonNegInt(src.replaysWatched),
      rmgMapsGenerated: clampNonNegInt(src.rmgMapsGenerated),
      onlineMapsDownloaded: clampNonNegInt(src.onlineMapsDownloaded),
      mapMastery,
      unlockedAt,
      onlineUnlockedByAccount,
      pinnedIds,
    };
  } catch {
    return empty;
  }
}

export function saveAchievementRecord(record: AchievementRecord): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return;
    window.localStorage.setItem(ACHIEVEMENTS_STORAGE_KEY, JSON.stringify(record));
  } catch {
    // ignore storage quota/restriction errors
  }
}

export function evaluateAchievements(
  record: AchievementRecord,
  ctx: AchievementEvalContext
): EvaluatedAchievement[] {
  const pinnedSet = new Set(record.pinnedIds);
  const acctKey = ctx.onlineAccountKey && !FORBIDDEN_KEYS.has(ctx.onlineAccountKey)
    ? ctx.onlineAccountKey
    : null;
  const acctOnlineMap =
    acctKey &&
    record.onlineUnlockedByAccount &&
    Object.prototype.hasOwnProperty.call(record.onlineUnlockedByAccount, acctKey)
      ? record.onlineUnlockedByAccount[acctKey]
      : null;

  return ACHIEVEMENT_DEFS.map((def) => {
    const rawCurrent = Math.max(0, def.measure(record, ctx));
    const isMp = def.category === 'multiplayer';
    const persistedTs = isMp
      ? acctOnlineMap &&
        Object.prototype.hasOwnProperty.call(acctOnlineMap, def.id) &&
        acctOnlineMap[def.id] > 0
        ? acctOnlineMap[def.id]
        : null
      : Object.prototype.hasOwnProperty.call(record.unlockedAt, def.id) &&
          record.unlockedAt[def.id] > 0
        ? record.unlockedAt[def.id]
        : null;
    const metNow = rawCurrent >= def.target;
    const unlocked = metNow || persistedTs !== null;
    const clamped = unlocked ? Math.max(def.target, rawCurrent) : Math.min(def.target, rawCurrent);
    const progressPct = unlocked
      ? 100
      : Math.max(0, Math.min(99, Math.round((clamped / Math.max(1, def.target)) * 100)));
    return {
      def,
      current: def.valueFormat === 'os' ? Number(rawCurrent.toFixed(1)) : Math.floor(rawCurrent),
      target: def.target,
      progressPct,
      unlocked,
      unlockedAt: persistedTs,
      pinned: unlocked && pinnedSet.has(def.id),
    };
  });
}

export function summarizeAchievements(
  evaluated: readonly EvaluatedAchievement[],
  record: AchievementRecord,
  campaignMedals: CampaignMedalsMap
): AchievementSummary {
  const byTier: Record<AchievementTier, { unlocked: number; total: number }> = {
    bronze: { unlocked: 0, total: 0 },
    silver: { unlocked: 0, total: 0 },
    gold: { unlocked: 0, total: 0 },
    obsidian: { unlocked: 0, total: 0 },
  };
  const byCategory: Record<Exclude<AchievementCategory, 'all'>, { unlocked: number; total: number }> = {
    skirmish: { unlocked: 0, total: 0 },
    campaign: { unlocked: 0, total: 0 },
    maps: { unlocked: 0, total: 0 },
    multiplayer: { unlocked: 0, total: 0 },
    archive: { unlocked: 0, total: 0 },
  };

  let unlocked = 0;
  for (const item of evaluated) {
    byTier[item.def.tier].total += 1;
    byCategory[item.def.category].total += 1;
    if (item.unlocked) {
      unlocked += 1;
      byTier[item.def.tier].unlocked += 1;
      byCategory[item.def.category].unlocked += 1;
    }
  }
  const total = evaluated.length;
  return {
    total,
    unlocked,
    pct: total > 0 ? Math.round((unlocked / total) * 100) : 0,
    byTier,
    byCategory,
    masteredMapsCount: countUniqueMasteredMaps(record),
    brutalMapsCount: countBrutalMasteredMaps(record),
    alliedCampaignClears: countCampaignClears(campaignMedals, ALLIED_RETAIL_SCENARIOS),
    sovietCampaignClears: countCampaignClears(campaignMedals, SOVIET_RETAIL_SCENARIOS),
    campaignBrutalCount: countCampaignBrutalMedals(campaignMedals),
  };
}

const ACHIEVEMENT_TIER_WEIGHT: Record<AchievementTier, number> = {
  obsidian: 4,
  gold: 3,
  silver: 2,
  bronze: 1,
};

const DEFAULT_PROFILE_SHOWCASE_ORDER: readonly string[] = [
  'first_blood',
  'campaign_first',
  'cartographer_3',
  'brutal_slayer',
  'allied_liberator',
  'soviet_conqueror',
  'map_master',
  'world_forge',
  'war_correspondent',
  'blitzkrieg',
];

/**
 * Selects up to `limit` badges for the Commander Profile Accomplishments ribbon:
 * 1. User-pinned unlocked badges (in pin order)
 * 2. Other unlocked badges (highest tier first, preferring non-multiplayer on ties, then newest unlock)
 * 3. Closest-to-unlock non-multiplayer badges with partial progress (> 0%)
 * 4. Curated single-player & mastery milestone goals so offline/new players see clear accomplishments
 * 5. Any remaining badges as a final fallback
 */
export function selectProfileShowcaseBadges(
  evaluated: readonly EvaluatedAchievement[],
  pinnedIds: readonly string[],
  limit = PROFILE_SHOWCASE_BADGE_COUNT
): EvaluatedAchievement[] {
  const maxItems = Math.max(0, Math.min(limit, evaluated.length));
  if (maxItems === 0) return [];

  const byId = new Map<string, EvaluatedAchievement>();
  const indexById = new Map<string, number>();
  evaluated.forEach((item, idx) => {
    byId.set(item.def.id, item);
    indexById.set(item.def.id, idx);
  });

  const picked: EvaluatedAchievement[] = [];
  const pickedIds = new Set<string>();
  const add = (item: EvaluatedAchievement | undefined): void => {
    if (!item || picked.length >= maxItems || pickedIds.has(item.def.id)) return;
    picked.push(item);
    pickedIds.add(item.def.id);
  };

  for (const id of pinnedIds) {
    const item = byId.get(id);
    if (item?.unlocked) add(item);
  }

  if (picked.length < maxItems) {
    const otherUnlocked = evaluated
      .filter((item) => item.unlocked && !pickedIds.has(item.def.id))
      .sort((a, b) => {
        const tierDiff = ACHIEVEMENT_TIER_WEIGHT[b.def.tier] - ACHIEVEMENT_TIER_WEIGHT[a.def.tier];
        if (tierDiff !== 0) return tierDiff;
        const aNonMp = a.def.category !== 'multiplayer' ? 1 : 0;
        const bNonMp = b.def.category !== 'multiplayer' ? 1 : 0;
        if (bNonMp !== aNonMp) return bNonMp - aNonMp;
        const tsDiff = (b.unlockedAt ?? 0) - (a.unlockedAt ?? 0);
        if (tsDiff !== 0) return tsDiff;
        return (indexById.get(a.def.id) ?? 0) - (indexById.get(b.def.id) ?? 0);
      });
    for (const item of otherUnlocked) add(item);
  }

  if (picked.length < maxItems) {
    const nonMpInProgress = evaluated
      .filter(
        (item) =>
          !item.unlocked &&
          item.def.category !== 'multiplayer' &&
          item.progressPct > 0 &&
          !pickedIds.has(item.def.id)
      )
      .sort((a, b) => {
        if (b.progressPct !== a.progressPct) return b.progressPct - a.progressPct;
        return (indexById.get(a.def.id) ?? 0) - (indexById.get(b.def.id) ?? 0);
      });
    for (const item of nonMpInProgress) add(item);
  }

  if (picked.length < maxItems) {
    for (const id of DEFAULT_PROFILE_SHOWCASE_ORDER) {
      add(byId.get(id));
    }
  }

  if (picked.length < maxItems) {
    for (const item of evaluated) add(item);
  }

  return picked;
}

/**
 * Persists sticky `unlockedAt` timestamps for newly earned achievements and
 * returns the updated record + list of newly unlocked badges.
 *
 * Online-category unlocks are ONLY persisted when `ctx.allowPersistOnline` is
 * true AND `ctx.onlineAccountKey` is present, scoped per account so switching
 * accounts or signing out never leaks another account's online achievements.
 */
export function syncAchievementUnlocks(
  record: AchievementRecord,
  ctx: AchievementEvalContext,
  nowMs: number = Date.now(),
  opts: { persist?: boolean } = {}
): { record: AchievementRecord; newlyUnlocked: EvaluatedAchievement[]; changed: boolean } {
  const evaluated = evaluateAchievements(record, ctx);
  let nextUnlockedAt: Record<string, number> | null = null;
  let nextOnlineByAccount: Record<string, Record<string, number>> | null = null;
  const newlyUnlocked: EvaluatedAchievement[] = [];
  const acctKey =
    ctx.allowPersistOnline && ctx.onlineAccountKey && !FORBIDDEN_KEYS.has(ctx.onlineAccountKey)
      ? ctx.onlineAccountKey
      : null;

  for (const item of evaluated) {
    if (!item.unlocked) continue;
    if (item.unlockedAt !== null) continue;
    const ts = Math.floor(nowMs);
    if (item.def.category === 'multiplayer') {
      if (!acctKey) continue;
      if (!nextOnlineByAccount) {
        nextOnlineByAccount = { ...(record.onlineUnlockedByAccount || {}) };
      }
      const prevAcct = nextOnlineByAccount[acctKey] || {};
      nextOnlineByAccount[acctKey] = { ...prevAcct, [item.def.id]: ts };
      newlyUnlocked.push({ ...item, unlockedAt: ts });
      continue;
    }
    if (!nextUnlockedAt) nextUnlockedAt = { ...record.unlockedAt };
    nextUnlockedAt[item.def.id] = ts;
    newlyUnlocked.push({ ...item, unlockedAt: ts });
  }

  if (!nextUnlockedAt && !nextOnlineByAccount) {
    return { record, newlyUnlocked: [], changed: false };
  }

  const nextRecord: AchievementRecord = {
    ...record,
    unlockedAt: nextUnlockedAt || record.unlockedAt,
    onlineUnlockedByAccount: nextOnlineByAccount || record.onlineUnlockedByAccount || {},
  };
  if (opts.persist !== false) {
    saveAchievementRecord(nextRecord);
  }
  return { record: nextRecord, newlyUnlocked, changed: true };
}

export function recordSkirmishVictory(
  record: AchievementRecord,
  ev: SkirmishWinEvent
): AchievementRecord {
  const now = Math.floor(ev.nowMs ?? Date.now());
  const durSec = clampPositiveSec(ev.durationSeconds);
  const isFast = durSec !== null && durSec <= FAST_WIN_MAX_SEC;
  const isMarathon = durSec !== null && durSec >= MARATHON_WIN_MIN_SEC;
  const beatBrutal = (ev.enemyBrutalCount ?? 0) > 0;
  const outnumbered = (ev.enemyAiCount ?? 0) >= 3;
  const noSw = ev.superweapons === false;

  const pathKey = normalizeMapPathKey(ev.mapPath);
  const nameKey = normalizeMapNameKey(ev.mapName);
  const canonicalKey = pathKey || nameKey;

  const nextMapMastery: Record<string, MapMasteryRecord> = { ...record.mapMastery };
  if (canonicalKey) {
    // Check if an existing entry already owns either key or alias
    let existingKey: string | null = Object.prototype.hasOwnProperty.call(nextMapMastery, canonicalKey)
      ? canonicalKey
      : null;
    if (!existingKey && nameKey && Object.prototype.hasOwnProperty.call(nextMapMastery, nameKey)) {
      existingKey = nameKey;
    }
    if (!existingKey) {
      for (const [k, m] of Object.entries(nextMapMastery)) {
        if ((pathKey && m.aliases.includes(pathKey)) || (nameKey && m.aliases.includes(nameKey))) {
          existingKey = k;
          break;
        }
      }
    }
    const targetKey = existingKey || canonicalKey;
    const prev = nextMapMastery[targetKey];
    const aliases = new Set<string>(prev?.aliases || []);
    aliases.add(targetKey);
    if (pathKey) aliases.add(pathKey);
    if (nameKey) aliases.add(nameKey);

    const bestWinSec =
      durSec !== null
        ? prev?.bestWinSec != null
          ? Math.min(prev.bestWinSec, durSec)
          : durSec
        : prev?.bestWinSec ?? null;

    nextMapMastery[targetKey] = {
      key: targetKey,
      displayName: (ev.mapName && ev.mapName.trim()) || prev?.displayName || targetKey,
      aliases: Array.from(aliases),
      wins: (prev?.wins ?? 0) + 1,
      brutalWins: (prev?.brutalWins ?? 0) + (beatBrutal ? 1 : 0),
      fastWins: (prev?.fastWins ?? 0) + (isFast ? 1 : 0),
      bestWinSec,
      lastWonAt: now,
    };
  }

  return {
    ...record,
    skirmishWins: record.skirmishWins + 1,
    skirmishBrutalWins: record.skirmishBrutalWins + (beatBrutal ? 1 : 0),
    skirmishOutnumberedWins: record.skirmishOutnumberedWins + (outnumbered ? 1 : 0),
    skirmishNoSwWins: record.skirmishNoSwWins + (noSw ? 1 : 0),
    fastWins: record.fastWins + (isFast ? 1 : 0),
    marathonWins: record.marathonWins + (isMarathon ? 1 : 0),
    mapMastery: nextMapMastery,
  };
}

export function recordCampaignVictory(
  record: AchievementRecord,
  ev: CampaignWinEvent
): AchievementRecord {
  const durSec = clampPositiveSec(ev.durationSeconds);
  const isFast = durSec !== null && durSec <= FAST_WIN_MAX_SEC;
  const isMarathon = durSec !== null && durSec >= MARATHON_WIN_MIN_SEC;
  return {
    ...record,
    campaignWins: record.campaignWins + 1,
    fastWins: record.fastWins + (isFast ? 1 : 0),
    marathonWins: record.marathonWins + (isMarathon ? 1 : 0),
  };
}

export function recordOnlineVictory(
  record: AchievementRecord,
  ev: { durationSeconds?: number }
): AchievementRecord {
  const durSec = clampPositiveSec(ev.durationSeconds);
  const isFast = durSec !== null && durSec <= FAST_WIN_MAX_SEC;
  const isMarathon = durSec !== null && durSec >= MARATHON_WIN_MIN_SEC;
  if (!isFast && !isMarathon) return record;
  return {
    ...record,
    fastWins: record.fastWins + (isFast ? 1 : 0),
    marathonWins: record.marathonWins + (isMarathon ? 1 : 0),
  };
}

export function recordLauncherAchievementAction(
  record: AchievementRecord,
  action: 'replay_watched' | 'rmg_generated' | 'online_map_downloaded'
): AchievementRecord {
  if (action === 'replay_watched') {
    return { ...record, replaysWatched: record.replaysWatched + 1 };
  }
  if (action === 'rmg_generated') {
    return { ...record, rmgMapsGenerated: record.rmgMapsGenerated + 1 };
  }
  return { ...record, onlineMapsDownloaded: record.onlineMapsDownloaded + 1 };
}

export function togglePinnedAchievement(
  record: AchievementRecord,
  badgeId: string,
  isUnlocked: boolean,
  unlockedIds?: ReadonlySet<string>,
  opts: { persist?: boolean } = {}
): { record: AchievementRecord; status: 'pinned' | 'unpinned' | 'locked' | 'full' } {
  if (!VALID_BADGE_IDS.has(badgeId)) return { record, status: 'locked' };
  const effectivePinned = unlockedIds
    ? record.pinnedIds.filter((id) => unlockedIds.has(id))
    : record.pinnedIds;
  const idx = effectivePinned.indexOf(badgeId);
  if (idx >= 0 || record.pinnedIds.includes(badgeId)) {
    const nextPinned = effectivePinned.filter((id) => id !== badgeId);
    const nextRecord = { ...record, pinnedIds: nextPinned };
    if (opts.persist !== false) saveAchievementRecord(nextRecord);
    return { record: nextRecord, status: 'unpinned' };
  }
  if (!isUnlocked) return { record, status: 'locked' };
  if (effectivePinned.length >= MAX_PINNED_BADGES) {
    return { record, status: 'full' };
  }
  const nextRecord = { ...record, pinnedIds: [...effectivePinned, badgeId] };
  if (opts.persist !== false) saveAchievementRecord(nextRecord);
  return { record: nextRecord, status: 'pinned' };
}

/**
 * Looks up Map Mastery for any map card using one or more candidate names/paths.
 */
export function lookupMapMastery(
  record: AchievementRecord,
  candidates: readonly (string | null | undefined)[]
): MapMasteryRecord | null {
  const keys = candidates.map((c) => normalizeMapMasteryKey(c)).filter(Boolean);
  if (keys.length === 0) return null;
  for (const k of keys) {
    if (Object.prototype.hasOwnProperty.call(record.mapMastery, k)) {
      const m = record.mapMastery[k];
      if (m && m.wins > 0) return m;
    }
  }
  const keySet = new Set(keys);
  for (const m of Object.values(record.mapMastery)) {
    if (m.wins <= 0) continue;
    if (m.aliases.some((a) => keySet.has(a))) return m;
  }
  return null;
}

export function formatMasteryDuration(secs: number | null): string {
  if (secs == null || !Number.isFinite(secs) || secs <= 0) return '—';
  const total = Math.round(secs);
  const mins = Math.floor(total / 60);
  const rem = total % 60;
  return mins > 0 ? `${mins}m ${String(rem).padStart(2, '0')}s` : `${rem}s`;
}

export function formatAchievementProgressText(item: EvaluatedAchievement): string {
  if (item.def.valueFormat === 'os') {
    const cur = item.unlocked ? Math.max(item.target, item.current) : item.current;
    return `${cur.toFixed(1)} / ${item.target.toFixed(1)} OS`;
  }
  const cur = item.unlocked ? item.target : Math.min(item.target, item.current);
  return `${cur} / ${item.target}`;
}

export function renderMapMasteryPipsHtml(
  mastery: MapMasteryRecord | null,
  lang: UiLang
): string {
  if (!mastery || mastery.wins <= 0) return '';
  const hasBrutal = mastery.brutalWins > 0;
  const hasMastery = mastery.wins >= 3;
  const hasFast = mastery.fastWins > 0;

  const parts: string[] = [
    pickLang(
      lang,
      `Map Mastery · ${mastery.wins} ${mastery.wins === 1 ? 'win' : 'wins'}`,
      `地图精通 · ${mastery.wins} 胜`,
      `Karten-Meisterschaft · ${mastery.wins} ${mastery.wins === 1 ? 'Sieg' : 'Siege'}`,
      `ความเชี่ยวชาญแผนที่ · ชนะ ${mastery.wins} ครั้ง`,
      `Tinh thông bản đồ · ${mastery.wins} thắng`
    ),
  ];
  if (hasBrutal) {
    parts.push(pickLang(lang, 'Brutal AI cleared', '已击败冷酷 AI', 'Brutale KI besiegt', 'พิชิต AI โหดเหี้ยมแล้ว', 'Đã thắng AI Tàn khốc'));
  }
  if (hasFast) {
    parts.push(pickLang(lang, 'Chrono Blitz (≤6m)', '闪电突袭 (≤6分钟)', 'Chrono-Blitz (≤6 Min.)', 'สายฟ้าแลบ (≤6 นาที)', 'Đột kích (≤6 phút)'));
  }
  if (mastery.bestWinSec != null) {
    parts.push(
      pickLang(
        lang,
        `Best: ${formatMasteryDuration(mastery.bestWinSec)}`,
        `最快：${formatMasteryDuration(mastery.bestWinSec)}`,
        `Bestzeit: ${formatMasteryDuration(mastery.bestWinSec)}`,
        `เร็วสุด: ${formatMasteryDuration(mastery.bestWinSec)}`,
        `Nhanh nhất: ${formatMasteryDuration(mastery.bestWinSec)}`
      )
    );
  }
  const title = parts.join(' · ');

  const toneClass = hasBrutal
    ? 'bg-[#362407]/92 border-[#fbbf24]/70 text-[#fde68a]'
    : hasMastery
      ? 'bg-[#102b4d]/92 border-[#6cc4ff]/70 text-[#c9e9ff]'
      : 'bg-[#08291b]/92 border-[#36e388]/60 text-[#72f5b1]';

  const leadIcon = hasBrutal || hasMastery ? '★' : '✓';
  const countChip = mastery.wins > 1 ? `×${mastery.wins}` : '';
  const blitzPip = hasFast ? `<span class="text-[#7dd3fc] ml-0.5" aria-hidden="true">⚡</span>` : '';

  return `<span data-map-mastery-pip class="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-[2px] border text-[10px] font-mono font-bold leading-none shadow-[0_2px_8px_rgba(0,0,0,0.65)] ${toneClass}" title="${esc(title)}"><span aria-hidden="true">${leadIcon}</span>${countChip ? `<span>${esc(countChip)}</span>` : ''}${blitzPip}</span>`;
}

// =========================================================================
// Metallic Orbital Glass Vector Achievement Medallions
// =========================================================================

let svgUidCounter = 0;

interface TierPalette {
  rimTop: string;
  rimMid: string;
  rimBot: string;
  plateTop: string;
  plateBot: string;
  glyph: string;
  glyphAccent: string;
  stroke: string;
}

const TIER_PALETTES: Record<AchievementTier, TierPalette> = {
  bronze: {
    rimTop: '#f3b784',
    rimMid: '#c9763c',
    rimBot: '#6b3414',
    plateTop: '#261812',
    plateBot: '#120b09',
    glyph: '#fed7aa',
    glyphAccent: '#fb923c',
    stroke: '#7c3c18',
  },
  silver: {
    rimTop: '#f1f7ff',
    rimMid: '#94b8df',
    rimBot: '#395578',
    plateTop: '#12243d',
    plateBot: '#091324',
    glyph: '#e6f3ff',
    glyphAccent: '#7cc8ff',
    stroke: '#2c4666',
  },
  gold: {
    rimTop: '#fef08a',
    rimMid: '#f59e0b',
    rimBot: '#854d0e',
    plateTop: '#241c0d',
    plateBot: '#110d07',
    glyph: '#fef3c7',
    glyphAccent: '#fbbf24',
    stroke: '#78350f',
  },
  obsidian: {
    rimTop: '#e9d5ff',
    rimMid: '#a855f7',
    rimBot: '#3b1566',
    plateTop: '#18102b',
    plateBot: '#090614',
    glyph: '#f3e8ff',
    glyphAccent: '#67e8f9',
    stroke: '#4c1d95',
  },
};

const LOCKED_PALETTE: TierPalette = {
  rimTop: '#5e7694',
  rimMid: '#374c66',
  rimBot: '#1a2738',
  plateTop: '#0c1728',
  plateBot: '#060c16',
  glyph: '#6e89aa',
  glyphAccent: '#4f6988',
  stroke: '#1e2e42',
};

function emblemGlyphSvg(id: string, p: TierPalette): string {
  switch (id) {
    case 'first_blood':
      // Crossed tactical swords / star strike
      return `<path d="M16 17 L32 33 M32 17 L16 33" stroke="${p.glyph}" stroke-width="2.5" stroke-linecap="round"/><path d="M15 29 L19 33 M33 29 L29 33" stroke="${p.glyphAccent}" stroke-width="2.2" stroke-linecap="round"/><circle cx="24" cy="25" r="2.6" fill="${p.glyphAccent}"/>`;
    case 'skirmish_veteran':
      // Double veteran chevrons + star
      return `<path d="M15 22 L24 15 L33 22" fill="none" stroke="${p.glyph}" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round"/><path d="M15 29 L24 22 L33 29" fill="none" stroke="${p.glyphAccent}" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round"/><circle cx="24" cy="33" r="2.1" fill="${p.glyph}"/>`;
    case 'brutal_slayer':
      // Iron shield with skull/crown notch
      return `<path d="M24 13 L33 17 V25 C33 30.5 29 34 24 36 C19 34 15 30.5 15 25 V17 Z" fill="${p.glyphAccent}" fill-opacity="0.22" stroke="${p.glyph}" stroke-width="2" stroke-linejoin="round"/><polygon points="24,18 26,22.5 31,23 27.2,26.2 28.4,31 24,28.4 19.6,31 20.8,26.2 17,23 22,22.5" fill="${p.glyph}"/>`;
    case 'blitzkrieg':
      // Chrono lightning bolt
      return `<polygon points="26,12 16,25.5 23,25.5 21,36 32,22 25,22" fill="${p.glyph}" stroke="${p.glyphAccent}" stroke-width="1" stroke-linejoin="round"/>`;
    case 'outnumbered':
      // One fortress ring resisting 3 inbound arrows
      return `<circle cx="24" cy="24" r="5" fill="${p.glyph}" stroke="${p.glyphAccent}" stroke-width="1.5"/><path d="M24 12 V17 M13.5 30 L18 27 M34.5 30 L30 27" stroke="${p.glyphAccent}" stroke-width="2.2" stroke-linecap="round"/><circle cx="24" cy="12" r="1.8" fill="${p.glyph}"/><circle cx="13.5" cy="30" r="1.8" fill="${p.glyph}"/><circle cx="34.5" cy="30" r="1.8" fill="${p.glyph}"/>`;
    case 'pure_steel':
      // Armored tank turret silhouette
      return `<rect x="14" y="25" width="20" height="7" rx="3" fill="${p.glyph}" fill-opacity="0.25" stroke="${p.glyph}" stroke-width="1.9"/><rect x="18" y="19" width="10" height="6" rx="1.5" fill="${p.glyph}"/><path d="M28 21.5 H36" stroke="${p.glyphAccent}" stroke-width="2.6" stroke-linecap="round"/>`;
    case 'campaign_first':
      // Single campaign ribbon star
      return `<polygon points="24,13 27,20.2 35,21 29,26.2 30.8,34 24,29.8 17.2,34 19,26.2 13,21 21,20.2" fill="${p.glyph}" stroke="${p.glyphAccent}" stroke-width="1" stroke-linejoin="round"/>`;
    case 'allied_liberator':
      // Allied Chrono Eagle wings
      return `<path d="M12 20 L24 14 L36 20 L31 24 L33 31 L24 27 L15 31 L17 24 Z" fill="${p.glyph}" fill-opacity="0.92" stroke="${p.glyphAccent}" stroke-width="1" stroke-linejoin="round"/><polygon points="24,18 26.8,24 24,33 21.2,24" fill="${p.glyphAccent}"/>`;
    case 'soviet_conqueror':
      // Soviet radiant 5-point star + orbital arc
      return `<circle cx="24" cy="24" r="10.5" fill="none" stroke="${p.glyphAccent}" stroke-width="1.4" stroke-dasharray="3 2"/><polygon points="24,13.5 26.8,20.5 34.4,21.1 28.6,25.9 30.4,33.3 24,29.3 17.6,33.3 19.4,25.9 13.6,21.1 21.2,20.5" fill="${p.glyph}"/>`;
    case 'campaign_brutal_one':
      // Winged tactical bar
      return `<path d="M12 21 H36 L33 27 H15 Z" fill="${p.glyph}" fill-opacity="0.24" stroke="${p.glyph}" stroke-width="1.8" stroke-linejoin="round"/><polygon points="24,15 26.2,21 32,21.5 27.5,25 28.8,31 24,27.8 19.2,31 20.5,25 16,21.5 21.8,21" fill="${p.glyphAccent}"/>`;
    case 'campaign_brutal_five':
      // Crown of 5 stars / supreme wreath
      return `<path d="M13 29 L15.5 18 L20.5 23 L24 14.5 L27.5 23 L32.5 18 L35 29 Z" fill="${p.glyph}" stroke="${p.glyphAccent}" stroke-width="1.2" stroke-linejoin="round"/><rect x="14" y="31" width="20" height="3" rx="1" fill="${p.glyphAccent}"/>`;
    case 'cartographer_3':
      // Compass needle
      return `<circle cx="24" cy="24" r="10" fill="none" stroke="${p.glyph}" stroke-width="1.7"/><polygon points="24,15 27.2,24 24,21.8 20.8,24" fill="${p.glyphAccent}"/><polygon points="24,33 27.2,24 24,26.2 20.8,24" fill="${p.glyph}"/>`;
    case 'cartographer_10':
      // Orbital meridian globe
      return `<circle cx="24" cy="24" r="10" fill="none" stroke="${p.glyph}" stroke-width="1.8"/><ellipse cx="24" cy="24" rx="4.6" ry="10" fill="none" stroke="${p.glyphAccent}" stroke-width="1.5"/><path d="M14 24 H34 M16 19 H32 M16 29 H32" stroke="${p.glyph}" stroke-width="1.2"/>`;
    case 'map_master':
      // Flag planted on hex sector
      return `<polygon points="24,14 33,19 33,29 24,34 15,29 15,19" fill="${p.glyphAccent}" fill-opacity="0.16" stroke="${p.glyph}" stroke-width="1.7"/><path d="M21 31 V17 L30 20.5 L21 24" fill="${p.glyph}" stroke="${p.glyph}" stroke-width="1.4" stroke-linejoin="round"/>`;
    case 'brutal_mapper':
      // Triple-hex conquered crown
      return `<polygon points="24,13 31,17 31,24 24,28 17,24 17,17" fill="${p.glyph}" fill-opacity="0.22" stroke="${p.glyph}" stroke-width="1.7"/><path d="M14 28 L24 34 L34 28" fill="none" stroke="${p.glyphAccent}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/><circle cx="24" cy="20.5" r="2.8" fill="${p.glyphAccent}"/>`;
    case 'map_collector':
      // Folded tactical map + star
      return `<path d="M13 17 L20 14.5 L28 17.5 L35 15 V31 L28 33.5 L20 30.5 L13 33 Z" fill="${p.glyph}" fill-opacity="0.18" stroke="${p.glyph}" stroke-width="1.7" stroke-linejoin="round"/><path d="M20 14.5 V30.5 M28 17.5 V33.5" stroke="${p.glyphAccent}" stroke-width="1.4"/>`;
    case 'online_debut':
      // Satellite uplink beam
      return `<circle cx="24" cy="29" r="3" fill="${p.glyph}"/><path d="M18.5 24.5 A8 8 0 0 1 29.5 24.5" fill="none" stroke="${p.glyphAccent}" stroke-width="2" stroke-linecap="round"/><path d="M14.5 20.5 A13.5 13.5 0 0 1 33.5 20.5" fill="none" stroke="${p.glyph}" stroke-width="2" stroke-linecap="round"/>`;
    case 'online_veteran':
      // Rising ladder bars + upward strike
      return `<rect x="14" y="27" width="4.5" height="6" rx="0.8" fill="${p.glyph}"/><rect x="21.75" y="22" width="4.5" height="11" rx="0.8" fill="${p.glyph}"/><rect x="29.5" y="16" width="4.5" height="17" rx="0.8" fill="${p.glyphAccent}"/>`;
    case 'officer_commission':
      // Officer diamond pips
      return `<polygon points="24,13 33,24 24,35 15,24" fill="${p.glyphAccent}" fill-opacity="0.2" stroke="${p.glyph}" stroke-width="2"/><polygon points="24,18.5 28.5,24 24,29.5 19.5,24" fill="${p.glyph}"/>`;
    case 'high_command':
      // 4-star Supreme Command cluster
      return `<polygon points="24,12 26,17 31,17.5 27,20.5 28.2,25 24,22.4 19.8,25 21,20.5 17,17.5 22,17" fill="${p.glyph}"/><circle cx="16.5" cy="29.5" r="2.4" fill="${p.glyphAccent}"/><circle cx="24" cy="31.5" r="2.6" fill="${p.glyphAccent}"/><circle cx="31.5" cy="29.5" r="2.4" fill="${p.glyphAccent}"/>`;
    case 'war_correspondent':
      // Replay play triangle inside radar lens
      return `<circle cx="24" cy="24" r="10" fill="none" stroke="${p.glyph}" stroke-width="1.8"/><polygon points="21,18.5 31,24 21,29.5" fill="${p.glyphAccent}"/>`;
    case 'world_forge':
      // Procedural seed hex + spark
      return `<polygon points="24,13 33.5,18.5 33.5,29.5 24,35 14.5,29.5 14.5,18.5" fill="none" stroke="${p.glyph}" stroke-width="1.8"/><path d="M24 18 V30 M18 24 H30" stroke="${p.glyphAccent}" stroke-width="2.2" stroke-linecap="round"/><circle cx="24" cy="24" r="2.6" fill="${p.glyph}"/>`;
    case 'supply_drop':
      // Parachute orbital crate
      return `<path d="M14 21 A10 10 0 0 1 34 21 Z" fill="${p.glyph}" fill-opacity="0.24" stroke="${p.glyph}" stroke-width="1.7"/><path d="M16 21 L22 28 M32 21 L26 28 M24 21 V28" stroke="${p.glyphAccent}" stroke-width="1.4"/><rect x="19" y="28" width="10" height="6.5" rx="1" fill="${p.glyph}"/>`;
    case 'marathon_commander':
      // Hourglass endurance emblem
      return `<path d="M16 14 H32 L26 24 L32 34 H16 L22 24 Z" fill="${p.glyph}" fill-opacity="0.22" stroke="${p.glyph}" stroke-width="1.8" stroke-linejoin="round"/><path d="M19 32 H29 L24 27 Z" fill="${p.glyphAccent}"/>`;
    default:
      return `<circle cx="24" cy="24" r="7" fill="${p.glyph}"/>`;
  }
}

export function renderAchievementBadgeSvg(
  def: AchievementDef,
  unlocked: boolean,
  size = 48,
  opts: { lang?: UiLang; className?: string } = {}
): string {
  const uid = `ach${++svgUidCounter}`;
  const p = unlocked ? TIER_PALETTES[def.tier] : LOCKED_PALETTE;
  const label = opts.lang ? achievementName(def, opts.lang) : def.nameEn;
  const cls = ['achievement-badge-svg shrink-0', opts.className || ''].filter(Boolean).join(' ');

  // Faceted octagonal plaque (distinct from rectangular military rank chevrons!)
  const outerOct = '15,3 33,3 45,15 45,33 33,45 15,45 3,33 3,15';
  const innerOct = '16.8,6.6 31.2,6.6 41.4,16.8 41.4,31.2 31.2,41.4 16.8,41.4 6.6,31.2 6.6,16.8';

  return `<svg width="${size}" height="${size}" viewBox="0 0 48 48" class="${esc(cls)}" role="img" aria-label="${esc(label)}">
    <defs>
      <linearGradient id="${uid}-rim" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="${p.rimTop}" />
        <stop offset="52%" stop-color="${p.rimMid}" />
        <stop offset="100%" stop-color="${p.rimBot}" />
      </linearGradient>
      <linearGradient id="${uid}-plate" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="${p.plateTop}" />
        <stop offset="100%" stop-color="${p.plateBot}" />
      </linearGradient>
      <linearGradient id="${uid}-sheen" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color="#ffffff" stop-opacity="${unlocked ? '0.26' : '0.09'}" />
        <stop offset="100%" stop-color="#ffffff" stop-opacity="0" />
      </linearGradient>
    </defs>
    <polygon points="${outerOct}" fill="url(#${uid}-rim)" stroke="${p.stroke}" stroke-width="1.2" stroke-linejoin="round" />
    <polygon points="${innerOct}" fill="url(#${uid}-plate)" stroke="${p.rimTop}" stroke-opacity="${unlocked ? '0.45' : '0.18'}" stroke-width="0.9" stroke-linejoin="round" />
    <path d="M16.8,6.6 L31.2,6.6 L41.4,16.8 L41.4,22 Q24,25.5 6.6,22 L6.6,16.8 Z" fill="url(#${uid}-sheen)" />
    ${emblemGlyphSvg(def.id, p)}
  </svg>`;
}
