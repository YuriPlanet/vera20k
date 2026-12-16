import type { PlayPreferences } from '../backend/tauriBridge';
import { normalizeUpgradeCrateLimit } from '../features/onlineCompat';
import { speedCodeToLabel, speedLabelToCode } from '../ui/rosterAndLobbyFormat';
import { isSpeed } from './matchDefaults';
import { COUNTRIES, PLAYER_COLORS } from './catalog';
import { freshRoomOptions, state, type ActiveRoomOptions } from './store';

export const credits = [5000, 10000, 15000, 20000, 30000, 50000, 100000];
export const units = [0, 5, 10, 15, 25];

// A room snapshot can belong to someone else. Only remember locally edited
// host controls and copy individual fields accepted by the room editor.
export function roomPreferences(saved: unknown): ActiveRoomOptions {
  const clean = freshRoomOptions();
  if (!saved || typeof saved !== 'object') return clean;
  const source = saved as Partial<ActiveRoomOptions>;
  for (const key of Object.keys(clean) as (keyof ActiveRoomOptions)[]) {
    const value = source[key];
    if (typeof clean[key] === 'boolean' && typeof value === 'boolean') Object.assign(clean, { [key]: value });
  }
  if (typeof source.speed === 'string') clean.speed = speedCodeToLabel(speedLabelToCode(source.speed));
  if (credits.includes(Number(source.credits))) clean.credits = Number(source.credits);
  if (units.includes(Number(source.unitCount))) clean.unitCount = Number(source.unitCount);
  if (Number.isInteger(source.techLevel) && source.techLevel! >= 1 && source.techLevel! <= 10) clean.techLevel = source.techLevel!;
  if (Number.isInteger(source.superweaponLimit) && source.superweaponLimit! >= 2 && source.superweaponLimit! <= 20) {
    clean.superweaponLimit = source.superweaponLimit!;
  }
  clean.upgradeCrateLimit = normalizeUpgradeCrateLimit(source.upgradeCrateLimit);
  for (const key of Object.keys(clean.bans) as (keyof typeof clean.bans)[]) {
    clean.bans[key] = source.bans?.[key] === true;
  }
  clean.fixOriginalBugs = false;
  clean.unitRebalance = false;
  clean.retailPathfinding = false;
  clean.wasmBudget = 0;
  clean.automationAllowed = false;
  return clean;
}

export const pages = {
  home: 'home',
  campaign: 'campaign', skirmish: 'skirmish', lobbies: 'multiplayer', quickmatch: 'multiplayer',
  watch: 'multiplayer', leaderboard: 'multiplayer', profile: 'multiplayer',
  maps: 'library', mods: 'library', badges: 'library', replays: 'replays',
} as const;

export function isPage(value: unknown): value is keyof typeof pages {
  return typeof value === 'string' && Object.hasOwn(pages, value);
}

export function hydratePreferences(saved: PlayPreferences = {}) {
  const campaign = state.campaign;
  campaign.gameSpeed = isSpeed(saved.campaignSpeed) ? saved.campaignSpeed : null;
  const level = saved.campaignDifficulty;
  campaign.difficulty = level === 0 || level === 1 || level === 2 ? level : null;
  campaign.cheats = typeof saved.campaignCheats === 'boolean' ? saved.campaignCheats : null;
  state.skirmish.cheats = typeof saved.skirmishCheats === 'boolean' ? saved.skirmishCheats : null;
  if (saved.campaignScenario) {
    campaign.selectedScenario = saved.campaignScenario;
    campaign.selectedCampaignId = '';
  }
  state.hostRules = roomPreferences(saved.hostRules);
  if (saved.quickMatchCountry && COUNTRIES.some(country => country === saved.quickMatchCountry)) {
    state.qm.country = saved.quickMatchCountry;
  }
  const color = saved.quickMatchColor;
  if (typeof color === 'number' && Number.isInteger(color) && PLAYER_COLORS[color]) state.qm.colorIdx = color;
  state.lastPage = isPage(saved.lastPage) ? saved.lastPage : null;
}

export function playPreferences(): PlayPreferences {
  return {
    campaignSpeed: state.campaign.gameSpeed, campaignDifficulty: state.campaign.difficulty,
    campaignCheats: state.campaign.cheats, skirmishCheats: state.skirmish.cheats,
    quickMatchCountry: state.qm.country, quickMatchColor: state.qm.colorIdx,
    campaignScenario: state.campaign.selectedScenario, hostRules: state.hostRules, lastPage: state.lastPage,
  };
}
