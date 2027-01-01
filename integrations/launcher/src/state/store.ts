import { readView } from '../features/mapBrowser';
import { DEFAULT_SKIRMISH_RULES } from '../features/presets';
import type { BackdropMode } from '../earth/spinningEarth';
import type { LastLaunchMeta } from '../features/postMatch';
import type { MatchDefaults } from '../backend/gameOptions';
import { DEFAULT_MENU_MUSIC_VOLUME } from '../features/menuMusic';
import type { UpdatesUiState } from '../features/updateModal';
import { DEFAULT_UI_LANG, I18N, detectSystemUiLang, pickLang, type UiLang } from '../i18n/translations';
import { loadLocalRecentMaps, type MapSortMode } from '../features/mapLibraryTools';
import {
  DEFAULT_AUDIO_CUE_EVENTS,
  DEFAULT_ENGINE_SETTINGS,
  isSimulatedLobby,
  isTauriRuntime,
  type AudioCueEvents,
  type DeepLinkAction,
  type DiscordRpcStatus,
  type EngineExitEvent,
  type EngineRunningState,
  type EngineSettings,
  type HdMapPreview,
  type LobbyChannelSummary,
  type LobbyLeaderboardResponse,
  type LobbyMatchSummary,
  type LobbyPlayerProfile,
  type LobbyStatsResponse,
  type LocalMapEntry,
  type LocalModCatalog,
  type LocalReplayEntry,
  type MapCardPreview,
  type OnlineMapCatalogResponse,
  type ProbeResult,
  type RejoinOffer,
  type RememberedInfo,
  type RetailArchiveStatus,
  type RoomMapProbeResult,
  type SavedMapSeed,
  type SkirmishPreset,
} from '../backend/tauriBridge';
import { DEFAULT_AVATAR_ID, loadLocalPreviewAvatarId } from '../features/avatars';
import { loadCampaignMedals, type CampaignMedalsMap } from '../features/campaignMeta';
import {
  loadAchievementRecord,
  type AchievementCategory,
  type AchievementRecord,
} from '../features/achievementBadges';
import { ONLINE_MAP_CATEGORIES, type RmgHistoryEntry } from '../features/rmgAndChat';
import {
  getStockRoomModeById,
  getStockRoomModeByName,
  type ChatMessage,
  type DemoModEntry,
  type DemoOnlinePlayer,
  type DemoReplayEntry,
  type HostMapDraft,
  type LadderPlayerEntry,
  type OnlineMemberEntry,
  type OnlineRoomMember,
  type QuickMatchPairing,
  type ResumableMatchInfo,
  type RoomQueueItem,
  type RoomSeat,
  type RoomSpectator,
  type RoomSummary,
  type SkirmishSeat,
  type StockRoomMode,
} from './catalog';

export interface LauncherEngineState {
  matchDefaults: (MatchDefaults & { target: string }) | null;
  veraBin: string | null;
  rejectedVeraBin: string | null;
  restoringVeraBin: string | null;
  ra2Dir: string | null;
  ra2Valid: boolean;
  isAppBundle: boolean;
  veraDataDir: string | null;
  customMapsDir: string | null;
  retailArchives: RetailArchiveStatus[];
  preflightBannerDismissed: boolean;
  versionStr: string | null;
  liveProbeJson: ProbeResult | null;
  probing: boolean;
  checkingMod?: string | null;
  modError?: string;
  importingMod?: boolean;
  showRawProbe: boolean;
  hideOnLaunch: boolean;
  autoCheckUpdates: boolean;
  shareLauncherCounts: boolean;
  skippedEngineVersion: string | null;
  skippedLauncherVersion: string | null;
  discordRpcEnabled: boolean;
  discordAppId: string | null;
  audioCuesEnabled: boolean;
  audioCuesVolume: number;
  audioCuesOnlyWhenUnfocused: boolean;
  desktopAlertsEnabled: boolean;
  uiClickSoundsEnabled: boolean;
  audioCueEvents: AudioCueEvents;
  menuMusicEnabled: boolean;
  menuMusicVolume: number;
  menuMusicExtraTracks: boolean;
  backdropMode: BackdropMode;
  pauseBackdropInGame: boolean;
  uiScale: number;
  engineSettings: EngineSettings;
  handoffPhase: string | null;
  previewOverlay: boolean;
  running: EngineRunningState | null;
  lastExit: EngineExitEvent | null;
  lastLaunchMeta: LastLaunchMeta | null;
}

export interface LauncherDiscordState {
  preferencesLoaded: boolean;
  status: DiscordRpcStatus | null;
  lastKey: string;
  qmStartedEpochSec: number | null;
}

export interface LauncherMapFilterState {
  onlyFavorites: boolean;
  players: string;
  size: string;
  theater: string;
  source: string;
  sort: MapSortMode;
}

export interface LauncherReplayFilterState {
  search: string;
  playableOnly: boolean;
  onlyFavorites: boolean;
}

export interface PendingGuestReadyPayload {
  revision: number;
  version: string;
  rules_digest: string;
  official_rules_version?: string;
  official_rules_digest?: string;
  map_digest: string;
  effective_map_digest: string;
  staging_digest: string;
}

export interface LauncherOnlineRoomState {
  inRoom: boolean;
  channelName: string;
  channelId: string;
  isHost: boolean;
  hostName: string;
  visitingLobby: boolean;
  visitLobbyPending: boolean;
  revision: number;
  members: OnlineRoomMember[];
  readyMap: Record<string, boolean>;
  allReadyNotifiedKey: string | null;
  rankedByLobby: boolean | null;
  mapStatusMap: Record<string, number>;
  hostOptions: Record<string, unknown> | null;
  /** Stands for the host's latest settings until the lobby has accepted them. */
  unpublished: { sent: boolean } | null;
  pendingReadyPayload: PendingGuestReadyPayload | null;
  readyTogglePending: boolean;
  localMapPath: string | null;
  officialMapFileName: string | null;
  localMapProbe: RoomMapProbeResult | null;
  localMapProbeModeId: number | null;
  officialRuleset: Record<string, unknown> | null;
  roomEdition: 'yr' | 'ra2';
  roomProbe: { key: string; result: RoomMapProbeResult | null; error: string } | null;
  localSync: 'syncing' | 'downloading' | 'mapNeeded' | 'checkFailed' | 'syncFailed' | 'mapMismatch' | null;
  compatibility: Map<string, 'versionMismatch' | 'rulesMismatch'>;
  mapUploading: boolean;
  /** The host's map file whose upload failed and can be retried. */
  mapUploadFailed: string | null;
  activeMatchId: string | null;
  /** A Quick Match start the lobby took back while its game may still be open. */
  rejectedMatchId: string | null;
  startPending: boolean;
  isQuickMatch: boolean;
  tournament: number | null;
  qmAutoStarted: boolean;
  stagingDigest: string;
  randomMapMeta: Record<string, unknown> | null;
  roomChatLines: ChatMessage[];
  seed: number;
  seedFromHostOptions: boolean;
  autoReady: boolean;
  startSuppressedAutoReady: boolean;
}

export interface LauncherOnlineQmState {
  inQueue: boolean;
  statusLines: string[];
  paired: QuickMatchPairing | null;
  /** The lobby has been asked to put the player in the queue for this search. */
  asked: boolean;
  /** The player has cancelled the last search, but may be put in the queue only now. */
  cancelled: boolean;
  /** The match the player has cancelled last. Its room, too, may open only now. */
  dropped: QuickMatchPairing | null;
  /** The last Cancel, until the lobby has carried it out. */
  cancelling: Promise<void> | null;
  /** The lobby has put the player in that queue or room since the Cancel. */
  stray: boolean;
}

export interface LauncherOnlineState {
  lobbyUrl: string;
  connected: boolean;
  streamMode: 'ws' | 'poll' | 'connecting' | 'offline' | string;
  playerId: string | null;
  nickname: string | null;
  account: boolean;
  features: string[];
  motd: string | null;
  error: string | null;
  stats: LobbyStatsResponse | null;
  remembered: RememberedInfo | null;
  members: OnlineMemberEntry[];
  buddies: Set<string>;
  ladderMap: Record<string, LadderPlayerEntry>;
  ladderRequestedNames: Set<string>;
  pendingLadderNames: Set<string>;
  ladderSeason: number | null;
  myProfile: LobbyPlayerProfile | null;
  myProfileLoading: boolean;
  myProfileLoadedFor: string | null;
  profileAvatarPickerOpen: boolean;
  liveChannels: LobbyChannelSummary[];
  liveMatches: LobbyMatchSummary[];
  liveRunning: LobbyMatchSummary[];
  // undefined while waiting for the first response, null if it failed.
  leaderboard: LobbyLeaderboardResponse | null | undefined;
  selectedSeason: number | null;
  catalog: OnlineMapCatalogResponse | null;
  catalogLoading: boolean;
  catalogLastFailedMs: number;
  downloadingSha: Set<string>;
  seenSeqs: Set<number>;
  chatLines: ChatMessage[];
  signInBusy: boolean;
  initialSnapshotPending: boolean;
  botTakeoverPending: boolean;
  lastPageSender: string | null;
  maintenanceMessage: string | null;
  upgradeRequiredMessage: string | null;
  resumableMatch: ResumableMatchInfo | null;
  rejoinOffer: RejoinOffer | null;
  /** The match whose room reopened last. Its game may still be closing, but nobody gets back in. */
  endedMatchId: string | null;
  rejoining: boolean;
  room: LauncherOnlineRoomState;
  qm: LauncherOnlineQmState;
}

export interface LauncherCampaignState {
  selectedCampaignId: string;
  selectedScenario: string;
  /** An unset choice is initialized once from the installed game. */
  difficulty: number | null;
  gameSpeed: number | null;
  cheats: boolean | null;
  search: string;
  medals: CampaignMedalsMap;
}

export interface LauncherAchievementsState {
  record: AchievementRecord;
  category: AchievementCategory;
  statusFilter: 'all' | 'unlocked' | 'locked';
  selectedId: string;
}

export interface LauncherSkirmishState {
  mapPath: string;
  mapSort: MapSortMode;
  teamsCount: number;
  gameMode: number;
  gameSpeed: number | null;
  cheats: boolean | null;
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
  moreOptionsOpen?: boolean;
  seats: SkirmishSeat[];
}

export interface LauncherUserState {
  name: string;
  avatarId: string;
  isGuest: boolean;
  os: number;
  rank: number;
  wins: number;
  losses: number;
  badge: string;
  activeMod: string | null;
  originalGame: boolean;
}

export interface LauncherLobbyFilterState {
  search: string;
  category: string;
  hideFull: boolean;
  hideLocked: boolean;
}

export interface LauncherQmState {
  searching: boolean;
  elapsed: number;
  pool: number | null;
  country: string;
  colorIdx: number;
  poolIndex: number;
  timerHandle: ReturnType<typeof setInterval> | null;
}

export interface ActiveRoomBans {
  yuri: boolean;
  france: boolean;
  spy: boolean;
  stolenTech: boolean;
}

export interface ActiveRoomOptions {
  speed: string;
  credits: number;
  unitCount: number;
  techLevel: number;
  shortGame: boolean;
  superweapons: boolean;
  superweaponLimit: number;
  mcvRepacks: boolean;
  bases: boolean;
  crates: boolean;
  upgradeCrateLimit: number;
  extraUpgradeCrates: boolean;
  fogOfWar: boolean;
  buildOffAlly: boolean;
  multiEngineer: boolean;
  harvesterTruce: boolean;
  bridgesDestroyable: boolean;
  allyChangeAllowed: boolean;
  noHarvesterAutoAttack: boolean;
  computerTakeover: boolean;
  terrainDeformation: boolean;
  buildingQueue: boolean;
  bans: ActiveRoomBans;
}

export function freshRoomOptions(): ActiveRoomOptions {
  return {
    speed: '60 FPS (Fast)',
    credits: 10000,
    unitCount: 10,
    techLevel: 10,
    shortGame: true,
    superweapons: false,
    superweaponLimit: 0,
    mcvRepacks: true,
    bases: true,
    crates: false,
    upgradeCrateLimit: 0,
    extraUpgradeCrates: false,
    fogOfWar: false,
    buildOffAlly: true,
    multiEngineer: false,
    harvesterTruce: false,
    bridgesDestroyable: true,
    allyChangeAllowed: true,
    noHarvesterAutoAttack: true,
    computerTakeover: false,
    terrainDeformation: true,
    buildingQueue: false,
    bans: {
      yuri: false,
      france: false,
      spy: false,
      stolenTech: false,
    },
  };
}

export interface ActiveRoomState {
  joined: boolean;
  id: string;
  name: string;
  nameZh: string;
  nameDe: string;
  mode: string;
  gameModeId: number;
  modeId: number;
  mapId: string;
  teamsCount: number;
  maxUsers: number;
  closedSeats: number;
  allowSpectators: boolean;
  optionsTab: 'options' | 'rules';
  ranked: boolean;
  watching: string;
  revision: number;
  options: ActiveRoomOptions;
  seats: RoomSeat[];
  spectators: RoomSpectator[];
  queue: RoomQueueItem[];
  spectatorQueue: string[];
}

type SocialPanel = 'chat' | 'players' | null;

export interface LauncherState {
  lang: UiLang;
  /** Explicitly persisted UI language from config.json or user choice (`null` = follow OS locale). */
  savedUiLang: UiLang | null;
  topSection: string;
  subTab: string;
  inspectorTab: 'map' | 'mod';
  showSpawnOverlay: boolean;
  showLargeMapStarts: boolean;
  planetView: boolean;
  socialPanels: { multiplayer: SocialPanel; other: SocialPanel };
  lobbyPreviewEnded: boolean;
  readonly chatOpen: boolean;
  readonly playersOpen: boolean;
  chatChannel: 'lobby' | 'room';
  chatUnread: { lobby: boolean; room: boolean };
  translateLang: string;
  lastPagerName: string | null;
  pendingLocateName: string | null;
  lastMapId: string;
  engine: LauncherEngineState;
  updates: UpdatesUiState;
  discord: LauncherDiscordState;
  pendingDeepLink: DeepLinkAction | null;
  pendingHostMap: HostMapDraft | null;
  localMaps: LocalMapEntry[];
  localMapsDirs: string[];
  localMods: LocalModCatalog | null;
  localReplays: LocalReplayEntry[];
  hdPreviews: Record<string, HdMapPreview>;
  hdPreviewLoading: Set<string>;
  hdPreviewFailed: Set<string>;
  mapCardPreviews: Record<string, MapCardPreview>;
  mapCardInspected: Set<string>;
  cachedHdMapPaths: Set<string>;
  collectionBatchRendering: boolean;
  mapLibVisibleLimit: number;
  onlineMapVisibleLimit: number;
  mapLibView: 'local' | 'online' | 'featured';
  onlineMapCategory: string;
  onlineMapPlayers: string;
  onlineMapSize: string;
  onlineMapHideInstalled: boolean;
  onlineMapSort: MapSortMode;
  roomMapSort: MapSortMode;
  onlinePreviewFailed: Set<string>;
  mapFilter: LauncherMapFilterState;
  replayFilter: LauncherReplayFilterState;
  skirmishPresets: SkirmishPreset[];
  hostRules: ActiveRoomOptions;
  lastPage: string | null;
  favoriteMaps: string[];
  recentMaps: string[];
  favoriteReplays: string[];
  savedMapSeeds: SavedMapSeed[];
  rmgHistory: RmgHistoryEntry[];
  online: LauncherOnlineState;
  campaign: LauncherCampaignState;
  achievements: LauncherAchievementsState;
  skirmish: LauncherSkirmishState;
  user: LauncherUserState;
  lobbyFilter: LauncherLobbyFilterState;
  selectedRoomId: string;
  queuedRunningIds: Set<string>;
  qm: LauncherQmState;
  librarySearch: string;
  leaderboardSearch: string;
  rooms: RoomSummary[];
  activeRoom: ActiveRoomState;
  onlinePlayers: DemoOnlinePlayer[];
  chat: { lobby: ChatMessage[]; room: ChatMessage[] };
  mods: DemoModEntry[];
  replays: DemoReplayEntry[];
}

// A connected lobby and its room share one column. Opening or collapsing
// that column must not change the player's drawers on other screens.
export function socialPanelGroup(s: LauncherState): keyof LauncherState['socialPanels'] {
  const lobby = s.topSection === 'multiplayer' && (s.subTab === 'lobbies' || s.subTab === 'room');
  return lobby && (!isLiveOnline() || s.online.connected) ? 'multiplayer' : 'other';
}

// A country index belongs to the installation and mod that produced it.
// Changing the UI language alone can keep the last successful probe.
export function captureProbeTarget(s: LauncherState) {
  const { veraBin, ra2Dir } = s.engine;
  const { activeMod } = s.user;
  return {
    veraBin, ra2Dir, activeMod,
    isCurrent: () => veraBin === s.engine.veraBin && ra2Dir === s.engine.ra2Dir && activeMod === s.user.activeMod,
  };
}

export function createInitialLauncherState(): LauncherState {
  const previousCategory = readView('online');
  let probe: { target: ReturnType<typeof captureProbeTarget>; result: ProbeResult } | null = null;
  const initial: LauncherState = {
    lang: detectSystemUiLang(),
    savedUiLang: null,
    topSection: 'multiplayer',
    subTab: 'lobbies',
    inspectorTab: 'map',
    showSpawnOverlay: true,
    showLargeMapStarts: false,
    planetView: false,
    socialPanels: { multiplayer: 'chat', other: null },
    lobbyPreviewEnded: false,
    get chatOpen() { return this.socialPanels[socialPanelGroup(this)] === 'chat'; },
    get playersOpen() { return this.socialPanels[socialPanelGroup(this)] === 'players'; },
    chatChannel: 'lobby',
    chatUnread: { lobby: false, room: false },
    translateLang: 'en',
    lastPagerName: null,
    pendingLocateName: null,
    lastMapId: 'heck',
    engine: {
      matchDefaults: null,
      veraBin: null,
      rejectedVeraBin: null,
      restoringVeraBin: null,
      ra2Dir: null,
      ra2Valid: false,
      isAppBundle: false,
      veraDataDir: null,
      customMapsDir: null,
      retailArchives: [],
      preflightBannerDismissed: false,
      versionStr: null,
      get liveProbeJson() {
        return probe?.target.isCurrent() ? probe.result : null;
      },
      set liveProbeJson(result: ProbeResult | null) {
        probe = result ? { target: captureProbeTarget(initial), result } : null;
      },
      probing: false,
      showRawProbe: false,
      hideOnLaunch: false,
      autoCheckUpdates: true,
      shareLauncherCounts: false,
      skippedEngineVersion: null,
      skippedLauncherVersion: null,
      discordRpcEnabled: true,
      discordAppId: null,
      audioCuesEnabled: true,
      audioCuesVolume: 70,
      audioCuesOnlyWhenUnfocused: false,
      desktopAlertsEnabled: true,
      uiClickSoundsEnabled: true,
      audioCueEvents: { ...DEFAULT_AUDIO_CUE_EVENTS },
      menuMusicEnabled: true,
      menuMusicVolume: DEFAULT_MENU_MUSIC_VOLUME,
      menuMusicExtraTracks: false,
      backdropMode: 'full',
      pauseBackdropInGame: true,
      uiScale: 100,
      engineSettings: { ...DEFAULT_ENGINE_SETTINGS },
      handoffPhase: null,
      previewOverlay: false,
      running: null,
      lastExit: null,
      lastLaunchMeta: null,
    },
    updates: {
      checking: false,
      result: null,
      downloading: false,
      installing: null,
      downloadTarget: null,
      downloadProgress: null,
      downloadedInstaller: null,
      downloadedLauncherInstaller: null,
      downloadError: null,
      launcherDownloadError: null,
    },
    discord: {
      preferencesLoaded: false,
      status: null,
      lastKey: '',
      qmStartedEpochSec: null,
    },
    pendingDeepLink: null,
    pendingHostMap: null,
    localMaps: [],
    localMapsDirs: [],
    localMods: null,
    localReplays: [],
    hdPreviews: {},
    hdPreviewLoading: new Set<string>(),
    hdPreviewFailed: new Set<string>(),
    mapCardPreviews: {},
    mapCardInspected: new Set<string>(),
    cachedHdMapPaths: new Set<string>(),
    collectionBatchRendering: false,
    mapLibVisibleLimit: 60,
    onlineMapVisibleLimit: 60,
    mapLibView: 'local',
    onlineMapCategory: ONLINE_MAP_CATEGORIES.find(cat => cat.id === previousCategory)?.id ?? 'choice',
    onlineMapSize: 'all',
    onlineMapPlayers: 'all',
    onlineMapHideInstalled: false,
    onlineMapSort: 'players',
    roomMapSort: 'players',
    onlinePreviewFailed: new Set<string>(),
    mapFilter: {
      onlyFavorites: false,
      players: 'all',
      size: 'all',
      theater: 'all',
      source: 'all',
      sort: 'name',
    },
    replayFilter: {
      search: '',
      playableOnly: true,
      onlyFavorites: false,
    },
    skirmishPresets: [],
    hostRules: freshRoomOptions(),
    lastPage: null,
    favoriteMaps: [],
    recentMaps: loadLocalRecentMaps(),
    favoriteReplays: [],
    savedMapSeeds: [],
    rmgHistory: [],
    online: {
      lobbyUrl: 'https://lobby.vera20k.org',
      connected: false,
      streamMode: 'offline',
      playerId: null,
      nickname: null,
      account: false,
      features: [],
      motd: null,
      error: null,
      stats: null,
      remembered: null,
      members: [],
      buddies: new Set<string>(),
      ladderMap: {},
      ladderRequestedNames: new Set<string>(),
      pendingLadderNames: new Set<string>(),
      ladderSeason: null,
      myProfile: null,
      myProfileLoading: false,
      myProfileLoadedFor: null,
      profileAvatarPickerOpen: false,
      liveChannels: [],
      liveMatches: [],
      liveRunning: [],
      leaderboard: undefined,
      selectedSeason: null,
      catalog: null,
      catalogLoading: false,
      catalogLastFailedMs: 0,
      downloadingSha: new Set<string>(),
      seenSeqs: new Set<number>(),
      chatLines: [],
      signInBusy: false,
      initialSnapshotPending: false,
      botTakeoverPending: false,
      lastPageSender: null,
      maintenanceMessage: null,
      upgradeRequiredMessage: null,
      resumableMatch: null,
      rejoinOffer: null,
      endedMatchId: null,
      rejoining: false,
      room: {
        inRoom: false,
        channelName: '',
        channelId: '',
        isHost: false,
        hostName: '',
        visitingLobby: false,
        visitLobbyPending: false,
        revision: 0,
        members: [],
        readyMap: {},
        allReadyNotifiedKey: null,
        rankedByLobby: null,
        mapStatusMap: {},
        hostOptions: null,
        unpublished: null,
        pendingReadyPayload: null,
        readyTogglePending: false,
        localMapPath: null,
        officialMapFileName: null,
        localMapProbe: null,
        localMapProbeModeId: null,
        officialRuleset: null,
        roomEdition: 'yr',
        roomProbe: null,
        localSync: null,
        compatibility: new Map(),
        mapUploading: false,
        mapUploadFailed: null,
        activeMatchId: null,
        rejectedMatchId: null,
        startPending: false,
        isQuickMatch: false,
        tournament: null,
        qmAutoStarted: false,
        stagingDigest: '',
        randomMapMeta: null,
        roomChatLines: [],
        seed: Math.floor(Math.random() * 0x7fffffff),
        seedFromHostOptions: false,
        autoReady: true,
        startSuppressedAutoReady: false,
      },
      qm: {
        inQueue: false,
        statusLines: [],
        paired: null,
        asked: false,
        cancelled: false,
        dropped: null,
        cancelling: null,
        stray: false,
      },
    },
    campaign: {
      selectedCampaignId: 'ALL1',
      selectedScenario: 'ALL01UMD.MAP',
      difficulty: null,
      gameSpeed: null,
      cheats: null,
      search: '',
      medals: loadCampaignMedals(),
    },
    achievements: {
      record: loadAchievementRecord(),
      category: 'all',
      statusFilter: 'all',
      selectedId: 'first_blood',
    },
    skirmish: {
      mapPath: '',
      mapSort: 'players',
      teamsCount: 2,
      ...DEFAULT_SKIRMISH_RULES,
      gameSpeed: null,
      cheats: null,
      seats: [
        { id: 'sk-human', name: 'Commander', isAi: false, sideIndex: 0, colorIndex: 2, team: 0, start: 0, aiDifficulty: 1 },
        { id: 'sk-ai-1', name: 'VERA AI #1', isAi: true, sideIndex: -1, colorIndex: 1, team: 1, start: 0, aiDifficulty: 1 },
      ],
    },
    user: {
      name: 'Commander',
      avatarId: loadLocalPreviewAvatarId() || DEFAULT_AVATAR_ID,
      isGuest: false,
      os: 34.8,
      rank: 12,
      wins: 31,
      losses: 19,
      badge: 'Colonel',
      activeMod: null,
      originalGame: false,
    },
    lobbyFilter: { search: '', category: 'all', hideFull: false, hideLocked: false },
    selectedRoomId: 'room-friday-4v4',
    queuedRunningIds: new Set<string>(),
    qm: {
      searching: false,
      elapsed: 0,
      pool: null,
      country: 'America',
      colorIdx: 2,
      poolIndex: 0,
      timerHandle: null,
    },
    librarySearch: '',
    leaderboardSearch: '',
    rooms: [
      {
        id: 'room-friday-4v4',
        status: 'open',
        mapId: 'heck',
        name: 'Friday Night 4v4',
        nameZh: '周五夜晚 4v4',
        nameDe: 'Freitagabend-4v4',
        host: 'Commander',
        format: '4v4',
        mode: 'Battle',
        users: 6,
        maxUsers: 8,
        ping: 19,
        region: 'EU',
        locked: false,
        ranked: true,
        watching: 'live',
        mod: null,
        odds: 'Team 1 49% · Team 2 51% · Ranked',
        oddsZh: '队伍 1 49% · 队伍 2 51% · 排位赛',
        oddsDe: 'Team 1 49 % · Team 2 51 % · Rangliste',
        rules: ['Official YR 1.001 Pin', 'No Harv Auto-Attack', 'Terrain Deform', 'Watch: Live'],
        rulesZh: ['官方 YR 1.001 规则验证', '矿车不被自动攻击', '地形变形', '观战：实时直播'],
        rulesDe: ['Offizieller YR-1.001-Pin', 'Kein Sammler-Autoangriff', 'Geländeverformung', 'Zuschauen: Live'],
        previewTeams: [
          {
            title: 'Team 1',
            titleZh: '队伍 1',
            titleDe: 'Team 1',
            slots: [
              { name: 'Commander', os: 24.8, color: '#3B82F6' },
              { name: 'Kironix', os: 38.2, color: '#22D3EE' },
              { name: 'NordicTank', os: 19.4, color: '#22C55E' },
              null,
            ],
          },
          {
            title: 'Team 2',
            titleZh: '队伍 2',
            titleDe: 'Team 2',
            slots: [
              { name: 'HaoJun0823', os: 37.9, color: '#EF4444' },
              { name: 'libi', os: 27.6, color: '#F97316' },
              { name: 'FrostByte', os: 18.9, color: '#FACC15' },
              null,
            ],
          },
          {
            title: 'Spectators',
            titleZh: '观战席',
            titleDe: 'Zuschauer',
            slots: [{ name: 'Observer_Kai', os: 21.2, color: '#94A3B8' }, null],
          },
        ],
      },
      {
        id: 'room-survival',
        status: 'open',
        mapId: 'survival5',
        name: 'Playing on BRUTAL difficulty — Need 1 more!',
        nameZh: '残酷难度合作防守 — 3等1速来！',
        nameDe: 'Koop auf BRUTAL — noch 1 Spieler gesucht!',
        host: 'Valkyrie',
        format: 'Co-op',
        mode: 'Survival',
        users: 3,
        maxUsers: 4,
        ping: 38,
        region: 'NA',
        locked: false,
        ranked: false,
        watching: 'live',
        mod: null,
        odds: 'Co-op vs 4 Brutal VERA AI',
        oddsZh: '合作对抗 4 名残酷 VERA AI',
        oddsDe: 'Koop gegen 4 brutale VERA-KI',
        rules: ['Official YR 1.001 Pin', 'Custom Library Map (428 KB)', 'Brutal VERA AI', 'Watch: Live'],
        rulesZh: ['官方 YR 1.001 规则验证', '在线地图库地图 (428 KB)', '残酷 VERA AI', '观战：实时直播'],
        rulesDe: ['Offizieller YR-1.001-Pin', 'Online-Kartenbibliothek (428 KB)', 'Brutale VERA-KI', 'Zuschauen: Live'],
        previewTeams: [
          {
            title: 'Defenders',
            titleZh: '防守方',
            titleDe: 'Verteidiger',
            slots: [
              { name: 'Valkyrie', os: 33.7, color: '#3B82F6' },
              { name: 'PrismTank', os: 27.4, color: '#22D3EE' },
              { name: 'TanyaX', os: 25.5, color: '#22C55E' },
              null,
            ],
          },
          {
            title: 'Invaders (AI)',
            titleZh: '进攻方 (AI)',
            titleDe: 'Angreifer (KI)',
            slots: [
              { name: 'VERA AI (Brutal)', os: null, color: '#EF4444' },
              { name: 'VERA AI (Brutal)', os: null, color: '#F97316' },
              { name: 'VERA AI (Brutal)', os: null, color: '#A855F7' },
              { name: 'VERA AI (Brutal)', os: null, color: '#FACC15' },
            ],
          },
          { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null, null] },
        ],
      },
      {
        id: 'room-pro-1v1',
        status: 'open',
        mapId: 'tourneyb',
        name: 'Pro 1v1 Bo3 — No Yuri',
        nameZh: '高手 1v1 三局两胜 — 禁尤里',
        nameDe: 'Profi-1v1 Bo3 — Ohne Yuri',
        host: 'Kironix',
        format: '1v1',
        mode: 'Battle',
        users: 1,
        maxUsers: 2,
        ping: 24,
        region: 'EU',
        locked: false,
        ranked: true,
        watching: 'live',
        mod: null,
        odds: 'Waiting for challenger · Ranked',
        oddsZh: '等待挑战者 · 排位赛',
        oddsDe: 'Wartet auf Herausforderer · Rangliste',
        rules: ['Official YR 1.001 Pin', 'No Yuri', 'Short Game', 'Superweapons Off'],
        rulesZh: ['官方 YR 1.001 规则验证', '禁选尤里', '快速游戏', '关闭超级武器'],
        rulesDe: ['Offizieller YR-1.001-Pin', 'Kein Yuri', 'Kurzes Spiel', 'Superwaffen aus'],
        previewTeams: [
          { title: 'Team 1', titleZh: '队伍 1', titleDe: 'Team 1', slots: [{ name: 'Kironix', os: 38.2, color: '#3B82F6' }] },
          { title: 'Team 2', titleZh: '队伍 2', titleDe: 'Team 2', slots: [null] },
          { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null, null] },
        ],
      },
      {
        id: 'room-arctic-30',
        status: 'open',
        mapId: 'arctic30',
        name: '30-PLAYER ARCTIC CHAOS!! GOGOGOGO',
        nameZh: '北极圈 30 人史诗大乱斗！！速来就差几个',
        nameDe: '30-SPIELER ARKTIS-CHAOS!! REIN DA!',
        host: 'HaoJun0823',
        format: '15v15',
        mode: 'Battle',
        users: 22,
        maxUsers: 30,
        ping: 31,
        region: 'ASIA',
        locked: false,
        ranked: false,
        watching: 'live',
        mod: null,
        odds: '11 vs 11 · 8 open seats',
        oddsZh: '11 对 11 · 剩余 8 个空位',
        oddsDe: '11 gegen 11 · 8 Plätze frei',
        rules: ['Official YR 1.001 Pin', '90 FPS Fast', 'Superweapons On', 'Watch: Live'],
        rulesZh: ['官方 YR 1.001 规则验证', '90 帧/秒极速', '开启超级武器', '观战：实时直播'],
        rulesDe: ['Offizieller YR-1.001-Pin', '90 FPS Schnell', 'Superwaffen ein', 'Zuschauen: Live'],
        previewTeams: [
          {
            title: 'Team 1 (11/15)',
            titleZh: '队伍 1 (11/15)',
            titleDe: 'Team 1 (11/15)',
            slots: [
              { name: 'HaoJun0823', os: 37.9, color: '#3B82F6' },
              { name: '风雨声', os: 33.4, color: '#22D3EE' },
              { name: 'StarForge', os: 29.5, color: '#22C55E' },
              { name: '+8 seated', os: null, color: '#64748B' },
            ],
          },
          {
            title: 'Team 2 (11/15)',
            titleZh: '队伍 2 (11/15)',
            titleDe: 'Team 2 (11/15)',
            slots: [
              { name: 'zzzzzzh123', os: 32.8, color: '#EF4444' },
              { name: '八音盒', os: 31.1, color: '#F97316' },
              { name: 'Desolator', os: 26.2, color: '#FACC15' },
              { name: '+8 seated', os: null, color: '#64748B' },
            ],
          },
          {
            title: 'Spectators',
            titleZh: '观战席',
            titleDe: 'Zuschauer',
            slots: [
              { name: 'CamBot', os: 19.0, color: '#94A3B8' },
              { name: 'Mira', os: 20.1, color: '#94A3B8' },
            ],
          },
        ],
      },
      {
        id: 'room-2v2v2v2',
        status: 'open',
        mapId: 'bayofpigs',
        name: '2v2v2v2 Naval & Air — Need 3 more!',
        nameZh: '2v2v2v2 海空协同混战 — 缺 3 人！',
        nameDe: '2v2v2v2 See- & Luftkrieg — noch 3 gesucht!',
        host: 'libi',
        format: '2v2v2v2',
        mode: 'Battle',
        users: 5,
        maxUsers: 8,
        ping: 28,
        region: 'EU',
        locked: false,
        ranked: true,
        watching: 'live',
        mod: null,
        odds: '4 Teams forming · Ranked',
        oddsZh: '4 支队伍组队中 · 排位赛',
        oddsDe: '4 Teams in Aufstellung · Rangliste',
        rules: ['Official YR 1.001 Pin', 'MCV Repacks', 'Short Game'],
        rulesZh: ['官方 YR 1.001 规则验证', '基地车重新部署', '快速游戏'],
        rulesDe: ['Offizieller YR-1.001-Pin', 'MBF neu aufbaubar', 'Kurzes Spiel'],
        previewTeams: [
          {
            title: 'Team 1',
            titleZh: '队伍 1',
            titleDe: 'Team 1',
            slots: [
              { name: 'libi', os: 27.6, color: '#3B82F6' },
              { name: 'Mirage99', os: 24.1, color: '#22D3EE' },
            ],
          },
          {
            title: 'Team 2',
            titleZh: '队伍 2',
            titleDe: 'Team 2',
            slots: [
              { name: 'SovTactics', os: 28.9, color: '#EF4444' },
              { name: 'KirovAir', os: 23.6, color: '#F97316' },
            ],
          },
          {
            title: 'Team 3 & 4',
            titleZh: '队伍 3 & 4',
            titleDe: 'Team 3 & 4',
            slots: [{ name: 'Apoc88', os: 32.0, color: '#22C55E' }, null, null, null],
          },
        ],
      },
      {
        id: 'room-clan-scrim',
        status: 'open',
        mapId: 'countryswing',
        name: 'Private Scrim — Clan YR Practice',
        nameZh: '战队内部训练赛 — YR 战术磨合',
        nameDe: 'Privates Training — Clan-YR-Übungsspiel',
        host: 'ChronoFox',
        format: '2v2',
        mode: 'Battle',
        users: 3,
        maxUsers: 4,
        ping: 22,
        region: 'EU',
        locked: true,
        ranked: false,
        watching: 'off',
        mod: null,
        odds: 'Password protected · Unranked',
        oddsZh: '密码保护 · 非排位赛',
        oddsDe: 'Passwortgeschützt · Ungewertet',
        rules: ['Official YR 1.001 Pin', 'Password Required', 'Watching Off'],
        rulesZh: ['官方 YR 1.001 规则验证', '需要密码', '关闭观战'],
        rulesDe: ['Offizieller YR-1.001-Pin', 'Passwort erforderlich', 'Zuschauen aus'],
        previewTeams: [
          {
            title: 'Team 1',
            titleZh: '队伍 1',
            titleDe: 'Team 1',
            slots: [
              { name: 'ChronoFox', os: 34.1, color: '#3B82F6' },
              { name: 'GICommander', os: 22.0, color: '#22D3EE' },
            ],
          },
          {
            title: 'Team 2',
            titleZh: '队伍 2',
            titleDe: 'Team 2',
            slots: [{ name: 'YuriPrime', os: 21.8, color: '#A855F7' }, null],
          },
          { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null] },
        ],
      },
      {
        id: 'room-mod-mo',
        status: 'open',
        mapId: 'tourofegypt',
        name: 'Mental Omega 3.3.6 — 2v2 Chill',
        nameZh: '心灵终结 3.3.6 — 2v2 娱乐局',
        nameDe: 'Mental Omega 3.3.6 — Entspanntes 2v2',
        host: 'TeslaCoil',
        format: '2v2',
        mode: 'Mod Battle',
        users: 2,
        maxUsers: 4,
        ping: 36,
        region: 'NA',
        locked: false,
        ranked: false,
        watching: 'live',
        mod: 'Mental Omega 3.3.6',
        odds: 'Requires Mental Omega 3.3.6',
        oddsZh: '需要安装 心灵终结 3.3.6',
        oddsDe: 'Benötigt Mental Omega 3.3.6',
        rules: ['Mod: Mental Omega 3.3.6', 'Ares On', 'Phobos On'],
        rulesZh: ['模组：心灵终结 3.3.6', 'Ares 扩展：开', 'Phobos 扩展：开'],
        rulesDe: ['Mod: Mental Omega 3.3.6', 'Ares ein', 'Phobos ein'],
        previewTeams: [
          { title: 'Team 1', titleZh: '队伍 1', titleDe: 'Team 1', slots: [{ name: 'TeslaCoil', os: 26.0, color: '#3B82F6' }, null] },
          { title: 'Team 2', titleZh: '队伍 2', titleDe: 'Team 2', slots: [{ name: 'FoehnWing', os: 24.5, color: '#EF4444' }, null] },
          { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null] },
        ],
      },
      {
        id: 'watch-finals',
        status: 'watch',
        mapId: 'tourofegypt',
        name: 'LIVE Grand Finals — Kironix vs HaoJun',
        nameZh: '巅峰总决赛直播 — Kironix 对阵 HaoJun',
        nameDe: 'LIVE-Finale — Kironix gegen HaoJun',
        host: 'Kironix',
        format: '1v1',
        mode: 'Ranked',
        users: 2,
        maxUsers: 2,
        watchers: 6,
        maxWatchers: 10,
        delaySeconds: 0,
        elapsed: '18:42',
        ping: 21,
        region: 'EU',
        locked: false,
        ranked: true,
        watching: 'live',
        mod: null,
        odds: 'In Progress (18:42) · 6/10 watching',
        oddsZh: '对局进行中 (18:42) · 6/10 人观战',
        oddsDe: 'Läuft (18:42) · 6/10 schauen zu',
        rules: ['Relay Watch Stream', '0s Live Delay', 'Full Map Fog Reveal'],
        rulesZh: ['中继观战数据流', '0 秒实时直播', '全图视野开启'],
        rulesDe: ['Relay-Zuschauerstream', '0 s Live-Verzögerung', 'Komplette Kartenaufdeckung'],
        previewTeams: [
          { title: 'Team 1', titleZh: '队伍 1', titleDe: 'Team 1', slots: [{ name: 'Kironix', os: 38.2, color: '#3B82F6' }] },
          { title: 'Team 2', titleZh: '队伍 2', titleDe: 'Team 2', slots: [{ name: 'HaoJun0823', os: 37.9, color: '#EF4444' }] },
          { title: 'Watchers', titleZh: '观战席', titleDe: 'Zuschauer', slots: [{ name: '6 / 10 live', os: null, color: '#22D3EE' }] },
        ],
      },
      {
        id: 'watch-mega-4v4',
        status: 'watch',
        mapId: 'heck',
        name: 'LIVE Mega 4v4 Showmatch (0s Live)',
        nameZh: '超级 4v4 表演赛直播（0 秒实时）',
        nameDe: 'LIVE Mega-4v4-Showmatch (0 s Live)',
        host: 'PrismTank',
        format: '4v4',
        mode: 'Battle',
        users: 8,
        maxUsers: 8,
        watchers: 3,
        maxWatchers: 10,
        delaySeconds: 0,
        elapsed: '27:15',
        ping: 26,
        region: 'EU',
        locked: false,
        ranked: false,
        watching: 'live',
        mod: null,
        odds: 'In Progress (27:15) · Live 0s Delay',
        oddsZh: '对局进行中 (27:15) · 0 秒实时直播',
        oddsDe: 'Läuft (27:15) · Live (0 s Verzögerung)',
        rules: ['Relay Watch Stream', '0s Live Delay', 'Tab switches player POV'],
        rulesZh: ['中继观战数据流', '0 秒无延迟实时', '按 Tab 切换玩家视角'],
        rulesDe: ['Relay-Zuschauerstream', '0 s Live-Verzögerung', 'Tab wechselt Spieler-Ansicht'],
        previewTeams: [
          {
            title: 'Team 1',
            titleZh: '队伍 1',
            titleDe: 'Team 1',
            slots: [
              { name: 'PrismTank', os: 27.4, color: '#3B82F6' },
              { name: 'Mirage99', os: 24.1, color: '#22D3EE' },
              { name: 'GICommander', os: 22.0, color: '#22C55E' },
              { name: 'TanyaX', os: 25.5, color: '#FACC15' },
            ],
          },
          {
            title: 'Team 2',
            titleZh: '队伍 2',
            titleDe: 'Team 2',
            slots: [
              { name: 'SovTactics', os: 28.9, color: '#EF4444' },
              { name: 'KirovAir', os: 23.6, color: '#F97316' },
              { name: 'Desolator', os: 26.2, color: '#A855F7' },
              { name: 'YuriPrime', os: 21.8, color: '#F472B6' },
            ],
          },
          { title: 'Watchers', titleZh: '观战席', titleDe: 'Zuschauer', slots: [{ name: '3 / 10 live', os: null, color: '#22D3EE' }] },
        ],
      },
      {
        id: 'running-ffa',
        status: 'running',
        mapId: 'southpacific',
        name: 'Late Night 6-Player FFA (Queue open)',
        nameZh: '深夜 6 人自由混战（开放预约排队）',
        nameDe: 'Spätabend 6-Spieler-FFA (Warteschlange offen)',
        host: 'Apoc88',
        format: 'FFA',
        mode: 'Free For All',
        users: 6,
        maxUsers: 6,
        elapsed: '11:04',
        ping: 34,
        region: 'NA',
        locked: false,
        ranked: true,
        watching: 'off',
        mod: null,
        odds: 'Match in play · Auto-join queue open',
        oddsZh: '对局进行中 · 开放自动续房排队',
        oddsDe: 'Match läuft · Auto-Beitritt-Warteschlange offen',
        rules: ['Watching Off', 'Click Queue to join automatically when reopened'],
        rulesZh: ['关闭观战', '点击排队，本局结束后将自动加入'],
        rulesDe: ['Zuschauen aus', 'Klicken zum Einreihen für die nächste Runde'],
        previewTeams: [
          { title: 'Match Status', titleZh: '对局状态', titleDe: 'Match-Status', slots: [{ name: '6 players in battle', os: null, color: '#94A3B8' }] },
          { title: 'Rematch Room', titleZh: '续房状态', titleDe: 'Revanche-Raum', slots: [{ name: 'Reopens on finish', os: null, color: '#64748B' }] },
          { title: 'Next Queue', titleZh: '下一局排队', titleDe: 'Nächste Warteschlange', slots: [null] },
        ],
      },
    ],
    activeRoom: {
      joined: true,
      id: 'room-friday-4v4',
      name: 'Friday Night 4v4',
      nameZh: '周五夜晚 4v4',
      nameDe: 'Freitagabend-4v4',
      mode: 'Battle',
      gameModeId: 1,
      modeId: 1,
      mapId: 'heck',
      teamsCount: 2,
      maxUsers: 8,
      closedSeats: 0,
      allowSpectators: true,
      optionsTab: 'options',
      ranked: true,
      watching: 'live',
      revision: 14,
      options: freshRoomOptions(),
      seats: [
        { id: 's1', name: 'Commander', isHost: true, isMe: true, isAi: false, os: 34.8, badge: 'Colonel', team: 0, country: 'America', colorIdx: 2, start: 1, ready: true },
        { id: 's2', name: 'Kironix', isHost: false, isMe: false, isAi: false, os: 47.2, badge: 'Commander in Chief', team: 0, country: 'Korea', colorIdx: 5, start: 2, ready: true },
        { id: 's3', name: 'NordicTank', isHost: false, isMe: false, isAi: false, os: 23.4, badge: 'Sergeant', team: 0, country: 'France', colorIdx: 3, start: 3, ready: true },
        { id: 's4', name: 'HaoJun0823', isHost: false, isMe: false, isAi: false, os: 46.4, badge: 'Five-Star General', team: 1, country: 'Iraq', colorIdx: 1, start: 5, ready: true },
        { id: 's5', name: 'libi', isHost: false, isMe: false, isAi: false, os: 31.6, badge: 'Major', team: 1, country: 'Russia', colorIdx: 4, start: 6, ready: true },
        { id: 's6', name: 'FrostByte', isHost: false, isMe: false, isAi: false, os: 19.2, badge: 'Corporal', team: 1, country: 'Random', colorIdx: 0, start: 7, ready: true },
      ],
      spectators: [{ id: 'sp1', name: 'Observer_Kai', os: 21.2, isMe: false }],
      queue: [],
      spectatorQueue: [],
    },
    onlinePlayers: [
      { name: 'Kironix', os: 47.2, badge: 'Commander in Chief', rank: 1, wins: 84, losses: 19, status: 'In Room', region: 'EU', buddy: true },
      { name: 'HaoJun0823', os: 46.4, badge: 'Five-Star General', rank: 2, wins: 79, losses: 22, status: 'In Room', region: 'ASIA', buddy: true },
      { name: 'ChronoFox', os: 43.1, badge: 'General', rank: 3, wins: 61, losses: 24, status: 'In Room', region: 'EU', buddy: false },
      { name: 'Valkyrie', os: 39.7, badge: 'Brigadier General', rank: 4, wins: 54, losses: 21, status: 'In Room', region: 'NA', buddy: false },
      { name: '风雨声', os: 38.9, badge: 'Brigadier General', rank: 5, wins: 72, losses: 31, status: 'In Room', region: 'ASIA', buddy: true },
      { name: 'zzzzzzh123', os: 35.8, badge: 'Colonel', rank: 6, wins: 66, losses: 29, status: 'In Room', region: 'ASIA', buddy: false },
      { name: 'Apoc88', os: 34.4, badge: 'Colonel', rank: 7, wins: 49, losses: 25, status: 'In Match', region: 'NA', buddy: false },
      { name: 'Commander', os: 34.8, badge: 'Colonel', rank: 12, wins: 31, losses: 19, status: 'In Room', region: 'EU', buddy: false },
      { name: 'libi', os: 31.6, badge: 'Major', rank: 18, wins: 44, losses: 28, status: 'In Room', region: 'EU', buddy: true },
      { name: 'PrismTank', os: 27.4, badge: 'Lieutenant', rank: 21, wins: 39, losses: 27, status: 'In Match', region: 'EU', buddy: false },
      { name: 'NordicTank', os: 23.4, badge: 'Sergeant', rank: 68, wins: 17, losses: 16, status: 'In Room', region: 'EU', buddy: false },
      { name: 'FrostByte', os: 19.2, badge: 'Corporal', rank: 104, wins: 14, losses: 15, status: 'In Room', region: 'EU', buddy: false },
      { name: 'Observer_Kai', os: 15.8, badge: 'Private', rank: 185, wins: 6, losses: 11, status: 'In Room', region: 'EU', buddy: false },
    ],
    chat: {
      lobby: [
        { time: '05:08', from: '风雨声', text: '北极圈30人房还差几个位置，速来！', translated: 'Arctic Circle 30-player room still has a few open seats, join fast!' },
        { time: '05:09', from: 'VERA20k', system: true, text: 'Kironix is looking for a Quick Match. Press Quick Match to play them.' },
        { time: '05:11', from: 'SovTactics', text: 'Кто пойдет 4х4 на Heck Freezes Over?', translated: 'Who wants to play 4v4 on Heck Freezes Over?' },
        { time: '05:13', from: 'libi', text: 'Need 2 more for Friday Night 4v4!' },
      ],
      room: [
        { time: '05:10', from: 'Kironix', text: 'Ready for 3v3, or should we wait for two more?' },
      ],
    },
    mods: [
      {
        id: null,
        name: "No mod (Official Yuri's Revenge 1.001)",
        nameZh: '无模组（官方《尤里的复仇》1.001）',
        nameDe: 'Keine Mod (Offizielles Yuris Rache 1.001)',
        version: 'Official Pin',
        ares: 'Auto',
        phobos: 'Auto',
        digest: '9c4e18b7a203df41',
        desc: 'Pinned official online ruleset. Eligible for Quick Match and Ranked Season 4.',
        descZh: '官方锁定联网规则集，支持快速匹配与第 4 赛季排位赛。',
        descDe: 'Gepinntes offizielles Online-Regelwerk. Berechtigt für Schnellspiel und Ranglisten-Saison 4.',
      },
      {
        id: 'hd-art',
        name: 'VERA HD Art & Models Pack',
        nameZh: 'VERA 高清美术与模型包',
        nameDe: 'VERA HD-Grafik- & Modellpaket',
        version: 'v2.1.0',
        ares: 'Auto',
        phobos: 'Auto',
        digest: '9c4e18b7a203df41',
        desc: 'Drawing-only HD sprites & glTF models. Fully compatible with standard rooms.',
        descZh: '纯画面增强的高清素材与 glTF 模型，完全兼容标准官方房间。',
        descDe: 'Rein visuelle HD-Sprites & glTF-Modelle. Voll kompatibel mit Standardräumen.',
      },
      {
        id: 'red-res',
        name: 'Red Resurrection',
        nameZh: '红色复活 (Red Resurrection)',
        nameDe: 'Red Resurrection',
        version: 'v2.2.13',
        ares: 'On',
        phobos: 'Auto',
        digest: '3a19ff02e81b44c0',
        desc: 'Expanded factions & balance mod. Matches with players running Red Resurrection.',
        descZh: '阵营扩展与平衡性模组，可与同模组玩家联机。',
        descDe: 'Fraktions- & Balance-Erweiterung. Kompatibel mit Spielern, die Red Resurrection nutzen.',
      },
      {
        id: 'mo336',
        name: 'Mental Omega',
        nameZh: '心灵终结 (Mental Omega)',
        nameDe: 'Mental Omega',
        version: 'v3.3.6',
        ares: 'On',
        phobos: 'On',
        digest: 'e770c4b1992a5e32',
        desc: 'Total conversion mod using Ares & Phobos extensions.',
        descZh: '基于 Ares 与 Phobos 扩展的大型完全重构模组。',
        descDe: 'Total-Conversion-Mod mit Ares- & Phobos-Erweiterungen.',
      },
    ],
    replays: [
      { id: 'r1', date: 'Today, 03:22', mapId: 'heck', format: '4v4', mode: 'Battle', duration: '34:18', victory: true, osDelta: '+1.42', players: '8 humans' },
      { id: 'r2', date: 'Today, 02:41', mapId: 'tourneyb', format: '1v1', mode: 'Quick Match', duration: '14:09', victory: false, osDelta: '-0.88', players: 'vs Kironix' },
      { id: 'r3', date: 'Yesterday', mapId: 'arctic30', format: '15v15', mode: 'Battle', duration: '52:44', victory: true, osDelta: null, players: '28 humans · 2 AI' },
      { id: 'r4', date: 'Yesterday', mapId: 'bayofpigs', format: '2v2v2v2', mode: 'Battle', duration: '28:11', victory: true, osDelta: '+2.10', players: '8 humans' },
      { id: 'r5', date: 'Dec 3', mapId: 'countryswing', format: '2v2', mode: 'Battle', duration: '19:35', victory: true, osDelta: '+1.15', players: '4 humans' },
    ],
  };
  return initial;
}

export const state: LauncherState = createInitialLauncherState();

export function tr() {
  return I18N[state.lang];
}

export function L<T>(en: T, zh: T, de: T, th?: T, vi?: T): T {
  return pickLang(state.lang, en, zh, de, th, vi);
}

export function esc(s: unknown): string {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export function mapText(id: string) {
  return tr().maps[id] || tr().maps.heck;
}

export function isLiveOnline(): boolean {
  return isTauriRuntime() && (!isSimulatedLobby() || state.lobbyPreviewEnded);
}

export function hasActiveRoom(): boolean {
  return isLiveOnline() ? state.online.connected && state.online.room.inRoom : state.activeRoom.joined;
}

export function canEditActiveRoomMap(): boolean {
  return hasActiveRoom() && (!isLiveOnline() || state.online.room.isHost);
}

export function getActiveRoomMode(): StockRoomMode {
  const r = state.activeRoom;
  if (typeof r.modeId === 'number' && r.modeId >= 1) {
    return getStockRoomModeById(r.modeId);
  }
  return getStockRoomModeByName(r.mode);
}
