// =========================================================================
// VERA20k Random Map Generator Presets, Online Gallery Folders,
// 14-Language Chat Translation & WOL Chat Commands
// Mirrors vera20k `random_map_setup.rs`, `choose_map.rs`,
// `chat_translation.rs`, and `wol_chat.rs`.
// =========================================================================

import type { RandomMapOptionsPayload } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export interface RmgAdvancedValues {
  waterAmount: number;
  ruggedness: number;
  vegetation: number;
  tiberium: number;
  regionSize: number;
  accessibility: number;
  techBuildings: number;
  derelicts: number;
  damage: number;
  civilians: number;
  animals: number;
  wild: number;
}

export const DEFAULT_RMG_ADVANCED: RmgAdvancedValues = {
  waterAmount: 25,
  ruggedness: 25,
  vegetation: 40,
  tiberium: 60,
  regionSize: 50,
  accessibility: 75,
  techBuildings: 0,
  derelicts: 0,
  damage: 0,
  civilians: 0,
  animals: 0,
  wild: 0,
};

export interface RmgAdvancedFieldDef {
  key: keyof RmgAdvancedValues;
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
  min: number;
  max: number;
  group: 'terrain' | 'objects';
}

export const RMG_ADVANCED_FIELDS: readonly RmgAdvancedFieldDef[] = [
  { key: 'waterAmount', labelEn: 'Water', labelZh: '水域比例', labelDe: 'Wasseranteil', labelTh: 'สัดส่วนแหล่งน้ำ', labelVi: 'Tỉ lệ mặt nước', min: 0, max: 100, group: 'terrain' },
  { key: 'ruggedness', labelEn: 'Ruggedness', labelZh: '地形起伏', labelDe: 'Zerklüftung', labelTh: 'ความขรุขระ', labelVi: 'Độ gồ ghề', min: 0, max: 100, group: 'terrain' },
  { key: 'vegetation', labelEn: 'Vegetation', labelZh: '植被密度', labelDe: 'Vegetation', labelTh: 'พืชพรรณ', labelVi: 'Thảm thực vật', min: 0, max: 100, group: 'terrain' },
  { key: 'tiberium', labelEn: 'Ore Fields', labelZh: '矿脉丰富度', labelDe: 'Erzfelder', labelTh: 'ความหนาแน่นแร่', labelVi: 'Trữ lượng quặng', min: 1, max: 100, group: 'terrain' },
  { key: 'regionSize', labelEn: 'Plateau Size', labelZh: '高地规模', labelDe: 'Plateaugröße', labelTh: 'ขนาดที่ราบสูง', labelVi: 'Độ rộng cao nguyên', min: 0, max: 100, group: 'terrain' },
  { key: 'accessibility', labelEn: 'Accessibility', labelZh: '通行度', labelDe: 'Passierbarkeit', labelTh: 'ความสะดวกในการสัญจร', labelVi: 'Khả năng di chuyển', min: 0, max: 100, group: 'terrain' },
  { key: 'techBuildings', labelEn: 'Tech Buildings', labelZh: '科技建筑', labelDe: 'Tech-Gebäude', labelTh: 'อาคารเทคโนโลยี', labelVi: 'Công trình công nghệ', min: 0, max: 100, group: 'objects' },
  { key: 'derelicts', labelEn: 'Derelicts', labelZh: '废弃军事建筑', labelDe: 'Ruinen', labelTh: 'ซากสิ่งปลูกสร้าง', labelVi: 'Phế tích quân sự', min: 0, max: 100, group: 'objects' },
  { key: 'damage', labelEn: 'War Damage', labelZh: '战损程度', labelDe: 'Kriegsschäden', labelTh: 'ร่องรอยสงคราม', labelVi: 'Tàn tích chiến tranh', min: 0, max: 100, group: 'objects' },
  { key: 'civilians', labelEn: 'Civilians', labelZh: '平民单位', labelDe: 'Zivilisten', labelTh: 'พลเรือน', labelVi: 'Dân thường', min: 0, max: 100, group: 'objects' },
  { key: 'animals', labelEn: 'Animals', labelZh: '野生动物', labelDe: 'Tiere', labelTh: 'สัตว์ป่า', labelVi: 'Động vật', min: 0, max: 100, group: 'objects' },
  { key: 'wild', labelEn: 'Neutral Defenders', labelZh: '中立守军', labelDe: 'Neutrale Verteidiger', labelTh: 'กองกำลังเป็นกลาง', labelVi: 'Quân phòng thủ trung lập', min: 0, max: 100, group: 'objects' },
];

export interface RmgSizeOption {
  value: number;
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
}

export const RMG_SIZES: readonly RmgSizeOption[] = [
  { value: 0, labelEn: 'Small', labelZh: '小型 (Small)', labelDe: 'Klein', labelTh: 'เล็ก', labelVi: 'Nhỏ' },
  { value: 1, labelEn: 'Medium', labelZh: '中型 (Medium)', labelDe: 'Mittel', labelTh: 'กลาง', labelVi: 'Trung bình' },
  { value: 2, labelEn: 'Large', labelZh: '大型 (Large)', labelDe: 'Groß', labelTh: 'ใหญ่', labelVi: 'Lớn' },
  { value: 3, labelEn: 'Very Large', labelZh: '特大型 (Very Large)', labelDe: 'Sehr groß', labelTh: 'ใหญ่มาก', labelVi: 'Rất lớn' },
  { value: 4, labelEn: 'Huge', labelZh: '巨型 (Huge)', labelDe: 'Riesig', labelTh: 'มหึมา', labelVi: 'Khổng lồ' },
  { value: 5, labelEn: 'Giant', labelZh: '超巨型 (Giant)', labelDe: 'Gigantisch', labelTh: 'ยักษ์ใหญ่', labelVi: 'Cực lớn' },
  { value: 6, labelEn: 'Enormous', labelZh: '庞大 (Enormous)', labelDe: 'Enorm', labelTh: 'กว้างใหญ่ไพศาล', labelVi: 'Bao la' },
  { value: 7, labelEn: 'Colossal', labelZh: '史诗巨幅 (Colossal)', labelDe: 'Kolossal', labelTh: 'มหาสมรภูมิ', labelVi: 'Đại chiến trường' },
];

export const RMG_PLAYER_OPTIONS: readonly number[] = [
  2, 3, 4, 6, 8, 10, 12, 16, 20, 24, 30, 40, 60, 120,
];

export const RMG_TIMES: readonly { value: number; labelEn: string; labelZh: string; labelDe: string; labelTh: string; labelVi: string }[] = [
  { value: 0, labelEn: 'Morning', labelZh: '清晨', labelDe: 'Morgen', labelTh: 'เช้า', labelVi: 'Buổi sáng' },
  { value: 1, labelEn: 'Afternoon', labelZh: '午后', labelDe: 'Nachmittag', labelTh: 'บ่าย', labelVi: 'Buổi chiều' },
  { value: 2, labelEn: 'Dusk', labelZh: '黄昏', labelDe: 'Abenddämmerung', labelTh: 'พลบค่ำ', labelVi: 'Hoàng hôn' },
  { value: 3, labelEn: 'Night', labelZh: '夜晚', labelDe: 'Nacht', labelTh: 'กลางคืน', labelVi: 'Ban đêm' },
];

export const RMG_RESOURCES: readonly { value: number; labelEn: string; labelZh: string; labelDe: string; labelTh: string; labelVi: string }[] = [
  { value: 0, labelEn: 'Low', labelZh: '稀少', labelDe: 'Wenig', labelTh: 'น้อย', labelVi: 'Ít' },
  { value: 1, labelEn: 'Moderate', labelZh: '适中', labelDe: 'Mittel', labelTh: 'ปานกลาง', labelVi: 'Vừa phải' },
  { value: 2, labelEn: 'High', labelZh: '丰富', labelDe: 'Hoch', labelTh: 'มาก', labelVi: 'Giàu tài nguyên' },
  { value: 3, labelEn: 'Extreme', labelZh: '极富', labelDe: 'Extrem', labelTh: 'มหาศาล', labelVi: 'Cực giàu' },
];

export interface RmgPreset {
  id: 'duel' | 'brawl' | 'citywar' | 'islands' | 'teams';
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
  players: number;
  mapType: number;
  size: number;
  resources: number;
  theater: number | null;
  fairStarts: boolean;
  advanced: RmgAdvancedValues;
}

/** Exact ready-made presets from VERA20k `random_map_setup.rs:273-319` (adapted to headless-supported theaters). */
export const RMG_PRESETS: readonly RmgPreset[] = [
  {
    id: 'duel',
    labelEn: '1v1 Duel',
    labelZh: '1v1 决斗',
    labelDe: '1v1 Duell',
    labelTh: 'ดวล 1v1',
    labelVi: 'Đấu tay đôi 1v1',
    players: 2,
    mapType: 3,
    size: 1,
    resources: 1,
    theater: null,
    fairStarts: true,
    advanced: {
      waterAmount: 10,
      ruggedness: 25,
      vegetation: 40,
      tiberium: 60,
      regionSize: 50,
      accessibility: 80,
      techBuildings: 0,
      derelicts: 0,
      damage: 0,
      civilians: 0,
      animals: 0,
      wild: 0,
    },
  },
  {
    id: 'brawl',
    labelEn: '30-Player Brawl',
    labelZh: '30 人混战',
    labelDe: '30-Spieler-Schlacht',
    labelTh: 'ตะลุมบอน 30 คน',
    labelVi: 'Đại chiến 30 người',
    players: 30,
    mapType: 3,
    size: 7,
    resources: 2,
    theater: null,
    fairStarts: true,
    advanced: {
      waterAmount: 5,
      ruggedness: 20,
      vegetation: 30,
      tiberium: 70,
      regionSize: 50,
      accessibility: 90,
      techBuildings: 0,
      derelicts: 0,
      damage: 0,
      civilians: 0,
      animals: 0,
      wild: 0,
    },
  },
  {
    id: 'citywar',
    labelEn: 'City War',
    labelZh: '城市战',
    labelDe: 'Stadtkampf',
    labelTh: 'สมรภูมิเมือง',
    labelVi: 'Chiến sự đô thị',
    players: 4,
    mapType: 3,
    size: 2,
    resources: 1,
    theater: 0,
    fairStarts: true,
    advanced: {
      waterAmount: 5,
      ruggedness: 10,
      vegetation: 20,
      tiberium: 50,
      regionSize: 60,
      accessibility: 90,
      techBuildings: 40,
      derelicts: 35,
      damage: 30,
      civilians: 20,
      animals: 0,
      wild: 0,
    },
  },
  {
    id: 'islands',
    labelEn: 'Islands',
    labelZh: '群岛海战',
    labelDe: 'Inseln',
    labelTh: 'หมู่เกาะ',
    labelVi: 'Quần đảo',
    players: 4,
    mapType: 0,
    size: 2,
    resources: 2,
    theater: 0,
    fairStarts: true,
    advanced: {
      waterAmount: 60,
      ruggedness: 20,
      vegetation: 50,
      tiberium: 60,
      regionSize: 50,
      accessibility: 50,
      techBuildings: 0,
      derelicts: 0,
      damage: 0,
      civilians: 0,
      animals: 0,
      wild: 0,
    },
  },
  {
    id: 'teams',
    labelEn: 'Team Battle',
    labelZh: '阵营大陆',
    labelDe: 'Team-Schlacht',
    labelTh: 'ศึกทีม',
    labelVi: 'Trận chiến đồng đội',
    players: 8,
    mapType: 2,
    size: 4,
    resources: 2,
    theater: null,
    fairStarts: true,
    advanced: {
      waterAmount: 35,
      ruggedness: 25,
      vegetation: 40,
      tiberium: 60,
      regionSize: 50,
      accessibility: 70,
      techBuildings: 0,
      derelicts: 0,
      damage: 0,
      civilians: 0,
      animals: 0,
      wild: 0,
    },
  },
];

export interface RmgHistoryEntry {
  code: string;
  label: string;
  seed: number;
  players: number;
  size: number;
  mapType: number;
  theater: number;
  time: number;
  resources: number;
  fairStarts: boolean;
  useAdvanced: boolean;
  advanced: RmgAdvancedValues;
  mapPath?: string | null;
  createdEpochMs: number;
}

export const RMG_HISTORY_MAX = 12;

export function buildRmgOptionsPayload(input: {
  seed: number;
  players: number;
  size: number;
  mapType: number;
  theater: number;
  time: number;
  resources: number;
  fairStarts: boolean;
  useAdvanced: boolean;
  advanced: RmgAdvancedValues;
}): RandomMapOptionsPayload {
  const base: RandomMapOptionsPayload = {
    seed: Math.max(0, Math.min(65535, Math.floor(input.seed))),
    players: Math.max(2, Math.min(120, Math.floor(input.players))),
    size: Math.max(0, Math.min(7, Math.floor(input.size))),
    mapType: Math.max(0, Math.min(4, Math.floor(input.mapType))),
    theater: Math.max(0, Math.min(1, Math.floor(input.theater))),
    fairStarts: Boolean(input.fairStarts),
    time: Math.max(0, Math.min(3, Math.floor(input.time))),
    resources: Math.max(0, Math.min(3, Math.floor(input.resources))),
  };
  if (input.useAdvanced) {
    base.waterAmount = Math.max(0, Math.min(100, Math.floor(input.advanced.waterAmount)));
    base.ruggedness = Math.max(0, Math.min(100, Math.floor(input.advanced.ruggedness)));
    base.vegetation = Math.max(0, Math.min(100, Math.floor(input.advanced.vegetation)));
    base.tiberium = Math.max(1, Math.min(100, Math.floor(input.advanced.tiberium)));
    base.regionSize = Math.max(0, Math.min(100, Math.floor(input.advanced.regionSize)));
    base.accessibility = Math.max(0, Math.min(100, Math.floor(input.advanced.accessibility)));
    base.techBuildings = Math.max(0, Math.min(100, Math.floor(input.advanced.techBuildings)));
    base.derelicts = Math.max(0, Math.min(100, Math.floor(input.advanced.derelicts)));
    base.damage = Math.max(0, Math.min(100, Math.floor(input.advanced.damage)));
    base.civilians = Math.max(0, Math.min(100, Math.floor(input.advanced.civilians)));
    base.animals = Math.max(0, Math.min(100, Math.floor(input.advanced.animals)));
    base.wild = Math.max(0, Math.min(100, Math.floor(input.advanced.wild)));
  }
  return base;
}

/** Curated, player-friendly Online Map Library categories built over VERA Online metadata + player counts. */
export interface OnlineMapCategoryDef {
  id: string;
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
}

export const ONLINE_MAP_CATEGORIES: readonly OnlineMapCategoryDef[] = [
  { id: 'all', labelEn: 'All', labelZh: '全部', labelDe: 'Alle', labelTh: 'ทั้งหมด', labelVi: 'Tất cả' },
  { id: 'duels', labelEn: '1v1 Duels', labelZh: '1v1 决斗', labelDe: '1v1 Duelle', labelTh: 'ดวล 1v1', labelVi: 'Đấu 1v1' },
  { id: 'teams_2v2', labelEn: '2v2 Skirmish', labelZh: '2v2 对战', labelDe: '2v2 Gefecht', labelTh: 'ศึก 2v2', labelVi: 'Đấu 2v2' },
  { id: 'teams_big', labelEn: '3v3 & 4v4', labelZh: '3v3 / 4v4', labelDe: '3v3 & 4v4', labelTh: '3v3 & 4v4', labelVi: '3v3 & 4v4' },
  { id: 'massive', labelEn: 'Massive 9+', labelZh: '史诗大混战', labelDe: 'Großschlacht 9+', labelTh: 'ศึกใหญ่ 9+', labelVi: 'Đại chiến 9+' },
  { id: 'survival', labelEn: 'Survival & Co-op', labelZh: '生存与任务', labelDe: 'Überleben & Koop', labelTh: 'เอาชีวิตรอด & ร่วมมือ', labelVi: 'Sinh tồn & Hợp tác' },
  { id: 'rich', labelEn: 'Rich & Oil', labelZh: '巨富与油井', labelDe: 'Megareichtum & Öl', labelTh: 'แร่สมบูรณ์ & บ่อน้ำมัน', labelVi: 'Giàu quặng & Giếng dầu' },
  { id: 'navalwar', labelEn: 'Naval', labelZh: '海战', labelDe: 'Seekrieg', labelTh: 'สงครามนาวี', labelVi: 'Hải chiến' },
];

export function matchesOnlineMapCategory(
  map: { players: number; categories: readonly string[] },
  categoryId: string
): boolean {
  if (categoryId === 'all') return true;
  const cats = new Set(map.categories.map((c) => c.toLowerCase()));
  switch (categoryId) {
    case 'duels':
      return cats.has('duels') || map.players === 2;
    case 'teams_2v2':
      if (cats.has('small')) return true;
      return map.players >= 3 && map.players <= 4 && !cats.has('survival') && !cats.has('missions');
    case 'teams_big':
      if (map.players > 8) return false;
      if (cats.has('large')) return true;
      return map.players >= 5 && map.players <= 8 && !cats.has('survival') && !cats.has('missions');
    case 'massive':
      return map.players > 8;
    case 'survival':
      return cats.has('survival') || cats.has('missions');
    case 'rich':
      return cats.has('megawealth') || cats.has('oil');
    case 'navalwar':
      return cats.has('navalwar');
    default:
      return cats.has(categoryId.toLowerCase());
  }
}

export function formatOnlineMapCardTags(
  map: { players: number; categories: readonly string[] },
  lang: UiLang
): string[] {
  const cats = new Set(map.categories.map((c) => c.toLowerCase()));
  const tags: string[] = [];
  if (map.players > 8) tags.push(pickLang(lang, 'Massive', '史诗', 'Groß', 'ศึกใหญ่', 'Đại chiến'));
  if (cats.has('missions')) tags.push(pickLang(lang, 'Mission', '任务', 'Mission', 'ภารกิจ', 'Nhiệm vụ'));
  if (cats.has('survival')) tags.push(pickLang(lang, 'Survival', '生存', 'Überleben', 'เอาชีวิตรอด', 'Sinh tồn'));
  if (cats.has('megawealth')) tags.push(pickLang(lang, 'Megawealth', '巨富', 'Megareichtum', 'มหาเศรษฐี', 'Chiếm của cải'));
  if (cats.has('oil')) tags.push(pickLang(lang, 'Oil', '油井', 'Öl', 'บ่อน้ำมัน', 'Giếng dầu'));
  if (cats.has('navalwar')) tags.push(pickLang(lang, 'Naval', '海战', 'Seekrieg', 'สงครามนาวี', 'Hải chiến'));
  return tags;
}

/** Exact 14 VERA Online translation languages (`chat_translation.rs:30-45`). */
export interface ChatTranslateLang {
  tag: string;
  label: string;
  shortLabel: string;
}

export const CHAT_TRANSLATION_LANGUAGES: readonly ChatTranslateLang[] = [
  { tag: 'en', label: 'English', shortLabel: 'EN' },
  { tag: 'zh-Hans', label: '简体中文', shortLabel: '简中' },
  { tag: 'zh-Hant', label: '繁體中文', shortLabel: '繁中' },
  { tag: 'ja', label: '日本語', shortLabel: 'JA' },
  { tag: 'ko', label: '한국어', shortLabel: 'KO' },
  { tag: 'de', label: 'Deutsch', shortLabel: 'DE' },
  { tag: 'fr', label: 'Français', shortLabel: 'FR' },
  { tag: 'es', label: 'Español', shortLabel: 'ES' },
  { tag: 'pt', label: 'Português', shortLabel: 'PT' },
  { tag: 'ru', label: 'Русский', shortLabel: 'RU' },
  { tag: 'ar', label: 'العربية', shortLabel: 'AR' },
  { tag: 'th', label: 'ไทย', shortLabel: 'TH' },
  { tag: 'tr', label: 'Türkçe', shortLabel: 'TR' },
  { tag: 'sv', label: 'Svenska', shortLabel: 'SV' },
];

const LEGACY_TRANSLATE_MAP: Record<string, string> = {
  EN: 'en',
  中文: 'zh-Hans',
  RU: 'ru',
  Off: 'Off',
  off: 'Off',
};

export function normalizeTranslateLang(raw: string | null | undefined): string {
  if (!raw) return 'Off';
  const trimmed = raw.trim();
  if (trimmed in LEGACY_TRANSLATE_MAP) return LEGACY_TRANSLATE_MAP[trimmed];
  const found = CHAT_TRANSLATION_LANGUAGES.find(
    (l) => l.tag.toLowerCase() === trimmed.toLowerCase()
  );
  return found ? found.tag : 'Off';
}

export function translateTargetCode(lang: string): string | null {
  const norm = normalizeTranslateLang(lang);
  return norm === 'Off' ? null : norm;
}

export type ParsedChatCommand =
  | { kind: 'balance' }
  | { kind: 'page'; name: string; text: string }
  | { kind: 'reply'; name: string; text: string }
  | { kind: 'locate'; name: string }
  | { kind: 'emote'; text: string }
  | { kind: 'help' }
  | { kind: 'notice'; messageEn: string; messageZh: string; messageDe: string; messageTh?: string; messageVi?: string }
  | { kind: 'say'; text: string };

/** Parses VERA Online / WOL chat slash commands (`/page`, `/reply`, `/r`, `/locate`, `/online`, `/me`, `/emote`, `/balance`, `/help`). */
export function parseChatCommand(raw: string, lastPagerName: string | null): ParsedChatCommand {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { kind: 'say', text: '' };
  }
  const lower = trimmed.toLowerCase();

  if (lower === '/balance') {
    return { kind: 'balance' };
  }
  if (lower === '/help' || lower === '/?') {
    return { kind: 'help' };
  }
  const pagePrefix =
    lower === '/page' || lower.startsWith('/page ')
      ? 5
      : lower === '/msg' || lower.startsWith('/msg ')
        ? 4
        : lower === '/w' || lower.startsWith('/w ')
          ? 2
          : lower === '/whisper' || lower.startsWith('/whisper ')
            ? 8
            : 0;
  if (pagePrefix > 0) {
    const rest = trimmed.slice(pagePrefix).trim();
    const sp = rest.indexOf(' ');
    if (!rest) {
      return {
        kind: 'notice',
        messageEn: 'Usage: /page <commander> <message>',
        messageZh: '用法：/page <指挥官昵称> <私聊内容>',
        messageDe: 'Verwendung: /page <Kommandant> <Nachricht>',
        messageTh: 'วิธีใช้: /page <ชื่อผู้บัญชาการ> <ข้อความ>',
        messageVi: 'Cách dùng: /page <tên chỉ huy> <tin nhắn>',
      };
    }
    if (sp <= 0) {
      return {
        kind: 'notice',
        messageEn: 'Cannot send a blank private message.',
        messageZh: '私聊内容不能为空。',
        messageDe: 'Leere Privatnachricht kann nicht gesendet werden.',
        messageTh: 'ไม่สามารถส่งข้อความส่วนตัวที่ว่างเปล่าได้',
        messageVi: 'Không thể gửi tin nhắn riêng trống.',
      };
    }
    const name = rest.slice(0, sp).trim();
    const text = rest.slice(sp + 1).trim();
    if (!text) {
      return {
        kind: 'notice',
        messageEn: 'Cannot send a blank private message.',
        messageZh: '私聊内容不能为空。',
        messageDe: 'Leere Privatnachricht kann nicht gesendet werden.',
        messageTh: 'ไม่สามารถส่งข้อความส่วนตัวที่ว่างเปล่าได้',
        messageVi: 'Không thể gửi tin nhắn riêng trống.',
      };
    }
    return { kind: 'page', name, text };
  }
  if (
    lower === '/reply' ||
    lower.startsWith('/reply ') ||
    lower === '/r' ||
    lower.startsWith('/r ')
  ) {
    const prefixLen = lower.startsWith('/reply') ? 6 : 2;
    const text = trimmed.slice(prefixLen).trim();
    if (!lastPagerName) {
      return {
        kind: 'notice',
        messageEn: 'No one has paged you yet to reply to.',
        messageZh: '暂未收到任何私聊，无法回复。',
        messageDe: 'Niemand hat dir bisher geflüstert.',
        messageTh: 'ยังไม่มีใครส่งข้อความส่วนตัวหาคุณให้ตอบกลับ',
        messageVi: 'Chưa có ai nhắn riêng để trả lời.',
      };
    }
    if (!text) {
      return {
        kind: 'notice',
        messageEn: 'Cannot send a blank reply.',
        messageZh: '回复内容不能为空。',
        messageDe: 'Leere Antwort kann nicht gesendet werden.',
        messageTh: 'ไม่สามารถส่งข้อความตอบกลับที่ว่างเปล่าได้',
        messageVi: 'Không thể gửi phản hồi trống.',
      };
    }
    return { kind: 'reply', name: lastPagerName, text };
  }
  if (
    lower === '/locate' ||
    lower.startsWith('/locate ') ||
    lower === '/online' ||
    lower.startsWith('/online ')
  ) {
    const prefixLen = lower.startsWith('/locate') ? 7 : 7;
    const name = trimmed.slice(prefixLen).trim().split(/\s+/)[0] || '';
    if (!name) {
      return {
        kind: 'notice',
        messageEn: 'Usage: /locate <commander>',
        messageZh: '用法：/locate <指挥官昵称>',
        messageDe: 'Verwendung: /locate <Kommandant>',
        messageTh: 'วิธีใช้: /locate <ชื่อผู้บัญชาการ>',
        messageVi: 'Cách dùng: /locate <tên chỉ huy>',
      };
    }
    return { kind: 'locate', name };
  }
  if (
    lower === '/me' ||
    lower.startsWith('/me ') ||
    lower === '/emote' ||
    lower.startsWith('/emote ')
  ) {
    const prefixLen = lower.startsWith('/emote') ? 6 : 3;
    const text = trimmed.slice(prefixLen).trim();
    if (!text) {
      return {
        kind: 'notice',
        messageEn: 'Usage: /emote <action>',
        messageZh: '用法：/emote <动作内容>',
        messageDe: 'Verwendung: /emote <Aktion>',
        messageTh: 'วิธีใช้: /emote <ท่าทาง>',
        messageVi: 'Cách dùng: /emote <hành động>',
      };
    }
    return { kind: 'emote', text };
  }

  return { kind: 'say', text: trimmed };
}
