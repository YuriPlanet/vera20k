import { pickLang, type UiLang } from '../i18n/translations';

export type RankBadgeId = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;

export interface RankBadgeInfo {
  index: RankBadgeId;
  /** Canonical VERA20k English name (matches `src/i18n/vera20k.en.ini`). */
  nameEn: string;
  /** Short compact label for tight grids. */
  shortEn: string;
  /** Canonical Simplified Chinese name (matches `src/i18n/vera20k.zh-CN.ini`). */
  nameZh: string;
  /** Idiomatic German rank name. */
  nameDe: string;
  /** Short compact German label for tight grids. */
  shortDe: string;
  /** Official Thai rank name (`src/i18n/vera20k.th.ini`). */
  nameTh: string;
  shortTh: string;
  /** Official Vietnamese rank name (`src/i18n/vera20k.vi.ini`). */
  nameVi: string;
  shortVi: string;
  /** Original Yuri's Revenge WOL PCX asset filename (`wol_lobby.rs:395-406`). */
  pcx: string;
  /** Minimum WOL high-score points (`0x00783B80`). */
  wolPoints: number;
  /** Minimum OpenSkill rating for this badge (null for Private base tier). */
  minOs: number | null;
  /** Whether this tier additionally requires holding Season Rank #1. */
  requiresRankOne?: boolean;
  /** Accent tint for subtle UI highlights. */
  accent: string;
  /** Family grouping matching original plaque colorways. */
  family: 'enlisted' | 'officer' | 'general' | 'supreme';
}

/**
 * Canonical 10 VERA20k / Yuri's Revenge rank badges, lowest first (`0..9`).
 * Source of truth:
 * - `src/ui/wol_lobby.rs:395-406` (gamemd `0x00783B80`)
 * - `docs/en/lobby-protocol.md:1111-1147`
 * - `src/i18n/vera20k.en.ini:86-95` and `vera20k.zh-CN.ini:74-83`
 */
export const RANK_BADGES: readonly RankBadgeInfo[] = [
  {
    index: 0,
    nameEn: 'Private',
    shortEn: 'Private',
    nameZh: '列兵',
    nameDe: 'Rekrut',
    shortDe: 'Rekrut',
    nameTh: 'พลทหาร',
    shortTh: 'พลทหาร',
    nameVi: 'Binh Nhì',
    shortVi: 'Binh Nhì',
    pcx: 'private.pcx',
    wolPoints: 0,
    minOs: null,
    accent: '#4ade80',
    family: 'enlisted',
  },
  {
    index: 1,
    nameEn: 'Corporal',
    shortEn: 'Corporal',
    nameZh: '下士',
    nameDe: 'Gefreiter',
    shortDe: 'Gefreiter',
    nameTh: 'สิบโท',
    shortTh: 'สิบโท',
    nameVi: 'Hạ Sĩ',
    shortVi: 'Hạ Sĩ',
    pcx: 'corporal.pcx',
    wolPoints: 32,
    minOs: 18,
    accent: '#4ade80',
    family: 'enlisted',
  },
  {
    index: 2,
    nameEn: 'Sergeant',
    shortEn: 'Sergeant',
    nameZh: '中士',
    nameDe: 'Feldwebel',
    shortDe: 'Feldwebel',
    nameTh: 'สิบเอก',
    shortTh: 'สิบเอก',
    nameVi: 'Trung Sĩ',
    shortVi: 'Trung Sĩ',
    pcx: 'sergeant.pcx',
    wolPoints: 61,
    minOs: 22,
    accent: '#4ade80',
    family: 'enlisted',
  },
  {
    index: 3,
    nameEn: 'Lieutenant',
    shortEn: 'Lieutenant',
    nameZh: '中尉',
    nameDe: 'Leutnant',
    shortDe: 'Leutnant',
    nameTh: 'ร้อยโท',
    shortTh: 'ร้อยโท',
    nameVi: 'Trung Úy',
    shortVi: 'Trung Úy',
    pcx: 'lieutena.pcx',
    wolPoints: 81,
    minOs: 26,
    accent: '#60a5fa',
    family: 'officer',
  },
  {
    index: 4,
    nameEn: 'Major',
    shortEn: 'Major',
    nameZh: '少校',
    nameDe: 'Major',
    shortDe: 'Major',
    nameTh: 'พันตรี',
    shortTh: 'พันตรี',
    nameVi: 'Thiếu Tá',
    shortVi: 'Thiếu Tá',
    pcx: 'major.pcx',
    wolPoints: 151,
    minOs: 30,
    accent: '#60a5fa',
    family: 'officer',
  },
  {
    index: 5,
    nameEn: 'Colonel',
    shortEn: 'Colonel',
    nameZh: '上校',
    nameDe: 'Oberst',
    shortDe: 'Oberst',
    nameTh: 'พันเอก',
    shortTh: 'พันเอก',
    nameVi: 'Đại Tá',
    shortVi: 'Đại Tá',
    pcx: 'colonel.pcx',
    wolPoints: 251,
    minOs: 34,
    accent: '#60a5fa',
    family: 'officer',
  },
  {
    index: 6,
    nameEn: 'Brigadier General',
    shortEn: 'Brigadier',
    nameZh: '准将',
    nameDe: 'Brigadegeneral',
    shortDe: 'Brigadegen.',
    nameTh: 'พลจัตวา',
    shortTh: 'พลจัตวา',
    nameVi: 'Chuẩn Tướng',
    shortVi: 'Chuẩn Tướng',
    pcx: 'briggenr.pcx',
    wolPoints: 501,
    minOs: 38,
    accent: '#38bdf8',
    family: 'general',
  },
  {
    index: 7,
    nameEn: 'General',
    shortEn: 'General',
    nameZh: '上将',
    nameDe: 'General',
    shortDe: 'General',
    nameTh: 'พลเอก',
    shortTh: 'พลเอก',
    nameVi: 'Tướng',
    shortVi: 'Tướng',
    pcx: 'general.pcx',
    wolPoints: 1001,
    minOs: 42,
    accent: '#38bdf8',
    family: 'general',
  },
  {
    index: 8,
    nameEn: 'Five-Star General',
    shortEn: '5-Star Gen',
    nameZh: '五星上将',
    nameDe: 'Fünf-Sterne-General',
    shortDe: '5-Sterne-Gen.',
    nameTh: 'นายพลห้าดาว',
    shortTh: 'นายพล 5 ดาว',
    nameVi: 'Thống Tướng',
    shortVi: 'Thống Tướng',
    pcx: 'stargen.pcx',
    wolPoints: 1501,
    minOs: 46,
    accent: '#fbbf24',
    family: 'general',
  },
  {
    index: 9,
    nameEn: 'Commander in Chief',
    shortEn: 'Cmdr in Chief',
    nameZh: '总司令',
    nameDe: 'Oberbefehlshaber',
    shortDe: 'Oberbef.',
    nameTh: 'ผู้บัญชาการสูงสุด',
    shortTh: 'ผบ.สูงสุด',
    nameVi: 'Tổng Tư Lệnh',
    shortVi: 'Tổng Tư Lệnh',
    pcx: 'comchief.pcx',
    wolPoints: 2001,
    minOs: 46,
    requiresRankOne: true,
    accent: '#c084fc',
    family: 'supreme',
  },
];

const BADGE_ALIAS_MAP: Record<string, RankBadgeId> = {
  private: 0,
  'private.pcx': 0,
  列兵: 0,
  corporal: 1,
  'corporal.pcx': 1,
  下士: 1,
  sergeant: 2,
  'sergeant.pcx': 2,
  中士: 2,
  lieutenant: 3,
  'lieutena.pcx': 3,
  captain: 3, // Legacy launcher typo alias -> Lieutenant
  中尉: 3,
  上尉: 3,
  major: 4,
  'major.pcx': 4,
  少校: 4,
  colonel: 5,
  'colonel.pcx': 5,
  上校: 5,
  brigadier: 6,
  'brigadier general': 6,
  'briggenr.pcx': 6,
  准将: 6,
  general: 7,
  'general.pcx': 7,
  上将: 7,
  'five-star general': 8,
  'five star general': 8,
  '5-star gen': 8,
  '5-star general': 8,
  'stargen.pcx': 8,
  五星上将: 8,
  'commander in chief': 9,
  'commander-in-chief': 9,
  'cmdr in chief': 9,
  'cmdr-in-chief': 9,
  'comchief.pcx': 9,
  总司令: 9,
  rekrut: 0,
  gefreiter: 1,
  feldwebel: 2,
  leutnant: 3,
  oberst: 5,
  brigadegeneral: 6,
  'fünf-sterne-general': 8,
  oberbefehlshaber: 9,
  พลทหาร: 0,
  สิบโท: 1,
  สิบเอก: 2,
  ร้อยโท: 3,
  พันตรี: 4,
  พันเอก: 5,
  พลจัตวา: 6,
  พลเอก: 7,
  นายพลห้าดาว: 8,
  ผู้บัญชาการสูงสุด: 9,
  'binh nhì': 0,
  'hạ sĩ': 1,
  'trung sĩ': 2,
  'trung úy': 3,
  'thiếu tá': 4,
  'đại tá': 5,
  'chuẩn tướng': 6,
  tướng: 7,
  'thống tướng': 8,
  'tổng tư lệnh': 9,
};

export function badgeFromIndex(idx: number | null | undefined): RankBadgeInfo {
  if (typeof idx !== 'number' || !Number.isFinite(idx) || idx <= 0) {
    return RANK_BADGES[0];
  }
  const clamped = Math.min(9, Math.max(0, Math.floor(idx))) as RankBadgeId;
  return RANK_BADGES[clamped];
}

/**
 * Matches gamemd `0x00783B80` (`src/ui/wol_lobby.rs:395-414`):
 * translates WOL / VERA20k `high_scores.points` into the canonical badge.
 */
export function badgeFromWolPoints(points: number | null | undefined): RankBadgeInfo {
  const pts = typeof points === 'number' && Number.isFinite(points) ? Math.max(0, points) : 0;
  for (let i = RANK_BADGES.length - 1; i >= 0; i--) {
    if (pts >= RANK_BADGES[i].wolPoints) {
      return RANK_BADGES[i];
    }
  }
  return RANK_BADGES[0];
}

/**
 * Matches `docs/en/lobby-protocol.md:1111-1114`:
 * Private below OS 18, then one badge every 4 OS from Corporal (18) to
 * Five-Star General (46), and Commander in Chief for running season #1 at OS >= 46.
 */
export function badgeIndexFromOs(os: number | null | undefined, rank?: number | null): RankBadgeId {
  if (typeof os !== 'number' || !Number.isFinite(os) || os < 18) return 0;
  if (os >= 46) return rank === 1 ? 9 : 8;
  const step = Math.floor((os - 18) / 4); // 0..6 -> indices 1..7
  return Math.min(7, 1 + step) as RankBadgeId;
}

export function badgeFromOs(os: number | null | undefined, rank?: number | null): RankBadgeInfo {
  return RANK_BADGES[badgeIndexFromOs(os, rank)];
}

/**
 * Resolves a badge from a server index (`0..9`), canonical name, short alias,
 * localized label, or PCX filename.
 */
export function resolveRankBadge(
  input: RankBadgeInfo | string | number | null | undefined
): RankBadgeInfo {
  if (input && typeof input === 'object' && 'index' in input) {
    return badgeFromIndex(input.index);
  }
  if (typeof input === 'number') {
    return badgeFromIndex(input);
  }
  if (typeof input === 'string') {
    const trimmed = input.trim();
    if (!trimmed) return RANK_BADGES[0];
    if (/^\d+$/.test(trimmed)) {
      return badgeFromIndex(Number(trimmed));
    }
    const alias = BADGE_ALIAS_MAP[trimmed.toLowerCase()];
    if (alias !== undefined) return RANK_BADGES[alias];
  }
  return RANK_BADGES[0];
}

export function rankBadgeLabel(
  input: RankBadgeInfo | string | number | null | undefined,
  lang: UiLang
): string {
  const b = resolveRankBadge(input);
  return pickLang(lang, b.nameEn, b.nameZh, b.nameDe, b.nameTh, b.nameVi);
}

export function rankBadgeThresholdLabel(badge: RankBadgeInfo, lang: UiLang): string {
  if (badge.requiresRankOne) {
    return pickLang(
      lang,
      'Rank #1 · OS 46+',
      '第 1 名 · OS 46+',
      'Rang #1 · OS 46+',
      'อันดับ #1 · OS 46+',
      'Hạng #1 · OS 46+'
    );
  }
  if (badge.minOs == null) {
    return 'OS < 18';
  }
  return `OS ${badge.minOs}+`;
}

export interface LauncherRankTier {
  /** 0-based position in the streamlined 6-tier launcher ladder (`0..5`). */
  tier: 0 | 1 | 2 | 3 | 4 | 5;
  /** Canonical VERA Online / gamemd badge id (`0, 2, 3, 5, 7, 8`). */
  badgeId: RankBadgeId;
  /** Evenly spaced OS threshold across 18..46 (`null, 18, 25, 32, 39, 46`). */
  minOs: number | null;
  /** Canonical badge metadata (names, icon, accent, family). */
  badge: RankBadgeInfo;
}

/**
 * Streamlined 6-tier launcher rank ladder:
 * Private (<18), Sergeant (18+), Lieutenant (25+), Colonel (32+),
 * General (39+), Five-Star General (46+).
 * Keeps underlying VERA Online `0..9` protocol indices compatible by mapping
 * server badges and OS onto these 6 visible profile tiers.
 */
export const LAUNCHER_RANK_TIERS: readonly LauncherRankTier[] = [
  { tier: 0, badgeId: 0, minOs: null, badge: RANK_BADGES[0] },
  { tier: 1, badgeId: 2, minOs: 18, badge: RANK_BADGES[2] },
  { tier: 2, badgeId: 3, minOs: 25, badge: RANK_BADGES[3] },
  { tier: 3, badgeId: 5, minOs: 32, badge: RANK_BADGES[5] },
  { tier: 4, badgeId: 7, minOs: 39, badge: RANK_BADGES[7] },
  { tier: 5, badgeId: 8, minOs: 46, badge: RANK_BADGES[8] },
];

const PROTOCOL_TO_LAUNCHER_TIER: readonly (0 | 1 | 2 | 3 | 4 | 5)[] = [
  0, // 0 Private -> Private
  1, // 1 Corporal -> Sergeant
  1, // 2 Sergeant -> Sergeant
  2, // 3 Lieutenant -> Lieutenant
  2, // 4 Major -> Lieutenant
  3, // 5 Colonel -> Colonel
  3, // 6 Brigadier General -> Colonel
  4, // 7 General -> General
  5, // 8 Five-Star General -> Five-Star General
  5, // 9 Commander in Chief -> Five-Star General
];

export function launcherTierFromOs(os: number | null | undefined): LauncherRankTier {
  if (typeof os !== 'number' || !Number.isFinite(os) || os < 18) {
    return LAUNCHER_RANK_TIERS[0];
  }
  for (let i = LAUNCHER_RANK_TIERS.length - 1; i >= 1; i--) {
    const minOs = LAUNCHER_RANK_TIERS[i].minOs;
    if (minOs != null && os >= minOs) {
      return LAUNCHER_RANK_TIERS[i];
    }
  }
  return LAUNCHER_RANK_TIERS[0];
}

export function launcherTierFromBadge(
  input: LauncherRankTier | RankBadgeInfo | string | number | null | undefined
): LauncherRankTier {
  if (input && typeof input === 'object' && 'tier' in input && 'badgeId' in input) {
    return LAUNCHER_RANK_TIERS[Math.min(5, Math.max(0, Math.floor(input.tier)))];
  }
  const canonical = resolveRankBadge(input as RankBadgeInfo | string | number | null | undefined);
  return LAUNCHER_RANK_TIERS[PROTOCOL_TO_LAUNCHER_TIER[canonical.index]];
}

export function launcherTierThresholdLabel(tier: LauncherRankTier): string {
  return tier.minOs == null ? 'OS < 18' : `OS ${tier.minOs}+`;
}

export interface LauncherRankProgressInfo {
  current: LauncherRankTier;
  next: LauncherRankTier | null;
  progressPct: number;
  osNeeded: number | null;
  isTopRank: boolean;
  summaryEn: string;
  summaryZh: string;
  summaryDe: string;
  summaryTh: string;
  summaryVi: string;
}

export function computeLauncherRankProgress(
  os: number | null | undefined,
  tierInput?: LauncherRankTier | RankBadgeInfo | string | number | null
): LauncherRankProgressInfo {
  const hasOs = typeof os === 'number' && Number.isFinite(os);
  const effectiveOs = hasOs ? Math.max(0, os) : null;
  const current =
    effectiveOs != null
      ? launcherTierFromOs(effectiveOs)
      : tierInput != null
        ? launcherTierFromBadge(tierInput)
        : LAUNCHER_RANK_TIERS[0];

  if (current.tier >= LAUNCHER_RANK_TIERS.length - 1) {
    return {
      current,
      next: null,
      progressPct: 100,
      osNeeded: 0,
      isTopRank: true,
      summaryEn: `Peak VERA20k Rank · ${current.badge.nameEn} (OS 46+)`,
      summaryZh: `VERA20k 最高军衔 · ${current.badge.nameZh}（OS 46+）`,
      summaryDe: `Höchster VERA20k-Rang · ${current.badge.nameDe} (OS 46+)`,
      summaryTh: `ยศสูงสุดของ VERA20k · ${current.badge.nameTh} (OS 46+)`,
      summaryVi: `Cấp hiệu VERA20k cao nhất · ${current.badge.nameVi} (OS 46+)`,
    };
  }

  const next = LAUNCHER_RANK_TIERS[current.tier + 1];
  const floorOs = current.minOs ?? 0;
  const targetOs = next.minOs ?? 18;
  const span = Math.max(1, targetOs - floorOs);
  if (effectiveOs == null) {
    return {
      current,
      next,
      progressPct: 0,
      osNeeded: null,
      isTopRank: false,
      summaryEn: `Play ranked matches to reach OS ${targetOs} (${next.badge.nameEn})`,
      summaryZh: `参加排位赛并达到 OS ${targetOs} 即可晋升${next.badge.nameZh}`,
      summaryDe: `Spiele Ranglistenspiele bis OS ${targetOs} für ${next.badge.nameDe}`,
      summaryTh: `เล่นแมตช์จัดอันดับให้ถึง OS ${targetOs} (${next.badge.nameTh})`,
      summaryVi: `Đấu xếp hạng đạt OS ${targetOs} để lên ${next.badge.nameVi}`,
    };
  }

  const osNeeded = Math.max(0, targetOs - effectiveOs);
  const progressPct = Math.min(100, Math.max(0, Math.round(((effectiveOs - floorOs) / span) * 100)));
  return {
    current,
    next,
    progressPct,
    osNeeded,
    isTopRank: false,
    summaryEn:
      osNeeded > 0
        ? `+${osNeeded.toFixed(1)} OS to ${next.badge.nameEn} (OS ${targetOs})`
        : `Ready for ${next.badge.nameEn} (OS ${targetOs}+)`,
    summaryZh:
      osNeeded > 0
        ? `距 ${next.badge.nameZh}（OS ${targetOs}）还差 +${osNeeded.toFixed(1)} OS`
        : `已达到 ${next.badge.nameZh}（OS ${targetOs}+）晋升线`,
    summaryDe:
      osNeeded > 0
        ? `+${osNeeded.toFixed(1)} OS bis ${next.badge.nameDe} (OS ${targetOs})`
        : `Bereit für ${next.badge.nameDe} (OS ${targetOs}+)`,
    summaryTh:
      osNeeded > 0
        ? `อีก +${osNeeded.toFixed(1)} OS เพื่อเลื่อนเป็น${next.badge.nameTh} (OS ${targetOs})`
        : `พร้อมเลื่อนเป็น${next.badge.nameTh} (OS ${targetOs}+)`,
    summaryVi:
      osNeeded > 0
        ? `Cần +${osNeeded.toFixed(1)} OS để lên ${next.badge.nameVi} (OS ${targetOs})`
        : `Đủ điều kiện lên ${next.badge.nameVi} (OS ${targetOs}+)`,
  };
}

export interface RankProgressInfo {
  current: RankBadgeInfo;
  next: RankBadgeInfo | null;
  progressPct: number;
  osNeeded: number | null;
  isTopRank: boolean;
  summaryEn: string;
  summaryZh: string;
  summaryDe: string;
  summaryTh: string;
  summaryVi: string;
}

export function computeRankProgress(
  os: number | null | undefined,
  badgeInput?: RankBadgeInfo | string | number | null,
  rank?: number | null
): RankProgressInfo {
  const hasOs = typeof os === 'number' && Number.isFinite(os);
  const effectiveOs = hasOs ? Math.max(0, os) : null;
  const current =
    badgeInput != null
      ? resolveRankBadge(badgeInput)
      : effectiveOs != null
        ? badgeFromOs(effectiveOs, rank)
        : RANK_BADGES[0];

  if (current.index >= 9) {
    return {
      current,
      next: null,
      progressPct: 100,
      osNeeded: 0,
      isTopRank: true,
      summaryEn: 'Peak VERA20k Rank · Season #1 Commander in Chief',
      summaryZh: 'VERA20k 最高军衔 · 赛季第一名总司令',
      summaryDe: 'Höchster VERA20k-Rang · Saison-#1 Oberbefehlshaber',
      summaryTh: 'ยศสูงสุดของ VERA20k · อันดับ #1 ผู้บัญชาการสูงสุด',
      summaryVi: 'Cấp hiệu VERA20k cao nhất · Hạng #1 Tổng Tư Lệnh',
    };
  }

  const next = RANK_BADGES[current.index + 1];

  if (next.requiresRankOne) {
    const gap = effectiveOs != null ? Math.max(0, 46 - effectiveOs) : null;
    const pct = rank === 1 && effectiveOs != null && effectiveOs >= 46 ? 100 : effectiveOs != null ? Math.min(95, Math.max(12, Math.round((effectiveOs / 46) * 90))) : 50;
    return {
      current,
      next,
      progressPct: pct,
      osNeeded: gap,
      isTopRank: false,
      summaryEn:
        gap != null && gap > 0
          ? `Reach Rank #1 & OS 46+ (+${gap.toFixed(1)} OS) for ${next.nameEn}`
          : `Claim Season Rank #1 (OS 46+) for ${next.nameEn}`,
      summaryZh:
        gap != null && gap > 0
          ? `冲击赛季第 1 名且 OS 46+（还差 +${gap.toFixed(1)} OS）晋升${next.nameZh}`
          : `冲击赛季第 1 名（OS 46+）即可晋升${next.nameZh}`,
      summaryDe:
        gap != null && gap > 0
          ? `Erreiche Rang #1 & OS 46+ (+${gap.toFixed(1)} OS) für ${next.nameDe}`
          : `Hol dir Saison-Rang #1 (OS 46+) für ${next.nameDe}`,
      summaryTh:
        gap != null && gap > 0
          ? `ขึ้นอันดับ #1 และ OS 46+ (อีก +${gap.toFixed(1)} OS) เพื่อเป็น${next.nameTh}`
          : `ครองอันดับ #1 ของซีซัน (OS 46+) เพื่อเป็น${next.nameTh}`,
      summaryVi:
        gap != null && gap > 0
          ? `Đạt Hạng #1 & OS 46+ (+${gap.toFixed(1)} OS) để lên ${next.nameVi}`
          : `Giành Hạng #1 mùa giải (OS 46+) để lên ${next.nameVi}`,
    };
  }

  const floorOs = current.minOs ?? 0;
  const targetOs = next.minOs ?? 18;
  const span = Math.max(1, targetOs - floorOs);
  if (effectiveOs == null) {
    return {
      current,
      next,
      progressPct: 0,
      osNeeded: null,
      isTopRank: false,
      summaryEn: `Play ranked matches to reach OS ${targetOs} (${next.nameEn})`,
      summaryZh: `参加排位赛并达到 OS ${targetOs} 即可晋升${next.nameZh}`,
      summaryDe: `Spiele Ranglistenspiele bis OS ${targetOs} für ${next.nameDe}`,
      summaryTh: `เล่นแมตช์จัดอันดับให้ถึง OS ${targetOs} (${next.nameTh})`,
      summaryVi: `Đấu xếp hạng đạt OS ${targetOs} để lên ${next.nameVi}`,
    };
  }
  const osNeeded = Math.max(0, targetOs - effectiveOs);
  const progressPct = Math.min(100, Math.max(0, Math.round(((effectiveOs - floorOs) / span) * 100)));
  return {
    current,
    next,
    progressPct,
    osNeeded,
    isTopRank: false,
    summaryEn:
      osNeeded > 0
        ? `+${osNeeded.toFixed(1)} OS to ${next.nameEn} (OS ${targetOs})`
        : `Ready for ${next.nameEn} (OS ${targetOs}+)`,
    summaryZh:
      osNeeded > 0
        ? `距 ${next.nameZh}（OS ${targetOs}）还差 +${osNeeded.toFixed(1)} OS`
        : `已达到 ${next.nameZh}（OS ${targetOs}+）晋升线`,
    summaryDe:
      osNeeded > 0
        ? `+${osNeeded.toFixed(1)} OS bis ${next.nameDe} (OS ${targetOs})`
        : `Bereit für ${next.nameDe} (OS ${targetOs}+)`,
    summaryTh:
      osNeeded > 0
        ? `อีก +${osNeeded.toFixed(1)} OS เพื่อเลื่อนเป็น${next.nameTh} (OS ${targetOs})`
        : `พร้อมเลื่อนเป็น${next.nameTh} (OS ${targetOs}+)`,
    summaryVi:
      osNeeded > 0
        ? `Cần +${osNeeded.toFixed(1)} OS để lên ${next.nameVi} (OS ${targetOs})`
        : `Đủ điều kiện lên ${next.nameVi} (OS ${targetOs}+)`,
  };
}

let badgeSvgUidCounter = 0;

function escAttr(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function chevronMarkup(y: number, uid: number): string {
  return (
    `<path d="M9.5 ${(y + 9.2).toFixed(1)} L24 ${y.toFixed(1)} L38.5 ${(y + 9.2).toFixed(1)} L38.5 ${(y + 14.5).toFixed(1)} L24 ${(y + 5.3).toFixed(1)} L9.5 ${(y + 14.5).toFixed(1)} Z" fill="url(#rb-gold-${uid})" stroke="#4a2602" stroke-width="1.35" stroke-linejoin="round"/>` +
    `<path d="M10.8 ${(y + 9.4).toFixed(1)} L24 ${(y + 1.2).toFixed(1)} L37.2 ${(y + 9.4).toFixed(1)}" fill="none" stroke="#fff8cc" stroke-width="1.15" stroke-linecap="round" opacity="0.9"/>`
  );
}

function diamondMarkup(cx: number, cy: number, r: number, uid: number): string {
  return (
    `<g transform="translate(${cx},${cy})">` +
    `<polygon points="0,${-r} ${r},0 0,${r} ${-r},0" fill="url(#rb-gold-${uid})" stroke="#432102" stroke-width="1.35" stroke-linejoin="round"/>` +
    `<polygon points="0,${(-r + 1.3).toFixed(1)} ${(r - 1.3).toFixed(1)},0 0,0" fill="#fff8cc" opacity="0.72"/>` +
    `<polygon points="0,${(-r + 1.3).toFixed(1)} 0,0 ${(-r + 1.3).toFixed(1)},0" fill="#ffe678" opacity="0.85"/>` +
    `<polygon points="0,${(r - 1.3).toFixed(1)} ${(r - 1.3).toFixed(1)},0 0,0" fill="#a85604" opacity="0.65"/>` +
    `</g>`
  );
}

function sixStarMarkup(cx: number, cy: number, rOuter: number, uid: number): string {
  const rInner = rOuter * 0.48;
  const pts: string[] = [];
  for (let i = 0; i < 12; i++) {
    const a = (Math.PI / 6) * i - Math.PI / 2;
    const r = i % 2 === 0 ? rOuter : rInner;
    pts.push(`${(cx + Math.cos(a) * r).toFixed(2)},${(cy + Math.sin(a) * r).toFixed(2)}`);
  }
  return (
    `<polygon points="${pts.join(' ')}" fill="url(#rb-star-${uid})" stroke="#4f2c02" stroke-width="1.2" stroke-linejoin="round"/>` +
    `<circle cx="${cx}" cy="${cy}" r="${(rOuter * 0.24).toFixed(2)}" fill="#ffffff" opacity="0.7"/>`
  );
}

export interface RenderRankBadgeOptions {
  lang?: UiLang;
  title?: string;
  className?: string;
}

/**
 * Renders one of the 10 modernized HD metallic-glass Yuri's Revenge / VERA20k
 * rank badges as a crisp inline SVG with unique gradient IDs.
 */
export function renderRankBadgeSvg(
  badgeOrInput: RankBadgeInfo | string | number | null | undefined,
  size = 18,
  opts: RenderRankBadgeOptions = {}
): string {
  const info = resolveRankBadge(badgeOrInput);
  const id = info.index;
  const uid = ++badgeSvgUidCounter;
  const px = Math.max(12, Math.round(size));
  const label = opts.title || rankBadgeLabel(info, opts.lang || 'en');
  const safeLabel = escAttr(label);
  const extraClass = opts.className ? ` ${escAttr(opts.className)}` : '';

  let bg = '';
  let emblem = '';
  let rimStroke = '#9be5ff';

  if (id <= 2) {
    rimStroke = '#a7f3a0';
    bg =
      `<rect x="3" y="3" width="42" height="42" rx="5.5" fill="url(#rb-green-${uid})"/>` +
      `<rect x="4.5" y="4.5" width="39" height="19" rx="4" fill="url(#rb-sheen-${uid})" opacity="0.45"/>`;
    if (id === 0) emblem = chevronMarkup(17, uid);
    if (id === 1) emblem = chevronMarkup(12.2, uid) + chevronMarkup(21.6, uid);
    if (id === 2)
      emblem = chevronMarkup(8.2, uid) + chevronMarkup(16.8, uid) + chevronMarkup(25.4, uid);
  } else if (id <= 5) {
    rimStroke = '#d8e6ff';
    bg =
      `<g clip-path="url(#rb-clip-${uid})">` +
      `<rect x="3" y="3" width="20.5" height="42" fill="url(#rb-blue-${uid})"/>` +
      `<rect x="24.5" y="3" width="20.5" height="42" fill="url(#rb-red-${uid})"/>` +
      `<rect x="23" y="3" width="2" height="42" fill="#091322" opacity="0.9"/>` +
      `<rect x="4.5" y="4.5" width="39" height="19" rx="4" fill="url(#rb-sheen-${uid})" opacity="0.42"/>` +
      `</g>`;
    if (id === 3) emblem = diamondMarkup(24, 24, 9.4, uid);
    if (id === 4) emblem = diamondMarkup(14.5, 24, 7.6, uid) + diamondMarkup(33.5, 24, 7.6, uid);
    if (id === 5)
      emblem =
        diamondMarkup(24, 15.2, 7.2, uid) +
        diamondMarkup(14.5, 29.8, 7.2, uid) +
        diamondMarkup(33.5, 29.8, 7.2, uid);
  } else if (id <= 8) {
    rimStroke = '#9be8ff';
    bg =
      `<g clip-path="url(#rb-clip-${uid})">` +
      `<rect x="3" y="3" width="42" height="42" fill="url(#rb-teal-${uid})"/>` +
      `<rect x="13.2" y="3" width="2" height="42" fill="#043347" opacity="0.55"/>` +
      `<rect x="15.2" y="3" width="1.1" height="42" fill="#9cf1ff" opacity="0.35"/>` +
      `<rect x="32.8" y="3" width="2" height="42" fill="#043347" opacity="0.55"/>` +
      `<rect x="31.7" y="3" width="1.1" height="42" fill="#9cf1ff" opacity="0.35"/>` +
      `<rect x="4.5" y="4.5" width="39" height="19" rx="4" fill="url(#rb-sheen-${uid})" opacity="0.4"/>` +
      `</g>`;
    if (id === 6) emblem = sixStarMarkup(24, 24, 8.6, uid);
    if (id === 7)
      emblem =
        sixStarMarkup(24, 15.2, 6.8, uid) +
        sixStarMarkup(15.2, 30.8, 6.8, uid) +
        sixStarMarkup(32.8, 30.8, 6.8, uid);
    if (id === 8)
      emblem =
        sixStarMarkup(24, 12.2, 6.1, uid) +
        sixStarMarkup(13.2, 22.2, 5.9, uid) +
        sixStarMarkup(34.8, 22.2, 5.9, uid) +
        sixStarMarkup(16.8, 34.4, 5.9, uid) +
        sixStarMarkup(31.2, 34.4, 5.9, uid);
  } else {
    rimStroke = '#f8df8c';
    bg =
      `<g clip-path="url(#rb-clip-${uid})">` +
      `<rect x="3" y="3" width="42" height="15.5" fill="url(#rb-purple-${uid})"/>` +
      `<rect x="3" y="18.5" width="42" height="26.5" fill="url(#rb-amber-${uid})"/>` +
      `<rect x="3" y="17.8" width="42" height="1.6" fill="#29123a" opacity="0.65"/>` +
      `<rect x="4.5" y="4.5" width="39" height="17" rx="4" fill="url(#rb-sheen-${uid})" opacity="0.36"/>` +
      `</g>`;
    emblem =
      `<g stroke="#3d2004" stroke-width="1.05" stroke-linejoin="round">` +
      `<path d="M21 21 L7.2 15.6 L8.6 19.8 L11.2 21.2 L8.8 23.2 L12.6 25.0 L11.4 27.4 L19.8 26.8 Z" fill="url(#rb-wing-${uid})"/>` +
      `<path d="M27 21 L40.8 15.6 L39.4 19.8 L36.8 21.2 L39.2 23.2 L35.4 25.0 L36.6 27.4 L28.2 26.8 Z" fill="url(#rb-wing-${uid})"/>` +
      `<path d="M10.2 17.7 L19.2 21.6 M11.4 21.8 L19.2 23.8 M13.4 25.3 L19.6 25.8" stroke="#c88d1e" stroke-width="0.9" fill="none" opacity="0.85"/>` +
      `<path d="M37.8 17.7 L28.8 21.6 M36.6 21.8 L28.8 23.8 M34.6 25.3 L28.4 25.8" stroke="#c88d1e" stroke-width="0.9" fill="none" opacity="0.85"/>` +
      `<path d="M19.8 31.8 L24 41.2 L28.2 31.8 Z" fill="url(#rb-gold-${uid})"/>` +
      `<path d="M20.2 19.5 Q24 17.6 27.8 19.5 L29 29.8 Q24 34.4 19 29.8 Z" fill="url(#rb-gold-${uid})"/>` +
      `<path d="M21.8 22.0 L24 20.6 L26.2 22.0 L26.6 27.6 Q24 30.2 21.4 27.6 Z" fill="#fff7d6" opacity="0.72" stroke="none"/>` +
      `<path d="M21.6 18.6 C21.2 13.8 22.8 10.6 25.8 10.8 C27.2 10.9 28.1 12.0 27.6 13.2 C26.6 13.0 25.9 13.5 25.8 14.3 C26.5 15.8 26.5 17.4 26.2 18.8 Z" fill="#ffffff"/>` +
      `<path d="M26.9 11.7 L29.4 12.6 L27.0 13.6 Z" fill="#f59e0b"/>` +
      `<circle cx="25.2" cy="12.2" r="0.85" fill="#1e1b24" stroke="none"/>` +
      `</g>`;
  }

  return (
    `<svg class="rank-badge-svg shrink-0 inline-block align-middle${extraClass}" data-rank-badge="${id}" data-rank-name="${escAttr(info.nameEn)}" width="${px}" height="${px}" viewBox="0 0 48 48" role="img" aria-label="${safeLabel}">` +
    `<title>${safeLabel}</title>` +
    `<defs>` +
    `<clipPath id="rb-clip-${uid}"><rect x="3" y="3" width="42" height="42" rx="5.5"/></clipPath>` +
    `<linearGradient id="rb-sheen-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ffffff" stop-opacity="0.75"/><stop offset="100%" stop-color="#ffffff" stop-opacity="0"/></linearGradient>` +
    `<linearGradient id="rb-gold-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#fff4a8"/><stop offset="42%" stop-color="#f7be2e"/><stop offset="100%" stop-color="#b96405"/></linearGradient>` +
    `<linearGradient id="rb-star-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ffffff"/><stop offset="35%" stop-color="#fff078"/><stop offset="100%" stop-color="#e59b0c"/></linearGradient>` +
    `<linearGradient id="rb-wing-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ffffff"/><stop offset="58%" stop-color="#f7ebd2"/><stop offset="100%" stop-color="#e6b655"/></linearGradient>` +
    `<linearGradient id="rb-green-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#22c445"/><stop offset="55%" stop-color="#0f8f29"/><stop offset="100%" stop-color="#084f17"/></linearGradient>` +
    `<linearGradient id="rb-blue-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#2d95ff"/><stop offset="55%" stop-color="#0d63cf"/><stop offset="100%" stop-color="#063175"/></linearGradient>` +
    `<linearGradient id="rb-red-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#ff4949"/><stop offset="55%" stop-color="#dc1919"/><stop offset="100%" stop-color="#7c0a0a"/></linearGradient>` +
    `<linearGradient id="rb-teal-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#23b9e2"/><stop offset="55%" stop-color="#0a7da6"/><stop offset="100%" stop-color="#05415e"/></linearGradient>` +
    `<linearGradient id="rb-purple-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#9e74c9"/><stop offset="100%" stop-color="#5e3a87"/></linearGradient>` +
    `<linearGradient id="rb-amber-${uid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#f7b731"/><stop offset="100%" stop-color="#c97409"/></linearGradient>` +
    `</defs>` +
    `<rect x="1.2" y="1.2" width="45.6" height="45.6" rx="7" fill="#040b16" stroke="#0b1d36" stroke-width="1.2"/>` +
    bg +
    `<rect x="3" y="3" width="42" height="42" rx="5.5" fill="none" stroke="${rimStroke}" stroke-opacity="0.58" stroke-width="1.35"/>` +
    `<rect x="4.4" y="4.4" width="39.2" height="39.2" rx="4.2" fill="none" stroke="#040c18" stroke-opacity="0.45" stroke-width="0.9"/>` +
    emblem +
    `</svg>`
  );
}
