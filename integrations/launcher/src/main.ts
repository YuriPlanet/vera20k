import './styles.css';
import { initSpinningEarth, type BackdropMode, type EarthController } from './earth/spinningEarth';
import { openConfirmModal, openTextPromptModal } from './features/modals';
import {
  openEnhancedExitDiagModal,
  openPostMatchModal,
  type LastLaunchMeta,
  type PostMatchContext,
} from './features/postMatch';
import {
  renderPreflightBannerHtml,
  wirePreflightBanner,
  type PreflightBannerHandlers,
  type PreflightEngineSnapshot,
} from './features/preflight';
import {
  aiDifficultyToOs,
  aiDifficultyToWireName,
  balanceTeams,
  buildFallbackSpawns,
  computeColorsByTeam,
  computePresetTeams,
  computeSharedTeamStarts,
  computeStartsByTeam,
  countStartsNeeded,
  drawRandomDifficulty,
  getSeatActions,
  getTeamToolRefusals,
  pickFreeColorIndex,
  skirmishSeatStrength,
  TEAM_PRESET_IDS,
  teamsInUse,
  wireNameToAiDifficulty,
  type AiDifficultyCode,
  type ColorEntry,
  type SeatActionId,
  type SeatActionItem,
  type SeatCounts,
  type SpawnPoint,
  type TeamPresetId,
  type TeamSeatView,
  type TeamToolId,
  type ToolRefusal,
} from './features/teamTools';
import {
  buildDiscordRoomInviteText,
  buildDiscordSeedInviteText,
  buildDiscordWatchInviteText,
  computeDiscordPresence,
  copyTextToClipboard,
  formatPresencePreview,
  parseDeepLinkUrl,
} from './features/invites';
import {
  LobbyAudioCueManager,
  areAllRoomHumansReady,
  clampAudioVolume,
  isWhisperOrMention,
  shouldTriggerAllReadyCue,
  type AudioCueConfig,
  type AudioCueKind,
} from './features/audioCues';
import {
  DEFAULT_MENU_MUSIC_VOLUME,
  MenuMusicController,
  clampMenuMusicVolume,
  getMenuMusicPlaylist,
} from './features/menuMusic';
import {
  UiClickSoundPlayer,
  findUiClickTarget,
  type UiClickSoundConfig,
} from './features/uiClickSound';
import {
  LOBBY_COLORS,
  OBSERVER_COLOR_INDEX,
  buildProtocolModeDescriptor,
  buildVeraChangesJson,
  classifyLobbyError,
  computeStagingDigestHex,
  detectRoomEdition,
  getAvailableOnlineModes,
  getAvailableOnlineModesForEdition,
  getLobbyColor,
  getLobbyColorHex,
  hasNewReleasePhrase,
  isSafeBareLogicalMapName,
  normalizeUpgradeCrateLimit,
  parseLobbyChatCommand,
  pickQuickMatchMapIndex,
  resolveOnlineGameMode,
  resolveOnlineGameModeForEdition,
  resolvePageRecipient,
  resolveQuickMatchPicks,
  UPGRADE_CRATE_LIMIT_VALUES,
} from './features/onlineCompat';
import {
  openSettingsModal,
  syncMenuMusicTrackCreditEl,
  syncMenuMusicTrackPillsEl,
  type SettingsTab,
} from './features/settingsModal';
import {
  openUpdateModal,
  updateLiveDownloadProgressDom,
  type UpdatesUiState,
} from './features/updateModal';
import { DEFAULT_UI_LANG, I18N, UI_LANG_OPTIONS, normalizeUiLang, pickLang, type UiLang } from './i18n/translations';
import {
  renderFlagSvg,
  resolveChatLangFlagCode,
  resolveCountryFlagCode,
  uiLangFlagCode,
} from './features/flags';
import {
  buildQuickMatchPoolItems,
  computeLiveHudModel,
  formatElapsedMmSs,
  formatQmSearchWindowLabel,
  selectQuickMatchLocalMaps,
  wrapPoolIndex,
  type FeaturedPoolSeed,
  type QuickMatchPoolItem,
} from './features/liveHudAndQm';
import {
  CREDITS_UI_ENABLED,
  createCreditsRollController,
  pickWatchLiveCreditsSpotlight,
  renderWatchLiveCreditsShowcaseHtml,
} from './features/creditsRoll';
import type { ContributorCredit } from './features/creditsData';
import {
  buildDropOverlayModel,
  classifyDroppedPaths,
  extractHtml5DragNames,
  getMapSortOptions,
  isExternalFileDrag,
  loadLocalRecentMaps,
  normalizeMapSortMode,
  recordRecentMapList,
  resolveRecentLocalMaps,
  saveLocalRecentMaps,
  sortLocalMaps,
  sortOnlineMaps,
  type MapSortMode,
} from './features/mapLibraryTools';
import {
  DEFAULT_AUDIO_CUE_EVENTS,
  DEFAULT_ENGINE_SETTINGS,
  cancelEngineDownload,
  cancelQuickMatchQueue,
  checkUpdates,
  configureDiscordRpc,
  createLobbyRoom,
  deleteLobbyAccount,
  deleteReplayFile,
  detectInstall,
  downloadEngineInstaller,
  downloadLauncherInstaller,
  downloadOnlineMap,
  downloadRoomMap,
  exportDiagnosticsZip,
  fetchLobbyLeaderboard,
  fetchLobbyPlayerProfile,
  fetchLobbyStats,
  fetchLobbyStatus,
  fetchOnlineMapCatalog,
  fetchRememberedAccount,
  forgotLobbyPassword,
  forgetRememberedAccount,
  getCachedMapPreviewPaths,
  getDiscordRpcStatus,
  getEngineStatus,
  importMapFiles,
  inspectMapCardPreviews,
  installEngineInstaller,
  installLauncherInstaller,
  isSimulatedLobby,
  isTauriRuntime,
  joinLobbyRoom,
  joinPairedQuickMatch,
  launchCampaign,
  launchOnlineMatch,
  launchReplay,
  launchSkirmish,
  launchVeraDirect,
  leaveLobbyRoom,
  listLocalMaps,
  listLocalMods,
  listLocalReplays,
  loadConfig,
  onDeepLink,
  onEngineExited,
  onEngineHandoff,
  onEngineStarted,
  onInstallerDownloadProgress,
  onLobbyEvents,
  onLobbyMaintenance,
  onLobbySnapshot,
  onLobbyStatus,
  onLobbyUpgradeRequired,
  onNativeDragDropEvent,
  onNativeFileDrop,
  openDownloadedInstaller,
  openExternalUrl,
  openInFileManager,
  pickCustomMapsFolderDialog,
  pickMapFileDialog,
  pickMapFilesMultiDialog,
  pickRa2FolderDialog,
  pickReplayFileDialog,
  pickSaveDiagZipDialog,
  pickVeraBinaryDialog,
  probeRoomMap,
  queryVeraVersion,
  refreshLobbySnapshot,
  registerLobbyAccount,
  renameLobbyAccount,
  renameReplayFile,
  renderMapPreview,
  requestDeleteAccountCode,
  requestWindowAttention,
  resetLobbyPassword,
  resumeLobbyMatch,
  resumeOnlineMatch,
  revealMainWindow,
  runVeraGenerateMap,
  runVeraProbe,
  saveConfig,
  sendLobbyChat,
  sendLobbyCommand,
  setDiscordPresence,
  signInLobby,
  signOutLobby,
  startQuickMatchQueue,
  stopRunningEngine,
  takePendingDeepLinks,
  translateLobbyText,
  uploadRoomMap,
  verifyLobbyAccount,
  watchLiveMatch,
    type AudioCueEvents,
  type DeepLinkAction,
    type DiscordPresencePayload,
    type DiscordRpcStatus,
    type EngineExitEvent,
    type EngineRunningState,
    type EngineSettings,
    type HdMapPreview,
    type MapCardPreview,
    type UpdateCheckResult,
  type LobbyChannelSummary,
  type LobbyEventsPayload,
  type LobbyLeaderboardResponse,
  type LobbyMatchSummary,
  type LobbyPlayerProfile,
  type LobbySignInRequest,
  type LobbySnapshotEvent,
  type LobbyStatsResponse,
  type LocalMapEntry,
  type LocalModCatalog,
  type LocalReplayEntry,
  type NativeDragDropEvent,
  type OnlineCatalogMap,
  type OnlineMapCatalogResponse,
  type ProbeCampaign,
  type ProbeResult,
  type RememberedInfo,
  type RetailArchiveStatus,
  type ProbeRoom,
  type RoomMapProbeResult,
  type SavedMapSeed,
  type SavedSkirmishSetup,
  type SessionStatusEvent,
  type SkirmishPreset,
} from './backend/tauriBridge';
import {
  COMMANDER_AVATARS,
  DEFAULT_AVATAR_ID,
  avatarLabel,
  loadLocalPreviewAvatarId,
  normalizeAvatarId,
  resolveAvatar,
  resolveAvatarUrl,
  saveLocalPreviewAvatarId,
} from './features/avatars';
import {
  LAUNCHER_RANK_TIERS,
  RANK_BADGES,
  badgeFromIndex,
  badgeFromOs,
  badgeFromWolPoints,
  computeRankProgress,
  launcherTierFromBadge,
  launcherTierFromOs,
  rankBadgeLabel,
  renderRankBadgeSvg,
  resolveRankBadge,
} from './features/rankBadges';
import {
  buildMapPreviewLookupIndex,
  resolveNamedMapPreview,
  type MapPreviewLookupIndex,
  type NamedMapPreviewResult,
} from './features/mapPreviewLookup';
import {
  buildCampaignUiGroups,
  CAMPAIGN_THEATER_SCRIM_CSS,
  getCampaignFactionStyle,
  getMissionFlavor,
  loadCampaignMedals,
  normalizeCampaignScenarioKey,
  normalizeProbeCampaigns,
  renderCampaignMedalBadgeHtml,
  resolveLocalizedMissionBriefing,
  resolveLocalizedMissionName,
  saveCampaignMedal,
  type CampaignMedalsMap,
} from './features/campaignMeta';
import {
  ALLIED_RETAIL_SCENARIOS,
  MAX_PINNED_BADGES,
  PROFILE_SHOWCASE_BADGE_COUNT,
  SOVIET_RETAIL_SCENARIOS,
  TOTAL_RETAIL_CAMPAIGN_MISSIONS,
  achievementCategoryLabel,
  achievementDesc,
  achievementName,
  achievementTierLabel,
  evaluateAchievements,
  formatAchievementProgressText,
  formatMasteryDuration,
  loadAchievementRecord,
  lookupCampaignScenarioMedal,
  lookupMapMastery,
  normalizeMapMasteryKey,
  normalizeMapNameKey,
  normalizeMapPathKey,
  recordCampaignVictory,
  recordLauncherAchievementAction,
  recordOnlineVictory,
  recordSkirmishVictory,
  renderAchievementBadgeSvg,
  renderMapMasteryPipsHtml,
  saveAchievementRecord,
  selectProfileShowcaseBadges,
  summarizeAchievements,
  syncAchievementUnlocks,
  togglePinnedAchievement,
  type AchievementActionTarget,
  type AchievementCategory,
  type AchievementEvalContext,
  type AchievementRecord,
  type AchievementSummary,
  type EvaluatedAchievement,
} from './features/achievementBadges';
import {
  closeCustomSelectMenu,
  closeCustomSelectMenuIfDetached,
  installCustomSelects,
} from './features/customSelect';
import {
  buildRmgOptionsPayload,
  CHAT_TRANSLATION_LANGUAGES,
  DEFAULT_RMG_ADVANCED,
  formatOnlineMapCardTags,
  matchesOnlineMapCategory,
  normalizeTranslateLang,
  ONLINE_MAP_CATEGORIES,
  parseChatCommand,
  RMG_ADVANCED_FIELDS,
  RMG_HISTORY_MAX,
  RMG_PLAYER_OPTIONS,
  RMG_PRESETS,
  RMG_RESOURCES,
  RMG_SIZES,
  RMG_TIMES,
  translateTargetCode,
  type RmgAdvancedValues,
  type RmgHistoryEntry,
} from './features/rmgAndChat';

// =========================================================================
// Static Art Assets & Domain Catalog
// =========================================================================

const ART = {
  snow: '/assets/maps/snow.webp',
  urban: '/assets/maps/urban.webp',
  desert: '/assets/maps/desert.webp',
  veralive: '/assets/maps/veralive.webp',
  avatar: '/assets/avatar.jpg',
  onlineCover: '/assets/vera-online-cover.webp',
};

const COUNTRIES = [
  'Random',
  'America',
  'Korea',
  'France',
  'Germany',
  'Great Britain',
  'Libya',
  'Iraq',
  'Cuba',
  'Russia',
  'Yuri',
] as const;

const PLAYER_COLORS = [
  { name: 'Gold', hex: '#FACC15' },
  { name: 'Crimson', hex: '#EF4444' },
  { name: 'Azure', hex: '#3B82F6' },
  { name: 'Emerald', hex: '#22C55E' },
  { name: 'Orange', hex: '#F97316' },
  { name: 'Cyan', hex: '#22D3EE' },
  { name: 'Violet', hex: '#A855F7' },
  { name: 'Rose', hex: '#F472B6' },
];

const PROBE_COLOR_HEX: Record<string, string> = {
  Gold: '#FACC15',
  DarkRed: '#EF4444',
  DarkBlue: '#3B82F6',
  DarkGreen: '#22C55E',
  Orange: '#F97316',
  DarkSky: '#22D3EE',
  Purple: '#A855F7',
  Magenta: '#F472B6',
  VeraBurgundy: '#78000E',
  VeraRose: '#FC7789',
  VeraHotPink: '#FF00A8',
  VeraPlum: '#AA0068',
  VeraBrown: '#904E00',
  VeraTan: '#C38150',
  VeraBronze: '#BEB80B',
  VeraLime: '#ABEB00',
  VeraOlive: '#7F8C35',
  VeraNeonGreen: '#06FF00',
  VeraForest: '#027805',
  VeraMint: '#87FFC5',
  VeraSeaGreen: '#23C890',
  VeraTeal: '#009182',
  VeraAzure: '#00A2D7',
  VeraRoyalBlue: '#000AD7',
  VeraNavy: '#16227D',
  VeraSteelBlue: '#075D7D',
  VeraPeriwinkle: '#8792FF',
  VeraViolet: '#6C00FF',
  VeraLavender: '#7A5DAF',
  VeraOrchid: '#DE5AFF',
};

interface MapEntry {
  id: string;
  scenario: string;
  theater: string;
  capacity: number;
  version: string;
  art: string;
  size: string;
  digest: string;
  installed: boolean;
  spawns: { n: number; x: number; y: number }[];
}

const MAPS: Record<string, MapEntry> = {
  heck: {
    id: 'heck',
    scenario: 'HECK.MAP',
    theater: 'Snow',
    capacity: 8,
    version: 'v0.4.6',
    art: ART.snow,
    size: '184 KB',
    digest: 'a84c91f0e21b3d4a',
    installed: true,
    spawns: [
      { n: 1, x: 18, y: 24 },
      { n: 2, x: 38, y: 18 },
      { n: 3, x: 64, y: 20 },
      { n: 4, x: 82, y: 28 },
      { n: 5, x: 18, y: 74 },
      { n: 6, x: 38, y: 80 },
      { n: 7, x: 64, y: 80 },
      { n: 8, x: 82, y: 72 },
    ],
  },
  bayofpigs: {
    id: 'bayofpigs',
    scenario: 'BAYOFPG.MAP',
    theater: 'Urban',
    capacity: 8,
    version: 'v0.4.6',
    art: ART.urban,
    size: '158 KB',
    digest: '4d92f8a10c6e55a1',
    installed: true,
    spawns: [
      { n: 1, x: 18, y: 22 },
      { n: 2, x: 32, y: 18 },
      { n: 3, x: 68, y: 18 },
      { n: 4, x: 84, y: 24 },
      { n: 5, x: 18, y: 76 },
      { n: 6, x: 34, y: 82 },
      { n: 7, x: 66, y: 82 },
      { n: 8, x: 84, y: 76 },
    ],
  },
  tourofegypt: {
    id: 'tourofegypt',
    scenario: 'EGYPT.MAP',
    theater: 'Desert',
    capacity: 4,
    version: 'v0.4.6',
    art: ART.desert,
    size: '134 KB',
    digest: '52fe8920a11b64c8',
    installed: true,
    spawns: [
      { n: 1, x: 22, y: 26 },
      { n: 2, x: 78, y: 26 },
      { n: 3, x: 22, y: 74 },
      { n: 4, x: 78, y: 74 },
    ],
  },
  tourneyb: {
    id: 'tourneyb',
    scenario: 'TN02T2.MAP',
    theater: 'Temperate',
    capacity: 2,
    version: 'v0.4.6',
    art: ART.veralive,
    size: '96 KB',
    digest: 'c192d04e771f09b2',
    installed: true,
    spawns: [
      { n: 1, x: 24, y: 30 },
      { n: 2, x: 76, y: 70 },
    ],
  },
  arctic30: {
    id: 'arctic30',
    scenario: 'ARCTIC30.MAP',
    theater: 'Snow',
    capacity: 30,
    version: 'v1.4',
    art: ART.snow,
    size: '612 KB',
    digest: '7f11b20c884a1e09',
    installed: true,
    spawns: [
      { n: 1, x: 50, y: 14 },
      { n: 2, x: 74, y: 20 },
      { n: 3, x: 86, y: 42 },
      { n: 4, x: 82, y: 70 },
      { n: 5, x: 56, y: 86 },
      { n: 6, x: 26, y: 80 },
      { n: 7, x: 14, y: 54 },
      { n: 8, x: 24, y: 24 },
    ],
  },
  survival5: {
    id: 'survival5',
    scenario: 'SURVIVAL5.MAP',
    theater: 'Urban',
    capacity: 8,
    version: 'v5.02',
    art: ART.urban,
    size: '428 KB',
    digest: '99e0a41b2c71d803',
    installed: false,
    spawns: [
      { n: 1, x: 40, y: 42 },
      { n: 2, x: 60, y: 42 },
      { n: 3, x: 40, y: 58 },
      { n: 4, x: 60, y: 58 },
      { n: 5, x: 15, y: 18 },
      { n: 6, x: 85, y: 18 },
      { n: 7, x: 15, y: 82 },
      { n: 8, x: 85, y: 82 },
    ],
  },
  countryswing: {
    id: 'countryswing',
    scenario: 'COUNTRY.MAP',
    theater: 'Temperate',
    capacity: 4,
    version: 'v0.4.6',
    art: ART.veralive,
    size: '112 KB',
    digest: '30ab4419d2ef0c17',
    installed: true,
    spawns: [
      { n: 1, x: 24, y: 24 },
      { n: 2, x: 76, y: 24 },
      { n: 3, x: 24, y: 76 },
      { n: 4, x: 76, y: 76 },
    ],
  },
  southpacific: {
    id: 'southpacific',
    scenario: 'SPACIFIC.MAP',
    theater: 'Desert',
    capacity: 6,
    version: 'v0.4.6',
    art: ART.desert,
    size: '164 KB',
    digest: '61d4029cb33a10ee',
    installed: true,
    spawns: [
      { n: 1, x: 20, y: 24 },
      { n: 2, x: 50, y: 18 },
      { n: 3, x: 80, y: 24 },
      { n: 4, x: 20, y: 76 },
      { n: 5, x: 50, y: 82 },
      { n: 6, x: 80, y: 76 },
    ],
  },
};

interface PreviewSlot {
  name: string;
  os: number | null;
  color: string;
  badge?: string | number | null;
}

interface RoomSummary {
  id: string;
  roomId?: string | null;
  status: 'open' | 'watch' | 'running';
  mapId: string;
  rawMapName?: string;
  name: string;
  nameZh: string;
  nameDe?: string;
  host: string;
  format: string;
  mode: string;
  users: number;
  maxUsers: number;
  watchers?: number;
  maxWatchers?: number;
  delaySeconds?: number;
  elapsed?: string;
  ping: number;
  region: string;
  locked: boolean;
  ranked: boolean;
  watching: string;
  mod: string | null;
  odds: string;
  oddsZh: string;
  oddsDe?: string;
  rules: string[];
  rulesZh: string[];
  rulesDe?: string[];
  previewTeams: { title: string; titleZh: string; titleDe?: string; slots: (PreviewSlot | null)[] }[];
  isBotTakeover?: boolean;
}

const STANDING_BOT_LOBBY_ID = '__verabot-open-lobby__';

interface StockRoomMode {
  id: number;
  name: string;
  class: 'Battle' | 'FreeForAll' | 'Cooperative' | 'Unholy' | 'ManBattle';
  ui_name_key: string;
  tooltip_key: string;
  override_file: string;
  map_filter: string;
  random_maps_allowed: boolean;
  allies_allowed: boolean;
  must_ally: boolean;
  observers_allowed: boolean;
  shared_start_positions: boolean;
  setup_player_limit: number | null;
  requires_bases: boolean;
}

const STOCK_ROOM_MODES: readonly StockRoomMode[] = [
  {
    id: 1,
    name: 'Battle',
    class: 'Battle',
    ui_name_key: 'GUI:Battle',
    tooltip_key: 'STT:ModeBattle',
    override_file: 'MPBattleMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 2,
    name: 'FFA',
    class: 'FreeForAll',
    ui_name_key: 'GUI:FreeForAll',
    tooltip_key: 'STT:ModeFreeForAll',
    override_file: 'MPFreeForAllMD.ini',
    map_filter: 'standard',
    random_maps_allowed: true,
    allies_allowed: false,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 3,
    name: 'Cooperative',
    class: 'Cooperative',
    ui_name_key: 'GUI:Cooperative',
    tooltip_key: 'STT:ModeCooperative',
    override_file: 'MPCoopMD.ini',
    map_filter: 'cooperative',
    random_maps_allowed: false,
    allies_allowed: false,
    must_ally: false,
    observers_allowed: false,
    shared_start_positions: false,
    setup_player_limit: 2,
    requires_bases: false,
  },
  {
    id: 4,
    name: 'Unholy Alliance',
    class: 'Unholy',
    ui_name_key: 'GUI:UnholyAlliance',
    tooltip_key: 'STT:ModeUnholyAlliance',
    override_file: 'MPUnholyMD.ini',
    map_filter: 'standard',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: true,
  },
  {
    id: 5,
    name: 'Megawealth',
    class: 'ManBattle',
    ui_name_key: 'GUI:Megawealth',
    tooltip_key: 'STT:ModeMegawealth',
    override_file: 'MPMWMD.ini',
    map_filter: 'megawealth',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 6,
    name: 'Duel',
    class: 'ManBattle',
    ui_name_key: 'GUI:Duel',
    tooltip_key: 'STT:ModeDuel',
    override_file: 'MPDuelMD.ini',
    map_filter: 'duel',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 7,
    name: 'Meat Grinder',
    class: 'ManBattle',
    ui_name_key: 'GUI:MeatGrind',
    tooltip_key: 'STT:ModeMeatGrind',
    override_file: 'MPMeatMD.ini',
    map_filter: 'meatgrind',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 8,
    name: 'Naval War',
    class: 'ManBattle',
    ui_name_key: 'GUI:NavalWar',
    tooltip_key: 'STT:ModeNavalWar',
    override_file: 'MPNavalMD.ini',
    map_filter: 'navalwar',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: false,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
  {
    id: 9,
    name: 'Team Game',
    class: 'Battle',
    ui_name_key: 'GUI:TeamGame',
    tooltip_key: 'STT:ModeTeamGame',
    override_file: 'MPTeamMD.ini',
    map_filter: 'teamgame',
    random_maps_allowed: false,
    allies_allowed: true,
    must_ally: true,
    observers_allowed: true,
    shared_start_positions: true,
    setup_player_limit: null,
    requires_bases: false,
  },
];

function getStockRoomModeById(id: number): StockRoomMode {
  return STOCK_ROOM_MODES.find((m) => m.id === id) || STOCK_ROOM_MODES[0];
}

function getStockRoomModeByName(name: string): StockRoomMode {
  const clean = name.trim().toLowerCase();
  if (clean === 'ffa' || clean === 'free for all' || clean === 'freeforall') return STOCK_ROOM_MODES[1];
  return (
    STOCK_ROOM_MODES.find(
      (m) => m.name.toLowerCase() === clean || m.class.toLowerCase() === clean
    ) || STOCK_ROOM_MODES[0]
  );
}

interface RoomSeat {
  id: string;
  name: string;
  isHost: boolean;
  isMe: boolean;
  isAi: boolean;
  os: number | null;
  badge: string;
  team: number;
  country: string;
  colorIdx: number;
  colorRandom?: boolean;
  start: number;
  ready: boolean;
  aiDifficulty?: AiDifficultyCode;
}

interface ChatMessage {
  time: string;
  from: string;
  system?: boolean;
  text: string;
  translated?: string;
}

interface HostMapDraft {
  path: string;
  name: string;
  maxPlayers?: number;
  theater?: string;
  onlineSha?: string;
}

const state = {
  lang: DEFAULT_UI_LANG as UiLang,
  topSection: 'multiplayer',
  subTab: 'lobbies',
  inspectorTab: 'map' as 'map' | 'mod',
  showSpawnOverlay: true,
  planetView: false,
  chatOpen: false,
  playersOpen: false,
  chatChannel: 'lobby' as 'lobby' | 'room',
  chatUnread: { lobby: false, room: false },
  chatHeightPx: 312,
  playersHeightPx: 312,
  translateLang: 'en',
  lastPagerName: null as string | null,
  pendingLocateName: null as string | null,
  lastMapId: 'heck',
  engine: {
    veraBin: null as string | null,
    ra2Dir: null as string | null,
    ra2Valid: false,
    isAppBundle: false,
    veraDataDir: null as string | null,
    customMapsDir: null as string | null,
    retailArchives: [] as RetailArchiveStatus[],
    preflightBannerDismissed: false,
    versionStr: null as string | null,
    liveProbeJson: null as ProbeResult | null,
    probing: false,
    showRawProbe: false,
    hideOnLaunch: false,
    autoCheckUpdates: true,
    skippedEngineVersion: null as string | null,
    skippedLauncherVersion: null as string | null,
    discordRpcEnabled: false,
    discordAppId: null as string | null,
    audioCuesEnabled: true,
    audioCuesVolume: 70,
    audioCuesOnlyWhenUnfocused: false,
    desktopAlertsEnabled: true,
    uiClickSoundsEnabled: true,
    audioCueEvents: { ...DEFAULT_AUDIO_CUE_EVENTS } as AudioCueEvents,
    menuMusicEnabled: true,
    menuMusicVolume: DEFAULT_MENU_MUSIC_VOLUME,
    menuMusicExtraTracks: false,
    backdropMode: 'full' as BackdropMode,
    pauseBackdropInGame: true,
    uiScale: 100,
    engineSettings: { ...DEFAULT_ENGINE_SETTINGS } as EngineSettings,
    handoffPhase: null as string | null,
    previewOverlay: false,
    running: null as EngineRunningState | null,
    lastExit: null as EngineExitEvent | null,
    lastLaunchMeta: null as LastLaunchMeta | null,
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
  } as UpdatesUiState,
  discord: {
    status: null as DiscordRpcStatus | null,
    lastKey: '',
    qmStartedEpochSec: null as number | null,
  },
  pendingDeepLink: null as DeepLinkAction | null,
  pendingHostMap: null as HostMapDraft | null,
  localMaps: [] as LocalMapEntry[],
  localMapsDirs: [] as string[],
  localMods: null as LocalModCatalog | null,
  localReplays: [] as LocalReplayEntry[],
  hdPreviews: {} as Record<string, HdMapPreview>,
  hdPreviewLoading: new Set<string>(),
  hdPreviewFailed: new Set<string>(),
  mapCardPreviews: {} as Record<string, MapCardPreview>,
  mapCardInspected: new Set<string>(),
  cachedHdMapPaths: new Set<string>(),
  collectionBatchRendering: false,
  mapLibVisibleLimit: 60,
  onlineMapVisibleLimit: 60,
  mapLibView: 'local' as 'local' | 'online' | 'featured',
  onlineMapCategory: 'all' as string,
  onlineMapPlayers: 'all' as 'all' | '2' | '4' | '6' | '8' | '8+',
  onlineMapHideInstalled: false,
  onlineMapSort: 'name' as MapSortMode,
  roomMapSort: 'name' as MapSortMode,
  onlinePreviewFailed: new Set<string>(),
  mapFilter: {
    onlyFavorites: false,
    players: 'all' as 'all' | '2' | '4' | '6' | '8' | '8+',
    theater: 'all',
    source: 'all',
    sort: 'name' as MapSortMode,
  },
  replayFilter: {
    search: '',
    playableOnly: true,
    onlyFavorites: false,
  },
  skirmishPresets: [] as SkirmishPreset[],
  favoriteMaps: [] as string[],
  recentMaps: loadLocalRecentMaps() as string[],
  favoriteReplays: [] as string[],
  savedMapSeeds: [] as SavedMapSeed[],
  rmgHistory: [] as RmgHistoryEntry[],
  online: {
    lobbyUrl: 'https://lobby.vera20k.org',
    connected: false,
    streamMode: 'offline' as 'ws' | 'poll' | 'connecting' | 'offline' | string,
    playerId: null as string | null,
    nickname: null as string | null,
    account: false,
    features: [] as string[],
    motd: null as string | null,
    error: null as string | null,
    stats: null as LobbyStatsResponse | null,
    remembered: null as RememberedInfo | null,
    members: [] as { player_id: string; name: string; flags: number; squad?: string; clan_tag?: string }[],
    buddies: new Set<string>(),
    ladderMap: {} as Record<string, { os: number; rank: number; wins: number; losses: number; badge: string }>,
    ladderRequestedNames: new Set<string>(),
    pendingLadderNames: new Set<string>(),
    ladderSeason: null as number | null,
    myProfile: null as LobbyPlayerProfile | null,
    myProfileLoading: false,
    myProfileLoadedFor: null as string | null,
    profileAvatarPickerOpen: false,
    liveChannels: [] as LobbyChannelSummary[],
    liveMatches: [] as LobbyMatchSummary[],
    liveRunning: [] as LobbyMatchSummary[],
    leaderboard: null as LobbyLeaderboardResponse | null,
    selectedSeason: null as number | null,
    catalog: null as OnlineMapCatalogResponse | null,
    catalogLoading: false,
    catalogLastFailedMs: 0,
    downloadingSha: new Set<string>(),
    seenSeqs: new Set<number>(),
    chatLines: [] as ChatMessage[],
    signInBusy: false,
    initialSnapshotPending: false,
    botTakeoverPending: false,
    lastPageSender: null as string | null,
    maintenanceMessage: null as string | null,
    upgradeRequiredMessage: null as string | null,
    resumableMatch: null as {
      matchId: string;
      gameStarted: Record<string, unknown>;
      hostOptions: Record<string, unknown>;
      pings: number[];
      pingsConfirmed: boolean;
      mapPath: string | null;
      mapName: string;
      backToRoom?: boolean;
      tournament?: number;
    } | null,
    room: {
      inRoom: false,
      channelName: '',
      channelId: '',
      isHost: false,
      hostName: '',
      visitingLobby: false,
      visitLobbyPending: false,
      revision: 0,
      members: [] as { player_id: string; name: string; flags: number }[],
      readyMap: {} as Record<string, boolean>,
      allReadyNotifiedKey: null as string | null,
      mapStatusMap: {} as Record<string, number>,
      hostOptions: null as Record<string, unknown> | null,
      localMapPath: null as string | null,
      officialMapFileName: null as string | null,
      localMapProbe: null as RoomMapProbeResult | null,
      localMapProbeModeId: null as number | null,
      officialRuleset: null as Record<string, unknown> | null,
      roomEdition: 'yr' as 'yr' | 'ra2',
      roomProbe: null as { key: string; result: RoomMapProbeResult | null; error: string } | null,
      mapDownloading: false,
      mapUploading: false,
      activeMatchId: null as string | null,
      startPending: false,
      isQuickMatch: false,
      tournament: null as number | null,
      qmAutoStarted: false,
      stagingDigest: '',
      randomMapMeta: null as Record<string, unknown> | null,
      roomChatLines: [] as ChatMessage[],
      seed: Math.floor(Math.random() * 0x7fffffff),
    },
    qm: {
      inQueue: false,
      statusLines: [] as string[],
      paired: null as {
        seed: number;
        host: { name: string; country: number; color: number };
        guest: { name: string; country: number; color: number };
      } | null,
    },
  },
  campaign: {
    selectedCampaignId: 'ALL1',
    selectedScenario: 'ALL01UMD.MAP',
    difficulty: 1,
    search: '',
    medals: loadCampaignMedals() as CampaignMedalsMap,
  },
  achievements: {
    record: loadAchievementRecord() as AchievementRecord,
    category: 'all' as AchievementCategory,
    statusFilter: 'all' as 'all' | 'unlocked' | 'locked',
    selectedId: 'first_blood' as string,
  },
  skirmish: {
    mapPath: '',
    mapSearch: '',
    onlyFavorites: false,
    mapSort: 'name' as MapSortMode,
    teamsCount: 2,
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
    seats: [
      { id: 'sk-human', name: 'Commander', isAi: false, sideIndex: 0, colorIndex: 2, team: 0, start: 0, aiDifficulty: 1 },
      { id: 'sk-ai-1', name: 'VERA AI #1', isAi: true, sideIndex: -1, colorIndex: 1, team: 1, start: 0, aiDifficulty: 1 },
    ] as {
      id: string;
      name: string;
      isAi: boolean;
      sideIndex: number;
      colorIndex: number;
      team: number;
      start: number;
      aiDifficulty: number;
    }[],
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
    activeMod: null as string | null,
  },
  lobbyFilter: { search: '', category: 'all', hideFull: false, hideLocked: false },
  selectedRoomId: 'room-friday-4v4',
  queuedRunningIds: new Set<string>(),
  qm: {
    searching: false,
    elapsed: 0,
    pool: 7,
    country: 'America',
    colorIdx: 2,
    poolIndex: 0,
    timerHandle: null as ReturnType<typeof setInterval> | null,
  },
  librarySearch: '',
  leaderboardSearch: '',
  rooms: [
    {
      id: 'room-friday-4v4',
      status: 'open',
      mapId: 'heck',
      name: 'Friday Night 4v4 — Balanced by OS!',
      nameZh: '周五夜晚 4v4 — 按 OS 自动平衡！',
      nameDe: 'Freitagabend-4v4 — Auto-Balance nach OS!',
      host: 'Commander',
      format: '4v4',
      mode: 'Battle',
      users: 6,
      maxUsers: 8,
      ping: 19,
      region: 'EU',
      locked: false,
      ranked: true,
      watching: 'delayed',
      mod: null,
      odds: 'Team 1 49% · Team 2 51% · Ranked',
      oddsZh: '队伍 1 49% · 队伍 2 51% · 排位赛',
      oddsDe: 'Team 1 49 % · Team 2 51 % · Rangliste',
      rules: ['Official YR 1.001 Pin', 'No Harv Auto-Attack', 'Terrain Deform', 'Watch: 2m Delay'],
      rulesZh: ['官方 YR 1.001 规则验证', '矿车不被自动攻击', '地形变形', '观战：2 分钟延迟'],
      rulesDe: ['Offizieller YR-1.001-Pin', 'Kein Sammler-Autoangriff', 'Geländeverformung', 'Zuschauen: 2 Min. Verzögerung'],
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
      name: 'Pro 1v1 Bo3 — No Yuri — OS 25+',
      nameZh: '高手 1v1 三局两胜 — 禁尤里 · OS 25+',
      nameDe: 'Profi-1v1 Bo3 — Ohne Yuri — OS 25+',
      host: 'Kironix',
      format: '1v1',
      mode: 'Battle',
      users: 1,
      maxUsers: 2,
      ping: 24,
      region: 'EU',
      locked: false,
      ranked: true,
      watching: 'delayed',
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
      watching: 'delayed',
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
      watching: 'delayed',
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
      delaySeconds: 120,
      elapsed: '18:42',
      ping: 21,
      region: 'EU',
      locked: false,
      ranked: true,
      watching: 'delayed',
      mod: null,
      odds: 'In Progress (18:42) · 6/10 watching',
      oddsZh: '对局进行中 (18:42) · 6/10 人观战',
      oddsDe: 'Läuft (18:42) · 6/10 schauen zu',
      rules: ['Relay Watch Stream', '120s Competitive Delay', 'Full Map Fog Reveal'],
      rulesZh: ['中继观战数据流', '120 秒竞技延迟', '全图视野开启'],
      rulesDe: ['Relay-Zuschauerstream', '120 s Turnierverzögerung', 'Komplette Kartenaufdeckung'],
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
  ] as RoomSummary[],
  activeRoom: {
    joined: true,
    id: 'room-friday-4v4',
    name: 'Friday Night 4v4 — Balanced by OS!',
    nameZh: '周五夜晚 4v4 — 按 OS 自动平衡！',
    nameDe: 'Freitagabend-4v4 — Auto-Balance nach OS!',
    mode: 'Battle',
    gameModeId: 1,
    modeId: 1,
    mapId: 'heck',
    teamsCount: 2,
    maxUsers: 8,
    closedSeats: 0,
    allowSpectators: true,
    optionsTab: 'options' as 'options' | 'rules',
    ranked: true,
    watching: 'delayed',
    revision: 14,
    options: {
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
      terrainDeformation: true,
      buildingQueue: false,
      bans: {
        yuri: false,
        france: false,
        spy: false,
        stolenTech: false,
      },
    },
    seats: [
      { id: 's1', name: 'Commander', isHost: true, isMe: true, isAi: false, os: 34.8, badge: 'Colonel', team: 0, country: 'America', colorIdx: 2, start: 1, ready: true },
      { id: 's2', name: 'Kironix', isHost: false, isMe: false, isAi: false, os: 47.2, badge: 'Commander in Chief', team: 0, country: 'Korea', colorIdx: 5, start: 2, ready: true },
      { id: 's3', name: 'NordicTank', isHost: false, isMe: false, isAi: false, os: 23.4, badge: 'Sergeant', team: 0, country: 'France', colorIdx: 3, start: 3, ready: true },
      { id: 's4', name: 'HaoJun0823', isHost: false, isMe: false, isAi: false, os: 46.4, badge: 'Five-Star General', team: 1, country: 'Iraq', colorIdx: 1, start: 5, ready: true },
      { id: 's5', name: 'libi', isHost: false, isMe: false, isAi: false, os: 31.6, badge: 'Major', team: 1, country: 'Russia', colorIdx: 4, start: 6, ready: true },
      { id: 's6', name: 'FrostByte', isHost: false, isMe: false, isAi: false, os: 19.2, badge: 'Corporal', team: 1, country: 'Random', colorIdx: 0, start: 7, ready: true },
    ] as RoomSeat[],
    spectators: [{ id: 'sp1', name: 'Observer_Kai', os: 21.2, isMe: false }],
    queue: [] as { id: string; name: string; os: number; isMe: boolean }[],
    spectatorQueue: [] as string[],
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
      { time: '05:06', from: 'VERA20k', system: true, text: 'Connected to VERA20K Online (Protocol v4). Official gameplay INIs verified.' },
      { time: '05:08', from: '风雨声', text: '北极圈30人房还差几个位置，速来！', translated: 'Arctic Circle 30-player room still has a few open seats, join fast!' },
      { time: '05:09', from: 'VERA20k', system: true, text: 'Kironix is looking for a Quick Match. Press Quick Match to play them.' },
      { time: '05:11', from: 'SovTactics', text: 'Кто пойдет 4х4 на Heck Freezes Over?', translated: 'Who wants to play 4v4 on Heck Freezes Over?' },
      { time: '05:13', from: 'libi', text: 'Need 2 more for Friday Night 4v4 — auto-balanced by OS!' },
    ] as ChatMessage[],
    room: [
      { time: '05:08', from: 'VERA20k', system: true, text: 'Room created with Official YR 1.001 ruleset (pin 2026.12).' },
      { time: '05:10', from: 'Kironix', text: 'Map verified. Ready whenever we fill 4v4 or start 3v3.' },
      { time: '05:12', from: 'VERA20k', system: true, text: 'Team 1 49%, Team 2 51%. Ranked.' },
    ] as ChatMessage[],
  },
  mods: [
    {
      id: null as string | null,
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

// =========================================================================
// Helpers & Persistence
// =========================================================================

function tr() {
  return I18N[state.lang];
}

function L<T>(en: T, zh: T, de: T, th?: T, vi?: T): T {
  return pickLang(state.lang, en, zh, de, th, vi);
}

function esc(s: unknown): string {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function mapText(id: string) {
  return tr().maps[id] || tr().maps.heck;
}

let earthCtrl: EarthController | null = null;

function normalizeUiScale(raw: number | undefined): number {
  const allowed = [90, 100, 110, 120];
  const val = typeof raw === 'number' && Number.isFinite(raw) ? raw : 100;
  return allowed.reduce((best, cand) => (Math.abs(cand - val) < Math.abs(best - val) ? cand : best), 100);
}

function normalizeBackdropMode(raw: string | undefined): BackdropMode {
  if (raw === 'low-power' || raw === 'static') return raw;
  return 'full';
}

// Root font size at 100% UI scale: 1.3 × the 16px browser default.
const UI_SCALE_BASE_FONT_PX = 20.8;

function applyUiScale(scale: number): void {
  const clamped = normalizeUiScale(scale);
  state.engine.uiScale = clamped;
  // Multiply before dividing so the sizes stay round (18.72px … 24.96px).
  document.documentElement.style.fontSize = `${(clamped * UI_SCALE_BASE_FONT_PX) / 100}px`;
}

function syncEarthBackdropState(): void {
  earthCtrl?.setMode(state.engine.backdropMode);
  earthCtrl?.setPaused('engine-running', Boolean(state.engine.running) && state.engine.pauseBackdropInGame);
}

function getPreflightSnapshot(): PreflightEngineSnapshot {
  return {
    veraBin: state.engine.veraBin,
    ra2Dir: state.engine.ra2Dir,
    ra2Valid: state.engine.ra2Valid,
    versionStr: state.engine.versionStr,
    liveProbeJson: state.engine.liveProbeJson,
    retailArchives: state.engine.retailArchives,
    running: state.engine.running,
    backdropMode: state.engine.backdropMode,
    backdropPaused: earthCtrl?.isPaused() ?? false,
  };
}

function normalizePathForCompare(p: string | null | undefined): string {
  return (p || '').trim().replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

function applyManualInstallDetection(
  det: {
    ra2Dir: string | null;
    ra2Valid: boolean;
    isAppBundle: boolean;
    veraDataDir: string | null;
    retailArchives?: RetailArchiveStatus[];
  } | null
): void {
  if (!det) return;
  state.engine.isAppBundle = Boolean(state.engine.veraBin && det.isAppBundle);
  state.engine.veraDataDir = det.veraDataDir;
  if (!state.engine.ra2Dir) {
    state.engine.ra2Valid = false;
    state.engine.retailArchives = [];
    return;
  }
  const sameRa2 =
    Boolean(det.ra2Dir) &&
    normalizePathForCompare(det.ra2Dir) === normalizePathForCompare(state.engine.ra2Dir);
  if (sameRa2) {
    state.engine.ra2Valid = det.ra2Valid;
    state.engine.retailArchives = det.retailArchives ?? [];
  } else {
    // detectInstall fell back to another auto-detected directory because the user's chosen path lacks ra2md.mix.
    state.engine.ra2Valid = false;
    state.engine.retailArchives = [];
  }
}

function getPreflightBannerHandlers(): PreflightBannerHandlers {
  return {
    onAutoDetect: () => {
      void detectInstall(null, null).then((det) => {
        if (!det) return;
        state.engine.veraBin = det.veraBin;
        state.engine.ra2Dir = det.ra2Dir;
        state.engine.ra2Valid = det.ra2Valid;
        state.engine.isAppBundle = det.isAppBundle;
        state.engine.veraDataDir = det.veraDataDir;
        state.engine.retailArchives = det.retailArchives ?? [];
        state.hdPreviewFailed.clear();
        void persistConfig();
        renderAll();
        if (det.veraBin || det.ra2Valid) {
          showToast(
            L('Auto-detect completed', '自动检测完成', 'Auto-Erkennung abgeschlossen', 'ตรวจหาอัตโนมัติเสร็จสมบูรณ์', 'Tự động dò tìm hoàn tất'),
            det.veraBin && det.ra2Valid ? 'success' : 'info'
          );
          void refreshEngineProbe(true);
          void refreshLocalCatalogs();
        } else {
          showToast(
            L(
              'Could not auto-detect paths — use Browse to pick them',
              '未自动找到安装路径，请手动浏览选择',
              'Pfade konnten nicht automatisch erkannt werden — bitte per „Durchsuchen“ wählen'
            ,
              'ไม่พบเส้นทางอัตโนมัติ — กรุณาคลิกเลือกไฟล์ด้วยตนเอง',
              'Không tự dò được đường dẫn — hãy nhấn Duyệt để chọn'
            ),
            'warning'
          );
        }
      });
    },
    onDownloadVera: () => {
      openUpdatesCenter();
      if (isTauriRuntime() && !state.updates.checking && !state.updates.result) {
        void refreshUpdates(true);
      }
    },
    onPickBin: () => {
      void pickVeraBinaryDialog().then(async (picked) => {
        if (!picked) return;
        state.engine.veraBin = picked;
        await persistConfig();
        const det = await detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
        if (det) {
          state.engine.isAppBundle = det.isAppBundle;
          state.engine.ra2Valid = det.ra2Valid;
          state.engine.veraDataDir = det.veraDataDir;
          state.engine.retailArchives = det.retailArchives ?? [];
        }
        renderAll();
        void refreshEngineProbe(true);
        void refreshLocalCatalogs();
      });
    },
    onPickRa2: () => {
      void pickRa2FolderDialog().then(async (picked) => {
        if (!picked) return;
        state.engine.ra2Dir = picked;
        state.hdPreviewFailed.clear();
        await persistConfig();
        const det = await detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
        applyManualInstallDetection(det);
        renderAll();
        void refreshEngineProbe(true);
        void refreshLocalCatalogs();
      });
    },
    onOpenSettings: () => openAccountModal('install'),
    onDismiss: () => {
      state.engine.preflightBannerDismissed = true;
      renderAll();
    },
  };
}

async function importDroppedOrPickedMaps(paths: string[]): Promise<void> {
  if (!paths.length) return;
  if (!isTauriRuntime()) {
    showToast(
      L(
        'Importing maps requires the native Tauri desktop app',
        '导入地图需要运行桌面客户端',
        'Zum Importieren von Karten ist die Desktop-App erforderlich'
      ,
        'การนำเข้าแผนที่ต้องใช้แอปเดสก์ท็อป',
        'Nhập bản đồ yêu cầu ứng dụng máy tính'
      ),
      'info'
    );
    return;
  }
  try {
    const imported = await importMapFiles(state.engine.veraBin, paths);
    await refreshLocalCatalogs();
    if (imported.length > 0) {
      setSkirmishMapPath(imported[0].path);
    }
    showToast(
      L(
        `Imported ${imported.length} map${imported.length === 1 ? '' : 's'} into VERA20k Maps`,
        `已导入 ${imported.length} 张地图到 VERA20k Maps 目录`,
        `${imported.length} ${imported.length === 1 ? 'Karte' : 'Karten'} in VERA20k-Karten importiert`
      ,
        `นำเข้า ${imported.length} แผนที่ไปยังโฟลเดอร์ VERA20k Maps แล้ว`,
        `Đã nhập ${imported.length} bản đồ vào thư mục VERA20k Maps`
      ),
      'success'
    );
    renderAll();
  } catch (err) {
    showToast(String(err), 'warning');
  }
}

let fileDropOverlayVisible = false;
let fileDropPreviewPaths: string[] | null = null;
let html5DragDepth = 0;
let nativeDragActive = false;

function renderFileDropOverlay(): void {
  const overlay = document.getElementById('file-drop-overlay');
  if (!overlay) return;
  if (!fileDropOverlayVisible) {
    overlay.classList.add('hidden');
    overlay.setAttribute('aria-hidden', 'true');
    return;
  }
  const model = buildDropOverlayModel(fileDropPreviewPaths, state.lang);
  overlay.dataset.dropTone = model.tone;
  const badgeEl = document.getElementById('file-drop-badge');
  const titleEl = document.getElementById('file-drop-title');
  const subEl = document.getElementById('file-drop-subtitle');
  const detailEl = document.getElementById('file-drop-detail');
  if (badgeEl) badgeEl.textContent = model.badge;
  if (titleEl) titleEl.textContent = model.title;
  if (subEl) subEl.textContent = model.subtitle;
  if (detailEl) {
    if (model.detail) {
      detailEl.textContent = model.detail;
      detailEl.classList.remove('hidden');
    } else {
      detailEl.textContent = '';
      detailEl.classList.add('hidden');
    }
  }
  const mapChip = overlay.querySelector<HTMLElement>('[data-drop-chip="maps"]');
  const replayChip = overlay.querySelector<HTMLElement>('[data-drop-chip="replay"]');
  const folderChip = overlay.querySelector<HTMLElement>('[data-drop-chip="folder"]');
  mapChip?.classList.toggle('is-active', model.highlightMaps);
  replayChip?.classList.toggle('is-active', model.highlightReplay);
  if (folderChip) {
    folderChip.textContent = L('RA2 / YR Folder', 'RA2 / YR 目录', 'RA2 / YR-Ordner', 'โฟลเดอร์ RA2 / YR', 'Thư mục RA2 / YR');
    folderChip.classList.toggle('is-active', model.highlightFolder);
  }
  overlay.classList.remove('hidden');
  overlay.setAttribute('aria-hidden', 'false');
}

function showFileDropOverlay(paths?: readonly string[] | null): void {
  fileDropOverlayVisible = true;
  if (paths !== undefined) {
    if (paths && paths.length > 0) {
      fileDropPreviewPaths = [...paths];
    } else if (!nativeDragActive) {
      fileDropPreviewPaths = null;
    }
  }
  renderFileDropOverlay();
}

function hideFileDropOverlay(): void {
  html5DragDepth = 0;
  nativeDragActive = false;
  fileDropOverlayVisible = false;
  fileDropPreviewPaths = null;
  renderFileDropOverlay();
}

function handleNativeDragDropEvent(ev: NativeDragDropEvent): void {
  if (ev.type === 'enter') {
    nativeDragActive = true;
    fileDropPreviewPaths = ev.paths.length > 0 ? [...ev.paths] : null;
    showFileDropOverlay();
  } else if (ev.type === 'over') {
    nativeDragActive = true;
    if (!fileDropOverlayVisible) showFileDropOverlay();
  } else if (ev.type === 'leave') {
    hideFileDropOverlay();
  } else if (ev.type === 'drop') {
    hideFileDropOverlay();
    if (ev.paths.length > 0) {
      void handleNativeFileDrop(ev.paths);
    }
  }
}

async function handleNativeFileDrop(paths: string[]): Promise<void> {
  if (!paths.length) return;
  const summary = classifyDroppedPaths(paths);
  if (summary.maps.length > 0 || summary.replays.length > 0) {
    if (summary.maps.length > 0) {
      await importDroppedOrPickedMaps(summary.maps);
    }
    if (summary.replays.length > 0) {
      await triggerRealReplayLaunch(summary.replays[0]);
    }
    return;
  }
  for (const dropped of summary.other) {
    const det = await detectInstall(state.engine.veraBin, dropped).catch(() => null);
    const matchedDropped =
      Boolean(det?.ra2Valid && det.ra2Dir) &&
      normalizePathForCompare(det?.ra2Dir) === normalizePathForCompare(dropped);
    if (det && matchedDropped && det.ra2Dir) {
      state.engine.ra2Dir = det.ra2Dir;
      state.engine.ra2Valid = true;
      state.engine.retailArchives = det.retailArchives ?? [];
      state.hdPreviewFailed.clear();
      await persistConfig();
      renderAll();
      showToast(
        L(
          'Detected and saved retail RA2/YR folder ✓',
          '已识别并保存原版《尤里的复仇》目录 ✓',
          'Original-RA2/YR-Ordner erkannt & gespeichert ✓'
        ,
          'ตรวจพบและบันทึกโฟลเดอร์ RA2/YR แท้แล้ว ✓',
          'Đã nhận diện và lưu thư mục RA2/YR gốc ✓'
        ),
        'success'
      );
      void refreshEngineProbe(true);
      void refreshLocalCatalogs();
      return;
    }
  }
  showToast(
    L(
      'Dropped item is not a .map/.mpr/.yrm map, .json/.json.gz replay, or valid retail RA2/YR folder',
      '拖入的文件不是有效的地图 (.map/.mpr/.yrm)、录像 (.json/.json.gz) 或原版 RA2/YR 目录',
      'Abgelegtes Element ist weder eine .map/.mpr/.yrm-Karte, ein .json/.json.gz-Replay noch ein gültiger RA2/YR-Ordner'
    ,
      'รายการที่วางไม่ใช่แผนที่ (.map/.mpr/.yrm) รีเพลย์ (.json/.json.gz) หรือโฟลเดอร์ RA2/YR ที่ถูกต้อง',
      'Mục thả vào không phải bản đồ (.map/.mpr/.yrm), replay (.json/.json.gz) hoặc thư mục RA2/YR hợp lệ'
    ),
    'info'
  );
}

function recordRecentMap(mapPath: string | null | undefined): void {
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

function hostRoomWithMap(draft: HostMapDraft): void {
  if (isLiveOnline() && state.online.room.inRoom) {
    showToast(
      L(
        'Leave your current room before hosting a new room.',
        '请先离开当前房间，再创建新房间。',
        'Verlasse zuerst deinen aktuellen Raum, bevor du einen neuen erstellst.'
      ,
        'กรุณาออกจากห้องปัจจุบันก่อนสร้างห้องใหม่',
        'Hãy rời phòng hiện tại trước khi tạo phòng mới.'
      ),
      'warning'
    );
    return;
  }
  if (isLiveOnline() && !state.online.connected) {
    state.pendingDeepLink = null;
    state.pendingHostMap = { ...draft };
    openOnlineAuthModal('signin', '', {
      tone: 'ok',
      text: L(
        `Sign in to host a room with "${draft.name}".`,
        `登录后即可使用「${draft.name}」创建在线房间。`,
        `Melde dich an, um einen Raum mit „${draft.name}“ zu hosten.`
      ,
        `ลงชื่อเข้าใช้เพื่อสร้างห้องด้วยแผนที่ "${draft.name}"`,
        `Đăng nhập để tạo phòng với bản đồ "${draft.name}".`
      ),
    });
    return;
  }
  openCreateRoomModal({ preselectedMap: draft });
}

function toggleFavoriteMap(key: string): void {
  const idx = state.favoriteMaps.indexOf(key);
  if (idx >= 0) state.favoriteMaps.splice(idx, 1);
  else state.favoriteMaps.unshift(key);
  syncAchievementsNow({ notify: true });
  void persistConfig();
  renderAll();
}

function toggleFavoriteReplay(filename: string): void {
  const idx = state.favoriteReplays.indexOf(filename);
  if (idx >= 0) state.favoriteReplays.splice(idx, 1);
  else state.favoriteReplays.unshift(filename);
  void persistConfig();
  renderAll();
}

function bookmarkRandomSeed(seedEntry: SavedMapSeed): void {
  const existingIdx = state.savedMapSeeds.findIndex((s) => s.code === seedEntry.code);
  if (existingIdx >= 0) {
    state.savedMapSeeds[existingIdx] = seedEntry;
  } else {
    state.savedMapSeeds.unshift(seedEntry);
    if (state.savedMapSeeds.length > 40) state.savedMapSeeds.length = 40;
  }
  void persistConfig();
}

function joinSubdirPath(base: string, sub: string): string {
  const sep = base.includes('\\') && !base.includes('/') ? '\\' : '/';
  return base.endsWith('/') || base.endsWith('\\') ? `${base}${sub}` : `${base}${sep}${sub}`;
}

function currentAvatarUrl(): string {
  return resolveAvatarUrl(state.user.avatarId);
}

function selectUserAvatar(avatarId: string): void {
  const normalized = normalizeAvatarId(avatarId);
  if (state.user.avatarId === normalized) return;
  state.user.avatarId = normalized;
  saveLocalPreviewAvatarId(normalized);
  void persistConfig();
  renderAll();
}

function buildSavedSkirmishSetup(): SavedSkirmishSetup {
  const sk = state.skirmish;
  return {
    mapPath: sk.mapPath,
    teamsCount: sk.teamsCount,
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

function hydrateSkirmishSetup(saved: SavedSkirmishSetup): void {
  const sk = state.skirmish;
  if (typeof saved.mapPath === 'string') sk.mapPath = saved.mapPath;
  if (typeof saved.teamsCount === 'number' && saved.teamsCount >= 0 && saved.teamsCount <= 15) {
    sk.teamsCount = saved.teamsCount;
  }
  if (typeof saved.gameMode === 'number' && saved.gameMode >= 1 && saved.gameMode <= 9) {
    sk.gameMode = saved.gameMode;
  }
  if (typeof saved.gameSpeed === 'number') sk.gameSpeed = saved.gameSpeed;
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
      aiDifficulty: s.aiDifficulty === 0 ? 0 : s.aiDifficulty === 2 ? 2 : 1,
    }));
    if (clean.some((s) => !s.isAi)) {
      sk.seats = clean;
    }
  }
}

let skirmishPersistTimer: ReturnType<typeof setTimeout> | null = null;
function scheduleSkirmishPersist(): void {
  if (!isTauriRuntime()) return;
  if (skirmishPersistTimer !== null) clearTimeout(skirmishPersistTimer);
  skirmishPersistTimer = setTimeout(() => {
    skirmishPersistTimer = null;
    void persistConfig();
  }, 220);
}

function persistConfig(): Promise<void> {
  return saveConfig({
    veraBin: state.engine.veraBin,
    ra2Dir: state.engine.ra2Dir,
    playerName: state.user.name,
    avatarId: state.user.avatarId,
    uiLang: state.lang,
    translateLang: state.translateLang,
    activeMod: state.user.activeMod,
    customMapsDir: state.engine.customMapsDir,
    hideOnLaunch: state.engine.hideOnLaunch,
    lobbyUrl: state.online.lobbyUrl,
    backdropMode: state.engine.backdropMode,
    pauseBackdropInGame: state.engine.pauseBackdropInGame,
    uiScale: state.engine.uiScale,
    engineSettings: { ...state.engine.engineSettings },
    skirmishPresets: state.skirmishPresets,
    skirmishSetup: buildSavedSkirmishSetup(),
    favoriteMaps: state.favoriteMaps,
    recentMaps: state.recentMaps,
    favoriteReplays: state.favoriteReplays,
    savedMapSeeds: state.savedMapSeeds,
    autoCheckUpdates: state.engine.autoCheckUpdates,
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
  }).catch(() => {});
}

function readDocumentFocused(): boolean {
  if (typeof document === 'undefined') return true;
  if (document.hidden) return false;
  return typeof document.hasFocus === 'function' ? document.hasFocus() : true;
}

let launcherWindowFocused = readDocumentFocused();

function isLauncherUnfocused(): boolean {
  return Boolean((typeof document !== 'undefined' && document.hidden) || !launcherWindowFocused);
}

function computeRoomReadySignature(): string {
  const rm = state.online.room;
  const opts = rm.hostOptions || {};
  const meta = (opts.map_metadata || {}) as Record<string, unknown>;
  const launch = (opts.launch || {}) as Record<string, unknown>;
  const mapKey = String(meta.sha256 || launch.selected_map_file || state.activeRoom.mapId || '');
  const humans = state.activeRoom.seats
    .filter((s) => !s.isAi)
    .map((s) => s.name.toLowerCase())
    .sort()
    .join(',');
  return `${rm.channelName}|${mapKey}|${humans}`;
}

let sharedLauncherAudioCtx: AudioContext | null = null;

function getSharedLauncherAudioContext(): AudioContext | null {
  if (sharedLauncherAudioCtx && sharedLauncherAudioCtx.state === 'closed') {
    sharedLauncherAudioCtx = null;
  }
  if (!sharedLauncherAudioCtx && typeof window !== 'undefined') {
    const Ctor =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (typeof Ctor === 'function') {
      try {
        sharedLauncherAudioCtx = new Ctor();
      } catch {
        sharedLauncherAudioCtx = null;
      }
    }
  }
  return sharedLauncherAudioCtx;
}

const audioCueManager = new LobbyAudioCueManager({
  createAudioContext: getSharedLauncherAudioContext,
  requestAttention: (critical) => requestWindowAttention(critical),
});

const menuMusicController = new MenuMusicController({
  onStateChange: () => {
    renderMenuMusicButton();
    syncOpenSettingsMenuMusicUi();
    creditsRollController.syncMusicDisplay();
  },
});

const creditsRollController = createCreditsRollController({
  getLang: () => state.lang,
  getMusicState: () => {
    const vol = clampMenuMusicVolume(state.engine.menuMusicVolume);
    const enabled = state.engine.menuMusicEnabled && vol > 0;
    const track = menuMusicController.getTrack();
    const tracks = menuMusicController.getTracks();
    return {
      enabled,
      awaitingGesture: menuMusicController.isAwaitingGesture(),
      trackTitle: track.title,
      trackArtist: track.artist || '',
      trackIndex: menuMusicController.getTrackIndex(),
      trackCount: tracks.length,
    };
  },
  onToggleMusic: () => {
    toggleMenuMusicMute();
  },
  onNextTrack: () => {
    skipMenuMusicTrack();
  },
  onEnsureMusicPlaying: () => {
    if (
      state.engine.menuMusicEnabled &&
      clampMenuMusicVolume(state.engine.menuMusicVolume) > 0 &&
      menuMusicController.isAwaitingGesture()
    ) {
      menuMusicController.unlockFromUserGesture();
    }
  },
  onClose: () => {
    syncOrbitViewActionsVisibility();
  },
});

let creditsUiEnabled = CREDITS_UI_ENABLED;

function setCreditsUiEnabled(enabled: boolean): void {
  creditsUiEnabled = enabled;
  if (!enabled) {
    watchLiveCreditsSpotlight = null;
  }
}

function syncOrbitViewActionsVisibility(): void {
  const el = document.getElementById('orbit-view-actions');
  if (!el) return;
  const visible = state.planetView && !creditsRollController.isOpen();
  el.setAttribute('aria-hidden', String(!visible));
}

function syncCreditsRollExternalPause(): void {
  const hidden = typeof document !== 'undefined' && Boolean(document.hidden);
  creditsRollController.setPausedExternal(hidden);
}

function openCreditsRoll(): void {
  closeLangMenu();
  closeModal();
  toggleChatDrawer(false);
  togglePlayersDrawer(false);
  syncCreditsRollExternalPause();
  creditsRollController.open();
  syncOrbitViewActionsVisibility();
}

function closeCreditsRoll(): void {
  creditsRollController.close();
  syncOrbitViewActionsVisibility();
}

function syncOpenSettingsMenuMusicUi(): void {
  if (typeof document === 'undefined') return;
  const modalRoot = document.getElementById('modal-root');
  if (!modalRoot) return;
  const badge = modalRoot.querySelector('#ln-music-track-badge');
  const tracks = menuMusicController.getTracks();
  const track = menuMusicController.getTrack();
  const idx = menuMusicController.getTrackIndex();
  const total = tracks.length;
  if (badge) {
    badge.textContent = `${idx + 1}/${total} · ${track.title}`;
  }
  syncMenuMusicTrackPillsEl(modalRoot, tracks, idx);
  syncMenuMusicTrackCreditEl(modalRoot, track, state.lang);
  const extraCb = modalRoot.querySelector('#ln-music-extra-tracks') as HTMLInputElement | null;
  if (extraCb) extraCb.checked = state.engine.menuMusicExtraTracks;
}

function renderMenuMusicButton(): void {
  const musicBtn = document.getElementById('menu-music-btn') as HTMLButtonElement | null;
  if (!musicBtn) return;
  const musicVol = clampMenuMusicVolume(state.engine.menuMusicVolume);
  const musicOn = state.engine.menuMusicEnabled && musicVol > 0;
  const inGame = Boolean(state.engine.running);
  const awaiting = menuMusicController.isAwaitingGesture();
  const track = menuMusicController.getTrack();
  const trackCount = menuMusicController.getTracks().length;
  const trackLabel =
    trackCount > 1 ? `${track.title} [${menuMusicController.getTrackIndex() + 1}/${trackCount}]` : track.title;
  musicBtn.title = musicOn
    ? inGame
      ? L(
          `Menu Music: ${trackLabel} (Paused while in game)`,
          `主菜单音乐：${trackLabel}（游戏中已暂停）`,
          `Menümusik: ${trackLabel} (Im Spiel pausiert)`,
          `เพลงเมนูหลัก: ${trackLabel} (หยุดชั่วคราวขณะเล่นเกม)`,
          `Nhạc menu: ${trackLabel} (Tạm dừng khi đang chơi)`
        )
      : awaiting
        ? L(
            `Menu Music: ${trackLabel} (${musicVol}%) — Click anywhere to start`,
            `主菜单音乐：${trackLabel} (${musicVol}%) — 点击任意位置开始播放`,
            `Menümusik: ${trackLabel} (${musicVol} %) — Zum Starten beliebig klicken`,
            `เพลงเมนูหลัก: ${trackLabel} (${musicVol}%) — คลิกที่ใดก็ได้เพื่อเริ่มเล่น`,
            `Nhạc menu: ${trackLabel} (${musicVol}%) — Nhấp bất kỳ đâu để phát`
          )
        : L(
            `Menu Music: ${trackLabel} (${musicVol}%) — Click to mute`,
            `主菜单音乐：${trackLabel} (${musicVol}%) — 点击关闭`,
            `Menümusik: ${trackLabel} (${musicVol} %) — Klicken zum Stummschalten`,
            `เพลงเมนูหลัก: ${trackLabel} (${musicVol}%) — คลิกเพื่อปิดเสียง`,
            `Nhạc menu: ${trackLabel} (${musicVol}%) — Nhấp để tắt tiếng`
          )
    : L(
        `Menu Music: Off — Click to play ${trackLabel}`,
        `主菜单音乐：已关闭 — 点击播放 ${trackLabel}`,
        `Menümusik: Aus — Klicken für ${trackLabel}`,
        `เพลงเมนูหลัก: ปิด — คลิกเพื่อเล่น ${trackLabel}`,
        `Nhạc menu: Tắt — Nhấp để phát ${trackLabel}`
      );
  musicBtn.setAttribute('aria-pressed', String(musicOn));
  musicBtn.setAttribute(
    'aria-label',
    L(
      'Toggle Main Menu Music',
      '切换主菜单背景音乐（开启 / 关闭）',
      'Hauptmenü-Musik umschalten',
      'เปิด / ปิดเพลงประกอบเมนูหลัก',
      'Bật / tắt nhạc nền menu chính'
    )
  );
  musicBtn.classList.toggle('text-[#7cc8ff]', musicOn);
  musicBtn.classList.toggle('text-[#7b93b3]', !musicOn);
  const nextIconState = musicOn ? 'on' : 'off';
  if (musicBtn.dataset.iconState !== nextIconState) {
    musicBtn.dataset.iconState = nextIconState;
    musicBtn.innerHTML = musicOn
      ? `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle></svg>`
      : `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle><line x1="2" y1="2" x2="22" y2="22"></line></svg>`;
  }
}

function syncMenuMusicState(fromUserGesture = false): void {
  menuMusicController.setPaused('engine-running', Boolean(state.engine.running));
  if (typeof document !== 'undefined') {
    menuMusicController.setPaused('doc-hidden', Boolean(document.hidden));
  }
  menuMusicController.setTracks(getMenuMusicPlaylist(state.engine.menuMusicExtraTracks), fromUserGesture);
  menuMusicController.applyConfig(
    state.engine.menuMusicEnabled,
    clampMenuMusicVolume(state.engine.menuMusicVolume)
  );
  renderMenuMusicButton();
  syncOpenSettingsMenuMusicUi();
  creditsRollController.syncMusicDisplay();
}

function setMenuMusicExtraTracks(enabled: boolean): void {
  state.engine.menuMusicExtraTracks = Boolean(enabled);
  syncMenuMusicState(true);
  void persistConfig();
  renderChrome();
  showToast(
    state.engine.menuMusicExtraTracks
      ? L(
          'Bonus menu music enabled (+Circuits, +Anemo)',
          '已启用额外配乐（+Circuits、+Anemo）',
          'Zusätzliche Menümusik aktiviert (+Circuits, +Anemo)',
          'เปิดใช้งานเพลงโบนัสแล้ว (+Circuits, +Anemo)',
          'Đã bật nhạc nền bổ sung (+Circuits, +Anemo)'
        )
      : L(
          'Bonus menu music disabled (default 2-track playlist)',
          '已关闭额外配乐（恢复默认 2 首配乐）',
          'Zusätzliche Menümusik deaktiviert (Standard-Playlist)',
          'ปิดเพลงโบนัสแล้ว (กลับสู่เพลย์ลิสต์มาตรฐาน 2 เพลง)',
          'Đã tắt nhạc nền bổ sung (danh sách mặc định 2 bài)'
        ),
    'info'
  );
}

function toggleMenuMusicMute(): void {
  if (menuMusicController.isAwaitingGesture()) {
    menuMusicController.unlockFromUserGesture();
    renderChrome();
    return;
  }
  const curVol = clampMenuMusicVolume(state.engine.menuMusicVolume);
  let nextEnabled: boolean;
  if (state.engine.menuMusicEnabled && curVol <= 0) {
    state.engine.menuMusicVolume = DEFAULT_MENU_MUSIC_VOLUME;
    nextEnabled = true;
  } else {
    nextEnabled = !state.engine.menuMusicEnabled;
    if (nextEnabled && curVol <= 0) {
      state.engine.menuMusicVolume = DEFAULT_MENU_MUSIC_VOLUME;
    }
  }
  state.engine.menuMusicEnabled = nextEnabled;
  syncMenuMusicState();
  void persistConfig();
  renderChrome();
  const track = menuMusicController.getTrack();
  const pos = `${menuMusicController.getTrackIndex() + 1}/${menuMusicController.getTracks().length}`;
  showToast(
    nextEnabled
      ? L(
          `Menu music [${pos}]: ${track.title}`,
          `主菜单音乐 [${pos}]：${track.title}`,
          `Menümusik [${pos}]: ${track.title}`,
          `เพลงเมนูหลัก [${pos}]: ${track.title}`,
          `Nhạc menu [${pos}]: ${track.title}`
        )
      : L('Menu music muted', '已关闭主菜单音乐', 'Menümusik stummgeschaltet', 'ปิดเพลงเมนูหลักแล้ว', 'Đã tắt nhạc menu'),
    'info'
  );
}

function selectMenuMusicTrack(index: number): void {
  const curVol = clampMenuMusicVolume(state.engine.menuMusicVolume);
  const wasOff = !state.engine.menuMusicEnabled || curVol <= 0;
  if (wasOff) {
    if (curVol <= 0) {
      state.engine.menuMusicVolume = DEFAULT_MENU_MUSIC_VOLUME;
    }
    state.engine.menuMusicEnabled = true;
  }
  const track = menuMusicController.selectTrack(index, true);
  if (wasOff) {
    syncMenuMusicState();
    void persistConfig();
  } else {
    renderMenuMusicButton();
    syncOpenSettingsMenuMusicUi();
  }
  renderChrome();
  const pos = `${menuMusicController.getTrackIndex() + 1}/${menuMusicController.getTracks().length}`;
  showToast(
    L(
      `Menu music [${pos}]: ${track.title}`,
      `主菜单音乐 [${pos}]：${track.title}`,
      `Menümusik [${pos}]: ${track.title}`,
      `เพลงเมนูหลัก [${pos}]: ${track.title}`,
      `Nhạc menu [${pos}]: ${track.title}`
    ),
    'info'
  );
}

function skipMenuMusicTrack(): void {
  const tracks = menuMusicController.getTracks();
  const nextIdx = (menuMusicController.getTrackIndex() + 1) % tracks.length;
  selectMenuMusicTrack(nextIdx);
}

const uiClickSound = new UiClickSoundPlayer({
  createAudioContext: getSharedLauncherAudioContext,
});

function getUiClickSoundConfig(): UiClickSoundConfig {
  return {
    enabled: state.engine.audioCuesEnabled && state.engine.uiClickSoundsEnabled,
    volume: clampAudioVolume(state.engine.audioCuesVolume),
  };
}

function playUiButtonClick(force = false): void {
  uiClickSound.play(getUiClickSoundConfig(), { force });
}

function getAudioCueConfig(): AudioCueConfig {
  return {
    enabled: state.engine.audioCuesEnabled,
    volume: clampAudioVolume(state.engine.audioCuesVolume),
    onlyWhenUnfocused: state.engine.audioCuesOnlyWhenUnfocused,
    desktopAlertsEnabled: state.engine.desktopAlertsEnabled,
    events: state.engine.audioCueEvents,
  };
}

function triggerLobbyCue(
  kind: AudioCueKind,
  title?: string,
  body?: string,
  force = false
): void {
  const res = audioCueManager.trigger(kind, getAudioCueConfig(), {
    isUnfocused: isLauncherUnfocused(),
    isEngineRunning: Boolean(state.engine.running),
    force,
    title,
    body,
  });
  if (res.playedAudio) {
    menuMusicController.duck(1400);
  }
}

function toggleAudioCuesMute(): void {
  const next = !state.engine.audioCuesEnabled;
  state.engine.audioCuesEnabled = next;
  void persistConfig();
  renderChrome();
  if (next) {
    triggerLobbyCue('playerJoined', undefined, undefined, true);
  }
  showToast(
    next
      ? L('Lobby audio cues enabled', '已开启大厅提示音', 'Lobby-Signaltöne aktiviert', 'เปิดเสียงแจ้งเตือนล็อบบี้แล้ว', 'Đã bật âm báo sảnh')
      : L('Lobby audio cues muted', '已静音大厅提示音', 'Lobby-Signaltöne stummgeschaltet', 'ปิดเสียงแจ้งเตือนล็อบบี้แล้ว', 'Đã tắt âm báo sảnh'),
    'info'
  );
}

function getCurrentDiscordPresence(): DiscordPresencePayload {
  const inQm = Boolean(state.qm.searching || state.online.qm.inQueue);
  if (inQm && state.discord.qmStartedEpochSec == null) {
    state.discord.qmStartedEpochSec = Math.floor(Date.now() / 1000);
  } else if (!inQm) {
    state.discord.qmStartedEpochSec = null;
  }

  const liveRoom = isTauriRuntime() && state.online.connected && state.online.room.inRoom;
  const inRoom = hasActiveRoom();
  const rm = state.online.room;
  const liveMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const mapObj = MAPS[state.activeRoom.mapId] || MAPS.heck;
  const roomMapName = liveRoom
    ? String(liveMeta.display_name || rm.localMapProbe?.displayName || mapText(mapObj.id).name)
    : mapText(mapObj.id).name;
  const roomName = liveRoom
    ? rm.channelName || state.activeRoom.name
    : state.activeRoom.name;
  const roomPlayers = liveRoom
    ? Math.max(rm.members.length, state.activeRoom.seats.length)
    : state.activeRoom.seats.length;

  return computeDiscordPresence({
    running: state.engine.running,
    inQuickMatchQueue: inQm,
    qmStartedEpochSec: state.discord.qmStartedEpochSec,
    inRoom,
    roomName,
    roomMapName,
    roomPartyId: liveRoom ? rm.channelId || rm.channelName || 'vera20k-room' : state.activeRoom.id,
    roomPlayers,
    roomMaxPlayers: state.activeRoom.maxUsers,
    onlineConnected: state.online.connected,
    activeMod: state.user.activeMod,
  });
}

function syncDiscordPresence(force = false): void {
  if (!isTauriRuntime() || !state.engine.discordRpcEnabled) {
    state.discord.lastKey = '';
    return;
  }
  const payload = getCurrentDiscordPresence();
  const key = JSON.stringify(payload);
  if (!force && key === state.discord.lastKey) return;
  state.discord.lastKey = key;
  void setDiscordPresence(payload)
    .then((st) => {
      if (st) state.discord.status = st;
    })
    .catch(() => {});
}

async function handleDeepLinkAction(action: DeepLinkAction, replayed = false): Promise<void> {
  if (!replayed) {
    triggerLobbyCue(
      'roomAlert',
      L('VERA20k Invite Opened', '收到 VERA20k 邀请链接', 'VERA20k-Einladung geöffnet', 'เปิดลิงก์คำเชิญ VERA20k แล้ว', 'Đã mở liên kết mời VERA20k'),
      action.kind === 'join'
        ? action.roomName
        : action.kind === 'watch'
          ? action.matchId
          : action.shareCode
    );
  }
  if (action.kind === 'seed') {
    setTopSection('library', 'maps');
    openRandomMapModal(action.shareCode);
    showToast(
      L(
        `Loaded map seed from invite: ${action.shareCode}`,
        `已从邀请链接加载地图种子：${action.shareCode}`,
        `Karten-Seed aus Einladung geladen: ${action.shareCode}`
      ,
        `โหลดรหัสซี้ดแผนที่จากคำเชิญแล้ว: ${action.shareCode}`,
        `Đã tải mã seed bản đồ từ lời mời: ${action.shareCode}`
      ),
      'info'
    );
    return;
  }

  if (action.kind === 'join') {
    setTopSection('multiplayer', 'lobbies');
    if (!isTauriRuntime()) {
      const targetLower = action.roomName.toLowerCase();
      const match = state.rooms.find(
        (r) => r.name.toLowerCase() === targetLower || r.id.toLowerCase() === targetLower
      );
      if (match) {
        triggerLobbyPrimary(match.id);
      } else {
        showToast(
          L(
            `Preview mode: received room invite "${action.roomName}"`,
            `预览模式：收到房间邀请「${action.roomName}」`,
            `Vorschaumodus: Raumeinladung „${action.roomName}“ erhalten`
          ,
            `โหมดตัวอย่าง: ได้รับคำเชิญเข้าห้อง "${action.roomName}"`,
            `Chế độ xem thử: nhận lời mời vào phòng "${action.roomName}"`
          ),
          'info'
        );
      }
      return;
    }
    if (!state.online.connected) {
      state.pendingHostMap = null;
      state.pendingDeepLink = action;
      showToast(
        L(
          `Sign in to VERA 20000 Online to join "${action.roomName}"`,
          `请先登录 VERA 20000 Online 以加入房间「${action.roomName}」`,
          `Bei VERA 20000 Online anmelden, um „${action.roomName}“ beizutreten`
        ,
          `ลงชื่อเข้าใช้ VERA 20000 Online เพื่อเข้าร่วมห้อง "${action.roomName}"`,
          `Đăng nhập VERA 20000 Online để tham gia phòng "${action.roomName}"`
        ),
        'info'
      );
      openOnlineAuthModal('signin');
      return;
    }
    if (!action.password) {
      const targetLower = action.roomName.toLowerCase();
      const lockedMatch = getDisplayLobbies().find(
        (r) => r.name.toLowerCase() === targetLower && r.locked
      );
      if (lockedMatch) {
        openJoinPasswordModal(lockedMatch.name);
        return;
      }
    }
    try {
      const ev = await joinLobbyRoom(action.roomName, action.password || '');
      applyLobbyEvents(ev);
      openActiveRoom();
      showToast(
        L(
          `Joined room from invite: ${action.roomName}`,
          `已通过邀请链接加入房间：${action.roomName}`,
          `Raum über Einladung beigetreten: ${action.roomName}`
        ,
          `เข้าร่วมห้องจากคำเชิญแล้ว: ${action.roomName}`,
          `Đã vào phòng qua lời mời: ${action.roomName}`
        ),
        'success'
      );
    } catch (err) {
      showToast(String(err), 'warning');
    }
    return;
  }

  if (action.kind === 'watch') {
    setTopSection('multiplayer', 'watch');
    if (!isTauriRuntime()) {
      openWatchLaunchModal(action.matchId);
      return;
    }
    if (!state.online.connected) {
      state.pendingHostMap = null;
      state.pendingDeepLink = action;
      showToast(
        L(
          'Sign in to VERA 20000 Online to watch this live match',
          '请先登录 VERA 20000 Online 以观战该对局',
          'Bei VERA 20000 Online anmelden, um dieses Live-Match anzusehen'
        ,
          'ลงชื่อเข้าใช้ VERA 20000 Online เพื่อชมแมตช์สดนี้',
          'Đăng nhập VERA 20000 Online để xem trực tiếp trận này'
        ),
        'info'
      );
      openOnlineAuthModal('signin');
      return;
    }
    const existing = getDisplayLobbies().find((x) => x.id === action.matchId);
    if (existing) {
      openWatchLaunchModal(existing.id);
    } else {
      void triggerRealWatchMatch(action.matchId);
    }
  }
}

function getInstalledEngineVersionString(): string | null {
  return state.engine.liveProbeJson?.version || state.engine.versionStr || null;
}

function getPendingUpdateSummary(): {
  hasEngine: boolean;
  hasLauncher: boolean;
  hasAny: boolean;
  badgeLabel: string;
  summaryText: string;
} {
  const res = state.updates.result;
  const eng = res?.engine ?? null;
  const ln = res?.launcher ?? null;
  const hasEngine = Boolean(
    eng?.updateAvailable &&
      eng.latestVersion &&
      eng.latestVersion !== state.engine.skippedEngineVersion
  );
  const hasLauncher = Boolean(
    ln?.updateAvailable &&
      ln.latestVersion &&
      ln.latestVersion !== state.engine.skippedLauncherVersion
  );
  const hasAny = hasEngine || hasLauncher;
  const badgeLabel = hasEngine
    ? `↑ ${eng?.latestTag || `v${eng?.latestVersion}`}`
    : hasLauncher
      ? `↑ ${ln?.latestTag || `v${ln?.latestVersion}`}`
      : '';
  const hasError = Boolean(res && (res.engine.error || res.launcher.error));
  const summaryText = hasEngine
    ? L(
        `VERA20k Engine ${eng?.latestTag || ''} available`,
        `发现 VERA20k 引擎新版本 ${eng?.latestTag || ''}`,
        `VERA20k-Engine ${eng?.latestTag || ''} verfügbar`
      ,
        `มีอัปเดตเอนจิน VERA20k ${eng?.latestTag || ''}`,
        `Đã có VERA20k Engine ${eng?.latestTag || ''}`
      )
    : hasLauncher
      ? L(
          `Launcher ${ln?.latestTag || ''} available`,
          `发现启动器新版本 ${ln?.latestTag || ''}`,
          `Launcher ${ln?.latestTag || ''} verfügbar`
        ,
          `มีอัปเดตลอนเชอร์ ${ln?.latestTag || ''}`,
          `Đã có Trình khởi chạy ${ln?.latestTag || ''}`
        )
      : hasError
        ? L(
            'Update check encountered an error — click to retry',
            '部分更新检查失败 — 点击查看详情并重试',
            'Fehler bei der Update-Prüfung — klicken zum Wiederholen'
          ,
            'ตรวจสอบอัปเดตขัดข้อง — คลิกเพื่อลองใหม่',
            'Lỗi kiểm tra cập nhật — nhấp để thử lại'
          )
        : res && !eng?.currentVersion && eng?.latestTag
          ? L(
              `Official signed ${eng.latestTag} ready to download`,
              `官方签名版 ${eng.latestTag} 可供下载`,
              `Offiziell signierte ${eng.latestTag} zum Download bereit`
            ,
              `เวอร์ชันทางการ ${eng.latestTag} พร้อมดาวน์โหลด`,
              `Bản chính thức ${eng.latestTag} sẵn sàng tải về`
            )
          : res
            ? L(
                'Engine & launcher are up to date ✓',
                '引擎与启动器均已是最新版本 ✓',
                'Engine & Launcher sind aktuell ✓'
              ,
                'เอนจินและลอนเชอร์เป็นเวอร์ชันล่าสุดแล้ว ✓',
                'Engine & trình khởi chạy đã ở bản mới nhất ✓'
              )
            : L(
                'Check official signed VERA20k & launcher releases',
                '点击检查官方签名发布版本',
                'Nach offiziell signierten VERA20k- & Launcher-Releases suchen'
              ,
                'ตรวจสอบรุ่นอัปเดตทางการของ VERA20k และลอนเชอร์',
                'Kiểm tra bản phát hành VERA20k & trình khởi chạy chính thức'
              );
  return { hasEngine, hasLauncher, hasAny, badgeLabel, summaryText };
}

let updateCheckSeq = 0;

async function refreshUpdates(silent = true): Promise<UpdateCheckResult | null> {
  if (!isTauriRuntime()) {
    if (!silent) {
      showToast(
        L(
          'Update check requires the native Tauri desktop app',
          '更新检查仅在桌面客户端中可用',
          'Die Update-Prüfung ist nur in der Desktop-App verfügbar'
        ,
          'การตรวจสอบอัปเดตต้องใช้แอปเดสก์ท็อป',
          'Kiểm tra cập nhật yêu cầu ứng dụng máy tính'
        ),
        'info'
      );
    }
    return null;
  }
  const reqSeq = ++updateCheckSeq;
  state.updates.checking = true;
  renderChrome();
  refreshActiveModal();
  try {
    const res = await checkUpdates(getInstalledEngineVersionString());
    if (reqSeq !== updateCheckSeq) return res;
    if (res) {
      state.updates.result = res;
      if (!silent) {
        const pending = getPendingUpdateSummary();
        if (pending.hasAny) {
          showToast(pending.summaryText, 'info');
        } else if (res.engine.error || res.launcher.error) {
          showToast(
            res.engine.error ||
              res.launcher.error ||
              L('Update check failed', '检查更新失败', 'Update-Prüfung fehlgeschlagen', 'ตรวจสอบอัปเดตล้มเหลว', 'Kiểm tra cập nhật thất bại'),
            'warning'
          );
        } else if (res.engine.currentVersion) {
          showToast(
            L('You are on the latest version ✓', '当前已是最新版本 ✓', 'Du nutzt bereits die neueste Version ✓', 'คุณใช้เวอร์ชันล่าสุดอยู่แล้ว ✓', 'Bạn đang dùng phiên bản mới nhất ✓'),
            'success'
          );
        } else if (res.engine.latestTag) {
          showToast(
            L(
              `Official signed ${res.engine.latestTag} ready to download`,
              `已获取官方签名版本 ${res.engine.latestTag}`,
              `Offiziell signierte ${res.engine.latestTag} zum Download bereit`
            ,
              `เวอร์ชันทางการ ${res.engine.latestTag} พร้อมดาวน์โหลด`,
              `Bản chính thức ${res.engine.latestTag} sẵn sàng tải về`
            ),
            'info'
          );
        }
      }
    }
    return res;
  } catch (err) {
    if (reqSeq === updateCheckSeq && !silent) showToast(String(err), 'warning');
    return null;
  } finally {
    if (reqSeq === updateCheckSeq) {
      state.updates.checking = false;
      renderChrome();
      refreshActiveModal();
    }
  }
}

async function applyDownloadedEngineInstaller(path: string): Promise<void> {
  if (state.updates.downloading || state.updates.installing) return;
  state.updates.installing = 'engine';
  refreshActiveModal();
  try {
    const outcome = await installEngineInstaller(path, state.engine.veraBin, state.engine.ra2Dir);
    if (outcome.mode === 'installed') {
      if (outcome.installedBin) {
        state.engine.veraBin = outcome.installedBin;
        lastVersionProbedBin = null;
        void persistConfig();
      }
      await refreshEngineProbe(true);
      await refreshUpdates(true);
      showToast(
        L(
          'VERA20k engine installed & verified ✓',
          'VERA20k 引擎已自动安装并就绪 ✓',
          'VERA20k-Engine installiert & geprüft ✓',
          'ติดตั้งเอนจิน VERA20k สำเร็จ ✓',
          'Đã cài đặt VERA20k Engine thành công ✓'
        ),
        'success'
      );
    } else {
      showToast(
        L(
          'Opened verified VERA20k installer — complete setup to finish updating',
          '已启动官方校验安装包 — 请按向导完成安装',
          'Verifizierter VERA20k-Installer geöffnet — Setup abschließen',
          'เปิดตัวติดตั้ง VERA20k ที่ตรวจสอบแล้ว — ทำตามขั้นตอนให้เสร็จ',
          'Đã mở bộ cài VERA20k chính thức — hoàn tất cài đặt'
        ),
        'info'
      );
    }
  } finally {
    state.updates.installing = null;
    refreshActiveModal();
  }
}

async function applyDownloadedLauncherInstaller(path: string): Promise<void> {
  if (state.updates.downloading || state.updates.installing) return;
  state.updates.installing = 'launcher';
  refreshActiveModal();
  try {
    const outcome = await installLauncherInstaller(path);
    if (outcome.mode === 'restarting') {
      showToast(
        L(
          'Applying launcher update & restarting…',
          '正在应用启动器更新并自动重启…',
          'Launcher-Update wird installiert & neu gestartet…',
          'กำลังติดตั้งอัปเดตลอนเชอร์และรีสตาร์ท…',
          'Đang áp dụng bản cập nhật & khởi động lại Launcher…'
        ),
        'success'
      );
    } else if (outcome.mode === 'installed') {
      showToast(
        L(
          'Launcher updated — restart the launcher to use the new version ✓',
          '启动器已更新完成 — 请重启启动器以使用新版本 ✓',
          'Launcher aktualisiert — zum Nutzen neu starten ✓',
          'อัปเดตลอนเชอร์แล้ว — เปิดโปรแกรมใหม่เพื่อใช้งาน ✓',
          'Đã cập nhật Launcher — khởi động lại để dùng bản mới ✓'
        ),
        'success'
      );
    } else {
      showToast(
        L(
          'Opened verified launcher package — complete installation and restart',
          '已打开校验通过的启动器安装包 — 安装后重启即可',
          'Verifiziertes Launcher-Paket geöffnet — installieren & neu starten',
          'เปิดแพ็กเกจลอนเชอร์แล้ว — ติดตั้งและเปิดใหม่อีกครั้ง',
          'Đã mở gói cài đặt Launcher — cài đặt rồi khởi động lại'
        ),
        'info'
      );
    }
  } finally {
    state.updates.installing = null;
    refreshActiveModal();
  }
}

async function startEngineInstallerDownload(): Promise<void> {
  if (!isTauriRuntime() || state.updates.downloading || state.updates.installing) return;
  state.updates.downloading = true;
  state.updates.downloadTarget = 'engine';
  state.updates.downloadError = null;
  state.updates.downloadProgress = {
    target: 'engine',
    downloadedBytes: 0,
    totalBytes: state.updates.result?.engine.installerSize ?? 0,
    percent: 0,
    filename: state.updates.result?.engine.installerName ?? 'VERA20k',
    phase: 'downloading',
  };
  refreshActiveModal();
  let downloadedPath: string | null = null;
  try {
    const res = await downloadEngineInstaller();
    state.updates.downloadedInstaller = res;
    downloadedPath = res.path;
  } catch (err) {
    state.updates.downloadError = String(err);
    showToast(String(err), 'warning');
  } finally {
    state.updates.downloading = false;
    state.updates.downloadTarget = null;
    state.updates.downloadProgress = null;
    refreshActiveModal();
  }
  if (downloadedPath) {
    try {
      await applyDownloadedEngineInstaller(downloadedPath);
    } catch (err) {
      showToast(String(err), 'warning');
    }
    refreshActiveModal();
  }
}

async function startLauncherInstallerDownload(): Promise<void> {
  if (!isTauriRuntime() || state.updates.downloading || state.updates.installing) return;
  state.updates.downloading = true;
  state.updates.downloadTarget = 'launcher';
  state.updates.launcherDownloadError = null;
  state.updates.downloadProgress = {
    target: 'launcher',
    downloadedBytes: 0,
    totalBytes: state.updates.result?.launcher.installerSize ?? 0,
    percent: 0,
    filename: state.updates.result?.launcher.assetName ?? 'VERA20k-Launcher',
    phase: 'downloading',
  };
  refreshActiveModal();
  let downloadedPath: string | null = null;
  try {
    const res = await downloadLauncherInstaller();
    state.updates.downloadedLauncherInstaller = res;
    downloadedPath = res.path;
  } catch (err) {
    state.updates.launcherDownloadError = String(err);
    showToast(String(err), 'warning');
  } finally {
    state.updates.downloading = false;
    state.updates.downloadTarget = null;
    state.updates.downloadProgress = null;
    refreshActiveModal();
  }
  if (downloadedPath) {
    try {
      await applyDownloadedLauncherInstaller(downloadedPath);
    } catch (err) {
      showToast(String(err), 'warning');
    }
    refreshActiveModal();
  }
}

function openUpdatesCenter(): void {
  const session = createModalSession();
  openUpdateModal({
    get lang() {
      return state.lang;
    },
    isTauri: isTauriRuntime(),
    updates: state.updates,
    get autoCheckUpdates() {
      return state.engine.autoCheckUpdates;
    },
    get skippedEngineVersion() {
      return state.engine.skippedEngineVersion;
    },
    get skippedLauncherVersion() {
      return state.engine.skippedLauncherVersion;
    },
    openModal: session.open,
    isModalActive: session.isActive,
    closeModal,
    onCheckNow: async () => {
      await refreshUpdates(false);
    },
    onDownloadEngine: async () => {
      await startEngineInstallerDownload();
    },
    onDownloadLauncher: async () => {
      await startLauncherInstallerDownload();
    },
    onCancelDownload: async () => {
      await cancelEngineDownload().catch(() => {});
    },
    onOpenInstaller: async (path: string) => {
      try {
        await applyDownloadedEngineInstaller(path);
      } catch (err) {
        try {
          await openDownloadedInstaller(path);
        } catch (fallbackErr) {
          showToast(String(fallbackErr || err), 'warning');
        }
      }
    },
    onOpenLauncherInstaller: async (path: string) => {
      try {
        await applyDownloadedLauncherInstaller(path);
      } catch (err) {
        showToast(String(err), 'warning');
      }
    },
    onRevealInstaller: async (path: string) => {
      try {
        await openInFileManager(path, false);
      } catch (err) {
        showToast(String(err), 'warning');
      }
    },
    onOpenExternalUrl: async (url: string) => {
      try {
        await openExternalUrl(url);
      } catch (err) {
        showToast(String(err), 'warning');
      }
    },
    onToggleAutoCheck: (enabled: boolean) => {
      state.engine.autoCheckUpdates = enabled;
      void persistConfig();
    },
    onSkipEngineVersion: (version: string | null) => {
      state.engine.skippedEngineVersion = version;
      void persistConfig();
      renderChrome();
    },
    onSkipLauncherVersion: (version: string | null) => {
      state.engine.skippedLauncherVersion = version;
      void persistConfig();
      renderChrome();
    },
  });
}

// =========================================================================
// VERA Online Cloudflare Backend (Protocol v4) Helpers
// =========================================================================

function badgeNameFromIndex(idx: number | null | undefined, rank?: number | null, os?: number | null): string {
  if (typeof idx === 'number' && Number.isFinite(idx) && idx >= 0) {
    return badgeFromIndex(idx).nameEn;
  }
  if (typeof os === 'number' && Number.isFinite(os)) {
    return badgeFromOs(os, rank).nameEn;
  }
  return RANK_BADGES[0].nameEn;
}

function lookupLadderEntry(name: string): { os: number; rank: number; wins: number; losses: number; badge: string } | null {
  if (!name) return null;
  const exact = state.online.ladderMap[name];
  if (exact) return exact;
  const lower = name.toLowerCase();
  for (const [k, v] of Object.entries(state.online.ladderMap)) {
    if (k.toLowerCase() === lower) return v;
  }
  return null;
}

function setLadderEntry(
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

let myProfileRequestSeq = 0;

function resetLiveUserLadderStats(): void {
  state.user.os = 0;
  state.user.rank = 0;
  state.user.wins = 0;
  state.user.losses = 0;
  state.user.badge = '';
}

function resetOnlineLadderAndProfileState(): void {
  myProfileRequestSeq += 1;
  state.online.ladderMap = {};
  state.online.ladderRequestedNames.clear();
  state.online.pendingLadderNames.clear();
  state.online.ladderSeason = null;
  state.online.myProfile = null;
  state.online.myProfileLoadedFor = null;
  state.online.myProfileLoading = false;
}

function isGenericRosterPlaceholder(name: string | null | undefined): boolean {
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

function localizeGenericRosterLabel(name: string): string {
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

const DEMO_ROOM_NAME_LOCALIZATIONS: Record<string, { th: string; vi: string }> = {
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

const DEMO_RULE_TAG_LOCALIZATIONS: Record<string, { th: string; vi: string }> = {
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

function localizeRoomTitle(name: string, nameZh: string, nameDe?: string): string {
  const mapped = DEMO_ROOM_NAME_LOCALIZATIONS[name];
  return pickLang(state.lang, name, nameZh, nameDe ?? name, mapped?.th ?? name, mapped?.vi ?? name);
}

function localizeRoomRules(rules: string[], rulesZh: string[], rulesDe?: string[]): string[] {
  if (state.lang === 'en') return rules;
  if (state.lang === 'zh-CN') return rulesZh;
  if (state.lang === 'de') return rulesDe ?? rules;
  return rules.map((tag) => {
    const mapped = DEMO_RULE_TAG_LOCALIZATIONS[tag];
    if (!mapped) return tag;
    return state.lang === 'th' ? mapped.th : mapped.vi;
  });
}

function localizePreviewTeamTitle(title: string, titleZh: string, titleDe?: string): string {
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

function localizePreviewOdds(odds: string, oddsZh: string, oddsDe?: string): string {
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

function resolvePlayerBadgeForDisplay(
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

function lobbyHostLabel(): string {
  return state.online.lobbyUrl.replace(/^https?:\/\//i, '').replace(/\/+$/, '') || 'lobby.vera20k.org';
}

function formatTimeFromEpoch(sec?: number): string {
  const d = typeof sec === 'number' && sec > 0 ? new Date(sec * 1000) : new Date();
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function formatElapsedFromEpoch(sec?: number): string {
  if (typeof sec !== 'number' || sec <= 0) return '00:00';
  const diff = Math.max(0, Math.floor(Date.now() / 1000 - sec));
  const mins = Math.floor(diff / 60);
  const rem = diff % 60;
  return `${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

function guessFeaturedMapId(mapName: string | undefined | null): string {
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

function mapLiveChannelToRoom(ch: LobbyChannelSummary): RoomSummary {
  const rawMap = ch.room_summary?.map || '';
  const mapId = guessFeaturedMapId(rawMap || ch.name);
  const teams = ch.room_summary?.teams || [];
  const fmt =
    teams.length >= 2 && teams.every((n) => n > 0)
      ? teams.join('v')
      : ch.max_users === 2
        ? '1v1'
        : `${ch.max_users}P`;
  const locked = Boolean(ch.flags & 0x04);
  const ranked = ch.tournament > 0;
  const ping = ch.ping > 0 ? ch.ping : state.online.stats?.rttMs ?? 20;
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

function mapLiveMatchToRoom(m: LobbyMatchSummary, status: 'watch' | 'running'): RoomSummary {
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
    roomId: m.room_id ?? null,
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
    ping: state.online.stats?.rttMs ?? 20,
    region: 'VERA',
    locked: Boolean(m.keyed),
    ranked: false,
    watching: status === 'watch' ? 'Live Relay' : 'Private',
    mod: null,
    odds: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} watching` : 'In Progress',
    oddsZh: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} 观战中` : '对战进行中',
    oddsDe: status === 'watch' ? `${m.watchers ?? 0}/${m.max_watchers ?? 16} schauen zu` : 'Läuft',
    rules: [
      rawMap ? `Map: ${rawMap}` : 'Live Relay Match',
      `Mode: ${m.mode || 'Battle'}`,
      m.delay_seconds ? `Delay: ${m.delay_seconds}s` : 'Real-Time (0s delay)',
    ],
    rulesZh: [
      rawMap ? `地图：${rawMap}` : '直播中继对局',
      `模式：${localizeGameModeLabel(m.mode || 'Battle', 'zh-CN')}`,
      m.delay_seconds ? `延迟：${m.delay_seconds}秒` : '实时零延迟',
    ],
    rulesDe: [
      rawMap ? `Karte: ${rawMap}` : 'Live-Relay-Match',
      `Modus: ${localizeGameModeLabel(m.mode || 'Battle', 'de')}`,
      m.delay_seconds ? `Verzögerung: ${m.delay_seconds} s` : 'Echtzeit (0 s Verzögerung)',
    ],
    previewTeams: [
      { title: 'Team A', titleZh: '队伍 A', titleDe: 'Team A', slots: teamA },
      { title: 'Team B', titleZh: '队伍 B', titleDe: 'Team B', slots: teamB },
      { title: 'Observers', titleZh: '观战位', titleDe: 'Zuschauer', slots: [] },
    ],
  };
}

function isLiveOnline(): boolean {
  return isTauriRuntime() && !isSimulatedLobby();
}

function hasActiveRoom(): boolean {
  return isLiveOnline()
    ? state.online.connected && state.online.room.inRoom
    : state.activeRoom.joined;
}

function canEditActiveRoomMap(): boolean {
  return hasActiveRoom() && (!isLiveOnline() || state.online.room.isHost);
}

function clearLiveRoomState(): void {
  const rm = state.online.room;
  rm.inRoom = false;
  rm.channelName = '';
  rm.channelId = '';
  rm.isHost = false;
  rm.members = [];
  rm.readyMap = {};
  rm.allReadyNotifiedKey = null;
  rm.mapStatusMap = {};
  rm.hostOptions = null;
  rm.officialMapFileName = null;
  rm.officialRuleset = null;
  rm.roomEdition = 'yr';
  rm.roomProbe = null;
  rm.visitingLobby = false;
  rm.visitLobbyPending = false;
  rm.startPending = false;
  rm.isQuickMatch = false;
  rm.tournament = null;
  rm.qmAutoStarted = false;
  rm.stagingDigest = '';
  rm.randomMapMeta = null;
  state.activeRoom.joined = false;
  state.activeRoom.closedSeats = 0;
  state.activeRoom.queue = [];
  state.activeRoom.spectatorQueue = [];
  state.chatChannel = 'lobby';
  if (state.subTab === 'room') state.subTab = 'lobbies';
}

function resolveStandingBotLobbyMap(): LocalMapEntry | null {
  const heck = findMatchingLocalMapForFeatured('heck');
  if (heck) return heck;
  if (state.skirmish.mapPath) {
    const sk = state.localMaps.find((m) => m.path === state.skirmish.mapPath);
    if (sk) return sk;
  }
  return state.localMaps[0] || null;
}

function buildStandingBotLobby(): RoomSummary {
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
    ping: state.online.stats?.rttMs ?? 20,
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

function getDisplayLobbies(): RoomSummary[] {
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

function requestLadderForNames(names: string[]): void {
  const needed: string[] = [];
  const seen = new Set<string>();
  for (const raw of names) {
    const n = (raw || '').trim();
    if (!n || isGenericRosterPlaceholder(n)) continue;
    const lower = n.toLowerCase();
    if (seen.has(lower) || lookupLadderEntry(n) || state.online.ladderRequestedNames.has(lower)) continue;
    seen.add(lower);
    needed.push(n);
  }
  if (!needed.length) return;
  if (!state.online.connected) {
    for (const n of needed) {
      state.online.pendingLadderNames.add(n);
    }
    return;
  }
  for (const n of needed) {
    state.online.pendingLadderNames.delete(n);
    state.online.ladderRequestedNames.add(n.toLowerCase());
  }
  for (let i = 0; i < needed.length; i += 64) {
    const batch = needed.slice(i, i + 64);
    void sendLobbyCommand('ladder', { names: batch })
      .then((ev) => applyLobbyEvents(ev))
      .catch(() => {
        for (const n of batch) {
          state.online.ladderRequestedNames.delete(n.toLowerCase());
        }
      });
  }
}

function countryLabelToIndex(label: string): number {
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
  const idx = COUNTRIES.indexOf(canon as (typeof COUNTRIES)[number]);
  return idx > 0 ? idx - 1 : -2;
}

function countryIndexToLabel(index: number, isRandom?: boolean): string {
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

function speedLabelToCode(label: string): number {
  if (label.startsWith('90')) return 8;
  if (label.startsWith('45')) return 1;
  if (label.startsWith('30')) return 2;
  if (label.startsWith('20')) return 3;
  if (label.startsWith('15')) return 4;
  return 0; // 60 FPS (Fast)
}

function speedCodeToLabel(code: number): string {
  if (code === 8) return '90 FPS (VERA)';
  if (code === 1) return '45 FPS';
  if (code === 2) return '30 FPS';
  if (code === 3) return '20 FPS';
  if (code === 4) return '15 FPS';
  return '60 FPS (Fast)';
}

function getActiveRoomMode(): StockRoomMode {
  const r = state.activeRoom;
  const id = r.gameModeId || r.modeId;
  const byId = STOCK_ROOM_MODES.find((m) => m.id === id);
  if (byId) return byId;
  if (r.mode === 'FFA') return STOCK_ROOM_MODES[1];
  return getStockRoomModeByName(r.mode);
}

function isCountryBannedInRoom(country: string): boolean {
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

function enforceRoomBansOnSeats(): void {
  const r = state.activeRoom;
  for (const s of r.seats) {
    if (isCountryBannedInRoom(s.country)) {
      s.country = 'Random';
    }
  }
}

function setActiveRoomGameMode(modeId: number): void {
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

function resolveDefaultRoomMapPath(): string | null {
  if (state.online.room.localMapPath) return state.online.room.localMapPath;
  if (state.online.room.isQuickMatch) return null;
  const featured = findMatchingLocalMapForFeatured(state.activeRoom.mapId);
  if (featured) return featured.path;
  if (state.skirmish.mapPath) return state.skirmish.mapPath;
  return state.localMaps[0]?.path || null;
}

function buildHostOptionsPayload(): Record<string, unknown> {
  const r = state.activeRoom;
  const rm = state.online.room;
  const probe = rm.localMapProbe;
  const mode = getActiveRoomMode();
  const modeDef = resolveOnlineGameModeForEdition(mode.id, state.engine.liveProbeJson, rm.roomEdition);
  const modeIsFfa = !modeDef.allies_allowed || r.teamsCount === 0;
  const humanSeats = r.seats.filter((s) => !s.isAi);
  const aiSeats = modeDef.allowsAi ? r.seats.filter((s) => s.isAi) : [];
  const allHumans = [
    ...humanSeats.map((s, idx) => ({
      name: s.name,
      raw_slot_index: idx,
      role: { Player: { group: 0 } },
      slot: {
        color_index: s.colorIdx,
        color_random: Boolean(s.colorRandom),
        country: isCountryBannedInRoom(s.country) ? 0 : Math.max(0, countryLabelToIndex(s.country)),
        country_random: s.country === 'Random' || isCountryBannedInRoom(s.country),
        start_position: s.start > 0 ? { Position: s.start - 1 } : 'Auto',
        team: !modeIsFfa && r.teamsCount >= 2 && s.team >= 0 ? { Team: s.team } : 'None',
      },
    })),
    ...r.spectators.map((sp, i) => ({
      name: sp.name,
      raw_slot_index: Math.min(29, humanSeats.length + aiSeats.length + i),
      role: 'Observer',
      slot: {
        color_index: 8,
        color_random: false,
        country: 0,
        country_random: false,
        start_position: 'Auto',
        team: 'None',
      },
    })),
  ];

  const opponents = aiSeats.map((ai, i) => ({
    color_index: ai.colorIdx,
    color_random: Boolean(ai.colorRandom),
    country: isCountryBannedInRoom(ai.country) ? 0 : Math.max(0, countryLabelToIndex(ai.country)),
    country_random: ai.country === 'Random' || isCountryBannedInRoom(ai.country),
    difficulty: aiDifficultyToWireName(ai.aiDifficulty),
    raw_slot_index: humanSeats.length + i,
    start_position: ai.start > 0 ? { Position: ai.start - 1 } : 'Auto',
    team: !modeIsFfa && r.teamsCount >= 2 && ai.team >= 0 ? { Team: ai.team } : 'None',
  }));

  const occupiedCount = humanSeats.length + opponents.length;
  const aiSlotCap = Math.max(8, Math.min(30, Math.max(r.maxUsers, occupiedCount)));
  const aiSlots = Array.from({ length: aiSlotCap }, (_, idx) => ({
    slot_index: idx,
    valid: idx >= humanSeats.length && idx < occupiedCount,
  }));

  const humanNodes = allHumans.map((h, idx) => ({
    observer: h.role === 'Observer',
    priority: idx,
    source_order: idx,
  }));

  const openCount = Math.max(0, r.maxUsers - occupiedCount - Math.max(0, r.closedSeats));
  const observersAllowed = r.allowSpectators && mode.observers_allowed;
  const vacancies = Array.from({ length: 30 }, (_, idx) => {
    if (idx < occupiedCount) return 'closed';
    if (idx < occupiedCount + openCount) return 'open';
    if (observersAllowed && idx === 29 && occupiedCount + openCount < 30) return 'observer';
    return 'closed';
  });

  const mapCap = probe?.maxStartWaypoints || (MAPS[r.mapId]?.capacity ?? 8);
  const sha = probe?.sourceSha256 || '0'.repeat(64);
  const eff = probe?.effectiveDigest || sha;
  const isOfficialMixMap = Boolean(!rm.localMapPath && rm.officialMapFileName);
  const prevHostMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const prevLaunch = (rm.hostOptions?.launch || {}) as Record<string, unknown>;
  const prevSelectedMap =
    typeof prevLaunch.selected_map_file === 'string' ? prevLaunch.selected_map_file.trim() : '';
  const prevOfficialMatches =
    isOfficialMixMap &&
    Boolean(
      prevSelectedMap &&
        rm.officialMapFileName &&
        prevSelectedMap.toLowerCase() === rm.officialMapFileName.toLowerCase()
    );
  const preservedOfficialDigest =
    prevOfficialMatches && typeof prevHostMeta.digest === 'string' && prevHostMeta.digest.trim()
      ? prevHostMeta.digest.trim()
      : '';
  const preservedOfficialDisplayName =
    prevOfficialMatches &&
    typeof prevHostMeta.display_name === 'string' &&
    prevHostMeta.display_name.trim()
      ? prevHostMeta.display_name.trim()
      : '';
  const probedOfficialDisplayName =
    isOfficialMixMap && rm.officialMapFileName
      ? getOfficialQuickMatchMaps().find(
          (m) => m.file.toLowerCase() === rm.officialMapFileName!.toLowerCase()
        )?.name || ''
      : '';
  const mapFileName = probe?.mapFileName || rm.officialMapFileName || MAPS[r.mapId]?.scenario || 'HECK.MAP';
  const mapDisplayName =
    preservedOfficialDisplayName || probedOfficialDisplayName || probe?.displayName || mapText(r.mapId).name;

  const opts: Record<string, unknown> = {
    ally_change_allowed: modeDef.allies_allowed && r.options.allyChangeAllowed,
    bases: mode.requires_bases ? true : r.options.bases,
    bridges_destroyable: r.options.bridgesDestroyable,
    build_off_ally: modeDef.allies_allowed && r.options.buildOffAlly,
    crates: r.options.crates,
    default_ai_difficulty: 1,
    fog_of_war: r.options.fogOfWar,
    game_speed: speedLabelToCode(r.options.speed),
    harvester_truce: r.options.harvesterTruce,
    mcv_redeploy: r.options.mcvRepacks,
    multi_engineer: r.options.multiEngineer,
    short_game: r.options.shortGame,
    shroud: true,
    starting_credits: r.options.credits,
    super_weapons: r.options.superweapons,
    tech_level: r.options.techLevel,
    tiberium_grows: true,
    unit_count: r.options.unitCount,
  };
  if (r.teamsCount >= 2 && mode.class !== 'FreeForAll' && mode.class !== 'Cooperative' && !rm.isQuickMatch) {
    opts.teams = Math.min(15, r.teamsCount);
  }
  // Quick Match plays original rules (`lobby-protocol.md`: refuses host_rules, no_harvester_auto_attack & crate options)
  if (!rm.isQuickMatch) {
    if (r.options.noHarvesterAutoAttack) {
      opts.no_harvester_auto_attack = true;
    }
    const crateLimit = normalizeUpgradeCrateLimit(r.options.upgradeCrateLimit);
    if (crateLimit >= 2) {
      opts.upgrade_crate_limit = crateLimit;
    }
    if (r.options.extraUpgradeCrates) {
      opts.extra_upgrade_crates = true;
    }
    const bans = r.options.bans;
    if (bans.yuri || bans.france || bans.spy || bans.stolenTech) {
      opts.bans = {
        yuri: Boolean(bans.yuri),
        france: Boolean(bans.france),
        spy: Boolean(bans.spy),
        stolen_tech: Boolean(bans.stolenTech),
      };
    }
    const observerByLower = new Map(r.spectators.map((sp) => [sp.name.toLowerCase(), sp.name]));
    const seenQueue = new Set<string>();
    const queueNames: string[] = [];
    for (const rawName of [...r.queue.map((q) => q.name), ...r.spectatorQueue]) {
      const lower = rawName.toLowerCase();
      const canonical = observerByLower.get(lower);
      if (!canonical || seenQueue.has(lower)) continue;
      seenQueue.add(lower);
      queueNames.push(canonical);
    }
    if (queueNames.length > 0) {
      opts.queue = queueNames.slice(0, 30);
    }
    const hostRules: Record<string, unknown> = {};
    if (r.options.terrainDeformation) hostRules.terrain_deformation = true;
    if (r.options.superweaponLimit >= 2 && r.options.superweaponLimit <= 20) {
      hostRules.superweapon_limit = r.options.superweaponLimit;
    }
    if (r.options.buildingQueue) hostRules.building_production_queue = true;
    if (Object.keys(hostRules).length > 0) {
      opts.host_rules = hostRules;
    }
  }

  const payload: Record<string, unknown> = {
    cooperative_difficulty: 1,
    launch: {
      ai_player_count: opponents.length,
      humans: allHumans,
      local_player_index: 0,
      mode: buildProtocolModeDescriptor(modeDef),
      opponents,
      options: opts,
      pre_fill_house_roster: {
        ai_slots: aiSlots,
        fixed_tail: ['Neutral', 'Special'],
        human_nodes: humanNodes,
      },
      selected_map_file: mapFileName,
    },
    map_metadata: {
      byte_length: probe?.byteLength ?? 0,
      // An in-game guest refuses the map when this is not its `[Digest]` entry; the lobby also
      // requires a non-empty string (1..=128 bytes), so preserve the original host's digest on
      // handover for retail MIX maps that were not read from a loose file on disk.
      digest: probe?.mapDigest || preservedOfficialDigest || sha.slice(0, 32),
      display_name: mapDisplayName,
      effective_digest: eff,
      official: isOfficialMixMap,
      // An in-game guest also refuses it unless this is the map's start count, capped at 30.
      player_capacity: Math.min(mapCap, 30),
      source_sha256: sha,
    },
    observer_row: observersAllowed ? 29 : null,
    seed: rm.seed || 4242,
    vacancies,
  };
  if (rm.isQuickMatch) {
    payload.watching = 'delayed';
  } else if (r.watching === 'live' || r.watching === 'delayed') {
    payload.watching = r.watching;
  }
  if (rm.randomMapMeta && !rm.isQuickMatch) {
    payload.random_map = rm.randomMapMeta;
  }
  return payload;
}

function onlineRoomModFolder(isQuickMatch = state.online.room.isQuickMatch): string | null {
  return isQuickMatch ? null : state.user.activeMod;
}

async function ensureHostMapProbed(): Promise<RoomMapProbeResult | null> {
  const rm = state.online.room;
  const isOfficialTarget = !rm.localMapPath && Boolean(rm.officialMapFileName);
  const mapPath = isOfficialTarget ? rm.officialMapFileName : resolveDefaultRoomMapPath();
  if (!mapPath || !state.engine.veraBin) return null;
  const activeMode = getActiveRoomMode();
  const modeDef = resolveOnlineGameModeForEdition(
    activeMode.id,
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  if (
    (isOfficialTarget ? rm.officialMapFileName === mapPath : rm.localMapPath === mapPath) &&
    rm.localMapProbe &&
    rm.localMapProbeModeId === modeDef.id
  ) {
    return rm.localMapProbe;
  }
  try {
    const modFolder = onlineRoomModFolder();
    const probeRoom = roomForProbe(rm.hostOptions);
    const probed = probeRoom
      ? await probeRoomMap(
          state.engine.veraBin,
          state.engine.ra2Dir,
          modFolder,
          mapPath,
          modeDef.id,
          probeRoom
        )
      : await probeRoomMap(
          state.engine.veraBin,
          state.engine.ra2Dir,
          modFolder,
          mapPath,
          modeDef.id
        );
    if (isOfficialTarget) {
      rm.localMapPath = null;
      rm.officialMapFileName = mapPath;
    } else {
      rm.localMapPath = mapPath;
      rm.officialMapFileName = null;
    }
    rm.localMapProbe = probed;
    rm.localMapProbeModeId = modeDef.id;
    return probed;
  } catch (err) {
    showToast(
      L(
        `Map probe failed: ${String(err)}`,
        `地图校验失败：${String(err)}`,
        `Kartenprüfung fehlgeschlagen: ${String(err)}`
      ,
        `ตรวจสอบแผนที่ล้มเหลว: ${String(err)}`,
        `Kiểm tra bản đồ thất bại: ${String(err)}`
      ),
      'warning'
    );
    return null;
  }
}

/**
 * The room as the launched game reads it (VERA20k `docs/en/spawn.md`, "Online rooms"): the
 * lobby's pinned official ruleset with the room's options as the lobby last sent them. `null`
 * from a lobby that pins no ruleset, where every game plays its own rules as before.
 */
function roomForProbe(options: Record<string, unknown> | null): ProbeRoom | null {
  const ruleset = state.online.room.officialRuleset;
  const launch = options?.launch;
  if (!ruleset || !options || !launch || typeof launch !== 'object') return null;
  return { official_ruleset: ruleset, options };
}

/**
 * What the game will tell the room on this map: its rules digest under the room's official
 * ruleset and host rules, and the ruleset it plays. A probe holds while the game, the map, the
 * room's options and its pin do. A failure is shown once and holds as long, unless the player
 * tries again (`retry`).
 */
async function probeRoomAgreement(
  mapPath: string,
  room: ProbeRoom,
  retry = false
): Promise<RoomMapProbeResult | null> {
  const rm = state.online.room;
  const modFolder = onlineRoomModFolder();
  const key = JSON.stringify([
    state.engine.veraBin,
    getInstalledEngineVersionString(),
    state.engine.ra2Dir,
    mapPath,
    modFolder,
    room,
  ]);
  if (rm.roomProbe?.key === key && (rm.roomProbe.result || !retry)) return rm.roomProbe.result;
  if (!state.engine.veraBin) return null;
  const mode = (room.options.launch as Record<string, unknown>).mode as Record<string, unknown> | undefined;
  let result: RoomMapProbeResult | null = null;
  let error = '';
  try {
    result = await probeRoomMap(
      state.engine.veraBin,
      state.engine.ra2Dir,
      modFolder,
      mapPath,
      Number(mode?.id ?? 1),
      room
    );
  } catch (err) {
    error = String(err);
    showToast(
      L(
        `Room rules probe failed: ${error}`,
        `房间规则校验失败：${error}`,
        `Raumregel-Prüfung fehlgeschlagen: ${error}`
      ,
        `ตรวจสอบกติกาห้องล้มเหลว: ${error}`,
        `Kiểm tra luật phòng thất bại: ${error}`
      ),
      'warning'
    );
  }
  rm.roomProbe = { key, result, error };
  // A guest's footer offers to try again while the probe fails.
  renderAll();
  return result;
}

/** The official ruleset fields of `ready`, `map_status` and `start`, from a room probe. */
function officialRulesFields(agreement: RoomMapProbeResult | null): Record<string, string> {
  return agreement
    ? {
        official_rules_version: agreement.officialRulesVersion,
        official_rules_digest: agreement.officialRulesDigest,
      }
    : {};
}

async function publishHostOptions(uploadMapIfNeeded = false): Promise<void> {
  if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom || !state.online.room.isHost) {
    return;
  }
  const rm = state.online.room;
  const hadMapTarget = Boolean(
    (!rm.localMapPath && rm.officialMapFileName) || resolveDefaultRoomMapPath()
  );
  const probed = await ensureHostMapProbed();
  if (state.engine.veraBin && hadMapTarget && !probed) {
    return;
  }
  const payload = buildHostOptionsPayload();
  const accepted = state.online.room.hostOptions;
  state.online.room.hostOptions = payload;
  try {
    let res: Awaited<ReturnType<typeof sendLobbyCommand>>;
    try {
      res = await sendLobbyCommand('options', { options: payload });
    } catch (err) {
      // The room's own options stay what the lobby last accepted: the host's game plays them
      // (`game_started` carries none).
      if (state.online.room.hostOptions === payload) state.online.room.hostOptions = accepted;
      throw err;
    }
    applyLobbyEvents(res);
    if (uploadMapIfNeeded && state.online.room.localMapPath) {
      state.online.room.mapUploading = true;
      renderAll();
      try {
        await uploadRoomMap(state.online.room.localMapPath);
      } catch {
        // Library maps or already uploaded maps may already be available
      } finally {
        state.online.room.mapUploading = false;
        renderAll();
      }
    }
  } catch (err) {
    showToast(String(err), 'warning');
  }
}

async function sendGuestChoice(observer = false): Promise<void> {
  if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom || state.online.room.isHost) {
    return;
  }
  const r = state.activeRoom;
  const me = r.seats.find((s) => s.isMe);
  const row = me ? Math.max(0, r.seats.indexOf(me)) : 0;
  // Protocol v4 `choices` always requires all 6 fields of `SkirmishLocalSlot` (`validSlot`);
  // unseated spectators requesting a seat or queue send random country/color so the host assigns a free color.
  const slot: Record<string, unknown> =
    !observer && !me
      ? {
          color_index: 0,
          color_random: true,
          country: 0,
          country_random: true,
          start_position: 'Auto',
          team: 'None',
        }
      : {
          color_index: observer ? OBSERVER_COLOR_INDEX : me?.colorIdx ?? 2,
          color_random: observer ? false : Boolean(me?.colorRandom),
          country: me ? Math.max(0, countryLabelToIndex(me.country)) : 0,
          country_random: me ? me.country === 'Random' : false,
          start_position: me && me.start > 0 ? { Position: me.start - 1 } : 'Auto',
          team: !observer && r.teamsCount > 0 && me && me.team >= 0 ? { Team: me.team } : 'None',
        };
  try {
    const res = await sendLobbyCommand('choices', { row, slot, observer });
    applyLobbyEvents(res);
  } catch (err) {
    showToast(String(err), 'warning');
  }
}

async function syncGuestMapAndReady(
  revision: number,
  hostOptions: Record<string, unknown>,
  retry = false
): Promise<void> {
  if (!isTauriRuntime() || !state.online.connected || !state.online.room.inRoom) return;
  const rm = state.online.room;
  const meta = (hostOptions.map_metadata || {}) as Record<string, unknown>;
  const targetSha = String(meta.source_sha256 || '').toLowerCase();
  const launch = (hostOptions.launch || {}) as Record<string, unknown>;
  const modeId = Number(((launch.mode as Record<string, unknown> | undefined)?.id ?? 1));
  const rawSelectedMap = typeof launch.selected_map_file === 'string' ? launch.selected_map_file.trim() : '';
  const isOfficialMap = Boolean(meta.official);
  const safeOfficialMapName =
    isOfficialMap && isSafeBareLogicalMapName(rawSelectedMap) ? rawSelectedMap : null;
  const downloadFileName = isSafeBareLogicalMapName(rawSelectedMap) ? rawSelectedMap : 'custom.map';
  const room = roomForProbe(hostOptions);

  const version =
    state.engine.liveProbeJson?.version ||
    rm.localMapProbe?.version ||
    state.engine.versionStr ||
    '';
  const rulesDigest =
    state.engine.liveProbeJson?.game_modes?.find((m) => m.id === modeId)?.rules_digest ||
    state.engine.liveProbeJson?.rules_digest ||
    rm.localMapProbe?.rulesDigest ||
    '';

  let probeRes: RoomMapProbeResult | null = null;
  let agreement: RoomMapProbeResult | null = null;
  const cacheTargetMatches = isOfficialMap
    ? Boolean(rm.localMapPath || (safeOfficialMapName && rm.officialMapFileName === safeOfficialMapName))
    : Boolean(rm.localMapPath);
  if (
    cacheTargetMatches &&
    rm.localMapProbe &&
    rm.localMapProbe.sourceSha256 === targetSha &&
    rm.localMapProbeModeId === modeId
  ) {
    probeRes = rm.localMapProbe;
  } else if (targetSha.length === 64 && state.engine.veraBin) {
    // Retail MIX maps (`official: true`) live inside the local retail MIX archives and are not
    // uploaded to the lobby; probe them directly by validated bare logical filename first (with
    // `--room` when available so Classic RA2 rooms resolve under RA2 roots in one pass).
    if (safeOfficialMapName) {
      try {
        const directProbe = room
          ? await probeRoomAgreement(safeOfficialMapName, room, retry)
          : await probeRoomMap(
              state.engine.veraBin,
              state.engine.ra2Dir,
              onlineRoomModFolder(),
              safeOfficialMapName,
              modeId
            );
        if (directProbe && directProbe.sourceSha256 === targetSha) {
          rm.localMapPath = null;
          rm.officialMapFileName = safeOfficialMapName;
          rm.localMapProbe = directProbe;
          rm.localMapProbeModeId = modeId;
          probeRes = directProbe;
          if (room) agreement = directProbe;
        }
      } catch {
        // Fall through to loose-file/lobby download lookup below.
      }
    }
    if (!probeRes) {
      // Try downloading / matching local map by SHA-256 automatically
      rm.mapDownloading = true;
      renderAll();
      try {
        const dl = await downloadRoomMap(state.engine.veraBin, targetSha, downloadFileName);
        rm.localMapPath = dl.path;
        rm.officialMapFileName = null;
        probeRes = await probeRoomMap(
          state.engine.veraBin,
          state.engine.ra2Dir,
          onlineRoomModFolder(),
          dl.path,
          modeId
        );
        rm.localMapProbe = probeRes;
        rm.localMapProbeModeId = modeId;
      } catch {
        probeRes = null;
      } finally {
        rm.mapDownloading = false;
        renderAll();
      }
    }
  }

  const randomMapObj = (hostOptions.random_map || null) as Record<string, unknown> | null;
  const stagingDigest = await computeStagingDigestHex(randomMapObj?.start_staging);
  rm.stagingDigest = stagingDigest;

  const hasMap = Boolean(probeRes && (targetSha.length !== 64 || probeRes.sourceSha256 === targetSha));
  // In a room the lobby pinned official rules for, the game reports what it will play there; a
  // player whose game cannot play the room stays unready.
  const probeMapTarget =
    rm.localMapPath || (safeOfficialMapName ? rm.officialMapFileName || safeOfficialMapName : null);
  if (!agreement && room && hasMap && probeMapTarget) {
    agreement = await probeRoomAgreement(probeMapTarget, room, retry);
  }
  const mapDigest = hasMap && probeRes ? probeRes.sourceSha256 : '';
  const effDigest = hasMap && probeRes ? probeRes.effectiveDigest : '0'.repeat(64);
  const verToSend = agreement?.version || probeRes?.version || version;
  const rulesToSend = agreement?.rulesDigest || probeRes?.rulesDigest || rulesDigest;
  const officialRules = officialRulesFields(agreement);

  try {
    const ms = await sendLobbyCommand('map_status', {
      status: hasMap ? 1 : 0,
      revision,
      version: verToSend,
      rules_digest: rulesToSend,
      ...officialRules,
      map_digest: mapDigest,
      effective_map_digest: effDigest,
      staging_digest: stagingDigest,
    });
    applyLobbyEvents(ms);
    if (hasMap && (!room || agreement)) {
      const rd = await sendLobbyCommand('ready', {
        ready: true,
        revision,
        version: verToSend,
        rules_digest: rulesToSend,
        ...officialRules,
        map_digest: mapDigest,
        effective_map_digest: effDigest,
        staging_digest: stagingDigest,
      });
      applyLobbyEvents(rd);
    }
  } catch {
    // Non-fatal if revision already advanced
  }
}

function hydrateActiveRoomFromHostOptions(revision: number, hostOptions: Record<string, unknown>): void {
  const r = state.activeRoom;
  const rm = state.online.room;
  rm.revision = revision;
  rm.hostOptions = hostOptions;
  rm.randomMapMeta =
    hostOptions.random_map && typeof hostOptions.random_map === 'object'
      ? (hostOptions.random_map as Record<string, unknown>)
      : null;
  r.revision = revision;

  const launch = (hostOptions.launch || {}) as Record<string, unknown>;
  const opts = (launch.options || {}) as Record<string, unknown>;
  const humans = Array.isArray(launch.humans) ? (launch.humans as Record<string, unknown>[]) : [];
  const opponents = Array.isArray(launch.opponents) ? (launch.opponents as Record<string, unknown>[]) : [];
  const meta = (hostOptions.map_metadata || {}) as Record<string, unknown>;
  const displayName = String(meta.display_name || launch.selected_map_file || '');
  if (displayName) {
    r.mapId = guessFeaturedMapId(displayName);
  }
  // Synchronously reconcile official MIX map state so a host handover before async
  // `syncGuestMapAndReady` completes never drops or replaces the room's retail MIX map.
  const targetSha = String(meta.source_sha256 || '').toLowerCase();
  const rawSelected = typeof launch.selected_map_file === 'string' ? launch.selected_map_file.trim() : '';
  const nextOfficialMap =
    Boolean(meta.official) && isSafeBareLogicalMapName(rawSelected) ? rawSelected : null;
  if (nextOfficialMap) {
    if (rm.officialMapFileName !== nextOfficialMap || rm.localMapPath !== null) {
      rm.officialMapFileName = nextOfficialMap;
      rm.localMapPath = null;
      if (targetSha.length === 64 && rm.localMapProbe?.sourceSha256 !== targetSha) {
        rm.localMapProbe = null;
        rm.localMapProbeModeId = null;
      }
    }
  } else {
    const hadOfficial = Boolean(rm.officialMapFileName);
    rm.officialMapFileName = null;
    if (
      (hadOfficial && !rm.localMapPath) ||
      (targetSha.length === 64 && rm.localMapProbe && rm.localMapProbe.sourceSha256 !== targetSha)
    ) {
      rm.localMapProbe = null;
      rm.localMapProbeModeId = null;
    }
  }
  const hasExplicitTeams = typeof opts.teams === 'number';
  r.teamsCount = hasExplicitTeams ? Math.max(0, Math.min(15, Number(opts.teams))) : 0;
  const launchMode = (launch.mode || {}) as Record<string, unknown>;
  rm.roomEdition = detectRoomEdition(rm.officialRuleset, launchMode);
  const resolvedMode =
    typeof launchMode.id === 'number'
      ? getStockRoomModeById(launchMode.id)
      : launchMode.class === 'FreeForAll' || (!hasExplicitTeams && r.teamsCount === 0)
        ? STOCK_ROOM_MODES[1]
        : STOCK_ROOM_MODES[0];
  const resolvedOnlineMode = resolveOnlineGameModeForEdition(
    resolvedMode.id,
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  if (r.gameModeId !== resolvedMode.id || r.modeId !== resolvedMode.id) {
    rm.localMapProbe = null;
    rm.localMapProbeModeId = null;
  }
  r.gameModeId = resolvedMode.id;
  r.modeId = resolvedMode.id;
  r.mode = resolvedMode.name;
  r.options.speed = speedCodeToLabel(Number(opts.game_speed ?? 0));
  r.options.credits = Number(opts.starting_credits ?? 10000);
  r.options.unitCount = Number(opts.unit_count ?? 10);
  r.options.techLevel = Number(opts.tech_level ?? 10);
  r.options.shortGame = Boolean(opts.short_game ?? true);
  r.options.superweapons = Boolean(opts.super_weapons ?? false);
  r.options.mcvRepacks = Boolean(opts.mcv_redeploy ?? true);
  r.options.bases = Boolean(opts.bases ?? true);
  r.options.crates = Boolean(opts.crates ?? false);
  r.options.upgradeCrateLimit = normalizeUpgradeCrateLimit(opts.upgrade_crate_limit);
  r.options.extraUpgradeCrates = Boolean(opts.extra_upgrade_crates ?? false);
  r.options.fogOfWar = Boolean(opts.fog_of_war ?? false);
  r.options.buildOffAlly = Boolean(opts.build_off_ally ?? true);
  r.options.multiEngineer = Boolean(opts.multi_engineer ?? false);
  r.options.harvesterTruce = Boolean(opts.harvester_truce ?? false);
  r.options.bridgesDestroyable = Boolean(opts.bridges_destroyable ?? true);
  r.options.allyChangeAllowed = Boolean(opts.ally_change_allowed ?? true);
  r.options.noHarvesterAutoAttack = Boolean(opts.no_harvester_auto_attack ?? false);
  const bansObj = (opts.bans || {}) as Record<string, unknown>;
  r.options.bans = {
    yuri: Boolean(bansObj.yuri ?? false),
    france: Boolean(bansObj.france ?? false),
    spy: Boolean(bansObj.spy ?? false),
    stolenTech: Boolean(bansObj.stolen_tech ?? false),
  };
  const hostRules = (opts.host_rules || {}) as Record<string, unknown>;
  r.options.terrainDeformation = Boolean(hostRules.terrain_deformation ?? false);
  r.options.buildingQueue = Boolean(hostRules.building_production_queue ?? false);
  const swLim = Number(hostRules.superweapon_limit ?? 0);
  r.options.superweaponLimit = swLim >= 2 && swLim <= 20 ? swLim : 0;
  r.allowSpectators =
    hostOptions.observer_row === undefined
      ? resolvedMode.observers_allowed
      : hostOptions.observer_row !== null;
  r.watching =
    hostOptions.watching === 'live' || hostOptions.watching === 'delayed'
      ? String(hostOptions.watching)
      : 'off';
  const myNick = (state.online.nickname || state.user.name).toLowerCase();
  const rawQueue = Array.isArray(opts.queue) ? (opts.queue as unknown[]) : [];

  const newSeats: RoomSeat[] = [];
  const newSpecs: { id: string; name: string; os: number; isMe: boolean }[] = [];
  let maxExplicitTeam = -1;

  for (const h of humans) {
    const name = String(h.name || 'Player');
    const isMe = name.toLowerCase() === myNick;
    const isHost = name.toLowerCase() === rm.hostName.toLowerCase();
    const lad = lookupLadderEntry(name);
    const isObs = h.role === 'Observer';
    if (isObs) {
      newSpecs.push({ id: `spec-${name}`, name, os: lad?.os ?? 16.67, isMe });
      continue;
    }
    const slot = (h.slot || {}) as Record<string, unknown>;
    const startObj = slot.start_position as Record<string, unknown> | string | undefined;
    const startPos =
      startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
        ? startObj.Position + 1
        : 0;
    const teamObj = slot.team as Record<string, unknown> | string | undefined;
    const explicitTeam =
      teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number'
        ? Math.max(0, Math.min(14, teamObj.Team))
        : null;
    if (explicitTeam !== null && explicitTeam > maxExplicitTeam) {
      maxExplicitTeam = explicitTeam;
    }
    const teamIdx = explicitTeam ?? 0;
    const rawColor = Number(slot.color_index ?? 0);
    newSeats.push({
      id: `human-${name}`,
      name,
      isHost,
      isMe,
      isAi: false,
      os: lad?.os ?? null,
      badge: lad?.badge || '',
      team: teamIdx,
      country: countryIndexToLabel(Number(slot.country ?? 0), Boolean(slot.country_random)),
      colorIdx: getLobbyColor(rawColor).index,
      colorRandom: Boolean(slot.color_random),
      start: startPos,
      ready: Boolean(rm.readyMap[name]),
    });
  }

  opponents.forEach((ai, i) => {
    const startObj = ai.start_position as Record<string, unknown> | string | undefined;
    const startPos =
      startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
        ? startObj.Position + 1
        : 0;
    const teamObj = ai.team as Record<string, unknown> | string | undefined;
    const explicitTeam =
      teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number'
        ? Math.max(0, Math.min(14, teamObj.Team))
        : null;
    if (explicitTeam !== null && explicitTeam > maxExplicitTeam) {
      maxExplicitTeam = explicitTeam;
    }
    const teamIdx = explicitTeam ?? 0;
    const aiDiff = wireNameToAiDifficulty(ai.difficulty);
    const rawColor = Number(ai.color_index ?? ((i + 2) % 8));
    newSeats.push({
      id: `ai-${i}`,
      name: `VERA AI (#${i + 1})`,
      isHost: false,
      isMe: false,
      isAi: true,
      os: aiDifficultyToOs(aiDiff),
      badge: 'AI',
      team: teamIdx,
      country: countryIndexToLabel(Number(ai.country ?? 0), Boolean(ai.country_random)),
      colorIdx: getLobbyColor(rawColor).index,
      colorRandom: Boolean(ai.color_random),
      start: startPos,
      ready: true,
      aiDifficulty: aiDiff,
    });
  });

  // Preserve teams for native VERA20k Battle / RA2 FreeForAll rooms that omit `opts.teams` while assigning explicit `slot.team`
  if (!hasExplicitTeams && maxExplicitTeam >= 0 && resolvedOnlineMode.allies_allowed) {
    r.teamsCount = Math.max(2, Math.min(15, maxExplicitTeam + 1));
  }

  if (newSeats.length > 0 || newSpecs.length > 0) {
    r.seats = newSeats;
    r.spectators = newSpecs;
  }
  const seatedLower = new Set(r.seats.map((s) => s.name.toLowerCase()));
  const seenHydratedQueue = new Set<string>();
  const hydratedQueueNames: string[] = [];
  for (const item of rawQueue) {
    const qName = String(item || '').trim();
    const lower = qName.toLowerCase();
    if (!qName || seatedLower.has(lower) || seenHydratedQueue.has(lower)) continue;
    seenHydratedQueue.add(lower);
    hydratedQueueNames.push(qName);
  }
  r.spectatorQueue = [...hydratedQueueNames];
  r.queue = hydratedQueueNames.map((qName) => ({
    id: `q-${qName}`,
    name: qName,
    os: state.online.ladderMap[qName]?.os ?? 16.67,
    isMe: qName.toLowerCase() === myNick,
  }));
  if (Array.isArray(hostOptions.vacancies)) {
    const cap = Math.max(r.maxUsers, r.seats.length);
    const openVacancies = (hostOptions.vacancies as unknown[])
      .slice(0, cap)
      .filter((v) => v === 'open').length;
    r.closedSeats = Math.max(0, cap - r.seats.length - openVacancies);
  }
}

function resolveRoomRandomPicksBeforeStart(): boolean {
  const r = state.activeRoom;
  let changed = false;
  const selectable = getSelectableCountries();
  const allowedCountries = selectable.filter(
    (c) => !isCountryBannedInRoom(c.label) && !isCountryBannedInRoom(c.name || '')
  );
  const countryPool = allowedCountries.length > 0 ? allowedCountries : selectable;
  const usedColors = new Set<number>();
  for (const s of r.seats) {
    if (!s.colorRandom) usedColors.add(s.colorIdx);
  }
  const pickFreeColor = (): number => {
    const retail = LOBBY_COLORS.filter((c) => c.retail && !usedColors.has(c.index));
    if (retail.length > 0) return retail[0].index;
    const anyFree = LOBBY_COLORS.filter((c) => !usedColors.has(c.index));
    if (anyFree.length > 0) return anyFree[0].index;
    return LOBBY_COLORS[0].index;
  };
  const seenConcrete = new Set<number>();
  for (const s of r.seats) {
    if ((s.country === 'Random' || isCountryBannedInRoom(s.country)) && countryPool.length > 0) {
      const idx = Math.floor(Math.random() * countryPool.length);
      s.country = countryIndexToLabel(countryPool[idx].index, false);
      changed = true;
    }
    if (s.colorRandom || (r.seats.length <= 8 && seenConcrete.has(s.colorIdx))) {
      const nextColor = pickFreeColor();
      s.colorIdx = nextColor;
      s.colorRandom = false;
      usedColors.add(nextColor);
      changed = true;
    }
    seenConcrete.add(s.colorIdx);
  }
  return changed;
}

async function startOnlineRoomMatch(): Promise<void> {
  const rm = state.online.room;
  if (!isTauriRuntime() || !state.online.connected || !rm.inRoom) return;
  if (!rm.isHost) {
    showToast(
      L(
        'Only the room host can start the match.',
        '只有房主可以开始比赛',
        'Nur der Raum-Host kann das Match starten.'
      ,
        'เฉพาะโฮสต์ของห้องเท่านั้นที่เริ่มแมตช์ได้',
        'Chỉ chủ phòng mới có thể bắt đầu trận đấu.'
      ),
      'warning'
    );
    return;
  }
  const r = state.activeRoom;
  if (r.seats.length < 2) {
    showToast(
      L(
        'Need at least 2 playing participants (humans or AI) to start.',
        '至少需要 2 名参赛者（玩家或电脑）才能开始比赛',
        'Mindestens 2 Teilnehmer (Spieler oder KI) zum Starten erforderlich.'
      ,
        'ต้องมีผู้เข้าแข่งขันอย่างน้อย 2 ฝ่าย (ผู้เล่นหรือ AI) เพื่อเริ่มแมตช์',
        'Cần ít nhất 2 bên tham chiến (người chơi hoặc AI) để bắt đầu.'
      ),
      'warning'
    );
    return;
  }
  if (!state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Configure VERA20k binary and Retail YR folder first.',
        '请先配置 VERA20k 程序路径和原版游戏目录。',
        'Bitte zuerst VERA20k-Programmdatei und Original-YR-Ordner konfigurieren.'
      ,
        'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
        'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước.'
      ),
      'warning'
    );
    openAccountModal();
    return;
  }

  // Resolve any Random countries/colors or duplicate colors (<=8 players) before start so
  // every participant agrees on concrete slots (`cncnet_spawn.rs:877-885`).
  if (!rm.isQuickMatch && resolveRoomRandomPicksBeforeStart()) {
    r.revision++;
    renderAll();
    showToast(
      L(
        'Resolved random colors/countries and synced room — click Start once players re-sync.',
        '已解析随机颜色/国家并同步给房间成员，请再次点击开始',
        'Zufällige Farben/Länder aufgelöst & synchronisiert — erneut Start klicken, sobald alle synchron sind.'
      ,
        'สุ่มสี/ประเทศและซิงค์ห้องแล้ว — คลิกเริ่มเกมอีกครั้งเมื่อผู้เล่นซิงค์ครบ',
        'Đã chốt màu/quốc gia ngẫu nhiên và đồng bộ phòng — nhấn Bắt đầu khi mọi người đồng bộ xong.'
      ),
      'info'
    );
    await publishHostOptions(false);
    return;
  }

  rm.startPending = true;
  renderAll();
  try {
    const probed = await ensureHostMapProbed();
    if (!probed) {
      throw new Error('Select a valid local map before starting the online match.');
    }
    const room = roomForProbe(rm.hostOptions);
    const agreementMapTarget = rm.localMapPath || rm.officialMapFileName;
    const agreement =
      room && agreementMapTarget ? await probeRoomAgreement(agreementMapTarget, room, true) : null;
    if (room && !agreement) {
      throw new Error(rm.roomProbe?.error || 'VERA20k could not probe this room.');
    }
    const reported = agreement ?? probed;
    const users = [
      ...r.seats.filter((s) => !s.isAi).map((s) => s.name),
      ...r.spectators.map((sp) => sp.name),
    ];
    const res = await sendLobbyCommand('start', {
      users,
      revision: rm.revision,
      version: reported.version,
      rules_digest: reported.rulesDigest,
      ...officialRulesFields(agreement),
      effective_map_digest: probed.effectiveDigest,
      staging_digest: rm.stagingDigest || '',
    });
    if (rm.localMapPath) recordRecentMap(rm.localMapPath);
    applyLobbyEvents(res);
  } catch (err) {
    rm.startPending = false;
    rm.qmAutoStarted = false;
    showToast(String(err), 'warning');
    renderAll();
  }
}

async function handleGameStartedEvent(payload: Record<string, unknown>): Promise<void> {
  const rm = state.online.room;
  rm.startPending = false;
  rm.visitingLobby = false;
  rm.visitLobbyPending = false;
  const matchId = String(payload.match_id || '');
  rm.activeMatchId = matchId;
  triggerLobbyCue(
    'matchStarting',
    L('VERA20k — Match Starting!', 'VERA20k — 对局启动！', 'VERA20k — Match startet!', 'VERA20k — เริ่มแมตช์แล้ว!', 'VERA20k — Trận đấu bắt đầu!'),
    rm.channelName
      ? L(
          `Launching VERA20k for room "${rm.channelName}"`,
          `房间「${rm.channelName}」正在启动游戏`,
          `VERA20k wird für Raum „${rm.channelName}“ gestartet`
        ,
          `กำลังเริ่ม VERA20k สำหรับห้อง "${rm.channelName}"`,
          `Đang khởi chạy VERA20k cho phòng "${rm.channelName}"`
        )
      : L(
          'Launching VERA20k via Cloudflare Relay',
          '正在通过 Cloudflare 中继启动 VERA20k',
          'VERA20k wird über Cloudflare-Relay gestartet'
        ,
          'กำลังเริ่ม VERA20k ผ่านรีเลย์ Cloudflare',
          'Đang khởi chạy VERA20k qua Cloudflare Relay'
        )
  );
  if (!state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Match started, but VERA20k binary/RA2 folder is not configured!',
        '对局已开始，但尚未配置 VERA20k 程序或 RA2 目录！',
        'Match gestartet, aber VERA20k-Programm/RA2-Ordner nicht konfiguriert!'
      ,
        'แมตช์เริ่มแล้ว แต่ยังไม่ได้ตั้งค่าไฟล์ VERA20k หรือโฟลเดอร์ RA2!',
        'Trận đấu đã bắt đầu nhưng chưa cấu hình VERA20k / thư mục RA2!'
      ),
      'warning'
    );
    openAccountModal();
    return;
  }
  const hostOpts = rm.hostOptions || buildHostOptionsPayload();
  const mapMeta = (hostOpts.map_metadata || {}) as Record<string, unknown>;
  const mapName = String(mapMeta.display_name || mapText(state.activeRoom.mapId).name);
  if (rm.localMapPath) recordRecentMap(rm.localMapPath);
  const backToRoom = !rm.isQuickMatch;
  const tournament = rm.tournament ?? (rm.isQuickMatch ? 1 : 0);
  if (matchId) {
    const usersArr = Array.isArray(payload.users) ? payload.users : [];
    state.online.resumableMatch = {
      matchId,
      gameStarted: payload,
      hostOptions: hostOpts,
      pings: new Array<number>(usersArr.length).fill(0),
      pingsConfirmed: false,
      mapPath: rm.localMapPath,
      mapName,
      backToRoom,
      tournament,
    };
  }
  showToast(
    L(
      'Match started — launching VERA20k via Cloudflare Relay…',
      '比赛已启动 — 正在通过 Cloudflare 中继启动 VERA20k…',
      'Match gestartet — VERA20k wird über Cloudflare-Relay gestartet…'
    ,
      'แมตช์เริ่มแล้ว — กำลังเปิด VERA20k ผ่านรีเลย์ Cloudflare…',
      'Trận đã bắt đầu — đang mở VERA20k qua Cloudflare Relay…'
    ),
    'success'
  );
  try {
    state.engine.lastLaunchMeta = null;
    const res = await launchOnlineMatch(
      state.engine.veraBin,
      state.engine.ra2Dir,
      onlineRoomModFolder(rm.isQuickMatch),
      payload,
      hostOpts,
      rm.localMapPath,
      backToRoom,
      tournament > 0 ? tournament : undefined
    );
    showToast(
      L(
        `Online multiplayer match launched (PID ${res.pid})`,
        `多人对战已启动 (PID ${res.pid})`,
        `Online-Mehrspielerpartie gestartet (PID ${res.pid})`
      ,
        `เริ่มแมตช์ออนไลน์แล้ว (PID ${res.pid})`,
        `Đã khởi chạy trận trực tuyến (PID ${res.pid})`
      ),
      'success'
    );
  } catch (err) {
    showToast(
      L(
        `Failed to launch online match: ${String(err)}`,
        `启动在线对战失败：${String(err)}`,
        `Online-Match konnte nicht gestartet werden: ${String(err)}`
      ,
        `เริ่มแมตช์ออนไลน์ล้มเหลว: ${String(err)}`,
        `Không thể khởi chạy trận trực tuyến: ${String(err)}`
      ),
      'warning'
    );
  }
}

async function triggerResumeOnlineMatch(): Promise<void> {
  const rmMatch = state.online.resumableMatch;
  if (!rmMatch) return;
  if (!isTauriRuntime() || !state.online.connected) {
    openOnlineAuthModal('signin');
    return;
  }
  if (!state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Configure VERA20k binary and Retail YR folder first.',
        '请先配置 VERA20k 程序与原版尤里的复仇目录。',
        'Bitte zuerst das VERA20k-Programm und den Original-YR-Ordner konfigurieren.'
      ,
        'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
        'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước.'
      ),
      'warning'
    );
    openAccountModal('install');
    return;
  }
  try {
    showToast(
      L(
        'Requesting fresh match resume grant…',
        '正在请求中继重连票据…',
        'Fordere neue Wiederverbindungs-Freigabe an…'
      ,
        'กำลังขอตั๋วเชื่อมต่อแมตช์ใหม่…',
        'Đang yêu cầu vé kết nối lại trận đấu…'
      ),
      'info'
    );
    state.engine.lastLaunchMeta = null;
    const res = await resumeOnlineMatch(
      state.engine.veraBin,
      state.engine.ra2Dir,
      onlineRoomModFolder(rmMatch.backToRoom === false || state.online.room.isQuickMatch),
      rmMatch.matchId,
      rmMatch.gameStarted,
      rmMatch.hostOptions,
      rmMatch.pings,
      rmMatch.mapPath,
      rmMatch.backToRoom ?? !state.online.room.isQuickMatch,
      rmMatch.tournament ?? (state.online.room.tournament ?? (state.online.room.isQuickMatch ? 1 : 0))
    );
    state.online.room.activeMatchId = rmMatch.matchId;
    showToast(
      L(
        `Reconnected to active match (PID ${res.pid})`,
        `已重连至对局 (PID ${res.pid})`,
        `Wieder mit laufendem Match verbunden (PID ${res.pid})`
      ,
        `เชื่อมต่อกลับเข้าสู่แมตช์แล้ว (PID ${res.pid})`,
        `Đã kết nối lại trận đang diễn ra (PID ${res.pid})`
      ),
      'success'
    );
    renderAll();
  } catch (err) {
    const msg = String(err);
    showToast(msg, 'warning');
    if (msg.toLowerCase().includes('unknown_match') || msg.toLowerCase().includes('404') || msg.toLowerCase().includes('409')) {
      state.online.resumableMatch = null;
      if (state.online.room.inRoom && state.online.room.isQuickMatch) {
        clearLiveRoomState();
        if (state.online.connected) {
          void sendLobbyCommand('join', { channel: 'Lob_41_2', key: '' })
            .then((r) => applyLobbyEvents(r))
            .catch(() => {});
        }
      }
      renderAll();
    }
  }
}

function getOfficialQuickMatchMaps(): { file: string; name: string }[] {
  if (state.user.activeMod) return [];
  const raw = state.engine.liveProbeJson?.quick_match_maps;
  if (!Array.isArray(raw)) return [];
  const out: { file: string; name: string }[] = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const file = typeof item.file === 'string' ? item.file.trim() : '';
    if (!isSafeBareLogicalMapName(file)) continue;
    const name = typeof item.name === 'string' && item.name.trim() ? item.name.trim() : file;
    out.push({ file, name });
  }
  return out;
}

function applyResolvedQuickMatchSetup(): void {
  const paired = state.online.qm.paired;
  const rm = state.online.room;
  if (!paired || !rm.isHost || !rm.isQuickMatch) return;

  const selectable = getSelectableCountries().map((c) => c.index);
  const resolved = resolveQuickMatchPicks(paired.seed, paired.host, paired.guest, selectable);
  const r = state.activeRoom;
  r.gameModeId = 1;
  r.modeId = 1;
  r.mode = 'Battle';
  r.teamsCount = 0;
  r.maxUsers = 2;
  r.watching = 'delayed';
  r.options.speed = '60 FPS (Fast)';
  r.options.credits = 10000;
  r.options.unitCount = 10;
  r.options.techLevel = 10;
  r.options.shortGame = true;
  r.options.superweapons = false;
  r.options.mcvRepacks = true;
  r.options.noHarvesterAutoAttack = false;
  r.options.upgradeCrateLimit = 0;
  r.options.extraUpgradeCrates = false;
  r.options.terrainDeformation = false;
  r.options.buildingQueue = false;
  r.options.superweaponLimit = 0;
  r.options.bans = { yuri: false, france: false, spy: false, stolenTech: false };
  rm.officialMapFileName = null;
  rm.roomEdition = 'yr';
  rm.randomMapMeta = null;
  rm.stagingDigest = '';
  rm.localMapProbe = null;
  rm.localMapProbeModeId = null;

  // Deterministic 2P map pick (`seed % count`, docs/en/lobby-protocol.md):
  // Prefer the engine-probed official retail 2-player Battle pool (`quick_match_maps`, matching
  // in-game `official_duel`) so Launcher and in-game WOL players always share retail maps with
  // zero map transfer; fall back to eligible local 2P loose maps for older engine binaries.
  const official2p = getOfficialQuickMatchMaps();
  const local2p = selectQuickMatchLocalMaps({
    localMaps: state.localMaps,
    hdPreviews: state.hdPreviews,
    cardPreviews: state.mapCardPreviews,
  });
  if (official2p.length > 0) {
    const picked = official2p[pickQuickMatchMapIndex(paired.seed, official2p.length)];
    rm.localMapPath = null;
    rm.officialMapFileName = picked.file;
    rm.localMapProbe = null;
    r.mapId = guessFeaturedMapId(picked.name || picked.file);
  } else if (local2p.length > 0) {
    const picked = local2p[pickQuickMatchMapIndex(paired.seed, local2p.length)];
    rm.localMapPath = picked.path;
    rm.officialMapFileName = null;
    rm.localMapProbe = null;
    r.mapId = guessFeaturedMapId(picked.name || picked.filename);
  } else {
    rm.localMapPath = null;
    rm.officialMapFileName = null;
    rm.localMapProbe = null;
    const featured2p = Object.values(MAPS).filter((m) => m.capacity === 2 || m.spawns.length === 2);
    if (featured2p.length > 0) {
      const picked = featured2p[pickQuickMatchMapIndex(paired.seed, featured2p.length)];
      r.mapId = picked.id;
    }
  }

  const myNick = (state.online.nickname || state.user.name).toLowerCase();
  const makeSeat = (entry: { name: string; country: number; color: number }, isHostSeat: boolean): RoomSeat => {
    const lad = lookupLadderEntry(entry.name);
    return {
      id: `human-${entry.name}`,
      name: entry.name,
      isHost: isHostSeat,
      isMe: entry.name.toLowerCase() === myNick,
      isAi: false,
      os: lad?.os ?? null,
      badge: lad?.badge || '',
      team: 0,
      country: countryIndexToLabel(entry.country, false),
      colorIdx: getLobbyColor(entry.color).index,
      colorRandom: false,
      start: 0,
      ready: false,
    };
  };
  r.seats = [makeSeat(resolved.host, true), makeSeat(resolved.guest, false)];
  r.spectators = [];
  r.queue = [];
  r.spectatorQueue = [];
}

function maybeAutoStartQuickMatch(): void {
  const rm = state.online.room;
  if (!rm.inRoom || !rm.isHost || !rm.isQuickMatch || rm.qmAutoStarted || rm.startPending) return;
  const humans = state.activeRoom.seats.filter((s) => !s.isAi);
  if (humans.length !== 2) return;
  const allReady = humans.every(
    (s) => rm.readyMap[s.name] === true && rm.mapStatusMap[s.name] === 1
  );
  if (allReady) {
    rm.qmAutoStarted = true;
    void startOnlineRoomMatch();
  }
}

async function handleQuickMatchPairing(qmData: {
  seed: number;
  host: { name: string; country: number; color: number };
  guest: { name: string; country: number; color: number };
}): Promise<void> {
  invalidatePendingBotTakeover();
  leaveQuickMatchQueueIfActive(false);
  state.online.qm.paired = qmData;
  state.online.room.isQuickMatch = true;
  state.online.room.qmAutoStarted = false;
  const myNick = (state.online.nickname || state.user.name).toLowerCase();
  const roomName = `${qmData.host.name}'s_game`;
  const isHost = qmData.host.name.toLowerCase() === myNick;
  const opponentName = isHost ? qmData.guest.name : qmData.host.name;
  triggerLobbyCue(
    'matchFound',
    L('VERA20k — Quick Match Found!', 'VERA20k — 快速匹配成功！', 'VERA20k — Schnellspiel gefunden!', 'VERA20k — พบคู่ต่อสู้จับคู่ด่วน!', 'VERA20k — Đã tìm thấy trận Đấu Nhanh!'),
    L(`Opponent: ${opponentName}`, `对手：${opponentName}`, `Gegner: ${opponentName}`, `คู่ต่อสู้: ${opponentName}`, `Đối thủ: ${opponentName}`)
  );
  state.online.qm.statusLines.push(
    L(
      `Match found! ${qmData.host.name} vs ${qmData.guest.name} (seed ${qmData.seed})`,
      `匹配成功！${qmData.host.name} 对阵 ${qmData.guest.name}（种子 ${qmData.seed}）`,
      `Match gefunden! ${qmData.host.name} gegen ${qmData.guest.name} (Seed ${qmData.seed})`
    ,
      `พบแมตช์แล้ว! ${qmData.host.name} ปะทะ ${qmData.guest.name} (ซี้ด ${qmData.seed})`,
      `Đã tìm thấy trận! ${qmData.host.name} vs ${qmData.guest.name} (seed ${qmData.seed})`
    )
  );
  showToast(
    L(
      `Quick Match found! Opponent: ${opponentName}`,
      `匹配成功！对手：${opponentName}`,
      `Schnellspiel gefunden! Gegner: ${opponentName}`
    ,
      `จับคู่ด่วนสำเร็จ! คู่ต่อสู้: ${opponentName}`,
      `Tìm trận thành công! Đối thủ: ${opponentName}`
    ),
    'success'
  );
  renderAll();

  try {
    if (isHost) {
      if (isTauriRuntime() && state.engine.veraBin && !state.engine.liveProbeJson && !state.user.activeMod) {
        await ensureQuickMatchProbeReady();
      }
      state.online.room.seed = qmData.seed;
      const ev = await createLobbyRoom(roomName, 2, '', true, 1, true);
      applyLobbyEvents(ev);
    } else {
      const ev = await joinPairedQuickMatch(roomName);
      applyLobbyEvents(ev);
    }
  } catch (err) {
    state.online.room.isQuickMatch = false;
    state.online.room.tournament = null;
    showToast(
      L(
        `Quick Match join failed: ${String(err)}`,
        `加入快速匹配失败：${String(err)}`,
        `Beitritt zum Schnellen Spiel fehlgeschlagen: ${String(err)}`
      ,
        `เข้าร่วมจับคู่ด่วนล้มเหลว: ${String(err)}`,
        `Tham gia Đấu Nhanh thất bại: ${String(err)}`
      ),
      'warning'
    );
  }
}

function applyLobbyEvents(payload: LobbyEventsPayload): void {
  if (!payload || !Array.isArray(payload.events) || payload.events.length === 0) return;
  let dirty = false;
  let chatDirty = false;
  const namesToFetch: string[] = [];

  for (const ev of payload.events) {
    if (typeof ev.sequence === 'number') {
      if (state.online.seenSeqs.has(ev.sequence)) continue;
      if (state.online.seenSeqs.size > 5000) state.online.seenSeqs.clear();
      state.online.seenSeqs.add(ev.sequence);
    }
    const p = (ev.payload || {}) as Record<string, unknown>;
    if (ev.kind === 'joined' || ev.kind === 'created' || ev.kind === 'room_reopened') {
      const ch = p.channel as Record<string, unknown> | undefined;
      const chName = String(ch?.name || '');
      const chKind = Number(ch?.kind ?? 0);
      const rawMembers = Array.isArray(p.members) ? (p.members as Record<string, unknown>[]) : [];
      const parsedMembers = rawMembers.map((m) => ({
        player_id: String(m.player_id || ''),
        name: String(m.name || ''),
        flags: Number(m.flags || 0),
        squad: m.squad ? String(m.squad) : undefined,
        clan_tag: m.clan_tag ? String(m.clan_tag) : undefined,
      }));
      for (const m of parsedMembers) {
        if (m.name && m.name !== 'matchbot') namesToFetch.push(m.name);
      }

      if (chName === 'Lob_41_2') {
        state.online.members = parsedMembers;
        if (p.visit === true) {
          state.online.room.visitLobbyPending = false;
          if (
            state.online.room.inRoom &&
            state.subTab === 'room' &&
            state.chatChannel === 'room'
          ) {
            state.online.room.visitingLobby = false;
            if (isTauriRuntime() && state.online.connected && state.online.features.includes('visit_lobby')) {
              void sendLobbyCommand('end_visit', {})
                .then((r) => applyLobbyEvents(r))
                .catch(() => {});
            }
          } else {
            state.online.room.visitingLobby = true;
          }
        } else {
          leaveQuickMatchQueueIfActive(false);
        }
        dirty = true;
      } else if (chName === 'Lob_40_0') {
        state.online.qm.inQueue = true;
        ensureQuickMatchSearchTimerStarted();
        dirty = true;
      } else if (chKind === 41 && chName) {
        leaveQuickMatchQueueIfActive(false);
        const rm = state.online.room;
        const myNick = (state.online.nickname || state.user.name).toLowerCase();
        const hostMem = parsedMembers.find((m) => Boolean(m.flags & 1)) || parsedMembers[0];
        rm.inRoom = true;
        rm.channelName = chName;
        rm.channelId = String(ch?.id || chName);
        rm.tournament = ch && ch.tournament !== undefined ? Number(ch.tournament) || 0 : null;
        if (ch && ch.game_flags !== undefined) {
          rm.isQuickMatch = (Number(ch.game_flags) & 0x1800) !== 0;
        }
        rm.members = parsedMembers;
        rm.hostName = hostMem?.name || state.online.nickname || state.user.name;
        rm.isHost = rm.hostName.toLowerCase() === myNick;
        rm.readyMap = {};
        rm.allReadyNotifiedKey = null;
        rm.mapStatusMap = {};
        rm.activeMatchId = null;
        rm.startPending = false;
        rm.visitingLobby = false;
        rm.visitLobbyPending = false;
        if (ev.kind === 'room_reopened') {
          rm.roomChatLines.push({
            time: formatTimeFromEpoch(),
            from: 'System',
            system: true,
            text: L(
              'Match ended — room reopened for rematch.',
              '上一局已结束，房间已重新开放，可立即开始下一局！',
              'Match beendet — Raum für Revanche wieder geöffnet.'
            ,
              'จบแมตช์แล้ว — เปิดห้องอีกครั้งสำหรับนัดล้างตา',
              'Trận đấu kết thúc — phòng đã mở lại để tái đấu.'
            ),
          });
        } else {
          rm.officialMapFileName = null;
          rm.roomEdition = 'yr';
          if (ev.kind === 'created') {
            rm.officialRuleset = null;
            rm.hostOptions = null;
            rm.roomProbe = null;
          }
          if (!rm.isHost) {
            rm.localMapPath = null;
            rm.localMapProbe = null;
            rm.localMapProbeModeId = null;
            rm.officialRuleset = null;
            rm.roomProbe = null;
          }
          rm.roomChatLines = [
            {
              time: formatTimeFromEpoch(),
              from: 'System',
              system: true,
              text: L(
                `Entered live room: ${chName} (Host: ${rm.hostName})`,
                `已加入在线房间：${chName}（房主：${rm.hostName}）`,
                `Live-Raum betreten: ${chName} (Host: ${rm.hostName})`
              ,
                `เข้าร่วมห้องออนไลน์แล้ว: ${chName} (โฮสต์: ${rm.hostName})`,
                `Đã vào phòng trực tuyến: ${chName} (Chủ phòng: ${rm.hostName})`
              ),
            },
          ];
        }

        const r = state.activeRoom;
        const prevSeatsByName = new Map(
          r.seats.filter((s) => !s.isAi).map((s) => [s.name.toLowerCase(), s])
        );
        const prevAiSeats =
          ev.kind === 'room_reopened' &&
          resolveOnlineGameModeForEdition(
            getActiveRoomMode().id,
            state.engine.liveProbeJson,
            rm.roomEdition
          ).allowsAi
            ? r.seats.filter((s) => s.isAi).map((s) => ({ ...s, ready: true }))
            : [];
        r.joined = true;
        r.id = rm.channelId;
        r.name = chName;
        r.nameZh = chName;
        r.nameDe = chName;
        r.maxUsers = Number(ch?.max_users || r.maxUsers || 30);
        r.closedSeats = 0;
        const joinPalette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
        const usedJoinColors: number[] = [];
        const reopenedHumans: RoomSeat[] = parsedMembers.map((m, idx) => {
          const prev = ev.kind === 'room_reopened' ? prevSeatsByName.get(m.name.toLowerCase()) : undefined;
          const lad = lookupLadderEntry(m.name);
          const colorIdx = prev ? prev.colorIdx : pickFreeColorIndex(usedJoinColors, joinPalette, idx);
          usedJoinColors.push(colorIdx);
          return {
            id: `human-${m.name}`,
            name: m.name,
            isHost: m.name.toLowerCase() === rm.hostName.toLowerCase(),
            isMe: m.name.toLowerCase() === myNick,
            isAi: false,
            os: lad?.os ?? prev?.os ?? null,
            badge: lad?.badge || prev?.badge || '',
            team: prev ? prev.team : r.teamsCount > 0 ? idx % r.teamsCount : 0,
            country: prev ? prev.country : 'Random',
            colorIdx,
            colorRandom: prev?.colorRandom,
            start: prev ? prev.start : 0,
            ready: false,
          };
        });
        const keptAiSeats = prevAiSeats.slice(0, Math.max(0, r.maxUsers - reopenedHumans.length));
        r.seats = [...reopenedHumans, ...keptAiSeats];
        r.spectators = [];
        r.queue = [];
        r.spectatorQueue = [];
        state.topSection = 'multiplayer';
        state.subTab = 'room';
        state.chatChannel = 'room';
        dirty = true;

        if (ev.kind === 'room_reopened') {
          state.online.resumableMatch = null;
        }
        if (rm.isHost && (ev.kind === 'created' || ev.kind === 'room_reopened')) {
          if (rm.isQuickMatch) {
            if (state.online.qm.paired && parsedMembers.length >= 2) {
              applyResolvedQuickMatchSetup();
              void publishHostOptions(true);
            }
            // Wait for paired guest to join before publishing Quick Match HostOptions
          } else {
            void publishHostOptions(true);
          }
        }
      }
    } else if (ev.kind === 'member_joined') {
      const m = p.member as Record<string, unknown> | undefined;
      if (m && m.name) {
        const entry = {
          player_id: String(m.player_id || ''),
          name: String(m.name || ''),
          flags: Number(m.flags || 0),
          squad: m.squad ? String(m.squad) : undefined,
          clan_tag: m.clan_tag ? String(m.clan_tag) : undefined,
        };
        if (entry.name !== 'matchbot') namesToFetch.push(entry.name);
        if (p.visit === true || !state.online.room.inRoom) {
          const idx = state.online.members.findIndex((x) => x.name === entry.name);
          if (idx >= 0) state.online.members[idx] = entry;
          else state.online.members.push(entry);
        } else {
          const rm = state.online.room;
          const idx = rm.members.findIndex((x) => x.name.toLowerCase() === entry.name.toLowerCase());
          const wasAlreadyInRoom = idx >= 0;
          if (idx >= 0) rm.members[idx] = entry;
          else rm.members.push(entry);
          if (!wasAlreadyInRoom) {
            rm.allReadyNotifiedKey = null;
          }
          const myNickLower = (state.online.nickname || state.user.name).toLowerCase();
          if (
            !wasAlreadyInRoom &&
            entry.name.toLowerCase() !== myNickLower &&
            entry.name.toLowerCase() !== 'matchbot'
          ) {
            triggerLobbyCue(
              'playerJoined',
              L('Player Joined Room', '玩家加入房间', 'Spieler hat Raum betreten', 'ผู้เล่นเข้าร่วมห้อง', 'Người chơi vào phòng'),
              L(
                `${entry.name} joined ${rm.channelName}`,
                `${entry.name} 加入了 ${rm.channelName}`,
                `${entry.name} ist ${rm.channelName} beigetreten`
              ,
                `${entry.name} เข้าร่วม ${rm.channelName}`,
                `${entry.name} đã vào ${rm.channelName}`
              )
            );
          }
          if (
            rm.isHost &&
            rm.isQuickMatch &&
            state.online.qm.paired &&
            entry.name.toLowerCase() === state.online.qm.paired.guest.name.toLowerCase()
          ) {
            applyResolvedQuickMatchSetup();
            void publishHostOptions(true);
          } else {
            if (
              entry.name.toLowerCase() !== 'matchbot' &&
              !state.activeRoom.seats.some((s) => s.name.toLowerCase() === entry.name.toLowerCase()) &&
              !state.activeRoom.spectators.some((s) => s.name.toLowerCase() === entry.name.toLowerCase())
            ) {
              const lad = lookupLadderEntry(entry.name);
              const openSlots = Math.max(
                0,
                state.activeRoom.maxUsers -
                  state.activeRoom.seats.length -
                  Math.max(0, state.activeRoom.closedSeats)
              );
              if (openSlots > 0) {
                const joinPalette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
                state.activeRoom.seats.push({
                  id: `human-${entry.name}`,
                  name: entry.name,
                  isHost: false,
                  isMe: entry.name.toLowerCase() === (state.online.nickname || '').toLowerCase(),
                  isAi: false,
                  os: lad?.os ?? null,
                  badge: lad?.badge || '',
                  team:
                    state.activeRoom.teamsCount > 0
                      ? state.activeRoom.seats.length % state.activeRoom.teamsCount
                      : 0,
                  country: 'Random',
                  colorIdx: pickFreeColorIndex(
                    state.activeRoom.seats.map((s) => s.colorIdx),
                    joinPalette,
                    state.activeRoom.seats.length
                  ),
                  start: 0,
                  ready: false,
                });
                state.activeRoom.closedSeats = Math.min(
                  state.activeRoom.closedSeats,
                  Math.max(0, state.activeRoom.maxUsers - state.activeRoom.seats.length)
                );
              } else {
                const isMeJoiner = entry.name.toLowerCase() === (state.online.nickname || '').toLowerCase();
                state.activeRoom.spectators.push({
                  id: `spec-${entry.name}`,
                  name: entry.name,
                  os: lad?.os ?? 16.67,
                  isMe: isMeJoiner,
                });
                if (!state.activeRoom.queue.some((q) => q.name.toLowerCase() === entry.name.toLowerCase())) {
                  state.activeRoom.queue.push({
                    id: `q-${entry.name}`,
                    name: entry.name,
                    os: lad?.os ?? 16.67,
                    isMe: isMeJoiner,
                  });
                }
                if (!state.activeRoom.spectatorQueue.includes(entry.name)) {
                  state.activeRoom.spectatorQueue.push(entry.name);
                }
              }
            }
            if (rm.isHost) {
              void publishHostOptions(false);
            }
          }
        }
        dirty = true;
      }
    } else if (ev.kind === 'member_left') {
      const name = String(p.name || '');
      if (name) {
        if (p.visit === true || !state.online.room.inRoom) {
          state.online.members = state.online.members.filter((x) => x.name !== name);
        } else {
          const rm = state.online.room;
          rm.members = rm.members.filter((x) => x.name.toLowerCase() !== name.toLowerCase());
          delete rm.readyMap[name];
          rm.allReadyNotifiedKey = null;
          delete rm.mapStatusMap[name];
          const wasSeated = state.activeRoom.seats.some((s) => s.name === name);
          state.activeRoom.seats = state.activeRoom.seats.filter((s) => s.name !== name);
          state.activeRoom.spectators = state.activeRoom.spectators.filter((s) => s.name !== name);
          state.activeRoom.queue = state.activeRoom.queue.filter((q) => q.name !== name);
          state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter((q) => q !== name);
          if (rm.isHost) {
            if (wasSeated) promoteRoomQueue();
            void publishHostOptions(false);
          }
        }
        dirty = true;
      }
    } else if (ev.kind === 'host_changed') {
      const m = (p.member || {}) as Record<string, unknown>;
      const ch = (p.channel || null) as Record<string, unknown> | null;
      const newHost = String(m.name || '');
      if (newHost) {
        const rm = state.online.room;
        const wasHost = rm.isHost;
        rm.hostName = newHost;
        rm.isHost = newHost.toLowerCase() === (state.online.nickname || '').toLowerCase();
        rm.readyMap = {};
        rm.startPending = false;
        rm.allReadyNotifiedKey = null;
        if (ch && typeof ch.name === 'string' && ch.name.trim()) {
          rm.channelName = ch.name;
          state.activeRoom.name = ch.name;
          state.activeRoom.nameZh = ch.name;
          state.activeRoom.nameDe = ch.name;
        }
        state.activeRoom.seats.forEach((s) => {
          s.isHost = s.name.toLowerCase() === newHost.toLowerCase();
          s.ready = false;
        });
        if (!wasHost && rm.isHost) {
          triggerLobbyCue(
            'playerJoined',
            L('You Are Now Host', '您已成为房主', 'Du bist jetzt Host', 'คุณเป็นโฮสต์แล้ว', 'Bạn hiện là Chủ phòng'),
            L(
              `Host privileges for "${rm.channelName}" transferred to you`,
              `房间「${rm.channelName}」的房主权限已移交给您`,
              `Host-Rechte für „${rm.channelName}“ wurden an dich übertragen`
            ,
              `สิทธิ์โฮสต์ของห้อง "${rm.channelName}" ถูกโอนให้คุณแล้ว`,
              `Quyền chủ phòng "${rm.channelName}" đã chuyển cho bạn`
            )
          );
        }
        const handoverMsg = L(
          `Host handed over to ${newHost}`,
          `房主已移交给 ${newHost}`,
          `Host-Rolle an ${newHost} übergeben`
        ,
          `โอนสิทธิ์โฮสต์ให้ ${newHost} แล้ว`,
          `Đã chuyển quyền chủ phòng cho ${newHost}`
        );
        rm.roomChatLines.push({
          time: formatTimeFromEpoch(),
          from: 'System',
          system: true,
          text: handoverMsg,
        });
        showToast(handoverMsg, 'info');
        if (rm.isHost) void publishHostOptions(false);
        dirty = true;
      }
    } else if (ev.kind === 'channel_left' || ev.kind === 'kicked') {
      const leftChName = String(
        ((p.channel as Record<string, unknown> | undefined)?.name) || p.channel_name || p.name || ''
      );
      const isQmChannelLeave =
        leftChName === 'Lob_40_0' ||
        (!state.online.room.inRoom &&
          (state.online.qm.inQueue || state.qm.searching) &&
          leftChName === '');
      if (isQmChannelLeave) {
        leaveQuickMatchQueueIfActive(false);
        dirty = true;
        continue;
      }
      const wasInRoom = state.online.room.inRoom;
      clearLiveRoomState();
      if (ev.kind === 'kicked') {
        const by = String(((p.by as Record<string, unknown> | undefined)?.name) || 'Host');
        triggerLobbyCue(
          'roomAlert',
          L('Kicked from Room', '已被移出房间', 'Aus Raum entfernt', 'ถูกเชิญออกจากห้อง', 'Bị đuổi khỏi phòng'),
          L(`Removed by ${by}`, `操作者：${by}`, `Entfernt von ${by}`, `ดำเนินการโดย ${by}`, `Thực hiện bởi ${by}`)
        );
        showToast(
          L(
            `You were kicked from the room by ${by}`,
            `您已被 ${by} 移出房间`,
            `Du wurdest von ${by} aus dem Raum entfernt`
          ,
            `คุณถูก ${by} เชิญออกจากห้อง`,
            `Bạn đã bị ${by} mời khỏi phòng`
          ),
          'warning'
        );
      } else if (wasInRoom) {
        showToast(L('Room closed', '房间已关闭', 'Raum geschlossen', 'ห้องถูกปิดแล้ว', 'Phòng đã đóng'), 'info');
      }
      if (wasInRoom && state.online.connected) {
        void sendLobbyCommand('join', { channel: 'Lob_41_2', key: '' })
          .then((r) => applyLobbyEvents(r))
          .catch(() => {});
      }
      dirty = true;
    } else if (ev.kind === 'options') {
      const rev = Number(p.revision ?? 0);
      const optsObj = (p.options || {}) as Record<string, unknown>;
      state.online.room.officialRuleset =
        p.official_ruleset && typeof p.official_ruleset === 'object'
          ? (p.official_ruleset as Record<string, unknown>)
          : null;
      state.online.room.readyMap = {};
      state.online.room.mapStatusMap = {};
      hydrateActiveRoomFromHostOptions(rev, optsObj);
      void syncGuestMapAndReady(rev, optsObj);
      dirty = true;
    } else if (ev.kind === 'choices') {
      if (state.online.room.isHost) {
        const from = String(p.from || '');
        const isObs = Boolean(p.observer);
        const slot = (p.slot || {}) as Record<string, unknown>;
        if (from) {
          if (isObs) {
            const wasSeated = state.activeRoom.seats.some((s) => s.name === from);
            state.activeRoom.seats = state.activeRoom.seats.filter((s) => s.name !== from);
            state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter((q) => q !== from);
            if (!state.activeRoom.spectators.some((sp) => sp.name === from)) {
              state.activeRoom.spectators.push({
                id: `spec-${from}`,
                name: from,
                os: state.online.ladderMap[from]?.os ?? 16.67,
                isMe: false,
              });
            }
            state.activeRoom.queue = state.activeRoom.queue.filter((q) => q.name !== from);
            if (wasSeated) promoteRoomQueue();
          } else {
            let seat = state.activeRoom.seats.find((s) => s.name === from);
            const newlySeated = !seat;
            if (!seat) {
              const openSlots = Math.max(
                0,
                state.activeRoom.maxUsers -
                  state.activeRoom.seats.length -
                  Math.max(0, state.activeRoom.closedSeats)
              );
              if (openSlots <= 0) {
                if (!state.activeRoom.spectators.some((sp) => sp.name === from)) {
                  state.activeRoom.spectators.push({
                    id: `spec-${from}`,
                    name: from,
                    os: state.online.ladderMap[from]?.os ?? 16.67,
                    isMe: false,
                  });
                }
                if (!state.activeRoom.queue.some((q) => q.name === from)) {
                  state.activeRoom.queue.push({
                    id: `q-${from}`,
                    name: from,
                    os: state.online.ladderMap[from]?.os ?? 16.67,
                    isMe: false,
                  });
                }
                if (!state.activeRoom.spectatorQueue.includes(from)) {
                  state.activeRoom.spectatorQueue.push(from);
                }
                void publishHostOptions(false);
                dirty = true;
                continue;
              }
              state.activeRoom.spectators = state.activeRoom.spectators.filter((sp) => sp.name !== from);
              state.activeRoom.queue = state.activeRoom.queue.filter((q) => q.name !== from);
              state.activeRoom.spectatorQueue = state.activeRoom.spectatorQueue.filter((q) => q !== from);
              const lad = lookupLadderEntry(from);
              seat = {
                id: `human-${from}`,
                name: from,
                isHost: false,
                isMe: false,
                isAi: false,
                os: lad?.os ?? null,
                badge: lad?.badge || '',
                team: 0,
                country: 'Random',
                colorIdx: pickFreeColorIndex(
                  state.activeRoom.seats.map((s) => s.colorIdx),
                  getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
                  state.activeRoom.seats.length
                ),
                start: 0,
                ready: false,
              };
              state.activeRoom.seats.push(seat);
            }
            if (slot.country !== undefined || slot.country_random !== undefined) {
              const nextCountry = countryIndexToLabel(Number(slot.country ?? 0), Boolean(slot.country_random));
              seat.country = isCountryBannedInRoom(nextCountry) ? 'Random' : nextCountry;
            }
            if (
              newlySeated &&
              (Boolean(slot.color_random) || slot.color_index === OBSERVER_COLOR_INDEX)
            ) {
              // Keep the free non-colliding color picked above when an unseated spectator claims a seat
              // (launcher spectators send color_random: true; native engine spectators send color_index: 8).
              seat.colorRandom = false;
            } else {
              if (typeof slot.color_index === 'number') {
                seat.colorIdx = getLobbyColor(slot.color_index).index;
              }
              if (slot.color_random !== undefined) {
                seat.colorRandom = Boolean(slot.color_random);
              }
            }
            if (slot.start_position !== undefined) {
              const startObj = slot.start_position as Record<string, unknown> | string | undefined;
              seat.start =
                startObj && typeof startObj === 'object' && typeof startObj.Position === 'number'
                  ? startObj.Position + 1
                  : 0;
            }
            const teamObj = slot.team as Record<string, unknown> | string | undefined;
            if (teamObj && typeof teamObj === 'object' && typeof teamObj.Team === 'number') {
              seat.team = Math.max(0, Math.min(14, teamObj.Team));
            }
          }
          void publishHostOptions(false);
          dirty = true;
        }
      }
    } else if (ev.kind === 'ready') {
      const from = String(p.from || '');
      const evRev = typeof p.revision === 'number' ? p.revision : null;
      if (from && (evRev === null || evRev === state.online.room.revision)) {
        const isReady = Boolean(p.ready);
        const wasAllReady = areAllRoomHumansReady(state.activeRoom.seats);
        state.online.room.readyMap[from] = isReady;
        const seat = state.activeRoom.seats.find(
          (s) => s.name === from || s.name.toLowerCase() === from.toLowerCase()
        );
        if (seat) seat.ready = isReady;
        if (!isReady) {
          state.online.room.allReadyNotifiedKey = null;
        }
        const myNickLower = (state.online.nickname || state.user.name).toLowerCase();
        if (
          state.online.room.inRoom &&
          isReady &&
          from.toLowerCase() !== myNickLower &&
          shouldTriggerAllReadyCue(wasAllReady, state.activeRoom.seats)
        ) {
          const sig = computeRoomReadySignature();
          if (sig !== state.online.room.allReadyNotifiedKey) {
            state.online.room.allReadyNotifiedKey = sig;
            triggerLobbyCue(
              'allReady',
              L('All Players Ready', '全员已准备就绪', 'Alle Spieler bereit', 'ผู้เล่นพร้อมครบทุกคน', 'Tất cả người chơi đã sẵn sàng'),
              L(
                `Everyone in "${state.online.room.channelName}" is ready`,
                `房间「${state.online.room.channelName}」全员已准备`,
                `Alle in „${state.online.room.channelName}“ sind bereit`
              ,
                `ทุกคนในห้อง "${state.online.room.channelName}" พร้อมแล้ว`,
                `Mọi người trong "${state.online.room.channelName}" đã sẵn sàng`
              )
            );
          }
        }
        maybeAutoStartQuickMatch();
        dirty = true;
      }
    } else if (ev.kind === 'map_status') {
      const from = String(p.from || '');
      const evRev = typeof p.revision === 'number' ? p.revision : null;
      if (from && (evRev === null || evRev === state.online.room.revision)) {
        state.online.room.mapStatusMap[from] = Number(p.status ?? 0);
        maybeAutoStartQuickMatch();
        dirty = true;
      }
    } else if (ev.kind === 'timing_confirmed') {
      const matchId = String(p.match_id || '');
      const pings = Array.isArray(p.pings) ? (p.pings as unknown[]).map((x) => Math.max(0, Number(x) || 0)) : [];
      if (
        state.online.resumableMatch &&
        (!matchId || state.online.resumableMatch.matchId === matchId) &&
        pings.length > 0
      ) {
        state.online.resumableMatch.pings = pings;
        state.online.resumableMatch.pingsConfirmed = true;
      }
    } else if (ev.kind === 'located') {
      const ch = p.channel as Record<string, unknown> | null | undefined;
      const who = state.pendingLocateName || L('Commander', '该玩家', 'Kommandant', 'ผู้บัญชาการ', 'Chỉ huy');
      state.pendingLocateName = null;
      const chName = ch && typeof ch.name === 'string' && ch.name ? ch.name : null;
      const label = chName === 'Lob_41_2' ? 'VERA20K Online' : chName;
      const chatText = label
        ? L(`${who} is currently in: ${label}`, `${who} 当前位于：${label}`, `${who} befindet sich in: ${label}`, `${who} อยู่ที่: ${label}`, `${who} đang ở: ${label}`)
        : L(
            `${who} is offline or not in a channel.`,
            `${who} 当前不在线或不在任何房间内`,
            `${who} ist offline oder in keinem Kanal.`
          ,
            `${who} ออฟไลน์หรือไม่ได้อยู่ในแชนเนล`,
            `${who} đang ngoại tuyến hoặc không ở trong kênh nào.`
          );
      const list =
        state.chatChannel === 'room' && state.online.room.inRoom
          ? state.online.room.roomChatLines
          : state.online.chatLines;
      list.push({ time: formatTimeFromEpoch(), from: 'System', system: true, text: chatText });
      chatDirty = true;
      if (!chName) {
        showToast(
          L(
            'Player is offline or not in a channel.',
            '该玩家当前不在线或不在任何房间内',
            'Spieler ist offline oder in keinem Kanal.'
          ,
            'ผู้เล่นออฟไลน์หรือไม่ได้อยู่ในแชนเนล',
            'Người chơi đang ngoại tuyến hoặc không ở trong kênh nào.'
          ),
          'info'
        );
      } else {
        const chKind = Number(ch?.kind ?? 0);
        if (chKind === 41) {
          openConfirmModal({
            title: L('Player Located in Game Room', '已定位玩家所在房间', 'Spieler im Spielraum gefunden', 'พบผู้เล่นในห้องเกม', 'Đã tìm thấy người chơi trong phòng đấu'),
            message: L(
              `Player is currently in game room "${chName}". Join this room now?`,
              `该玩家正在游戏房间「${chName}」中。是否立即加入该房间？`,
              `Der Spieler befindet sich im Spielraum „${chName}“. Jetzt beitreten?`
            ,
              `ผู้เล่นอยู่ในห้องเกม "${chName}" ต้องการเข้าร่วมห้องนี้ทันทีหรือไม่?`,
              `Người chơi đang ở phòng "${chName}". Tham gia phòng này ngay?`
            ),
            confirmLabel: L('Join Room', '加入房间', 'Raum beitreten', 'เข้าร่วมห้อง', 'Vào phòng'),
            cancelLabel: L('Close', '关闭', 'Schließen', 'ปิด', 'Đóng'),
            openModal,
            closeModal,
            onConfirm: () => {
              void handleDeepLinkAction({
                kind: 'join',
                roomName: chName,
                password: null,
                raw: `vera20k://join/${encodeURIComponent(chName)}`,
              });
            },
          });
        } else {
          showToast(
            L(`Player is in channel: ${label}`, `该玩家位于公共频道：${label}`, `Spieler ist im Kanal: ${label}`, `ผู้เล่นอยู่ในแชนเนล: ${label}`, `Người chơi đang ở kênh: ${label}`),
            'info'
          );
        }
      }
    } else if (ev.kind === 'map_available') {
      const rm = state.online.room;
      if (rm.inRoom && rm.hostOptions) {
        void syncGuestMapAndReady(rm.revision, rm.hostOptions);
      }
    } else if (ev.kind === 'balance') {
      if (state.online.room.isHost && Array.isArray(p.teams)) {
        for (const item of p.teams as Record<string, unknown>[]) {
          const name = String(item.name || '');
          const team = Number(item.team ?? 0);
          const seat = state.activeRoom.seats.find((s) => s.name === name);
          if (seat) seat.team = team;
        }
        void publishHostOptions(false);
        dirty = true;
      }
    } else if (ev.kind === 'game_started') {
      void handleGameStartedEvent(p);
      dirty = true;
    } else if (ev.kind === 'relay_renewed') {
      const mid = String(p.match_id || '');
      if (mid) state.online.room.activeMatchId = mid;
      if (
        state.online.resumableMatch &&
        (!mid || state.online.resumableMatch.matchId === mid) &&
        p.relay &&
        typeof p.relay === 'object'
      ) {
        state.online.resumableMatch.gameStarted = {
          ...state.online.resumableMatch.gameStarted,
          relay: p.relay,
        };
      }
      const msgText = L(
        'Online match relay connection resumed ✓',
        '已恢复在线对局中继连接 ✓',
        'Relay-Verbindung zum Online-Match wiederhergestellt ✓'
      ,
        'เชื่อมต่อรีเลย์แมตช์ออนไลน์อีกครั้งแล้ว ✓',
        'Đã khôi phục kết nối relay trận trực tuyến ✓'
      );
      state.online.room.roomChatLines.push({
        time: formatTimeFromEpoch(),
        from: 'System',
        system: true,
        text: msgText,
      });
      showToast(msgText, 'success');
      dirty = true;
    } else if (ev.kind === 'start_rejected') {
      state.online.room.startPending = false;
      state.online.room.qmAutoStarted = false;
      const reason = String(p.message || 'Match start was rejected.');
      triggerLobbyCue(
        'roomAlert',
        L('Match Start Rejected', '比赛启动被拒绝', 'Match-Start abgelehnt', 'การเริ่มแมตช์ถูกปฏิเสธ', 'Bắt đầu trận bị từ chối'),
        reason
      );
      showToast(reason, 'warning');
      dirty = true;
    } else if (ev.kind === 'buddies') {
      if (Array.isArray(p.names)) {
        state.online.buddies = new Set((p.names as unknown[]).map((n) => String(n)));
        dirty = true;
      }
    } else if (ev.kind === 'ladder') {
      if ('season' in p) {
        const nextSeason = typeof p.season === 'number' ? p.season : null;
        if (nextSeason !== state.online.ladderSeason) {
          state.online.ladderSeason = nextSeason;
          state.online.ladderMap = {};
          state.online.ladderRequestedNames.clear();
          state.online.myProfile = null;
          state.online.myProfileLoadedFor = null;
          if (isLiveOnline()) {
            resetLiveUserLadderStats();
            for (const s of state.activeRoom.seats) {
              if (!s.isAi) {
                s.os = null;
                s.badge = '';
              }
            }
          }
          const incomingNames = new Set<string>();
          for (const rec of (Array.isArray(p.records) ? p.records : []) as Record<string, unknown>[]) {
            if (rec?.name) incomingNames.add(String(rec.name).toLowerCase());
          }
          for (const hs of (Array.isArray(p.high_scores) ? p.high_scores : []) as Record<string, unknown>[]) {
            if (hs?.name) incomingNames.add(String(hs.name).toLowerCase());
          }
          for (const m of state.online.members) {
            if (m.name && m.name !== 'matchbot' && !incomingNames.has(m.name.toLowerCase())) {
              namesToFetch.push(m.name);
            }
          }
          for (const s of state.activeRoom.seats) {
            if (!s.isAi && s.name && !incomingNames.has(s.name.toLowerCase())) {
              namesToFetch.push(s.name);
            }
          }
          if (state.online.nickname && !incomingNames.has(state.online.nickname.toLowerCase())) {
            namesToFetch.push(state.online.nickname);
          }
          if (state.subTab === 'profile') {
            void ensureMyProfileLoaded(true);
          }
          dirty = true;
        }
      }
      const syncLadderPlayer = (
        name: string,
        next: { os: number; rank: number; wins: number; losses: number; badge: string }
      ) => {
        setLadderEntry(name, next);
        const lower = name.toLowerCase();
        if (state.online.nickname && lower === state.online.nickname.toLowerCase()) {
          if (next.os > 0 || next.rank > 0 || next.wins > 0 || next.losses > 0) {
            state.user.os = next.os;
            state.user.rank = next.rank;
            state.user.wins = next.wins;
            state.user.losses = next.losses;
          }
          state.user.badge = next.badge;
          syncAchievementsNow({ notify: false });
        }
        const seat = state.activeRoom.seats.find((s) => !s.isAi && s.name.toLowerCase() === lower);
        if (seat) {
          if (next.os > 0 || next.rank > 0) seat.os = next.os;
          seat.badge = next.badge;
        }
        dirty = true;
      };
      const records = Array.isArray(p.records) ? (p.records as Record<string, unknown>[]) : [];
      for (const rec of records) {
        const name = String(rec.name || '');
        if (!name) continue;
        const os = Number(rec.os ?? rec.points ?? 0);
        const rank = Number(rec.rank ?? 0);
        const wins = Number(rec.wins ?? 0);
        const losses = Number(rec.losses ?? 0);
        const badge =
          typeof rec.badge === 'number'
            ? badgeNameFromIndex(rec.badge, rank, os)
            : badgeFromOs(os, rank).nameEn;
        syncLadderPlayer(name, { os, rank, wins, losses, badge });
      }
      const highScores = Array.isArray(p.high_scores) ? (p.high_scores as Record<string, unknown>[]) : [];
      for (const hs of highScores) {
        const name = String(hs.name || '');
        if (!name) continue;
        const prev = lookupLadderEntry(name);
        const points = Number(hs.points ?? 0);
        const rank = prev && prev.rank > 0 ? prev.rank : Number(hs.rank ?? 0);
        const badge = badgeFromWolPoints(points).nameEn;
        syncLadderPlayer(name, {
          os: prev?.os ?? 0,
          rank,
          wins: prev?.wins ?? 0,
          losses: prev?.losses ?? 0,
          badge,
        });
      }
    } else if (ev.kind === 'chat') {
      const fromObj = (p.from || {}) as Record<string, unknown>;
      const fromName = String(fromObj.name || 'System');
      const rawText = String(p.text || '');
      if (!rawText) continue;

      // Matchbot Quick Match control messages (`Lob_40_0`)
      if (fromName.toLowerCase() === 'matchbot') {
        const poolMatch = /^Pool\s+(\d+)/i.exec(rawText.trim());
        if (poolMatch) {
          state.qm.pool = Number(poolMatch[1]);
          dirty = true;
        } else if (/^Working$/i.test(rawText.trim())) {
          state.online.qm.statusLines.push('Matchbot: Searching for an evenly matched opponent…');
          dirty = true;
        } else if (/^Info\s+/i.test(rawText.trim())) {
          state.online.qm.statusLines.push(rawText.trim().replace(/^Info\s+/i, ''));
          if (state.online.qm.statusLines.length > 8) {
            state.online.qm.statusLines.shift();
          }
          dirty = true;
        }
        const qmPayload = p.quick_match as
          | {
              seed: number;
              host: { name: string; country: number; color: number };
              guest: { name: string; country: number; color: number };
            }
          | undefined;
        if (qmPayload && qmPayload.host && qmPayload.guest) {
          void handleQuickMatchPairing(qmPayload);
          dirty = true;
        }
        continue;
      }

      if (fromName && !isGenericRosterPlaceholder(fromName)) {
        namesToFetch.push(fromName);
      }
      const isPrivate = Boolean(p.private);
      const isAction = Boolean(p.action);
      if (
        isPrivate &&
        fromName &&
        fromName.toLowerCase() !== (state.online.nickname || state.user.name).toLowerCase()
      ) {
        state.online.lastPageSender = fromName;
      }
      if (hasNewReleasePhrase(p.phrases)) {
        state.engine.skippedEngineVersion = null;
        void refreshUpdates(false);
      }
      const text = isPrivate ? `[PM] ${rawText}` : isAction ? `* ${rawText}` : rawText;
      const msg: ChatMessage = {
        time: formatTimeFromEpoch(typeof p.sent_at === 'number' ? p.sent_at : undefined),
        from: fromName,
        text,
      };
      const isRoomMsg = state.online.room.inRoom && p.visit !== true;
      const targetList = isRoomMsg ? state.online.room.roomChatLines : state.online.chatLines;
      targetList.push(msg);
      if (targetList.length > 250) {
        targetList.splice(0, targetList.length - 250);
      }
      const msgChan: 'lobby' | 'room' = isRoomMsg ? 'room' : 'lobby';
      const myNick = state.online.nickname || state.user.name;
      const isMe = Boolean(myNick && fromName.toLowerCase() === myNick.toLowerCase());
      if (isPrivate && !isMe && fromName) {
        state.lastPagerName = fromName;
      }
      if (!isMe && (!state.chatOpen || state.chatChannel !== msgChan)) {
        state.chatUnread[msgChan] = true;
      }
      chatDirty = true;

      const target = translateTargetCode(state.translateLang);
      if (!isMe && isWhisperOrMention(rawText, myNick, isPrivate)) {
        triggerLobbyCue(
          'whisper',
          isPrivate
            ? L(`Whisper from ${fromName}`, `来自 ${fromName} 的私聊`, `Flüsternachricht von ${fromName}`, `ข้อความกระซิบจาก ${fromName}`, `Tin nhắn riêng từ ${fromName}`)
            : L(`${fromName} mentioned you`, `${fromName} 提到了你`, `${fromName} hat dich erwähnt`, `${fromName} กล่าวถึงคุณ`, `${fromName} đã nhắc đến bạn`),
          rawText.slice(0, 120)
        );
      }
      if (target && !isMe && rawText.trim().length > 1) {
        void translateLobbyText(rawText, target)
          .then((res) => {
            const sameLang =
              Boolean(res.source) && res.source!.trim().toLowerCase() === target.toLowerCase();
            if (!sameLang && res.text && res.text.trim() && res.text.trim() !== rawText.trim()) {
              msg.translated = res.text.trim();
              if (state.chatOpen) renderChatDrawer();
            }
          })
          .catch(() => {});
      }
    } else if (ev.kind === 'error') {
      const message = String(p.message || p.error || 'Lobby error');
      showToast(message, 'warning');
    }
  }

  if (namesToFetch.length) requestLadderForNames(namesToFetch);
  if (dirty) renderAll();
  else if (chatDirty) {
    renderChatHeaderIndicators();
    if (state.chatOpen) renderChatDrawer();
  }
}

async function ensureMyProfileLoaded(force = false): Promise<void> {
  if (!isLiveOnline() || !state.online.connected || !state.online.nickname || state.user.isGuest) {
    return;
  }
  const targetName = state.online.nickname;
  const targetUrl = state.online.lobbyUrl;
  const cacheKey = `${targetUrl}::${targetName.toLowerCase()}`;
  if (!force && state.online.myProfileLoading) return;
  if (!force && state.online.myProfileLoadedFor === cacheKey) return;
  const reqSeq = ++myProfileRequestSeq;
  state.online.myProfileLoading = true;
  if (state.subTab === 'profile') renderAll();
  try {
    const prof = await fetchLobbyPlayerProfile(targetUrl, targetName);
    if (
      reqSeq !== myProfileRequestSeq ||
      !state.online.connected ||
      state.user.isGuest ||
      state.online.nickname !== targetName ||
      state.online.lobbyUrl !== targetUrl
    ) {
      return;
    }
    state.online.myProfile = prof;
    state.online.myProfileLoadedFor = cacheKey;
    const existingLad = lookupLadderEntry(targetName);
    if (prof) {
      const hasExplicitBadge = prof.badge != null || prof.os != null;
      const badge = hasExplicitBadge
        ? badgeNameFromIndex(prof.badge, prof.rank, prof.os)
        : existingLad?.badge || '';
      state.user.os = typeof prof.os === 'number' ? prof.os : 0;
      state.user.rank = typeof prof.rank === 'number' ? prof.rank : 0;
      state.user.wins = prof.wins ?? 0;
      state.user.losses = prof.losses ?? 0;
      state.user.badge = badge;
      if (badge || prof.os != null || (prof.rank ?? 0) > 0) {
        setLadderEntry(targetName, {
          os: prof.os ?? existingLad?.os ?? 0,
          rank: prof.rank ?? existingLad?.rank ?? 0,
          wins: prof.wins ?? 0,
          losses: prof.losses ?? 0,
          badge,
        });
      }
      const mySeat = state.activeRoom.seats.find(
        (s) => !s.isAi && s.name.toLowerCase() === targetName.toLowerCase()
      );
      if (mySeat) {
        mySeat.badge = badge;
        mySeat.os = typeof prof.os === 'number' ? prof.os : existingLad?.os ?? null;
      }
      syncAchievementsNow({ notify: false });
    } else if (!existingLad) {
      resetLiveUserLadderStats();
    }
  } catch {
    if (
      reqSeq === myProfileRequestSeq &&
      state.online.connected &&
      !state.user.isGuest &&
      state.online.nickname === targetName &&
      state.online.lobbyUrl === targetUrl
    ) {
      state.online.myProfile = null;
      state.online.myProfileLoadedFor = cacheKey;
      if (!lookupLadderEntry(targetName)) {
        resetLiveUserLadderStats();
      }
    }
  } finally {
    if (reqSeq === myProfileRequestSeq) {
      state.online.myProfileLoading = false;
      renderAll();
    }
  }
}

function applyLobbyStatus(status: SessionStatusEvent): void {
  const prevNick = state.online.nickname;
  const prevUrl = state.online.lobbyUrl;
  const prevAccount = state.online.account;
  const prevConnected = state.online.connected;
  const prevPlayerId = state.online.playerId;
  state.online.connected = status.connected;
  state.online.streamMode = status.streamMode || (status.connected ? 'ws' : 'offline');
  if (status.lobbyUrl) state.online.lobbyUrl = status.lobbyUrl;
  state.online.playerId = status.playerId;
  state.online.nickname = status.nickname;
  state.online.account = status.account;
  state.online.features = status.features || [];
  state.online.motd = status.motd;
  state.online.error = status.error;

  if (status.connected && status.nickname) {
    state.user.name = status.nickname;
    state.user.isGuest = !status.account;
    const identityChanged =
      !prevConnected ||
      prevPlayerId !== status.playerId ||
      prevNick !== status.nickname ||
      prevUrl !== state.online.lobbyUrl ||
      prevAccount !== status.account;
    if (identityChanged) {
      invalidatePendingBotTakeover();
      if (prevUrl !== state.online.lobbyUrl) {
        resetOnlineLadderAndProfileState();
      } else {
        myProfileRequestSeq += 1;
        state.online.myProfile = null;
        state.online.myProfileLoadedFor = null;
        state.online.myProfileLoading = false;
      }
      if (isLiveOnline()) {
        resetLiveUserLadderStats();
      }
    }
    if (status.account) {
      void ensureMyProfileLoaded(false);
    }
    const ladderSeed: string[] = [
      status.nickname,
      ...Array.from(state.online.pendingLadderNames),
      ...state.online.members.map((m) => m.name),
      ...(hasActiveRoom() ? state.activeRoom.seats.filter((s) => !s.isAi).map((s) => s.name) : []),
    ];
    for (const m of [...state.online.liveMatches, ...state.online.liveRunning]) {
      for (const n of m.names || []) {
        if (n) ladderSeed.push(n);
      }
    }
    state.online.pendingLadderNames.clear();
    requestLadderForNames(ladderSeed);
  } else if (!status.connected) {
    initialSnapshotSeq += 1;
    state.online.initialSnapshotPending = false;
    invalidatePendingBotTakeover();
    state.online.members = [];
    state.online.buddies.clear();
    state.online.seenSeqs.clear();
    resetOnlineLadderAndProfileState();
    if (isLiveOnline()) {
      state.user.isGuest = false;
      resetLiveUserLadderStats();
      state.online.qm.inQueue = false;
      clearLiveRoomState();
      stopQuickMatchSearchTimer();
    }
    state.online.liveChannels = [];
    state.online.liveMatches = [];
    state.online.liveRunning = [];
    state.online.resumableMatch = null;
  }
  renderAll();
}

function applyLobbySnapshot(snap: LobbySnapshotEvent): void {
  state.online.initialSnapshotPending = false;
  state.online.liveChannels = snap.channels || [];
  state.online.liveMatches = snap.matches || [];
  state.online.liveRunning = snap.running || [];
  if (snap.stats) state.online.stats = snap.stats;

  if (state.online.connected) {
    const visiblePlayerNames: string[] = [];
    for (const m of [...state.online.liveMatches, ...state.online.liveRunning]) {
      for (const n of m.names || []) {
        if (n) visiblePlayerNames.push(n);
      }
    }
    if (visiblePlayerNames.length) {
      requestLadderForNames(visiblePlayerNames);
    }
  }

  // Auto-join any queued running match whose room just reopened (match by channel id or name)
  if (state.online.connected && !state.online.room.inRoom && state.queuedRunningIds.size > 0) {
    for (const ch of state.online.liveChannels) {
      const matchedKey = state.queuedRunningIds.has(ch.id)
        ? ch.id
        : state.queuedRunningIds.has(ch.name)
          ? ch.name
          : null;
      if (matchedKey) {
        state.queuedRunningIds.delete(matchedKey);
        triggerLobbyCue(
          'matchFound',
          L('Queued Room Reopened!', '排队房间已开放！', 'Warteschlangen-Raum wieder offen!', 'ห้องที่ต่อคิวเปิดอีกครั้งแล้ว!', 'Phòng chờ đã mở lại!'),
          L(`Auto-joining ${ch.name}`, `正在自动加入：${ch.name}`, `Trete ${ch.name} automatisch bei`, `กำลังเข้าร่วมอัตโนมัติ: ${ch.name}`, `Đang tự động vào ${ch.name}`)
        );
        showToast(
          L(
            `Queued room reopened — joining ${ch.name}…`,
            `预约的房间已重新开放，正在自动加入：${ch.name}`,
            `Raum wieder offen — trete ${ch.name} bei…`
          ,
            `ห้องที่ต่อคิวเปิดอีกครั้ง — กำลังเข้าร่วม ${ch.name}…`,
            `Phòng chờ đã mở lại — đang vào ${ch.name}…`
          ),
          'success'
        );
        void joinLobbyRoom(ch.name, '')
          .then((ev) => applyLobbyEvents(ev))
          .catch((e) => showToast(String(e), 'warning'));
        break;
      }
    }
  }
  renderAll();
}

async function refreshOnlinePublicData(): Promise<void> {
  if (!isTauriRuntime()) return;
  const url = state.online.lobbyUrl;
  const [stats, lb, rem] = await Promise.all([
    fetchLobbyStats(url).catch(() => null),
    fetchLobbyLeaderboard(url, state.online.selectedSeason).catch(() => null),
    fetchRememberedAccount(url).catch(() => null),
  ]);
  if (stats) state.online.stats = stats;
  if (lb) state.online.leaderboard = lb;
  state.online.remembered = rem;
  void ensureOnlineMapCatalog(false, true);
  renderAll();
}

const ONLINE_CATALOG_RETRY_COOLDOWN_MS = 30_000;

async function ensureOnlineMapCatalog(force = false, silent = false): Promise<void> {
  if (!isTauriRuntime()) return;
  if (state.online.catalogLoading) return;
  if (state.online.catalog && !force) return;
  if (
    silent &&
    !force &&
    state.online.catalogLastFailedMs > 0 &&
    Date.now() - state.online.catalogLastFailedMs < ONLINE_CATALOG_RETRY_COOLDOWN_MS
  ) {
    return;
  }
  if (force) {
    state.onlinePreviewFailed.clear();
    state.online.catalogLastFailedMs = 0;
  }
  const requestedUrl = state.online.lobbyUrl;
  state.online.catalogLoading = true;
  if (!silent) renderAll();
  try {
    const cat = await fetchOnlineMapCatalog(requestedUrl, state.engine.veraBin);
    if (state.online.lobbyUrl !== requestedUrl) return;
    if (cat) {
      state.online.catalog = cat;
      state.online.catalogLastFailedMs = 0;
    } else {
      state.online.catalogLastFailedMs = Date.now();
    }
  } catch (err) {
    if (state.online.lobbyUrl === requestedUrl) {
      state.online.catalogLastFailedMs = Date.now();
    }
    if (!silent) {
      showToast(
        L(
          `Online map library error: ${String(err)}`,
          `在线地图库错误：${String(err)}`,
          `Fehler in der Online-Kartenbibliothek: ${String(err)}`
        ,
          `ข้อผิดพลาดคลังแผนที่ออนไลน์: ${String(err)}`,
          `Lỗi thư viện bản đồ trực tuyến: ${String(err)}`
        ),
        'warning'
      );
    }
  } finally {
    state.online.catalogLoading = false;
    renderAll();
  }
}

async function performSignIn(
  req: Partial<LobbySignInRequest> & { mode: 'guest' | 'password' | 'remembered' }
): Promise<string | null> {
  if (!isTauriRuntime()) {
    showToast(
      L(
        'VERA 20000 Online sign-in requires the native desktop app',
        'VERA 20000 Online 登录需要在原生桌面端应用中使用',
        'Die Anmeldung bei VERA 20000 Online erfordert die native Desktop-App'
      ,
        'การลงชื่อเข้าใช้ VERA 20000 Online ต้องใช้แอปเดสก์ท็อป',
        'Đăng nhập VERA 20000 Online yêu cầu ứng dụng máy tính'
      ),
      'info'
    );
    return L('Requires native desktop app', '需要原生桌面端应用', 'Erfordert die native Desktop-App', 'ต้องใช้แอปเดสก์ท็อป', 'Yêu cầu ứng dụng máy tính');
  }
  state.online.signInBusy = true;
  renderChrome();
  try {
    const activeModTitle =
      state.localMods?.mods.find((m) => m.folder === state.user.activeMod)?.title ||
      state.user.activeMod;
    const pkgVer =
      state.engine.liveProbeJson?.build_identity?.package_version ||
      state.engine.versionStr?.split(':')[0] ||
      null;
    const agreementBuild =
      state.engine.liveProbeJson?.version || state.engine.versionStr || null;
    const status = await signInLobby({
      ...req,
      lobbyUrl: state.online.lobbyUrl,
      veraVersion: pkgVer,
      veraBuild: agreementBuild,
      uiLang: state.lang,
      veraChanges: buildVeraChangesJson(state.engine.liveProbeJson, activeModTitle),
    });
    state.online.maintenanceMessage = null;
    state.online.upgradeRequiredMessage = null;
    state.online.chatLines = [];
    const now = formatTimeFromEpoch();
    state.online.chatLines.push({
      time: now,
      from: 'System',
      system: true,
      text: L(
        `Connected to ${lobbyHostLabel()} (Public channel: VERA20K Online · ${status.nickname || ''})`,
        `已连接 ${lobbyHostLabel()}（公共频道：VERA20K Online · ${status.nickname || ''}）`,
        `Verbunden mit ${lobbyHostLabel()} (Öffentlicher Kanal: VERA20K Online · ${status.nickname || ''})`
      ,
        `เชื่อมต่อ ${lobbyHostLabel()} แล้ว (แชนเนลสาธารณะ: VERA20K Online · ${status.nickname || ''})`,
        `Đã kết nối ${lobbyHostLabel()} (Kênh chung: VERA20K Online · ${status.nickname || ''})`
      ),
    });
    if (status.motd) {
      state.online.chatLines.push({
        time: now,
        from: 'System',
        system: true,
        text: `MOTD: ${status.motd}`,
      });
    }
    const snapshotSeq = ++initialSnapshotSeq;
    state.online.initialSnapshotPending = true;
    applyLobbyStatus(status);
    void persistConfig();
    void fetchRememberedAccount(state.online.lobbyUrl)
      .then((r) => {
        state.online.remembered = r;
      })
      .catch(() => {});
    void refreshLobbySnapshot()
      .then((snap) => {
        if (snapshotSeq !== initialSnapshotSeq || !state.online.connected) return;
        applyLobbySnapshot(snap);
      })
      .catch(() => {
        if (snapshotSeq !== initialSnapshotSeq) return;
        state.online.initialSnapshotPending = false;
        renderAll();
      });
    if (!state.online.catalog) {
      state.online.catalogLastFailedMs = 0;
      void ensureOnlineMapCatalog(false, true);
    }
    showToast(
      L(
        `Connected to VERA 20000 Online as ${status.nickname || ''}`,
        `已登录 VERA 20000 Online：${status.nickname || ''}`,
        `Bei VERA 20000 Online angemeldet als ${status.nickname || ''}`
      ,
        `เชื่อมต่อ VERA 20000 Online ในชื่อ ${status.nickname || ''}`,
        `Đã đăng nhập VERA 20000 Online với tên ${status.nickname || ''}`
      ),
      'success'
    );
    if (state.pendingDeepLink) {
      const dl = state.pendingDeepLink;
      state.pendingDeepLink = null;
      state.pendingHostMap = null;
      // Schedule after the auth modal handler calls closeModal() so target modals stay open.
      setTimeout(() => {
        void handleDeepLinkAction(dl, true);
      }, 0);
    } else if (state.pendingHostMap) {
      const hostDraft = state.pendingHostMap;
      state.pendingHostMap = null;
      setTimeout(() => {
        openCreateRoomModal({ preselectedMap: hostDraft });
      }, 0);
    }
    return null;
  } catch (err) {
    const msg = String(err);
    const kind = classifyLobbyError(msg);
    if (kind === 'upgrade_required') {
      state.online.upgradeRequiredMessage = msg;
      state.engine.skippedEngineVersion = null;
      void refreshUpdates(false);
    } else if (kind === 'maintenance') {
      state.online.maintenanceMessage = msg;
    }
    showToast(msg, 'warning');
    return msg;
  } finally {
    state.online.signInBusy = false;
    renderAll();
  }
}

function clearLocalOnlineSessionState(): void {
  initialSnapshotSeq += 1;
  state.online.initialSnapshotPending = false;
  invalidatePendingBotTakeover();
  state.online.connected = false;
  state.online.streamMode = 'offline';
  state.online.playerId = null;
  state.online.nickname = null;
  state.online.account = false;
  state.online.motd = null;
  state.online.members = [];
  state.online.buddies.clear();
  state.online.seenSeqs.clear();
  resetOnlineLadderAndProfileState();
  state.user.isGuest = false;
  resetLiveUserLadderStats();
  clearLiveRoomState();
  state.online.chatLines = [];
  state.online.liveChannels = [];
  state.online.liveMatches = [];
  state.online.liveRunning = [];
  state.online.resumableMatch = null;
  state.online.lastPageSender = null;
  state.online.qm.inQueue = false;
  stopQuickMatchSearchTimer();
  state.pendingHostMap = null;
  state.pendingDeepLink = null;
}

async function performSignOut(): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    await signOutLobby();
  } catch {
    // ignore
  }
  clearLocalOnlineSessionState();
  showToast(L('Signed out of VERA 20000 Online', '已退出 VERA 20000 Online', 'Von VERA 20000 Online abgemeldet', 'ออกจากระบบ VERA 20000 Online แล้ว', 'Đã đăng xuất VERA 20000 Online'), 'info');
  renderAll();
  void refreshOnlinePublicData();
}

let watchLaunchPending = false;

async function triggerRealWatchMatch(matchId: string): Promise<void> {
  if (!isTauriRuntime()) {
    showToast(
      L(
        'Live relay watch requires the native Tauri desktop app',
        '直播中继观战需要桌面客户端',
        'Live-Relay-Zuschauen erfordert die Desktop-App'
      ,
        'การชมสดผ่านรีเลย์ต้องใช้แอปเดสก์ท็อป',
        'Xem trực tiếp qua relay yêu cầu ứng dụng máy tính'
      ),
      'info'
    );
    return;
  }
  if (watchLaunchPending || state.engine.running) {
    showToast(
      L(
        'VERA20k is already running — close the active game before watching another match',
        'VERA20k 正在运行 — 请先关闭当前对局再观战其他比赛',
        'VERA20k läuft bereits — schließe das aktive Spiel, bevor du ein anderes Match ansiehst',
        'VERA20k กำลังทำงานอยู่ — ปิดเกมที่เปิดอยู่ก่อนรับชมแมตช์อื่น',
        'VERA20k đang chạy — hãy đóng trận hiện tại trước khi xem trận khác'
      ),
      'warning'
    );
    return;
  }
  if (!state.online.connected) {
    openOnlineAuthModal();
    return;
  }
  if (!state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Configure your VERA20k executable and Retail YR folder first',
        '请先在设置中配置 VERA20k 可执行文件与红警2路径',
        'Bitte zuerst VERA20k-Programmdatei und Original-YR-Ordner konfigurieren'
      ,
        'กรุณาตั้งค่าไฟล์โปรแกรม VERA20k และโฟลเดอร์เกม YR ก่อน',
        'Hãy cấu hình tệp VERA20k và thư mục YR gốc trước'
      ),
      'warning'
    );
    openAccountModal();
    return;
  }
  watchLaunchPending = true;
  try {
    showToast(
      L(
        'Acquiring watch ticket & launching VERA20k…',
        '正在获取观战票据并启动 VERA20k…',
        'Zuschauerticket wird abgerufen & VERA20k gestartet…'
      ,
        'กำลังรับตั๋วชมสดและเปิด VERA20k…',
        'Đang lấy vé xem trực tiếp & khởi chạy VERA20k…'
      ),
      'info'
    );
    const res = await watchLiveMatch(
      state.engine.veraBin,
      state.engine.ra2Dir,
      matchId,
      state.user.activeMod
    );
    showToast(
      L(
        `Live relay watch launched (PID ${res.pid})`,
        `观战流已启动 (PID ${res.pid})`,
        `Live-Zuschauerstream gestartet (PID ${res.pid})`
      ,
        `เปิดสตรีมชมสดแล้ว (PID ${res.pid})`,
        `Đã mở luồng xem trực tiếp (PID ${res.pid})`
      ),
      'success'
    );
  } catch (err) {
    showToast(String(err), 'warning');
  } finally {
    watchLaunchPending = false;
  }
}

function showToast(msg: string, tone: 'info' | 'success' | 'warning' = 'info'): void {
  const root = document.getElementById('toast-root');
  if (!root) return;
  const el = document.createElement('div');
  const border = tone === 'success' ? '#36e388' : tone === 'warning' ? '#f59e0b' : '#5cb8ff';
  el.className =
    'glass-modal px-4 py-2 rounded-[3px] text-xs font-medium text-white flex items-center gap-2 pointer-events-auto transition-opacity duration-200';
  el.style.borderColor = border;
  el.innerHTML = `<span class="w-2 h-2 rounded-full shrink-0" style="background:${border}; box-shadow: 0 0 8px ${border};"></span><span>${esc(msg)}</span>`;
  root.appendChild(el);
  setTimeout(() => {
    el.style.opacity = '0';
    setTimeout(() => el.remove(), 220);
  }, 2800);
}

function rankChevronSvg(badge: string | number | null | undefined, size = 18, extraClass?: string): string {
  return renderRankBadgeSvg(badge, size, { lang: state.lang, className: extraClass });
}

function computeRoomOdds(): {
  label: string;
  ranked: boolean;
  reason: string;
  split?: [number, number];
  teamIndices?: [number, number];
} {
  const r = state.activeRoom;
  if (r.teamsCount === 0) {
    return {
      label: tr().room.ffa,
      ranked: r.ranked && !r.seats.some((s) => s.isAi),
      reason: r.ranked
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

// =========================================================================
// Native Engine Integration Actions & Catalog Helpers
// =========================================================================

const STOCK_COUNTRY_ALIAS_TO_CANONICAL: Record<string, string> = {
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

function canonicalStockCountryKey(raw: string | null | undefined): string | null {
  const key = (raw || '').trim().toLowerCase();
  if (!key) return null;
  if (Object.prototype.hasOwnProperty.call(STOCK_COUNTRY_ALIAS_TO_CANONICAL, key)) {
    return STOCK_COUNTRY_ALIAS_TO_CANONICAL[key];
  }
  return null;
}

function resolveSkirmishCountryFlag(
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

function localizeCountryLabel(label: string, rawName?: string): string {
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

function localizeGameModeLabel(rawMode: string | null | undefined, lang: UiLang = state.lang): string {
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

function localizeDemoReplayPlayers(raw: string): string {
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

function localizeDemoReplayDate(raw: string): string {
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

function getSelectableCountries(): { index: number; name?: string; label: string }[] {
  const probed = state.engine.liveProbeJson?.countries?.filter((c) => c.selectable);
  if (probed && probed.length > 0) {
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

function getSelectableColors(): {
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

function getRoomColorPalette(): {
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

function getColorByIndex(colorIdx: number): {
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

function getColorLabel(col: {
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

function getSkirmishMaxSeats(): number {
  const engineMax = state.engine.liveProbeJson?.max_offline_houses;
  return typeof engineMax === 'number' && engineMax >= 2 ? Math.min(120, engineMax) : 120;
}

function getSkirmishMapWaypoints(selectedMap?: LocalMapEntry): number {
  const hdCount = selectedMap?.path ? state.hdPreviews[selectedMap.path]?.markers?.length || 0 : 0;
  if (hdCount >= 2) return hdCount;
  return selectedMap?.maxPlayers && selectedMap.maxPlayers >= 2 ? selectedMap.maxPlayers : 8;
}

function getSkirmishMaxTeams(): number {
  return 15;
}

function deduplicateSkirmishColors(): void {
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

function clampSkirmishSeatsToMap(mapWaypoints: number): void {
  const sk = state.skirmish;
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
    if (s.start > mapWaypoints) s.start = 0;
    if (needsTeamRemap && s.team >= 0) {
      s.team = teamMap.get(s.team) ?? 0;
    }
  }
  deduplicateSkirmishColors();
}

function setSkirmishMapPath(mapPath: string): void {
  state.skirmish.mapPath = mapPath;
  if (mapPath) {
    ensureHdPreview(mapPath);
    const matched = state.localMaps.find((m) => m.path === mapPath);
    clampSkirmishSeatsToMap(getSkirmishMapWaypoints(matched));
  }
  scheduleSkirmishPersist();
}

function getActiveRoomSpawns(): SpawnPoint[] {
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

function formatToolRefusal(refusal: ToolRefusal): string {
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
  }
}

function formatTeamToolLabel(tool: TeamToolId, refusal: ToolRefusal | null): string {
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
    case 'free-for-all':
      base = tt.freeForAll;
      break;
  }
  return refusal ? `${base} (${formatToolRefusal(refusal)})` : base;
}

function formatSeatActionLabel(action: SeatActionId): string {
  const tt = tr().teamTools;
  switch (action) {
    case 'fill-easy':
      return tt.fillEasyAi;
    case 'fill-normal':
      return tt.fillNormalAi;
    case 'fill-hard':
      return tt.fillHardAi;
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

function renderTeamMenuOptionsHtml(
  seats: readonly TeamSeatView[],
  mustAlly: boolean,
  maxTeams: number,
  includeCoreTools = true
): string {
  const tt = tr().teamTools;
  const refusals = getTeamToolRefusals(seats, mustAlly, maxTeams);
  const opt = (tool: TeamToolId) => {
    const ref = refusals[tool];
    return `<option value="${tool}" ${ref ? 'disabled' : ''}>${esc(formatTeamToolLabel(tool, ref))}</option>`;
  };
  // The list shows its full name, as VERA's own Skirmish page and rooms do.
  return `
    <option value="" selected disabled>${esc(tt.quickTeamSetup)}</option>
    ${includeCoreTools ? `${opt('starts')}${opt('colors')}${opt('balance')}` : ''}
    <optgroup label="${esc(tt.quickTeamsHeading)}">
      ${TEAM_PRESET_IDS.map((p) => opt(p)).join('')}
    </optgroup>
  `;
}

function renderSeatMenuOptionsHtml(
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
function renderNameSizedSelectHtml(id: string, name: string, optionsHtml: string): string {
  return `<span class="name-sized-select"><span class="name-sized-select-name text-xs" aria-hidden="true">${esc(name)}</span><select id="${id}" class="inline-select h-7 pl-2 text-xs text-[#9ac4ec] cursor-pointer" title="${esc(name)}">${optionsHtml}</select></span>`;
}

function nextAiNumber(existingNames: readonly string[]): number {
  let maxNum = 0;
  for (const name of existingNames) {
    const m = name.match(/#(\d+)/);
    if (m) maxNum = Math.max(maxNum, Number(m[1]) || 0);
  }
  return maxNum + 1;
}

function addSkirmishAiToTeam(teamIdx: number, maxSeats: number, difficulty: AiDifficultyCode = 1): void {
  const sk = state.skirmish;
  if (sk.seats.length >= maxSeats) return;
  const colors = getSelectableColors();
  const palette: ColorEntry[] = colors.map((c) => ({ index: c.index, hex: c.hex }));
  const n = nextAiNumber(sk.seats.map((s) => s.name));
  const colorIndex = pickFreeColorIndex(
    sk.seats.map((s) => s.colorIndex),
    palette,
    sk.seats.length + 1
  );
  const effectiveTeam = sk.gameMode === 2 || sk.teamsCount === 0 ? -1 : teamIdx;
  sk.seats.push({
    id: `sk-ai-${Date.now()}-${n}`,
    name: `VERA AI #${n}`,
    isAi: true,
    sideIndex: -1,
    colorIndex,
    team: effectiveTeam,
    start: 0,
    aiDifficulty: difficulty,
  });
  scheduleSkirmishPersist();
  renderAll();
}

function applySkirmishSeatAction(action: SeatActionId, maxSeats: number, mapWaypoints = 8): void {
  const sk = state.skirmish;
  const colors = getSelectableColors();
  const maxTeams = getSkirmishMaxTeams();
  if (action === 'remove-ai') {
    const before = sk.seats.length;
    sk.seats = sk.seats.filter((s) => !s.isAi);
    if (sk.seats.length !== before) {
      scheduleSkirmishPersist();
      renderAll();
    }
    return;
  }
  const addBatch = (count: number, pickDiff: () => AiDifficultyCode) => {
    const toAdd = Math.max(0, Math.min(count, maxSeats - sk.seats.length));
    if (toAdd === 0) return;
    let nextNum = nextAiNumber(sk.seats.map((s) => s.name));
    const palette: ColorEntry[] = colors.map((c) => ({ index: c.index, hex: c.hex }));
    const activeTeamCount = sk.gameMode === 2 ? 0 : Math.min(sk.teamsCount, maxTeams);
    for (let i = 0; i < toAdd; i++) {
      const diff = pickDiff();
      const colorIndex = pickFreeColorIndex(
        sk.seats.map((s) => s.colorIndex),
        palette,
        sk.seats.length + 1
      );
      let team = -1;
      if (activeTeamCount > 0) {
        let bestTeam = 0;
        let bestCount = Infinity;
        for (let tm = 0; tm < activeTeamCount; tm++) {
          const cnt = sk.seats.filter((s) => s.team === tm).length;
          if (cnt < bestCount) {
            bestCount = cnt;
            bestTeam = tm;
          }
        }
        team = bestTeam;
      }
      sk.seats.push({
        id: `sk-ai-${Date.now()}-${i}-${nextNum}`,
        name: `VERA AI #${nextNum}`,
        isAi: true,
        sideIndex: -1,
        colorIndex,
        team,
        start: 0,
        aiDifficulty: diff,
      });
      nextNum++;
    }
    scheduleSkirmishPersist();
    renderAll();
  };
  if (action === 'add-4-ai') {
    addBatch(4, () => 1);
    return;
  }
  if (action === 'add-8-ai') {
    addBatch(8, () => 1);
    return;
  }
  if (
    action === 'fill-easy' ||
    action === 'fill-normal' ||
    action === 'fill-hard' ||
    action === 'fill-random'
  ) {
    const targetFill = Math.max(2, Math.min(maxSeats, mapWaypoints));
    const open = sk.seats.length < targetFill ? targetFill - sk.seats.length : Math.min(4, maxSeats - sk.seats.length);
    addBatch(open, () =>
      action === 'fill-easy'
        ? 2
        : action === 'fill-normal'
          ? 1
          : action === 'fill-hard'
            ? 0
            : drawRandomDifficulty()
    );
  }
}

function applySkirmishTeamTool(
  tool: TeamToolId,
  maxSeats: number,
  maxTeams: number,
  spawns: readonly SpawnPoint[]
): void {
  const sk = state.skirmish;
  const seatViews: TeamSeatView[] = sk.seats.map((s) => ({ isAi: s.isAi, team: s.team }));

  if (tool === 'starts') {
    const effectiveSpawns = spawns.length > 0 ? spawns : buildFallbackSpawns(maxSeats);
    const assigned = computeStartsByTeam(
      effectiveSpawns,
      sk.seats.map((s) => s.team)
    );
    sk.seats.forEach((s, i) => {
      s.start = assigned[i] ?? 0;
    });
    renderAll();
    return;
  }

  if (tool === 'colors') {
    const active = teamsInUse(seatViews);
    if (active.length < 2) return;
    const palette: ColorEntry[] = getSelectableColors().map((c) => ({ index: c.index, hex: c.hex }));
    const teamSlots = sk.seats.map((s) => (s.team >= 0 ? active.indexOf(s.team) : -1));
    const assigned = computeColorsByTeam(palette, teamSlots, active.length);
    const usedColors = new Set<number>();
    sk.seats.forEach((s, i) => {
      const col = assigned[i];
      if (col !== null) {
        s.colorIndex = col;
        usedColors.add(col);
      }
    });
    // First reserve colors of unteamed seats that do not collide with team colors
    const collidingUnteamed: number[] = [];
    sk.seats.forEach((s, i) => {
      if (assigned[i] === null) {
        if (usedColors.has(s.colorIndex)) {
          collidingUnteamed.push(i);
        } else {
          usedColors.add(s.colorIndex);
        }
      }
    });
    // Then reassign only the colliding unteamed seats from remaining unused colors
    for (const i of collidingUnteamed) {
      const nextCol = pickFreeColorIndex(usedColors, palette, i);
      sk.seats[i].colorIndex = nextCol;
      usedColors.add(nextCol);
    }
    renderAll();
    return;
  }

  if (tool === 'balance') {
    if (sk.seats.length < 2 || maxTeams < 2) return;
    let active = teamsInUse(seatViews);
    if (active.length < 2) {
      const count = Math.min(sk.seats.length, Math.max(2, sk.teamsCount || 2), maxTeams);
      active = Array.from({ length: count }, (_, i) => i);
    }
    active = active.slice(0, Math.min(sk.seats.length, maxTeams));
    sk.teamsCount = Math.max(sk.teamsCount, active.length);
    const ratings = sk.seats.map((s) => skirmishSeatStrength(s.isAi, s.aiDifficulty));
    const current = sk.seats.map((s) => {
      const idx = active.indexOf(s.team);
      return idx >= 0 ? idx : null;
    });
    const split = balanceTeams(ratings, current, active.length);
    sk.seats.forEach((s, i) => {
      s.team = active[split[i]] ?? 0;
    });
    renderAll();
    return;
  }

  const presetRes = computePresetTeams(tool, seatViews, false, maxTeams);
  if (!presetRes.ok) return;
  const wasFfa = sk.teamsCount === 0;
  if (tool === 'free-for-all') {
    sk.teamsCount = 0;
    sk.seats.forEach((s) => {
      s.team = -1;
    });
  } else {
    const neededTeams =
      tool === 'players-vs-ai'
        ? 2
        : tool === 'ai-teams-2'
          ? 2
          : tool === 'ai-teams-3'
            ? 3
            : 4;
    const targetCount =
      wasFfa && tool !== 'players-vs-ai' && neededTeams < maxTeams
        ? neededTeams + 1
        : Math.max(sk.teamsCount, neededTeams);
    sk.teamsCount = Math.min(maxTeams, targetCount);
    sk.seats.forEach((s, i) => {
      const nextTeam = presetRes.teams[i];
      if (nextTeam !== null) {
        s.team = nextTeam;
      } else if (wasFfa && !s.isAi && neededTeams < sk.teamsCount) {
        s.team = neededTeams;
      } else if (s.team < 0) {
        s.team = 0;
      }
    });
  }
  renderAll();
}

function syncRoomAfterHostBulkEdit(): void {
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function applyRoomSeatAction(action: SeatActionId): void {
  const r = state.activeRoom;
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
    return;
  }
  const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));

  if (action === 'close-all') {
    const open = Math.max(0, r.maxUsers - r.seats.length - r.closedSeats);
    // Keep at least KEPT_SEATS = 2 unclosed seats (matching VERA20k shell_network_setup)
    const closable = Math.max(0, Math.min(open, r.seats.length + open - 2));
    if (closable === 0) return;
    r.closedSeats += closable;
    r.revision++;
    renderAll();
    syncRoomAfterHostBulkEdit();
    return;
  }

  if (action === 'open-closed') {
    if (r.closedSeats <= 0) return;
    r.closedSeats = 0;
    promoteRoomQueue();
    r.revision++;
    renderAll();
    syncRoomAfterHostBulkEdit();
    return;
  }

  if (action === 'remove-ai') {
    const before = r.seats.length;
    r.seats = r.seats.filter((s) => !s.isAi);
    if (r.seats.length === before) return;
    r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
    promoteRoomQueue();
    r.revision++;
    renderAll();
    syncRoomAfterHostBulkEdit();
    return;
  }

  if (
    action === 'fill-easy' ||
    action === 'fill-normal' ||
    action === 'fill-hard' ||
    action === 'fill-random' ||
    action === 'add-4-ai' ||
    action === 'add-8-ai'
  ) {
    const modeDef = resolveOnlineGameMode(getActiveRoomMode().id, state.engine.liveProbeJson);
    if (!modeDef.allowsAi) return;
    const open = Math.max(0, r.maxUsers - r.seats.length - r.closedSeats);
    const toAdd = action === 'add-4-ai' ? Math.min(4, open) : action === 'add-8-ai' ? Math.min(8, open) : open;
    if (toAdd === 0) return;
    let nextNum = nextAiNumber(r.seats.map((s) => s.name));
    for (let i = 0; i < toAdd; i++) {
      const diff: AiDifficultyCode =
        action === 'fill-easy'
          ? 2
          : action === 'fill-normal' || action === 'add-4-ai' || action === 'add-8-ai'
            ? 1
            : action === 'fill-hard'
              ? 0
              : drawRandomDifficulty();
      const colorIdx = pickFreeColorIndex(
        r.seats.map((s) => s.colorIdx),
        palette,
        r.seats.length + 2
      );
      let team = 0;
      if (r.teamsCount > 0) {
        // Place each AI onto the team with the fewest seated players
        let bestTeam = 0;
        let bestCount = Infinity;
        for (let t = 0; t < r.teamsCount; t++) {
          const cnt = r.seats.filter((s) => s.team === t).length;
          if (cnt < bestCount) {
            bestCount = cnt;
            bestTeam = t;
          }
        }
        team = bestTeam;
      }
      r.seats.push({
        id: `ai-${Date.now()}-${i}-${nextNum}`,
        name: `VERA AI (#${nextNum})`,
        isHost: false,
        isMe: false,
        isAi: true,
        os: aiDifficultyToOs(diff),
        badge: 'AI',
        team,
        country: 'Random',
        colorIdx,
        start: 0,
        ready: true,
        aiDifficulty: diff,
      });
      nextNum++;
    }
    r.revision++;
    renderAll();
    syncRoomAfterHostBulkEdit();
  }
}

function applyRoomTeamTool(tool: TeamToolId): void {
  const r = state.activeRoom;
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
    return;
  }
  if (tool === 'balance') {
    balanceTeamsByOs();
    return;
  }
  if (tool === 'starts') {
    applyTeamStarts();
    return;
  }
  if (tool === 'colors') {
    applyTeamColors();
    return;
  }

  const mode = getActiveRoomMode();
  const maxTeams = 15;
  const seatViews: TeamSeatView[] = r.seats.map((s) => ({
    isAi: s.isAi,
    team: r.teamsCount > 0 ? s.team : -1,
  }));
  const presetRes = computePresetTeams(tool, seatViews, mode.must_ally, maxTeams);
  if (!presetRes.ok) return;

  const wasFfa = r.teamsCount === 0;
  if (tool === 'free-for-all') {
    r.teamsCount = 0;
    r.gameModeId = 2;
    r.modeId = 2;
    r.mode = 'FFA';
    state.online.room.localMapProbe = null;
    state.online.room.localMapProbeModeId = null;
    r.seats.forEach((s) => {
      s.team = 0;
    });
  } else {
    const neededTeams =
      tool === 'players-vs-ai'
        ? 2
        : tool === 'ai-teams-2'
          ? 2
          : tool === 'ai-teams-3'
            ? 3
            : 4;
    const hasHumans = r.seats.some((s) => !s.isAi);
    const targetTeamCount =
      wasFfa && tool !== 'players-vs-ai' && hasHumans && neededTeams < maxTeams
        ? neededTeams + 1
        : Math.max(r.teamsCount, neededTeams);
    r.teamsCount = Math.min(maxTeams, targetTeamCount);
    if (r.mode === 'FFA' || r.gameModeId === 2 || r.modeId === 2) {
      r.gameModeId = 1;
      r.modeId = 1;
      r.mode = 'Battle';
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
    }
    r.seats.forEach((s, i) => {
      const nextTeam = presetRes.teams[i];
      if (nextTeam !== null && nextTeam >= 0) {
        s.team = nextTeam;
      } else if (wasFfa && !s.isAi && neededTeams < r.teamsCount) {
        // Place previously unteamed humans on their own team rather than merging into AI Team A
        s.team = neededTeams;
      } else if (s.team < 0 || s.team >= r.teamsCount) {
        s.team = 0;
      }
    });
  }
  r.revision++;
  renderAll();
  syncRoomAfterHostBulkEdit();
}

function getProbeCampaigns(): ProbeCampaign[] {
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

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatEpochShort(ms: number): string {
  if (!ms) return '';
  const d = new Date(ms);
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  const hh = String(d.getHours()).padStart(2, '0');
  const mi = String(d.getMinutes()).padStart(2, '0');
  return `${mm}-${dd} ${hh}:${mi}`;
}

function shortVersionLabel(): string {
  const pkg = state.engine.liveProbeJson?.build_identity?.package_version;
  const commit = state.engine.liveProbeJson?.build_identity?.commit;
  if (pkg) return commit ? `v${pkg} (${commit.slice(0, 7)})` : `v${pkg}`;
  if (state.engine.versionStr) {
    const [ver] = state.engine.versionStr.split(':');
    return `v${ver}`;
  }
  return 'VERA20K ✓';
}

interface HdPreviewJob {
  path: string;
  thumbnailOnly: boolean;
}

const hdPreviewQueue: HdPreviewJob[] = [];
let hdPreviewInFlight: HdPreviewJob | null = null;
const hdPreviewListeners = new Set<(mapPath: string) => void>();

let activeMapLibObserver: IntersectionObserver | null = null;
let activeMapLibInspectTimer: number | null = null;
let activeMapLibHoverTimer: number | null = null;
const visibleMapLibPaths = new Set<string>();
const pendingInspectMapPaths = new Set<string>();
let inspectBatchInFlight = false;
let lastCachedHdScanKey = '';

function cleanupMapLibraryObservers(): void {
  if (activeMapLibObserver) {
    activeMapLibObserver.disconnect();
    activeMapLibObserver = null;
  }
  if (activeMapLibInspectTimer !== null) {
    window.clearTimeout(activeMapLibInspectTimer);
    activeMapLibInspectTimer = null;
  }
  if (activeMapLibHoverTimer !== null) {
    window.clearTimeout(activeMapLibHoverTimer);
    activeMapLibHoverTimer = null;
  }
  visibleMapLibPaths.clear();
  pendingInspectMapPaths.clear();
}

function subscribeHdPreview(fn: (mapPath: string) => void): () => void {
  hdPreviewListeners.add(fn);
  return () => hdPreviewListeners.delete(fn);
}

function isLightHexColor(hex: string): boolean {
  const clean = hex.replace(/^#/, '');
  if (clean.length !== 6) return false;
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return 0.299 * r + 0.587 * g + 0.114 * b > 148;
}

function renderRa2SpawnPinHtml(opts: {
  n: number;
  label?: string;
  x: number;
  y: number;
  attr?: string;
  title?: string;
  occ?: { hex: string; isSelf?: boolean; name?: string } | null;
  size?: 'sm' | 'md' | 'lg';
}): string {
  const { n, label, x, y, attr = '', title, occ, size = 'md' } = opts;
  const sizeCls = size === 'lg' ? 'spawn-pin-lg' : size === 'sm' ? 'spawn-pin-sm' : '';
  const interactive = Boolean(attr);
  const tag = interactive ? 'button' : 'div';
  const occBg = occ?.hex || '';
  const lightBg = occBg ? isLightHexColor(occBg) : false;
  const fg = occBg ? (lightBg ? '#090d14' : '#ffffff') : '#ffd84d';
  const textShadow = occBg
    ? lightBg
      ? '0 1px 0 rgba(255,255,255,0.35)'
      : '0 1px 1px rgba(0,0,0,0.92)'
    : '0 1px 1px rgba(0,0,0,0.95)';
  const styleParts = [
    `left:${x}%`,
    `top:${y}%`,
    `color:${fg}`,
    `text-shadow:${textShadow}`,
  ];
  if (occBg) {
    styleParts.push(`background:${occBg}`);
  }
  const stateCls = occ?.isSelf
    ? 'spawn-pin-self'
    : occBg
      ? 'spawn-pin-taken'
      : 'spawn-pin-open';
  return `<${tag}${interactive ? ` type="button" ${attr}` : ''}${title ? ` title="${esc(title)}"` : ''} style="${styleParts.join('; ')};" class="spawn-pin ${sizeCls} ${stateCls} ${interactive ? '' : 'pointer-events-none'}">${esc(label ?? String(n))}</${tag}>`;
}

let lastRoomMapImgSrc = '';
let lastSkirmishMapImgSrc = '';
let lastLobbyMapImgSrc = '';
let lastQmShowcaseImgSrc = '';
let lastPickerMapImgSrc = '';
let pendingStageRenderAfterModal = false;
const loadedOnlinePreviewSrcs = new Set<string>();
const fallbackWiredImages = new WeakSet<HTMLImageElement>();

function resetPreviewStabilityState(): void {
  lastRoomMapImgSrc = '';
  lastSkirmishMapImgSrc = '';
  lastLobbyMapImgSrc = '';
  lastQmShowcaseImgSrc = '';
  lastPickerMapImgSrc = '';
  pendingStageRenderAfterModal = false;
  loadedOnlinePreviewSrcs.clear();
  hdPreviewQueue.length = 0;
  hdPreviewInFlight = null;
}

/**
 * Replaces `container.innerHTML` while recycling already-decoded `<img>` elements whose
 * `src` attribute is unchanged. Parses incoming markup inside an inert `<template>` first
 * so matched `<img>` elements never enter the live document or initiate wasted async decodes.
 */
function setHtmlPreservingImages(container: HTMLElement, html: string): void {
  const reusableBySrc = new Map<string, HTMLImageElement[]>();
  container.querySelectorAll('img').forEach((img) => {
    const src = img.getAttribute('src');
    if (!src || !img.complete || img.naturalWidth <= 0 || img.classList.contains('hidden')) return;
    let pool = reusableBySrc.get(src);
    if (!pool) {
      pool = [];
      reusableBySrc.set(src, pool);
    }
    pool.push(img);
  });

  if (reusableBySrc.size === 0) {
    container.innerHTML = html;
    return;
  }

  const tpl = document.createElement('template');
  tpl.innerHTML = html;
  const swaps: Array<{ marker: HTMLSpanElement; img: HTMLImageElement }> = [];

  tpl.content.querySelectorAll('img').forEach((nextImg) => {
    const src = nextImg.getAttribute('src');
    if (!src) return;
    const prevImg = reusableBySrc.get(src)?.shift();
    if (!prevImg) return;

    for (const name of prevImg.getAttributeNames()) {
      if (name === 'src') continue;
      if (!nextImg.hasAttribute(name)) prevImg.removeAttribute(name);
    }
    for (const attr of Array.from(nextImg.attributes)) {
      if (attr.name === 'src') continue;
      if (prevImg.getAttribute(attr.name) !== attr.value) {
        prevImg.setAttribute(attr.name, attr.value);
      }
    }
    prevImg.classList.remove('map-fade');
    if (prevImg.hasAttribute('data-online-preview-img')) {
      prevImg.classList.remove('opacity-0');
      prevImg.classList.add('opacity-100');
    }
    const marker = document.createElement('span');
    nextImg.replaceWith(marker);
    swaps.push({ marker, img: prevImg });
  });

  container.replaceChildren(tpl.content);

  for (const { marker, img } of swaps) {
    marker.replaceWith(img);
    if (img.hasAttribute('data-online-preview-img')) {
      img.parentElement
        ?.querySelector<HTMLElement>('[data-online-preview-skeleton]')
        ?.classList.add('hidden');
    }
  }
}

function theaterFallbackArt(theater?: string | null): string {
  if (theater === 'Snow') return ART.snow;
  if (theater === 'Desert') return ART.desert;
  if (theater === 'Urban' || theater === 'NewUrban') return ART.urban;
  return ART.veralive;
}

function getMapCardVisual(mapPath: string, _theater?: string | null): {
  src: string | null;
  kind: 'hd' | 'preview-pack' | 'fallback';
  isRendering: boolean;
} {
  const full = state.hdPreviews[mapPath];
  if (full) {
    return {
      src: full.thumbDataUrl || full.dataUrl,
      kind: 'hd',
      isRendering: false,
    };
  }
  const card = state.mapCardPreviews[mapPath];
  if (card?.dataUrl && card.kind === 'hd') {
    return {
      src: card.dataUrl,
      kind: 'hd',
      isRendering: false,
    };
  }
  const isRendering = state.hdPreviewLoading.has(mapPath);
  if (card?.dataUrl && card.kind === 'preview-pack') {
    return {
      src: card.dataUrl,
      kind: 'preview-pack',
      isRendering,
    };
  }
  return {
    src: null,
    kind: 'fallback',
    isRendering,
  };
}

function renderMapCardStatusBadgeHtml(_kind: 'hd' | 'preview-pack' | 'fallback', isRendering: boolean): string {
  if (isRendering) {
    return `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/85 border border-[#5cb0ff]/40 text-[#9dd4ff] inline-flex items-center gap-1"><span class="w-1.5 h-1.5 rounded-full bg-[#62c0ff] animate-pulse"></span>${esc(L('Rendering', '渲染中', 'Rendert', 'กำลังเรนเดอร์', 'Đang kết xuất'))}</span>`;
  }
  return '';
}

function countLocalCachedHdMaps(): number {
  let count = 0;
  for (const m of state.localMaps) {
    if (
      state.cachedHdMapPaths.has(m.path) ||
      state.hdPreviews[m.path] ||
      state.mapCardPreviews[m.path]?.kind === 'hd'
    ) {
      count += 1;
    }
  }
  return count;
}

function pickLongestLabel(...labels: string[]): string {
  return labels.reduce((best, cur) => (cur.length > best.length ? cur : best), '');
}

function getBatchHdButtonLabels(): { stop: string; ready: string; missing: string; sizeLabel: string } {
  const stop = L('Stop HD Render', '停止高清预渲染', 'HD-Render stoppen', 'หยุดเรนเดอร์ HD', 'Dừng kết xuất HD');
  const ready = L('All HD Ready ✓', '全部高清就绪 ✓', 'Alle HD bereit ✓', 'HD ครบทุกแผนที่ ✓', 'Đã đủ ảnh HD ✓');
  const missing = L('Render Missing HD', '预渲染缺失高清', 'Fehlende HD rendern', 'เรนเดอร์ HD ที่ขาด', 'Kết xuất ảnh HD thiếu');
  return { stop, ready, missing, sizeLabel: pickLongestLabel(stop, ready, missing) };
}

function patchMapLibraryToolbarStats(): void {
  const progressEl = document.getElementById('ml-hd-progress');
  const batchBtn = document.getElementById('ml-batch-hd-btn') as HTMLButtonElement | null;
  if (!progressEl && !batchBtn) return;
  const total = state.localMaps.length;
  const cached = countLocalCachedHdMaps();
  if (progressEl) {
    progressEl.textContent = L(`${cached} / ${total} HD`, `${cached} / ${total} 高清已缓存`, `${cached} / ${total} HD`, `${cached} / ${total} HD`, `${cached} / ${total} HD`);
  }
  if (batchBtn) {
    const allDone = total > 0 && cached >= total;
    const labels = getBatchHdButtonLabels();
    batchBtn.disabled = allDone && !state.collectionBatchRendering;
    batchBtn.className = `h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer stable-label-btn ${
      state.collectionBatchRendering
        ? 'btn-amber'
        : allDone
          ? 'btn-steel opacity-55 cursor-default'
          : 'btn-steel'
    }`;
    batchBtn.dataset.sizeLabel = labels.sizeLabel;
    const activeText = state.collectionBatchRendering
      ? labels.stop
      : allDone
        ? labels.ready
        : labels.missing;
    batchBtn.innerHTML = `<span>${esc(activeText)}</span>`;
  }
}

function patchMapLibraryCardDom(mapPath: string): void {
  if (state.subTab !== 'maps') return;
  const stage = document.getElementById('main-stage');
  if (!stage) return;
  const localEntry = state.localMaps.find((m) => m.path === mapPath);
  const vis = getMapCardVisual(mapPath, localEntry?.theater);
  stage.querySelectorAll<HTMLElement>('[data-map-card-path]').forEach((cardEl) => {
    if (cardEl.dataset.mapCardPath !== mapPath || cardEl.hasAttribute('data-online-card-sha')) return;
    cardEl.dataset.previewKind = vis.kind;
    const img = cardEl.querySelector<HTMLImageElement>('[data-map-card-img]');
    if (img) {
      if (vis.src) {
        const nextSrc = vis.src;
        const curSrc = img.getAttribute('src');
        if (curSrc !== nextSrc) {
          img.dataset.pendingSrc = nextSrc;
          const canAsyncPredecode =
            Boolean(curSrc) &&
            typeof Image !== 'undefined' &&
            typeof Image.prototype.decode === 'function' &&
            !/jsdom/i.test(navigator.userAgent || '');
          if (canAsyncPredecode) {
            const pre = new Image();
            pre.src = nextSrc;
            void pre
              .decode()
              .catch(() => {})
              .finally(() => {
                if (cardEl.isConnected && img.dataset.pendingSrc === nextSrc) {
                  delete img.dataset.pendingSrc;
                  img.src = nextSrc;
                  img.classList.remove('opacity-0');
                  img.classList.add('opacity-100');
                }
              });
          } else {
            delete img.dataset.pendingSrc;
            img.src = nextSrc;
          }
        }
        img.classList.remove('opacity-0');
        img.classList.add('opacity-100');
      } else {
        delete img.dataset.pendingSrc;
        img.removeAttribute('src');
        img.classList.remove('opacity-100');
        img.classList.add('opacity-0');
      }
    }
    const badgeHost = cardEl.querySelector<HTMLElement>('[data-map-card-badge]');
    if (badgeHost) {
      badgeHost.innerHTML = renderMapCardStatusBadgeHtml(vis.kind, vis.isRendering);
    }
  });
  patchMapLibraryToolbarStats();
}

function cancelQueuedCollectionThumb(mapPath: string): void {
  if (state.collectionBatchRendering) return;
  const idx = hdPreviewQueue.findIndex((j) => j.path === mapPath && j.thumbnailOnly);
  if (idx >= 0) {
    hdPreviewQueue.splice(idx, 1);
    if (hdPreviewInFlight?.path !== mapPath) {
      state.hdPreviewLoading.delete(mapPath);
      patchMapLibraryCardDom(mapPath);
    }
  }
}

function pumpCollectionBatchRender(): void {
  if (!state.collectionBatchRendering) return;
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    state.collectionBatchRendering = false;
    patchMapLibraryToolbarStats();
    return;
  }
  if (hdPreviewInFlight || hdPreviewQueue.length > 0) return;

  const nextMissing = state.localMaps.find(
    (m) =>
      !state.cachedHdMapPaths.has(m.path) &&
      !state.hdPreviews[m.path] &&
      state.mapCardPreviews[m.path]?.kind !== 'hd' &&
      !state.hdPreviewFailed.has(m.path)
  );
  if (!nextMissing) {
    state.collectionBatchRendering = false;
    patchMapLibraryToolbarStats();
    showToast(
      L(
        'All local maps rendered in HD ✓',
        '所有本地地图高清预览已缓存 ✓',
        'Alle lokalen Karten in HD gerendert ✓'
      ,
        'เรนเดอร์ตัวอย่าง HD ครบทุกแผนที่ในเครื่องแล้ว ✓',
        'Đã kết xuất HD cho toàn bộ bản đồ trên máy ✓'
      ),
      'success'
    );
    return;
  }
  ensureHdPreview(nextMissing.path, false, true);
}

function refreshCachedHdMapPaths(force = false): void {
  if (!isTauriRuntime() || state.localMaps.length === 0) return;
  const paths = state.localMaps.map((m) => m.path);
  const key = `${state.engine.veraBin || ''}|${paths.length}|${paths[0] || ''}|${paths[paths.length - 1] || ''}`;
  if (!force && key === lastCachedHdScanKey) return;
  lastCachedHdScanKey = key;
  void getCachedMapPreviewPaths(state.engine.veraBin, paths)
    .then((cached) => {
      if (lastCachedHdScanKey !== key) return;
      for (const p of cached) state.cachedHdMapPaths.add(p);
      patchMapLibraryToolbarStats();
    })
    .catch(() => {});
}

function flushInspectMapCardBatch(): void {
  if (activeMapLibInspectTimer !== null) {
    window.clearTimeout(activeMapLibInspectTimer);
    activeMapLibInspectTimer = null;
  }
  if (inspectBatchInFlight || pendingInspectMapPaths.size === 0 || !isTauriRuntime()) return;
  const batch: string[] = [];
  for (const p of pendingInspectMapPaths) {
    batch.push(p);
    pendingInspectMapPaths.delete(p);
    if (batch.length >= 16) break;
  }
  if (batch.length === 0) return;
  inspectBatchInFlight = true;
  void inspectMapCardPreviews(state.engine.veraBin, batch)
    .then((items) => {
      for (const item of items) {
        state.mapCardInspected.add(item.path);
        const existing = state.mapCardPreviews[item.path];
        if (!existing || existing.kind !== 'hd' || item.kind === 'hd') {
          state.mapCardPreviews[item.path] = item;
        }
        if (item.kind === 'hd') {
          state.cachedHdMapPaths.add(item.path);
        }
        patchMapLibraryCardDom(item.path);
        if (
          item.kind !== 'hd' &&
          visibleMapLibPaths.has(item.path) &&
          !state.hdPreviewFailed.has(item.path)
        ) {
          ensureHdPreview(item.path, false, true);
        }
      }
      const returned = new Set(items.map((i) => i.path));
      for (const p of batch) {
        if (!returned.has(p)) {
          state.mapCardInspected.add(p);
          if (visibleMapLibPaths.has(p) && !state.hdPreviewFailed.has(p)) {
            ensureHdPreview(p, false, true);
          }
        }
      }
      if (state.subTab === 'quickmatch') {
        const affectsQm =
          state.localMaps.some((m) => m.maxPlayers === 2 && returned.has(m.path)) ||
          getQuickMatchShowcasePool().items.some(
            (it) => Boolean(it.localEntry?.path && returned.has(it.localEntry.path))
          );
        if (affectsQm) {
          patchQmPoolShowcaseDom();
        }
      }
      if (
        items.some((i) => Boolean(i.dataUrl)) &&
        (state.subTab === 'replays' || state.subTab === 'lobbies' || state.subTab === 'watch')
      ) {
        const modalOpen = !document.getElementById('modal-root')?.classList.contains('hidden');
        if (!modalOpen) {
          renderAll();
        } else {
          pendingStageRenderAfterModal = true;
        }
      }
    })
    .catch(() => {})
    .finally(() => {
      inspectBatchInFlight = false;
      if (pendingInspectMapPaths.size > 0) {
        flushInspectMapCardBatch();
      }
    });
}

function scheduleMapCardInspect(mapPath: string): void {
  if (!isTauriRuntime() || !mapPath) return;
  if (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd') {
    patchMapLibraryCardDom(mapPath);
    return;
  }
  if (state.mapCardInspected.has(mapPath)) {
    if (visibleMapLibPaths.has(mapPath) && !state.hdPreviewFailed.has(mapPath)) {
      ensureHdPreview(mapPath, false, true);
    }
    return;
  }
  pendingInspectMapPaths.add(mapPath);
  if (activeMapLibInspectTimer !== null) return;
  activeMapLibInspectTimer = window.setTimeout(() => {
    activeMapLibInspectTimer = null;
    flushInspectMapCardBatch();
  }, 24);
}

function pumpHdPreviewQueue(): void {
  if (hdPreviewInFlight) return;
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    hdPreviewQueue.length = 0;
    return;
  }
  while (hdPreviewQueue.length > 0) {
    const job = hdPreviewQueue.shift()!;
    const alreadyDone = job.thumbnailOnly
      ? Boolean(state.hdPreviews[job.path] || state.mapCardPreviews[job.path]?.kind === 'hd')
      : Boolean(state.hdPreviews[job.path]);
    if (alreadyDone || state.hdPreviewFailed.has(job.path)) {
      state.hdPreviewLoading.delete(job.path);
      patchMapLibraryCardDom(job.path);
      continue;
    }
    hdPreviewInFlight = job;
    state.hdPreviewLoading.add(job.path);
    patchMapLibraryCardDom(job.path);

    const renderPromise = job.thumbnailOnly
      ? renderMapPreview(state.engine.veraBin, state.engine.ra2Dir, job.path, 1600, 1200, true)
      : renderMapPreview(state.engine.veraBin, state.engine.ra2Dir, job.path, 1600, 1200);

    void renderPromise
      .then((preview) => {
        if (preview) {
          state.cachedHdMapPaths.add(job.path);
          state.mapCardInspected.add(job.path);
          state.mapCardPreviews[job.path] = {
            path: job.path,
            sha256: preview.sha256,
            kind: 'hd',
            dataUrl: preview.thumbDataUrl || preview.dataUrl,
            markers: preview.markers,
          };
          if (!job.thumbnailOnly) {
            state.hdPreviews[job.path] = preview;
          }
        } else {
          state.hdPreviewFailed.add(job.path);
        }
      })
      .catch(() => {
        state.hdPreviewFailed.add(job.path);
      })
      .finally(() => {
        state.hdPreviewLoading.delete(job.path);
        if (hdPreviewInFlight === job) hdPreviewInFlight = null;
        hdPreviewListeners.forEach((cb) => cb(job.path));
        if (state.subTab === 'maps') {
          patchMapLibraryCardDom(job.path);
        } else if (!job.thumbnailOnly) {
          const modalOpen = !document.getElementById('modal-root')?.classList.contains('hidden');
          if (!modalOpen || hdPreviewListeners.size === 0) {
            pendingStageRenderAfterModal = false;
            renderAll();
          } else {
            pendingStageRenderAfterModal = true;
          }
        }
        pumpHdPreviewQueue();
        if (!hdPreviewInFlight && hdPreviewQueue.length === 0 && state.collectionBatchRendering) {
          pumpCollectionBatchRender();
        }
      });
    return;
  }
  if (state.collectionBatchRendering) {
    pumpCollectionBatchRender();
  }
}

function ensureHdPreview(
  mapPath: string | null | undefined,
  priority = true,
  thumbnailOnly = false
): void {
  if (!mapPath || !isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) return;
  if (state.hdPreviewFailed.has(mapPath)) return;
  if (!thumbnailOnly && state.hdPreviews[mapPath]) return;
  if (thumbnailOnly && (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd')) {
    return;
  }
  if (hdPreviewInFlight?.path === mapPath) {
    if (thumbnailOnly || !hdPreviewInFlight.thumbnailOnly) return;
  }
  const existingIdx = hdPreviewQueue.findIndex((j) => j.path === mapPath);
  if (existingIdx >= 0) {
    const existing = hdPreviewQueue[existingIdx];
    if (!thumbnailOnly) existing.thumbnailOnly = false;
    if (priority && existingIdx > 0) {
      hdPreviewQueue.splice(existingIdx, 1);
      hdPreviewQueue.unshift(existing);
    }
    return;
  }
  state.hdPreviewLoading.add(mapPath);
  const job: HdPreviewJob = { path: mapPath, thumbnailOnly };
  if (priority) hdPreviewQueue.unshift(job);
  else hdPreviewQueue.push(job);
  patchMapLibraryCardDom(mapPath);
  pumpHdPreviewQueue();
}

function findMatchingLocalMapForFeatured(featuredId: string): LocalMapEntry | null {
  if (state.localMaps.length === 0) return null;
  const keywords: Record<string, string[]> = {
    heck: ['heck_freezes_over', 'heck freezes over', 'heck'],
    bayofpigs: ['bay_of_pigs', 'bay of pigs', 'bayopigs', 'malaboo_bay', 'octo_bay', 'bay'],
    tourofegypt: ['tour_of_egypt', 'tour of egypt', 'egypt'],
    tourneyb: ['official_tournament_map', 'tournament_map', 'tournament'],
    arctic30: ['arctic_circle_30', 'arctic_circle_16', 'arctic_circle', 'arctic circle', 'arctic'],
    survival5: ['winter_survival', 'hard_survival', 'survival'],
    countryswing: ['country_swing', 'country swing'],
    southpacific: ['south_pacific', 'south pacific', 'emerald_island', 'pacific'],
  };
  const keys = keywords[featuredId];
  if (!keys) return null;
  for (const kw of keys) {
    const found = state.localMaps.find(
      (m) => m.name.toLowerCase().includes(kw) || m.filename.toLowerCase().includes(kw)
    );
    if (found) return found;
  }
  return null;
}

function getFeaturedMapPreview(map: MapEntry, priority = true): {
  src: string;
  isLiveHd: boolean;
  isLoading: boolean;
  spawns: { n: number; x: number; y: number }[];
  sha: string;
  localPath: string | null;
} {
  const localMatch = findMatchingLocalMapForFeatured(map.id);
  if (localMatch) {
    const cached = state.hdPreviews[localMatch.path];
    if (cached) {
      return {
        src: cached.dataUrl,
        isLiveHd: true,
        isLoading: false,
        spawns: cached.markers.length > 0 ? cached.markers : map.spawns,
        sha: cached.sha256,
        localPath: localMatch.path,
      };
    }
    ensureHdPreview(localMatch.path, priority);
    return {
      src: map.art,
      isLiveHd: false,
      isLoading: state.hdPreviewLoading.has(localMatch.path),
      spawns: map.spawns,
      sha: map.digest,
      localPath: localMatch.path,
    };
  }
  return { src: map.art, isLiveHd: false, isLoading: false, spawns: map.spawns, sha: map.digest, localPath: null };
}

function wirePreviewFallbackImages(container: ParentNode): void {
  container.querySelectorAll<HTMLImageElement>('img[data-preview-fallback-src]').forEach((img) => {
    if (fallbackWiredImages.has(img)) return;
    fallbackWiredImages.add(img);
    img.addEventListener('error', () => {
      if (img.dataset.fallbackApplied === '1') return;
      img.dataset.fallbackApplied = '1';
      const sha = img.dataset.previewOnlineSha;
      if (sha) state.onlinePreviewFailed.add(sha);
      const fb = img.dataset.previewFallbackSrc;
      if (fb && img.getAttribute('src') !== fb) {
        img.src = fb;
      }
    });
  });
}

function buildCurrentMapPreviewIndex(): MapPreviewLookupIndex {
  return buildMapPreviewLookupIndex(state.localMaps, state.online.catalog?.maps || []);
}

function resolvePreviewForMapName(
  rawMapName: string | null | undefined,
  featuredFallback: MapEntry,
  index: MapPreviewLookupIndex,
  opts: { fullSize?: boolean; warmLocal?: boolean; allowFeaturedFallback?: boolean } = {}
): NamedMapPreviewResult {
  const { fullSize = false, warmLocal = false, allowFeaturedFallback = false } = opts;
  const named = resolveNamedMapPreview({
    rawMapName,
    index,
    hdPreviews: state.hdPreviews,
    mapCardPreviews: state.mapCardPreviews,
    hdPreviewLoading: state.hdPreviewLoading,
    onlinePreviewFailed: state.onlinePreviewFailed,
    lobbyUrl: state.online.lobbyUrl,
    fallbackArt: featuredFallback.art,
    fallbackSpawns: allowFeaturedFallback ? featuredFallback.spawns : [],
    theaterFallbackArt,
    fullSize,
  });
  if (named.localMap) {
    if (warmLocal && !state.hdPreviews[named.localMap.path]) {
      ensureHdPreview(named.localMap.path, true);
      named.isLoading =
        !named.isWeb &&
        !state.hdPreviews[named.localMap.path] &&
        state.hdPreviewLoading.has(named.localMap.path);
    } else if (!warmLocal && !named.isLiveHd && !named.isWeb && !state.mapCardInspected.has(named.localMap.path)) {
      scheduleMapCardInspect(named.localMap.path);
    }
  }
  if (!named.localMap && !named.onlineMap && allowFeaturedFallback) {
    const feat = getFeaturedMapPreview(featuredFallback, warmLocal);
    return {
      src: feat.src,
      fallbackSrc: featuredFallback.art,
      isWeb: false,
      isLiveHd: feat.isLiveHd,
      isLoading: feat.isLoading,
      onlineSha: null,
      onlineMap: null,
      localMap: feat.localPath ? state.localMaps.find((lm) => lm.path === feat.localPath) || null : null,
      spawns: feat.spawns,
      sha: feat.sha,
    };
  }
  return named;
}

function getActiveRoomMapPreview(map: MapEntry): {
  src: string;
  isLiveHd: boolean;
  isLoading: boolean;
  spawns: { n: number; x: number; y: number }[];
  sha: string;
  localPath: string | null;
  localEntry: LocalMapEntry | null;
} {
  const localPath = state.online.room.localMapPath;
  if (localPath) {
    const localEntry = state.localMaps.find((m) => m.path === localPath) || null;
    const cached = state.hdPreviews[localPath];
    if (cached) {
      return {
        src: cached.dataUrl,
        isLiveHd: true,
        isLoading: false,
        spawns: cached.markers.length > 0 ? cached.markers : map.spawns,
        sha: cached.sha256,
        localPath,
        localEntry,
      };
    }
    ensureHdPreview(localPath, true);
    return {
      src: localEntry ? theaterFallbackArt(localEntry.theater) : map.art,
      isLiveHd: false,
      isLoading: state.hdPreviewLoading.has(localPath),
      spawns: map.spawns,
      sha: map.digest,
      localPath,
      localEntry,
    };
  }
  const feat = getFeaturedMapPreview(map, true);
  const localEntry = feat.localPath ? state.localMaps.find((m) => m.path === feat.localPath) || null : null;
  return { ...feat, localEntry };
}

async function refreshLocalCatalogs(): Promise<void> {
  if (!isTauriRuntime()) return;
  state.hdPreviewFailed.clear();
  state.mapCardInspected.clear();
  const [mapsCat, modsCat, replaysCat] = await Promise.all([
    listLocalMaps(state.engine.veraBin, state.engine.ra2Dir, state.engine.customMapsDir).catch(() => null),
    listLocalMods(state.engine.veraBin).catch(() => null),
    listLocalReplays(state.engine.veraBin).catch(() => null),
  ]);
  if (mapsCat) {
    state.localMaps = mapsCat.maps;
    state.localMapsDirs = mapsCat.dirsScanned;
    if (!state.skirmish.mapPath && mapsCat.maps.length > 0) {
      const preferredDefault =
        findMatchingLocalMapForFeatured('heck') ||
        findMatchingLocalMapForFeatured('arctic30') ||
        mapsCat.maps[0];
      setSkirmishMapPath(preferredDefault.path);
    } else if (state.skirmish.mapPath) {
      setSkirmishMapPath(state.skirmish.mapPath);
    }
    // Warm the active Room & Skirmish HD map previews right away
    const roomLocal =
      state.online.room.localMapPath || findMatchingLocalMapForFeatured(state.activeRoom.mapId)?.path || null;
    if (roomLocal) ensureHdPreview(roomLocal, true);
    if (state.skirmish.mapPath) ensureHdPreview(state.skirmish.mapPath, false);
    refreshCachedHdMapPaths(true);
  }
  if (modsCat) {
    state.localMods = modsCat;
  }
  if (replaysCat) {
    state.localReplays = replaysCat.replays;
  }
  renderAll();
}

let activeEngineProbeSeq = 0;
let activeEngineProbePromise: Promise<void> | null = null;
let lastVersionProbedBin: string | null = null;

async function ensureQuickMatchProbeReady(): Promise<void> {
  if (state.engine.liveProbeJson || !state.engine.veraBin || !isTauriRuntime() || state.user.activeMod) {
    return;
  }
  while (
    !state.engine.liveProbeJson &&
    state.engine.probing &&
    activeEngineProbePromise &&
    !state.user.activeMod
  ) {
    await activeEngineProbePromise;
  }
  if (state.engine.liveProbeJson || !state.engine.veraBin || !isTauriRuntime() || state.user.activeMod) {
    return;
  }
  const seq = activeEngineProbeSeq;
  const probeBin = state.engine.veraBin;
  const probeLang = state.lang;
  try {
    const probe = await runVeraProbe(probeBin, state.engine.ra2Dir, null, null, probeLang);
    if (seq === activeEngineProbeSeq && !state.user.activeMod && state.engine.veraBin === probeBin) {
      state.engine.liveProbeJson = probe;
      if (typeof probe.version === 'string' && !state.engine.versionStr) {
        state.engine.versionStr = probe.version;
      }
    }
  } catch {
    // Fall back gracefully if the engine binary cannot be probed right now.
  }
}

async function refreshEngineProbe(silent = false): Promise<void> {
  if (!state.engine.veraBin || !isTauriRuntime()) {
    activeEngineProbeSeq += 1;
    activeEngineProbePromise = null;
    const wasProbing = state.engine.probing;
    state.engine.probing = false;
    lastVersionProbedBin = null;
    if (wasProbing) {
      renderAll();
    }
    if (!silent) {
      showToast(
        L(
          'Configure your vera20k binary in Settings to run a live --probe',
          '请先在“设置”中指定 vera20k 可执行文件以运行实时 --probe',
          'Bitte zuerst die vera20k-Programmdatei in den Einstellungen angeben, um --probe auszuführen'
        ,
          'กรุณาระบุไฟล์ vera20k ในตั้งค่าเพื่อรัน --probe สด',
          'Hãy chọn tệp vera20k trong Cài đặt để chạy --probe trực tiếp'
        ),
        'warning'
      );
    }
    return;
  }
  const seq = ++activeEngineProbeSeq;
  const probeBin = state.engine.veraBin;
  const probeLang = state.lang;
  const run = (async () => {
    const binChanged = lastVersionProbedBin !== null && lastVersionProbedBin !== probeBin;
  if (binChanged) {
    state.engine.versionStr = null;
  }
  state.engine.probing = true;
  renderAll();
  try {
    if (!silent || !state.engine.versionStr || binChanged) {
      const ver = await queryVeraVersion(probeBin).catch(() => null);
      if (seq !== activeEngineProbeSeq) return;
      if (ver && typeof ver.version === 'string') {
        state.engine.versionStr = ver.version;
        lastVersionProbedBin = probeBin;
      }
    } else if (lastVersionProbedBin === null) {
      lastVersionProbedBin = probeBin;
    }
    const probe = await runVeraProbe(
      probeBin,
      state.engine.ra2Dir,
      state.user.activeMod,
      null,
      probeLang
    );
    if (seq !== activeEngineProbeSeq) return;
    state.engine.liveProbeJson = probe;
    if (typeof probe.version === 'string') {
      state.engine.versionStr = probe.version;
      lastVersionProbedBin = probeBin;
    }
    // Sync campaign selection to real probed campaign groups while preserving valid grouped selections
    const camps = getProbeCampaigns();
    const groups = buildCampaignUiGroups(camps, {
      alliedTag: tr().campaign.alliedTag,
      sovietTag: tr().campaign.sovietTag,
      lang: state.lang,
    });
    if (groups.length > 0) {
      const matchedGroup =
        groups.find((g) => g.id === state.campaign.selectedCampaignId) ||
        groups.find((g) =>
          g.missions.some(
            (m) =>
              m.sourceCampaignId === state.campaign.selectedCampaignId ||
              m.scenario === state.campaign.selectedScenario
          )
        );
      if (!matchedGroup) {
        state.campaign.selectedCampaignId = groups[0].id;
        state.campaign.selectedScenario = groups[0].missions[0]?.scenario || 'ALL01UMD.MAP';
        state.campaign.search = '';
      } else {
        state.campaign.selectedCampaignId = matchedGroup.id;
        if (!matchedGroup.missions.some((m) => m.scenario === state.campaign.selectedScenario)) {
          state.campaign.selectedScenario = matchedGroup.missions[0]?.scenario || 'ALL01UMD.MAP';
        }
      }
    }
    if (!silent) {
      showToast(
        L(
          'Live vera20k --probe completed',
          'vera20k --probe 实时校验完成',
          'Live vera20k --probe abgeschlossen'
        ,
          'ตรวจสอบ vera20k --probe เสร็จสมบูรณ์',
          'Hoàn tất kiểm tra vera20k --probe'
        ),
        'success'
      );
    }
  } catch (err) {
    if (seq === activeEngineProbeSeq && !silent) showToast(String(err), 'warning');
  } finally {
    if (seq === activeEngineProbeSeq) {
      activeEngineProbePromise = null;
      state.engine.probing = false;
      renderAll();
    }
  }
  })();
  activeEngineProbePromise = run;
  return run;
}

function buildAchievementEvalContext(): AchievementEvalContext {
  const live = isLiveOnline();
  const connected = state.online.connected;
  const isGuestLive = live && connected && state.user.isGuest;
  const prof = live && connected && !isGuestLive ? state.online.myProfile : null;
  const selfLadder =
    live && connected && !isGuestLive && state.online.nickname
      ? lookupLadderEntry(state.online.nickname)
      : null;

  const onlineWins = live
    ? connected && !isGuestLive
      ? prof?.wins ?? selfLadder?.wins ?? 0
      : 0
    : state.user.wins;
  const onlineOs = live
    ? connected && !isGuestLive
      ? prof?.os ?? (selfLadder && (selfLadder.os > 0 || selfLadder.rank > 0) ? selfLadder.os : null)
      : null
    : state.user.os;

  const onlineAccountKey =
    live && connected && !isGuestLive && state.online.nickname
      ? `${state.online.lobbyUrl}::${state.online.nickname.toLowerCase()}`
      : null;

  return {
    campaignMedals: state.campaign.medals,
    favoriteMapCount: state.favoriteMaps.length,
    rmgHistoryCount: state.rmgHistory.length,
    onlineWins,
    onlineOs,
    onlineAccountKey,
    allowPersistOnline: Boolean(onlineAccountKey && (prof || selfLadder)),
  };
}

function getEvaluatedAchievements(): {
  items: EvaluatedAchievement[];
  summary: AchievementSummary;
} {
  const ctx = buildAchievementEvalContext();
  const items = evaluateAchievements(state.achievements.record, ctx);
  const summary = summarizeAchievements(items, state.achievements.record, state.campaign.medals);
  return { items, summary };
}

function notifyUnlockedAchievements(newlyUnlocked: readonly EvaluatedAchievement[]): void {
  if (newlyUnlocked.length === 0) return;
  if (newlyUnlocked.length === 1) {
    const b = newlyUnlocked[0];
    showToast(
      `★ ${L('Badge Unlocked', '解锁成就徽章', 'Abzeichen freigeschaltet', 'ปลดล็อกเหรียญตรา', 'Mở khóa Huy hiệu')}: ${achievementName(b.def, state.lang)}`,
      'success'
    );
    return;
  }
  const names = newlyUnlocked
    .slice(0, 2)
    .map((b) => achievementName(b.def, state.lang))
    .join(', ');
  const extra = newlyUnlocked.length > 2 ? ` +${newlyUnlocked.length - 2}` : '';
  showToast(
    `★ ${L(
      `${newlyUnlocked.length} Badges Unlocked`,
      `解锁 ${newlyUnlocked.length} 枚徽章`,
      `${newlyUnlocked.length} Abzeichen freigeschaltet`,
      `ปลดล็อก ${newlyUnlocked.length} เหรียญตรา`,
      `Mở khóa ${newlyUnlocked.length} Huy hiệu`
    )}: ${names}${extra}`,
    'success'
  );
}

function syncAchievementsNow(opts: { notify?: boolean } = {}): EvaluatedAchievement[] {
  const ctx = buildAchievementEvalContext();
  const res = syncAchievementUnlocks(state.achievements.record, ctx);
  if (res.changed) {
    state.achievements.record = res.record;
  }
  if (opts.notify && res.newlyUnlocked.length > 0) {
    notifyUnlockedAchievements(res.newlyUnlocked);
  }
  return res.newlyUnlocked;
}

function getPostMatchContext(): PostMatchContext {
  return {
    get lang() {
      return state.lang;
    },
    isTauri: isTauriRuntime(),
    veraBin: state.engine.veraBin,
    veraDataDir: state.engine.veraDataDir,
    versionStr: state.engine.versionStr,
    probeJson: state.engine.liveProbeJson,
    openModal,
    closeModal,
    showToast,
    onWatchReplay: (replayPath: string) => {
      void triggerRealReplayLaunch(replayPath);
    },
    onRematch: (meta: LastLaunchMeta) => {
      if (meta.mode === 'campaign' && meta.campaignScenario) {
        void triggerRealCampaignLaunch(
          meta.campaignScenario,
          meta.campaignDifficulty ?? state.campaign.difficulty,
          meta.mapName
        );
      } else {
        void triggerRealSkirmishLaunch();
      }
    },
    onOpenFolder: async (path: string, createDir = false) => {
      try {
        await openInFileManager(path, createDir);
      } catch (err) {
        showToast(String(err), 'warning');
      }
    },
    onExportDiagZip: async (ev: EngineExitEvent) => {
      const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
      const destPath = await pickSaveDiagZipDialog(`vera20k-diag-${stamp}.zip`).catch(() => null);
      if (destPath === null) return null;
      return exportDiagnosticsZip({
        pid: ev.pid,
        veraBin: state.engine.veraBin,
        runDir: ev.runDir,
        destPath,
        exitSummary: ev,
        probeSummary: state.engine.liveProbeJson
          ? {
              version: state.engine.liveProbeJson.version,
              rules_digest: state.engine.liveProbeJson.rules_digest,
              build_identity: state.engine.liveProbeJson.build_identity,
            }
          : null,
      });
    },
    onOpenBadges: (badgeId?: string) => {
      if (badgeId) state.achievements.selectedId = badgeId;
      setTopSection('library', 'badges');
    },
  };
}

function handleEngineExit(ev: EngineExitEvent): void {
  state.engine.running = null;
  state.engine.handoffPhase = null;
  state.engine.lastExit = ev;
  const launchMeta = state.engine.lastLaunchMeta;
  syncEarthBackdropState();
  syncMenuMusicState();
  const eu = tr().engineUi;
  const completed = [0, 10, 11, 12, 13].includes(ev.exitCode) && ev.result !== 'failed';
  let newlyUnlockedBadges: EvaluatedAchievement[] = [];
  if (ev.result === 'cancelled') {
    showToast(L('VERA20k stopped', '已停止 VERA20k 进程', 'VERA20k beendet', 'หยุดโปรเซส VERA20k แล้ว', 'Đã dừng VERA20k'), 'info');
  } else if (completed) {
    const labelMap: Record<string, string> = {
      won: eu.resultWon,
      lost: eu.resultLost,
      draw: eu.resultDraw,
      quit: eu.resultQuit,
    };
    const resLabel = labelMap[ev.result] || ev.result;
    const dur = ev.durationSeconds > 0 ? ` · ${Math.round(ev.durationSeconds)}s` : '';
    if (
      ev.mode === 'campaign' &&
      ev.result === 'won' &&
      launchMeta?.mode === 'campaign' &&
      launchMeta.campaignScenario
    ) {
      state.campaign.medals = saveCampaignMedal(
        state.campaign.medals,
        launchMeta.campaignScenario,
        launchMeta.campaignDifficulty ?? state.campaign.difficulty
      );
      state.achievements.record = recordCampaignVictory(state.achievements.record, {
        durationSeconds: ev.durationSeconds,
      });
      saveAchievementRecord(state.achievements.record);
      newlyUnlockedBadges = syncAchievementsNow({ notify: false });
    } else if (ev.mode === 'skirmish' && ev.result === 'won') {
      state.achievements.record = recordSkirmishVictory(state.achievements.record, {
        mapPath: launchMeta?.mapPath,
        mapName: launchMeta?.mapName || ev.label,
        durationSeconds: ev.durationSeconds,
        enemyAiCount: launchMeta?.enemyAiCount,
        enemyBrutalCount: launchMeta?.enemyBrutalCount,
        superweapons: launchMeta?.superweapons,
      });
      saveAchievementRecord(state.achievements.record);
      newlyUnlockedBadges = syncAchievementsNow({ notify: false });
    } else if (ev.mode === 'online' && ev.result === 'won') {
      const nextRec = recordOnlineVictory(state.achievements.record, {
        durationSeconds: ev.durationSeconds,
      });
      if (nextRec !== state.achievements.record) {
        state.achievements.record = nextRec;
        saveAchievementRecord(state.achievements.record);
        newlyUnlockedBadges = syncAchievementsNow({ notify: false });
      }
    }
    showToast(`${ev.label} — ${resLabel}${dur}`, ev.result === 'won' ? 'success' : 'info');
    if (newlyUnlockedBadges.length > 0) {
      notifyUnlockedAchievements(newlyUnlockedBadges);
    }
  } else {
    showToast(`${eu.resultFailed}: ${ev.reason || `exit ${ev.exitCode}`}`, 'warning');
    openEnhancedExitDiagModal(ev, getPostMatchContext());
  }
  renderAll();
  const isOnlinePlayerExit = ev.mode === 'online' && !ev.watch;
  if (isOnlinePlayerExit) {
    const hadActiveMatch = Boolean(state.online.room.activeMatchId);
    state.online.room.activeMatchId = null;
    if (hadActiveMatch) {
      const cleanlyFinished =
        ev.result === 'won' ||
        ev.result === 'lost' ||
        ev.result === 'draw' ||
        (ev.result === 'quit' && ev.exitCode === 0);
      const qmFinishedOrDisconnected =
        state.online.room.inRoom &&
        state.online.room.isQuickMatch &&
        (cleanlyFinished || ev.result === 'disconnected');
      const prevResumable = state.online.resumableMatch;
      if (cleanlyFinished) {
        state.online.resumableMatch = null;
      } else if (state.online.resumableMatch) {
        showToast(
          L(
            'Match exited abnormally — click "Reconnect to Match" to resume',
            '对局意外中断 — 可点击「重连对局」恢复比赛',
            'Match unerwartet beendet — klicke „Wiederverbinden“, um fortzusetzen'
          ,
            'แมตช์หลุดผิดปกติ — คลิก "เชื่อมต่อกลับเข้าแมตช์" เพื่อเล่นต่อ',
            'Trận đấu thoát bất thường — nhấn "Kết nối lại trận" để tiếp tục'
          ),
          'warning'
        );
      }
      // Quick Match rooms never reopen after a match; exit cleanly back to the public lobby.
      // A successful `join Lob_41_2` proves the lobby already cleared `session.match_id` (so
      // clear any stale Reconnect banner); a `409 match_active` proves the match is still live
      // on the server, so restore the Reconnect banner cleanly.
      if (qmFinishedOrDisconnected) {
        clearLiveRoomState();
        renderAll();
        if (state.online.connected) {
          void sendLobbyCommand('join', { channel: 'Lob_41_2', key: '' })
            .then((r) => {
              state.online.resumableMatch = null;
              applyLobbyEvents(r);
              renderAll();
            })
            .catch((err) => {
              const msg = String(err || '');
              if (msg.toLowerCase().includes('match_active')) {
                if (prevResumable) {
                  state.online.resumableMatch = prevResumable;
                  renderAll();
                }
                showToast(
                  L(
                    'Match is still active on the lobby — click "Reconnect to Match" to rejoin',
                    '大厅中对局仍在进行 — 请点击「重连对局」返回比赛',
                    'Match ist in der Lobby noch aktiv — klicke „Wiederverbinden“',
                    'แมตช์ยังดำเนินอยู่บนล็อบบี้ — คลิก "เชื่อมต่อกลับเข้าแมตช์" เพื่อกลับเข้าสู่เกม',
                    'Trận đấu vẫn đang diễn ra trên sảnh — nhấn "Kết nối lại trận" để vào lại'
                  ),
                  'warning'
                );
              }
            });
        }
      }
    }
    if (state.online.connected) {
      if (!state.user.isGuest) {
        state.online.myProfileLoadedFor = null;
        if (state.subTab === 'profile' || state.subTab === 'badges') {
          void ensureMyProfileLoaded(true);
        }
      }
      void refreshLobbySnapshot()
        .then((snap) => applyLobbySnapshot(snap))
        .catch(() => {});
    }
  }
  state.engine.lastLaunchMeta = null;
  void listLocalReplays(state.engine.veraBin)
    .then((cat) => {
      if (cat) {
        state.localReplays = cat.replays;
        renderAll();
      }
      if (
        completed &&
        ev.result !== 'cancelled' &&
        (ev.mode === 'skirmish' || ev.mode === 'campaign') &&
        !state.engine.running &&
        document.getElementById('modal-root')?.classList.contains('hidden')
      ) {
        const cutoff = (launchMeta?.startedEpochMs ?? Date.now() - 60000) - 2000;
        const latestReplay =
          state.localReplays.find((r) => r.playable && r.modifiedEpochMs >= cutoff) || null;
        openPostMatchModal(ev, launchMeta, latestReplay, getPostMatchContext(), newlyUnlockedBadges);
      }
    })
    .catch(() => {});
}

function recordRmgHistory(entry: RmgHistoryEntry): void {
  state.rmgHistory = [
    entry,
    ...state.rmgHistory.filter((h) => h.code !== entry.code),
  ].slice(0, RMG_HISTORY_MAX);
  state.achievements.record = recordLauncherAchievementAction(
    state.achievements.record,
    'rmg_generated'
  );
  saveAchievementRecord(state.achievements.record);
  syncAchievementsNow({ notify: true });
}

function openRandomMapModal(
  initialShareCode = '',
  target: 'skirmish' | 'room' = 'skirmish'
): void {
  const eu = tr().engineUi;
  let modeTab: 'basic' | 'advanced' | 'history' | 'code' = initialShareCode ? 'code' : 'basic';
  let seed = Math.floor(Math.random() * 65535);
  let players = 4;
  let size = 2;
  let mapType = 1;
  let theater = 0;
  let time = 1;
  let resources = 1;
  let fairStarts = true;
  let useAdvanced = false;
  let advanced: RmgAdvancedValues = { ...DEFAULT_RMG_ADVANCED };
  let activePresetId: string | null = null;
  let shareCode = initialShareCode;
  let bookmarkOnGenerate = true;
  let generating = false;

  const applyGeneratedPath = async (outputPath: string, resCode: string, resSha: string) => {
    await refreshLocalCatalogs();
    if (target === 'room' && hasActiveRoom()) {
      state.online.room.localMapPath = outputPath;
      state.online.room.officialMapFileName = null;
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
      state.online.room.randomMapMeta = null;
      state.online.room.stagingDigest = '';
      state.activeRoom.revision++;
      ensureHdPreview(outputPath, true);
      if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
        void publishHostOptions(true);
      }
      openActiveRoom();
    } else {
      setSkirmishMapPath(outputPath);
      setTopSection('skirmish', 'skirmish');
    }
    showToast(
      `${L('Generated map', '已生成随机地图', 'Karte generiert', 'สร้างแผนที่สุ่มแล้ว', 'Đã tạo bản đồ ngẫu nhiên')}: ${resCode} (${resSha.slice(0, 10)}…)`,
      'success'
    );
  };

  const renderModal = () => {
    const historyItems = state.rmgHistory;
    const terrainFields = RMG_ADVANCED_FIELDS.filter((f) => f.group === 'terrain');
    const objectFields = RMG_ADVANCED_FIELDS.filter((f) => f.group === 'objects');
    const tabBtn = (id: string, tab: typeof modeTab, label: string, activeDot = false) =>
      `<button id="${id}" type="button" class="relative px-3 py-1.5 rounded-[2px] text-[11px] font-bold uppercase tracking-wider cursor-pointer transition-colors ${modeTab === tab ? 'bg-[#173966]/90 text-white' : 'text-[#82aad4] hover:text-white'}">${esc(label)}${activeDot ? `<span data-rm-adv-dot class="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-[#62c2ff] pointer-events-none"></span>` : ''}</button>`;

    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,640px)] max-h-[88vh] flex flex-col overflow-hidden">
        <div class="shrink-0 px-5 py-3 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-2">
          <div class="flex items-center gap-2 min-w-0">
            <h2 class="font-bold text-sm uppercase tracking-wider text-white truncate">${esc(eu.randomMapTitle)}</h2>
            ${target === 'room' ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#0d2747] text-[#8bc6ff] shrink-0">${esc(L('FOR ACTIVE ROOM', '应用到当前房间', 'FÜR AKTIVEN RAUM', 'ใช้กับห้องปัจจุบัน', 'CHO PHÒNG HIỆN TẠI'))}</span>` : ''}
          </div>
          <button id="rm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <div class="shrink-0 px-5 pt-2.5 pb-2 border-b border-[#52a0f2]/20 bg-[#051021]/65 flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-1">
            ${tabBtn('rm-tab-opt', 'basic', L('Basic', '基础', 'Basis', 'พื้นฐาน', 'Cơ bản'))}
            ${tabBtn('rm-tab-adv', 'advanced', L('Advanced', '高级', 'Erweitert', 'ขั้นสูง', 'Nâng cao'), useAdvanced)}
            ${tabBtn('rm-tab-hist', 'history', L(`History (${historyItems.length})`, `历史 (${historyItems.length})`, `Verlauf (${historyItems.length})`, `ประวัติ (${historyItems.length})`, `Lịch sử (${historyItems.length})`))}
            ${tabBtn('rm-tab-code', 'code', eu.tabShareCode)}
          </div>
          ${
            modeTab === 'basic' || modeTab === 'advanced'
              ? `<button id="rm-reset-btn" type="button" class="ghost-action h-6 px-2 text-[11px] text-[#8ab4de] hover:text-white cursor-pointer">${esc(L('Reset', '重置默认', 'Zurücksetzen', 'รีเซ็ต', 'Đặt lại'))}</button>`
              : ''
          }
        </div>
        <div class="p-5 space-y-3.5 text-xs overflow-y-auto min-h-0">
          ${
            modeTab === 'basic' || modeTab === 'advanced'
              ? `
            <div class="flex flex-wrap items-center gap-1.5 pb-2 border-b border-[#52a0f2]/18">
              <span class="text-[10px] font-bold uppercase tracking-wider text-[#6f96be] mr-1">${esc(L('Presets', '预设', 'Vorlagen', 'ชุดตั้งค่า', 'Mẫu sẵn'))}</span>
              ${RMG_PRESETS.map(
                (p) =>
                  `<button type="button" data-rm-preset="${p.id}" class="h-6 px-2.5 rounded-[2px] text-[11px] font-medium cursor-pointer transition-colors ${activePresetId === p.id ? 'btn-cobalt text-white' : 'btn-steel text-[#b8daf8]'}">${esc(L(p.labelEn, p.labelZh, p.labelDe, p.labelTh, p.labelVi))}</button>`
              ).join('')}
            </div>`
              : ''
          }
          ${
            modeTab === 'basic'
              ? `
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(eu.seedLabel)}</span>
                <div class="flex gap-1.5">
                  <input id="rm-seed" type="number" min="0" max="65535" value="${seed}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono" />
                  <button id="rm-dice" type="button" class="btn-steel h-8 px-2.5 rounded-[2px] cursor-pointer" title="${esc(L('Randomize seed', '随机种子', 'Zufälliger Seed', 'สุ่มค่า Seed', 'Ngẫu nhiên hạt giống'))}">🎲</button>
                </div>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(eu.playersLabel)}</span>
                <select id="rm-players" class="sc-input w-full h-8 px-2 rounded-[2px] font-mono">
                  ${RMG_PLAYER_OPTIONS.map((n) => `<option value="${n}" ${players === n ? 'selected' : ''}>${n}P</option>`).join('')}
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(eu.sizeLabel)}</span>
                <select id="rm-size" class="sc-input w-full h-8 px-2 rounded-[2px]">
                  ${RMG_SIZES.map((s) => `<option value="${s.value}" ${size === s.value ? 'selected' : ''}>${esc(L(s.labelEn, s.labelZh, s.labelDe, s.labelTh, s.labelVi))}</option>`).join('')}
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(eu.mapTypeLabel)}</span>
                <select id="rm-type" class="sc-input w-full h-8 px-2 rounded-[2px]">
                  <option value="0" ${mapType === 0 ? 'selected' : ''}>${esc(L('Archipelago', '群岛 (Archipelago)', 'Archipel', 'หมู่เกาะ', 'Quần đảo'))}</option>
                  <option value="1" ${mapType === 1 ? 'selected' : ''}>${esc(L('Continent', '大陆 (Continent)', 'Kontinent', 'ทวีปใหญ่', 'Lục địa'))}</option>
                  <option value="2" ${mapType === 2 ? 'selected' : ''}>${esc(L('Team Continents', '阵营大陆 (Team Continents)', 'Team-Kontinente', 'ทวีปแยกตามทีม', 'Lục địa theo đội'))}</option>
                  <option value="3" ${mapType === 3 ? 'selected' : ''}>${esc(L('Inland', '内陆 (Inland)', 'Binnenland', 'แผ่นดินตอนใน', 'Nội địa'))}</option>
                  <option value="4" ${mapType === 4 ? 'selected' : ''}>${esc(L('Mountainous', '山地 (Mountainous)', 'Gebirgig', 'เทือกเขา', 'Đồi núi'))}</option>
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(eu.theaterLabel)}</span>
                <select id="rm-theater" class="sc-input w-full h-8 px-2 rounded-[2px]">
                  <option value="0" ${theater === 0 ? 'selected' : ''}>${esc(tr().theaters.Temperate)}</option>
                  <option value="1" ${theater === 1 ? 'selected' : ''}>${esc(tr().theaters.Snow)}</option>
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(L('Time of Day', '时间段 (Time of Day)', 'Tageszeit', 'ช่วงเวลาของวัน', 'Thời gian trong ngày'))}</span>
                <select id="rm-time" class="sc-input w-full h-8 px-2 rounded-[2px]">
                  ${RMG_TIMES.map((tm) => `<option value="${tm.value}" ${time === tm.value ? 'selected' : ''}>${esc(L(tm.labelEn, tm.labelZh, tm.labelDe, tm.labelTh, tm.labelVi))}</option>`).join('')}
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-[#94bce6]">${esc(L('Resources', '资源丰富度 (Resources)', 'Ressourcen', 'ทรัพยากรแร่', 'Tài nguyên'))}</span>
                <select id="rm-resources" class="sc-input w-full h-8 px-2 rounded-[2px]">
                  ${RMG_RESOURCES.map((rs) => `<option value="${rs.value}" ${resources === rs.value ? 'selected' : ''}>${esc(L(rs.labelEn, rs.labelZh, rs.labelDe, rs.labelTh, rs.labelVi))}</option>`).join('')}
                </select>
              </label>
              <label class="flex items-center gap-2 pt-5 cursor-pointer text-[#d4ebff]">
                <input id="rm-fair" type="checkbox" ${fairStarts ? 'checked' : ''} class="accent-[#3698ff]" />
                <span>${esc(eu.fairStartsLabel)}</span>
              </label>
            </div>
          `
              : modeTab === 'advanced'
                ? `
            <div class="space-y-3">
              <label class="flex items-center justify-between gap-2 pb-2 border-b border-[#52a0f2]/18 cursor-pointer text-[#d4ebff]">
                <span>${esc(L('Apply custom terrain & object sliders', '启用自定义地形与物体滑块', 'Eigene Gelände- & Objektregler anwenden', 'ปรับแต่งแถบเลื่อนภูมิประเทศและวัตถุเอง', 'Áp dụng thanh trượt địa hình & vật thể tùy chỉnh'))}</span>
                <input id="rm-use-adv" type="checkbox" ${useAdvanced ? 'checked' : ''} class="accent-[#3698ff]" />
              </label>
              <div class="space-y-1.5">
                <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('Terrain & Resources', '地形参数', 'Gelände & Ressourcen', 'ภูมิประเทศ & ทรัพยากร', 'Địa hình & Tài nguyên'))}</div>
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2">
                  ${terrainFields
                    .map(
                      (f) => `
                    <label class="block space-y-0.5">
                      <div class="flex items-center justify-between text-[11px]">
                        <span class="text-[#b8d8f6]">${esc(L(f.labelEn, f.labelZh, f.labelDe, f.labelTh, f.labelVi))}</span>
                        <span data-rm-adv-val="${f.key}" class="font-mono text-[#7ec6ff]">${advanced[f.key]}%</span>
                      </div>
                      <input type="range" data-rm-adv="${f.key}" min="${f.min}" max="${f.max}" value="${advanced[f.key]}" class="w-full accent-[#3aa0ff] cursor-pointer" />
                    </label>
                  `
                    )
                    .join('')}
                </div>
              </div>
              <div class="space-y-1.5 pt-2 border-t border-[#52a0f2]/18">
                <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('VERA Map Objects', 'VERA 扩展物体', 'VERA-Kartenobjekte', 'วัตถุเสริมบนแผนที่ VERA', 'Vật thể bản đồ VERA'))}</div>
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2">
                  ${objectFields
                    .map(
                      (f) => `
                    <label class="block space-y-0.5">
                      <div class="flex items-center justify-between text-[11px]">
                        <span class="text-[#b8d8f6]">${esc(L(f.labelEn, f.labelZh, f.labelDe, f.labelTh, f.labelVi))}</span>
                        <span data-rm-adv-val="${f.key}" class="font-mono text-[#7ec6ff]">${advanced[f.key]}%</span>
                      </div>
                      <input type="range" data-rm-adv="${f.key}" min="${f.min}" max="${f.max}" value="${advanced[f.key]}" class="w-full accent-[#3aa0ff] cursor-pointer" />
                    </label>
                  `
                    )
                    .join('')}
                </div>
              </div>
            </div>
          `
                : modeTab === 'history'
                  ? `
            <div class="space-y-2">
              ${
                historyItems.length === 0
                  ? `<div class="py-10 text-center text-[#7ca4cc]">${esc(L('No random maps generated yet. Your last 12 generated maps appear here.', '尚未生成过随机地图。生成后的最近 12 张地图会自动保存在这里。', 'Noch keine Zufallskarten generiert. Die letzten 12 generierten Karten erscheinen hier.', 'ยังไม่มีประวัติการสร้างแผนที่สุ่ม แผนที่ล่าสุด 12 รายการจะแสดงที่นี่', 'Chưa tạo bản đồ ngẫu nhiên nào. 12 bản đồ tạo gần nhất sẽ xuất hiện tại đây.'))}</div>`
                  : historyItems
                      .map(
                        (h, idx) => `
                      <div class="recessed-panel rounded-[3px] px-3 py-2 flex items-center justify-between gap-2">
                        <div class="min-w-0">
                          <div class="font-semibold text-white truncate">${esc(h.label)}</div>
                          <div class="text-[11px] font-mono text-[#7ca4cc] truncate">${esc(h.code)}</div>
                        </div>
                        <div class="flex items-center gap-1.5 shrink-0">
                          <button type="button" data-rm-hist-restore="${idx}" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Restore', '载入参数', 'Laden', 'โหลดค่า', 'Khôi phục'))}</button>
                          <button type="button" data-rm-hist-copy="${esc(h.code)}" class="btn-steel h-7 px-2 rounded-[2px] text-[11px] cursor-pointer" title="${esc(L('Copy VR1 code', '复制 VR1 码', 'VR1-Code kopieren', 'คัดลอกรหัส VR1', 'Sao chép mã VR1'))}">📋</button>
                          ${h.mapPath ? `<button type="button" data-rm-hist-use="${idx}" class="btn-cobalt h-7 px-2.5 rounded-[2px] text-[11px] font-semibold cursor-pointer">${esc(L('Use', '使用', 'Nutzen', 'ใช้', 'Dùng'))}</button>` : ''}
                        </div>
                      </div>
                    `
                      )
                      .join('')
              }
            </div>
          `
                  : `
            <label class="block space-y-1.5">
              <div class="flex items-center justify-between gap-2">
                <span class="text-[#94bce6]">${esc(tr().modals.shareCode)}</span>
                <button id="rm-copy-seed-link" type="button" class="btn-steel h-6 px-2.5 rounded-[2px] text-[11px] font-semibold cursor-pointer">${esc(
                  L('Copy Discord Seed Link', '复制 Discord 种子链接', 'Discord-Seed-Link kopieren', 'คัดลอกลิงก์ซี้ดสำหรับ Discord', 'Sao chép liên kết seed Discord')
                )}</button>
              </div>
              <input id="rm-code" value="${esc(shareCode)}" placeholder="VR1-..." class="sc-input w-full h-9 px-3 rounded-[2px] font-mono text-xs" />
            </label>
          `
          }
          <div class="flex items-center justify-between gap-2 pt-2.5 border-t border-[#52a0f2]/25">
            <label class="flex items-center gap-1.5 text-[#b4d6f8] cursor-pointer">
              <input id="rm-bookmark" type="checkbox" ${bookmarkOnGenerate ? 'checked' : ''} class="accent-[#3698ff]" />
              <span>${esc(L('Bookmark VR1 seed', '收藏 VR1 种子到地图库', 'VR1-Seed merken', 'บันทึกซี้ด VR1', 'Lưu mã seed VR1'))}</span>
            </label>
            <div class="flex gap-2">
              <button id="rm-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.cancel)}</button>
              <button id="rm-run" ${generating ? 'disabled' : ''} class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer ${generating ? 'opacity-60' : ''}">
                ${esc(generating ? eu.generatingBtn : eu.generateActionBtn)}
              </button>
            </div>
          </div>
        </div>
      </div>
    `);

    const playersSel = root.querySelector<HTMLSelectElement>('#rm-players');
    if (playersSel) playersSel.value = String(players);
    const sizeSel = root.querySelector<HTMLSelectElement>('#rm-size');
    if (sizeSel) sizeSel.value = String(size);
    const typeSel = root.querySelector<HTMLSelectElement>('#rm-type');
    if (typeSel) typeSel.value = String(mapType);
    const theaterSel = root.querySelector<HTMLSelectElement>('#rm-theater');
    if (theaterSel) theaterSel.value = String(theater);
    const timeSel = root.querySelector<HTMLSelectElement>('#rm-time');
    if (timeSel) timeSel.value = String(time);
    const resSel = root.querySelector<HTMLSelectElement>('#rm-resources');
    if (resSel) resSel.value = String(resources);

    root.querySelector('#rm-close')?.addEventListener('click', closeModal);
    root.querySelector('#rm-cancel')?.addEventListener('click', closeModal);
    root.querySelector('#rm-tab-opt')?.addEventListener('click', () => {
      modeTab = 'basic';
      renderModal();
    });
    root.querySelector('#rm-tab-adv')?.addEventListener('click', () => {
      modeTab = 'advanced';
      renderModal();
    });
    root.querySelector('#rm-tab-hist')?.addEventListener('click', () => {
      modeTab = 'history';
      renderModal();
    });
    root.querySelector('#rm-tab-code')?.addEventListener('click', () => {
      modeTab = 'code';
      renderModal();
    });
    root.querySelector('#rm-reset-btn')?.addEventListener('click', () => {
      players = 4;
      size = 2;
      mapType = 1;
      theater = 0;
      time = 1;
      resources = 1;
      fairStarts = true;
      useAdvanced = false;
      advanced = { ...DEFAULT_RMG_ADVANCED };
      activePresetId = null;
      renderModal();
    });
    root.querySelectorAll<HTMLButtonElement>('[data-rm-preset]').forEach((btn) => {
      btn.onclick = () => {
        const preset = RMG_PRESETS.find((p) => p.id === btn.dataset.rmPreset);
        if (!preset) return;
        activePresetId = preset.id;
        players = preset.players;
        mapType = preset.mapType;
        size = preset.size;
        resources = preset.resources;
        if (preset.theater !== null) theater = preset.theater;
        fairStarts = preset.fairStarts;
        advanced = { ...preset.advanced };
        useAdvanced = true;
        renderModal();
      };
    });
    root.querySelector('#rm-copy-seed-link')?.addEventListener('click', async () => {
      const inp = root.querySelector<HTMLInputElement>('#rm-code');
      const code = (inp?.value || shareCode).trim().toUpperCase();
      if (code.length < 5 || code.length > 64 || !/^VR1-[A-Z0-9-]+$/i.test(code)) {
        showToast(
          L(
            'Enter a valid VR1-… share code first',
            '请先输入有效的 VR1-… 种子码',
            'Bitte zuerst einen gültigen VR1-…-Freigabecode eingeben'
          ,
            'กรุณากรอกรหัสแชร์ VR1-… ที่ถูกต้องก่อน',
            'Hãy nhập mã chia sẻ VR1-… hợp lệ trước'
          ),
          'warning'
        );
        return;
      }
      const txt = buildDiscordSeedInviteText({ label: code, shareCode: code, lang: state.lang });
      const ok = await copyTextToClipboard(txt);
      showToast(
        ok
          ? L(
              'Copied Discord map seed invite link ✓',
              '已复制 Discord 地图种子邀请链接 ✓',
              'Discord-Karten-Seed-Link kopiert ✓'
            ,
              'คัดลอกลิงก์ซี้ดแผนที่สำหรับ Discord แล้ว ✓',
              'Đã sao chép liên kết mời seed bản đồ Discord ✓'
            )
          : L('Failed to copy to clipboard', '复制失败', 'Kopieren in die Zwischenablage fehlgeschlagen', 'คัดลอกไปยังคลิปบอร์ดไม่สำเร็จ', 'Không thể sao chép vào bộ nhớ tạm'),
        ok ? 'success' : 'warning'
      );
    });
    root.querySelector('#rm-dice')?.addEventListener('click', () => {
      seed = Math.floor(Math.random() * 65535);
      renderModal();
    });
    root.querySelector('#rm-seed')?.addEventListener('input', (e) => {
      seed = Math.max(0, Math.min(65535, Number((e.target as HTMLInputElement).value) || 0));
    });
    root.querySelector('#rm-players')?.addEventListener('change', (e) => {
      players = Number((e.target as HTMLSelectElement).value);
      activePresetId = null;
    });
    root.querySelector('#rm-size')?.addEventListener('change', (e) => {
      size = Number((e.target as HTMLSelectElement).value);
      activePresetId = null;
    });
    root.querySelector('#rm-type')?.addEventListener('change', (e) => {
      mapType = Number((e.target as HTMLSelectElement).value);
      activePresetId = null;
    });
    root.querySelector('#rm-theater')?.addEventListener('change', (e) => {
      theater = Number((e.target as HTMLSelectElement).value);
    });
    root.querySelector('#rm-time')?.addEventListener('change', (e) => {
      time = Number((e.target as HTMLSelectElement).value);
    });
    root.querySelector('#rm-resources')?.addEventListener('change', (e) => {
      resources = Number((e.target as HTMLSelectElement).value);
      activePresetId = null;
    });
    root.querySelector('#rm-fair')?.addEventListener('change', (e) => {
      fairStarts = (e.target as HTMLInputElement).checked;
    });
    root.querySelector('#rm-use-adv')?.addEventListener('change', (e) => {
      useAdvanced = (e.target as HTMLInputElement).checked;
      renderModal();
    });
    root.querySelectorAll<HTMLInputElement>('[data-rm-adv]').forEach((inp) => {
      inp.oninput = () => {
        const key = inp.dataset.rmAdv as keyof RmgAdvancedValues;
        const val = Number(inp.value);
        advanced[key] = val;
        if (!useAdvanced) {
          useAdvanced = true;
          const cb = root.querySelector<HTMLInputElement>('#rm-use-adv');
          if (cb) cb.checked = true;
        }
        const readout = root.querySelector<HTMLElement>(`[data-rm-adv-val="${key}"]`);
        if (readout) readout.textContent = `${val}%`;
      };
    });
    root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-restore]').forEach((b) => {
      b.onclick = () => {
        const h = state.rmgHistory[Number(b.dataset.rmHistRestore)];
        if (!h) return;
        seed = h.seed;
        players = h.players;
        size = h.size;
        mapType = h.mapType;
        theater = h.theater;
        time = h.time;
        resources = h.resources;
        fairStarts = h.fairStarts;
        useAdvanced = h.useAdvanced;
        advanced = { ...h.advanced };
        shareCode = h.code;
        modeTab = 'basic';
        renderModal();
      };
    });
    root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-copy]').forEach((b) => {
      b.onclick = async () => {
        const code = b.dataset.rmHistCopy || '';
        const ok = await copyTextToClipboard(code);
        showToast(
          ok
            ? L(`Copied ${code} ✓`, `已复制 ${code} ✓`, `${code} kopiert ✓`, `คัดลอก ${code} แล้ว ✓`, `Đã sao chép ${code} ✓`)
            : L('Copy failed', '复制失败', 'Kopieren fehlgeschlagen', 'คัดลอกไม่สำเร็จ', 'Sao chép thất bại'),
          ok ? 'success' : 'warning'
        );
      };
    });
    root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-use]').forEach((b) => {
      b.onclick = () => {
        const h = state.rmgHistory[Number(b.dataset.rmHistUse)];
        if (!h || !h.mapPath) return;
        closeModal();
        void applyGeneratedPath(h.mapPath, h.code, '');
      };
    });
    root.querySelector('#rm-code')?.addEventListener('input', (e) => {
      shareCode = (e.target as HTMLInputElement).value;
    });
    root.querySelector('#rm-bookmark')?.addEventListener('change', (e) => {
      bookmarkOnGenerate = (e.target as HTMLInputElement).checked;
    });
    root.querySelector('#rm-run')?.addEventListener('click', async () => {
      if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
        closeModal();
        showToast(
          L(
            'Configure vera20k & ra2_dir in Settings first',
            '请先在设置中配置 vera20k 与原版游戏目录',
            'Bitte zuerst vera20k & ra2_dir in den Einstellungen konfigurieren'
          ,
            'กรุณาตั้งค่า vera20k และโฟลเดอร์เกมในตั้งค่าก่อน',
            'Hãy cấu hình vera20k & thư mục game trong Cài đặt trước'
          ),
          'warning'
        );
        openAccountModal();
        return;
      }
      generating = true;
      renderModal();
      try {
        const payloadOpts =
          modeTab === 'code'
            ? null
            : buildRmgOptionsPayload({
                seed,
                players,
                size,
                mapType,
                theater,
                time,
                resources,
                fairStarts,
                useAdvanced,
                advanced,
              });
        const res = await runVeraGenerateMap({
          veraBin: state.engine.veraBin,
          ra2Dir: state.engine.ra2Dir,
          modFolder: state.user.activeMod,
          shareCode: modeTab === 'code' ? shareCode.trim() : null,
          options: payloadOpts,
        });
        const sizeObj = RMG_SIZES.find((s) => s.value === size) || RMG_SIZES[2];
        const label = `${res.players}P · ${L(sizeObj.labelEn, sizeObj.labelZh.split(' ')[0], sizeObj.labelDe, sizeObj.labelTh, sizeObj.labelVi)} · #${res.seed}`;
        if (res.code) {
          recordRmgHistory({
            code: res.code,
            label,
            seed: res.seed,
            players: res.players,
            size,
            mapType,
            theater,
            time,
            resources,
            fairStarts,
            useAdvanced,
            advanced: { ...advanced },
            mapPath: res.outputPath,
            createdEpochMs: Date.now(),
          });
        }
        if (bookmarkOnGenerate && res.code) {
          bookmarkRandomSeed({
            code: res.code,
            label,
            players: res.players,
            seed: res.seed,
            mapPath: res.outputPath,
            createdEpochMs: Date.now(),
          });
        }
        closeModal();
        await applyGeneratedPath(res.outputPath, res.code, res.sha256);
      } catch (err) {
        generating = false;
        renderModal();
        showToast(String(err), 'warning');
      }
    });
  };
  renderModal();
}

async function triggerRealCampaignLaunch(
  scenario: string,
  difficulty: number,
  missionTitle?: string
): Promise<void> {
  const flavor = getMissionFlavor(scenario);
  const displayName = resolveLocalizedMissionName(
    { scenario, name: missionTitle || '' },
    flavor,
    state.lang
  );
  if (isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir) {
    try {
      const res = await launchCampaign({
        veraBin: state.engine.veraBin,
        ra2Dir: state.engine.ra2Dir,
        scenario,
        difficulty,
        modFolder: state.user.activeMod,
      });
      state.engine.lastLaunchMeta = {
        mode: 'campaign',
        mapName: displayName,
        campaignScenario: scenario,
        campaignDifficulty: difficulty,
        modFolder: state.user.activeMod,
        startedEpochMs: Date.now(),
      };
      showToast(
        L(
          `Launched VERA20k Campaign ${displayName} (PID ${res.pid})`,
          `已启动 VERA20k 战役 ${displayName} (PID ${res.pid})`,
          `VERA20k-Kampagne ${displayName} gestartet (PID ${res.pid})`
        ,
          `เริ่มแคมเปญ VERA20k ${displayName} แล้ว (PID ${res.pid})`,
          `Đã khởi chạy Chiến dịch VERA20k ${displayName} (PID ${res.pid})`
        ),
        'success'
      );
      return;
    } catch (err) {
      showToast(String(err), 'warning');
      return;
    }
  }
  showToast(
    L(
      `Configure vera20k & ra2_dir in Settings to launch ${displayName}`,
      `请先在设置中配置 vera20k 与 ra2_dir（当前目标：${displayName}）`,
      `vera20k & ra2_dir in den Einstellungen konfigurieren, um ${displayName} zu starten`
    ,
      `กรุณาตั้งค่า vera20k และ ra2_dir ในตั้งค่าเพื่อเริ่ม ${displayName}`,
      `Hãy cấu hình vera20k & ra2_dir trong Cài đặt để chạy ${displayName}`
    ),
    'info'
  );
  openAccountModal();
}

async function triggerRealSkirmishLaunch(): Promise<void> {
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Configure vera20k executable & ra2_dir in Settings first',
        '请先在设置中配置 vera20k 程序与原版游戏目录',
        'Bitte zuerst vera20k-Programmdatei & ra2_dir in den Einstellungen konfigurieren'
      ,
        'กรุณาตั้งค่าไฟล์โปรแกรม vera20k และ ra2_dir ในตั้งค่าก่อน',
        'Hãy cấu hình tệp vera20k & ra2_dir trong Cài đặt trước'
      ),
      'info'
    );
    openAccountModal();
    return;
  }
  const sk = state.skirmish;
  if (!sk.mapPath) {
    showToast(tr().engineUi.noMapSelected, 'warning');
    return;
  }
  if (!sk.seats.some((s) => s.isAi)) {
    showToast(tr().engineUi.needAiToLaunch, 'warning');
    return;
  }
  const selectedMap = state.localMaps.find((m) => m.path === sk.mapPath);
  clampSkirmishSeatsToMap(getSkirmishMapWaypoints(selectedMap));
  const selectableIndices = getSelectableCountries().map((c) => c.index);
  const modeDigest = state.engine.liveProbeJson?.game_modes?.find((m) => m.id === sk.gameMode)?.rules_digest;

  try {
    const res = await launchSkirmish({
      veraBin: state.engine.veraBin,
      ra2Dir: state.engine.ra2Dir,
      mapPath: sk.mapPath,
      scenario: selectedMap?.name || selectedMap?.filename || 'Skirmish',
      playerName: state.user.name,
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
      modFolder: state.user.activeMod,
      selectableCountryIndices: selectableIndices,
      expectedVersion: state.engine.liveProbeJson?.version ?? null,
      expectedRulesDigest: modeDigest ?? state.engine.liveProbeJson?.rules_digest ?? null,
      seats: sk.seats.map((s) => ({
        name: s.isAi ? s.name : state.user.name,
        isAi: s.isAi,
        sideIndex: s.sideIndex,
        colorIndex: s.colorIndex,
        team: sk.gameMode === 2 ? -1 : s.team,
        start: s.start,
        aiDifficulty: s.aiDifficulty,
      })),
    });
    const playerSeat = sk.seats.find((s) => !s.isAi);
    const playerTeam = sk.gameMode === 2 ? -1 : (playerSeat?.team ?? -1);
    const enemyAiSeats = sk.seats.filter(
      (s) => s.isAi && (playerTeam < 0 || s.team < 0 || s.team !== playerTeam)
    );
    state.engine.lastLaunchMeta = {
      mode: 'skirmish',
      mapPath: sk.mapPath,
      mapName: selectedMap?.name || selectedMap?.filename || 'Skirmish',
      modFolder: state.user.activeMod,
      enemyAiCount: enemyAiSeats.length,
      enemyBrutalCount: enemyAiSeats.filter((s) => s.aiDifficulty === 0).length,
      superweapons: sk.superweapons,
      startedEpochMs: Date.now(),
    };
    recordRecentMap(sk.mapPath);
    showToast(
      L(
        `Launched Skirmish via vera20k -SPAWN (PID ${res.pid})`,
        `已通过 vera20k -SPAWN 启动遭遇战 (PID ${res.pid})`,
        `Gefecht über vera20k -SPAWN gestartet (PID ${res.pid})`
      ,
        `เริ่มศึกประลองผ่าน vera20k -SPAWN แล้ว (PID ${res.pid})`,
        `Đã khởi chạy Giao tranh qua vera20k -SPAWN (PID ${res.pid})`
      ),
      'success'
    );
  } catch (err) {
    showToast(String(err), 'warning');
  }
}

async function triggerRealDirectLaunch(): Promise<void> {
  if (isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir) {
    try {
      state.engine.lastLaunchMeta = null;
      const res = await launchVeraDirect(
        state.engine.veraBin,
        state.engine.ra2Dir,
        state.user.activeMod
      );
      showToast(
        L(
          `Launched VERA20k directly (PID ${res.pid})`,
          `已直接启动 VERA20k (PID ${res.pid})`,
          `VERA20k direkt gestartet (PID ${res.pid})`
        ,
          `เปิดเกม VERA20k โดยตรงแล้ว (PID ${res.pid})`,
          `Đã mở trực tiếp VERA20k (PID ${res.pid})`
        ),
        'success'
      );
      return;
    } catch (err) {
      showToast(String(err), 'warning');
      return;
    }
  }
  openAccountModal();
}

async function triggerRealReplayLaunch(replayPath: string): Promise<void> {
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    showToast(
      L(
        'Configure vera20k & ra2_dir in Settings first',
        '请先在设置中配置 vera20k 与原版游戏目录',
        'Bitte zuerst vera20k & ra2_dir in den Einstellungen konfigurieren'
      ,
        'กรุณาตั้งค่า vera20k และโฟลเดอร์เกมในตั้งค่าก่อน',
        'Hãy cấu hình vera20k & thư mục game trong Cài đặt trước'
      ),
      'info'
    );
    openAccountModal();
    return;
  }
  if (state.engine.running) {
    showToast(
      L(
        'VERA20k is already running — close the active game before launching a replay.',
        'VERA20k 正在运行，请先关闭当前游戏再启动录像。',
        'VERA20k läuft bereits — schließe zuerst das laufende Spiel, bevor du ein Replay startest.'
      ,
        'VERA20k กำลังทำงานอยู่ — กรุณาปิดเกมที่เปิดอยู่ก่อนเล่นรีเพลย์',
        'VERA20k đang chạy — hãy đóng trò chơi hiện tại trước khi mở replay.'
      ),
      'warning'
    );
    return;
  }
  try {
    const res = await launchReplay(state.engine.veraBin, state.engine.ra2Dir, replayPath);
    state.engine.lastLaunchMeta = null;
    state.achievements.record = recordLauncherAchievementAction(
      state.achievements.record,
      'replay_watched'
    );
    saveAchievementRecord(state.achievements.record);
    syncAchievementsNow({ notify: true });
    showToast(
      L(
        `Launched replay in Observer mode (PID ${res.pid})`,
        `已以观战模式启动录像 (PID ${res.pid})`,
        `Replay im Zuschauermodus gestartet (PID ${res.pid})`
      ,
        `เปิดรีเพลย์ในโหมดผู้สังเกตการณ์แล้ว (PID ${res.pid})`,
        `Đã mở replay ở chế độ Quan sát (PID ${res.pid})`
      ),
      'success'
    );
  } catch (err) {
    showToast(String(err), 'warning');
  }
}

// =========================================================================
// Navigation & Chrome Rendering
// =========================================================================

function getSubTabsFor(section: string): { id: string; label: string }[] {
  const s = tr().subNav;
  if (section === 'custom' || section === 'multiplayer') {
    const watchCount = isLiveOnline()
      ? state.online.liveMatches.length
      : state.rooms.filter((r) => r.status === 'watch').length;
    const watchLabel = L(
      `WATCH LIVE (${watchCount})`,
      `观战直播 (${watchCount})`,
      `LIVE ZUSCHAUEN (${watchCount})`,
      `ชมสด (${watchCount})`,
      `XEM TRỰC TIẾP (${watchCount})`
    );
    const tabs: { id: string; label: string }[] = [
      { id: 'lobbies', label: s.lobbies },
      { id: 'quickmatch', label: s.quickmatch },
      { id: 'watch', label: watchLabel },
      { id: 'leaderboard', label: s.leaderboard },
      { id: 'profile', label: s.profile },
    ];
    if (hasActiveRoom()) {
      tabs.push({
        id: 'room',
        label: `${s.activeRoom} · ${state.activeRoom.seats.length}/${state.activeRoom.maxUsers}`,
      });
    }
    return tabs;
  }
  if (section === 'library') {
    const { summary } = getEvaluatedAchievements();
    return [
      { id: 'maps', label: s.maps },
      { id: 'badges', label: `${s.badges} (${summary.unlocked}/${summary.total})` },
      { id: 'mods', label: s.mods },
    ];
  }
  if (section === 'replays') return [{ id: 'replays', label: s.replays }];
  if (section === 'campaign') return [{ id: 'campaign', label: s.campaign }];
  return [{ id: 'skirmish', label: s.skirmish }];
}

function togglePlanetView(): void {
  state.planetView = !state.planetView;
  document.body.classList.toggle('planet-view', state.planetView);
  const t = tr();
  const btn = document.getElementById('planet-view-btn');
  if (btn) {
    btn.title = state.planetView ? t.showUi : t.orbitView;
    btn.setAttribute('aria-label', t.orbitView);
    btn.setAttribute('aria-pressed', String(state.planetView));
    btn.classList.toggle('drawer-toggle-active', state.planetView);
  }
  renderLiveActivityHud();
  syncOrbitViewActionsVisibility();
}

let langMenuCleanup: (() => void) | null = null;

function closeLangMenu(): void {
  if (langMenuCleanup) {
    langMenuCleanup();
    langMenuCleanup = null;
  }
  const existing = document.getElementById('lang-menu-popover');
  existing?.remove();
  const btn = document.getElementById('lang-toggle-btn');
  if (btn) btn.setAttribute('aria-expanded', 'false');
}

function setUiLang(lang: UiLang): void {
  const next = normalizeUiLang(lang) ?? DEFAULT_UI_LANG;
  closeLangMenu();
  if (state.lang === next) return;
  state.lang = next;
  document.documentElement.lang = state.lang;
  void persistConfig();
  renderAll();
  creditsRollController.refreshLocale();
  if (
    isTauriRuntime() &&
    state.engine.veraBin &&
    (state.engine.ra2Dir || state.engine.liveProbeJson || state.engine.probing)
  ) {
    void refreshEngineProbe(true);
  }
}

function toggleUiLang(): void {
  const order = UI_LANG_OPTIONS.map((o) => o.code);
  const idx = order.indexOf(state.lang);
  setUiLang(order[(idx + 1) % order.length]);
}

function toggleLangMenu(): void {
  const existing = document.getElementById('lang-menu-popover');
  if (existing) {
    closeLangMenu();
    return;
  }
  // Defensively clear any prior listener registration if the DOM node was removed externally
  if (langMenuCleanup) {
    langMenuCleanup();
    langMenuCleanup = null;
  }
  const btn = document.getElementById('lang-toggle-btn');
  if (!btn) {
    toggleUiLang();
    return;
  }
  const rect = btn.getBoundingClientRect();
  const menu = document.createElement('div');
  menu.id = 'lang-menu-popover';
  menu.setAttribute('role', 'menu');
  menu.setAttribute(
    'aria-label',
    L('Display Language', '界面语言', 'Anzeigesprache', 'ภาษาที่แสดง', 'Ngôn ngữ hiển thị')
  );
  menu.className =
    'fixed z-50 glass-modal rounded-[4px] p-1 min-w-[176px] border border-[#52a0f2]/50 shadow-[0_12px_32px_rgba(2,8,20,0.75)] flex flex-col gap-0.5';
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  const topPx = Math.min(Math.max(8, Math.round((rect.bottom || 56) + 6)), Math.max(8, vh - 208));
  const rawRight = Math.round(vw - (rect.right || vw - 160));
  const rightPx = Math.min(Math.max(8, rawRight), Math.max(8, vw - 184));
  menu.style.top = `${topPx}px`;
  menu.style.right = `${rightPx}px`;
  menu.innerHTML = UI_LANG_OPTIONS.map((opt) => {
    const active = state.lang === opt.code;
    return `
      <button type="button" role="menuitemradio" aria-checked="${active ? 'true' : 'false'}" data-lang-choice="${opt.code}" class="w-full px-2.5 py-1.5 rounded-[2px] text-xs flex items-center justify-between gap-3 cursor-pointer transition-colors ${
        active
          ? 'bg-[#173f73]/90 text-white font-semibold'
          : 'text-[#c2defa] hover:bg-[#10294b]/80 hover:text-white'
      }">
        <span class="flex items-center gap-2">
          ${renderFlagSvg(uiLangFlagCode(opt.code), { width: 18, height: 12 })}
          <span>${esc(opt.nativeLabel)}</span>
        </span>
        <span class="flex items-center gap-1.5 shrink-0">
          <span class="font-mono text-[10px] text-[#7ec4ff]/85">${esc(opt.shortLabel)}</span>
          <span class="text-[#5ef0a2] text-xs w-3 text-right">${active ? '✓' : ''}</span>
        </span>
      </button>
    `;
  }).join('');
  const items = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-lang-choice]'));
  items.forEach((item) => {
    item.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const choice = item.dataset.langChoice as UiLang | undefined;
      if (choice) setUiLang(choice);
      else closeLangMenu();
    });
  });
  document.body.appendChild(menu);
  btn.setAttribute('aria-expanded', 'true');
  const activeItem = items.find((el) => el.dataset.langChoice === state.lang) || items[0];
  activeItem?.focus?.({ preventScroll: true });

  const onDocPointerDown = (ev: MouseEvent) => {
    const target = ev.target as Node | null;
    if (target && (menu.contains(target) || btn.contains(target))) return;
    closeLangMenu();
  };
  const onFocusIn = (ev: FocusEvent) => {
    const target = ev.target as Node | null;
    if (target && (menu.contains(target) || btn.contains(target))) return;
    closeLangMenu();
  };
  const onKeyDown = (ev: KeyboardEvent) => {
    if (ev.key === 'Escape') {
      ev.stopPropagation();
      closeLangMenu();
      btn.focus();
      return;
    }
    if (ev.key === 'Tab') {
      closeLangMenu();
      return;
    }
    if (!items.length) return;
    const curIdx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      ev.stopPropagation();
      items[(curIdx + 1 + items.length) % items.length]?.focus();
    } else if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      ev.stopPropagation();
      items[(curIdx - 1 + items.length) % items.length]?.focus();
    } else if (ev.key === 'Home') {
      ev.preventDefault();
      ev.stopPropagation();
      items[0]?.focus();
    } else if (ev.key === 'End') {
      ev.preventDefault();
      ev.stopPropagation();
      items[items.length - 1]?.focus();
    }
  };
  const onDismiss = () => closeLangMenu();
  document.addEventListener('mousedown', onDocPointerDown, true);
  document.addEventListener('focusin', onFocusIn, true);
  window.addEventListener('keydown', onKeyDown, true);
  window.addEventListener('resize', onDismiss);
  window.addEventListener('blur', onDismiss);
  langMenuCleanup = () => {
    document.removeEventListener('mousedown', onDocPointerDown, true);
    document.removeEventListener('focusin', onFocusIn, true);
    window.removeEventListener('keydown', onKeyDown, true);
    window.removeEventListener('resize', onDismiss);
    window.removeEventListener('blur', onDismiss);
  };
}

function maybeStartLobbyVisit(): void {
  if (
    isTauriRuntime() &&
    state.online.connected &&
    state.online.room.inRoom &&
    !state.online.room.visitingLobby &&
    !state.online.room.visitLobbyPending &&
    state.online.features.includes('visit_lobby')
  ) {
    state.online.room.visitLobbyPending = true;
    void sendLobbyCommand('visit_lobby', {})
      .then((ev) => applyLobbyEvents(ev))
      .catch(() => {})
      .finally(() => {
        state.online.room.visitLobbyPending = false;
      });
  }
}

function maybeEndLobbyVisit(): void {
  state.online.room.visitLobbyPending = false;
  if (
    isTauriRuntime() &&
    state.online.connected &&
    state.online.room.inRoom &&
    state.online.room.visitingLobby &&
    state.online.features.includes('visit_lobby')
  ) {
    state.online.room.visitingLobby = false;
    void sendLobbyCommand('end_visit', {})
      .then((ev) => applyLobbyEvents(ev))
      .catch(() => {});
  }
}

function maybeVisitLobbyIfSeated(targetSub: string): void {
  if (targetSub === 'room') {
    if (state.chatChannel === 'room') {
      maybeEndLobbyVisit();
    }
    return;
  }
  if (targetSub === 'lobbies') {
    maybeStartLobbyVisit();
  }
}

function setTopSection(section: string, preferredSub?: string): void {
  if (state.planetView) togglePlanetView();
  const norm = section === 'custom' ? 'multiplayer' : section;
  state.topSection = norm;
  const subs = getSubTabsFor(norm);
  const nextSub =
    preferredSub && subs.some((s) => s.id === preferredSub) ? preferredSub : subs[0].id;
  state.subTab = nextSub;
  if (nextSub === 'room') state.chatChannel = 'room';
  maybeVisitLobbyIfSeated(nextSub);
  if (nextSub === 'profile' || nextSub === 'badges') void ensureMyProfileLoaded(false);
  renderAll();
}

function setSubTab(id: string): void {
  if (state.planetView) togglePlanetView();
  state.subTab = id;
  if (id === 'room') state.chatChannel = 'room';
  maybeVisitLobbyIfSeated(id);
  if (id === 'profile' || id === 'badges') void ensureMyProfileLoaded(false);
  renderAll();
}

function openActiveRoom(): void {
  if (!hasActiveRoom()) {
    setTopSection('multiplayer', 'lobbies');
    return;
  }
  if (state.planetView) togglePlanetView();
  state.topSection = 'multiplayer';
  state.subTab = 'room';
  state.chatChannel = 'room';
  maybeEndLobbyVisit();
  renderAll();
}

function isQuickMatchQueued(): boolean {
  return Boolean(
    state.qm.searching || (isLiveOnline() && state.online.connected && state.online.qm.inQueue)
  );
}

function ensureQuickMatchSearchTimerStarted(): void {
  state.qm.searching = true;
  if (!state.qm.timerHandle) {
    state.qm.timerHandle = setInterval(() => {
      state.qm.elapsed++;
      if (state.subTab === 'quickmatch') {
        patchQuickMatchLiveDom();
      }
      renderLiveActivityHud();
    }, 1000);
  }
}

let qmQueueStartSeq = 0;

function stopQuickMatchSearchTimer(): void {
  qmQueueStartSeq += 1;
  state.qm.searching = false;
  state.qm.elapsed = 0;
  if (state.qm.timerHandle) {
    clearInterval(state.qm.timerHandle);
    state.qm.timerHandle = null;
  }
}

function leaveQuickMatchQueueIfActive(notifyServer: boolean): void {
  const wasQueued = state.qm.searching || state.online.qm.inQueue;
  stopQuickMatchSearchTimer();
  state.online.qm.inQueue = false;
  if (notifyServer && wasQueued && isLiveOnline() && state.online.connected) {
    void cancelQuickMatchQueue().catch(() => {});
  }
}

function renderLiveActivityHud(): void {
  const hud = document.getElementById('live-activity-hud');
  if (!hud) return;

  const liveRoom = isLiveOnline() && state.online.connected && state.online.room.inRoom;
  const rm = state.online.room;
  const r = state.activeRoom;
  const map = MAPS[r.mapId] || MAPS.heck;
  const roomPreview = getActiveRoomMapPreview(map);
  const liveMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const mapName = liveRoom
    ? String(
        liveMeta.display_name ||
          rm.localMapProbe?.displayName ||
          roomPreview.localEntry?.name ||
          mapText(map.id).name
      )
    : rm.localMapPath && roomPreview.localEntry
      ? roomPreview.localEntry.name
      : mapText(map.id).name;
  const roomName = liveRoom
    ? rm.channelName || r.name
    : localizeRoomTitle(r.name, r.nameZh, r.nameDe);
  const humanSeats = r.seats.filter((s) => !s.isAi);
  const readyCount = liveRoom
    ? humanSeats.filter((s) => rm.readyMap[s.name] || s.isHost).length
    : humanSeats.filter((s) => s.ready).length;

  const model = computeLiveHudModel({
    lang: state.lang,
    planetView: state.planetView,
    topSection: state.topSection,
    subTab: state.subTab,
    isLiveOnline: isLiveOnline(),
    onlineConnected: state.online.connected,
    inOnlineRoom: rm.inRoom,
    demoRoomJoined: r.joined,
    roomName,
    mapName,
    seatedCount: r.seats.length,
    maxUsers: r.maxUsers,
    humanCount: humanSeats.length,
    readyCount,
    qmSearching: state.qm.searching,
    onlineQmInQueue: state.online.qm.inQueue,
    qmElapsedSec: state.qm.elapsed,
  });

  if (!model.visible) {
    hud.classList.add('hidden');
    hud.classList.remove('flex');
    delete hud.dataset.hudKind;
    delete hud.dataset.hudTone;
    delete hud.dataset.hudLang;
    delete hud.dataset.hudSig;
    hud.innerHTML = '';
    return;
  }

  hud.classList.remove('hidden');
  hud.classList.add('flex');
  hud.dataset.hudTone = model.tone;

  if (model.kind === 'qm') {
    delete hud.dataset.hudSig;
    const existingTimer = document.getElementById('hud-pill-qm-timer');
    const existingPhase = document.getElementById('hud-pill-qm-phase');
    if (
      hud.dataset.hudKind === 'qm' &&
      hud.dataset.hudLang === state.lang &&
      existingTimer &&
      existingPhase
    ) {
      existingTimer.textContent = model.timerText;
      existingPhase.textContent = model.phaseText;
      return;
    }
    hud.dataset.hudKind = 'qm';
    hud.dataset.hudLang = state.lang;
    hud.innerHTML = `
      <button type="button" id="hud-pill-jump-btn" class="h-full pl-2.5 pr-2 inline-flex items-center gap-2 text-xs text-[#e4f3ff] hover:text-white hover:bg-[#52a0f2]/16 transition-colors cursor-pointer min-w-0 flex-1 overflow-hidden" title="${esc(model.jumpTitle)}">
        <span class="relative w-3.5 h-3.5 rounded-full border border-[#6cc4ff]/70 bg-[#071933] inline-flex items-center justify-center shrink-0 overflow-hidden">
          <span class="qm-radar-sweep"></span>
          <span class="w-1 h-1 rounded-full bg-[#9ce0ff] relative z-[1]"></span>
        </span>
        <span class="font-semibold tracking-wide truncate">${esc(model.label)}</span>
        <span id="hud-pill-qm-timer" class="font-mono font-bold text-[#82d0ff] tabular-nums shrink-0">${esc(model.timerText)}</span>
        <span id="hud-pill-qm-phase" class="hidden xl:inline px-1.5 py-0.5 rounded-[2px] bg-[#0b2345]/85 border border-[#5cb4ff]/35 font-mono text-[10px] text-[#9ed4ff] whitespace-nowrap shrink-0">${esc(model.phaseText)}</span>
        <span class="text-[#78c2ff] text-[11px] shrink-0" aria-hidden="true">↗</span>
      </button>
      <button type="button" id="hud-pill-cancel-qm" class="h-full px-2.5 border-l border-[#52a0f2]/28 text-[11px] font-semibold text-[#fecaca] hover:text-white hover:bg-[#6b1d26]/75 transition-colors cursor-pointer shrink-0" title="${esc(model.cancelTitle)}">${esc(model.cancelLabel)}</button>
    `;
    document.getElementById('hud-pill-jump-btn')?.addEventListener('click', () => {
      setTopSection('multiplayer', 'quickmatch');
    });
    document.getElementById('hud-pill-cancel-qm')?.addEventListener('click', () => {
      toggleQuickMatch();
    });
    return;
  }

  const roomSig = `${state.lang}|${model.tone}|${model.roomName}|${model.mapName}|${model.rosterText}|${model.readyText}`;
  if (hud.dataset.hudKind === 'room' && hud.dataset.hudSig === roomSig) {
    return;
  }
  hud.dataset.hudKind = 'room';
  hud.dataset.hudLang = state.lang;
  hud.dataset.hudSig = roomSig;
  const dotClass = model.allReady
    ? 'w-2 h-2 rounded-full bg-[#36e388] live-dot text-[#36e388] shrink-0'
    : 'w-2 h-2 rounded-full bg-[#62c2ff] live-dot text-[#62c2ff] shrink-0';
  const readyBadgeClass = model.allReady
    ? 'px-1.5 py-0.5 rounded-[2px] bg-[#0a3622]/90 border border-[#36e388]/65 font-mono text-[10px] font-bold text-[#6ff7b0] whitespace-nowrap shrink-0'
    : 'px-1.5 py-0.5 rounded-[2px] bg-[#081d3a]/85 border border-[#52a0f2]/35 font-mono text-[10px] text-[#9ecaff] whitespace-nowrap shrink-0';
  hud.innerHTML = `
    <button type="button" id="hud-pill-jump-btn" class="h-full px-2.5 inline-flex items-center gap-2 text-xs text-[#e6f3ff] hover:text-white hover:bg-[#52a0f2]/14 transition-colors cursor-pointer min-w-0 w-full" title="${esc(model.jumpTitle)}">
      <span class="${dotClass}"></span>
      <span class="font-semibold text-white truncate max-w-[115px] sm:max-w-[150px]">${esc(model.roomName)}</span>
      <span class="hidden md:inline text-[#6a93be] shrink-0">·</span>
      <span class="hidden md:inline text-[#9ec6ee] truncate max-w-[110px]">${esc(model.mapName)}</span>
      <span class="font-mono text-[11px] text-[#84c4ff] tabular-nums shrink-0">${esc(model.rosterText)}</span>
      <span class="${readyBadgeClass}">${esc(model.readyText)}</span>
      <span class="${model.allReady ? 'text-[#6ff7b0]' : 'text-[#78c2ff]'} text-[11px] shrink-0" aria-hidden="true">↗</span>
    </button>
  `;
  document.getElementById('hud-pill-jump-btn')?.addEventListener('click', () => {
    openActiveRoom();
  });
}

function renderChrome(): void {
  document.documentElement.lang = state.lang;
  const t = tr();
  document.title = 'VERA 20000 LAUNCHER';

  const langBtn = document.getElementById('lang-toggle-btn');
  if (langBtn) {
    const langTitle = L(
      'Language (中文 / EN / DE / ไทย / VI)',
      '切换界面语言 (中文 / EN / DE / ไทย / VI)',
      'Sprache wählen (中文 / EN / DE / ไทย / VI)',
      'เลือกภาษา (中文 / EN / DE / ไทย / VI)',
      'Chọn ngôn ngữ (中文 / EN / DE / ไทย / VI)'
    );
    langBtn.innerHTML = `${renderFlagSvg(uiLangFlagCode(state.lang), {
      cover: true,
    })}<span class="lang-flag-gloss pointer-events-none absolute inset-0" aria-hidden="true"></span><span data-lang-label class="sr-only">${esc(t.langButton)}</span>`;
    langBtn.title = `${langTitle} — ${t.langButton}`;
    langBtn.setAttribute('aria-label', `${langTitle}: ${t.langButton}`);
  }

  renderMenuMusicButton();

  const audioBtn = document.getElementById('audio-cues-btn') as HTMLButtonElement | null;
  if (audioBtn) {
    const audioOn = state.engine.audioCuesEnabled;
    const vol = clampAudioVolume(state.engine.audioCuesVolume);
    audioBtn.title = audioOn
      ? L(
          `Lobby Audio Cues: On (${vol}%) — Click to mute`,
          `大厅提示音：开启 (${vol}%) — 点击静音`,
          `Lobby-Signaltöne: Ein (${vol} %) — Klicken zum Stummschalten`,
          `เสียงแจ้งเตือนล็อบบี้: เปิด (${vol}%) — คลิกเพื่อปิดเสียง`,
          `Âm báo sảnh: Bật (${vol}%) — Nhấp để tắt tiếng`
        )
      : L(
          'Lobby Audio Cues: Muted — Click to enable',
          '大厅提示音：已静音 — 点击开启',
          'Lobby-Signaltöne: Stumm — Klicken zum Aktivieren',
          'เสียงแจ้งเตือนล็อบบี้: ปิดเสียง — คลิกเพื่อเปิด',
          'Âm báo sảnh: Đã tắt tiếng — Nhấp để bật'
        );
    audioBtn.setAttribute('aria-pressed', String(audioOn));
    audioBtn.setAttribute(
      'aria-label',
      L(
        'Toggle Lobby Audio Cues',
        '切换大厅提示音（静音 / 开启）',
        'Lobby-Signaltöne umschalten',
        'เปิด / ปิดเสียงแจ้งเตือนล็อบบี้',
        'Bật / tắt âm báo sảnh'
      )
    );
    audioBtn.classList.toggle('text-[#7cc8ff]', audioOn);
    audioBtn.classList.toggle('text-[#7b93b3]', !audioOn);
    audioBtn.innerHTML = audioOn
      ? `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path><path d="M19.07 4.93a10 10 0 0 1 0 14.14"></path></svg>`
      : `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line></svg>`;
  }

  const updBtn = document.getElementById('update-badge-btn') as HTMLButtonElement | null;
  if (updBtn) {
    const pending = getPendingUpdateSummary();
    updBtn.classList.toggle('hidden', !pending.hasAny);
    updBtn.classList.toggle('flex', pending.hasAny);
    if (pending.hasAny) {
      updBtn.textContent = pending.badgeLabel;
      updBtn.title = pending.summaryText;
      updBtn.onclick = () => openUpdatesCenter();
    }
  }

  const pvBtn = document.getElementById('planet-view-btn');
  if (pvBtn) {
    pvBtn.title = state.planetView ? t.showUi : t.orbitView;
    pvBtn.setAttribute('aria-label', t.orbitView);
    pvBtn.setAttribute('aria-pressed', String(state.planetView));
    pvBtn.classList.toggle('drawer-toggle-active', state.planetView);
  }
  const orbitCreditsBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
  if (orbitCreditsBtn) {
    orbitCreditsBtn.classList.toggle('hidden', !creditsUiEnabled);
    orbitCreditsBtn.classList.toggle('inline-flex', creditsUiEnabled);
    if (creditsUiEnabled) {
      orbitCreditsBtn.innerHTML = `<span aria-hidden="true">▶</span><span>${esc(
        L('Roll Credits', '播放制作人员名单', 'Abspann starten', 'เล่นเครดิต', 'Chạy Danh Sách Đóng Góp')
      )}</span>`;
      orbitCreditsBtn.onclick = () => openCreditsRoll();
    } else {
      orbitCreditsBtn.innerHTML = '';
      orbitCreditsBtn.onclick = null;
    }
  }
  const orbitShowUiBtn = document.getElementById('orbit-show-ui-btn') as HTMLButtonElement | null;
  if (orbitShowUiBtn) {
    orbitShowUiBtn.textContent = t.showUi;
    orbitShowUiBtn.onclick = () => {
      if (state.planetView) togglePlanetView();
    };
  }
  syncOrbitViewActionsVisibility();

  const topTabs = [
    { id: 'campaign', label: t.nav.campaign },
    { id: 'skirmish', label: t.nav.skirmish },
    { id: 'multiplayer', label: t.nav.multiplayer },
    { id: 'library', label: t.nav.library },
    { id: 'replays', label: t.nav.replays },
  ];
  const pNav = document.getElementById('primary-nav');
  if (pNav) {
    pNav.innerHTML = topTabs
      .map(
        (tab) => `
      <button data-top="${tab.id}" class="top-nav-tab ${state.topSection === tab.id ? 'active' : ''} px-3.5 lg:px-4 xl:px-5 2xl:px-6 h-full text-[0.8125rem] xl:text-sm font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer inline-flex items-center justify-center">
        ${esc(tab.label)}
      </button>
    `
      )
      .join('');
    pNav.querySelectorAll<HTMLButtonElement>('[data-top]').forEach((b) => {
      b.onclick = () => setTopSection(b.dataset.top!);
    });
  }

  const subs = getSubTabsFor(state.topSection);
  const subBar = document.getElementById('sub-bar');
  if (subBar) {
    subBar.classList.toggle('hidden', subs.length <= 1);
  }
  const sNav = document.getElementById('sub-nav');
  if (sNav) {
    sNav.innerHTML = subs
      .map(
        (s) => `
      <button data-sub="${s.id}" class="sub-nav-tab ${state.subTab === s.id ? 'active' : ''} h-full flex items-center text-[0.8125rem] font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer">
        ${esc(s.label)}
      </button>
    `
      )
      .join('');
    sNav.querySelectorAll<HTMLButtonElement>('[data-sub]').forEach((b) => {
      b.onclick = () => setSubTab(b.dataset.sub!);
    });
  }

  const ou = t.onlineUi;
  const topAuthBtn = document.getElementById('top-auth-btn');
  if (topAuthBtn) {
    const showSignIn = isLiveOnline() && !state.online.connected;
    topAuthBtn.classList.toggle('hidden', !showSignIn);
    if (showSignIn) {
      topAuthBtn.dataset.sizeLabel = pickLongestLabel(ou.signInBtn, ou.connectingLabel);
      topAuthBtn.innerHTML = `<span>${esc(state.online.signInBusy ? ou.connectingLabel : ou.signInBtn)}</span>`;
    }
  }

  const topName = document.getElementById('top-player-name');
  if (topName) topName.textContent = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
  const topBadgeHost = document.getElementById('top-player-badge');
  const topRankSub = document.getElementById('top-player-rank-sub');
  const topProfileBtn = document.getElementById('account-top-btn');
  const topSettingsBtn = document.getElementById('settings-top-btn');
  {
    const live = isLiveOnline();
    const isGuestLive = live && state.online.connected && state.user.isGuest;
    const isOfflineLive = live && !state.online.connected;
    const hasBadge = !live ? Boolean(state.user.badge) : state.online.connected && !state.user.isGuest && Boolean(state.user.badge);
    const myBadgeInfo = hasBadge ? resolveRankBadge(state.user.badge) : null;
    if (topBadgeHost) {
      topBadgeHost.innerHTML = myBadgeInfo
        ? renderRankBadgeSvg(myBadgeInfo, 18, { lang: state.lang })
        : '';
    }
    if (topRankSub) {
      topRankSub.textContent = isGuestLive
        ? L('Guest Session', '访客会话', 'Gastsitzung', 'เซสชันผู้เยี่ยมชม', 'Phiên khách')
        : isOfflineLive
          ? L('Commander Profile', '指挥官档案', 'Kommandantenprofil', 'โปรไฟล์ผู้บัญชาการ', 'Hồ sơ chỉ huy')
          : myBadgeInfo
            ? `${rankBadgeLabel(myBadgeInfo, state.lang)}${state.user.rank > 0 ? ` · #${state.user.rank}` : ''}`
            : L('Unranked', '未定级', 'Ungewertet', 'ยังไม่มีอันดับ', 'Chưa xếp hạng');
    }
    if (topProfileBtn) {
      topProfileBtn.title = L(
        'Commander Profile & Rank Badges',
        '查看指挥官档案与军衔徽章',
        'Kommandantenprofil & Rangabzeichen',
        'โปรไฟล์ผู้บัญชาการ & เหรียญยศ',
        'Hồ sơ chỉ huy & Cấp hiệu'
      );
      topProfileBtn.onclick = () => setTopSection('multiplayer', 'profile');
    }
    if (topSettingsBtn) {
      topSettingsBtn.title = L('Settings & Engine', '设置与引擎路径', 'Einstellungen & Engine', 'ตั้งค่า & เอนจิน', 'Cài đặt & Engine');
      topSettingsBtn.setAttribute('aria-label', topSettingsBtn.title);
      topSettingsBtn.onclick = () => openAccountModal('install');
    }
  }
  const topAvatar = document.getElementById('account-top-avatar') as HTMLImageElement | null;
  if (topAvatar) {
    const nextAvatarSrc = currentAvatarUrl();
    if (topAvatar.getAttribute('src') !== nextAvatarSrc) {
      topAvatar.setAttribute('src', nextAvatarSrc);
    }
  }
  const topDot = document.getElementById('top-online-dot');
  if (topDot && isLiveOnline()) {
    topDot.className = state.online.connected
      ? 'w-3 h-3 rounded-full bg-[#2de37e] border border-[#05101f] absolute bottom-0.5 right-0.5 shadow-[0_0_8px_#2de37e]'
      : 'w-3 h-3 rounded-full bg-[#64748b] border border-[#05101f] absolute bottom-0.5 right-0.5';
  }

  const engPill = document.getElementById('engine-running-pill');
  const engLbl = document.getElementById('engine-running-label');
  const engStop = document.getElementById('engine-stop-btn');
  if (engPill && engLbl && engStop) {
    if (state.engine.running) {
      engPill.classList.remove('hidden');
      engPill.classList.add('flex');
      engLbl.textContent = t.engineUi.runningLabel(state.engine.running.pid);
      engStop.textContent = t.engineUi.stopBtn;
      engStop.onclick = () => {
        void stopRunningEngine().then((ok) => {
          if (ok) {
            showToast(
              L(
                'Sent stop signal to VERA20k',
                '已请求结束 VERA20k 进程',
                'Stoppsignal an VERA20k gesendet',
                'ส่งสัญญาณหยุดทำงานไปยัง VERA20k แล้ว',
                'Đã gửi tín hiệu dừng tới VERA20k'
              ),
              'info'
            );
          }
        });
      };
    } else {
      engPill.classList.add('hidden');
      engPill.classList.remove('flex');
    }
  }

  renderLaunchOverlay();
  renderLiveActivityHud();

  renderChatHeaderIndicators();
  const cTrans = document.getElementById('chat-translate-sel') as HTMLSelectElement | null;
  if (cTrans) {
    const normLang = normalizeTranslateLang(state.translateLang);
    state.translateLang = normLang;
    const transOffLabel = L('Trans: Off', '翻译: 关', 'Übers.: Aus', 'แปล: ปิด', 'Dịch: Tắt');
    if (cTrans.options.length === 0) {
      cTrans.innerHTML = [
        `<option value="Off">${esc(transOffLabel)}</option>`,
        ...CHAT_TRANSLATION_LANGUAGES.map((l) => {
          const fl = resolveChatLangFlagCode(l.tag);
          return `<option value="${l.tag}"${fl ? ` data-flag="${fl}"` : ''}>${esc(l.label)}</option>`;
        }),
      ].join('');
    } else if (cTrans.options[0]) {
      cTrans.options[0].textContent = transOffLabel;
    }
    cTrans.value = normLang;
    cTrans.title = t.chat.transLabel(normLang === 'Off' ? L('Off', '关', 'Aus', 'ปิด', 'Tắt') : normLang);
    cTrans.setAttribute('aria-label', L('Chat translation language', '聊天翻译语言', 'Chat-Übersetzungssprache', 'ภาษาแปลแชต', 'Ngôn ngữ dịch chat'));
    cTrans.classList.toggle('text-[#6f93ba]', normLang === 'Off');
    cTrans.classList.toggle('text-[#cbe6ff]', normLang !== 'Off');
  }
  const dragResizeTitle = L('Drag to resize', '拖动调整高度', 'Ziehen zum Ändern der Größe', 'ลากเพื่อปรับขนาด', 'Kéo để đổi kích thước');
  document.getElementById('chat-resize-handle')?.setAttribute('title', dragResizeTitle);
  document.getElementById('players-resize-handle')?.setAttribute('title', dragResizeTitle);
  document.getElementById('chat-close-btn')?.setAttribute('aria-label', L('Close chat', '关闭聊天', 'Chat schließen', 'ปิดแชต', 'Đóng khung chat'));
  document.getElementById('players-close-btn')?.setAttribute('aria-label', L('Close players', '关闭玩家列表', 'Spielerliste schließen', 'ปิดรายชื่อผู้เล่น', 'Đóng danh sách người chơi'));
  document
    .querySelector('#bottom-chat-form button[type="submit"]')
    ?.setAttribute('aria-label', L('Send message', '发送消息', 'Nachricht senden', 'ส่งข้อความ', 'Gửi tin nhắn'));
  const cInp = document.getElementById('bottom-chat-input') as HTMLInputElement | null;
  if (cInp) cInp.placeholder = t.chat.placeholder;
  document.getElementById('chat-toggle-btn')?.classList.toggle('drawer-toggle-active', state.chatOpen);
  document.getElementById('players-toggle-btn')?.classList.toggle('drawer-toggle-active', state.playersOpen);
  const pTitle = document.getElementById('players-drawer-title');
  const pCount = isLiveOnline()
    ? state.online.connected
      ? state.online.members.length
      : state.online.stats?.online ?? 0
    : 142;
  if (pTitle) {
    const dot =
      state.online.connected || !isLiveOnline()
        ? `<span class="w-1.5 h-1.5 rounded-full bg-[#36e388] shadow-[0_0_6px_rgba(54,227,136,0.75)] shrink-0"></span>`
        : `<span class="w-1.5 h-1.5 rounded-full bg-[#6a8eb5] shrink-0"></span>`;
    pTitle.innerHTML = `${dot}<span>${esc(t.chat.onlineCommanders)}</span><span class="text-[11px] font-medium text-[#7abdf8]">(${pCount})</span>`;
  }
  const pToggle = document.getElementById('players-toggle-btn');
  if (pToggle) pToggle.title = `${t.chat.onlineCommanders} (${pCount})`;
  const sFilter = document.getElementById('social-filter') as HTMLInputElement | null;
  if (sFilter) sFilter.placeholder = t.chat.filterCommanders;
}

// =========================================================================
// Main Stage Views
// =========================================================================

function getFilteredLobbies(): RoomSummary[] {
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

function renderOnlineStatusAlertsHtml(): string {
  const parts: string[] = [];
  if (state.online.upgradeRequiredMessage) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#361218]/90 border border-[#f87171]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#fecaca]">
        <span class="font-medium">${esc(state.online.upgradeRequiredMessage)}</span>
        <button id="lobby-upgrade-open-btn" class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(
          L('Open Updates', '打开更新中心', 'Updates öffnen', 'เปิดศูนย์อัปเดต', 'Mở Cập nhật')
        )}</button>
      </div>
    `);
  }
  if (state.online.maintenanceMessage) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#2c1d06]/90 border border-[#f59e0b]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#fde68a]">
        <span><strong class="uppercase tracking-wider mr-1.5">${esc(L('Maintenance', '服务器维护', 'Wartung', 'ปิดปรับปรุงเซิร์ฟเวอร์', 'Bảo trì'))}:</strong>${esc(
          state.online.maintenanceMessage
        )}</span>
        <button id="lobby-maint-dismiss-btn" class="text-[#fcd34d] hover:text-white cursor-pointer px-1">✕</button>
      </div>
    `);
  }
  if (state.online.resumableMatch && !state.engine.running) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#0b2342]/92 border border-[#58b4ff]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#d6ecff]">
        <span>${esc(
          L(
            `Active online match detected (${state.online.resumableMatch.mapName}) — reconnect to resume.`,
            `检测到进行中的在线对局（${state.online.resumableMatch.mapName}），可重连恢复。`,
            `Laufendes Online-Match erkannt (${state.online.resumableMatch.mapName}) — zum Fortsetzen wiederverbinden.`
          ,
            `ตรวจพบแมตช์ออนไลน์ที่ยังไม่จบ (${state.online.resumableMatch.mapName}) — เชื่อมต่อกลับเพื่อเล่นต่อ`,
            `Phát hiện trận trực tuyến đang diễn ra (${state.online.resumableMatch.mapName}) — kết nối lại để tiếp tục.`
          )
        )}</span>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="lobby-resume-match-btn" class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${esc(
            L('Reconnect to Match', '重连对局', 'Wiederverbinden', 'เชื่อมต่อกลับเข้าแมตช์', 'Kết nối lại trận')
          )}</button>
          <button id="lobby-dismiss-resume-btn" class="btn-steel h-7 px-2 rounded-[2px] cursor-pointer">✕</button>
        </div>
      </div>
    `);
  }
  return parts.join('');
}

function wireOnlineStatusAlerts(container: HTMLElement): void {
  container.querySelector('#lobby-upgrade-open-btn')?.addEventListener('click', () => openUpdatesCenter());
  container.querySelector('#lobby-maint-dismiss-btn')?.addEventListener('click', () => {
    state.online.maintenanceMessage = null;
    renderAll();
  });
  container.querySelector('#lobby-resume-match-btn')?.addEventListener('click', () => {
    void triggerResumeOnlineMatch();
  });
  container.querySelector('#lobby-dismiss-resume-btn')?.addEventListener('click', () => {
    state.online.resumableMatch = null;
    renderAll();
  });
}

function renderVeraOnlineCoverPanelHtml(opts: {
  imgId: string;
  captionId?: string;
  panelClass: string;
  captionPaddingClass?: string;
}): string {
  return `
    <div class="vera-online-cover relative shrink-0 min-h-0 overflow-hidden border-b md:border-b-0 md:border-r border-[#52a0f2]/30 bg-[#040c1a] select-none ${opts.panelClass}">
      <img
        id="${opts.imgId}"
        src="${ART.onlineCover}"
        draggable="false"
        alt="${esc(
          L(
            'Special Agent Tanya — VERA 20000 Online cover art',
            '谭雅特工 — VERA 20000 Online 封面插画',
            'Spezialagentin Tanya — Titelbild für VERA 20000 Online',
            'สายลับพิเศษทันย่า — ภาพปก VERA 20000 Online',
            'Đặc vụ Tanya — Ảnh bìa VERA 20000 Online'
          )
        )}"
        class="w-full h-full md:absolute md:inset-0 object-cover object-[center_8%] md:object-top"
      />
      <div class="vera-online-cover-scrim absolute inset-0 pointer-events-none"></div>
      <div class="absolute inset-x-0 bottom-0 ${opts.captionPaddingClass || 'p-4'} pointer-events-none flex items-end justify-between gap-2">
        <div${opts.captionId ? ` id="${opts.captionId}"` : ''} class="hidden md:block text-[11px] font-medium text-[#d8ecff]/90 drop-shadow-[0_1px_4px_rgba(0,0,0,0.9)]">
          ${esc(
            L(
              'Ranked Ladder · Global Lobbies · Live Relay',
              '排位天梯 · 全球大厅 · 实时中继',
              'Rangliste · Globale Lobbys · Live-Relay',
              'จัดอันดับ · ล็อบบี้โลก · รีเลย์สด',
              'Xếp hạng · Sảnh toàn cầu · Relay trực tiếp'
            )
          )}
        </div>
      </div>
    </div>
  `;
}

function renderOpenLobbies(stage: HTMLElement): void {
  const t = tr().openLobbies;
  const ou = tr().onlineUi;
  const allLobbies = getDisplayLobbies();
  const rows = getFilteredLobbies();
  const statusAlertsHtml = renderOnlineStatusAlertsHtml();

  if (isLiveOnline() && !state.online.connected) {
    setHtmlPreservingImages(
      stage,
      `
      <div class="w-full max-w-[1040px] mx-auto flex flex-col lg:flex-1 lg:min-h-0 lg:justify-center">
        ${statusAlertsHtml}
        <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
          <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        </div>

        <div id="vera-online-login-screen" class="floating-glass rounded-[6px] lg:flex-1 min-h-0 md:min-h-[360px] lg:min-h-0 lg:max-h-[620px] overflow-hidden flex flex-col md:flex-row">
          ${renderVeraOnlineCoverPanelHtml({
            imgId: 'online-login-cover-art',
            captionId: 'online-login-cover-caption',
            panelClass: 'h-52 md:h-auto md:w-[330px] lg:w-[390px]',
            captionPaddingClass: 'p-4 lg:p-5',
          })}
          <div class="flex-1 min-w-0 min-h-0 overflow-y-auto flex flex-col">
            <div class="my-auto p-6 sm:p-8 lg:p-11 text-left">
              <h2 class="text-2xl sm:text-3xl font-bold text-white tracking-tight title-glow">
                VERA 20000 Online
              </h2>
              <p class="mt-2.5 max-w-md text-[13px] text-[#9ec4ea] leading-relaxed">
                ${esc(
                  L(
                    'Sign in or continue as a guest to browse live lobbies, chat, and play online.',
                    '登录或以访客身份加入，浏览实时公开房间、参与聊天并在线对战。',
                    'Melde dich an oder spiele als Gast, um Live-Lobbys zu durchsuchen, zu chatten und online zu spielen.',
                    'ลงชื่อเข้าใช้หรือเข้าเล่นแบบผู้เยี่ยมชมเพื่อดูห้องสด แชท และแข่งขันออนไลน์',
                    'Đăng nhập hoặc vào nhanh với tư cách khách để duyệt phòng, trò chuyện và đấu trực tuyến.'
                  )
                )}
              </p>

              <div class="mt-6 flex flex-wrap items-center gap-3">
                <button id="empty-lobby-signin" class="btn-amber h-10 px-6 rounded-[4px] text-xs font-bold uppercase tracking-wider cursor-pointer">${esc(ou.signInBtn)}</button>
                <button id="empty-lobby-guest" class="btn-cobalt h-10 px-6 rounded-[4px] text-xs font-bold uppercase tracking-wider cursor-pointer">${esc(ou.playAsGuestBtn)}</button>
              </div>
            </div>
          </div>
        </div>
      </div>
    `
    );

    document.getElementById('empty-lobby-signin')?.addEventListener('click', () => openOnlineAuthModal());
    document.getElementById('empty-lobby-guest')?.addEventListener('click', () => {
      void performSignIn({ mode: 'guest', nickname: state.user.name });
    });
    wireOnlineStatusAlerts(stage);
    return;
  }

  if (isLiveOnline() && allLobbies.length === 0) {
    const st = state.online.stats;
    const watchCount = state.online.liveMatches.length;
    const statusStatsHtml = st
      ? `
        <span class="text-[#44678e]">·</span>
        <span><strong class="font-semibold text-[#cde6ff]">${st.online}</strong> ${esc(L('online', '在线', 'online', 'ออนไลน์', 'trực tuyến'))}</span>
        <span class="text-[#44678e]">·</span>
        <span><strong class="font-semibold text-[#cde6ff]">${st.inGame}</strong> ${esc(L('in game', '对局中', 'im Spiel', 'กำลังเล่น', 'trong trận'))}</span>
      `
      : '';
    const secondaryLinksHtml = `
      <button id="empty-lobby-chat" class="ghost-action h-7 px-2.5 cursor-pointer">${esc(L('Global Chat', '全球聊天', 'Globaler Chat', 'แชทโลก', 'Chat chung'))}</button><span class="text-[#3e5f85]">·</span>
      ${
        watchCount > 0
          ? `<button id="empty-lobby-watch" class="ghost-action h-7 px-2.5 text-[#7ec6ff] cursor-pointer">${esc(L(`Watch Live (${watchCount})`, `观战直播 (${watchCount})`, `Live zuschauen (${watchCount})`, `ชมสด (${watchCount})`, `Xem trực tiếp (${watchCount})`))}</button><span class="text-[#3e5f85]">·</span>`
          : ''
      }
      <button id="empty-lobby-skirmish" class="ghost-action h-7 px-2.5 cursor-pointer">${esc(tr().nav.skirmish)}</button>
      <span class="text-[#3e5f85]">·</span>
      <button id="empty-lobby-direct" class="ghost-action h-7 px-2.5 cursor-pointer">${esc(L('Launch Directly', '直接启动游戏', 'Direkt starten', 'เปิดเกมโดยตรง', 'Mở game trực tiếp'))}</button>
    `;

    setHtmlPreservingImages(
      stage,
      `
      ${statusAlertsHtml}
      <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        <button id="empty-lobby-refresh" class="ghost-action h-8 px-2.5 inline-flex items-center gap-1.5 text-xs font-medium text-[#9ec4ea] hover:text-white cursor-pointer">
          <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"></path><path d="M3 3v5h5"></path><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"></path><path d="M16 16h5v5"></path></svg>
          <span>${esc(tr().engineUi.refreshBtn)}</span>
        </button>
      </div>

      <div class="floating-glass rounded-[6px] flex-1 min-h-[300px] lg:max-h-[820px] p-8 flex flex-col items-center justify-center text-center">
        <div class="flex flex-wrap items-center justify-center gap-2 text-xs text-[#8cb6df] mb-4">
          <span class="inline-flex items-center gap-1.5 text-[#d8eeff] font-medium">
            <span class="w-2 h-2 rounded-full bg-[#36e388] shadow-[0_0_8px_rgba(54,227,136,0.85)]"></span>
            <span>VERA 20000 Online</span>
          </span>
          ${statusStatsHtml}
        </div>

        <h2 class="text-xl sm:text-2xl font-bold text-white tracking-tight">
          ${esc(
            state.online.initialSnapshotPending
              ? L('Loading open lobbies…', '正在加载开放房间…', 'Offene Lobbys werden geladen…', 'กำลังโหลดห้องที่เปิดอยู่…', 'Đang tải danh sách phòng mở…')
              : L('No open lobbies right now', '当前暂无开放大厅', 'Aktuell keine offenen Lobbys', 'ยังไม่มีห้องที่เปิดอยู่ในขณะนี้', 'Hiện chưa có phòng mở nào')
          )}
        </h2>
        <p class="mt-2 max-w-md text-[13px] text-[#8eb5dc] leading-relaxed">
          ${esc(
            L(
              'Host a room to get a match started, or queue for Quick Match.',
              '创建一个房间发起对局，或直接进入快速匹配。',
              'Erstelle einen Raum für ein Match oder starte die Schnellspiel-Suche.',
              'สร้างห้องเพื่อเริ่มการแข่งขัน หรือเข้าคิวจับคู่ด่วนทันที',
              'Tạo phòng để bắt đầu trận mới hoặc tìm trận Đấu Nhanh.'
            )
          )}
        </p>

        <div class="mt-6 flex flex-wrap items-center justify-center gap-3">
          <button id="empty-lobby-create" class="btn-amber h-10 px-6 rounded-[4px] text-xs font-bold uppercase tracking-wider cursor-pointer">${esc(t.createLobby)}</button>
          <button id="empty-lobby-qm" class="btn-cobalt h-10 px-6 rounded-[4px] text-xs font-bold uppercase tracking-wider cursor-pointer">${esc(tr().subNav.quickmatch)}</button>
        </div>

        <div class="mt-5 flex flex-wrap items-center justify-center gap-1 text-xs text-[#7ea4cc]">
          ${secondaryLinksHtml}
        </div>
      </div>
    `
    );

    document.getElementById('empty-lobby-refresh')?.addEventListener('click', () => {
      void refreshLobbySnapshot()
        .then((snap) => {
          applyLobbySnapshot(snap);
          showToast(L('Live lobbies refreshed', '大厅列表已刷新', 'Live-Lobbys aktualisiert', 'รีเฟรชรายการห้องสดแล้ว', 'Đã làm mới danh sách phòng'), 'success');
        })
        .catch((e) => showToast(String(e), 'warning'));
    });
    document.getElementById('empty-lobby-create')?.addEventListener('click', () => openCreateRoomModal());
    document.getElementById('empty-lobby-qm')?.addEventListener('click', () => setSubTab('quickmatch'));
    document.getElementById('empty-lobby-watch')?.addEventListener('click', () => setSubTab('watch'));
    document.getElementById('empty-lobby-chat')?.addEventListener('click', () => toggleChatDrawer(true));
    document.getElementById('empty-lobby-skirmish')?.addEventListener('click', () => setTopSection('skirmish', 'skirmish'));
    document.getElementById('empty-lobby-direct')?.addEventListener('click', () => void triggerRealDirectLaunch());
    wireOnlineStatusAlerts(stage);
    return;
  }

  const sel = rows.find((r) => r.id === state.selectedRoomId) || rows[0] || allLobbies[0];
  if (sel) state.selectedRoomId = sel.id;
  const map = MAPS[sel.mapId] || MAPS.heck;
  const mText = sel.rawMapName
    ? { ...mapText(map.id), name: sel.rawMapName }
    : mapText(map.id);
  state.lastMapId = sel.mapId;
  const previewIdx = buildCurrentMapPreviewIndex();
  const isDemoRoom = !sel.rawMapName;
  const selPrev = resolvePreviewForMapName(sel.rawMapName || mText.name, map, previewIdx, {
    fullSize: true,
    warmLocal: true,
    allowFeaturedFallback: isDemoRoom,
  });
  const animateLobbyFade = Boolean(selPrev.src) && selPrev.src !== lastLobbyMapImgSrc;
  lastLobbyMapImgSrc = selPrev.src || '';
  const selMapPlayers =
    selPrev.localMap?.maxPlayers ||
    selPrev.onlineMap?.players ||
    (isDemoRoom ? map.capacity : sel.maxUsers);
  const selMetaParts: string[] = [];
  if (selMapPlayers > 0) selMetaParts.push(`${selMapPlayers} ${t.playersWord}`);
  if (selPrev.localMap?.theater) {
    selMetaParts.push(tr().theaters[selPrev.localMap.theater] || selPrev.localMap.theater);
  } else if (isDemoRoom) {
    selMetaParts.push(tr().theaters[map.theater] || map.theater);
  } else if (selPrev.onlineMap?.byteLength) {
    selMetaParts.push(formatBytes(selPrev.onlineMap.byteLength));
  }
  if (selPrev.localMap) {
    selMetaParts.push(L('Installed', '已安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'));
  } else if (selPrev.onlineMap) {
    selMetaParts.push(L('Online Library', '在线地图库', 'Online-Bibliothek', 'คลังออนไลน์', 'Thư viện online'));
  } else if (isDemoRoom) {
    selMetaParts.push(mText.author);
  } else {
    selMetaParts.push(L('Custom Map', '自定义地图', 'Eigene Karte', 'แผนที่กำหนดเอง', 'Bản đồ tùy chỉnh'));
  }
  const selCanDownload = Boolean(
    isTauriRuntime() && selPrev.onlineMap && !selPrev.localMap && !selPrev.onlineMap.installed
  );
  const selDownloading = Boolean(
    selPrev.onlineMap && state.online.downloadingSha.has(selPrev.onlineMap.sha256)
  );
  const selCanExpand = Boolean(selPrev.localMap || selPrev.onlineMap || isDemoRoom);
  const selShowSpawnsBtn = !selPrev.isWeb && selPrev.spawns.length > 0;

  const isCurrent = hasActiveRoom() && state.activeRoom.id === sel.id;
  const selQueueKey = sel.roomId || sel.id;
  const isQueued = state.queuedRunningIds.has(selQueueKey) || state.queuedRunningIds.has(sel.id);
  const primaryCtaLabel =
    sel.status === 'open'
      ? sel.isBotTakeover
        ? state.online.botTakeoverPending
          ? L('Taking Over…', '正在接管房主…', 'Übernehme Host…', 'กำลังรับช่วงโฮสต์…', 'Đang nhận quyền chủ…')
          : L('Join & Take Over', '加入并接管房主', 'Beitreten & Host übernehmen', 'เข้าร่วมและรับช่วงโฮสต์', 'Vào phòng & Làm chủ')
        : isCurrent
          ? t.returnToLobby
          : sel.mod
            ? t.requiresMod
            : t.joinLobby
      : sel.status === 'watch'
        ? t.watchStream
        : isQueued
          ? t.leaveQueue
          : t.queueForMatch;
  const primaryCtaDisabled = Boolean(sel.isBotTakeover && state.online.botTakeoverPending);

  setHtmlPreservingImages(
    stage,
    `
    ${statusAlertsHtml}
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
      <div class="flex items-center gap-4 text-xs text-[#b8d8f8]">
        <label class="flex items-center gap-1.5 cursor-pointer hover:text-white">
          <input id="chk-hide-full" type="checkbox" ${state.lobbyFilter.hideFull ? 'checked' : ''} class="accent-[#48a8ff]" />
          ${esc(t.hideFull)}
        </label>
        <label class="flex items-center gap-1.5 cursor-pointer hover:text-white">
          <input id="chk-hide-locked" type="checkbox" ${state.lobbyFilter.hideLocked ? 'checked' : ''} class="accent-[#48a8ff]" />
          ${esc(t.hideLocked)}
        </label>
      </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-7 floating-glass rounded-[4px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <div class="shrink-0 p-2.5 flex items-center gap-2 border-b border-[#52a0f2]/28 bg-[#050d1c]/55">
          <div class="relative flex-1 min-w-0">
            <input id="lobby-filter-input" value="${esc(state.lobbyFilter.search)}" placeholder="${esc(t.filterPlaceholder)}" class="sc-input w-full h-8 pl-3 pr-8 rounded-[2px] text-xs" />
            <svg class="w-3.5 h-3.5 text-[#72a4dc] absolute right-2.5 top-1/2 -translate-y-1/2 pointer-events-none" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"></polygon></svg>
          </div>
          <select id="lobby-cat-select" class="sc-input h-8 px-2.5 rounded-[2px] text-xs w-auto min-w-[9rem] cursor-pointer">
            <option value="all" ${state.lobbyFilter.category === 'all' ? 'selected' : ''}>${esc(t.allLobbies)}</option>
            <option value="open" ${state.lobbyFilter.category === 'open' ? 'selected' : ''}>${esc(t.openRooms)}</option>
            <option value="ranked" ${state.lobbyFilter.category === 'ranked' ? 'selected' : ''}>${esc(t.rankedOnly)}</option>
            <option value="watch" ${state.lobbyFilter.category === 'watch' ? 'selected' : ''}>${esc(t.watchLive)}</option>
            <option value="running" ${state.lobbyFilter.category === 'running' ? 'selected' : ''}>${esc(t.runningQueue)}</option>
          </select>
          <button id="refresh-lobbies-btn" class="btn-steel h-8 w-8 rounded-[2px] flex items-center justify-center cursor-pointer shrink-0">
            <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
          </button>
        </div>

        <div class="shrink-0 grid grid-cols-12 gap-2 px-3 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/28 bg-[#061124]/60">
          <div class="col-span-4">${esc(t.colMap)}</div>
          <div class="col-span-4">${esc(t.colLobby)}</div>
          <div class="col-span-1 text-center"><svg class="w-3.5 h-3.5 mx-auto" viewBox="0 0 24 24" fill="currentColor"><path d="M16 11c1.66 0 2.99-1.34 2.99-3S17.66 5 16 5c-1.66 0-3 1.34-3 3s1.34 3 3 3zm-8 0c1.66 0 2.99-1.34 2.99-3S9.66 5 8 5C6.34 5 5 6.34 5 8s1.34 3 3 3zm0 2c-2.33 0-7 1.17-7 3.5V19h14v-2.5c0-2.33-4.67-3.5-7-3.5zm8 0c-.29 0-.62.02-.97.05 1.16.84 1.97 1.97 1.97 3.45V19h6v-2.5c0-2.33-4.67-3.5-7-3.5z"/></svg></div>
          <div class="col-span-2">${esc(t.colHost)}</div>
          <div class="col-span-1 text-right">${esc(t.colPing)}</div>
        </div>

        <div class="flex-1 min-h-0 overflow-y-auto">
          ${
            rows.length === 0
              ? `<div class="py-12 text-center text-xs text-[#7da2cc]">${esc(t.noMatch)}</div>`
              : rows
                  .map((r) => {
                    const m = MAPS[r.mapId] || MAPS.heck;
                    const mt = r.rawMapName ? { ...mapText(m.id), name: r.rawMapName } : mapText(m.id);
                    const isSel = sel && sel.id === r.id;
                    const seated = hasActiveRoom() && state.activeRoom.id === r.id;
                    const qd = state.queuedRunningIds.has(r.roomId || r.id) || state.queuedRunningIds.has(r.id);
                    const rName = localizeRoomTitle(r.name, r.nameZh, r.nameDe);
                    const rowPrev = resolvePreviewForMapName(r.rawMapName || mt.name, m, previewIdx, {
                      fullSize: false,
                      warmLocal: false,
                      allowFeaturedFallback: !r.rawMapName,
                    });
                    return `
                    <div data-lobby-row="${r.id}" class="lobby-row ${isSel ? 'selected' : ''} grid grid-cols-12 gap-2 px-3 py-1.5 items-center cursor-pointer text-xs ${r.status === 'running' ? 'opacity-75' : ''}">
                      <div class="col-span-4 flex items-center gap-2.5 min-w-0">
                        <img src="${esc(rowPrev.src)}" alt="" decoding="sync" ${rowPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(rowPrev.fallbackSrc)}" ${rowPrev.isWeb && rowPrev.onlineSha ? `data-preview-online-sha="${esc(rowPrev.onlineSha)}"` : ''} class="w-11 h-7 object-cover rounded-[2px] border border-[#68b6ff]/50 shrink-0 shadow bg-[#040a14]" />
                        <div class="min-w-0">
                          <div class="flex items-center gap-1 min-w-0">
                            ${r.locked ? `<svg class="w-3 h-3 text-[#f59e0b] shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>` : ''}
                            <span class="${isSel ? 'text-white font-semibold' : 'text-[#e0efff] font-medium'} truncate">${esc(mt.name)}</span>
                          </div>
                          <div class="flex items-center gap-1.5 text-xs leading-tight">
                            <span class="font-mono text-[#84c4ff]">${esc(r.format)}</span>
                            ${r.isBotTakeover ? `<span class="px-1 py-px rounded-[2px] font-mono text-[10px] font-bold uppercase bg-[#0d284d]/90 border border-[#5cb6ff]/50 text-[#8fd4ff]">BOT</span>` : ''}
                            ${r.ranked ? `<span class="text-[#fbbf24]">★</span>` : ''}
                            ${r.status === 'watch' ? `<span class="text-[#ff6b6b] font-mono font-semibold">${esc(t.badgeLive)}</span>` : ''}
                            ${qd ? `<span class="text-[#5ee89c] font-semibold">${esc(t.badgeQueued)}</span>` : ''}
                            ${seated ? `<span class="text-[#5ee89c] font-semibold">${esc(t.badgeSeated)}</span>` : ''}
                          </div>
                        </div>
                      </div>
                      <div class="col-span-4 min-w-0 truncate ${isSel ? 'text-white' : 'text-[#9ac6f2]'}">${esc(rName)}</div>
                      <div class="col-span-1 text-center font-mono tabular-nums ${isSel ? 'text-white font-semibold' : 'text-[#c8e0fa]'}">
                        ${r.status === 'watch' ? `${r.watchers}/${r.maxWatchers}` : `${r.users}/${r.maxUsers}`}
                      </div>
                      <div class="col-span-2 flex items-center gap-1.5 min-w-0 ${isSel ? 'text-white' : 'text-[#b0cef0]'}">
                        ${(() => {
                          const hb = resolvePlayerBadgeForDisplay(r.host);
                          return hb ? renderRankBadgeSvg(hb, 16, { lang: state.lang }) : '';
                        })()}
                        <span class="truncate">${esc(localizeGenericRosterLabel(r.host))}</span>
                      </div>
                      <div class="col-span-1 text-right font-mono tabular-nums ${r.ping < 30 ? 'text-[#5ef0a2]' : 'text-[#f6c453]'}">${r.ping}ms</div>
                    </div>
                  `;
                  })
                  .join('')
          }
        </div>
      </div>

      <div class="lg:col-span-5 floating-glass rounded-[4px] flex flex-col min-h-0 p-3.5 gap-3 overflow-y-auto">
        <div class="grid grid-cols-1 sm:grid-cols-12 gap-3.5 items-start">
          <div class="sm:col-span-6 space-y-2 min-w-0">
            <div class="grid grid-cols-2 gap-1">
              <button id="ins-tab-map" class="inspector-tab ${state.inspectorTab === 'map' ? 'active' : ''} h-7 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(t.tabMap)}</button>
              <button id="ins-tab-mod" class="inspector-tab ${state.inspectorTab === 'mod' ? 'active' : ''} h-7 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(t.tabRules)}</button>
            </div>
            ${
              state.inspectorTab === 'map'
                ? `
              <div class="pt-1 space-y-1.5">
                <div class="text-base font-bold text-white leading-tight">${esc(mText.name)}</div>
                <div class="text-xs text-[#8eb6e0]">${esc(selMetaParts.join(' · '))}</div>
                ${
                  selCanDownload
                    ? `<button id="ins-dl-online-map-btn" type="button" ${selDownloading ? 'disabled' : ''} class="btn-cobalt h-7 px-2.5 mt-1 rounded-[2px] text-[11px] font-bold uppercase cursor-pointer ${selDownloading ? 'opacity-55 cursor-wait' : ''}">${esc(selDownloading ? L('Downloading…', '下载中…', 'Lädt herunter…', 'กำลังดาวน์โหลด…', 'Đang tải…') : L('Download Map', '下载此地图', 'Karte herunterladen', 'ดาวน์โหลดแผนที่', 'Tải bản đồ'))}</button>`
                    : ''
                }
              </div>
            `
                : `
              <div class="pt-0.5 space-y-2 text-xs">
                <div class="text-sm font-bold text-white">${esc(sel.mod || t.officialRuleset)}</div>
                <div class="text-[#8cb2dc]">${esc(t.protocolPin)}</div>
                <div class="space-y-1 pt-1">
                  ${localizeRoomRules(sel.rules, sel.rulesZh, sel.rulesDe)
                    .map(
                      (tag) => `
                    <div class="flex items-center gap-2 text-[#d6eaff]">
                      <span class="w-1.5 h-1.5 rounded-full bg-[#52b4ff]"></span>
                      <span>${esc(tag)}</span>
                    </div>
                  `
                    )
                    .join('')}
                </div>
              </div>
            `
            }
          </div>

          <div class="sm:col-span-6">
            <div class="map-art-frame relative aspect-[16/10] rounded-[3px] overflow-hidden flex items-center justify-center [container-type:size]">
              <div class="relative inline-flex items-center justify-center rounded-[3px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_6px_18px_rgba(0,0,0,0.45)]">
                <img src="${esc(selPrev.src)}" alt="${esc(mText.name)}" decoding="sync" ${selPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(selPrev.fallbackSrc)}" ${selPrev.isWeb && selPrev.onlineSha ? `data-preview-online-sha="${esc(selPrev.onlineSha)}"` : ''} class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animateLobbyFade ? 'map-fade' : ''} ${selPrev.isLoading ? 'opacity-70' : ''}" />
                ${
                  state.showSpawnOverlay && !selPrev.isWeb && selPrev.spawns.length > 0
                    ? selPrev.spawns
                        .map((sp) =>
                          renderRa2SpawnPinHtml({
                            n: sp.n,
                            x: sp.x,
                            y: sp.y,
                            size: 'sm',
                          })
                        )
                        .join('')
                    : ''
                }
              </div>
              ${
                selPrev.isLoading
                  ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(tr().engineUi.renderingHdPreview)}</span></div>`
                  : ''
              }
              <div class="absolute bottom-2 left-2 right-2 flex items-center justify-between gap-1">
                ${
                  selCanExpand
                    ? `<button id="expand-map-btn" class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cce6ff] hover:text-white cursor-pointer" title="${esc(tr().engineUi.expandHdBtn)}">⤢</button>`
                    : `<span></span>`
                }
                ${
                  selShowSpawnsBtn
                    ? `<button id="toggle-spawns-btn" class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cce6ff] hover:text-white cursor-pointer">
                        ${esc(state.showSpawnOverlay ? t.spawnsOn : t.spawnsOff)}
                      </button>`
                    : ''
                }
              </div>
            </div>
          </div>
        </div>

        <div class="flex-1 min-h-0 flex flex-col pt-2 border-t border-[#52a0f2]/25">
          <div class="flex items-center justify-between gap-2 mb-2">
            <span class="text-xs font-bold uppercase tracking-widest text-white">${esc(t.lobbyHeading)}</span>
            <span class="text-xs font-mono text-[#84c4ff]">${esc(localizePreviewOdds(sel.odds, sel.oddsZh, sel.oddsDe))}</span>
          </div>
          <div class="grid grid-cols-3 gap-2 flex-1 min-h-[130px]">
            ${sel.previewTeams
              .map(
                (col) => `
              <div class="team-column rounded-[2px] flex flex-col overflow-hidden">
                <div class="team-column-header px-2.5 py-1.5 text-xs font-semibold text-[#d2e8ff] truncate">${esc(localizePreviewTeamTitle(col.title, col.titleZh, col.titleDe))}</div>
                <div class="p-2 space-y-1.5 text-xs flex-1 overflow-y-auto">
                  ${col.slots
                    .map((slot) => {
                      if (!slot) return `<div class="text-[#5678a0]">${esc(t.openSlot)}</div>`;
                      const sb = resolvePlayerBadgeForDisplay(slot.name, slot.badge, slot.os);
                      const clickable = !isGenericRosterPlaceholder(slot.name);
                      return `
                    <div ${clickable ? `data-lobby-player-card="${esc(slot.name)}"` : ''} class="flex items-center justify-between gap-1 text-[#e2f0ff] ${clickable ? 'cursor-pointer hover:text-white rounded-[2px] px-0.5 -mx-0.5 hover:bg-[#52a0f2]/12 transition-colors' : ''}">
                      <span class="flex items-center gap-1.5 min-w-0">
                        <span class="w-2 h-2 rounded-[1px] shrink-0" style="background:${slot.color}; box-shadow: 0 0 6px ${slot.color};"></span>
                        ${sb ? renderRankBadgeSvg(sb, 17, { lang: state.lang }) : ''}
                        <span class="truncate font-medium">${esc(localizeGenericRosterLabel(slot.name))}</span>
                      </span>
                      ${slot.os ? `<span class="font-mono text-[#7cb6ee] shrink-0">${slot.os.toFixed(0)}</span>` : ''}
                    </div>
                  `;
                    })
                    .join('')}
                </div>
              </div>
            `
              )
              .join('')}
          </div>
        </div>
      </div>
    </div>

    <div class="shrink-0 mt-4 flex flex-wrap items-center gap-3">
      <button id="cta-primary-lobby" ${primaryCtaDisabled ? 'disabled' : ''} class="btn-amber h-11 px-9 rounded-[3px] text-sm font-bold uppercase ${primaryCtaDisabled ? 'opacity-65 cursor-wait' : 'cursor-pointer'}">${esc(primaryCtaLabel)}</button>
      <button id="cta-create-lobby" ${state.online.botTakeoverPending ? 'disabled' : ''} class="btn-cobalt h-11 px-7 rounded-[3px] text-sm font-bold uppercase ${state.online.botTakeoverPending ? 'opacity-65 cursor-wait' : 'cursor-pointer'}">${esc(t.createLobby)}</button>
      ${sel.status === 'open' && !sel.isBotTakeover ? `<button id="cta-spectate-lobby" class="btn-steel h-11 px-5 rounded-[3px] text-xs font-semibold uppercase tracking-wider cursor-pointer">${esc(t.spectate)}</button>` : ''}
    </div>
  `
  );

  (document.getElementById('chk-hide-full') as HTMLInputElement).onchange = () => {
    state.lobbyFilter.hideFull = !state.lobbyFilter.hideFull;
    renderAll();
  };
  (document.getElementById('chk-hide-locked') as HTMLInputElement).onchange = () => {
    state.lobbyFilter.hideLocked = !state.lobbyFilter.hideLocked;
    renderAll();
  };
  (document.getElementById('lobby-filter-input') as HTMLInputElement).oninput = (e) => {
    state.lobbyFilter.search = (e.target as HTMLInputElement).value;
    renderAll();
  };
  (document.getElementById('lobby-cat-select') as HTMLSelectElement).onchange = (e) => {
    state.lobbyFilter.category = (e.target as HTMLSelectElement).value;
    renderAll();
  };
  document.getElementById('refresh-lobbies-btn')!.onclick = () => {
    if (isLiveOnline() && state.online.connected) {
      if (!state.online.catalog) {
        state.online.catalogLastFailedMs = 0;
        void ensureOnlineMapCatalog(false, true);
      }
      void refreshLobbySnapshot()
        .then((snap) => {
          applyLobbySnapshot(snap);
          showToast(
            L(
              'Lobby list refreshed (Protocol v4)',
              '房间列表已刷新（协议 v4）',
              'Lobbyliste aktualisiert (Protokoll v4)'
            ,
              'รีเฟรชรายการล็อบบี้แล้ว (โปรโตคอล v4)',
              'Đã làm mới danh sách phòng (Giao thức v4)'
            ),
            'success'
          );
        })
        .catch((err) => showToast(String(err), 'warning'));
    } else if (isLiveOnline()) {
      state.online.catalogLastFailedMs = 0;
      void refreshOnlinePublicData().then(() =>
        showToast(L('Server status refreshed', '服务器状态已刷新', 'Serverstatus aktualisiert', 'รีเฟรชสถานะเซิร์ฟเวอร์แล้ว', 'Đã làm mới trạng thái máy chủ'), 'success')
      );
    } else {
      showToast(
        L(
          'Lobby list refreshed (Protocol v4)',
          '房间列表已刷新（协议 v4）',
          'Lobbyliste aktualisiert (Protokoll v4)'
        ,
          'รีเฟรชรายการล็อบบี้แล้ว (โปรโตคอล v4)',
          'Đã làm mới danh sách phòng (Giao thức v4)'
        ),
        'success'
      );
    }
  };
  document.getElementById('ins-tab-map')!.onclick = () => {
    state.inspectorTab = 'map';
    renderAll();
  };
  document.getElementById('ins-tab-mod')!.onclick = () => {
    state.inspectorTab = 'mod';
    renderAll();
  };
  const expandMapBtn = document.getElementById('expand-map-btn');
  if (expandMapBtn) {
    expandMapBtn.onclick = () => {
      if (selPrev.localMap) {
        if (selPrev.isWeb && selPrev.onlineMap) {
          openOnlineMapLightbox(selPrev.onlineMap);
        } else {
          openLocalMapLightbox(
            selPrev.localMap,
            selPrev.localMap.path,
            state.hdPreviews[selPrev.localMap.path] || null
          );
        }
      } else if (selPrev.onlineMap) {
        openOnlineMapLightbox(selPrev.onlineMap);
      } else if (isDemoRoom) {
        openMapLightbox(map.id, false);
      }
    };
  }
  document.getElementById('ins-dl-online-map-btn')?.addEventListener('click', () => {
    if (selPrev.onlineMap) {
      void downloadOnlineCatalogMapEntry(selPrev.onlineMap, {});
    }
  });
  const toggleSpawnsBtn = document.getElementById('toggle-spawns-btn');
  if (toggleSpawnsBtn) {
    toggleSpawnsBtn.onclick = () => {
      state.showSpawnOverlay = !state.showSpawnOverlay;
      renderAll();
    };
  }
  wirePreviewFallbackImages(stage);
  document.getElementById('cta-primary-lobby')!.onclick = () => triggerLobbyPrimary(sel.id);
  document.getElementById('cta-create-lobby')!.onclick = () => openCreateRoomModal();
  document.getElementById('cta-spectate-lobby')?.addEventListener('click', () => joinAsSpectator(sel.id));

  stage.querySelectorAll<HTMLElement>('[data-lobby-row]').forEach((row) => {
    row.onclick = () => {
      state.selectedRoomId = row.dataset.lobbyRow!;
      renderAll();
    };
    row.ondblclick = () => triggerLobbyPrimary(row.dataset.lobbyRow!);
  });
  stage.querySelectorAll<HTMLElement>('[data-lobby-player-card]').forEach((el) => {
    el.onclick = () => {
      const target = el.dataset.lobbyPlayerCard!;
      const selfName = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
      if (selfName && target.toLowerCase() === selfName.toLowerCase()) {
        setTopSection('multiplayer', 'profile');
      } else {
        openPlayerCard(target);
      }
    };
  });
  wireOnlineStatusAlerts(stage);
}

let activeTeamDragCleanup: (() => void) | null = null;

function wireTeamDragAndDrop(
  root: HTMLElement,
  rowAttr: string,
  zoneAttr: string,
  onMoveSeat: (seatId: string, targetTeam: number) => void
): void {
  activeTeamDragCleanup?.();
  activeTeamDragCleanup = null;

  const zones = Array.from(root.querySelectorAll<HTMLElement>(`[${zoneAttr}]`));
  const clearAllOver = () => zones.forEach((z) => z.classList.remove('drag-over'));

  const findDropZone = (x: number, y: number): HTMLElement | null => {
    if (typeof document.elementFromPoint === 'function') {
      const hit = document.elementFromPoint(x, y) as HTMLElement | null;
      const matched = hit?.closest<HTMLElement>(`[${zoneAttr}]`) || null;
      if (matched && zones.includes(matched)) return matched;
    }
    for (const z of zones) {
      const rect = z.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0 && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom) {
        return z;
      }
    }
    return null;
  };

  root.querySelectorAll<HTMLElement>(`[${rowAttr}]`).forEach((row) => {
    row.addEventListener('pointerdown', (downEvent) => {
      if (downEvent.button !== 0) return;
      const targetEl = downEvent.target as HTMLElement | null;
      if (targetEl?.closest('select, button, input, option, a')) return;
      const seatId = row.getAttribute(rowAttr);
      if (!seatId) return;

      activeTeamDragCleanup?.();

      const startX = downEvent.clientX;
      const startY = downEvent.clientY;
      const rect = row.getBoundingClientRect();
      const offsetX = startX - rect.left;
      const offsetY = startY - rect.top;
      const pointerId = downEvent.pointerId;
      let dragging = false;
      let ghost: HTMLElement | null = null;
      let hoveredZone: HTMLElement | null = null;

      const updateHover = (x: number, y: number) => {
        const nextZone = findDropZone(x, y);
        if (nextZone !== hoveredZone) {
          hoveredZone?.classList.remove('drag-over');
          hoveredZone = nextZone;
          hoveredZone?.classList.add('drag-over');
        }
      };

      const startDrag = (x: number, y: number) => {
        dragging = true;
        row.classList.add('is-dragging');
        document.body.classList.add('is-dragging-seat');
        ghost = row.cloneNode(true) as HTMLElement;
        ghost.removeAttribute('id');
        ghost.removeAttribute(rowAttr);
        ghost.querySelectorAll('[id]').forEach((el) => el.removeAttribute('id'));
        ghost.setAttribute('aria-hidden', 'true');
        ghost.classList.remove('is-dragging');
        ghost.classList.add('roster-drag-ghost');
        if (rect.width > 0) ghost.style.width = `${rect.width}px`;
        if (rect.height > 0) ghost.style.height = `${rect.height}px`;
        ghost.style.transform = `translate3d(${x - offsetX}px, ${y - offsetY}px, 0) scale(1.015)`;
        document.body.appendChild(ghost);
        updateHover(x, y);
      };

      const onMove = (e: PointerEvent) => {
        if (e.pointerId !== pointerId) return;
        if (!dragging) {
          if (Math.hypot(e.clientX - startX, e.clientY - startY) < 4) return;
          startDrag(e.clientX, e.clientY);
        } else if (ghost) {
          ghost.style.transform = `translate3d(${e.clientX - offsetX}px, ${e.clientY - offsetY}px, 0) scale(1.015)`;
          updateHover(e.clientX, e.clientY);
        }
      };

      const cleanup = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        window.removeEventListener('pointercancel', onCancel);
        window.removeEventListener('blur', onCancel);
        window.removeEventListener('keydown', onKeyDown);
        row.classList.remove('is-dragging');
        document.body.classList.remove('is-dragging-seat');
        ghost?.remove();
        ghost = null;
        hoveredZone = null;
        clearAllOver();
        if (activeTeamDragCleanup === cleanup) activeTeamDragCleanup = null;
      };

      const onUp = (e: PointerEvent) => {
        if (e.pointerId !== pointerId) return;
        const wasDragging = dragging;
        const dropZone = wasDragging ? findDropZone(e.clientX, e.clientY) || hoveredZone : null;
        cleanup();
        if (wasDragging && dropZone) {
          const targetTeam = Number(dropZone.getAttribute(zoneAttr));
          if (Number.isInteger(targetTeam) && targetTeam >= 0) {
            onMoveSeat(seatId, targetTeam);
          }
        }
      };

      const onCancel = () => cleanup();
      const onKeyDown = (e: KeyboardEvent) => {
        if (e.key === 'Escape') cleanup();
      };

      activeTeamDragCleanup = cleanup;
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      window.addEventListener('pointercancel', onCancel);
      window.addEventListener('blur', onCancel);
      window.addEventListener('keydown', onKeyDown);
    });
  });
}

function renderRoomStudio(stage: HTMLElement): void {
  const r = state.activeRoom;
  if (!hasActiveRoom()) {
    setSubTab('lobbies');
    return;
  }
  const t = tr().room;
  const liveRoom = isLiveOnline() && state.online.connected && state.online.room.inRoom;
  const rm = state.online.room;
  const isHost = !liveRoom || rm.isHost;
  const map = MAPS[r.mapId] || MAPS.heck;
  const roomPreview = getActiveRoomMapPreview(map);
  const liveMeta = (rm.hostOptions?.map_metadata || {}) as Record<string, unknown>;
  const liveMapName = liveRoom
    ? String(liveMeta.display_name || rm.localMapProbe?.displayName || roomPreview.localEntry?.name || mapText(map.id).name)
    : rm.localMapPath && roomPreview.localEntry
      ? roomPreview.localEntry.name
      : mapText(map.id).name;
  const mText = { ...mapText(map.id), name: liveMapName };
  const roomMapCap = rm.localMapPath && roomPreview.localEntry ? roomPreview.localEntry.maxPlayers : map.capacity;
  const roomMapTheater = rm.localMapPath && roomPreview.localEntry ? roomPreview.localEntry.theater : map.theater;
  const roomMode = getActiveRoomMode();
  const roomOnlineMode = resolveOnlineGameModeForEdition(
    roomMode.id,
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  const availableRoomModes = getAvailableOnlineModesForEdition(
    state.engine.liveProbeJson,
    rm.roomEdition
  );
  const roomModeOptions = availableRoomModes.some((m) => m.id === roomMode.id)
    ? availableRoomModes
    : [...availableRoomModes, roomOnlineMode];
  const odds = computeRoomOdds();
  const humanSeats = r.seats.filter((s) => !s.isAi);
  const verifiedCount = liveRoom
    ? humanSeats.filter((s) => rm.readyMap[s.name] || s.isHost).length
    : r.seats.length;
  const myNick = state.online.nickname || state.user.name;
  const missingRoomMap =
    liveRoom &&
    !isHost &&
    typeof liveMeta.source_sha256 === 'string' &&
    liveMeta.source_sha256.length === 64 &&
    rm.mapStatusMap[myNick] === 0;
  // A guest whose game could not probe the room (an older build, or the rules download failed)
  // stays unready, and the host cannot start, until a probe succeeds.
  const roomProbeError = liveRoom && !isHost && rm.roomProbe && !rm.roomProbe.result ? rm.roomProbe.error : '';
  const startOccupants: Record<number, RoomSeat[]> = {};
  r.seats.forEach((s) => {
    if (s.start > 0) {
      if (!startOccupants[s.start]) startOccupants[s.start] = [];
      startOccupants[s.start].push(s);
    }
  });
  const roomOpenSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
  const roomAiCount = r.seats.filter((s) => s.isAi).length;
  const roomSeatViews: TeamSeatView[] = r.seats.map((s) => ({
    isAi: s.isAi,
    team: r.teamsCount > 0 ? s.team : -1,
  }));
  const roomUnclosedTotal = r.seats.length + roomOpenSeats;
  const roomSeatCounts: SeatCounts = {
    open: roomOpenSeats,
    closed: Math.max(0, r.closedSeats),
    ai: roomAiCount,
    closable: roomUnclosedTotal > 2,
    aiAllowed: roomOnlineMode.allowsAi,
  };
  const roomSpawns = getActiveRoomSpawns();
  const roomTeamDisabled = !isHost || roomMode.class === 'FreeForAll' || roomMode.class === 'Cooperative';
  const roomMaxCap = roomMode.setup_player_limit ?? 30;
  const roomTeamOptions = [2, 3, 4, 5, 6, 8, 10, 12, 15, ...(roomMode.must_ally ? [] : [0])];
  const startsNeeded = (() => {
    if (r.teamsCount >= 2 && roomMode.shared_start_positions) {
      return countStartsNeeded(roomSeatViews.map((s) => s.team));
    }
    const seenSharedStarts = new Set<number>();
    let total = 0;
    for (const s of r.seats) {
      if (!s.isAi && s.start > 0 && roomMode.shared_start_positions) {
        if (!seenSharedStarts.has(s.start)) {
          seenSharedStarts.add(s.start);
          total += 1;
        }
      } else {
        total += 1;
      }
    }
    return total;
  })();
  const roomSharesBases =
    r.teamsCount >= 2 && roomMode.shared_start_positions && r.seats.length > roomMapCap && startsNeeded <= roomMapCap;
  const roomOverStartCap = r.seats.length > roomMapCap && startsNeeded > roomMapCap;
  const activeRulesCount =
    (r.options.bans.yuri ? 1 : 0) +
    (r.options.bans.france ? 1 : 0) +
    (r.options.bans.spy ? 1 : 0) +
    (r.options.bans.stolenTech ? 1 : 0) +
    (r.options.superweaponLimit >= 2 ? 1 : 0) +
    (r.options.upgradeCrateLimit >= 2 ? 1 : 0) +
    (r.options.terrainDeformation ? 1 : 0) +
    (r.options.buildingQueue ? 1 : 0) +
    (!r.allowSpectators ? 1 : 0);

  const groups =
    r.teamsCount === 0
      ? [{ idx: -1, title: t.ffa, seats: r.seats, cap: r.maxUsers }]
      : Array.from({ length: r.teamsCount }, (_, i) => ({
          idx: i,
          title: t.teamTitle(i + 1),
          seats: r.seats.filter((s) => s.team === i),
          cap: Math.ceil(r.maxUsers / r.teamsCount),
        }));

  const mySeat = r.seats.find((s) => s.isMe);
  const myInQueue =
    r.queue.some((q) => q.isMe || q.name.toLowerCase() === myNick.toLowerCase()) ||
    r.spectatorQueue.some((n) => n.toLowerCase() === myNick.toLowerCase());
  const canSpectate = r.allowSpectators && roomMode.observers_allowed;
  const renderRoomSwitch = (attr: string, label: string, checked: boolean, disabled = false) => `
    <div ${disabled ? '' : attr} class="flex items-center justify-between gap-2 py-0.5 ${disabled ? 'opacity-45 cursor-not-allowed' : 'cursor-pointer'}">
      <span class="text-[#d8ecff] truncate">${esc(label)}</span>
      <div class="glow-switch shrink-0 ${checked ? 'on' : ''}"><div class="glow-switch-knob"></div></div>
    </div>
  `;

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <div>
        <div class="flex items-center gap-2.5">
          <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(localizeRoomTitle(r.name, r.nameZh, r.nameDe))}</h1>
          ${liveRoom ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#0b2a1c]/85 border border-[#36e388]/50 text-[#5ef0a2]">LIVE · ${esc(lobbyHostLabel())}</span>` : ''}
          ${rm.isQuickMatch ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#241b07] border border-[#f59e0b]/50 text-[#fbbf24]">${esc(L('QUICK MATCH', '快速匹配', 'SCHNELLSPIEL', 'จับคู่ด่วน', 'ĐẤU NHANH'))}</span>` : ''}
          ${rm.mapUploading ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#241b07] border border-[#f59e0b]/50 text-[#fbbf24]">${esc(L('Uploading map…', '上传地图中…', 'Karte wird hochgeladen…', 'กำลังอัปโหลดแผนที่…', 'Đang tải bản đồ lên…'))}</span>` : ''}
          ${rm.mapDownloading ? `<span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#0d223c] border border-[#58b4ff]/50 text-[#7cc4ff]">${esc(L('Downloading map…', '下载地图中…', 'Karte wird geladen…', 'กำลังดาวน์โหลดแผนที่…', 'Đang tải bản đồ về…'))}</span>` : ''}
        </div>
        <p class="text-xs mt-1.5 flex items-center gap-2 drop-shadow">
          <span class="text-[#7ec6ff] font-semibold">${esc(odds.label)}</span>
          <span class="text-[#5a80ac]">·</span>
          <span class="${odds.ranked ? 'text-[#fbbf24]' : 'text-[#a2c4e8]'}">${esc(odds.reason)}</span>
        </p>
      </div>
      <div class="flex items-center gap-2 shrink-0">
        ${
          !state.engine.running && ((liveRoom && Boolean(rm.activeMatchId)) || Boolean(state.online.resumableMatch))
            ? `<button id="room-resume-match-btn" class="btn-amber h-8 px-3 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
                L('Resume Match', '重连恢复对局', 'Match fortsetzen', 'กลับเข้าแมตช์ต่อ', 'Vào lại trận')
              )}</button>`
            : ''
        }
        <button id="room-copy-invite-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer text-[#a8d4ff] hover:text-white">${esc(
          L('Copy Discord Invite', '复制 Discord 邀请', 'Discord-Einladung kopieren', 'คัดลอกคำเชิญ Discord', 'Sao chép lời mời Discord')
        )}</button>
      </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-7 floating-glass rounded-[5px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <!-- Quiet, uncluttered header bar: it wraps onto a second row rather than hide tools in a narrow window -->
        <div id="room-team-bar" class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5">
          <div class="flex flex-wrap items-center gap-1">
            <select id="room-teams-sel" ${roomTeamDisabled ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[5.8rem] pl-2 text-xs font-semibold text-white shrink-0 cursor-pointer ${roomTeamDisabled ? 'opacity-45' : ''}">
              ${roomTeamOptions
                .map((n) => {
                  const lbl =
                    n === 0
                      ? t.ffa
                      : n === 2
                        ? t.teams2
                        : n === 3
                          ? t.teams3
                          : n === 4
                            ? t.teams4
                            : L(`${n} Teams`, `${n} 队`, `${n} Teams`, `${n} ทีม`, `${n} Đội`);
                  return `<option value="${n}" ${r.teamsCount === n ? 'selected' : ''}>${esc(lbl)}</option>`;
                })
                .join('')}
            </select>
            <span class="text-[#3f648d] text-xs shrink-0">·</span>
            <select id="room-max-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[4.8rem] pl-2 text-xs font-mono text-[#a8ccee] shrink-0 cursor-pointer ${!isHost ? 'opacity-45' : ''}">
              ${Array.from({ length: Math.max(1, roomMaxCap - 1) }, (_, i) => i + 2)
                .map((n) => `<option value="${n}" ${r.maxUsers === n ? 'selected' : ''}>${esc(t.maxN(n))}</option>`)
                .join('')}
            </select>
            ${r.closedSeats > 0 ? `<span class="ml-1 text-[11px] font-mono text-[#fbbf24] whitespace-nowrap shrink-0">${esc(tr().teamTools.closedSeatsBadge(r.closedSeats))}</span>` : ''}
            ${roomSharesBases ? `<span class="ml-1 text-[11px] font-mono text-[#5ef0a2] whitespace-nowrap shrink-0">${esc(t.sharedBases)}</span>` : ''}
            ${roomOverStartCap ? `<span class="ml-1 text-[11px] font-mono text-[#fbbf24] whitespace-nowrap shrink-0">${esc(t.tooManyStarts(startsNeeded, roomMapCap))}</span>` : ''}
          </div>
          <div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-auto">
            <button id="room-balance-btn" ${!isHost || roomMode.class === 'Cooperative' ? 'disabled' : ''} title="${esc(t.balanceOs)}" class="ghost-action h-7 px-2 text-xs font-medium whitespace-nowrap shrink-0 cursor-pointer ${!isHost || roomMode.class === 'Cooperative' ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Balance', '平衡', 'Ausgleich', 'จัดสมดุล', 'Cân bằng'))}</button>
            <button id="room-starts-btn" ${!isHost ? 'disabled' : ''} title="${esc(t.teamStarts)}" class="ghost-action h-7 px-2 text-xs whitespace-nowrap shrink-0 cursor-pointer ${!isHost ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Starts', '点位', 'Startpos.', 'จุดเกิด', 'Vị trí'))}</button>
            <button id="room-colors-btn" ${!isHost ? 'disabled' : ''} title="${esc(t.teamColors)}" class="ghost-action h-7 px-2 text-xs whitespace-nowrap shrink-0 cursor-pointer ${!isHost ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Colors', '配色', 'Farben', 'สีทีม', 'Màu đội'))}</button>
            ${
              isHost
                ? `<div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-2">
                  ${renderNameSizedSelectHtml(
                    'room-team-menu',
                    tr().teamTools.quickTeamSetup,
                    renderTeamMenuOptionsHtml(roomSeatViews, roomMode.must_ally, roomMode.class === 'Cooperative' ? 0 : 15, false)
                  )}
                  ${renderNameSizedSelectHtml('room-seat-menu', tr().teamTools.bulkSeatActions, renderSeatMenuOptionsHtml(roomSeatCounts))}
                </div>`
                : ''
            }
          </div>
        </div>

        <div class="flex-1 min-h-0 overflow-y-auto px-4 py-2.5 flex flex-col gap-2.5">
          ${groups
            .map((g) => {
              const avg = g.seats.length
                ? (g.seats.reduce((a, s) => a + (s.os ?? 16.67), 0) / g.seats.length).toFixed(1)
                : '—';
              const canJoin = g.idx >= 0 && (!mySeat || mySeat.team !== g.idx) && (Boolean(mySeat) || roomOpenSeats > 0);
              const canAddAiHere = isHost && roomOpenSeats > 0 && roomOnlineMode.allowsAi;
              const isDropTarget = g.idx >= 0 && r.teamsCount > 0;
              return `
              <section class="space-y-1 ${isDropTarget ? 'team-drop-zone' : ''}" ${isDropTarget ? `data-room-team-drop="${g.idx}"` : ''}>
                <div class="flex items-center justify-between pb-1 border-b border-[#52a0f2]/18">
                  <div class="flex items-baseline gap-2.5">
                    <span class="text-[11px] font-bold uppercase tracking-[0.12em] text-[#8bc2f5]">${esc(g.title)}</span>
                    <span class="text-[11px] font-mono text-[#6a90b8]">${g.seats.length}/${g.cap}</span>
                    ${g.seats.length > 0 ? `<span class="text-[11px] font-mono text-[#6a90b8]">${esc(t.avgOs)} ${avg}</span>` : ''}
                  </div>
                  <div class="flex items-center gap-1">
                    ${canJoin ? `<button data-join-team="${g.idx}" class="ghost-action h-6 px-2 text-xs font-medium text-[#7ec6ff] cursor-pointer">${esc(L('Join', '加入', 'Beitreten', 'เข้าร่วม', 'Vào đội'))}</button>` : ''}
                    ${canAddAiHere ? `<button data-add-ai="${g.idx < 0 ? 0 : g.idx}" class="ghost-action h-6 px-2 text-xs cursor-pointer">${esc(L('+ AI', '+ AI', '+ KI', '+ AI', '+ AI'))}</button>` : ''}
                  </div>
                </div>
                <div class="space-y-1 ${g.seats.length === 0 ? 'min-h-[24px]' : ''}">
                  ${g.seats
                    .map((seat) => {
                      const col = getColorByIndex(seat.colorIdx);
                      const aiDiff = seat.aiDifficulty ?? 1;
                      const isReady = !liveRoom || seat.isAi || seat.isHost || rm.readyMap[seat.name];
                      const canEditSeat = isHost || seat.isMe;
                      const canDrag = r.teamsCount > 0 && canEditSeat;
                      const safeSeatId = esc(seat.id);
                      const colorTitle = seat.colorRandom
                        ? L(
                            'Random color (left-click to pick, right-click to toggle)',
                            '随机颜色（左键选色，右键开关随机）',
                            'Zufällige Farbe (Linksklick zum Wählen, Rechtsklick zum Umschalten)'
                          ,
                            'สุ่มสี (คลิกซ้ายเพื่อเลือกสี คลิกขวาเพื่อสลับสุ่ม)',
                            'Màu ngẫu nhiên (chuột trái chọn màu, chuột phải bật/tắt ngẫu nhiên)'
                          )
                        : `${getColorLabel(col)}${canEditSeat ? L(' (right-click for random)', '（右键随机）', ' (Rechtsklick für Zufall)', ' (คลิกขวาเพื่อสุ่ม)', ' (chuột phải để ngẫu nhiên)') : ''}`;
                      const seatBadge = !seat.isAi
                        ? resolvePlayerBadgeForDisplay(seat.name, seat.badge, liveRoom ? null : seat.os)
                        : null;
                      return `
                      <div class="roster-row group h-8 px-3 flex items-center justify-between gap-2.5 ${seat.isMe ? 'is-me' : ''}" style="--seat-color:${col.hex};" ${canDrag ? `data-room-drag-seat="${safeSeatId}"` : ''}>
                        <div class="flex items-center gap-2 min-w-0 flex-1">
                          ${canDrag ? `<span class="text-[#5e84ad]/60 group-hover:text-[#98c6f2] text-[11px] leading-none select-none shrink-0" aria-hidden="true">⋮⋮</span>` : ''}
                          <span class="w-1.5 h-1.5 rounded-full shrink-0 ${isReady ? 'bg-[#36e388]' : 'bg-[#f59e0b]'}" title="${esc(isReady ? L('Ready', '已就绪', 'Bereit', 'พร้อม', 'Sẵn sàng') : L('Syncing', '同步中', 'Synchronisiert', 'กำลังซิงค์', 'Đang đồng bộ'))}"></span>
                          ${seatBadge ? renderRankBadgeSvg(seatBadge, 20, { lang: state.lang }) : ''}
                          ${
                            !seat.isAi
                              ? `<button type="button" data-room-player-card="${esc(seat.name)}" class="font-semibold text-[13.5px] text-[#f2f8ff] hover:text-[#9ad4ff] truncate text-left cursor-pointer transition-colors" title="${esc(
                                  seatBadge
                                    ? `${seat.name} · ${rankBadgeLabel(seatBadge, state.lang)}`
                                    : seat.name
                                )}">${esc(seat.name)}</button>`
                              : `<span class="font-semibold text-[13.5px] text-[#f2f8ff] truncate">${esc(seat.name)}</span>`
                          }
                          ${seat.isHost ? `<span class="text-[10px] font-mono uppercase tracking-wider text-[#72beff] shrink-0">${esc(t.hostBadge)}</span>` : ''}
                          ${seat.isAi ? `<span class="text-[10px] font-mono uppercase tracking-wider text-[#7a9ec4] shrink-0">${esc(L('AI', 'AI', 'KI', 'AI', 'AI'))}</span>` : ''}
                          ${!seat.isAi && seat.os != null ? `<span class="font-mono text-xs text-[#6f96be] shrink-0">${seat.os.toFixed(1)}</span>` : ''}
                        </div>
                        <div class="flex items-center gap-1.5 shrink-0">
                          ${
                            seat.isAi
                              ? `<select data-room-ai-diff="${safeSeatId}" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-[#9ec4e8] cursor-pointer ${!isHost ? 'opacity-50' : ''}">
                                  <option value="2" ${aiDiff === 2 ? 'selected' : ''}>${esc(tr().engineUi.diffEasy)}</option>
                                  <option value="1" ${aiDiff === 1 ? 'selected' : ''}>${esc(tr().engineUi.diffNormal)}</option>
                                  <option value="0" ${aiDiff === 0 ? 'selected' : ''}>${esc(tr().engineUi.diffBrutal)}</option>
                                </select>`
                              : ''
                          }
                          <span class="inline-flex items-center gap-1.5 shrink-0">
                            ${renderFlagSvg(resolveCountryFlagCode(seat.country), { width: 18, height: 12 })}
                            <select data-seat-country="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-2 text-[13px] w-24 xl:w-28 cursor-pointer ${!canEditSeat ? 'opacity-55' : ''}">
                              ${COUNTRIES.map((c) => {
                                const banned = isCountryBannedInRoom(c);
                                const fl = resolveCountryFlagCode(c);
                                return `<option value="${c}"${fl ? ` data-flag="${fl}"` : ''} ${seat.country === c ? 'selected' : ''} ${banned ? 'disabled' : ''}>${esc(tr().countries[c] || c)}${banned ? ' ✕' : ''}</option>`;
                              }).join('')}
                            </select>
                          </span>
                          <button type="button" data-seat-color="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="color-dot shrink-0 ${seat.colorRandom ? 'is-random' : ''} ${canEditSeat ? 'cursor-pointer' : 'opacity-60 cursor-default'}" style="background:${seat.colorRandom ? 'rgba(15,32,60,0.85)' : col.hex};" title="${esc(colorTitle)}">${seat.colorRandom ? '?' : ''}</button>
                          ${
                            r.teamsCount > 0
                              ? `<select data-seat-team="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono w-10 cursor-pointer text-[#8ab4de] ${!canEditSeat ? 'opacity-55' : ''}" title="${esc(t.teamTitle(seat.team + 1))}">
                                  ${Array.from({ length: r.teamsCount }, (_, tm) => `<option value="${tm}" ${seat.team === tm ? 'selected' : ''}>${String.fromCharCode(65 + tm)}</option>`).join('')}
                                </select>`
                              : ''
                          }
                          <select data-seat-start="${safeSeatId}" ${!canEditSeat ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono w-14 cursor-pointer text-[#a8ccee] ${!canEditSeat ? 'opacity-55' : ''}">
                            <option value="0" ${seat.start === 0 ? 'selected' : ''}>${esc(t.autoStart)}</option>
                            ${roomSpawns
                              .map((sp) => {
                                const others = (startOccupants[sp.n] || []).filter((o) => o.id !== seat.id);
                                const sharedWithHuman =
                                  !seat.isAi &&
                                  roomMode.shared_start_positions &&
                                  others.some((o) => !o.isAi);
                                return `<option value="${sp.n}" ${seat.start === sp.n ? 'selected' : ''}>#${sp.n}${sharedWithHuman ? '+' : ''}</option>`;
                              })
                              .join('')}
                          </select>
                          ${
                            isHost && seat.isAi
                              ? `<button data-remove-seat="${safeSeatId}" class="opacity-0 group-hover:opacity-80 hover:!opacity-100 text-[#7aa0ca] hover:text-[#ff6b6b] w-5 text-center cursor-pointer text-xs transition-opacity" title="${esc(L('Remove AI', '移除 AI', 'KI entfernen', 'ลบ AI', 'Xóa AI'))}">✕</button>`
                              : isHost && !seat.isMe && !seat.isAi
                                ? `<select data-room-host-action="${safeSeatId}" class="inline-select h-6 w-6 px-0 text-center text-sm leading-none text-[#8cb4de] hover:text-white cursor-pointer" style="background-image:none;padding-right:0;" title="${esc(L('Host seat actions', '房主操作', 'Host-Aktionen', 'คำสั่งจัดการที่นั่ง', 'Thao tác chủ phòng'))}">
                                    <option value="" selected disabled>⋯</option>
                                    ${canSpectate ? `<option value="spec">${esc(t.moveToSpec)}</option>` : ''}
                                    <option value="kick">${esc(t.kick)}</option>
                                    <option value="ban">${esc(t.kickBan5m)}</option>
                                  </select>`
                                : `<span class="w-5 shrink-0"></span>`
                          }
                        </div>
                      </div>
                    `;
                    })
                    .join('')}
                </div>
              </section>
            `;
            })
            .join('')}
        </div>

        <div class="shrink-0 px-4 py-2 border-t border-[#52a0f2]/18 bg-[#040b18]/40 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div class="flex items-center gap-3 flex-wrap min-w-0">
            <div class="flex items-center gap-1.5 flex-wrap">
              <span class="uppercase font-semibold tracking-wider text-[#6e94bc] text-[11px]">${esc(t.spectators)}</span>
              ${
                r.spectators.length === 0
                  ? `<span class="text-[#55779c]">${esc(t.none)}</span>`
                  : r.spectators
                      .map((sp) => {
                        const spBadge = resolvePlayerBadgeForDisplay(sp.name, null, liveRoom ? null : sp.os);
                        const badgeHtml = spBadge ? renderRankBadgeSvg(spBadge, 15, { lang: state.lang }) : '';
                        return isHost && roomOpenSeats > 0
                          ? `<span class="inline-flex items-center gap-1 text-[#c6dff6]">${badgeHtml}<button type="button" data-room-player-card="${esc(sp.name)}" class="hover:text-white cursor-pointer">${esc(sp.name)}</button><button type="button" data-seat-spec="${esc(sp.id)}" class="text-[10px] text-[#7ec6ff] hover:text-white cursor-pointer" title="${esc(L('Give seat', '安排入座', 'Platz geben', 'จัดให้นั่ง', 'Xếp vào ghế'))}">+</button></span>`
                          : `<span class="inline-flex items-center gap-1 text-[#c6dff6]">${badgeHtml}<button type="button" data-room-player-card="${esc(sp.name)}" class="hover:text-white cursor-pointer">${esc(sp.name)}</button></span>`;
                      })
                      .join('<span class="text-[#4a6c94]">·</span>')
              }
            </div>
            ${
              r.queue.length > 0
                ? `<div class="flex items-center gap-1.5 flex-wrap pl-2 border-l border-[#52a0f2]/20">
                    <span class="uppercase font-semibold tracking-wider text-[#7ec6ff] text-[11px]">${esc(t.queueLabel)}</span>
                    ${r.queue
                      .map((q, idx) => {
                        const qb = resolvePlayerBadgeForDisplay(q.name, null, liveRoom ? null : q.os);
                        return `<span class="inline-flex items-center gap-1 font-mono text-[11px] text-[#bfe0ff]">#${idx + 1} ${qb ? renderRankBadgeSvg(qb, 14, { lang: state.lang }) : ''}${esc(q.name)}</span>`;
                      })
                      .join('<span class="text-[#4a6c94]">·</span>')}
                  </div>`
                : ''
            }
          </div>
          <button id="room-spec-toggle" ${mySeat && !canSpectate ? 'disabled' : ''} class="ghost-action h-6 px-2.5 text-xs cursor-pointer ${mySeat && !canSpectate ? 'opacity-40 cursor-not-allowed' : ''}">${esc(
            mySeat
              ? t.moveToSpec
              : roomOpenSeats > 0
                ? t.takeOpenSeat
                : myInQueue
                  ? t.leaveQueue
                  : t.joinQueue
          )}</button>
        </div>
      </div>

      <div class="lg:col-span-5 floating-glass rounded-[5px] flex flex-col min-h-0 overflow-hidden">
        <div class="flex-1 min-h-0 overflow-y-auto p-3.5 flex flex-col gap-3">
          <div class="space-y-1.5 shrink-0">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0 flex items-baseline gap-2">
                <div class="text-sm font-bold text-white truncate" title="${esc(mText.name)}">${esc(mText.name)}</div>
                <span class="text-[11px] font-mono text-[#7ca4cc] shrink-0">${roomMapCap}P · ${esc(tr().theaters[roomMapTheater] || roomMapTheater)}</span>
              </div>
              <button id="room-change-map" ${!isHost ? 'disabled' : ''} class="ghost-action h-7 px-2 text-xs font-semibold text-[#8bc6ff] hover:text-white whitespace-nowrap shrink-0 cursor-pointer ${!isHost ? 'opacity-40 cursor-not-allowed' : ''}">${esc(t.changeMap)}</button>
            </div>

            <div class="map-art-frame group/map relative aspect-[16/10] max-h-[clamp(150px,26vh,310px)] w-full flex items-center justify-center [container-type:size]">
            <div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
              ${(() => {
                const animateFade = roomPreview.isLiveHd && roomPreview.src !== lastRoomMapImgSrc;
                lastRoomMapImgSrc = roomPreview.src;
                return `<img src="${roomPreview.src}" alt="${esc(mText.name)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animateFade ? 'map-fade' : ''} ${roomPreview.isLoading ? 'opacity-65' : ''}" />`;
              })()}
              ${roomPreview.spawns
                .map((sp) => {
                  const occs = startOccupants[sp.n] || [];
                  const primary = occs[0];
                  const shared = occs.length >= 2;
                  const pinLabel = shared ? `${sp.n}+` : String(sp.n);
                  const pinTitle = occs.length
                    ? `#${pinLabel} · ${occs.map((o) => o.name).join(' + ')}`
                    : `#${sp.n}`;
                  return renderRa2SpawnPinHtml({
                    n: sp.n,
                    label: pinLabel,
                    x: sp.x,
                    y: sp.y,
                    attr: `data-pick-start="${sp.n}"`,
                    title: pinTitle,
                    occ: primary
                      ? {
                          hex: getColorByIndex(primary.colorIdx).hex,
                          isSelf: occs.some((o) => o.isMe),
                          name: primary.name,
                        }
                      : null,
                  });
                })
                .join('')}
              <button id="room-expand-map" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(tr().engineUi.expandHdBtn)}">⤢</button>
            </div>
            ${
              roomPreview.isLoading
                ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(tr().engineUi.renderingHdPreview)}</span></div>`
                : ''
            }
          </div>
        </div>

        <div class="recessed-panel rounded-[4px] p-3 space-y-2.5">
          <div class="flex items-center justify-between gap-2 text-xs border-b border-[#52a0f2]/25 pb-1.5">
            <div class="flex items-center gap-1">
              <button id="room-tab-options" type="button" class="px-2 py-0.5 rounded-[2px] text-[11px] font-bold uppercase tracking-wider cursor-pointer transition-colors ${r.optionsTab === 'options' ? 'bg-[#173966]/85 text-white' : 'text-[#7ea4cc] hover:text-white'}">${esc(t.tabOptions)}</button>
              <button id="room-tab-rules" type="button" class="px-2 py-0.5 rounded-[2px] text-[11px] font-bold uppercase tracking-wider cursor-pointer transition-colors inline-flex items-center gap-1 ${r.optionsTab === 'rules' ? 'bg-[#173966]/85 text-white' : 'text-[#7ea4cc] hover:text-white'}">
                <span>${esc(t.tabRules)}</span>
                ${activeRulesCount > 0 ? `<span class="font-mono text-[10px] text-[#7cc8ff]">${activeRulesCount}</span>` : ''}
              </button>
            </div>
            <div class="flex items-center gap-2 shrink-0">
              <select id="room-mode-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-semibold text-[#8bc6ff] cursor-pointer ${!isHost ? 'opacity-50' : ''}" title="${esc(tr().engineUi.gameModeLabel)}">
                ${roomModeOptions.map((m) => `<option value="${m.id}" ${roomMode.id === m.id ? 'selected' : ''}>${esc(tr().gameModes[m.id] || m.label)}</option>`).join('')}
              </select>
              <span class="font-mono text-[11px] text-[#5ef0a2]" title="${esc(t.allVerified(verifiedCount))}">✓ ${verifiedCount}</span>
            </div>
          </div>
          ${
            missingRoomMap
              ? `<div class="p-2.5 rounded-[3px] bg-[#2a1d06]/85 border border-[#f59e0b]/55 flex items-center justify-between gap-2 text-xs text-[#fde68a]">
                  <span>${esc(L('Missing room map locally — download to sync readiness', '本地缺少该房间地图，需下载后才能准备就绪', 'Raumkarte fehlt lokal — zum Bereitmachen herunterladen', 'ยังไม่มีแผนที่ของห้องนี้ในเครื่อง — กรุณาดาวน์โหลดเพื่อซิงค์ความพร้อม', 'Chưa có bản đồ phòng trên máy — hãy tải về để đồng bộ sẵn sàng'))}</span>
                  <button id="room-dl-map-btn" class="btn-amber h-7 px-3 rounded-[3px] font-bold uppercase cursor-pointer shrink-0">${esc(tr().library.download)}</button>
                </div>`
              : ''
          }
          ${
            r.optionsTab === 'options'
              ? `
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 pb-2 border-b border-[#52a0f2]/15 text-xs">
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(t.gameSpeed)}</span>
              <select id="room-speed-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${['90 FPS (VERA)', '60 FPS (Fast)', '45 FPS', '30 FPS', '20 FPS', '15 FPS']
                  .map(
                    (v) =>
                      `<option value="${v}" ${r.options.speed === v ? 'selected' : ''}>${esc(
                        v === '60 FPS (Fast)' ? L('60 FPS (Fast)', '60 FPS（快速）', '60 FPS (Schnell)', '60 FPS (เร็ว)', '60 FPS (Nhanh)') : v
                      )}</option>`
                  )
                  .join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(t.credits)}</span>
              <select id="room-credits-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${[5000, 10000, 15000, 20000, 30000, 50000, 100000].map((v) => `<option value="${v}" ${r.options.credits === v ? 'selected' : ''}>${v.toLocaleString()}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(tr().engineUi.unitsLabel)}</span>
              <select id="room-units-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${[0, 5, 10, 15, 25].map((v) => `<option value="${v}" ${r.options.unitCount === v ? 'selected' : ''}>${v}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(tr().engineUi.techLabel)}</span>
              <select id="room-tech-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                ${[10, 9, 8, 7, 6, 5, 4, 3, 2, 1].map((v) => `<option value="${v}" ${r.options.techLevel === v ? 'selected' : ''}>TL ${v}</option>`).join('')}
              </select>
            </label>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 pt-0.5 text-xs">
            ${renderRoomSwitch('data-opt-toggle="shortGame"', t.optShortGame, r.options.shortGame, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="superweapons"', t.optSuperweapons, r.options.superweapons, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="mcvRepacks"', t.optMcvRepacks, r.options.mcvRepacks, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="bases"', tr().engineUi.optBases, roomMode.requires_bases ? true : r.options.bases, !isHost || roomMode.requires_bases)}
            ${renderRoomSwitch('data-opt-toggle="crates"', tr().engineUi.optCrates, r.options.crates, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="extraUpgradeCrates"', t.optExtraUpgradeCrates, r.options.extraUpgradeCrates, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="fogOfWar"', tr().engineUi.optFogOfWar, r.options.fogOfWar, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="buildOffAlly"', tr().engineUi.optBuildOffAlly, roomOnlineMode.allies_allowed && r.options.buildOffAlly, !isHost || !roomOnlineMode.allies_allowed)}
            ${renderRoomSwitch('data-opt-toggle="multiEngineer"', tr().engineUi.optMultiEngineer, r.options.multiEngineer, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="harvesterTruce"', tr().engineUi.optHarvesterTruce, r.options.harvesterTruce, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="noHarvesterAutoAttack"', t.optNoHarv, r.options.noHarvesterAutoAttack, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="bridgesDestroyable"', tr().engineUi.optBridgeDestroy, r.options.bridgesDestroyable, !isHost)}
            ${renderRoomSwitch('data-opt-toggle="allyChangeAllowed"', tr().engineUi.optAlliesAllowed, roomOnlineMode.allies_allowed && r.options.allyChangeAllowed, !isHost || !roomOnlineMode.allies_allowed)}
          </div>
              `
              : `
          <div class="space-y-2 text-xs">
            <div class="space-y-1">
              <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(t.bansHeading)}</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-0.5">
                ${renderRoomSwitch('data-ban-toggle="yuri"', t.banNoYuri, r.options.bans.yuri, !isHost)}
                ${renderRoomSwitch('data-ban-toggle="france"', t.banNoFrance, r.options.bans.france, !isHost)}
                ${renderRoomSwitch('data-ban-toggle="spy"', t.banNoSpy, r.options.bans.spy, !isHost)}
                ${renderRoomSwitch('data-ban-toggle="stolenTech"', t.banNoStolenTech, r.options.bans.stolenTech, !isHost)}
              </div>
            </div>
            <div class="space-y-1 pt-1.5 border-t border-[#52a0f2]/15">
              <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(t.hostRulesHeading)}</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-0.5">
                <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                  <span class="truncate">${esc(t.superweaponLimit)}</span>
                  <select id="room-sw-limit-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                    <option value="0" ${r.options.superweaponLimit === 0 ? 'selected' : ''}>${esc(t.swLimitOff)}</option>
                    ${Array.from({ length: 19 }, (_, i) => i + 2)
                      .map((n) => `<option value="${n}" ${r.options.superweaponLimit === n ? 'selected' : ''}>${n}</option>`)
                      .join('')}
                  </select>
                </label>
                <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                  <span class="truncate">${esc(t.upgradeCrateLimit)}</span>
                  <select id="room-crate-limit-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                    <option value="0" ${r.options.upgradeCrateLimit === 0 ? 'selected' : ''}>${esc(t.upgradeCrateLimitOff)}</option>
                    ${(r.options.upgradeCrateLimit >= 2 &&
                    !(UPGRADE_CRATE_LIMIT_VALUES as readonly number[]).includes(r.options.upgradeCrateLimit)
                      ? [...UPGRADE_CRATE_LIMIT_VALUES, r.options.upgradeCrateLimit].sort((a, b) => a - b)
                      : UPGRADE_CRATE_LIMIT_VALUES
                    )
                      .map((n) => `<option value="${n}" ${r.options.upgradeCrateLimit === n ? 'selected' : ''}>${n}</option>`)
                      .join('')}
                  </select>
                </label>
                <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
                  <span class="truncate">${esc(t.watchingLabel)}</span>
                  <select id="room-watching-sel" ${!isHost ? 'disabled' : ''} class="inline-select h-6 pl-1.5 text-xs text-white cursor-pointer shrink-0 ${!isHost ? 'opacity-50' : ''}">
                    <option value="live" ${r.watching === 'live' ? 'selected' : ''}>${esc(t.watchLive)}</option>
                    <option value="delayed" ${r.watching === 'delayed' ? 'selected' : ''}>${esc(t.watchDelayed)}</option>
                    <option value="off" ${r.watching === 'off' ? 'selected' : ''}>${esc(t.watchOff)}</option>
                  </select>
                </label>
              </div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-0.5 pt-0.5">
                ${renderRoomSwitch('data-opt-toggle="terrainDeformation"', t.optTerrainDeform, r.options.terrainDeformation, !isHost)}
                ${renderRoomSwitch('data-opt-toggle="buildingQueue"', t.optBuildingQueue, r.options.buildingQueue, !isHost)}
                ${renderRoomSwitch('data-room-allow-spec="1"', t.allowSpectators, canSpectate, !isHost || !roomMode.observers_allowed)}
              </div>
            </div>
          </div>
              `
          }
        </div>
        </div>

        <div class="shrink-0 px-3.5 py-3 border-t border-[#52a0f2]/20 bg-[#040b18]/55 flex items-center gap-2.5">
          ${
            isHost
              ? `<button id="room-start-btn" ${rm.startPending ? 'disabled' : ''} class="btn-amber flex-1 h-10 px-5 rounded-[4px] text-sm font-bold uppercase tracking-wider cursor-pointer ${rm.startPending ? 'opacity-65' : ''}">${esc(
                  rm.startPending ? L('STARTING MATCH…', '正在启动中继对局…', 'MATCH WIRD GESTARTET…', 'กำลังเริ่มแมตช์…', 'ĐANG BẮT ĐẦU TRẬN…') : t.startMatch
                )}</button>`
              : roomProbeError
                ? `<button id="room-probe-retry-btn" title="${esc(roomProbeError)}" class="btn-amber flex-1 h-10 px-3 rounded-[4px] text-[11px] font-bold uppercase tracking-wider cursor-pointer truncate">${esc(L("YOUR GAME CAN'T PLAY THIS ROOM · RETRY", '游戏无法进行此房间 · 重试', 'RAUM NICHT SPIELBAR · ERNEUT', 'เกมของคุณไม่สามารถเล่นห้องนี้ได้ · ลองใหม่', 'GAME KHÔNG THỂ CHƠI PHÒNG NÀY · THỬ LẠI'))}</button>`
                : `<span class="flex-1 h-10 px-3 rounded-[4px] recessed-panel border border-[#36e388]/35 text-[11px] font-mono text-[#5ef0a2] flex items-center justify-center truncate">${esc(L('SYNCED · WAITING FOR HOST', '已同步 · 等待房主开始比赛', 'SYNCHRONISIERT · WARTE AUF HOST', 'ซิงค์แล้ว · รอโฮสต์เริ่มเกม', 'ĐÃ ĐỒNG BỘ · CHỜ CHỦ PHÒNG'))}</span>`
          }
          <button id="room-leave-btn" class="btn-steel h-10 px-4 rounded-[4px] text-xs font-semibold uppercase tracking-wider cursor-pointer shrink-0">${esc(t.leaveLobby)}</button>
        </div>
      </div>
    </div>
  `
  );

  const syncAfterRoomEdit = (uploadMap = false) => {
    if (!liveRoom) return;
    if (rm.isHost) void publishHostOptions(uploadMap);
    else void sendGuestChoice(false);
  };

  document.getElementById('room-dl-map-btn')?.addEventListener('click', () => {
    if (rm.hostOptions) void syncGuestMapAndReady(rm.revision, rm.hostOptions);
  });
  document.getElementById('room-probe-retry-btn')?.addEventListener('click', () => {
    if (rm.hostOptions) void syncGuestMapAndReady(rm.revision, rm.hostOptions, true);
  });
  document.getElementById('room-tab-options')?.addEventListener('click', () => {
    if (state.activeRoom.optionsTab !== 'options') {
      state.activeRoom.optionsTab = 'options';
      renderAll();
    }
  });
  document.getElementById('room-tab-rules')?.addEventListener('click', () => {
    if (state.activeRoom.optionsTab !== 'rules') {
      state.activeRoom.optionsTab = 'rules';
      renderAll();
    }
  });
  document.getElementById('room-mode-sel')?.addEventListener('change', (e) => {
    if (liveRoom && !isHost) return;
    setActiveRoomGameMode(Number((e.target as HTMLSelectElement).value));
    renderAll();
    syncAfterRoomEdit(false);
  });
  (document.getElementById('room-teams-sel') as HTMLSelectElement).onchange = (e) => {
    if (liveRoom && !isHost) return;
    const c = Number((e.target as HTMLSelectElement).value);
    state.activeRoom.teamsCount = c;
    if (c === 0) {
      state.activeRoom.gameModeId = 2;
      state.activeRoom.modeId = 2;
      state.activeRoom.mode = 'FFA';
      rm.localMapProbe = null;
      rm.localMapProbeModeId = null;
    } else {
      if (state.activeRoom.mode === 'FFA' || state.activeRoom.gameModeId === 2 || state.activeRoom.modeId === 2) {
        state.activeRoom.gameModeId = 1;
        state.activeRoom.modeId = 1;
        state.activeRoom.mode = 'Battle';
        rm.localMapProbe = null;
        rm.localMapProbeModeId = null;
      }
      state.activeRoom.seats.forEach((s, i) => {
        if (s.team < 0 || s.team >= c) s.team = i % c;
      });
    }
    state.activeRoom.revision++;
    renderAll();
    syncAfterRoomEdit(false);
  };
  const roomMaxSel = document.getElementById('room-max-sel') as HTMLSelectElement;
  roomMaxSel.value = String(state.activeRoom.maxUsers);
  roomMaxSel.onchange = (e) => {
    if (liveRoom && !isHost) return;
    const nextMax = Math.max(2, Math.min(roomMaxCap, Number((e.target as HTMLSelectElement).value)));
    const humanCount = state.activeRoom.seats.filter((s) => !s.isAi).length;
    state.activeRoom.maxUsers = Math.max(nextMax, humanCount);
    if (state.activeRoom.seats.length > state.activeRoom.maxUsers) {
      const humans = state.activeRoom.seats.filter((s) => !s.isAi);
      const ais = state.activeRoom.seats
        .filter((s) => s.isAi)
        .slice(0, Math.max(0, state.activeRoom.maxUsers - humans.length));
      state.activeRoom.seats = [...humans, ...ais];
    }
    state.activeRoom.closedSeats = Math.min(
      state.activeRoom.closedSeats,
      Math.max(0, state.activeRoom.maxUsers - state.activeRoom.seats.length)
    );
    promoteRoomQueue();
    state.activeRoom.revision++;
    renderAll();
    if (liveRoom && rm.isHost) {
      void sendLobbyCommand('advertise', {
        channel: {
          kind: 41,
          max_users: state.activeRoom.maxUsers,
          users: rm.members.length || 1,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 0,
          name: rm.channelName,
          // As the room was created (`ROOM_EX_INFO` in lobby_v4.rs): in-game
          // players refuse a room without the game's version 25.
          ex_info: '25,0,0,0,0,',
        },
      }).catch(() => {});
    }
    syncAfterRoomEdit(false);
  };
  document.getElementById('room-resume-match-btn')?.addEventListener('click', async () => {
    if (state.engine.running) return;
    if (state.online.resumableMatch) {
      await triggerResumeOnlineMatch();
      return;
    }
    const mid = state.online.room.activeMatchId;
    if (!mid) return;
    try {
      await resumeLobbyMatch(mid);
    } catch (err) {
      showToast(String(err), 'warning');
    }
  });
  document.getElementById('room-copy-invite-btn')?.addEventListener('click', async () => {
    const inviteRoomName = liveRoom ? rm.channelName || r.name : r.name;
    const txt = buildDiscordRoomInviteText({
      roomName: inviteRoomName,
      mapName: mText.name,
      playersCount: liveRoom ? Math.max(rm.members.length, r.seats.length) : r.seats.length,
      maxPlayers: r.maxUsers,
      format: r.teamsCount > 0 ? `${Math.ceil(r.maxUsers / r.teamsCount)}v${Math.ceil(r.maxUsers / r.teamsCount)}` : 'FFA',
      modName: state.user.activeMod,
      lang: state.lang,
    });
    const ok = await copyTextToClipboard(txt);
    showToast(
      ok
        ? L(
            'Copied Discord room invite (vera20k://) ✓',
            '已复制 Discord 房间邀请链接 (vera20k://) ✓',
            'Discord-Raumeinladung (vera20k://) kopiert ✓'
          ,
            'คัดลอกลิงก์เชิญเข้าห้องสำหรับ Discord (vera20k://) แล้ว ✓',
            'Đã sao chép lời mời phòng Discord (vera20k://) ✓'
          )
        : L('Failed to copy invite', '复制邀请失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
      ok ? 'success' : 'warning'
    );
  });
  document.getElementById('room-balance-btn')!.onclick = () => balanceTeamsByOs();
  document.getElementById('room-starts-btn')!.onclick = () => applyTeamStarts();
  document.getElementById('room-colors-btn')!.onclick = () => applyTeamColors();
  document.getElementById('room-team-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as TeamToolId | '';
    sel.value = '';
    if (val) applyRoomTeamTool(val);
  });
  document.getElementById('room-seat-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as SeatActionId | '';
    sel.value = '';
    if (val) applyRoomSeatAction(val);
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-room-ai-diff]').forEach((el) => {
    el.onchange = () => {
      if (liveRoom && !isHost) return;
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.roomAiDiff);
      if (s && s.isAi) {
        const v = Number(el.value);
        s.aiDifficulty = v === 0 ? 0 : v === 2 ? 2 : 1;
        s.os = aiDifficultyToOs(s.aiDifficulty);
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-room-host-action]').forEach((el) => {
    el.onchange = () => {
      const seatId = el.dataset.roomHostAction || '';
      const act = el.value;
      el.value = '';
      if (!isHost || !seatId || !act) return;
      if (act === 'spec') moveSeatToSpectators(seatId);
      else if (act === 'kick') kickSeatFromRoom(seatId, false);
      else if (act === 'ban') kickSeatFromRoom(seatId, true);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seat-spec]').forEach((b) => {
    b.onclick = () => {
      if (isHost && b.dataset.seatSpec) giveSeatToSpectator(b.dataset.seatSpec);
    };
  });
  document.getElementById('room-spec-toggle')!.onclick = () => {
    if (mySeat) {
      if (canSpectate) moveMeToSpectators();
    } else if (roomOpenSeats > 0) {
      joinTeam(0);
    } else {
      toggleRoomJoinQueue();
    }
  };
  document.getElementById('room-expand-map')!.onclick = () => openMapLightbox(map.id, true);
  document.getElementById('room-change-map')!.onclick = () => openMapPickerModal();
  const roomSpeedSel = document.getElementById('room-speed-sel') as HTMLSelectElement | null;
  if (roomSpeedSel) {
    roomSpeedSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.options.speed = (e.target as HTMLSelectElement).value;
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomCreditsSel = document.getElementById('room-credits-sel') as HTMLSelectElement | null;
  if (roomCreditsSel) {
    roomCreditsSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.options.credits = Number((e.target as HTMLSelectElement).value);
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomUnitsSel = document.getElementById('room-units-sel') as HTMLSelectElement | null;
  if (roomUnitsSel) {
    roomUnitsSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.options.unitCount = Number((e.target as HTMLSelectElement).value);
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomTechSel = document.getElementById('room-tech-sel') as HTMLSelectElement | null;
  if (roomTechSel) {
    roomTechSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.options.techLevel = Number((e.target as HTMLSelectElement).value);
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomSwLimitSel = document.getElementById('room-sw-limit-sel') as HTMLSelectElement | null;
  if (roomSwLimitSel) {
    roomSwLimitSel.value = String(state.activeRoom.options.superweaponLimit);
    roomSwLimitSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      const v = Number((e.target as HTMLSelectElement).value);
      state.activeRoom.options.superweaponLimit = v >= 2 && v <= 20 ? v : 0;
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomCrateLimitSel = document.getElementById('room-crate-limit-sel') as HTMLSelectElement | null;
  if (roomCrateLimitSel) {
    roomCrateLimitSel.value = String(state.activeRoom.options.upgradeCrateLimit);
    roomCrateLimitSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.options.upgradeCrateLimit = normalizeUpgradeCrateLimit(
        (e.target as HTMLSelectElement).value
      );
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  const roomWatchingSel = document.getElementById('room-watching-sel') as HTMLSelectElement | null;
  if (roomWatchingSel) {
    roomWatchingSel.onchange = (e) => {
      if (liveRoom && !isHost) return;
      state.activeRoom.watching = (e.target as HTMLSelectElement).value;
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  }
  document.getElementById('room-start-btn')?.addEventListener('click', () => {
    if (liveRoom) void startOnlineRoomMatch();
    else {
      if (state.activeRoom.seats.length < 2) {
        showToast(
          L(
            'Need at least 2 playing participants (humans or AI) to start.',
            '至少需要 2 名参赛者（玩家或电脑）才能开始比赛',
            'Mindestens 2 Teilnehmer (Spieler oder KI) zum Starten erforderlich.'
          ,
            'ต้องมีผู้เข้าแข่งขันอย่างน้อย 2 ฝ่าย (ผู้เล่นหรือ AI) เพื่อเริ่มแมตช์',
            'Cần ít nhất 2 bên tham chiến (người chơi hoặc AI) để bắt đầu.'
          ),
          'warning'
        );
        return;
      }
      openLaunchMatchModal();
    }
  });
  document.getElementById('room-leave-btn')!.onclick = () => leaveActiveRoom();

  stage.querySelectorAll<HTMLButtonElement>('[data-join-team]').forEach((b) => {
    b.onclick = () => joinTeam(Number(b.dataset.joinTeam));
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-add-ai]').forEach((b) => {
    b.onclick = () => addAiToTeam(Number(b.dataset.addAi));
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-seat-country]').forEach((el) => {
    el.onchange = () => {
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.seatCountry);
      if (s && (isHost || s.isMe) && !isCountryBannedInRoom(el.value)) {
        s.country = el.value;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-seat-team]').forEach((el) => {
    el.onchange = () => {
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.seatTeam);
      const nextTeam = Number(el.value);
      if (s && (isHost || s.isMe) && nextTeam >= 0 && nextTeam < state.activeRoom.teamsCount) {
        s.team = nextTeam;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seat-color]').forEach((el) => {
    el.onclick = () => {
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.seatColor);
      if (s && (isHost || s.isMe)) {
        const palette = getRoomColorPalette();
        const curPos = Math.max(0, palette.findIndex((c) => c.index === s.colorIdx));
        const usedByOthers = new Set(
          state.activeRoom.seats.filter((x) => x.id !== s.id).map((x) => x.colorIdx)
        );
        let nextColor = palette[(curPos + 1) % palette.length]?.index ?? 0;
        if (state.activeRoom.seats.length <= 8) {
          for (let step = 1; step <= palette.length; step++) {
            const candidate = palette[(curPos + step) % palette.length]?.index ?? 0;
            if (!usedByOthers.has(candidate)) {
              nextColor = candidate;
              break;
            }
          }
        }
        s.colorIdx = nextColor;
        s.colorRandom = false;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
    el.oncontextmenu = (ev) => {
      ev.preventDefault();
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.seatColor);
      if (s && (isHost || s.isMe)) {
        s.colorRandom = !s.colorRandom;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-room-player-card]').forEach((el) => {
    el.onclick = () => {
      const target = el.dataset.roomPlayerCard!;
      const selfName = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
      if (selfName && target.toLowerCase() === selfName.toLowerCase()) {
        setTopSection('multiplayer', 'profile');
      } else {
        openPlayerCard(target);
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-ban-seat]').forEach((el) => {
    el.onclick = () => {
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.banSeat);
      if (s && !s.isAi && liveRoom && isHost) {
        void sendLobbyCommand('kick', { name: s.name, keep_out: true })
          .then((ev) => {
            applyLobbyEvents(ev);
            showToast(
              L(
                `Kicked ${s.name} (5-minute keep-out ban active)`,
                `已将 ${s.name} 移出房间并禁止 5 分钟内重新加入`,
                `${s.name} gekickt (5-Minuten-Sperre aktiv)`
              ,
                `เตะ ${s.name} ออกและแบนห้ามเข้าห้อง 5 นาทีแล้ว`,
                `Đã đuổi ${s.name} (cấm vào lại trong 5 phút)`
              ),
              'info'
            );
          })
          .catch((err) => showToast(String(err), 'warning'));
      }
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-seat-start]').forEach((el) => {
    el.onchange = () => {
      const s = state.activeRoom.seats.find((x) => x.id === el.dataset.seatStart);
      if (s && (isHost || s.isMe)) {
        const nextStart = Number(el.value);
        if (nextStart > 0) {
          if (s.isAi) {
            // Avoid two AIs claiming the same explicit start waypoint
            state.activeRoom.seats.forEach((other) => {
              if (other.id !== s.id && other.isAi && other.start === nextStart) other.start = 0;
            });
          } else if (!roomMode.shared_start_positions) {
            state.activeRoom.seats.forEach((other) => {
              if (other.id !== s.id && other.start === nextStart) other.start = 0;
            });
          }
        }
        s.start = nextStart;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-remove-seat]').forEach((el) => {
    el.onclick = () => removeSeat(el.dataset.removeSeat!);
  });
  wireTeamDragAndDrop(stage, 'data-room-drag-seat', 'data-room-team-drop', (seatId, targetTeam) => {
    const ar = state.activeRoom;
    if (ar.teamsCount <= 0 || targetTeam < 0 || targetTeam >= ar.teamsCount) return;
    const seat = ar.seats.find((s) => s.id === seatId);
    if (!seat || seat.team === targetTeam) return;
    if (liveRoom && !isHost && !seat.isMe) return;
    seat.team = targetTeam;
    ar.revision++;
    renderAll();
    syncAfterRoomEdit(false);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-pick-start]').forEach((el) => {
    el.onclick = () => pickMyStart(Number(el.dataset.pickStart));
  });
  stage.querySelectorAll<HTMLElement>('[data-opt-toggle]').forEach((el) => {
    el.onclick = () => {
      if (liveRoom && !isHost) return;
      const k = el.dataset.optToggle as keyof typeof state.activeRoom.options;
      const cur = state.activeRoom.options[k];
      if (typeof cur === 'boolean') {
        (state.activeRoom.options[k] as boolean) = !cur;
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLElement>('[data-ban-toggle]').forEach((el) => {
    el.onclick = () => {
      if (liveRoom && !isHost) return;
      const k = el.dataset.banToggle as keyof typeof state.activeRoom.options.bans;
      if (k in state.activeRoom.options.bans) {
        state.activeRoom.options.bans[k] = !state.activeRoom.options.bans[k];
        enforceRoomBansOnSeats();
        state.activeRoom.revision++;
        renderAll();
        syncAfterRoomEdit(false);
      }
    };
  });
  stage.querySelectorAll<HTMLElement>('[data-room-allow-spec]').forEach((el) => {
    el.onclick = () => {
      if ((liveRoom && !isHost) || !roomMode.observers_allowed) return;
      state.activeRoom.allowSpectators = !state.activeRoom.allowSpectators;
      state.activeRoom.revision++;
      renderAll();
      syncAfterRoomEdit(false);
    };
  });
}

const QM_FEATURED_POOL_IDS = ['tourneyb', 'tourofegypt', 'countryswing'] as const;
let qmShowcaseTimer: ReturnType<typeof setInterval> | null = null;
let qmShowcaseHdUnsub: (() => void) | null = null;
let qmShowcaseHovered = false;

function cleanupQuickMatchObservers(): void {
  if (qmShowcaseTimer !== null) {
    clearInterval(qmShowcaseTimer);
    qmShowcaseTimer = null;
  }
  if (qmShowcaseHdUnsub !== null) {
    qmShowcaseHdUnsub();
    qmShowcaseHdUnsub = null;
  }
  qmShowcaseHovered = false;
}

function getQuickMatchShowcasePool(): {
  items: QuickMatchPoolItem[];
  totalPoolCount: number;
  source: 'local' | 'featured';
} {
  const featuredSeeds: FeaturedPoolSeed[] = QM_FEATURED_POOL_IDS.map((id) => MAPS[id])
    .filter((m): m is MapEntry => Boolean(m))
    .map((m) => {
      const mt = mapText(m.id);
      const prev = getFeaturedMapPreview(m, false);
      return {
        id: m.id,
        name: mt.name,
        scenario: m.scenario,
        theater: m.theater,
        capacity: m.capacity,
        sizeLabel: m.size,
        previewSrc: prev.src,
        spawns: prev.spawns,
      };
    });

  return buildQuickMatchPoolItems({
    localMaps: state.localMaps,
    hdPreviews: state.hdPreviews,
    cardPreviews: state.mapCardPreviews,
    featuredSeeds,
    formatBytesFn: formatBytes,
    theaterFallbackFn: (th) => (isTauriRuntime() ? null : theaterFallbackArt(th)),
  });
}

function patchQuickMatchLiveDom(): void {
  const elapsedEl = document.getElementById('qm-elapsed-timer');
  if (elapsedEl) {
    elapsedEl.textContent = formatElapsedMmSs(state.qm.elapsed);
  }
  const phaseEl = document.getElementById('qm-window-phase');
  if (phaseEl) {
    phaseEl.textContent = formatQmSearchWindowLabel(state.qm.elapsed, state.lang);
  }
  const fillEl = document.getElementById('qm-progress-fill') as HTMLElement | null;
  if (fillEl) {
    const pct = Math.min(100, 26 + state.qm.elapsed * 1.2);
    fillEl.style.width = `${pct}%`;
  }
}

function openQmPoolItemLightbox(item: QuickMatchPoolItem): void {
  if (item.kind === 'local' && item.localEntry) {
    openLocalMapLightbox(
      item.localEntry,
      item.localEntry.path,
      state.hdPreviews[item.localEntry.path] || null
    );
  } else if (item.featuredId) {
    openMapLightbox(item.featuredId, false);
  }
}

function renderQmPoolShowcaseInnerHtml(
  poolData: ReturnType<typeof getQuickMatchShowcasePool>,
  activeIdx: number
): string {
  const t = tr().quickMatch;
  const items = poolData.items;
  const active = items[activeIdx] || items[0];
  if (!active) return '';
  const theaterLabel = tr().theaters[active.theater] || active.theater;
  const capacityBadge =
    active.maxPlayers === 2
      ? `1v1 (2P) · ${theaterLabel}`
      : L(
          `1v1 (${active.maxPlayers} Spawns) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} 出生点) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} Startpos.) · ${theaterLabel}`
        ,
          `1v1 (${active.maxPlayers} จุดเกิด) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} vị trí) · ${theaterLabel}`
        );
  const poolBadge = L(
    `${poolData.totalPoolCount} Maps`,
    `${poolData.totalPoolCount} 张地图`,
    `${poolData.totalPoolCount} Karten`
  ,
    `${poolData.totalPoolCount} แผนที่`,
    `${poolData.totalPoolCount} Bản đồ`
  );
  const inspectLabel = L('Inspect full map preview', '放大查看高清地图预览', 'Vollbild-Kartenvorschau öffnen', 'ขยายดูภาพแผนที่ขนาดเต็ม', 'Xem ảnh bản đồ cỡ lớn');

  return `
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        <span class="text-xs font-mono font-bold uppercase tracking-wider text-[#7cc4ff] truncate">${esc(t.poolTitle)}</span>
        <span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#081c38]/90 border border-[#52a0f2]/35 text-[#a6d4ff] shrink-0">${esc(poolBadge)}</span>
      </div>
      ${
        items.length > 1
          ? `<div class="flex items-center gap-1 shrink-0">
              <button type="button" id="qm-pool-prev" class="btn-steel w-7 h-7 rounded-[2px] text-xs font-bold flex items-center justify-center cursor-pointer" aria-label="${esc(L('Previous pool map', '上一张地图', 'Vorherige Karte', 'แผนที่ก่อนหน้า', 'Bản đồ trước'))}">‹</button>
              <span class="font-mono text-[11px] text-[#8db8e4] px-1 tabular-nums">${activeIdx + 1}/${items.length}</span>
              <button type="button" id="qm-pool-next" class="btn-steel w-7 h-7 rounded-[2px] text-xs font-bold flex items-center justify-center cursor-pointer" aria-label="${esc(L('Next pool map', '下一张地图', 'Nächste Karte', 'แผนที่ถัดไป', 'Bản đồ tiếp theo'))}">›</button>
            </div>`
          : ''
      }
    </div>
    <div class="map-art-frame relative aspect-[16/10] rounded-[3px] overflow-hidden bg-[#040a14] border border-[#52a0f2]/28 group">
      <button type="button" id="qm-pool-preview-btn" class="relative w-full h-full block text-left cursor-pointer" title="${esc(inspectLabel)}">
        ${
          active.previewSrc
            ? (() => {
                const animateQmFade = active.previewSrc !== lastQmShowcaseImgSrc;
                lastQmShowcaseImgSrc = active.previewSrc;
                return `<img src="${esc(active.previewSrc)}" alt="${esc(active.name)}" decoding="sync" class="w-full h-full object-cover ${animateQmFade ? 'map-fade' : ''} transition-transform duration-500 group-hover:scale-[1.02]" />`;
              })()
            : (() => {
                lastQmShowcaseImgSrc = '';
                return `<div class="w-full h-full bg-[#040c1a] flex items-center justify-center font-mono text-xs text-[#6f96c0]">${active.maxPlayers}P · ${esc(theaterLabel)}</div>`;
              })()
        }
        ${active.spawns
          .map((sp) =>
            renderRa2SpawnPinHtml({
              n: sp.n,
              x: sp.x,
              y: sp.y,
              size: 'sm',
            })
          )
          .join('')}
        <div class="absolute inset-0 bg-gradient-to-t from-[#030915]/92 via-[#030915]/18 to-transparent pointer-events-none"></div>
      </button>
      <div class="absolute top-2.5 left-2.5 pointer-events-none flex items-center gap-1.5">
        <span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold bg-[#061326]/88 border border-[#5cb4ff]/45 text-[#d4ecff]">${esc(capacityBadge)}</span>
      </div>
      <button type="button" id="qm-pool-inspect" class="absolute top-2.5 right-2.5 w-7 h-7 rounded-[2px] bg-[#061326]/88 hover:bg-[#11315e]/95 border border-[#62b8ff]/50 text-[#d8eeff] hover:text-white text-xs font-mono flex items-center justify-center cursor-pointer transition-colors" title="${esc(inspectLabel)}" aria-label="${esc(inspectLabel)}">⤢</button>
      <div class="absolute bottom-2.5 left-3 right-3 flex items-end justify-between gap-2 pointer-events-none">
        <div class="min-w-0">
          <div id="qm-pool-active-name" class="text-sm font-bold text-white truncate drop-shadow">${esc(active.name)}</div>
          <div class="text-[11px] font-mono text-[#8ec0ee] truncate">${esc(active.subtitle)}</div>
        </div>
        ${
          items.length > 1
            ? `<div class="flex items-center gap-1 pointer-events-auto pb-0.5">
                ${items
                  .map(
                    (it, idx) =>
                      `<button type="button" data-qm-pool-dot="${idx}" aria-label="${esc(it.name)}" class="h-1.5 rounded-full transition-all cursor-pointer ${
                        idx === activeIdx
                          ? 'w-4 bg-[#6ec6ff] shadow-[0_0_8px_rgba(110,198,255,0.85)]'
                          : 'w-1.5 bg-[#5282b8]/55 hover:bg-[#8ec8ff]'
                      }"></button>`
                  )
                  .join('')}
              </div>`
            : ''
        }
      </div>
    </div>
    ${
      items.length > 1
        ? `<div class="flex items-center gap-1.5 overflow-x-auto pb-0.5 no-scrollbar">
            ${items
              .map(
                (it, idx) =>
                  `<button type="button" data-qm-pool-idx="${idx}" class="shrink-0 max-w-[148px] px-2 py-1 rounded-[2px] border text-[11px] font-semibold truncate cursor-pointer transition-colors ${
                    idx === activeIdx
                      ? 'bg-[#154586]/90 border-[#72c6ff]/75 text-white shadow-[0_0_10px_rgba(68,162,255,0.24)]'
                      : 'bg-[#061224]/75 border-[#52a0f2]/22 text-[#96bee6] hover:text-white hover:bg-[#0e2648]/85'
                  }" title="${esc(it.name)}">${esc(it.name)}</button>`
              )
              .join('')}
          </div>`
        : ''
    }
  `;
}

function prepareQmPoolShowcaseRender(): {
  poolData: ReturnType<typeof getQuickMatchShowcasePool>;
  html: string;
} {
  const poolData = getQuickMatchShowcasePool();
  if (poolData.items.length === 0) {
    return { poolData, html: '' };
  }
  state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex, poolData.items.length);
  const active = poolData.items[state.qm.poolIndex];
  if (
    active?.kind === 'local' &&
    active.localEntry &&
    isTauriRuntime() &&
    state.engine.veraBin &&
    state.engine.ra2Dir &&
    !state.hdPreviews[active.localEntry.path] &&
    !state.hdPreviewFailed.has(active.localEntry.path)
  ) {
    ensureHdPreview(active.localEntry.path, false, true);
  }
  return {
    poolData,
    html: renderQmPoolShowcaseInnerHtml(poolData, state.qm.poolIndex),
  };
}

function wireQmPoolShowcaseListeners(
  host: HTMLElement,
  poolData: ReturnType<typeof getQuickMatchShowcasePool>
): void {
  if (poolData.items.length === 0) return;
  const active = poolData.items[state.qm.poolIndex];
  host.querySelector('#qm-pool-prev')?.addEventListener('click', () => {
    state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex - 1, poolData.items.length);
    patchQmPoolShowcaseDom();
  });
  host.querySelector('#qm-pool-next')?.addEventListener('click', () => {
    state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex + 1, poolData.items.length);
    patchQmPoolShowcaseDom();
  });
  host.querySelector('#qm-pool-inspect')?.addEventListener('click', () => {
    if (active) openQmPoolItemLightbox(active);
  });
  host.querySelector('#qm-pool-preview-btn')?.addEventListener('click', () => {
    if (active) openQmPoolItemLightbox(active);
  });
  host.querySelectorAll<HTMLButtonElement>('[data-qm-pool-idx]').forEach((btn) => {
    btn.onclick = () => {
      state.qm.poolIndex = wrapPoolIndex(Number(btn.dataset.qmPoolIdx) || 0, poolData.items.length);
      patchQmPoolShowcaseDom();
    };
  });
  host.querySelectorAll<HTMLButtonElement>('[data-qm-pool-dot]').forEach((btn) => {
    btn.onclick = () => {
      state.qm.poolIndex = wrapPoolIndex(Number(btn.dataset.qmPoolDot) || 0, poolData.items.length);
      patchQmPoolShowcaseDom();
    };
  });
}

function patchQmPoolShowcaseDom(): void {
  const host = document.getElementById('qm-pool-showcase');
  if (!host) return;
  const { poolData, html } = prepareQmPoolShowcaseRender();
  if (poolData.items.length === 0) return;
  setHtmlPreservingImages(host, html);
  wireQmPoolShowcaseListeners(host, poolData);
}

function renderQuickMatch(stage: HTMLElement): void {
  cleanupQuickMatchObservers();
  const t = tr().quickMatch;
  const ou = tr().onlineUi;
  const qm = state.qm;
  const activeQm = isQuickMatchQueued();
  const col = PLAYER_COLORS[qm.colorIdx] || PLAYER_COLORS[2];
  const timerStr = formatElapsedMmSs(qm.elapsed);
  const phaseStr = formatQmSearchWindowLabel(qm.elapsed, state.lang);
  const pct = Math.min(100, 26 + qm.elapsed * 1.2);
  const activeSeason = state.online.leaderboard?.season;
  const seasonBadgeText = isLiveOnline()
    ? activeSeason != null
      ? L(
          `SEASON ${activeSeason} · RANKED 1v1`,
          `第 ${activeSeason} 赛季 · 排位 1v1`,
          `SAISON ${activeSeason} · RANGLISTE 1v1`
        ,
          `ซีซัน ${activeSeason} · จัดอันดับ 1v1`,
          `MÙA ${activeSeason} · XẾP HẠNG 1v1`
        )
      : L('OFF-SEASON · UNRANKED 1v1', '休赛期 · 非排位 1v1', 'NEBENSAISON · UNGEWERTET 1v1', 'นอกซีซัน · ไม่จัดอันดับ 1v1', 'NGOÀI MÙA GIẢI · ĐẤU THƯỜNG 1v1')
    : t.seasonBadge;
  const showcaseInit = prepareQmPoolShowcaseRender();

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
    </div>
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 items-start">
      <div class="lg:col-span-7 floating-glass rounded-[4px] p-5 space-y-5">
        <div class="flex items-start justify-between gap-4 border-b border-[#52a0f2]/25 pb-4">
          <div>
            <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#2b1e08]/85 border border-[#f59e0b]/55 text-[#fbbf24]">${esc(seasonBadgeText)}</span>
            <h2 class="text-lg font-bold text-white mt-2">${esc(t.osHeading)}</h2>
            <p class="text-xs text-[#98c0e8] mt-1">${esc(t.osDesc)}</p>
          </div>
          <div class="flex items-center gap-3 shrink-0">
            ${
              !state.user.isGuest && (!isLiveOnline() || (state.online.connected && Boolean(state.user.badge)))
                ? renderRankBadgeSvg(state.user.badge, 38, { lang: state.lang, className: 'rank-badge-hero' })
                : ''
            }
            <div class="text-right">
              <div class="text-xs text-[#8cb4de]">${esc(t.yourOs)}</div>
              <div class="text-2xl font-bold font-mono text-white">${
                state.user.isGuest || (isLiveOnline() && (!state.online.connected || (state.user.os <= 0 && state.user.rank <= 0)))
                  ? '—'
                  : state.user.os.toFixed(1)
              }</div>
              <div class="text-xs text-[#70c0ff] font-mono">${
                !state.user.isGuest && (!isLiveOnline() || state.online.connected) && state.user.rank > 0
                  ? `#${state.user.rank}`
                  : '—'
              }</div>
            </div>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-3 text-xs">
          <div class="space-y-1 text-[#96bce6]">
            <label for="qm-country-sel" class="block">${esc(t.preferredCountry)}</label>
            <div class="flex items-center gap-2">
              ${renderFlagSvg(resolveCountryFlagCode(qm.country), { width: 21, height: 14 })}
              <select id="qm-country-sel" class="sc-input flex-1 min-w-0 h-9 px-2.5 rounded-[2px] text-xs">
                ${COUNTRIES.map((c) => {
                  const fl = resolveCountryFlagCode(c);
                  return `<option value="${c}"${fl ? ` data-flag="${fl}"` : ''} ${qm.country === c ? 'selected' : ''}>${esc(tr().countries[c] || c)}</option>`;
                }).join('')}
              </select>
            </div>
          </div>
          <div class="space-y-1 text-[#96bce6]">
            <span>${esc(t.preferredColor)}</span>
            <button id="qm-color-btn" class="sc-input w-full h-9 px-3 rounded-[2px] text-xs flex items-center justify-between cursor-pointer">
              <span class="flex items-center gap-2"><span class="w-3.5 h-3.5 rounded-[2px]" style="background:${col.hex}; box-shadow:0 0 8px ${col.hex};"></span><span class="text-white">${esc(getColorLabel(col))}</span></span>
              <span class="text-[#7ab6f2]">${esc(t.change)}</span>
            </button>
          </div>
        </div>
        ${
          activeQm
            ? `
          <div id="qm-radar-card" class="p-4 rounded-[4px] border border-[#58b6ff]/60 bg-[#091e3e]/72 shadow-[inset_0_1px_0_rgba(164,218,255,0.18)] space-y-3.5">
            <div class="flex items-center gap-4">
              <div id="qm-radar-dial" class="qm-radar-dial w-[68px] h-[68px] shrink-0 flex items-center justify-center" aria-hidden="true">
                <svg class="absolute inset-0 w-full h-full text-[#5cb8ff]/28" viewBox="0 0 68 68" fill="none">
                  <circle cx="34" cy="34" r="11" stroke="currentColor" stroke-width="1" />
                  <circle cx="34" cy="34" r="21" stroke="currentColor" stroke-width="1" stroke-dasharray="2 2" />
                  <circle cx="34" cy="34" r="30" stroke="currentColor" stroke-width="1" />
                  <line x1="34" y1="3" x2="34" y2="65" stroke="currentColor" stroke-width="0.75" />
                  <line x1="3" y1="34" x2="65" y2="34" stroke="currentColor" stroke-width="0.75" />
                </svg>
                <div class="qm-radar-sweep"></div>
                <span class="qm-radar-blip" style="top: 18px; left: 45px;"></span>
                <span class="qm-radar-blip qm-radar-blip-delayed" style="top: 44px; left: 22px;"></span>
                <span class="relative z-[1] w-2 h-2 rounded-full bg-[#aee4ff] shadow-[0_0_8px_#6ec6ff]"></span>
              </div>
              <div class="flex-1 min-w-0 space-y-1.5">
                <div class="flex items-baseline justify-between gap-2">
                  <span class="text-sm font-bold text-white truncate">${esc(t.searching(qm.pool))}</span>
                  <span id="qm-elapsed-timer" class="font-mono text-lg font-bold text-[#84ceff] tabular-nums shrink-0">${esc(timerStr)}</span>
                </div>
                <div id="qm-window-phase" class="text-[11px] font-mono text-[#8ec2f0] truncate">${esc(phaseStr)}</div>
                <div class="h-1.5 rounded-full bg-[#050f20] overflow-hidden border border-[#52a0f2]/25">
                  <div id="qm-progress-fill" class="h-full bg-gradient-to-r from-[#2563eb] via-[#38bdf8] to-[#7dd3fc] transition-all duration-500" style="width:${pct}%"></div>
                </div>
              </div>
            </div>
            ${
              state.online.qm.statusLines.length > 0
                ? `<div id="qm-status-lines" class="space-y-1 pt-1 border-t border-[#52a0f2]/18 text-[11px] font-mono text-[#a8d2ff] max-h-24 overflow-y-auto">
                    ${state.online.qm.statusLines.map((line) => `<div>› ${esc(line)}</div>`).join('')}
                  </div>`
                : ''
            }
            <div class="flex items-center gap-2.5 pt-0.5">
              <button id="qm-cancel-btn" class="btn-steel h-9 px-4 rounded-[2px] text-xs font-semibold uppercase tracking-wider cursor-pointer">${esc(t.cancel)}</button>
              ${!isLiveOnline() ? `<button id="qm-sim-btn" class="btn-amber h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(t.simulateFound)}</button>` : ''}
            </div>
          </div>
        `
            : `<div class="pt-1 flex items-center gap-3">
                <button id="qm-start-btn" class="btn-amber h-11 px-10 rounded-[3px] text-sm font-bold uppercase cursor-pointer">${esc(t.findMatch)}</button>
                ${isLiveOnline() && !state.online.connected ? `<button id="qm-signin-btn" class="btn-steel h-11 px-5 rounded-[3px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>` : ''}
              </div>`
        }
      </div>
      <div class="lg:col-span-5 floating-glass rounded-[4px] p-4 space-y-3.5">
        <div id="qm-pool-showcase" class="space-y-2.5">${showcaseInit.html}</div>
        <div class="recessed-panel rounded-[2px] p-3.5 space-y-2 text-xs text-[#a4c6ec]">
          <div class="flex justify-between"><span>${esc(t.installCheck)}</span><span class="text-[#5ef0a2] font-mono">${esc(state.engine.veraBin ? shortVersionLabel() : 'YR 1.001 PIN ✓')}</span></div>
          <div class="flex justify-between"><span>${esc(t.inQueue)}</span><span class="text-white font-mono">${esc(t.searchingCount(qm.pool))}</span></div>
          <div class="flex justify-between"><span>${esc(t.streamDelay)}</span><span class="text-white font-mono">${esc(t.delayRanked)}</span></div>
        </div>
      </div>
    </div>
  `
  );

  const showcaseHost = document.getElementById('qm-pool-showcase');
  if (showcaseHost) {
    wireQmPoolShowcaseListeners(showcaseHost, showcaseInit.poolData);
    showcaseHost.addEventListener('mouseenter', () => {
      qmShowcaseHovered = true;
    });
    showcaseHost.addEventListener('mouseleave', () => {
      qmShowcaseHovered = false;
    });
  }
  qmShowcaseHdUnsub = subscribeHdPreview((donePath) => {
    if (state.subTab !== 'quickmatch') return;
    const pool = getQuickMatchShowcasePool();
    const isCandidateLocal2p = state.localMaps.some(
      (m) => m.path === donePath && m.maxPlayers === 2
    );
    if (isCandidateLocal2p || pool.items.some((it) => it.localEntry?.path === donePath)) {
      patchQmPoolShowcaseDom();
    }
  });
  qmShowcaseTimer = setInterval(() => {
    if (state.subTab !== 'quickmatch') {
      cleanupQuickMatchObservers();
      return;
    }
    if (
      qmShowcaseHovered ||
      document.hidden ||
      state.engine.backdropMode === 'static' ||
      Boolean(state.engine.running) ||
      document.body.classList.contains('backdrop-paused')
    ) {
      return;
    }
    const showcaseEl = document.getElementById('qm-pool-showcase');
    if (showcaseEl && document.activeElement && showcaseEl.contains(document.activeElement)) {
      return;
    }
    const modalRoot = document.getElementById('modal-root');
    if (modalRoot && !modalRoot.classList.contains('hidden')) return;
    const pool = getQuickMatchShowcasePool();
    if (pool.items.length <= 1) return;
    state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex + 1, pool.items.length);
    patchQmPoolShowcaseDom();
  }, 6000);

  (document.getElementById('qm-country-sel') as HTMLSelectElement).onchange = (e) => {
    state.qm.country = (e.target as HTMLSelectElement).value;
    renderAll();
  };
  document.getElementById('qm-color-btn')!.onclick = () => {
    state.qm.colorIdx = (state.qm.colorIdx + 1) % PLAYER_COLORS.length;
    renderAll();
  };
  document.getElementById('qm-start-btn')?.addEventListener('click', toggleQuickMatch);
  document.getElementById('qm-cancel-btn')?.addEventListener('click', toggleQuickMatch);
  document.getElementById('qm-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
  document.getElementById('qm-sim-btn')?.addEventListener('click', () => {
    if (state.qm.searching) toggleQuickMatch();
    openLaunchMatchModal({
      title: L(
        'QUICK MATCH FOUND — RANKED 1v1',
        '匹配成功 — 第 4 赛季排位 1v1',
        'SCHNELLSPIEL GEFUNDEN — RANGLISTE 1v1'
      ,
        'พบคู่ต่อสู้จับคู่ด่วน — จัดอันดับ 1v1',
        'ĐÃ TÌM THẤY TRẬN — XẾP HẠNG 1v1'
      ),
      subtitle: `vs Kironix (OS 38.2) · ${mapText('tourneyb').name}`,
    });
  });
}

let watchLiveCreditsSpotlight: ContributorCredit[] | null = null;

function renderWatchLive(stage: HTMLElement): void {
  const t = tr().watch;
  const ou = tr().onlineUi;
  const liveRooms = isLiveOnline()
    ? state.online.liveMatches.map((m) => mapLiveMatchToRoom(m, 'watch'))
    : state.rooms.filter((r) => r.status === 'watch');
  const watchPreviewIdx = buildCurrentMapPreviewIndex();
  if (creditsUiEnabled && liveRooms.length === 0) {
    if (!watchLiveCreditsSpotlight) {
      watchLiveCreditsSpotlight = pickWatchLiveCreditsSpotlight();
    }
  } else {
    watchLiveCreditsSpotlight = null;
  }

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
      ${
        creditsUiEnabled || isLiveOnline()
          ? `<div class="flex items-center gap-2">
              ${
                creditsUiEnabled
                  ? `<button id="watch-header-credits-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer inline-flex items-center gap-1.5">
                      <span aria-hidden="true">▶</span>
                      <span>${esc(L('Credits', '制作人员', 'Abspann', 'เครดิต', 'Ghi công'))}</span>
                    </button>`
                  : ''
              }
              ${
                isLiveOnline()
                  ? `${!state.online.connected ? `<button id="watch-signin-btn" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>` : ''}
                     <button id="watch-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>`
                  : ''
              }
            </div>`
          : ''
      }
    </div>
    ${
      liveRooms.length === 0
        ? `<div class="flex-1 min-h-0 overflow-y-auto pr-1">
            <div id="watch-empty-panel" class="floating-glass rounded-[4px] overflow-hidden">
              <div class="p-6 sm:p-7 flex flex-col items-center justify-center text-center gap-3.5">
                <div class="text-base font-bold text-white">${esc(ou.noWatchMatches)}</div>
                <p class="text-xs text-[#92b8e2] max-w-md">
                  ${esc(
                    !state.online.connected && isLiveOnline()
                      ? L(
                          'Sign in with a VERA 20000 Online account or join as a guest to discover and spectate live Cloudflare relay matches.',
                          '请先登录 VERA 20000 Online 账号或以访客连接，即可查看并实时观战正在进行的 Cloudflare 中继对局。',
                          'Melde dich mit einem Konto für VERA 20000 Online an oder tritt als Gast bei, um laufende Cloudflare-Relay-Partien anzusehen.'
                        ,
                          'ลงชื่อเข้าใช้บัญชี VERA 20000 Online หรือเข้าแบบผู้เยี่ยมชมเพื่อค้นหาและรับชมแมตช์สดผ่านรีเลย์ Cloudflare',
                          'Đăng nhập tài khoản VERA 20000 Online hoặc vào với tư cách khách để khám phá và xem trực tiếp các trận đấu qua Cloudflare Relay.'
                        )
                      : L(
                          'Whenever a watchable multiplayer match is running on VERA 20000 Online, it will appear here with one-click VERA20k relay spectating.',
                          '当有玩家开启允许观战的多人对局时，这里会实时显示并支持一键启动 VERA20k 观战。',
                          'Sobald ein Mehrspielermatch mit Zuschauerfunktion auf VERA 20000 Online läuft, erscheint es hier zum direkten Zuschauen.'
                        ,
                          'เมื่อมีแมตช์ออนไลน์ที่เปิดให้เข้าชมกำลังแข่งขัน รายการจะแสดงที่นี่และคลิกเดียวเพื่อเปิดชมผ่าน VERA20k ได้ทันที',
                          'Khi có trận đấu trực tuyến cho phép khán giả đang diễn ra trên VERA 20000 Online, trận sẽ hiện tại đây để vào xem chỉ với một cú nhấp.'
                        )
                  )}
                </p>
                <div class="flex flex-wrap items-center justify-center gap-2">
                  ${
                    !state.online.connected && isLiveOnline()
                      ? `<button id="watch-empty-signin" class="btn-amber h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
                         <button id="watch-empty-guest" class="btn-cobalt h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>`
                      : `<button id="watch-empty-refresh" class="btn-cobalt h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>`
                  }
                </div>
              </div>
              ${
                creditsUiEnabled
                  ? renderWatchLiveCreditsShowcaseHtml(state.lang, { spotlight: watchLiveCreditsSpotlight ?? undefined })
                  : ''
              }
            </div>
          </div>`
        : `<div class="grid grid-cols-1 lg:grid-cols-2 2xl:grid-cols-3 gap-5 overflow-y-auto flex-1 min-h-0 lg:max-h-[860px] pr-1 content-start">
            ${liveRooms
              .map((w) => {
                const m = MAPS[w.mapId] || MAPS.heck;
                const mt = w.rawMapName ? { ...mapText(m.id), name: w.rawMapName } : mapText(m.id);
                const wName = localizeRoomTitle(w.name, w.nameZh, w.nameDe);
                const wPrev = resolvePreviewForMapName(w.rawMapName || mt.name, m, watchPreviewIdx, {
                  fullSize: true,
                  warmLocal: false,
                  allowFeaturedFallback: !w.rawMapName,
                });
                return `
                <div class="floating-glass rounded-[4px] overflow-hidden flex flex-col">
                  <div class="relative aspect-[16/9] overflow-hidden border-b border-[#52a0f2]/30 bg-[#040a14]">
                    <img src="${esc(wPrev.src)}" alt="${esc(mt.name)}" ${wPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(wPrev.fallbackSrc)}" ${wPrev.isWeb && wPrev.onlineSha ? `data-preview-online-sha="${esc(wPrev.onlineSha)}"` : ''} class="w-full h-full object-cover" />
                    <div class="absolute inset-0 bg-gradient-to-t from-[#050c19] via-[#050c19]/25 to-transparent"></div>
                    <div class="absolute top-3 left-3 flex items-center gap-2">
                      <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono font-bold bg-[#9a1b1b]/90 border border-[#ff6b6b] text-white">${esc(w.delaySeconds === 0 ? t.live0s : `${w.delaySeconds ?? 120}s`)}</span>
                      <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/85 border border-[#52a8ff]/45 text-[#c8e4ff]">${esc(w.elapsed || '00:00')}</span>
                    </div>
                    <div class="absolute bottom-3 left-3 right-3 flex items-end justify-between gap-2">
                      <div>
                        <div class="text-base font-bold text-white">${esc(wName)}</div>
                        <div class="text-xs text-[#a4ccf4]">${esc(mt.name)} · ${esc(w.format)} · ${w.watchers ?? 0}/${w.maxWatchers ?? 16} ${esc(t.watchersWord)}</div>
                      </div>
                      <div class="flex items-center gap-1.5 shrink-0">
                        <button data-share-watch-id="${esc(w.id)}" data-share-watch-name="${esc(wName)}" data-share-watch-map="${esc(mt.name)}" data-share-watch-fmt="${esc(w.format)}" class="btn-steel h-9 px-3 rounded-[3px] text-xs font-semibold cursor-pointer" title="${esc(L('Copy Discord Watch Invite', '复制 Discord 观战邀请', 'Discord-Zuschauereinladung kopieren', 'คัดลอกลิงก์ชวนชมสดสำหรับ Discord', 'Sao chép lời mời xem trực tiếp Discord'))}">${esc(L('Share', '分享', 'Teilen', 'แชร์', 'Chia sẻ'))}</button>
                        <button data-watch-id="${esc(w.id)}" class="btn-amber h-9 px-5 rounded-[3px] text-xs font-bold uppercase cursor-pointer">${esc(t.watchBtn)}</button>
                      </div>
                    </div>
                  </div>
                  <div class="p-3.5 grid grid-cols-2 gap-3 text-xs">
                    ${w.previewTeams
                      .slice(0, 2)
                      .map(
                        (tm) => `
                      <div class="space-y-1">
                        <div class="font-semibold text-[#84c0f8] uppercase tracking-wider">${esc(localizePreviewTeamTitle(tm.title, tm.titleZh, tm.titleDe))}</div>
                        ${tm.slots
                          .filter((s): s is PreviewSlot => Boolean(s))
                          .map((p) => {
                            const wb = resolvePlayerBadgeForDisplay(p.name, p.badge, p.os);
                            return `
                          <div class="flex items-center justify-between gap-1.5 text-[#e0efff]">
                            <span class="flex items-center gap-1.5 min-w-0">
                              <span class="w-2 h-2 rounded-[1px] shrink-0" style="background:${p.color}"></span>
                              ${wb ? renderRankBadgeSvg(wb, 16, { lang: state.lang }) : ''}
                              <span class="truncate">${esc(p.name)}</span>
                            </span>
                            ${p.os ? `<span class="font-mono text-[#82b2e4] shrink-0">${p.os.toFixed(1)}</span>` : ''}
                          </div>
                        `;
                          })
                          .join('')}
                      </div>
                    `
                      )
                      .join('')}
                  </div>
                </div>
              `;
              })
              .join('')}
          </div>`
    }
  `
  );
  stage.querySelectorAll<HTMLButtonElement>('[data-watch-id]').forEach((b) => {
    b.onclick = () => openWatchLaunchModal(b.dataset.watchId!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-share-watch-id]').forEach((b) => {
    b.onclick = async () => {
      const txt = buildDiscordWatchInviteText({
        matchId: b.dataset.shareWatchId!,
        matchName: b.dataset.shareWatchName || 'VERA20k Match',
        mapName: b.dataset.shareWatchMap || 'Custom Map',
        format: b.dataset.shareWatchFmt || undefined,
        lang: state.lang,
      });
      const ok = await copyTextToClipboard(txt);
      showToast(
        ok
          ? L(
              'Copied Discord watch invite link ✓',
              '已复制 Discord 观战邀请链接 ✓',
              'Discord-Zuschauerlink kopiert ✓'
            ,
              'คัดลอกลิงก์ชวนชมสดสำหรับ Discord แล้ว ✓',
              'Đã sao chép liên kết mời xem trực tiếp Discord ✓'
            )
          : L('Failed to copy invite', '复制失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
        ok ? 'success' : 'warning'
      );
    };
  });
  document.getElementById('watch-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
  document.getElementById('watch-empty-signin')?.addEventListener('click', () => openOnlineAuthModal());
  document.getElementById('watch-empty-guest')?.addEventListener('click', () => {
    void performSignIn({ mode: 'guest', nickname: state.user.name });
  });
  const doRefresh = () => {
    if (creditsUiEnabled && liveRooms.length === 0) {
      watchLiveCreditsSpotlight = pickWatchLiveCreditsSpotlight();
      renderWatchLive(stage);
    }
    if (state.online.connected) {
      if (!state.online.catalog) {
        state.online.catalogLastFailedMs = 0;
        void ensureOnlineMapCatalog(false, true);
      }
      void refreshLobbySnapshot()
        .then((snap) => applyLobbySnapshot(snap))
        .catch((e) => showToast(String(e), 'warning'));
    } else {
      state.online.catalogLastFailedMs = 0;
      void refreshOnlinePublicData();
    }
  };
  wirePreviewFallbackImages(stage);
  document.getElementById('watch-refresh-btn')?.addEventListener('click', doRefresh);
  document.getElementById('watch-empty-refresh')?.addEventListener('click', doRefresh);
  document.getElementById('watch-header-credits-btn')?.addEventListener('click', () => openCreditsRoll());
  document.getElementById('watch-open-credits-btn')?.addEventListener('click', () => openCreditsRoll());
  document.getElementById('watch-open-replays-btn')?.addEventListener('click', () => {
    setTopSection('replays', 'replays');
  });
}

function renderLeaderboard(stage: HTMLElement): void {
  const t = tr().leaderboard;
  const ou = tr().onlineUi;
  const q = state.leaderboardSearch.trim().toLowerCase();

  if (isLiveOnline()) {
    const lb = state.online.leaderboard;
    const rawPlayers = lb?.players || [];
    const players = rawPlayers
      .filter((p) => !q || p.name.toLowerCase().includes(q))
      .sort((a, b) => a.rank - b.rank);
    const seasonLabel =
      lb?.season != null
        ? L(
            `Season ${lb.season} · ${lb.total} ranked commanders`,
            `第 ${lb.season} 赛季 · ${lb.total} 名排位指挥官`,
            `Saison ${lb.season} · ${lb.total} gewertete Kommandanten`
          ,
            `ซีซัน ${lb.season} · ผู้บัญชาการจัดอันดับ ${lb.total} คน`,
            `Mùa ${lb.season} · ${lb.total} chỉ huy xếp hạng`
          )
        : ou.noActiveSeason;

    stage.innerHTML = `
      <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
          <p class="text-xs text-[#9ec4ea] mt-1">${esc(seasonLabel)} · ${esc(lobbyHostLabel())}</p>
        </div>
        <div class="flex items-center gap-2">
          ${
            lb && lb.seasons && lb.seasons.length > 0
              ? `<select id="lb-season-select" class="sc-input h-8 px-2.5 rounded-[2px] text-xs cursor-pointer">
                  <option value="" ${state.online.selectedSeason == null ? 'selected' : ''}>${esc(L('Current Season', '当前赛季', 'Aktuelle Saison', 'ซีซันปัจจุบัน', 'Mùa hiện tại'))}</option>
                  ${lb.seasons
                    .map(
                      (s) =>
                        `<option value="${s.number}" ${state.online.selectedSeason === s.number ? 'selected' : ''}>${esc(
                          L(`Season ${s.number}`, `第 ${s.number} 赛季`, `Saison ${s.number}`, `ซีซัน ${s.number}`, `Mùa ${s.number}`)
                        )}</option>`
                    )
                    .join('')}
                </select>`
              : ''
          }
          <button id="lb-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>
          <input id="lb-search" value="${esc(state.leaderboardSearch)}" placeholder="${esc(t.searchPlaceholder)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-48 backdrop-blur-md" />
        </div>
      </div>
      <div class="floating-glass rounded-[4px] flex-1 min-h-[340px] lg:min-h-0 lg:max-h-[860px] flex flex-col overflow-hidden">
        <div class="shrink-0 p-3.5 border-b border-[#52a0f2]/30 bg-[#08172e]/65 flex flex-wrap items-center justify-between gap-4">
          <div class="flex items-center gap-3">
            <button id="lb-self-avatar-btn" type="button" class="portrait-frame w-12 h-12 rounded-[2px] overflow-hidden cursor-pointer hover:brightness-110 transition" title="${esc(L('Change Commander Portrait', '更换指挥官头像', 'Kommandantenporträt ändern', 'เปลี่ยนรูปโปรไฟล์ผู้บัญชาการ', 'Đổi chân dung Chỉ huy'))}"><img src="${esc(currentAvatarUrl())}" alt="" class="w-full h-full object-cover" /></button>
            ${
              state.online.connected && !state.user.isGuest && state.user.badge
                ? renderRankBadgeSvg(state.user.badge, 30, { lang: state.lang })
                : ''
            }
            <div>
              <div class="flex items-center gap-2">
                <span class="font-bold text-white text-sm">${esc(state.online.nickname || state.user.name)}</span>
                ${
                  state.online.connected && !state.user.isGuest && state.user.rank > 0
                    ? `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#1b4a8a] border border-[#62b8ff]/50 text-xs font-mono text-white">#${state.user.rank}</span>`
                    : ''
                }
                <span class="text-xs text-[#96c0ec]">${esc(
                  state.online.connected
                    ? state.user.isGuest
                      ? L('Guest Session', '访客会话', 'Gastsitzung', 'เซสชันผู้เยี่ยมชม', 'Phiên khách')
                      : state.user.badge
                        ? rankBadgeLabel(state.user.badge, state.lang)
                        : L('Unranked', '未定级', 'Ungewertet', 'ไม่จัดอันดับ', 'Không xếp hạng')
                    : ou.offlineLabel
                )}</span>
              </div>
              <div class="text-xs font-mono text-[#84c2f8] mt-0.5">
                ${
                  state.online.connected && !state.user.isGuest && state.user.rank > 0
                    ? `OS ${state.user.os.toFixed(2)} · ${state.user.wins}–${state.user.losses}`
                    : state.online.stats
                      ? `${ou.games24h(state.online.stats.games24h)} · ${state.online.stats.gamesTotal.toLocaleString()} ${L('total', '总计', 'gesamt', 'รวม', 'tổng')}`
                      : lobbyHostLabel()
                }
              </div>
            </div>
          </div>
          <div class="flex items-center gap-2">
            <button id="lb-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.profile)}</button>
            ${
              !state.online.connected
                ? `<button id="lb-signin-btn" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>`
                : ''
            }
          </div>
        </div>
        <div class="grid grid-cols-12 gap-2 px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/25 bg-[#061122]/60">
          <div class="col-span-1">${esc(t.colRank)}</div><div class="col-span-5">${esc(t.colCommander)}</div><div class="col-span-2 text-right">${esc(t.colOs)}</div><div class="col-span-2 text-right">${esc(t.colWl)}</div><div class="col-span-2 text-right">${esc(t.colWinPct)}</div>
        </div>
        <div class="flex-1 min-h-0 overflow-y-auto">
          ${
            players.length === 0
              ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 p-8 text-xs text-[#92b8e2]">
                  <div class="text-sm font-semibold text-white">${esc(q ? L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp') : ou.noActiveSeason)}</div>
                  <p class="max-w-md">${esc(
                    L(
                      'The live leaderboard from lobby.vera20k.org currently has no active ranked season entries. Select an archived season above if available, or refresh later.',
                      '当前从 lobby.vera20k.org 获取的排位榜单为空（暂无进行中的排位赛季）。可切换历史赛季或稍后刷新。',
                      'Die Live-Rangliste von lobby.vera20k.org enthält derzeit keine Einträge der laufenden Saison. Wähle oben ggf. eine frühere Saison oder aktualisiere später.'
                    ,
                      'ตารางอันดับสดจาก lobby.vera20k.org ยังไม่มีข้อมูลซีซันปัจจุบัน คุณสามารถเลือกดูซีซันก่อนหน้าด้านบนหรือรีเฟรชอีกครั้งภายหลัง',
                      'Bảng xếp hạng trực tiếp từ lobby.vera20k.org hiện chưa có dữ liệu mùa giải đang chạy. Hãy chọn mùa giải cũ phía trên hoặc làm mới sau.'
                    )
                  )}</p>
                </div>`
              : players
                  .map((p) => {
                    const total = p.wins + p.losses;
                    const wr = total > 0 ? Math.round((p.wins / total) * 100) : 0;
                    const badge = badgeNameFromIndex(p.badge, p.rank, p.os);
                    return `
                    <div data-player-card="${esc(p.name)}" class="lobby-row grid grid-cols-12 gap-2 px-4 py-2.5 items-center text-xs cursor-pointer">
                      <div class="col-span-1 font-mono text-[#96bce6]">#${p.rank}</div>
                      <div class="col-span-5 flex items-center gap-2">${rankChevronSvg(badge, 20)}<span class="font-semibold text-white text-sm">${esc(p.name)}</span><span class="text-[#84a8d0]">${esc(rankBadgeLabel(badge, state.lang))}</span></div>
                      <div class="col-span-2 text-right font-mono font-bold text-[#80c8ff]">${p.os.toFixed(2)}</div>
                      <div class="col-span-2 text-right font-mono text-[#a6c6ec]">${p.wins}–${p.losses}</div>
                      <div class="col-span-2 text-right font-mono ${wr >= 60 ? 'text-[#5ef0a2]' : 'text-[#d8ecff]'}">${wr}%</div>
                    </div>
                  `;
                  })
                  .join('')
          }
        </div>
      </div>
    `;

    (document.getElementById('lb-search') as HTMLInputElement).oninput = (e) => {
      state.leaderboardSearch = (e.target as HTMLInputElement).value;
      renderAll();
    };
    document.getElementById('lb-season-select')?.addEventListener('change', (e) => {
      const val = (e.target as HTMLSelectElement).value;
      state.online.selectedSeason = val ? Number(val) : null;
      void fetchLobbyLeaderboard(state.online.lobbyUrl, state.online.selectedSeason).then((res) => {
        if (res) state.online.leaderboard = res;
        renderAll();
      });
    });
    document.getElementById('lb-refresh-btn')?.addEventListener('click', () => {
      void fetchLobbyLeaderboard(state.online.lobbyUrl, state.online.selectedSeason).then((res) => {
        if (res) state.online.leaderboard = res;
        renderAll();
        showToast(L('Leaderboard refreshed', '天梯排行榜已刷新', 'Rangliste aktualisiert', 'รีเฟรชอันดับผู้นำแล้ว', 'Đã làm mới bảng xếp hạng'), 'success');
      });
    });
    document.getElementById('lb-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
    document.getElementById('lb-open-profile-btn')?.addEventListener('click', () => setSubTab('profile'));
    document.getElementById('lb-self-avatar-btn')?.addEventListener('click', () => {
      state.online.profileAvatarPickerOpen = true;
      setSubTab('profile');
    });
    stage.querySelectorAll<HTMLElement>('[data-player-card]').forEach((el) => {
      el.onclick = () => openPlayerCard(el.dataset.playerCard!);
    });
    return;
  }

  const players = state.onlinePlayers
    .filter((p) => !q || p.name.toLowerCase().includes(q))
    .sort((a, b) => a.rank - b.rank);
  const trend = [18.2, 19.1, 18.8, 20.4, 21.2, 20.9, 22.1, 23.0, 22.4, 23.8, 24.3, 23.9, 24.8];
  const pts = trend.map((v, i) => `${((i / (trend.length - 1)) * 240 + 8).toFixed(1)},${(50 - ((v - 17) / 9) * 40).toFixed(1)}`).join(' ');

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
      <input id="lb-search" value="${esc(state.leaderboardSearch)}" placeholder="${esc(t.searchPlaceholder)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-52 backdrop-blur-md" />
    </div>
    <div class="floating-glass rounded-[4px] flex-1 min-h-[340px] lg:min-h-0 lg:max-h-[860px] flex flex-col overflow-hidden">
      <div class="shrink-0 p-3.5 border-b border-[#52a0f2]/30 bg-[#08172e]/65 flex flex-wrap items-center justify-between gap-4">
        <div class="flex items-center gap-3">
          <button id="lb-self-avatar-btn" type="button" class="portrait-frame w-12 h-12 rounded-[2px] overflow-hidden cursor-pointer hover:brightness-110 transition" title="${esc(L('Change Commander Portrait', '更换指挥官头像', 'Kommandantenporträt ändern', 'เปลี่ยนรูปโปรไฟล์ผู้บัญชาการ', 'Đổi chân dung Chỉ huy'))}"><img src="${esc(currentAvatarUrl())}" alt="" class="w-full h-full object-cover" /></button>
          ${renderRankBadgeSvg(state.user.badge, 30, { lang: state.lang })}
          <div>
            <div class="flex items-center gap-2">
              <span class="font-bold text-white text-sm">${esc(state.user.name)}</span>
              <span class="px-1.5 py-0.5 rounded-[2px] bg-[#1b4a8a] border border-[#62b8ff]/50 text-xs font-mono text-white">#${state.user.rank}</span>
              <span class="text-xs text-[#96c0ec]">${esc(rankBadgeLabel(state.user.badge, state.lang))}</span>
            </div>
            <div class="text-xs font-mono text-[#84c2f8] mt-0.5">OS ${state.user.os.toFixed(2)} · ${state.user.wins}–${state.user.losses}</div>
          </div>
        </div>
        <div class="flex items-center gap-3">
          <div class="text-right text-xs"><div class="text-[#8cb2dc]">${esc(t.trend)}</div><div class="font-mono text-[#5ef0a2]">+6.60 OS</div></div>
          <svg width="256" height="56" viewBox="0 0 256 56">
            <polyline points="${pts}" fill="none" stroke="#5cc0ff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" />
            <circle cx="248" cy="${(50 - ((24.8 - 17) / 9) * 40).toFixed(1)}" r="3.5" fill="#8cd8ff" />
          </svg>
          <button id="lb-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.profile)}</button>
        </div>
      </div>
      <div class="grid grid-cols-12 gap-2 px-4 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/25 bg-[#061122]/60">
        <div class="col-span-1">${esc(t.colRank)}</div><div class="col-span-5">${esc(t.colCommander)}</div><div class="col-span-2 text-right">${esc(t.colOs)}</div><div class="col-span-2 text-right">${esc(t.colWl)}</div><div class="col-span-2 text-right">${esc(t.colWinPct)}</div>
      </div>
      <div class="flex-1 min-h-0 overflow-y-auto">
        ${players
          .map((p) => {
            const wr = Math.round((p.wins / (p.wins + p.losses)) * 100);
            return `
            <div data-player-card="${esc(p.name)}" class="lobby-row grid grid-cols-12 gap-2 px-4 py-2.5 items-center text-xs cursor-pointer">
              <div class="col-span-1 font-mono text-[#96bce6]">#${p.rank}</div>
              <div class="col-span-5 flex items-center gap-2">${rankChevronSvg(p.badge, 20)}<span class="font-semibold text-white text-sm">${esc(p.name)}</span><span class="text-[#84a8d0]">${esc(rankBadgeLabel(p.badge, state.lang))}</span></div>
              <div class="col-span-2 text-right font-mono font-bold text-[#80c8ff]">${p.os.toFixed(2)}</div>
              <div class="col-span-2 text-right font-mono text-[#a6c6ec]">${p.wins}–${p.losses}</div>
              <div class="col-span-2 text-right font-mono ${wr >= 60 ? 'text-[#5ef0a2]' : 'text-[#d8ecff]'}">${wr}%</div>
            </div>
          `;
          })
          .join('')}
      </div>
    </div>
  `;

  (document.getElementById('lb-search') as HTMLInputElement).oninput = (e) => {
    state.leaderboardSearch = (e.target as HTMLInputElement).value;
    renderAll();
  };
  document.getElementById('lb-open-profile-btn')?.addEventListener('click', () => setSubTab('profile'));
  document.getElementById('lb-self-avatar-btn')?.addEventListener('click', () => {
    state.online.profileAvatarPickerOpen = true;
    setSubTab('profile');
  });
  stage.querySelectorAll<HTMLElement>('[data-player-card]').forEach((el) => {
    el.onclick = () => openPlayerCard(el.dataset.playerCard!);
  });
}

function openMasteredMapInLauncher(key: string): void {
  const mastery = state.achievements.record.mapMastery[key];
  if (!mastery) return;
  const aliasSet = new Set(mastery.aliases);
  const localMatch = state.localMaps.find((lm) => {
    const k1 = normalizeMapPathKey(lm.path);
    const k2 = normalizeMapPathKey(lm.filename);
    const k3 = normalizeMapNameKey(lm.name);
    return (k1 && aliasSet.has(k1)) || (k2 && aliasSet.has(k2)) || (k3 && aliasSet.has(k3));
  });
  if (localMatch) {
    setSkirmishMapPath(localMatch.path);
    setTopSection('skirmish', 'skirmish');
  } else {
    state.librarySearch = mastery.displayName;
    state.mapLibView = (state.online.catalog?.maps.length ?? 0) > 0 ? 'online' : 'featured';
    setTopSection('library', 'maps');
  }
}

function renderProfile(stage: HTMLElement): void {
  const ou = tr().onlineUi;
  const live = isLiveOnline();
  const connected = state.online.connected;
  const isGuestLive = live && connected && state.user.isGuest;
  const prof = live && connected && !isGuestLive ? state.online.myProfile : null;
  const displayName = live && connected && state.online.nickname ? state.online.nickname : state.user.name;
  const selfLadder = live && connected && !isGuestLive && state.online.nickname ? lookupLadderEntry(state.online.nickname) : null;

  const hasLiveBadge = Boolean(
    live &&
      connected &&
      !isGuestLive &&
      (prof?.badge != null || prof?.os != null || Boolean(selfLadder?.badge) || Boolean(state.user.badge))
  );
  const hasCurrentRank = !live || hasLiveBadge;
  const effectiveOs: number | null = live
    ? connected && !isGuestLive
      ? prof?.os ?? (selfLadder && (selfLadder.os > 0 || selfLadder.rank > 0) ? selfLadder.os : state.user.rank > 0 ? state.user.os : null)
      : null
    : state.user.os;
  const effectiveWins = live
    ? connected && !isGuestLive
      ? prof?.wins ?? selfLadder?.wins ?? state.user.wins
      : 0
    : state.user.wins;
  const effectiveLosses = live
    ? connected && !isGuestLive
      ? prof?.losses ?? selfLadder?.losses ?? state.user.losses
      : 0
    : state.user.losses;
  const totalGames = effectiveWins + effectiveLosses;

  const currentTier = !live
    ? effectiveOs != null
      ? launcherTierFromOs(effectiveOs)
      : launcherTierFromBadge(state.user.badge)
    : hasLiveBadge
      ? effectiveOs != null
        ? launcherTierFromOs(effectiveOs)
        : prof?.badge != null
          ? launcherTierFromBadge(prof.badge)
          : launcherTierFromBadge(selfLadder?.badge || state.user.badge)
      : LAUNCHER_RANK_TIERS[0];
  const currentBadge = currentTier.badge;
  const activeAvatar = resolveAvatar(state.user.avatarId);

  const recentGames =
    prof?.games?.slice(0, 4) ||
    (!live
      ? [
          { map: mapText('heck').name, mode: '4v4 Team', won: true, os: 34.8, change: 1.4, ended: 0, season: 4, sides: 2, size: 8, teams: [] },
          { map: mapText('tourofegypt').name, mode: '2v2 Skirmish', won: true, os: 33.4, change: 1.1, ended: 0, season: 4, sides: 2, size: 4, teams: [] },
          { map: mapText('tourneyb').name, mode: '1v1 Quick Match', won: false, os: 32.3, change: -0.9, ended: 0, season: 4, sides: 2, size: 2, teams: [] },
          { map: mapText('bayofpigs').name, mode: '3v3 Team', won: true, os: 33.2, change: 1.6, ended: 0, season: 4, sides: 2, size: 6, teams: [] },
        ]
      : []);

  const pastSeasons = prof?.seasons?.slice(0, 4) || [];
  const statusPillHtml = live
    ? connected
      ? isGuestLive
        ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#2a1f0b]/85 border border-[#f59e0b]/45 text-[#fcd34d]">${esc(L('GUEST', '访客', 'GAST', 'ผู้เยี่ยมชม', 'KHÁCH'))}</span>`
        : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0b2a1c]/85 border border-[#36e388]/45 text-[#5ef0a2]">${esc(L('ONLINE', '在线', 'ONLINE', 'ออนไลน์', 'TRỰC TUYẾN'))}</span>`
      : ''
    : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0d274c]/85 border border-[#5cb6ff]/45 text-[#8fd0ff]">${esc(L('PREVIEW', '预览', 'VORSCHAU', 'ตัวอย่าง', 'XEM TRƯỚC'))}</span>`;

  const { items: profileAchievements, summary: profileAchSummary } = getEvaluatedAchievements();
  const showcaseProfileBadges = selectProfileShowcaseBadges(
    profileAchievements,
    state.achievements.record.pinnedIds,
    PROFILE_SHOWCASE_BADGE_COUNT
  );
  const campaignClears = profileAchSummary.alliedCampaignClears + profileAchSummary.sovietCampaignClears;
  const skirmishWins = state.achievements.record.skirmishWins;
  const masteredMapsCount = profileAchSummary.masteredMapsCount;
  const topMasteredMaps = Object.values(state.achievements.record.mapMastery)
    .filter((m) => m.wins > 0)
    .sort((a, b) => b.brutalWins - a.brutalWins || b.wins - a.wins || b.lastWonAt - a.lastWonAt)
    .slice(0, 4);

  const alliedStyle = getCampaignFactionStyle('allied');
  const sovietStyle = getCampaignFactionStyle('soviet');
  const difficultyLabel = (diff: 0 | 1 | 2 | undefined): string => {
    if (diff === 2) return L('Brutal', '冷酷', 'Brutal', 'โหดเหี้ยม', 'Tàn khốc');
    if (diff === 1) return L('Normal', '中等', 'Mittel', 'ปกติ', 'Bình thường');
    if (diff === 0) return L('Easy', '简单', 'Leicht', 'ง่าย', 'Dễ');
    return L('Not cleared', '未通关', 'Nicht abgeschlossen', 'ยังไม่ผ่าน', 'Chưa hoàn thành');
  };
  const renderCampaignMissionPips = (
    scenarios: readonly string[],
    faction: 'allied' | 'soviet'
  ): string =>
    scenarios
      .map((sc, idx) => {
        const medal = lookupCampaignScenarioMedal(state.campaign.medals, sc);
        const flavor = getMissionFlavor(sc);
        const missionTitle = L(
          flavor.nameEn,
          flavor.nameZh,
          flavor.nameDe,
          flavor.nameTh,
          flavor.nameVi
        );
        const tip = `#${idx + 1} ${missionTitle} · ${difficultyLabel(medal)}`;
        const cls =
          medal === 2
            ? 'bg-[#3b2806]/88 border-[#fbbf24]/70 text-[#fde68a]'
            : medal === 1
              ? faction === 'allied'
                ? 'bg-[#103666]/88 border-[#60b8ff]/65 text-[#e6f4ff]'
                : 'bg-[#4a141c]/88 border-[#f87171]/65 text-[#ffe4e6]'
              : medal === 0
                ? 'bg-[#2c1c12]/82 border-[#d97706]/55 text-[#fdba74]'
                : 'bg-[#061224]/72 border-[#52a0f2]/20 text-[#5c7fa6] hover:border-[#52a0f2]/45 hover:text-[#9cc6ee]';
        return `<button type="button" data-prof-open-campaign="${esc(sc)}" data-prof-open-faction="${faction}" title="${esc(tip)}" aria-label="${esc(tip)}" class="h-8 rounded-[3px] border font-mono text-xs font-semibold flex items-center justify-center transition cursor-pointer ${cls}">${
          medal === 2 ? '★' : idx + 1
        }</button>`;
      })
      .join('');

  const headerActionsHtml = live
    ? connected
      ? `<div class="flex items-center gap-2">
          ${
            !isGuestLive
              ? (() => {
                  const refreshingLbl = L('Refreshing…', '刷新中…', 'Aktualisiert…', 'กำลังรีเฟรช…', 'Đang làm mới…');
                  const idleLbl = tr().engineUi.refreshBtn;
                  const sizeLbl = pickLongestLabel(idleLbl, refreshingLbl);
                  return `<button id="prof-refresh-btn" type="button" data-size-label="${esc(sizeLbl)}" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer stable-label-btn" ${state.online.myProfileLoading ? 'disabled' : ''}><span>${esc(
                    state.online.myProfileLoading ? refreshingLbl : idleLbl
                  )}</span></button>`;
                })()
              : ''
          }
          <button id="prof-account-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
            L('Manage / Delete', '管理 / 删除账号', 'Konto / Löschen', 'จัดการ / ลบบัญชี', 'Quản lý / Xóa')
          )}</button>
          <button id="prof-signout-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.signOutBtn)}</button>
        </div>`
      : `<div class="flex items-center gap-2">
          <button id="prof-account-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
            L('Manage / Delete', '管理 / 删除账号', 'Konto / Löschen', 'จัดการ / ลบบัญชี', 'Quản lý / Xóa')
          )}</button>
          <button id="prof-signin-btn" type="button" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
        </div>`
    : '';

  const onlineConnLabel =
    live && connected
      ? `<span class="text-[#4a6f98]">·</span><span class="font-mono text-[#7ca4ce]">${esc(
          `${state.online.streamMode === 'ws' ? ou.connectedWs : ou.connectedPoll} · ${lobbyHostLabel()}`
        )}</span>`
      : '';

  const identityRankPrefix = hasCurrentRank
    ? `<span class="font-semibold text-[#9ad4ff]">${esc(rankBadgeLabel(currentBadge, state.lang))}</span><span class="text-[#4a6f98]">·</span>`
    : live && connected
      ? `<span class="text-[#7fa8d4]">${esc(L('Unranked', '未定级', 'Ungewertet', 'ยังไม่มีอันดับ', 'Chưa xếp hạng'))}</span><span class="text-[#4a6f98]">·</span>`
      : '';

  const nameSyncTooltip = L(
    'Click to rename — synced to config.toml [profile] name and offline skirmish seat',
    '点击修改昵称 — 同步到 config.toml [profile] name 与单机遭遇战席位',
    'Zum Umbenennen klicken — wird mit config.toml [profile] name und dem Offline-Gefechtssitz synchronisiert',
    'คลิกเพื่อเปลี่ยนชื่อ — ซิงก์กับ config.toml [profile] name และที่นั่งศึกประลองออฟไลน์',
    'Nhấp để đổi tên — đồng bộ với config.toml [profile] name và vị trí Giao tranh ngoại tuyến'
  );

  const nameDisplayWidthCh = (val: string) =>
    Math.max(7, Math.min(24, [...val].reduce((n, ch) => n + (ch.charCodeAt(0) > 255 ? 2 : 1), 0) + 2));

  const activeEl = document.activeElement;
  const liveNameDraft =
    !(live && connected) && activeEl instanceof HTMLInputElement && activeEl.id === 'prof-player-name'
      ? activeEl.value
      : null;
  const shownNameInputValue = liveNameDraft ?? displayName;

  const showMasteredMapsInActivity =
    !state.online.myProfileLoading && recentGames.length === 0 && topMasteredMaps.length > 0;

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3 w-full max-w-[1040px] mx-auto">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(L('COMMANDER PROFILE', '指挥官档案', 'KOMMANDANTENPROFIL', 'โปรไฟล์ผู้บัญชาการ', 'HỒ SƠ CHỈ HUY'))}</h1>
      ${headerActionsHtml}
    </div>

    <div class="min-h-0 overflow-y-auto flex flex-col gap-3 w-full max-w-[1040px] mx-auto pr-0.5">
      <!-- Commander Hero -->
      <section class="floating-glass rounded-[4px] p-3.5 space-y-2.5 shrink-0">
        <div class="flex flex-wrap items-center justify-between gap-4">
          <div class="flex items-center gap-3.5 min-w-0">
            <button id="prof-avatar-toggle" type="button" class="portrait-frame w-[60px] h-[60px] rounded-[4px] overflow-hidden relative group cursor-pointer shrink-0" title="${esc(L('Click to switch commander portrait', '点击更换指挥官头像', 'Klicken, um das Kommandantenporträt zu wechseln', 'คลิกเพื่อเปลี่ยนภาพประจำตัวผู้บัญชาการ', 'Nhấp để đổi ảnh đại diện chỉ huy'))}">
              <img src="${esc(currentAvatarUrl())}" alt="${esc(displayName)}" class="w-full h-full object-cover group-hover:brightness-110 transition" />
              <span class="absolute inset-x-0 bottom-0 py-0.5 text-[10px] font-semibold uppercase tracking-wide bg-[#040c1a]/82 text-[#bfe2ff] opacity-0 group-hover:opacity-100 transition-opacity text-center">${esc(L('Edit', '换头像', 'Ändern', 'เปลี่ยน', 'Đổi'))}</span>
            </button>
            ${hasCurrentRank ? `<div class="shrink-0">${renderRankBadgeSvg(currentBadge, 44, { lang: state.lang, className: 'rank-badge-hero', title: rankBadgeLabel(currentBadge, state.lang) })}</div>` : ''}
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2">
                ${
                  live && connected
                    ? `<span class="text-lg sm:text-xl font-bold text-white tracking-wide truncate">${esc(displayName)}</span>`
                    : `<input id="prof-player-name" type="text" value="${esc(shownNameInputValue)}" maxlength="32" style="width:${nameDisplayWidthCh(shownNameInputValue)}ch" aria-label="${esc(L('Commander Name', '指挥官昵称', 'Kommandantenname', 'ชื่อผู้บัญชาการ', 'Tên chỉ huy'))}" title="${esc(nameSyncTooltip)}" placeholder="${esc(L('Commander Name', '指挥官昵称', 'Kommandantenname', 'ชื่อผู้บัญชาการ', 'Tên chỉ huy'))}" class="bg-transparent border border-transparent hover:border-[#52a0f2]/35 focus:bg-[#061326]/90 focus:border-[#5cb6ff]/70 rounded-[3px] px-1.5 -ml-1.5 py-0.5 text-lg sm:text-xl font-bold text-white tracking-wide outline-none transition max-w-full" />`
                }
                ${statusPillHtml}
              </div>
              <div class="flex flex-wrap items-center gap-2 mt-0.5 text-xs">
                ${identityRankPrefix}
                <button id="prof-avatar-link" type="button" class="text-[#7ec6ff] hover:text-white underline-offset-2 hover:underline cursor-pointer">${esc(
                  L(
                    `Portrait: ${avatarLabel(activeAvatar, state.lang)}`,
                    `头像：${avatarLabel(activeAvatar, state.lang)}`,
                    `Porträt: ${avatarLabel(activeAvatar, state.lang)}`,
                    `ภาพประจำตัว: ${avatarLabel(activeAvatar, state.lang)}`,
                    `Ảnh đại diện: ${avatarLabel(activeAvatar, state.lang)}`
                  )
                )}</button>
                ${onlineConnLabel}
              </div>
            </div>
          </div>

          <!-- Personal Progress Counters (Campaign / Badges / Skirmish / Maps) -->
          <div class="flex items-stretch divide-x divide-[#52a0f2]/25 shrink-0">
            <button id="prof-kpi-campaign" type="button" class="px-3 first:pl-0 py-0.5 text-center min-w-[74px] cursor-pointer group" title="${esc(L('Open Campaign', '前往战役', 'Kampagne öffnen', 'เปิดแคมเปญ', 'Mở Chiến dịch'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('CAMPAIGN', '战役', 'KAMPAGNE', 'แคมเปญ', 'CHIẾN DỊCH'))}</div>
              <div class="font-mono text-base font-bold text-white mt-0.5">${campaignClears}<span class="text-xs font-normal text-[#6e94bc]">/${TOTAL_RETAIL_CAMPAIGN_MISSIONS}</span></div>
            </button>
            <button id="prof-kpi-badges" type="button" class="px-3 py-0.5 text-center min-w-[74px] cursor-pointer group" title="${esc(L('Open Badges', '查看全部徽章', 'Abzeichen öffnen', 'เปิดเหรียญตรา', 'Mở Huy hiệu'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('BADGES', '成就徽章', 'ABZEICHEN', 'เหรียญตรา', 'HUY HIỆU'))}</div>
              <div class="font-mono text-base font-bold text-[#7cc8ff] mt-0.5">${profileAchSummary.unlocked}<span class="text-xs font-normal text-[#6e94bc]">/${profileAchSummary.total}</span></div>
            </button>
            <button id="prof-kpi-skirmish" type="button" class="px-3 py-0.5 text-center min-w-[70px] cursor-pointer group" title="${esc(L('Play Skirmish', '前往遭遇战', 'Gefecht spielen', 'เล่นศึกประลอง', 'Chơi Giao tranh'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('SKIRMISH', '遭遇战', 'GEFECHT', 'ศึกประลอง', 'GIAO TRANH'))}</div>
              <div class="font-mono text-base font-bold text-white mt-0.5">${skirmishWins}</div>
            </button>
            <button id="prof-kpi-maps" type="button" class="px-3 last:pr-0 py-0.5 text-center min-w-[66px] cursor-pointer group" title="${esc(L('Browse Maps', '浏览地图库', 'Karten ansehen', 'ดูแผนที่', 'Xem Bản đồ'))}">
              <div class="text-[10px] font-semibold uppercase tracking-wider text-[#7ca4ce] group-hover:text-[#bfe2ff] transition">${esc(L('MAPS', '精通地图', 'KARTEN', 'แผนที่', 'BẢN ĐỒ'))}</div>
              <div class="font-mono text-base font-bold text-[#d8ecff] mt-0.5">${masteredMapsCount}</div>
            </button>
          </div>
        </div>

        <!-- Inline Portrait Picker Drawer (collapsible) -->
        ${
          state.online.profileAvatarPickerOpen
            ? `<div id="prof-avatar-picker" class="recessed-panel rounded-[3px] p-3 space-y-2 border border-[#5cb6ff]/35">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <div class="flex items-center gap-2 min-w-0">
                    <span class="font-semibold text-[#8cb6e4] uppercase tracking-wider text-[11px]">${esc(L('Commander Portrait', '指挥官头像', 'Kommandantenporträt', 'ภาพประจำตัวผู้บัญชาการ', 'Ảnh đại diện chỉ huy'))}</span>
                    <span id="prof-avatar-name" class="text-[#d6ebff] font-medium truncate">${esc(avatarLabel(activeAvatar, state.lang))}</span>
                  </div>
                  <button id="prof-avatar-close" type="button" class="text-[#82a8d4] hover:text-white cursor-pointer text-xs shrink-0">${esc(L('Done', '收起', 'Fertig', 'เสร็จสิ้น', 'Xong'))}</button>
                </div>
                <div class="grid grid-cols-7 sm:grid-cols-14 gap-1.5" role="radiogroup" aria-label="${esc(L('Choose Commander Portrait', '选择指挥官头像', 'Kommandantenporträt wählen', 'เลือกภาพประจำตัวผู้บัญชาการ', 'Chọn ảnh đại diện chỉ huy'))}">
                  ${COMMANDER_AVATARS.map((av) => {
                    const isSel = av.id === activeAvatar.id;
                    const lbl = avatarLabel(av, state.lang);
                    return `<button type="button" data-profile-avatar="${esc(av.id)}" role="radio" aria-checked="${isSel ? 'true' : 'false'}" title="${esc(lbl)}" aria-label="${esc(lbl)}" class="avatar-tile cursor-pointer ${isSel ? 'active' : ''}"><img src="${esc(av.src)}" alt="${esc(lbl)}" loading="lazy" /></button>`;
                  }).join('')}
                </div>
              </div>`
            : ''
        }
      </section>

      <!-- Accomplishments Showcase (6 Visual Medallions) -->
      <section id="prof-pinned-badges" class="floating-glass rounded-[4px] p-3.5 space-y-2.5 shrink-0">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-2 min-w-0">
            <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(L('Accomplishments', '荣誉与成就', 'Errungenschaften', 'ความสำเร็จ', 'Thành Tựu'))}</h2>
            <span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${profileAchSummary.unlocked} / ${profileAchSummary.total}</span>
          </div>
          <button id="prof-open-badges-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(
            L('All Badges →', '全部徽章 →', 'Alle Abzeichen →', 'เหรียญตราทั้งหมด →', 'Tất cả Huy hiệu →')
          )}</button>
        </div>

        <div class="grid grid-cols-3 sm:grid-cols-6 gap-2.5">
          ${showcaseProfileBadges
            .map((item) => {
              const name = achievementName(item.def, state.lang);
              const desc = achievementDesc(item.def, state.lang);
              const subText = item.unlocked
                ? achievementCategoryLabel(item.def.category, state.lang)
                : formatAchievementProgressText(item);
              const tooltip = `${name} · ${achievementTierLabel(item.def.tier, state.lang)} — ${desc}`;
              return `
                <button type="button" data-prof-open-badge="${esc(item.def.id)}" title="${esc(tooltip)}" class="achievement-card tier-${item.def.tier} ${
                  item.unlocked ? 'unlocked' : 'locked'
                } rounded-[4px] px-2 py-2 flex flex-col items-center text-center gap-1 cursor-pointer relative overflow-hidden min-w-0">
                  ${
                    item.pinned
                      ? `<span class="absolute top-1.5 right-1.5 text-[10px] leading-none text-[#fbbf24]" aria-hidden="true">★</span>`
                      : item.unlocked
                        ? `<span class="absolute top-1.5 right-1.5 text-[10px] leading-none text-[#5ef0a2]" aria-hidden="true">✓</span>`
                        : ''
                  }
                  ${renderAchievementBadgeSvg(item.def, item.unlocked, 32, { lang: state.lang })}
                  <span class="text-xs font-medium leading-tight truncate w-full ${
                    item.unlocked ? 'text-[#eef6ff]' : 'text-[#b4ceea]'
                  }">${esc(name)}</span>
                  <span class="text-[10px] font-mono leading-tight truncate w-full ${
                    item.unlocked ? 'text-[#88b8e6]' : 'text-[#88b0d8]'
                  }">${esc(subText)}</span>
                  ${
                    !item.unlocked && item.progressPct > 0
                      ? `<span class="absolute inset-x-0 bottom-0 h-[2px] bg-[#050e1e]/80" aria-hidden="true"><span class="block h-full bg-[#52a0f2]" style="width:${item.progressPct}%"></span></span>`
                      : ''
                  }
                </button>
              `;
            })
            .join('')}
        </div>
      </section>

      <!-- Lower Split: Campaign Progress (Allied & Soviet 14 Missions) + Recent Matches / Mastered Maps -->
      <div class="grid grid-cols-1 md:grid-cols-2 gap-3 shrink-0">
        <!-- Campaign Progress -->
        <section id="prof-campaign-progress" class="floating-glass rounded-[4px] p-3.5 space-y-3 flex flex-col justify-between">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(L('Campaign', '战役进度', 'Kampagne', 'แคมเปญ', 'Chiến Dịch'))}</h2>
              <span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${campaignClears} / ${TOTAL_RETAIL_CAMPAIGN_MISSIONS}</span>
            </div>
            <button id="prof-open-campaign-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(
              L('Campaign →', '前往战役 →', 'Kampagne →', 'ไปที่แคมเปญ →', 'Chiến dịch →')
            )}</button>
          </div>

          <div class="space-y-2.5">
            <div class="relative overflow-hidden rounded-[3px] border p-2.5 space-y-2" style="border-color:${alliedStyle.borderRgba};">
              <img src="${esc(alliedStyle.bannerArt)}" alt="" class="absolute inset-0 w-full h-full object-cover opacity-50 pointer-events-none select-none" />
              <div class="absolute inset-0 pointer-events-none" style="background:linear-gradient(96deg, rgba(5,14,32,0.92) 0%, rgba(7,22,48,0.72) 55%, rgba(10,32,68,0.52) 100%);"></div>
              <div class="relative space-y-1.5">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="inline-flex items-center gap-2 font-semibold text-[#cbe6ff]">
                    <span class="w-5 h-5 inline-flex items-center justify-center [&>svg]:w-5 [&>svg]:h-5">${alliedStyle.crestSvg}</span>
                    <span>${esc(L('Allied', '盟军战役', 'Alliierte', 'สัมพันธมิตร', 'Đồng Minh'))}</span>
                  </span>
                  <span class="font-mono text-[11px] text-[#7cc2ff]">${profileAchSummary.alliedCampaignClears} / ${ALLIED_RETAIL_SCENARIOS.length}</span>
                </div>
                <div class="grid grid-cols-7 gap-1.5">
                  ${renderCampaignMissionPips(ALLIED_RETAIL_SCENARIOS, 'allied')}
                </div>
              </div>
            </div>

            <div class="relative overflow-hidden rounded-[3px] border p-2.5 space-y-2" style="border-color:${sovietStyle.borderRgba};">
              <img src="${esc(sovietStyle.bannerArt)}" alt="" class="absolute inset-0 w-full h-full object-cover opacity-50 pointer-events-none select-none" />
              <div class="absolute inset-0 pointer-events-none" style="background:linear-gradient(96deg, rgba(24,7,12,0.92) 0%, rgba(44,11,18,0.72) 55%, rgba(68,16,22,0.52) 100%);"></div>
              <div class="relative space-y-1.5">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="inline-flex items-center gap-2 font-semibold text-[#fecaca]">
                    <span class="w-5 h-5 inline-flex items-center justify-center [&>svg]:w-5 [&>svg]:h-5">${sovietStyle.crestSvg}</span>
                    <span>${esc(L('Soviet', '苏军战役', 'Sowjets', 'โซเวียต', 'Xô Viết'))}</span>
                  </span>
                  <span class="font-mono text-[11px] text-[#fca5a5]">${profileAchSummary.sovietCampaignClears} / ${SOVIET_RETAIL_SCENARIOS.length}</span>
                </div>
                <div class="grid grid-cols-7 gap-1.5">
                  ${renderCampaignMissionPips(SOVIET_RETAIL_SCENARIOS, 'soviet')}
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Recent Matches / Mastered Maps (No OS clutter) -->
        <section id="prof-recent-activity" class="floating-glass rounded-[4px] p-3.5 space-y-2.5 flex flex-col">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="text-xs font-bold uppercase tracking-widest text-white">${esc(
                showMasteredMapsInActivity
                  ? L('Mastered Maps', '精通地图', 'Gemeisterte Karten', 'แผนที่เชี่ยวชาญ', 'Bản Đồ Tinh Thông')
                  : L('Recent Matches', '近期对局', 'Letzte Partien', 'แมตช์ล่าสุด', 'Trận Gần Đây')
              )}</h2>
              ${
                showMasteredMapsInActivity
                  ? `<span class="font-mono text-[11px] text-[#7cc2ff] shrink-0">${masteredMapsCount}</span>`
                  : totalGames > 0 || !live
                    ? `<span class="font-mono text-[11px] text-[#84aed8] shrink-0">${esc(
                        L(
                          `${effectiveWins}W – ${effectiveLosses}L`,
                          `${effectiveWins} 胜 – ${effectiveLosses} 负`,
                          `${effectiveWins}S – ${effectiveLosses}N`,
                          `ชนะ ${effectiveWins} – แพ้ ${effectiveLosses}`,
                          `${effectiveWins}T – ${effectiveLosses}B`
                        )
                      )}</span>`
                    : ''
              }
            </div>
            <button id="prof-open-lb-btn" type="button" class="text-xs text-[#7ec6ff] hover:text-white cursor-pointer shrink-0">${esc(L('Leaderboard →', '查看天梯榜 →', 'Rangliste →', 'ตารางอันดับ →', 'Bảng xếp hạng →'))}</button>
          </div>

          ${
            state.online.myProfileLoading
              ? `<div class="py-3 text-xs font-mono text-[#84b0dc]">${esc(L('Loading profile from VERA 20000 Online…', '正在从 VERA 20000 Online 加载档案…', 'Lade Profil von VERA 20000 Online…', 'กำลังโหลดโปรไฟล์จาก VERA 20000 Online…', 'Đang tải hồ sơ từ VERA 20000 Online…'))}</div>`
              : recentGames.length > 0
                ? `<div class="space-y-1.5">
                    ${recentGames
                      .map(
                        (g) => `
                      <div class="recessed-panel rounded-[3px] px-3 py-1.5 flex items-center justify-between gap-2 text-xs">
                        <div class="flex items-center gap-2 min-w-0">
                          <span class="font-medium text-[#e4f2ff] truncate">${esc(g.map || localizeGameModeLabel(g.mode))}</span>
                          <span class="text-[11px] text-[#7ca4ce] shrink-0">${esc(localizeGameModeLabel(g.mode))}</span>
                        </div>
                        <span class="font-mono text-[11px] font-bold shrink-0 ${g.won ? 'text-[#5ef0a2]' : 'text-[#f87171]'}">${esc(g.won ? L('WIN', '胜', 'SIEG', 'ชนะ', 'THẮNG') : L('LOSS', '负', 'NIED.', 'แพ้', 'THUA'))}</span>
                      </div>
                    `
                      )
                      .join('')}
                  </div>`
                : topMasteredMaps.length > 0
                  ? `<div class="space-y-1.5">
                      ${topMasteredMaps
                        .map(
                          (m) => `
                        <div class="recessed-panel rounded-[3px] px-3 py-1.5 flex items-center justify-between gap-2 text-xs">
                          <div class="min-w-0 flex items-center gap-2">
                            <span class="font-medium text-[#e4f2ff] truncate">${esc(m.displayName)}</span>
                            <span class="font-mono text-[11px] text-[#84aed8] shrink-0">${esc(L(`${m.wins}W`, `${m.wins} 胜`, `${m.wins}S`, `ชนะ ${m.wins}`, `${m.wins}T`))}${m.brutalWins > 0 ? ' ★' : ''}${m.fastWins > 0 ? ' ⚡' : ''}</span>
                          </div>
                          <button type="button" data-prof-play-map="${esc(m.key)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer shrink-0">${esc(
                            L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi')
                          )}</button>
                        </div>
                      `
                        )
                        .join('')}
                    </div>`
                  : live && !connected
                    ? `<div class="py-2 text-xs text-[#8cb4de] leading-relaxed">${esc(
                        L(
                          'Sign in to sync online matches, or win Skirmish games to track your favorite maps here.',
                          '登录 VERA 20000 Online 同步近期线上对局，或游玩单机遭遇战记录你的精通地图。',
                          'Melde dich an, um Online-Partien zu synchronisieren, oder gewinne Gefechte, um deine Lieblingskarten hier zu verfolgen.',
                          'เข้าสู่ระบบเพื่อซิงก์ประวัติแมตช์ออนไลน์ หรือชนะศึกประลองเพื่อบันทึกแผนที่โปรดที่นี่',
                          'Đăng nhập để đồng bộ trận trực tuyến, hoặc thắng Giao tranh để lưu bản đồ yêu thích tại đây.'
                        )
                      )}</div>`
                    : `<div class="py-2 flex flex-wrap items-center justify-between gap-2 text-xs text-[#8cb4de]">
                        <span>${esc(
                          isGuestLive
                            ? L('Guest sessions are unranked.', '访客会话不记录线上对局。', 'Gastsitzungen sind ungewertet.', 'เซสชันผู้เยี่ยมชมไม่บันทึกประวัติออนไลน์', 'Phiên khách không lưu lịch sử trực tuyến.')
                            : L('No online matches recorded yet.', '尚无线下或线上对局记录。', 'Noch keine Online-Partien aufgezeichnet.', 'ยังไม่มีประวัติแมตช์ออนไลน์', 'Chưa có trận trực tuyến nào.')
                        )}</span>
                        <button id="prof-empty-qm" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().subNav.quickmatch)}</button>
                      </div>`
          }

          ${
            pastSeasons.length > 0
              ? `<div class="pt-2 mt-auto border-t border-[#52a0f2]/18 flex flex-wrap items-center gap-2 text-xs">
                  <span class="text-[11px] font-semibold uppercase tracking-wider text-[#84aed8] shrink-0">${esc(L('Past Seasons', '历史赛季', 'Frühere Saisons', 'ซีซันที่ผ่านมา', 'Các mùa trước'))}</span>
                  ${pastSeasons
                    .map((s) => {
                      const sb = (Number.isFinite(s.os) ? launcherTierFromOs(s.os) : launcherTierFromBadge(s.badge)).badge;
                      return `
                        <div class="recessed-panel rounded-[3px] px-2.5 py-1 inline-flex items-center gap-1.5 text-xs">
                          ${renderRankBadgeSvg(sb, 16, { lang: state.lang })}
                          <span class="font-semibold text-white">S${s.season}</span>
                          <span class="font-mono text-[#7cc8ff]">#${s.rank}/${s.total}</span>
                        </div>
                      `;
                    })
                    .join('')}
                </div>`
              : ''
          }
        </section>
      </div>
    </div>
  `;

  document.getElementById('prof-refresh-btn')?.addEventListener('click', () => {
    void ensureMyProfileLoaded(true);
  });
  document.getElementById('prof-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
  const profAccountBtn = document.getElementById('prof-account-btn') as HTMLButtonElement | null;
  profAccountBtn?.addEventListener('click', async () => {
    if (profAccountBtn.disabled) return;
    profAccountBtn.disabled = true;
    try {
      if (isTauriRuntime()) {
        await persistConfig();
      }
      openOnlineAuthModal('manage');
    } finally {
      profAccountBtn.disabled = false;
    }
  });
  const profSignOutBtn = document.getElementById('prof-signout-btn') as HTMLButtonElement | null;
  profSignOutBtn?.addEventListener('click', async () => {
    if (profSignOutBtn.disabled) return;
    profSignOutBtn.disabled = true;
    try {
      if (isTauriRuntime()) {
        await persistConfig();
      }
      await performSignOut();
    } finally {
      profSignOutBtn.disabled = false;
    }
  });
  const profNameInput = document.getElementById('prof-player-name') as HTMLInputElement | null;
  if (profNameInput) {
    const commitName = () => {
      if (live && connected) return;
      const nm = profNameInput.value.trim().slice(0, 32);
      if (nm && nm !== state.user.name) {
        state.user.name = nm;
        const humanSeat = state.skirmish.seats.find((seat) => !seat.isAi);
        if (humanSeat) humanSeat.name = nm;
        const avatarImg = document.querySelector<HTMLImageElement>('#prof-avatar-toggle img');
        if (avatarImg) avatarImg.alt = nm;
        void persistConfig();
        renderChrome();
      }
      profNameInput.value = state.user.name;
      profNameInput.style.width = `${nameDisplayWidthCh(state.user.name)}ch`;
    };
    profNameInput.addEventListener('input', () => {
      profNameInput.style.width = `${nameDisplayWidthCh(profNameInput.value)}ch`;
    });
    profNameInput.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        profNameInput.blur();
      } else if (e.key === 'Escape') {
        profNameInput.value = state.user.name;
        profNameInput.style.width = `${nameDisplayWidthCh(state.user.name)}ch`;
        profNameInput.blur();
      }
    });
    profNameInput.addEventListener('change', commitName);
    profNameInput.addEventListener('blur', commitName);
  }
  const openAllBadges = () => {
    state.achievements.category = 'all';
    state.achievements.statusFilter = 'all';
    setTopSection('library', 'badges');
  };
  const openCampaignMission = (scenarioStem?: string, faction?: 'allied' | 'soviet'): void => {
    state.campaign.search = '';
    if (scenarioStem) {
      const targetStem = scenarioStem.trim().toUpperCase();
      const ct = tr().campaign;
      const groups = buildCampaignUiGroups(getProbeCampaigns(), {
        alliedTag: ct.alliedTag,
        sovietTag: ct.sovietTag,
        lang: state.lang,
      });
      const stripStem = (s: string) =>
        normalizeCampaignScenarioKey(s).replace(/\.(MAP|YRM|MPR|MMX)$/i, '');
      let matchedGroup = groups.find((g) => g.missions.some((m) => stripStem(m.scenario) === targetStem));
      let matchedMission = matchedGroup?.missions.find((m) => stripStem(m.scenario) === targetStem);
      if (!matchedGroup && faction) {
        matchedGroup = groups.find((g) => g.faction === faction);
        matchedMission = matchedGroup?.missions[0];
      }
      if (matchedGroup) {
        state.campaign.selectedCampaignId = matchedGroup.id;
        if (matchedMission) {
          state.campaign.selectedScenario = matchedMission.scenario;
        }
      }
    }
    setTopSection('campaign', 'campaign');
  };
  document.getElementById('prof-kpi-campaign')?.addEventListener('click', () => openCampaignMission());
  document.getElementById('prof-kpi-badges')?.addEventListener('click', openAllBadges);
  document.getElementById('prof-kpi-skirmish')?.addEventListener('click', () => setTopSection('skirmish', 'skirmish'));
  document.getElementById('prof-kpi-maps')?.addEventListener('click', () => setTopSection('library', 'maps'));
  document.getElementById('prof-open-campaign-btn')?.addEventListener('click', () => openCampaignMission());
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-open-campaign]').forEach((btn) => {
    btn.onclick = () => {
      const fac = btn.dataset.profOpenFaction === 'soviet' ? 'soviet' : btn.dataset.profOpenFaction === 'allied' ? 'allied' : undefined;
      openCampaignMission(btn.dataset.profOpenCampaign, fac);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-play-map]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.profPlayMap) openMasteredMapInLauncher(btn.dataset.profPlayMap);
    };
  });
  document.getElementById('prof-open-lb-btn')?.addEventListener('click', () => setSubTab('leaderboard'));
  document.getElementById('prof-empty-qm')?.addEventListener('click', () => setSubTab('quickmatch'));
  document.getElementById('prof-open-badges-btn')?.addEventListener('click', openAllBadges);
  stage.querySelectorAll<HTMLButtonElement>('[data-prof-open-badge]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.category = 'all';
      state.achievements.statusFilter = 'all';
      if (btn.dataset.profOpenBadge) {
        state.achievements.selectedId = btn.dataset.profOpenBadge;
      }
      setTopSection('library', 'badges');
    };
  });

  const toggleAvatarPicker = () => {
    state.online.profileAvatarPickerOpen = !state.online.profileAvatarPickerOpen;
    renderAll();
  };
  document.getElementById('prof-avatar-toggle')?.addEventListener('click', toggleAvatarPicker);
  document.getElementById('prof-avatar-link')?.addEventListener('click', toggleAvatarPicker);
  document.getElementById('prof-avatar-close')?.addEventListener('click', () => {
    state.online.profileAvatarPickerOpen = false;
    renderAll();
  });

  const profAvatarNameEl = document.getElementById('prof-avatar-name');
  stage.querySelectorAll<HTMLButtonElement>('[data-profile-avatar]').forEach((btn) => {
    const id = btn.dataset.profileAvatar!;
    const av = resolveAvatar(id);
    btn.addEventListener('mouseenter', () => {
      if (profAvatarNameEl) profAvatarNameEl.textContent = avatarLabel(av, state.lang);
    });
    btn.addEventListener('mouseleave', () => {
      if (profAvatarNameEl) profAvatarNameEl.textContent = avatarLabel(resolveAvatar(state.user.avatarId), state.lang);
    });
    btn.onclick = () => {
      selectUserAvatar(id);
    };
  });
}

function stripMapExtLower(fileName: string): string {
  return fileName.trim().toLowerCase().replace(/\.(map|yrm|mpr)$/i, '');
}

interface LocalMapLookupIndex {
  byNormPath: Map<string, LocalMapEntry>;
  byLowerFile: Map<string, LocalMapEntry[]>;
  byStem: Map<string, LocalMapEntry[]>;
  byLowerName: Map<string, LocalMapEntry[]>;
}

function buildLocalMapIndex(localMaps: readonly LocalMapEntry[]): LocalMapLookupIndex {
  const byNormPath = new Map<string, LocalMapEntry>();
  const byLowerFile = new Map<string, LocalMapEntry[]>();
  const byStem = new Map<string, LocalMapEntry[]>();
  const byLowerName = new Map<string, LocalMapEntry[]>();
  const push = (map: Map<string, LocalMapEntry[]>, key: string, entry: LocalMapEntry) => {
    const arr = map.get(key);
    if (arr) arr.push(entry);
    else map.set(key, [entry]);
  };
  for (const m of localMaps) {
    byNormPath.set(normalizePathForCompare(m.path), m);
    push(byLowerFile, m.filename.toLowerCase(), m);
    push(byStem, stripMapExtLower(m.filename), m);
    push(byLowerName, m.name.trim().toLowerCase(), m);
  }
  return { byNormPath, byLowerFile, byStem, byLowerName };
}

function findLocalMapForOnlineEntry(
  om: OnlineCatalogMap,
  index?: LocalMapLookupIndex
): LocalMapEntry | null {
  if (state.localMaps.length === 0) return null;
  const idx = index || buildLocalMapIndex(state.localMaps);
  const matchesSize = (m: LocalMapEntry) => !om.byteLength || m.sizeBytes === om.byteLength;

  if (om.installedPath) {
    const byPath = idx.byNormPath.get(normalizePathForCompare(om.installedPath));
    if (byPath) return byPath;
  }

  const targetStem = stripMapExtLower(om.fileName);
  const shaLower = om.sha256.trim().toLowerCase();
  // Prefer content-disambiguated `<stem>-<sha8>.map` ahead of exact/stem filenames on collisions.
  if (/^[0-9a-f]{64}$/.test(shaLower)) {
    const shaCandidates = idx.byStem.get(`${targetStem}-${shaLower.slice(0, 8)}`);
    const byShaStem = shaCandidates?.find(matchesSize);
    if (byShaStem) return byShaStem;
  }

  const fileCandidates = idx.byLowerFile.get(om.fileName.toLowerCase());
  const byFile = fileCandidates?.find(matchesSize);
  if (byFile) return byFile;

  const stemCandidates = idx.byStem.get(targetStem);
  const byStem = stemCandidates?.find(matchesSize);
  if (byStem) return byStem;

  if (om.installed) {
    const nameCandidates = idx.byLowerName.get(om.name.trim().toLowerCase());
    const byName = nameCandidates?.find(matchesSize) || nameCandidates?.[0];
    if (byName) return byName;
  }
  return null;
}

function resolveOnlineMapLocalTarget(
  om: OnlineCatalogMap,
  index?: LocalMapLookupIndex
): {
  localEntry: LocalMapEntry | null;
  localPath: string | null;
} {
  const localEntry = findLocalMapForOnlineEntry(om, index);
  const localPath = localEntry?.path || om.installedPath || null;
  return { localEntry, localPath };
}

function resolveOnlineMapPreviewUrl(om: OnlineCatalogMap): string | null {
  if (om.previewUrl && /^https?:\/\//i.test(om.previewUrl.trim())) {
    return om.previewUrl.trim();
  }
  const sha = om.sha256.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(sha)) return null;
  const base = (state.online.lobbyUrl || '').trim().replace(/\/+$/, '');
  if (!/^https?:\/\//i.test(base)) return null;
  return `${base}/v1/library/previews/${sha}.png`;
}

function getOnlineMapVisual(
  om: OnlineCatalogMap,
  localPath: string | null,
  fullSize = false
): { src: string | null; isWeb: boolean; fallbackSrc: string | null } {
  if (localPath) {
    const hd = state.hdPreviews[localPath];
    if (hd?.dataUrl) return { src: hd.dataUrl, isWeb: false, fallbackSrc: null };
    if (!fullSize) {
      const card = state.mapCardPreviews[localPath];
      if (card?.kind === 'hd' && card.dataUrl) return { src: card.dataUrl, isWeb: false, fallbackSrc: null };
    }
  }
  const localFallback = localPath ? state.mapCardPreviews[localPath]?.dataUrl || null : null;
  const webUrl = !state.onlinePreviewFailed.has(om.sha256) ? resolveOnlineMapPreviewUrl(om) : null;
  if (webUrl) {
    return { src: webUrl, isWeb: true, fallbackSrc: localFallback };
  }
  return { src: localFallback, isWeb: false, fallbackSrc: null };
}

function applyOnlineMapToActiveRoom(path: string, name: string): void {
  if (isLiveOnline() && state.online.room.inRoom && !state.online.room.isHost) return;
  state.online.room.localMapPath = path;
  state.online.room.officialMapFileName = null;
  state.online.room.localMapProbe = null;
  state.online.room.localMapProbeModeId = null;
  state.online.room.randomMapMeta = null;
  state.online.room.stagingDigest = '';
  state.activeRoom.mapId = guessFeaturedMapId(name);
  state.activeRoom.revision++;
  ensureHdPreview(path, true);
  if (state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(true);
  }
  openActiveRoom();
}

let activeOnlineLightboxSha: string | null = null;

async function downloadOnlineCatalogMapEntry(
  om: OnlineCatalogMap,
  opts: {
    playAfterDownload?: boolean;
    useInRoomAfterDownload?: boolean;
    hostAfterDownload?: boolean;
    initiatorSession?: { isActive: () => boolean };
  } = {}
): Promise<string | null> {
  const sha = om.sha256;
  if (state.online.downloadingSha.has(sha)) return null;
  const initiatedOnOnlineLibrary =
    !opts.initiatorSession && state.subTab === 'maps' && state.mapLibView === 'online';
  state.online.downloadingSha.add(sha);
  renderAll();
  if (activeOnlineLightboxSha === sha) refreshActiveModal();
  let navigatedAway = false;
  try {
    const savedPath = await downloadOnlineMap(state.online.lobbyUrl, state.engine.veraBin, sha, om.fileName);
    const found = state.online.catalog?.maps.find((m) => m.sha256 === sha) || om;
    found.installed = true;
    if (savedPath) found.installedPath = savedPath;
    state.achievements.record = recordLauncherAchievementAction(
      state.achievements.record,
      'online_map_downloaded'
    );
    saveAchievementRecord(state.achievements.record);
    syncAchievementsNow({ notify: true });
    showToast(`${tr().library.download}: ${found.name}`, 'success');
    await refreshLocalCatalogs();
    const resolvedPath = savedPath || resolveOnlineMapLocalTarget(found).localPath;
    const modalRootEl = document.getElementById('modal-root');
    const noOtherModalOpen = !modalRootEl || modalRootEl.classList.contains('hidden');
    const initiatorStillOpen = opts.initiatorSession
      ? opts.initiatorSession.isActive()
      : activeOnlineLightboxSha === sha;
    const stillOnOnlineLibrary =
      state.subTab === 'maps' && state.mapLibView === 'online' && noOtherModalOpen;
    const notInLiveRoom = !(isLiveOnline() && state.online.room.inRoom);
    const canHostAfterDownload =
      notInLiveRoom &&
      (opts.initiatorSession
        ? opts.initiatorSession.isActive()
        : (initiatedOnOnlineLibrary && stillOnOnlineLibrary) || activeOnlineLightboxSha === sha);
    if (opts.playAfterDownload && resolvedPath && initiatorStillOpen) {
      closeModal();
      setSkirmishMapPath(resolvedPath);
      setTopSection('skirmish', 'skirmish');
      navigatedAway = true;
    } else if (opts.useInRoomAfterDownload && resolvedPath && initiatorStillOpen) {
      closeModal();
      applyOnlineMapToActiveRoom(resolvedPath, found.name);
      navigatedAway = true;
    } else if (opts.hostAfterDownload && resolvedPath && canHostAfterDownload) {
      if (activeOnlineLightboxSha === sha || opts.initiatorSession?.isActive()) {
        closeModal();
      }
      navigatedAway = true;
      hostRoomWithMap({
        path: resolvedPath,
        name: found.name,
        maxPlayers: found.players,
        onlineSha: found.sha256,
      });
    }
    return resolvedPath;
  } catch (err) {
    showToast(String(err), 'warning');
    return null;
  } finally {
    state.online.downloadingSha.delete(sha);
    renderAll();
    if (!navigatedAway && activeOnlineLightboxSha === sha) {
      refreshActiveModal();
    }
  }
}

function renderMapLibrary(stage: HTMLElement): void {
  const prevScrollBox = document.getElementById('ml-scroll-box');
  const prevScrollTop = prevScrollBox ? prevScrollBox.scrollTop : 0;
  cleanupMapLibraryObservers();

  const t = tr().library;
  const eu = tr().engineUi;
  const ou = tr().onlineUi;
  const q = state.librarySearch.trim().toLowerCase();
  const mf = state.mapFilter;
  const hasLocal = state.localMaps.length > 0;
  const view = state.mapLibView === 'local' && !hasLocal && !isTauriRuntime() ? 'featured' : state.mapLibView;
  const favSet = new Set(state.favoriteMaps);

  const sortOptions = getMapSortOptions(state.lang);
  const theaters = Array.from(new Set(state.localMaps.map((m) => m.theater))).sort();
  const localList = sortLocalMaps(
    state.localMaps.filter((m) => {
      if (mf.onlyFavorites && !favSet.has(m.path) && !favSet.has(m.filename)) return false;
      if (mf.players === '8+') {
        if (m.maxPlayers <= 8) return false;
      } else if (mf.players !== 'all' && m.maxPlayers !== Number(mf.players)) {
        return false;
      }
      if (mf.theater !== 'all' && m.theater !== mf.theater) return false;
      if (mf.source !== 'all' && m.source !== mf.source) return false;
      if (
        q &&
        !m.name.toLowerCase().includes(q) &&
        !m.filename.toLowerCase().includes(q) &&
        !m.theater.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    }),
    mf.sort,
    state.recentMaps
  );
  const onlineAll = state.online.catalog?.maps || [];
  const onlineCatCounts: Record<string, number> = { all: onlineAll.length };
  for (const cat of ONLINE_MAP_CATEGORIES) {
    if (cat.id !== 'all') onlineCatCounts[cat.id] = 0;
  }
  let onlineList: OnlineCatalogMap[] = [];
  let onlineInstalledTotal = 0;
  const onlineLocalPathBySha = new Map<string, string | null>();
  if (view === 'online') {
    const localIdx = buildLocalMapIndex(state.localMaps);
    for (const m of onlineAll) {
      const { localPath } = resolveOnlineMapLocalTarget(m, localIdx);
      onlineLocalPathBySha.set(m.sha256, localPath);
      const isInst = m.installed || Boolean(localPath);
      if (isInst) onlineInstalledTotal += 1;
      for (const cat of ONLINE_MAP_CATEGORIES) {
        if (cat.id !== 'all' && matchesOnlineMapCategory(m, cat.id)) {
          onlineCatCounts[cat.id] += 1;
        }
      }
    }
    onlineList = sortOnlineMaps(
      onlineAll.filter((m) => {
        if (state.onlineMapHideInstalled) {
          const lp = onlineLocalPathBySha.get(m.sha256) ?? null;
          if (m.installed || Boolean(lp)) return false;
        }
        if (state.onlineMapCategory !== 'all' && !matchesOnlineMapCategory(m, state.onlineMapCategory)) {
          return false;
        }
        if (state.onlineMapPlayers === '8+') {
          if (m.players <= 8) return false;
        } else if (state.onlineMapPlayers !== 'all' && m.players !== Number(state.onlineMapPlayers)) {
          return false;
        }
        if (
          q &&
          !m.name.toLowerCase().includes(q) &&
          !m.fileName.toLowerCase().includes(q) &&
          !m.categories.some((c) => c.toLowerCase().includes(q)) &&
          !formatOnlineMapCardTags(m, state.lang).some((tag) => tag.toLowerCase().includes(q))
        ) {
          return false;
        }
        return true;
      }),
      state.onlineMapSort,
      onlineLocalPathBySha,
      state.recentMaps
    );
  }
  const visibleOnlineSlice = onlineList.slice(0, state.onlineMapVisibleLimit);
  const remainingOnlineCount = Math.max(0, onlineList.length - visibleOnlineSlice.length);
  const featuredList = Object.values(MAPS).filter((m) => {
    const mt = mapText(m.id);
    return !q || mt.name.toLowerCase().includes(q) || m.theater.toLowerCase().includes(q);
  });

  const cachedHdTotal = countLocalCachedHdMaps();
  const totalLocalCount = state.localMaps.length;
  const allLocalHdReady = totalLocalCount > 0 && cachedHdTotal >= totalLocalCount;
  const visibleLocalSlice = localList.slice(0, state.mapLibVisibleLimit);
  const remainingLocalCount = Math.max(0, localList.length - visibleLocalSlice.length);

  const sourceBadge = (src: string) => {
    if (src === 'generated') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#241b07] text-[#fbbf24]">${esc(eu.sourceGenerated)}</span>`;
    if (src === 'retail-loose') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#0d223c] text-[#7cc4ff]">${esc(eu.sourceRetail)}</span>`;
    if (src === 'custom') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#182138] text-[#c4b5fd]">${esc(eu.sourceCustom)}</span>`;
    return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#0b2a24] text-[#5ee89c]">${esc(eu.sourceVeraMaps)}</span>`;
  };

  const seedsHtml =
    state.savedMapSeeds.length > 0
      ? `<div class="mb-3 recessed-panel rounded-[3px] p-2.5 space-y-2 text-xs">
          <div class="flex items-center justify-between">
            <span class="text-[11px] font-bold uppercase tracking-wider text-[#fbbf24]">★ ${esc(
              L(
                `Saved VR1 Map Seeds (${state.savedMapSeeds.length})`,
                `已收藏的 VR1 随机种子 (${state.savedMapSeeds.length})`,
                `Gespeicherte VR1-Karten-Seeds (${state.savedMapSeeds.length})`
              ,
                `ซี้ดแผนที่ VR1 ที่บันทึกไว้ (${state.savedMapSeeds.length})`,
                `Mã seed bản đồ VR1 đã lưu (${state.savedMapSeeds.length})`
              )
            )}</span>
          </div>
          <div class="flex flex-wrap gap-1.5">
            ${state.savedMapSeeds
              .slice(0, 12)
              .map(
                (s) => `
              <div class="flex items-center gap-1 bg-[#081529]/90 border border-[#52a0f2]/35 rounded-[2px] pl-2 pr-1 py-1">
                <button data-seed-use="${esc(s.code)}" data-seed-path="${esc(s.mapPath || '')}" class="font-mono text-[11px] text-[#cde6ff] hover:text-white cursor-pointer" title="${esc(s.code)}">${esc(s.label)} · ${esc(s.code.slice(0, 12))}</button>
                <button data-copy-seed-link="${esc(s.code)}" data-copy-seed-label="${esc(s.label)}" data-copy-seed-players="${s.players}" class="text-[#82c0f8] hover:text-white px-1 cursor-pointer text-[11px]" title="${esc(L('Copy Discord Seed Link', '复制 Discord 种子链接', 'Discord-Seed-Link kopieren', 'คัดลอกลิงก์ซี้ดสำหรับ Discord', 'Sao chép liên kết seed Discord'))}">🔗</button>
                <button data-seed-del="${esc(s.code)}" class="text-[#789ec8] hover:text-[#ff7878] px-1 cursor-pointer" title="${esc(L('Remove bookmark', '删除收藏', 'Lesezeichen entfernen', 'ลบบุ๊กมาร์ก', 'Xóa dấu trang'))}">✕</button>
              </div>
            `
              )
              .join('')}
          </div>
        </div>`
      : '';

  setHtmlPreservingImages(
    stage,
    `
    ${renderPreflightBannerHtml(state.lang, getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.mapsTitle)}</h1>
      <div class="flex flex-wrap items-center gap-2">
        <div class="flex rounded-[2px] overflow-hidden border border-[#52a0f2]/35">
          <button id="ml-tab-local" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'local' ? 'btn-cobalt' : 'btn-steel'}">${esc(eu.localMapsTab)} (${state.localMaps.length})</button>
          ${
            isTauriRuntime() || Boolean(state.online.catalog)
              ? `<button id="ml-tab-online" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'online' ? 'btn-cobalt' : 'btn-steel'}">${esc(ou.onlineLibraryTab)}${state.online.catalog ? ` (${state.online.catalog.total.toLocaleString()})` : ''}</button>`
              : ''
          }
          <button id="ml-tab-feat" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'featured' ? 'btn-cobalt' : 'btn-steel'}">${esc(eu.featuredMapsTab)}</button>
        </div>
        ${isTauriRuntime() ? `<button id="ml-import-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Import Maps…', '导入地图…', 'Karten importieren…', 'นำเข้าแผนที่…', 'Nhập bản đồ…'))}</button>` : ''}
        ${isTauriRuntime() && state.engine.veraDataDir ? `<button id="ml-open-dir-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Open Maps Folder', '打开 Maps 目录', 'Kartenordner öffnen', 'เปิดโฟลเดอร์แผนที่', 'Mở thư mục bản đồ'))}">📂</button>` : ''}
        <button id="ml-gen-btn" class="btn-amber h-8 px-3 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
        <input id="map-lib-search" value="${esc(state.librarySearch)}" placeholder="${esc(t.mapsSearch)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-44 backdrop-blur-md" />
      </div>
    </div>
    ${
      view === 'local'
        ? `<div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div class="flex flex-wrap items-center gap-1.5">
              <button id="ml-fav-toggle" class="h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer ${mf.onlyFavorites ? 'btn-amber' : 'btn-steel'}" aria-pressed="${mf.onlyFavorites}">★ ${esc(L('Favorites', '收藏', 'Favoriten', 'รายการโปรด', 'Yêu thích'))} (${state.favoriteMaps.length})</button>
              <div class="flex rounded-[2px] overflow-hidden border border-[#52a0f2]/30">
                ${(['all', '2', '4', '6', '8', '8+'] as const)
                  .map(
                    (p) =>
                      `<button data-ml-players="${p}" class="h-7 px-2 font-mono font-semibold cursor-pointer ${mf.players === p ? 'btn-cobalt' : 'btn-steel'}">${p === 'all' ? esc(L('All P', '全部人数', 'Alle', 'ทุกจำนวน', 'Mọi số người')) : p === '8+' ? '8+P' : `${p}P`}</button>`
                  )
                  .join('')}
              </div>
              <select id="ml-theater-sel" class="sc-input h-7 px-2 rounded-[2px] text-xs">
                <option value="all" ${mf.theater === 'all' ? 'selected' : ''}>${esc(L('All Theaters', '全部气候', 'Alle Gebiete', 'ทุกสมรภูมิ', 'Mọi địa hình'))}</option>
                ${theaters.map((th) => `<option value="${esc(th)}" ${mf.theater === th ? 'selected' : ''}>${esc(tr().theaters[th] || th)}</option>`).join('')}
              </select>
              <select id="ml-source-sel" class="sc-input h-7 px-2 rounded-[2px] text-xs">
                <option value="all" ${mf.source === 'all' ? 'selected' : ''}>${esc(L('All Sources', '全部来源', 'Alle Quellen', 'ทุกแหล่งที่มา', 'Mọi nguồn'))}</option>
                <option value="vera-maps" ${mf.source === 'vera-maps' ? 'selected' : ''}>${esc(eu.sourceVeraMaps)}</option>
                <option value="generated" ${mf.source === 'generated' ? 'selected' : ''}>${esc(eu.sourceGenerated)}</option>
                <option value="retail-loose" ${mf.source === 'retail-loose' ? 'selected' : ''}>${esc(eu.sourceRetail)}</option>
                <option value="custom" ${mf.source === 'custom' ? 'selected' : ''}>${esc(eu.sourceCustom)}</option>
              </select>
              <select id="ml-local-sort" class="sc-input h-7 px-2 rounded-[2px] text-xs" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
                ${sortOptions.map((opt) => `<option value="${opt.id}" ${mf.sort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
              </select>
            </div>
            ${
              isTauriRuntime() && totalLocalCount > 0
                ? (() => {
                    const labels = getBatchHdButtonLabels();
                    const activeText = state.collectionBatchRendering
                      ? labels.stop
                      : allLocalHdReady
                        ? labels.ready
                        : labels.missing;
                    return `<div class="flex items-center gap-2">
                    <span id="ml-hd-progress" class="font-mono text-[11px] text-[#8bc4f8]">${esc(L(`${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} 高清已缓存`, `${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} HD`))}</span>
                    <button id="ml-batch-hd-btn" data-size-label="${esc(labels.sizeLabel)}" ${allLocalHdReady && !state.collectionBatchRendering ? 'disabled' : ''} class="h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer stable-label-btn ${state.collectionBatchRendering ? 'btn-amber' : allLocalHdReady ? 'btn-steel opacity-55 cursor-default' : 'btn-steel'}"><span>${esc(activeText)}</span></button>
                  </div>`;
                  })()
                : ''
            }
          </div>`
        : view === 'online'
          ? `<div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div class="flex flex-wrap items-center gap-1">
                ${ONLINE_MAP_CATEGORIES.map((cat) => {
                  const cnt = onlineCatCounts[cat.id] ?? 0;
                  const active = state.onlineMapCategory === cat.id;
                  return `<button type="button" data-ml-online-cat="${cat.id}" class="h-7 px-2.5 rounded-[3px] border font-semibold cursor-pointer transition-colors ${
                    active
                      ? 'bg-[#154586]/90 border-[#72c6ff]/75 text-white shadow-[0_0_10px_rgba(68,162,255,0.28)]'
                      : 'bg-[#061224]/70 border-[#52a0f2]/20 text-[#98bfe6] hover:text-white hover:bg-[#0d2444]/80 hover:border-[#6ebbff]/45'
                  }">${esc(L(cat.labelEn, cat.labelZh, cat.labelDe, cat.labelTh, cat.labelVi))}<span class="font-mono text-[10px] opacity-70 ml-1.5">${cnt}</span></button>`;
                }).join('')}
              </div>
              <div class="flex flex-wrap items-center gap-1.5 shrink-0">
                <select id="ml-online-sort" class="sc-input h-7 px-2 rounded-[3px] text-xs" aria-label="${esc(L('Sort online maps', '在线地图排序', 'Online-Karten sortieren', 'เรียงลำดับแผนที่ออนไลน์', 'Sắp xếp bản đồ trực tuyến'))}">
                  ${sortOptions.map((opt) => `<option value="${opt.id}" ${state.onlineMapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
                </select>
                <button type="button" id="ml-online-hide-installed" aria-pressed="${state.onlineMapHideInstalled}" class="h-7 px-2.5 rounded-[3px] border font-semibold cursor-pointer transition-colors ${
                  state.onlineMapHideInstalled
                    ? 'bg-[#5a3506]/90 border-[#f6ad3c]/75 text-[#ffe3a8]'
                    : 'bg-[#061224]/70 border-[#52a0f2]/20 text-[#98bfe6] hover:text-white hover:bg-[#0d2444]/80 hover:border-[#6ebbff]/45'
                }" title="${esc(L('Hide maps you already have installed', '只看尚未下载的新地图', 'Bereits installierte Karten ausblenden', 'ซ่อนแผนที่ที่ติดตั้งไว้ในเครื่องแล้ว', 'Ẩn các bản đồ đã cài trên máy'))}">${esc(
                  L(`Hide Installed (${onlineInstalledTotal})`, `隐藏已安装 (${onlineInstalledTotal})`, `Installierte ausblenden (${onlineInstalledTotal})`, `ซ่อนที่ติดตั้งแล้ว (${onlineInstalledTotal})`, `Ẩn đã cài (${onlineInstalledTotal})`)
                )}</button>
                <div class="flex rounded-[3px] overflow-hidden border border-[#52a0f2]/25 bg-[#061224]/70 shrink-0">
                  ${(['all', '2', '4', '6', '8', '8+'] as const)
                    .map(
                      (p) =>
                        `<button type="button" data-ml-online-players="${p}" class="h-7 px-2 font-mono font-semibold cursor-pointer transition-colors ${
                          state.onlineMapPlayers === p
                            ? 'bg-[#154586]/90 text-white'
                            : 'text-[#8cb4de] hover:text-white hover:bg-[#0d2444]/80'
                        }">${p === 'all' ? esc(L('All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả')) : p === '8+' ? '8+P' : `${p}P`}</button>`
                    )
                    .join('')}
                </div>
              </div>
            </div>`
          : ''
    }
    <div id="ml-scroll-box" class="floating-glass rounded-[4px] flex-1 min-h-[320px] lg:min-h-0 p-4 overflow-y-auto">
      ${view === 'local' ? seedsHtml : ''}
      ${
        view === 'local'
          ? localList.length === 0
            ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                <p>${esc(eu.noLocalMapsFound)}</p>
                <div class="flex gap-2">
                  <button id="ml-empty-gen" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
                  <button id="ml-empty-refresh" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                </div>
              </div>`
            : `<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5 gap-3">
                ${visibleLocalSlice
                  .map((m) => {
                    const isFav = favSet.has(m.path) || favSet.has(m.filename);
                    const vis = getMapCardVisual(m.path, m.theater);
                    const mapMastery = lookupMapMastery(state.achievements.record, [m.path, m.filename, m.name]);
                    const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                    return `
                  <div data-map-card-path="${esc(m.path)}" data-preview-kind="${vis.kind}" class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group transition-colors hover:border-[#62b8ff]/55">
                    <button type="button" data-lightbox-local-map="${esc(m.path)}" class="relative aspect-[16/10] w-full bg-[#02050a] border-b border-[#52a0f2]/20 overflow-hidden cursor-pointer block text-left">
                      <img data-map-card-img ${vis.src ? `src="${vis.src}" decoding="sync"` : 'loading="lazy"'} alt="${esc(m.name)}" class="w-full h-full object-cover ${vis.src ? 'transition-transform duration-300 opacity-100' : 'transition-[opacity,transform] duration-300 opacity-0'} group-hover:scale-[1.03]" />
                      <span data-map-card-badge class="absolute top-1.5 left-1.5">${renderMapCardStatusBadgeHtml(vis.kind, vis.isRendering)}</span>
                      ${masteryPipHtml ? `<span class="absolute bottom-1.5 left-1.5 z-[2]">${masteryPipHtml}</span>` : ''}
                      <span class="absolute bottom-1.5 right-1.5 w-6 h-6 rounded-[2px] text-[11px] font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cde6ff] flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity">⤢</span>
                    </button>
                    <div class="p-2.5 flex-1 flex flex-col justify-between gap-2 text-xs">
                      <div class="min-w-0">
                        <div class="flex items-center gap-1.5">
                          <button data-fav-map="${esc(m.path)}" class="text-sm leading-none cursor-pointer shrink-0 ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(L('Favorite map', '收藏地图', 'Karte favorisieren', 'ติดดาวแผนที่โปรด', 'Đánh dấu bản đồ yêu thích'))}">${isFav ? '★' : '☆'}</button>
                          <div class="font-bold text-[13px] text-white truncate" title="${esc(m.filename)}">${esc(m.name)}</div>
                        </div>
                      </div>
                      <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/18">
                        <div class="flex items-center gap-1.5 text-[10px] text-[#8cb2dc] min-w-0 truncate">
                          <span class="font-mono text-[#78c4ff]">${m.maxPlayers}P</span>
                          <span>·</span>
                          <span>${esc(tr().theaters[m.theater] || m.theater)}</span>
                          <span>·</span>
                          <span>${formatBytes(m.sizeBytes)}</span>
                        </div>
                        <div class="flex items-center gap-1 shrink-0">
                          <button type="button" data-host-local-map="${esc(m.path)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer" title="${esc(L('Host an online room with this map', '用此地图创建在线房间', 'Online-Raum mit dieser Karte hosten', 'สร้างห้องออนไลน์ด้วยแผนที่นี้', 'Tạo phòng trực tuyến với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                          <button type="button" data-play-local-map="${esc(m.path)}" class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi'))}</button>
                        </div>
                      </div>
                    </div>
                  </div>
                `;
                  })
                  .join('')}
              </div>
              ${
                remainingLocalCount > 0
                  ? `<div class="mt-4 flex justify-center">
                      <button id="ml-show-more-btn" class="btn-steel h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                        L(
                          `Show More Maps (${remainingLocalCount} remaining)`,
                          `加载更多地图（剩余 ${remainingLocalCount} 张）`,
                          `Mehr Karten anzeigen (${remainingLocalCount} verbleibend)`
                        ,
                          `แสดงแผนที่เพิ่มเติม (เหลืออีก ${remainingLocalCount})`,
                          `Xem thêm bản đồ (còn ${remainingLocalCount})`
                        )
                      )}</button>
                    </div>`
                  : ''
              }`
          : view === 'online'
            ? state.online.catalogLoading && !state.online.catalog
              ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                  <div class="w-6 h-6 rounded-full border-2 border-[#5cc0ff] border-t-transparent animate-spin"></div>
                  <div>${esc(ou.loadingCatalog)}</div>
                </div>`
              : onlineList.length === 0
                ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                    <div>${esc(
                      onlineAll.length > 0
                        ? L('No maps match the active filters.', '当前筛选条件下没有匹配的在线地图。', 'Keine Karten entsprechen den aktiven Filtern.', 'ไม่พบแผนที่ที่ตรงกับตัวกรองปัจจุบัน', 'Không có bản đồ nào khớp bộ lọc đang chọn.')
                        : L('Online map catalog is empty.', '在线地图库当前为空。', 'Der Online-Kartenkatalog ist leer.', 'คลังแผนที่ออนไลน์ว่างเปล่า', 'Danh mục bản đồ trực tuyến đang trống.')
                    )}</div>
                    <div class="flex items-center gap-2">
                      ${
                        onlineAll.length > 0
                          ? `<button type="button" id="ml-online-reset-filters" class="btn-cobalt h-8 px-4 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(
                              L('Reset Filters', '重置筛选', 'Filter zurücksetzen', 'ล้างตัวกรอง', 'Đặt lại bộ lọc')
                            )}</button>`
                          : ''
                      }
                      <button type="button" id="ml-online-refresh" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                    </div>
                  </div>`
                : `<div class="mb-3 flex flex-wrap items-center justify-between gap-2 text-xs text-[#8eb6e0]">
                    <span title="rev ${state.online.catalog?.revision ?? 0} (${esc(lobbyHostLabel())})">${esc(
                      L(
                        `Showing ${visibleOnlineSlice.length} of ${onlineList.length.toLocaleString()} maps · Click any preview to inspect full size`,
                        `显示 ${visibleOnlineSlice.length} / ${onlineList.length.toLocaleString()} 张在线地图 · 点击地图预览可放大查看或直接下载游玩`,
                        `Zeige ${visibleOnlineSlice.length} von ${onlineList.length.toLocaleString()} Karten · Vorschau anklicken für Vollbild`
                      ,
                        `แสดง ${visibleOnlineSlice.length} จาก ${onlineList.length.toLocaleString()} แผนที่ · คลิกภาพตัวอย่างเพื่อขยายดูขนาดเต็ม`,
                        `Hiển thị ${visibleOnlineSlice.length} / ${onlineList.length.toLocaleString()} bản đồ · Nhấp vào ảnh xem trước để phóng to`
                      )
                    )}</span>
                    <button id="ml-online-refresh" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                  </div>
                  <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5 gap-3">
                    ${visibleOnlineSlice
                      .map((m) => {
                        const busy = state.online.downloadingSha.has(m.sha256);
                        const localPath = onlineLocalPathBySha.get(m.sha256) ?? null;
                        const isInstalled = m.installed || Boolean(localPath);
                        const vis = getOnlineMapVisual(m, localPath);
                        const mapMastery = lookupMapMastery(state.achievements.record, [localPath, m.fileName, m.name]);
                        const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                        const alreadyLoaded = Boolean(
                          vis.src && (!vis.isWeb || loadedOnlinePreviewSrcs.has(vis.src))
                        );
                        const previewClasses = alreadyLoaded
                          ? 'w-full h-full object-cover transition-transform duration-300 opacity-100 group-hover:scale-[1.03]'
                          : vis.isWeb
                            ? 'w-full h-full object-cover transition-[opacity,transform] duration-300 opacity-0 group-hover:scale-[1.03]'
                            : `w-full h-full object-cover transition-[opacity,transform] duration-300 ${vis.src ? 'opacity-100' : 'opacity-0'} group-hover:scale-[1.03]`;
                        return `
                      <div data-online-card-sha="${esc(m.sha256)}" class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group transition-colors hover:border-[#62b8ff]/55">
                        <button type="button" data-lightbox-online-sha="${esc(m.sha256)}" class="relative aspect-[16/10] w-full bg-[#030914] border-b border-[#52a0f2]/20 overflow-hidden cursor-pointer block text-left">
                          <div data-online-preview-skeleton class="${alreadyLoaded ? 'hidden ' : ''}absolute inset-0 ${vis.src ? 'map-preview-shimmer' : 'bg-[#040c18]'} flex items-center justify-center">
                            <span class="text-[11px] font-mono text-[#5278a4] uppercase tracking-wider">${esc(vis.src ? L('Loading preview…', '加载预览…', 'Lade Vorschau…', 'กำลังโหลดตัวอย่าง…', 'Đang tải ảnh xem trước…') : `${m.players}P`)}</span>
                          </div>
                          ${
                            vis.src
                              ? `<img data-map-card-img data-online-preview-img="${esc(m.sha256)}" ${vis.fallbackSrc ? `data-fallback-src="${esc(vis.fallbackSrc)}"` : ''} src="${esc(vis.src)}" alt="${esc(m.name)}" ${alreadyLoaded ? 'decoding="sync"' : 'loading="lazy" decoding="async"'} referrerpolicy="no-referrer" class="relative z-[1] ${previewClasses}" />`
                              : ''
                          }
                          ${
                            isInstalled
                              ? `<span class="absolute top-1.5 left-1.5 z-[2] px-1.5 py-0.5 rounded-[2px] text-[10px] font-semibold bg-[#062418]/90 border border-[#36e388]/55 text-[#5ef0a2] shadow">✓ ${esc(L('Installed', '已安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}</span>`
                              : ''
                          }
                          <span class="absolute top-1.5 right-1.5 z-[2] px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#d4ecff]">${m.players}P</span>
                          ${masteryPipHtml ? `<span class="absolute bottom-1.5 left-1.5 z-[2]">${masteryPipHtml}</span>` : ''}
                          <span class="absolute bottom-1.5 right-1.5 z-[2] w-6 h-6 rounded-[2px] text-[11px] font-mono bg-[#061224]/85 border border-[#5cb0ff]/40 text-[#cde6ff] flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity">⤢</span>
                        </button>
                        <div class="p-2.5 flex-1 flex flex-col justify-between gap-2 text-xs">
                          <div class="min-w-0">
                            <div class="font-bold text-[13px] leading-snug text-white line-clamp-2" title="${esc(m.name)} (${esc(m.fileName)})">${esc(m.name)}</div>
                          </div>
                          <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/18">
                            <div class="flex items-center gap-1.5 text-[10px] text-[#8cb2dc] min-w-0 truncate">
                              <span class="font-mono shrink-0">${formatBytes(m.byteLength)}</span>
                              ${formatOnlineMapCardTags(m, state.lang)
                                .slice(0, 2)
                                .map((tag) => `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#0d223c]/85 text-[#88c8ff] truncate">${esc(tag)}</span>`)
                                .join('')}
                            </div>
                            ${
                              isInstalled
                                ? localPath
                                  ? `<div class="flex items-center gap-1 shrink-0">
                                       <button type="button" data-host-online-local="${esc(localPath)}" data-host-online-name="${esc(m.name)}" data-host-online-players="${m.players}" data-host-online-sha="${esc(m.sha256)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer" title="${esc(L('Host an online room with this map', '用此地图创建在线房间', 'Online-Raum mit dieser Karte hosten', 'สร้างห้องออนไลน์ด้วยแผนที่นี้', 'Tạo phòng trực tuyến với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                                       <button type="button" data-play-local-map="${esc(localPath)}" class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi'))}</button>
                                     </div>`
                                  : `<span class="text-[11px] font-semibold text-[#5ef0a2] shrink-0">✓</span>`
                                : `<div class="flex items-center gap-1 shrink-0">
                                     <button type="button" data-host-online-sha="${esc(m.sha256)}" data-host-online-file="${esc(m.fileName)}" data-host-online-name="${esc(m.name)}" data-host-online-players="${m.players}" ${busy ? 'disabled' : ''} class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer ${busy ? 'opacity-65 cursor-wait' : ''}" title="${esc(L('Download & Host a room with this map', '下载并用此地图创建房间', 'Herunterladen & Raum mit dieser Karte hosten', 'ดาวน์โหลดและสร้างห้องด้วยแผนที่นี้', 'Tải về & Tạo phòng với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                                     <button type="button" data-dl-online-sha="${esc(m.sha256)}" data-dl-online-file="${esc(m.fileName)}" data-dl-online-name="${esc(m.name)}" ${busy ? 'disabled' : ''} class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer ${busy ? 'opacity-65 cursor-wait' : ''}">${esc(busy ? ou.downloadingTag : t.download)}</button>
                                   </div>`
                            }
                          </div>
                        </div>
                      </div>
                    `;
                      })
                      .join('')}
                  </div>
                  ${
                    remainingOnlineCount > 0
                      ? `<div class="mt-4 flex items-center justify-center gap-2">
                          <button type="button" id="ml-online-show-more-btn" class="btn-steel h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                            L(
                              `Show More Maps (${remainingOnlineCount} remaining)`,
                              `加载更多地图（剩余 ${remainingOnlineCount} 张）`,
                              `Mehr Karten anzeigen (${remainingOnlineCount} verbleibend)`
                            ,
                              `แสดงแผนที่เพิ่มเติม (เหลืออีก ${remainingOnlineCount})`,
                              `Xem thêm bản đồ (còn ${remainingOnlineCount})`
                            )
                          )}</button>
                          <button type="button" id="ml-online-show-all-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer text-[#8bc6ff]">${esc(
                            L('Show All', '显示全部', 'Alle anzeigen', 'แสดงทั้งหมด', 'Hiện tất cả')
                          )}</button>
                        </div>`
                      : ''
                  }`
            : `<div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-4 gap-3.5">
                ${featuredList
                  .map((m) => {
                    const mt = mapText(m.id);
                    const prev = getFeaturedMapPreview(m, false);
                    const mapMastery = lookupMapMastery(state.achievements.record, [
                      prev.localPath,
                      m.id,
                      I18N.en.maps[m.id]?.name,
                      mt.name,
                    ]);
                    const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                    return `
                    <div ${prev.localPath ? `data-map-card-path="${esc(prev.localPath)}"` : ''} class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group">
                      <button type="button" data-featured-lightbox="${m.id}" class="relative aspect-[4/3] w-full border-b border-[#52a0f2]/30 overflow-hidden cursor-pointer block text-left">
                        <img data-map-card-img src="${prev.src}" alt="" class="w-full h-full object-cover transition-transform duration-300 group-hover:scale-[1.03]" />
                        <span data-map-card-badge class="absolute top-2 left-2">${prev.isLiveHd ? renderMapCardStatusBadgeHtml('hd', false) : prev.isLoading ? renderMapCardStatusBadgeHtml('fallback', true) : ''}</span>
                        <span class="absolute top-2 right-2 px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/85 border border-[#5cb0ff]/45 text-[#c8e4ff]">${m.capacity}P · ${esc(tr().theaters[m.theater] || m.theater)}</span>
                        ${masteryPipHtml ? `<span class="absolute bottom-2 left-2 z-[2]">${masteryPipHtml}</span>` : ''}
                      </button>
                      <div class="p-3 flex-1 flex flex-col justify-between gap-2 text-xs">
                        <div>
                          <div class="font-bold text-sm text-white truncate">${esc(mt.name)}</div>
                          <div class="text-[#8cb2dc] mt-0.5">${esc(mt.author)} · ${esc(m.size)}</div>
                        </div>
                        <div class="flex items-center justify-between pt-2 border-t border-[#52a0f2]/20">
                          <span class="font-mono text-[#769ec8]">${m.capacity}P · ${esc(m.size)}</span>
                          ${
                            m.installed
                              ? canEditActiveRoomMap()
                                ? `<button data-use-map="${m.id}" class="btn-steel h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(t.useInRoom)}</button>`
                                : ''
                              : `<button data-dl-map="${m.id}" class="btn-cobalt h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(t.download)}</button>`
                          }
                        </div>
                      </div>
                    </div>
                  `;
                  })
                  .join('')}
              </div>`
      }
    </div>
  `
  );

  const scrollBox = document.getElementById('ml-scroll-box');
  if (scrollBox && prevScrollTop > 0) {
    scrollBox.scrollTop = prevScrollTop;
  }

  wirePreflightBanner(stage, getPreflightBannerHandlers());
  document.getElementById('ml-tab-local')!.onclick = () => {
    state.mapLibView = 'local';
    renderAll();
  };
  document.getElementById('ml-tab-online')?.addEventListener('click', () => {
    state.mapLibView = 'online';
    renderAll();
    void ensureOnlineMapCatalog(false);
  });
  document.getElementById('ml-tab-feat')!.onclick = () => {
    state.mapLibView = 'featured';
    renderAll();
  };
  document.getElementById('ml-online-refresh')?.addEventListener('click', () => {
    state.onlinePreviewFailed.clear();
    void ensureOnlineMapCatalog(true);
  });
  document.getElementById('ml-online-reset-filters')?.addEventListener('click', () => {
    state.onlineMapCategory = 'all';
    state.onlineMapPlayers = 'all';
    state.onlineMapHideInstalled = false;
    state.onlineMapSort = 'name';
    state.librarySearch = '';
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-sort')?.addEventListener('change', (e) => {
    state.onlineMapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-hide-installed')?.addEventListener('click', () => {
    state.onlineMapHideInstalled = !state.onlineMapHideInstalled;
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-show-more-btn')?.addEventListener('click', () => {
    state.onlineMapVisibleLimit += 60;
    renderAll();
  });
  document.getElementById('ml-online-show-all-btn')?.addEventListener('click', () => {
    state.onlineMapVisibleLimit = Math.max(state.onlineMapVisibleLimit, onlineList.length);
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat]').forEach((b) => {
    b.onclick = () => {
      state.onlineMapCategory = b.dataset.mlOnlineCat || 'all';
      state.onlineMapVisibleLimit = 60;
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-ml-online-players]').forEach((b) => {
    b.onclick = () => {
      state.onlineMapPlayers = (b.dataset.mlOnlinePlayers as typeof state.onlineMapPlayers) || 'all';
      state.onlineMapVisibleLimit = 60;
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLImageElement>('[data-online-preview-img]').forEach((img) => {
    const sha = img.dataset.onlinePreviewImg || '';
    const skeleton = img.parentElement?.querySelector<HTMLElement>('[data-online-preview-skeleton]');
    const markLoaded = () => {
      const loadedSrc = img.getAttribute('src');
      if (loadedSrc) loadedOnlinePreviewSrcs.add(loadedSrc);
      img.classList.remove('opacity-0');
      img.classList.add('opacity-100');
      if (skeleton) skeleton.classList.add('hidden');
    };
    const markUnavailable = () => {
      img.classList.add('hidden');
      if (skeleton) {
        skeleton.classList.remove('hidden', 'map-preview-shimmer');
        skeleton.classList.add('bg-[#040c18]');
        const lbl = skeleton.querySelector('span');
        if (lbl) lbl.textContent = L('Preview unavailable', '暂无预览', 'Keine Vorschau', 'ไม่มีภาพตัวอย่าง', 'Chưa có ảnh xem trước');
      }
    };
    const handleError = () => {
      const failedSrc = img.getAttribute('src');
      if (failedSrc) loadedOnlinePreviewSrcs.delete(failedSrc);
      if (sha) state.onlinePreviewFailed.add(sha);
      const fallback = img.dataset.fallbackSrc;
      if (fallback && img.src !== fallback) {
        delete img.dataset.fallbackSrc;
        img.addEventListener('load', markLoaded, { once: true });
        img.addEventListener('error', markUnavailable, { once: true });
        img.src = fallback;
        if (img.complete && img.naturalWidth > 0) markLoaded();
        return;
      }
      markUnavailable();
    };
    if (img.complete && img.naturalWidth > 0) {
      markLoaded();
    } else {
      img.addEventListener('load', markLoaded, { once: true });
      img.addEventListener('error', handleError, { once: true });
    }
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-lightbox-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.lightboxOnlineSha || '';
      const entry = state.online.catalog?.maps.find((m) => m.sha256 === sha);
      if (entry) openOnlineMapLightbox(entry);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-room-local-map]').forEach((b) => {
    b.onclick = () => {
      const path = b.dataset.roomLocalMap!;
      const name = b.dataset.roomLocalName || path;
      applyOnlineMapToActiveRoom(path, name);
    };
  });
  document.getElementById('ml-gen-btn')!.onclick = () => openRandomMapModal();
  document.getElementById('ml-import-btn')?.addEventListener('click', async () => {
    const picked = await pickMapFilesMultiDialog();
    if (picked.length > 0) void importDroppedOrPickedMaps(picked);
  });
  document.getElementById('ml-open-dir-btn')?.addEventListener('click', () => {
    if (state.engine.veraDataDir) {
      void openInFileManager(joinSubdirPath(state.engine.veraDataDir, 'Maps'), true).catch((err) =>
        showToast(String(err), 'warning')
      );
    }
  });
  document.getElementById('ml-batch-hd-btn')?.addEventListener('click', () => {
    if (state.collectionBatchRendering) {
      state.collectionBatchRendering = false;
      patchMapLibraryToolbarStats();
      showToast(
        L('Paused background HD rendering', '已暂停后台高清预渲染', 'HD-Hintergrundrendering pausiert', 'หยุดพักการเรนเดอร์ HD เบื้องหลังแล้ว', 'Đã tạm dừng kết xuất HD chạy nền'),
        'info'
      );
    } else {
      state.collectionBatchRendering = true;
      patchMapLibraryToolbarStats();
      pumpCollectionBatchRender();
    }
  });
  document.getElementById('ml-show-more-btn')?.addEventListener('click', () => {
    state.mapLibVisibleLimit += 60;
    renderAll();
  });
  document.getElementById('ml-fav-toggle')?.addEventListener('click', () => {
    state.mapFilter.onlyFavorites = !state.mapFilter.onlyFavorites;
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-ml-players]').forEach((b) => {
    b.onclick = () => {
      state.mapFilter.players = b.dataset.mlPlayers as typeof state.mapFilter.players;
      renderAll();
    };
  });
  document.getElementById('ml-theater-sel')?.addEventListener('change', (e) => {
    state.mapFilter.theater = (e.target as HTMLSelectElement).value;
    renderAll();
  });
  document.getElementById('ml-source-sel')?.addEventListener('change', (e) => {
    state.mapFilter.source = (e.target as HTMLSelectElement).value;
    renderAll();
  });
  document.getElementById('ml-local-sort')?.addEventListener('change', (e) => {
    state.mapFilter.sort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-fav-map]').forEach((b) => {
    b.onclick = () => toggleFavoriteMap(b.dataset.favMap!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-lightbox-local-map]').forEach((b) => {
    const mapPath = b.dataset.lightboxLocalMap!;
    b.onclick = () => {
      const entry = state.localMaps.find((m) => m.path === mapPath) || null;
      openLocalMapLightbox(entry, mapPath, state.hdPreviews[mapPath] || null);
    };
    b.onmouseenter = () => {
      if (activeMapLibHoverTimer !== null) window.clearTimeout(activeMapLibHoverTimer);
      if (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd') return;
      activeMapLibHoverTimer = window.setTimeout(() => {
        activeMapLibHoverTimer = null;
        ensureHdPreview(mapPath, true, true);
      }, 180);
    };
    b.onmouseleave = () => {
      if (activeMapLibHoverTimer !== null) {
        window.clearTimeout(activeMapLibHoverTimer);
        activeMapLibHoverTimer = null;
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-featured-lightbox]').forEach((b) => {
    b.onclick = () => openMapLightbox(b.dataset.featuredLightbox!, false);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seed-use]').forEach((b) => {
    b.onclick = () => {
      const existingPath = b.dataset.seedPath;
      if (existingPath && state.localMaps.some((m) => m.path === existingPath)) {
        setSkirmishMapPath(existingPath);
        setTopSection('skirmish', 'skirmish');
      } else {
        openRandomMapModal(b.dataset.seedUse || '');
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-copy-seed-link]').forEach((b) => {
    b.onclick = async () => {
      const code = b.dataset.copySeedLink!;
      const txt = buildDiscordSeedInviteText({
        label: b.dataset.copySeedLabel || code,
        shareCode: code,
        players: Number(b.dataset.copySeedPlayers) || undefined,
        lang: state.lang,
      });
      const ok = await copyTextToClipboard(txt);
      showToast(
        ok
          ? L(
              `Copied Discord seed invite (${code}) ✓`,
              `已复制种子链接 ${code} ✓`,
              `Discord-Seed-Link kopiert (${code}) ✓`
            ,
              `คัดลอกลิงก์เชิญซี้ดแผนที่ (${code}) แล้ว ✓`,
              `Đã sao chép liên kết mời seed (${code}) ✓`
            )
          : L('Failed to copy invite', '复制邀请失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
        ok ? 'success' : 'warning'
      );
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seed-del]').forEach((b) => {
    b.onclick = () => {
      const code = b.dataset.seedDel!;
      state.savedMapSeeds = state.savedMapSeeds.filter((s) => s.code !== code);
      void persistConfig();
      renderAll();
    };
  });
  document.getElementById('ml-empty-gen')?.addEventListener('click', () => openRandomMapModal());
  document.getElementById('ml-empty-refresh')?.addEventListener('click', () => void refreshLocalCatalogs());
  (document.getElementById('map-lib-search') as HTMLInputElement).oninput = (e) => {
    state.librarySearch = (e.target as HTMLInputElement).value;
    state.onlineMapVisibleLimit = 60;
    renderAll();
  };
  stage.querySelectorAll<HTMLButtonElement>('[data-play-local-map]').forEach((b) => {
    b.onclick = () => {
      setSkirmishMapPath(b.dataset.playLocalMap!);
      setTopSection('skirmish', 'skirmish');
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-local-map]').forEach((b) => {
    b.onclick = () => {
      const mapPath = b.dataset.hostLocalMap!;
      const entry = state.localMaps.find((m) => m.path === mapPath);
      hostRoomWithMap({
        path: mapPath,
        name: entry?.name || mapPath.split(/[/\\]/).pop() || 'Map',
        maxPlayers: entry?.maxPlayers,
        theater: entry?.theater,
      });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-online-local]').forEach((b) => {
    b.onclick = () => {
      const localPath = b.dataset.hostOnlineLocal!;
      const name = b.dataset.hostOnlineName || localPath.split(/[/\\]/).pop() || 'Map';
      const maxPlayers = Number(b.dataset.hostOnlinePlayers) || undefined;
      const onlineSha = b.dataset.hostOnlineSha || undefined;
      hostRoomWithMap({ path: localPath, name, maxPlayers, onlineSha });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.hostOnlineSha!;
      const fileName = b.dataset.hostOnlineFile!;
      const name = b.dataset.hostOnlineName || fileName;
      const players = Number(b.dataset.hostOnlinePlayers) || 2;
      const entry =
        state.online.catalog?.maps.find((m) => m.sha256 === sha) || {
          sha256: sha,
          name,
          fileName,
          players,
          byteLength: 0,
          categories: [],
          installed: false,
        };
      void downloadOnlineCatalogMapEntry(entry, { hostAfterDownload: true });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-dl-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.dlOnlineSha!;
      const fileName = b.dataset.dlOnlineFile!;
      const name = b.dataset.dlOnlineName || fileName;
      const entry =
        state.online.catalog?.maps.find((m) => m.sha256 === sha) || {
          sha256: sha,
          name,
          fileName,
          players: 2,
          byteLength: 0,
          categories: [],
          installed: false,
        };
      void downloadOnlineCatalogMapEntry(entry);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-use-map]').forEach((b) => {
    b.onclick = () => useMapInRoom(b.dataset.useMap!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-dl-map]').forEach((b) => {
    b.onclick = () => {
      const id = b.dataset.dlMap!;
      MAPS[id].installed = true;
      renderAll();
      showToast(`${t.download}: ${mapText(id).name}`, 'success');
    };
  });

  // Visible-first preview hydration for Local Maps (cached HD + built-in [PreviewPack] + lazy HD rendering)
  if (isTauriRuntime() && view === 'local') {
    refreshCachedHdMapPaths(false);
    const cardEls = Array.from(stage.querySelectorAll<HTMLElement>('[data-map-card-path]'));
    // Immediately hydrate the first viewport batch so cached HD & [PreviewPack] pop in on frame 1
    for (const el of cardEls.slice(0, 12)) {
      const p = el.dataset.mapCardPath;
      if (p) {
        visibleMapLibPaths.add(p);
        scheduleMapCardInspect(p);
      }
    }
    flushInspectMapCardBatch();

    if (typeof IntersectionObserver !== 'undefined' && scrollBox) {
      activeMapLibObserver = new IntersectionObserver(
        (entries) => {
          for (const entry of entries) {
            const p = (entry.target as HTMLElement).dataset.mapCardPath;
            if (!p) continue;
            if (entry.isIntersecting) {
              visibleMapLibPaths.add(p);
              scheduleMapCardInspect(p);
            } else {
              visibleMapLibPaths.delete(p);
              cancelQueuedCollectionThumb(p);
            }
          }
        },
        { root: scrollBox, rootMargin: '220px 0px', threshold: 0.01 }
      );
      for (const el of cardEls) {
        activeMapLibObserver.observe(el);
      }
    }
  }
}

function renderBadgesCollection(stage: HTMLElement): void {
  const prevGrid = document.getElementById('ach-grid-scroll');
  const prevScrollTop = prevGrid ? prevGrid.scrollTop : 0;

  const { items, summary } = getEvaluatedAchievements();
  const activeCat = state.achievements.category;
  const statusFilter = state.achievements.statusFilter;

  const filtered = items.filter((item) => {
    if (activeCat !== 'all' && item.def.category !== activeCat) return false;
    if (statusFilter === 'unlocked' && !item.unlocked) return false;
    if (statusFilter === 'locked' && item.unlocked) return false;
    return true;
  });

  const selected =
    items.find((i) => i.def.id === state.achievements.selectedId) ||
    filtered[0] ||
    items[0];
  if (selected && state.achievements.selectedId !== selected.def.id) {
    state.achievements.selectedId = selected.def.id;
  }

  const pinnedItems = state.achievements.record.pinnedIds
    .map((id) => items.find((i) => i.def.id === id && i.unlocked))
    .filter((i): i is EvaluatedAchievement => Boolean(i));

  const masteredMaps = Object.values(state.achievements.record.mapMastery)
    .filter((m) => m.wins > 0)
    .sort((a, b) => b.brutalWins - a.brutalWins || b.wins - a.wins || b.lastWonAt - a.lastWonAt);

  const categories: AchievementCategory[] = [
    'all',
    'skirmish',
    'campaign',
    'maps',
    'multiplayer',
    'archive',
  ];

  const tierPillClass = (tier: EvaluatedAchievement['def']['tier']): string => {
    if (tier === 'obsidian') {
      return 'bg-[#2a124a]/90 border-[#c084fc]/55 text-[#e9d5ff]';
    }
    if (tier === 'gold') {
      return 'bg-[#362407]/90 border-[#fbbf24]/60 text-[#fde68a]';
    }
    if (tier === 'silver') {
      return 'bg-[#102b4d]/90 border-[#7cc8ff]/55 text-[#d4ecff]';
    }
    return 'bg-[#2d1a0d]/90 border-[#d97706]/55 text-[#fdba74]';
  };

  const actionLabelForTarget = (target: AchievementActionTarget): string => {
    if (target === 'campaign') {
      return L('Open Campaign', '前往战役', 'Kampagne öffnen', 'เปิดแคมเปญ', 'Mở Chiến dịch');
    }
    if (target === 'maps_local') {
      return L('Browse Maps', '浏览地图库', 'Karten ansehen', 'ดูแผนที่', 'Xem Bản đồ');
    }
    if (target === 'maps_online') {
      return L('Online Map Library', '在线地图库', 'Online-Kartenbibliothek', 'คลังแผนที่ออนไลน์', 'Thư viện Bản đồ Trực tuyến');
    }
    if (target === 'multiplayer') {
      return L('Open Multiplayer', '前往多人大厅', 'Mehrspieler öffnen', 'เปิดผู้เล่นหลายคน', 'Mở Nhiều người chơi');
    }
    if (target === 'replays') {
      return L('Open Replays', '前往录像库', 'Replays öffnen', 'เปิดรีเพลย์', 'Mở Phát lại');
    }
    return L('Play Skirmish', '前往遭遇战', 'Gefecht spielen', 'เล่นศึกประลอง', 'Chơi Giao tranh');
  };

  const runActionTarget = (target: AchievementActionTarget): void => {
    if (target === 'campaign') {
      setTopSection('campaign', 'campaign');
    } else if (target === 'maps_local') {
      state.mapLibView = 'local';
      setSubTab('maps');
    } else if (target === 'maps_online') {
      state.mapLibView = 'online';
      setSubTab('maps');
      void ensureOnlineMapCatalog(false);
    } else if (target === 'multiplayer') {
      setTopSection('multiplayer', 'lobbies');
    } else if (target === 'replays') {
      setTopSection('replays', 'replays');
    } else {
      setTopSection('skirmish', 'skirmish');
    }
  };

  const formatUnlockDate = (ts: number | null): string => {
    if (!ts) return '';
    try {
      return new Date(ts).toLocaleDateString(state.lang === 'zh-CN' ? 'zh-CN' : state.lang, {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
      });
    } catch {
      return '';
    }
  };

  const pinnedSlotsHtml = Array.from({ length: MAX_PINNED_BADGES }, (_, idx) => {
    const pinned = pinnedItems[idx];
    if (!pinned) {
      return `<div class="pinned-badge-slot empty h-9 px-2.5 rounded-[3px] inline-flex items-center gap-1.5 text-[11px] text-[#6d91b8]">
        <span class="font-mono opacity-65">+</span>
        <span>${esc(L('Empty Slot', '空展示位', 'Freier Platz', 'ช่องว่าง', 'Ô trống'))}</span>
      </div>`;
    }
    return `<div class="pinned-badge-slot h-9 rounded-[3px] inline-flex items-center overflow-hidden">
      <button type="button" data-ach-select="${esc(pinned.def.id)}" class="h-full pl-2 pr-1.5 inline-flex items-center gap-1.5 text-xs font-semibold text-[#eaf5ff] hover:text-white cursor-pointer">
        ${renderAchievementBadgeSvg(pinned.def, true, 22, { lang: state.lang })}
        <span class="max-w-[116px] truncate">${esc(achievementName(pinned.def, state.lang))}</span>
      </button>
      <button type="button" data-ach-unpin="${esc(pinned.def.id)}" class="h-full px-1.5 border-l border-[#52a0f2]/25 text-[11px] text-[#84aed8] hover:text-white hover:bg-[#52a0f2]/18 cursor-pointer" title="${esc(L('Unpin from Profile', '取消置顶', 'Vom Profil lösen', 'เลิกปักหมุด', 'Bỏ ghim'))}" aria-label="${esc(L('Unpin from Profile', '取消置顶', 'Vom Profil lösen', 'เลิกปักหมุด', 'Bỏ ghim'))}">✕</button>
    </div>`;
  }).join('');

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(
          L('ACHIEVEMENT BADGES', '成就徽章典藏', 'ABZEICHEN & ERFOLGE', 'เหรียญตราความสำเร็จ', 'HUY HIỆU THÀNH TỰU')
        )}</h1>
        <p class="text-xs text-[#9ec4ea] mt-1">${esc(
          L(
            'Earn tactical medallions across Skirmish, Campaign, Maps, and VERA 20000 Online — pin up to 3 to your Profile',
            '在遭遇战、战役、地图精通与 VERA 20000 Online 中解锁战术勋章，可置顶最多 3 枚至指挥官档案',
            'Verdiene taktische Medaillen in Gefecht, Kampagne, Karten & VERA 20000 Online — pinne bis zu 3 ans Profil',
            'สะสมเหรียญตราจากศึกประลอง แคมเปญ แผนที่ และ VERA 20000 Online — ปักหมุดได้สูงสุด 3 เหรียญบนโปรไฟล์',
            'Nhận huy hiệu chiến thuật qua Giao tranh, Chiến dịch, Bản đồ & VERA 20000 Online — ghim tối đa 3 huy hiệu lên Hồ sơ'
          )
        )}</p>
      </div>
      <div class="flex items-center gap-2 shrink-0">
        <button id="ach-open-maps-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
          L('Maps →', '前往地图库 →', 'Karten →', 'ไปที่แผนที่ →', 'Bản đồ →')
        )}</button>
        <button id="ach-open-profile-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
          L('Profile →', '指挥官档案 →', 'Profil →', 'โปรไฟล์ →', 'Hồ sơ →')
        )}</button>
      </div>
    </div>

    <div class="flex-1 min-h-0 flex flex-col gap-3 lg:overflow-hidden lg:max-h-[860px]">
      <!-- Summary & Pinned Showcase Strip -->
      <section class="floating-glass rounded-[4px] px-4 py-3 flex flex-wrap items-center justify-between gap-3 shrink-0">
        <div class="flex flex-wrap items-center gap-4 min-w-0">
          <div class="min-w-[165px]">
            <div class="flex items-baseline justify-between gap-3">
              <span class="text-sm font-bold text-white font-mono">${summary.unlocked} / ${summary.total}</span>
              <span class="text-xs font-mono text-[#7cc8ff]">${summary.pct}%</span>
            </div>
            <div class="mt-1 h-1.5 w-44 sm:w-52 rounded-full bg-[#050e1e] border border-[#52a0f2]/30 overflow-hidden">
              <div class="h-full rounded-full bg-gradient-to-r from-[#1d6ee0] via-[#4fb3ff] to-[#fde68a] transition-all duration-300" style="width:${summary.pct}%"></div>
            </div>
          </div>
          <div class="hidden md:flex items-center gap-2 text-[11px] font-mono">
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('bronze')}">${esc(achievementTierLabel('bronze', state.lang))} ${summary.byTier.bronze.unlocked}/${summary.byTier.bronze.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('silver')}">${esc(achievementTierLabel('silver', state.lang))} ${summary.byTier.silver.unlocked}/${summary.byTier.silver.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('gold')}">${esc(achievementTierLabel('gold', state.lang))} ${summary.byTier.gold.unlocked}/${summary.byTier.gold.total}</span>
            <span class="px-2 py-0.5 rounded-[2px] border ${tierPillClass('obsidian')}">${esc(achievementTierLabel('obsidian', state.lang))} ${summary.byTier.obsidian.unlocked}/${summary.byTier.obsidian.total}</span>
          </div>
        </div>

        <div id="ach-pinned-strip" class="flex flex-wrap items-center gap-2">
          <span class="text-[11px] font-semibold uppercase tracking-wider text-[#84aed8]">${esc(
            L(
              `Profile Showcase (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `档案展示 (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `Profil-Schaukasten (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `โชว์เคสโปรไฟล์ (${pinnedItems.length}/${MAX_PINNED_BADGES})`,
              `Trưng bày Hồ sơ (${pinnedItems.length}/${MAX_PINNED_BADGES})`
            )
          )}</span>
          ${pinnedSlotsHtml}
        </div>
      </section>

      <!-- Main Split: Medallion Wall + Inspector & Map Mastery Ledger -->
      <div class="grid grid-cols-1 lg:grid-cols-12 gap-3.5 flex-1 min-h-0">
        <!-- Left 8-col Medallion Wall -->
        <section class="lg:col-span-8 floating-glass rounded-[4px] flex flex-col min-h-[340px] lg:min-h-0 overflow-hidden">
          <div class="px-3.5 py-2.5 border-b border-[#52a0f2]/20 flex flex-wrap items-center justify-between gap-2 shrink-0">
            <div class="flex flex-wrap items-center gap-1.5">
              ${categories
                .map((cat) => {
                  const isAct = activeCat === cat;
                  const countText =
                    cat === 'all'
                      ? `${summary.unlocked}/${summary.total}`
                      : `${summary.byCategory[cat].unlocked}/${summary.byCategory[cat].total}`;
                  return `<button type="button" data-ach-cat="${cat}" class="h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer inline-flex items-center gap-1.5 ${
                    isAct ? 'btn-cobalt' : 'btn-steel'
                  }" aria-pressed="${isAct}">
                    <span>${esc(achievementCategoryLabel(cat, state.lang))}</span>
                    <span class="font-mono text-[10px] opacity-80">${countText}</span>
                  </button>`;
                })
                .join('')}
            </div>
            <div class="inline-flex items-center gap-1 shrink-0">
              ${(
                [
                  { id: 'all', label: L('All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả') },
                  { id: 'unlocked', label: L('Unlocked', '已解锁', 'Frei', 'ปลดล็อก', 'Đã mở') },
                  { id: 'locked', label: L('Locked', '未解锁', 'Offen', 'ล็อกอยู่', 'Chưa mở') },
                ] as const
              )
                .map((f) => {
                  const isAct = statusFilter === f.id;
                  return `<button type="button" data-ach-status="${f.id}" class="h-7 px-2 rounded-[2px] text-[11px] font-semibold cursor-pointer ${
                    isAct ? 'btn-amber' : 'btn-steel'
                  }" aria-pressed="${isAct}">${esc(f.label)}</button>`;
                })
                .join('')}
            </div>
          </div>

          <div id="ach-grid-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5">
            ${
              filtered.length === 0
                ? `<div class="h-full min-h-[200px] flex flex-col items-center justify-center text-center gap-2 text-xs text-[#8cb4de]">
                    <div>${esc(
                      L(
                        'No badges match the active filter.',
                        '当前筛选条件下没有匹配的成就徽章。',
                        'Keine Abzeichen entsprechen dem aktiven Filter.',
                        'ไม่พบเหรียญตราที่ตรงกับตัวกรองปัจจุบัน',
                        'Không có huy hiệu nào khớp bộ lọc đang chọn.'
                      )
                    )}</div>
                    <button id="ach-reset-filters-btn" type="button" class="btn-steel h-7 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                      L('Show All Badges', '显示全部徽章', 'Alle Abzeichen zeigen', 'แสดงเหรียญตราทั้งหมด', 'Hiện tất cả Huy hiệu')
                    )}</button>
                  </div>`
                : `<div class="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-4 gap-2.5">
                    ${filtered
                      .map((item) => {
                        const isSel = selected && item.def.id === selected.def.id;
                        return `
                          <button type="button" data-ach-select="${esc(item.def.id)}" aria-pressed="${Boolean(isSel)}" class="achievement-card tier-${item.def.tier} ${
                            item.unlocked ? 'unlocked' : 'locked'
                          } ${isSel ? 'selected' : ''} rounded-[4px] p-3 flex flex-col items-center text-center gap-1.5 cursor-pointer relative">
                            <span class="absolute top-1.5 left-1.5 px-1 py-px rounded-[2px] border text-[9px] font-mono font-bold uppercase leading-tight ${tierPillClass(item.def.tier)}">${esc(
                              achievementTierLabel(item.def.tier, state.lang)
                            )}</span>
                            ${
                              item.pinned
                                ? `<span class="absolute top-1.5 right-1.5 text-[11px] text-[#fbbf24]" aria-hidden="true" title="${esc(L('Pinned to Profile', '已置顶至档案', 'Ans Profil angepinnt', 'ปักหมุดบนโปรไฟล์แล้ว', 'Đã ghim lên Hồ sơ'))}">★</span>`
                                : item.unlocked
                                  ? `<span class="absolute top-1.5 right-1.5 text-[11px] text-[#5ef0a2]" aria-hidden="true">✓</span>`
                                  : ''
                            }
                            <div class="mt-2.5">${renderAchievementBadgeSvg(item.def, item.unlocked, 48, { lang: state.lang })}</div>
                            <div class="text-xs font-semibold leading-tight line-clamp-1 ${
                              item.unlocked ? 'text-white' : 'text-[#9ab8da]'
                            }">${esc(achievementName(item.def, state.lang))}</div>
                            ${
                              item.unlocked
                                ? `<div class="text-[10px] font-mono text-[#5ef0a2]">${esc(
                                    L('UNLOCKED ✓', '已解锁 ✓', 'FREIGESCHALTET ✓', 'ปลดล็อกแล้ว ✓', 'ĐÃ MỞ KHÓA ✓')
                                  )}</div>`
                                : `<div class="w-full space-y-1">
                                    <div class="h-1 w-full rounded-full bg-[#050e1e] overflow-hidden border border-[#52a0f2]/20">
                                      <div class="h-full bg-[#52a0f2]" style="width:${item.progressPct}%"></div>
                                    </div>
                                    <div class="text-[10px] font-mono text-[#84b2e0]">${esc(formatAchievementProgressText(item))}</div>
                                  </div>`
                            }
                          </button>
                        `;
                      })
                      .join('')}
                  </div>`
            }
          </div>
        </section>

        <!-- Right 4-col Inspector + Campaign Medals + Map Mastery Ledger -->
        <aside class="lg:col-span-4 floating-glass rounded-[4px] p-4 flex flex-col gap-3.5 min-h-[320px] lg:min-h-0 overflow-y-auto">
          ${
            selected
              ? `<div id="ach-inspector" class="space-y-3">
                  <div class="flex items-start gap-3">
                    <div class="${selected.unlocked ? 'achievement-badge-hero' : 'opacity-70'} shrink-0">
                      ${renderAchievementBadgeSvg(selected.def, selected.unlocked, 64, { lang: state.lang })}
                    </div>
                    <div class="min-w-0 flex-1 space-y-1">
                      <div class="flex flex-wrap items-center gap-1.5">
                        <span class="px-1.5 py-0.5 rounded-[2px] border text-[10px] font-mono font-bold uppercase ${tierPillClass(selected.def.tier)}">${esc(
                          achievementTierLabel(selected.def.tier, state.lang)
                        )}</span>
                        <span class="px-1.5 py-0.5 rounded-[2px] bg-[#0a1c36]/85 border border-[#52a0f2]/25 text-[10px] font-mono uppercase text-[#9cc6ee]">${esc(
                          achievementCategoryLabel(selected.def.category, state.lang)
                        )}</span>
                      </div>
                      <h2 class="text-base font-bold text-white leading-tight">${esc(achievementName(selected.def, state.lang))}</h2>
                      <p class="text-xs text-[#9ec4ea] leading-relaxed">${esc(achievementDesc(selected.def, state.lang))}</p>
                    </div>
                  </div>

                  <div class="recessed-panel rounded-[3px] p-2.5 space-y-1.5">
                    <div class="flex items-center justify-between gap-2 text-xs">
                      <span class="font-mono ${selected.unlocked ? 'text-[#5ef0a2] font-semibold' : 'text-[#9cc6ee]'}">${esc(
                        selected.unlocked
                          ? L('UNLOCKED ✓', '已解锁 ✓', 'FREIGESCHALTET ✓', 'ปลดล็อกแล้ว ✓', 'ĐÃ MỞ KHÓA ✓')
                          : L('IN PROGRESS', '进行中', 'IN ARBEIT', 'กำลังดำเนินการ', 'ĐANG TIẾN HÀNH')
                      )}</span>
                      <span class="font-mono text-[#cbe6ff]">${esc(formatAchievementProgressText(selected))}</span>
                    </div>
                    <div class="h-1.5 w-full rounded-full bg-[#040c1a] border border-[#52a0f2]/25 overflow-hidden">
                      <div class="h-full rounded-full ${
                        selected.unlocked
                          ? 'bg-gradient-to-r from-[#22c55e] to-[#6ee7b7]'
                          : 'bg-gradient-to-r from-[#1d6ee0] to-[#62c2ff]'
                      }" style="width:${selected.progressPct}%"></div>
                    </div>
                    ${
                      selected.unlocked && selected.unlockedAt
                        ? `<div class="text-[11px] text-[#7ca6d2]">${esc(
                            L(
                              `Earned ${formatUnlockDate(selected.unlockedAt)}`,
                              `解锁日期：${formatUnlockDate(selected.unlockedAt)}`,
                              `Erhalten am ${formatUnlockDate(selected.unlockedAt)}`,
                              `ได้รับเมื่อ ${formatUnlockDate(selected.unlockedAt)}`,
                              `Đạt được ngày ${formatUnlockDate(selected.unlockedAt)}`
                            )
                          )}</div>`
                        : ''
                    }
                  </div>

                  <div class="flex flex-wrap items-center gap-2">
                    ${(() => {
                      const pinnedLbl = L('★ Pinned (Unpin)', '★ 已置顶（取消）', '★ Angepinnt (Lösen)', '★ ปักหมุดแล้ว (เลิก)', '★ Đã ghim (Bỏ ghim)');
                      const pinLbl = L('Pin to Profile', '置顶到档案', 'Ans Profil pinnen', 'ปักหมุดบนโปรไฟล์', 'Ghim lên Hồ sơ');
                      const lockLbl = L('Unlock to Pin', '解锁后可置顶', 'Zum Pinnen freischalten', 'ปลดล็อกเพื่อปักหมุด', 'Mở khóa để ghim');
                      const pinSizeLbl = pickLongestLabel(pinnedLbl, pinLbl, lockLbl);
                      const activePinLbl = selected.pinned ? pinnedLbl : selected.unlocked ? pinLbl : lockLbl;
                      return `<button id="ach-pin-toggle-btn" type="button" ${!selected.unlocked ? 'disabled' : ''} aria-pressed="${selected.pinned}" data-size-label="${esc(pinSizeLbl)}" class="h-8 px-3 rounded-[2px] text-xs font-semibold uppercase whitespace-nowrap shrink-0 flex-1 min-w-[130px] stable-label-btn ${
                        selected.pinned
                          ? 'btn-amber cursor-pointer'
                          : selected.unlocked
                            ? 'btn-cobalt cursor-pointer'
                            : 'btn-steel opacity-45 cursor-not-allowed'
                      }"><span>${esc(activePinLbl)}</span></button>`;
                    })()}
                    <button id="ach-action-btn" type="button" data-action-target="${selected.def.actionTarget}" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer">${esc(
                      actionLabelForTarget(selected.def.actionTarget)
                    )}</button>
                  </div>
                </div>`
              : ''
          }

          <!-- Unified Campaign Medals Summary -->
          <div class="pt-3 border-t border-[#52a0f2]/20 space-y-2">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold uppercase tracking-wider text-[#9cc6ee]">${esc(
                L('Campaign Medals', '战役勋章进度', 'Kampagnen-Medaillen', 'เหรียญแคมเปญ', 'Huy chương Chiến dịch')
              )}</span>
              <button id="ach-open-campaign-btn" type="button" class="text-[11px] text-[#7ec6ff] hover:text-white cursor-pointer">${esc(
                L('Campaign →', '前往战役 →', 'Kampagne →', 'แคมเปญ →', 'Chiến dịch →')
              )}</button>
            </div>
            <div class="grid grid-cols-3 gap-1.5 text-center">
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Allied', '盟军', 'Alliierte', 'สัมพันธมิตร', 'Đồng Minh'))}</div>
                <div class="font-mono text-xs font-bold text-[#7cc8ff] mt-0.5">${summary.alliedCampaignClears} / 7</div>
              </div>
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Soviet', '苏军', 'Sowjets', 'โซเวียต', 'Xô Viết'))}</div>
                <div class="font-mono text-xs font-bold text-[#fca5a5] mt-0.5">${summary.sovietCampaignClears} / 7</div>
              </div>
              <div class="recessed-panel rounded-[3px] px-2 py-1.5">
                <div class="text-[10px] uppercase text-[#7ca6d2]">${esc(L('Brutal ★', '冷酷金星', 'Brutal ★', 'โหดเหี้ยม ★', 'Tàn khốc ★'))}</div>
                <div class="font-mono text-xs font-bold text-[#fde68a] mt-0.5">${summary.campaignBrutalCount}</div>
              </div>
            </div>
          </div>

          <!-- Map Mastery Ledger (Cross-Linked to Collection Maps) -->
          <div id="ach-map-mastery-list" class="pt-3 border-t border-[#52a0f2]/20 space-y-2 flex-1 min-h-0 flex flex-col">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-bold uppercase tracking-wider text-[#9cc6ee]">${esc(
                L(
                  `Map Mastery (${summary.masteredMapsCount})`,
                  `地图精通 (${summary.masteredMapsCount})`,
                  `Karten-Meisterschaft (${summary.masteredMapsCount})`,
                  `ความเชี่ยวชาญแผนที่ (${summary.masteredMapsCount})`,
                  `Tinh thông Bản đồ (${summary.masteredMapsCount})`
                )
              )}</span>
              <button id="ach-mastery-maps-btn" type="button" class="text-[11px] text-[#7ec6ff] hover:text-white cursor-pointer">${esc(
                L('All Maps →', '全部地图 →', 'Alle Karten →', 'แผนที่ทั้งหมด →', 'Tất cả bản đồ →')
              )}</button>
            </div>
            ${
              masteredMaps.length === 0
                ? `<div class="recessed-panel rounded-[3px] p-3 text-xs text-[#8cb4de] space-y-2">
                    <p class="leading-relaxed">${esc(
                      L(
                        'Win Skirmish matches to stamp Mastery Stars and Chrono Blitz pips directly onto your Collection map cards.',
                        '赢得遭遇战后，对应地图卡片将自动点亮精通星标与闪电突袭徽记。',
                        'Gewinne Gefechte, um Meisterschaftssterne & Chrono-Blitz-Abzeichen direkt auf deinen Karten anzuzeigen.',
                        'ชนะศึกประลองเพื่อประทับดาวความเชี่ยวชาญและสัญลักษณ์สายฟ้าแลบบนการ์ดแผนที่ในคอลเลกชัน',
                        'Thắng trận Giao tranh để khắc Sao Tinh thông & biểu tượng Đột kích ngay trên thẻ bản đồ.'
                      )
                    )}</p>
                    <button id="ach-empty-skirmish-btn" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(
                      L('Play Skirmish', '开始遭遇战', 'Gefecht starten', 'เริ่มศึกประลอง', 'Chơi Giao tranh')
                    )}</button>
                  </div>`
                : `<div class="space-y-1.5">
                    ${masteredMaps
                      .slice(0, 8)
                      .map(
                        (m) => `
                      <div class="recessed-panel rounded-[3px] px-2.5 py-2 flex items-center justify-between gap-2 text-xs">
                        <div class="min-w-0 flex-1">
                          <div class="flex items-center gap-1.5 min-w-0">
                            <span class="font-semibold text-white truncate" title="${esc(m.displayName)}">${esc(m.displayName)}</span>
                            ${renderMapMasteryPipsHtml(m, state.lang)}
                          </div>
                          <div class="text-[10px] font-mono text-[#7ca6d2] mt-0.5">
                            ${esc(
                              L(
                                `${m.wins} ${m.wins === 1 ? 'win' : 'wins'}${m.bestWinSec ? ` · Best ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} 胜${m.bestWinSec ? ` · 最快 ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} ${m.wins === 1 ? 'Sieg' : 'Siege'}${m.bestWinSec ? ` · Best ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `ชนะ ${m.wins} ครั้ง${m.bestWinSec ? ` · เร็วสุด ${formatMasteryDuration(m.bestWinSec)}` : ''}`,
                                `${m.wins} thắng${m.bestWinSec ? ` · Nhanh nhất ${formatMasteryDuration(m.bestWinSec)}` : ''}`
                              )
                            )}
                          </div>
                        </div>
                        <button type="button" data-ach-play-map="${esc(m.key)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer shrink-0">${esc(
                          L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi')
                        )}</button>
                      </div>`
                      )
                      .join('')}
                    ${
                      masteredMaps.length > 8
                        ? `<div class="text-[11px] font-mono text-[#7ca6d2] text-center pt-0.5">+${masteredMaps.length - 8} ${esc(
                            L('more mastered maps', '张更多精通地图', 'weitere gemeisterte Karten', 'แผนที่เพิ่มเติม', 'bản đồ tinh thông khác')
                          )}</div>`
                        : ''
                    }
                  </div>`
            }
          </div>
        </aside>
      </div>
    </div>
  `;

  const gridScroll = document.getElementById('ach-grid-scroll');
  if (gridScroll && prevScrollTop > 0) {
    gridScroll.scrollTop = prevScrollTop;
  }

  document.getElementById('ach-open-maps-btn')?.addEventListener('click', () => setSubTab('maps'));
  document.getElementById('ach-mastery-maps-btn')?.addEventListener('click', () => setSubTab('maps'));
  document.getElementById('ach-open-profile-btn')?.addEventListener('click', () => {
    setTopSection('multiplayer', 'profile');
  });
  document.getElementById('ach-open-campaign-btn')?.addEventListener('click', () => {
    setTopSection('campaign', 'campaign');
  });
  document.getElementById('ach-empty-skirmish-btn')?.addEventListener('click', () => {
    setTopSection('skirmish', 'skirmish');
  });
  document.getElementById('ach-reset-filters-btn')?.addEventListener('click', () => {
    state.achievements.category = 'all';
    state.achievements.statusFilter = 'all';
    renderAll();
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-cat]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.category = (btn.dataset.achCat as AchievementCategory) || 'all';
      renderAll();
    };
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-status]').forEach((btn) => {
    btn.onclick = () => {
      state.achievements.statusFilter =
        (btn.dataset.achStatus as 'all' | 'unlocked' | 'locked') || 'all';
      renderAll();
    };
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-select]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.achSelect) {
        state.achievements.selectedId = btn.dataset.achSelect;
        renderAll();
      }
    };
  });

  const unlockedIdSet = new Set(items.filter((i) => i.unlocked).map((i) => i.def.id));
  const shouldPersistPinForBadge = (badgeId: string): boolean => {
    const match = items.find((i) => i.def.id === badgeId);
    if (!match) return false;
    return isLiveOnline() || match.def.category !== 'multiplayer';
  };

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-unpin]').forEach((btn) => {
    btn.onclick = () => {
      const id = btn.dataset.achUnpin;
      if (!id) return;
      const res = togglePinnedAchievement(state.achievements.record, id, true, unlockedIdSet, {
        persist: shouldPersistPinForBadge(id),
      });
      state.achievements.record = res.record;
      renderAll();
    };
  });

  document.getElementById('ach-pin-toggle-btn')?.addEventListener('click', () => {
    if (!selected) return;
    const res = togglePinnedAchievement(
      state.achievements.record,
      selected.def.id,
      selected.unlocked,
      unlockedIdSet,
      { persist: shouldPersistPinForBadge(selected.def.id) }
    );
    state.achievements.record = res.record;
    if (res.status === 'full') {
      showToast(
        L(
          `Profile Showcase is full (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — unpin a badge first.`,
          `档案展示位已满（${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}），请先取消一枚已置顶徽章。`,
          `Profil-Schaukasten ist voll (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — löse zuerst ein Abzeichen.`,
          `ช่องโชว์เคสโปรไฟล์เต็มแล้ว (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — กรุณาเลิกปักหมุดเหรียญเดิมก่อน`,
          `Ô trưng bày Hồ sơ đã đầy (${MAX_PINNED_BADGES}/${MAX_PINNED_BADGES}) — hãy bỏ ghim một huy hiệu trước.`
        ),
        'info'
      );
      return;
    }
    renderAll();
  });

  document.getElementById('ach-action-btn')?.addEventListener('click', (ev) => {
    const target = (ev.currentTarget as HTMLButtonElement).dataset
      .actionTarget as AchievementActionTarget | undefined;
    if (target) runActionTarget(target);
  });

  stage.querySelectorAll<HTMLButtonElement>('[data-ach-play-map]').forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.achPlayMap) openMasteredMapInLauncher(btn.dataset.achPlayMap);
    };
  });
}

function renderModsProbe(stage: HTMLElement): void {
  const t = tr().library;
  const eu = tr().engineUi;
  const probe = state.engine.liveProbeJson;
  const modCat = state.localMods;
  const files = probe?.rules_parts?.files || [];

  const sampleProbe = {
    version: state.engine.versionStr || '0.4.6',
    rules_digest: 'aaae22037c9e41ec',
    mod: state.user.activeMod,
    shared_starts: true,
    generate_map: true,
  };
  const probePayload = probe || sampleProbe;

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.modsTitle)}</h1>
      <div class="flex items-center gap-2">
        <button id="mods-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
        <button id="rerun-probe-btn" data-size-label="${esc(t.rerunProbe)}" ${state.engine.probing ? 'disabled' : ''} class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer stable-label-btn ${state.engine.probing ? 'opacity-65 cursor-wait' : ''}"><span>${state.engine.probing ? '…' : esc(t.rerunProbe)}</span></button>
      </div>
    </div>
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-2.5 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${!state.user.activeMod ? 'border-[#64beff]' : ''}">
          <div class="space-y-1">
            <div class="font-bold text-sm text-white">${esc(eu.stockYrName)}</div>
            <p class="text-xs text-[#98bce4]">${esc(eu.stockYrDesc)}</p>
            ${probe?.rules_digest ? `<div class="text-xs font-mono text-[#769ec8]">digest ${esc(probe.rules_digest.slice(0, 16))} · ${esc(shortVersionLabel())}</div>` : ''}
          </div>
          <button data-select-mod="" class="${!state.user.activeMod ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(!state.user.activeMod ? t.activeBtn : t.selectBtn)}</button>
        </div>

        ${
          modCat && !modCat.available
            ? `<div class="recessed-panel rounded-[3px] p-3 text-xs text-[#fcd34d] space-y-1">
                <div>${esc(eu.modsUnavailable)}</div>
                <div class="font-mono text-[11px] text-[#9ec4ea] break-all">${esc(modCat.modsDir)}</div>
              </div>`
            : ''
        }

        ${(modCat?.mods || [])
          .map((mod) => {
            const active = state.user.activeMod === mod.folder;
            return `
            <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${active ? 'border-[#64beff]' : ''}">
              <div class="space-y-1 min-w-0">
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="font-bold text-sm text-white">${esc(mod.title)}</span>
                  ${mod.version ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#0e2340] text-[#94c8fa]">${esc(mod.version)}</span>` : ''}
                  ${mod.requiresAres ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#2a183b] text-[#d8b4fe]">Ares</span>` : ''}
                </div>
                ${mod.description ? `<p class="text-xs text-[#98bce4]">${esc(mod.description)}</p>` : ''}
                <div class="text-xs font-mono text-[#769ec8] truncate">${esc(mod.folder)}</div>
              </div>
              <button data-select-mod="${esc(mod.folder)}" class="${active ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(active ? t.activeBtn : t.selectBtn)}</button>
            </div>
          `;
          })
          .join('')}
      </div>

      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-3 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="text-xs font-bold uppercase tracking-wider text-[#98ceff]">${esc(eu.rulesBreakdownTitle)}</span>
            <span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono ${probe ? 'bg-[#0e3622] text-[#5ef0a2]' : 'bg-[#0e2340] text-[#84b8ee]'}">
              ${esc(probe ? t.probeLiveTag : t.probeDemoTag)}
            </span>
          </div>
          <button id="toggle-raw-probe" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs cursor-pointer">${esc(eu.rawProbeToggle)}</button>
        </div>

        ${
          files.length > 0 && !state.engine.showRawProbe
            ? `<div class="space-y-1.5 text-xs">
                ${files
                  .map(
                    (f) => `
                  <div class="recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2">
                    <div class="min-w-0">
                      <span class="font-mono text-white">${esc(f.name)}</span>
                      <span class="text-[#789ec8] font-mono ml-2">${esc(f.source)}</span>
                      ${f.changed && f.sections?.length ? `<div class="text-[11px] font-mono text-[#fcd34d] truncate mt-0.5">${esc(f.sections.slice(0, 6).join(', '))}${f.sections_more ? ` +${f.sections_more}` : ''}</div>` : ''}
                    </div>
                    <div class="flex items-center gap-2 shrink-0">
                      <span class="font-mono text-[11px] text-[#7ca4ce]">${esc(f.digest.slice(0, 10))}</span>
                      <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] ${f.changed ? 'bg-[#3b2508] text-[#fbbf24]' : 'bg-[#0d3220] text-[#5ef0a2]'}">${esc(f.changed ? eu.changedStatus : eu.retailStatus)}</span>
                    </div>
                  </div>
                `
                  )
                  .join('')}
              </div>`
            : `<pre class="p-3 rounded-[2px] bg-[#030812]/80 border border-[#52a0f2]/30 text-xs font-mono text-[#a4d6ff] overflow-x-auto max-h-80 leading-relaxed select-text">${esc(JSON.stringify(probePayload, null, 2))}</pre>`
        }
      </div>
    </div>
  `;

  stage.querySelectorAll<HTMLButtonElement>('[data-select-mod]').forEach((b) => {
    b.onclick = () => {
      state.user.activeMod = b.dataset.selectMod || null;
      if (state.user.activeMod && isQuickMatchQueued()) {
        leaveQuickMatchQueueIfActive(true);
      }
      state.engine.liveProbeJson = null;
      state.campaign.search = '';
      void persistConfig();
      renderAll();
      void refreshEngineProbe(false);
    };
  });
  document.getElementById('rerun-probe-btn')!.onclick = () => void refreshEngineProbe(false);
  document.getElementById('mods-refresh-btn')!.onclick = () => void refreshLocalCatalogs();
  document.getElementById('toggle-raw-probe')!.onclick = () => {
    state.engine.showRawProbe = !state.engine.showRawProbe;
    renderAll();
  };
}

function renderReplays(stage: HTMLElement): void {
  const t = tr().replays;
  const eu = tr().engineUi;
  const useLive = isTauriRuntime() || state.localReplays.length > 0;
  const busy = Boolean(state.engine.running);
  const rf = state.replayFilter;
  const q = rf.search.trim().toLowerCase();
  const favSet = new Set(state.favoriteReplays);
  const replayPreviewIdx = buildCurrentMapPreviewIndex();

  const playableCount = state.localReplays.filter((rp) => rp.playable).length;
  const diagCount = state.localReplays.length - playableCount;

  const filteredLocalReplays = state.localReplays.filter((rp) => {
    if (rf.playableOnly && !rp.playable) return false;
    if (rf.onlyFavorites && !favSet.has(rp.filename)) return false;
    if (q && !rp.mapName.toLowerCase().includes(q) && !rp.filename.toLowerCase().includes(q)) {
      return false;
    }
    return true;
  });

  const hasActiveFilter = Boolean(q || rf.onlyFavorites || (rf.playableOnly && diagCount > 0));

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        ${
          useLive && state.localReplays.length > 0
            ? `<p class="text-xs text-[#9ec4ea] mt-1">${esc(
                L(
                  `${playableCount} playable ${playableCount === 1 ? 'replay' : 'replays'}${diagCount > 0 ? ` · ${diagCount} diagnostic` : ''}`,
                  `${playableCount} 场可回放录像${diagCount > 0 ? ` · ${diagCount} 份诊断记录` : ''}`,
                  `${playableCount} ${playableCount === 1 ? 'abspielbares Replay' : 'abspielbare Replays'}${diagCount > 0 ? ` · ${diagCount} Diagnose` : ''}`
                ,
                  `รีเพลย์ที่เล่นได้ ${playableCount} รายการ${diagCount > 0 ? ` · บันทึกวิเคราะห์ ${diagCount} ไฟล์` : ''}`,
                  `${playableCount} replay xem được${diagCount > 0 ? ` · ${diagCount} tệp chẩn đoán` : ''}`
                )
              )}</p>`
            : ''
        }
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <input id="rp-search" value="${esc(rf.search)}" placeholder="${esc(L('Search map or replay…', '搜索地图或录像名称…', 'Karte oder Replay suchen…', 'ค้นหาชื่อแผนที่หรือรีเพลย์…', 'Tìm bản đồ hoặc replay…'))}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-48 backdrop-blur-md" />
        ${
          useLive
            ? `<button id="rp-playable-toggle" aria-pressed="${rf.playableOnly}" class="h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer ${rf.playableOnly ? 'btn-cobalt' : 'btn-steel'}" title="${esc(
                diagCount > 0
                  ? L(
                      `Hide non-playable diagnostic dumps (${diagCount} diagnostic files)`,
                      `隐藏非可回放的诊断日志录像（${diagCount} 个诊断文件）`,
                      `Nicht abspielbare Diagnose-Dateien ausblenden (${diagCount} Dateien)`
                    ,
                      `ซ่อนไฟล์บันทึกวิเคราะห์ที่เล่นไม่ได้ (${diagCount} ไฟล์)`,
                      `Ẩn các tệp chẩn đoán không phát được (${diagCount} tệp)`
                    )
                  : L(
                      'Hide non-playable diagnostic dumps',
                      '隐藏非可回放的诊断日志录像',
                      'Nicht abspielbare Diagnose-Dateien ausblenden'
                    ,
                      'ซ่อนไฟล์บันทึกวิเคราะห์ที่เล่นไม่ได้',
                      'Ẩn các tệp chẩn đoán không phát được'
                    )
              )}">${esc(L('Playable Only', '仅可回放', 'Nur abspielbare', 'เฉพาะที่เล่นได้', 'Chỉ bản phát được'))}</button>`
            : ''
        }
        ${useLive ? `<button id="rp-fav-toggle" aria-pressed="${rf.onlyFavorites}" class="h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer ${rf.onlyFavorites ? 'btn-amber' : 'btn-steel'}">★ (${state.favoriteReplays.length})</button>` : ''}
        ${isTauriRuntime() && state.engine.veraDataDir ? `<button id="rp-open-dir-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Open Replays Folder', '打开录像目录', 'Replay-Ordner öffnen', 'เปิดโฟลเดอร์รีเพลย์', 'Mở thư mục Replay'))}">📂</button>` : ''}
        <button id="rp-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
        <button id="rp-browse-btn" class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(eu.openReplayFileBtn)}</button>
      </div>
    </div>
    <div class="floating-glass rounded-[4px] flex-1 min-h-[320px] lg:min-h-0 lg:max-h-[860px] overflow-y-auto">
      ${
        useLive
          ? filteredLocalReplays.length === 0
            ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 p-8 text-xs text-[#92b8e2]">
                <div class="text-sm font-semibold text-white">${esc(
                  state.localReplays.length > 0 && hasActiveFilter
                    ? L(
                        'No replays match the active filters',
                        '当前筛选条件下没有匹配的录像',
                        'Keine Replays entsprechen den aktiven Filtern'
                      ,
                        'ไม่พบรีเพลย์ที่ตรงกับตัวกรองปัจจุบัน',
                        'Không có replay nào khớp bộ lọc đang chọn'
                      )
                    : eu.noReplaysFound
                )}</div>
                ${
                  state.localReplays.length > 0 && hasActiveFilter
                    ? `<button id="rp-reset-filters-btn" type="button" class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
                        L('Show All Replays', '显示全部录像', 'Alle Replays anzeigen', 'แสดงรีเพลย์ทั้งหมด', 'Hiện tất cả Replay')
                      )}</button>`
                    : ''
                }
              </div>`
            : filteredLocalReplays
                .map((rp) => {
                  const isFav = favSet.has(rp.filename);
                  const fallbackMap = MAPS[guessFeaturedMapId(rp.mapName)] || MAPS.heck;
                  const rpPrev = resolvePreviewForMapName(rp.mapName, fallbackMap, replayPreviewIdx, {
                    fullSize: false,
                    warmLocal: false,
                    allowFeaturedFallback: false,
                  });
                  const durationStr =
                    rp.ticksHint && rp.tickHz > 0
                      ? `${Math.floor(rp.ticksHint / rp.tickHz / 60)}m ${Math.floor((rp.ticksHint / rp.tickHz) % 60)}s`
                      : '';
                  const metaParts = [
                    durationStr,
                    rp.modifiedEpochMs ? formatEpochShort(rp.modifiedEpochMs) : '',
                    formatBytes(rp.sizeBytes),
                  ].filter(Boolean);
                  const customStem = rp.filename.replace(/\.json(\.gz)?$/i, '').replace(/\.vrp$/i, '');
                  const showCustomStem =
                    customStem.length > 0 &&
                    customStem.toLowerCase() !== rp.mapName.trim().toLowerCase() &&
                    rp.filename.trim().toLowerCase() !== rp.mapName.trim().toLowerCase() &&
                    !/^(?:replay|match|game)[-_]?(?:tick)?\d+/i.test(customStem);
                  return `
                  <div class="lobby-row px-4 py-2.5 flex flex-wrap items-center justify-between gap-3" title="${esc(rp.filename)}">
                    <div class="flex items-center gap-3.5 min-w-0 flex-1">
                      <div class="relative w-20 h-[50px] rounded-[3px] overflow-hidden border border-[#52a0f2]/40 bg-[#040a14] shrink-0 shadow">
                        <img src="${esc(rpPrev.src)}" alt="${esc(rp.mapName)}" ${rpPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(rpPrev.fallbackSrc)}" ${rpPrev.isWeb && rpPrev.onlineSha ? `data-preview-online-sha="${esc(rpPrev.onlineSha)}"` : ''} class="w-full h-full object-cover" loading="lazy" />
                      </div>
                      <div class="min-w-0 space-y-1">
                        <div class="flex items-center gap-2 flex-wrap">
                          <button data-fav-replay="${esc(rp.filename)}" class="text-sm leading-none cursor-pointer ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(L('Favorite replay', '收藏录像', 'Replay als Favorit markieren', 'ติดดาวรีเพลย์โปรด', 'Đánh dấu replay yêu thích'))}">${isFav ? '★' : '☆'}</button>
                          <span class="font-bold text-sm text-white truncate">${esc(rp.mapName)}</span>
                          <span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono uppercase ${rp.playable ? 'bg-[#0d3220] border border-[#36e388]/30 text-[#5ef0a2]' : 'bg-[#1a2234] border border-[#64748b]/30 text-[#8ba6c7]'}">${esc(rp.playable ? eu.playableBadge : eu.diagnosticBadge)}</span>
                        </div>
                        <div class="text-xs text-[#92b8e2] flex items-center gap-1.5 flex-wrap">
                          ${showCustomStem ? `<span class="text-[#c8e4ff] truncate max-w-[180px]">${esc(customStem)}</span><span class="text-[#4a6f98]">·</span>` : ''}
                          <span class="font-mono text-[11px]">${esc(metaParts.join(' · '))}</span>
                        </div>
                      </div>
                    </div>
                    <div class="flex items-center gap-1.5 shrink-0">
                      ${
                        rpPrev.localMap
                          ? `<button data-play-replay-map="${esc(rpPrev.localMap.path)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer" title="${esc(L('Play this map in Skirmish', '在遭遇战中游玩此地图', 'Diese Karte im Gefecht spielen', 'เล่นแผนที่นี้ในโหมดศึกประลอง', 'Chơi bản đồ này trong Giao tranh'))}">${esc(L('Play Map', '游玩同图', 'Karte spielen', 'เล่นแผนที่นี้', 'Chơi bản đồ'))}</button>`
                          : ''
                      }
                      ${
                        isTauriRuntime()
                          ? `<button data-reveal-replay="${esc(rp.path)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Reveal in folder', '在文件夹中显示', 'Im Ordner anzeigen', 'แสดงในโฟลเดอร์', 'Hiện trong thư mục'))}">📂</button>
                             <button data-rename-replay="${esc(rp.path)}" data-rename-cur="${esc(rp.filename)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}">${esc(L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}</button>
                             <button data-delete-replay="${esc(rp.path)}" data-delete-name="${esc(rp.filename)}" class="btn-steel hover:border-[#f87171]/60 hover:text-[#fca5a5] h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Delete', '删除录像', 'Löschen', 'ลบ', 'Xóa'))}">✕</button>`
                          : ''
                      }
                      <button data-watch-replay="${esc(rp.path)}" ${!rp.playable || busy ? 'disabled' : ''} class="${rp.playable && !busy ? 'btn-cobalt cursor-pointer' : 'btn-steel opacity-45 cursor-not-allowed'} h-8 px-4 rounded-[2px] text-xs font-bold uppercase shrink-0">${esc(t.watchBtn)}</button>
                    </div>
                  </div>
                `;
                })
                .join('')
          : state.replays
              .map((rp) => {
                const m = MAPS[rp.mapId] || MAPS.heck;
                return `
                <div class="lobby-row px-4 py-3 flex flex-wrap items-center justify-between gap-3">
                  <div class="flex items-center gap-3.5">
                    <img src="${m.art}" alt="" class="w-20 h-[50px] object-cover rounded-[3px] border border-[#64b6ff]/45" />
                    <div>
                      <div class="flex items-center gap-2">
                        <span class="font-bold text-sm text-white">${esc(mapText(m.id).name)}</span>
                        <span class="font-mono text-xs text-[#84c0f8]">${esc(rp.format)}</span>
                        <span class="text-xs font-semibold ${rp.victory ? 'text-[#5ef0a2]' : 'text-[#ff7878]'}">${esc(rp.victory ? t.victory : t.defeat)}</span>
                      </div>
                      <div class="text-xs text-[#92b8e2] mt-0.5">${esc(localizeGameModeLabel(rp.mode))} · ${esc(localizeDemoReplayPlayers(rp.players))} · ${esc(rp.duration)} · ${esc(localizeDemoReplayDate(rp.date))}</div>
                    </div>
                  </div>
                  <button data-demo-replay class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(t.watchBtn)}</button>
                </div>
              `;
              })
              .join('')
      }
    </div>
  `
  );

  wirePreviewFallbackImages(stage);
  (document.getElementById('rp-search') as HTMLInputElement).oninput = (e) => {
    state.replayFilter.search = (e.target as HTMLInputElement).value;
    renderAll();
  };
  document.getElementById('rp-playable-toggle')?.addEventListener('click', () => {
    state.replayFilter.playableOnly = !state.replayFilter.playableOnly;
    renderAll();
  });
  document.getElementById('rp-fav-toggle')?.addEventListener('click', () => {
    state.replayFilter.onlyFavorites = !state.replayFilter.onlyFavorites;
    renderAll();
  });
  document.getElementById('rp-reset-filters-btn')?.addEventListener('click', () => {
    state.replayFilter.search = '';
    state.replayFilter.playableOnly = false;
    state.replayFilter.onlyFavorites = false;
    renderAll();
  });
  document.getElementById('rp-open-dir-btn')?.addEventListener('click', () => {
    if (state.engine.veraDataDir) {
      void openInFileManager(joinSubdirPath(state.engine.veraDataDir, 'replays'), true).catch((err) =>
        showToast(String(err), 'warning')
      );
    }
  });
  document.getElementById('rp-refresh-btn')!.onclick = () => void refreshLocalCatalogs();
  document.getElementById('rp-browse-btn')!.onclick = async () => {
    const picked = await pickReplayFileDialog();
    if (picked) void triggerRealReplayLaunch(picked);
  };
  stage.querySelectorAll<HTMLButtonElement>('[data-play-replay-map]').forEach((b) => {
    b.onclick = () => {
      const mapPath = b.dataset.playReplayMap!;
      setSkirmishMapPath(mapPath);
      setTopSection('skirmish', 'skirmish');
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-fav-replay]').forEach((b) => {
    b.onclick = () => toggleFavoriteReplay(b.dataset.favReplay!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-reveal-replay]').forEach((b) => {
    b.onclick = () =>
      void openInFileManager(b.dataset.revealReplay!, false).catch((err) => showToast(String(err), 'warning'));
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-rename-replay]').forEach((b) => {
    b.onclick = () => {
      const rpPath = b.dataset.renameReplay!;
      const curName = b.dataset.renameCur || '';
      const initialStem = curName.replace(/\.json(\.gz)?$/i, '');
      openTextPromptModal({
        title: L('Rename Replay', '重命名录像文件', 'Replay umbenennen', 'เปลี่ยนชื่อไฟล์รีเพลย์', 'Đổi tên Replay'),
        label: L(
          'New name (.json / .json.gz extension preserved)',
          '新名称（将自动保留 .json / .json.gz 扩展名）',
          'Neuer Name (Endung .json / .json.gz bleibt erhalten)'
        ,
          'ชื่อใหม่ (คงนามสกุล .json / .json.gz ให้อัตโนมัติ)',
          'Tên mới (tự động giữ đuôi .json / .json.gz)'
        ),
        initialValue: initialStem,
        confirmLabel: L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'),
        cancelLabel: tr().modals.cancel,
        openModal,
        closeModal,
        onSubmit: async (newName) => {
          try {
            const newPath = await renameReplayFile(state.engine.veraBin, rpPath, newName);
            const newFilename = newPath.split(/[\\/]/).pop() || '';
            const favIdx = state.favoriteReplays.indexOf(curName);
            if (favIdx >= 0 && newFilename) {
              state.favoriteReplays[favIdx] = newFilename;
              void persistConfig();
            }
            await refreshLocalCatalogs();
            showToast(L(`Renamed to ${newFilename}`, `已重命名为 ${newFilename}`, `Umbenannt in ${newFilename}`, `เปลี่ยนชื่อเป็น ${newFilename} แล้ว`, `Đã đổi tên thành ${newFilename}`), 'success');
          } catch (err) {
            showToast(String(err), 'warning');
          }
        },
      });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-delete-replay]').forEach((b) => {
    b.onclick = () => {
      const rpPath = b.dataset.deleteReplay!;
      const rpName = b.dataset.deleteName || '';
      openConfirmModal({
        title: L('Delete Replay', '删除录像文件', 'Replay löschen', 'ลบไฟล์รีเพลย์', 'Xóa Replay'),
        message: L(
          'Permanently delete this replay file? This cannot be undone.',
          '确定要永久删除此录像文件吗？此操作无法撤销。',
          'Diese Replay-Datei endgültig löschen? Dies kann nicht rückgängig gemacht werden.'
        ,
          'ต้องการลบไฟล์รีเพลย์นี้ถาวรหรือไม่? การดำเนินการนี้ไม่สามารถย้อนกลับได้',
          'Xóa vĩnh viễn tệp replay này? Thao tác này không thể hoàn tác.'
        ),
        detail: rpName,
        confirmLabel: L('Delete', '确认删除', 'Löschen', 'ลบ', 'Xóa'),
        cancelLabel: tr().modals.cancel,
        danger: true,
        openModal,
        closeModal,
        onConfirm: async () => {
          try {
            await deleteReplayFile(state.engine.veraBin, rpPath);
            state.favoriteReplays = state.favoriteReplays.filter((f) => f !== rpName);
            void persistConfig();
            await refreshLocalCatalogs();
            showToast(L(`Deleted ${rpName}`, `已删除 ${rpName}`, `${rpName} gelöscht`, `ลบ ${rpName} แล้ว`, `Đã xóa ${rpName}`), 'info');
          } catch (err) {
            showToast(String(err), 'warning');
          }
        },
      });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-watch-replay]').forEach((b) => {
    b.onclick = () => void triggerRealReplayLaunch(b.dataset.watchReplay!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-demo-replay]').forEach((b) => {
    b.onclick = () =>
      showToast(
        L(
          'Run in the native Tauri desktop app to watch local replays',
          '请在桌面端应用中直接播放本地录像',
          'Starte die native Desktop-App, um lokale Replays abzuspielen'
        ,
          'เปิดในแอปเดสก์ท็อปเพื่อรับชมไฟล์รีเพลย์ในเครื่อง',
          'Chạy ứng dụng máy tính để xem các tệp replay trên máy'
        ),
        'info'
      );
  });
}

function renderCampaignPreview(stage: HTMLElement): void {
  const t = tr().campaign;
  const eu = tr().engineUi;
  const campaigns = getProbeCampaigns();
  const groups = buildCampaignUiGroups(campaigns, {
    alliedTag: t.alliedTag,
    sovietTag: t.sovietTag,
    lang: state.lang,
  });
  const activeGroup =
    groups.find((g) => g.id === state.campaign.selectedCampaignId) ||
    groups.find((g) =>
      g.missions.some(
        (m) =>
          m.sourceCampaignId === state.campaign.selectedCampaignId ||
          m.scenario === state.campaign.selectedScenario
      )
    ) ||
    groups[0];
  if (activeGroup && state.campaign.selectedCampaignId !== activeGroup.id) {
    state.campaign.selectedCampaignId = activeGroup.id;
  }
  const missions = activeGroup?.missions || [];
  const activeIdx = Math.max(
    0,
    missions.findIndex((m) => m.scenario === state.campaign.selectedScenario)
  );
  const activeMission = missions[activeIdx] || missions[0];
  if (activeMission && state.campaign.selectedScenario !== activeMission.scenario) {
    state.campaign.selectedScenario = activeMission.scenario;
  }
  const busy = Boolean(state.engine.running);
  const faction = activeGroup?.faction || 'allied';
  const fStyle = getCampaignFactionStyle(faction, activeGroup?.label);
  const showSearch = missions.length > 8;
  const searchQuery = showSearch ? state.campaign.search.trim().toLowerCase() : '';
  const visibleMissions = searchQuery
    ? missions
        .map((m, idx) => ({ m, idx }))
        .filter(({ m }) => {
          const flav = getMissionFlavor(m.scenario, fStyle.fallbackArt);
          const localizedName = resolveLocalizedMissionName(m, flav, state.lang).toLowerCase();
          return (
            localizedName.includes(searchQuery) ||
            m.name.toLowerCase().includes(searchQuery) ||
            m.scenario.toLowerCase().includes(searchQuery)
          );
        })
    : missions.map((m, idx) => ({ m, idx }));

  const activeFlavor = getMissionFlavor(activeMission?.scenario || 'ALL01UMD.MAP', fStyle.fallbackArt);
  const activeMissionTitle = activeMission
    ? resolveLocalizedMissionName(activeMission, activeFlavor, state.lang)
    : '';
  const activeMedal = activeMission
    ? state.campaign.medals[normalizeCampaignScenarioKey(activeMission.scenario)]
    : undefined;
  const clearedCount = missions.filter(
    (m) => state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)] !== undefined
  ).length;
  const briefingText = activeMission
    ? resolveLocalizedMissionBriefing(activeMission, activeFlavor, state.lang, eu.noProbeCampaignHint)
    : L(
        activeFlavor.briefingEn,
        activeFlavor.briefingZh,
        activeFlavor.briefingDe,
        activeFlavor.briefingTh,
        activeFlavor.briefingVi
      ) || eu.noProbeCampaignHint;

  const heroEyebrow = activeFlavor.locationEn
    ? L(
        `Mission ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationEn}`,
        `第 ${activeIdx + 1} 关 · ${activeFlavor.locationZh}`,
        `Mission ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationDe}`,
        `ภารกิจ ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationTh}`,
        `Nhiệm vụ ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationVi}`
      )
    : missions.length > 1
      ? L(
          `${activeGroup?.label || ''} · ${activeIdx + 1} / ${missions.length}`,
          `${activeGroup?.label || ''} · 第 ${activeIdx + 1} / ${missions.length} 关`,
          `${activeGroup?.label || ''} · ${activeIdx + 1} / ${missions.length}`
        ,
          `${activeGroup?.label || ''} · ด่าน ${activeIdx + 1} / ${missions.length}`,
          `${activeGroup?.label || ''} · Màn ${activeIdx + 1} / ${missions.length}`
        )
      : activeGroup?.label || '';

  stage.innerHTML = `
    ${renderPreflightBannerHtml(state.lang, getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-2.5">
      <div class="flex items-center gap-3 shrink-0">
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        <span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#08172e]/85 border border-[#52a0f2]/35 text-[#9ad4ff]">${esc(
          L(
            `${clearedCount} / ${missions.length} Cleared`,
            `已完成 ${clearedCount} / ${missions.length}`,
            `${clearedCount} / ${missions.length} abgeschlossen`
          ,
            `ผ่านแล้ว ${clearedCount} / ${missions.length}`,
            `Hoàn thành ${clearedCount} / ${missions.length}`
          )
        )}</span>
      </div>
      <div class="flex flex-wrap items-center gap-1.5 min-w-0">
        ${groups
          .map((g) => {
            const active = g.id === activeGroup?.id;
            const activeBtnCls = g.faction === 'soviet' ? 'btn-amber' : 'btn-cobalt';
            const gCleared = g.missions.filter(
              (m) => state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)] !== undefined
            ).length;
            const countBadge =
              g.isGroupedFlatList
                ? `<span class="ml-1.5 px-1.5 py-0.2 rounded-[2px] text-[10px] font-mono ${active ? 'bg-black/25 text-white' : 'bg-[#081529]/80 text-[#86b4e4]'}">${gCleared > 0 ? `${gCleared}/` : ''}${g.missions.length}</span>`
                : '';
            return `<button data-camp-id="${esc(g.id)}" class="${active ? activeBtnCls : 'btn-steel'} h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer inline-flex items-center whitespace-nowrap shrink-0 max-w-[220px]" title="${esc(g.label)}"><span class="truncate">${esc(g.label)}</span>${countBadge}</button>`;
          })
          .join('')}
      </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-5 floating-glass rounded-[4px] flex flex-col min-h-[260px] lg:min-h-0 lg:h-full overflow-hidden">
        <!-- Campaign Faction Banner -->
        <div data-campaign-faction-banner="${esc(faction)}" class="relative shrink-0 h-28 sm:h-32 overflow-hidden border-b" style="border-color:${fStyle.borderRgba};">
          <img src="${esc(fStyle.bannerArt)}" alt="" class="w-full h-full object-cover object-[50%_38%] opacity-95 scale-[1.01]" />
          <div class="absolute inset-0" style="background:${fStyle.gradientCss};"></div>
          <div class="absolute inset-0 px-4 py-3 flex flex-col justify-between">
            <div class="flex items-center justify-between gap-2">
              <div class="inline-flex items-center gap-2 px-2 py-0.5 rounded-[3px] bg-[#040c1a]/70 backdrop-blur-sm border" style="border-color:${fStyle.borderRgba};">
                ${fStyle.crestSvg}
                <span class="text-[11px] font-bold uppercase tracking-widest" style="color:${fStyle.accentHex};">${esc(L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</span>
              </div>
              <span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold bg-[#040c1a]/75 border border-white/15 text-[#dceeff]">${clearedCount} / ${missions.length}</span>
            </div>
            <div class="space-y-1.5">
              <div class="text-sm font-bold text-white title-glow truncate">${esc(activeGroup?.label || L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</div>
              <div class="h-1 w-full rounded-full bg-[#040c1a]/75 overflow-hidden border border-white/10">
                <div class="h-full rounded-full transition-all" style="width:${missions.length > 0 ? Math.round((clearedCount / missions.length) * 100) : 0}%; background:${fStyle.accentHex}; box-shadow:0 0 8px ${fStyle.glowRgba};"></div>
              </div>
            </div>
          </div>
        </div>
        ${
          showSearch
            ? `<div class="shrink-0 p-2.5 border-b border-[#52a0f2]/25 bg-[#050d1c]/55 flex items-center gap-2">
                <input id="camp-mission-search" value="${esc(state.campaign.search)}" placeholder="${esc(L(`Filter ${missions.length} missions…`, `搜索 ${missions.length} 个任务…`, `${missions.length} Missionen filtern…`, `กรอง ${missions.length} ภารกิจ…`, `Lọc ${missions.length} nhiệm vụ…`))}" class="sc-input flex-1 min-w-0 h-8 px-3 rounded-[2px] text-xs" />
                ${state.campaign.search ? `<button id="camp-clear-search-btn" type="button" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer shrink-0">✕</button>` : ''}
              </div>`
            : ''
        }
        <div class="flex-1 min-h-0 overflow-y-auto p-2.5 space-y-1.5">
          ${
            visibleMissions.length === 0
              ? `<div class="py-10 text-center text-xs text-[#8eb6e0] space-y-2">
                  <div>${esc(L('No missions match your filter', '未找到匹配的任务', 'Keine Missionen entsprechen dem Filter', 'ไม่พบภารกิจที่ตรงกับคำค้นหา', 'Không có nhiệm vụ nào khớp bộ lọc'))}</div>
                  <button id="camp-reset-search-btn" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-[11px] font-bold uppercase cursor-pointer">${esc(L('Show All', '显示全部任务', 'Alle anzeigen', 'แสดงทั้งหมด', 'Hiện tất cả'))}</button>
                </div>`
              : visibleMissions
                  .map(({ m, idx }) => {
                    const sel = m.scenario === activeMission?.scenario;
                    const flav = getMissionFlavor(m.scenario, fStyle.fallbackArt);
                    const medal = state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)];
                    const numStr = String(idx + 1).padStart(2, '0');
                    const hasLocation = Boolean(flav.locationEn);
                    const displayMissionName = resolveLocalizedMissionName(m, flav, state.lang);
                    return `
            <button data-camp-scenario="${esc(m.scenario)}" class="w-full text-left lobby-row recessed-panel rounded-[3px] px-3.5 ${hasLocation ? 'py-2.5' : 'py-2'} flex items-center justify-between gap-3 cursor-pointer ${sel ? 'selected' : ''}" title="${esc(m.scenario)}">
              ${
                hasLocation
                  ? `<div class="min-w-0">
                      <div class="flex items-center gap-1.5 text-[11px] text-[#7ec2ff]">
                        <span class="font-mono font-semibold">${esc(L(`Mission ${numStr}`, `第 ${idx + 1} 关`, `Mission ${numStr}`, `ภารกิจ ${numStr}`, `Nhiệm vụ ${numStr}`))}</span>
                        <span class="text-[#4a6f98]">·</span>
                        <span class="truncate text-[#92bae4]">${esc(L(flav.locationEn, flav.locationZh, flav.locationDe, flav.locationTh, flav.locationVi))}</span>
                      </div>
                      <div class="font-bold text-sm text-white truncate mt-0.5">${esc(displayMissionName)}</div>
                    </div>`
                  : `<div class="min-w-0 flex items-center gap-2.5">
                      <span class="font-mono text-[11px] font-semibold px-1.5 py-0.5 rounded-[2px] bg-[#071428]/85 border border-[#52a0f2]/25 text-[#8cc6ff] shrink-0">${numStr}</span>
                      <span class="font-semibold text-[13px] text-white truncate">${esc(displayMissionName)}</span>
                    </div>`
              }
              <div class="flex items-center gap-2 shrink-0">
                ${renderCampaignMedalBadgeHtml(medal, state.lang)}
                ${sel ? `<span class="w-2 h-2 rounded-full" style="background:${fStyle.accentHex}; box-shadow:0 0 8px ${fStyle.accentHex};"></span>` : ''}
              </div>
            </button>
          `;
                  })
                  .join('')
          }
        </div>
      </div>

      <div class="lg:col-span-7 floating-glass rounded-[4px] overflow-hidden flex flex-col justify-between min-h-[300px] lg:min-h-0 lg:h-full">
        <div class="flex-1 min-h-0 overflow-y-auto">
          <!-- Theater & Mission Hero Backdrop -->
          <div data-campaign-theater-hero="${esc(activeFlavor.theater || faction)}" class="relative h-48 sm:h-56 overflow-hidden border-b" style="border-color:${fStyle.borderRgba};">
            <img src="${esc(activeFlavor.art)}" alt="" class="w-full h-full object-cover object-[50%_28%] opacity-95 scale-[1.01]" />
            <div class="absolute inset-0" style="background:${activeFlavor.theater ? CAMPAIGN_THEATER_SCRIM_CSS : fStyle.gradientCss};"></div>
            <div class="absolute inset-0 p-5 flex flex-col justify-between">
              <div class="flex items-center justify-between gap-2">
                <div class="inline-flex items-center gap-2 px-2.5 py-1 rounded-[3px] bg-[#040c1a]/75 backdrop-blur-sm border" style="border-color:${fStyle.borderRgba};">
                  ${fStyle.crestSvg}
                  <span class="text-[11px] font-bold uppercase tracking-widest" style="color:${fStyle.accentHex};">${esc(L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</span>
                </div>
                <div class="flex items-center gap-2">
                  ${renderCampaignMedalBadgeHtml(activeMedal, state.lang)}
                  ${
                    activeFlavor.theater
                      ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#040c1a]/80 backdrop-blur-sm border border-[#52a0f2]/40 text-[#d8edff]">${esc(
                          tr().theaters[activeFlavor.theater] || activeFlavor.theater
                        )}</span>`
                      : ''
                  }
                </div>
              </div>
              <div class="max-w-[85%]">
                ${heroEyebrow ? `<div class="text-xs font-mono uppercase tracking-wider text-[#cfe7ff] drop-shadow-[0_1px_4px_rgba(0,0,0,0.9)]">${esc(heroEyebrow)}</div>` : ''}
                <h2 class="text-xl sm:text-2xl font-bold text-white title-glow mt-0.5 leading-tight drop-shadow-[0_2px_8px_rgba(0,0,0,0.85)]">${esc(activeMissionTitle)}</h2>
              </div>
            </div>
          </div>

          <!-- Briefing Body -->
          <div class="p-5 space-y-3">
            <div class="recessed-panel rounded-[3px] p-4 space-y-2">
              <div class="text-[11px] font-mono uppercase tracking-wider text-[#7ebef8]">${esc(eu.missionBriefing)}</div>
              <p class="text-[13px] text-[#d0e6fc] leading-relaxed whitespace-pre-line">${esc(briefingText)}</p>
            </div>
          </div>
        </div>

        <div class="shrink-0 px-5 py-3.5 flex flex-wrap items-center justify-between gap-3 border-t border-[#52a0f2]/25 bg-[#050e1f]/65">
          <div class="flex items-center gap-2 text-xs">
            <span class="text-[#94bce6] uppercase font-semibold">${esc(eu.difficulty)}:</span>
            ${[
              { v: 0, label: eu.diffEasy },
              { v: 1, label: eu.diffNormal },
              { v: 2, label: eu.diffBrutal },
            ]
              .map(
                (d) =>
                  `<button data-camp-diff="${d.v}" class="${state.campaign.difficulty === d.v ? 'btn-cobalt' : 'btn-steel'} h-8 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(d.label)}</button>`
              )
              .join('')}
          </div>
          <button id="launch-camp-mission-btn" ${busy ? 'disabled' : ''} class="btn-amber h-10 px-6 rounded-[3px] text-xs font-bold uppercase cursor-pointer ${busy ? 'opacity-50 cursor-not-allowed' : ''}">${esc(eu.launchMissionBtn)}</button>
        </div>
      </div>
    </div>
  `;

  stage.querySelectorAll<HTMLButtonElement>('[data-camp-id]').forEach((b) => {
    b.onclick = () => {
      state.campaign.selectedCampaignId = b.dataset.campId!;
      state.campaign.search = '';
      const g = groups.find((x) => x.id === state.campaign.selectedCampaignId);
      state.campaign.selectedScenario = g?.missions[0]?.scenario || 'ALL01UMD.MAP';
      renderAll();
    };
  });
  const searchInput = document.getElementById('camp-mission-search') as HTMLInputElement | null;
  if (searchInput) {
    searchInput.oninput = (e) => {
      state.campaign.search = (e.target as HTMLInputElement).value;
      renderAll();
    };
  }
  const clearSearch = () => {
    state.campaign.search = '';
    renderAll();
  };
  document.getElementById('camp-clear-search-btn')?.addEventListener('click', clearSearch);
  document.getElementById('camp-reset-search-btn')?.addEventListener('click', clearSearch);
  stage.querySelectorAll<HTMLButtonElement>('[data-camp-scenario]').forEach((b) => {
    b.onclick = () => {
      state.campaign.selectedScenario = b.dataset.campScenario!;
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-camp-diff]').forEach((b) => {
    b.onclick = () => {
      state.campaign.difficulty = Number(b.dataset.campDiff);
      renderAll();
    };
  });
  wirePreflightBanner(stage, getPreflightBannerHandlers());
  document.getElementById('launch-camp-mission-btn')!.onclick = () => {
    if (activeMission) {
      void triggerRealCampaignLaunch(activeMission.scenario, state.campaign.difficulty, activeMissionTitle);
    }
  };
}

function renderSkirmishPreview(stage: HTMLElement): void {
  const t = tr().skirmish;
  const eu = tr().engineUi;
  const rTr = tr().room;
  const sk = state.skirmish;
  const countries = getSelectableCountries();
  const colors = getSelectableColors();
  const modes = state.engine.liveProbeJson?.game_modes?.length
    ? state.engine.liveProbeJson.game_modes
    : [1, 2, 3, 4, 5, 6, 7, 8].map((id) => ({ id, rules_digest: '' }));

  const selectedMap = state.localMaps.find((m) => m.path === sk.mapPath);
  const maxSeats = getSkirmishMaxSeats();
  const mapWaypoints = getSkirmishMapWaypoints(selectedMap);
  const maxTeams = getSkirmishMaxTeams();
  const isFfaMode = sk.gameMode === 2;
  const highestSeatTeam = sk.seats.reduce((acc, s) => Math.max(acc, s.team), -1);
  const effectiveTeamCount = isFfaMode
    ? 0
    : Math.min(maxTeams, Math.max(sk.teamsCount, highestSeatTeam + 1));
  const teamRange = Array.from({ length: Math.max(effectiveTeamCount, maxTeams) }, (_, i) => i);
  const hdForMap = sk.mapPath ? state.hdPreviews[sk.mapPath] : undefined;
  const spawnNumbers =
    hdForMap && hdForMap.markers.length > 0
      ? hdForMap.markers.map((sp) => sp.n)
      : Array.from({ length: mapWaypoints }, (_, i) => i + 1);
  const skSeatViews: TeamSeatView[] = sk.seats.map((s) => ({ isAi: s.isAi, team: s.team }));
  const skAiCount = sk.seats.filter((s) => s.isAi).length;
  const skSeatCounts: SeatCounts = {
    open: Math.max(0, mapWaypoints - sk.seats.length),
    closed: 0,
    ai: skAiCount,
    closable: false,
    aiAllowed: true,
  };
  const skExtraSeatActions: SeatActionItem[] =
    sk.seats.length < maxSeats
      ? [
          { id: 'add-4-ai', enabled: true },
          { id: 'add-8-ai', enabled: true },
        ]
      : [];
  const skSeatStarts: Record<number, { hex: string; name: string; isHuman: boolean }> = {};
  sk.seats.forEach((s, idx) => {
    if (s.start > 0) {
      const colObj = colors.find((c) => c.index === s.colorIndex) || colors[idx % colors.length];
      skSeatStarts[s.start] = {
        hex: colObj.hex,
        name: s.isAi ? s.name : state.user.name,
        isHuman: !s.isAi,
      };
    }
  });
  const humanSeat = sk.seats.find((s) => !s.isAi);
  const busy = Boolean(state.engine.running);
  const skExtraSpawns = sk.seats.length > mapWaypoints;

  // Build clean Room-Studio-style team groups
  type SkGroup = { idx: number; title: string; seats: typeof sk.seats; cap: number };
  const groups: SkGroup[] = [];
  if (effectiveTeamCount === 0) {
    groups.push({ idx: -1, title: rTr.ffa, seats: sk.seats, cap: Math.max(mapWaypoints, sk.seats.length) });
  } else {
    for (let i = 0; i < effectiveTeamCount; i++) {
      groups.push({
        idx: i,
        title: eu.teamLabel(i),
        seats: sk.seats.filter((s) => s.team === i),
        cap: Math.ceil(Math.max(mapWaypoints, sk.seats.length) / effectiveTeamCount),
      });
    }
    const soloSeats = sk.seats.filter((s) => s.team < 0);
    if (soloSeats.length > 0) {
      groups.push({ idx: -1, title: eu.teamNone, seats: soloSeats, cap: Math.max(mapWaypoints, sk.seats.length) });
    }
  }

  const mapTitle = selectedMap
    ? selectedMap.name
    : sk.mapPath
      ? sk.mapPath.split(/[/\\]/).pop() || sk.mapPath
      : eu.noMapSelected;
  const teamCountOptions = [2, 3, 4, 6, 8, 10, 12, 15, 0];

  const renderSkSwitch = (id: string, label: string, checked: boolean) => `
    <label class="flex items-center justify-between gap-2 cursor-pointer py-0.5 select-none">
      <span class="text-[#d8ecff] truncate">${esc(label)}</span>
      <input id="${id}" type="checkbox" ${checked ? 'checked' : ''} class="sr-only" />
      <div class="glow-switch shrink-0 ${checked ? 'on' : ''}"><div class="glow-switch-knob"></div></div>
    </label>
  `;

  setHtmlPreservingImages(
    stage,
    `
    ${renderPreflightBannerHtml(state.lang, getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <!-- LEFT COLUMN: CLEAN ROSTER BOARD (mirrors Active Room) -->
      <div class="lg:col-span-7 floating-glass rounded-[5px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <!-- Wraps onto a second row rather than hide tools in a narrow window, as the room's bar does -->
        <div id="sk-team-bar" class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5">
          <div class="flex flex-wrap items-center gap-1">
            <select id="sk-teams-sel" ${isFfaMode ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[5.8rem] pl-2 text-xs font-semibold text-white shrink-0 cursor-pointer ${isFfaMode ? 'opacity-45' : ''}">
              ${teamCountOptions
                .map((n) => {
                  const lbl =
                    n === 0
                      ? rTr.ffa
                      : n === 2
                        ? rTr.teams2
                        : n === 3
                          ? rTr.teams3
                          : n === 4
                            ? rTr.teams4
                            : L(`${n} Teams`, `${n} 队`, `${n} Teams`, `${n} ทีม`, `${n} Đội`);
                  const sel = effectiveTeamCount === n;
                  return `<option value="${n}" ${sel ? 'selected' : ''}>${esc(lbl)}</option>`;
                })
                .join('')}
            </select>
            <span class="text-[#3f648d] text-xs shrink-0">·</span>
            <button id="sk-add-ai" ${sk.seats.length >= maxSeats ? 'disabled' : ''} class="ghost-action h-7 px-2 text-xs font-medium text-[#7ec6ff] whitespace-nowrap shrink-0 cursor-pointer ${sk.seats.length >= maxSeats ? 'opacity-35 cursor-not-allowed' : ''}">${esc(eu.addAiBtn)}</button>
            <span class="text-[11px] font-mono ${skExtraSpawns ? 'text-[#5ef0a2]' : 'text-[#6a90b8]'} whitespace-nowrap shrink-0 pl-1" title="${esc(skExtraSpawns ? L(`Beyond ${mapWaypoints} map waypoints — extra AIs auto-spawn across open map space`, `已超出地图 ${mapWaypoints} 个出生点，超出 AI 将由引擎自动分配空地出生`, `Über ${mapWaypoints} Karten-Startpunkte hinaus — zusätzliche KIs starten automatisch auf freiem Gelände`, `เกินจำนวนจุดเกิดของแผนที่ (${mapWaypoints} จุด) — AI ส่วนเกินจะสุ่มเกิดบนพื้นที่ว่างอัตโนมัติ`, `Vượt quá ${mapWaypoints} điểm xuất phát của bản đồ — AI dư sẽ tự xuất hiện ở vùng đất trống`) : '')}">${sk.seats.length}/${maxSeats}</span>
          </div>
          <div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-auto">
            <button id="sk-balance-btn" ${sk.seats.length < 2 || isFfaMode ? 'disabled' : ''} title="${esc(tr().teamTools.balanceTeams)}" class="ghost-action h-7 px-2 text-xs font-medium whitespace-nowrap shrink-0 cursor-pointer ${sk.seats.length < 2 || isFfaMode ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Balance', '平衡', 'Ausgleich', 'จัดสมดุล', 'Cân bằng'))}</button>
            <button id="sk-starts-btn" ${sk.seats.length < 2 ? 'disabled' : ''} title="${esc(rTr.teamStarts)}" class="ghost-action h-7 px-2 text-xs whitespace-nowrap shrink-0 cursor-pointer ${sk.seats.length < 2 ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Starts', '点位', 'Startpos.', 'จุดเกิด', 'Vị trí'))}</button>
            <button id="sk-colors-btn" ${teamsInUse(skSeatViews).length < 2 ? 'disabled' : ''} title="${esc(rTr.teamColors)}" class="ghost-action h-7 px-2 text-xs whitespace-nowrap shrink-0 cursor-pointer ${teamsInUse(skSeatViews).length < 2 ? 'opacity-40 cursor-not-allowed' : ''}">${esc(L('Colors', '配色', 'Farben', 'สีทีม', 'Màu đội'))}</button>
            <div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-2">
              ${renderNameSizedSelectHtml(
                'sk-team-menu',
                tr().teamTools.quickTeamSetup,
                renderTeamMenuOptionsHtml(skSeatViews, false, isFfaMode ? 0 : maxTeams, true)
              )}
              ${renderNameSizedSelectHtml('sk-seat-menu', tr().teamTools.bulkSeatActions, renderSeatMenuOptionsHtml(skSeatCounts, skExtraSeatActions))}
            </div>
          </div>
        </div>

        <div class="flex-1 min-h-0 overflow-y-auto px-4 py-2.5 space-y-2.5">
          ${groups
            .map((g) => {
              const canJoin = g.idx >= 0 && (!humanSeat || humanSeat.team !== g.idx);
              const canAddHere = sk.seats.length < maxSeats;
              const isDropTarget = g.idx >= 0 && effectiveTeamCount > 0 && !isFfaMode;
              return `
              <section class="space-y-1 ${isDropTarget ? 'team-drop-zone' : ''}" ${isDropTarget ? `data-sk-team-drop="${g.idx}"` : ''}>
                <div class="flex items-center justify-between pb-1 border-b border-[#52a0f2]/18">
                  <div class="flex items-baseline gap-2.5">
                    <span class="text-[11px] font-bold uppercase tracking-[0.12em] text-[#8bc2f5]">${esc(g.title)}</span>
                    <span class="text-[11px] font-mono text-[#6a90b8]">${g.seats.length}/${g.cap}</span>
                  </div>
                  <div class="flex items-center gap-1">
                    ${canJoin ? `<button data-sk-join-team="${g.idx}" class="ghost-action h-6 px-2 text-xs font-medium text-[#7ec6ff] cursor-pointer">${esc(L('Join', '加入', 'Beitreten', 'เข้าร่วม', 'Vào đội'))}</button>` : ''}
                    ${canAddHere ? `<button data-sk-add-ai-team="${g.idx}" class="ghost-action h-6 px-2 text-xs cursor-pointer">${esc(L('+ AI', '+ AI', '+ KI', '+ AI', '+ AI'))}</button>` : ''}
                  </div>
                </div>
                <div class="space-y-1 ${g.seats.length === 0 ? 'min-h-[24px]' : ''}">
                  ${g.seats
                    .map((seat) => {
                      const colObj = getColorByIndex(seat.colorIndex);
                      const canDrag = effectiveTeamCount > 0 && !isFfaMode;
                      const safeSkSeatId = esc(seat.id);
                      return `
                      <div class="roster-row group h-8 px-3 flex items-center justify-between gap-3 ${!seat.isAi ? 'is-me' : ''}" style="--seat-color:${colObj.hex};" ${canDrag ? `data-sk-drag-seat="${safeSkSeatId}"` : ''}>
                        <div class="flex items-center gap-2 min-w-0 flex-1">
                          ${canDrag ? `<span class="text-[#5e84ad]/60 group-hover:text-[#98c6f2] text-[11px] leading-none select-none shrink-0" aria-hidden="true">⋮⋮</span>` : ''}
                          <span class="w-1.5 h-1.5 rounded-full shrink-0 ${!seat.isAi ? 'bg-[#36e388]' : 'bg-[#60a5fa]'}"></span>
                          <span class="font-semibold text-[13.5px] text-[#f2f8ff] truncate">${esc(seat.isAi ? seat.name : state.user.name)}</span>
                          <span class="text-[10px] font-mono uppercase tracking-wider shrink-0 ${seat.isAi ? 'text-[#7a9ec4]' : 'text-[#5ef0a2]'}">${esc(seat.isAi ? eu.aiTag : eu.humanTag)}</span>
                        </div>
                        <div class="flex items-center gap-2 shrink-0">
                          ${
                            seat.isAi
                              ? `<select data-sk-diff="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs text-[#9ec4e8] cursor-pointer">
                                  <option value="2" ${seat.aiDifficulty === 2 ? 'selected' : ''}>${esc(eu.diffEasy)}</option>
                                  <option value="1" ${seat.aiDifficulty === 1 ? 'selected' : ''}>${esc(eu.diffNormal)}</option>
                                  <option value="0" ${seat.aiDifficulty === 0 ? 'selected' : ''}>${esc(eu.diffBrutal)}</option>
                                </select>`
                              : ''
                          }
                          ${(() => {
                            const matchedCountry =
                              seat.sideIndex < 0
                                ? null
                                : countries.find((c) => c.index === seat.sideIndex) || null;
                            const seatFlagCode = resolveSkirmishCountryFlag(matchedCountry);
                            const seatFlagHtml = renderFlagSvg(seatFlagCode, {
                              width: 18,
                              height: 12,
                            });
                            return `<span class="inline-flex items-center gap-1.5 shrink-0">
                              <span data-sk-country-flag="${safeSkSeatId}" class="inline-flex items-center justify-center w-[18px] shrink-0">${seatFlagHtml}</span>
                              <select data-sk-country="${safeSkSeatId}" class="inline-select h-6 pl-2 text-[13px] w-24 xl:w-28 cursor-pointer">
                                <option value="-1" data-flag="random" ${!matchedCountry ? 'selected' : ''}>${esc(tr().countries.Random || 'Random')}</option>
                                ${countries
                                  .map((c) => {
                                    const fl = resolveSkirmishCountryFlag(c);
                                    return `<option value="${c.index}"${fl ? ` data-flag="${fl}"` : ''} ${seat.sideIndex === c.index ? 'selected' : ''}>${esc(localizeCountryLabel(c.label, c.name))}</option>`;
                                  })
                                  .join('')}
                              </select>
                            </span>`;
                          })()}
                          <button type="button" data-sk-color-btn="${safeSkSeatId}" class="color-dot shrink-0 cursor-pointer" style="background:${colObj.hex};" title="${esc(getColorLabel(colObj))}"></button>
                          ${
                            effectiveTeamCount > 0
                              ? seat.isAi
                                ? `<select data-sk-team="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs font-mono w-10 cursor-pointer text-[#8ab4de]" title="${esc(eu.teamLabel(Math.max(0, seat.team)))}">
                                    <option value="-1" ${seat.team < 0 ? 'selected' : ''}>—</option>
                                    ${teamRange.map((tm) => `<option value="${tm}" ${seat.team === tm ? 'selected' : ''}>${String.fromCharCode(65 + tm)}</option>`).join('')}
                                  </select>`
                                : `<span class="w-10 shrink-0"></span>`
                              : ''
                          }
                          <select data-sk-start="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs font-mono w-14 cursor-pointer text-[#a8ccee]">
                            <option value="0" ${seat.start === 0 ? 'selected' : ''}>${esc(rTr.autoStart)}</option>
                            ${spawnNumbers.map((sp) => `<option value="${sp}" ${seat.start === sp ? 'selected' : ''}>#${sp}</option>`).join('')}
                          </select>
                          ${seat.isAi ? `<button data-sk-rm="${safeSkSeatId}" class="opacity-0 group-hover:opacity-80 hover:!opacity-100 text-[#7aa0ca] hover:text-[#ff6b6b] w-4 text-center cursor-pointer text-xs transition-opacity" title="${esc(L('Remove AI', '移除 AI', 'KI entfernen', 'ลบ AI', 'Xóa AI'))}">✕</button>` : `<span class="w-4"></span>`}
                        </div>
                      </div>
                    `;
                    })
                    .join('')}
                </div>
              </section>
            `;
            })
            .join('')}
        </div>
      </div>

      <!-- RIGHT COLUMN: BIG HD MAP PREVIEW + CLEAN MATCH OPTIONS (mirrors Active Room) -->
      <div class="lg:col-span-5 floating-glass rounded-[5px] flex flex-col min-h-0 overflow-hidden">
        <div class="flex-1 min-h-0 overflow-y-auto p-3.5 flex flex-col gap-3">
          <div class="space-y-1.5 shrink-0">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0 flex items-baseline gap-2">
                <div class="text-sm font-bold text-white truncate" title="${esc(mapTitle)}">${esc(mapTitle)}</div>
                <span class="text-[11px] font-mono text-[#7ca4cc] shrink-0">${selectedMap ? `${selectedMap.maxPlayers}P · ${esc(tr().theaters[selectedMap.theater] || selectedMap.theater)}` : ''}</span>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <button id="sk-gen-map-btn" type="button" class="ghost-action h-7 px-2 text-xs font-medium text-[#8ab6e2] hover:text-white whitespace-nowrap cursor-pointer" title="${esc(eu.generateMapBtn)}">${esc(L('Random', '随机图', 'Zufall', 'สุ่มแผนที่', 'Ngẫu nhiên'))}</button>
                <span class="text-[#3f648d] text-xs">·</span>
                <button id="sk-change-map" type="button" class="ghost-action h-7 px-2 text-xs font-semibold text-[#8bc6ff] hover:text-white whitespace-nowrap cursor-pointer">${esc(rTr.changeMap)}</button>
              </div>
            </div>

          ${(() => {
            if (sk.mapPath) ensureHdPreview(sk.mapPath);
            const hd = hdForMap;
            const cardThumb = sk.mapPath ? state.mapCardPreviews[sk.mapPath] : null;
            const isLoading = Boolean(sk.mapPath && state.hdPreviewLoading.has(sk.mapPath));
            const fallbackArt = cardThumb?.dataUrl || (isTauriRuntime() && sk.mapPath ? null : theaterFallbackArt(selectedMap?.theater));
            const animateSkFade = Boolean(hd && hd.dataUrl !== lastSkirmishMapImgSrc);
            if (hd) lastSkirmishMapImgSrc = hd.dataUrl;
            else lastSkirmishMapImgSrc = '';
            return `
            <div class="map-art-frame group/map relative aspect-[16/10] max-h-[clamp(150px,26vh,310px)] w-full flex items-center justify-center [container-type:size]">
              ${
                hd
                  ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                      <img src="${hd.dataUrl}" alt="${esc(mapTitle)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animateSkFade ? 'map-fade' : ''}" />
                      ${
                        hd.markers.length > 0
                          ? hd.markers
                              .map((sp) => {
                                const occ = skSeatStarts[sp.n];
                                return renderRa2SpawnPinHtml({
                                  n: sp.n,
                                  x: sp.x,
                                  y: sp.y,
                                  attr: `data-sk-pick-start="${sp.n}"`,
                                  title: occ ? `#${sp.n} · ${occ.name}` : `#${sp.n}`,
                                  occ: occ ? { hex: occ.hex, isSelf: occ.isHuman, name: occ.name } : null,
                                });
                              })
                              .join('')
                          : ''
                      }
                      ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                    </div>`
                  : fallbackArt
                    ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                        <img src="${fallbackArt}" alt="${esc(mapTitle)}" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${isLoading ? 'opacity-65' : 'opacity-90'}" />
                        ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                      </div>`
                    : `<div class="relative w-full h-full rounded-[4px] overflow-hidden bg-[#02050a] border border-[#52a0f2]/20 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                        ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                      </div>`
              }
              ${
                isLoading
                  ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(eu.renderingHdPreview)}</span></div>`
                  : ''
              }
            </div>`;
          })()}
        </div>

        <div class="recessed-panel rounded-[2px] p-3 space-y-2.5 text-xs">
          <div class="flex items-center justify-between gap-2 border-b border-[#52a0f2]/25 pb-1.5">
            <span class="font-bold uppercase tracking-wider text-[#c4e0fc]">${esc(rTr.matchOptions)}</span>
            <select id="sk-mode-sel" class="inline-select h-6 pl-1.5 text-xs font-semibold text-[#8bc6ff] cursor-pointer" title="${esc(eu.gameModeLabel)}">
              ${modes
                .map(
                  (m) =>
                    `<option value="${m.id}" ${sk.gameMode === m.id ? 'selected' : ''}>${esc(tr().gameModes[m.id] || `Mode ${m.id}`)}</option>`
                )
                .join('')}
            </select>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 pb-2 border-b border-[#52a0f2]/15">
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(rTr.credits)}</span>
              <select id="sk-credits" class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0">
                ${[5000, 10000, 15000, 20000, 30000, 50000, 100000].map((v) => `<option value="${v}" ${sk.credits === v ? 'selected' : ''}>\$${v.toLocaleString()}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(rTr.gameSpeed)}</span>
              <select id="sk-speed" class="inline-select h-6 pl-1.5 text-xs text-white cursor-pointer shrink-0">
                ${[
                  [8, '90 FPS (VERA)'],
                  [0, L('60 FPS (Fast)', '60 FPS（快速）', '60 FPS (Schnell)', '60 FPS (เร็ว)', '60 FPS (Nhanh)')],
                  [1, '45 FPS'],
                  [2, '30 FPS'],
                  [3, '20 FPS'],
                  [4, '15 FPS'],
                  [5, '12 FPS'],
                  [6, '10 FPS'],
                ]
                  .map(([v, lbl]) => `<option value="${v}" ${sk.gameSpeed === v ? 'selected' : ''}>${esc(String(lbl))}</option>`)
                  .join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(eu.unitsLabel)}</span>
              <select id="sk-units" class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0">
                ${[0, 5, 10, 15, 25].map((v) => `<option value="${v}" ${sk.unitCount === v ? 'selected' : ''}>${v}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(eu.techLabel)}</span>
              <select id="sk-tech" class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0">
                ${[10, 9, 8, 7, 6, 5, 4, 3, 2, 1].map((v) => `<option value="${v}" ${sk.techLevel === v ? 'selected' : ''}>TL ${v}</option>`).join('')}
              </select>
            </label>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1 pt-0.5">
            ${renderSkSwitch('sk-opt-short', rTr.optShortGame, sk.shortGame)}
            ${renderSkSwitch('sk-opt-sw', rTr.optSuperweapons, sk.superweapons)}
            ${renderSkSwitch('sk-opt-mcv', rTr.optMcvRepacks, sk.mcvRepacks)}
            ${renderSkSwitch('sk-opt-crates', eu.optCrates, sk.crates)}
            ${renderSkSwitch('sk-opt-bases', eu.optBases, sk.bases)}
            ${renderSkSwitch('sk-opt-bridges', eu.optBridgeDestroy, sk.bridgeDestroy)}
            ${renderSkSwitch('sk-opt-build-ally', eu.optBuildOffAlly, sk.buildOffAlly)}
            ${renderSkSwitch('sk-opt-fog', eu.optFogOfWar, sk.fogOfWar)}
            ${renderSkSwitch('sk-opt-multi-eng', eu.optMultiEngineer, sk.multiEngineer)}
            ${renderSkSwitch('sk-opt-harv-truce', eu.optHarvesterTruce, sk.harvesterTruce)}
            ${renderSkSwitch('sk-opt-allies', eu.optAlliesAllowed, sk.alliesAllowed)}
          </div>
        </div>
        </div>

        <div class="shrink-0 px-3.5 py-3 border-t border-[#52a0f2]/20 bg-[#040b18]/55">
          <button id="skirmish-spawn-btn" ${busy || !sk.mapPath || skAiCount === 0 ? 'disabled' : ''} class="btn-amber w-full h-10 px-6 rounded-[4px] text-sm font-bold uppercase tracking-wider cursor-pointer ${busy || !sk.mapPath || skAiCount === 0 ? 'opacity-50 cursor-not-allowed' : ''}">
            ${esc(t.launchSkirmishBtn)}
          </button>
        </div>
      </div>
    </div>
  `
  );

  wirePreflightBanner(stage, getPreflightBannerHandlers());
  document.getElementById('sk-expand-hd')?.addEventListener('click', () => {
    openLocalMapLightbox(selectedMap || null, sk.mapPath, state.hdPreviews[sk.mapPath] || null);
  });
  document.getElementById('sk-change-map')?.addEventListener('click', () => openSkirmishMapPickerModal());
  document.getElementById('sk-gen-map-btn')!.onclick = () => openRandomMapModal();
  document.getElementById('sk-mode-sel')!.onchange = (e) => {
    sk.gameMode = Number((e.target as HTMLSelectElement).value);
    if (sk.gameMode === 2) {
      sk.teamsCount = 0;
      sk.seats.forEach((s) => {
        s.team = -1;
      });
    } else if (sk.teamsCount === 0 && sk.seats.every((s) => s.team < 0)) {
      sk.teamsCount = 2;
      sk.seats.forEach((s, idx) => {
        s.team = idx % 2;
      });
    }
    scheduleSkirmishPersist();
    renderAll();
  };
  document.getElementById('sk-teams-sel')?.addEventListener('change', (e) => {
    if (isFfaMode) return;
    const nextCount = Number((e.target as HTMLSelectElement).value);
    sk.teamsCount = nextCount;
    if (nextCount === 0) {
      sk.seats.forEach((s) => {
        s.team = -1;
      });
    } else {
      sk.seats.forEach((s, idx) => {
        if (s.team < 0 || s.team >= nextCount) s.team = idx % nextCount;
      });
    }
    scheduleSkirmishPersist();
    renderAll();
  });
  document.getElementById('sk-balance-btn')?.addEventListener('click', () => {
    if (!isFfaMode) {
      applySkirmishTeamTool('balance', mapWaypoints, maxTeams, hdForMap?.markers ?? []);
      scheduleSkirmishPersist();
    }
  });
  document.getElementById('sk-starts-btn')?.addEventListener('click', () => {
    applySkirmishTeamTool('starts', mapWaypoints, isFfaMode ? 0 : maxTeams, hdForMap?.markers ?? []);
    scheduleSkirmishPersist();
  });
  document.getElementById('sk-colors-btn')?.addEventListener('click', () => {
    applySkirmishTeamTool('colors', mapWaypoints, isFfaMode ? 0 : maxTeams, hdForMap?.markers ?? []);
    scheduleSkirmishPersist();
  });
  document.getElementById('sk-team-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as TeamToolId | '';
    sel.value = '';
    if (val) {
      applySkirmishTeamTool(val, mapWaypoints, isFfaMode ? 0 : maxTeams, hdForMap?.markers ?? []);
      scheduleSkirmishPersist();
    }
  });
  document.getElementById('sk-seat-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as SeatActionId | '';
    sel.value = '';
    if (val) applySkirmishSeatAction(val, maxSeats, mapWaypoints);
  });
  document.getElementById('sk-add-ai')!.onclick = () => {
    let targetTeam = 1;
    if (effectiveTeamCount > 0) {
      let best = 0;
      let bestCnt = Infinity;
      for (let tm = 0; tm < effectiveTeamCount; tm++) {
        const cnt = sk.seats.filter((s) => s.team === tm).length;
        if (cnt < bestCnt) {
          bestCnt = cnt;
          best = tm;
        }
      }
      targetTeam = best;
    } else {
      targetTeam = -1;
    }
    addSkirmishAiToTeam(targetTeam, maxSeats);
  };
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-join-team]').forEach((b) => {
    b.onclick = () => {
      const tm = Number(b.dataset.skJoinTeam);
      if (humanSeat && tm >= 0) {
        humanSeat.team = tm;
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  wireTeamDragAndDrop(stage, 'data-sk-drag-seat', 'data-sk-team-drop', (seatId, targetTeam) => {
    if (isFfaMode || effectiveTeamCount <= 0 || targetTeam < 0 || targetTeam >= effectiveTeamCount) return;
    const seat = sk.seats.find((s) => s.id === seatId);
    if (!seat || seat.team === targetTeam) return;
    seat.team = targetTeam;
    scheduleSkirmishPersist();
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-add-ai-team]').forEach((b) => {
    b.onclick = () => {
      const tm = Number(b.dataset.skAddAiTeam);
      addSkirmishAiToTeam(tm, maxSeats);
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-country]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skCountry);
      if (s) {
        s.sideIndex = Number(el.value);
        const flagWrap = el.parentElement?.querySelector<HTMLElement>('[data-sk-country-flag]');
        if (flagWrap) {
          const nextCountry =
            s.sideIndex < 0 ? null : countries.find((c) => c.index === s.sideIndex) || null;
          const nextFlagCode = resolveSkirmishCountryFlag(nextCountry);
          flagWrap.innerHTML = renderFlagSvg(nextFlagCode, { width: 18, height: 12 });
        }
        scheduleSkirmishPersist();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-color-btn]').forEach((el) => {
    el.onclick = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skColorBtn);
      if (!s) return;
      const curPos = Math.max(0, colors.findIndex((c) => c.index === s.colorIndex));
      const usedByOthers = new Set(sk.seats.filter((x) => x.id !== s.id).map((x) => x.colorIndex));
      let nextCol = colors[(curPos + 1) % colors.length]?.index ?? 0;
      if (sk.seats.length <= 8) {
        for (let step = 1; step <= colors.length; step++) {
          const cand = colors[(curPos + step) % colors.length]?.index ?? 0;
          if (!usedByOthers.has(cand)) {
            nextCol = cand;
            break;
          }
        }
      }
      s.colorIndex = nextCol;
      scheduleSkirmishPersist();
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-team]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skTeam);
      if (s) {
        s.team = Number(el.value);
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-start]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skStart);
      if (s) {
        const nextStart = Number(el.value);
        if (nextStart > 0) {
          sk.seats.forEach((other) => {
            if (other.id !== s.id && other.start === nextStart) other.start = 0;
          });
        }
        s.start = nextStart;
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-pick-start]').forEach((b) => {
    b.onclick = () => {
      const n = Number(b.dataset.skPickStart);
      if (!humanSeat || !n) return;
      if (humanSeat.start === n) {
        humanSeat.start = 0;
      } else {
        sk.seats.forEach((other) => {
          if (other.id !== humanSeat.id && other.start === n) other.start = 0;
        });
        humanSeat.start = n;
      }
      scheduleSkirmishPersist();
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-diff]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skDiff);
      if (s) {
        s.aiDifficulty = Number(el.value);
        scheduleSkirmishPersist();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-rm]').forEach((b) => {
    b.onclick = () => {
      sk.seats = sk.seats.filter((x) => x.id !== b.dataset.skRm);
      deduplicateSkirmishColors();
      scheduleSkirmishPersist();
      renderAll();
    };
  });
  (document.getElementById('sk-credits') as HTMLSelectElement).onchange = (e) => {
    sk.credits = Number((e.target as HTMLSelectElement).value);
    scheduleSkirmishPersist();
  };
  (document.getElementById('sk-speed') as HTMLSelectElement).onchange = (e) => {
    sk.gameSpeed = Number((e.target as HTMLSelectElement).value);
    scheduleSkirmishPersist();
  };
  (document.getElementById('sk-units') as HTMLSelectElement).onchange = (e) => {
    sk.unitCount = Number((e.target as HTMLSelectElement).value);
    scheduleSkirmishPersist();
  };
  (document.getElementById('sk-tech') as HTMLSelectElement).onchange = (e) => {
    sk.techLevel = Number((e.target as HTMLSelectElement).value);
    scheduleSkirmishPersist();
  };
  const wireSkSwitch = (id: string, apply: (val: boolean) => void) => {
    const inp = document.getElementById(id) as HTMLInputElement | null;
    if (!inp) return;
    inp.onchange = () => {
      apply(inp.checked);
      inp.parentElement?.querySelector('.glow-switch')?.classList.toggle('on', inp.checked);
      scheduleSkirmishPersist();
    };
  };
  wireSkSwitch('sk-opt-short', (v) => {
    sk.shortGame = v;
  });
  wireSkSwitch('sk-opt-sw', (v) => {
    sk.superweapons = v;
  });
  wireSkSwitch('sk-opt-mcv', (v) => {
    sk.mcvRepacks = v;
  });
  wireSkSwitch('sk-opt-crates', (v) => {
    sk.crates = v;
  });
  wireSkSwitch('sk-opt-bases', (v) => {
    sk.bases = v;
  });
  wireSkSwitch('sk-opt-bridges', (v) => {
    sk.bridgeDestroy = v;
  });
  wireSkSwitch('sk-opt-build-ally', (v) => {
    sk.buildOffAlly = v;
  });
  wireSkSwitch('sk-opt-fog', (v) => {
    sk.fogOfWar = v;
  });
  wireSkSwitch('sk-opt-multi-eng', (v) => {
    sk.multiEngineer = v;
  });
  wireSkSwitch('sk-opt-harv-truce', (v) => {
    sk.harvesterTruce = v;
  });
  wireSkSwitch('sk-opt-allies', (v) => {
    sk.alliesAllowed = v;
  });
  document.getElementById('skirmish-spawn-btn')!.onclick = () => void triggerRealSkirmishLaunch();
}

// =========================================================================
// Chat & Players Drawers
// =========================================================================

function renderChatHeaderIndicators(): void {
  const t = tr().chat;
  const cLobby = document.getElementById('ctab-lobby');
  if (cLobby) {
    const onlineDot =
      state.online.connected || !isLiveOnline()
        ? `<span class="w-1.5 h-1.5 rounded-full bg-[#36e388] shadow-[0_0_6px_rgba(54,227,136,0.75)] shrink-0"></span>`
        : '';
    const unreadDot = state.chatUnread.lobby
      ? `<span data-chat-unread-dot class="absolute top-1.5 -right-2 w-1.5 h-1.5 rounded-full bg-[#62c2ff] shadow-[0_0_6px_rgba(98,194,255,0.9)] pointer-events-none"></span>`
      : '';
    cLobby.innerHTML = `${onlineDot}<span>${esc(t.lobbyTab)}</span>${unreadDot}`;
  }
  const cRoom = document.getElementById('ctab-room');
  if (cRoom) {
    const unreadDot = state.chatUnread.room
      ? `<span data-chat-unread-dot class="absolute top-1.5 -right-2 w-1.5 h-1.5 rounded-full bg-[#62c2ff] shadow-[0_0_6px_rgba(98,194,255,0.9)] pointer-events-none"></span>`
      : '';
    cRoom.innerHTML = `<span>${esc(t.roomTab)}</span>${unreadDot}`;
  }
  const anyUnread = !state.chatOpen && (state.chatUnread.lobby || state.chatUnread.room);
  document.getElementById('chat-unread-dot')?.classList.toggle('hidden', !anyUnread);
}

function toggleChatDrawer(force?: boolean): void {
  state.chatOpen = typeof force === 'boolean' ? force : !state.chatOpen;
  if (state.chatOpen) {
    state.playersOpen = false;
    state.chatUnread[state.chatChannel] = false;
  }
  document.getElementById('chat-drawer')?.classList.toggle('hidden', !state.chatOpen);
  document.getElementById('players-drawer')?.classList.toggle('hidden', !state.playersOpen);
  document.getElementById('chat-toggle-btn')?.classList.toggle('drawer-toggle-active', state.chatOpen);
  document.getElementById('players-toggle-btn')?.classList.toggle('drawer-toggle-active', state.playersOpen);
  renderChatHeaderIndicators();
  if (state.chatOpen) renderChatDrawer();
}

function togglePlayersDrawer(force?: boolean): void {
  state.playersOpen = typeof force === 'boolean' ? force : !state.playersOpen;
  if (state.playersOpen) state.chatOpen = false;
  document.getElementById('players-drawer')?.classList.toggle('hidden', !state.playersOpen);
  document.getElementById('chat-drawer')?.classList.toggle('hidden', !state.chatOpen);
  document.getElementById('chat-toggle-btn')?.classList.toggle('drawer-toggle-active', state.chatOpen);
  document.getElementById('players-toggle-btn')?.classList.toggle('drawer-toggle-active', state.playersOpen);
  renderChatHeaderIndicators();
  if (state.playersOpen) {
    renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '');
  }
}

function setChatChannel(ch: 'lobby' | 'room'): void {
  state.chatChannel = ch;
  if (state.chatOpen) state.chatUnread[ch] = false;
  if (ch === 'lobby') {
    maybeStartLobbyVisit();
  } else if (state.subTab === 'room') {
    maybeEndLobbyVisit();
  }
  renderChatHeaderIndicators();
  renderChatDrawer();
}

function appendLocalChatNotice(text: string): void {
  const now = new Date();
  const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
  if (isLiveOnline()) {
    const target = state.chatChannel === 'room' ? state.online.room.roomChatLines : state.online.chatLines;
    target.push({ time, from: 'System', text, system: true });
    if (target.length > 200) target.shift();
  } else {
    state.chat[state.chatChannel].push({ time, from: 'System', text, system: true });
  }
  toggleChatDrawer(true);
  renderChatDrawer();
}

function renderChatDrawer(): void {
  const drawer = document.getElementById('chat-drawer');
  if (drawer) {
    drawer.style.height = `${state.chatHeightPx}px`;
  }
  const pref = document.getElementById('chat-channel-prefix');
  if (pref) {
    const raw = state.chatChannel === 'room' ? tr().chat.prefixRoom : tr().chat.prefixLobby;
    const clean = raw.replace(/^\[|\]$/g, '');
    const dotColor =
      state.chatChannel === 'room'
        ? 'bg-[#62c2ff] shadow-[0_0_5px_rgba(98,194,255,0.8)]'
        : state.online.connected || !isLiveOnline()
          ? 'bg-[#36e388] shadow-[0_0_5px_rgba(54,227,136,0.75)]'
          : 'bg-[#6a8eb5]';
    pref.innerHTML = `<span class="w-1.5 h-1.5 rounded-full ${dotColor} shrink-0"></span><span>${esc(clean)}</span>`;
  }
  document.querySelectorAll('.ctab-btn').forEach((b) => {
    const on = b.getAttribute('data-ctab') === state.chatChannel;
    b.classList.toggle('active', on);
  });
  const box = document.getElementById('chat-messages');
  if (!box) return;

  if (isLiveOnline() && state.chatChannel === 'lobby' && !state.online.connected) {
    const ou = tr().onlineUi;
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-3 px-6 py-4 text-xs text-[#9ac2ec]">
        <svg class="w-7 h-7 text-[#529ae6]/55" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="max-w-[280px] leading-relaxed">${esc(ou.chatSignInPrompt)}</div>
        <div class="flex items-center gap-2 pt-0.5">
          <button id="chat-signin-btn" class="btn-amber h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
          <button id="chat-guest-btn" class="btn-cobalt h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>
        </div>
      </div>
    `;
    box.querySelector('#chat-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
    box.querySelector('#chat-guest-btn')?.addEventListener('click', () => {
      void performSignIn({ mode: 'guest', nickname: state.user.name });
    });
    return;
  }

  if (isLiveOnline() && state.chatChannel === 'room' && !state.online.room.inRoom) {
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1.5 px-6 py-4">
        <svg class="w-5 h-5 text-[#529ae6]/40 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="text-xs font-medium text-[#b6d4f2]">${esc(L('Not in a room yet', '当前未加入任何房间', 'Noch in keinem Raum', 'ยังไม่ได้อยู่ในห้อง', 'Chưa ở trong phòng nào'))}</div>
        <div class="text-[11px] text-[#6d91b8] max-w-[250px]">${esc(L('Join or create a room in Multiplayer to chat here.', '前往多人联机加入或创建房间后即可使用房间聊天。', 'Tritt im Mehrspieler-Bereich einem Raum bei oder erstelle einen, um hier zu chatten.', 'เข้าร่วมหรือสร้างห้องในโหมดผู้เล่นหลายคนเพื่อแชทในห้อง', 'Tham gia hoặc tạo phòng trong mục Nhiều người chơi để trò chuyện tại đây.'))}</div>
      </div>
    `;
    return;
  }

  const msgs = isLiveOnline()
    ? state.chatChannel === 'room'
      ? state.online.room.roomChatLines
      : state.online.chatLines
    : state.chat[state.chatChannel] || [];

  if (msgs.length === 0) {
    const channelName = state.chatChannel === 'room' ? tr().chat.roomTab : tr().chat.lobbyTab;
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
        <svg class="w-5 h-5 text-[#529ae6]/38 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="text-xs font-medium text-[#a4c6e8]">${esc(L(`No messages in ${channelName} yet`, `${channelName} 暂无消息`, `Noch keine Nachrichten in ${channelName}`, `ยังไม่มีข้อความใน ${channelName}`, `Chưa có tin nhắn nào trong ${channelName}`))}</div>
        <div class="text-[11px] text-[#668ab2]">${esc(L('Type below to start chatting.', '在下方输入框输入内容即可发送。', 'Schreibe unten eine Nachricht, um den Chat zu starten.', 'พิมพ์ข้อความด้านล่างเพื่อเริ่มสนทนา', 'Nhập bên dưới để bắt đầu trò chuyện.'))}</div>
      </div>
    `;
    return;
  }

  const myNick = (state.online.nickname || state.user.name || '').toLowerCase();
  const blocks: string[] = [];
  let i = 0;
  while (i < msgs.length) {
    const m = msgs[i];
    if (m.system) {
      blocks.push(`
        <div class="px-2.5 py-1.5 rounded-[4px] bg-[#0b1f3b]/50 border-l-2 border-[#52a0f2]/65 text-[12px] text-[#9ec6ee] flex items-baseline justify-between gap-2">
          <span class="min-w-0 break-words">${esc(m.text)}</span>
          <span class="font-mono text-[10px] text-[#5e83ab] shrink-0">${esc(m.time)}</span>
        </div>`);
      i += 1;
      continue;
    }

    // Group consecutive messages from the same player
    const group: ChatMessage[] = [m];
    const senderLower = m.from.toLowerCase();
    let j = i + 1;
    while (j < msgs.length && !msgs[j].system && msgs[j].from.toLowerCase() === senderLower) {
      group.push(msgs[j]);
      j += 1;
    }
    const isMe = senderLower === myNick;
    const senderBadge = resolvePlayerBadgeForDisplay(m.from);
    const linesHtml = group
      .map(
        (item) => `
          <div class="text-[13px] leading-snug text-[#ebf4ff] break-words">${esc(item.text)}</div>
          ${item.translated && state.translateLang !== 'Off' ? `<div class="mt-0.5 pl-2 text-[12px] text-[#96bee6] border-l-2 border-[#54b0ff]/55 break-words">${esc(item.translated)}</div>` : ''}
        `
      )
      .join('<div class="h-1"></div>');

    blocks.push(`
      <div class="px-2 py-1 -mx-2 rounded-[4px] hover:bg-[#52a0f2]/8 transition-colors">
        <div class="flex items-center gap-1.5 mb-0.5">
          ${senderBadge ? renderRankBadgeSvg(senderBadge, 16, { lang: state.lang }) : ''}
          <button data-chat-player="${esc(m.from)}" class="font-semibold text-[12.5px] ${isMe ? 'text-[#5ef0a2]' : 'text-[#7cc8ff]'} hover:underline cursor-pointer shrink-0">${esc(m.from)}</button>
          <span class="font-mono text-[10px] text-[#5679a0] shrink-0">${esc(m.time)}</span>
        </div>
        ${linesHtml}
      </div>`);
    i = j;
  }

  box.innerHTML = blocks.join('');
  box.querySelectorAll<HTMLButtonElement>('[data-chat-player]').forEach((b) => {
    b.onclick = () => {
      const target = b.dataset.chatPlayer!;
      if (myNick && target.toLowerCase() === myNick) {
        setTopSection('multiplayer', 'profile');
      } else {
        openPlayerCard(target);
      }
    };
  });
  box.scrollTop = box.scrollHeight;
}

function renderSocialList(q: string): void {
  const drawer = document.getElementById('players-drawer');
  if (drawer) {
    drawer.style.height = `${state.playersHeightPx}px`;
  }
  const box = document.getElementById('social-list');
  if (!box) return;
  const needle = q.trim().toLowerCase();
  const usersIcon = `<svg class="w-5 h-5 text-[#529ae6]/38 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"></path><circle cx="9" cy="7" r="4"></circle><path d="M23 21v-2a4 4 0 0 0-3-3.87"></path><path d="M16 3.13a4 4 0 0 1 0 7.75"></path></svg>`;

  if (isLiveOnline()) {
    const ou = tr().onlineUi;
    if (!state.online.connected) {
      box.innerHTML = `
        <div class="h-full flex flex-col items-center justify-center text-center gap-3 px-6 py-4 text-xs text-[#9ac2ec]">
          ${usersIcon}
          <div class="max-w-[240px] leading-relaxed">${esc(ou.chatSignInPrompt)}</div>
          <div class="flex items-center gap-2 pt-0.5">
            <button id="social-signin-btn" class="btn-amber h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
            <button id="social-guest-btn" class="btn-cobalt h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>
          </div>
        </div>
      `;
      box.querySelector('#social-signin-btn')?.addEventListener('click', () => openOnlineAuthModal());
      box.querySelector('#social-guest-btn')?.addEventListener('click', () => {
        void performSignIn({ mode: 'guest', nickname: state.user.name });
      });
      return;
    }

    const sorted = [...state.online.members]
      .filter((m) => !needle || m.name.toLowerCase().includes(needle))
      .sort((a, b) => {
        const ab = state.online.buddies.has(a.name) ? 0 : 1;
        const bb = state.online.buddies.has(b.name) ? 0 : 1;
        if (ab !== bb) return ab - bb;
        return a.name.localeCompare(b.name);
      });

    if (sorted.length === 0) {
      box.innerHTML = `
        <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
          ${usersIcon}
          <div class="text-xs font-medium text-[#a4c6e8]">${esc(
            needle
              ? L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp')
              : L('No commanders online right now', '当前频道暂无其他指挥官', 'Derzeit keine Kommandanten online', 'ยังไม่มีผู้บัญชาการออนไลน์ในขณะนี้', 'Hiện chưa có chỉ huy nào trực tuyến')
          )}</div>
          <div class="text-[11px] text-[#668ab2]">${esc(
            needle
              ? L('Try a different search filter.', '尝试输入其他名称关键词。', 'Versuche einen anderen Suchfilter.', 'ลองเปลี่ยนคำค้นหาอื่น', 'Hãy thử từ khóa tìm kiếm khác.')
              : L('Players in VERA20K Online will appear here.', '在线玩家加入频道后将显示在这里。', 'Spieler in VERA20K Online erscheinen hier.', 'ผู้เล่นที่ออนไลน์ใน VERA20K Online จะแสดงที่นี่', 'Người chơi trong VERA20K Online sẽ hiển thị tại đây.')
          )}</div>
        </div>
      `;
      return;
    }

    box.innerHTML = sorted
      .map((m) => {
        const lad = lookupLadderEntry(m.name);
        const isBuddy = state.online.buddies.has(m.name);
        const badge = lad?.badge || null;
        return `
        <div data-social-player="${esc(m.name)}" class="px-2.5 py-1.5 rounded-[4px] hover:bg-[#52a0f2]/10 transition-colors flex items-center justify-between gap-2 text-xs cursor-pointer">
          <div class="flex items-center gap-2 min-w-0">
            <span class="w-1.5 h-1.5 rounded-full shrink-0 bg-[#36e388] shadow-[0_0_5px_rgba(54,227,136,0.7)]"></span>
            ${badge ? rankChevronSvg(badge, 18) : ''}
            <span class="font-medium text-[#eef6ff] truncate">${esc(m.name)}</span>
            ${m.clan_tag ? `<span class="text-[10.5px] font-mono text-[#7cb8ff]">[${esc(m.clan_tag)}]</span>` : ''}
            ${isBuddy ? `<span class="text-[#fbbf24] text-[11px]">★</span>` : ''}
          </div>
          <span class="font-mono text-[11px] shrink-0 ${lad && lad.rank > 0 ? 'text-[#7ec2ff]' : 'text-[#6c92ba]'}">${esc(lad && lad.rank > 0 ? `OS ${lad.os.toFixed(1)}` : tr().online)}</span>
        </div>
      `;
      })
      .join('');
    box.querySelectorAll<HTMLElement>('[data-social-player]').forEach((el) => {
      el.onclick = () => openPlayerCard(el.dataset.socialPlayer!);
    });
    return;
  }

  const filteredDemo = state.onlinePlayers.filter((p) => !needle || p.name.toLowerCase().includes(needle));
  if (filteredDemo.length === 0) {
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
        ${usersIcon}
        <div class="text-xs font-medium text-[#a4c6e8]">${esc(L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp'))}</div>
      </div>
    `;
    return;
  }

  box.innerHTML = filteredDemo
    .map(
      (p) => `
      <div data-social-player="${esc(p.name)}" class="px-2.5 py-1.5 rounded-[4px] hover:bg-[#52a0f2]/10 transition-colors flex items-center justify-between gap-2 text-xs cursor-pointer">
        <div class="flex items-center gap-2 min-w-0">
          <span class="w-1.5 h-1.5 rounded-full shrink-0" style="background:${p.status === 'In Match' ? '#fbbf24' : '#36e388'}; box-shadow:0 0 5px ${p.status === 'In Match' ? 'rgba(251,191,36,0.65)' : 'rgba(54,227,136,0.7)'};"></span>
          ${rankChevronSvg(p.badge, 18)}
          <span class="font-medium text-[#eef6ff] truncate">${esc(p.name)}</span>
          ${p.buddy ? `<span class="text-[#fbbf24] text-[11px]">★</span>` : ''}
        </div>
        <span class="font-mono text-[11px] text-[#7ec2ff] shrink-0">OS ${p.os.toFixed(1)}</span>
      </div>
    `
    )
    .join('');
  box.querySelectorAll<HTMLElement>('[data-social-player]').forEach((el) => {
    el.onclick = () => openPlayerCard(el.dataset.socialPlayer!);
  });
}

// =========================================================================
// Actions & Modals
// =========================================================================

function openJoinPasswordModal(roomName: string): void {
  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-full max-w-sm overflow-hidden">
      <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(L('Room Password Required', '需要房间密码', 'Raumpasswort erforderlich', 'ต้องใช้รหัสผ่านเข้าห้อง', 'Yêu cầu mật khẩu phòng'))}</h2>
        <button id="jp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <form id="jp-form" class="p-5 space-y-3 text-xs">
        <div class="text-[#9ec4ea]">${esc(roomName)}</div>
        <input id="jp-pass" type="password" required placeholder="${esc(L('Enter room password', '输入房间密码', 'Raumpasswort eingeben', 'กรอกรหัสผ่านห้อง', 'Nhập mật khẩu phòng'))}" class="sc-input w-full h-9 px-3 rounded-[2px] text-xs" />
        <div class="flex justify-end gap-2 pt-2">
          <button type="button" id="jp-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.cancel)}</button>
          <button type="submit" class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(tr().openLobbies.joinLobby)}</button>
        </div>
      </form>
    </div>
  `);
  root.querySelector('#jp-close')?.addEventListener('click', closeModal);
  root.querySelector('#jp-cancel')?.addEventListener('click', closeModal);
  root.querySelector('#jp-form')?.addEventListener('submit', async (e) => {
    e.preventDefault();
    const key = (root.querySelector('#jp-pass') as HTMLInputElement).value;
    closeModal();
    try {
      const ev = await joinLobbyRoom(roomName, key);
      applyLobbyEvents(ev);
    } catch (err) {
      showToast(String(err), 'warning');
    }
  });
}

let botTakeoverSeq = 0;
let cancelPendingBotTakeover: (() => void) | null = null;
let initialSnapshotSeq = 0;

function invalidatePendingBotTakeover(): void {
  botTakeoverSeq += 1;
  state.online.botTakeoverPending = false;
  const rollback = cancelPendingBotTakeover;
  cancelPendingBotTakeover = null;
  if (rollback) rollback();
}

async function takeOverBotLobby(): Promise<void> {
  if (!isLiveOnline()) return;
  if (!state.online.connected) {
    openOnlineAuthModal('signin');
    return;
  }
  if (state.online.room.inRoom) {
    openActiveRoom();
    return;
  }
  if (state.online.botTakeoverPending) return;

  const seq = ++botTakeoverSeq;
  const startPlayerId = state.online.playerId;
  const nick = (state.online.nickname || state.user.name || 'Commander').trim() || 'Commander';
  const roomName = `${nick}'s_game`;
  const pickedMode = getStockRoomModeById(1);
  const boundMap = resolveStandingBotLobbyMap();
  const prevChannelId = state.online.room.channelId;
  const prevOnlineRoom = {
    localMapPath: state.online.room.localMapPath,
    officialMapFileName: state.online.room.officialMapFileName,
    localMapProbe: state.online.room.localMapProbe,
    localMapProbeModeId: state.online.room.localMapProbeModeId,
    officialRuleset: state.online.room.officialRuleset,
    roomEdition: state.online.room.roomEdition,
    hostOptions: state.online.room.hostOptions,
    roomProbe: state.online.room.roomProbe,
    randomMapMeta: state.online.room.randomMapMeta,
    stagingDigest: state.online.room.stagingDigest,
    seed: state.online.room.seed,
    isQuickMatch: state.online.room.isQuickMatch,
    tournament: state.online.room.tournament,
  };
  const prevActiveRoom = {
    gameModeId: state.activeRoom.gameModeId,
    modeId: state.activeRoom.modeId,
    mode: state.activeRoom.mode,
    teamsCount: state.activeRoom.teamsCount,
    watching: state.activeRoom.watching,
    allowSpectators: state.activeRoom.allowSpectators,
    ranked: state.activeRoom.ranked,
    queue: [...state.activeRoom.queue],
    spectatorQueue: [...state.activeRoom.spectatorQueue],
    mapId: state.activeRoom.mapId,
  };

  let rolledBack = false;
  const rollbackOptimisticRoom = (): void => {
    if (rolledBack) return;
    rolledBack = true;
    if (state.online.room.channelId === prevChannelId && !state.online.room.inRoom) {
      state.online.room.localMapPath = prevOnlineRoom.localMapPath;
      state.online.room.officialMapFileName = prevOnlineRoom.officialMapFileName;
      state.online.room.localMapProbe = prevOnlineRoom.localMapProbe;
      state.online.room.localMapProbeModeId = prevOnlineRoom.localMapProbeModeId;
      state.online.room.officialRuleset = prevOnlineRoom.officialRuleset;
      state.online.room.roomEdition = prevOnlineRoom.roomEdition;
      state.online.room.hostOptions = prevOnlineRoom.hostOptions;
      state.online.room.roomProbe = prevOnlineRoom.roomProbe;
      state.online.room.randomMapMeta = prevOnlineRoom.randomMapMeta;
      state.online.room.stagingDigest = prevOnlineRoom.stagingDigest;
      state.online.room.seed = prevOnlineRoom.seed;
      state.online.room.isQuickMatch = prevOnlineRoom.isQuickMatch;
      state.online.room.tournament = prevOnlineRoom.tournament;
      state.activeRoom.gameModeId = prevActiveRoom.gameModeId;
      state.activeRoom.modeId = prevActiveRoom.modeId;
      state.activeRoom.mode = prevActiveRoom.mode;
      state.activeRoom.teamsCount = prevActiveRoom.teamsCount;
      state.activeRoom.watching = prevActiveRoom.watching;
      state.activeRoom.allowSpectators = prevActiveRoom.allowSpectators;
      state.activeRoom.ranked = prevActiveRoom.ranked;
      state.activeRoom.queue = prevActiveRoom.queue;
      state.activeRoom.spectatorQueue = prevActiveRoom.spectatorQueue;
      state.activeRoom.mapId = prevActiveRoom.mapId;
    }
  };

  cancelPendingBotTakeover = rollbackOptimisticRoom;
  state.online.botTakeoverPending = true;
  state.activeRoom.gameModeId = pickedMode.id;
  state.activeRoom.modeId = pickedMode.id;
  state.activeRoom.mode = pickedMode.name;
  state.activeRoom.teamsCount = 2;
  state.activeRoom.watching = 'live';
  state.activeRoom.allowSpectators = pickedMode.observers_allowed;
  state.activeRoom.ranked = true;
  state.activeRoom.queue = [];
  state.activeRoom.spectatorQueue = [];
  state.online.room.isQuickMatch = false;
  state.online.room.tournament = 0;
  state.online.room.localMapProbe = null;
  state.online.room.localMapProbeModeId = null;
  state.online.room.officialRuleset = null;
  state.online.room.roomEdition = 'yr';
  state.online.room.hostOptions = null;
  state.online.room.roomProbe = null;
  state.online.room.seed = Math.floor(Math.random() * 0x7fffffff);
  if (boundMap) {
    state.online.room.localMapPath = boundMap.path;
    state.online.room.officialMapFileName = null;
    state.online.room.randomMapMeta = null;
    state.online.room.stagingDigest = '';
    state.activeRoom.mapId = guessFeaturedMapId(boundMap.name);
    ensureHdPreview(boundMap.path, true);
  } else {
    state.online.room.localMapPath = null;
    state.online.room.officialMapFileName = null;
    state.online.room.randomMapMeta = null;
    state.online.room.stagingDigest = '';
    state.activeRoom.mapId = 'heck';
  }
  renderAll();

  try {
    const ev = await createLobbyRoom(roomName, 30, '', true, 0);
    if (seq !== botTakeoverSeq) return;
    if (!state.online.connected || state.online.playerId !== startPlayerId) {
      if (!state.online.connected) rollbackOptimisticRoom();
      return;
    }
    applyLobbyEvents(ev);
    if (!state.online.room.inRoom) {
      rollbackOptimisticRoom();
      return;
    }
    if (state.online.room.isHost && !state.online.room.isQuickMatch) {
      state.online.room.roomChatLines.push({
        time: formatTimeFromEpoch(),
        from: 'System',
        system: true,
        text: L(
          "You took over VeraBOT's lobby — you are now Host.",
          '你已接管 VeraBOT 的开放房间，现在你是房主。',
          'Du hast die Lobby von VeraBOT übernommen — du bist jetzt Host.',
          'คุณรับช่วงห้องจาก VeraBOT แล้ว — ตอนนี้คุณเป็นโฮสต์',
          'Bạn đã tiếp quản phòng của VeraBOT — hiện bạn là chủ phòng.'
        ),
      });
      showToast(
        L(
          "Took over VeraBOT's lobby — you are now Host",
          '已接管 VeraBOT 房间，你现在是房主',
          'Lobby von VeraBOT übernommen — du bist jetzt Host',
          'รับช่วงห้องจาก VeraBOT แล้ว — คุณเป็นโฮสต์แล้ว',
          'Đã tiếp quản phòng VeraBOT — bạn là chủ phòng'
        ),
        'success'
      );
    }
  } catch (err) {
    if (seq !== botTakeoverSeq) return;
    rollbackOptimisticRoom();
    if (state.online.connected && state.online.playerId === startPlayerId) {
      showToast(String(err), 'warning');
    }
  } finally {
    if (seq === botTakeoverSeq) {
      if (cancelPendingBotTakeover === rollbackOptimisticRoom) {
        cancelPendingBotTakeover = null;
      }
      state.online.botTakeoverPending = false;
      renderAll();
    }
  }
}

function triggerLobbyPrimary(id: string): void {
  const r = getDisplayLobbies().find((x) => x.id === id);
  if (!r) return;
  if (r.isBotTakeover) {
    void takeOverBotLobby();
    return;
  }
  if (r.status === 'watch') {
    openWatchLaunchModal(id);
    return;
  }
  if (r.status === 'running') {
    const queueKey = r.roomId || r.id;
    const rName = localizeRoomTitle(r.name, r.nameZh, r.nameDe);
    if (state.queuedRunningIds.has(queueKey) || state.queuedRunningIds.has(r.id)) {
      state.queuedRunningIds.delete(queueKey);
      state.queuedRunningIds.delete(r.id);
      showToast(L(`Removed from queue for ${rName}`, `已取消排队：${rName}`, `Aus Warteschlange für ${rName} entfernt`, `ยกเลิกคิวสำหรับห้อง ${rName} แล้ว`, `Đã rời hàng chờ phòng ${rName}`));
    } else {
      state.queuedRunningIds.add(queueKey);
      showToast(
        L(
          `Queued for ${rName} — auto-joining when reopened`,
          `已预约排队：${rName}`,
          `In Warteschlange für ${rName} — automatischer Beitritt bei Neueröffnung`
        ,
          `เข้าคิวห้อง ${rName} แล้ว — จะเข้าร่วมอัตโนมัติเมื่อห้องเปิดใหม่`,
          `Đã xếp hàng chờ ${rName} — tự động vào khi phòng mở lại`
        ),
        'success'
      );
    }
    renderAll();
    return;
  }
  if (isLiveOnline()) {
    if (!state.online.connected) {
      openOnlineAuthModal('signin');
      return;
    }
    if (state.online.room.inRoom && state.online.room.channelId === r.id) {
      openActiveRoom();
      return;
    }
    if (r.locked) {
      openJoinPasswordModal(r.name);
      return;
    }
    void joinLobbyRoom(r.name, '')
      .then((ev) => applyLobbyEvents(ev))
      .catch((err) => showToast(String(err), 'warning'));
    return;
  }
  if (r.mod && state.user.activeMod !== 'mo336') {
    showToast(L(`Requires ${r.mod}`, `需要模组：${r.mod}`, `Benötigt ${r.mod}`, `ต้องใช้ม็อด ${r.mod}`, `Yêu cầu bản mod ${r.mod}`), 'warning');
    return;
  }
  enterRoom(r, false);
}

function joinAsSpectator(id: string): void {
  const r = getDisplayLobbies().find((x) => x.id === id);
  if (!r || r.status !== 'open' || r.isBotTakeover) return;
  if (isLiveOnline()) {
    if (!state.online.connected) {
      openOnlineAuthModal('signin');
      return;
    }
    if (r.locked) {
      openJoinPasswordModal(r.name);
      return;
    }
    void joinLobbyRoom(r.name, '')
      .then((ev) => {
        applyLobbyEvents(ev);
        void sendGuestChoice(true);
      })
      .catch((err) => showToast(String(err), 'warning'));
    return;
  }
  enterRoom(r, true);
}

function enterRoom(r: RoomSummary, asSpec: boolean): void {
  leaveQuickMatchQueueIfActive(true);
  if (!state.activeRoom.joined || state.activeRoom.id !== r.id) {
    const map = MAPS[r.mapId] || MAPS.heck;
    const seats: RoomSeat[] = [
      {
        id: 'h1',
        name: r.host,
        isHost: r.host === state.user.name,
        isMe: r.host === state.user.name,
        isAi: false,
        os: 32.4,
        badge: 'Brigadier',
        team: 0,
        country: 'Korea',
        colorIdx: 2,
        start: 1,
        ready: true,
      },
    ];
    if (r.host !== state.user.name && !asSpec) {
      seats.push({
        id: 'me',
        name: state.user.name,
        isHost: false,
        isMe: true,
        isAi: false,
        os: state.user.os,
        badge: state.user.badge,
        team: 1,
        country: 'America',
        colorIdx: 1,
        start: Math.min(2, map.spawns.length),
        ready: true,
      });
    }
    const resolvedMode = getStockRoomModeByName(r.mode);
    state.activeRoom = {
      joined: true,
      id: r.id,
      name: r.name,
      nameZh: r.nameZh,
      nameDe: r.nameDe ?? r.name,
      mode: resolvedMode.name,
      gameModeId: resolvedMode.id,
      modeId: resolvedMode.id,
      mapId: r.mapId,
      teamsCount: r.format === 'FFA' || resolvedMode.class === 'FreeForAll' || resolvedMode.class === 'Cooperative' ? 0 : 2,
      maxUsers: resolvedMode.setup_player_limit ? Math.min(r.maxUsers, resolvedMode.setup_player_limit) : r.maxUsers,
      closedSeats: 0,
      allowSpectators: resolvedMode.observers_allowed,
      optionsTab: 'options',
      ranked: r.ranked,
      watching: r.watching || 'live',
      revision: 1,
      options: {
        ...state.activeRoom.options,
        bans: { ...state.activeRoom.options.bans },
      },
      seats,
      spectators: asSpec ? [{ id: 'me-s', name: state.user.name, os: state.user.os, isMe: true }] : [],
      queue: [],
      spectatorQueue: [],
    };
  }
  state.topSection = 'multiplayer';
  state.subTab = 'room';
  state.chatChannel = 'room';
  renderAll();
}

function leaveActiveRoom(): void {
  const wasLiveRoom = isTauriRuntime() && state.online.connected && state.online.room.inRoom;
  clearLiveRoomState();
  renderAll();
  if (wasLiveRoom) {
    void leaveLobbyRoom()
      .then((ev) => applyLobbyEvents(ev))
      .catch(() => {});
  }
}

function balanceTeamsByOs(): void {
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom) {
    if (!state.online.room.isHost) return;
    void sendLobbyChat('/balance', [], false, false)
      .then((ev) => applyLobbyEvents(ev))
      .catch((err) => showToast(String(err), 'warning'));
    return;
  }
  const r = state.activeRoom;
  if (r.seats.length < 2) return;
  const count = Math.min(r.seats.length, r.teamsCount > 0 ? r.teamsCount : 2);
  if (r.teamsCount === 0) {
    r.teamsCount = count;
    if (r.mode === 'FFA' || r.gameModeId === 2 || r.modeId === 2) {
      r.gameModeId = 1;
      r.modeId = 1;
      r.mode = 'Battle';
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
    }
  }
  const ratings = r.seats.map((s) => s.os ?? 16.67);
  const current = r.seats.map((s) => (s.team >= 0 && s.team < count ? s.team : null));
  const split = balanceTeams(ratings, current, count);
  r.seats.forEach((s, i) => {
    s.team = split[i] ?? 0;
  });
  r.revision++;
  const odds = computeRoomOdds();
  renderAll();
  showToast(odds.label, 'success');
}

function applyTeamStarts(): void {
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
    return;
  }
  const r = state.activeRoom;
  const mode = getActiveRoomMode();
  const spawns = getActiveRoomSpawns();
  const teams = r.seats.map((s) => (r.teamsCount > 0 ? s.team : -1));
  const assigned =
    r.teamsCount >= 2 && mode.shared_start_positions
      ? computeSharedTeamStarts(spawns, teams)
      : computeStartsByTeam(spawns, teams);
  r.seats.forEach((s, i) => {
    s.start = assigned[i] ?? 0;
  });
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function applyTeamColors(): void {
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) {
    return;
  }
  const r = state.activeRoom;
  const seatViews: TeamSeatView[] = r.seats.map((s) => ({
    isAi: s.isAi,
    team: r.teamsCount > 0 ? s.team : -1,
  }));
  const active = teamsInUse(seatViews);
  if (active.length < 2) return;
  const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
  const teamSlots = r.seats.map((s) => (r.teamsCount > 0 ? active.indexOf(s.team) : -1));
  const assigned = computeColorsByTeam(palette, teamSlots, active.length);
  r.seats.forEach((s, i) => {
    const col = assigned[i];
    if (col !== null) s.colorIdx = col;
  });
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function pickLeastFilledRoomTeam(): number {
  const r = state.activeRoom;
  if (r.teamsCount <= 0) return 0;
  let bestTeam = 0;
  let bestCount = Infinity;
  for (let tm = 0; tm < r.teamsCount; tm++) {
    const cnt = r.seats.filter((s) => s.team === tm).length;
    if (cnt < bestCount) {
      bestCount = cnt;
      bestTeam = tm;
    }
  }
  return bestTeam;
}

function promoteRoomQueue(): boolean {
  const r = state.activeRoom;
  // Sync any names pushed directly to spectatorQueue into r.queue
  for (const name of r.spectatorQueue) {
    if (!r.queue.some((q) => q.name.toLowerCase() === name.toLowerCase())) {
      r.queue.push({
        id: `q-${name}`,
        name,
        os: state.online.ladderMap[name]?.os ?? 16.67,
        isMe: name.toLowerCase() === (state.online.nickname || state.user.name).toLowerCase(),
      });
    }
  }
  let promoted = false;
  while (r.queue.length > 0) {
    const openSlots = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
    if (openSlots <= 0) break;
    const next = r.queue.shift()!;
    r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== next.name.toLowerCase());
    if (r.seats.some((s) => s.name.toLowerCase() === next.name.toLowerCase())) continue;
    r.spectators = r.spectators.filter((sp) => sp.name.toLowerCase() !== next.name.toLowerCase());
    const lad = lookupLadderEntry(next.name);
    r.seats.push({
      id: `human-${next.name}`,
      name: next.name,
      isHost: state.online.room.inRoom && next.name.toLowerCase() === state.online.room.hostName.toLowerCase(),
      isMe: next.isMe || next.name.toLowerCase() === (state.online.nickname || state.user.name).toLowerCase(),
      isAi: false,
      os: lad?.os ?? next.os,
      badge: lad?.badge || '',
      team: pickLeastFilledRoomTeam(),
      country: 'Random',
      colorIdx: pickFreeColorIndex(
        r.seats.map((s) => s.colorIdx),
        getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
        r.seats.length + 1
      ),
      start: 0,
      ready: true,
    });
    r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
    promoted = true;
  }
  r.spectatorQueue = r.queue.map((q) => q.name);
  return promoted;
}

function toggleRoomJoinQueue(): void {
  const r = state.activeRoom;
  const myNick = state.online.nickname || state.user.name;
  const myLower = myNick.toLowerCase();
  const wasQueued =
    r.queue.some((q) => q.isMe || q.name.toLowerCase() === myLower) ||
    r.spectatorQueue.some((n) => n.toLowerCase() === myLower);
  if (wasQueued) {
    r.queue = r.queue.filter((q) => !q.isMe && q.name.toLowerCase() !== myLower);
    r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== myLower);
  } else {
    if (!r.spectators.some((sp) => sp.isMe || sp.name.toLowerCase() === myLower)) {
      r.spectators.push({ id: 'me-s', name: myNick, os: state.user.os, isMe: true });
    }
    r.queue.push({ id: `q-${myNick}`, name: myNick, os: state.user.os, isMe: true });
    r.spectatorQueue = r.queue.map((q) => q.name);
  }
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom) {
    if (state.online.room.isHost) void publishHostOptions(false);
    else void sendGuestChoice(wasQueued);
  }
}

function giveSeatToSpectator(specId: string): void {
  const r = state.activeRoom;
  if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
  const openSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
  if (openSeats <= 0) return;
  const spec = r.spectators.find((sp) => sp.id === specId);
  if (!spec) return;
  r.spectators = r.spectators.filter((sp) => sp.id !== specId);
  r.queue = r.queue.filter((q) => q.name.toLowerCase() !== spec.name.toLowerCase());
  r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== spec.name.toLowerCase());
  const lad = lookupLadderEntry(spec.name);
  r.seats.push({
    id: `human-${spec.name}`,
    name: spec.name,
    isHost: spec.isMe && (!state.online.room.inRoom || state.online.room.isHost),
    isMe: spec.isMe,
    isAi: false,
    os: lad?.os ?? spec.os,
    badge: lad?.badge || '',
    team: pickLeastFilledRoomTeam(),
    country: 'Random',
    colorIdx: pickFreeColorIndex(
      r.seats.map((s) => s.colorIdx),
      getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
      r.seats.length + 1
    ),
    start: 0,
    ready: true,
  });
  r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function joinTeam(idx: number): void {
  const r = state.activeRoom;
  const me = r.seats.find((s) => s.isMe);
  if (me) me.team = idx;
  else {
    const openSeats = Math.max(0, r.maxUsers - r.seats.length - Math.max(0, r.closedSeats));
    if (openSeats <= 0) {
      showToast(
        L(
          'No open seats available — you can join the seat queue.',
          '房间当前没有开放的空席位，可点击排队等位',
          'Keine freien Plätze verfügbar — du kannst dich in die Platz-Warteschlange einreihen.'
        ,
          'ไม่มีที่นั่งว่างในขณะนี้ — คุณสามารถเข้าคิวรอที่นั่งได้',
          'Không còn ghế trống — bạn có thể xếp hàng chờ ghế.'
        ),
        'warning'
      );
      return;
    }
    const myNick = state.online.nickname || state.user.name;
    r.spectators = r.spectators.filter((sp) => !sp.isMe && sp.name.toLowerCase() !== myNick.toLowerCase());
    r.queue = r.queue.filter((q) => !q.isMe && q.name.toLowerCase() !== myNick.toLowerCase());
    r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== myNick.toLowerCase());
    r.seats.push({
      id: 'me',
      name: myNick,
      isHost: !state.online.room.inRoom || state.online.room.isHost,
      isMe: true,
      isAi: false,
      os: state.user.os,
      badge: state.user.badge,
      team: idx,
      country: isCountryBannedInRoom('America') ? 'Random' : 'America',
      colorIdx: pickFreeColorIndex(
        r.seats.map((s) => s.colorIdx),
        getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex })),
        2
      ),
      start: 0,
      ready: true,
    });
    r.closedSeats = Math.min(r.closedSeats, Math.max(0, r.maxUsers - r.seats.length));
  }
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom) {
    if (state.online.room.isHost) void publishHostOptions(false);
    else void sendGuestChoice(false);
  }
}

function moveMeToSpectators(): void {
  const r = state.activeRoom;
  const myNick = state.online.nickname || state.user.name;
  r.seats = r.seats.filter((s) => !s.isMe);
  if (!r.spectators.some((sp) => sp.isMe)) {
    r.spectators.push({
      id: 'me-s',
      name: myNick,
      os: state.user.os,
      isMe: true,
    });
  }
  promoteRoomQueue();
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom) {
    if (state.online.room.isHost) void publishHostOptions(false);
    else void sendGuestChoice(true);
  }
}

function moveSeatToSpectators(seatId: string): void {
  const r = state.activeRoom;
  if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
  const s = r.seats.find((x) => x.id === seatId);
  if (!s || s.isAi) return;
  r.seats = r.seats.filter((x) => x.id !== seatId);
  if (!r.spectators.some((sp) => sp.name.toLowerCase() === s.name.toLowerCase())) {
    r.spectators.push({ id: `spec-${s.name}`, name: s.name, os: s.os ?? 18, isMe: s.isMe });
  }
  promoteRoomQueue();
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function kickSeatFromRoom(seatId: string, keepOut: boolean): void {
  const r = state.activeRoom;
  const s = r.seats.find((x) => x.id === seatId);
  if (!s) return;
  if (isTauriRuntime() && state.online.room.inRoom) {
    if (!state.online.room.isHost) return;
    if (!s.isAi) {
      void sendLobbyCommand('kick', { name: s.name, keep_out: keepOut })
        .then((ev) => applyLobbyEvents(ev))
        .catch((err) => showToast(String(err), 'warning'));
      return;
    }
  }
  r.seats = r.seats.filter((x) => x.id !== seatId);
  r.spectators = r.spectators.filter((sp) => sp.name.toLowerCase() !== s.name.toLowerCase());
  r.queue = r.queue.filter((q) => q.name.toLowerCase() !== s.name.toLowerCase());
  r.spectatorQueue = r.spectatorQueue.filter((n) => n.toLowerCase() !== s.name.toLowerCase());
  promoteRoomQueue();
  r.revision++;
  renderAll();
  if (!s.isAi) {
    showToast(
      keepOut
        ? L(
            `Kicked & banned ${s.name} for 5 minutes`,
            `已将 ${s.name} 踢出房间并封禁 5 分钟`,
            `${s.name} gekickt und für 5 Minuten gesperrt`
          ,
            `เตะและแบน ${s.name} เป็นเวลา 5 นาทีแล้ว`,
            `Đã đuổi & cấm ${s.name} trong 5 phút`
          )
        : L(
            `Kicked ${s.name} from the room`,
            `已将 ${s.name} 踢出房间`,
            `${s.name} aus dem Raum entfernt`
          ,
            `เตะ ${s.name} ออกจากห้องแล้ว`,
            `Đã đuổi ${s.name} khỏi phòng`
          ),
      keepOut ? 'warning' : 'info'
    );
  }
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function addAiToTeam(idx: number): void {
  const r = state.activeRoom;
  if (isTauriRuntime() && state.online.connected && state.online.room.inRoom && !state.online.room.isHost) return;
  const modeDef = resolveOnlineGameMode(getActiveRoomMode().id, state.engine.liveProbeJson);
  if (!modeDef.allowsAi) return;
  if (r.seats.length + Math.max(0, r.closedSeats) >= r.maxUsers) return;
  const n = nextAiNumber(r.seats.map((s) => s.name));
  const palette: ColorEntry[] = getRoomColorPalette().map((c) => ({ index: c.index, hex: c.hex }));
  const colorIdx = pickFreeColorIndex(
    r.seats.map((s) => s.colorIdx),
    palette,
    r.seats.length + 2
  );
  r.seats.push({
    id: `ai-${Date.now()}-${n}`,
    name: `VERA AI (#${n})`,
    isHost: false,
    isMe: false,
    isAi: true,
    os: 20,
    badge: 'AI',
    team: idx,
    country: 'Random',
    colorIdx,
    start: 0,
    ready: true,
    aiDifficulty: 1,
  });
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(false);
  }
}

function pickMyStart(n: number): void {
  const r = state.activeRoom;
  const me = r.seats.find((s) => s.isMe);
  if (!me) return;
  const mode = getActiveRoomMode();
  if (me.start === n) {
    me.start = 0;
  } else {
    if (!mode.shared_start_positions) {
      r.seats.forEach((other) => {
        if (other.id !== me.id && other.start === n) other.start = 0;
      });
    } else {
      // Allow sharing with another human (#n+ co-control), while clearing lone AI claim on #n
      const hasOtherHuman = r.seats.some((other) => other.id !== me.id && !other.isAi && other.start === n);
      if (!hasOtherHuman) {
        r.seats.forEach((other) => {
          if (other.id !== me.id && other.isAi && other.start === n) other.start = 0;
        });
      }
    }
    me.start = n;
  }
  r.revision++;
  renderAll();
  if (isTauriRuntime() && state.online.room.inRoom) {
    if (state.online.room.isHost) void publishHostOptions(false);
    else void sendGuestChoice(false);
  }
}

function removeSeat(id: string): void {
  const s = state.activeRoom.seats.find((x) => x.id === id);
  if (!s) return;
  if (s.isAi) {
    if (isTauriRuntime() && state.online.room.inRoom && !state.online.room.isHost) return;
    state.activeRoom.seats = state.activeRoom.seats.filter((x) => x.id !== id);
    promoteRoomQueue();
    state.activeRoom.revision++;
    renderAll();
    if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(false);
    }
    return;
  }
  if (isTauriRuntime() && state.online.room.inRoom) {
    kickSeatFromRoom(id, false);
    return;
  }
  moveSeatToSpectators(id);
}

function useMapInRoom(id: string): void {
  if (!canEditActiveRoomMap()) return;
  state.activeRoom.mapId = id;
  state.activeRoom.revision++;
  state.online.room.randomMapMeta = null;
  state.online.room.stagingDigest = '';
  const matched = findMatchingLocalMapForFeatured(id);
  if (matched) {
    state.online.room.localMapPath = matched.path;
    state.online.room.officialMapFileName = null;
    state.online.room.localMapProbe = null;
    state.online.room.localMapProbeModeId = null;
  }
  closeModal();
  openActiveRoom();
  if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(true);
  }
}

function toggleQuickMatch(): void {
  const qm = state.qm;
  if (isLiveOnline()) {
    if (!state.online.connected) {
      openOnlineAuthModal('signin');
      return;
    }
    if (isQuickMatchQueued()) {
      stopQuickMatchSearchTimer();
      state.online.qm.inQueue = false;
      renderAll();
      void cancelQuickMatchQueue()
        .then((ev) => applyLobbyEvents(ev))
        .catch(() => {});
      return;
    }
    if (state.user.activeMod) {
      showToast(
        L(
          'Quick Match plays the original game. Select Original YR (No Mod) in Mods first, then try again.',
          '快速匹配仅使用原版游戏。请先在“模组”中选择原版尤里的复仇（无模组），然后重试。',
          'Schnellspiel spielt das Originalspiel. Wähle zuerst Original-YR (Kein Mod) unter Mods und versuche es erneut.',
          'จับคู่ด่วนใช้เกมต้นฉบับเท่านั้น กรุณาเลือก YR ต้นฉบับ (ไม่มีม็อด) ในหน้าม็อดก่อนแล้วลองอีกครั้ง',
          'Đấu Nhanh chỉ chơi bản gốc. Hãy chọn YR Gốc (Không Mod) trong mục Mod trước rồi thử lại.'
        ),
        'warning'
      );
      return;
    }
    stopQuickMatchSearchTimer();
    const startSeq = ++qmQueueStartSeq;
    qm.elapsed = 0;
    state.online.qm.statusLines = [
      L(
        'Joining Quick Match channel (Lob_40_0)…',
        '正在加入快速匹配频道 (Lob_40_0)…',
        'Trete Schnellspiel-Kanal bei (Lob_40_0)…'
      ,
        'กำลังเข้าสู่แชนเนลจับคู่ด่วน (Lob_40_0)…',
        'Đang vào kênh Đấu Nhanh (Lob_40_0)…'
      ),
    ];
    ensureQuickMatchSearchTimerStarted();
    renderAll();
    const cou = countryLabelToIndex(qm.country);
    const col = qm.colorIdx;
    const enterQueue = (): void => {
      if (startSeq !== qmQueueStartSeq || !state.qm.searching) return;
      if (state.user.activeMod) {
        stopQuickMatchSearchTimer();
        state.online.qm.inQueue = false;
        renderAll();
        return;
      }
      void startQuickMatchQueue(cou, col)
        .then((ev) => {
          if (startSeq !== qmQueueStartSeq) return;
          applyLobbyEvents(ev);
        })
        .catch((err) => {
          if (startSeq !== qmQueueStartSeq) return;
          stopQuickMatchSearchTimer();
          state.online.qm.inQueue = false;
          showToast(String(err), 'warning');
          renderAll();
        });
    };
    if (isTauriRuntime() && state.engine.veraBin && !state.engine.liveProbeJson) {
      void ensureQuickMatchProbeReady().finally(enterQueue);
    } else {
      enterQueue();
    }
    return;
  }

  if (qm.searching) {
    stopQuickMatchSearchTimer();
  } else {
    stopQuickMatchSearchTimer();
    qm.elapsed = 0;
    ensureQuickMatchSearchTimerStarted();
  }
  renderAll();
}

// =========================================================================
// Modals
// =========================================================================

let modalGeneration = 0;
let activeModalRefresh: (() => void) | null = null;
let activeModalCleanup: (() => void) | null = null;

function refreshActiveModal(): void {
  activeModalRefresh?.();
}

function createModalSession(): {
  open: (html: string, onRefresh?: () => void) => HTMLElement;
  isActive: () => boolean;
} {
  let ownedGen = -1;
  return {
    open: (html: string, onRefresh?: () => void) => {
      const root = openModal(html);
      ownedGen = modalGeneration;
      activeModalRefresh = onRefresh ?? null;
      return root;
    },
    isActive: () => {
      const root = document.getElementById('modal-root');
      return ownedGen === modalGeneration && Boolean(root && !root.classList.contains('hidden'));
    },
  };
}

function openModal(html: string): HTMLElement {
  closeLangMenu();
  if (creditsRollController.isOpen()) {
    closeCreditsRoll();
  }
  activeModalCleanup?.();
  activeModalCleanup = null;
  modalGeneration += 1;
  activeModalRefresh = null;
  const root = document.getElementById('modal-root')!;
  root.innerHTML = html;
  root.classList.remove('hidden');
  root.onclick = (e) => {
    if (e.target === root) closeModal();
  };
  return root;
}

function closeModal(): void {
  closeLangMenu();
  closeCustomSelectMenu();
  activeModalCleanup?.();
  activeModalCleanup = null;
  modalGeneration += 1;
  activeModalRefresh = null;
  const root = document.getElementById('modal-root');
  if (!root) return;
  root.classList.add('hidden');
  root.innerHTML = '';
  if (pendingStageRenderAfterModal) {
    pendingStageRenderAfterModal = false;
    renderAll();
  }
}

function openMapLightbox(mapId: string, interactive = false): void {
  const m = MAPS[mapId] || MAPS.heck;
  const mt = mapText(m.id);
  const prev = interactive ? getActiveRoomMapPreview(m) : getFeaturedMapPreview(m, true);
  const localEntry: LocalMapEntry | null =
    interactive && 'localEntry' in prev ? (prev.localEntry as LocalMapEntry | null) : null;
  const displayTitle = localEntry ? localEntry.name : mt.name;
  const displayCap = localEntry ? localEntry.maxPlayers : m.capacity;
  const displayTheater = localEntry ? localEntry.theater : m.theater;
  const seatStarts: Record<number, RoomSeat[]> = {};
  if (interactive) {
    state.activeRoom.seats.forEach((s) => {
      if (s.start > 0) {
        if (!seatStarts[s.start]) seatStarts[s.start] = [];
        seatStarts[s.start].push(s);
      }
    });
  }
  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
      <div class="relative bg-[#030812] flex items-center justify-center max-h-[88vh]">
        <div class="relative inline-flex max-w-full items-center justify-center">
          <img src="${prev.src}" alt="${esc(displayTitle)}" class="block max-w-full max-h-[82vh] w-auto h-auto ${prev.isLoading ? 'opacity-65' : ''}" />
          ${prev.spawns
            .map((sp) => {
              const occs = seatStarts[sp.n] || [];
              const primary = occs[0];
              const pinLabel = occs.length >= 2 ? `${sp.n}+` : String(sp.n);
              return renderRa2SpawnPinHtml({
                n: sp.n,
                label: pinLabel,
                x: sp.x,
                y: sp.y,
                attr: interactive ? `data-lb-spawn="${sp.n}"` : '',
                title: occs.length ? `#${pinLabel} · ${occs.map((o) => o.name).join(' + ')}` : `#${sp.n}`,
                occ: primary
                  ? {
                      hex: getColorByIndex(primary.colorIdx).hex,
                      isSelf: occs.some((o) => o.isMe),
                      name: primary.name,
                    }
                  : null,
                size: 'lg',
              });
            })
            .join('')}
        </div>
        <div class="absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#040a16]/95 via-[#040a16]/50 to-transparent pointer-events-none"></div>
        <button id="modal-close-x" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
        <div class="absolute bottom-4 left-5 right-5 flex items-end justify-between gap-3">
          <div>
            <div class="text-xl font-bold text-white flex items-center gap-2">
              <span>${esc(displayTitle)}</span>
              ${
                prev.isLoading
                  ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/90 border border-[#5cb0ff]/50 text-[#9ad0ff]">${esc(tr().engineUi.renderingHdPreview)}</span>`
                  : ''
              }
            </div>
            <div class="text-xs text-[#9ec4ea]">${displayCap}P · ${esc(tr().theaters[displayTheater] || displayTheater)}${localEntry ? ` · ${formatBytes(localEntry.sizeBytes)}` : ` · ${esc(mt.author)} · ${esc(m.size)}`}</div>
          </div>
        </div>
      </div>
    </div>
  `);
  if (prev.localPath && !prev.isLiveHd) {
    const watchPath = prev.localPath;
    const unsub = subscribeHdPreview((donePath) => {
      if (donePath === watchPath) openMapLightbox(mapId, interactive);
    });
    activeModalCleanup = unsub;
  }
  root.querySelector('#modal-close-x')?.addEventListener('click', closeModal);
  if (interactive) {
    root.querySelectorAll<HTMLButtonElement>('[data-lb-spawn]').forEach((b) => {
      b.onclick = () => {
        pickMyStart(Number(b.dataset.lbSpawn));
        openMapLightbox(mapId, true);
      };
    });
  }
}

function openLocalMapLightbox(
  entry: LocalMapEntry | null,
  mapPath: string,
  preview: HdMapPreview | null
): void {
  const title = entry?.name || mapPath.split(/[/\\]/).pop() || 'Map';
  const fullPreview = preview || state.hdPreviews[mapPath] || null;
  const cardPreview = state.mapCardPreviews[mapPath] || null;
  const imgSrc = fullPreview?.dataUrl || cardPreview?.dataUrl || (isTauriRuntime() ? null : theaterFallbackArt(entry?.theater));
  const markers = fullPreview?.markers?.length ? fullPreview.markers : cardPreview?.markers || [];
  const isFullHd = Boolean(fullPreview);

  if (!isFullHd && isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir && !state.hdPreviewFailed.has(mapPath)) {
    ensureHdPreview(mapPath, true, false);
  }
  const isLoading = !isFullHd && state.hdPreviewLoading.has(mapPath);
  const canRoom = canEditActiveRoomMap();

  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
      <div class="relative bg-[#02050a] flex items-center justify-center max-h-[88vh] min-h-[320px]">
        <div class="relative inline-flex max-w-full items-center justify-center">
          ${
            imgSrc
              ? `<img src="${imgSrc}" alt="${esc(title)}" class="block max-w-full max-h-[82vh] w-auto h-auto map-fade" />`
              : `<div class="w-[640px] max-w-full h-[54vh] bg-[#02050a]"></div>`
          }
          ${markers
            .map((sp) =>
              renderRa2SpawnPinHtml({
                n: sp.n,
                x: sp.x,
                y: sp.y,
                size: 'lg',
              })
            )
            .join('')}
        </div>
        <div class="absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#040a16]/95 via-[#040a16]/50 to-transparent pointer-events-none"></div>
        <button id="local-lb-close" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
        <div class="absolute bottom-4 left-5 right-5 flex flex-wrap items-end justify-between gap-3">
          <div>
            <div class="text-xl font-bold text-white flex items-center gap-2">
              <span>${esc(title)}</span>
              ${
                isLoading
                  ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/90 border border-[#5cb0ff]/45 text-[#9dd4ff] inline-flex items-center gap-1.5"><span class="w-1.5 h-1.5 rounded-full bg-[#62c0ff] animate-pulse"></span>${esc(L('Loading full HD…', '正在加载高清大图…', 'Lade volle HD-Vorschau…', 'กำลังโหลดภาพ HD เต็ม…', 'Đang tải ảnh HD đầy đủ…'))}</span>`
                  : ''
              }
            </div>
            <div class="text-xs text-[#9ec4ea]">${entry ? `${entry.maxPlayers}P · ${esc(tr().theaters[entry.theater] || entry.theater)} · ${formatBytes(entry.sizeBytes)} · ${esc(entry.filename)}` : esc(mapPath)}</div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            ${canRoom ? `<button id="local-lb-room" type="button" class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Use in Room', '用于当前房间', 'Im Raum verwenden', 'ใช้ในห้องนี้', 'Dùng cho phòng'))}</button>` : ''}
            <button id="local-lb-host" type="button" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(L('Host Room', '创建房间', 'Raum hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
            <button id="local-lb-play" type="button" class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.playInSkirmish)}</button>
          </div>
        </div>
      </div>
    </div>
  `);
  if (!isFullHd && isTauriRuntime() && !state.hdPreviewFailed.has(mapPath)) {
    const unsub = subscribeHdPreview((donePath) => {
      if (donePath === mapPath && state.hdPreviews[mapPath]) {
        openLocalMapLightbox(entry, mapPath, state.hdPreviews[mapPath]);
      }
    });
    activeModalCleanup = unsub;
  }
  root.querySelector('#local-lb-close')?.addEventListener('click', closeModal);
  root.querySelector('#local-lb-room')?.addEventListener('click', () => {
    closeModal();
    applyOnlineMapToActiveRoom(mapPath, title);
  });
  root.querySelector('#local-lb-host')?.addEventListener('click', () => {
    closeModal();
    hostRoomWithMap({
      path: mapPath,
      name: title,
      maxPlayers: entry?.maxPlayers,
      theater: entry?.theater,
    });
  });
  root.querySelector('#local-lb-play')?.addEventListener('click', () => {
    closeModal();
    setSkirmishMapPath(mapPath);
    setTopSection('skirmish', 'skirmish');
  });
}

function openOnlineMapLightbox(initialEntry: OnlineCatalogMap): void {
  const session = createModalSession();
  const sha = initialEntry.sha256;
  const renderLb = () => {
    const entry = state.online.catalog?.maps.find((m) => m.sha256 === sha) || initialEntry;
    const busy = state.online.downloadingSha.has(sha);
    const { localPath } = resolveOnlineMapLocalTarget(entry);
    const isInstalled = entry.installed || Boolean(localPath);
    // Lightbox always requests full resolution: local full HD -> 1200x574 web PNG -> local card fallback
    const vis = getOnlineMapVisual(entry, localPath, true);
    const canRoom = canEditActiveRoomMap();
    // Only overlay local spawn markers when showing a local HD render (web PNG framing can differ)
    const markers =
      !vis.isWeb && localPath && state.hdPreviews[localPath]?.markers?.length
        ? state.hdPreviews[localPath].markers
        : [];

    const root = session.open(
      `
      <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
        <div class="relative bg-[#02050a] flex items-center justify-center max-h-[88vh] min-h-[340px]">
          <div class="relative inline-flex max-w-full items-center justify-center">
            ${
              vis.src
                ? `<img id="online-lb-img" src="${esc(vis.src)}" alt="${esc(entry.name)}" referrerpolicy="no-referrer" class="block max-w-full max-h-[82vh] w-auto h-auto map-fade" />`
                : `<div class="w-[640px] max-w-full h-[54vh] bg-[#040c18] flex items-center justify-center text-xs font-mono text-[#6e94bc]">${esc(L('Map preview unavailable', '暂无地图预览', 'Kartenvorschau nicht verfügbar', 'ไม่มีภาพตัวอย่างแผนที่', 'Không có ảnh xem trước bản đồ'))}</div>`
            }
            ${markers
              .map((sp) =>
                renderRa2SpawnPinHtml({
                  n: sp.n,
                  x: sp.x,
                  y: sp.y,
                  size: 'lg',
                })
              )
              .join('')}
          </div>
          <div class="absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#040a16]/96 via-[#040a16]/60 to-transparent pointer-events-none"></div>
          <button id="online-lb-close" type="button" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
          <div class="absolute bottom-4 left-5 right-5 flex flex-wrap items-end justify-between gap-3">
            <div class="min-w-0 max-w-[68%]">
              <div class="text-lg sm:text-xl font-bold text-white flex flex-wrap items-center gap-2">
                <span class="break-words">${esc(entry.name)}</span>
                ${
                  isInstalled
                    ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-semibold bg-[#062418]/90 border border-[#36e388]/55 text-[#5ef0a2]">✓ ${esc(L('Installed', '已安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}</span>`
                    : ''
                }
              </div>
              <div class="text-xs text-[#9ec4ea] mt-1 flex flex-wrap items-center gap-1.5">
                <span class="font-mono text-[#7cc8ff]">${entry.players}P</span>
                <span>·</span>
                <span>${formatBytes(entry.byteLength)}</span>
                <span>·</span>
                <span class="font-mono text-[#7ca2cc]">${esc(entry.fileName)}</span>
                ${formatOnlineMapCardTags(entry, state.lang)
                  .map((tag) => `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#0d223c]/90 border border-[#52a0f2]/25 text-[#88c8ff] text-[10px]">${esc(tag)}</span>`)
                  .join('')}
              </div>
            </div>
            <div class="flex flex-wrap items-center gap-2 shrink-0">
              ${
                isInstalled && localPath
                  ? `${canRoom ? `<button id="online-lb-room" type="button" class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Use in Room', '用于当前房间', 'Im Raum verwenden', 'ใช้ในห้องนี้', 'Dùng cho phòng'))}</button>` : ''}
                     <button id="online-lb-host" type="button" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(L('Host Room', '创建房间', 'Raum hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                     <button id="online-lb-play" type="button" class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.playInSkirmish)}</button>`
                  : `<button id="online-lb-dl" type="button" ${busy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : tr().library.download)}</button>
                     <button id="online-lb-dl-host" type="button" ${busy ? 'disabled' : ''} class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : L('Download & Host', '下载并建房', 'Laden & Hosten', 'ดาวน์โหลดและสร้างห้อง', 'Tải & Tạo phòng'))}</button>
                     <button id="online-lb-dl-play" type="button" ${busy ? 'disabled' : ''} class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : L('Download & Play', '下载并游玩', 'Herunterladen & Spielen', 'ดาวน์โหลดและเล่น', 'Tải & Chơi ngay'))}</button>`
              }
            </div>
          </div>
        </div>
      </div>
      `,
      () => {
        if (session.isActive()) renderLb();
      }
    );
    activeOnlineLightboxSha = sha;
    activeModalCleanup = () => {
      if (activeOnlineLightboxSha === sha) activeOnlineLightboxSha = null;
    };

    const imgEl = root.querySelector<HTMLImageElement>('#online-lb-img');
    if (imgEl && vis.isWeb) {
      imgEl.addEventListener(
        'error',
        () => {
          state.onlinePreviewFailed.add(sha);
          if (vis.fallbackSrc && imgEl.src !== vis.fallbackSrc) {
            imgEl.addEventListener(
              'error',
              () => {
                if (session.isActive()) renderLb();
              },
              { once: true }
            );
            imgEl.src = vis.fallbackSrc;
            return;
          }
          if (session.isActive()) renderLb();
        },
        { once: true }
      );
    }

    root.querySelector('#online-lb-close')?.addEventListener('click', closeModal);
    root.querySelector('#online-lb-play')?.addEventListener('click', () => {
      if (!localPath) return;
      closeModal();
      setSkirmishMapPath(localPath);
      setTopSection('skirmish', 'skirmish');
    });
    root.querySelector('#online-lb-room')?.addEventListener('click', () => {
      if (!localPath) return;
      closeModal();
      applyOnlineMapToActiveRoom(localPath, entry.name);
    });
    root.querySelector('#online-lb-host')?.addEventListener('click', () => {
      if (!localPath) return;
      closeModal();
      hostRoomWithMap({
        path: localPath,
        name: entry.name,
        maxPlayers: entry.players,
        onlineSha: entry.sha256,
      });
    });
    root.querySelector('#online-lb-dl')?.addEventListener('click', () => {
      void downloadOnlineCatalogMapEntry(entry, { initiatorSession: session });
    });
    root.querySelector('#online-lb-dl-host')?.addEventListener('click', () => {
      void downloadOnlineCatalogMapEntry(entry, {
        hostAfterDownload: true,
        initiatorSession: session,
      });
    });
    root.querySelector('#online-lb-dl-play')?.addEventListener('click', () => {
      void downloadOnlineCatalogMapEntry(entry, {
        playAfterDownload: true,
        initiatorSession: session,
      });
    });
  };
  renderLb();
}

function openCreateRoomModal(opts?: { preselectedMap?: HostMapDraft | null }): void {
  if (isLiveOnline() && state.online.botTakeoverPending) return;
  if (isLiveOnline() && !state.online.connected) {
    if (opts?.preselectedMap) {
      hostRoomWithMap(opts.preselectedMap);
      return;
    }
    openOnlineAuthModal('signin');
    return;
  }
  let selectedMap: HostMapDraft | null = opts?.preselectedMap ? { ...opts.preselectedMap } : null;
  const m = tr().modals;
  const rTr = tr().room;
  const nick = state.online.nickname || state.user.name;
  const availableModes = getAvailableOnlineModes(state.engine.liveProbeJson);
  const preselectedThumb = selectedMap
    ? state.hdPreviews[selectedMap.path]?.dataUrl ||
      state.mapCardPreviews[selectedMap.path]?.dataUrl ||
      (isTauriRuntime() ? null : theaterFallbackArt(selectedMap.theater))
    : null;
  const selectedMapBannerHtml = selectedMap
    ? `<div id="cr-map-banner" class="recessed-panel rounded-[3px] p-2.5 flex items-center justify-between gap-2.5 border border-[#52a0f2]/40 bg-[#071932]/75">
         <div class="flex items-center gap-2.5 min-w-0">
           ${
             preselectedThumb
               ? `<img src="${preselectedThumb}" alt="${esc(selectedMap.name)}" class="w-14 h-9 rounded-[2px] object-cover border border-[#64b6ff]/45 shrink-0" />`
               : `<div class="w-14 h-9 rounded-[2px] bg-[#040d1e] border border-[#52a0f2]/30 flex items-center justify-center font-mono text-[10px] text-[#7cc4ff] shrink-0">${selectedMap.maxPlayers ? `${selectedMap.maxPlayers}P` : 'MAP'}</div>`
           }
           <div class="min-w-0">
             <div class="text-[10px] font-mono uppercase tracking-wider text-[#78c4ff]">${esc(L('Preselected Map', '已选房间地图', 'Vorausgewählte Karte', 'แผนที่ที่เลือกไว้', 'Bản đồ đã chọn sẵn'))}</div>
             <div class="font-bold text-xs text-white truncate" title="${esc(selectedMap.name)}">${esc(selectedMap.name)}</div>
             ${selectedMap.maxPlayers ? `<div class="text-[11px] font-mono text-[#8eb6e0]">${selectedMap.maxPlayers}P${selectedMap.theater ? ` · ${esc(tr().theaters[selectedMap.theater] || selectedMap.theater)}` : ''}</div>` : ''}
           </div>
         </div>
         <button type="button" id="cr-clear-map" class="text-[#7ea4cc] hover:text-white px-1.5 py-1 rounded-[2px] cursor-pointer shrink-0" title="${esc(L('Clear preselected map', '清除已选地图', 'Vorausgewählte Karte entfernen', 'ล้างแผนที่ที่เลือกไว้', 'Bỏ chọn bản đồ'))}">✕</button>
       </div>`
    : '';
  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,500px)] max-h-[88vh] flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(m.createTitle)}</h2>
        <button id="cr-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <form id="cr-form" class="p-5 space-y-3.5 text-xs overflow-y-auto min-h-0">
        <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.lobbyName)}</span><input id="cr-name" required value="${esc(nick)}'s_game" class="sc-input w-full h-9 px-3 rounded-[2px] text-sm" /></label>
        ${selectedMapBannerHtml}
        <div class="grid grid-cols-2 gap-3">
          <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.mode)}</span><select id="cr-mode" class="sc-input w-full h-8 px-2.5 rounded-[2px]">${availableModes.map((sm) => `<option value="${sm.id}" ${sm.id === 1 ? 'selected' : ''}>${esc(tr().gameModes[sm.id] || sm.label)}</option>`).join('')}</select></label>
          <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.maxPlayers)}</span><select id="cr-max" class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono">${Array.from({ length: 29 }, (_, i) => i + 2).map((n) => `<option value="${n}" ${n === 30 ? 'selected' : ''}>${n}</option>`).join('')}</select></label>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.watching)}</span><select id="cr-watch" class="sc-input w-full h-8 px-2.5 rounded-[2px]"><option value="live" selected>${esc(rTr.watchLive)}</option><option value="delayed">${esc(rTr.watchDelayed)}</option><option value="off">${esc(rTr.watchOff)}</option></select></label>
          <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.passwordOpt)}</span><input id="cr-pass" type="password" placeholder="${esc(m.publicPlaceholder)}" class="sc-input w-full h-8 px-2.5 rounded-[2px]" /></label>
        </div>
        <div class="space-y-2">
          <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer">
            <input id="cr-allow-spec" type="checkbox" checked class="accent-[#3698ff]" />
            <span>${esc(rTr.allowSpectators)}</span>
          </label>
          <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer">
            <input id="cr-ranked" type="checkbox" checked class="accent-[#3698ff]" />
            <span>${esc(m.rankedCheck)}</span>
          </label>
        </div>
        <div class="flex justify-end gap-2.5 pt-3 border-t border-[#52a0f2]/25">
          <button type="button" id="cr-cancel" class="btn-steel h-9 px-4 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(m.cancel)}</button>
          <button type="submit" class="btn-amber h-9 px-6 rounded-[2px] font-bold uppercase cursor-pointer">${esc(m.createBtn)}</button>
        </div>
      </form>
    </div>
  `);
  const crMaxSel = root.querySelector('#cr-max') as HTMLSelectElement | null;
  if (crMaxSel) crMaxSel.value = '30';
  root.querySelector('#cr-clear-map')?.addEventListener('click', () => {
    selectedMap = null;
    root.querySelector('#cr-map-banner')?.remove();
  });
  root.querySelector('#cr-close')?.addEventListener('click', closeModal);
  root.querySelector('#cr-cancel')?.addEventListener('click', closeModal);
  root.querySelector('#cr-form')?.addEventListener('submit', async (e) => {
    e.preventDefault();
    const name = (document.getElementById('cr-name') as HTMLInputElement).value.trim();
    const modeId = Number((document.getElementById('cr-mode') as HTMLSelectElement).value) || 1;
    const pickedMode = getStockRoomModeById(modeId);
    const rawMax = Number((document.getElementById('cr-max') as HTMLSelectElement).value) || 30;
    const maxUsers = pickedMode.setup_player_limit ? Math.min(rawMax, pickedMode.setup_player_limit) : rawMax;
    const watching = (document.getElementById('cr-watch') as HTMLSelectElement).value;
    const password = (document.getElementById('cr-pass') as HTMLInputElement).value;
    const allowSpectators =
      pickedMode.observers_allowed &&
      Boolean((document.getElementById('cr-allow-spec') as HTMLInputElement | null)?.checked ?? true);
    const ranked = (document.getElementById('cr-ranked') as HTMLInputElement).checked;
    const boundMap = selectedMap;

    if (isLiveOnline()) {
      const prevChannelId = state.online.room.channelId;
      const prevOnlineRoom = {
        localMapPath: state.online.room.localMapPath,
        officialMapFileName: state.online.room.officialMapFileName,
        localMapProbe: state.online.room.localMapProbe,
        localMapProbeModeId: state.online.room.localMapProbeModeId,
        randomMapMeta: state.online.room.randomMapMeta,
        stagingDigest: state.online.room.stagingDigest,
        seed: state.online.room.seed,
        isQuickMatch: state.online.room.isQuickMatch,
        tournament: state.online.room.tournament,
      };
      const prevActiveRoom = {
        gameModeId: state.activeRoom.gameModeId,
        modeId: state.activeRoom.modeId,
        mode: state.activeRoom.mode,
        teamsCount: state.activeRoom.teamsCount,
        watching: state.activeRoom.watching,
        allowSpectators: state.activeRoom.allowSpectators,
        ranked: state.activeRoom.ranked,
        queue: [...state.activeRoom.queue],
        spectatorQueue: [...state.activeRoom.spectatorQueue],
        mapId: state.activeRoom.mapId,
      };
      state.activeRoom.gameModeId = pickedMode.id;
      state.activeRoom.modeId = pickedMode.id;
      state.activeRoom.mode = pickedMode.name;
      state.activeRoom.teamsCount = pickedMode.class === 'FreeForAll' || pickedMode.class === 'Cooperative' ? 0 : 2;
      state.activeRoom.watching = watching;
      state.activeRoom.allowSpectators = allowSpectators;
      state.activeRoom.ranked = ranked;
      state.activeRoom.queue = [];
      state.activeRoom.spectatorQueue = [];
      state.online.room.isQuickMatch = false;
      state.online.room.tournament = 0;
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
      state.online.room.seed = Math.floor(Math.random() * 0x7fffffff);
      if (boundMap) {
        state.online.room.localMapPath = boundMap.path;
        state.online.room.officialMapFileName = null;
        state.online.room.randomMapMeta = null;
        state.online.room.stagingDigest = '';
        state.activeRoom.mapId = guessFeaturedMapId(boundMap.name);
        ensureHdPreview(boundMap.path, true);
      }
      closeModal();
      try {
        const ev = await createLobbyRoom(name, maxUsers, password, ranked, 0);
        leaveQuickMatchQueueIfActive(false);
        applyLobbyEvents(ev);
      } catch (err) {
        if (state.online.room.channelId === prevChannelId) {
          state.online.room.isQuickMatch = prevOnlineRoom.isQuickMatch;
          state.online.room.tournament = prevOnlineRoom.tournament;
          state.online.room.localMapPath = prevOnlineRoom.localMapPath;
          state.online.room.officialMapFileName = prevOnlineRoom.officialMapFileName;
          state.online.room.localMapProbe = prevOnlineRoom.localMapProbe;
          state.online.room.localMapProbeModeId = prevOnlineRoom.localMapProbeModeId;
          state.online.room.randomMapMeta = prevOnlineRoom.randomMapMeta;
          state.online.room.stagingDigest = prevOnlineRoom.stagingDigest;
          state.online.room.seed = prevOnlineRoom.seed;
          state.activeRoom.gameModeId = prevActiveRoom.gameModeId;
          state.activeRoom.modeId = prevActiveRoom.modeId;
          state.activeRoom.mode = prevActiveRoom.mode;
          state.activeRoom.teamsCount = prevActiveRoom.teamsCount;
          state.activeRoom.watching = prevActiveRoom.watching;
          state.activeRoom.allowSpectators = prevActiveRoom.allowSpectators;
          state.activeRoom.ranked = prevActiveRoom.ranked;
          state.activeRoom.queue = prevActiveRoom.queue;
          state.activeRoom.spectatorQueue = prevActiveRoom.spectatorQueue;
          state.activeRoom.mapId = prevActiveRoom.mapId;
        }
        showToast(String(err), 'warning');
      }
      return;
    }

    const id = 'room-' + Date.now();
    const room: RoomSummary = {
      id,
      status: 'open',
      mapId: boundMap ? guessFeaturedMapId(boundMap.name) : maxUsers > 8 ? 'arctic30' : 'heck',
      name,
      nameZh: name,
      nameDe: name,
      host: state.user.name,
      format: pickedMode.class === 'FreeForAll' ? 'FFA' : `${Math.floor(maxUsers / 2)}v${Math.floor(maxUsers / 2)}`,
      mode: pickedMode.name,
      users: 1,
      maxUsers,
      ping: 19,
      region: 'EU',
      locked: Boolean(password),
      ranked,
      watching,
      mod: null,
      odds: 'Teams forming · Ranked',
      oddsZh: '队伍组建中 · 排位赛',
      oddsDe: 'Teams bilden sich · Rangliste',
      rules: ['Official YR 1.001 Pin'],
      rulesZh: ['官方 YR 1.001 规则验证'],
      rulesDe: ['Offizieller YR 1.001 Pin'],
      previewTeams: [
        { title: 'Team 1', titleZh: '队伍 1', titleDe: 'Team 1', slots: [{ name: state.user.name, os: state.user.os, color: '#3B82F6' }, null] },
        { title: 'Team 2', titleZh: '队伍 2', titleDe: 'Team 2', slots: [null, null] },
        { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null] },
      ],
    };
    state.rooms.unshift(room);
    state.selectedRoomId = id;
    closeModal();
    enterRoom(room, false);
    if (boundMap) {
      state.online.room.localMapPath = boundMap.path;
      state.online.room.officialMapFileName = null;
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
      state.online.room.randomMapMeta = null;
      state.online.room.stagingDigest = '';
      ensureHdPreview(boundMap.path, true);
    }
    state.activeRoom.allowSpectators = allowSpectators;
    renderAll();
  });
}

function renderPickerHdPreviewHtml(entry: LocalMapEntry | null): string {
  const eu = tr().engineUi;
  if (!entry) {
    return `<div class="h-full flex items-center justify-center text-xs text-[#7da2cc] text-center p-4">${esc(eu.noLocalMapsFound)}</div>`;
  }
  const hd = state.hdPreviews[entry.path];
  const isLoading = state.hdPreviewLoading.has(entry.path);
  const cardThumb = state.mapCardPreviews[entry.path];
  const fallbackArt = cardThumb?.dataUrl || (isTauriRuntime() ? null : theaterFallbackArt(entry.theater));
  const animatePickerFade = Boolean(hd && hd.dataUrl !== lastPickerMapImgSrc);
  if (hd) lastPickerMapImgSrc = hd.dataUrl;
  else lastPickerMapImgSrc = '';
  return `
    <div class="space-y-2.5 flex flex-col h-full">
      <div class="map-art-frame relative aspect-[16/10] w-full flex items-center justify-center [container-type:size]">
        ${
          hd
            ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                <img src="${hd.dataUrl}" alt="${esc(entry.name)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animatePickerFade ? 'map-fade' : ''}" />
                ${hd.markers
                  .map((sp) =>
                    renderRa2SpawnPinHtml({
                      n: sp.n,
                      x: sp.x,
                      y: sp.y,
                      size: 'sm',
                    })
                  )
                  .join('')}
              </div>`
            : fallbackArt
              ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                  <img src="${fallbackArt}" alt="${esc(entry.name)}" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${isLoading ? 'opacity-65' : 'opacity-90'}" />
                </div>`
              : `<div class="w-full h-full rounded-[4px] bg-[#02050a] border border-[#52a0f2]/20 shadow-[0_8px_22px_rgba(0,0,0,0.48)]"></div>`
        }
        ${
          isLoading
            ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(eu.renderingHdPreview)}</span></div>`
            : ''
        }
      </div>
      <div class="space-y-1 text-xs">
        <div class="font-bold text-sm text-white truncate" title="${esc(entry.name)}">${esc(entry.name)}</div>
        <div class="text-[#8cb4de] font-mono">${entry.maxPlayers}P · ${esc(tr().theaters[entry.theater] || entry.theater)} · ${formatBytes(entry.sizeBytes)}</div>
        <div class="text-[11px] font-mono text-[#6a90b8] truncate">${esc(entry.filename)}</div>
      </div>
      <button type="button" id="picker-confirm-btn" class="mt-auto btn-amber h-9 w-full rounded-[3px] text-xs font-bold uppercase cursor-pointer">${esc(L('Select This Map', '使用此地图', 'Diese Karte wählen', 'เลือกแผนที่นี้', 'Chọn bản đồ này'))}</button>
    </div>
  `;
}

function renderRecentMapsStripHtml(
  recentEntries: readonly LocalMapEntry[],
  selectedPath: string,
  dataAttr: 'data-skmp-recent-map' | 'data-mp-recent-map'
): string {
  if (recentEntries.length === 0) return '';
  const heading = L('Recently Played', '最近游玩', 'Zuletzt gespielt', 'เล่นล่าสุด', 'Chơi gần đây');
  return `
    <div class="flex items-center gap-1.5 mb-1.5 text-[10px] font-bold uppercase tracking-wider text-[#7ec4ff]">
      <svg class="w-3 h-3 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15 14"></polyline></svg>
      <span>${esc(heading)}</span>
    </div>
    <div class="flex items-center gap-1.5 overflow-x-auto pb-0.5">
      ${recentEntries
        .map((mp) => {
          const active = mp.path === selectedPath;
          const thumb =
            state.hdPreviews[mp.path]?.dataUrl ||
            state.mapCardPreviews[mp.path]?.dataUrl ||
            (isTauriRuntime() ? null : theaterFallbackArt(mp.theater));
          return `
            <button type="button" ${dataAttr}="${esc(mp.path)}" data-recent-name="${esc(mp.name)}" class="shrink-0 max-w-[190px] inline-flex items-center gap-2 pl-1.5 pr-2.5 py-1 rounded-[3px] border text-left cursor-pointer transition-colors ${
              active
                ? 'bg-[#154586]/90 border-[#72c6ff]/80 text-white shadow-[0_0_10px_rgba(68,162,255,0.28)]'
                : 'bg-[#08172e]/85 border-[#52a0f2]/28 text-[#cde4ff] hover:text-white hover:bg-[#102c54]/90 hover:border-[#72c6ff]/55'
            }" title="${esc(mp.name)} (${mp.maxPlayers}P)">
              ${
                thumb
                  ? `<img src="${thumb}" alt="" class="w-7 h-5 rounded-[2px] object-cover border border-[#5cb0ff]/35 shrink-0" />`
                  : `<span class="w-7 h-5 rounded-[2px] bg-[#040d1d] border border-[#52a0f2]/30 flex items-center justify-center font-mono text-[9px] text-[#7cc4ff] shrink-0">${mp.maxPlayers}P</span>`
              }
              <span class="text-[11px] font-semibold truncate">${esc(mp.name)}</span>
              <span class="font-mono text-[10px] text-[#7ec4ff] shrink-0">${mp.maxPlayers}P</span>
            </button>
          `;
        })
        .join('')}
    </div>
  `;
}

function openSkirmishMapPickerModal(): void {
  const m = tr().modals;
  const eu = tr().engineUi;
  const sk = state.skirmish;
  const sortOptions = getMapSortOptions(state.lang);
  let playerFilter: 'all' | '2' | '4' | '6' | '8' | '9+' = 'all';
  let previewPath = sk.mapPath || state.localMaps[0]?.path || '';
  let hoverTimer: number | null = null;

  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,1120px)] h-[min(86vh,780px)] flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(eu.selectMapHeading)} (${state.localMaps.length})</h2>
        <button id="skmp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="shrink-0 px-4 py-3 border-b border-[#52a0f2]/20 bg-[#061224]/65 flex flex-wrap items-center gap-2 text-xs">
        <input id="sk-map-search" value="${esc(sk.mapSearch)}" placeholder="${esc(eu.filterLocalMaps)}" class="sc-input flex-1 min-w-[180px] h-8 px-2.5 rounded-[2px] text-xs" />
        <select id="skmp-sort" class="sc-input h-8 px-2 rounded-[2px] text-xs shrink-0" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
          ${sortOptions.map((opt) => `<option value="${opt.id}" ${sk.mapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
        </select>
        <button id="sk-fav-only" type="button" class="h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer shrink-0 ${sk.onlyFavorites ? 'btn-cobalt text-[#fbbf24]' : 'btn-steel text-[#98bce4]'}" title="${esc(eu.favoritesOnly)}">★ ${esc(eu.favoritesOnly)}</button>
        <div class="flex items-center gap-1" id="skmp-players-bar">
          ${(['all', '2', '4', '6', '8', '9+'] as const)
            .map(
              (p) =>
                `<button type="button" data-skmp-players="${p}" class="h-7 px-2 rounded-[2px] font-mono font-semibold text-[11px] cursor-pointer ${playerFilter === p ? 'btn-cobalt text-white' : 'btn-steel text-[#9ec2e8]'}">${p === 'all' ? esc(L('All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả')) : `${p}P`}</button>`
            )
            .join('')}
        </div>
      </div>
      <div class="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
        <div class="flex-1 min-h-0 flex flex-col overflow-hidden">
          <div id="skmp-recent-strip" class="hidden shrink-0 px-3.5 pt-2.5 pb-2 border-b border-[#52a0f2]/18 bg-[#051022]/55"></div>
          <div id="skmp-list" class="p-3.5 flex-1 min-h-0 overflow-y-auto space-y-1.5"></div>
        </div>
        <div id="skmp-preview-pane" class="w-full md:w-[clamp(300px,38%,460px)] shrink-0 p-3.5 border-t md:border-t-0 md:border-l border-[#52a0f2]/20 bg-[#040c1a]/55 flex flex-col overflow-y-auto"></div>
      </div>
      <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex items-center gap-2">
          <button id="sk-browse-map" type="button" class="btn-steel h-8 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(eu.browseMapBtn)}</button>
          <button id="skmp-gen-btn" type="button" class="btn-cobalt h-8 px-3 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
        </div>
        <button id="skmp-done" type="button" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(m.close)}</button>
      </div>
    </div>
  `);

  const renderPreviewPane = (triggerRender = true) => {
    const pane = root.querySelector<HTMLElement>('#skmp-preview-pane');
    if (!pane) return;
    const entry = state.localMaps.find((mp) => mp.path === previewPath) || null;
    if (entry && triggerRender) ensureHdPreview(entry.path, true);
    setHtmlPreservingImages(pane, renderPickerHdPreviewHtml(entry));
    pane.querySelector('#picker-confirm-btn')?.addEventListener('click', () => {
      if (!entry) return;
      setSkirmishMapPath(entry.path);
      closeModal();
      renderAll();
    });
  };

  const scheduleHoverPreview = (nextPath: string) => {
    if (nextPath === previewPath) return;
    previewPath = nextPath;
    if (hoverTimer != null) clearTimeout(hoverTimer);
    if (state.hdPreviews[nextPath]) {
      renderPreviewPane(false);
    } else {
      renderPreviewPane(false);
      hoverTimer = window.setTimeout(() => {
        if (previewPath === nextPath) {
          ensureHdPreview(nextPath, true);
          renderPreviewPane(false);
        }
      }, 180);
    }
  };

  const renderRecentStrip = () => {
    const stripEl = root.querySelector<HTMLElement>('#skmp-recent-strip');
    if (!stripEl) return;
    const recentEntries = resolveRecentLocalMaps(state.recentMaps, state.localMaps, 6);
    if (recentEntries.length === 0) {
      stripEl.classList.add('hidden');
      stripEl.innerHTML = '';
      return;
    }
    stripEl.classList.remove('hidden');
    setHtmlPreservingImages(
      stripEl,
      renderRecentMapsStripHtml(recentEntries, sk.mapPath, 'data-skmp-recent-map')
    );
    stripEl.querySelectorAll<HTMLButtonElement>('[data-skmp-recent-map]').forEach((btn) => {
      const mpPath = btn.dataset.skmpRecentMap!;
      btn.addEventListener('mouseenter', () => scheduleHoverPreview(mpPath));
      btn.onclick = () => {
        setSkirmishMapPath(mpPath);
        closeModal();
        renderAll();
      };
    });
  };

  const renderList = () => {
    const listEl = root.querySelector<HTMLElement>('#skmp-list');
    if (!listEl) return;
    const q = sk.mapSearch.trim().toLowerCase();
    const favSet = new Set(state.favoriteMaps);
    const filtered = sortLocalMaps(
      state.localMaps.filter((mp) => {
        if (sk.onlyFavorites && !favSet.has(mp.path)) return false;
        if (playerFilter === '2' && mp.maxPlayers !== 2) return false;
        if (playerFilter === '4' && mp.maxPlayers !== 4) return false;
        if (playerFilter === '6' && mp.maxPlayers !== 6) return false;
        if (playerFilter === '8' && mp.maxPlayers !== 8) return false;
        if (playerFilter === '9+' && mp.maxPlayers < 9) return false;
        return (
          !q ||
          mp.name.toLowerCase().includes(q) ||
          mp.filename.toLowerCase().includes(q) ||
          mp.theater.toLowerCase().includes(q)
        );
      }),
      sk.mapSort,
      state.recentMaps
    );
    if (filtered.length > 0 && !filtered.some((mp) => mp.path === previewPath)) {
      previewPath = filtered[0].path;
    }

    const favBtn = root.querySelector<HTMLButtonElement>('#sk-fav-only');
    if (favBtn) {
      favBtn.className = `h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer shrink-0 ${
        sk.onlyFavorites ? 'btn-cobalt text-[#fbbf24]' : 'btn-steel text-[#98bce4]'
      }`;
    }
    root.querySelectorAll<HTMLButtonElement>('[data-skmp-players]').forEach((b) => {
      const active = b.dataset.skmpPlayers === playerFilter;
      b.className = `h-7 px-2 rounded-[2px] font-mono font-semibold text-[11px] cursor-pointer ${
        active ? 'btn-cobalt text-white' : 'btn-steel text-[#9ec2e8]'
      }`;
    });

    listEl.innerHTML =
      filtered.length === 0
        ? `<div class="p-6 text-center text-xs text-[#8eb4dc]">${esc(eu.noLocalMapsFound)}</div>`
        : filtered
            .slice(0, 150)
            .map((mp) => {
              const sel = mp.path === sk.mapPath;
              const isFav = favSet.has(mp.path);
              const hasHd = Boolean(state.hdPreviews[mp.path]);
              return `
              <div data-sk-hover-map="${esc(mp.path)}" class="lobby-row recessed-panel rounded-[2px] px-2.5 py-2 flex items-center justify-between gap-2.5 text-xs ${sel ? 'selected' : ''}">
                <button type="button" data-sk-fav-map="${esc(mp.path)}" class="text-sm leading-none cursor-pointer shrink-0 ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(eu.favoritesOnly)}">${isFav ? '★' : '☆'}</button>
                <button type="button" data-sk-map="${esc(mp.path)}" class="flex-1 min-w-0 text-left cursor-pointer">
                  <div class="font-bold text-white truncate">${esc(mp.name)}</div>
                  <div class="text-[11px] font-mono text-[#84b2e0] mt-0.5">${mp.maxPlayers}P · ${esc(tr().theaters[mp.theater] || mp.theater)} · ${formatBytes(mp.sizeBytes)}</div>
                </button>
                ${hasHd ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#082418]/90 border border-[#35e285]/45 text-[#5ef0a2] shrink-0">HD</span>` : ''}
                ${mp.source === 'generated' ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#241b07] text-[#fbbf24] shrink-0">${esc(eu.sourceGenerated)}</span>` : ''}
              </div>
            `;
            })
            .join('');

    listEl.querySelectorAll<HTMLElement>('[data-sk-hover-map]').forEach((row) => {
      row.addEventListener('mouseenter', () => scheduleHoverPreview(row.dataset.skHoverMap!));
    });
    listEl.querySelectorAll<HTMLButtonElement>('[data-sk-fav-map]').forEach((b) => {
      b.onclick = () => {
        const key = b.dataset.skFavMap!;
        const idx = state.favoriteMaps.indexOf(key);
        if (idx >= 0) state.favoriteMaps.splice(idx, 1);
        else state.favoriteMaps.unshift(key);
        syncAchievementsNow({ notify: true });
        void persistConfig();
        renderList();
      };
    });
    listEl.querySelectorAll<HTMLButtonElement>('[data-sk-map]').forEach((b) => {
      b.onclick = () => {
        setSkirmishMapPath(b.dataset.skMap!);
        closeModal();
        renderAll();
      };
    });
  };

  const unsub = subscribeHdPreview((donePath) => {
    if (donePath === previewPath) renderPreviewPane(false);
    else if (root.querySelector(`[data-sk-hover-map]`)) renderList();
    renderRecentStrip();
  });
  activeModalCleanup = () => {
    unsub();
    if (hoverTimer != null) clearTimeout(hoverTimer);
  };

  renderRecentStrip();
  renderList();
  renderPreviewPane(true);
  root.querySelector('#skmp-close')?.addEventListener('click', closeModal);
  root.querySelector('#skmp-done')?.addEventListener('click', closeModal);
  root.querySelector<HTMLInputElement>('#sk-map-search')?.addEventListener('input', (e) => {
    sk.mapSearch = (e.target as HTMLInputElement).value;
    renderList();
    renderPreviewPane(false);
  });
  root.querySelector<HTMLSelectElement>('#skmp-sort')?.addEventListener('change', (e) => {
    sk.mapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
    renderList();
    renderPreviewPane(false);
  });
  root.querySelector('#sk-fav-only')?.addEventListener('click', () => {
    sk.onlyFavorites = !sk.onlyFavorites;
    renderList();
    renderPreviewPane(false);
  });
  root.querySelectorAll<HTMLButtonElement>('[data-skmp-players]').forEach((b) => {
    b.onclick = () => {
      playerFilter = (b.dataset.skmpPlayers as typeof playerFilter) || 'all';
      renderList();
      renderPreviewPane(false);
    };
  });
  root.querySelector('#sk-browse-map')?.addEventListener('click', async () => {
    const picked = await pickMapFileDialog();
    if (picked) {
      setSkirmishMapPath(picked);
      closeModal();
      renderAll();
    }
  });
  root.querySelector('#skmp-gen-btn')?.addEventListener('click', () => {
    closeModal();
    openRandomMapModal();
  });
}

function openMapPickerModal(): void {
  const m = tr().modals;
  const eu = tr().engineUi;
  const useLocalMaps = isTauriRuntime() && state.localMaps.length > 0;
  const sortOptions = getMapSortOptions(state.lang);
  let searchQ = '';
  let previewPath =
    state.online.room.localMapPath ||
    findMatchingLocalMapForFeatured(state.activeRoom.mapId)?.path ||
    state.localMaps[0]?.path ||
    '';
  let hoverTimer: number | null = null;

  const selectLocalMap = (path: string, name: string) => {
    state.online.room.localMapPath = path;
    state.online.room.officialMapFileName = null;
    state.online.room.localMapProbe = null;
    state.online.room.localMapProbeModeId = null;
    state.online.room.randomMapMeta = null;
    state.online.room.stagingDigest = '';
    state.activeRoom.mapId = guessFeaturedMapId(name);
    state.activeRoom.revision++;
    ensureHdPreview(path, true);
    closeModal();
    renderAll();
    if (state.online.room.inRoom && state.online.room.isHost) {
      void publishHostOptions(true);
    }
  };

  const root = openModal(`
    <div class="glass-modal rounded-[4px] ${useLocalMaps ? 'w-[min(94vw,1120px)] h-[min(86vh,780px)]' : 'w-[min(94vw,760px)] max-h-[86vh]'} flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(m.chooseMapTitle)}${useLocalMaps ? ` (${state.localMaps.length})` : ''}</h2>
        <button id="mp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      ${
        useLocalMaps
          ? `<div class="shrink-0 px-4 py-2.5 border-b border-[#52a0f2]/20 bg-[#061224]/65 flex flex-wrap items-center gap-2 text-xs">
              <input id="mp-local-search" placeholder="${esc(eu.filterLocalMaps)}" class="sc-input flex-1 min-w-[180px] h-8 px-2.5 rounded-[2px] text-xs" />
              <select id="mp-sort" class="sc-input h-8 px-2 rounded-[2px] text-xs shrink-0" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
                ${sortOptions.map((opt) => `<option value="${opt.id}" ${state.roomMapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
              </select>
            </div>
            <div class="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
              <div class="flex-1 min-h-0 flex flex-col overflow-hidden">
                <div id="mp-recent-strip" class="hidden shrink-0 px-3.5 pt-2.5 pb-2 border-b border-[#52a0f2]/18 bg-[#051022]/55"></div>
                <div id="mp-local-list" class="p-3.5 flex-1 min-h-0 overflow-y-auto space-y-1.5"></div>
              </div>
              <div id="mp-preview-pane" class="w-full md:w-[clamp(300px,38%,460px)] shrink-0 p-3.5 border-t md:border-t-0 md:border-l border-[#52a0f2]/20 bg-[#040c1a]/55 flex flex-col overflow-y-auto"></div>
            </div>`
          : `<div class="p-4 overflow-y-auto grid grid-cols-1 sm:grid-cols-2 gap-3">
              ${Object.values(MAPS)
                .map((mp) => {
                  const mt = mapText(mp.id);
                  const fp = getFeaturedMapPreview(mp, false);
                  return `
                  <div data-pick-map="${mp.id}" class="lobby-row recessed-panel rounded-[2px] p-2.5 flex items-center gap-3 cursor-pointer ${state.activeRoom.mapId === mp.id ? 'selected' : ''}">
                    <img src="${fp.src}" alt="" class="w-20 h-14 object-cover rounded-[2px] border border-[#64b6ff]/45 shrink-0" />
                    <div class="min-w-0">
                      <div class="font-bold text-sm text-white truncate">${esc(mt.name)}</div>
                      <div class="text-xs text-[#94bce6]">${mp.capacity}P · ${esc(tr().theaters[mp.theater] || mp.theater)}</div>
                      <div class="text-xs font-mono text-[#769ec8]">${mp.digest.slice(0, 10)}</div>
                    </div>
                  </div>
                `;
                })
                .join('')}
            </div>`
      }
      <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex items-center justify-between gap-2 text-xs">
        ${
          isTauriRuntime()
            ? `<button id="mp-browse-file" class="btn-steel h-8 px-3 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(eu.browseMapBtn)}</button>`
            : `<span class="font-mono text-[#88b2dc]">${esc(m.shareCode)} <strong class="text-white">VR1-8P-SNW-4242</strong></span>`
        }
        <button id="mp-gen-random" class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(m.randomMapBtn)}</button>
      </div>
    </div>
  `);

  root.querySelector('#mp-close')?.addEventListener('click', closeModal);
  if (useLocalMaps) {
    const renderPreviewPane = (triggerRender = true) => {
      const pane = root.querySelector<HTMLElement>('#mp-preview-pane');
      if (!pane) return;
      const entry = state.localMaps.find((mp) => mp.path === previewPath) || null;
      if (entry && triggerRender) ensureHdPreview(entry.path, true);
      setHtmlPreservingImages(pane, renderPickerHdPreviewHtml(entry));
      pane.querySelector('#picker-confirm-btn')?.addEventListener('click', () => {
        if (entry) selectLocalMap(entry.path, entry.name);
      });
    };

    const scheduleHoverPreview = (nextPath: string) => {
      if (nextPath === previewPath) return;
      previewPath = nextPath;
      if (hoverTimer != null) clearTimeout(hoverTimer);
      renderPreviewPane(false);
      if (!state.hdPreviews[nextPath]) {
        hoverTimer = window.setTimeout(() => {
          if (previewPath === nextPath) {
            ensureHdPreview(nextPath, true);
            renderPreviewPane(false);
          }
        }, 180);
      }
    };

    const renderRecentStrip = () => {
      const stripEl = root.querySelector<HTMLElement>('#mp-recent-strip');
      if (!stripEl) return;
      const recentEntries = resolveRecentLocalMaps(state.recentMaps, state.localMaps, 6);
      if (recentEntries.length === 0) {
        stripEl.classList.add('hidden');
        stripEl.innerHTML = '';
        return;
      }
      stripEl.classList.remove('hidden');
      setHtmlPreservingImages(
        stripEl,
        renderRecentMapsStripHtml(
          recentEntries,
          state.online.room.localMapPath || '',
          'data-mp-recent-map'
        )
      );
      stripEl.querySelectorAll<HTMLButtonElement>('[data-mp-recent-map]').forEach((btn) => {
        const mpPath = btn.dataset.mpRecentMap!;
        const mpName = btn.dataset.recentName || '';
        btn.addEventListener('mouseenter', () => scheduleHoverPreview(mpPath));
        btn.onclick = () => selectLocalMap(mpPath, mpName);
      });
    };

    const renderLocalList = () => {
      const listEl = root.querySelector<HTMLElement>('#mp-local-list');
      if (!listEl) return;
      const q = searchQ.trim().toLowerCase();
      const filtered = sortLocalMaps(
        state.localMaps.filter(
          (mp) =>
            !q ||
            mp.name.toLowerCase().includes(q) ||
            mp.filename.toLowerCase().includes(q) ||
            mp.theater.toLowerCase().includes(q)
        ),
        state.roomMapSort,
        state.recentMaps
      );
      if (filtered.length > 0 && !filtered.some((mp) => mp.path === previewPath)) {
        previewPath = filtered[0].path;
      }
      listEl.innerHTML =
        filtered.length === 0
          ? `<div class="p-6 text-center text-xs text-[#8eb4dc]">${esc(eu.noLocalMapsFound)}</div>`
          : filtered
              .slice(0, 120)
              .map((mp) => {
                const hasHd = Boolean(state.hdPreviews[mp.path]);
                return `
              <div data-pick-local-map="${esc(mp.path)}" data-pick-local-name="${esc(mp.name)}" class="lobby-row recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2.5 cursor-pointer ${state.online.room.localMapPath === mp.path ? 'selected' : ''}">
                <div class="min-w-0">
                  <div class="font-bold text-xs text-white truncate">${esc(mp.name)}</div>
                  <div class="text-[11px] font-mono text-[#84b2e0] mt-0.5">${mp.maxPlayers}P · ${esc(tr().theaters[mp.theater] || mp.theater)} · ${formatBytes(mp.sizeBytes)}</div>
                </div>
                ${hasHd ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#082418]/90 border border-[#35e285]/45 text-[#5ef0a2] shrink-0">HD</span>` : ''}
              </div>
            `;
              })
              .join('');

      listEl.querySelectorAll<HTMLElement>('[data-pick-local-map]').forEach((el) => {
        el.addEventListener('mouseenter', () => scheduleHoverPreview(el.dataset.pickLocalMap!));
        el.onclick = () => selectLocalMap(el.dataset.pickLocalMap!, el.dataset.pickLocalName || '');
      });
    };

    const unsub = subscribeHdPreview((donePath) => {
      if (donePath === previewPath) renderPreviewPane(false);
      else if (root.querySelector('[data-pick-local-map]')) renderLocalList();
      renderRecentStrip();
    });
    activeModalCleanup = () => {
      unsub();
      if (hoverTimer != null) clearTimeout(hoverTimer);
    };

    renderRecentStrip();
    renderLocalList();
    renderPreviewPane(true);
    root.querySelector<HTMLInputElement>('#mp-local-search')?.addEventListener('input', (e) => {
      searchQ = (e.target as HTMLInputElement).value;
      renderLocalList();
      renderPreviewPane(false);
    });
    root.querySelector<HTMLSelectElement>('#mp-sort')?.addEventListener('change', (e) => {
      state.roomMapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
      renderLocalList();
      renderPreviewPane(false);
    });
  } else {
    root.querySelectorAll<HTMLElement>('[data-pick-map]').forEach((el) => {
      el.onclick = () => useMapInRoom(el.dataset.pickMap!);
    });
  }
  root.querySelector('#mp-browse-file')?.addEventListener('click', async () => {
    const picked = await pickMapFileDialog();
    if (picked) {
      selectLocalMap(picked, picked);
    }
  });
  root.querySelector('#mp-gen-random')?.addEventListener('click', () => {
    closeModal();
    openRandomMapModal('', 'room');
  });
}

function openLaunchMatchModal(custom?: { title: string; subtitle: string }): void {
  const r = state.activeRoom;
  if (state.online.room.localMapPath) {
    recordRecentMap(state.online.room.localMapPath);
  }
  const title = custom?.title || `${L('STARTING ', '正在启动：', 'STARTE ', 'กำลังเริ่ม ', 'ĐANG MỞ ')}${localizeRoomTitle(r.name, r.nameZh, r.nameDe)}`;
  const sub = custom?.subtitle || `${mapText(r.mapId).name} · ${r.seats.length} ${L('participants', '名玩家', 'Teilnehmer', 'ผู้เข้าร่วม', 'người tham gia')}`;
  const canLaunchLocal = isTauriRuntime() && Boolean(state.engine.veraBin && state.engine.ra2Dir);

  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-full max-w-md overflow-hidden">
      <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
        <div><h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(title)}</h2><p class="text-xs text-[#92bae4]">${esc(sub)}</p></div>
        <button id="lm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="p-5 space-y-2.5 text-xs">
        <div class="recessed-panel rounded-[2px] p-3 flex justify-between"><span>1. ${esc(L('Verify rules & map digest', '校验规则集与地图摘要', 'Regelwerk & Karten-Digest prüfen', 'ตรวจสอบชุดกติกาและแฮชแผนที่', 'Xác minh bộ luật & mã băm bản đồ'))}</span><span class="font-mono text-[#5ef0a2]">✓</span></div>
        <div id="ls-2" class="recessed-panel rounded-[2px] p-3 flex justify-between"><span>2. ${esc(L('Write spawn.ini & relay config', '写入 spawn.ini 与配置', 'spawn.ini & Relay-Konfiguration schreiben', 'เขียนไฟล์ spawn.ini และค่ารีเลย์', 'Ghi spawn.ini & cấu hình relay'))}</span><span class="font-mono text-[#72c4ff]">…</span></div>
        <div id="ls-3" class="recessed-panel rounded-[2px] p-3 flex justify-between opacity-50"><span>3. ${esc(L('Launch vera20k -SPAWN', '启动引擎 vera20k -SPAWN', 'Engine vera20k -SPAWN starten', 'เริ่มเอนจิน vera20k -SPAWN', 'Khởi chạy vera20k -SPAWN'))}</span><span class="font-mono text-[#82a8d2]">—</span></div>
        <div class="flex justify-end gap-2 pt-2">
          ${canLaunchLocal ? `<button id="lm-real-spawn" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Launch Local -SPAWN', '立即本地启动 (-SPAWN)', 'Lokal starten (-SPAWN)', 'เริ่มเกมในเครื่อง (-SPAWN)', 'Chạy cục bộ (-SPAWN)'))}</button>` : `<button id="lm-config-btn" class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Set VERA20k Path', '配置 VERA20k 路径', 'VERA20k-Pfad festlegen', 'ตั้งค่าเส้นทาง VERA20k', 'Chọn đường dẫn VERA20k'))}</button>`}
          <button id="lm-close-btn" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.close)}</button>
        </div>
      </div>
    </div>
  `);
  root.querySelector('#lm-close')?.addEventListener('click', closeModal);
  root.querySelector('#lm-close-btn')?.addEventListener('click', closeModal);
  root.querySelector('#lm-real-spawn')?.addEventListener('click', () => {
    closeModal();
    void triggerRealSkirmishLaunch();
  });
  root.querySelector('#lm-config-btn')?.addEventListener('click', () => {
    closeModal();
    openAccountModal();
  });

  setTimeout(() => {
    const a = document.getElementById('ls-2');
    const b = document.getElementById('ls-3');
    if (!a || !b) return;
    a.lastElementChild!.className = 'font-mono text-[#5ef0a2]';
    a.lastElementChild!.textContent = '19ms ✓';
    b.classList.remove('opacity-50');
    b.lastElementChild!.className = 'font-mono text-[#fbbf24]';
    b.lastElementChild!.textContent = L('READY ✓', '就绪 ✓', 'BEREIT ✓', 'พร้อม ✓', 'SẴN SÀNG ✓');
  }, 550);
}

function openWatchLaunchModal(id: string): void {
  const w =
    getDisplayLobbies().find((x) => x.id === id) ||
    getDisplayLobbies().find((x) => x.status === 'watch') ||
    state.rooms.find((x) => x.status === 'watch')!;
  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-full max-w-md overflow-hidden">
      <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(L('Watch Relay Stream', '连接中继观战流', 'Relay-Stream ansehen', 'เชื่อมต่อสตรีมชมสด', 'Xem luồng Relay trực tiếp'))}</h2>
        <button id="wm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="p-5 space-y-3 text-xs">
        <div class="recessed-panel rounded-[2px] p-3 space-y-1.5">
          <div class="font-bold text-white text-sm">${esc(localizeRoomTitle(w.name, w.nameZh, w.nameDe))}</div>
          ${w.rawMapName ? `<div class="flex justify-between text-[#96bce6]"><span>${esc(L('Map', '地图', 'Karte', 'แผนที่', 'Bản đồ'))}</span><span class="font-mono text-white">${esc(w.rawMapName)}</span></div>` : ''}
          <div class="flex justify-between text-[#96bce6]"><span>${esc(L('Relay Ticket', '中继票据', 'Relay-Ticket', 'ตั๋วรีเลย์', 'Vé Relay'))}</span><span class="font-mono text-white">${esc(L('Protocol v4 WatchGrant', '协议 v4 WatchGrant', 'Protokoll v4 WatchGrant', 'โปรโตคอล v4 WatchGrant', 'Giao thức v4 WatchGrant'))}</span></div>
          <div class="flex justify-between text-[#96bce6]"><span>${esc(L('Delay', '延迟', 'Verzögerung', 'ดีเลย์', 'Độ trễ'))}</span><span class="font-mono text-white">${w.delaySeconds === 0 ? '0s' : `${w.delaySeconds ?? 120}s`}</span></div>
        </div>
        <div class="flex items-center justify-end gap-2">
          <button id="wm-close-btn" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.close)}</button>
          ${
            isTauriRuntime()
              ? `<button id="wm-launch-btn" class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(tr().watch.watchBtn)}</button>`
              : ''
          }
        </div>
      </div>
    </div>
  `);
  root.querySelector('#wm-close')?.addEventListener('click', closeModal);
  root.querySelector('#wm-close-btn')?.addEventListener('click', closeModal);
  root.querySelector('#wm-launch-btn')?.addEventListener('click', () => {
    closeModal();
    void triggerRealWatchMatch(w.id);
  });
}

function openPlayerCard(name: string): void {
  const ou = tr().onlineUi;

  if (isTauriRuntime()) {
    const lad = lookupLadderEntry(name);
    const isBuddy = state.online.buddies.has(name);
    const renderProfileBody = (prof: LobbyPlayerProfile | null, loading: boolean, errMsg?: string) => {
      const badgeInfo =
        prof?.badge != null
          ? badgeFromIndex(prof.badge)
          : prof?.os != null
            ? badgeFromOs(prof.os, prof.rank)
            : lad?.badge
              ? resolveRankBadge(lad.badge)
              : RANK_BADGES[0];
      const osVal = prof?.os ?? lad?.os ?? null;
      const rankVal = prof?.rank ?? (lad && lad.rank > 0 ? lad.rank : null);
      const wins = prof?.wins ?? lad?.wins ?? 0;
      const losses = prof?.losses ?? lad?.losses ?? 0;
      const recentGames = prof?.games?.slice(0, 4) || [];
      const pastSeasons = prof?.seasons?.slice(0, 3) || [];
      const prog = computeRankProgress(osVal, badgeInfo, rankVal);
      return `
        <div class="glass-modal rounded-[4px] w-[min(94vw,470px)] max-h-[88vh] flex flex-col overflow-hidden">
          <div class="shrink-0 px-5 py-4 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
            <div class="flex items-center gap-3 min-w-0">
              ${renderRankBadgeSvg(badgeInfo, 40, { lang: state.lang, className: 'rank-badge-hero' })}
              <div class="min-w-0">
                <div class="font-bold text-base text-white truncate">${esc(name)}</div>
                <div class="text-xs text-[#92bae4] truncate">${esc(rankBadgeLabel(badgeInfo, state.lang))} · ${esc(lobbyHostLabel())}</div>
              </div>
            </div>
            <button id="pc-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
          </div>
          <div class="p-5 space-y-4 text-xs overflow-y-auto min-h-0">
            <div class="grid grid-cols-3 gap-2 text-center">
              <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">OS</div><div class="font-mono text-sm font-bold text-[#7cc8ff] mt-0.5">${osVal != null ? osVal.toFixed(1) : '—'}</div></div>
              <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('RANK', '排名', 'RANG', 'อันดับ', 'HẠNG'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${rankVal ? `#${rankVal}` : '—'}</div></div>
              <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('W – L', '胜 – 负', 'S – N', 'ชนะ – แพ้', 'T – B'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${wins}–${losses}</div></div>
            </div>
            ${
              osVal != null
                ? `<div class="space-y-1">
                    <div class="flex items-center justify-between text-[11px] text-[#92bae4]">
                      <span>${esc(L(prog.summaryEn, prog.summaryZh, prog.summaryDe, prog.summaryTh, prog.summaryVi))}</span>
                      <span class="font-mono text-[#7cc8ff]">${prog.progressPct}%</span>
                    </div>
                    <div class="h-1.5 rounded-full bg-[#050e1e] border border-[#52a0f2]/20 overflow-hidden">
                      <div class="h-full rounded-full bg-gradient-to-r from-[#247be8] to-[#7ad4ff]" style="width:${prog.progressPct}%"></div>
                    </div>
                  </div>`
                : ''
            }
            ${
              loading
                ? `<div class="text-center text-[#84b0dc] py-2 font-mono">${esc(L('Loading live profile…', '正在从 Cloudflare 获取档案…', 'Lade Live-Profil…', 'กำลังโหลดโปรไฟล์สด…', 'Đang tải hồ sơ trực tiếp…'))}</div>`
                : errMsg
                  ? `<div class="text-center text-[#84b0dc] py-1">${esc(errMsg)}</div>`
                  : recentGames.length > 0
                    ? `<div class="space-y-1.5">
                        <div class="text-[11px] font-semibold uppercase tracking-wider text-[#8cb2dc]">${esc(L('Recent Ranked Games', '最近排位对局', 'Letzte Ranglistenspiele', 'แมตช์จัดอันดับล่าสุด', 'Trận xếp hạng gần đây'))}</div>
                        ${recentGames
                          .map(
                            (g) => `
                          <div class="recessed-panel rounded-[2px] px-2.5 py-1.5 flex items-center justify-between">
                            <span class="truncate text-[#dbeeff] max-w-[200px]">${esc(g.map || localizeGameModeLabel(g.mode))}</span>
                            <span class="font-mono ${g.won ? 'text-[#5ef0a2]' : 'text-[#f87171]'}">${esc(g.won ? L('WIN', '胜', 'SIEG', 'ชนะ', 'THẮNG') : L('LOSS', '负', 'NIED.', 'แพ้', 'THUA'))} ${g.change >= 0 ? `+${g.change.toFixed(1)}` : g.change.toFixed(1)}</span>
                          </div>
                        `
                          )
                          .join('')}
                      </div>`
                    : ''
            }
            ${
              pastSeasons.length > 0
                ? `<div class="space-y-1.5">
                    <div class="text-[11px] font-semibold uppercase tracking-wider text-[#8cb2dc]">${esc(L('Past Seasons', '历史赛季', 'Vergangene Saisons', 'ซีซันที่ผ่านมา', 'Các mùa trước'))}</div>
                    ${pastSeasons
                      .map((s) => {
                        const sb = badgeFromIndex(s.badge);
                        return `
                          <div class="recessed-panel rounded-[2px] px-2.5 py-1.5 flex items-center justify-between gap-2">
                            <span class="flex items-center gap-1.5 min-w-0">
                              ${renderRankBadgeSvg(sb, 18, { lang: state.lang })}
                              <span class="font-semibold text-white">S${s.season}</span>
                              <span class="text-[#92bae4] truncate">${esc(rankBadgeLabel(sb, state.lang))}</span>
                            </span>
                            <span class="font-mono text-[#7cc8ff] shrink-0">#${s.rank} · ${s.os.toFixed(1)}</span>
                          </div>
                        `;
                      })
                      .join('')}
                  </div>`
                : ''
            }
            <div class="flex gap-2">
              <button id="pc-buddy" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(isBuddy ? ou.removeBuddy : ou.addBuddy)}</button>
              <button id="pc-locate" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(L('Locate', '定位房间', 'Orten', 'ค้นหาห้อง', 'Định vị'))}</button>
              <button id="pc-msg" class="btn-cobalt flex-1 h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Message', '发送私信', 'Nachricht', 'ส่งข้อความ', 'Nhắn tin'))}</button>
            </div>
          </div>
        </div>
      `;
    };

    const wireCardActions = (rootEl: HTMLElement) => {
      rootEl.querySelector('#pc-close')?.addEventListener('click', closeModal);
      rootEl.querySelector('#pc-buddy')?.addEventListener('click', () => {
        if (!state.online.connected) {
          openOnlineAuthModal();
          return;
        }
        const op = state.online.buddies.has(name) ? 'remove_buddy' : 'add_buddy';
        void sendLobbyCommand(op, { name })
          .then((ev) => {
            applyLobbyEvents(ev);
            if (op === 'add_buddy') state.online.buddies.add(name);
            else state.online.buddies.delete(name);
            closeModal();
            renderAll();
          })
          .catch((e) => showToast(String(e), 'warning'));
      });
      rootEl.querySelector('#pc-locate')?.addEventListener('click', () => {
        if (!state.online.connected) {
          openOnlineAuthModal();
          return;
        }
        closeModal();
        void sendLobbyCommand('locate', { name })
          .then((ev) => applyLobbyEvents(ev))
          .catch((e) => showToast(String(e), 'warning'));
      });
      rootEl.querySelector('#pc-msg')?.addEventListener('click', () => {
        closeModal();
        toggleChatDrawer(true);
        const inp = document.getElementById('bottom-chat-input') as HTMLInputElement | null;
        if (inp) {
          inp.value = `/page ${name} `;
          inp.focus();
        }
      });
    };

    const modalSession = createModalSession();
    const root = modalSession.open(renderProfileBody(null, true));
    wireCardActions(root);

    void fetchLobbyPlayerProfile(state.online.lobbyUrl, name)
      .then((prof) => {
        if (!modalSession.isActive()) return;
        root.innerHTML = renderProfileBody(prof, false);
        wireCardActions(root);
      })
      .catch(() => {
        if (!modalSession.isActive()) return;
        root.innerHTML = renderProfileBody(
          null,
          false,
          L(
            'No ranked profile yet (guest or unranked account).',
            '暂无排位历史记录（访客或未定级账号）',
            'Noch kein Ranglistenprofil (Gast- oder unbewertetes Konto).'
          ,
            'ยังไม่มีประวัติจัดอันดับ (ผู้เยี่ยมชมหรือบัญชียังไม่จัดอันดับ)',
            'Chưa có hồ sơ xếp hạng (tài khoản khách hoặc chưa đấu hạng).'
          )
        );
        wireCardActions(root);
      });
    return;
  }

  const p = state.onlinePlayers.find((x) => x.name.toLowerCase() === name.toLowerCase()) || {
    name,
    os: 30,
    badge: 'Major',
    rank: 94,
    wins: 12,
    losses: 10,
    region: 'EU',
    buddy: false,
  };
  const demoBadgeInfo = resolveRankBadge(p.badge);
  const demoProg = computeRankProgress(p.os, demoBadgeInfo, p.rank);
  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-full max-w-sm overflow-hidden">
      <div class="px-5 py-4 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
        <div class="flex items-center gap-3 min-w-0">${renderRankBadgeSvg(demoBadgeInfo, 40, { lang: state.lang, className: 'rank-badge-hero' })}<div class="min-w-0"><div class="font-bold text-base text-white truncate">${esc(p.name)}</div><div class="text-xs text-[#92bae4] truncate">${esc(rankBadgeLabel(demoBadgeInfo, state.lang))} · ${esc(p.region)}</div></div></div>
        <button id="pc-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="p-5 space-y-4 text-xs">
        <div class="grid grid-cols-3 gap-2 text-center">
          <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">OS</div><div class="font-mono text-sm font-bold text-[#7cc8ff] mt-0.5">${p.os.toFixed(1)}</div></div>
          <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('RANK', '排名', 'RANG', 'อันดับ', 'HẠNG'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">#${p.rank}</div></div>
          <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('W – L', '胜 – 负', 'S – N', 'ชนะ – แพ้', 'T – B'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${p.wins}–${p.losses}</div></div>
        </div>
        <div class="space-y-1">
          <div class="flex items-center justify-between text-[11px] text-[#92bae4]">
            <span>${esc(L(demoProg.summaryEn, demoProg.summaryZh, demoProg.summaryDe, demoProg.summaryTh, demoProg.summaryVi))}</span>
            <span class="font-mono text-[#7cc8ff]">${demoProg.progressPct}%</span>
          </div>
          <div class="h-1.5 rounded-full bg-[#050e1e] border border-[#52a0f2]/20 overflow-hidden">
            <div class="h-full rounded-full bg-gradient-to-r from-[#247be8] to-[#7ad4ff]" style="width:${demoProg.progressPct}%"></div>
          </div>
        </div>
        <div class="flex gap-2">
          <button id="pc-buddy" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(p.buddy ? L('Remove Buddy', '移除好友', 'Freund entfernen', 'ลบเพื่อน', 'Xóa bạn bè') : L('Add Buddy', '加为好友', 'Freund hinzufügen', 'เพิ่มเพื่อน', 'Thêm bạn bè'))}</button>
          <button id="pc-msg" class="btn-cobalt flex-1 h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Message', '发送私信', 'Nachricht', 'ส่งข้อความ', 'Nhắn tin'))}</button>
        </div>
      </div>
    </div>
  `);
  root.querySelector('#pc-close')?.addEventListener('click', closeModal);
  root.querySelector('#pc-buddy')?.addEventListener('click', () => {
    const found = state.onlinePlayers.find((x) => x.name.toLowerCase() === name.toLowerCase());
    if (found) found.buddy = !found.buddy;
    closeModal();
    renderAll();
  });
  root.querySelector('#pc-msg')?.addEventListener('click', () => {
    closeModal();
    toggleChatDrawer(true);
  });
}

function openOnlineAuthModal(
  initialTab: 'signin' | 'register' | 'forgot' | 'manage' = 'signin',
  prefillUser = '',
  inlineMsg: { tone: 'error' | 'ok'; text: string } | null = null,
  initialDeleteMode: 'password' | 'code' = 'password'
): void {
  const ou = tr().onlineUi;
  const session = createModalSession();
  let tab = initialTab;
  let deleteMode: 'password' | 'code' = initialDeleteMode;
  let busyAction: null | 'forgot' | 'reset' | 'rename' | 'delete-code' | 'delete' = null;
  let suppressPendingHostClear = false;
  const initialRegisteredNick =
    state.online.connected && !state.user.isGuest ? state.online.nickname || '' : '';
  const initialRemName = state.online.remembered?.name || '';
  const initialIsEmail = prefillUser.includes('@');
  let signInUserDraft: string | null = initialIsEmail ? '' : prefillUser || null;
  let regUserDraft = initialIsEmail ? '' : prefillUser;
  let forgotIdDraft = prefillUser || initialRegisteredNick || initialRemName;
  let resetCodeDraft = '';
  let resetPassDraft = '';
  let renameUserDraft = (initialIsEmail ? '' : prefillUser) || initialRegisteredNick || initialRemName;
  let renameNewUserDraft = '';
  let renamePassDraft = '';
  let deleteIdDraft = prefillUser || initialRegisteredNick || initialRemName;
  let deletePassDraft = '';
  let deleteCodeDraft = '';

  const renderModal = (msg: { tone: 'error' | 'ok'; text: string } | null) => {
    const rem = state.online.remembered;
    const isGuestConnected = state.online.connected && state.user.isGuest;
    const isBusy = busyAction !== null;
    const signInUserVal =
      signInUserDraft !== null ? signInUserDraft : rem?.name || state.user.name;
    suppressPendingHostClear = true;
    const root = session.open(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,820px)] max-h-[88vh] md:min-h-[min(500px,82vh)] flex flex-col md:flex-row overflow-hidden">
        ${renderVeraOnlineCoverPanelHtml({
          imgId: 'auth-cover-art',
          captionId: 'auth-cover-caption',
          panelClass: 'h-44 md:h-auto md:w-[276px] lg:w-[336px]',
        })}
        <div class="flex-1 min-w-0 flex flex-col min-h-0">
          <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-2">
            <div class="min-w-0">
              <h2 class="font-bold text-sm uppercase tracking-wider text-white truncate">${esc(ou.authTitle)}</h2>
              <div class="text-[11px] font-mono text-[#7cb8ff] truncate">${esc(lobbyHostLabel())} · ${esc(L('Protocol v4', '协议 v4', 'Protokoll v4', 'โปรโตคอล v4', 'Giao thức v4'))}</div>
            </div>
            <button id="auth-close" class="text-[#82a8d4] hover:text-white cursor-pointer shrink-0">✕</button>
          </div>
          <div class="p-5 space-y-4 text-xs overflow-y-auto flex-1 min-h-0">
          ${
            state.online.connected
              ? `<div class="recessed-panel rounded-[2px] p-3.5 space-y-2 border border-[#36e388]/40">
                  <div class="flex items-center justify-between gap-2">
                    <div class="flex items-center gap-2">
                      <span class="w-2 h-2 rounded-full bg-[#36e388] live-dot text-[#36e388]"></span>
                      <span class="font-bold text-sm text-white">${esc(state.online.nickname || state.user.name)}</span>
                      <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] bg-[#0e3622] text-[#5ef0a2]">${esc(
                        state.online.streamMode === 'ws' ? ou.connectedWs : ou.connectedPoll
                      )}</span>
                    </div>
                    <button id="auth-signout-btn" ${isBusy ? 'disabled' : ''} class="btn-steel h-7 px-3 rounded-[2px] text-[#fecaca] border-[#f87171]/50 hover:bg-[#52181d] font-semibold uppercase cursor-pointer">${esc(ou.signOutBtn)}</button>
                  </div>
                  ${state.online.motd ? `<div class="text-[#9ec4ea] pt-1 border-t border-[#52a0f2]/20">${esc(state.online.motd)}</div>` : ''}
                </div>`
              : ''
          }

          <div class="grid grid-cols-4 gap-1">
            <button data-auth-tab="signin" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'signin' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabSignIn)}</button>
            <button data-auth-tab="register" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'register' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabRegister)}</button>
            <button data-auth-tab="forgot" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'forgot' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabForgot)}</button>
            <button data-auth-tab="manage" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'manage' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Account', '账号管理', 'Konto', 'บัญชี', 'Tài khoản'))}</button>
          </div>

          ${
            msg
              ? `<div class="px-3 py-2 rounded-[2px] border text-xs ${
                  msg.tone === 'ok'
                    ? 'bg-[#0b2a1c]/80 border-[#36e388]/50 text-[#7ff4b4]'
                    : 'bg-[#331015]/85 border-[#f87171]/55 text-[#fecaca]'
                }">${esc(msg.text)}</div>`
              : ''
          }

          ${
            tab === 'signin'
              ? `
                ${
                  rem && rem.hasToken && !state.online.connected
                    ? `<div class="recessed-panel rounded-[2px] p-2.5 flex items-center justify-between gap-2">
                        <button id="auth-remembered-btn" class="btn-amber flex-1 h-8 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${esc(ou.rememberedBtn(rem.name))}</button>
                        <button id="auth-forget-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-[#9ec4ea] cursor-pointer">${esc(ou.forgetBtn)}</button>
                      </div>`
                    : ''
                }
                <form id="auth-signin-form" class="space-y-3">
                  <div>
                    <label class="block text-[#94bce6] mb-1">${esc(ou.usernameLabel)}</label>
                    <input id="auth-user" value="${esc(signInUserVal)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                  </div>
                  <div>
                    <label class="block text-[#94bce6] mb-1">${esc(ou.passwordLabel)}</label>
                    <input id="auth-pass" type="password" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                  </div>
                  <label class="flex items-center gap-2 text-[#cfe6ff] cursor-pointer">
                    <input id="auth-remember" type="checkbox" checked class="accent-[#3698ff]" />
                    <span>${esc(ou.rememberLabel)}</span>
                  </label>
                  <button type="submit" ${state.online.signInBusy ? 'disabled' : ''} class="btn-amber w-full h-9 rounded-[2px] font-bold uppercase cursor-pointer">${esc(state.online.signInBusy ? ou.connectingLabel : ou.signInBtn)}</button>
                </form>
                <div class="pt-3 border-t border-[#52a0f2]/25 space-y-2">
                  <div class="flex gap-2">
                    <input id="auth-guest-name" value="${esc(state.user.name)}" placeholder="${esc(L('Guest nickname', '访客昵称', 'Gast-Spitzname', 'ชื่อผู้เยี่ยมชม', 'Tên khách'))}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                    <button id="auth-guest-btn" ${state.online.signInBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(ou.playAsGuestBtn)}</button>
                  </div>
                </div>
              `
              : tab === 'register'
                ? `
                  <form id="auth-reg-form" class="space-y-2.5">
                    <div>
                      <label class="block text-[#94bce6] mb-1">${esc(ou.usernameLabel)}</label>
                      <input id="reg-user" value="${esc(regUserDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                    </div>
                    <div>
                      <label class="block text-[#94bce6] mb-1">${esc(ou.emailLabel)}</label>
                      <input id="reg-email" type="email" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                    </div>
                    <div>
                      <label class="block text-[#94bce6] mb-1">${esc(ou.passwordLabel)}</label>
                      <input id="reg-pass" type="password" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                    </div>
                    <button type="submit" class="btn-cobalt w-full h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(ou.sendCodeBtn)}</button>
                  </form>
                  <form id="auth-verify-form" class="pt-3 border-t border-[#52a0f2]/25 space-y-2">
                    <div class="flex gap-2">
                      <input id="ver-code" placeholder="${esc(ou.codeLabel)}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                      <button type="submit" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(ou.verifyBtn)}</button>
                    </div>
                  </form>
                `
                : tab === 'forgot'
                  ? `
                    <form id="auth-forgot-form" class="space-y-2.5">
                      <div>
                        <label class="block text-[#94bce6] mb-1">${esc(L('Username or registered email', '用户名或注册邮箱', 'Benutzername oder E-Mail-Adresse', 'ชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Tên người dùng hoặc email đã đăng ký'))}</label>
                        <div class="flex gap-2">
                          <input id="fg-user" value="${esc(forgotIdDraft)}" placeholder="${esc(L('Username or email@example.com', '用户名或注册邮箱', 'Benutzername oder E-Mail', 'ชื่อผู้ใช้หรืออีเมล', 'Tên người dùng hoặc email'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                          <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-3 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'forgot' ? L('Sending…', '发送中…', 'Sendet…', 'กำลังส่ง…', 'Đang gửi…') : ou.sendCodeBtn)}</button>
                        </div>
                      </div>
                    </form>
                    <form id="auth-reset-form" class="pt-3 border-t border-[#52a0f2]/25 space-y-2.5">
                      <div>
                        <label class="block text-[#94bce6] mb-1">${esc(ou.codeLabel)}</label>
                        <input id="rs-code" value="${esc(resetCodeDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                      </div>
                      <div>
                        <label class="block text-[#94bce6] mb-1">${esc(ou.newPasswordLabel)}</label>
                        <input id="rs-pass" type="password" value="${esc(resetPassDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                      </div>
                      <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-amber w-full h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(busyAction === 'reset' ? L('Resetting…', '重置中…', 'Setzt zurück…', 'กำลังรีเซ็ต…', 'Đang đặt lại…') : ou.resetBtn)}</button>
                    </form>
                  `
                  : `
                    ${
                      isGuestConnected
                        ? `<div class="px-3 py-2 rounded-[2px] border border-[#52a0f2]/35 bg-[#091c38]/75 text-[#b6d7f8]">${esc(
                            L(
                              'You are signed in as a Guest (no registered account). You can still rename or delete an existing registered account below.',
                              '当前为访客登录（无注册账号）。你仍可在下方管理或删除已有的注册账号。',
                              'Du bist als Gast angemeldet (kein registriertes Konto). Du kannst unten trotzdem ein bestehendes Konto verwalten oder löschen.',
                              'คุณกำลังเข้าสู่ระบบแบบผู้เยี่ยมชม (ไม่มีบัญชีลงทะเบียน) แต่ยังสามารถจัดการหรือลบบัญชีที่ลงทะเบียนไว้ด้านล่างได้',
                              'Bạn đang đăng nhập dạng Khách (chưa có tài khoản đăng ký). Bạn vẫn có thể quản lý hoặc xóa tài khoản đã đăng ký bên dưới.'
                            )
                          )}</div>`
                        : ''
                    }
                    <form id="auth-rename-form" class="space-y-2">
                      <div class="font-semibold uppercase tracking-wider text-[11px] text-[#7cc4ff]">${esc(
                        L('Rename Account (once per 30 days)', '更改用户名（每 30 天限一次）', 'Konto umbenennen (1× alle 30 Tage)', 'เปลี่ยนชื่อบัญชี (1 ครั้งต่อ 30 วัน)', 'Đổi tên tài khoản (1 lần / 30 ngày)')
                      )}</div>
                      <div class="grid grid-cols-2 gap-2">
                        <input id="rn-user" value="${esc(renameUserDraft)}" placeholder="${esc(L('Current username', '当前用户名', 'Aktueller Benutzername', 'ชื่อผู้ใช้ปัจจุบัน', 'Tên người dùng hiện tại'))}" required class="sc-input h-8 px-2.5 rounded-[2px] text-xs" />
                        <input id="rn-new-user" value="${esc(renameNewUserDraft)}" placeholder="${esc(L('New username', '新用户名', 'Neuer Benutzername', 'ชื่อผู้ใช้ใหม่', 'Tên người dùng mới'))}" required class="sc-input h-8 px-2.5 rounded-[2px] text-xs" />
                      </div>
                      <div class="flex gap-2">
                        <input id="rn-pass" type="password" value="${esc(renamePassDraft)}" placeholder="${esc(ou.passwordLabel)}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                        <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-3.5 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'rename' ? L('Renaming…', '改名中…', 'Benennt um…', 'กำลังเปลี่ยนชื่อ…', 'Đang đổi tên…') : L('Rename', '改名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}</button>
                      </div>
                    </form>
                    <form id="auth-delete-form" class="pt-3 border-t border-[#f87171]/30 space-y-2.5">
                      <div class="flex flex-wrap items-center justify-between gap-2">
                        <div class="font-semibold uppercase tracking-wider text-[11px] text-[#fca5a5]">${esc(
                          L('Delete Account Permanently', '永久删除账号（不可恢复）', 'Konto dauerhaft löschen', 'ลบบัญชีอย่างถาวร', 'Xóa vĩnh viễn tài khoản')
                        )}</div>
                        <div class="inline-flex items-center gap-1" role="group" aria-label="${esc(L('Deletion verification method', '删除验证方式', 'Löschbestätigung', 'วิธียืนยันการลบบัญชี', 'Cách xác minh xóa tài khoản'))}">
                          <button type="button" data-del-mode="password" ${isBusy ? 'disabled' : ''} aria-pressed="${deleteMode === 'password'}" class="h-6 px-2 rounded-[2px] text-[10px] font-semibold uppercase cursor-pointer ${deleteMode === 'password' ? 'btn-cobalt' : 'btn-steel'}">${esc(L('Password', '密码验证', 'Passwort', 'รหัสผ่าน', 'Mật khẩu'))}</button>
                          <button type="button" data-del-mode="code" ${isBusy ? 'disabled' : ''} aria-pressed="${deleteMode === 'code'}" class="h-6 px-2 rounded-[2px] text-[10px] font-semibold uppercase cursor-pointer ${deleteMode === 'code' ? 'btn-amber' : 'btn-steel'}">${esc(L('Forgot Password? (Email Code)', '忘记密码？邮箱验证码', 'Passwort vergessen? (E-Mail-Code)', 'ลืมรหัสผ่าน? (รหัสอีเมล)', 'Quên mật khẩu? (Mã email)'))}</button>
                        </div>
                      </div>
                      <input id="del-id" value="${esc(deleteIdDraft)}" placeholder="${esc(L('Username or registered email', '用户名或注册邮箱', 'Benutzername oder E-Mail-Adresse', 'ชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Tên người dùng hoặc email đã đăng ký'))}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                      ${
                        deleteMode === 'password'
                          ? `<div class="flex gap-2">
                              <input id="del-pass" type="password" value="${esc(deletePassDraft)}" placeholder="${esc(L('Current password', '当前密码', 'Aktuelles Passwort', 'รหัสผ่านปัจจุบัน', 'Mật khẩu hiện tại'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                              <button id="del-submit-btn" type="submit" ${isBusy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-[#fecaca] border-[#f87171]/60 hover:bg-[#52181d] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete' ? L('Deleting…', '删除中…', 'Löscht…', 'กำลังลบ…', 'Đang xóa…') : L('Delete', '删除账号', 'Löschen', 'ลบบัญชี', 'Xóa'))}</button>
                            </div>`
                          : `<div class="space-y-2">
                              <div class="flex items-center justify-between gap-2 text-[11px] text-[#9cc6ee]">
                                <span>${esc(L('Send a 6-digit deletion code to the account email, then enter it below.', '向账号邮箱发送 6 位删除验证码，然后在下方输入。', 'Sende einen 6-stelligen Löschcode an die Konto-E-Mail und gib ihn unten ein.', 'ส่งรหัสลบบัญชี 6 หลักไปยังอีเมลของบัญชี แล้วกรอกด้านล่าง', 'Gửi mã xóa 6 chữ số tới email tài khoản, sau đó nhập bên dưới.'))}</span>
                                <button type="button" id="del-send-code-btn" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-7 px-2.5 rounded-[2px] text-[11px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete-code' ? L('Sending…', '发送中…', 'Sendet…', 'กำลังส่ง…', 'Đang gửi…') : L('Send Code', '发送验证码', 'Code senden', 'ส่งรหัส', 'Gửi mã'))}</button>
                              </div>
                              <div class="flex gap-2">
                                <input id="del-code" value="${esc(deleteCodeDraft)}" placeholder="${esc(L('6-digit deletion code', '6 位删除验证码', '6-stelliger Löschcode', 'รหัสลบบัญชี 6 หลัก', 'Mã xóa 6 chữ số'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                                <button id="del-submit-btn" type="submit" ${isBusy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-[#fecaca] border-[#f87171]/60 hover:bg-[#52181d] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete' ? L('Deleting…', '删除中…', 'Löscht…', 'กำลังลบ…', 'Đang xóa…') : L('Delete', '删除账号', 'Löschen', 'ลบบัญชี', 'Xóa'))}</button>
                              </div>
                            </div>`
                      }
                    </form>
                  `
          }
          </div>
        </div>
      </div>
    `);
    suppressPendingHostClear = false;
    activeModalCleanup = () => {
      if (!suppressPendingHostClear && !state.online.connected) {
        state.pendingHostMap = null;
        state.pendingDeepLink = null;
      }
    };

    root.querySelector('#auth-close')?.addEventListener('click', closeModal);
    root.querySelector('#auth-signout-btn')?.addEventListener('click', async () => {
      if (busyAction) return;
      await performSignOut();
      if (!session.isActive()) return;
      openOnlineAuthModal('signin');
    });
    root.querySelectorAll<HTMLButtonElement>('[data-auth-tab]').forEach((btn) => {
      btn.onclick = () => {
        if (busyAction) return;
        tab = btn.dataset.authTab as 'signin' | 'register' | 'forgot' | 'manage';
        renderModal(null);
      };
    });
    root.querySelector('#auth-remembered-btn')?.addEventListener('click', async () => {
      const err = await performSignIn({ mode: 'remembered', remember: true });
      if (!session.isActive()) return;
      if (!err) closeModal();
      else renderModal({ tone: 'error', text: err });
    });
    root.querySelector('#auth-forget-btn')?.addEventListener('click', async () => {
      await forgetRememberedAccount(state.online.lobbyUrl).catch(() => {});
      state.online.remembered = null;
      if (!session.isActive()) return;
      suppressPendingHostClear = true;
      openOnlineAuthModal('signin');
    });
    root.querySelector('#auth-signin-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const user = (root.querySelector('#auth-user') as HTMLInputElement).value.trim();
      const pass = (root.querySelector('#auth-pass') as HTMLInputElement).value;
      const remember = (root.querySelector('#auth-remember') as HTMLInputElement).checked;
      signInUserDraft = user;
      const err = await performSignIn({ mode: 'password', nickname: user, password: pass, remember });
      if (!session.isActive()) return;
      if (!err) closeModal();
      else renderModal({ tone: 'error', text: err });
    });
    root.querySelector('#auth-guest-btn')?.addEventListener('click', async () => {
      const guestName = (root.querySelector('#auth-guest-name') as HTMLInputElement).value.trim();
      const err = await performSignIn({ mode: 'guest', nickname: guestName || state.user.name });
      if (!session.isActive()) return;
      if (!err) closeModal();
      else renderModal({ tone: 'error', text: err });
    });
    root.querySelector('#auth-reg-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const user = (root.querySelector('#reg-user') as HTMLInputElement).value.trim();
      const email = (root.querySelector('#reg-email') as HTMLInputElement).value.trim();
      const pass = (root.querySelector('#reg-pass') as HTMLInputElement).value;
      regUserDraft = user;
      try {
        await registerLobbyAccount(state.online.lobbyUrl, user, email, pass);
        if (!session.isActive()) return;
        renderModal({
          tone: 'ok',
          text: L(
            'Verification code sent to your email. Enter it below to verify.',
            '验证码已发送至邮箱，请在下方输入验证码完成注册。',
            'Bestätigungscode per E-Mail gesendet. Gib ihn unten ein, um das Konto zu bestätigen.'
          ,
            'ส่งรหัสยืนยันไปยังอีเมลของคุณแล้ว กรุณากรอกด้านล่างเพื่อยืนยันบัญชี',
            'Mã xác minh đã gửi tới email của bạn. Hãy nhập mã bên dưới để hoàn tất.'
          ),
        });
      } catch (err) {
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelector('#auth-verify-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const user = ((root.querySelector('#reg-user') as HTMLInputElement | null)?.value || regUserDraft).trim();
      const code = (root.querySelector('#ver-code') as HTMLInputElement).value.trim();
      if (!user) {
        renderModal({
          tone: 'error',
          text: L('Enter your username first.', '请先输入用户名。', 'Bitte gib zuerst deinen Benutzernamen ein.', 'กรุณากรอกชื่อผู้ใช้ก่อน', 'Hãy nhập tên người dùng trước.'),
        });
        return;
      }
      try {
        await verifyLobbyAccount(state.online.lobbyUrl, user, code);
        if (!session.isActive()) return;
        tab = 'signin';
        signInUserDraft = user;
        renderModal({
          tone: 'ok',
          text: L(
            'Account verified! You can now sign in with your password.',
            '账号验证成功！现在可以使用密码登录。',
            'Konto bestätigt! Du kannst dich jetzt mit deinem Passwort anmelden.'
          ,
            'ยืนยันบัญชีสำเร็จ! คุณสามารถเข้าสู่ระบบด้วยรหัสผ่านได้ทันที',
            'Xác minh tài khoản thành công! Bây giờ bạn có thể đăng nhập bằng mật khẩu.'
          ),
        });
      } catch (err) {
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelector('#auth-forgot-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      if (busyAction) return;
      const identifier = (root.querySelector('#fg-user') as HTMLInputElement).value.trim();
      resetCodeDraft = (root.querySelector('#rs-code') as HTMLInputElement | null)?.value || resetCodeDraft;
      resetPassDraft = (root.querySelector('#rs-pass') as HTMLInputElement | null)?.value || resetPassDraft;
      if (!identifier) {
        renderModal({
          tone: 'error',
          text: L('Enter your username or registered email.', '请输入用户名或注册邮箱。', 'Bitte gib deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Hãy nhập tên người dùng hoặc email đã đăng ký.'),
        });
        return;
      }
      forgotIdDraft = identifier;
      busyAction = 'forgot';
      renderModal(null);
      try {
        await forgotLobbyPassword(state.online.lobbyUrl, identifier);
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({
          tone: 'ok',
          text: L(
            'If an account matches, a 6-digit recovery code was sent to its email (your username is included in the email).',
            '若账号存在，6 位恢复验证码已发送至绑定邮箱（邮件中会附带你的用户名）。',
            'Falls ein passendes Konto existiert, wurde ein 6-stelliger Code an die Konto-E-Mail gesendet (dein Benutzername steht in der E-Mail).',
            'หากพบบัญชีที่ตรงกัน ระบบได้ส่งรหัสกู้คืน 6 หลักไปยังอีเมลที่ผูกไว้แล้ว (อีเมลจะระบุชื่อผู้ใช้ของคุณด้วย)',
            'Nếu tài khoản tồn tại, mã khôi phục 6 chữ số đã được gửi tới email đăng ký (kèm tên người dùng của bạn).'
          ),
        });
      } catch (err) {
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelector('#auth-reset-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      if (busyAction) return;
      const identifier = ((root.querySelector('#fg-user') as HTMLInputElement | null)?.value ?? forgotIdDraft).trim();
      const code = (root.querySelector('#rs-code') as HTMLInputElement).value.trim();
      const pass = (root.querySelector('#rs-pass') as HTMLInputElement).value;
      forgotIdDraft = identifier;
      resetCodeDraft = code;
      resetPassDraft = pass;
      if (!identifier) {
        renderModal({
          tone: 'error',
          text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
        });
        return;
      }
      if (!code) {
        renderModal({
          tone: 'error',
          text: L('Enter the 6-digit recovery code from your email.', '请输入邮箱收到的 6 位恢复验证码。', 'Bitte gib den 6-stelligen Wiederherstellungscode aus deiner E-Mail ein.', 'กรุณากรอกรหัสกู้คืน 6 หลักจากอีเมลของคุณ', 'Hãy nhập mã khôi phục 6 chữ số từ email của bạn.'),
        });
        return;
      }
      busyAction = 'reset';
      renderModal(null);
      try {
        const res = await resetLobbyPassword(state.online.lobbyUrl, identifier, code, pass);
        const resolvedName =
          typeof res?.name === 'string' && res.name.trim()
            ? res.name.trim()
            : identifier.includes('@')
              ? ''
              : identifier;
        if (
          resolvedName &&
          state.online.connected &&
          !state.user.isGuest &&
          state.online.nickname &&
          state.online.nickname.toLowerCase() === resolvedName.toLowerCase()
        ) {
          clearLocalOnlineSessionState();
        }
        state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
        busyAction = null;
        resetCodeDraft = '';
        resetPassDraft = '';
        renderAll();
        if (!session.isActive()) return;
        tab = 'signin';
        signInUserDraft = resolvedName;
        renderModal({
          tone: 'ok',
          text: resolvedName
            ? L(
                `Password reset for "${resolvedName}"! Sign in with your new password.`,
                `「${resolvedName}」的密码已重置！请使用新密码登录。`,
                `Passwort für „${resolvedName}“ zurückgesetzt! Melde dich mit deinem neuen Passwort an.`,
                `รีเซ็ตรหัสผ่านของ "${resolvedName}" สำเร็จ! เข้าสู่ระบบด้วยรหัสผ่านใหม่ได้เลย`,
                `Đã đặt lại mật khẩu cho "${resolvedName}"! Hãy đăng nhập bằng mật khẩu mới.`
              )
            : L(
                'Password reset! Sign in with your username and new password.',
                '密码已重置！请使用用户名和新密码登录。',
                'Passwort zurückgesetzt! Melde dich mit deinem Benutzernamen und neuen Passwort an.',
                'รีเซ็ตรหัสผ่านสำเร็จ! เข้าสู่ระบบด้วยชื่อผู้ใช้และรหัสผ่านใหม่ได้เลย',
                'Đặt lại mật khẩu thành công! Hãy đăng nhập bằng tên người dùng và mật khẩu mới.'
              ),
        });
      } catch (err) {
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelector('#auth-rename-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      if (busyAction) return;
      const oldName = (root.querySelector('#rn-user') as HTMLInputElement).value.trim();
      const newName = (root.querySelector('#rn-new-user') as HTMLInputElement).value.trim();
      const pass = (root.querySelector('#rn-pass') as HTMLInputElement).value;
      renameUserDraft = oldName;
      renameNewUserDraft = newName;
      renamePassDraft = pass;
      deleteIdDraft = (root.querySelector('#del-id') as HTMLInputElement | null)?.value ?? deleteIdDraft;
      busyAction = 'rename';
      renderModal(null);
      try {
        const res = await renameLobbyAccount(state.online.lobbyUrl, oldName, pass, newName);
        const finalName = String(res?.name || newName);
        if (
          state.online.connected &&
          !state.user.isGuest &&
          state.online.nickname &&
          state.online.nickname.toLowerCase() === oldName.toLowerCase()
        ) {
          clearLocalOnlineSessionState();
        }
        state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
        busyAction = null;
        renameNewUserDraft = '';
        renamePassDraft = '';
        renderAll();
        if (!session.isActive()) return;
        signInUserDraft = finalName;
        tab = 'signin';
        renderModal({
          tone: 'ok',
          text: L(
            `Account renamed to "${finalName}". Sign in again with your new username.`,
            `账号已改名为「${finalName}」，请使用新用户名重新登录。`,
            `Konto in „${finalName}“ umbenannt. Melde dich mit deinem neuen Benutzernamen erneut an.`
          ,
            `เปลี่ยนชื่อบัญชีเป็น "${finalName}" แล้ว กรุณาเข้าสู่ระบบอีกครั้งด้วยชื่อใหม่`,
            `Đã đổi tên tài khoản thành "${finalName}". Hãy đăng nhập lại bằng tên mới.`
          ),
        });
      } catch (err) {
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelectorAll<HTMLButtonElement>('[data-del-mode]').forEach((btn) => {
      btn.onclick = () => {
        if (busyAction) return;
        deleteIdDraft = (root.querySelector('#del-id') as HTMLInputElement | null)?.value.trim() ?? '';
        deletePassDraft = (root.querySelector('#del-pass') as HTMLInputElement | null)?.value ?? deletePassDraft;
        deleteCodeDraft = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() ?? deleteCodeDraft;
        renameUserDraft = (root.querySelector('#rn-user') as HTMLInputElement | null)?.value.trim() ?? renameUserDraft;
        deleteMode = btn.dataset.delMode === 'code' ? 'code' : 'password';
        renderModal(null);
      };
    });
    root.querySelector('#del-send-code-btn')?.addEventListener('click', async () => {
      if (busyAction) return;
      const identifier = (root.querySelector('#del-id') as HTMLInputElement | null)?.value.trim() || '';
      deleteIdDraft = identifier;
      deleteCodeDraft = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() ?? deleteCodeDraft;
      if (!identifier) {
        renderModal({
          tone: 'error',
          text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
        });
        return;
      }
      busyAction = 'delete-code';
      renderModal(null);
      try {
        await requestDeleteAccountCode(state.online.lobbyUrl, identifier);
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({
          tone: 'ok',
          text: L(
            'If an account matches, a 6-digit deletion code was sent to its email. Enter it below to confirm deletion.',
            '若账号存在，6 位删除验证码已发送至绑定邮箱，请在下方输入以确认删除。',
            'Falls ein passendes Konto existiert, wurde ein 6-stelliger Löschcode an die Konto-E-Mail gesendet. Gib ihn unten ein.',
            'หากพบบัญชีที่ตรงกัน ระบบได้ส่งรหัสลบบัญชี 6 หลักไปยังอีเมลแล้ว กรุณากรอกด้านล่างเพื่อยืนยัน',
            'Nếu tài khoản tồn tại, mã xóa 6 chữ số đã được gửi tới email đăng ký. Nhập mã bên dưới để xác nhận.'
          ),
        });
      } catch (err) {
        busyAction = null;
        if (!session.isActive()) return;
        renderModal({ tone: 'error', text: String(err) });
      }
    });
    root.querySelector('#auth-delete-form')?.addEventListener('submit', (e) => {
      e.preventDefault();
      if (busyAction) return;
      const identifier = (root.querySelector('#del-id') as HTMLInputElement).value.trim();
      const pass = (root.querySelector('#del-pass') as HTMLInputElement | null)?.value || '';
      const code = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() || '';
      const modeSnapshot = deleteMode;
      deleteIdDraft = identifier;
      deletePassDraft = pass;
      deleteCodeDraft = code;
      if (!identifier) {
        renderModal({
          tone: 'error',
          text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
        });
        return;
      }
      if (modeSnapshot === 'code' && !code) {
        renderModal({
          tone: 'error',
          text: L('Enter the 6-digit deletion code from your email.', '请输入邮箱收到的 6 位删除验证码。', 'Bitte gib den 6-stelligen Löschcode aus deiner E-Mail ein.', 'กรุณากรอกรหัสลบบัญชี 6 หลักจากอีเมลของคุณ', 'Hãy nhập mã xóa 6 chữ số từ email của bạn.'),
        });
        return;
      }
      if (modeSnapshot === 'password' && !pass) {
        renderModal({
          tone: 'error',
          text: L('Enter your current password.', '请输入当前密码。', 'Bitte gib dein aktuelles Passwort ein.', 'กรุณากรอกรหัสผ่านปัจจุบันของคุณ', 'Hãy nhập mật khẩu hiện tại của bạn.'),
        });
        return;
      }
      openConfirmModal({
        title: L('Confirm Permanent Account Deletion', '确认永久删除账号', 'Dauerhafte Kontolöschung bestätigen', 'ยืนยันการลบบัญชีถาวร', 'Xác nhận xóa vĩnh viễn tài khoản'),
        message: L(
          `Permanently delete account "${identifier}" along with all ratings and standings? This cannot be undone.`,
          `确定要永久删除账号「${identifier}」及其所有天梯段位与记录吗？此操作无法撤销。`,
          `Konto „${identifier}“ samt aller Wertungen und Ranglistenplätze dauerhaft löschen? Dies kann nicht rückgängig gemacht werden.`
        ,
          `ต้องการลบบัญชี "${identifier}" พร้อมคะแนนและอันดับทั้งหมดอย่างถาวรหรือไม่? การดำเนินการนี้ไม่สามารถย้อนกลับได้`,
          `Xóa vĩnh viễn tài khoản "${identifier}" cùng toàn bộ điểm số và thứ hạng? Thao tác này không thể hoàn tác.`
        ),
        confirmLabel: L('Delete Forever', '永久删除', 'Dauerhaft löschen', 'ลบถาวร', 'Xóa vĩnh viễn'),
        cancelLabel: tr().modals.cancel,
        danger: true,
        openModal,
        closeModal,
        onConfirm: async () => {
          tab = 'manage';
          deleteMode = modeSnapshot;
          busyAction = 'delete';
          renderModal(null);
          try {
            const res = await deleteLobbyAccount(
              state.online.lobbyUrl,
              identifier,
              modeSnapshot === 'code' ? { code } : pass
            );
            const deletedName =
              typeof res?.name === 'string' && res.name.trim() ? res.name.trim() : identifier;
            if (
              state.online.connected &&
              !state.user.isGuest &&
              state.online.nickname &&
              state.online.nickname.toLowerCase() === deletedName.toLowerCase()
            ) {
              clearLocalOnlineSessionState();
            }
            state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
            busyAction = null;
            deletePassDraft = '';
            deleteCodeDraft = '';
            renderAll();
            const okText = L('Account permanently deleted.', '账号已永久删除。', 'Konto dauerhaft gelöscht.', 'ลบบัญชีอย่างถาวรแล้ว', 'Đã xóa vĩnh viễn tài khoản.');
            if (!session.isActive()) {
              showToast(okText, 'success');
              return;
            }
            tab = 'signin';
            signInUserDraft = '';
            renderModal({ tone: 'ok', text: okText });
          } catch (err) {
            busyAction = null;
            if (!session.isActive()) {
              showToast(String(err), 'warning');
              return;
            }
            renderModal({ tone: 'error', text: String(err) });
          }
        },
      });
    });
  };

  renderModal(inlineMsg);
}

function renderLaunchOverlay(): void {
  const overlay = document.getElementById('launch-transition-overlay');
  if (!overlay) return;
  const eu = tr().engineUi;
  const show =
    state.engine.previewOverlay ||
    (Boolean(state.engine.running) &&
      state.engine.handoffPhase !== 'hidden' &&
      state.engine.handoffPhase !== 'dismissed');

  overlay.classList.toggle('hidden', !show);
  if (!show) return;

  const titleEl = document.getElementById('launch-overlay-title');
  const labelEl = document.getElementById('launch-overlay-label');
  const statusEl = document.getElementById('launch-overlay-status');
  const cancelBtn = document.getElementById('launch-overlay-cancel');

  if (titleEl) titleEl.textContent = eu.launchingTitle;
  if (labelEl) {
    labelEl.textContent =
      state.engine.running?.label ||
      L(
        'Skirmish: Heck Freezes Over (VERA20K -SPAWN)',
        '遭遇战：冰天雪地 (VERA20K -SPAWN)',
        'Gefecht: Die Hölle friert zu (VERA20K -SPAWN)'
      ,
        'ศึกประลอง: Heck Freezes Over (VERA20K -SPAWN)',
        'Giao tranh: Heck Freezes Over (VERA20K -SPAWN)'
      );
  }
  if (statusEl) {
    statusEl.textContent =
      state.engine.handoffPhase === 'starting' ? eu.launchingSub : eu.launchingHandoff;
  }
  if (cancelBtn) {
    cancelBtn.textContent = eu.cancelLaunchBtn;
    cancelBtn.onclick = () => {
      if (state.engine.previewOverlay) {
        state.engine.previewOverlay = false;
        renderLaunchOverlay();
        return;
      }
      void stopRunningEngine();
    };
  }
}

function openAccountModal(initialTab: SettingsTab = 'install'): void {
  openSettingsModal(
    {
      get lang() {
        return state.lang;
      },
      get online() {
        return { lobbyUrl: state.online.lobbyUrl };
      },
      engine: state.engine,
      get updateSummary() {
        return getPendingUpdateSummary().summaryText;
      },
      get hasPendingUpdate() {
        return getPendingUpdateSummary().hasAny;
      },
      get discordStatus() {
        return state.discord.status;
      },
      get discordPreview() {
        return formatPresencePreview(getCurrentDiscordPresence());
      },
      shortVersionLabel,
      isTauri: isTauriRuntime(),
      openModal,
      closeModal,
      persistConfig,
      clearHdPreviewFailed: () => state.hdPreviewFailed.clear(),
      renderAll,
      showToast,
      setUiLang,
      toggleUiLang,
      applyUiScale,
      syncEarthBackdropState,
      refreshEngineProbe,
      refreshLocalCatalogs,
      triggerRealDirectLaunch,
      onLobbyUrlChange: (nextUrl: string) => {
        if (nextUrl !== state.online.lobbyUrl) {
          state.online.lobbyUrl = nextUrl;
          state.online.catalog = null;
          state.online.catalogLastFailedMs = 0;
          resetOnlineLadderAndProfileState();
          if (isLiveOnline()) resetLiveUserLadderStats();
          state.onlinePreviewFailed.clear();
          state.onlineMapVisibleLimit = 60;
        }
      },
      onPickBin: async () => {
        const picked = await pickVeraBinaryDialog();
        if (!picked) return;
        state.engine.veraBin = picked;
        state.hdPreviewFailed.clear();
        await persistConfig();
        const det = await detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
        if (det) {
          state.engine.isAppBundle = det.isAppBundle;
          state.engine.ra2Valid = det.ra2Valid;
          state.engine.veraDataDir = det.veraDataDir;
          state.engine.retailArchives = det.retailArchives ?? [];
        }
        void refreshEngineProbe(true);
        void refreshLocalCatalogs();
      },
      onPickRa2: async () => {
        const picked = await pickRa2FolderDialog();
        if (!picked) return;
        state.engine.ra2Dir = picked;
        state.hdPreviewFailed.clear();
        await persistConfig();
        const det = await detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
        applyManualInstallDetection(det);
        void refreshEngineProbe(true);
        void refreshLocalCatalogs();
      },
      onPickCustomMaps: async () => {
        const picked = await pickCustomMapsFolderDialog();
        if (!picked) return;
        state.engine.customMapsDir = picked;
        await persistConfig();
        void refreshLocalCatalogs();
      },
      onAutoDetect: async () => {
        const det = await detectInstall(null, null);
        if (det) {
          state.engine.veraBin = det.veraBin;
          state.engine.ra2Dir = det.ra2Dir;
          state.engine.ra2Valid = det.ra2Valid;
          state.engine.isAppBundle = det.isAppBundle;
          state.engine.veraDataDir = det.veraDataDir;
          state.engine.retailArchives = det.retailArchives ?? [];
          state.hdPreviewFailed.clear();
          await persistConfig();
          void refreshEngineProbe(false);
          void refreshLocalCatalogs();
        } else {
          showToast(
            L(
              'Auto-detect requires the native Tauri desktop app',
              '自动检测仅在桌面客户端中可用',
              'Automatische Erkennung erfordert die native Desktop-App'
            ,
              'การตรวจหาอัตโนมัติต้องใช้แอปเดสก์ท็อป',
              'Tự động dò tìm yêu cầu ứng dụng máy tính'
            ),
            'info'
          );
        }
      },
      onOpenFolder: async (path: string, createDir = false) => {
        try {
          await openInFileManager(path, createDir);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onOpenUpdates: () => {
        openUpdatesCenter();
        if (isTauriRuntime() && !state.updates.checking) {
          void refreshUpdates(false);
        }
      },
      onToggleAutoCheckUpdates: (enabled: boolean) => {
        state.engine.autoCheckUpdates = enabled;
        void persistConfig();
      },
      onConfigureDiscordRpc: async (enabled: boolean, appId: string | null) => {
        state.engine.discordRpcEnabled = enabled;
        state.engine.discordAppId = appId;
        await persistConfig();
        if (isTauriRuntime()) {
          const st = await configureDiscordRpc(enabled, appId).catch(() => null);
          if (st) state.discord.status = st;
          if (enabled) syncDiscordPresence(true);
          else state.discord.lastKey = '';
        }
      },
      onTestAudioCue: (kind: AudioCueKind) => {
        triggerLobbyCue(kind, undefined, undefined, true);
      },
      onSyncMenuMusic: () => {
        syncMenuMusicState();
      },
      getMenuMusicTrackState: () => ({
        track: menuMusicController.getTrack(),
        index: menuMusicController.getTrackIndex(),
        total: menuMusicController.getTracks().length,
        tracks: menuMusicController.getTracks(),
      }),
      onNextMenuMusicTrack: () => {
        skipMenuMusicTrack();
      },
      onSelectMenuMusicTrack: (index: number) => {
        selectMenuMusicTrack(index);
      },
      onToggleMenuMusicExtraTracks: (enabled: boolean) => {
        setMenuMusicExtraTracks(enabled);
      },
      onTestUiClickSound: () => {
        playUiButtonClick(true);
      },
      onOpenExternalUrl: async (url: string) => {
        try {
          await openExternalUrl(url);
        } catch (err) {
          showToast(String(err), 'warning');
        }
      },
      onOpenCredits: creditsUiEnabled
        ? () => {
            openCreditsRoll();
          }
        : undefined,
      onAfterSave: () => {
        if (!state.engine.ra2Dir) {
          state.engine.ra2Valid = false;
          state.engine.retailArchives = [];
          renderAll();
        } else if (isTauriRuntime()) {
          void detectInstall(state.engine.veraBin, state.engine.ra2Dir)
            .then((det) => {
              applyManualInstallDetection(det);
              renderAll();
            })
            .catch(() => {});
        }
        if (!state.engine.veraBin) {
          state.engine.isAppBundle = false;
          state.engine.versionStr = null;
          renderAll();
        }
        void refreshOnlinePublicData();
      },
    },
    initialTab
  );
}

function openCommandPalette(): void {
  const cmds: { label: string; hint: string; fn: () => void; silentClick?: boolean }[] = [
    {
      label: L('Sign In / VERA 20000 Online Account', '登录 / 管理 VERA 20000 Online 账号', 'Anmelden / Konto für VERA 20000 Online', 'เข้าสู่ระบบ / บัญชี VERA 20000 Online', 'Đăng nhập / Tài khoản VERA 20000 Online'),
      hint: L('Cloudflare', '在线', 'Online', 'ออนไลน์', 'Trực tuyến'),
      fn: () => { closeModal(); openOnlineAuthModal(); },
    },
    {
      label: L('Manage / Delete Account', '管理 / 删除账号', 'Konto verwalten / löschen', 'จัดการ / ลบบัญชี', 'Quản lý / Xóa tài khoản'),
      hint: L('Account', '账号', 'Konto', 'บัญชี', 'Tài khoản'),
      fn: () => { closeModal(); openOnlineAuthModal('manage'); },
    },
    {
      label: L('Create Multiplayer Lobby', '创建多人房间', 'Mehrspieler-Lobby erstellen', 'สร้างห้องผู้เล่นหลายคน', 'Tạo phòng nhiều người chơi'),
      hint: L('Action', '操作', 'Aktion', 'คำสั่ง', 'Thao tác'),
      fn: () => { closeModal(); openCreateRoomModal(); },
    },
    {
      label: L('Commander Profile & Rank Badges', '指挥官档案与军衔徽章', 'Kommandantenprofil & Rangabzeichen', 'โปรไฟล์ผู้บัญชาการ & เหรียญยศ', 'Hồ sơ chỉ huy & Cấp hiệu'),
      hint: L('Profile', '档案', 'Profil', 'โปรไฟล์', 'Hồ sơ'),
      fn: () => { closeModal(); setTopSection('multiplayer', 'profile'); },
    },
    {
      label: L('Open Lobbies Browser', '浏览开放大厅', 'Offene Lobbys durchsuchen', 'ดูรายชื่อห้องที่เปิดอยู่', 'Duyệt danh sách phòng mở'),
      hint: L('Lobbies', '大厅', 'Lobbys', 'ห้อง', 'Phòng mở'),
      fn: () => { closeModal(); setTopSection('multiplayer', 'lobbies'); },
    },
    ...(hasActiveRoom()
      ? [
          {
            label: L('Active Room Studio', '当前房间', 'Aktiver Raum', 'ห้องปัจจุบัน', 'Phòng hiện tại'),
            hint: L('Room', '房间', 'Raum', 'ห้อง', 'Phòng'),
            fn: () => { closeModal(); openActiveRoom(); },
          },
        ]
      : []),
    {
      label: L('Quick Match 1v1 Ladder', '排位快速匹配', 'Schnellspiel 1v1-Rangliste', 'จับคู่ด่วนจัดอันดับ 1v1', 'Đấu Nhanh Xếp Hạng 1v1'),
      hint: L('Ranked', '多人', 'Rangliste', 'จัดอันดับ', 'Xếp hạng'),
      fn: () => { closeModal(); setTopSection('multiplayer', 'quickmatch'); },
    },
    {
      label: L('Watch Live Matches', '观战直播对局', 'Live-Spiele ansehen', 'ชมแมตช์สด', 'Xem trận đấu trực tiếp'),
      hint: L('Watch', '观战', 'Zuschauen', 'ชมสด', 'Xem'),
      fn: () => { closeModal(); setTopSection('multiplayer', 'watch'); },
    },
    {
      label: L('Generate Random Map (VR1)', '生成随机地图 (VR1)', 'Zufallskarte generieren (VR1)', 'สุ่มสร้างแผนที่ (VR1)', 'Tạo bản đồ ngẫu nhiên (VR1)'),
      hint: L('Map', '地图', 'Karte', 'แผนที่', 'Bản đồ'),
      fn: () => { closeModal(); openRandomMapModal(); },
    },
    {
      label: L('Import Map Files (.map/.yrm)', '导入地图文件 (.map/.yrm)', 'Kartendateien importieren (.map/.yrm)', 'นำเข้าไฟล์แผนที่ (.map/.yrm)', 'Nhập tệp bản đồ (.map/.yrm)'),
      hint: L('Map', '地图', 'Karte', 'แผนที่', 'Bản đồ'),
      fn: () => { closeModal(); void pickMapFilesMultiDialog().then((p) => { if (p.length) void importDroppedOrPickedMaps(p); }); },
    },
    {
      label: L('Achievement Badges & Map Mastery', '成就徽章与地图精通', 'Abzeichen & Karten-Meisterschaft', 'เหรียญตราความสำเร็จ & แผนที่', 'Huy hiệu Thành tựu & Tinh thông Bản đồ'),
      hint: L('Collection', '典藏', 'Sammlung', 'คอลเลกชัน', 'Bộ sưu tập'),
      fn: () => { closeModal(); setTopSection('library', 'badges'); },
    },
    {
      label: L('Mods & Live --probe', '模组与 --probe 校验', 'Mods & Live --probe', 'ม็อด & ตรวจสอบ --probe', 'Bản Mod & --probe trực tiếp'),
      hint: L('Probe', '资料库', 'Probe', 'คลังข้อมูล', 'Probe'),
      fn: () => { closeModal(); setTopSection('library', 'mods'); },
    },
    {
      label: L('Settings: Install & Paths', '设置：安装与路径', 'Einstellungen: Installation & Pfade', 'ตั้งค่า: การติดตั้ง & โฟลเดอร์', 'Cài đặt: Cài Đặt & Đường Dẫn'),
      hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
      fn: () => { closeModal(); openAccountModal('install'); },
    },
    {
      label: L('Settings: Engine & Graphics (config.toml)', '设置：引擎与画质 (config.toml)', 'Einstellungen: Engine & Grafik (config.toml)', 'ตั้งค่า: เอนจิน & กราฟิก (config.toml)', 'Cài đặt: Engine & Đồ Họa (config.toml)'),
      hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
      fn: () => { closeModal(); openAccountModal('engine'); },
    },
    {
      label: L('Settings: Launcher & Performance', '设置：启动器与性能', 'Einstellungen: Launcher & Leistung', 'ตั้งค่า: ลอนเชอร์ & ประสิทธิภาพ', 'Cài đặt: Trình Khởi Chạy & Hiệu Năng'),
      hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
      fn: () => { closeModal(); openAccountModal('launcher'); },
    },
    {
      label: L('Check for Updates (Engine & Launcher)', '检查更新 (VERA20k 引擎与启动器)', 'Nach Updates suchen (Engine & Launcher)', 'ตรวจหาอัปเดต (เอนจิน & ลอนเชอร์)', 'Kiểm tra cập nhật (Engine & Launcher)'),
      hint: L('Updates', '更新', 'Updates', 'อัปเดต', 'Cập nhật'),
      fn: () => { closeModal(); openUpdatesCenter(); void refreshUpdates(false); },
    },
    {
      label: L(
        'Open Invite Link (vera20k://join | watch | seed)',
        '打开邀请链接 (vera20k://join | watch | seed)',
        'Einladungslink öffnen (vera20k://join | watch | seed)'
      ,
        'เปิดลิงก์คำเชิญ (vera20k://join | watch | seed)',
        'Mở liên kết mời (vera20k://join | watch | seed)'
      ),
      hint: 'vera20k://',
      fn: () => {
        closeModal();
        openTextPromptModal({
          title: L('Open VERA20k Invite Link', '打开 VERA20k 邀请链接', 'VERA20k-Einladungslink öffnen', 'เปิดลิงก์คำเชิญ VERA20k', 'Mở liên kết mời VERA20k'),
          label: L(
            'Paste a vera20k:// link from Discord',
            '粘贴 Discord 中的 vera20k:// 链接',
            'Einen vera20k://-Link aus Discord einfügen'
          ,
            'วางลิงก์ vera20k:// จาก Discord',
            'Dán liên kết vera20k:// từ Discord'
          ),
          placeholder: 'vera20k://join/Friday%20Night%204v4  or  vera20k://seed/VR1-8P-SNW-4242',
          confirmLabel: L('Open', '打开', 'Öffnen', 'เปิด', 'Mở'),
          cancelLabel: tr().modals.cancel,
          maxLength: 512,
          openModal,
          closeModal,
          onSubmit: (val) => {
            const parsed = parseDeepLinkUrl(val);
            if (!parsed) {
              showToast(
                L('Invalid vera20k:// invite link', '无效的 vera20k:// 邀请链接', 'Ungültiger vera20k://-Einladungslink', 'ลิงก์คำเชิญ vera20k:// ไม่ถูกต้อง', 'Liên kết mời vera20k:// không hợp lệ'),
                'warning'
              );
              return;
            }
            void handleDeepLinkAction(parsed);
          },
        });
      },
    },
    {
      label: L(
        'Toggle Main Menu Music (On / Off)',
        '切换主菜单背景音乐 (开启 / 关闭)',
        'Hauptmenü-Musik umschalten (Ein / Aus)'
      ,
        'สลับเพลงเมนูหลัก (เปิด / ปิด)',
        'Bật / Tắt nhạc nền menu chính'
      ),
      hint:
        state.engine.menuMusicEnabled && clampMenuMusicVolume(state.engine.menuMusicVolume) > 0
          ? `${clampMenuMusicVolume(state.engine.menuMusicVolume)}%`
          : L('OFF', '关闭', 'AUS', 'ปิด', 'TẮT'),
      fn: () => {
        closeModal();
        toggleMenuMusicMute();
      },
    },
    {
      label: L(
        'Next Main Menu Music Track',
        '切换下一首主菜单背景音乐',
        'Nächster Hauptmenü-Musiktitel',
        'เพลงเมนูหลักถัดไป',
        'Chuyển bài nhạc nền menu chính tiếp theo'
      ),
      hint: (() => {
        const tracks = menuMusicController.getTracks();
        const nextIdx = (menuMusicController.getTrackIndex() + 1) % tracks.length;
        return `${nextIdx + 1}/${tracks.length} · ${tracks[nextIdx].title}`;
      })(),
      fn: () => {
        closeModal();
        skipMenuMusicTrack();
      },
    },
    {
      label: L(
        'Toggle Lobby Audio Cues (Mute / Unmute)',
        '切换大厅提示音 (静音 / 开启)',
        'Lobby-Signaltöne umschalten (Stumm / An)'
      ,
        'สลับเสียงแจ้งเตือนล็อบบี้ (ปิดเสียง / เปิดเสียง)',
        'Bật / Tắt âm báo sảnh chờ'
      ),
      hint: state.engine.audioCuesEnabled
        ? `${clampAudioVolume(state.engine.audioCuesVolume)}%`
        : L('MUTED', '已静音', 'STUMM', 'ปิดเสียง', 'ĐÃ TẮT'),
      silentClick: true,
      fn: () => {
        closeModal();
        toggleAudioCuesMute();
      },
    },
    {
      label: L('Preview Quick Match Found Audio Cue', '试听快速匹配成功提示音', 'Signalton „Schnelles Spiel gefunden“ testen', 'ทดลองฟังเสียงแจ้งเตือนพบคู่ต่อสู้จับคู่ด่วน', 'Nghe thử âm báo tìm thấy trận Đấu Nhanh'),
      hint: L('Audio', '音效', 'Audio', 'เสียง', 'Âm thanh'),
      silentClick: true,
      fn: () => {
        closeModal();
        triggerLobbyCue('matchFound', undefined, undefined, true);
      },
    },
    {
      label: L('Toggle Discord Rich Presence', '切换 Discord Rich Presence 状态同步', 'Discord Rich Presence umschalten', 'สลับสถานะ Discord Rich Presence', 'Bật / Tắt Discord Rich Presence'),
      hint: state.engine.discordRpcEnabled ? L('ON', '开启', 'AN', 'เปิด', 'BẬT') : L('OFF', '关闭', 'AUS', 'ปิด', 'TẮT'),
      fn: () => {
        closeModal();
        const next = !state.engine.discordRpcEnabled;
        state.engine.discordRpcEnabled = next;
        void persistConfig();
        if (isTauriRuntime()) {
          void configureDiscordRpc(next, state.engine.discordAppId)
            .then((st) => {
              if (st) state.discord.status = st;
              if (next) syncDiscordPresence(true);
              else state.discord.lastKey = '';
            })
            .catch(() => {});
        }
        showToast(
          next
            ? L('Discord Rich Presence enabled', '已启用 Discord Rich Presence', 'Discord Rich Presence aktiviert', 'เปิดใช้งาน Discord Rich Presence แล้ว', 'Đã bật Discord Rich Presence')
            : L('Discord Rich Presence disabled', '已关闭 Discord Rich Presence', 'Discord Rich Presence deaktiviert', 'ปิดใช้งาน Discord Rich Presence แล้ว', 'Đã tắt Discord Rich Presence'),
          'info'
        );
      },
    },
    {
      label: L(
        'Cycle 8K Earth Backdrop Mode (Full / Low-Power / Static)',
        '切换 8K 地球渲染模式 (全画质 / 低功耗 / 静态)',
        '8K-Erdhintergrund wechseln (Voll / Energiespar / Statisch)'
      ,
        'สลับโหมดพื้นหลังโลก 8K (เต็มรูปแบบ / ประหยัดพลังงาน / ภาพนิ่ง)',
        'Chuyển chế độ nền Trái Đất 8K (Đầy đủ / Tiết kiệm / Tĩnh)'
      ),
      hint: state.engine.backdropMode,
      fn: () => {
        closeModal();
        const order: BackdropMode[] = ['full', 'low-power', 'static'];
        const next = order[(order.indexOf(state.engine.backdropMode) + 1) % order.length];
        state.engine.backdropMode = next;
        syncEarthBackdropState();
        void persistConfig();
        const modeLabel =
          next === 'full'
            ? L('Full 8K', '全画质', 'Volle 8K', 'เต็มรูปแบบ 8K', 'Đầy đủ 8K')
            : next === 'low-power'
              ? L('Low-Power', '低功耗', 'Energiespar', 'ประหยัดพลังงาน', 'Tiết kiệm điện')
              : L('Static', '静态', 'Statisch', 'ภาพนิ่ง', 'Ảnh tĩnh');
        showToast(L(`Earth backdrop mode: ${modeLabel}`, `地球背景模式：${modeLabel}`, `Erdhintergrund-Modus: ${modeLabel}`, `โหมดพื้นหลังโลก: ${modeLabel}`, `Chế độ nền Trái Đất: ${modeLabel}`), 'info');
      },
    },
    {
      label: L(
        'Cycle UI Scale (90% / 100% / 110% / 120%)',
        '循环切换界面缩放 (90% / 100% / 110% / 120%)',
        'UI-Skalierung durchschalten (90 % / 100 % / 110 % / 120 %)'
      ,
        'สลับขนาดอินเทอร์เฟซ (90% / 100% / 110% / 120%)',
        'Chuyển tỷ lệ giao diện (90% / 100% / 110% / 120%)'
      ),
      hint: `${state.engine.uiScale}%`,
      fn: () => {
        closeModal();
        const scales = [90, 100, 110, 120];
        const next = scales[(scales.indexOf(state.engine.uiScale) + 1) % scales.length];
        applyUiScale(next);
        void persistConfig();
        showToast(L(`UI Scale: ${next}%`, `界面缩放：${next}%`, `UI-Skalierung: ${next} %`, `ขนาดอินเทอร์เฟซ: ${next}%`, `Tỷ lệ giao diện: ${next}%`), 'info');
      },
    },
    {
      label: L('Toggle Orbit View', '切换轨道视角', 'Orbit-Ansicht umschalten', 'สลับมุมมองวงโคจร', 'Bật / tắt góc nhìn quỹ đạo'),
      hint: L('Visual', '视图', 'Ansicht', 'มุมมอง', 'Hiển thị'),
      fn: () => { closeModal(); togglePlanetView(); },
    },
    ...(creditsUiEnabled
      ? [
          {
            label: L(
              'Watch VERA20K Orbital Credits Roll',
              '观看 VERA20K 轨道制作人员滚动名单',
              'VERA20K Orbitalen Abspann ansehen',
              'ชมเครดิตผู้พัฒนา VERA20K เหนือวงโคจร',
              'Xem Danh Sách Đóng Góp Quỹ Đạo VERA20K'
            ),
            hint: L('Credits', '制作人员', 'Abspann', 'เครดิต', 'Ghi công'),
            fn: () => { openCreditsRoll(); },
          },
        ]
      : []),
    {
      label: L(
        'Cycle Language (中文 / EN / DE / ไทย / VI)',
        '循环切换语言 (中文 / EN / DE / ไทย / VI)',
        'Sprache durchschalten (中文 / EN / DE / ไทย / VI)',
        'สลับภาษา (中文 / EN / DE / ไทย / VI)',
        'Chuyển đổi ngôn ngữ (中文 / EN / DE / ไทย / VI)'
      ),
      hint: 'i18n',
      fn: () => { closeModal(); toggleUiLang(); },
    },
    {
      label: '语言：简体中文 (Chinese)',
      hint: state.lang === 'zh-CN' ? '✓ 中文' : '中文',
      fn: () => { closeModal(); setUiLang('zh-CN'); },
    },
    {
      label: 'Language: English (EN)',
      hint: state.lang === 'en' ? '✓ EN' : 'EN',
      fn: () => { closeModal(); setUiLang('en'); },
    },
    {
      label: 'Sprache: Deutsch (DE / German)',
      hint: state.lang === 'de' ? '✓ DE' : 'DE',
      fn: () => { closeModal(); setUiLang('de'); },
    },
    {
      label: 'ภาษา: ไทย (TH / Thai)',
      hint: state.lang === 'th' ? '✓ ไทย' : 'ไทย',
      fn: () => { closeModal(); setUiLang('th'); },
    },
    {
      label: 'Ngôn ngữ: Tiếng Việt (VI / Vietnamese)',
      hint: state.lang === 'vi' ? '✓ VI' : 'VI',
      fn: () => { closeModal(); setUiLang('vi'); },
    },
  ];

  if (isTauriRuntime() && state.engine.veraDataDir) {
    const dataDir = state.engine.veraDataDir;
    cmds.push(
      {
        label: L('Open VERA20k Logs Folder', '打开 VERA20k 日志目录', 'VERA20k-Protokollordner öffnen', 'เปิดโฟลเดอร์บันทึก VERA20k', 'Mở thư mục nhật ký VERA20k'),
        hint: L('Logs', '日志', 'Logs', 'บันทึก', 'Nhật ký'),
        fn: () => {
          closeModal();
          void openInFileManager(joinSubdirPath(dataDir, 'logs'), true).catch((err) => showToast(String(err), 'warning'));
        },
      },
      {
        label: L('Open VERA20k Maps Folder', '打开 VERA20k 地图目录', 'VERA20k-Kartenordner öffnen', 'เปิดโฟลเดอร์แผนที่ VERA20k', 'Mở thư mục bản đồ VERA20k'),
        hint: L('Maps', '地图', 'Karten', 'แผนที่', 'Bản đồ'),
        fn: () => {
          closeModal();
          void openInFileManager(joinSubdirPath(dataDir, 'Maps'), true).catch((err) => showToast(String(err), 'warning'));
        },
      }
    );
  }

  for (const favKey of state.favoriteMaps.slice(0, 6)) {
    const m = state.localMaps.find((lm) => lm.path === favKey || lm.filename === favKey);
    if (m) {
      cmds.push({
        label: `★ ${m.name} (${m.maxPlayers}P)`,
        hint: L('Fav Map', '收藏地图', 'Favorit', 'แผนที่โปรด', 'Bản đồ thích'),
        fn: () => {
          closeModal();
          setSkirmishMapPath(m.path);
          setTopSection('skirmish', 'skirmish');
        },
      });
    }
  }

  for (const rp of state.localReplays.filter((r) => r.playable).slice(0, 4)) {
    cmds.push({
      label: `▶ ${rp.mapName} — ${rp.filename}`,
      hint: L('Replay', '录像', 'Replay', 'รีเพลย์', 'Replay'),
      fn: () => {
        closeModal();
        void triggerRealReplayLaunch(rp.path);
      },
    });
  }

  const root = openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,560px)] max-h-[82vh] flex flex-col overflow-hidden self-start mt-[clamp(1.5rem,8vh,4.5rem)]">
      <div class="shrink-0 px-3.5 py-2.5 border-b border-[#52a0f2]/30 flex items-center gap-2.5 bg-[#071326]/90">
        <svg class="w-4 h-4 text-[#72c0ff]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7"></circle><line x1="21" y1="21" x2="16.65" y2="16.65"></line></svg>
        <input id="cmd-inp" autofocus placeholder="${esc(tr().modals.cmdPlaceholder)}" class="w-full bg-transparent outline-none text-sm text-white placeholder:text-[#668cb8]" />
        <kbd class="px-1.5 py-0.5 rounded-[2px] bg-[#0e2340] border border-[#52a0f2]/35 text-xs font-mono text-[#96c0ec]">↑↓ ↵</kbd>
      </div>
      <div id="cmd-list" class="p-1.5 flex-1 min-h-0 max-h-[60vh] overflow-y-auto space-y-0.5"></div>
    </div>
  `);

  const listEl = root.querySelector('#cmd-list') as HTMLElement;
  const inp = root.querySelector('#cmd-inp') as HTMLInputElement;
  let activeIdx = 0;
  let currentFiltered: { label: string; hint: string; fn: () => void; silentClick?: boolean; i: number }[] = [];

  const renderItems = (q: string) => {
    const trimmed = q.trim();
    const needle = trimmed.toLowerCase();
    const dynamicLink = parseDeepLinkUrl(trimmed);
    const dynamicItems: { label: string; hint: string; fn: () => void; silentClick?: boolean; i: number }[] = dynamicLink
      ? [
          {
            i: -1,
            label:
              dynamicLink.kind === 'join'
                ? L(
                    `Join Invited Room: ${dynamicLink.roomName}`,
                    `加入邀请房间：${dynamicLink.roomName}`,
                    `Eingeladenem Raum beitreten: ${dynamicLink.roomName}`
                  ,
                    `เข้าร่วมห้องจากคำเชิญ: ${dynamicLink.roomName}`,
                    `Vào phòng được mời: ${dynamicLink.roomName}`
                  )
                : dynamicLink.kind === 'watch'
                  ? L(
                      `Watch Live Match: ${dynamicLink.matchId}`,
                      `观战直播对局：${dynamicLink.matchId}`,
                      `Live-Spiel ansehen: ${dynamicLink.matchId}`
                    ,
                      `ชมแมตช์สด: ${dynamicLink.matchId}`,
                      `Xem trận trực tiếp: ${dynamicLink.matchId}`
                    )
                  : L(
                      `Open Map Seed: ${dynamicLink.shareCode}`,
                      `打开地图种子：${dynamicLink.shareCode}`,
                      `Karten-Seed öffnen: ${dynamicLink.shareCode}`
                    ,
                      `เปิดรหัสซี้ดแผนที่: ${dynamicLink.shareCode}`,
                      `Mở mã seed bản đồ: ${dynamicLink.shareCode}`
                    ),
            hint: 'vera20k://',
            fn: () => {
              closeModal();
              void handleDeepLinkAction(dynamicLink);
            },
          },
        ]
      : [];
    currentFiltered = [
      ...dynamicItems,
      ...cmds
        .map((c, i) => ({ ...c, i }))
        .filter((c) => !needle || c.label.toLowerCase().includes(needle) || c.hint.toLowerCase().includes(needle)),
    ];
    if (activeIdx >= currentFiltered.length) activeIdx = 0;
    listEl.innerHTML =
      currentFiltered.length === 0
        ? `<div class="px-3 py-5 text-center text-xs text-[#7ea4cc]">${esc(L('No matching commands', '未找到匹配命令', 'Keine passenden Befehle', 'ไม่พบคำสั่งที่ตรงกัน', 'Không tìm thấy lệnh phù hợp'))}</div>`
        : currentFiltered
            .map(
              (c, pos) => `
      <button data-cmd-pos="${pos}" ${c.silentClick ? 'data-ui-click-silent="1"' : ''} class="lobby-row w-full px-3 py-2 rounded-[2px] flex items-center justify-between gap-2 text-left text-xs cursor-pointer ${
        pos === activeIdx ? 'bg-[#173b6e]/80 border border-[#64bcff]/60' : 'border border-transparent'
      }">
        <span class="text-sm font-medium text-white truncate">${esc(c.label)}</span>
        <span class="font-mono text-[#82c0f8] shrink-0">${esc(c.hint)}</span>
      </button>
    `
            )
            .join('');
    listEl.querySelectorAll<HTMLButtonElement>('[data-cmd-pos]').forEach((b) => {
      const pos = Number(b.dataset.cmdPos);
      b.onmouseenter = () => {
        if (activeIdx !== pos) {
          activeIdx = pos;
          listEl.querySelectorAll<HTMLButtonElement>('[data-cmd-pos]').forEach((el, idx) => {
            el.classList.toggle('bg-[#173b6e]/80', idx === activeIdx);
            el.classList.toggle('border-[#64bcff]/60', idx === activeIdx);
            el.classList.toggle('border-transparent', idx !== activeIdx);
          });
        }
      };
      b.onclick = () => currentFiltered[pos]?.fn();
    });
    const activeBtn = listEl.querySelector<HTMLButtonElement>(`[data-cmd-pos="${activeIdx}"]`);
    if (typeof activeBtn?.scrollIntoView === 'function') {
      activeBtn.scrollIntoView({ block: 'nearest' });
    }
  };

  renderItems('');
  inp.focus();
  inp.oninput = (e) => {
    activeIdx = 0;
    renderItems((e.target as HTMLInputElement).value);
  };
  inp.onkeydown = (e) => {
    if (!currentFiltered.length) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      activeIdx = (activeIdx + 1) % currentFiltered.length;
      renderItems(inp.value);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      activeIdx = (activeIdx - 1 + currentFiltered.length) % currentFiltered.length;
      renderItems(inp.value);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      currentFiltered[activeIdx]?.fn();
    }
  };
}

// =========================================================================
// Main Render Cycle & Bootstrap
// =========================================================================

function renderAll(): void {
  const activeEl = document.activeElement as HTMLInputElement | null;
  const focusedId = activeEl && activeEl.tagName === 'INPUT' && activeEl.id ? activeEl.id : null;
  const selStart = focusedId ? activeEl?.selectionStart : null;
  const selEnd = focusedId ? activeEl?.selectionEnd : null;

  activeTeamDragCleanup?.();
  closeCustomSelectMenuIfDetached();
  if (state.subTab !== 'maps') {
    cleanupMapLibraryObservers();
  }
  if (state.subTab !== 'quickmatch') {
    cleanupQuickMatchObservers();
  }
  if (state.subTab !== 'watch') {
    watchLiveCreditsSpotlight = null;
  }
  renderChrome();
  const stage = document.getElementById('main-stage')!;

  if (state.subTab === 'lobbies') renderOpenLobbies(stage);
  else if (state.subTab === 'room') renderRoomStudio(stage);
  else if (state.subTab === 'quickmatch') renderQuickMatch(stage);
  else if (state.subTab === 'watch') renderWatchLive(stage);
  else if (state.subTab === 'leaderboard') renderLeaderboard(stage);
  else if (state.subTab === 'profile') renderProfile(stage);
  else if (state.subTab === 'maps') renderMapLibrary(stage);
  else if (state.subTab === 'badges') renderBadgesCollection(stage);
  else if (state.subTab === 'mods') renderModsProbe(stage);
  else if (state.subTab === 'replays') renderReplays(stage);
  else if (state.subTab === 'campaign') renderCampaignPreview(stage);
  else renderSkirmishPreview(stage);

  renderChatDrawer();
  renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '');
  if (!nativeDragActive && html5DragDepth > 1) {
    html5DragDepth = 1;
  }
  if (fileDropOverlayVisible) renderFileDropOverlay();
  syncDiscordPresence(false);

  if (focusedId) {
    const el = document.getElementById(focusedId) as HTMLInputElement | null;
    if (el) {
      el.focus();
      if (selStart != null && selEnd != null) el.setSelectionRange(selStart, selEnd);
    }
  }
}

function wireStaticListeners(): void {
  installCustomSelects();
  document.getElementById('brand-home-btn')?.addEventListener('click', () => setTopSection('multiplayer', 'lobbies'));
  document.getElementById('menu-music-btn')?.addEventListener('click', toggleMenuMusicMute);
  document.getElementById('audio-cues-btn')?.addEventListener('click', toggleAudioCuesMute);
  document.getElementById('lang-toggle-btn')?.addEventListener('click', (e) => {
    e.stopPropagation();
    toggleLangMenu();
  });
  document.getElementById('top-auth-btn')?.addEventListener('click', () => openOnlineAuthModal());
  document.getElementById('ctab-lobby')?.addEventListener('click', () => setChatChannel('lobby'));
  document.getElementById('ctab-room')?.addEventListener('click', () => setChatChannel('room'));
  document.getElementById('chat-translate-sel')?.addEventListener('change', (e) => {
    state.translateLang = normalizeTranslateLang((e.target as HTMLSelectElement).value);
    void persistConfig();
    renderAll();
  });
  document.getElementById('chat-close-btn')?.addEventListener('click', () => toggleChatDrawer(false));
  document.getElementById('players-close-btn')?.addEventListener('click', () => togglePlayersDrawer(false));
  document.getElementById('social-filter')?.addEventListener('input', (e) => renderSocialList((e.target as HTMLInputElement).value));
  document.getElementById('planet-view-btn')?.addEventListener('click', togglePlanetView);
  document.getElementById('chat-channel-prefix')?.addEventListener('click', () => toggleChatDrawer());
  document.getElementById('bottom-chat-input')?.addEventListener('focus', () => toggleChatDrawer(true));
  document.getElementById('players-toggle-btn')?.addEventListener('click', () => togglePlayersDrawer());
  document.getElementById('chat-toggle-btn')?.addEventListener('click', () => toggleChatDrawer());

  const wireDrawerResize = (
    handleId: string,
    drawerId: string,
    getHeight: () => number,
    setHeight: (h: number) => void
  ) => {
    document.getElementById(handleId)?.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      const drawer = document.getElementById(drawerId);
      if (!drawer) return;
      e.preventDefault();
      const startY = e.clientY;
      const startH = drawer.getBoundingClientRect().height || getHeight();
      const maxH = Math.min(560, Math.max(260, window.innerHeight - 140));
      const onMove = (ev: PointerEvent) => {
        const nextH = Math.round(Math.max(220, Math.min(maxH, startH + (startY - ev.clientY))));
        setHeight(nextH);
        drawer.style.height = `${nextH}px`;
      };
      const onUp = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        window.removeEventListener('pointercancel', onUp);
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      window.addEventListener('pointercancel', onUp);
    });
  };
  wireDrawerResize('chat-resize-handle', 'chat-drawer', () => state.chatHeightPx, (h) => {
    state.chatHeightPx = h;
  });
  wireDrawerResize('players-resize-handle', 'players-drawer', () => state.playersHeightPx, (h) => {
    state.playersHeightPx = h;
  });

  document.getElementById('bottom-chat-form')?.addEventListener('submit', (e) => {
    e.preventDefault();
    const inp = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const text = inp.value.trim();
    if (!text) return;
    inp.value = '';
    const cmd = parseChatCommand(text, state.lastPagerName || state.online.lastPageSender);

    if (cmd.kind === 'balance') {
      balanceTeamsByOs();
      toggleChatDrawer(true);
      return;
    }
    if (cmd.kind === 'help') {
      appendLocalChatNotice(
        L(
          'Commands: /page (/w, /msg) <name> <msg> · /reply (/r) <msg> · /locate (/online) <name> · /me (/emote) <action> · /balance',
          '可用命令：/page (/w, /msg) <玩家> <私聊> · /reply (/r) <回复> · /locate (/online) <玩家> · /me (/emote) <动作> · /balance',
          'Befehle: /page (/w, /msg) <Name> <Nachricht> · /reply (/r) <Nachricht> · /locate (/online) <Name> · /me (/emote) <Aktion> · /balance',
          'คำสั่ง: /page (/w, /msg) <ชื่อ> <ข้อความ> · /reply (/r) <ข้อความ> · /locate (/online) <ชื่อ> · /me (/emote) <ท่าทาง> · /balance',
          'Lệnh: /page (/w, /msg) <tên> <tin> · /reply (/r) <tin> · /locate (/online) <tên> · /me (/emote) <hành động> · /balance'
        )
      );
      return;
    }
    if (cmd.kind === 'notice') {
      appendLocalChatNotice(L(cmd.messageEn, cmd.messageZh, cmd.messageDe, cmd.messageTh, cmd.messageVi));
      return;
    }

    if (isLiveOnline()) {
      if (!state.online.connected) {
        openOnlineAuthModal('signin');
        return;
      }
      if (cmd.kind === 'locate') {
        state.pendingLocateName = cmd.name;
        toggleChatDrawer(true);
        void sendLobbyCommand('locate', { name: cmd.name })
          .then((ev) => applyLobbyEvents(ev))
          .catch((err) => showToast(String(err), 'warning'));
        return;
      }
      const inRoom = state.online.room.inRoom;
      let sendToVisitedLobby = inRoom && state.chatChannel === 'lobby';
      let to: string[] = [];
      if (cmd.kind === 'page' || cmd.kind === 'reply') {
        const hasMemberRoster = state.online.room.members.length > 0 || state.online.members.length > 0;
        const resolved = hasMemberRoster
          ? resolvePageRecipient(
              cmd.name,
              inRoom,
              state.online.room.visitingLobby,
              state.online.room.members,
              state.online.members
            )
          : null;
        if (resolved) {
          to = [resolved.canonicalName];
          sendToVisitedLobby = resolved.visit;
        } else if (hasMemberRoster) {
          showToast(
            L(
              `Player "${cmd.name}" is not in your room or visited lobby.`,
              `当前房间或大厅中未找到玩家「${cmd.name}」`,
              `Spieler „${cmd.name}“ befindet sich nicht in deinem Raum oder der besuchten Lobby.`
            ,
              `ไม่พบผู้เล่น "${cmd.name}" ในห้องของคุณหรือล็อบบี้ที่เปิดดู`,
              `Người chơi "${cmd.name}" không có trong phòng hoặc sảnh hiện tại.`
            ),
            'warning'
          );
          return;
        } else {
          to = [cmd.name];
        }
      } else if (state.chatChannel === 'room' && !inRoom) {
        showToast(
          L(
            'You are not currently in a game room.',
            '您当前不在任何游戏房间内',
            'Du befindest dich derzeit in keinem Spielraum.'
          ,
            'ขณะนี้คุณไม่ได้อยู่ในห้องเกม',
            'Hiện bạn không ở trong phòng đấu nào.'
          ),
          'info'
        );
        return;
      }
      const action = cmd.kind === 'emote';
      const body = cmd.text;
      if (!body) return;
      toggleChatDrawer(true);
      void sendLobbyChat(body, to, action, sendToVisitedLobby)
        .then((ev) => applyLobbyEvents(ev))
        .catch((err) => showToast(String(err), 'warning'));
      return;
    }

    if (cmd.kind === 'locate') {
      const found = state.onlinePlayers.find((p) => p.name.toLowerCase() === cmd.name.toLowerCase());
      appendLocalChatNotice(
        found
          ? L(
              `${found.name} is online (${found.status}).`,
              `${found.name} 当前在线（${found.status}）`,
              `${found.name} ist online (${found.status}).`
            ,
              `${found.name} ออนไลน์อยู่ (${found.status})`,
              `${found.name} đang trực tuyến (${found.status}).`
            )
          : L(`${cmd.name} is offline.`, `${cmd.name} 当前不在线。`, `${cmd.name} ist offline.`, `${cmd.name} ออฟไลน์อยู่`, `${cmd.name} đang ngoại tuyến.`)
      );
      return;
    }

    const now = new Date();
    const t = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
    const displayBody =
      cmd.kind === 'page' || cmd.kind === 'reply'
        ? `[PM → ${cmd.name}] ${cmd.text}`
        : cmd.kind === 'emote'
          ? `* ${state.user.name} ${cmd.text}`
          : cmd.text;
    state.chat[state.chatChannel].push({ time: t, from: state.user.name, text: displayBody });
    toggleChatDrawer(true);
    renderChatDrawer();
  });

  if (!keydownListenerWired) {
    keydownListenerWired = true;
    window.addEventListener('keydown', (e) => {
    const tag = document.activeElement?.tagName;
    const inInput = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      openCommandPalette();
      return;
    }
    if (e.key === 'Escape') {
      hideFileDropOverlay();
      closeLangMenu();
      closeCreditsRoll();
      closeModal();
      toggleChatDrawer(false);
      togglePlayersDrawer(false);
      return;
    }
    if (!inInput && state.subTab === 'lobbies' && !state.planetView && document.getElementById('modal-root')?.classList.contains('hidden')) {
      const list = getFilteredLobbies();
      if (!list.length) return;
      const idx = list.findIndex((r) => r.id === state.selectedRoomId);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        state.selectedRoomId = list[(idx + 1) % list.length].id;
        renderAll();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        state.selectedRoomId = list[(idx - 1 + list.length) % list.length].id;
        renderAll();
      } else if (e.key === 'Enter' && idx >= 0) {
        e.preventDefault();
        triggerLobbyPrimary(list[idx].id);
      }
    }
  });
    document.addEventListener('visibilitychange', () => {
      earthCtrl?.setPaused('doc-hidden', document.hidden);
      menuMusicController.setPaused('doc-hidden', document.hidden);
      syncCreditsRollExternalPause();
      if (document.hidden) {
        launcherWindowFocused = false;
        hideFileDropOverlay();
      } else if (typeof document.hasFocus === 'function') {
        launcherWindowFocused = document.hasFocus();
      }
    });
    window.addEventListener('blur', () => {
      launcherWindowFocused = false;
      hideFileDropOverlay();
      earthCtrl?.setPaused('window-blur', true);
    });
    window.addEventListener('dragenter', (e) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (nativeDragActive) return;
      html5DragDepth += 1;
      const names = extractHtml5DragNames(e.dataTransfer);
      showFileDropOverlay(names.length > 0 ? names : null);
    });
    window.addEventListener('dragover', (e) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    });
    window.addEventListener('dragleave', (e) => {
      if (nativeDragActive) return;
      if (html5DragDepth > 0) {
        html5DragDepth -= 1;
      }
      const leftViewport =
        e.relatedTarget === null &&
        typeof e.clientX === 'number' &&
        typeof e.clientY === 'number' &&
        (e.clientX <= 0 || e.clientY <= 0 || e.clientX >= window.innerWidth || e.clientY >= window.innerHeight);
      if (fileDropOverlayVisible && (html5DragDepth <= 0 || leftViewport)) {
        hideFileDropOverlay();
      }
    });
    window.addEventListener('dragend', () => {
      if (!nativeDragActive && fileDropOverlayVisible) {
        hideFileDropOverlay();
      }
    });
    window.addEventListener('drop', (e) => {
      if (html5DragDepth <= 0 && !isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (nativeDragActive) return;
      const names = extractHtml5DragNames(e.dataTransfer);
      hideFileDropOverlay();
      if (!isTauriRuntime() && names.length > 0) {
        const summary = classifyDroppedPaths(names);
        if (summary.replays.length > 0) {
          showToast(
            L(
              'Watching dropped replays requires the native Tauri desktop app',
              '拖放观战录像需要运行桌面客户端',
              'Zum Ansehen abgelegter Replays ist die Desktop-App erforderlich'
            ,
              'การเปิดดูรีเพลย์ที่ลากวางต้องใช้แอปเดสก์ท็อป',
              'Xem replay kéo thả yêu cầu ứng dụng máy tính'
            ),
            'info'
          );
        } else if (summary.maps.length > 0) {
          void importDroppedOrPickedMaps(summary.maps);
        } else {
          showToast(
            L(
              'Drop a .map/.mpr/.yrm map or .json/.json.gz replay in the desktop app',
              '请在桌面客户端中拖入 .map/.mpr/.yrm 地图或 .json/.json.gz 录像',
              'Lege eine .map/.mpr/.yrm-Karte oder ein .json/.json.gz-Replay in der Desktop-App ab'
            ,
              'ลากไฟล์แผนที่ (.map/.mpr/.yrm) หรือรีเพลย์ (.json/.json.gz) มาวางในแอปเดสก์ท็อป',
              'Kéo thả bản đồ (.map/.mpr/.yrm) hoặc replay (.json/.json.gz) vào ứng dụng máy tính'
            ),
            'info'
          );
        }
      }
    });
    window.addEventListener('focus', () => {
      launcherWindowFocused = true;
      earthCtrl?.setPaused('window-blur', false);
    });
    window.addEventListener(
      'pointerdown',
      () => {
        if (state.engine.audioCuesEnabled) {
          audioCueManager.unlock();
          if (state.engine.uiClickSoundsEnabled) uiClickSound.unlock();
        }
      },
      { passive: true }
    );
    window.addEventListener(
      'keydown',
      () => {
        if (state.engine.audioCuesEnabled) {
          audioCueManager.unlock();
          if (state.engine.uiClickSoundsEnabled) uiClickSound.unlock();
        }
      },
      { passive: true }
    );
    document.addEventListener(
      'click',
      (e) => {
        if (findUiClickTarget(e.target)) {
          playUiButtonClick(false);
        }
      },
      true
    );
  }
}

let keydownListenerWired = false;
let telemetryPollTimer: ReturnType<typeof setInterval> | null = null;

function stopTelemetryPoll(): void {
  if (telemetryPollTimer !== null) {
    clearInterval(telemetryPollTimer);
    telemetryPollTimer = null;
  }
}

// Startup reveal. index.html starts as <html class="app-booting">, which covers the page
// (styles.css), and the window starts hidden (tauri.conf.json). Boot shows both at once when the
// first full frame is ready: the saved settings applied and rendered, the pictures in view decoded
// and the globe drawn. Every wait is capped, so nothing slow holds the launcher back for long.
const APP_REVEAL_MEDIA_WAIT_MS = 1500;
/** Some engines decode pictures only for a page on screen; those then appear with the fade. */
const APP_REVEAL_PICTURE_WAIT_MS = 400;
/** A saved, valid game folder is confirmed in milliseconds; a first-run search can take long. */
const APP_REVEAL_INSTALL_WAIT_MS = 800;
const APP_REVEAL_WINDOW_WAIT_MS = 500;
const APP_REVEAL_FAILSAFE_MS = 10_000;
const APP_REVEAL_FADE_MS = 220;
let appRevealState: 'booting' | 'revealing' | 'revealed' = 'booting';

function waitMs(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

/** Resolves after the page has drawn `count` frames, or after `maxMs` if it is not drawing. */
function afterFrames(count: number, maxMs: number): Promise<void> {
  return new Promise((resolve) => {
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      resolve();
    };
    window.setTimeout(finish, maxMs);
    const step = (left: number) => {
      if (left <= 0) finish();
      else requestAnimationFrame(() => step(left - 1));
    };
    step(count);
  });
}

/** Decodes the pictures in view, so they appear with the page instead of a moment after it. */
function decodeVisibleImages(): Promise<void> {
  const viewW = window.innerWidth;
  const viewH = window.innerHeight;
  const pending: Promise<void>[] = [];
  for (const img of Array.from(document.querySelectorAll('img'))) {
    if (!img.getAttribute('src') || typeof img.decode !== 'function') continue;
    const r = img.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0 || r.bottom <= 0 || r.right <= 0 || r.top >= viewH || r.left >= viewW) {
      continue;
    }
    pending.push(img.decode().catch(() => undefined));
  }
  return Promise.all(pending).then(() => undefined);
}

/** Shows the window and fades the page in. Only the first call does anything. */
async function revealApp(): Promise<void> {
  if (appRevealState !== 'booting') return;
  appRevealState = 'revealing';
  performance.mark?.('vera:reveal');
  // The page reveal goes ahead even if the window call fails or never answers; the app then shows
  // the window by itself.
  await Promise.race([revealMainWindow().catch(() => undefined), waitMs(APP_REVEAL_WINDOW_WAIT_MS)]);
  // Let the shown window draw the still covered page once, so the fade starts from a finished frame.
  await afterFrames(2, 150);
  const root = document.documentElement;
  root.classList.add('app-revealing');
  root.classList.remove('app-booting');
  menuMusicController.setPaused('booting', false);
  window.setTimeout(() => {
    root.classList.remove('app-revealing');
    appRevealState = 'revealed';
  }, APP_REVEAL_FADE_MS + 80);
}

/** Reveals the launcher once the rendered page's pictures and globe are ready, or after a cap. */
async function revealWhenReady(): Promise<void> {
  if (appRevealState !== 'booting') return;
  performance.mark?.('vera:ui-ready');
  try {
    const media = Promise.all([
      document.fonts?.ready,
      earthCtrl?.whenFirstFrame(),
      Promise.race([decodeVisibleImages(), waitMs(APP_REVEAL_PICTURE_WAIT_MS)]),
    ]);
    await Promise.race([media.catch(() => undefined), waitMs(APP_REVEAL_MEDIA_WAIT_MS)]);
  } catch {
    // Showing the launcher matters more than waiting for its pictures.
  }
  await revealApp();
}

/** Boots the launcher; if boot stalls or fails before its reveal, shows what there is instead. */
function startLauncher(): void {
  window.setTimeout(() => void revealApp(), APP_REVEAL_FAILSAFE_MS);
  boot().catch((err: unknown) => {
    console.error('[boot]', err);
    void revealApp();
  });
}

async function boot(): Promise<void> {
  performance.mark?.('vera:boot');
  // The menu music starts with the page instead of under the startup cover.
  if (appRevealState === 'booting') menuMusicController.setPaused('booting', true);
  launcherWindowFocused = readDocumentFocused();
  // Optional ?lang=de|zh-CN|en and ?view=skirmish|campaign|mods|replays|maps URL params for preview testing
  const params = new URLSearchParams(window.location.search);
  const urlLang = params.get('lang');
  const parsedUrlLang = normalizeUiLang(urlLang);
  if (parsedUrlLang) state.lang = parsedUrlLang;
  document.documentElement.lang = state.lang;
  const urlView = params.get('view');
  if (params.get('previewOverlay') === '1') {
    state.engine.previewOverlay = true;
  }
  if (urlView === 'skirmish') {
    state.topSection = 'skirmish';
    state.subTab = 'skirmish';
  } else if (urlView === 'campaign') {
    state.topSection = 'campaign';
    state.subTab = 'campaign';
  } else if (urlView === 'mods') {
    state.topSection = 'library';
    state.subTab = 'mods';
  } else if (urlView === 'maps') {
    state.topSection = 'library';
    state.subTab = 'maps';
  } else if (urlView === 'replays') {
    state.topSection = 'replays';
    state.subTab = 'replays';
  }

  if (params.get('orbit') === '1') {
    state.planetView = true;
    document.body.classList.add('planet-view');
  }

  if (isLiveOnline() && !state.online.room.inRoom) {
    state.activeRoom.joined = false;
  }

  wireStaticListeners();
  applyUiScale(state.engine.uiScale);
  renderAll();
  if (state.engine.audioCuesEnabled && state.engine.uiClickSoundsEnabled) {
    uiClickSound.preload();
  }
  earthCtrl = initSpinningEarth(state.engine.backdropMode) ?? null;
  earthCtrl?.setPaused('doc-hidden', document.hidden);
  syncEarthBackdropState();

  if (!isTauriRuntime()) {
    syncMenuMusicState();
    if (urlView === 'credits') {
      openCreditsRoll();
    }
    void revealWhenReady();
    return;
  }

  // Subscribe to native engine & VERA Online Cloudflare backend events
  await onEngineStarted((runningState) => {
    state.engine.running = runningState;
    state.engine.handoffPhase = 'starting';
    if (creditsRollController.isOpen()) {
      closeCreditsRoll();
    }
    syncEarthBackdropState();
    syncMenuMusicState();
    renderAll();
  });
  await onEngineHandoff((handoff) => {
    if (state.engine.running && state.engine.running.pid !== handoff.pid) return;
    state.engine.handoffPhase = handoff.phase;
    renderLaunchOverlay();
    if (handoff.phase === 'visible') {
      setTimeout(() => {
        if (state.engine.handoffPhase === 'visible') {
          state.engine.handoffPhase = 'dismissed';
          renderLaunchOverlay();
        }
      }, 1800);
    }
  });
  await onEngineExited((exitEvent) => {
    handleEngineExit(exitEvent);
  });
  if (typeof onNativeDragDropEvent === 'function') {
    await onNativeDragDropEvent((ev) => {
      handleNativeDragDropEvent(ev);
    });
  } else {
    await onNativeFileDrop((paths) => {
      void handleNativeFileDrop(paths);
    });
  }
  await onInstallerDownloadProgress((progress) => {
    state.updates.downloadProgress = progress;
    updateLiveDownloadProgressDom(progress, state.lang);
  });
  await onDeepLink((action) => {
    void handleDeepLinkAction(action);
  });
  await onLobbyStatus((status) => applyLobbyStatus(status));
  await onLobbyEvents((payload) => applyLobbyEvents(payload));
  await onLobbySnapshot((snap) => applyLobbySnapshot(snap));
  await onLobbyUpgradeRequired((ev) => {
    state.online.upgradeRequiredMessage = ev.message;
    state.engine.skippedEngineVersion = null;
    showToast(ev.message, 'warning');
    renderAll();
    void refreshUpdates(false);
  });
  await onLobbyMaintenance((ev) => {
    state.online.maintenanceMessage = ev.message;
    showToast(ev.message, 'warning');
    renderAll();
  });

  // Hydrate persisted desktop config & validate install in Tauri runtime
  const [cfg, runningNow] = await Promise.all([
    loadConfig().catch(() => null),
    getEngineStatus().catch(() => null),
  ]);
  state.engine.running = runningNow;
  if (runningNow) {
    state.engine.handoffPhase = 'dismissed';
  }

  if (cfg) {
    state.engine.veraBin = cfg.veraBin;
    state.engine.ra2Dir = cfg.ra2Dir;
    state.engine.customMapsDir = cfg.customMapsDir ?? null;
    state.engine.hideOnLaunch = cfg.hideOnLaunch ?? false;
    state.engine.autoCheckUpdates = cfg.autoCheckUpdates ?? true;
    state.engine.skippedEngineVersion = cfg.skippedEngineVersion ?? null;
    state.engine.skippedLauncherVersion = cfg.skippedLauncherVersion ?? null;
    state.engine.discordRpcEnabled = cfg.discordRpcEnabled ?? false;
    state.engine.discordAppId = cfg.discordAppId ?? null;
    state.engine.audioCuesEnabled = cfg.audioCuesEnabled ?? true;
    state.engine.audioCuesVolume = clampAudioVolume(cfg.audioCuesVolume ?? 70);
    state.engine.audioCuesOnlyWhenUnfocused = cfg.audioCuesOnlyWhenUnfocused ?? false;
    state.engine.desktopAlertsEnabled = cfg.desktopAlertsEnabled ?? true;
    state.engine.uiClickSoundsEnabled = cfg.uiClickSoundsEnabled ?? true;
    if (state.engine.audioCuesEnabled && state.engine.uiClickSoundsEnabled) {
      uiClickSound.preload();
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
    syncEarthBackdropState();
    syncMenuMusicState();
    if (cfg.lobbyUrl && cfg.lobbyUrl.trim()) {
      state.online.lobbyUrl = cfg.lobbyUrl.trim().replace(/\/+$/, '');
    }
    state.user.name = cfg.playerName || state.user.name;
    state.user.avatarId = normalizeAvatarId(cfg.avatarId);
    const humanSeat = state.skirmish.seats.find((s) => !s.isAi);
    if (humanSeat) humanSeat.name = state.user.name;
    state.user.activeMod = cfg.activeMod;
    const parsedCfgLang = normalizeUiLang(cfg.uiLang);
    if (!parsedUrlLang && parsedCfgLang) state.lang = parsedCfgLang;
    state.translateLang = normalizeTranslateLang(cfg.translateLang || state.translateLang);
    document.documentElement.lang = state.lang;
  } else {
    syncEarthBackdropState();
    syncMenuMusicState();
  }

  if (urlView === 'credits') {
    openCreditsRoll();
  } else if (creditsRollController.isOpen()) {
    creditsRollController.refreshLocale();
    creditsRollController.syncMusicDisplay();
  }

  const detecting = detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
  // Without a valid saved game folder, detection searches the disk (on macOS it may also wait for
  // a folder-access prompt). The launcher then shows itself with the saved settings meanwhile, and
  // fills the install in when the search ends.
  let installKnown = false;
  window.setTimeout(() => {
    if (installKnown) return;
    renderAll();
    void revealWhenReady();
  }, APP_REVEAL_INSTALL_WAIT_MS);
  const det = await detecting;
  installKnown = true;
  if (det) {
    if (!state.engine.veraBin && det.veraBin) state.engine.veraBin = det.veraBin;
    if (!state.engine.ra2Dir && det.ra2Dir) state.engine.ra2Dir = det.ra2Dir;
    state.engine.ra2Valid = det.ra2Valid;
    state.engine.isAppBundle = det.isAppBundle;
    state.engine.veraDataDir = det.veraDataDir;
    state.engine.retailArchives = det.retailArchives ?? [];
  }
  syncAchievementsNow({ notify: false });
  renderAll();
  // The first render with the saved language, scale, name and install; what follows loads data.
  void revealWhenReady();

  if (isLiveOnline()) {
    const existingLobbyStatus = await fetchLobbyStatus(state.online.lobbyUrl).catch(() => null);
    if (existingLobbyStatus) applyLobbyStatus(existingLobbyStatus);
  }

  await Promise.all([
    state.engine.veraBin ? refreshEngineProbe(true) : Promise.resolve(),
    refreshLocalCatalogs(),
    isLiveOnline() ? refreshOnlinePublicData() : Promise.resolve(),
  ]);

  if (state.engine.discordRpcEnabled) {
    void configureDiscordRpc(true, state.engine.discordAppId)
      .then((st) => {
        if (st) state.discord.status = st;
        syncDiscordPresence(true);
      })
      .catch(() => {});
  } else {
    void getDiscordRpcStatus()
      .then((st) => {
        if (st) state.discord.status = st;
      })
      .catch(() => {});
  }

  if (state.engine.autoCheckUpdates) {
    void refreshUpdates(true);
  }

  const coldLinks = await takePendingDeepLinks().catch(() => []);
  if (coldLinks.length > 0) {
    void handleDeepLinkAction(coldLinks[coldLinks.length - 1]);
  }

  // Keep public telemetry (online count, RTT, leaderboard) fresh even before signing in
  stopTelemetryPoll();
  if (isLiveOnline()) {
    telemetryPollTimer = setInterval(() => {
      if (!state.online.connected) {
        void fetchLobbyStats(state.online.lobbyUrl)
          .then((st) => {
            if (st) {
              state.online.stats = st;
              renderChrome();
            }
          })
          .catch(() => {});
      }
    }, 30000);
  }
}

export const __test = {
  state,
  boot,
  startLauncher,
  revealApp,
  revealWhenReady,
  appRevealState: () => appRevealState,
  setAppRevealState: (next: typeof appRevealState) => {
    appRevealState = next;
  },
  stopTelemetryPoll,
  renderAll,
  setTopSection,
  setSubTab,
  setUiLang,
  toggleUiLang,
  toggleLangMenu,
  closeLangMenu,
  openAccountModal,
  openCommandPalette,
  openUpdatesCenter,
  refreshUpdates,
  handleDeepLinkAction,
  syncDiscordPresence,
  applyLobbyStatus,
  applyLobbyEvents,
  applyLobbySnapshot,
  handleQuickMatchPairing,
  handleGameStartedEvent,
  audioCueManager,
  uiClickSound,
  toggleAudioCuesMute,
  menuMusicController,
  syncMenuMusicState,
  toggleMenuMusicMute,
  selectMenuMusicTrack,
  skipMenuMusicTrack,
  setMenuMusicExtraTracks,
  handleNativeFileDrop,
  handleNativeDragDropEvent,
  showFileDropOverlay,
  hideFileDropOverlay,
  recordRecentMap,
  hostRoomWithMap,
  openMapLightbox,
  openLocalMapLightbox,
  openOnlineMapLightbox,
  openActiveRoom,
  buildHostOptionsPayload,
  hydrateActiveRoomFromHostOptions,
  handleEngineExit,
  refreshLocalCatalogs,
  ensureHdPreview,
  setHtmlPreservingImages,
  resetPreviewStabilityState,
  openSkirmishMapPickerModal,
  openMapPickerModal,
  openRandomMapModal,
  openCreateRoomModal,
  persistConfig,
  closeModal,
  openOnlineAuthModal,
  openPlayerCard,
  ensureMyProfileLoaded,
  performSignIn,
  performSignOut,
  joinAsSpectator,
  leaveActiveRoom,
  triggerResumeOnlineMatch,
  ensureHostMapProbed,
  toggleRoomJoinQueue,
  toggleQuickMatch,
  togglePlanetView,
  creditsRollController,
  openCreditsRoll,
  closeCreditsRoll,
  setCreditsUiEnabled,
  stopQuickMatchSearchTimer,
  cleanupQuickMatchObservers,
  renderLiveActivityHud,
  patchQuickMatchLiveDom,
  applyResolvedQuickMatchSetup,
  resolveRoomRandomPicksBeforeStart,
  syncGuestMapAndReady,
  startOnlineRoomMatch,
  publishHostOptions,
  syncAchievementsNow,
  triggerRealSkirmishLaunch,
};

if (
  typeof window !== 'undefined' &&
  !(window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__
) {
  startLauncher();
}
