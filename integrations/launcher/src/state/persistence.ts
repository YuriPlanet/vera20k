import { clampAudioVolume } from '../features/audioCues';
import { normalizeAvatarId, resolveAvatarUrl } from '../features/avatars';
import { recordRecentMapList, saveLocalRecentMaps } from '../features/mapLibraryTools';
import { DEFAULT_MENU_MUSIC_VOLUME, clampMenuMusicVolume } from '../features/menuMusic';
import {
  DEFAULT_RMG_ADVANCED,
  RMG_HISTORY_MAX,
  normalizeTranslateLang,
} from '../features/rmgAndChat';
import { wireNameToAiDifficulty } from '../features/teamTools';
import { detectSystemUiLang, normalizeUiLang, type UiLang } from '../i18n/translations';
import {
  DEFAULT_AUDIO_CUE_EVENTS,
  DEFAULT_ENGINE_SETTINGS,
  isTauriRuntime,
  saveConfig,
  type LauncherConfig,
  type SavedMapSeed,
  type SavedSkirmishSetup,
} from '../backend/tauriBridge';
import { state } from './store';
import { isSpeed } from './matchDefaults';
import { hydratePreferences, isPage, pages, playPreferences } from './playPreferences';
import { playText } from '../features/playText';
import { applyUiScale, normalizeBackdropMode, showToast } from '../ui/dom';

export function currentAvatarUrl(): string {
  return resolveAvatarUrl(state.user.avatarId);
}

export function buildSavedSkirmishSetup(): SavedSkirmishSetup {
  const sk = state.skirmish;
  return {
    mapPath: sk.mapPath,
    teamsCount: sk.teamsCount,
    gameMode: sk.gameMode,
    gameSpeed: sk.gameSpeed ?? undefined,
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
    seats: sk.seats.slice(0, 120).map((s) => ({
      id: s.id,
      name: s.name,
      isAi: s.isAi,
      sideIndex: s.sideIndex,
      colorIndex: s.colorIndex,
      team: s.team,
      start: s.start,
      aiDifficulty: s.aiDifficulty,
    })),
  };
}

export function hydrateSkirmishSetup(saved: SavedSkirmishSetup): void {
  const sk = state.skirmish;
  if (typeof saved.mapPath === 'string') sk.mapPath = saved.mapPath;
  if (typeof saved.teamsCount === 'number' && saved.teamsCount >= 0 && saved.teamsCount <= 15) {
    sk.teamsCount = saved.teamsCount;
  }
  if (typeof saved.gameMode === 'number' && saved.gameMode >= 1 && saved.gameMode <= 9) {
    sk.gameMode = saved.gameMode;
  }
  sk.gameSpeed = isSpeed(saved.gameSpeed) ? saved.gameSpeed : null;
  if (typeof saved.credits === 'number' && saved.credits > 0) sk.credits = saved.credits;
  if (typeof saved.unitCount === 'number' && saved.unitCount >= 0) sk.unitCount = saved.unitCount;
  if (typeof saved.techLevel === 'number' && saved.techLevel >= 1 && saved.techLevel <= 10) {
    sk.techLevel = saved.techLevel;
  }
  sk.shortGame = Boolean(saved.shortGame);
  sk.superweapons = Boolean(saved.superweapons);
  sk.mcvRepacks = Boolean(saved.mcvRepacks);
  sk.bases = Boolean(saved.bases);
  sk.crates = Boolean(saved.crates);
  sk.bridgeDestroy = Boolean(saved.bridgeDestroy);
  sk.buildOffAlly = Boolean(saved.buildOffAlly);
  sk.fogOfWar = Boolean(saved.fogOfWar);
  sk.multiEngineer = Boolean(saved.multiEngineer);
  sk.harvesterTruce = Boolean(saved.harvesterTruce);
  sk.alliesAllowed = Boolean(saved.alliesAllowed);
  if (Array.isArray(saved.seats) && saved.seats.length > 0) {
    const clean = saved.seats.slice(0, 120).map((s, idx) => ({
      id: typeof s.id === 'string' && s.id ? s.id : s.isAi ? `sk-ai-${idx}` : 'sk-human',
      name: typeof s.name === 'string' && s.name ? s.name : s.isAi ? `VERA AI #${idx}` : state.user.name,
      isAi: Boolean(s.isAi),
      sideIndex: typeof s.sideIndex === 'number' ? s.sideIndex : -1,
      colorIndex: typeof s.colorIndex === 'number' && s.colorIndex >= 0 ? s.colorIndex : idx % 8,
      team: typeof s.team === 'number' && s.team >= -1 && s.team < 15 ? s.team : -1,
      start: typeof s.start === 'number' && s.start >= 0 ? s.start : 0,
      aiDifficulty: wireNameToAiDifficulty(s.aiDifficulty),
    }));
    if (clean.some((s) => !s.isAi)) {
      sk.seats = clean;
    }
  }
}

let skirmishPersistTimer: ReturnType<typeof setTimeout> | null = null;

export function persistConfig(): Promise<void> {
  return saveConfig({
    // A preference save during startup must preserve the existing path
    // without making it available for launches before verification.
    veraBin: state.engine.veraBin ?? state.engine.restoringVeraBin,
    ra2Dir: state.engine.ra2Dir,
    playerName: state.user.name,
    avatarId: state.user.avatarId,
    uiLang: state.savedUiLang,
    translateLang: state.translateLang,
    activeMod: state.user.activeMod,
    originalGame: state.user.originalGame,
    customMapsDir: state.engine.customMapsDir,
    hideOnLaunch: state.engine.hideOnLaunch,
    lobbyUrl: state.online.lobbyUrl,
    backdropMode: state.engine.backdropMode,
    pauseBackdropInGame: state.engine.pauseBackdropInGame,
    uiScale: state.engine.uiScale,
    engineSettings: { ...state.engine.engineSettings },
    skirmishPresets: state.skirmishPresets,
    skirmishSetup: buildSavedSkirmishSetup(),
    playPreferences: playPreferences(),
    favoriteMaps: state.favoriteMaps,
    recentMaps: state.recentMaps,
    favoriteReplays: state.favoriteReplays,
    savedMapSeeds: state.savedMapSeeds,
    autoCheckUpdates: state.engine.autoCheckUpdates,
    shareLauncherCounts: state.engine.shareLauncherCounts,
    skippedEngineVersion: state.engine.skippedEngineVersion,
    skippedLauncherVersion: state.engine.skippedLauncherVersion,
    discordRpcEnabled: state.engine.discordRpcEnabled,
    discordAppId: state.engine.discordAppId,
    audioCuesEnabled: state.engine.audioCuesEnabled,
    audioCuesVolume: clampAudioVolume(state.engine.audioCuesVolume),
    audioCuesOnlyWhenUnfocused: state.engine.audioCuesOnlyWhenUnfocused,
    desktopAlertsEnabled: state.engine.desktopAlertsEnabled,
    uiClickSoundsEnabled: state.engine.uiClickSoundsEnabled,
    audioCueEvents: { ...state.engine.audioCueEvents },
    menuMusicEnabled: state.engine.menuMusicEnabled,
    menuMusicVolume: clampMenuMusicVolume(state.engine.menuMusicVolume),
    menuMusicExtraTracks: state.engine.menuMusicExtraTracks,
  }).catch(() => {
    showToast(playText('saveError'), 'warning');
  });
}

export function scheduleSkirmishPersist(): void {
  if (!isTauriRuntime()) return;
  if (skirmishPersistTimer !== null) clearTimeout(skirmishPersistTimer);
  skirmishPersistTimer = setTimeout(() => {
    skirmishPersistTimer = null;
    void persistConfig();
  }, 220);
}

export function recordRecentMap(mapPath: string | null | undefined): void {
  const next = recordRecentMapList(state.recentMaps, mapPath);
  if (
    next.length === state.recentMaps.length &&
    next.every((p, idx) => p === state.recentMaps[idx])
  ) {
    return;
  }
  state.recentMaps = next;
  saveLocalRecentMaps(next);
  if (isTauriRuntime()) {
    void persistConfig();
  }
}

export function bookmarkRandomSeed(seedEntry: SavedMapSeed): void {
  const existingIdx = state.savedMapSeeds.findIndex((s) => s.code === seedEntry.code);
  if (existingIdx >= 0) {
    state.savedMapSeeds[existingIdx] = seedEntry;
  } else {
    state.savedMapSeeds.unshift(seedEntry);
    if (state.savedMapSeeds.length > 40) state.savedMapSeeds.length = 40;
  }
  void persistConfig();
}

export function hydrateLauncherConfig(
  cfg: LauncherConfig | null,
  urlView: string | null,
  parsedUrlLang: UiLang | null,
  onPreloadUiClicks: () => void
): void {
  if (!cfg) {
    state.savedUiLang = null;
    if (!parsedUrlLang) {
      state.lang = detectSystemUiLang();
      document.documentElement.lang = state.lang;
    }
    return;
  }
  state.engine.restoringVeraBin = cfg.veraBin;
  state.engine.ra2Dir = cfg.ra2Dir;
  state.engine.customMapsDir = cfg.customMapsDir ?? null;
  state.engine.hideOnLaunch = cfg.hideOnLaunch ?? false;
  state.engine.autoCheckUpdates = cfg.autoCheckUpdates ?? true;
  state.engine.shareLauncherCounts = cfg.shareLauncherCounts === true;
  state.engine.skippedEngineVersion = cfg.skippedEngineVersion ?? null;
  state.engine.skippedLauncherVersion = cfg.skippedLauncherVersion ?? null;
  state.engine.discordRpcEnabled = cfg.discordRpcEnabled ?? true;
  state.engine.discordAppId = cfg.discordAppId ?? null;
  state.engine.audioCuesEnabled = cfg.audioCuesEnabled ?? true;
  state.engine.audioCuesVolume = clampAudioVolume(cfg.audioCuesVolume ?? 70);
  state.engine.audioCuesOnlyWhenUnfocused = cfg.audioCuesOnlyWhenUnfocused ?? false;
  state.engine.desktopAlertsEnabled = cfg.desktopAlertsEnabled ?? true;
  state.engine.uiClickSoundsEnabled = cfg.uiClickSoundsEnabled ?? true;
  if (state.engine.audioCuesEnabled && state.engine.uiClickSoundsEnabled) {
    onPreloadUiClicks();
  }
  state.engine.audioCueEvents = {
    ...DEFAULT_AUDIO_CUE_EVENTS,
    ...(cfg.audioCueEvents || {}),
  };
  state.engine.menuMusicEnabled = cfg.menuMusicEnabled ?? true;
  state.engine.menuMusicVolume = clampMenuMusicVolume(
    cfg.menuMusicVolume ?? DEFAULT_MENU_MUSIC_VOLUME
  );
  state.engine.menuMusicExtraTracks = Boolean(cfg.menuMusicExtraTracks ?? false);
  state.engine.backdropMode = normalizeBackdropMode(cfg.backdropMode);
  state.engine.pauseBackdropInGame = cfg.pauseBackdropInGame ?? true;
  state.engine.engineSettings = {
    ...DEFAULT_ENGINE_SETTINGS,
    ...(cfg.engineSettings || {}),
  };
  state.skirmishPresets = Array.isArray(cfg.skirmishPresets) ? cfg.skirmishPresets : [];
  if (cfg.skirmishSetup) {
    hydrateSkirmishSetup(cfg.skirmishSetup);
  }
  hydratePreferences(cfg.playPreferences);
  if (!urlView && isPage(state.lastPage)) {
    state.topSection = pages[state.lastPage];
    state.subTab = state.lastPage;
  }
  state.favoriteMaps = Array.isArray(cfg.favoriteMaps) ? cfg.favoriteMaps : [];
  state.recentMaps = Array.isArray(cfg.recentMaps)
    ? cfg.recentMaps.filter((p): p is string => typeof p === 'string' && p.trim().length > 0)
    : [];
  saveLocalRecentMaps(state.recentMaps);
  state.favoriteReplays = Array.isArray(cfg.favoriteReplays) ? cfg.favoriteReplays : [];
  state.savedMapSeeds = Array.isArray(cfg.savedMapSeeds) ? cfg.savedMapSeeds : [];
  state.rmgHistory = state.savedMapSeeds.slice(0, RMG_HISTORY_MAX).map((s) => ({
    code: s.code,
    label: s.label,
    seed: s.seed,
    players: s.players,
    size: 2,
    mapType: 3,
    theater: 0,
    time: 1,
    resources: 1,
    fairStarts: true,
    useAdvanced: false,
    advanced: { ...DEFAULT_RMG_ADVANCED },
    mapPath: s.mapPath ?? null,
    createdEpochMs: s.createdEpochMs,
  }));
  applyUiScale(cfg.uiScale ?? 100);
  if (cfg.lobbyUrl && cfg.lobbyUrl.trim()) {
    state.online.lobbyUrl = cfg.lobbyUrl.trim().replace(/\/+$/, '');
  }
  state.user.name = cfg.playerName || state.user.name;
  state.user.avatarId = normalizeAvatarId(cfg.avatarId);
  const humanSeat = state.skirmish.seats.find((s) => !s.isAi);
  if (humanSeat) humanSeat.name = state.user.name;
  state.user.activeMod = cfg.activeMod ?? null;
  state.user.originalGame = cfg.originalGame === true;
  state.discord.preferencesLoaded = true;
  const parsedCfgLang = normalizeUiLang(cfg.uiLang);
  state.savedUiLang = parsedCfgLang;
  if (!parsedUrlLang) {
    state.lang = parsedCfgLang ?? detectSystemUiLang();
  }
  state.translateLang = normalizeTranslateLang(cfg.translateLang || state.translateLang);
  document.documentElement.lang = state.lang;
}
