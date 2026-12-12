import type { SkirmishPreset } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export interface BuiltinSkirmishPreset extends SkirmishPreset {
  nameZh: string;
  nameDe: string;
  nameTh: string;
  nameVi: string;
  builtin: true;
}

export const BUILTIN_SKIRMISH_PRESETS: BuiltinSkirmishPreset[] = [
  {
    id: 'builtin-competitive',
    name: 'Competitive Standard',
    nameZh: '竞技标准',
    nameDe: 'Turnier-Standard',
    nameTh: 'มาตรฐานแข่งขัน',
    nameVi: 'Tiêu Chuẩn Giải Đấu',
    builtin: true,
    gameMode: 1,
    gameSpeed: 0,
    credits: 10000,
    unitCount: 0,
    techLevel: 10,
    shortGame: true,
    superweapons: false,
    mcvRepacks: true,
    bases: true,
    crates: false,
    bridgeDestroy: true,
    buildOffAlly: false,
    fogOfWar: false,
    multiEngineer: true,
    harvesterTruce: false,
    alliesAllowed: true,
  },
  {
    id: 'builtin-fast-chaos',
    name: 'Fast Chaos',
    nameZh: '极速狂潮',
    nameDe: 'Schnelles Chaos',
    nameTh: 'ศึกตะลุมบอนความเร็วสูง',
    nameVi: 'Hỗn Chiến Tốc Độ Cao',
    builtin: true,
    gameMode: 1,
    gameSpeed: 0,
    credits: 30000,
    unitCount: 15,
    techLevel: 10,
    shortGame: true,
    superweapons: true,
    mcvRepacks: true,
    bases: true,
    crates: true,
    bridgeDestroy: true,
    buildOffAlly: true,
    fogOfWar: false,
    multiEngineer: false,
    harvesterTruce: false,
    alliesAllowed: true,
  },
  {
    id: 'builtin-no-sw',
    name: 'No Superweapons',
    nameZh: '禁超武经典',
    nameDe: 'Ohne Superwaffen',
    nameTh: 'ปิดอาวุธพิเศษ',
    nameVi: 'Không Siêu Vũ Khí',
    builtin: true,
    gameMode: 1,
    gameSpeed: 0,
    credits: 10000,
    unitCount: 10,
    techLevel: 10,
    shortGame: true,
    superweapons: false,
    mcvRepacks: true,
    bases: true,
    crates: false,
    bridgeDestroy: true,
    buildOffAlly: false,
    fogOfWar: false,
    multiEngineer: false,
    harvesterTruce: false,
    alliesAllowed: true,
  },
];

export interface SkirmishRulesShape {
  gameMode: number;
  gameSpeed: number;
  credits: number;
  unitCount: number;
  techLevel: number;
  shortGame: boolean;
  superweapons: boolean;
  mcvRepacks: boolean;
  bases: boolean;
  crates: boolean;
  bridgeDestroy: boolean;
  buildOffAlly: boolean;
  fogOfWar: boolean;
  multiEngineer: boolean;
  harvesterTruce: boolean;
  alliesAllowed: boolean;
}

export function applyPresetToSkirmish(
  target: Omit<SkirmishRulesShape, 'gameSpeed'> & { gameSpeed: number | null },
  preset: SkirmishPreset,
): void {
  target.gameMode = preset.gameMode;
  target.gameSpeed = preset.gameSpeed;
  target.credits = preset.credits;
  target.unitCount = preset.unitCount;
  target.techLevel = preset.techLevel;
  target.shortGame = preset.shortGame;
  target.superweapons = preset.superweapons;
  target.mcvRepacks = preset.mcvRepacks;
  target.bases = preset.bases;
  target.crates = preset.crates;
  target.bridgeDestroy = preset.bridgeDestroy;
  target.buildOffAlly = preset.buildOffAlly;
  target.fogOfWar = preset.fogOfWar;
  target.multiEngineer = preset.multiEngineer;
  target.harvesterTruce = preset.harvesterTruce;
  target.alliesAllowed = preset.alliesAllowed;
}

export function createPresetFromSkirmish(name: string, sk: SkirmishRulesShape): SkirmishPreset {
  return {
    id: `custom-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
    name: name.trim().slice(0, 40),
    gameMode: sk.gameMode,
    gameSpeed: sk.gameSpeed,
    credits: sk.credits,
    unitCount: sk.unitCount,
    techLevel: sk.techLevel,
    shortGame: sk.shortGame,
    superweapons: sk.superweapons,
    mcvRepacks: sk.mcvRepacks,
    bases: sk.bases,
    crates: sk.crates,
    bridgeDestroy: sk.bridgeDestroy,
    buildOffAlly: sk.buildOffAlly,
    fogOfWar: sk.fogOfWar,
    multiEngineer: sk.multiEngineer,
    harvesterTruce: sk.harvesterTruce,
    alliesAllowed: sk.alliesAllowed,
  };
}

export function presetLabel(preset: SkirmishPreset | BuiltinSkirmishPreset, lang: UiLang): string {
  if ('builtin' in preset && preset.builtin) {
    return pickLang(lang, preset.name, preset.nameZh, preset.nameDe, preset.nameTh, preset.nameVi);
  }
  return preset.name;
}
