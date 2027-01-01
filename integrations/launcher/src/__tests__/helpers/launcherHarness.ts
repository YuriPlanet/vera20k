import fs from 'node:fs';
import path from 'node:path';
import { expect, vi } from 'vitest';
import { resetRoomReports } from '../../features/roomReadiness';
import type {
  LocalMapEntry,
  MapCardPreview,
  ProbeResult,
} from '../../backend/tauriBridge';

export const flushAsync = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

export const mocks = {
  isTauriRuntime: vi.fn(() => false),
  isSimulatedLobby: vi.fn(() => false),
  loadConfig: vi.fn(async () => null as unknown),
  saveConfig: vi.fn(async () => {}),
  detectInstall: vi.fn(async () => null as unknown),
  queryVeraVersion: vi.fn(async () => null as unknown),
  runVeraProbe: vi.fn(async () => null as unknown),
  runVeraGenerateMap: vi.fn(async () => null as unknown),
  listLocalMaps: vi.fn(async () => ({ maps: [] as LocalMapEntry[], dirsScanned: [] as string[] })),
  listLocalMods: vi.fn(async () => ({ modsDir: '/mods', available: true, mods: [] })),
  importMod: vi.fn(async () => null as string | null),
  listLocalReplays: vi.fn(async () => ({ replaysDir: '/replays', replays: [] })),
  renderMapPreview: vi.fn(
    async (
      _bin?: string,
      _ra2?: string,
      _mapPath?: string,
      _w?: number,
      _h?: number,
      _thumbOnly?: boolean
    ) => null as unknown
  ),
  inspectMapCardPreviews: vi.fn(async (_bin?: string | null, _paths?: string[]) => [] as MapCardPreview[]),
  getCachedMapPreviewPaths: vi.fn(async (_bin?: string | null, _paths?: string[]) => [] as string[]),
  getEngineStatus: vi.fn(async () => null as unknown),
  launchSkirmish: vi.fn(async () => null as unknown),
  launchCampaign: vi.fn(async () => null as unknown),
  launchVeraDirect: vi.fn(async () => ({
    pid: 7777,
    runDir: '/tmp/run',
    spawnIniPath: '',
    commandPreview: 'VERA20K --no-mod',
    usedBundleDir: false,
  })),
  launchReplay: vi.fn(async () => null as unknown),
  stopRunningEngine: vi.fn(async () => true),
  onEngineStarted: vi.fn(async () => () => {}),
  onEngineHandoff: vi.fn(async () => () => {}),
  onEngineExited: vi.fn(async () => () => {}),
  pickVeraBinaryDialog: vi.fn(async () => null as string | null),
  pickRa2FolderDialog: vi.fn(async () => null as string | null),
  pickCustomMapsFolderDialog: vi.fn(async () => null),
  pickMapFileDialog: vi.fn(async () => null),
  pickMapFilesMultiDialog: vi.fn(async () => [] as string[]),
  pickReplayFileDialog: vi.fn(async () => null),
  pickSaveDiagZipDialog: vi.fn(async () => null),
  openInFileManager: vi.fn(async () => {}),
  onNativeDragDropEvent: vi.fn(async (_cb: (ev: { type: string; paths?: string[] }) => void) => () => {}),
  onNativeFileDrop: vi.fn(async () => () => {}),
  exportDiagnosticsZip: vi.fn(async () => null as unknown),
  importMapFiles: vi.fn(async () => [] as LocalMapEntry[]),
  renameReplayFile: vi.fn(async () => null as unknown),
  deleteReplayFile: vi.fn(async () => {}),
  getClassicMenuPreview: vi.fn(async (_ra2Dir?: string) => null as string | null),
  checkUpdates: vi.fn(async () => null as unknown),
  downloadEngineInstaller: vi.fn(async () => null as unknown),
  cancelEngineDownload: vi.fn(async () => {}),
  openDownloadedInstaller: vi.fn(async () => {}),
  openExternalUrl: vi.fn(async () => {}),
  onInstallerDownloadProgress: vi.fn(async () => () => {}),
  configureDiscordRpc: vi.fn(async (enabled: boolean, appId: string | null) => ({
    enabled,
    connected: false,
    hasAppId: Boolean(appId && /^\d{17,22}$/.test(appId.trim())),
    appIdSource: appId ? 'config' : 'none',
    lastError: null,
  })),
  setDiscordPresence: vi.fn(async () => ({
    enabled: true,
    connected: true,
    hasAppId: true,
    appIdSource: 'config',
    lastError: null,
  })),
  getDiscordRpcStatus: vi.fn(async () => ({
    enabled: false,
    connected: false,
    hasAppId: false,
    appIdSource: 'none',
    lastError: null,
  })),
  takePendingDeepLinks: vi.fn(async () => [] as unknown[]),
  onDeepLink: vi.fn(async () => () => {}),
  requestWindowAttention: vi.fn(async () => true),
  DEFAULT_AUDIO_CUE_EVENTS: {
    matchFound: true,
    matchStarting: true,
    playerJoined: true,
    allReady: true,
    whisper: true,
    roomAlert: true,
  },
  DEFAULT_ENGINE_SETTINGS: {
    extraAnimations: true,
    translucentFog: false,
    highTerrainBuildingLift: false,
    pauseOnFocusLoss: false,
    inputDelayTicks: 15,
  },
  // Protocol v4 online backend mocks
  fetchLobbyStats: vi.fn(async () => null as unknown),
  fetchRejoinOffer: vi.fn(async () => null as unknown),
  rejoinSavedMatch: vi.fn(async () => ({ pid: 8888, backToRoom: false }) as unknown),
  forgetRejoin: vi.fn(async () => {}),
  fetchLobbyStatus: vi.fn(async () => null as unknown),
  fetchRememberedAccount: vi.fn(async () => null as unknown),
  forgetRememberedAccount: vi.fn(async () => {}),
  signInLobby: vi.fn(async () => null as unknown),
  signOutLobby: vi.fn(async () => {}),
  registerLobbyAccount: vi.fn(async () => null as unknown),
  verifyLobbyAccount: vi.fn(async () => null as unknown),
  forgotLobbyPassword: vi.fn(async () => null as unknown),
  resetLobbyPassword: vi.fn(async () => null as unknown),
  requestDeleteAccountCode: vi.fn(async () => ({ ok: true }) as unknown),
  deleteLobbyAccount: vi.fn(async () => ({ ok: true }) as unknown),
  renameLobbyAccount: vi.fn(async () => ({ name: 'NewCommander' }) as unknown),
  sendLobbyChat: vi.fn(async () => null as unknown),
  sendLobbyCommand: vi.fn(async (_operation: string, _payload?: unknown) => ({ events: [] })),
  translateLobbyText: vi.fn(async () => null as unknown),
  refreshLobbySnapshot: vi.fn(async () => null as unknown),
  fetchLobbyLeaderboard: vi.fn(async () => null as unknown),
  fetchLobbyPlayerProfile: vi.fn(async () => null as unknown),
  fetchOnlineMapCatalog: vi.fn(async () => null as unknown),
  downloadOnlineMap: vi.fn(async () => null as unknown),
  watchLiveMatch: vi.fn(async () => null as unknown),
  resumeLobbyMatch: vi.fn(async () => null as unknown),
  createLobbyRoom: vi.fn(async () => ({ events: [] })),
  joinLobbyRoom: vi.fn(async () => ({ events: [] })),
  leaveLobbyRoom: vi.fn(async () => ({ events: [] })),
  startQuickMatchQueue: vi.fn(async () => ({ events: [] })),
  cancelQuickMatchQueue: vi.fn(async () => ({ events: [] })),
  joinPairedQuickMatch: vi.fn(async () => ({ events: [] })),
  probeRoomMap: vi.fn(async () => null as unknown),
  uploadRoomMap: vi.fn(async () => null as unknown),
  downloadRoomMap: vi.fn(async (_bin: string | null, _sha: string, _name: string, _onTransfer: () => void) => null as unknown),
  launchOnlineMatch: vi.fn(async () => ({ pid: 7778, runDir: '/tmp/run' }) as unknown),
  resumeOnlineMatch: vi.fn(async () => ({
    pid: 8888,
    runDir: '/tmp/resume',
    spawnIniPath: '/tmp/resume/spawn.ini',
    commandPreview: 'VERA20K -SPAWN',
    usedBundleDir: false,
  }) as unknown),
  onLobbyStatus: vi.fn(async () => () => {}),
  onLobbyEvents: vi.fn(async () => () => {}),
  onLobbySnapshot: vi.fn(async () => () => {}),
  onLobbyUpgradeRequired: vi.fn(async () => () => {}),
  onLobbyMaintenance: vi.fn(async () => () => {}),
  revealMainWindow: vi.fn(async () => {}),
  enterFullLauncher: vi.fn(async () => {}),
};

export const mockEarthCtrl = {
  setPaused: vi.fn(),
  setMode: vi.fn(),
  isPaused: vi.fn(() => false),
  getMode: vi.fn(() => 'full' as const),
  whenFirstFrame: vi.fn(() => Promise.resolve()),
};

export const repoRoot = path.resolve(__dirname, '../../..');
export const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
export const BODY_HTML = (bodyMatch ? bodyMatch[1] : indexHtml).replace(
  /<script[\s\S]*?<\/script>/gi,
  ''
);

export function mountFreshDom(): void {
  document.body.innerHTML = BODY_HTML;
}

export function assertNoDuplicateIds(contextLabel: string): void {
  const seen = new Map<string, number>();
  document.querySelectorAll('[id]').forEach((el) => {
    const id = el.id;
    if (!id) return;
    seen.set(id, (seen.get(id) ?? 0) + 1);
  });
  const dupes = [...seen.entries()].filter(([, count]) => count > 1);
  expect(dupes, `Duplicate DOM IDs in ${contextLabel}`).toEqual([]);
}

export function sampleProbe(): ProbeResult {
  return {
    version: '0.4.6:abc1234',
    rules_digest: 'a'.repeat(64),
    mod: null,
    shared_starts: true,
    generate_map: true,
    rules_parts: {
      v: 1,
      digest: 'a'.repeat(64),
      files: [
        { id: 'rules', name: 'rulesmd.ini', source: 'retail', digest: '1111111111222222', changed: false },
        {
          id: 'art',
          name: 'artmd.ini',
          source: 'mod',
          digest: '3333333333444444',
          changed: true,
          sections: ['E1', 'MTNK'],
        },
        { id: 'ai', name: 'aimd.ini', source: 'retail', digest: '5555555555666666', changed: false },
      ],
    },
  };
}

export type LauncherTestApp = (typeof import('../../main'))['__test'];

export function resetLauncherState(app: LauncherTestApp): void {
  vi.clearAllMocks();
  mountFreshDom();
  // The startup reveal runs once per page; tests start from a launcher that has shown itself.
  app.setAppRevealState('revealed');
  document.documentElement.classList.remove('app-booting', 'app-revealing');
  app.menuMusicController.setPaused('booting', false);
  app.closeModal();
  app.state.lang = 'en';
  document.documentElement.lang = 'en';
  app.state.topSection = 'multiplayer';
  app.state.subTab = 'lobbies';
  app.state.socialPanels = { multiplayer: 'chat', other: null };
  app.state.lobbyPreviewEnded = false;
  app.state.showSpawnOverlay = true;
  app.state.user.activeMod = null;
  app.state.user.originalGame = false;
  app.state.engine.checkingMod = undefined;
  app.state.engine.importingMod = false;
  app.state.engine.modError = undefined;
  app.state.user.isGuest = false;
  app.state.online.connected = false;
  app.state.online.signInBusy = false;
  app.state.online.stats = null;
  app.state.online.members = [];
  app.state.online.liveMatches = [];
  app.state.online.liveRunning = [];
  app.state.online.leaderboard = undefined;
  app.state.online.selectedSeason = null;
  app.state.leaderboardSearch = '';
  app.state.online.features = [];
  app.state.online.room.inRoom = false;
  resetRoomReports(app.state.online.room);
  app.state.online.room.roomProbe = null;
  app.state.online.room.localMapPath = null;
  app.state.online.room.localMapProbe = null;
  app.state.online.room.visitingLobby = false;
  app.state.online.room.isQuickMatch = false;
  app.state.online.room.qmAutoStarted = false;
  app.state.online.room.unpublished = null;
  app.state.online.room.stagingDigest = '';
  app.state.online.room.randomMapMeta = null;
  app.state.online.room.seed = 4242;
  app.state.online.room.seedFromHostOptions = false;
  app.state.online.room.autoReady = true;
  app.state.online.room.startSuppressedAutoReady = false;
  app.state.online.room.activeMatchId = null;
  app.state.online.lastPageSender = null;
  app.state.online.maintenanceMessage = null;
  app.state.online.upgradeRequiredMessage = null;
  app.state.online.resumableMatch = null;
  app.state.online.rejoinOffer = null;
  app.state.online.endedMatchId = null;
  app.state.online.rejoining = false;
  app.state.activeRoom.modeId = 1;
  app.state.activeRoom.mode = 'Battle';
  app.state.activeRoom.options.superweaponLimit = 0;
  app.state.activeRoom.spectatorQueue = [];
  app.state.engine.veraBin = null;
  app.state.engine.rejectedVeraBin = null;
  app.state.engine.restoringVeraBin = null;
  app.state.engine.matchDefaults = null;
  app.state.campaign.selectedCampaignId = 'ALL1';
  app.state.campaign.selectedScenario = 'ALL01UMD.MAP';
  app.state.campaign.search = '';
  app.state.campaign.difficulty = null;
  app.state.campaign.gameSpeed = null;
  app.state.skirmish.gameSpeed = null;
  app.state.skirmish.cheats = null;
  app.state.campaign.cheats = null;
  app.state.lastPage = null;
  app.state.engine.ra2Dir = null;
  app.state.engine.ra2Valid = false;
  app.state.engine.hideOnLaunch = false;
  app.state.engine.autoCheckUpdates = true;
  app.state.engine.skippedEngineVersion = null;
  app.state.engine.skippedLauncherVersion = null;
  app.state.engine.discordRpcEnabled = false;
  app.state.engine.discordAppId = null;
  app.state.engine.audioCuesEnabled = true;
  app.state.engine.audioCuesVolume = 70;
  app.state.engine.audioCuesOnlyWhenUnfocused = false;
  app.state.engine.desktopAlertsEnabled = true;
  app.state.engine.uiClickSoundsEnabled = true;
  app.uiClickSound.resetCooldown();
  app.state.engine.audioCueEvents = { ...mocks.DEFAULT_AUDIO_CUE_EVENTS };
  app.state.engine.menuMusicEnabled = true;
  app.state.engine.menuMusicVolume = 35;
  app.state.engine.menuMusicExtraTracks = false;
  app.state.engine.running = null;
  app.syncMenuMusicState();
  app.menuMusicController.selectTrack(0, false);
  app.state.discord.status = null;
  app.state.discord.preferencesLoaded = false;
  app.state.discord.lastKey = '';
  app.state.discord.qmStartedEpochSec = null;
  app.state.pendingDeepLink = null;
  app.state.updates.checking = false;
  app.state.updates.result = null;
  app.state.updates.downloading = false;
  app.state.updates.downloadProgress = null;
  app.state.updates.downloadedInstaller = null;
  app.state.updates.downloadError = null;
  app.state.engine.handoffPhase = null;
  app.state.engine.previewOverlay = false;
  app.state.engine.liveProbeJson = null;
  app.state.engine.probing = false;
  app.state.engine.versionStr = null;
  app.state.engine.showRawProbe = false;
  app.state.engine.backdropMode = 'full';
  app.state.engine.pauseBackdropInGame = true;
  app.state.engine.uiScale = 100;
  app.state.engine.retailArchives = [];
  app.state.engine.preflightBannerDismissed = false;
  app.state.engine.engineSettings = { ...mocks.DEFAULT_ENGINE_SETTINGS };
  app.state.localMaps = [];
  app.state.localMods = null;
  app.state.localReplays = [];
  app.state.skirmishPresets = [];
  app.state.favoriteMaps = [];
  app.state.recentMaps = [];
  app.state.favoriteReplays = [];
  app.state.savedMapSeeds = [];
  app.state.pendingHostMap = null;
  app.stopQuickMatchSearchTimer();
  app.cleanupQuickMatchObservers();
  app.state.qm.poolIndex = 0;
  Object.assign(app.state.online.qm, {
    inQueue: false, paired: null, asked: false, cancelled: false, dropped: null, cancelling: null, stray: false,
  });
  app.state.onlineMapSort = 'players';
  app.state.onlineMapCategory = 'choice';
  app.state.onlineMapPlayers = app.state.onlineMapSize = 'all';
  for (const key of ['skirmish', 'room', 'online']) window.localStorage.removeItem('vera-map-view-' + key);
  app.state.roomMapSort = 'name';
  app.state.mapFilter = { onlyFavorites: false, players: 'all', size: 'all', theater: 'all', source: 'all', sort: 'name' };
  app.state.replayFilter = { search: '', playableOnly: false, onlyFavorites: false };
  app.state.hdPreviews = {};
  app.state.hdPreviewLoading.clear();
  app.state.hdPreviewFailed.clear();
  app.resetPreviewStabilityState();
  app.state.skirmish.mapPath = '';
  app.state.skirmish.mapSort = 'name';
  app.hideFileDropOverlay();
  app.resetStartupChooser();
  app.state.skirmish.teamsCount = 2;
  app.state.skirmish.gameMode = 1;
  app.state.skirmish.techLevel = 10;
  app.state.skirmish.buildOffAlly = false;
  app.state.skirmish.fogOfWar = false;
  app.state.skirmish.multiEngineer = false;
  app.state.skirmish.harvesterTruce = false;
  app.state.skirmish.alliesAllowed = true;
  app.state.skirmish.seats = [
    { id: 'sk-human', name: 'Halvor', isAi: false, sideIndex: 0, colorIndex: 2, team: 0, start: 0, aiDifficulty: 1 },
    { id: 'sk-ai-1', name: 'VERA AI #1', isAi: true, sideIndex: -1, colorIndex: 1, team: 1, start: 0, aiDifficulty: 1 },
  ];
  app.state.activeRoom.joined = true;
  app.state.activeRoom.mode = 'Battle';
  app.state.activeRoom.teamsCount = 2;
  app.state.activeRoom.maxUsers = 8;
  app.state.activeRoom.closedSeats = 0;
  app.state.activeRoom.seats = [
    { id: 's1', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 24.8, badge: 'Colonel', team: 0, country: 'America', colorIdx: 2, start: 1, ready: true },
    { id: 's2', name: 'Kironix', isHost: false, isMe: false, isAi: false, os: 38.2, badge: 'General', team: 0, country: 'Korea', colorIdx: 5, start: 2, ready: true },
    { id: 's3', name: 'NordicTank', isHost: false, isMe: false, isAi: false, os: 19.4, badge: 'Major', team: 0, country: 'France', colorIdx: 3, start: 3, ready: true },
    { id: 's4', name: 'HaoJun0823', isHost: false, isMe: false, isAi: false, os: 37.9, badge: 'General', team: 1, country: 'Iraq', colorIdx: 1, start: 5, ready: true },
    { id: 's5', name: 'libi', isHost: false, isMe: false, isAi: false, os: 27.6, badge: 'Brigadier', team: 1, country: 'Russia', colorIdx: 4, start: 6, ready: true },
    { id: 's6', name: 'FrostByte', isHost: false, isMe: false, isAi: false, os: 18.9, badge: 'Captain', team: 1, country: 'Random', colorIdx: 0, start: 7, ready: true },
  ];
  app.state.activeRoom.spectators = [{ id: 'sp1', name: 'Observer_Kai', os: 21.2, isMe: false }];

  mocks.isTauriRuntime.mockReturnValue(false);
  mocks.isSimulatedLobby.mockReturnValue(false);
  mocks.saveConfig.mockResolvedValue(undefined);
  mocks.loadConfig.mockResolvedValue(null);
  mocks.detectInstall.mockResolvedValue(null);
  mocks.getEngineStatus.mockResolvedValue(null);
  mocks.listLocalMaps.mockResolvedValue({ maps: [], dirsScanned: [] });
  mocks.listLocalMods.mockResolvedValue({ modsDir: '/mods', available: true, mods: [] });
  mocks.listLocalReplays.mockResolvedValue({ replaysDir: '/replays', replays: [] });
  mocks.queryVeraVersion.mockResolvedValue({ version: '0.4.6:abc1234' });
  mocks.runVeraProbe.mockResolvedValue(sampleProbe());
  mocks.fetchLobbyStats.mockResolvedValue(null);
  mocks.fetchLobbyStatus.mockResolvedValue(null);
  mocks.fetchRejoinOffer.mockResolvedValue(null);
  mocks.fetchLobbyLeaderboard.mockResolvedValue(null);
  mocks.sendLobbyCommand.mockResolvedValue({ events: [] });
}
