import fs from 'node:fs';
import path from 'node:path';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  EngineExitEvent,
  HdMapPreview,
  LocalMapEntry,
  MapCardPreview,
  ProbeResult,
} from '../backend/tauriBridge';
import {
  AUDIO_CUE_ORDER,
  AUDIO_CUE_SPECS,
  LOOKAHEAD_SEC,
  LobbyAudioCueManager,
  MASTER_GAIN_SCALE,
  areAllRoomHumansReady,
  clampAudioVolume,
  computeToneEnvelope,
  isWhisperOrMention,
  shouldTriggerAllReadyCue,
  type AudioContextLike,
} from '../features/audioCues';
import {
  buildDiscordRoomInviteText,
  buildDiscordSeedInviteText,
  buildDiscordWatchInviteText,
  computeDiscordPresence,
  parseDeepLinkUrl,
} from '../features/invites';
import {
  COMMANDER_AVATARS,
  DEFAULT_AVATAR_ID,
  normalizeAvatarId,
  resolveAvatarUrl,
} from '../features/avatars';
import { installCustomSelects } from '../features/customSelect';
import {
  LOBBY_COLORS,
  OBSERVER_COLOR_INDEX,
  buildVeraChangesJson,
  classifyLobbyError,
  detectRoomEdition,
  getAvailableOnlineModes,
  getAvailableOnlineModesForEdition,
  hasNewReleasePhrase,
  isSafeBareLogicalMapName,
  normalizeUpgradeCrateLimit,
  parseLobbyChatCommand,
  pickQuickMatchMapIndex,
  quickMatchSeatDraw,
  resolveOnlineGameMode,
  resolveOnlineGameModeForEdition,
  resolvePageRecipient,
  resolveQuickMatchPicks,
} from '../features/onlineCompat';

const flushAsync = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));

const mocks = vi.hoisted(() => ({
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
  pickVeraBinaryDialog: vi.fn(async () => null),
  pickRa2FolderDialog: vi.fn(async () => null),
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
  sendLobbyCommand: vi.fn(async () => ({ events: [] })),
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
  downloadRoomMap: vi.fn(async () => null as unknown),
  launchOnlineMatch: vi.fn(async () => null as unknown),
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
}));

const mockEarthCtrl = {
  setPaused: vi.fn(),
  setMode: vi.fn(),
  isPaused: vi.fn(() => false),
  getMode: vi.fn(() => 'full' as const),
  whenFirstFrame: vi.fn(() => Promise.resolve()),
};

vi.mock('../backend/tauriBridge', () => mocks);
vi.mock('../earth/spinningEarth', () => ({
  initSpinningEarth: vi.fn(() => mockEarthCtrl),
}));

const repoRoot = path.resolve(__dirname, '../..');
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
const BODY_HTML = (bodyMatch ? bodyMatch[1] : indexHtml).replace(
  /<script[\s\S]*?<\/script>/gi,
  ''
);

function mountFreshDom(): void {
  document.body.innerHTML = BODY_HTML;
}

function assertNoDuplicateIds(contextLabel: string): void {
  const seen = new Map<string, number>();
  document.querySelectorAll('[id]').forEach((el) => {
    const id = el.id;
    if (!id) return;
    seen.set(id, (seen.get(id) ?? 0) + 1);
  });
  const dupes = [...seen.entries()].filter(([, count]) => count > 1);
  expect(dupes, `Duplicate DOM IDs in ${contextLabel}`).toEqual([]);
}

function sampleProbe(): ProbeResult {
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

let app: (typeof import('../main'))['__test'];
let initialModuleLang = '';

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  mountFreshDom();
  const mod = await import('../main');
  app = mod.__test;
  initialModuleLang = app.state.lang;
});

beforeEach(() => {
  vi.clearAllMocks();
  mountFreshDom();
  // The startup reveal runs once per page; tests start from a launcher that has shown itself.
  app.setAppRevealState('revealed');
  document.documentElement.classList.remove('app-booting', 'app-revealing');
  app.menuMusicController.setPaused('booting', false);
  app.closeModal();
  app.state.lang = 'en';
  app.state.topSection = 'multiplayer';
  app.state.subTab = 'lobbies';
  app.state.showSpawnOverlay = true;
  app.state.user.activeMod = null;
  app.state.online.connected = false;
  app.state.online.signInBusy = false;
  app.state.online.stats = null;
  app.state.online.members = [];
  app.state.online.features = [];
  app.state.online.room.inRoom = false;
  app.state.online.room.visitingLobby = false;
  app.state.online.room.isQuickMatch = false;
  app.state.online.room.qmAutoStarted = false;
  app.state.online.room.stagingDigest = '';
  app.state.online.room.randomMapMeta = null;
  app.state.online.room.activeMatchId = null;
  app.state.online.lastPageSender = null;
  app.state.online.maintenanceMessage = null;
  app.state.online.upgradeRequiredMessage = null;
  app.state.online.resumableMatch = null;
  app.state.activeRoom.modeId = 1;
  app.state.activeRoom.mode = 'Battle';
  app.state.activeRoom.options.superweaponLimit = 0;
  app.state.activeRoom.spectatorQueue = [];
  app.state.engine.veraBin = null;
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
  app.state.online.qm.inQueue = false;
  app.state.onlineMapSort = 'name';
  app.state.roomMapSort = 'name';
  app.state.mapFilter = { onlyFavorites: false, players: 'all', theater: 'all', source: 'all', sort: 'name' };
  app.state.replayFilter = { search: '', playableOnly: false, onlyFavorites: false };
  app.state.hdPreviews = {};
  app.state.hdPreviewLoading.clear();
  app.state.hdPreviewFailed.clear();
  app.resetPreviewStabilityState();
  app.state.skirmish.mapPath = '';
  app.state.skirmish.mapSearch = '';
  app.state.skirmish.onlyFavorites = false;
  app.state.skirmish.mapSort = 'name';
  app.hideFileDropOverlay();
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
  mocks.fetchLobbyLeaderboard.mockResolvedValue(null);
  mocks.sendLobbyCommand.mockResolvedValue({ events: [] });
});

afterEach(() => {
  app.stopTelemetryPoll();
});

describe('Frontend regression suite', () => {
  it('renders Mods rules breakdown without leaked #acc-hide-on-launch and has zero duplicate DOM IDs across views', async () => {
    app.state.engine.liveProbeJson = sampleProbe();
    app.setTopSection('library', 'mods');

    expect(document.querySelector('#main-stage #acc-hide-on-launch')).toBeNull();
    expect(document.querySelectorAll('#main-stage .recessed-panel').length).toBeGreaterThanOrEqual(3);
    assertNoDuplicateIds('mods view');

    // Open Settings modal while Mods view is rendered behind it
    app.openAccountModal();
    const hideInputs = document.querySelectorAll<HTMLInputElement>('#acc-hide-on-launch');
    expect(hideInputs.length).toBe(1);
    expect(document.querySelector('#modal-root #acc-hide-on-launch')).not.toBeNull();
    assertNoDuplicateIds('mods + settings modal');

    hideInputs[0].checked = true;
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();

    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ hideOnLaunch: true })
    );

    // Audit every major view for duplicate DOM IDs
    const views: Array<[string, string]> = [
      ['custom', 'lobbies'],
      ['skirmish', 'skirmish'],
      ['campaign', 'campaign'],
      ['library', 'maps'],
      ['library', 'mods'],
      ['replays', 'replays'],
    ];
    for (const [sec, sub] of views) {
      app.setTopSection(sec, sub);
      assertNoDuplicateIds(`${sec}/${sub}`);
    }
    app.openActiveRoom();
    assertNoDuplicateIds('active room');
  });

  it('clears stale liveProbeJson immediately on mod switch before new probe resolves', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.liveProbeJson = sampleProbe();
    app.state.localMods = {
      modsDir: '/mods',
      available: true,
      mods: [
        {
          folder: 'mo336',
          title: 'Mental Omega',
          version: '3.3.6',
          description: 'Tactical mod',
          requiresAres: true,
          path: '/mods/mo336',
        },
      ],
    };

    let resolveProbe!: (val: ProbeResult) => void;
    mocks.runVeraProbe.mockReturnValue(
      new Promise<ProbeResult>((resolve) => {
        resolveProbe = resolve;
      })
    );

    app.setTopSection('library', 'mods');
    const modBtn = document.querySelector<HTMLButtonElement>('[data-select-mod="mo336"]');
    expect(modBtn).not.toBeNull();
    modBtn!.click();

    expect(app.state.user.activeMod).toBe('mo336');
    expect(app.state.engine.liveProbeJson).toBeNull();
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ activeMod: 'mo336' })
    );

    await flushAsync();
    expect(mocks.runVeraProbe).toHaveBeenCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      null,
      'mo336',
      null,
      'en'
    );
    expect(app.state.engine.liveProbeJson).toBeNull();

    resolveProbe({ ...sampleProbe(), mod: 'mo336' });
    await flushAsync();
    expect(app.state.engine.probing).toBe(false);
    expect(app.state.engine.liveProbeJson?.mod).toBe('mo336');
  });

  it('keeps start-spot marker pins inside shrink-to-fit image wrappers across all 5 map preview surfaces', () => {
    // 1. Open Lobbies inspector
    app.setTopSection('custom', 'lobbies');
    const lobbyFrame = document.querySelector('#main-stage .map-art-frame');
    expect(lobbyFrame).not.toBeNull();
    expect(lobbyFrame!.className).toContain('[container-type:size]');
    const lobbyWrap = lobbyFrame!.querySelector('.relative.inline-flex');
    expect(lobbyWrap).not.toBeNull();
    const lobbyImg = lobbyWrap!.querySelector('img');
    expect(lobbyImg).not.toBeNull();
    expect(lobbyImg!.className).not.toContain('object-contain');
    expect(lobbyWrap!.querySelectorAll('div[style*="left:"]').length).toBeGreaterThan(0);

    // 2. Active Room Studio
    app.openActiveRoom();
    const roomFrame = document.querySelector('#main-stage .map-art-frame');
    expect(roomFrame).not.toBeNull();
    expect(roomFrame!.className).toContain('[container-type:size]');
    const roomWrap = roomFrame!.querySelector('.relative.inline-flex');
    expect(roomWrap).not.toBeNull();
    expect(roomWrap!.querySelector('img')?.className).not.toContain('object-contain');
    expect(roomWrap!.querySelectorAll('[data-pick-start]').length).toBeGreaterThan(0);

    // 3. Skirmish Studio with cached HD preview & markers
    const mapEntry: LocalMapEntry = {
      name: 'All The Fury',
      filename: 'all_the_fury.map',
      path: '/maps/all_the_fury.map',
      theater: 'Snow',
      maxPlayers: 6,
      sizeBytes: 42000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const hdPreview: HdMapPreview = {
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,iVBORw0KGgo=',
      markers: [
        { n: 1, x: 22.5, y: 31.0 },
        { n: 2, x: 78.0, y: 69.5 },
      ],
      cached: true,
    };
    app.state.localMaps = [mapEntry];
    app.state.skirmish.mapPath = mapEntry.path;
    app.state.hdPreviews[mapEntry.path] = hdPreview;
    app.setTopSection('skirmish', 'skirmish');

    const skFrame = document.querySelector('#main-stage .map-art-frame');
    expect(skFrame).not.toBeNull();
    expect(skFrame!.className).toContain('[container-type:size]');
    const skWrap = skFrame!.querySelector('.relative.inline-flex');
    expect(skWrap).not.toBeNull();
    expect(skWrap!.querySelector('img')?.className).not.toContain('object-contain');
    expect(skWrap!.querySelectorAll('button[data-sk-pick-start][style*="left:"]').length).toBe(2);

    // 4. Featured map lightbox
    app.openMapLightbox('heck', true);
    const lbWrap = document.querySelector('#modal-root .relative.inline-flex');
    expect(lbWrap).not.toBeNull();
    const lbImg = lbWrap!.querySelector('img');
    expect(lbImg).not.toBeNull();
    expect(lbImg!.className).toContain('max-h-[82vh]');
    expect(lbImg!.className).not.toContain('object-contain');
    expect(lbWrap!.querySelectorAll('[data-lb-spawn]').length).toBeGreaterThan(0);

    // 5. Local map HD lightbox
    app.openLocalMapLightbox(mapEntry, mapEntry.path, hdPreview);
    const localLbWrap = document.querySelector('#modal-root .relative.inline-flex');
    expect(localLbWrap).not.toBeNull();
    const localLbImg = localLbWrap!.querySelector('img');
    expect(localLbImg).not.toBeNull();
    expect(localLbImg!.className).toContain('max-h-[82vh]');
    expect(localLbImg!.className).not.toContain('object-contain');
    expect(localLbWrap!.querySelectorAll('div[style*="left:"]').length).toBe(2);
  });

  it('handles cancelled engine exits cleanly without popping crash diagnostics, while failed exits open diagnostics', () => {
    const baseExit: EngineExitEvent = {
      pid: 1234,
      mode: 'skirmish',
      label: 'Skirmish Test',
      exitCode: 143,
      result: 'cancelled',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 12,
      frames: 180,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    };

    app.state.engine.running = {
      pid: 1234,
      mode: 'skirmish',
      label: 'Skirmish Test',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.state.engine.handoffPhase = 'starting';

    app.handleEngineExit(baseExit);

    expect(app.state.engine.running).toBeNull();
    expect(app.state.engine.handoffPhase).toBeNull();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    expect(document.getElementById('diag-close')).toBeNull();
    expect(document.getElementById('toast-root')!.textContent?.toLowerCase()).toContain('stopped');

    app.handleEngineExit({
      ...baseExit,
      exitCode: 1,
      result: 'failed',
      reason: 'Missing MIX archive',
    });

    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    expect(document.getElementById('diag-close')).not.toBeNull();
    expect(document.getElementById('modal-root')!.textContent).toContain('Missing MIX archive');
  });

  it('sets handoffPhase to dismissed during boot when VERA20k is already running', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.getEngineStatus.mockResolvedValue({
      pid: 4242,
      mode: 'skirmish',
      label: 'Already Running Match',
      runDir: '/tmp/run',
      startedEpochMs: 1700000000000,
    });
    mocks.loadConfig.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
    });
    mocks.detectInstall.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
      isAppBundle: true,
      veraDataDir: '/opt/vera20k',
    });

    await app.boot();

    expect(app.state.engine.running?.pid).toBe(4242);
    expect(app.state.engine.handoffPhase).toBe('dismissed');
    expect(
      document.getElementById('launch-transition-overlay')!.classList.contains('hidden')
    ).toBe(true);
  });

  it('awaits saveConfig() before calling launchVeraDirect() from Settings direct launch', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;

    let resolveSave!: () => void;
    const savePromise = new Promise<void>((resolve) => {
      resolveSave = resolve;
    });
    mocks.saveConfig.mockReturnValue(savePromise);

    app.openAccountModal();
    const hideCb = document.querySelector<HTMLInputElement>('#modal-root #acc-hide-on-launch')!;
    hideCb.checked = true;

    const directBtn = document.querySelector<HTMLButtonElement>('#modal-root #acc-launch-direct')!;
    directBtn.click();

    await Promise.resolve();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    expect(mocks.launchVeraDirect).not.toHaveBeenCalled();

    resolveSave();
    await new Promise((r) => setTimeout(r, 0));

    expect(mocks.launchVeraDirect).toHaveBeenCalledTimes(1);
  });

  it('resets hdPreviewFailed on Settings save and refreshLocalCatalogs()', async () => {
    app.state.hdPreviewFailed.add('/maps/broken.map');
    app.openAccountModal();
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.hdPreviewFailed.size).toBe(0);

    app.state.hdPreviewFailed.add('/maps/broken2.map');
    mocks.isTauriRuntime.mockReturnValue(true);
    await app.refreshLocalCatalogs();
    expect(app.state.hdPreviewFailed.size).toBe(0);
  });

  it('enforces clean-ui chrome invariants, Protocol v4 online indicators, and visit_lobby dispatch', async () => {
    // 1. Unified 5-tab top nav & custom -> multiplayer normalization
    app.setTopSection('custom', 'lobbies');
    expect(app.state.topSection).toBe('multiplayer');
    const topTabIds = [...document.querySelectorAll<HTMLButtonElement>('#primary-nav [data-top]')].map(
      (b) => b.dataset.top
    );
    expect(topTabIds).toEqual(['campaign', 'skirmish', 'multiplayer', 'library', 'replays']);
    expect(document.getElementById('cmd-palette-btn')).toBeNull();

    // 2. Sub-bar visible on multi-tab sections, auto-hidden on single-view sections
    const subBar = document.getElementById('sub-bar')!;
    expect(subBar.classList.contains('hidden')).toBe(false);
    app.setTopSection('library', 'mods');
    expect(subBar.classList.contains('hidden')).toBe(false);
    for (const single of ['skirmish', 'campaign', 'replays']) {
      app.setTopSection(single);
      expect(subBar.classList.contains('hidden'), `#sub-bar should hide on ${single}`).toBe(true);
    }

    // Multiplayer top tab and Active Room sub-tab never render a live-dot
    app.state.activeRoom.joined = true;
    app.setTopSection('multiplayer', 'room');
    const roomSubTab = document.querySelector<HTMLButtonElement>('#sub-nav [data-sub="room"]')!;
    expect(roomSubTab).not.toBeNull();
    expect(roomSubTab.querySelector('.live-dot, span')).toBeNull();
    app.setTopSection('campaign');
    const mpTopTab = document.querySelector<HTMLButtonElement>('#primary-nav [data-top="multiplayer"]')!;
    expect(mpTopTab).not.toBeNull();
    expect(mpTopTab.querySelector('.live-dot, span')).toBeNull();

    // Live Tauri never shows a phantom demo Active Room tab, HUD pill, or entry point until connected and seated in a room
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.activeRoom.joined = true;
    app.state.chatChannel = 'lobby';
    await app.boot();
    app.stopTelemetryPoll();
    expect(app.state.activeRoom.joined).toBe(false);
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(true);
    // Guarded room entry points do not jump to room or flip chatChannel when not seated
    app.openActiveRoom();
    expect(app.state.subTab).toBe('lobbies');
    expect(app.state.chatChannel).toBe('lobby');
    app.openCommandPalette();
    expect(document.getElementById('modal-root')!.textContent || '').not.toContain('Active Room Studio');
    app.closeModal();
    app.state.mapLibView = 'featured';
    app.setTopSection('library', 'maps');
    expect(document.querySelector('[data-use-map]')).toBeNull();

    // When connected & seated in a live room, Active Room tab renders without a green dot; disconnect/sign-out clears it
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.setTopSection('multiplayer', 'room');
    const liveRoomSubTab = document.querySelector<HTMLButtonElement>('#sub-nav [data-sub="room"]')!;
    expect(liveRoomSubTab).not.toBeNull();
    expect(liveRoomSubTab.querySelector('.live-dot, span')).toBeNull();
    app.setTopSection('campaign');
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(false);
    // Disconnect clears live room state, hides HUD pill, and returns from room view to lobbies
    app.setTopSection('multiplayer', 'room');
    app.applyLobbyStatus({
      connected: false,
      streamMode: 'offline',
      lobbyUrl: 'https://lobby.vera20k.org',
      playerId: null,
      nickname: null,
      account: false,
      features: [],
      motd: null,
      error: null,
    });
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.activeRoom.joined).toBe(false);
    expect(app.state.subTab).toBe('lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    expect(document.getElementById('live-activity-hud')!.classList.contains('hidden')).toBe(true);
    // Sign-out also clears live room state and returns from room view to lobbies
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.setTopSection('multiplayer', 'room');
    await app.performSignOut();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.activeRoom.joined).toBe(false);
    expect(app.state.subTab).toBe('lobbies');
    expect(document.querySelector('#sub-nav [data-sub="room"]')).toBeNull();
    app.state.online.room.isHost = false;
    mocks.isTauriRuntime.mockReturnValue(false);

    // 3. Active mod button carries important green tint over unlayered .btn-steel
    app.setTopSection('library', 'mods');
    const activeStockBtn = document.querySelector<HTMLButtonElement>('[data-select-mod=""]');
    expect(activeStockBtn).not.toBeNull();
    expect(activeStockBtn!.className).toContain('!text-[#5ef0a2]');
    expect(activeStockBtn!.className).toContain('!border-[#35e285]/50');

    // 4. Online dot, players drawer count (without noisy corner badge), and Tauri Sign-In button toggle cleanly
    expect(document.getElementById('top-online-dot')).not.toBeNull();
    expect(document.getElementById('players-count-badge')).toBeNull();
    const authBtn = document.getElementById('top-auth-btn')!;
    expect(authBtn.classList.contains('hidden')).toBe(true); // non-Tauri preview

    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    app.renderAll();
    expect(authBtn.classList.contains('hidden')).toBe(false);

    app.state.online.connected = true;
    app.state.online.members = [{ name: 'Halvor' }, { name: 'Kironix' }] as typeof app.state.online.members;
    app.renderAll();
    expect(authBtn.classList.contains('hidden')).toBe(true);
    expect(document.getElementById('players-drawer-title')!.textContent).toContain('(2)');

    // 5. Navigating from a live seated room to Open Lobbies dispatches visit_lobby via both setSubTab & setTopSection
    app.state.online.room.inRoom = true;
    app.state.online.room.visitingLobby = false;
    app.state.online.features = ['visit_lobby'];
    mocks.sendLobbyCommand.mockClear();
    app.openActiveRoom();
    expect(app.state.topSection).toBe('multiplayer');
    expect(app.state.subTab).toBe('room');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    app.setSubTab('lobbies');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});

    mocks.sendLobbyCommand.mockClear();
    app.openActiveRoom();
    expect(app.state.subTab).toBe('room');
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalled();
    app.setTopSection('multiplayer', 'lobbies');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});

    // Returning to the room while actively visiting dispatches end_visit and clears visitingLobby
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.visitingLobby = true;
    app.openActiveRoom();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    // Switching back via setSubTab('room') and via setChatChannel('lobby') -> setChatChannel('room')
    // dispatches visit_lobby / end_visit cleanly, and a late joined{visit:true} after returning
    // immediately triggers end_visit without stranding visitingLobby=true.
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.visitingLobby = true;
    app.setSubTab('lobbies');
    app.setSubTab('room');
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    mocks.sendLobbyCommand.mockClear();
    document.getElementById('ctab-lobby')!.click();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('visit_lobby', {});
    app.state.online.room.visitingLobby = true;
    document.getElementById('ctab-room')!.click();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
    expect(app.state.online.room.visitingLobby).toBe(false);

    // Late joined { visit: true } arriving after user is already back on room tab + room chat
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 880,
      events: [
        {
          sequence: 880,
          kind: 'joined',
          payload: {
            visit: true,
            channel: { name: 'Lob_41_2', kind: 0 },
            members: [],
          },
        },
      ],
    });
    expect(app.state.online.room.visitingLobby).toBe(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('end_visit', {});
  });

  it('switches Control Center tabs cleanly without duplicate IDs and applies EngineSettings & Launcher presets', async () => {
    app.openAccountModal('install');
    assertNoDuplicateIds('settings/install');

    // Switch to Engine & Graphics tab and apply Modern Enhanced / Authentic Original presets
    document.querySelector<HTMLButtonElement>('[data-settings-tab="engine"]')!.click();
    assertNoDuplicateIds('settings/engine');
    document.querySelector<HTMLButtonElement>('#es-preset-modern')!.click();
    expect(app.state.engine.engineSettings.translucentFog).toBe(true);
    expect(app.state.engine.engineSettings.highTerrainBuildingLift).toBe(true);

    document.querySelector<HTMLButtonElement>('#es-preset-authentic')!.click();
    expect(app.state.engine.engineSettings.translucentFog).toBe(false);
    expect(app.state.engine.engineSettings.highTerrainBuildingLift).toBe(false);
    expect(app.state.engine.engineSettings.inputDelayTicks).toBe(15);

    // Switch to Launcher & Performance tab and change backdrop mode & UI scale
    document.querySelector<HTMLButtonElement>('[data-settings-tab="launcher"]')!.click();
    assertNoDuplicateIds('settings/launcher');
    document.querySelector<HTMLButtonElement>('[data-backdrop-mode="low-power"]')!.click();
    expect(app.state.engine.backdropMode).toBe('low-power');

    document.querySelector<HTMLButtonElement>('[data-ui-scale="110"]')!.click();
    expect(app.state.engine.uiScale).toBe(110);
    expect(document.documentElement.style.fontSize).toBe('22.88px');

    // Restore 100% scale so other tests stay clean; 100% is 1.3 × the 16px browser default
    document.querySelector<HTMLButtonElement>('[data-ui-scale="100"]')!.click();
    expect(app.state.engine.uiScale).toBe(100);
    expect(document.documentElement.style.fontSize).toBe('20.8px');
  });

  it('omits top-bar engine version pill clutter and tracks preflight status cleanly via stage banners and running bar', () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    // Top-bar preflight version pill is removed to keep the header uncluttered
    app.renderAll();
    expect(document.getElementById('preflight-health-pill')).toBeNull();

    // Missing engine & RA2 shows in-stage preflight setup banner in Skirmish
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('preflight-setup-banner')).not.toBeNull();
    expect(document.getElementById('preflight-setup-banner')!.textContent).toContain('Missing vera20k');

    // Ready clears the setup banner
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;
    app.renderAll();
    expect(document.getElementById('preflight-setup-banner')).toBeNull();

    // Running shows the persistent bottom running pill with PID
    app.state.engine.running = {
      pid: 9999,
      mode: 'skirmish',
      label: 'Running Match',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.renderAll();
    expect(document.getElementById('engine-running-label')!.textContent).toContain('9999');
  });

  it('keeps Skirmish Match Options uncluttered without preset chips and filters local Maps and Replays by favorites and search', () => {
    // 1. Skirmish Match Options omits preset button clutter
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector('[data-sk-preset]')).toBeNull();
    expect(document.getElementById('sk-save-preset')).toBeNull();

    // 2. Local Map search & favorites filter
    app.state.localMaps = [
      {
        name: 'Arctic Circle',
        filename: 'arctic.map',
        path: '/maps/arctic.map',
        theater: 'Snow',
        maxPlayers: 2,
        sizeBytes: 12000,
        modifiedEpochMs: 1700000000000,
        source: 'vera-maps',
      },
      {
        name: 'Desert Storm',
        filename: 'desert.map',
        path: '/maps/desert.map',
        theater: 'Desert',
        maxPlayers: 4,
        sizeBytes: 15000,
        modifiedEpochMs: 1700000001000,
        source: 'vera-maps',
      },
    ];
    app.state.favoriteMaps = ['/maps/arctic.map'];
    app.state.mapFilter.onlyFavorites = true;
    app.setTopSection('library', 'maps');
    expect(document.getElementById('main-stage')!.textContent).toContain('Arctic Circle');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Desert Storm');

    // 3. Replays playable-only and favorites filter
    app.state.localReplays = [
      {
        filename: 'good.vrp',
        path: '/replays/good.vrp',
        sizeBytes: 5000,
        modifiedEpochMs: 1700000000000,
        mapName: 'Heck Freezes Over',
        tickHz: 15,
        version: 4,
        ticksHint: 4500,
        playable: true,
        compressed: true,
      },
      {
        filename: 'old.vrp',
        path: '/replays/old.vrp',
        sizeBytes: 4000,
        modifiedEpochMs: 1600000000000,
        mapName: 'Legacy Arena',
        tickHz: 15,
        version: 1,
        ticksHint: 1800,
        playable: false,
        compressed: false,
      },
    ];
    app.state.replayFilter.playableOnly = true;
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('Heck Freezes Over');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Legacy Arena');
  });

  it('supports ArrowDown + Enter keyboard navigation in the Command Palette', () => {
    app.openCommandPalette();
    const inp = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    expect(inp).not.toBeNull();

    // Filter down to Engine & Graphics settings command and trigger with Enter
    inp.value = 'Engine & Graphics';
    inp.dispatchEvent(new Event('input'));

    const rows = document.querySelectorAll<HTMLButtonElement>('#modal-root [data-cmd-pos]');
    expect(rows.length).toBeGreaterThanOrEqual(1);

    // ArrowDown wraps cleanly on single item and Enter executes it -> opens Engine settings tab
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    expect(document.querySelector('#modal-root #es-preset-modern')).not.toBeNull();
  });

  it('revalidates Preflight state when clearing #acc-ra2-dir in Settings and ignores unrelated auto-detected fallback on native drop', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/games/ra2';
    app.state.engine.ra2Valid = true;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('preflight-setup-banner')).toBeNull();

    // Clearing #acc-ra2-dir and saving must clear ra2Valid and restore preflight setup banner
    app.openAccountModal('install');
    const ra2Inp = document.querySelector<HTMLInputElement>('#modal-root #acc-ra2-dir')!;
    ra2Inp.value = '';
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.engine.ra2Dir).toBeNull();
    expect(app.state.engine.ra2Valid).toBe(false);
    expect(document.getElementById('preflight-setup-banner')).not.toBeNull();

    // Dropping a random non-map file must NOT adopt an unrelated auto-detected ra2Dir fallback
    app.state.engine.ra2Dir = '/custom/user-ra2';
    app.state.engine.ra2Valid = false;
    mocks.detectInstall.mockResolvedValueOnce({
      veraBin: app.state.engine.veraBin,
      ra2Dir: '/some/other/steam-ra2',
      ra2Valid: true,
      platform: 'macos',
      isAppBundle: true,
      veraDataDir: '/opt/vera20k',
      retailArchives: [],
    });
    await app.handleNativeFileDrop(['/tmp/notes.txt']);
    expect(app.state.engine.ra2Dir).toBe('/custom/user-ra2');
    expect(app.state.engine.ra2Valid).toBe(false);
  });

  it('displays update badge for verified engine releases, renders changelog in Updates modal, and hides badge on skip', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.checkUpdates.mockResolvedValue({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: true,
        verified: true,
        verificationStatus: 'verified',
        notes: ['Improved harvester pathfinding.', 'Faster map loading.'],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });

    await app.refreshUpdates(true);
    const badge = document.getElementById('update-badge-btn')!;
    expect(badge.classList.contains('hidden')).toBe(false);
    expect(badge.textContent).toContain('v0.4.7');

    // Open Updates modal and verify Ed25519 badge + notes + zero duplicate IDs
    app.openUpdatesCenter();
    const modal = document.getElementById('modal-root')!;
    expect(modal.textContent).toContain('Ed25519 ✓');
    expect(modal.textContent).toContain('Improved harvester pathfinding.');
    assertNoDuplicateIds('updates modal');

    // Skip v0.4.7 -> persists skippedEngineVersion and hides top-bar badge
    document.querySelector<HTMLButtonElement>('#modal-root #upd-skip-engine')!.click();
    expect(app.state.engine.skippedEngineVersion).toBe('0.4.7');
    expect(badge.classList.contains('hidden')).toBe(true);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ skippedEngineVersion: '0.4.7' })
    );
  });

  it('refreshes open Updates modal asynchronously, prevents reopening closed modals, reports single-sided errors, and wires preflight Download VERA20k', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    // 1. Preflight banner offers Download VERA20k when veraBin is missing and opens Updates modal
    app.state.engine.veraBin = null;
    app.state.engine.ra2Valid = false;
    app.setTopSection('skirmish', 'skirmish');
    const dlBtn = document.querySelector<HTMLButtonElement>('#main-stage #pf-download-vera-btn');
    expect(dlBtn).not.toBeNull();
    mocks.checkUpdates.mockResolvedValueOnce({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: null,
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: false,
        verified: true,
        verificationStatus: 'verified',
        notes: ['Official signed installer'],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });
    dlBtn!.click();
    await flushAsync();
    // Async refreshUpdates() dynamically populates #upd-download-engine inside the open Updates modal
    expect(document.querySelector('#modal-root #upd-download-engine')).not.toBeNull();

    // 2. Closing Updates modal during an in-flight Check Now must NOT reopen it on resolution
    let resolveCheck!: (val: unknown) => void;
    mocks.checkUpdates.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveCheck = resolve;
      })
    );
    const checkBtn = document.querySelector<HTMLButtonElement>('#modal-root #upd-check-now')!;
    checkBtn.click();
    expect(document.querySelector<HTMLButtonElement>('#modal-root #upd-check-now')!.disabled).toBe(true);
    app.closeModal();
    resolveCheck({
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        verified: false,
        verificationStatus: 'unavailable',
        notes: [],
        installerName: null,
        installerUrl: null,
        installerSha256: null,
        installerSize: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: 'Network timeout fetching latest.json',
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    });
    await flushAsync();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    // Single-sided engine error must show the error toast, NOT "latest version ✓"
    expect(document.getElementById('toast-root')!.textContent).toContain('Network timeout');
    expect(document.getElementById('toast-root')!.textContent).not.toContain('latest version');

    // 3. Reopening Updates modal mid-download refreshes automatically to Open Installer on completion
    let resolveDl!: (val: unknown) => void;
    mocks.downloadEngineInstaller.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveDl = resolve;
      })
    );
    app.state.updates.result = {
      checkedEpochMs: Date.now(),
      platform: 'macos',
      engine: {
        currentVersion: '0.4.6',
        latestVersion: '0.4.7',
        latestTag: 'v0.4.7',
        updateAvailable: true,
        verified: true,
        verificationStatus: 'verified',
        notes: [],
        installerName: 'vera20k-0.4.7-macos-arm64.dmg',
        installerUrl: 'https://downloads.vera20k.org/releases/v0.4.7/vera20k-0.4.7-macos-arm64.dmg',
        installerSha256: 'a'.repeat(64),
        installerSize: 52000000,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases/latest',
        error: null,
      },
      launcher: {
        currentVersion: '0.1.0',
        latestVersion: null,
        latestTag: null,
        updateAvailable: false,
        notes: [],
        assetName: null,
        assetUrl: null,
        releasePageUrl: 'https://github.com/YuriPlanet/vera20k/releases',
        publishedAt: null,
        error: null,
      },
    };
    app.openUpdatesCenter();
    document.querySelector<HTMLButtonElement>('#modal-root #upd-download-engine')!.click();
    app.closeModal();
    app.openUpdatesCenter();
    expect(document.querySelector('#modal-root #upd-cancel-dl')).not.toBeNull();
    resolveDl({
      path: '/opt/vera20k/downloads/vera20k-0.4.7-macos-arm64.dmg',
      filename: 'vera20k-0.4.7-macos-arm64.dmg',
      sha256: 'a'.repeat(64),
      sizeBytes: 52000000,
      reusedCached: false,
    });
    await flushAsync();
    expect(document.querySelector('#modal-root #upd-open-installer')).not.toBeNull();
  });

  it('parses and executes vera20k:// deep links, copies Discord room invites, and supports pasting vera20k:// in Command Palette', async () => {
    // 1. Invite builders & strict deep-link parser roundtrips
    const roomInvite = buildDiscordRoomInviteText({
      roomName: 'Friday Night 4v4',
      mapName: 'Heck Freezes Over',
      playersCount: 6,
      maxPlayers: 8,
      format: '4v4',
      lang: 'en',
    });
    expect(roomInvite).toContain('vera20k://join/Friday%20Night%204v4');
    expect(parseDeepLinkUrl('vera20k://join/Friday%20Night%204v4?key=pass123')).toEqual({
      kind: 'join',
      roomName: 'Friday Night 4v4',
      password: 'pass123',
      raw: 'vera20k://join/Friday%20Night%204v4?key=pass123',
    });

    const watchInvite = buildDiscordWatchInviteText({
      matchName: 'Grand Final',
      mapName: 'Tourney B',
      matchId: 'match-9001',
      lang: 'en',
    });
    expect(watchInvite).toContain('vera20k://watch/match-9001');
    expect(parseDeepLinkUrl('vera20k://watch/match-9001')).toEqual({
      kind: 'watch',
      matchId: 'match-9001',
      raw: 'vera20k://watch/match-9001',
    });

    const seedInvite = buildDiscordSeedInviteText({
      label: 'Snow Arena',
      shareCode: 'VR1-8P-SNW-4242',
      players: 8,
      lang: 'en',
    });
    expect(seedInvite).toContain('vera20k://seed/VR1-8P-SNW-4242');
    expect(parseDeepLinkUrl('vera20k://seed/vr1-8p-snw-4242')).toEqual({
      kind: 'seed',
      shareCode: 'VR1-8P-SNW-4242',
      raw: 'vera20k://seed/vr1-8p-snw-4242',
    });
    expect(parseDeepLinkUrl('https://evil.example/join/room')).toBeNull();
    expect(parseDeepLinkUrl('vera20k://seed/INVALID')).toBeNull();

    // 2. Seed deep link opens Random Map modal pre-filled with VR1 code
    await app.handleDeepLinkAction({
      kind: 'seed',
      shareCode: 'VR1-8P-SNW-4242',
      raw: 'vera20k://seed/VR1-8P-SNW-4242',
    });
    const codeInp = document.querySelector<HTMLInputElement>('#modal-root #rm-code');
    expect(codeInp).not.toBeNull();
    expect(codeInp!.value).toBe('VR1-8P-SNW-4242');
    app.closeModal();

    // 3. Join deep link while offline in Tauri runtime queues pendingDeepLink & opens auth modal
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = false;
    await app.handleDeepLinkAction({
      kind: 'join',
      roomName: 'Friday Night 4v4',
      password: null,
      raw: 'vera20k://join/Friday%20Night%204v4',
    });
    expect(app.state.pendingDeepLink?.kind).toBe('join');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    app.closeModal();

    // 4. Pasting vera20k://seed/... into Command Palette executes immediately on Enter
    app.openCommandPalette();
    const cmdInp = document.querySelector<HTMLInputElement>('#modal-root #cmd-inp')!;
    cmdInp.value = 'vera20k://seed/VR1-4P-TMP-7777';
    cmdInp.dispatchEvent(new Event('input'));
    cmdInp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(document.querySelector<HTMLInputElement>('#modal-root #rm-code')?.value).toBe('VR1-4P-TMP-7777');
    app.closeModal();

    // 5. Room Studio Copy Discord Invite button copies formatted invite link
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'Friday Night 4v4';
    app.openActiveRoom();
    const copyBtn = document.getElementById('room-copy-invite-btn') as HTMLButtonElement | null;
    expect(copyBtn).not.toBeNull();
    copyBtn!.click();
    await flushAsync();
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(String((writeText.mock.calls[0] as unknown[])[0])).toContain('vera20k://join/');
  });

  it('computes Discord Rich Presence states and configures opt-in RPC cleanly from Settings', async () => {
    const lobbyPresence = computeDiscordPresence({
      running: null,
      inQuickMatchQueue: false,
      qmStartedEpochSec: null,
      inRoom: true,
      roomName: 'Friday Night 4v4',
      roomMapName: 'Heck Freezes Over',
      roomPartyId: 'room-1',
      roomPlayers: 6,
      roomMaxPlayers: 8,
      onlineConnected: true,
      activeMod: null,
    });
    expect(lobbyPresence.details).toContain('Heck Freezes Over');
    expect(lobbyPresence.partySize).toBe(6);
    expect(lobbyPresence.partyMax).toBe(8);

    const qmPresence = computeDiscordPresence({
      running: null,
      inQuickMatchQueue: true,
      qmStartedEpochSec: 1700000100,
      inRoom: false,
      roomName: '',
      roomMapName: '',
      roomPartyId: '',
      roomPlayers: 0,
      roomMaxPlayers: 0,
      onlineConnected: true,
      activeMod: null,
    });
    expect(qmPresence.details).toContain('Quick Match');
    expect(qmPresence.startTimestamp).toBe(1700000100);

    const watchPresence = computeDiscordPresence({
      running: {
        pid: 444,
        mode: 'watch',
        label: 'Grand Final',
        runDir: '/tmp/r',
        startedEpochMs: 1700000200000,
      },
      inQuickMatchQueue: false,
      qmStartedEpochSec: null,
      inRoom: false,
      roomName: '',
      roomMapName: '',
      roomPartyId: '',
      roomPlayers: 0,
      roomMaxPlayers: 0,
      onlineConnected: true,
      activeMod: null,
    });
    expect(watchPresence.details).toBe('Watching Live Match');
    expect(watchPresence.startTimestamp).toBe(1700000200);

    // Settings -> Launcher & Performance Discord RPC opt-in toggle & App ID
    mocks.isTauriRuntime.mockReturnValue(true);
    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-discord');
    const appIdInp = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    const rpcCb = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-rpc')!;
    appIdInp.value = '123456789012345678';
    rpcCb.checked = true;
    rpcCb.dispatchEvent(new Event('change'));
    await flushAsync();

    expect(app.state.engine.discordRpcEnabled).toBe(true);
    expect(app.state.engine.discordAppId).toBe('123456789012345678');
    expect(mocks.configureDiscordRpc).toHaveBeenCalledWith(true, '123456789012345678');
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ discordRpcEnabled: true, discordAppId: '123456789012345678' })
    );

    // Editing App ID and clicking footer Save & Close (without inline Apply) must persist it
    const appIdInp2 = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    appIdInp2.value = '987654321098765432';
    document.querySelector<HTMLButtonElement>('#modal-root #acc-save-close')!.click();
    await flushAsync();
    expect(app.state.engine.discordAppId).toBe('987654321098765432');
    expect(mocks.configureDiscordRpc).toHaveBeenCalledWith(true, '987654321098765432');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);

    // Completing a queued watch deep link after sign-in must NOT have its watch modal clobbered by auth closeModal()
    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      nickname: 'GuestWatch',
      streamMode: 'ws',
      features: [],
      motd: null,
      error: null,
      account: false,
      playerId: 'p-1',
    });
    app.state.online.connected = false;
    const liveWatchMatch = {
      match_id: 'match-live-1',
      name: 'Pro Finals',
      map: 'Heck Freezes Over',
      players: 2,
      observers: 0,
      watchers: 1,
      delay_seconds: 120,
    };
    app.state.online.liveMatches = [liveWatchMatch];
    mocks.refreshLobbySnapshot.mockResolvedValueOnce({
      channels: [],
      matches: [liveWatchMatch],
      running: [],
    });
    await app.handleDeepLinkAction({
      kind: 'watch',
      matchId: 'match-live-1',
      raw: 'vera20k://watch/match-live-1',
    });
    expect(app.state.pendingDeepLink?.kind).toBe('watch');
    // Sign in as guest via auth modal -> auth modal closes, then deferred watch action opens Watch modal
    const guestBtn = document.querySelector<HTMLButtonElement>('#modal-root #auth-guest-btn')!;
    guestBtn.click();
    await flushAsync();
    await flushAsync();
    expect(app.state.pendingDeepLink).toBeNull();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    expect(document.querySelector('#modal-root #wm-close')).not.toBeNull();
  });

  it('supports Skirmish Bulk Seat Actions, Quick Team Setup, >8P map capacity, clickable HD spawn pins, favorites, and full options', async () => {
    const map12: LocalMapEntry = {
      name: 'Arctic Twelve',
      filename: 'arctic12.yrm',
      path: '/maps/arctic12.yrm',
      theater: 'Snow',
      maxPlayers: 12,
      sizeBytes: 220000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const map4: LocalMapEntry = {
      name: 'Country Swing',
      filename: 'cswing.yrm',
      path: '/maps/cswing.yrm',
      theater: 'Temperate',
      maxPlayers: 4,
      sizeBytes: 90000,
      modifiedEpochMs: 1700000000000,
      source: 'retail-loose',
    };
    const hd12: HdMapPreview = {
      sha256: 'b'.repeat(64),
      dataUrl: 'data:image/png;base64,iVBORw0KGgo=',
      markers: Array.from({ length: 12 }, (_, i) => ({
        n: i + 1,
        x: 10 + (i % 4) * 25,
        y: 15 + Math.floor(i / 4) * 30,
      })),
      cached: true,
    };

    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      max_offline_houses: 30,
      colors: Array.from({ length: 16 }, (_, i) => ({
        index: i < 8 ? i : i + 1,
        name: i === 0 ? 'Gold' : i === 1 ? 'DarkRed' : `Color${i}`,
      })),
    };
    app.state.localMaps = [map12, map4];
    app.state.skirmish.mapPath = map12.path;
    app.state.hdPreviews[map12.path] = hd12;
    app.setTopSection('skirmish', 'skirmish');
    assertNoDuplicateIds('skirmish-team-tools');

    // Bulk Seat Actions: Fill with Brutal AI fills up to the map's 12-player capacity
    const seatMenu = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    expect(seatMenu).not.toBeNull();
    // Both lists show their full names, as VERA's own Skirmish page does
    expect(seatMenu.options[0].textContent).toBe('Bulk Seat Actions');
    expect(document.querySelector<HTMLSelectElement>('#sk-team-menu')!.options[0].textContent).toBe('Quick Team Setup');
    // and the bar wraps onto a second row rather than hide them past its right edge
    const skBar = document.getElementById('sk-team-bar')!;
    expect(skBar.contains(seatMenu)).toBe(true);
    expect(skBar.classList.contains('flex-wrap')).toBe(true);
    expect(skBar.classList.contains('overflow-x-auto')).toBe(false);
    // Each list is as wide as its name, not its longest action, so the bar keeps its size as seats change
    for (const [id, name] of [['sk-team-menu', 'Quick Team Setup'], ['sk-seat-menu', 'Bulk Seat Actions']]) {
      const sizer = document.getElementById(id)!.parentElement!;
      expect(sizer.classList.contains('name-sized-select')).toBe(true);
      expect(sizer.querySelector('.name-sized-select-name')!.textContent).toBe(name);
    }
    seatMenu.value = 'fill-hard';
    seatMenu.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(12);
    expect(app.state.skirmish.seats.slice(2).every((s) => s.isAi && s.aiDifficulty === 0)).toBe(true);
    // All 12 seats get distinct colors from the extended palette
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(12);

    // Quick Team Setup: 3 AI Teams, then Team Starts, then Team Colors, then Balance Teams
    const runTeamTool = (tool: string) => {
      const sel = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
      sel.value = tool;
      sel.dispatchEvent(new Event('change'));
    };
    runTeamTool('ai-teams-3');
    const aiTeamSet = new Set(app.state.skirmish.seats.filter((s) => s.isAi).map((s) => s.team));
    expect([...aiTeamSet].sort()).toEqual([0, 1, 2]);

    runTeamTool('starts');
    expect(new Set(app.state.skirmish.seats.map((s) => s.start)).size).toBe(12);
    expect(app.state.skirmish.seats.every((s) => s.start >= 1 && s.start <= 12)).toBe(true);

    runTeamTool('colors');
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(12);

    runTeamTool('free-for-all');
    expect(app.state.skirmish.seats.every((s) => s.team === -1)).toBe(true);

    runTeamTool('players-vs-ai');
    expect(app.state.skirmish.seats[0].team).toBe(0);
    expect(app.state.skirmish.seats.slice(1).every((s) => s.team === 1)).toBe(true);

    // Clickable HD preview spawn pin assigns human start position #5
    document.querySelector<HTMLButtonElement>('[data-sk-pick-start="5"]')!.click();
    expect(app.state.skirmish.seats[0].start).toBe(5);
    expect(app.state.skirmish.seats.slice(1).every((s) => s.start !== 5)).toBe(true);

    // Room-style team cards: switch human to Team B via Join Team button, and cycle color swatch
    const joinTeamB = document.querySelector<HTMLButtonElement>('[data-sk-join-team="1"]')!;
    expect(joinTeamB).not.toBeNull();
    joinTeamB.click();
    expect(app.state.skirmish.seats[0].team).toBe(1);
    const prevColor = app.state.skirmish.seats[0].colorIndex;
    document.querySelector<HTMLButtonElement>(`[data-sk-color-btn="${app.state.skirmish.seats[0].id}"]`)!.click();
    expect(app.state.skirmish.seats[0].colorIndex).not.toBe(prevColor);

    // Open Skirmish Change Map picker modal, star favorite, filter favorites, and switch to 4P map
    document.querySelector<HTMLButtonElement>('#sk-change-map')!.click();
    assertNoDuplicateIds('skirmish-map-picker-modal');
    document.querySelector<HTMLButtonElement>(`#modal-root [data-sk-fav-map="${map4.path}"]`)!.click();
    expect(app.state.favoriteMaps).toContain(map4.path);
    document.querySelector<HTMLButtonElement>('#modal-root #sk-fav-only')!.click();
    expect(document.querySelectorAll('#modal-root [data-sk-map]').length).toBe(1);
    document.querySelector<HTMLButtonElement>(`#modal-root [data-sk-map="${map4.path}"]`)!.click();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);
    // Uncapped Skirmish preserves all 12 seats even on a 4P map, only resetting out-of-range start #5 -> Auto
    expect(app.state.skirmish.seats.length).toBe(12);
    expect(app.state.skirmish.seats[0].start).toBe(0); // #5 out of range for 4P map -> reset to Auto

    // Bulk +4 AI and +8 AI push past map waypoint count up to 120 houses
    const seatMenuMore = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenuMore.value = 'add-4-ai';
    seatMenuMore.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(16);

    // Remove All AI leaves only human and disables launch; Fill with Easy AI fills 4P map to 4 seats
    const seatMenu2 = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenu2.value = 'remove-ai';
    seatMenu2.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(1);
    expect(document.querySelector<HTMLButtonElement>('#skirmish-spawn-btn')!.disabled).toBe(true);

    // Per-team + AI button adds an AI directly onto Team A
    document.querySelector<HTMLButtonElement>('[data-sk-add-ai-team="0"]')!.click();
    expect(app.state.skirmish.seats.length).toBe(2);
    expect(app.state.skirmish.seats[1].team).toBe(0);

    const seatMenu3 = document.querySelector<HTMLSelectElement>('#sk-seat-menu')!;
    seatMenu3.value = 'fill-easy';
    seatMenu3.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.length).toBe(4);
    expect(app.state.skirmish.seats.slice(2).every((s) => s.aiDifficulty === 2)).toBe(true);

    // 1-click Balance, Team Starts, Team Colors buttons
    document.querySelector<HTMLButtonElement>('#sk-balance-btn')!.click();
    document.querySelector<HTMLButtonElement>('#sk-starts-btn')!.click();
    document.querySelector<HTMLButtonElement>('#sk-colors-btn')!.click();
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(4);

    // Toggle all 5 newly exposed Skirmish rules options + Tech Level 5 and launch
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValueOnce({
      pid: 4242,
      runDir: '/tmp/run',
      spawnIniPath: '/tmp/run/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    const setCheck = (id: string, val: boolean) => {
      const cb = document.querySelector<HTMLInputElement>(`#${id}`)!;
      cb.checked = val;
      cb.dispatchEvent(new Event('change'));
    };
    setCheck('sk-opt-build-ally', true);
    setCheck('sk-opt-fog', true);
    setCheck('sk-opt-multi-eng', true);
    setCheck('sk-opt-harv-truce', true);
    setCheck('sk-opt-allies', false);
    const techSel = document.querySelector<HTMLSelectElement>('#sk-tech')!;
    techSel.value = '5';
    techSel.dispatchEvent(new Event('change'));

    document.querySelector<HTMLButtonElement>('#skirmish-spawn-btn')!.click();
    await flushAsync();
    expect(mocks.launchSkirmish).toHaveBeenCalledWith(
      expect.objectContaining({
        techLevel: 5,
        buildOffAlly: true,
        fogOfWar: true,
        multiEngineer: true,
        harvesterTruce: true,
        alliesAllowed: false,
      })
    );
  });

  it('supports Online Room Bulk Seat Actions (Fill AI, Close/Open seats, Remove AI) and Quick Team Presets', () => {
    app.openActiveRoom();
    assertNoDuplicateIds('room-studio-team-tools');

    const initialHumans = app.state.activeRoom.seats.filter((s) => !s.isAi).length;
    expect(app.state.activeRoom.maxUsers).toBeGreaterThan(initialHumans);

    // Close All Open Seats
    const roomSeatMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    // Both lists show their full names, as VERA's own rooms do
    expect(roomSeatMenu.options[0].textContent).toBe('Bulk Seat Actions');
    expect(document.querySelector<HTMLSelectElement>('#room-team-menu')!.options[0].textContent).toBe('Quick Team Setup');
    // and the bar wraps onto a second row rather than hide them past its right edge
    const roomBar = document.getElementById('room-team-bar')!;
    expect(roomBar.contains(roomSeatMenu)).toBe(true);
    expect(roomBar.classList.contains('flex-wrap')).toBe(true);
    expect(roomBar.classList.contains('overflow-x-auto')).toBe(false);
    // Each list is as wide as its name, not its longest action, so the bar keeps its size as seats change
    for (const [id, name] of [['room-team-menu', 'Quick Team Setup'], ['room-seat-menu', 'Bulk Seat Actions']]) {
      const sizer = document.getElementById(id)!.parentElement!;
      expect(sizer.classList.contains('name-sized-select')).toBe(true);
      expect(sizer.querySelector('.name-sized-select-name')!.textContent).toBe(name);
    }
    roomSeatMenu.value = 'close-all';
    roomSeatMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(app.state.activeRoom.maxUsers - initialHumans);

    // Open Closed Seats
    const roomSeatMenu2 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu2.value = 'open-closed';
    roomSeatMenu2.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(0);

    // Fill open seats with Brutal AI
    const roomSeatMenu3 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu3.value = 'fill-hard';
    roomSeatMenu3.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.length).toBe(app.state.activeRoom.maxUsers);
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).every((s) => s.aiDifficulty === 0)).toBe(true);

    // Quick Team Preset: Players vs AI
    const roomTeamMenu = document.querySelector<HTMLSelectElement>('#room-team-menu')!;
    roomTeamMenu.value = 'players-vs-ai';
    roomTeamMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.filter((s) => !s.isAi).every((s) => s.team === 0)).toBe(true);
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).every((s) => s.team === 1)).toBe(true);

    // Remove All AI
    const roomSeatMenu4 = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu4.value = 'remove-ai';
    roomSeatMenu4.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.filter((s) => s.isAi).length).toBe(0);
    expect(app.state.activeRoom.seats.length).toBe(initialHumans);
  });

  it('guards critic edge cases: lightbox extra colors, live options round-trip, FFA->teams sync, KEPT_SEATS=2, guest perms, and unteamed color dedup', () => {
    // 1. openMapLightbox must not crash when a seat uses an extra VERA color (colorIdx >= 8)
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      colors: [
        { index: 0, name: 'Gold' },
        { index: 1, name: 'DarkRed' },
        { index: 2, name: 'DarkBlue' },
        { index: 3, name: 'DarkGreen' },
        { index: 4, name: 'Orange' },
        { index: 5, name: 'DarkSky' },
        { index: 6, name: 'Purple' },
        { index: 7, name: 'Magenta' },
        { index: 9, name: 'VeraBurgundy' },
        { index: 15, name: 'VeraAzure' },
      ],
    };
    app.state.activeRoom.seats[0].colorIdx = 15;
    app.state.activeRoom.seats[0].start = 1;
    expect(() => app.openMapLightbox('heck', true)).not.toThrow();
    expect(document.querySelector('#modal-root [data-lb-spawn="1"]')).not.toBeNull();
    app.closeModal();

    // 2. Live HostOptions round-trip preserves extra colors (>= 8), AI difficulties, and closedSeats
    app.state.activeRoom.seats.push({
      id: 'ai-test',
      name: 'VERA AI (#1)',
      isHost: false,
      isMe: false,
      isAi: true,
      os: 26,
      badge: 'AI',
      team: 1,
      country: 'Random',
      colorIdx: 9,
      start: 4,
      ready: true,
      aiDifficulty: 0,
    });
    app.state.activeRoom.maxUsers = 10;
    app.state.activeRoom.closedSeats = 2; // 7 seated + 2 closed -> 1 open
    const payload = app.buildHostOptionsPayload();
    // Hydrate into a fresh room state
    app.state.activeRoom.closedSeats = 0;
    app.hydrateActiveRoomFromHostOptions(2, payload);
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.colorIdx).toBe(15);
    const hydratedAi = app.state.activeRoom.seats.find((s) => s.isAi);
    expect(hydratedAi?.colorIdx).toBe(9);
    expect(hydratedAi?.aiDifficulty).toBe(0);
    expect(app.state.activeRoom.closedSeats).toBe(2);

    // 3. Switching Free-for-All -> Teams via #room-teams-sel resets r.mode from FFA back to Battle
    app.openActiveRoom();
    const teamMenu = document.querySelector<HTMLSelectElement>('#room-team-menu')!;
    teamMenu.value = 'free-for-all';
    teamMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.mode).toBe('FFA');
    expect(app.state.activeRoom.teamsCount).toBe(0);
    const teamsSel = document.querySelector<HTMLSelectElement>('#room-teams-sel')!;
    teamsSel.value = '2';
    teamsSel.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.mode).toBe('Battle');
    expect(app.state.activeRoom.teamsCount).toBe(2);
    const afterTeamsPayload = app.buildHostOptionsPayload() as {
      launch: { mode: { class: string; id: number } };
    };
    expect(afterTeamsPayload.launch.mode.class).toBe('Battle');
    expect(afterTeamsPayload.launch.mode.id).toBe(1);

    // 4. Close All Open Seats keeps KEPT_SEATS = 2 unclosed even with only 1 seated player
    app.state.activeRoom.seats = [app.state.activeRoom.seats[0]];
    app.state.activeRoom.maxUsers = 4;
    app.state.activeRoom.closedSeats = 0;
    app.openActiveRoom();
    const closeMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    closeMenu.value = 'close-all';
    closeMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.closedSeats).toBe(2); // 1 seated + 1 open = 2 unclosed kept

    // 5. Live non-host guest has balance/starts/colors disabled and guarded
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = false;
    app.openActiveRoom();
    expect(document.querySelector<HTMLButtonElement>('#room-balance-btn')!.disabled).toBe(true);
    expect(document.querySelector<HTMLButtonElement>('#room-starts-btn')!.disabled).toBe(true);
    expect(document.querySelector<HTMLButtonElement>('#room-colors-btn')!.disabled).toBe(true);
    expect(document.querySelector('#room-team-menu')).toBeNull();
    expect(document.querySelector('#room-seat-menu')).toBeNull();
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;

    // 6. Skirmish Team Colors with multiple unteamed seats produces zero duplicate colors
    app.state.skirmish.seats = [
      { id: 'h', name: 'Halvor', isAi: false, sideIndex: 0, colorIndex: 0, team: 0, start: 0, aiDifficulty: 1 },
      { id: 'a1', name: 'VERA AI #1', isAi: true, sideIndex: -1, colorIndex: 1, team: 1, start: 0, aiDifficulty: 1 },
      { id: 'a2', name: 'VERA AI #2', isAi: true, sideIndex: -1, colorIndex: 3, team: -1, start: 0, aiDifficulty: 1 },
      { id: 'a3', name: 'VERA AI #3', isAi: true, sideIndex: -1, colorIndex: 1, team: -1, start: 0, aiDifficulty: 1 },
    ];
    app.setTopSection('skirmish', 'skirmish');
    const skTeamSel = document.querySelector<HTMLSelectElement>('#sk-team-menu')!;
    skTeamSel.value = 'colors';
    skTeamSel.dispatchEvent(new Event('change'));
    expect(new Set(app.state.skirmish.seats.map((s) => s.colorIndex)).size).toBe(4);

    // 7. Skirmish switching to FFA mode (GameMode=2) clears seat teams to -1
    const modeSel = document.querySelector<HTMLSelectElement>('#sk-mode-sel')!;
    modeSel.value = '2';
    modeSel.dispatchEvent(new Event('change'));
    expect(app.state.skirmish.seats.every((s) => s.team === -1)).toBe(true);
  });

  it('omits Open Slot placeholder rows and supports whole-row pointer drag-and-drop team moves in Online Room and Skirmish', () => {
    const pointerDrag = (row: HTMLElement, targetZone: HTMLElement) => {
      targetZone.getBoundingClientRect = () =>
        ({ left: 100, top: 300, right: 600, bottom: 420, width: 500, height: 120, x: 100, y: 300, toJSON: () => ({}) }) as DOMRect;
      row.getBoundingClientRect = () =>
        ({ left: 100, top: 100, right: 600, bottom: 132, width: 500, height: 32, x: 100, y: 100, toJSON: () => ({}) }) as DOMRect;
      row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: 220, clientY: 116 }));
      window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerId: 1, clientX: 240, clientY: 340 }));
      expect(document.querySelector('.roster-drag-ghost')).not.toBeNull();
      expect(targetZone.classList.contains('drag-over')).toBe(true);
      window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 1, clientX: 240, clientY: 340 }));
      expect(document.querySelector('.roster-drag-ghost')).toBeNull();
    };

    // 1. Online Room: no "Open Slot" text, host can drag another player row to Team 2
    app.openActiveRoom();
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Open Slot');

    const kironix = app.state.activeRoom.seats.find((s) => s.name === 'Kironix')!;
    expect(kironix.team).toBe(0);
    const dragRow = document.querySelector<HTMLElement>(`[data-room-drag-seat="${kironix.id}"]`)!;
    const team2Drop = document.querySelector<HTMLElement>('[data-room-team-drop="1"]')!;
    expect(dragRow).not.toBeNull();
    expect(team2Drop).not.toBeNull();

    pointerDrag(dragRow, team2Drop);
    expect(kironix.team).toBe(1);

    // Non-host live guest: can drag own seat, cannot drag other seats
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = false;
    app.openActiveRoom();
    expect(document.querySelector(`[data-room-drag-seat="${kironix.id}"]`)).toBeNull();
    const me = app.state.activeRoom.seats.find((s) => s.isMe)!;
    const myRow = document.querySelector<HTMLElement>(`[data-room-drag-seat="${me.id}"]`)!;
    expect(myRow).not.toBeNull();
    pointerDrag(myRow, document.querySelector<HTMLElement>('[data-room-team-drop="1"]')!);
    expect(me.team).toBe(1);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;

    // 2. Skirmish: no "Open Slot" text, can drag AI row onto empty Team C
    app.state.skirmish.gameMode = 1;
    app.state.skirmish.teamsCount = 4;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Open Slot');

    const aiSeat = app.state.skirmish.seats.find((s) => s.isAi)!;
    const aiRow = document.querySelector<HTMLElement>(`[data-sk-drag-seat="${aiSeat.id}"]`)!;
    const teamCDrop = document.querySelector<HTMLElement>('[data-sk-team-drop="2"]')!;
    expect(aiRow).not.toBeNull();
    expect(teamCDrop).not.toBeNull();
    pointerDrag(aiRow, teamCDrop);
    expect(aiSeat.team).toBe(2);
  });

  it('renders real local HD map previews in Active Room, Lightbox, and Change Map pickers with a priority serial queue', async () => {
    const customMapA: LocalMapEntry = {
      name: 'Heck Freezes Over HD',
      filename: '4_Heck_Freezes_Over.map',
      path: '/maps/4_Heck_Freezes_Over.map',
      theater: 'Snow',
      maxPlayers: 4,
      sizeBytes: 180000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const customMapB: LocalMapEntry = {
      name: 'Arctic Circle 16',
      filename: 'Arctic_Circle_16.yrm',
      path: '/maps/Arctic_Circle_16.yrm',
      theater: 'Snow',
      maxPlayers: 16,
      sizeBytes: 240000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const hdA: HdMapPreview = {
      sha256: 'a'.repeat(64),
      dataUrl: 'data:image/png;base64,AAA=',
      markers: [
        { n: 1, x: 18, y: 24 },
        { n: 2, x: 82, y: 76 },
      ],
      cached: true,
    };
    const hdB: HdMapPreview = {
      sha256: 'b'.repeat(64),
      dataUrl: 'data:image/png;base64,BBB=',
      markers: [
        { n: 1, x: 25, y: 25 },
        { n: 2, x: 75, y: 75 },
      ],
      cached: false,
    };

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [customMapA, customMapB];
    app.state.hdPreviews = {};
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();

    // Controlled deferred renders to test serial priority queue
    const resolvers: Record<string, (val: HdMapPreview) => void> = {};
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string) =>
        new Promise<HdMapPreview>((resolve) => {
          if (mapPath) resolvers[mapPath] = resolve;
        })
    );

    // 1. Active Room with localMapPath renders loading state then upgrades live to real HD preview & markers
    app.state.online.room.localMapPath = customMapB.path;
    app.openActiveRoom();
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);
    expect(mocks.renderMapPreview).toHaveBeenCalledWith('/bin/vera20k', '/ra2', customMapB.path, 1600, 1200);
    expect(document.getElementById('main-stage')!.textContent).toContain('Arctic Circle 16');

    // Queue another map while B is in flight -> must NOT fire concurrently (serial queue)
    app.ensureHdPreview(customMapA.path, true);
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);

    // Resolve B -> Active Room upgrades to hdB, and A starts next
    resolvers[customMapB.path](hdB);
    await flushAsync();
    await flushAsync();
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!.src).toBe(hdB.dataUrl);
    expect(document.querySelectorAll('#main-stage [data-pick-start]').length).toBe(2);
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(2);
    expect(mocks.renderMapPreview).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', customMapA.path, 1600, 1200);

    // Lightbox for Active Room uses localMapPath's HD preview too
    app.openMapLightbox('heck', true);
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(hdB.dataUrl);
    app.closeModal();

    // 2. Room Change Map picker opens 2-pane modal with live HD preview side pane
    app.openMapPickerModal();
    expect(document.querySelector('#modal-root #mp-preview-pane')).not.toBeNull();
    expect(document.querySelector<HTMLImageElement>('#modal-root #mp-preview-pane img')!.src).toBe(hdB.dataUrl);
    app.closeModal();

    // Finish A cleanly so queue drains before test exits
    resolvers[customMapA.path](hdA);
    await flushAsync();
    mocks.isSimulatedLobby.mockReturnValue(false);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.room.localMapPath = null;
  });

  it('hydrates Collection Maps with cached HD thumbnails, PreviewPack fallback, in-place HD upgrades, and full-res Lightbox', async () => {
    const mapCached: LocalMapEntry = {
      name: 'Cached Arena',
      filename: 'cached_arena.map',
      path: '/maps/cached_arena.map',
      theater: 'Snow',
      maxPlayers: 4,
      sizeBytes: 150000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };
    const mapPack: LocalMapEntry = {
      name: 'Pack Desert',
      filename: 'pack_desert.yrm',
      path: '/maps/pack_desert.yrm',
      theater: 'Desert',
      maxPlayers: 8,
      sizeBytes: 220000,
      modifiedEpochMs: 1700000000000,
      source: 'vera-maps',
    };

    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.isSimulatedLobby.mockReturnValue(false);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [mapCached, mapPack];
    app.state.hdPreviews = {};
    app.state.mapCardPreviews = {};
    app.state.mapCardInspected.clear();
    app.state.cachedHdMapPaths.clear();
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();
    app.state.collectionBatchRendering = false;
    app.state.mapLibView = 'local';

    mocks.getCachedMapPreviewPaths.mockResolvedValueOnce([mapCached.path]);
    mocks.inspectMapCardPreviews.mockResolvedValueOnce([
      {
        path: mapCached.path,
        sha256: 'c'.repeat(64),
        kind: 'hd',
        dataUrl: 'data:image/png;base64,HDTHUMB_CACHED=',
        markers: [{ n: 1, x: 20, y: 20 }],
      },
      {
        path: mapPack.path,
        sha256: 'd'.repeat(64),
        kind: 'preview-pack',
        dataUrl: 'data:image/png;base64,PACK_FALLBACK=',
        markers: [],
      },
    ]);

    let resolveThumbRender!: (val: HdMapPreview) => void;
    let resolveFullRender!: (val: HdMapPreview) => void;
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string, _w?: number, _h?: number, thumbOnly?: boolean) =>
        new Promise<HdMapPreview>((resolve) => {
          if (mapPath === mapPack.path && thumbOnly) resolveThumbRender = resolve;
          else if (mapPath === mapCached.path && !thumbOnly) resolveFullRender = resolve;
        })
    );

    app.setTopSection('library', 'maps');

    // 0. Before previews hydrate, cards stay cleanly dark/hidden (no fake stock theater image flash)
    const cachedCardBefore = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapCached.path
    )!;
    const packCardBefore = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapPack.path
    )!;
    expect(cachedCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.getAttribute('src')).toBeNull();
    expect(cachedCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.classList.contains('opacity-0')).toBe(true);
    expect(packCardBefore.querySelector<HTMLImageElement>('[data-map-card-img]')!.getAttribute('src')).toBeNull();

    await flushAsync();
    await flushAsync();

    // 1. Cached card renders its HD thumbnail immediately without spawning vera20k
    const cachedCard = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapCached.path
    )!;
    const packCard = Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).find(
      (el) => el.dataset.mapCardPath === mapPack.path
    )!;
    expect(cachedCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,HDTHUMB_CACHED='
    );
    expect(cachedCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.classList.contains('opacity-100')).toBe(true);
    expect(cachedCard.dataset.previewKind).toBe('hd');

    // 2. Uncached card immediately shows built-in [PreviewPack] while queuing thumbnailOnly HD render
    expect(packCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,PACK_FALLBACK='
    );
    expect(mocks.renderMapPreview).toHaveBeenCalledTimes(1);
    expect(mocks.renderMapPreview).toHaveBeenCalledWith(
      '/bin/vera20k',
      '/ra2',
      mapPack.path,
      1600,
      1200,
      true
    );
    expect(document.getElementById('ml-hd-progress')!.textContent).toContain('1 / 2 HD');

    // 3. Finishing thumbnailOnly HD render updates packCard in-place (same DOM node, no scroll reset)
    resolveThumbRender({
      sha256: 'd'.repeat(64),
      dataUrl: 'data:image/png;base64,HDTHUMB_PACK=',
      thumbDataUrl: 'data:image/png;base64,HDTHUMB_PACK=',
      markers: [{ n: 1, x: 15, y: 85 }],
      cached: false,
    });
    await flushAsync();
    await flushAsync();
    expect(document.contains(packCard)).toBe(true);
    expect(packCard.querySelector<HTMLImageElement>('[data-map-card-img]')!.src).toBe(
      'data:image/png;base64,HDTHUMB_PACK='
    );
    expect(document.getElementById('ml-hd-progress')!.textContent).toContain('2 / 2 HD');
    expect(document.getElementById('ml-batch-hd-btn')!.textContent).toContain('All HD Ready');

    // 4. Clicking cached card thumbnail opens Lightbox with instant thumb and upgrades live to full 1600px HD
    cachedCard.querySelector<HTMLButtonElement>('[data-lightbox-local-map]')!.click();
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(
      'data:image/png;base64,HDTHUMB_CACHED='
    );
    expect(mocks.renderMapPreview).toHaveBeenLastCalledWith(
      '/bin/vera20k',
      '/ra2',
      mapCached.path,
      1600,
      1200
    );
    resolveFullRender({
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,FULL_1600_CACHED=',
      thumbDataUrl: 'data:image/png;base64,HDTHUMB_CACHED=',
      markers: [
        { n: 1, x: 20, y: 20 },
        { n: 2, x: 80, y: 80 },
      ],
      cached: true,
    });
    await flushAsync();
    await flushAsync();
    expect(document.querySelector<HTMLImageElement>('#modal-root img')!.src).toBe(
      'data:image/png;base64,FULL_1600_CACHED='
    );
    app.closeModal();
    mocks.renderMapPreview.mockImplementation(async () => null);
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('bundles all 21 commander avatars and updates header, leaderboard, and persisted config via the Profile portrait picker', async () => {
    const readJpegDimensions = (filePath: string): { width: number; height: number } => {
      const buf = fs.readFileSync(filePath);
      expect(buf[0], `${filePath} JPEG SOI byte 0`).toBe(0xff);
      expect(buf[1], `${filePath} JPEG SOI byte 1`).toBe(0xd8);
      let offset = 2;
      while (offset + 4 < buf.length) {
        if (buf[offset] !== 0xff) break;
        const marker = buf[offset + 1];
        if (marker === 0xd9 || marker === 0xda) break;
        const len = buf.readUInt16BE(offset + 2);
        if (marker === 0xc0 || marker === 0xc1 || marker === 0xc2) {
          return {
            height: buf.readUInt16BE(offset + 5),
            width: buf.readUInt16BE(offset + 7),
          };
        }
        offset += 2 + len;
      }
      throw new Error(`No JPEG SOF marker found in ${filePath}`);
    };

    const publicDir = path.resolve(process.cwd(), 'public');
    const seenIds = new Set<string>();
    const referencedFiles = new Set<string>();
    expect(COMMANDER_AVATARS.length).toBe(21);
    for (const av of COMMANDER_AVATARS) {
      expect(av.id).toMatch(/^[a-z0-9-]{1,32}$/);
      expect(seenIds.has(av.id)).toBe(false);
      seenIds.add(av.id);
      const diskPath = path.join(publicDir, av.src.replace(/^\/+/, ''));
      expect(fs.existsSync(diskPath), `Missing avatar asset ${diskPath}`).toBe(true);
      const dims = readJpegDimensions(diskPath);
      expect(dims.width, `${av.id} must be square`).toBe(dims.height);
      if (av.src.startsWith('/assets/avatars/')) {
        expect(dims.width, `${av.id} must be 256x256`).toBe(256);
        referencedFiles.add(path.basename(diskPath));
      } else {
        expect(dims.width, `${av.id} default portrait size`).toBeGreaterThanOrEqual(128);
      }
    }
    const diskAvatarFiles = fs
      .readdirSync(path.join(publicDir, 'assets/avatars'))
      .filter((f) => !f.startsWith('.'))
      .sort();
    expect(diskAvatarFiles).toEqual([...referencedFiles].sort());

    expect(normalizeAvatarId('WAR-BEAR')).toBe('war-bear');
    expect(normalizeAvatarId('  sonar-dolphin  ')).toBe('sonar-dolphin');
    expect(normalizeAvatarId('  YURI-PRIME  ')).toBe('yuri-prime');
    expect(normalizeAvatarId('unknown-id')).toBe(DEFAULT_AVATAR_ID);
    expect(normalizeAvatarId(null)).toBe(DEFAULT_AVATAR_ID);
    expect(resolveAvatarUrl('tesla-coil')).toBe('/assets/avatars/tesla-coil.jpg');
    expect(resolveAvatarUrl('tanya')).toBe('/assets/avatars/tanya.jpg');
    expect(resolveAvatarUrl('red-commissar')).toBe('/assets/avatars/red-commissar.jpg');
    expect(resolveAvatarUrl('desolator')).toBe('/assets/avatars/desolator.jpg');
    expect(resolveAvatarUrl('yuri-prime')).toBe('/assets/avatars/yuri-prime.jpg');
    expect(resolveAvatarUrl('invalid')).toBe('/assets/avatar.jpg');

    app.state.user.avatarId = DEFAULT_AVATAR_ID;
    // Settings Install & Paths no longer duplicates the commander portrait/identity card
    app.openAccountModal('install');
    expect(document.querySelector('#modal-root [data-avatar-id]')).toBeNull();
    expect(document.querySelector('#modal-root #acc-avatar-preview')).toBeNull();
    expect(document.querySelector('#modal-root #acc-player-name')).toBeNull();
    app.closeModal();

    // Leaderboard self avatar opens Commander Profile with portrait picker active
    app.setTopSection('multiplayer', 'leaderboard');
    document.getElementById('lb-self-avatar-btn')!.click();
    expect(app.state.subTab).toBe('profile');

    const tiles = document.querySelectorAll<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar]');
    expect(tiles.length).toBe(21);
    assertNoDuplicateIds('profile avatar picker');

    const warBearBtn = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="war-bear"]')!;
    expect(warBearBtn).not.toBeNull();
    warBearBtn.click();
    await flushAsync();

    expect(app.state.user.avatarId).toBe('war-bear');
    const warBearAfter = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="war-bear"]')!;
    expect(warBearAfter.classList.contains('active')).toBe(true);
    expect(warBearAfter.getAttribute('aria-checked')).toBe('true');
    expect(document.querySelector<HTMLImageElement>('#prof-avatar-toggle img')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    expect(document.getElementById('prof-avatar-name')!.textContent).toBe('War Bear');
    expect(document.getElementById('account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.querySelector<HTMLImageElement>('#lb-self-avatar-btn img')!.getAttribute('src')).toBe(
      '/assets/avatars/war-bear.jpg'
    );
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ avatarId: 'war-bear' })
    );

    // Selecting one of the new RA2/YR character portraits updates UI and persists cleanly
    document.getElementById('lb-self-avatar-btn')!.click();
    const yuriPrimeBtn = document.querySelector<HTMLButtonElement>('#prof-avatar-picker [data-profile-avatar="yuri-prime"]')!;
    expect(yuriPrimeBtn).not.toBeNull();
    yuriPrimeBtn.click();
    await flushAsync();
    expect(app.state.user.avatarId).toBe('yuri-prime');
    expect(document.querySelector<HTMLImageElement>('#prof-avatar-toggle img')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    expect(document.getElementById('prof-avatar-name')!.textContent).toBe('Yuri Prime');
    expect(document.getElementById('account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.querySelector<HTMLImageElement>('#lb-self-avatar-btn img')!.getAttribute('src')).toBe(
      '/assets/avatars/yuri-prime.jpg'
    );
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ avatarId: 'yuri-prime' })
    );

    app.state.online.profileAvatarPickerOpen = false;
    app.state.user.avatarId = DEFAULT_AVATAR_ID;
    app.renderAll();
  });

  it('renders RA2-style fixed spawn pins without Tailwind double-translate conflicts', () => {
    app.openActiveRoom();
    const pins = Array.from(document.querySelectorAll<HTMLButtonElement>('#main-stage .spawn-pin'));
    expect(pins.length).toBeGreaterThan(0);
    for (const pin of pins) {
      expect(pin.classList.contains('-translate-x-1/2')).toBe(false);
      expect(pin.classList.contains('-translate-y-1/2')).toBe(false);
      expect(
        pin.classList.contains('spawn-pin-open') ||
          pin.classList.contains('spawn-pin-taken') ||
          pin.classList.contains('spawn-pin-self')
      ).toBe(true);
    }
  });

  it('replaces native OS select popups with the custom Orbital Glass dropdown portal across selects and action menus', () => {
    installCustomSelects();
    app.setTopSection('skirmish', 'skirmish');
    const startSel = document.querySelector<HTMLSelectElement>('#main-stage [data-sk-start]')!;
    expect(startSel).not.toBeNull();

    // Left mousedown intercepts native OS menu and opens #vera-select-menu
    const md = new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true });
    startSel.dispatchEvent(md);
    expect(md.defaultPrevented).toBe(true);

    const menu = document.getElementById('vera-select-menu')!;
    expect(menu).not.toBeNull();
    expect(menu.classList.contains('hidden')).toBe(false);
    expect(startSel.getAttribute('data-dropdown-open')).toBe('true');

    const opts = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]'));
    expect(opts.length).toBeGreaterThanOrEqual(3);
    const opt2 = opts.find((b) => b.textContent?.includes('#2'))!;
    expect(opt2).not.toBeNull();

    // Clicking an option updates seat start, fires change, and closes menu
    opt2.click();
    expect(menu.classList.contains('hidden')).toBe(true);
    const seatId = startSel.dataset.skStart!;
    const updatedSeat = app.state.skirmish.seats.find((s) => s.id === seatId)!;
    expect(updatedSeat.start).toBe(2);

    // Action menus (Quick Team Setup) hide the empty disabled placeholder title and close cleanly on Escape
    const setupSel = document.getElementById('sk-team-menu') as HTMLSelectElement;
    expect(setupSel).not.toBeNull();
    expect(setupSel.options[0].textContent).toBe('Quick Team Setup');
    setupSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(menu.classList.contains('hidden')).toBe(false);
    const setupTexts = Array.from(menu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).map(
      (b) => b.textContent?.trim() || ''
    );
    expect(setupTexts.length).toBeGreaterThan(0);
    expect(setupTexts).not.toContain('Quick Team Setup');

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(menu.classList.contains('hidden')).toBe(true);
  });

  it('provides full VERA Online room parity: Create Room defaults, 15 teams, shared #1+ starts, Bans/HostRules wire round-trip, Host actions, Queue, and Skirmish persistence', async () => {
    // 1. Create Room modal defaults match VERA Online (Max 30, Live 0s, Allow Spectators, 8 hostable modes excl. Cooperative)
    app.openCreateRoomModal();
    assertNoDuplicateIds('create-room-modal-parity');
    expect((document.getElementById('cr-max') as HTMLSelectElement).value).toBe('30');
    expect((document.getElementById('cr-max') as HTMLSelectElement).options.length).toBe(29); // 2..30
    expect((document.getElementById('cr-watch') as HTMLSelectElement).value).toBe('live');
    expect((document.getElementById('cr-allow-spec') as HTMLInputElement).checked).toBe(true);
    expect((document.getElementById('cr-mode') as HTMLSelectElement).options.length).toBe(8);
    expect(Array.from((document.getElementById('cr-mode') as HTMLSelectElement).options).some((o) => o.value === '3')).toBe(false);
    app.closeModal();

    // 2. Active Room: over-capacity team seating on 4P map + shared #1+ human starts + 15 teams
    app.openActiveRoom();
    app.state.activeRoom.mapId = 'countryswing'; // 4P map
    app.state.activeRoom.maxUsers = 10;
    app.state.activeRoom.teamsCount = 2;
    app.renderAll();
    const roomSeatMenu = document.querySelector<HTMLSelectElement>('#room-seat-menu')!;
    roomSeatMenu.value = 'fill-normal';
    roomSeatMenu.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.length).toBe(10);
    expect(document.getElementById('main-stage')!.textContent).toContain('Shared bases');

    // Team Starts uses computeSharedTeamStarts on 10 seats / 4 waypoints
    document.getElementById('room-starts-btn')!.click();
    expect(app.state.activeRoom.seats.every((s) => s.start >= 1 && s.start <= 4)).toBe(true);

    // Manual #1+ shared human co-control
    const human0 = app.state.activeRoom.seats[0];
    const human1 = app.state.activeRoom.seats[1];
    human0.start = 1;
    human1.start = 2;
    app.renderAll();
    document.querySelector<HTMLButtonElement>('[data-pick-start="2"]')!.click();
    expect(human0.start).toBe(2);
    expect(human1.start).toBe(2);
    expect(document.querySelector<HTMLButtonElement>('[data-pick-start="2"]')!.textContent?.trim()).toBe('2+');

    // 15 teams selectable
    const teamsSel = document.getElementById('room-teams-sel') as HTMLSelectElement;
    expect(Array.from(teamsSel.options).some((o) => o.value === '15')).toBe(true);

    // 3. Bans & Host Rules tab: toggle No France -> resets NordicTank (France) to Random and disables France option
    document.getElementById('room-tab-rules')!.click();
    assertNoDuplicateIds('room-rules-tab');
    expect(app.state.activeRoom.seats.some((s) => s.country === 'France')).toBe(true);
    document.querySelector<HTMLElement>('[data-ban-toggle="france"]')!.click();
    expect(app.state.activeRoom.options.bans.france).toBe(true);
    expect(app.state.activeRoom.seats.some((s) => s.country === 'France')).toBe(false);
    const franceOpt = document.querySelector<HTMLOptionElement>('[data-seat-country] option[value="France"]')!;
    expect(franceOpt.disabled).toBe(true);

    // Set Superweapon Limit = 4, No Spy, Watching = off, and round-trip HostOptions payload
    document.querySelector<HTMLElement>('[data-ban-toggle="spy"]')!.click();
    const swSel = document.getElementById('room-sw-limit-sel') as HTMLSelectElement;
    swSel.value = '4';
    swSel.dispatchEvent(new Event('change'));
    const watchSel = document.getElementById('room-watching-sel') as HTMLSelectElement;
    watchSel.value = 'off';
    watchSel.dispatchEvent(new Event('change'));

    // Switch back to Options tab and set Units = 5, Tech = 7, Fog of War = true
    document.getElementById('room-tab-options')!.click();
    const unitsSel = document.getElementById('room-units-sel') as HTMLSelectElement;
    unitsSel.value = '5';
    unitsSel.dispatchEvent(new Event('change'));
    const techSel = document.getElementById('room-tech-sel') as HTMLSelectElement;
    techSel.value = '7';
    techSel.dispatchEvent(new Event('change'));
    document.querySelector<HTMLElement>('[data-opt-toggle="fogOfWar"]')!.click();

    const payload = app.buildHostOptionsPayload();
    const launchOpts = (payload.launch as Record<string, unknown>).options as Record<string, unknown>;
    expect(launchOpts.unit_count).toBe(5);
    expect(launchOpts.tech_level).toBe(7);
    expect(launchOpts.fog_of_war).toBe(true);
    expect(launchOpts.bans).toEqual({ yuri: false, france: true, spy: true, stolen_tech: false });
    expect((launchOpts.host_rules as Record<string, unknown>).superweapon_limit).toBe(4);
    expect(payload.watching).toBeUndefined(); // omitted when 'off' per VERA wire spec

    // Reset and hydrate back
    app.state.activeRoom.options.bans = { yuri: false, france: false, spy: false, stolenTech: false };
    app.state.activeRoom.options.superweaponLimit = 0;
    app.state.activeRoom.options.fogOfWar = false;
    app.hydrateActiveRoomFromHostOptions(99, payload);
    expect(app.state.activeRoom.options.bans.france).toBe(true);
    expect(app.state.activeRoom.options.bans.spy).toBe(true);
    expect(app.state.activeRoom.options.superweaponLimit).toBe(4);
    expect(app.state.activeRoom.options.fogOfWar).toBe(true);
    expect(app.state.activeRoom.options.unitCount).toBe(5);
    expect(app.state.activeRoom.options.techLevel).toBe(7);
    expect(app.state.activeRoom.watching).toBe('off');

    // 4. Host seat actions (Move to Spectators, Kick & Ban 5m keep_out: true) & FIFO Join Queue auto-promotion
    app.state.activeRoom.maxUsers = app.state.activeRoom.seats.length;
    app.state.activeRoom.queue = [{ id: 'q-QueuedAce', name: 'QueuedAce', os: 25, isMe: false }];
    app.renderAll();
    const guestSeat = app.state.activeRoom.seats.find((s) => !s.isMe && !s.isAi)!;
    const hostActSel = document.querySelector<HTMLSelectElement>(`[data-room-host-action="${guestSeat.id}"]`)!;
    expect(hostActSel).not.toBeNull();
    hostActSel.value = 'spec';
    hostActSel.dispatchEvent(new Event('change'));
    // Guest moved to spectators, and QueuedAce auto-promoted from FIFO queue into the freed seat!
    expect(app.state.activeRoom.spectators.some((sp) => sp.name === guestSeat.name)).toBe(true);
    expect(app.state.activeRoom.seats.some((s) => s.name === 'QueuedAce')).toBe(true);
    expect(app.state.activeRoom.queue.length).toBe(0);

    // Live Kick & Ban 5m sends keep_out: true
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.renderAll();
    const kickTarget = app.state.activeRoom.seats.find((s) => !s.isMe && !s.isAi)!;
    const kickSel = document.querySelector<HTMLSelectElement>(`[data-room-host-action="${kickTarget.id}"]`)!;
    kickSel.value = 'ban';
    kickSel.dispatchEvent(new Event('change'));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('kick', {
      name: kickTarget.name,
      keep_out: true,
    });
    app.state.online.room.inRoom = false;
    app.state.online.connected = false;

    // 5. Skirmish Setup persistence: 90 FPS (8), $100,000 credits, and seats round-trip through saveConfig / boot
    app.state.skirmish.gameSpeed = 8;
    app.state.skirmish.credits = 100000;
    app.state.skirmish.mapPath = '/maps/saved_arena.map';
    await app.persistConfig();
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({
        skirmishSetup: expect.objectContaining({
          mapPath: '/maps/saved_arena.map',
          gameSpeed: 8,
          credits: 100000,
        }),
      })
    );
  });

  it('delivers Phase C parity: Full RMG (5 presets, 12 sliders, History, Room target), 8 Online Gallery folders, 14 translation languages, chat commands, and online lifecycle polish', async () => {
    // Wire static chrome listeners (#chat-translate-sel, #bottom-chat-form) on the fresh DOM
    mocks.isTauriRuntime.mockReturnValue(false);
    await app.boot();

    // 1. RMG modal: 5 presets, 8 sizes, Time/Resources, 12 Advanced sliders, room-target generation, History tab
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.activeRoom.joined = true;
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelId = 'room-rmg';
    app.state.online.room.channelName = 'RMG Test Room';

    mocks.runVeraGenerateMap.mockResolvedValueOnce({
      outputPath: '/maps/vera_brawl_4242.map',
      code: 'VR1-30P-TMP-4242',
      sha256: 'deadbeef12345678',
      players: 30,
      seed: 4242,
    });

    app.openRandomMapModal('', 'room');
    assertNoDuplicateIds('rmg-modal-basic');
    expect(document.querySelectorAll('[data-rm-preset]').length).toBe(5);
    expect((document.getElementById('rm-size') as HTMLSelectElement).options.length).toBe(8);
    expect((document.getElementById('rm-time') as HTMLSelectElement).options.length).toBe(4);
    expect((document.getElementById('rm-resources') as HTMLSelectElement).options.length).toBe(4);

    // Click 30-Player Brawl preset -> sets 30P, Colossal (7), High resources (2), enables advanced sliders
    document.querySelector<HTMLButtonElement>('[data-rm-preset="brawl"]')!.click();
    expect((document.getElementById('rm-players') as HTMLSelectElement).value).toBe('30');
    expect((document.getElementById('rm-size') as HTMLSelectElement).value).toBe('7');
    expect((document.getElementById('rm-resources') as HTMLSelectElement).value).toBe('2');

    // Switch to Advanced tab -> all 12 sliders render and update cleanly
    document.getElementById('rm-tab-adv')!.click();
    assertNoDuplicateIds('rmg-modal-adv');
    const sliders = document.querySelectorAll<HTMLInputElement>('[data-rm-adv]');
    expect(sliders.length).toBe(12);
    const techSlider = document.querySelector<HTMLInputElement>('[data-rm-adv="techBuildings"]')!;
    techSlider.value = '65';
    techSlider.dispatchEvent(new Event('input'));
    expect(document.querySelector('[data-rm-adv-val="techBuildings"]')?.textContent).toBe('65%');

    // Click Generate for room target -> sends all 12 advanced fields + time/resources, records History, applies to room
    document.getElementById('rm-run')!.click();
    await flushAsync();
    expect(mocks.runVeraGenerateMap).toHaveBeenCalledWith(
      expect.objectContaining({
        options: expect.objectContaining({
          players: 30,
          size: 7,
          resources: 2,
          waterAmount: 5,
          accessibility: 90,
          techBuildings: 65,
        }),
      })
    );
    expect(app.state.rmgHistory.length).toBeGreaterThanOrEqual(1);
    expect(app.state.rmgHistory[0].code).toBe('VR1-30P-TMP-4242');
    expect(app.state.online.room.localMapPath).toBe('/maps/vera_brawl_4242.map');

    // Re-open RMG History tab and verify entry renders + Restore works
    app.openRandomMapModal('', 'skirmish');
    document.getElementById('rm-tab-hist')!.click();
    assertNoDuplicateIds('rmg-modal-history');
    expect(document.querySelector('[data-rm-hist-restore="0"]')).not.toBeNull();
    document.querySelector<HTMLButtonElement>('[data-rm-hist-restore="0"]')!.click();
    expect((document.getElementById('rm-players') as HTMLSelectElement).value).toBe('30');
    app.closeModal();

    // 2. Online Map Gallery Categories: 8 curated folders + All Maps + player filter
    app.state.online.catalog = {
      revision: 12,
      total: 3,
      maps: [
        {
          sha256: 'aaaa1111bbbb2222',
          name: 'Red Alert Duel',
          fileName: 'duel_map.map',
          byteLength: 12000,
          players: 2,
          categories: ['duels', 'small'],
          installed: false,
        },
        {
          sha256: 'cccc3333dddd4444',
          name: 'Pacific Armada',
          fileName: 'pacific.map',
          byteLength: 48000,
          players: 8,
          categories: ['navalwar', 'large'],
          installed: false,
        },
        {
          sha256: 'eeee5555ffff6666',
          name: 'Oil Baron Survival',
          fileName: 'oil_surv.map',
          byteLength: 36000,
          players: 4,
          categories: ['survival', 'oil', 'megawealth'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    assertNoDuplicateIds('map-library-online-categories');
    const catBtns = document.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat]');
    expect(catBtns.length).toBe(8); // All + 7 meaningful Online Library categories
    expect(document.querySelector('[data-ml-online-cat="navalwar"]')?.textContent).toContain('1');
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="navalwar"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('Pacific Armada');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Red Alert Duel');
    // Reset category and test player filter
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="all"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-ml-online-players="2"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('Red Alert Duel');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Pacific Armada');

    // 3. 14-language chat translation selector + full slash commands (/r, /locate, /emote, /help)
    const transSel = document.getElementById('chat-translate-sel') as HTMLSelectElement;
    expect(transSel).not.toBeNull();
    expect(transSel.options.length).toBe(15); // Off + 14 VERA languages
    transSel.value = 'ja';
    transSel.dispatchEvent(new Event('change'));
    expect(app.state.translateLang).toBe('ja');

    // Incoming private chat records lastPagerName -> /r replies to Kironix
    app.state.chatChannel = 'lobby';
    app.applyLobbyEvents({
      cursor: 10,
      events: [
        {
          kind: 'chat',
          payload: {
            from: { name: 'Kironix' },
            text: 'Want a rematch?',
            private: true,
            action: false,
            visit: true,
          },
        },
      ],
    });
    expect(app.state.lastPagerName).toBe('Kironix');

    const chatInput = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const chatForm = document.getElementById('bottom-chat-form') as HTMLFormElement;
    chatInput.value = '/r On my way!';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).toHaveBeenCalledWith('On my way!', ['Kironix'], false, true);

    // /locate dispatches locate command and `located` event displays status in chat
    chatInput.value = '/locate Kironix';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('locate', { name: 'Kironix' });
    app.applyLobbyEvents({
      cursor: 11,
      events: [{ kind: 'located', payload: { channel: { name: 'Friday 4v4' } } }],
    });
    expect(app.state.online.chatLines.some((l) => l.text.includes('Kironix') && l.text.includes('Friday 4v4'))).toBe(true);

    // /emote sends action=true
    chatInput.value = '/emote salutes the commander';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).toHaveBeenCalledWith('salutes the commander', [], true, true);

    // /help prints command reference notice
    chatInput.value = '/help';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(app.state.online.chatLines.some((l) => l.system && l.text.includes('/locate'))).toBe(true);

    // 4. Online lifecycle: room_reopened preserves seats, host_changed clears startPending, relay_renewed + Resume Match, queued running room auto-join
    app.openActiveRoom();
    app.state.activeRoom.seats = [
      {
        id: 'seat-halvor',
        name: app.state.user.name,
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24.8,
        badge: 'Major',
        team: 1,
        country: 'Korea',
        colorIdx: 4,
        start: 3,
        ready: true,
      },
      {
        id: 'seat-kironix',
        name: 'Kironix',
        isHost: false,
        isMe: false,
        isAi: false,
        os: 38.2,
        badge: 'General',
        team: 0,
        country: 'Iraq',
        colorIdx: 2,
        start: 1,
        ready: true,
      },
    ];
    app.applyLobbyEvents({
      cursor: 12,
      events: [
        {
          kind: 'room_reopened',
          payload: {
            channel: {
              id: 'room-rmg',
              name: 'RMG Test Room',
              kind: 41,
              max_users: 8,
            },
            members: [
              { player_id: 'p-host', name: app.state.user.name, flags: 1 },
              { player_id: 'p-guest', name: 'Kironix', flags: 0 },
            ],
          },
        },
      ],
    });
    const reopenedKironix = app.state.activeRoom.seats.find((s) => s.name === 'Kironix')!;
    expect(reopenedKironix.country).toBe('Iraq');
    expect(reopenedKironix.colorIdx).toBe(2);
    expect(reopenedKironix.start).toBe(1);
    expect(app.state.online.room.roomChatLines.some((l) => l.text.includes('reopened'))).toBe(true);

    // host_changed transfers host and clears startPending
    app.state.online.room.startPending = true;
    app.applyLobbyEvents({
      cursor: 13,
      events: [{ kind: 'host_changed', payload: { member: { name: 'Kironix' }, channel: { name: 'RMG Test Room' } } }],
    });
    expect(app.state.online.room.isHost).toBe(false);
    expect(app.state.online.room.startPending).toBe(false);

    // relay_renewed tracks activeMatchId and exposes Resume Match button in Active Room
    app.applyLobbyEvents({
      cursor: 14,
      events: [{ kind: 'relay_renewed', payload: { match_id: 'match-777', relay: { url: 'wss://relay.example' } } }],
    });
    expect(app.state.online.room.activeMatchId).toBe('match-777');
    app.renderAll();
    const resumeBtn = document.getElementById('room-resume-match-btn') as HTMLButtonElement | null;
    expect(resumeBtn).not.toBeNull();
    mocks.resumeLobbyMatch.mockResolvedValueOnce({
      match_id: 'match-777',
      cursor: 55,
      relay: { url: 'wss://relay.example' },
    });
    resumeBtn!.click();
    await flushAsync();
    expect(mocks.resumeLobbyMatch).toHaveBeenCalledWith('match-777');

    // Queued running match auto-joins by room_id when room reopens in snapshot
    app.state.online.room.inRoom = false;
    app.state.queuedRunningIds.clear();
    app.state.queuedRunningIds.add('room-42');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'room-42',
          kind: 41,
          name: 'Friday Rematch',
          users: 3,
          max_users: 8,
          tournament: 1,
          flags: 0,
          game_flags: 0,
          ping: 18,
          ex_info: '',
        },
      ],
      matches: [],
      running: [],
      stats: null,
    });
    expect(mocks.joinLobbyRoom).toHaveBeenCalledWith('Friday Rematch', '');
    expect(app.state.queuedRunningIds.has('room-42')).toBe(false);

    // Clean up live state flags
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.activeMatchId = null;
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('supports VERA Online Protocol v4 helpers: 30 colors, game modes, Vera-Changes, Quick Match RNG, chat commands, and 426/503 classification', () => {
    expect(LOBBY_COLORS.length).toBe(30);
    expect(LOBBY_COLORS.some((c) => c.index === OBSERVER_COLOR_INDEX)).toBe(false);

    // Full stock mode catalog from probe (Cooperative & unmapped custom modes excluded from online hosting; Duel allows allies)
    const probe = sampleProbe();
    probe.game_modes = [
      { id: 1, rules_digest: '1'.repeat(64) },
      { id: 3, rules_digest: '3'.repeat(64) },
      { id: 5, rules_digest: '5'.repeat(64) },
      { id: 6, rules_digest: '6'.repeat(64) },
      { id: 42, rules_digest: '4'.repeat(64) },
    ];
    const modes = getAvailableOnlineModes(probe);
    expect(modes.map((m) => m.id)).toEqual([1, 5, 6]);
    expect(resolveOnlineGameMode(5, probe).override_file).toBe('MPMWMD.ini');
    expect(resolveOnlineGameMode(6, probe).allies_allowed).toBe(true);

    // Vera-Changes JSON matches Protocol v4 shape + enforces 64 UTF-8 bytes & strips bidi/format/empty
    probe.rules_parts!.settings = {
      mod: { title: '\u202E' + '中'.repeat(30), version: '3.3.6' },
      phobos: true,
      kratos: true,
      ares: 'on',
      ini_roots_stock: false,
    };
    probe.rules_parts!.files.push(
      {
        id: 'rules',
        name: 'rulesmd.ini',
        source: 'loose',
        digest: '9999999999999999',
        changed: true,
      },
      {
        id: 'art',
        name: '\u202E\u0007',
        source: 'loose',
        digest: '8888888888888888',
        changed: true,
      }
    );
    const changesStr = buildVeraChangesJson(probe, 'Mental Omega');
    expect(changesStr).not.toBeNull();
    const parsedChanges = JSON.parse(changesStr!);
    expect(new TextEncoder().encode(parsedChanges.mod).length).toBeLessThanOrEqual(64);
    expect(parsedChanges.mod.includes('\u202E')).toBe(false);
    expect(parsedChanges).toEqual(
      expect.objectContaining({
        ini_roots: true,
        ares: 'on',
        kratos: true,
        phobos: true,
        files: ['rulesmd.ini'],
        count: 1,
      })
    );

    // Case-insensitive /page recipient resolution & visit routing
    expect(
      resolvePageRecipient(
        'kironix',
        true,
        true,
        [{ name: 'Halvor' }],
        [{ name: 'Kironix' }]
      )
    ).toEqual({ canonicalName: 'Kironix', visit: true });
    expect(
      resolvePageRecipient(
        'HALVOR',
        true,
        true,
        [{ name: 'Halvor' }],
        [{ name: 'Kironix' }]
      )
    ).toEqual({ canonicalName: 'Halvor', visit: false });
    expect(resolvePageRecipient('Missing', true, false, [{ name: 'Halvor' }], [{ name: 'Kironix' }])).toBeNull();

    // Quick Match deterministic draw & guest color collision resolution
    expect(quickMatchSeatDraw(4242, 0)).toBe(quickMatchSeatDraw(4242, 0));
    expect(pickQuickMatchMapIndex(10, 4)).toBe(2);
    const resolved = resolveQuickMatchPicks(
      1337,
      { name: 'HostA', country: 0, color: 2 },
      { name: 'GuestB', country: -2, color: 2 }, // collides with host color 2 -> must draw free color != 2
      [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    expect(resolved.host).toEqual({ name: 'HostA', country: 0, color: 2 });
    expect(resolved.guest.color).not.toBe(2);
    expect(resolved.guest.color).toBeGreaterThanOrEqual(0);
    expect(resolved.guest.color).toBeLessThan(8);

    // Slash commands & 426/503 detection
    expect(parseLobbyChatCommand('/page Kironix gl hf!', null)).toEqual({
      kind: 'page',
      to: 'Kironix',
      text: 'gl hf!',
    });
    expect(parseLobbyChatCommand('/r thanks!', 'Kironix')).toEqual({
      kind: 'reply',
      to: 'Kironix',
      text: 'thanks!',
    });
    expect(parseLobbyChatCommand('/locate ChronoFox', null)).toEqual({
      kind: 'locate',
      name: 'ChronoFox',
    });
    expect(parseLobbyChatCommand('/me salutes', null)).toEqual({
      kind: 'action',
      text: 'salutes',
    });
    expect(classifyLobbyError('Update to 0.5.0 (upgrade_required)')).toBe('upgrade_required');
    expect(classifyLobbyError('Back in 10 min (maintenance)')).toBe('maintenance');
    expect(hasNewReleasePhrase([{ key: 'NewRelease', values: { version: '0.5.0' } }])).toBe(true);
  });

  it('wires Room Studio mode/SW-limit/AI-diff/keep_out/30-colors, Account rename/delete, Locate, and Match Resume', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2YR';
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelName = 'Pro Room';
    app.state.online.room.hostName = 'Halvor';
    app.state.activeRoom.joined = true;
    app.openActiveRoom();
    assertNoDuplicateIds('room studio protocol v4');

    // AI opponent emits Protocol v4 `Normal` (never `Medium`) & extended color 15 doesn't crash openMapLightbox
    app.state.activeRoom.seats.push({
      id: 'ai-test-1',
      name: 'VERA AI (#1)',
      isHost: false,
      isMe: false,
      isAi: true,
      os: 20,
      badge: 'AI',
      team: 1,
      country: 'Random',
      colorIdx: 15,
      start: 2,
      ready: true,
    });
    app.openActiveRoom();
    const aiPayload = app.buildHostOptionsPayload() as {
      launch: { opponents: Array<{ difficulty: string }> };
    };
    expect(aiPayload.launch.opponents[0]?.difficulty).toBe('Normal');
    expect(() => app.openMapLightbox('heck', true)).not.toThrow();
    app.closeModal();

    // Change mode to Megawealth (5) and SW limit to 4
    const modeSel = document.getElementById('room-mode-sel') as HTMLSelectElement;
    modeSel.value = '5';
    modeSel.dispatchEvent(new Event('change'));
    document.getElementById('room-tab-rules')!.click();
    const swSel = document.getElementById('room-sw-limit-sel') as HTMLSelectElement;
    swSel.value = '4';
    swSel.dispatchEvent(new Event('change'));
    await flushAsync();

    const payload = app.buildHostOptionsPayload() as {
      launch: { mode: { id: number; override_file: string }; options: { host_rules?: { superweapon_limit?: number } } };
    };
    expect(payload.launch.mode.id).toBe(5);
    expect(payload.launch.mode.override_file).toBe('MPMWMD.ini');
    expect(payload.launch.options.host_rules?.superweapon_limit).toBe(4);
    // The room announces the map's `[Digest]` entry, which an in-game guest compares with its copy
    const probeBefore = app.state.online.room.localMapProbe;
    const hostProbe = {
      version: '0.4.7:abc',
      rulesDigest: 'a'.repeat(64),
      sourceSha256: 'b'.repeat(64),
      effectiveDigest: 'e'.repeat(64),
      mapDigest: 'yDjtobloP1upAYgA7EqWXX1yiVE=',
      byteLength: 10,
      maxStartWaypoints: 2,
      displayName: 'Dustbowl',
      mapFileName: 'dustbowl.map',
      officialRulesVersion: '',
      officialRulesDigest: '',
    };
    app.state.online.room.localMapProbe = hostProbe;
    const builtMetadata = () =>
      (
        app.buildHostOptionsPayload() as {
          map_metadata: { digest: string; source_sha256: string; player_capacity: number };
        }
      ).map_metadata;
    const metadata = builtMetadata();
    expect(metadata.digest).toBe('yDjtobloP1upAYgA7EqWXX1yiVE=');
    expect(metadata.source_sha256).toBe('b'.repeat(64));
    // ...and its start count, which the guest also compares, capped at a room's 30 players
    expect(metadata.player_capacity).toBe(2);
    hostProbe.maxStartWaypoints = 1;
    expect(builtMetadata().player_capacity).toBe(1);
    hostProbe.maxStartWaypoints = 40;
    expect(builtMetadata().player_capacity).toBe(30);
    app.state.online.room.localMapProbe = probeBefore;

    // Create Room modal FFA sets modeId = 2 so HostOptions publishes FreeForAll (not Battle)
    app.openCreateRoomModal();
    (document.getElementById('cr-mode') as HTMLSelectElement).value = '2';
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.activeRoom.modeId).toBe(2);
    expect(
      (app.buildHostOptionsPayload() as { launch: { mode: { id: number } } }).launch.mode.id
    ).toBe(2);

    // Spectator queue on full room: guest `choices { observer: false }` queues without overflowing maxUsers,
    // and seated player moving to spectator promotes queued spectator
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.maxUsers = 2;
    app.state.activeRoom.seats = [
      { id: 'human-Halvor', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 24, badge: 'Colonel', team: 0, country: 'America', colorIdx: 0, start: 0, ready: true },
      { id: 'human-P2', name: 'P2', isHost: false, isMe: false, isAi: false, os: 22, badge: 'Major', team: 1, country: 'Korea', colorIdx: 1, start: 0, ready: true },
    ];
    app.state.activeRoom.spectators = [{ id: 'spec-Waiter', name: 'Waiter', os: 20, isMe: false }];
    app.state.activeRoom.spectatorQueue = [];
    app.applyLobbyEvents({
      events: [{ sequence: 850, kind: 'choices', payload: { from: 'Waiter', observer: false, slot: {} } }],
      cursor: 850,
    });
    expect(app.state.activeRoom.seats.length).toBe(2);
    expect(app.state.activeRoom.spectatorQueue).toEqual(['Waiter']);
    app.applyLobbyEvents({
      events: [{ sequence: 851, kind: 'choices', payload: { from: 'P2', observer: true, slot: {} } }],
      cursor: 851,
    });
    expect(app.state.activeRoom.seats.some((s) => s.name === 'Waiter')).toBe(true);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);
    app.openActiveRoom();

    // Kick + 5m keep_out action via host seat menu on another human seat
    const hostActSel = document.querySelector<HTMLSelectElement>('[data-room-host-action]')!;
    expect(hostActSel).not.toBeNull();
    hostActSel.value = 'ban';
    hostActSel.dispatchEvent(new Event('change'));
    await flushAsync();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('kick', expect.objectContaining({ keep_out: true }));

    // Account modal: Rename + Delete forms
    app.openOnlineAuthModal('manage', 'Halvor');
    assertNoDuplicateIds('auth manage tab');
    (document.querySelector('#modal-root #rn-user') as HTMLInputElement).value = 'Halvor';
    (document.querySelector('#modal-root #rn-new-user') as HTMLInputElement).value = 'NewCommander';
    (document.querySelector('#modal-root #rn-pass') as HTMLInputElement).value = 'secret123';
    document.querySelector<HTMLFormElement>('#modal-root #auth-rename-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(mocks.renameLobbyAccount).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'Halvor',
      'secret123',
      'NewCommander'
    );

    app.openOnlineAuthModal('manage', 'NewCommander');
    (document.querySelector('#modal-root #del-id') as HTMLInputElement).value = 'cmd@example.com';
    (document.querySelector('#modal-root #del-pass') as HTMLInputElement).value = 'secret123';
    document.querySelector<HTMLFormElement>('#modal-root #auth-delete-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    // Irreversible deletion requires explicit confirmation modal before calling deleteLobbyAccount
    expect(mocks.deleteLobbyAccount).not.toHaveBeenCalled();
    document.querySelector<HTMLButtonElement>('#modal-root #cm-confirm')!.click();
    await flushAsync();
    expect(mocks.deleteLobbyAccount).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'cmd@example.com',
      'secret123'
    );
    app.closeModal();

    // Player Card Locate button
    app.openPlayerCard('Kironix');
    const locBtn = document.querySelector<HTMLButtonElement>('#modal-root #pc-locate')!;
    expect(locBtn).not.toBeNull();
    locBtn.click();
    await flushAsync();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('locate', { name: 'Kironix' });

    // Resumable match preserved after abnormal exit + Reconnect button invokes resumeOnlineMatch with timing_confirmed pings
    app.state.online.room.activeMatchId = '11111111-2222-3333-4444-555555555555';
    app.state.online.resumableMatch = {
      matchId: '11111111-2222-3333-4444-555555555555',
      gameStarted: { match_id: '11111111-2222-3333-4444-555555555555', users: [{ name: 'Halvor' }, { name: 'Kironix' }] },
      hostOptions: { map_metadata: { display_name: 'Heck Freezes Over' } },
      pings: [0, 0],
      pingsConfirmed: false,
      mapPath: '/maps/heck.map',
      mapName: 'Heck Freezes Over',
    };
    app.applyLobbyEvents({
      events: [
        {
          sequence: 901,
          kind: 'timing_confirmed',
          payload: { match_id: '11111111-2222-3333-4444-555555555555', pings: [24, 38] },
        },
      ],
      cursor: 901,
    });
    expect(app.state.online.resumableMatch.pings).toEqual([24, 38]);
    expect(app.state.online.resumableMatch.pingsConfirmed).toBe(true);

    app.handleEngineExit({
      pid: 7777,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 13,
      result: 'disconnected',
      reason: 'network timeout',
      failure: null,
      rulesParts: null,
      durationSeconds: 45,
      frames: 1000,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    expect(app.state.online.resumableMatch).not.toBeNull();

    // Open Lobbies shows Reconnect banner + maintenance/upgrade alerts cleanly
    app.state.online.maintenanceMessage = 'Planned 5m restart';
    app.setTopSection('multiplayer', 'lobbies');
    const resumeBtn = document.getElementById('lobby-resume-match-btn') as HTMLButtonElement;
    expect(resumeBtn).not.toBeNull();
    resumeBtn.click();
    await flushAsync();
    expect(mocks.resumeOnlineMatch).toHaveBeenCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      '11111111-2222-3333-4444-555555555555',
      expect.any(Object),
      expect.any(Object),
      [24, 38],
      '/maps/heck.map',
      true,
      0
    );

    // Custom room game_started passes backToRoom=true and stays in room after clean finish (for room_reopened);
    // Quick Match game_started passes backToRoom=false and returns to Lob_41_2 after clean finish.
    mocks.launchOnlineMatch.mockClear();
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'Custom Rematch Room';
    app.state.online.room.isQuickMatch = false;
    app.state.online.room.localMapPath = '/maps/heck.map';
    app.state.online.room.hostOptions = { map_metadata: { display_name: 'Heck Freezes Over' } };
    app.applyLobbyEvents({
      cursor: 910,
      events: [
        {
          sequence: 910,
          kind: 'game_started',
          payload: {
            match_id: '22222222-2222-3333-4444-555555555555',
            users: [{ name: 'Halvor' }, { name: 'Kironix' }],
          },
        },
      ],
    });
    await flushAsync();
    expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      expect.objectContaining({ match_id: '22222222-2222-3333-4444-555555555555' }),
      expect.any(Object),
      '/maps/heck.map',
      true,
      undefined
    );
    expect(app.state.online.resumableMatch?.backToRoom).toBe(true);
    expect(app.state.online.resumableMatch?.tournament).toBe(0);
    app.handleEngineExit({
      pid: 7778,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 3600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    expect(app.state.online.room.inRoom).toBe(true);
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    app.state.online.room.isQuickMatch = true;
    app.state.online.room.tournament = 1;
    app.applyLobbyEvents({
      cursor: 911,
      events: [
        {
          sequence: 911,
          kind: 'game_started',
          payload: {
            match_id: '33333333-2222-3333-4444-555555555555',
            users: [{ name: 'Halvor' }, { name: 'Kironix' }],
          },
        },
      ],
    });
    await flushAsync();
    expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      expect.objectContaining({ match_id: '33333333-2222-3333-4444-555555555555' }),
      expect.any(Object),
      '/maps/heck.map',
      false,
      1
    );
    expect(app.state.online.resumableMatch?.backToRoom).toBe(false);
    expect(app.state.online.resumableMatch?.tournament).toBe(1);
    app.handleEngineExit({
      pid: 7779,
      mode: 'online',
      label: 'Online: Heck Freezes Over',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 3600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    // Quick Match `disconnected` (exit 13) exits the dead QM room back to Lob_41_2;
    // when `join Lob_41_2` succeeds (proving `session.match_id` is cleared), stale resumableMatch is cleared.
    mocks.sendLobbyCommand.mockClear();
    app.state.online.room.inRoom = true;
    app.state.online.room.isQuickMatch = true;
    app.state.online.room.activeMatchId = '44444444-2222-3333-4444-555555555555';
    app.state.online.resumableMatch = {
      matchId: '44444444-2222-3333-4444-555555555555',
      gameStarted: { match_id: '44444444-2222-3333-4444-555555555555', users: [] },
      hostOptions: { map_metadata: { display_name: 'Heck' } },
      pings: [20, 20],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
      backToRoom: false,
    };
    app.handleEngineExit({
      pid: 7780,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 13,
      result: 'disconnected',
      reason: 'peer timeout',
      failure: null,
      rulesParts: null,
      durationSeconds: 30,
      frames: 600,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    await flushAsync();
    expect(app.state.online.room.inRoom).toBe(false);
    expect(app.state.online.resumableMatch).toBeNull();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('join', { channel: 'Lob_41_2', key: '' });

    // Conversely, if `join Lob_41_2` fails with `409 match_active` after QM quit,
    // resumableMatch is restored so the Reconnect banner stays actionable.
    mocks.sendLobbyCommand.mockRejectedValueOnce(new Error('HTTP 409 match_active'));
    app.state.online.room.inRoom = true;
    app.state.online.room.isQuickMatch = true;
    app.state.online.room.activeMatchId = '44444444-2222-3333-4444-555555555556';
    app.state.online.resumableMatch = {
      matchId: '44444444-2222-3333-4444-555555555556',
      gameStarted: { match_id: '44444444-2222-3333-4444-555555555556', users: [] },
      hostOptions: { map_metadata: { display_name: 'Heck' } },
      pings: [20, 20],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
      backToRoom: false,
    };
    app.handleEngineExit({
      pid: 7783,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 0,
      result: 'quit',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 10,
      frames: 150,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.resumableMatch?.matchId).toBe('44444444-2222-3333-4444-555555555556');

    // Crashed/stopped watch exit (`mode: 'watch', watch: false`) must NOT clear activeMatchId or resumableMatch.
    app.state.online.room.activeMatchId = '55555555-2222-3333-4444-555555555555';
    app.handleEngineExit({
      pid: 7781,
      mode: 'watch',
      label: 'Watch: Live',
      exitCode: 1,
      result: 'failed',
      reason: 'stopped',
      failure: null,
      rulesParts: null,
      durationSeconds: 5,
      frames: 0,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    app.closeModal();
    expect(app.state.online.room.activeMatchId).toBe('55555555-2222-3333-4444-555555555555');
    expect(app.state.online.resumableMatch).not.toBeNull();

    // Even when room_reopened arrives BEFORE engine-exited (clearing activeMatchId),
    // online player exit still invalidates cached profile and refreshes lobby snapshot.
    app.state.user.isGuest = false;
    app.state.online.myProfileLoadedFor = 'Halvor';
    app.state.online.room.visitingLobby = true;
    app.applyLobbyEvents({
      cursor: 912,
      events: [
        {
          sequence: 912,
          kind: 'room_reopened',
          payload: {
            channel: { id: 'room-r', name: 'Custom Rematch Room', kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.online.room.activeMatchId).toBeNull();
    expect(app.state.online.room.visitingLobby).toBe(false);
    mocks.refreshLobbySnapshot.mockClear();
    app.handleEngineExit({
      pid: 7782,
      mode: 'online',
      label: 'Online: Heck',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 90,
      frames: 2700,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    expect(app.state.online.myProfileLoadedFor).toBeNull();
    expect(mocks.refreshLobbySnapshot).toHaveBeenCalled();

    // Sign-out clears stale resumableMatch cleanly
    await app.performSignOut();
    expect(app.state.online.resumableMatch).toBeNull();
  });

  it('synthesizes lobby audio cues, enforces cooldowns/focus/engine gating, and triggers desktop alerts & UI controls', async () => {
    // 1. Pure helpers
    expect(clampAudioVolume(-15)).toBe(0);
    expect(clampAudioVolume(140)).toBe(100);
    expect(clampAudioVolume(Number.NaN)).toBe(70);
    expect(clampAudioVolume(64.6)).toBe(65);

    // Sustain-backed ADSR envelope & true time-domain overlapping peak check (no clipping at 100%)
    expect(MASTER_GAIN_SCALE).toBeGreaterThanOrEqual(0.5);
    expect(MASTER_GAIN_SCALE).toBeLessThanOrEqual(0.75);
    const envTiming = computeToneEnvelope(1.0, 0.14, 0.7);
    expect(envTiming.attackEnd).toBeGreaterThan(1.0);
    expect(envTiming.sustainEnd).toBeGreaterThan(envTiming.attackEnd + 0.02);
    expect(envTiming.releaseEnd).toBeGreaterThan(envTiming.sustainEnd + 0.05);
    expect(envTiming.sustainGain).toBeGreaterThan(0.45);
    const sampleEnv = (t: number, start: number, dur: number, peak: number): number => {
      const e = computeToneEnvelope(start, dur, peak);
      if (t < start || t > e.releaseEnd) return 0;
      if (t <= e.attackEnd) return peak * ((t - start) / (e.attackEnd - start));
      if (t <= e.sustainEnd) {
        return peak + (e.sustainGain - peak) * ((t - e.attackEnd) / (e.sustainEnd - e.attackEnd));
      }
      const frac = (t - e.sustainEnd) / (e.releaseEnd - e.sustainEnd);
      return e.sustainGain * Math.pow(0.0001 / e.sustainGain, frac);
    };
    for (const kind of AUDIO_CUE_ORDER) {
      const spec = AUDIO_CUE_SPECS[kind];
      let maxSum = 0;
      for (let t = 0; t <= 1.2; t += 0.002) {
        let sum = 0;
        for (const step of spec.tones) {
          sum += sampleEnv(t, step.offsetSec, step.durationSec, step.gain);
          if (step.overtoneRatio && step.overtoneGain) {
            sum += sampleEnv(t, step.offsetSec, step.durationSec * 0.9, step.overtoneGain);
          }
        }
        maxSum = Math.max(maxSum, sum * MASTER_GAIN_SCALE);
      }
      expect(maxSum).toBeGreaterThan(0.35);
      expect(maxSum).toBeLessThan(0.95);
    }

    expect(isWhisperOrMention('hello there', 'Halvor', true)).toBe(true);
    expect(isWhisperOrMention('hey @halvor ready?', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('Halvor: map swap?', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('halvorian empire rises', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('shalvor says hi', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('Halvor_2 joined', 'Halvor', false)).toBe(false);
    expect(isWhisperOrMention('pinging everyone', '', false)).toBe(false);
    expect(isWhisperOrMention('你好 指挥官，准备了吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('你好指挥官，准备了吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('@指挥官在吗', '指挥官', false)).toBe(true);
    expect(isWhisperOrMention('@Halvor准备了吗', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('Halvor在吗', 'Halvor', false)).toBe(true);
    expect(isWhisperOrMention('你好Halvor在吗', 'Halvor', false)).toBe(true);

    expect(areAllRoomHumansReady([{ isAi: false, isHost: true, ready: false }])).toBe(false);
    expect(
      areAllRoomHumansReady([
        { isAi: false, isHost: true, ready: false },
        { isAi: true, isHost: false, ready: true },
      ])
    ).toBe(false);
    expect(
      areAllRoomHumansReady([
        { isAi: false, isHost: true, ready: false },
        { isAi: false, isHost: false, ready: true },
      ])
    ).toBe(true);
    expect(
      shouldTriggerAllReadyCue(false, [
        { isAi: false, isHost: true, ready: false },
        { isAi: false, isHost: false, ready: true },
      ])
    ).toBe(true);
    expect(
      shouldTriggerAllReadyCue(true, [
        { isAi: false, isHost: true, ready: false },
        { isAi: false, isHost: false, ready: true },
      ])
    ).toBe(false);

    // 2. Manager synthesis, gating, cooldowns, AudioContext states & attention routing
    let nowMs = 10_000;
    const oscStarts: number[] = [];
    const oscStops: number[] = [];
    const oscEndedCallbacks: (() => void)[] = [];
    const gainSetCalls: [number, number][] = [];
    const gainLinearCalls: [number, number][] = [];
    const gainExpCalls: [number, number][] = [];
    const filterFreqCalls: [number, number][] = [];
    let disconnectedNodes = 0;
    const attentionCalls: boolean[] = [];
    const notifCalls: { title: string; body?: string }[] = [];
    const makeFakeAudioCtx = (initialState: string = 'running'): AudioContextLike & { _state: string } => {
      const ctx = {
        _state: initialState,
        get state() {
          return this._state;
        },
        set state(v: string) {
          this._state = v;
        },
        currentTime: 1.0,
        destination: {} as AudioDestinationNode,
        resume: vi.fn(async () => {
          ctx._state = 'running';
        }),
        createOscillator: () => {
          const osc = {
            type: 'sine',
            frequency: { setValueAtTime: vi.fn() },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
            onended: null as (() => void) | null,
            start: (t: number) => {
              oscStarts.push(t);
              if (osc.onended) oscEndedCallbacks.push(osc.onended);
            },
            stop: (t: number) => {
              oscStops.push(t);
            },
          };
          return osc as unknown as OscillatorNode;
        },
        createGain: () =>
          ({
            gain: {
              setValueAtTime: vi.fn((v: number, t: number) => gainSetCalls.push([v, t])),
              linearRampToValueAtTime: vi.fn((v: number, t: number) => gainLinearCalls.push([v, t])),
              exponentialRampToValueAtTime: vi.fn((v: number, t: number) => gainExpCalls.push([v, t])),
            },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
          }) as unknown as GainNode,
        createBiquadFilter: () =>
          ({
            type: 'lowpass',
            frequency: { setValueAtTime: vi.fn((v: number, t: number) => filterFreqCalls.push([v, t])) },
            Q: { setValueAtTime: vi.fn() },
            connect: vi.fn(),
            disconnect: vi.fn(() => {
              disconnectedNodes += 1;
            }),
          }) as unknown as BiquadFilterNode,
      };
      return ctx as unknown as AudioContextLike & { _state: string };
    };

    let createdContexts = 0;
    let activeMockCtx = makeFakeAudioCtx('running');
    const mgr = new LobbyAudioCueManager({
      createAudioContext: () => {
        createdContexts += 1;
        return activeMockCtx;
      },
      now: () => nowMs,
      requestAttention: (critical) => {
        attentionCalls.push(critical);
        return true;
      },
      sendNotification: (title, body) => {
        notifCalls.push({ title, body });
        return true;
      },
    });

    const baseCfg = {
      enabled: true,
      volume: 70,
      onlyWhenUnfocused: false,
      desktopAlertsEnabled: true,
      events: { ...mocks.DEFAULT_AUDIO_CUE_EVENTS },
    };

    // Normal matchFound when unfocused triggers audio + critical attention + notification
    const r1 = mgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
      title: 'Quick Match Found',
      body: 'Opponent: SovietAce',
    });
    expect(r1).toEqual({ playedAudio: true, requestedAttention: true, sentNotification: true });
    expect(oscStarts.length).toBeGreaterThanOrEqual(4);
    expect(oscStarts[0]).toBeCloseTo(1.0 + LOOKAHEAD_SEC, 5);
    expect(oscStops[0]).toBeGreaterThan(oscStarts[0] + 0.15);
    expect(filterFreqCalls[0]?.[0]).toBe(4800);
    expect(gainSetCalls[0]?.[0]).toBeCloseTo(0.7 * MASTER_GAIN_SCALE, 5);
    expect(gainLinearCalls.length).toBeGreaterThanOrEqual(8);
    expect(gainExpCalls.every(([v]) => v > 0)).toBe(true);
    expect(attentionCalls).toEqual([true]);
    expect(notifCalls).toEqual([{ title: 'Quick Match Found', body: 'Opponent: SovietAce' }]);

    // Cooldown suppresses immediate duplicate
    const r2 = mgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
    });
    expect(r2.playedAudio).toBe(false);
    expect(r2.suppressedReason).toBe('cooldown');

    // Advancing clock beyond cooldown allows re-trigger; focused skips attention/notif
    nowMs += 4000;
    const r3 = mgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
      title: 'Player Joined',
    });
    expect(r3).toEqual({ playedAudio: true, requestedAttention: false, sentNotification: false });

    // onlyWhenUnfocused blocks sound while focused AND does NOT consume cooldown
    nowMs += 4000;
    const r4 = mgr.trigger(
      'whisper',
      { ...baseCfg, onlyWhenUnfocused: true },
      { isUnfocused: false, isEngineRunning: false }
    );
    expect(r4.playedAudio).toBe(false);
    expect(r4.suppressedReason).toBe('focused');
    // Alt-tabbing 500ms later (< 1200ms cooldown) must still play & alert!
    nowMs += 500;
    const r4b = mgr.trigger(
      'whisper',
      { ...baseCfg, onlyWhenUnfocused: true },
      { isUnfocused: true, isEngineRunning: false, title: 'Whisper' }
    );
    expect(r4b.playedAudio).toBe(true);
    expect(r4b.requestedAttention).toBe(true);

    // Firing onended callbacks cleans up oscillators, gains, filter, and master nodes
    const beforeDisc = disconnectedNodes;
    while (oscEndedCallbacks.length > 0) {
      oscEndedCallbacks.shift()?.();
    }
    expect(disconnectedNodes).toBeGreaterThan(beforeDisc);

    // Suspended context never schedules onto paused timeline; stale (>1s) resumes drop silently
    nowMs += 5000;
    let resolveSuspendedResume!: () => void;
    const suspendedCtx = makeFakeAudioCtx('suspended');
    suspendedCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveSuspendedResume = () => {
            suspendedCtx._state = 'running';
            res();
          };
        })
    );
    const staleStartsBefore = oscStarts.length;
    const suspMgr = new LobbyAudioCueManager({
      createAudioContext: () => suspendedCtx,
      now: () => nowMs,
    });
    const rSusp = suspMgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
    });
    expect(rSusp.playedAudio).toBe(false);
    expect(oscStarts.length).toBe(staleStartsBefore);
    // Resume arrives 2 seconds later -> stale cue is dropped (no burst!)
    nowMs += 2000;
    resolveSuspendedResume();
    await flushAsync();
    expect(oscStarts.length).toBe(staleStartsBefore);

    // Fresh unfocused async resume with desktopAlertsEnabled + requestAttention must NOT self-cancel!
    nowMs += 5000;
    const bgSuspCtx = makeFakeAudioCtx('suspended');
    let resolveBgResume!: () => void;
    bgSuspCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveBgResume = () => {
            bgSuspCtx._state = 'running';
            res();
          };
        })
    );
    const bgMgr = new LobbyAudioCueManager({
      createAudioContext: () => bgSuspCtx,
      now: () => nowMs,
      requestAttention: () => true,
    });
    const bgStartsBefore = oscStarts.length;
    const rBg = bgMgr.trigger('matchFound', baseCfg, {
      isUnfocused: true,
      isEngineRunning: false,
      title: 'Quick Match Found',
    });
    expect(rBg.requestedAttention).toBe(true);
    expect(rBg.playedAudio).toBe(false);
    nowMs += 80;
    resolveBgResume();
    await flushAsync();
    expect(oscStarts.length).toBeGreaterThan(bgStartsBefore);

    // Forced Test button resume succeeds within 1500ms (e.g. Bluetooth wake at 1200ms)
    nowMs += 5000;
    const forceSuspCtx = makeFakeAudioCtx('suspended');
    let resolveForceResume!: () => void;
    forceSuspCtx.resume = vi.fn(
      () =>
        new Promise<void>((res) => {
          resolveForceResume = () => {
            forceSuspCtx._state = 'running';
            res();
          };
        })
    );
    const forceMgr = new LobbyAudioCueManager({
      createAudioContext: () => forceSuspCtx,
      now: () => nowMs,
    });
    const forceStartsBefore = oscStarts.length;
    forceMgr.trigger('playerJoined', baseCfg, { isUnfocused: false, isEngineRunning: false, force: true });
    nowMs += 1200;
    resolveForceResume();
    await flushAsync();
    expect(oscStarts.length).toBeGreaterThan(forceStartsBefore);

    // Interrupted WebKit context calls resume() on unlock(); closed context is recreated
    activeMockCtx._state = 'interrupted';
    mgr.unlock();
    expect(activeMockCtx.resume).toHaveBeenCalled();
    const ctxCountBeforeClose = createdContexts;
    activeMockCtx._state = 'closed';
    activeMockCtx = makeFakeAudioCtx('running');
    nowMs += 5000;
    const rRecreated = mgr.trigger('playerJoined', baseCfg, {
      isUnfocused: false,
      isEngineRunning: false,
    });
    expect(rRecreated.playedAudio).toBe(true);
    expect(createdContexts).toBe(ctxCountBeforeClose + 1);

    // Engine running suppresses lobby pings & attention
    nowMs += 4000;
    const r5 = mgr.trigger('whisper', baseCfg, {
      isUnfocused: true,
      isEngineRunning: true,
      title: 'Whisper',
    });
    expect(r5).toEqual({
      playedAudio: false,
      requestedAttention: false,
      sentNotification: false,
      suppressedReason: 'engine_running',
    });

    // Disabled event suppresses both audio & attention
    nowMs += 4000;
    const r6 = mgr.trigger(
      'whisper',
      { ...baseCfg, events: { ...baseCfg.events, whisper: false } },
      { isUnfocused: true, isEngineRunning: false, title: 'Whisper' }
    );
    expect(r6.suppressedReason).toBe('event_disabled');
    expect(r6.requestedAttention).toBe(false);

    // Muted audio still requests unfocused desktop attention
    nowMs += 4000;
    const r7 = mgr.trigger(
      'allReady',
      { ...baseCfg, enabled: false },
      { isUnfocused: true, isEngineRunning: false, title: 'All Ready' }
    );
    expect(r7.playedAudio).toBe(false);
    expect(r7.suppressedReason).toBe('disabled');
    expect(r7.requestedAttention).toBe(true);
    expect(attentionCalls[attentionCalls.length - 1]).toBe(false);

    // Force preview bypasses mute/cooldown/engineRunning, respects volume === 0
    const r8 = mgr.trigger(
      'allReady',
      { ...baseCfg, enabled: false, volume: 60 },
      { isUnfocused: false, isEngineRunning: true, force: true }
    );
    expect(r8.playedAudio).toBe(true);
    const r9 = mgr.trigger(
      'allReady',
      { ...baseCfg, volume: 0 },
      { isUnfocused: false, isEngineRunning: false, force: true }
    );
    expect(r9.playedAudio).toBe(false);
    expect(r9.suppressedReason).toBe('volume_zero');

    // 3. Boot hydration + top-bar quick mute button & Settings -> Launcher & Performance UI
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      audioCuesEnabled: true,
      audioCuesVolume: 65,
      audioCuesOnlyWhenUnfocused: false,
      desktopAlertsEnabled: true,
      audioCueEvents: { whisper: false },
    });
    await app.boot();
    expect(app.state.engine.audioCuesVolume).toBe(65);
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true); // omitted field defaults to true
    expect(app.state.engine.audioCueEvents.whisper).toBe(false);
    expect(app.state.engine.audioCueEvents.matchFound).toBe(true);
    // Explicit uiClickSoundsEnabled: false hydrates cleanly from saved config
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      audioCuesEnabled: true,
      audioCuesVolume: 65,
      uiClickSoundsEnabled: false,
    });
    await app.boot();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(false);
    app.state.engine.uiClickSoundsEnabled = true;
    app.state.engine.audioCueEvents = { ...mocks.DEFAULT_AUDIO_CUE_EVENTS };
    app.state.engine.audioCuesVolume = 70;
    app.renderAll();
    const audioBtn = document.getElementById('audio-cues-btn') as HTMLButtonElement;
    expect(audioBtn).not.toBeNull();
    expect(audioBtn.getAttribute('aria-pressed')).toBe('true');
    audioBtn.click();
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(audioBtn.getAttribute('aria-pressed')).toBe('false');
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ audioCuesEnabled: false }));
    audioBtn.click();
    expect(app.state.engine.audioCuesEnabled).toBe(true);

    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-audio-cues');

    // Toggling #ln-audio-enabled updates label in-place WITHOUT wiping unsaved #ln-discord-app-id
    const discordInp = document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')!;
    discordInp.value = '555555555555555555';
    const audioEnabledCb = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-enabled')!;
    audioEnabledCb.checked = false;
    audioEnabledCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(document.querySelector('#modal-root #ln-audio-enabled-label')?.textContent).toBe('Muted');
    expect(document.querySelector<HTMLInputElement>('#modal-root #ln-discord-app-id')?.value).toBe(
      '555555555555555555'
    );
    audioEnabledCb.checked = true;
    audioEnabledCb.dispatchEvent(new Event('change'));
    expect(document.querySelector('#modal-root #ln-audio-enabled-label')?.textContent).toBe('On');

    // Volume slider change persists AND immediately updates top-bar button tooltip
    const volSlider = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-vol')!;
    volSlider.value = '85';
    volSlider.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesVolume).toBe(85);
    expect(audioBtn.title).toContain('85%');

    const unfocusCb = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-unfocused')!;
    unfocusCb.checked = true;
    unfocusCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCuesOnlyWhenUnfocused).toBe(true);

    // Subtle UI button click toggle & preview button persist and delegate cleanly
    const uiClickSpy = vi.spyOn(app.uiClickSound, 'play');
    const uiClickCb = document.querySelector<HTMLInputElement>('#modal-root #ln-ui-click-sounds')!;
    expect(uiClickCb).not.toBeNull();
    expect(uiClickCb.checked).toBe(true);
    // Real click on the wrapping <label> toggles OFF silently (data-ui-click-silent suppresses capture click)
    uiClickCb.closest('label')!.click();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(false);
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiClickSoundsEnabled: false }));
    expect(uiClickSpy).not.toHaveBeenCalled();

    // Real click toggles ON and plays one preview click
    uiClickCb.click();
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true);
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: true })
    );

    // Re-enabling #ln-ui-click-sounds while master audio is muted stays silent
    app.state.engine.audioCuesEnabled = false;
    uiClickCb.click(); // off
    uiClickSpy.mockClear();
    uiClickCb.click(); // on while muted
    expect(app.state.engine.uiClickSoundsEnabled).toBe(true);
    expect(uiClickSpy).not.toHaveBeenCalled();
    app.state.engine.audioCuesEnabled = true;

    // Clicking #ln-audio-enabled checkbox directly is also suppressed from UI click sound
    uiClickSpy.mockClear();
    const audioEnabledLabel = document.querySelector<HTMLInputElement>('#modal-root #ln-audio-enabled')!.closest('label')!;
    audioEnabledLabel.click(); // mute
    expect(app.state.engine.audioCuesEnabled).toBe(false);
    expect(uiClickSpy).not.toHaveBeenCalled();
    audioEnabledLabel.click(); // unmute
    expect(app.state.engine.audioCuesEnabled).toBe(true);
    expect(uiClickSpy).not.toHaveBeenCalled();

    uiClickSpy.mockClear();
    const uiClickTestBtn = document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!;
    uiClickTestBtn.click();
    expect(uiClickTestBtn.classList.contains('btn-cobalt')).toBe(true);
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: true })
    );

    // #ln-ui-click-test at 0% volume warns in EN, zh-CN, and DE without calling play
    uiClickSpy.mockClear();
    app.state.engine.audioCuesVolume = 0;
    uiClickTestBtn.click();
    expect(uiClickSpy).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain('0%');
    app.state.lang = 'de';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('0 %');
    app.state.lang = 'zh-CN';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root #ln-ui-click-test')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('提示音音量为 0%');
    app.state.lang = 'en';
    app.state.engine.audioCuesVolume = 85;
    app.openAccountModal('launcher');

    // Clicking a regular button plays the subtle UI click even when audioCuesOnlyWhenUnfocused is true,
    // while clicking #audio-cues-btn or a text input does not trigger it.
    uiClickSpy.mockClear();
    document.getElementById('settings-top-btn')!.click();
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, volume: 85 }),
      expect.objectContaining({ force: false })
    );
    uiClickSpy.mockClear();
    audioBtn.click(); // mute master audio -> silent on #audio-cues-btn itself
    expect(uiClickSpy).not.toHaveBeenCalled();
    document.getElementById('settings-top-btn')!.click(); // muted -> enabled: false
    expect(uiClickSpy).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: false }),
      expect.objectContaining({ force: false })
    );
    audioBtn.click(); // re-enable master audio
    uiClickSpy.mockClear();
    document.getElementById('bottom-chat-input')!.click();
    expect(uiClickSpy).not.toHaveBeenCalled();

    // Capture-phase delegation still plays when a child button calls stopPropagation() (like customSelect options)
    const stopPropBtn = document.createElement('button');
    stopPropBtn.type = 'button';
    stopPropBtn.className = 'vera-select-item';
    stopPropBtn.addEventListener('click', (ev) => ev.stopPropagation());
    document.body.appendChild(stopPropBtn);
    uiClickSpy.mockClear();
    stopPropBtn.click();
    expect(uiClickSpy).toHaveBeenCalledTimes(1);
    stopPropBtn.remove();

    // Command Palette audio mute & preview items opt out of UI click sound
    app.openCommandPalette();
    const cmdSilentBtns = document.querySelectorAll<HTMLButtonElement>('#modal-root [data-cmd-pos][data-ui-click-silent="1"]');
    expect(cmdSilentBtns.length).toBe(2);
    uiClickSpy.mockClear();
    cmdSilentBtns[1].click(); // Preview Quick Match Found Audio Cue
    expect(uiClickSpy).not.toHaveBeenCalled();

    // pointerdown unlocks uiClickSound when enabled
    const unlockSpy = vi.spyOn(app.uiClickSound, 'unlock');
    window.dispatchEvent(new Event('pointerdown'));
    expect(unlockSpy).toHaveBeenCalledTimes(1);
    unlockSpy.mockRestore();

    uiClickSpy.mockRestore();
    app.openAccountModal('launcher');

    const desktopAlertsCb = document.querySelector<HTMLInputElement>('#modal-root #ln-desktop-alerts')!;
    desktopAlertsCb.checked = false;
    desktopAlertsCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.desktopAlertsEnabled).toBe(false);
    desktopAlertsCb.checked = true;
    desktopAlertsCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.desktopAlertsEnabled).toBe(true);

    const whisperCb = document.querySelector<HTMLInputElement>('#modal-root [data-audio-event="whisper"]')!;
    whisperCb.checked = false;
    whisperCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.audioCueEvents.whisper).toBe(false);

    // Every defined cue has a Test button; clicking Test invokes forced trigger
    const previewSpy = vi.spyOn(app.audioCueManager, 'trigger');
    for (const kind of AUDIO_CUE_ORDER) {
      expect(document.querySelector(`#modal-root [data-audio-test="${kind}"]`)).not.toBeNull();
    }
    const mfTestBtn = document.querySelector<HTMLButtonElement>('#modal-root [data-audio-test="matchFound"]')!;
    mfTestBtn.click();
    expect(mfTestBtn.classList.contains('btn-cobalt')).toBe(true);
    expect(mfTestBtn.classList.contains('btn-steel')).toBe(false);
    expect(previewSpy).toHaveBeenCalledWith(
      'matchFound',
      expect.any(Object),
      expect.objectContaining({ force: true })
    );
    // Clicking Test while volume is 0% warns (EN & ZH) instead of silently doing nothing
    previewSpy.mockClear();
    app.state.engine.audioCuesVolume = 0;
    mfTestBtn.click();
    expect(previewSpy).not.toHaveBeenCalled();
    expect(document.getElementById('toast-root')?.textContent).toContain('0%');
    app.state.lang = 'zh-CN';
    app.openAccountModal('launcher');
    document.querySelector<HTMLButtonElement>('#modal-root [data-audio-test="matchFound"]')!.click();
    expect(document.getElementById('toast-root')?.textContent).toContain('提示音音量为 0%');
    app.state.lang = 'en';
    app.state.engine.audioCuesVolume = 85;
    previewSpy.mockRestore();
    app.closeModal();

    // Localized aria-label in zh-CN
    app.state.lang = 'zh-CN';
    app.renderAll();
    expect(audioBtn.getAttribute('aria-label')).toContain('大厅提示音');
    app.state.lang = 'en';
    app.renderAll();

    // 4. Live lobby event triggers (unfocused -> invokes requestWindowAttention)
    app.state.engine.audioCuesEnabled = true;
    app.state.engine.audioCuesOnlyWhenUnfocused = false;
    app.state.engine.desktopAlertsEnabled = true;
    app.state.engine.audioCueEvents = { ...mocks.DEFAULT_AUDIO_CUE_EVENTS };
    app.state.engine.running = null;
    app.audioCueManager.resetCooldowns();
    window.dispatchEvent(new Event('blur'));
    mocks.requestWindowAttention.mockClear();

    const triggerSpy = vi.spyOn(app.audioCueManager, 'trigger');
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.room.inRoom = true;
    app.state.online.room.channelName = 'TestRoom';
    app.state.online.room.isHost = true;
    app.state.online.room.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 20,
        badge: 'Major',
        team: 0,
        country: 'America',
        colorIdx: 0,
        start: 0,
        ready: false,
      },
    ];

    // Opponent joins -> playerJoined cue + informational attention
    app.applyLobbyEvents({
      cursor: 5001,
      events: [
        {
          sequence: 5001,
          kind: 'member_joined',
          payload: { member: { player_id: 'p2', name: 'Tanya', flags: 0 } },
        },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledWith(
      'playerJoined',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );

    // Duplicate (case-insensitive), visit-lobby, self, and matchbot member_joined must NOT trigger playerJoined
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 50011,
      events: [
        { sequence: 50011, kind: 'member_joined', payload: { member: { player_id: 'p2', name: 'tanya', flags: 0 } } },
        { sequence: 50012, kind: 'member_joined', payload: { visit: true, member: { player_id: 'p3', name: 'Boris', flags: 0 } } },
        { sequence: 50013, kind: 'member_joined', payload: { member: { player_id: 'p0', name: 'matchbot', flags: 0 } } },
        { sequence: 50014, kind: 'member_joined', payload: { member: { player_id: 'p1', name: 'Halvor', flags: 1 } } },
      ],
    });
    expect(triggerSpy).not.toHaveBeenCalled();

    // Opponent marks ready -> transitions room to all-ready -> allReady cue
    app.applyLobbyEvents({
      cursor: 5002,
      events: [
        {
          sequence: 5002,
          kind: 'ready',
          payload: { from: 'Tanya', ready: true },
        },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledWith(
      'allReady',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );

    // Cosmetic room options revision (same roster & map) followed by guest re-ready must NOT spam allReady
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.applyLobbyEvents({
      cursor: 50021,
      events: [
        {
          sequence: 50021,
          kind: 'options',
          payload: {
            revision: 2,
            options: {
              launch: { selected_map_file: 'heck.map' },
              slots: [
                { name: 'Halvor', ai: false, country: 0, color_index: 0 },
                { name: 'Tanya', ai: false, country: 1, color_index: 1 },
              ],
            },
          },
        },
        {
          sequence: 50022,
          kind: 'ready',
          payload: { from: 'Tanya', ready: true },
        },
      ],
    });
    expect(triggerSpy).not.toHaveBeenCalledWith('allReady', expect.any(Object), expect.any(Object));

    // Explicit unready -> ready DOES trigger allReady again
    app.applyLobbyEvents({
      cursor: 50023,
      events: [
        { sequence: 50023, kind: 'ready', payload: { from: 'Tanya', ready: false } },
        { sequence: 50024, kind: 'ready', payload: { from: 'Tanya', ready: true } },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledWith('allReady', expect.any(Object), expect.any(Object));

    // host_changed to another player does not fire & resets seat.ready; host_changed back to ME fires playerJoined
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 50025,
      events: [{ sequence: 50025, kind: 'host_changed', payload: { member: { name: 'Tanya' } } }],
    });
    expect(triggerSpy).not.toHaveBeenCalled();
    expect(app.state.activeRoom.seats.every((s) => !s.ready)).toBe(true);
    app.applyLobbyEvents({
      cursor: 50026,
      events: [{ sequence: 50026, kind: 'host_changed', payload: { member: { name: 'Halvor' } } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('playerJoined', expect.any(Object), expect.any(Object));

    // Incoming private whisper -> whisper cue; self or non-mention public chat -> ignored
    triggerSpy.mockClear();
    app.applyLobbyEvents({
      cursor: 5003,
      events: [
        { sequence: 50031, kind: 'chat', payload: { from: { name: 'Halvor' }, text: 'hello', private: true } },
        { sequence: 50032, kind: 'chat', payload: { from: { name: 'Tanya' }, text: 'anyone want 2v2?', private: false } },
        {
          sequence: 5003,
          kind: 'chat',
          payload: { from: { name: 'Tanya' }, text: 'gl hf!', private: true },
        },
      ],
    });
    expect(triggerSpy).toHaveBeenCalledTimes(1);
    expect(triggerSpy).toHaveBeenCalledWith(
      'whisper',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );

    // start_rejected and kicked trigger roomAlert; stale ready after kick (inRoom === false) does NOT fire allReady
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.applyLobbyEvents({
      cursor: 50035,
      events: [{ sequence: 50035, kind: 'start_rejected', payload: { message: 'Not everyone ready' } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));

    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.applyLobbyEvents({
      cursor: 50036,
      events: [{ sequence: 50036, kind: 'kicked', payload: { by: { name: 'Tanya' } } }],
    });
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));

    triggerSpy.mockClear();
    app.state.activeRoom.seats.forEach((s) => {
      s.ready = false;
    });
    app.applyLobbyEvents({
      cursor: 50037,
      events: [{ sequence: 50037, kind: 'ready', payload: { from: 'Tanya', ready: true } }],
    });
    expect(triggerSpy).not.toHaveBeenCalled();

    // Queued running match reopening in snapshot triggers matchFound
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    app.state.queuedRunningIds.add('chan-reopened-1');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'chan-reopened-1',
          kind: 41,
          max_users: 4,
          users: 1,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 30,
          name: 'Pro 2v2',
          ex_info: '',
        },
      ],
      matches: [],
      running: [],
      stats: null,
    });
    expect(triggerSpy).toHaveBeenCalledWith('matchFound', expect.any(Object), expect.any(Object));

    // handleGameStartedEvent triggers matchStarting + critical attention
    triggerSpy.mockClear();
    mocks.requestWindowAttention.mockClear();
    app.audioCueManager.resetCooldowns();
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/games/ra2';
    mocks.launchOnlineMatch.mockResolvedValueOnce({
      pid: 9999,
      runDir: '/tmp/run',
      spawnIniPath: '/tmp/run/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    await app.handleGameStartedEvent({ match_id: 'match-99' });
    expect(triggerSpy).toHaveBeenCalledWith(
      'matchStarting',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );
    expect(mocks.requestWindowAttention).toHaveBeenCalledWith(true);

    // Quick Match paired -> matchFound cue + critical attention
    triggerSpy.mockClear();
    mocks.requestWindowAttention.mockClear();
    app.audioCueManager.resetCooldowns();
    await app.handleQuickMatchPairing({
      seed: 1234,
      host: { name: 'Halvor', country: 0, color: 0 },
      guest: { name: 'YuriPrime', country: 9, color: 4 },
    });
    expect(triggerSpy).toHaveBeenCalledWith(
      'matchFound',
      expect.any(Object),
      expect.objectContaining({ isUnfocused: true })
    );
    expect(mocks.requestWindowAttention).toHaveBeenCalledWith(true);

    // Replayed deep link after sign-in must NOT fire a duplicate roomAlert
    triggerSpy.mockClear();
    app.audioCueManager.resetCooldowns();
    await app.handleDeepLinkAction({ kind: 'seed', shareCode: 'VR1-4P-TMP-42', raw: 'vera20k://seed/VR1-4P-TMP-42' }, false);
    expect(triggerSpy).toHaveBeenCalledWith('roomAlert', expect.any(Object), expect.any(Object));
    triggerSpy.mockClear();
    await app.handleDeepLinkAction({ kind: 'seed', shareCode: 'VR1-4P-TMP-42', raw: 'vera20k://seed/VR1-4P-TMP-42' }, true);
    expect(triggerSpy).not.toHaveBeenCalled();

    triggerSpy.mockRestore();
    window.dispatchEvent(new Event('focus'));
  });

  it('enforces critic review invariants: queue/mode sync, 30-color fallback, AI mode gating, resume guard, customSelect no-op, XSS escaping, and native team hydration', async () => {
    installCustomSelects();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.liveProbeJson = null; // Verify unprobed 30-color fallback & mode guards
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelName = 'CriticRoom';
    app.state.online.room.hostName = 'Halvor';
    app.state.online.room.localMapPath = '/maps/heck.map';
    app.state.online.room.localMapProbe = null;
    app.state.online.room.localMapProbeModeId = null;
    app.state.activeRoom.joined = true;
    app.state.activeRoom.optionsTab = 'options';
    app.state.activeRoom.gameModeId = 1;
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.mode = 'Battle';
    app.state.activeRoom.teamsCount = 2;
    app.state.activeRoom.maxUsers = 4;

    // 1. Extended 30-color swatch without liveProbeJson (colorIdx 15 = Bronze #BEB60B, never wraps to mod 8) + colorRandom `?` badge
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24.8,
        badge: 'Colonel',
        team: 0,
        country: 'America',
        colorIdx: 15,
        colorRandom: false,
        start: 0,
        ready: true,
      },
      {
        id: 'bad" onclick="alert(1)',
        name: 'Kironix',
        isHost: false,
        isMe: false,
        isAi: false,
        os: 38.2,
        badge: 'General',
        team: 1,
        country: 'Korea',
        colorIdx: 22,
        colorRandom: true,
        start: 0,
        ready: true,
      },
    ];
    app.openActiveRoom();
    const halvorDot = document.querySelector<HTMLButtonElement>('[data-seat-color="human-Halvor"]')!;
    expect(halvorDot.style.background.toLowerCase()).toMatch(/rgb\(190,\s*182,\s*11\)|#beb60b/);
    // Escaped seat.id attribute does NOT inject an onclick handler
    const injectedBtn = document.querySelector<HTMLButtonElement>('[onclick*="alert"]');
    expect(injectedBtn).toBeNull();
    const randomDot = document.querySelector<HTMLButtonElement>('.color-dot.is-random')!;
    expect(randomDot).not.toBeNull();
    expect(randomDot.textContent?.trim()).toBe('?');

    // Skirmish preview also escapes crafted seat.id
    app.state.skirmish.seats.push({
      id: 'sk" onmouseover="bad()',
      name: 'VERA AI #99',
      isAi: true,
      sideIndex: -1,
      colorIndex: 15,
      team: 1,
      start: 0,
      aiDifficulty: 1,
    });
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector('[onmouseover*="bad"]')).toBeNull();
    app.state.skirmish.seats = app.state.skirmish.seats.filter((s) => !s.id.includes('onmouseover'));

    // 2. Non-AI mode (Megawealth id 5) strips AI seats on switch and hides + AI buttons; Cooperative excluded from #room-mode-sel
    app.openActiveRoom();
    const modeSel = document.getElementById('room-mode-sel') as HTMLSelectElement;
    expect(Array.from(modeSel.options).some((o) => o.value === '3')).toBe(false);
    document.querySelector<HTMLButtonElement>('[data-add-ai="0"]')!.click();
    expect(app.state.activeRoom.seats.some((s) => s.isAi)).toBe(true);
    modeSel.value = '5';
    modeSel.dispatchEvent(new Event('change'));
    expect(app.state.activeRoom.seats.some((s) => s.isAi)).toBe(false);
    expect(document.querySelector('[data-add-ai]')).toBeNull();

    // 3. Mode switch via #room-teams-sel syncs BOTH modeId & gameModeId and re-probes on same map path
    mocks.probeRoomMap.mockClear();
    mocks.probeRoomMap.mockResolvedValue({
      mapFileName: 'heck.map',
      displayName: 'Heck',
      sourceSha256: 'a'.repeat(64),
      effectiveDigest: 'b'.repeat(64),
      byteLength: 1024,
      maxStartWaypoints: 8,
      version: '0.1.0',
      rulesDigest: 'c'.repeat(64),
    });
    await app.ensureHostMapProbed();
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(1);
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', null, '/maps/heck.map', 5);
    const teamsSel = document.getElementById('room-teams-sel') as HTMLSelectElement;
    teamsSel.value = '0'; // FFA -> invalidates cached mode-5 probe and auto-re-probes with mode 2
    teamsSel.dispatchEvent(new Event('change'));
    await flushAsync();
    expect(app.state.activeRoom.gameModeId).toBe(2);
    expect(app.state.activeRoom.modeId).toBe(2);
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(2);
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith('/bin/vera20k', '/ra2', null, '/maps/heck.map', 2);
    // Subsequent probe with same map + same mode hits cache
    await app.ensureHostMapProbed();
    expect(mocks.probeRoomMap).toHaveBeenCalledTimes(2);

    // Quick Match setup resets BOTH modeId and gameModeId to Battle (1) and clears stale queue
    app.state.online.room.isQuickMatch = true;
    app.state.online.qm.paired = {
      seed: 99,
      host: { name: 'Halvor', country: 0, color: 2 },
      guest: { name: 'Kironix', country: 1, color: 3 },
    };
    app.state.activeRoom.queue = [{ id: 'q-Old', name: 'Old', os: 20, isMe: false }];
    app.applyResolvedQuickMatchSetup();
    expect(app.state.activeRoom.gameModeId).toBe(1);
    expect(app.state.activeRoom.modeId).toBe(1);
    expect(app.state.activeRoom.queue).toEqual([]);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);
    app.state.online.room.isQuickMatch = false;

    // 4. Queue invariants: live guest join/leave queue sends observer: false then observer: true with empty slot on join;
    //    host filters opts.queue strictly to current spectators
    app.state.activeRoom.maxUsers = 2;
    app.state.activeRoom.seats = [
      { id: 'human-Host', name: 'Host', isHost: true, isMe: false, isAi: false, os: 25, badge: 'Major', team: 0, country: 'America', colorIdx: 2, start: 0, ready: true },
      { id: 'human-P2', name: 'P2', isHost: false, isMe: false, isAi: false, os: 22, badge: 'Major', team: 1, country: 'Korea', colorIdx: 1, start: 0, ready: true },
    ];
    app.state.activeRoom.spectators = [{ id: 'me-s', name: 'Halvor', os: 24.8, isMe: true }];
    app.state.activeRoom.queue = [];
    app.state.activeRoom.spectatorQueue = [];
    app.state.online.room.isHost = false;
    mocks.sendLobbyCommand.mockClear();
    app.toggleRoomJoinQueue(); // Join queue -> observer: false with full validSlot
    expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('choices', {
      row: 0,
      slot: {
        color_index: 0,
        color_random: true,
        country: 0,
        country_random: true,
        start_position: 'Auto',
        team: 'None',
      },
      observer: false,
    });
    expect(app.state.activeRoom.spectatorQueue).toEqual(['Halvor']);
    app.toggleRoomJoinQueue(); // Leave queue -> observer: true
    expect(mocks.sendLobbyCommand).toHaveBeenLastCalledWith('choices', expect.objectContaining({ observer: true }));
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);

    // Host receiving spectator seat claim with valid random slot keeps a free non-colliding color
    // even when Host already holds color_index 0.
    app.state.online.room.isHost = true;
    app.state.activeRoom.maxUsers = 4;
    app.state.activeRoom.seats[0].colorIdx = 0;
    app.applyLobbyEvents({
      cursor: 9200,
      events: [
        {
          sequence: 9200,
          kind: 'choices',
          payload: {
            from: 'Halvor',
            observer: false,
            slot: {
              color_index: 0,
              color_random: true,
              country: 0,
              country_random: true,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
      ],
    });
    const seatedHalvor = app.state.activeRoom.seats.find((s) => s.name === 'Halvor')!;
    expect(seatedHalvor).toBeDefined();
    expect(seatedHalvor.colorIdx).not.toBe(0);
    expect(seatedHalvor.colorIdx).not.toBe(1);
    expect(seatedHalvor.colorRandom).toBe(false);
    expect(seatedHalvor.country).toBe('Random');

    // Already-seated guest explicitly toggling color_random=true preserves colorRandom=true;
    // native engine spectator (color_index=8, color_random=false) claiming a seat keeps a free color.
    app.applyLobbyEvents({
      cursor: 92001,
      events: [
        {
          sequence: 92001,
          kind: 'choices',
          payload: {
            from: 'Halvor',
            observer: false,
            slot: {
              color_index: seatedHalvor.colorIdx,
              color_random: true,
              country: 0,
              country_random: false,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
        {
          sequence: 92002,
          kind: 'choices',
          payload: {
            from: 'NativeSpec',
            observer: false,
            slot: {
              color_index: 8,
              color_random: false,
              country: 2,
              country_random: false,
              start_position: 'Auto',
              team: 'None',
            },
          },
        },
      ],
    });
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')!.colorRandom).toBe(true);
    const nativeSeated = app.state.activeRoom.seats.find((s) => s.name === 'NativeSpec')!;
    expect(nativeSeated).toBeDefined();
    expect(nativeSeated.colorIdx).not.toBe(0);
    expect(nativeSeated.colorIdx).not.toBe(1);
    expect(nativeSeated.colorIdx).not.toBe(seatedHalvor.colorIdx);
    expect(nativeSeated.colorRandom).toBe(false);

    // buildHostOptionsPayload omits any stale non-observer name from opts.queue
    app.state.activeRoom.spectatorQueue = ['Halvor', 'GhostObserver'];
    app.state.activeRoom.spectators = [{ id: 'spec-RealObs', name: 'RealObs', os: 19, isMe: false }];
    app.state.activeRoom.queue = [{ id: 'q-RealObs', name: 'RealObs', os: 19, isMe: false }];
    const queuePayload = app.buildHostOptionsPayload() as { launch: { options: { queue?: string[] } } };
    expect(queuePayload.launch.options.queue).toEqual(['RealObs']);

    // 5. room_reopened preserves AI seats & colorRandom, and clears stale queue
    app.state.activeRoom.seats = [
      { id: 'human-Halvor', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 25, badge: 'Major', team: 0, country: 'Korea', colorIdx: 5, colorRandom: true, start: 1, ready: true },
      { id: 'ai-1', name: 'VERA AI (#1)', isHost: false, isMe: false, isAi: true, os: 20, badge: 'AI', team: 1, country: 'Iraq', colorIdx: 1, start: 2, ready: true, aiDifficulty: 0 },
    ];
    app.applyLobbyEvents({
      cursor: 9201,
      events: [
        {
          sequence: 9201,
          kind: 'room_reopened',
          payload: {
            channel: { id: 'room-re', name: 'CriticRoom', kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.activeRoom.seats.some((s) => s.isAi && s.aiDifficulty === 0)).toBe(true);
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.colorRandom).toBe(true);
    expect(app.state.activeRoom.queue).toEqual([]);
    expect(app.state.activeRoom.spectatorQueue).toEqual([]);

    // 6. #room-resume-match-btn hidden while engine is running; relay_renewed refreshes resumableMatch.gameStarted.relay
    app.state.online.room.activeMatchId = 'match-resume-1';
    app.state.online.resumableMatch = {
      matchId: 'match-resume-1',
      gameStarted: { match_id: 'match-resume-1', relay: { url: 'wss://old' } },
      hostOptions: {},
      pings: [20, 25],
      pingsConfirmed: true,
      mapPath: '/maps/heck.map',
      mapName: 'Heck',
    };
    app.applyLobbyEvents({
      cursor: 9202,
      events: [{ sequence: 9202, kind: 'relay_renewed', payload: { match_id: 'match-resume-1', relay: { url: 'wss://new' } } }],
    });
    expect((app.state.online.resumableMatch.gameStarted.relay as { url: string }).url).toBe('wss://new');
    app.state.engine.running = { pid: 123, mode: 'online', label: 'Match', runDir: '/tmp/run', startedEpochMs: Date.now() };
    app.openActiveRoom();
    expect(document.getElementById('room-resume-match-btn')).toBeNull();
    app.state.engine.running = null;
    app.renderAll();
    expect(document.getElementById('room-resume-match-btn')).not.toBeNull();

    // 7. Live /page to missing user with populated roster warns instead of sending; same-language translation skipped
    app.state.online.room.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    app.state.online.members = [{ player_id: 'p1', name: 'Halvor', flags: 1 }];
    mocks.sendLobbyChat.mockClear();
    const chatInput = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const chatForm = document.getElementById('bottom-chat-form') as HTMLFormElement;
    chatInput.value = '/page OfflineGhost hello?';
    chatForm.dispatchEvent(new Event('submit', { cancelable: true }));
    expect(mocks.sendLobbyChat).not.toHaveBeenCalled();

    app.state.translateLang = 'en';
    mocks.translateLobbyText.mockResolvedValueOnce({ text: 'Hello world!', source: 'en' });
    app.applyLobbyEvents({
      cursor: 9203,
      events: [{ sequence: 9203, kind: 'chat', payload: { from: { name: 'Kironix' }, text: 'Hello world' } }],
    });
    await flushAsync();
    const lastRoomMsg = app.state.online.room.roomChatLines[app.state.online.room.roomChatLines.length - 1];
    expect(lastRoomMsg?.translated).toBeUndefined();

    // 8. customSelect no-op click on already-selected option does NOT fire change, and disabled action placeholders are hidden
    const teamMenu = document.getElementById('room-team-menu') as HTMLSelectElement;
    teamMenu.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    const menuItems = Array.from(document.querySelectorAll<HTMLButtonElement>('#vera-select-menu [data-select-opt-idx]')).map(
      (b) => b.textContent?.trim()
    );
    expect(menuItems.length).toBeGreaterThan(0);
    expect(menuItems).not.toContain('Quick Team Setup');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    const creditsSel = document.getElementById('room-credits-sel') as HTMLSelectElement;
    let creditsChanges = 0;
    creditsSel.addEventListener('change', () => {
      creditsChanges += 1;
    });
    creditsSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    const selectedMenuBtn = document.querySelector<HTMLButtonElement>('#vera-select-menu .vera-select-item.is-selected')!;
    expect(selectedMenuBtn).not.toBeNull();
    selectedMenuBtn.click();
    expect(creditsChanges).toBe(0);

    // 9. Non-host guest in Online Map Gallery does NOT get a [data-room-local-map] Room button
    app.state.online.room.isHost = false;
    app.state.localMaps = [
      { path: '/maps/duel.map', filename: 'duel.map', name: 'Red Alert Duel', maxPlayers: 2, theater: 'TEMPERATE', sizeBytes: 12000, source: 'Maps', modifiedEpochMs: 1700000000000 },
    ];
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [{ sha256: '1111222233334444', name: 'Red Alert Duel', fileName: 'duel.map', byteLength: 12000, players: 2, categories: ['duels'], installed: true }],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    expect(document.querySelector('[data-room-local-map]')).toBeNull();

    // 10. Native VERA20k Battle room with omitted opts.teams preserves teams when slot.team is assigned
    app.hydrateActiveRoomFromHostOptions(50, {
      launch: {
        mode: { id: 1, class: 'Battle' },
        options: { game_speed: 0 },
        humans: [
          { name: 'Halvor', role: { Player: { group: 0 } }, slot: { color_index: 2, country: 0, team: { Team: 0 } } },
          { name: 'Kironix', role: { Player: { group: 0 } }, slot: { color_index: 1, country: 1, team: { Team: 1 } } },
        ],
        opponents: [],
      },
      map_metadata: { display_name: 'Heck Freezes Over' },
    });
    expect(app.state.activeRoom.teamsCount).toBe(2);

    // Clean up live state
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.activeMatchId = null;
    app.state.online.resumableMatch = null;
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('reports the official rules a pinned room plays in map_status, ready and start, and stays unready when the game cannot play the room', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const rm = app.state.online.room;
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2YR';
    rm.inRoom = true;
    rm.isHost = false;
    const sha = 'b'.repeat(64);
    const mapProbe = {
      version: '0.4.7:abc',
      rulesDigest: 'a'.repeat(64),
      sourceSha256: sha,
      effectiveDigest: 'e'.repeat(64),
      mapDigest: 'heck-digest',
      byteLength: 10,
      maxStartWaypoints: 4,
      displayName: 'Heck Freezes Over',
      mapFileName: 'heck.map',
      officialRulesVersion: '',
      officialRulesDigest: '',
    };
    rm.localMapPath = '/maps/heck.map';
    rm.localMapProbe = mapProbe;
    rm.localMapProbeModeId = 1;
    const ruleset = { version: '2026.12.1', source_sha256: 'd'.repeat(64), byte_length: 5, files: [] };
    const launch = { mode: { id: 1 }, selected_map_file: 'heck.map', humans: [], opponents: [], options: {} };
    const options = { launch, map_metadata: { display_name: 'Heck Freezes Over', source_sha256: sha } };
    const agreed = {
      rules_digest: 'c'.repeat(64),
      official_rules_version: '2026.12.1',
      official_rules_digest: 'd'.repeat(64),
    };
    const roomProbe = {
      ...mapProbe,
      rulesDigest: agreed.rules_digest,
      officialRulesVersion: agreed.official_rules_version,
      officialRulesDigest: agreed.official_rules_digest,
    };

    // A guest probes the room the lobby sent and reports what its game will play.
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    mocks.sendLobbyCommand.mockClear();
    app.applyLobbyEvents({
      cursor: 7,
      events: [{ sequence: 7, kind: 'options', payload: { revision: 3, options, official_ruleset: ruleset } }],
    });
    await vi.waitFor(() => expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('ready', expect.anything()));
    expect(mocks.probeRoomMap).toHaveBeenLastCalledWith(
      '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      '/Games/RA2YR',
      null,
      '/maps/heck.map',
      1,
      { official_ruleset: ruleset, options }
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'map_status',
      expect.objectContaining({ status: 1, revision: 3, ...agreed })
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'ready',
      expect.objectContaining({ ready: true, revision: 3, ...agreed })
    );

    // A game that cannot play the room leaves its player unready.
    const tooOld = 'This VERA20k build cannot play VERA 20000 Online rooms: update the game.';
    mocks.probeRoomMap.mockRejectedValueOnce(new Error(tooOld));
    mocks.sendLobbyCommand.mockClear();
    const richer = { ...options, launch: { ...launch, options: { starting_credits: 5000 } } };
    app.applyLobbyEvents({
      cursor: 8,
      events: [{ sequence: 8, kind: 'options', payload: { revision: 4, options: richer, official_ruleset: ruleset } }],
    });
    await vi.waitFor(() =>
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith('map_status', expect.objectContaining({ revision: 4 }))
    );
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'map_status',
      expect.not.objectContaining({ official_rules_version: expect.anything() })
    );
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('ready', expect.anything());

    // The failure holds for the room as it is, and the player's footer says so and offers to try
    // again, which probes anew and readies the player once the game can play the room.
    const probesAfterFailure = mocks.probeRoomMap.mock.calls.length;
    app.openActiveRoom();
    const retry = document.getElementById('room-probe-retry-btn') as HTMLButtonElement;
    expect(retry.title).toContain(tooOld);
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probesAfterFailure);
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    mocks.sendLobbyCommand.mockClear();
    retry.click();
    await vi.waitFor(() =>
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({ ready: true, revision: 4, ...agreed })
      )
    );
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probesAfterFailure + 1);
    expect(document.getElementById('room-probe-retry-btn')).toBeNull();

    // The host starts with the same report, for the room as the lobby last sent it.
    rm.isHost = true;
    rm.isQuickMatch = false;
    rm.revision = 5;
    rm.hostOptions = options;
    rm.officialRuleset = ruleset;
    app.state.activeRoom.seats = [
      { id: 'h', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 20, badge: '', team: -1, country: 'America', colorIdx: 0, start: 1, ready: true },
      { id: 'g', name: 'Tanya', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: -1, country: 'Russia', colorIdx: 1, start: 2, ready: true },
    ];
    app.state.activeRoom.spectators = [];
    // A failed probe stops the start, and Start tries the probe again.
    mocks.probeRoomMap.mockRejectedValueOnce(new Error('Official ruleset download failed.'));
    mocks.sendLobbyCommand.mockClear();
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('start', expect.anything());
    mocks.probeRoomMap.mockResolvedValueOnce(roomProbe);
    await app.startOnlineRoomMatch();
    expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
      'start',
      expect.objectContaining({ revision: 5, version: '0.4.7:abc', ...agreed, effective_map_digest: 'e'.repeat(64) })
    );
    // A probe that worked holds while the room does.
    const probes = mocks.probeRoomMap.mock.calls.length;
    rm.startPending = false;
    await app.startOnlineRoomMatch();
    expect(mocks.probeRoomMap.mock.calls.length).toBe(probes);

    // Options the lobby refuses leave the room's accepted ones for the host's game to play.
    mocks.sendLobbyCommand.mockRejectedValueOnce(new Error('Invalid game settings. (invalid_options)'));
    await app.publishHostOptions();
    expect(rm.hostOptions).toBe(options);

    rm.localMapPath = null;
    rm.localMapProbe = null;
    rm.localMapProbeModeId = null;
    rm.hostOptions = null;
    rm.officialRuleset = null;
    rm.roomProbe = null;
    rm.startPending = false;
    app.state.activeRoom.seats = [];
  });

  it('renders ergonomic Online Map Library cards with web-fetched HD previews, stem-matched installed Play/Room actions, Hide Installed filter, pagination, and Download & Play lightbox', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    const shaUninstalled = '26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac';
    const shaInstalledStem = '693a38911375d8b645f7cb5a9c02fc4b2ea4114ebb3503f3f5f04461ec384044';
    app.state.activeRoom.joined = true;
    app.state.online.room.inRoom = false;
    app.state.localMaps = [
      {
        path: '/Maps/WW5_Alpaca.map',
        filename: 'WW5_Alpaca.map',
        name: 'WW5 Alpaca Custom Name',
        maxPlayers: 8,
        theater: 'URBAN',
        sizeBytes: 331000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    const extraMaps = Array.from({ length: 63 }, (_, i) => ({
      sha256: `${(i + 10).toString(16).padStart(64, '0')}`,
      name: `Online Arena #${i + 1}`,
      fileName: `arena_${i + 1}.yrm`,
      players: 4,
      byteLength: 200000 + i,
      categories: ['small'],
      installed: false,
    }));
    app.state.online.catalog = {
      revision: 224,
      total: 65,
      maps: [
        {
          sha256: shaUninstalled,
          name: '[120] Heck Freezes Over',
          fileName: 'heck120.yrm',
          players: 120,
          byteLength: 3800000,
          categories: ['large'],
          installed: false,
        },
        {
          sha256: shaInstalledStem,
          name: '-VS- WW5 - Alpaca.edit.v14.022',
          fileName: 'WW5_Alpaca.yrm',
          players: 8,
          byteLength: 331000,
          categories: ['large', 'oil'],
          installed: true,
          installedPath: '/Maps/WW5_Alpaca.map',
        },
        ...extraMaps,
      ],
    };
    app.state.mapLibView = 'online';
    app.state.onlineMapCategory = 'all';
    app.state.onlineMapPlayers = 'all';
    app.state.onlineMapHideInstalled = false;
    app.state.onlineMapVisibleLimit = 60;
    app.setTopSection('library', 'maps');
    assertNoDuplicateIds('online-library-ergonomic-grid');

    // 1. Uninstalled map renders web-fetched preview URL with no-referrer and NO raw SHA clutter on cards
    const heckImg = document.querySelector<HTMLImageElement>(`[data-online-preview-img="${shaUninstalled}"]`)!;
    expect(heckImg).not.toBeNull();
    expect(heckImg.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaUninstalled}.png`
    );
    expect(heckImg.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(document.getElementById('main-stage')!.textContent).not.toContain(shaUninstalled.slice(0, 8));

    // 2. Installed `.yrm` catalog entry matched to local `.map` gets compact Play button (no cluttered ROOM bar on card)
    const installedCard = document.querySelector<HTMLElement>(`[data-online-card-sha="${shaInstalledStem}"]`)!;
    expect(installedCard.querySelector('[data-play-local-map="/Maps/WW5_Alpaca.map"]')).not.toBeNull();
    expect(installedCard.querySelector('[data-room-local-map]')).toBeNull();

    // 3. Pagination: shows 60 initially and expands cleanly via Show More
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(60);
    const showMoreBtn = document.getElementById('ml-online-show-more-btn') as HTMLButtonElement;
    expect(showMoreBtn).not.toBeNull();
    showMoreBtn.click();
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(65);

    // 4. Hide Installed toggle hides WW5_Alpaca while keeping uninstalled maps
    const hideBtn = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    hideBtn.click();
    expect(app.state.onlineMapHideInstalled).toBe(true);
    expect(document.querySelector(`[data-online-card-sha="${shaInstalledStem}"]`)).toBeNull();
    expect(document.querySelector(`[data-online-card-sha="${shaUninstalled}"]`)).not.toBeNull();

    // 5. Clicking preview opens Online Map Lightbox with full web preview + Download & Play
    //    First verify Download & Play failure unlocks the buttons instead of wedging them disabled
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaUninstalled}"]`)!.click();
    assertNoDuplicateIds('online-map-lightbox');
    const lbImg = document.getElementById('online-lb-img') as HTMLImageElement;
    expect(lbImg).not.toBeNull();
    expect(lbImg.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaUninstalled}.png`
    );
    mocks.downloadOnlineMap.mockRejectedValueOnce(new Error('network timeout'));
    document.getElementById('online-lb-dl-play')!.click();
    await flushAsync();
    const retryDlPlay = document.getElementById('online-lb-dl-play') as HTMLButtonElement;
    expect(retryDlPlay).not.toBeNull();
    expect(retryDlPlay.disabled).toBe(false);

    // 6. Plain Download inside lightbox transitions open lightbox to Installed + Play (+ Use in Room when hosting live room)
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    mocks.downloadOnlineMap.mockResolvedValueOnce('/Maps/heck120.map');
    document.getElementById('online-lb-dl')!.click();
    await flushAsync();
    expect(document.getElementById('online-lb-play')).not.toBeNull();
    expect(document.getElementById('online-lb-room')).not.toBeNull();
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.state.online.room.isHost = false;
    app.closeModal();

    // 7. Card-initiated download + opening lightbox mid-download updates lightbox on completion,
    //    and closing/opening another modal mid-download never clobbers the unrelated modal
    const shaArena1 = `${(10).toString(16).padStart(64, '0')}`;
    const shaArena2 = `${(11).toString(16).padStart(64, '0')}`;
    let resolveArena1!: (path: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () =>
        new Promise<string>((res) => {
          resolveArena1 = res;
        })
    );
    app.state.onlineMapHideInstalled = false;
    app.setTopSection('library', 'maps');
    document.querySelector<HTMLButtonElement>(`[data-dl-online-sha="${shaArena1}"]`)!.click();
    // Open lightbox mid-download -> buttons disabled while downloading
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaArena1}"]`)!.click();
    expect((document.getElementById('online-lb-dl') as HTMLButtonElement).disabled).toBe(true);
    resolveArena1('/Maps/arena_1.map');
    await flushAsync();
    expect(document.getElementById('online-lb-play')).not.toBeNull();
    app.closeModal();

    // Download & Play started in Arena2 lightbox, then user switches to Settings modal -> unrelated modal stays open
    let resolveArena2!: (path: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () =>
        new Promise<string>((res) => {
          resolveArena2 = res;
        })
    );
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaArena2}"]`)!.click();
    document.getElementById('online-lb-dl-play')!.click();
    app.openAccountModal('launcher');
    resolveArena2('/Maps/arena_2.map');
    await flushAsync();
    expect(document.querySelector('#modal-root #ln-audio-enabled')).not.toBeNull();
    app.closeModal();

    // 8. Size-collision guard + `-<sha8>.map` precedence + full-size lightbox prefers web PNG over downscaled card thumb
    const shaCollide = 'aabbccdd11223344556677889900aabbccdd11223344556677889900aabbccdd';
    const shaMismatch = '11223344556677889900aabbccdd11223344556677889900aabbccdd11223344';
    app.state.localMaps = [
      {
        path: '/Maps/duel.map',
        filename: 'duel.map',
        name: 'Duel v1',
        maxPlayers: 2,
        theater: 'TEMPERATE',
        sizeBytes: 50000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/duel-aabbccdd.map',
        filename: 'duel-aabbccdd.map',
        name: 'Duel v2',
        maxPlayers: 2,
        theater: 'TEMPERATE',
        sizeBytes: 50000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    app.state.mapCardPreviews['/Maps/duel-aabbccdd.map'] = {
      path: '/Maps/duel-aabbccdd.map',
      sha256: shaCollide,
      kind: 'hd',
      dataUrl: 'data:image/png;base64,CARDTHUMB',
      markers: [],
    };
    app.state.online.catalog = {
      revision: 225,
      total: 2,
      maps: [
        {
          sha256: shaCollide,
          name: 'Duel Collide',
          fileName: 'duel.yrm',
          players: 2,
          byteLength: 50000,
          categories: ['duels'],
          installed: true,
        },
        {
          sha256: shaMismatch,
          name: 'Duel Wrong Size',
          fileName: 'duel.map',
          players: 2,
          byteLength: 99999,
          categories: ['duels'],
          installed: false,
        },
      ],
    };
    app.setTopSection('library', 'maps');
    // Same-size collision prefers `-<sha8>.map`, while mismatched exact filename stays downloadable (not falsely installed)
    expect(
      document.querySelector(`[data-online-card-sha="${shaCollide}"] [data-play-local-map="/Maps/duel-aabbccdd.map"]`)
    ).not.toBeNull();
    expect(
      document.querySelector(`[data-online-card-sha="${shaMismatch}"] [data-dl-online-sha="${shaMismatch}"]`)
    ).not.toBeNull();
    // Opening lightbox for installed map with only downscaled card thumb uses full-res web PNG
    document.querySelector<HTMLButtonElement>(`[data-lightbox-online-sha="${shaCollide}"]`)!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(
      `https://lobby.vera20k.org/v1/library/previews/${shaCollide}.png`
    );
    app.closeModal();

    // 9. Web preview error with fallback records `onlinePreviewFailed` before swapping, and filtered empty state offers Reset Filters
    const mismatchImg = document.querySelector<HTMLImageElement>(`[data-online-preview-img="${shaMismatch}"]`)!;
    mismatchImg.dispatchEvent(new Event('error'));
    expect(app.state.onlinePreviewFailed.has(shaMismatch)).toBe(true);
    document.getElementById('ml-online-refresh')!.click();
    expect(app.state.onlinePreviewFailed.has(shaMismatch)).toBe(false);

    // Filtered empty state when catalog is non-empty shows filter message + Reset Filters (not "catalog is empty")
    document.querySelector<HTMLButtonElement>('[data-ml-online-cat="navalwar"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('No maps match the active filters.');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Online map catalog is empty.');
    document.getElementById('ml-online-reset-filters')!.click();
    expect(app.state.onlineMapCategory).toBe('all');
    expect(document.querySelectorAll('[data-online-card-sha]').length).toBe(2);

    // Clean up
    app.state.onlineMapHideInstalled = false;
    app.state.onlinePreviewFailed.clear();
    app.state.online.catalog = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('renders HD rank badges in Commander Profile, top bar, lobby rosters, active room seats, and parses high_scores ladder events safely', async () => {
    app.state.user.name = 'Halvor';
    app.state.user.isGuest = false;
    app.state.user.os = 34.8;
    app.state.user.rank = 12;
    app.state.user.badge = 'Colonel';
    app.renderAll();

    // 1. Top bar badge pill opens Commander Profile; gear button opens Settings
    expect(document.querySelector('#top-player-badge [data-rank-badge="5"]')).not.toBeNull();
    document.getElementById('account-top-btn')!.click();
    expect(app.state.topSection).toBe('multiplayer');
    expect(app.state.subTab).toBe('profile');

    // 2. Commander Profile keeps your rank emblem without OS clutter and highlights Campaign / Badges progress
    expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
    expect(document.getElementById('prof-badge-inspector')).toBeNull();
    const heroRankBadge = document.querySelector('#main-stage .rank-badge-hero[data-rank-badge="5"]');
    expect(heroRankBadge).not.toBeNull();
    expect(heroRankBadge!.querySelector('title')?.textContent).toBe('Colonel');
    const profileStageText = document.getElementById('main-stage')!.textContent || '';
    expect(profileStageText).toContain('Colonel');
    expect(profileStageText).not.toContain('OS 34.8');
    expect(profileStageText).not.toContain('OS 32+');
    expect(document.getElementById('prof-kpi-campaign')?.textContent).toContain('0/14');
    expect(document.getElementById('prof-kpi-badges')?.textContent).toContain('/24');
    expect(document.querySelectorAll('#prof-campaign-progress [data-prof-open-campaign]').length).toBe(14);

    document.getElementById('prof-avatar-toggle')!.click();
    const prismBtn = document.querySelector<HTMLButtonElement>('[data-profile-avatar="prism-tank"]')!;
    expect(prismBtn).not.toBeNull();
    prismBtn.click();
    expect(app.state.user.avatarId).toBe('prism-tank');
    expect(document.querySelector<HTMLImageElement>('#account-top-avatar')!.getAttribute('src')).toBe(
      '/assets/avatars/prism-tank.jpg'
    );

    // Settings gear button still opens Settings modal cleanly (Install & Paths without duplicate identity card)
    document.getElementById('settings-top-btn')!.click();
    expect(document.querySelector('#modal-root #acc-lobby-url')).not.toBeNull();
    expect(document.querySelector('#modal-root #acc-avatar-preview')).toBeNull();
    app.closeModal();

    // 3. Lobby Browser host & inspector roster slots + Chat drawer render HD rank badges; summary placeholders are not clickable cards
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.querySelectorAll('[data-lobby-player-card] [data-rank-badge]').length).toBeGreaterThanOrEqual(4);
    expect(document.querySelectorAll('#chat-messages [data-rank-badge]').length).toBeGreaterThanOrEqual(1);
    const arcticRow = document.querySelector<HTMLElement>('[data-lobby-row="room-arctic-30p"]');
    if (arcticRow) {
      arcticRow.click();
      expect(document.querySelector('[data-lobby-player-card="+8 seated"]')).toBeNull();
    }

    // 4. Active Room renders HD rank badges on human seats (and omits them on AI seats)
    app.state.activeRoom.joined = true;
    app.state.activeRoom.seats = [
      { id: 's1', name: 'Halvor', isHost: true, isMe: true, isAi: false, os: 34.8, badge: 'Colonel', team: 0, country: 'America', colorIdx: 2, start: 1, ready: true },
      { id: 's2', name: 'Kironix', isHost: false, isMe: false, isAi: false, os: 47.2, badge: 'Commander in Chief', team: 1, country: 'Korea', colorIdx: 5, start: 2, ready: true },
      { id: 'ai-1', name: 'VERA AI #1', isHost: false, isMe: false, isAi: true, os: null, badge: 'AI', team: 1, country: 'Random', colorIdx: 1, start: 0, ready: true },
    ];
    app.setTopSection('multiplayer', 'room');
    const stageEl = document.getElementById('main-stage')!;
    expect(stageEl.querySelector('[data-rank-badge="5"]')).not.toBeNull();
    expect(stageEl.querySelector('[data-rank-badge="9"]')).not.toBeNull();
    const aiRows = Array.from(stageEl.querySelectorAll('.roster-row')).filter((r) => r.textContent?.includes('VERA AI #1'));
    expect(aiRows.length).toBe(1);
    expect(aiRows[0].querySelector('[data-rank-badge]')).toBeNull();

    // 5. Live protocol: ladder event parses high_scores (WOL points) + season reset + live Player Card happy path & modal-safety
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.account = true;
    app.state.user.isGuest = false;
    app.state.online.room.inRoom = true;
    app.state.online.ladderSeason = 1;
    app.state.online.ladderMap['StaleUser'] = { os: 20, rank: 50, wins: 1, losses: 1, badge: 'Corporal' };

    app.applyLobbyEvents({
      cursor: 101,
      events: [
        {
          kind: 'ladder',
          payload: {
            season: 2,
            records: [{ name: 'Kironix', os: 48.1, rank: 1, wins: 30, losses: 4 }],
            high_scores: [
              { name: 'Kironix', points: 2001, rank: 1 },
              { name: 'Halvor', points: 501, rank: 0 },
            ],
          },
        },
      ],
    });
    expect(app.state.online.ladderSeason).toBe(2);
    expect(app.state.online.ladderMap['StaleUser']).toBeUndefined();
    expect(app.state.online.ladderMap['Kironix'].badge).toBe('Commander in Chief');
    expect(app.state.online.ladderMap['Halvor'].badge).toBe('Brigadier General');
    expect(app.state.user.badge).toBe('Brigadier General');
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.badge).toBe('Brigadier General');

    // Live openPlayerCard happy path: resolved profile renders badge, OS, recent match, and past season badge
    mocks.fetchLobbyPlayerProfile.mockResolvedValueOnce({
      name: 'Kironix',
      os: 48.1,
      badge: 9,
      season: 2,
      rank: 1,
      ranked: 100,
      wins: 30,
      losses: 4,
      disconnects: 0,
      games: [
        { ended: 1700000000, season: 2, sides: 2, size: 2, map: 'Tour of Egypt', mode: '1v1', teams: [], won: true, os: 48.1, change: 1.2 },
      ],
      trend: [],
      seasons: [{ season: 1, rank: 2, total: 80, os: 46.5, badge: 8, wins: 22, losses: 5, disconnects: 0 }],
    });
    app.openPlayerCard('Kironix');
    await flushAsync();
    const modalRoot = document.getElementById('modal-root')!;
    expect(modalRoot.textContent).toContain('Tour of Egypt');
    expect(modalRoot.textContent).toContain('48.1');
    expect(modalRoot.querySelector('[data-rank-badge="9"]')).not.toBeNull();
    expect(modalRoot.querySelector('[data-rank-badge="8"]')).not.toBeNull();
    app.closeModal();

    // Modal-safe openPlayerCard: switching to Settings while fetchLobbyPlayerProfile is in flight must not clobber Settings
    let resolveProfile!: (p: any) => void;
    mocks.fetchLobbyPlayerProfile.mockImplementationOnce(
      () =>
        new Promise((res) => {
          resolveProfile = res;
        })
    );
    app.openPlayerCard('Kironix');
    app.openAccountModal('launcher');
    resolveProfile({
      name: 'Kironix',
      os: 48.1,
      badge: 9,
      season: 2,
      rank: 1,
      ranked: 100,
      wins: 30,
      losses: 4,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    expect(document.querySelector('#modal-root #ln-audio-enabled')).not.toBeNull();
    app.closeModal();

    // 6. Season rollover clears stale user & seat badges, and unranked live profile never leaks demo Colonel/#12
    app.applyLobbyEvents({
      cursor: 102,
      events: [{ kind: 'ladder', payload: { season: null, records: [], high_scores: [] } }],
    });
    expect(app.state.online.ladderSeason).toBeNull();
    expect(app.state.user.badge).toBe('');
    expect(app.state.activeRoom.seats.find((s) => s.name === 'Halvor')?.badge).toBe('');

    // Concurrent profile refresh race: slower older request resolving last must not overwrite newer response
    let resolveSlow!: (p: any) => void;
    let resolveFast!: (p: any) => void;
    mocks.fetchLobbyPlayerProfile
      .mockImplementationOnce(() => new Promise((res) => { resolveSlow = res; }))
      .mockImplementationOnce(() => new Promise((res) => { resolveFast = res; }));
    app.setTopSection('multiplayer', 'profile'); // triggers slow fetch #1
    void app.ensureMyProfileLoaded(true); // triggers concurrent forced fetch #2 while #1 is in flight
    resolveFast({
      name: 'Halvor',
      os: null,
      badge: null,
      season: null,
      rank: null,
      ranked: 0,
      wins: 0,
      losses: 0,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    resolveSlow({
      name: 'Halvor',
      os: 39.5,
      badge: 6,
      season: 1,
      rank: 4,
      ranked: 50,
      wins: 10,
      losses: 2,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [],
    });
    await flushAsync();
    // Unranked fast response won; slow stale Brigadier response was ignored
    expect(app.state.user.badge).toBe('');
    expect(document.querySelector('#top-player-badge [data-rank-badge]')).toBeNull();
    expect(document.querySelector('#main-stage .rank-badge-hero')).toBeNull();
    expect(document.getElementById('main-stage')!.textContent).toContain('Unranked');

    // Sign-out clears online ladder/profile state cleanly; signed-out Commander Profile stays uncluttered
    await app.performSignOut();
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.myProfile).toBeNull();
    expect(app.state.user.badge).toBe('');
    app.setTopSection('multiplayer', 'profile');
    expect(document.getElementById('prof-signin-btn')).not.toBeNull();
    expect(document.getElementById('prof-empty-signin')).toBeNull();
    expect(document.getElementById('prof-settings-btn')).toBeNull();
    expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
    expect(document.getElementById('prof-badge-inspector')).toBeNull();
    expect(document.querySelector('#main-stage .rank-badge-hero')).toBeNull();
    document.getElementById('prof-signin-btn')!.click();
    expect(document.querySelector('#modal-root #auth-signin-form')).not.toBeNull();
    expect(document.querySelector('#modal-root #auth-cover-art')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    app.closeModal();
    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('main-stage')!.querySelector('[data-rank-badge]')).toBeNull();

    // Reset live mocks cleanly
    app.state.online.room.inRoom = false;
    app.state.online.ladderMap = {};
    app.state.online.ladderSeason = null;
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('resolves real map previews in Open Lobbies & Watch Live, polishes Replays with thumbnails/Play Map, and awards Campaign medals on wins', async () => {
    const shaCustom = 'f'.repeat(64);
    const shaBay = 'd'.repeat(64);
    const webPreviewUrl = `https://lobby.vera20k.org/v1/library/previews/${shaCustom}.png`;
    const bayWebPreviewUrl = `https://lobby.vera20k.org/v1/library/previews/${shaBay}.png`;
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.online.catalog = {
      revision: 300,
      total: 2,
      maps: [
        {
          sha256: shaCustom,
          name: 'Canyon Crossfire',
          fileName: 'canyon_crossfire.map',
          players: 6,
          byteLength: 72000,
          categories: ['large'],
          installed: false,
          previewUrl: webPreviewUrl,
        },
        {
          sha256: shaBay,
          name: 'Bay of Pigs',
          fileName: 'bay_of_pigs.yrm',
          players: 4,
          byteLength: 64000,
          categories: ['small'],
          installed: true,
          previewUrl: bayWebPreviewUrl,
        },
      ],
    };
    app.state.localMaps = [
      {
        path: '/Maps/heck_freezes_over.yrm',
        filename: 'heck_freezes_over.yrm',
        name: 'Heck Freezes Over',
        maxPlayers: 8,
        theater: 'Snow',
        sizeBytes: 112000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/egypt.yrm',
        filename: 'egypt.yrm',
        name: 'Tour of Egypt',
        maxPlayers: 4,
        theater: 'Desert',
        sizeBytes: 98000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
      {
        path: '/Maps/bay_of_pigs.yrm',
        filename: 'bay_of_pigs.yrm',
        name: 'Bay of Pigs',
        maxPlayers: 4,
        theater: 'Urban',
        sizeBytes: 64000,
        source: 'vera-maps',
        modifiedEpochMs: 1700000000000,
      },
    ];
    app.state.hdPreviews['/Maps/heck_freezes_over.yrm'] = {
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,HECKHD',
      markers: [{ n: 1, x: 10, y: 10 }],
      cached: true,
    };
    app.state.hdPreviews['/Maps/egypt.yrm'] = {
      sha256: 'e'.repeat(64),
      dataUrl: 'data:image/png;base64,EGYPTHD',
      markers: [{ n: 1, x: 25, y: 25 }],
      cached: true,
    };

    // 1. Open Lobbies: online-only map shows real web preview, truthful metadata (no fabricated Snow/Westwood), omits SHA, opens online lightbox
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'ch-canyon',
          kind: 41,
          max_users: 6,
          users: 3,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 24,
          name: 'Canyon 3v3',
          ex_info: '',
          room_summary: { map: 'Canyon Crossfire', teams: [2, 1], forming: false },
        },
        {
          id: 'ch-custom-unknown',
          kind: 41,
          max_users: 4,
          users: 2,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 30,
          name: 'Private Map Room',
          ex_info: '',
          room_summary: { map: 'My Unlisted Custom Arena', teams: [1, 1], forming: false },
        },
        {
          id: 'ch-installed-online',
          kind: 41,
          max_users: 4,
          users: 2,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 18,
          name: 'Bay 2v2',
          ex_info: '',
          room_summary: { map: 'Bay of Pigs', teams: [1, 1], forming: false },
        },
      ],
      matches: [
        {
          match_id: 'm-canyon',
          name: 'Live Canyon',
          room_id: 'ch-canyon',
          map: 'Canyon Crossfire',
          mode: 'Battle',
          players: 4,
          observers: 0,
          computers: 0,
          since: Math.floor(Date.now() / 1000) - 60,
          names: ['Halvor', 'Kironix'],
          watchers: 2,
          max_watchers: 16,
          delay_seconds: 0,
        },
        {
          match_id: 'm-unlisted',
          name: 'Live Unlisted',
          room_id: 'ch-custom-unknown',
          map: 'My Unlisted Custom Arena',
          mode: 'Battle',
          players: 2,
          observers: 0,
          computers: 0,
          since: Math.floor(Date.now() / 1000) - 30,
          names: ['Alpha', 'Beta'],
          watchers: 0,
          max_watchers: 16,
          delay_seconds: 0,
        },
      ],
      running: [],
      stats: null,
    });
    app.state.selectedRoomId = 'ch-canyon';
    app.setTopSection('multiplayer', 'lobbies');

    const lobbyStage = document.getElementById('main-stage')!;
    const lobbyImgs = Array.from(lobbyStage.querySelectorAll<HTMLImageElement>('img')).map((img) =>
      img.getAttribute('src')
    );
    expect(lobbyImgs.filter((s) => s === webPreviewUrl).length).toBeGreaterThanOrEqual(2);
    expect(document.getElementById('ins-dl-online-map-btn')).not.toBeNull();
    expect(lobbyStage.textContent).toContain('Online Library');
    expect(lobbyStage.textContent).not.toContain('Snow · Online Library');
    expect(lobbyStage.textContent).not.toContain('Westwood');
    // Web preview suppresses stock spawn toggle
    expect(document.getElementById('toggle-spawns-btn')).toBeNull();
    // Expand opens online lightbox with web image
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(webPreviewUrl);
    document.getElementById('online-lb-close')?.click();
    // Rules tab omits raw SHA clutter
    document.getElementById('ins-tab-mod')!.click();
    expect(document.getElementById('main-stage')!.textContent).not.toContain('SHA:');

    // Unmatched custom live room does NOT hijack to Heck Freezes Over and hides Expand
    app.state.inspectorTab = 'map';
    app.state.selectedRoomId = 'ch-custom-unknown';
    app.renderAll();
    expect(lobbyStage.textContent).toContain('4 players · Custom Map');
    expect(lobbyStage.textContent).not.toContain('Westwood');
    expect(lobbyStage.querySelector('img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    expect(document.getElementById('expand-map-btn')).toBeNull();
    expect(document.getElementById('toggle-spawns-btn')).toBeNull();

    // Locally installed map ALSO in online catalog (without cached local HD) shows web preview, warms local HD, and Expand opens non-blank lightbox
    mocks.renderMapPreview.mockClear();
    app.state.selectedRoomId = 'ch-installed-online';
    app.renderAll();
    expect(mocks.renderMapPreview).toHaveBeenCalledWith(
      '/usr/local/bin/vera20k',
      '/Games/RA2',
      '/Maps/bay_of_pigs.yrm',
      1600,
      1200
    );
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('online-lb-img')?.getAttribute('src')).toBe(bayWebPreviewUrl);
    document.getElementById('online-lb-close')?.click();
    await flushAsync();

    // When web preview failed for an installed+online map with no local cache yet, Expand falls back to local lightbox and initial render shows loading state
    delete app.state.hdPreviews['/Maps/bay_of_pigs.yrm'];
    app.state.hdPreviewFailed.delete('/Maps/bay_of_pigs.yrm');
    app.state.onlinePreviewFailed.add(shaBay);
    let resolvePendingBay!: (v: unknown) => void;
    mocks.renderMapPreview.mockImplementationOnce(
      () => new Promise((resolve) => { resolvePendingBay = resolve; })
    );
    app.renderAll();
    expect(lobbyStage.textContent).toContain('Rendering HD');
    document.getElementById('expand-map-btn')!.click();
    expect(document.getElementById('local-lb-close')).not.toBeNull();
    expect(document.getElementById('online-lb-close')).toBeNull();
    document.getElementById('local-lb-close')?.click();
    resolvePendingBay({
      sha256: shaBay,
      dataUrl: 'data:image/png;base64,BAYHD',
      markers: [],
      cached: false,
    });
    await flushAsync();

    // 2. Watch Live card renders real web HD preview, never hijacks unlisted maps to Heck HD, and records error fallback safely
    app.setTopSection('multiplayer', 'watch');
    expect(document.querySelector('#main-stage img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    const watchImg = document.querySelector<HTMLImageElement>(`#main-stage img[src="${webPreviewUrl}"]`)!;
    expect(watchImg).not.toBeNull();
    expect(watchImg.getAttribute('referrerpolicy')).toBe('no-referrer');
    watchImg.dispatchEvent(new Event('error'));
    expect(app.state.onlinePreviewFailed.has(shaCustom)).toBe(true);

    // 3. Replays renders matched HD thumbnail, hides replay_tick* auto stems, never hijacks spawnmap.ini to Heck, resets filtered empty state, and opens Skirmish on Play Map
    app.state.localReplays = [
      {
        filename: 'replay_tick737_1796293151.json.gz',
        path: '/replays/replay_tick737_1796293151.json.gz',
        mapName: 'Tour of Egypt',
        tickHz: 15,
        version: 4,
        ticksHint: 9000,
        playable: true,
        compressed: true,
        sizeBytes: 42000,
        modifiedEpochMs: 1700000000000,
      },
      {
        filename: 'Epic_4v4_Comeback.json.gz',
        path: '/replays/Epic_4v4_Comeback.json.gz',
        mapName: 'spawnmap.ini',
        tickHz: 15,
        version: 4,
        ticksHint: 5400,
        playable: true,
        compressed: true,
        sizeBytes: 31000,
        modifiedEpochMs: 1700000001000,
      },
      {
        filename: 'crash_dump.json',
        path: '/replays/crash_dump.json',
        mapName: 'Crash Arena',
        tickHz: 15,
        version: 2,
        ticksHint: 120,
        playable: false,
        compressed: false,
        sizeBytes: 8000,
        modifiedEpochMs: 1690000000000,
      },
    ];
    app.state.replayFilter = { search: '', playableOnly: true, onlyFavorites: false };
    app.setTopSection('replays', 'replays');
    const replayStage = document.getElementById('main-stage')!;
    expect(replayStage.querySelector('img[src="data:image/png;base64,EGYPTHD"]')).not.toBeNull();
    expect(replayStage.querySelector('img[src="data:image/png;base64,HECKHD"]')).toBeNull();
    expect(replayStage.textContent).not.toContain('.json.gz');
    expect(replayStage.textContent).not.toContain('replay_tick737');
    expect(replayStage.textContent).toContain('Epic_4v4_Comeback');
    expect(replayStage.textContent).not.toContain('Crash Arena');
    // Only Tour of Egypt gets Play Map; spawnmap.ini must NOT get a false Heck Play Map button
    expect(replayStage.querySelectorAll('[data-play-replay-map]').length).toBe(1);
    const playMapBtn = replayStage.querySelector<HTMLButtonElement>('[data-play-replay-map="/Maps/egypt.yrm"]')!;
    expect(playMapBtn).not.toBeNull();

    // Filtered empty state + Show All Replays reset CTA
    app.state.replayFilter.search = 'zzzz-no-match';
    app.renderAll();
    const resetFiltersBtn = document.getElementById('rp-reset-filters-btn')!;
    expect(resetFiltersBtn).not.toBeNull();
    resetFiltersBtn.click();
    expect(app.state.replayFilter.search).toBe('');
    expect(app.state.replayFilter.playableOnly).toBe(false);
    expect(document.getElementById('main-stage')!.textContent).toContain('Crash Arena');

    // Play Map navigates to Skirmish on Tour of Egypt
    document.querySelector<HTMLButtonElement>('[data-play-replay-map="/Maps/egypt.yrm"]')!.click();
    expect(app.state.topSection).toBe('skirmish');
    expect(app.state.skirmish.mapPath).toBe('/Maps/egypt.yrm');

    // 4. Campaign renders clean Mission labels, ignores non-campaign/lost exits, saves Brutal medal on campaign win, and supports SOV02SMD & zh-CN
    app.state.campaign.medals = {};
    app.state.campaign.selectedCampaignId = 'ALL1';
    app.state.campaign.selectedScenario = 'ALL01UMD.MAP';
    app.state.engine.lastLaunchMeta = {
      mode: 'campaign',
      campaignScenario: 'ALL01UMD.MAP',
      campaignDifficulty: 2,
      mapName: 'Operation: Time Lapse',
      modFolder: null,
      startedEpochMs: Date.now() - 300_000,
    };
    // Guard: non-campaign exit event must NOT award a campaign medal even if lastLaunchMeta was stale
    app.handleEngineExit({
      pid: 1233,
      mode: 'skirmish',
      label: 'Skirmish',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 120,
      frames: 1800,
      watch: false,
      logTail: null,
      runDir: '/tmp/sk',
    });
    expect(app.state.campaign.medals['ALL01UMD.MAP']).toBeUndefined();

    // Real campaign win awards Brutal medal
    app.state.engine.lastLaunchMeta = {
      mode: 'campaign',
      campaignScenario: 'ALL01UMD.MAP',
      campaignDifficulty: 2,
      mapName: 'Operation: Time Lapse',
      modFolder: null,
      startedEpochMs: Date.now() - 300_000,
    };
    app.handleEngineExit({
      pid: 1234,
      mode: 'campaign',
      label: 'Operation: Time Lapse',
      exitCode: 10,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 300,
      frames: 4500,
      watch: false,
      logTail: null,
      runDir: '/tmp/camp',
    });
    app.setTopSection('campaign', 'campaign');
    const campStage = document.getElementById('main-stage')!;
    expect(campStage.textContent).toContain('1 / 7 Cleared');
    expect(campStage.textContent).toContain('Brutal');
    expect(campStage.textContent).toContain('San Francisco');
    expect(campStage.textContent).not.toContain('ALL01UMD.MAP');

    // Soviet Mission 2 uses real retail SOV02SMD.MAP (Black Forest / Snow)
    document.querySelector<HTMLButtonElement>('[data-camp-id="SOV1"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-camp-scenario="SOV02SMD.MAP"]')!.click();
    expect(document.getElementById('main-stage')!.textContent).toContain('Black Forest');
    expect(document.getElementById('main-stage')!.textContent).toContain('Snow');

    // zh-CN localized medal label, mission titles, and full briefing consistency
    app.state.lang = 'zh-CN';
    app.state.campaign.selectedCampaignId = 'ALL1';
    app.state.campaign.selectedScenario = 'ALL01UMD.MAP';
    app.renderAll();
    const zhCampText = document.getElementById('main-stage')!.textContent || '';
    expect(zhCampText).toContain('冷酷通关');
    expect(zhCampText).toContain('行动：时间流逝');
    expect(zhCampText).toContain('行动：好莱坞美梦');
    expect(zhCampText).toContain('目标 1：占领发电厂，为时间机器供电');
    expect(zhCampText).not.toContain('Operation: Time Lapse');
    expect(zhCampText).not.toContain('Objective 1:');

    // Switching language in Tauri mode re-probes with `--lang` and ignores stale earlier probe responses
    app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.versionStr = '0.4.7';
    mocks.runVeraProbe.mockReset();
    mocks.runVeraProbe.mockResolvedValue(sampleProbe());
    let resolveFirst: (val: ProbeResult) => void = () => {};
    let resolveSecond: (val: ProbeResult) => void = () => {};
    mocks.runVeraProbe
      .mockReturnValueOnce(new Promise<ProbeResult>((r) => { resolveFirst = r; }))
      .mockReturnValueOnce(new Promise<ProbeResult>((r) => { resolveSecond = r; }));
    try {
      app.setUiLang('en');
      app.setUiLang('zh-CN');
      await flushAsync();
      expect(mocks.runVeraProbe).toHaveBeenNthCalledWith(
        1,
        '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        '/Games/RA2',
        null,
        null,
        'en'
      );
      expect(mocks.runVeraProbe).toHaveBeenNthCalledWith(
        2,
        '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        '/Games/RA2',
        null,
        null,
        'zh-CN'
      );
      resolveSecond({
        ...sampleProbe(),
        campaigns: [
          {
            id: 'ALL1',
            scenario: 'ALL01UMD.MAP',
            name: '行动：时间流逝',
            missions: [
              {
                scenario: 'ALL01UMD.MAP',
                name: '行动：时间流逝',
                briefing: '来自引擎探针的中文任务简报',
              },
            ],
          },
        ],
      });
      await flushAsync();
      // Stale first probe resolving later must not overwrite the newer zh-CN probe
      resolveFirst({
        ...sampleProbe(),
        campaigns: [
          {
            id: 'ALL1',
            scenario: 'ALL01UMD.MAP',
            name: 'Operation: Time Lapse',
            missions: [
              {
                scenario: 'ALL01UMD.MAP',
                name: 'Operation: Time Lapse',
                briefing: 'Stale English probe',
              },
            ],
          },
        ],
      });
      await flushAsync();
      expect(document.getElementById('main-stage')!.textContent).toContain('来自引擎探针的中文任务简报');
    } finally {
      resolveFirst(sampleProbe());
      resolveSecond(sampleProbe());
      mocks.runVeraProbe.mockReset();
      mocks.runVeraProbe.mockResolvedValue(sampleProbe());
    }

    // Skirmish speed option renders localized Chinese label (`60 FPS（快速）`)
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('sk-speed')?.textContent).toContain('60 FPS（快速）');

    // Localized `--probe --lang zh-CN` country labels preserve canonical Online Room sync, dropdown match, and bans
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 0, name: 'Americans', label: '美国', side: 0, selectable: true },
        { index: 1, name: 'Alliance', label: '韩国', side: 0, selectable: true },
        { index: 2, name: 'French', label: '法国', side: 0, selectable: true },
        { index: 8, name: 'Russians', label: '俄罗斯', side: 1, selectable: true },
        { index: 9, name: 'YuriCountry', label: '尤里', side: 2, selectable: true },
      ],
    };
    // Switching back to English updates stock country labels immediately without stale Chinese `'美国'`
    app.state.lang = 'en';
    app.renderAll();
    const enSkSelect = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
    expect(enSkSelect.textContent).toContain('America');
    expect(enSkSelect.textContent).toContain('Russia');
    expect(enSkSelect.textContent).not.toContain('美国');

    // Online Room snapshot & choices with localized `--probe --lang zh-CN` countries resolve canonical `'Russia'`, preserve dropdown value, enforce Yuri ban, and round-trip country index
    app.state.lang = 'zh-CN';
    const prevOnline = {
      connected: app.state.online.connected,
      nickname: app.state.online.nickname,
      inRoom: app.state.online.room.inRoom,
      isHost: app.state.online.room.isHost,
      hostName: app.state.online.room.hostName,
      joined: app.state.activeRoom.joined,
      seats: app.state.activeRoom.seats.map((s) => ({ ...s })),
      bans: { ...app.state.activeRoom.options.bans },
    };
    try {
      app.state.online.connected = true;
      app.state.online.nickname = 'Halvor';
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.hostName = 'HostCmdr';
      app.state.activeRoom.joined = true;
      app.state.activeRoom.options.bans = { yuri: true, france: false, spy: false, stolenTech: false };
      app.applyLobbyEvents({
        cursor: 91001,
        events: [
          {
            sequence: 91001,
            kind: 'options',
            payload: {
              revision: 1,
              options: {
                launch: {
                  selected_map_file: 'heck.map',
                  options: { bans: { yuri: true, france: false } },
                  humans: [
                    { name: 'HostCmdr', role: 'Player', slot: { country: 2, color_index: 0, country_random: false } },
                    { name: 'Halvor', role: 'Player', slot: { country: 8, color_index: 1, country_random: false } },
                  ],
                  opponents: [],
                },
              },
            },
          },
        ],
      });
      expect(app.state.activeRoom.seats[0].country).toBe('France');
      expect(app.state.activeRoom.seats[1].country).toBe('Russia');
      app.setTopSection('multiplayer', 'room');
      const countrySelects = document.querySelectorAll<HTMLSelectElement>('[data-seat-country]');
      expect(
        Array.from(countrySelects).map((el) => [
          el.dataset.seatCountry,
          el.querySelector<HTMLOptionElement>('option[selected]')?.value,
        ])
      ).toEqual([
        ['human-HostCmdr', 'France'],
        ['human-Halvor', 'Russia'],
      ]);

      // As host, incoming guest `choices` enforces bans against localized `'尤里'` (index 9) and publishes Russia (index 8) without collapsing to 0
      app.state.online.room.isHost = true;
      app.state.online.room.hostName = 'Halvor';
      app.state.activeRoom.options.bans = { yuri: true, france: false, spy: false, stolenTech: false };
      mocks.sendLobbyCommand.mockClear();
      app.applyLobbyEvents({
        cursor: 91002,
        events: [
          {
            sequence: 91002,
            kind: 'choices',
            payload: {
              from: 'Tanya',
              slot: { country: 9, color_index: 2, country_random: false },
            },
          },
        ],
      });
      const tanyaSeat = app.state.activeRoom.seats.find((s) => s.name === 'Tanya');
      expect(tanyaSeat?.country).toBe('Random');
      await flushAsync();
      const sendCalls = mocks.sendLobbyCommand.mock.calls as unknown[][];
      const publishedCall = sendCalls.find((c) => c[0] === 'options');
      expect(publishedCall).toBeTruthy();
      const publishedOpts = (publishedCall?.[1] as { options?: { launch?: { humans?: Array<{ name: string; slot?: { country?: number } }> } } })?.options;
      const publishedHumans = publishedOpts?.launch?.humans;
      expect(publishedHumans?.find((h) => h.name === 'Halvor')?.slot?.country).toBe(8);
    } finally {
      app.state.online.connected = prevOnline.connected;
      app.state.online.nickname = prevOnline.nickname;
      app.state.online.room.inRoom = prevOnline.inRoom;
      app.state.online.room.isHost = prevOnline.isHost;
      app.state.online.room.hostName = prevOnline.hostName;
      app.state.activeRoom.joined = prevOnline.joined;
      app.state.activeRoom.seats = prevOnline.seats;
      app.state.activeRoom.options.bans = prevOnline.bans;
    }

    // Custom mod countries reusing stock INI IDs (`French` -> `Pacific Front`, `Arabs` -> `China`) keep mod names & no fake stock flags
    app.state.user.activeMod = 'MentalOmega';
    app.state.engine.liveProbeJson = {
      ...sampleProbe(),
      countries: [
        { index: 2, name: 'French', label: 'Pacific Front', side: 0, selectable: true },
        { index: 6, name: 'Arabs', label: 'China', side: 1, selectable: true },
      ],
    };
    app.setTopSection('skirmish', 'skirmish');
    for (const lang of ['en', 'zh-CN'] as const) {
      app.state.lang = lang;
      app.renderAll();
      const modCountrySel = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
      const pfOpt = Array.from(modCountrySel.options).find((o) => o.value === '2')!;
      const cnOpt = Array.from(modCountrySel.options).find((o) => o.value === '6')!;
      expect(pfOpt.textContent).toBe('Pacific Front');
      expect(pfOpt.getAttribute('data-flag')).toBeNull();
      expect(cnOpt.textContent).toBe('China');
      expect(cnOpt.getAttribute('data-flag')).toBeNull();
    }
    app.state.user.activeMod = null;
    app.setTopSection('campaign', 'campaign');

    // Flat single-mission mod catalog (Mental Omega style) groups cleanly into faction tabs with search and no fake "Urban Theater"
    app.state.lang = 'en';
    app.state.engine.liveProbeJson = {
      version: '0.4.7',
      rules_digest: 'abc',
      campaigns: [
        ...Array.from({ length: 12 }, (_, i) => ({
          id: `ALL_${i + 1}`,
          scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
          name: `Allied ${String(i + 1).padStart(2, '0')}: ${i === 7 ? 'WRONG SIDE' : `Op ${i + 1}`}`,
          missions: [
            {
              scenario: `MO_A${String(i + 1).padStart(2, '0')}.MAP`,
              name: `Allied ${String(i + 1).padStart(2, '0')}: ${i === 7 ? 'WRONG SIDE' : `Op ${i + 1}`}`,
              briefing: i === 7 ? 'Destroy all Soviet Topol-M platforms.' : `Briefing ${i + 1}`,
            },
          ],
        })),
        {
          id: 'SOV_1',
          scenario: 'MO_S01.MAP',
          name: 'Soviet 01: Red Tide',
          missions: [{ scenario: 'MO_S01.MAP', name: 'Soviet 01: Red Tide', briefing: 'Soviet mission 1' }],
        },
        {
          id: 'FOE_1',
          scenario: 'MO_F01.MAP',
          name: 'Foehn 01: Awakening',
          missions: [{ scenario: 'MO_F01.MAP', name: 'Foehn 01: Awakening', briefing: 'Foehn mission 1' }],
        },
      ],
    };
    app.state.campaign.selectedCampaignId = 'ALL_8';
    app.state.campaign.selectedScenario = 'MO_A08.MAP';
    app.renderAll();
    const modCampStage = document.getElementById('main-stage')!;
    // 14 flat campaigns collapse into 3 clean faction tabs instead of 14 overflowing header buttons
    expect(modCampStage.querySelectorAll('[data-camp-id]').length).toBe(3);
    expect(modCampStage.querySelectorAll('[data-camp-scenario]').length).toBe(12);
    expect(modCampStage.textContent).toContain('0 / 12 Cleared');
    expect(modCampStage.textContent).toContain('Allied 08: WRONG SIDE');
    expect(modCampStage.textContent).not.toContain('Urban Theater');
    // Search filters the 12 Allied missions cleanly
    const campSearch = document.getElementById('camp-mission-search') as HTMLInputElement;
    expect(campSearch).not.toBeNull();
    campSearch.value = 'WRONG SIDE';
    campSearch.dispatchEvent(new Event('input'));
    expect(document.querySelectorAll('#main-stage [data-camp-scenario]').length).toBe(1);

    // Selecting a grouped tab persists across refreshEngineProbe() (via Mods Re-run Probe button)
    document.querySelector<HTMLButtonElement>('[data-camp-id="group:foehn"]')!.click();
    expect(app.state.campaign.selectedCampaignId).toBe('group:foehn');
    expect(app.state.campaign.selectedScenario).toBe('MO_F01.MAP');
    const probedFlat = app.state.engine.liveProbeJson;
    app.setTopSection('library', 'mods');
    mocks.runVeraProbe.mockResolvedValueOnce(probedFlat);
    document.getElementById('rerun-probe-btn')!.click();
    await flushAsync();
    expect(app.state.campaign.selectedCampaignId).toBe('group:foehn');
    expect(app.state.campaign.selectedScenario).toBe('MO_F01.MAP');

    // Switching mods clears stale campaign search filter
    app.state.campaign.search = 'WRONG SIDE';
    document.querySelector<HTMLButtonElement>('[data-select-mod=""]')!.click();
    expect(app.state.campaign.search).toBe('');
    await flushAsync();

    // Clean up
    app.state.lang = 'en';
    app.state.campaign.search = '';
    app.state.engine.liveProbeJson = null;
    app.state.engine.veraBin = null;
    app.state.engine.ra2Dir = null;
    app.state.online.connected = false;
    app.state.online.catalog = null;
    app.state.onlinePreviewFailed.clear();
    app.state.campaign.medals = {};
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('supports full German (de) localization, language popover switcher, settings selector, command palette, and all views cleanly', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValue({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Halvor',
      activeMod: null,
      uiLang: 'de-DE',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    mocks.saveConfig.mockClear();

    await app.boot();
    await flushAsync();

    // Normalized 'de-DE' -> 'de' on boot
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    const langBtn = document.getElementById('lang-toggle-btn') as HTMLButtonElement;
    expect(langBtn.textContent).toContain('DE');
    expect(langBtn.querySelector('[data-flag-icon="de"]')).not.toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');

    // Top navigation renders authentic German labels
    const topNavText = document.getElementById('primary-nav')!.textContent || '';
    expect(topNavText).toContain('KAMPAGNE');
    expect(topNavText).toContain('GEFECHT');
    expect(topNavText).toContain('MEHRSPIELER');
    expect(topNavText).toContain('SAMMLUNG');
    expect(topNavText).toContain('REPLAYS');

    // Default startup language is Simplified Chinese (zh-CN)
    expect(initialModuleLang).toBe('zh-CN');

    // Clicking top-bar language button opens popover with 中文 / EN / DE / ไทย / VI, moves focus inside, and supports ArrowDown/ArrowUp/Escape/Tab/outside-click/toggle
    langBtn.click();
    const popover = document.getElementById('lang-menu-popover');
    expect(popover).not.toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('true');
    const menuItems = Array.from(popover!.querySelectorAll<HTMLButtonElement>('[data-lang-choice]'));
    expect(menuItems.map((b) => b.dataset.langChoice)).toEqual(['zh-CN', 'en', 'de', 'th', 'vi']);
    expect(popover!.querySelector('[data-lang-choice="zh-CN"] [data-flag-icon="cn"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="en"] [data-flag-icon="us"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="de"] [data-flag-icon="de"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="th"] [data-flag-icon="th"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="vi"] [data-flag-icon="vn"]')).not.toBeNull();
    expect(popover!.querySelector('[data-lang-choice="de"]')?.getAttribute('aria-checked')).toBe('true');
    expect(document.activeElement).toBe(menuItems[2]);

    // ArrowDown moves focus from 'de' -> 'th', ArrowUp moves back -> 'de'
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    expect(document.activeElement).toBe(menuItems[3]);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
    expect(document.activeElement).toBe(menuItems[2]);

    // Escape closes popover and returns focus to button
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');

    // Clicking the toggle button twice toggles open -> closed cleanly (no capture mousedown/click race)
    langBtn.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    langBtn.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Outside mousedown dismisses popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Tab dismisses popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    expect(document.getElementById('lang-menu-popover')).toBeNull();

    // Opening a modal closes any open language popover
    langBtn.click();
    expect(document.getElementById('lang-menu-popover')).not.toBeNull();
    app.openAccountModal('install');
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(langBtn.getAttribute('aria-expanded')).toBe('false');
    expect(document.getElementById('modal-root')!.textContent).toContain('Installation & Pfade');
    app.closeModal();

    // Engine settings tab + Create Room + Online Auth modals render cleanly in German
    app.openAccountModal('engine');
    expect(document.getElementById('modal-root')!.textContent).toContain('Engine & Grafik');
    app.closeModal();
    app.openOnlineAuthModal('signin');
    expect(document.getElementById('modal-root')!.textContent).toContain('Protokoll v4');
    expect(document.getElementById('auth-cover-art')).toBeNull();
    expect(document.getElementById('auth-cover-caption')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    expect(document.getElementById('auth-pass')).not.toBeNull();
    expect(document.getElementById('modal-root')?.textContent).not.toContain('VERA ONLINE');
    for (const [authTab, expectedFormId] of [
      ['register', 'auth-reg-form'],
      ['forgot', 'auth-forgot-form'],
      ['manage', 'auth-rename-form'],
    ] as const) {
      const tabBtn = document.querySelector<HTMLButtonElement>(`[data-auth-tab="${authTab}"]`);
      expect(tabBtn, `auth tab ${authTab} should exist`).not.toBeNull();
      tabBtn!.click();
      expect(document.getElementById(expectedFormId), `${expectedFormId} should render on ${authTab}`).not.toBeNull();
      expect(document.getElementById('auth-cover-art')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
    }
    app.state.online.connected = true;
    app.openOnlineAuthModal('signin');
    expect(document.getElementById('auth-cover-art')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
    expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
    app.state.online.connected = false;
    app.closeModal();

    // Re-open popover and pick English -> switches & persists uiLang: 'en'
    langBtn.click();
    document.querySelector<HTMLButtonElement>('#lang-menu-popover [data-lang-choice="en"]')!.click();
    expect(app.state.lang).toBe('en');
    expect(document.documentElement.lang).toBe('en');
    expect(document.getElementById('lang-menu-popover')).toBeNull();
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'en' }));

    // toggleUiLang() cycles zh-CN -> en -> de -> th -> vi -> zh-CN (starting from en here -> de -> th -> vi -> zh-CN -> en)
    app.toggleUiLang();
    expect(app.state.lang).toBe('de');
    app.toggleUiLang();
    expect(app.state.lang).toBe('th');
    expect(document.documentElement.lang).toBe('th');
    expect(langBtn.querySelector('[data-flag-icon="th"]')).not.toBeNull();
    expect(document.getElementById('primary-nav')!.textContent).toContain('ศึกประลอง');
    app.toggleUiLang();
    expect(app.state.lang).toBe('vi');
    expect(document.documentElement.lang).toBe('vi');
    expect(langBtn.querySelector('[data-flag-icon="vn"]')).not.toBeNull();
    expect(document.getElementById('primary-nav')!.textContent).toContain('GIAO TRANH');
    app.toggleUiLang();
    expect(app.state.lang).toBe('zh-CN');
    expect(document.documentElement.lang).toBe('zh-CN');
    expect(langBtn.querySelector('[data-flag-icon="cn"]')).not.toBeNull();
    app.toggleUiLang();
    expect(app.state.lang).toBe('en');

    // Settings -> Launcher tab displays 5 segmented language buttons in zh-CN, en, de, th, vi order and switches cleanly
    mocks.saveConfig.mockClear();
    app.openAccountModal('launcher');
    const settingsLangBtns = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-ui-lang]'));
    expect(settingsLangBtns.map((b) => b.dataset.uiLang)).toEqual(['zh-CN', 'en', 'de', 'th', 'vi']);
    expect(document.querySelector('[data-ui-lang="zh-CN"] [data-flag-icon="cn"]')).not.toBeNull();
    expect(document.querySelector('[data-ui-lang="en"] [data-flag-icon="us"]')).not.toBeNull();
    expect(document.querySelector('[data-ui-lang="de"] [data-flag-icon="de"]')).not.toBeNull();
    expect(document.querySelector('[data-ui-lang="th"] [data-flag-icon="th"]')).not.toBeNull();
    expect(document.querySelector('[data-ui-lang="vi"] [data-flag-icon="vn"]')).not.toBeNull();
    document.querySelector<HTMLButtonElement>('[data-ui-lang="th"]')!.click();
    expect(app.state.lang).toBe('th');
    expect(document.documentElement.lang).toBe('th');
    expect(document.getElementById('modal-root')!.textContent).toContain('ภาษาที่แสดง');
    document.querySelector<HTMLButtonElement>('[data-ui-lang="vi"]')!.click();
    expect(app.state.lang).toBe('vi');
    expect(document.documentElement.lang).toBe('vi');
    expect(document.getElementById('modal-root')!.textContent).toContain('Ngôn ngữ hiển thị');
    document.querySelector<HTMLButtonElement>('[data-ui-lang="de"]')!.click();
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    expect(mocks.saveConfig).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'de' }));
    expect(document.getElementById('modal-root')!.textContent).toContain('Anzeigesprache');
    app.closeModal();

    // Static chrome tooltips & aria-labels are localized in German
    expect(document.getElementById('chat-translate-sel')?.getAttribute('title')).toBe('Übers.: Aus');
    expect(document.getElementById('chat-close-btn')?.getAttribute('aria-label')).toBe('Chat schließen');
    expect(document.getElementById('chat-resize-handle')?.getAttribute('title')).toBe('Ziehen zum Ändern der Größe');

    // Command Palette renders German commands & direct language choices in zh-CN -> en -> de -> th -> vi order
    app.openCommandPalette();
    const cmdText = document.getElementById('modal-root')!.textContent || '';
    expect(cmdText).toContain('Mehrspieler-Lobby erstellen');
    expect(cmdText).toContain('Kommandantenprofil & Rangabzeichen');
    expect(cmdText).toContain('Sprache durchschalten (中文 / EN / DE / ไทย / VI)');
    const cmdLabels = Array.from(document.querySelectorAll('#modal-root [data-cmd-pos]')).map(
      (el) => el.textContent || ''
    );
    const zhIdx = cmdLabels.findIndex((t) => t.includes('语言：简体中文 (Chinese)'));
    const enIdx = cmdLabels.findIndex((t) => t.includes('Language: English (EN)'));
    const deIdx = cmdLabels.findIndex((t) => t.includes('Sprache: Deutsch (DE / German)'));
    const thIdx = cmdLabels.findIndex((t) => t.includes('ภาษา: ไทย (TH / Thai)'));
    const viIdx = cmdLabels.findIndex((t) => t.includes('Ngôn ngữ: Tiếng Việt (VI / Vietnamese)'));
    expect(zhIdx).toBeGreaterThan(-1);
    expect(enIdx).toBeGreaterThan(zhIdx);
    expect(deIdx).toBeGreaterThan(enIdx);
    expect(thIdx).toBeGreaterThan(deIdx);
    expect(viIdx).toBeGreaterThan(thIdx);
    app.closeModal();

    // Unrecognized language falls back to DEFAULT_UI_LANG ('zh-CN')
    app.setUiLang('xx-INVALID' as never);
    expect(app.state.lang).toBe('zh-CN');
    expect(document.documentElement.lang).toBe('zh-CN');
    app.setUiLang('de');

    // Updates Center renders German headings
    app.openUpdatesCenter();
    expect(document.getElementById('modal-root')!.textContent).toContain('Updates & Versionshinweise');
    app.closeModal();

    // Extended 30-color German tooltip localization & Skirmish/Room/QuickMatch country flags
    app.state.skirmish.seats[0].colorIndex = 9;
    app.setTopSection('skirmish', 'skirmish');
    expect(document.querySelector<HTMLButtonElement>('[data-sk-color-btn]')?.getAttribute('title')).toBe('Burgunderrot');
    app.state.skirmish.seats[0].colorIndex = 4;
    app.renderAll();
    expect(document.querySelector<HTMLButtonElement>('[data-sk-color-btn]')?.getAttribute('title')).toBe('Orange');

    // Changing country in Skirmish updates its adjacent inline flag icon and renders flags inside custom select menu
    const skCountrySel = document.querySelector<HTMLSelectElement>('[data-sk-country]')!;
    expect(skCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    skCountrySel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true }));
    expect(document.querySelector('#vera-select-menu [data-flag-icon="us"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="de"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="soviet"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="yuri"]')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    const germanyOpt = Array.from(skCountrySel.options).find((o) => o.dataset.flag === 'de')!;
    skCountrySel.value = germanyOpt.value;
    skCountrySel.dispatchEvent(new Event('change'));
    expect(skCountrySel.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Chat translation customSelect menu aligns flagless "Off" option with an 18px spacer beside 3:2 flagged languages
    const cTransSel = document.getElementById('chat-translate-sel') as HTMLSelectElement;
    cTransSel.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true }));
    const cTransOpts = Array.from(document.querySelectorAll('#vera-select-menu [role="option"]'));
    expect(cTransOpts[0]?.querySelector('span.w-\\[18px\\]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="us"]')).not.toBeNull();
    expect(document.querySelector('#vera-select-menu [data-flag-icon="de"]')).not.toBeNull();
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));

    // Room Studio and Quick Match render country flags beside selectors and update on change
    app.state.online.connected = true;
    app.state.online.room.inRoom = true;
    app.state.activeRoom.joined = true;
    app.setTopSection('multiplayer', 'room');
    // Toolbar <select> triggers use w-auto + min-w so boosted zh-CN / th / vi labels never clip
    expect(document.getElementById('room-teams-sel')?.classList.contains('w-auto')).toBe(true);
    expect(document.getElementById('room-max-sel')?.classList.contains('w-auto')).toBe(true);
    const roomCountrySel = document.querySelector<HTMLSelectElement>('[data-seat-country]')!;
    expect(roomCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    roomCountrySel.value = 'Germany';
    roomCountrySel.dispatchEvent(new Event('change'));
    expect(document.querySelector<HTMLSelectElement>('[data-seat-country]')!.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Verify Thai (th) & Vietnamese (vi) full view localization across primary views & modals (zero leaked English toolbar strings)
    app.setUiLang('th');
    app.setTopSection('multiplayer', 'lobbies');
    expect(document.getElementById('lobby-cat-select')?.classList.contains('w-auto')).toBe(true);
    app.setTopSection('multiplayer', 'watch');
    expect(document.getElementById('main-stage')!.textContent).toContain('แชร์');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Team 1');
    app.setTopSection('multiplayer', 'leaderboard');
    expect(document.getElementById('main-stage')!.textContent).toContain('ตารางอันดับ');
    expect(document.getElementById('main-stage')!.textContent).toContain('ไม่จัดอันดับ');
    app.setTopSection('library', 'library');
    expect(document.getElementById('main-stage')!.textContent).toContain('นำเข้าแผนที่…');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Import Maps…');
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('เฉพาะที่เล่นได้');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Playable Only');
    app.setTopSection('campaign', 'campaign');
    expect(document.getElementById('main-stage')!.textContent).toContain('ซานฟรานซิสโก');
    app.openRandomMapModal('skirmish');
    expect(document.getElementById('modal-root')!.textContent).toContain('พื้นฐาน');
    expect(document.getElementById('modal-root')!.textContent).toContain('ขั้นสูง');
    app.closeModal();

    app.setUiLang('vi');
    app.setTopSection('skirmish', 'skirmish');
    expect(document.getElementById('sk-teams-sel')?.classList.contains('w-auto')).toBe(true);
    app.setTopSection('library', 'library');
    expect(document.getElementById('main-stage')!.textContent).toContain('Nhập bản đồ…');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Import Maps…');
    app.setTopSection('replays', 'replays');
    expect(document.getElementById('main-stage')!.textContent).toContain('Chỉ bản phát được');
    expect(document.getElementById('main-stage')!.textContent).not.toContain('Playable Only');
    app.openRandomMapModal('skirmish');
    expect(document.getElementById('modal-root')!.textContent).toContain('Cơ bản');
    expect(document.getElementById('modal-root')!.textContent).toContain('Nâng cao');
    app.closeModal();

    app.setUiLang('de');
    app.state.activeRoom.joined = false;
    app.state.online.room.inRoom = false;
    app.state.online.connected = false;

    app.setTopSection('multiplayer', 'quickmatch');
    const qmCountrySel = document.getElementById('qm-country-sel') as HTMLSelectElement;
    expect(qmCountrySel.parentElement?.querySelector('[data-flag-icon]')).not.toBeNull();
    qmCountrySel.value = 'Germany';
    qmCountrySel.dispatchEvent(new Event('change'));
    expect(document.getElementById('qm-country-sel')!.parentElement?.querySelector('[data-flag-icon="de"]')).not.toBeNull();

    // Signing in via online auth passes uiLang: 'de' to backend (vera-language header)
    mocks.signInLobby.mockClear();
    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      nickname: 'Halvor',
      streamMode: 'ws',
      isGuest: true,
      lobbyUrl: 'https://lobby.vera20k.org',
      features: [],
      motd: '',
    });
    app.openOnlineAuthModal('signin');
    document.getElementById('auth-guest-btn')!.click();
    await flushAsync();
    expect(mocks.signInLobby).toHaveBeenCalledWith(expect.objectContaining({ uiLang: 'de' }));

    // Create Room modal renders cleanly in German while connected
    app.openCreateRoomModal();
    expect(document.getElementById('modal-root')!.textContent).toContain('Mehrspieler-Lobby erstellen');
    app.closeModal();
    app.state.online.connected = false;

    // Cycle through every main view in German and verify German headings + zero undefined/duplicate IDs
    app.state.activeRoom.joined = true;
    const views: Array<{ top: 'campaign' | 'skirmish' | 'multiplayer' | 'library' | 'replays'; sub: string; expectText: string }> = [
      { top: 'multiplayer', sub: 'lobbies', expectText: 'OFFENE LOBBYS' },
      { top: 'multiplayer', sub: 'room', expectText: 'MATCH STARTEN' },
      { top: 'multiplayer', sub: 'quickmatch', expectText: 'RANGLISTEN-SCHNELLSPIEL' },
      { top: 'multiplayer', sub: 'watch', expectText: 'LIVE-MATCHES ANSEHEN' },
      { top: 'multiplayer', sub: 'leaderboard', expectText: 'RANGLISTE' },
      { top: 'multiplayer', sub: 'profile', expectText: 'Porträt:' },
      { top: 'library', sub: 'maps', expectText: 'ONLINE-KARTENBIBLIOTHEK' },
      { top: 'library', sub: 'mods', expectText: 'MODS & REGELPRÜFUNG' },
      { top: 'replays', sub: 'replays', expectText: 'LETZTE REPLAYS' },
      { top: 'campaign', sub: 'campaign', expectText: 'KAMPAGNE' },
      { top: 'skirmish', sub: 'skirmish', expectText: 'OFFLINE-GEFECHT' },
    ];
    for (const v of views) {
      if (v.sub === 'room') {
        app.state.online.connected = true;
        app.state.online.room.inRoom = true;
        app.state.online.room.isHost = true;
      }
      app.setTopSection(v.top, v.sub);
      const stageText = document.getElementById('main-stage')!.textContent || '';
      expect(stageText, `View ${v.sub} should render German heading`).toContain(v.expectText);
      expect(stageText, `View ${v.sub} must not render literal undefined`).not.toContain('undefined');
      if (v.sub === 'lobbies') {
        expect(stageText).not.toContain('1 seated');
      }
      const ids = Array.from(document.querySelectorAll('[id]')).map((el) => el.id);
      const dupes = ids.filter((id, i) => ids.indexOf(id) !== i);
      expect(dupes, `View ${v.sub} must have no duplicate DOM IDs`).toEqual([]);
      if (v.sub === 'room') {
        app.state.online.room.isHost = false;
        app.state.online.room.inRoom = false;
        app.state.online.connected = false;
      }
    }
    app.state.activeRoom.joined = false;

    // ?lang=de URL query parameter takes precedence over persisted cfg.uiLang: 'en'
    const origHref = window.location.href;
    window.history.replaceState({}, '', '/?lang=de');
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Halvor',
      activeMod: null,
      uiLang: 'en',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    await app.boot();
    await flushAsync();
    expect(app.state.lang).toBe('de');
    expect(document.documentElement.lang).toBe('de');
    window.history.replaceState({}, '', origHref);

    // Restore clean English default state
    app.setUiLang('en');
    app.closeLangMenu();
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('defaults to Simplified Chinese on cold boot and preserves saved uiLang preferences', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);

    const coldBoot = async (cfg: Parameters<typeof mocks.loadConfig.mockResolvedValueOnce>[0]) => {
      mountFreshDom();
      app.state.lang = 'zh-CN';
      document.documentElement.lang = 'zh-CN';
      mocks.loadConfig.mockResolvedValueOnce(cfg);
      await app.boot();
      await flushAsync();
    };

    // Cold boot without persisted config stays in Simplified Chinese
    await coldBoot(null);
    expect(app.state.lang).toBe('zh-CN');
    expect(document.documentElement.lang).toBe('zh-CN');
    expect(document.querySelector('#lang-toggle-btn [data-flag-icon="cn"]')).not.toBeNull();
    expect(document.getElementById('primary-nav')!.textContent).toContain('战役');
    expect(document.getElementById('primary-nav')!.textContent).toContain('遭遇战');

    // Empty uiLang in persisted config keeps zh-CN default
    await coldBoot({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Commander',
      activeMod: null,
      uiLang: '',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    expect(app.state.lang).toBe('zh-CN');
    expect(document.documentElement.lang).toBe('zh-CN');

    // Unsupported uiLang in persisted config also keeps zh-CN default
    await coldBoot({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Commander',
      activeMod: null,
      uiLang: 'fr',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    expect(app.state.lang).toBe('zh-CN');
    expect(document.documentElement.lang).toBe('zh-CN');

    // Existing saved English preference overrides the zh-CN default on boot
    await coldBoot({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      customMapsDir: null,
      playerName: 'Commander',
      activeMod: null,
      uiLang: 'en',
      translateLang: 'Off',
      lobbyUrl: 'https://lobby.vera20k.org',
      avatarId: 'vanguard',
    });
    expect(app.state.lang).toBe('en');
    expect(document.documentElement.lang).toBe('en');
    expect(document.querySelector('#lang-toggle-btn [data-flag-icon="us"]')).not.toBeNull();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('controls Claimed by the Void menu music via boot hydration, top bar toggle, Settings slider, German i18n, and auto-pause while VERA20k runs', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      menuMusicEnabled: true,
      menuMusicVolume: 45,
    });
    await app.boot();
    mocks.saveConfig.mockClear();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(45);

    const musicBtn = document.getElementById('menu-music-btn') as HTMLButtonElement;
    expect(musicBtn).not.toBeNull();
    expect(musicBtn.getAttribute('aria-pressed')).toBe('true');
    expect(musicBtn.title).toContain('Claimed by the Void');
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // All 5 locales localize menu music controls cleanly without stale 2-track wording
    const staleTwoTrackPattern = /Loops both launcher themes|两首主题|beide Launcher-Themen|ทั้งสองเพลง|hai bản nhạc/i;
    for (const loc of ['de', 'zh-CN', 'th', 'vi'] as const) {
      app.setUiLang(loc);
      app.openAccountModal('launcher');
      assertNoDuplicateIds(`settings/launcher-menu-music-${loc}`);
      const modalText = document.getElementById('modal-root')!.textContent || '';
      expect(modalText, `${loc} should not keep stale 2-track wording`).not.toMatch(staleTwoTrackPattern);
      if (loc === 'de') {
        expect(musicBtn.title).toContain('Menümusik: Claimed by the Void');
        expect(modalText).toContain('Hauptmenü-Musik');
      } else if (loc === 'zh-CN') {
        expect(musicBtn.title).toContain('主菜单音乐：Claimed by the Void');
      }
      app.closeModal();
    }
    app.setUiLang('en');

    // Clicking top bar toggle mutes music and persists config
    musicBtn.click();
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    expect(musicBtn.getAttribute('aria-pressed')).toBe('false');
    expect(app.menuMusicController.shouldPlay()).toBe(false);
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({ menuMusicEnabled: false, menuMusicVolume: 45 })
    );

    // Command palette exposes Main Menu Music toggle and re-enables music
    app.openCommandPalette();
    const paletteBtns = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button'));
    const musicCmdBtn = paletteBtns.find((b) => b.textContent?.includes('Toggle Main Menu Music'));
    expect(musicCmdBtn).toBeDefined();
    musicCmdBtn!.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // Settings -> Launcher tab defaults to the 2-track playlist, with an optional toggle for bonus rock/metal tracks
    app.openAccountModal('launcher');
    assertNoDuplicateIds('settings/launcher-menu-music');
    const modal = document.getElementById('modal-root')!;
    expect(modal.textContent).toContain('Claimed by the Void');
    expect(modal.textContent).toContain('Target Position');
    expect(modal.querySelector('[data-music-track-idx="2"]')).toBeNull();
    expect(modal.querySelector('[data-music-track-idx="3"]')).toBeNull();
    expect(document.getElementById('ln-music-track-badge')!.textContent).toContain('1/2 · Claimed by the Void');

    const extraTracksCb = document.getElementById('ln-music-extra-tracks') as HTMLInputElement;
    expect(extraTracksCb).not.toBeNull();
    expect(extraTracksCb.checked).toBe(false);

    // Toggling bonus tracks updates pills in-place without destroying unsaved Discord App ID input or checkbox node
    const discordAppInput = document.getElementById('ln-discord-app-id') as HTMLInputElement;
    discordAppInput.value = '123456789012345678';

    // Enabling the optional bonus tracks toggle adds Circuits (#3) and Anemo (#4) and persists config
    extraTracksCb.checked = true;
    extraTracksCb.dispatchEvent(new Event('change'));
    assertNoDuplicateIds('settings/launcher-menu-music-extra-on');
    expect(document.getElementById('ln-music-extra-tracks')).toBe(extraTracksCb);
    expect((document.getElementById('ln-discord-app-id') as HTMLInputElement).value).toBe('123456789012345678');
    expect(app.state.engine.menuMusicExtraTracks).toBe(true);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicExtraTracks: true })
    );

    const trackBadge = document.getElementById('ln-music-track-badge')!;
    expect(trackBadge.textContent).toContain('1/4 · Claimed by the Void');
    const track1Btn = modal.querySelector('[data-music-track-idx="0"]') as HTMLButtonElement;
    const track2Btn = modal.querySelector('[data-music-track-idx="1"]') as HTMLButtonElement;
    const track3Btn = modal.querySelector('[data-music-track-idx="2"]') as HTMLButtonElement;
    const track4Btn = modal.querySelector('[data-music-track-idx="3"]') as HTMLButtonElement;
    const nextTrackBtn = document.getElementById('ln-music-next') as HTMLButtonElement;
    expect(track1Btn.getAttribute('aria-pressed')).toBe('true');
    expect(track2Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track3Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track4Btn.getAttribute('aria-pressed')).toBe('false');
    expect(nextTrackBtn).not.toBeNull();

    // Selecting Track #3 switches to Circuits and updates badge, pills (including hover classes), credit & header tooltip
    const trackCredit = document.getElementById('ln-music-track-credit')!;
    const trackLicenseBtn = document.getElementById('ln-music-track-license') as HTMLButtonElement;
    const trackSourceBtn = document.getElementById('ln-music-track-source') as HTMLButtonElement;
    expect(trackCredit.textContent).toContain('vitalezzz');
    expect(trackLicenseBtn.textContent).toBe('CC0 1.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/publicdomain/zero/1.0/');

    track3Btn.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(2);
    expect(app.menuMusicController.getTrack().title).toBe('Circuits');
    expect(trackBadge.textContent).toContain('3/4 · Circuits');
    expect(trackCredit.textContent).toContain('Alexander Nakarada');
    expect(trackLicenseBtn.textContent).toBe('CC BY 4.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/licenses/by/4.0/');
    expect(trackSourceBtn.textContent).toBe('creatorchords.com');
    expect(trackSourceBtn.dataset.url).toBe('https://creatorchords.com/music/circuits/');
    mocks.openExternalUrl.mockClear();
    trackLicenseBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creativecommons.org/licenses/by/4.0/');
    trackSourceBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creatorchords.com/music/circuits/');
    expect(track1Btn.getAttribute('aria-pressed')).toBe('false');
    expect(track3Btn.getAttribute('aria-pressed')).toBe('true');
    expect(track1Btn.classList.contains('hover:border-[#58adff]/60')).toBe(true);
    expect(track1Btn.classList.contains('hover:text-white')).toBe(true);
    expect(track3Btn.classList.contains('hover:border-[#58adff]/60')).toBe(false);
    expect(track3Btn.classList.contains('hover:text-white')).toBe(false);
    expect(musicBtn.title).toContain('Circuits [3/4]');

    // Selecting Track #4 switches to Anemo and updates credit source & license URLs
    track4Btn.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(3);
    expect(app.menuMusicController.getTrack().title).toBe('Anemo');
    expect(trackBadge.textContent).toContain('4/4 · Anemo');
    expect(trackCredit.textContent).toContain('Alexander Nakarada');
    expect(trackLicenseBtn.textContent).toBe('CC BY 4.0');
    expect(trackLicenseBtn.dataset.url).toBe('https://creativecommons.org/licenses/by/4.0/');
    expect(trackSourceBtn.dataset.url).toBe('https://creatorchords.com/music/anemo/');
    trackSourceBtn.click();
    expect(mocks.openExternalUrl).toHaveBeenLastCalledWith('https://creatorchords.com/music/anemo/');
    expect(musicBtn.title).toContain('Anemo [4/4]');

    // Disabling the optional toggle while on Anemo cleanly returns to Track #1 (1/2) and hides extra pills
    extraTracksCb.checked = false;
    extraTracksCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicExtraTracks).toBe(false);
    expect(app.menuMusicController.getTrack().title).toBe('Claimed by the Void');
    expect(document.getElementById('ln-music-track-badge')!.textContent).toContain('1/2 · Claimed by the Void');
    expect(modal.querySelector('[data-music-track-idx="2"]')).toBeNull();
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicExtraTracks: false })
    );

    // External toggle while Settings is open also updates pills, checkbox, and badge in-place
    app.setMenuMusicExtraTracks(true);
    expect(extraTracksCb.checked).toBe(true);
    expect(modal.querySelector('[data-music-track-idx="2"]')).not.toBeNull();
    expect(modal.querySelector('[data-music-track-idx="3"]')).not.toBeNull();
    const trackBadge4 = document.getElementById('ln-music-track-badge')!;
    const trackCredit4 = document.getElementById('ln-music-track-credit')!;
    const track1Btn4 = modal.querySelector('[data-music-track-idx="0"]') as HTMLButtonElement;
    const track2Btn4 = modal.querySelector('[data-music-track-idx="1"]') as HTMLButtonElement;
    const track4Btn4 = modal.querySelector('[data-music-track-idx="3"]') as HTMLButtonElement;
    const nextTrackBtn4 = document.getElementById('ln-music-next') as HTMLButtonElement;

    // Live Settings sync when controller advances automatically via onStateChange while Settings is open
    app.menuMusicController.selectTrack(3, false);
    expect(trackBadge4.textContent).toContain('4/4 · Anemo');
    expect(trackCredit4.textContent).toContain('Alexander Nakarada');
    app.menuMusicController.selectTrack(0, false);
    expect(trackBadge4.textContent).toContain('1/4 · Claimed by the Void');
    expect(trackCredit4.textContent).toContain('vitalezzz');
    expect(track1Btn4.getAttribute('aria-pressed')).toBe('true');
    expect(track4Btn4.getAttribute('aria-pressed')).toBe('false');
    expect(track1Btn4.classList.contains('hover:border-[#58adff]/60')).toBe(false);
    expect(track4Btn4.classList.contains('hover:border-[#58adff]/60')).toBe(true);

    // Clicking Next advances Track #1 -> #2 -> #3 -> #4 and loops back to #1
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(1);
    expect(trackBadge4.textContent).toContain('2/4 · Target Position');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(2);
    expect(trackBadge4.textContent).toContain('3/4 · Circuits');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(3);
    expect(trackBadge4.textContent).toContain('4/4 · Anemo');
    nextTrackBtn4.click();
    expect(app.menuMusicController.getTrackIndex()).toBe(0);
    expect(trackBadge4.textContent).toContain('1/4 · Claimed by the Void');
    expect(musicBtn.title).toContain('Claimed by the Void [1/4]');

    const volSlider = document.getElementById('ln-music-vol') as HTMLInputElement;
    const musicCb = document.getElementById('ln-music-enabled') as HTMLInputElement;
    expect(volSlider).not.toBeNull();
    expect(musicCb).not.toBeNull();
    expect(musicCb.getAttribute('aria-label')).toBe('Main Menu Music');

    // Dragging slider to 0% reflects Off in Settings; clicking Track #2 at 0% restores default 35% & syncs slider/checkbox
    volSlider.value = '0';
    volSlider.dispatchEvent(new Event('input'));
    expect(musicCb.checked).toBe(false);
    expect(app.menuMusicController.shouldPlay()).toBe(false);

    track2Btn4.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(35);
    expect(volSlider.value).toBe('35');
    expect(document.getElementById('ln-music-vol-val')!.textContent).toBe('35%');
    expect(musicCb.checked).toBe(true);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 35, menuMusicExtraTracks: true })
    );

    // Dragging slider back to 0% and checking enable restores default 35%
    volSlider.value = '0';
    volSlider.dispatchEvent(new Event('input'));
    expect(musicCb.checked).toBe(false);
    musicCb.checked = true;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(app.state.engine.menuMusicVolume).toBe(35);
    expect(volSlider.value).toBe('35');

    // Unchecking then selecting Track #2 re-enables music on Target Position and persists config
    musicCb.checked = false;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    track2Btn4.click();
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(musicCb.checked).toBe(true);
    expect(app.menuMusicController.getTrack().title).toBe('Target Position');
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 35, menuMusicExtraTracks: true })
    );

    // Unchecking then dragging slider above 0% immediately enables music & updates header tooltip on input
    musicCb.checked = false;
    musicCb.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicEnabled).toBe(false);
    volSlider.value = '65';
    volSlider.dispatchEvent(new Event('input'));
    expect(app.state.engine.menuMusicEnabled).toBe(true);
    expect(musicCb.checked).toBe(true);
    expect(musicBtn.title).toContain('(65%)');

    volSlider.dispatchEvent(new Event('change'));
    expect(app.state.engine.menuMusicVolume).toBe(65);
    expect(mocks.saveConfig).toHaveBeenLastCalledWith(
      expect.objectContaining({ menuMusicEnabled: true, menuMusicVolume: 65 })
    );
    app.closeModal();

    // Command Palette exposes Next Main Menu Music Track and advances Track #2 -> #3 (Circuits) -> #4 (Anemo) -> #1
    app.openCommandPalette();
    const nextCmdBtn = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn).toBeDefined();
    expect(nextCmdBtn!.textContent).toContain('Circuits');
    nextCmdBtn!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Circuits');
    expect(musicBtn.title).toContain('Circuits [3/4]');

    app.openCommandPalette();
    const nextCmdBtn2 = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn2!.textContent).toContain('Anemo');
    nextCmdBtn2!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Anemo');
    expect(musicBtn.title).toContain('Anemo [4/4]');

    app.openCommandPalette();
    const nextCmdBtn3 = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Next Main Menu Music Track')
    );
    expect(nextCmdBtn3!.textContent).toContain('Claimed by the Void');
    nextCmdBtn3!.click();
    expect(app.menuMusicController.getTrack().title).toBe('Claimed by the Void');
    expect(musicBtn.title).toContain('Claimed by the Void [1/4]');

    // Auto-pauses when VERA20k is running and resumes on exit
    app.state.engine.running = {
      pid: 4242,
      mode: 'skirmish',
      label: 'Skirmish',
      runDir: '/tmp/run',
      startedEpochMs: Date.now(),
    };
    app.syncMenuMusicState();
    expect(app.menuMusicController.isPausedBy('engine-running')).toBe(true);
    expect(app.menuMusicController.shouldPlay()).toBe(false);

    app.handleEngineExit({
      pid: 4242,
      mode: 'skirmish',
      label: 'Skirmish',
      exitCode: 0,
      result: 'quit',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 30,
      frames: 450,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    expect(app.menuMusicController.isPausedBy('engine-running')).toBe(false);
    expect(app.menuMusicController.shouldPlay()).toBe(true);

    // Boot hydration with menuMusicExtraTracks: true directly restores the 4-track playlist
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Commander',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
      menuMusicEnabled: true,
      menuMusicVolume: 40,
      menuMusicExtraTracks: true,
    });
    await app.boot();
    expect(app.state.engine.menuMusicExtraTracks).toBe(true);
    expect(app.menuMusicController.getTracks()).toHaveLength(4);
    expect(musicBtn.title).toContain('[1/4]');
    app.openAccountModal('launcher');
    expect((document.getElementById('ln-music-extra-tracks') as HTMLInputElement).checked).toBe(true);
    expect(document.querySelectorAll('#ln-music-track-pills [data-music-track-idx]').length).toBe(4);
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('shows glowing Drag-and-Drop File Overlay on native & HTML5 drags and routes dropped maps/replays', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;

    let capturedDragCb: ((ev: { type: string; paths?: string[] }) => void) | null = null;
    mocks.onNativeDragDropEvent.mockImplementationOnce(async (cb: (ev: { type: string; paths?: string[] }) => void) => {
      capturedDragCb = cb;
      return () => {};
    });

    await app.boot();
    await flushAsync();
    expect(capturedDragCb).not.toBeNull();

    const overlay = document.getElementById('file-drop-overlay')!;
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 1. Native enter with .map / .yrm -> shows Orbital Drop overlay in maps tone
    capturedDragCb!({ type: 'enter', paths: ['/Downloads/Heck_Frozen.map', '/Downloads/Bay.yrm'] });
    expect(overlay.classList.contains('hidden')).toBe(false);
    expect(overlay.dataset.dropTone).toBe('maps');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Import 2 Maps');
    expect(document.getElementById('file-drop-detail')!.textContent).toContain('Heck_Frozen.map');
    expect(overlay.querySelector('[data-drop-chip="maps"]')?.classList.contains('is-active')).toBe(true);
    expect(overlay.querySelector('[data-drop-chip="replay"]')?.classList.contains('is-active')).toBe(false);

    // Language switch while visible updates overlay copy dynamically
    app.setUiLang('de');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Karten');
    app.setUiLang('en');

    // 2. Native enter with .json.gz replay -> switches to replay observer tone
    capturedDragCb!({ type: 'enter', paths: ['/Downloads/tournament_final.json.gz'] });
    expect(overlay.dataset.dropTone).toBe('replay');
    expect(document.getElementById('file-drop-title')!.textContent).toContain('Drop Replay to Watch');
    expect(overlay.querySelector('[data-drop-chip="replay"]')?.classList.contains('is-active')).toBe(true);

    // 3. Native leave hides overlay
    capturedDragCb!({ type: 'leave' });
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 4. Native drop of a .json.gz replay launches Observer replay
    mocks.launchReplay.mockResolvedValueOnce({
      pid: 4242,
      runDir: '/tmp/replay',
      spawnIniPath: '',
      commandPreview: 'vera20k --replay',
      usedBundleDir: false,
    });
    capturedDragCb!({ type: 'drop', paths: ['/Downloads/tournament_final.json.gz'] });
    await flushAsync();
    expect(overlay.classList.contains('hidden')).toBe(true);
    expect(mocks.launchReplay).toHaveBeenCalledWith(
      '/usr/local/bin/vera20k',
      '/Games/RA2',
      '/Downloads/tournament_final.json.gz'
    );

    // 5. Native drop of mixed .map + .json.gz imports maps AND launches replay
    mocks.importMapFiles.mockResolvedValueOnce([
      {
        name: 'Heck Frozen',
        filename: 'Heck_Frozen.map',
        path: '/VERA/Maps/Heck_Frozen.map',
        maxPlayers: 4,
        theater: 'SNOW',
        sizeBytes: 180_000,
        modifiedEpochMs: 1_700_000_000_000,
        source: 'vera-maps',
      },
    ]);
    mocks.launchReplay.mockResolvedValueOnce({
      pid: 4343,
      runDir: '/tmp/replay2',
      spawnIniPath: '',
      commandPreview: 'vera20k --replay',
      usedBundleDir: false,
    });
    capturedDragCb!({ type: 'drop', paths: ['/Downloads/Heck_Frozen.map', '/Downloads/match2.json'] });
    await flushAsync();
    expect(mocks.importMapFiles).toHaveBeenCalledWith('/usr/local/bin/vera20k', ['/Downloads/Heck_Frozen.map']);
    expect(mocks.launchReplay).toHaveBeenCalledWith('/usr/local/bin/vera20k', '/Games/RA2', '/Downloads/match2.json');

    // 6. HTML5 non-file drag (e.g. text/seat) is ignored; HTML5 external file drag shows overlay; Escape dismisses
    const textDrag = new Event('dragenter', { cancelable: true }) as Event & { dataTransfer?: unknown };
    Object.defineProperty(textDrag, 'dataTransfer', { value: { types: ['text/plain'], files: [] } });
    window.dispatchEvent(textDrag);
    expect(overlay.classList.contains('hidden')).toBe(true);

    const fileDrag = new Event('dragenter', { cancelable: true }) as Event & { dataTransfer?: unknown };
    Object.defineProperty(fileDrag, 'dataTransfer', { value: { types: ['Files'], files: [] } });
    window.dispatchEvent(fileDrag);
    expect(overlay.classList.contains('hidden')).toBe(false);
    expect(document.getElementById('file-drop-title')!.textContent).toBe(
      'Drop maps to import · Drop replay to watch'
    );

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(overlay.classList.contains('hidden')).toBe(true);
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('supports Map Sort, Recently Played strip in Skirmish & Room pickers, and 1-click Host Room flows', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;

    const localMaps: LocalMapEntry[] = [
      {
        name: 'Zebra Canyon',
        filename: 'zebra.map',
        path: '/maps/zebra.map',
        maxPlayers: 2,
        theater: 'DESERT',
        sizeBytes: 900_000,
        modifiedEpochMs: 1_700_000_000_001,
        source: 'vera-maps',
      },
      {
        name: 'Arctic Basin',
        filename: 'arctic.map',
        path: '/maps/arctic.map',
        maxPlayers: 8,
        theater: 'SNOW',
        sizeBytes: 150_000,
        modifiedEpochMs: 1_700_000_000_002,
        source: 'vera-maps',
      },
      {
        name: 'Bay of Pigs',
        filename: 'bay.map',
        path: '/maps/bay.map',
        maxPlayers: 4,
        theater: 'TEMPERATE',
        sizeBytes: 420_000,
        modifiedEpochMs: 1_700_000_000_003,
        source: 'vera-maps',
      },
    ];
    mocks.listLocalMaps.mockResolvedValue({ maps: localMaps, dirsScanned: ['/maps'] });
    mocks.loadConfig.mockResolvedValueOnce({
      veraBin: '/usr/local/bin/vera20k',
      ra2Dir: '/Games/RA2',
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      hideOnLaunch: false,
      recentMaps: ['/maps/bay.map', '/maps/zebra.map'],
    });

    await app.boot();
    await flushAsync();
    expect(app.state.recentMaps).toEqual(['/maps/bay.map', '/maps/zebra.map']);

    // 1. Collection -> Local Maps: Sort dropdown reorders cards (Name / Players / Size / Recently Played)
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const getLocalCardPaths = () =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-map-card-path]')).map((el) => el.dataset.mapCardPath);

    expect(getLocalCardPaths()).toEqual(['/maps/arctic.map', '/maps/bay.map', '/maps/zebra.map']);

    const localSortSel = document.getElementById('ml-local-sort') as HTMLSelectElement;
    localSortSel.value = 'size';
    localSortSel.dispatchEvent(new Event('change'));
    expect(getLocalCardPaths()).toEqual(['/maps/zebra.map', '/maps/bay.map', '/maps/arctic.map']);

    const localSortSel2 = document.getElementById('ml-local-sort') as HTMLSelectElement;
    localSortSel2.value = 'recent';
    localSortSel2.dispatchEvent(new Event('change'));
    expect(getLocalCardPaths()).toEqual(['/maps/bay.map', '/maps/zebra.map', '/maps/arctic.map']);

    // 2. Skirmish Map Picker: Recently Played strip & Sort dropdown
    app.openSkirmishMapPickerModal();
    const skRecentStrip = document.getElementById('skmp-recent-strip')!;
    expect(skRecentStrip.classList.contains('hidden')).toBe(false);
    const skRecentBtns = Array.from(skRecentStrip.querySelectorAll<HTMLButtonElement>('[data-skmp-recent-map]'));
    expect(skRecentBtns.map((b) => b.dataset.skmpRecentMap)).toEqual(['/maps/bay.map', '/maps/zebra.map']);

    const skSortSel = document.getElementById('skmp-sort') as HTMLSelectElement;
    skSortSel.value = 'size';
    skSortSel.dispatchEvent(new Event('change'));
    const skListPaths = Array.from(document.querySelectorAll<HTMLElement>('[data-sk-hover-map]')).map(
      (el) => el.dataset.skHoverMap
    );
    expect(skListPaths).toEqual(['/maps/zebra.map', '/maps/bay.map', '/maps/arctic.map']);

    // Click recent pill -> selects map and closes picker
    skRecentBtns[1].click();
    expect(app.state.skirmish.mapPath).toBe('/maps/zebra.map');
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(true);

    // Launching Skirmish updates recentMaps ordering (zebra becomes #1) and persists config
    mocks.launchSkirmish.mockResolvedValueOnce({
      pid: 5151,
      runDir: '/tmp/sk',
      spawnIniPath: '/tmp/sk/spawn.ini',
      commandPreview: 'vera20k -SPAWN',
      usedBundleDir: false,
    });
    app.setTopSection('skirmish', 'skirmish');
    document.getElementById('skirmish-spawn-btn')!.click();
    await flushAsync();
    expect(app.state.recentMaps[0]).toBe('/maps/zebra.map');
    expect(mocks.saveConfig).toHaveBeenCalledWith(
      expect.objectContaining({
        recentMaps: ['/maps/zebra.map', '/maps/bay.map'],
      })
    );

    // 3. Room Map Picker: Recently Played strip & Sort dropdown
    app.openMapPickerModal();
    const mpRecentStrip = document.getElementById('mp-recent-strip')!;
    expect(mpRecentStrip.classList.contains('hidden')).toBe(false);
    const mpRecentBtns = Array.from(mpRecentStrip.querySelectorAll<HTMLButtonElement>('[data-mp-recent-map]'));
    expect(mpRecentBtns.map((b) => b.dataset.mpRecentMap)).toEqual(['/maps/zebra.map', '/maps/bay.map']);

    const mpSortSel = document.getElementById('mp-sort') as HTMLSelectElement;
    mpSortSel.value = 'players';
    mpSortSel.dispatchEvent(new Event('change'));
    const mpListPaths = Array.from(document.querySelectorAll<HTMLElement>('[data-pick-local-map]')).map(
      (el) => el.dataset.pickLocalMap
    );
    expect(mpListPaths).toEqual(['/maps/arctic.map', '/maps/bay.map', '/maps/zebra.map']);

    mpRecentBtns[1].click();
    expect(app.state.online.room.localMapPath).toBe('/maps/bay.map');

    // 4. 1-click Host Room while signed out -> stashes pendingHostMap, opens Sign-In, resumes into Create Room after sign-in!
    app.state.online.connected = false;
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const hostLocalBtn = document.querySelector<HTMLButtonElement>('[data-host-local-map="/maps/arctic.map"]')!;
    expect(hostLocalBtn).not.toBeNull();
    hostLocalBtn.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');
    expect(document.getElementById('auth-signin-form')).not.toBeNull();

    // Switching auth tabs preserves pendingHostMap; closing auth modal clears it
    document.querySelector<HTMLButtonElement>('[data-auth-tab="register"]')!.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');
    app.closeModal();
    expect(app.state.pendingHostMap).toBeNull();

    // Re-click Host from Local Lightbox -> sign in as guest -> Create Room opens automatically with preselected map!
    app.openLocalMapLightbox(localMaps[1], '/maps/arctic.map', null);
    document.getElementById('local-lb-host')!.click();
    expect(app.state.pendingHostMap?.path).toBe('/maps/arctic.map');

    mocks.signInLobby.mockResolvedValueOnce({
      connected: true,
      streamMode: 'ws',
      playerId: 'p1',
      nickname: 'Halvor',
      isGuest: true,
      lobbyUrl: 'https://lobby.vera20k.org',
      features: [],
      motd: '',
    });
    document.getElementById('auth-guest-btn')!.click();
    await flushAsync();
    await new Promise((r) => setTimeout(r, 15));

    const banner = document.getElementById('cr-map-banner');
    expect(banner).not.toBeNull();
    expect(banner!.textContent).toContain('Arctic Basin');

    // Submit Create Room -> binds localMapPath and calls createLobbyRoom
    mocks.createLobbyRoom.mockResolvedValueOnce({ events: [] });
    (document.getElementById('cr-form') as HTMLFormElement).dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/arctic.map');
    expect(mocks.createLobbyRoom).toHaveBeenCalled();

    // 5. Online Map Library: Sort & 1-click Download & Host from Online card & Lightbox
    const onlineMaps = [
      {
        sha256: '1'.repeat(64),
        name: 'Zephyr Ridge',
        fileName: 'zephyr.map',
        players: 2,
        byteLength: 850_000,
        categories: ['standard'],
        installed: false,
      },
      {
        sha256: '2'.repeat(64),
        name: 'Bay of Pigs',
        fileName: 'bay.map',
        players: 4,
        byteLength: 420_000,
        categories: ['standard'],
        installed: true,
        installedPath: '/maps/bay.map',
      },
      {
        sha256: '3'.repeat(64),
        name: 'Mega Polar',
        fileName: 'mega_polar.map',
        players: 8,
        byteLength: 190_000,
        categories: ['standard'],
        installed: false,
      },
    ];
    app.state.online.catalog = { revision: 1, total: 3, maps: onlineMaps };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');

    const getOnlineShas = () =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-online-card-sha]')).map((el) => el.dataset.onlineCardSha);
    expect(getOnlineShas()).toEqual(['2'.repeat(64), '3'.repeat(64), '1'.repeat(64)]);

    const onlineSortSel = document.getElementById('ml-online-sort') as HTMLSelectElement;
    onlineSortSel.value = 'players';
    onlineSortSel.dispatchEvent(new Event('change'));
    expect(getOnlineShas()).toEqual(['3'.repeat(64), '2'.repeat(64), '1'.repeat(64)]);

    const onlineSortSel2 = document.getElementById('ml-online-sort') as HTMLSelectElement;
    onlineSortSel2.value = 'recent';
    onlineSortSel2.dispatchEvent(new Event('change'));
    expect(getOnlineShas()[0]).toBe('2'.repeat(64));

    // Uninstalled online map card Host button -> downloads then opens Create Room pre-bound!
    mocks.downloadOnlineMap.mockResolvedValueOnce('/maps/mega_polar.map');
    const hostOnlineBtn = document.querySelector<HTMLButtonElement>(`[data-host-online-sha="${'3'.repeat(64)}"]`)!;
    expect(hostOnlineBtn).not.toBeNull();
    hostOnlineBtn.click();
    await flushAsync();
    await flushAsync();
    expect(mocks.downloadOnlineMap).toHaveBeenCalledWith(
      'https://lobby.vera20k.org',
      '/usr/local/bin/vera20k',
      '3'.repeat(64),
      'mega_polar.map'
    );
    const onlineHostBanner = document.getElementById('cr-map-banner');
    expect(onlineHostBanner).not.toBeNull();
    expect(onlineHostBanner!.textContent).toContain('Mega Polar');

    // Clear preselected map button removes banner
    document.getElementById('cr-clear-map')!.click();
    expect(document.getElementById('cr-map-banner')).toBeNull();
    app.closeModal();

    // Online Map Lightbox also renders Host Room button for installed map
    app.openOnlineMapLightbox(onlineMaps[1]);
    expect(document.getElementById('online-lb-host')).not.toBeNull();
    document.getElementById('online-lb-host')!.click();
    expect(document.getElementById('cr-map-banner')!.textContent).toContain('Bay of Pigs');
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('enforces critic invariants: in-room Host guard, Create Room rollback, drag-overlay safety, pendingDeepLink isolation, card Download & Host navigation guard, and running-engine replay guard', async () => {
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.engine.ra2Valid = true;
    app.state.online.connected = true;

    // 1. Hosting while already in an active live room refuses cleanly without mutating room state
    app.state.online.room.inRoom = true;
    app.state.online.room.channelId = 'chan-active';
    app.state.online.room.localMapPath = '/maps/existing.map';
    app.state.activeRoom.mapId = 'heck';
    app.hostRoomWithMap({ path: '/maps/other.map', name: 'Other Map', maxPlayers: 4 });
    expect(app.state.online.room.localMapPath).toBe('/maps/existing.map');
    expect(document.getElementById('cr-form')).toBeNull();

    // 2. createLobbyRoom error rolls back ALL mutated online/active room fields atomically
    app.state.online.room.inRoom = false;
    app.state.online.room.channelId = 'chan-prev';
    app.state.online.room.localMapPath = '/maps/prev.map';
    app.state.activeRoom.modeId = 1;
    app.state.activeRoom.mode = 'Battle';
    app.state.activeRoom.mapId = 'heck';
    app.openCreateRoomModal({ preselectedMap: { path: '/maps/new.map', name: 'Arctic Circle', maxPlayers: 8 } });
    (document.getElementById('cr-mode') as HTMLSelectElement).value = '2';
    mocks.createLobbyRoom.mockRejectedValueOnce(new Error('Room creation rejected'));
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/prev.map');
    expect(app.state.activeRoom.modeId).toBe(1);
    expect(app.state.activeRoom.mode).toBe('Battle');
    expect(app.state.activeRoom.mapId).toBe('heck');

    // 3. Stale pendingDeepLink does NOT hijack Host Room sign-in continuation; auth close clears both
    app.state.online.connected = false;
    app.state.pendingDeepLink = { kind: 'join', roomName: 'OldRoom', password: null, raw: 'vera20k://join/OldRoom' };
    app.hostRoomWithMap({ path: '/maps/target.map', name: 'Target Arena', maxPlayers: 4 });
    expect(app.state.pendingDeepLink).toBeNull();
    expect(app.state.pendingHostMap?.path).toBe('/maps/target.map');
    app.closeModal();
    expect(app.state.pendingHostMap).toBeNull();
    expect(app.state.pendingDeepLink).toBeNull();

    // 4. Card-initiated Download & Host does NOT hijack user if they switched views mid-download
    app.state.online.connected = true;
    let resolveDownload!: (p: string) => void;
    mocks.downloadOnlineMap.mockImplementationOnce(
      () => new Promise<string>((resolve) => {
        resolveDownload = resolve;
      })
    );
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [
        {
          sha256: '9'.repeat(64),
          name: 'Slow Download Map',
          fileName: 'slow.map',
          players: 4,
          byteLength: 500_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    document.querySelector<HTMLButtonElement>(`[data-host-online-sha="${'9'.repeat(64)}"]`)!.click();
    // User navigates away to Skirmish while download is still running
    app.setTopSection('skirmish', 'skirmish');
    resolveDownload('/maps/slow.map');
    await flushAsync();
    await flushAsync();
    expect(document.getElementById('cr-form')).toBeNull();

    // 5. Drag overlay safety: Escape -> dragover stays hidden; renderAll during HTML5 drag + dragleave hides cleanly;
    //    HTML5 stray events during active native drag never clobber native paths or hide overlay
    const overlay = document.getElementById('file-drop-overlay')!;
    const makeDragEvt = (type: string, types: string[] = ['Files']) => {
      const ev = new Event(type, { cancelable: true }) as Event & { dataTransfer?: unknown };
      Object.defineProperty(ev, 'dataTransfer', { value: { types, files: [] } });
      return ev;
    };
    window.dispatchEvent(makeDragEvt('dragenter'));
    expect(overlay.classList.contains('hidden')).toBe(false);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(overlay.classList.contains('hidden')).toBe(true);
    window.dispatchEvent(makeDragEvt('dragover'));
    expect(overlay.classList.contains('hidden')).toBe(true);

    // renderAll during HTML5 drag clamps nested depth so single dragleave dismisses overlay
    window.dispatchEvent(makeDragEvt('dragenter'));
    window.dispatchEvent(makeDragEvt('dragenter'));
    app.renderAll();
    window.dispatchEvent(makeDragEvt('dragleave'));
    expect(overlay.classList.contains('hidden')).toBe(true);

    // Active Tauri native drag is immune to stray HTML5 dragenter/dragleave
    app.handleNativeDragDropEvent({ type: 'enter', paths: ['/replays/final.json.gz'] });
    expect(overlay.dataset.dropTone).toBe('replay');
    window.dispatchEvent(makeDragEvt('dragenter'));
    expect(overlay.dataset.dropTone).toBe('replay');
    expect(document.getElementById('file-drop-detail')!.textContent).toBe('final.json.gz');
    window.dispatchEvent(makeDragEvt('dragleave'));
    expect(overlay.classList.contains('hidden')).toBe(false);
    app.handleNativeDragDropEvent({ type: 'leave' });
    expect(overlay.classList.contains('hidden')).toBe(true);

    // 6. Dropping a replay while engine is already running or when launchReplay rejects preserves lastLaunchMeta
    const campaignMeta = {
      mode: 'campaign' as const,
      scenario: 'ALL01UMD.MAP',
      campaignId: 'ALL1',
      mapName: 'Time Shift',
      modFolder: null,
      startedEpochMs: Date.now(),
    };
    app.state.engine.lastLaunchMeta = campaignMeta;
    app.state.engine.running = {
      pid: 9999,
      mode: 'campaign',
      label: 'Time Shift',
      runDir: '/tmp/campaign',
      startedEpochMs: Date.now(),
    };
    mocks.launchReplay.mockClear();
    await app.handleNativeFileDrop(['/Downloads/not_now.json.gz']);
    expect(mocks.launchReplay).not.toHaveBeenCalled();
    expect(app.state.engine.lastLaunchMeta).toEqual(campaignMeta);

    app.state.engine.running = null;
    mocks.launchReplay.mockRejectedValueOnce(new Error('Invalid replay JSON'));
    await app.handleNativeFileDrop(['/Downloads/settings.json']);
    expect(app.state.engine.lastLaunchMeta).toEqual(campaignMeta);

    // 7. Demo-mode (non-Tauri) 1-click Host Room enters room bound to chosen map
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.online.connected = false;
    app.state.online.room.inRoom = false;
    app.hostRoomWithMap({ path: '/maps/bay.map', name: 'Bay of Pigs', maxPlayers: 4, theater: 'TEMPERATE' });
    expect(document.getElementById('cr-map-banner')!.textContent).toContain('Bay of Pigs');
    document.getElementById('cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
    expect(app.state.online.room.localMapPath).toBe('/maps/bay.map');
    expect(app.state.subTab).toBe('room');
  });

  it('keeps top navigation, segmented tabs, and filter toggle button metrics stable on click', async () => {
    // 1. Button variants (.btn-amber, .btn-cobalt, .btn-steel) share identical letter-spacing in styles.css
    const cssText = fs.readFileSync(path.join(repoRoot, 'src/styles.css'), 'utf8');
    const extractLetterSpacing = (selector: string): string | null => {
      const m = cssText.match(new RegExp(`\\${selector}\\s*\\{[^}]*letter-spacing:\\s*([^;]+);`));
      return m ? m[1].trim() : null;
    };
    const amberLs = extractLetterSpacing('.btn-amber');
    const cobaltLs = extractLetterSpacing('.btn-cobalt');
    const steelLs = extractLetterSpacing('.btn-steel');
    expect(amberLs).toBeTruthy();
    expect(cobaltLs).toBe(amberLs);
    expect(steelLs).toBe(amberLs);

    // 2. Primary nav MULTIPLAYER tab stays shrink-0 with no live-dot shifting its width
    app.state.activeRoom.joined = true;
    app.setTopSection('campaign', 'campaign');
    const mpTabInactive = document.querySelector<HTMLButtonElement>('#primary-nav [data-top="multiplayer"]')!;
    expect(mpTabInactive.querySelector('[data-top-live-dot], .live-dot')).toBeNull();
    expect(mpTabInactive.classList.contains('shrink-0')).toBe(true);

    // 3. Online Maps category, player, and Hide Installed buttons preserve font-semibold and label on toggle
    app.state.online.catalog = {
      revision: 1,
      total: 2,
      maps: [
        {
          sha256: '1'.repeat(64),
          name: 'Alpha Map',
          fileName: 'alpha.map',
          players: 2,
          byteLength: 100_000,
          categories: ['standard'],
          installed: true,
        },
        {
          sha256: '2'.repeat(64),
          name: 'Beta Map',
          fileName: 'beta.map',
          players: 4,
          byteLength: 120_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');

    const hideBtnBefore = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    const hideLabelBefore = hideBtnBefore.textContent;
    expect(hideBtnBefore.classList.contains('font-semibold')).toBe(true);
    expect(hideBtnBefore.getAttribute('aria-pressed')).toBe('false');
    hideBtnBefore.click();
    const hideBtnAfter = document.getElementById('ml-online-hide-installed') as HTMLButtonElement;
    expect(hideBtnAfter.textContent).toBe(hideLabelBefore);
    expect(hideBtnAfter.classList.contains('font-semibold')).toBe(true);
    expect(hideBtnAfter.getAttribute('aria-pressed')).toBe('true');

    document.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat], [data-ml-online-players]').forEach((btn) => {
      expect(btn.classList.contains('font-semibold')).toBe(true);
    });

    // 4. Local Maps favorites toggle keeps constant font-semibold
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.mapLibView = 'local';
    app.renderAll();
    const favBefore = document.getElementById('ml-fav-toggle') as HTMLButtonElement;
    expect(favBefore.classList.contains('font-semibold')).toBe(true);
    expect(favBefore.classList.contains('font-bold')).toBe(false);
    favBefore.click();
    const favAfter = document.getElementById('ml-fav-toggle') as HTMLButtonElement;
    expect(favAfter.classList.contains('font-semibold')).toBe(true);
    expect(favAfter.classList.contains('font-bold')).toBe(false);

    // 5. Replays Playable Only toggle keeps stable label & constant font-semibold on click
    app.state.localReplays = [
      {
        filename: 'match1.json.gz',
        path: '/replays/match1.json.gz',
        sizeBytes: 12_000,
        modifiedEpochMs: 1_700_000_000_000,
        playable: true,
        mapName: 'Heck Frozen',
        tickHz: 60,
        version: 4,
        ticksHint: 3600,
        compressed: true,
      },
      {
        filename: 'diag_dump.json.gz',
        path: '/replays/diag_dump.json.gz',
        sizeBytes: 4_000,
        modifiedEpochMs: 1_700_000_000_001,
        playable: false,
        mapName: '',
        tickHz: 0,
        version: 0,
        ticksHint: null,
        compressed: true,
      },
    ];
    app.setTopSection('replays', 'replays');
    const rpBefore = document.getElementById('rp-playable-toggle') as HTMLButtonElement;
    const rpLabelBefore = rpBefore.textContent;
    expect(rpBefore.classList.contains('font-semibold')).toBe(true);
    rpBefore.click();
    const rpAfter = document.getElementById('rp-playable-toggle') as HTMLButtonElement;
    expect(rpAfter.textContent).toBe(rpLabelBefore);
    expect(rpAfter.classList.contains('font-semibold')).toBe(true);

    // 6. Critic invariants: lang button is a fixed rem-scaled 3:2 full-bleed flag tile, top-auth/rerun-probe/batch-hd/prof-refresh use stable-label-btn,
    //    and Chat unread dot & RMG Advanced dot use absolute positioning
    const langBtnStable = document.getElementById('lang-toggle-btn') as HTMLButtonElement;
    expect(langBtnStable.classList.contains('lang-flag-btn')).toBe(true);
    expect(langBtnStable.classList.contains('w-[3.375rem]')).toBe(true);
    expect(langBtnStable.classList.contains('xl:w-[3.75rem]')).toBe(true);
    expect(langBtnStable.classList.contains('overflow-hidden')).toBe(true);
    expect(langBtnStable.getAttribute('aria-label')).toContain('EN');
    expect(langBtnStable.title).toContain('EN');
    expect(langBtnStable.querySelector('.lang-flag-gloss')).not.toBeNull();
    const langCoverSvg = langBtnStable.querySelector<SVGSVGElement>('[data-flag-icon="us"]')!;
    expect(langCoverSvg).not.toBeNull();
    expect(langCoverSvg.getAttribute('preserveAspectRatio')).toBe('xMidYMid slice');
    const langLabel = langBtnStable.querySelector<HTMLElement>('[data-lang-label]')!;
    expect(langLabel).not.toBeNull();
    expect(langLabel.classList.contains('sr-only')).toBe(true);

    // 7. Map preview anti-flicker invariants:
    //    (a) setHtmlPreservingImages recycles already-decoded <img> DOM nodes across innerHTML updates and strips map-fade
    const box = document.createElement('div');
    box.innerHTML = '<div><img src="data:image/png;base64,AAA" alt="Old" class="map-fade foo" /></div>';
    const origImg = box.querySelector('img')!;
    Object.defineProperty(origImg, 'complete', { value: true, configurable: true });
    Object.defineProperty(origImg, 'naturalWidth', { value: 800, configurable: true });
    app.setHtmlPreservingImages(
      box,
      '<section><img src="data:image/png;base64,AAA" alt="Updated" data-extra="1" class="map-fade bar" /></section>'
    );
    const recycledImg = box.querySelector('img')!;
    expect(recycledImg).toBe(origImg);
    expect(recycledImg.getAttribute('alt')).toBe('Updated');
    expect(recycledImg.getAttribute('data-extra')).toBe('1');
    expect(recycledImg.classList.contains('bar')).toBe(true);
    expect(recycledImg.classList.contains('map-fade')).toBe(false);

    //    (b) Open Lobbies & Quick Match only apply .map-fade when preview src changes, never on repeat background renders
    mocks.isTauriRuntime.mockReturnValue(false);
    app.resetPreviewStabilityState();
    app.setTopSection('multiplayer', 'lobbies');
    const lobbyInspectorImg1 = document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!;
    expect(lobbyInspectorImg1.classList.contains('map-fade')).toBe(true);
    app.renderAll();
    const lobbyInspectorImg2 = document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!;
    expect(lobbyInspectorImg2.classList.contains('map-fade')).toBe(false);

    app.setTopSection('multiplayer', 'quickmatch');
    const qmImg1 = document.querySelector<HTMLImageElement>('#qm-pool-preview-btn img')!;
    expect(qmImg1.classList.contains('map-fade')).toBe(true);
    Object.defineProperty(qmImg1, 'complete', { value: true, configurable: true });
    Object.defineProperty(qmImg1, 'naturalWidth', { value: 640, configurable: true });
    app.renderAll();
    const qmImg2 = document.querySelector<HTMLImageElement>('#qm-pool-preview-btn img')!;
    expect(qmImg2).toBe(qmImg1);
    expect(qmImg2.classList.contains('map-fade')).toBe(false);

    //    (c) Online Map Library remembers loaded preview URLs so re-renders stay opacity-100 with hidden skeleton
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.catalog = {
      revision: 1,
      total: 1,
      maps: [
        {
          sha256: 'a'.repeat(64),
          name: 'Flicker Test Arena',
          fileName: 'flicker.map',
          players: 2,
          byteLength: 120_000,
          categories: ['standard'],
          installed: false,
        },
      ],
    };
    app.state.mapLibView = 'online';
    app.setTopSection('library', 'maps');
    const onlineImg1 = document.querySelector<HTMLImageElement>('[data-online-preview-img]')!;
    expect(onlineImg1.classList.contains('opacity-0')).toBe(true);
    onlineImg1.dispatchEvent(new Event('load'));
    expect(onlineImg1.classList.contains('opacity-100')).toBe(true);
    // Re-render stage (e.g. background snapshot or filter toggle): stays opacity-100 with skeleton hidden immediately
    app.renderAll();
    const onlineImg2 = document.querySelector<HTMLImageElement>('[data-online-preview-img]')!;
    const onlineSkel2 = document.querySelector<HTMLElement>('[data-online-preview-skeleton]')!;
    expect(onlineImg2.classList.contains('opacity-100')).toBe(true);
    expect(onlineImg2.classList.contains('opacity-0')).toBe(false);
    expect(onlineSkel2.classList.contains('hidden')).toBe(true);

    //    (d) HD preview completion while an HD-listening modal is open defers stage re-render until closeModal()
    const deferredSkMap: LocalMapEntry = {
      path: '/maps/deferred_hd_duel.map',
      filename: 'deferred_hd_duel.map',
      name: 'Deferred HD Duel',
      maxPlayers: 2,
      theater: 'Snow',
      sizeBytes: 98_000,
      source: 'vera-maps',
      modifiedEpochMs: 1_700_000_000_000,
    };
    let resolveDeferredHd: ((val: HdMapPreview) => void) | null = null;
    app.resetPreviewStabilityState();
    mocks.renderMapPreview.mockReset();
    mocks.renderMapPreview.mockImplementation(
      (_bin?: string, _ra2?: string, mapPath?: string) =>
        mapPath === deferredSkMap.path
          ? new Promise<HdMapPreview>((resolve) => {
              resolveDeferredHd = resolve;
            })
          : Promise.resolve(null as unknown as HdMapPreview)
    );
    app.state.online.room.inRoom = false;
    app.state.online.room.localMapPath = null;
    app.state.engine.veraBin = '/bin/vera20k';
    app.state.engine.ra2Dir = '/ra2';
    app.state.localMaps = [deferredSkMap];
    app.state.hdPreviews = {};
    app.state.hdPreviewFailed.clear();
    app.state.hdPreviewLoading.clear();
    app.state.skirmish.mapPath = deferredSkMap.path;
    app.setTopSection('skirmish', 'skirmish');
    expect(mocks.renderMapPreview.mock.calls.map((c) => c[2])).toContain(deferredSkMap.path);
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')).toBeNull();

    app.openSkirmishMapPickerModal();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    resolveDeferredHd!({
      sha256: 'c'.repeat(64),
      dataUrl: 'data:image/png;base64,DEFERRED_HD',
      thumbDataUrl: 'data:image/png;base64,DEFERRED_THUMB',
      markers: [{ n: 1, x: 25, y: 75 }],
      cached: false,
    });
    await flushAsync();
    // Stage was suppressed while modal remained open, then refreshes cleanly on closeModal()
    expect(document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')).toBeNull();
    app.closeModal();
    expect(
      document.querySelector<HTMLImageElement>('#main-stage .map-art-frame img')!.getAttribute('src')
    ).toBe('data:image/png;base64,DEFERRED_HD');
    mocks.renderMapPreview.mockImplementation(async () => null);

    app.state.online.connected = false;
    app.renderAll();
    const topAuth = document.getElementById('top-auth-btn') as HTMLButtonElement;
    expect(topAuth.classList.contains('stable-label-btn')).toBe(true);
    expect(topAuth.dataset.sizeLabel).toBe('Connecting…');
    expect(topAuth.textContent).toBe('Sign In');

    app.setTopSection('library', 'mods');
    const probeBtn = document.getElementById('rerun-probe-btn') as HTMLButtonElement;
    expect(probeBtn.classList.contains('stable-label-btn')).toBe(true);
    expect(probeBtn.dataset.sizeLabel).toBe('Re-run Probe');

    app.state.chatUnread.lobby = true;
    app.renderAll();
    const chatUnreadDot = document.querySelector<HTMLElement>('#ctab-lobby [data-chat-unread-dot]');
    expect(chatUnreadDot).not.toBeNull();
    expect(chatUnreadDot!.classList.contains('absolute')).toBe(true);

    app.openRandomMapModal();
    document.getElementById('rm-tab-adv')!.click();
    const useAdvChk = document.getElementById('rm-use-adv') as HTMLInputElement | null;
    if (useAdvChk) {
      useAdvChk.checked = true;
      useAdvChk.dispatchEvent(new Event('change'));
      const advTab = document.getElementById('rm-tab-adv')!;
      expect(advTab.textContent).toBe('Advanced');
      expect(advTab.querySelector('[data-rm-adv-dot]')?.classList.contains('absolute')).toBe(true);
    }
    app.closeModal();

    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('renders Floating Active Room / Queue Live HUD Pill and Quick Match Tactical Radar & 1v1 Map-Pool Showcase', async () => {
    const hud = document.getElementById('live-activity-hud')!;
    expect(hud).not.toBeNull();

    // 1. Offline demo room: hidden while on Room Studio, visible with ALL READY emerald glow when browsing Collection
    app.openActiveRoom();
    expect(hud.classList.contains('hidden')).toBe(true);

    app.setTopSection('library', 'maps');
    expect(hud.classList.contains('hidden')).toBe(false);
    expect(hud.dataset.hudKind).toBe('room');
    expect(hud.dataset.hudTone).toBe('ready');
    expect(hud.textContent).toContain('ALL READY');
    assertNoDuplicateIds('live-hud-room-ready');

    // Un-ready one seat -> switches tone to 'room' and shows 5/6 Ready
    app.state.activeRoom.seats[1].ready = false;
    app.renderLiveActivityHud();
    expect(hud.dataset.hudTone).toBe('room');
    expect(hud.textContent).toContain('5/6 Ready');

    // Clicking HUD pill jumps directly back to Active Room and hides pill
    document.getElementById('hud-pill-jump-btn')!.click();
    expect(app.state.topSection).toBe('multiplayer');
    expect(app.state.subTab).toBe('room');
    expect(hud.classList.contains('hidden')).toBe(true);

    // 2. Quick Match 1v1 Map-Pool Showcase & Tactical Radar Sweep
    app.state.activeRoom.joined = false;
    app.setTopSection('multiplayer', 'quickmatch');
    const showcase = document.getElementById('qm-pool-showcase')!;
    expect(showcase).not.toBeNull();
    assertNoDuplicateIds('quickmatch-showcase-idle');
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Official Tournament Map B');

    // Next / Prev / Chip navigation updates showcase in place
    document.getElementById('qm-pool-next')!.click();
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Tour of Egypt');
    document.querySelector<HTMLButtonElement>('[data-qm-pool-idx="2"]')!.click();
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Country Swing');

    // Inspect button opens full map lightbox without leaving Quick Match
    document.getElementById('qm-pool-inspect')!.click();
    expect(document.getElementById('modal-root')!.classList.contains('hidden')).toBe(false);
    app.closeModal();

    // Start Quick Match -> renders Tactical Orbital Radar Sweep dial and updates elapsed/phase in place
    document.getElementById('qm-start-btn')!.click();
    const radarDial = document.getElementById('qm-radar-dial')!;
    expect(radarDial).not.toBeNull();
    expect(document.getElementById('qm-elapsed-timer')!.textContent).toBe('00:00');
    expect(document.getElementById('qm-window-phase')!.textContent).toContain('60%');

    app.state.qm.elapsed = 68;
    app.patchQuickMatchLiveDom();
    // Same radar DOM node preserved (60 FPS CSS sweep never resets on 1s ticks!)
    expect(document.getElementById('qm-radar-dial')).toBe(radarDial);
    expect(document.getElementById('qm-elapsed-timer')!.textContent).toBe('01:08');
    expect(document.getElementById('qm-window-phase')!.textContent).toContain('Expanded');

    // 3. Browsing away while in Quick Match shows 1v1 Queue HUD pill with in-place timer updates & 1-click Cancel
    app.setTopSection('replays', 'replays');
    expect(hud.classList.contains('hidden')).toBe(false);
    expect(hud.dataset.hudKind).toBe('qm');
    expect(document.getElementById('hud-pill-qm-timer')!.textContent).toBe('01:08');

    const cancelBtnNode = document.getElementById('hud-pill-cancel-qm')!;
    app.state.qm.elapsed = 69;
    app.renderLiveActivityHud();
    // Cancel button DOM node is preserved across 1s ticks so hover/click never drops
    expect(document.getElementById('hud-pill-cancel-qm')).toBe(cancelBtnNode);
    expect(document.getElementById('hud-pill-qm-timer')!.textContent).toBe('01:09');

    // 1-click Cancel from HUD pill stops queue without leaving Replays
    cancelBtnNode.click();
    expect(app.state.qm.searching).toBe(false);
    expect(app.state.subTab).toBe('replays');
    expect(hud.classList.contains('hidden')).toBe(true); // Wait: demo room is still joined in offline mode! Let's verify live Tauri mode isolation next:

    // 4. Live Tauri mode: does NOT show demo room pill when not in a live room; showcases local 2P maps; cleans up QM on sign-out
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.room.inRoom = false;
    app.state.localMaps = [
      {
        name: 'Alpine Duel 1v1',
        filename: 'alpine_duel.map',
        path: '/maps/alpine_duel.map',
        maxPlayers: 2,
        theater: 'SNOW',
        sizeBytes: 140_000,
        modifiedEpochMs: 1_700_000_000_000,
        source: 'vera-maps',
      },
    ];
    app.setTopSection('replays', 'replays');
    expect(hud.classList.contains('hidden')).toBe(true);

    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('qm-pool-active-name')!.textContent).toBe('Alpine Duel 1v1');
    document.getElementById('qm-pool-inspect')!.click();
    expect(document.getElementById('local-lb-close')).not.toBeNull();
    app.closeModal();

    mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
    document.getElementById('qm-start-btn')!.click();
    app.setTopSection('library', 'maps');
    expect(hud.dataset.hudKind).toBe('qm');

    // Sign-out stops QM timer and hides Live HUD pill cleanly
    await app.performSignOut();
    expect(app.state.qm.searching).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    // 5. Critic invariants:
    //    a) Desynced server `joined Lob_40_0` (online.qm.inQueue = true, qm.searching initially false)
    //       starts timer, renders Radar on Quick Match, and HUD Cancel calls cancelQuickMatchQueue (NOT startQuickMatchQueue!)
    app.state.online.connected = true;
    app.state.qm.searching = false;
    app.applyLobbyEvents({
      cursor: 501,
      events: [{ sequence: 501, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    expect(app.state.online.qm.inQueue).toBe(true);
    expect(app.state.qm.searching).toBe(true);
    app.setTopSection('multiplayer', 'quickmatch');
    expect(document.getElementById('qm-radar-dial')).not.toBeNull();

    app.setTopSection('library', 'maps');
    expect(hud.dataset.hudKind).toBe('qm');
    mocks.startQuickMatchQueue.mockClear();
    mocks.cancelQuickMatchQueue.mockClear();
    // Force desync scenario: searching=false while online.qm.inQueue=true
    app.state.qm.searching = false;
    app.renderLiveActivityHud();
    document.getElementById('hud-pill-cancel-qm')!.click();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    //    b) Protocol-faithful `channel_left` with empty `{}` payload clears QM queue & timer
    app.applyLobbyEvents({
      cursor: 502,
      events: [{ sequence: 502, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    expect(hud.dataset.hudKind).toBe('qm');
    app.applyLobbyEvents({
      cursor: 503,
      events: [{ sequence: 503, kind: 'channel_left', payload: {} }],
    });
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(app.state.qm.searching).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(true);

    //    c) Entering a live room (chKind=41) while queued clears QM timer & transitions HUD pill cleanly to Room
    app.applyLobbyEvents({
      cursor: 504,
      events: [{ sequence: 504, kind: 'joined', payload: { channel: { name: 'Lob_40_0', kind: 40 }, members: [] } }],
    });
    app.applyLobbyEvents({
      cursor: 505,
      events: [
        {
          sequence: 505,
          kind: 'created',
          payload: {
            channel: { id: 'rm-1', name: "Halvor's_game", kind: 41, max_users: 4 },
            members: [{ player_id: 'p1', name: 'Halvor', flags: 1 }],
          },
        },
      ],
    });
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(app.state.qm.searching).toBe(false);
    app.setTopSection('library', 'maps');
    expect(hud.dataset.hudKind).toBe('room');

    //    d) Orbit View (`togglePlanetView`) uses matching top-bar btn-steel chrome, keeps stable aria-label + aria-pressed, and hides HUD
    const pvBtn = document.getElementById('planet-view-btn')!;
    expect(pvBtn.classList.contains('btn-steel')).toBe(true);
    expect(pvBtn.classList.contains('sc-input')).toBe(false);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('false');
    app.togglePlanetView();
    expect(app.state.planetView).toBe(true);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.title).toBe('Show UI');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('true');
    expect(pvBtn.classList.contains('drawer-toggle-active')).toBe(true);
    expect(hud.classList.contains('hidden')).toBe(true);
    expect(hud.innerHTML).toBe('');
    app.setUiLang('de');
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit-Ansicht');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('true');
    app.setUiLang('en');
    app.togglePlanetView();
    expect(app.state.planetView).toBe(false);
    expect(pvBtn.getAttribute('aria-label')).toBe('Orbit View');
    expect(pvBtn.title).toBe('Orbit View');
    expect(pvBtn.getAttribute('aria-pressed')).toBe('false');
    expect(pvBtn.classList.contains('drawer-toggle-active')).toBe(false);
    expect(hud.classList.contains('hidden')).toBe(false);
    expect(hud.dataset.hudKind).toBe('room');

    //    e) Featured 1v1 Map Pool Showcase omits 8P team maps (Bay of Pigs / Heck)
    app.state.localMaps = [];
    app.setTopSection('multiplayer', 'quickmatch');
    const poolChipNames = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-qm-pool-idx]')).map(
      (b) => b.textContent
    );
    expect(poolChipNames).toHaveLength(3);
    expect(poolChipNames.join(' ')).not.toContain('Bay of Pigs');

    await app.performSignOut();
    mocks.isTauriRuntime.mockReturnValue(false);
  });

  it('uses VERA 20000 LAUNCHER across window config, HTML title, document.title, and Updates Center while preserving bundle identifier', () => {
    const tauriConf = JSON.parse(
      fs.readFileSync(path.join(repoRoot, 'src-tauri/tauri.conf.json'), 'utf8')
    ) as {
      productName: string;
      identifier: string;
      app: { windows: Array<{ title: string }> };
      plugins?: { 'deep-link'?: { desktop?: { schemes?: string[] } } };
    };
    expect(tauriConf.productName).toBe('VERA 20000 LAUNCHER');
    expect(tauriConf.app.windows[0]?.title).toBe('VERA 20000 LAUNCHER');
    expect(tauriConf.identifier).toBe('org.yuriplanet.vera20k.desktop-launcher');
    expect(tauriConf.plugins?.['deep-link']?.desktop?.schemes).toEqual(['vera20k']);

    const titleMatch = indexHtml.match(/<title>([^<]+)<\/title>/i);
    expect(titleMatch?.[1]).toBe('VERA 20000 LAUNCHER');

    for (const lang of ['en', 'de'] as const) {
      app.setUiLang(lang);
      expect(document.title).toBe('VERA 20000 LAUNCHER');
      app.openUpdatesCenter();
      const modalText = document.getElementById('modal-root')?.textContent ?? '';
      expect(modalText).toContain('VERA 20000 LAUNCHER');
      app.closeModal();
    }
    app.setUiLang('en');
  });

  it('renders Collection Achievement Badges sub-tab, cross-links Map Mastery pips onto map cards, and showcases pinned badges on Profile', async () => {
    try {
      window.localStorage?.removeItem?.('vera20k.achievements.v1');
    } catch {
      // ignore in environments without storage
    }
    app.state.achievements.record = {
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
    app.state.achievements.category = 'all';
    app.state.achievements.statusFilter = 'all';
    app.state.localMaps = [
      {
        name: 'Heck Freezes Over',
        filename: 'heck.yrm',
        path: '/maps/heck.yrm',
        theater: 'Snow',
        maxPlayers: 8,
        sizeBytes: 320_000,
        modifiedEpochMs: Date.now(),
        source: 'vera-maps',
      },
    ];

    // 1. Collection sub-bar exposes MAPS, BADGES (X/24), and MODS & --PROBE
    app.setTopSection('library', 'maps');
    const subTabs = Array.from(document.querySelectorAll<HTMLButtonElement>('#sub-nav [data-sub]'));
    expect(subTabs.map((b) => b.dataset.sub)).toEqual(['maps', 'badges', 'mods']);
    expect(subTabs[0].textContent?.trim()).toBe('MAPS');
    expect(subTabs[1].textContent?.trim()).toMatch(/^BADGES \(\d+\/24\)$/);

    // 2. Winning a Skirmish match vs Brutal AI in <= 6m with Superweapons OFF unlocks badges + map mastery
    app.state.engine.lastLaunchMeta = {
      mode: 'skirmish',
      mapPath: '/maps/heck.yrm',
      mapName: 'Heck Freezes Over',
      modFolder: null,
      enemyAiCount: 3,
      enemyBrutalCount: 1,
      superweapons: false,
      startedEpochMs: Date.now() - 250_000,
    };
    app.handleEngineExit({
      pid: 4242,
      mode: 'skirmish',
      label: 'Heck Freezes Over',
      exitCode: 0,
      result: 'won',
      reason: null,
      failure: null,
      rulesParts: null,
      durationSeconds: 245,
      frames: 7350,
      watch: false,
      logTail: null,
      runDir: '/tmp/run',
    });
    await flushAsync();
    await flushAsync();

    // Post-match modal shows Achievement Badge Unlocked strip with "+1 more" for 5th badge & Collection shortcut
    const modalText = document.getElementById('modal-root')?.textContent ?? '';
    expect(modalText).toContain('5 Achievement Badges Unlocked');
    expect(modalText).toContain('+1 more');
    expect(document.getElementById('pm-view-badges')).not.toBeNull();
    document.getElementById('pm-view-badges')!.click();
    expect(app.state.topSection).toBe('library');
    expect(app.state.subTab).toBe('badges');

    // 3. Badges tab renders all 24 medallions, inspector, category/status filters, ARIA & stable width, and Map Mastery ledger
    expect(document.querySelectorAll('[data-ach-select]').length).toBeGreaterThanOrEqual(24);
    expect(document.getElementById('ach-map-mastery-list')?.textContent).toContain('Heck Freezes Over');

    // Pin First Deployment to Profile Showcase
    const firstBtn = document.querySelector<HTMLButtonElement>('[data-ach-select="first_blood"]')!;
    firstBtn.click();
    expect(
      document.querySelector<HTMLButtonElement>('[data-ach-select="first_blood"]')?.getAttribute('aria-pressed')
    ).toBe('true');
    expect(document.getElementById('ach-inspector')?.textContent).toContain('First Deployment');
    const pinBtn = document.getElementById('ach-pin-toggle-btn') as HTMLButtonElement;
    expect(pinBtn.disabled).toBe(false);
    expect(pinBtn.classList.contains('stable-label-btn')).toBe(true);
    expect(pinBtn.getAttribute('aria-pressed')).toBe('false');
    pinBtn.click();
    expect(app.state.achievements.record.pinnedIds).toContain('first_blood');
    expect(document.getElementById('ach-pin-toggle-btn')?.getAttribute('aria-pressed')).toBe('true');
    expect(document.getElementById('ach-pinned-strip')?.textContent).toContain('First Deployment');

    // Filter by Skirmish category + Locked status + reset
    document.querySelector<HTMLButtonElement>('[data-ach-cat="skirmish"]')!.click();
    expect(document.querySelectorAll('#ach-grid-scroll [data-ach-select]').length).toBe(6);
    document.querySelector<HTMLButtonElement>('[data-ach-status="locked"]')!.click();
    expect(document.querySelectorAll('#ach-grid-scroll [data-ach-select]').length).toBe(1);
    document.querySelector<HTMLButtonElement>('[data-ach-status="all"]')!.click();
    document.querySelector<HTMLButtonElement>('[data-ach-cat="all"]')!.click();

    // Map Mastery Ledger Play jumps straight into Skirmish with matched local map
    document.querySelector<HTMLButtonElement>('[data-ach-play-map]')!.click();
    expect(app.state.topSection).toBe('skirmish');
    expect(app.state.skirmish.mapPath).toBe('/maps/heck.yrm');

    // 4. Cross-linked Map Mastery pip appears on BOTH Local and Featured Heck Freezes Over map cards
    app.state.mapLibView = 'local';
    app.setTopSection('library', 'maps');
    const heckCard = document.querySelector<HTMLElement>('[data-map-card-path="/maps/heck.yrm"]');
    expect(heckCard).not.toBeNull();
    const pip = heckCard!.querySelector<HTMLElement>('[data-map-mastery-pip]');
    expect(pip).not.toBeNull();
    expect(pip!.textContent).toContain('★');
    expect(pip!.textContent).toContain('⚡');

    app.state.mapLibView = 'featured';
    app.renderAll();
    const featuredPip = document.querySelector<HTMLElement>('[data-featured-lightbox="heck"] [data-map-mastery-pip]');
    expect(featuredPip).not.toBeNull();
    expect(featuredPip!.textContent).toContain('★');

    // 5. Pinned badge appears in Commander Profile showcase and clicks back to Collection -> Badges
    app.setTopSection('multiplayer', 'profile');
    const profilePinned = document.getElementById('prof-pinned-badges');
    expect(profilePinned?.textContent).toContain('First Deployment');
    document.querySelector<HTMLButtonElement>('[data-prof-open-badge="first_blood"]')!.click();
    expect(app.state.topSection).toBe('library');
    expect(app.state.subTab).toBe('badges');

    // Unpin from showcase strip cleanly
    document.querySelector<HTMLButtonElement>('[data-ach-unpin="first_blood"]')!.click();
    expect(app.state.achievements.record.pinnedIds).toEqual([]);

    // 6. triggerRealSkirmishLaunch excludes same-team Ally Brutal AI and counts enemy AIs accurately
    mocks.isTauriRuntime.mockReturnValue(true);
    mocks.launchSkirmish.mockResolvedValue({ pid: 7777, runDir: '/tmp/sk', args: [] });
    app.state.engine.veraBin = '/usr/local/bin/vera20k';
    app.state.engine.ra2Dir = '/Games/RA2';
    app.state.skirmish.mapPath = '/maps/heck.yrm';
    app.state.skirmish.gameMode = 1;
    app.state.skirmish.superweapons = false;
    app.state.skirmish.seats = [
      { id: 'p1', name: 'Halvor', isAi: false, sideIndex: 0, colorIndex: 0, team: 0, start: 0, aiDifficulty: 1 },
      { id: 'ai1', name: 'Ally Brutal', isAi: true, sideIndex: 1, colorIndex: 1, team: 0, start: 1, aiDifficulty: 0 },
      { id: 'ai2', name: 'Enemy Normal', isAi: true, sideIndex: 2, colorIndex: 2, team: 1, start: 2, aiDifficulty: 1 },
      { id: 'ai3', name: 'Enemy Brutal', isAi: true, sideIndex: 3, colorIndex: 3, team: 1, start: 3, aiDifficulty: 0 },
    ];
    await app.triggerRealSkirmishLaunch();
    expect(app.state.engine.lastLaunchMeta?.enemyAiCount).toBe(2);
    expect(app.state.engine.lastLaunchMeta?.enemyBrutalCount).toBe(1);
    expect(app.state.engine.lastLaunchMeta?.superweapons).toBe(false);

    // FFA (gameMode === 2) treats all AI seats as enemies
    app.state.skirmish.gameMode = 2;
    await app.triggerRealSkirmishLaunch();
    expect(app.state.engine.lastLaunchMeta?.enemyAiCount).toBe(3);
    expect(app.state.engine.lastLaunchMeta?.enemyBrutalCount).toBe(2);
    mocks.isTauriRuntime.mockReturnValue(false);
    app.state.engine.lastLaunchMeta = null;

    // 7. Clean localization check (German)
    app.setTopSection('library', 'badges');
    app.setUiLang('de');
    const deSubTabs = Array.from(document.querySelectorAll<HTMLButtonElement>('#sub-nav [data-sub]'));
    expect(deSubTabs[0].textContent?.trim()).toBe('KARTEN');
    expect(deSubTabs[1].textContent?.trim()).toMatch(/^ABZEICHEN \(\d+\/24\)$/);
    app.setUiLang('en');
  });

  it('supports email/username forgot & reset password, email-code account deletion, and Settings/Command Palette shortcuts', async () => {
    mocks.forgotLobbyPassword.mockClear();
    mocks.resetLobbyPassword.mockClear();
    mocks.requestDeleteAccountCode.mockClear();
    mocks.deleteLobbyAccount.mockClear();
    mocks.fetchRememberedAccount.mockClear();
    mocks.saveConfig.mockClear();
    mocks.resetLobbyPassword.mockResolvedValue({ name: 'Halvor' });
    mocks.deleteLobbyAccount.mockResolvedValue({ name: 'Halvor' });
    mocks.fetchRememberedAccount.mockResolvedValue(null);

    // 1. Commander Profile (not Settings) exposes direct Manage / Delete Account, inline offline rename, and Sign Out
    mocks.isTauriRuntime.mockReturnValue(true);
    app.openAccountModal('install');
    expect(document.getElementById('acc-manage-account')).toBeNull();
    app.closeModal();

    app.state.online.connected = false;
    app.setTopSection('multiplayer', 'profile');
    const nameInput = document.getElementById('prof-player-name') as HTMLInputElement | null;
    const manageBtnBeforeEdit = document.getElementById('prof-account-btn') as HTMLButtonElement | null;
    expect(nameInput).not.toBeNull();
    expect(manageBtnBeforeEdit).not.toBeNull();
    // Preserves active draft across background renderAll() while focused, and commits on blur without further edits
    nameInput!.focus();
    nameInput!.value = 'YuriDraft';
    nameInput!.dispatchEvent(new Event('input'));
    app.renderAll();
    const nameInputAfterBg = document.getElementById('prof-player-name') as HTMLInputElement;
    expect(nameInputAfterBg.value).toBe('YuriDraft');
    const manageBtnAfterBg = document.getElementById('prof-account-btn') as HTMLButtonElement;
    nameInputAfterBg.dispatchEvent(new Event('blur'));
    expect(app.state.user.name).toBe('YuriDraft');
    expect(document.getElementById('top-player-name')!.textContent).toBe('YuriDraft');
    expect(document.getElementById('prof-account-btn')).toBe(manageBtnAfterBg);
    // Committing via change updates chrome without detaching sibling Profile buttons (no first-click swallow)
    nameInputAfterBg.value = 'YuriPrime';
    nameInputAfterBg.dispatchEvent(new Event('change'));
    expect(app.state.user.name).toBe('YuriPrime');
    expect(app.state.skirmish.seats.find((s) => !s.isAi)?.name).toBe('YuriPrime');
    expect(document.getElementById('top-player-name')!.textContent).toBe('YuriPrime');
    expect(document.getElementById('prof-account-btn')).toBe(manageBtnAfterBg);
    expect(mocks.saveConfig).toHaveBeenCalled();
    // Clearing to whitespace reverts both value and inline width
    nameInputAfterBg.value = '   ';
    nameInputAfterBg.dispatchEvent(new Event('input'));
    nameInputAfterBg.dispatchEvent(new Event('change'));
    expect(nameInputAfterBg.value).toBe('YuriPrime');
    expect(nameInputAfterBg.style.width).toBe('11ch');

    mocks.saveConfig.mockClear();
    let resolveSave!: () => void;
    mocks.saveConfig.mockReturnValueOnce(new Promise<void>((r) => { resolveSave = r; }));
    manageBtnAfterBg.click();
    manageBtnAfterBg.click(); // in-flight guard prevents duplicate save/open
    await Promise.resolve();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    expect(document.getElementById('auth-delete-form')).toBeNull();
    resolveSave();
    await flushAsync();
    expect(document.getElementById('auth-delete-form')).not.toBeNull();
    app.closeModal();

    // Signed-in Commander Profile exposes Sign Out button with in-flight guard and OS-aligned 6-tier past season badges
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.myProfile = {
      name: 'Halvor',
      os: 39.5,
      badge: 6,
      season: 2,
      rank: 4,
      ranked: 50,
      wins: 10,
      losses: 2,
      disconnects: 0,
      games: [],
      trend: [],
      seasons: [{ season: 1, rank: 5, total: 80, os: 39.5, badge: 6, wins: 12, losses: 4, disconnects: 0 }],
    };
    app.setTopSection('multiplayer', 'profile');
    expect(document.getElementById('prof-player-name')).toBeNull();
    const pastSeasonChip = Array.from(document.querySelectorAll<HTMLElement>('#main-stage .recessed-panel')).find((el) =>
      el.textContent?.includes('S1')
    );
    expect(pastSeasonChip).toBeDefined();
    expect(pastSeasonChip!.querySelector('[data-rank-badge="7"]')).not.toBeNull();
    mocks.saveConfig.mockClear();
    let resolveSignOutSave!: () => void;
    mocks.saveConfig.mockReturnValueOnce(new Promise<void>((r) => { resolveSignOutSave = r; }));
    const signOutBtn = document.getElementById('prof-signout-btn') as HTMLButtonElement | null;
    expect(signOutBtn).not.toBeNull();
    signOutBtn!.click();
    signOutBtn!.click();
    expect(mocks.saveConfig).toHaveBeenCalledTimes(1);
    resolveSignOutSave();
    await flushAsync();
    expect(app.state.online.connected).toBe(false);
    mocks.isTauriRuntime.mockReturnValue(false);

    // 2. Guest session does not pre-fill guest nickname into delete/rename fields and shows Guest notice
    app.state.online.connected = true;
    app.state.online.nickname = 'Guest777';
    app.state.user.isGuest = true;
    app.openOnlineAuthModal('manage');
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('');
    expect(document.getElementById('modal-root')?.textContent).toContain('Guest');

    // 3. Forgot / Reset Password works by email, clears matching live session + refreshes remembered, and pre-fills resolved username into Sign In
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.chatLines = [{ id: 'c1', channel: 'lobby', from: 'Halvor', text: 'hi', ts: 1, kind: 'chat' } as any];
    app.state.online.remembered = { name: 'Halvor', hasToken: true };
    app.openOnlineAuthModal('forgot');
    const fgInput = document.getElementById('fg-user') as HTMLInputElement;
    fgInput.value = 'halvor@example.com';
    document.getElementById('auth-forgot-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flushAsync();
    expect(mocks.forgotLobbyPassword).toHaveBeenCalledWith(app.state.online.lobbyUrl, 'halvor@example.com');

    (document.getElementById('rs-code') as HTMLInputElement).value = '123456';
    (document.getElementById('rs-pass') as HTMLInputElement).value = 'NewStrongPass99';
    document.getElementById('auth-reset-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await flushAsync();
    expect(mocks.resetLobbyPassword).toHaveBeenCalledWith(
      app.state.online.lobbyUrl,
      'halvor@example.com',
      '123456',
      'NewStrongPass99'
    );
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.chatLines).toEqual([]);
    expect(app.state.online.remembered).toBeNull();
    expect((document.getElementById('auth-user') as HTMLInputElement).value).toBe('Halvor');

    // 4. Busy labels are scoped per action, tabs/modes lock while busy, and closing modal mid-request prevents stale hijack
    app.state.online.connected = true;
    app.state.online.nickname = 'Halvor';
    app.state.user.isGuest = false;
    app.state.online.motd = 'Welcome';
    app.state.online.lastPageSender = 'Kironix';
    app.state.online.liveChannels = [{ name: '#lobby', users: 5, locked: false, topic: '' } as any];
    app.state.online.qm.inQueue = true;
    app.state.online.chatLines = [{ id: 'c2', channel: 'lobby', from: 'Kironix', text: 'gg', ts: 2, kind: 'chat' } as any];
    app.openOnlineAuthModal('manage');

    // Clearing #del-id stays cleared when toggling modes, and whitespace-only #del-id/#del-code rejects before confirm modal
    const delIdInitial = document.getElementById('del-id') as HTMLInputElement;
    expect(delIdInitial.value).toBe('Halvor');
    delIdInitial.value = '   ';
    document.querySelector<HTMLButtonElement>('[data-del-mode="code"]')!.click();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('');
    (document.getElementById('del-id') as HTMLInputElement).value = '   ';
    (document.getElementById('del-code') as HTMLInputElement).value = '   ';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(document.getElementById('cm-confirm')).toBeNull();
    expect(document.getElementById('modal-root')?.textContent).toContain('Enter your username or registered email first.');

    (document.getElementById('del-id') as HTMLInputElement).value = 'halvor@example.com';
    (document.getElementById('del-code') as HTMLInputElement).value = '   ';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    expect(document.getElementById('cm-confirm')).toBeNull();
    expect(document.getElementById('modal-root')?.textContent).toContain('Enter the 6-digit deletion code from your email.');

    // Deferred Send Code verifies scoped busy label ('Sending…' only on Send Code, 'Delete' unchanged) + close race safety
    let resolveCode!: (v: unknown) => void;
    mocks.requestDeleteAccountCode.mockReturnValueOnce(new Promise((r) => { resolveCode = r; }));
    document.getElementById('del-send-code-btn')!.click();
    expect(document.getElementById('del-send-code-btn')?.textContent?.trim()).toBe('Sending…');
    expect(document.getElementById('del-submit-btn')?.textContent?.trim()).toBe('Delete');
    expect((document.getElementById('del-submit-btn') as HTMLButtonElement).disabled).toBe(true);
    expect((document.querySelector('[data-auth-tab="signin"]') as HTMLButtonElement).disabled).toBe(true);
    expect((document.querySelector('[data-del-mode="password"]') as HTMLButtonElement).disabled).toBe(true);
    expect((document.getElementById('auth-signout-btn') as HTMLButtonElement).disabled).toBe(true);
    app.closeModal();
    resolveCode({ ok: true });
    await flushAsync();
    expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(true);

    // 5. Failed code deletion stays in 'code' mode without leaking email into #rn-user; successful deletion shows 'Deleting…' and clears full online session
    app.openOnlineAuthModal('manage');
    (document.getElementById('del-id') as HTMLInputElement).value = 'halvor@example.com';
    document.querySelector<HTMLButtonElement>('[data-del-mode="code"]')!.click();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('halvor@example.com');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('Halvor');

    mocks.deleteLobbyAccount.mockRejectedValueOnce(new Error('invalid_code'));
    (document.getElementById('del-code') as HTMLInputElement).value = '000000';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    document.getElementById('cm-confirm')!.click();
    await flushAsync();
    await flushAsync();
    expect(document.getElementById('del-send-code-btn')).not.toBeNull();
    expect((document.getElementById('del-id') as HTMLInputElement).value).toBe('halvor@example.com');
    expect((document.getElementById('rn-user') as HTMLInputElement).value).toBe('Halvor');
    expect(document.getElementById('modal-root')?.textContent).toContain('invalid_code');

    let resolveDelete!: (v: unknown) => void;
    mocks.deleteLobbyAccount.mockReturnValueOnce(new Promise((r) => { resolveDelete = r; }));
    (document.getElementById('del-code') as HTMLInputElement).value = '654321';
    document.getElementById('auth-delete-form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    const confirmBtn = document.getElementById('cm-confirm') as HTMLButtonElement | null;
    expect(confirmBtn).not.toBeNull();
    confirmBtn!.click();
    expect(document.getElementById('del-submit-btn')?.textContent?.trim()).toBe('Deleting…');
    expect(document.getElementById('del-send-code-btn')?.textContent?.trim()).toBe('Send Code');
    resolveDelete({ name: 'Halvor' });
    await flushAsync();
    await flushAsync();
    expect(mocks.deleteLobbyAccount).toHaveBeenLastCalledWith(
      app.state.online.lobbyUrl,
      'halvor@example.com',
      { code: '654321' }
    );
    expect(app.state.online.connected).toBe(false);
    expect(app.state.online.motd).toBeNull();
    expect(app.state.online.chatLines).toEqual([]);
    expect(app.state.online.lastPageSender).toBeNull();
    expect(app.state.online.liveChannels).toEqual([]);
    expect(app.state.online.qm.inQueue).toBe(false);
    expect(document.getElementById('modal-root')?.textContent).toContain('Account permanently deleted.');

    // 6. Command Palette Manage / Delete Account shortcut opens Account tab directly
    app.closeModal();
    app.openCommandPalette();
    const paletteItem = Array.from(document.querySelectorAll<HTMLButtonElement>('#modal-root button')).find((b) =>
      b.textContent?.includes('Manage / Delete Account')
    );
    expect(paletteItem).toBeDefined();
    paletteItem!.click();
    expect(document.getElementById('auth-delete-form')).not.toBeNull();
    app.closeModal();
  });

  it('renders clean VERA 20000 Online signed-out login screen with Tanya cover art and hides it once signed in', () => {
    const prevTauri = mocks.isTauriRuntime();
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.online.stats = {
        ok: true,
        lobbyUrl: 'https://lobby.vera20k.org',
        protocol: 4,
        workerVersion: 'v4',
        rttMs: 22,
        online: 24,
        inGame: 8,
        openGames: 0,
        games24h: 120,
        gamesTotal: 4200,
      };

      app.setUiLang('en');
      app.setTopSection('multiplayer', 'lobbies');
      const loginScreen = document.getElementById('vera-online-login-screen');
      const loginCoverEn = document.getElementById('online-login-cover-art') as HTMLImageElement | null;
      expect(loginScreen).not.toBeNull();
      expect(loginCoverEn).not.toBeNull();
      expect(loginCoverEn?.getAttribute('src')).toBe('/assets/vera-online-cover.webp');
      expect(loginCoverEn?.getAttribute('draggable')).toBe('false');
      expect(loginCoverEn?.getAttribute('alt')).toBe('Special Agent Tanya — VERA 20000 Online cover art');
      const loginLogoEn = document.getElementById('online-login-cover-logo') as HTMLImageElement | null;
      expect(loginLogoEn).not.toBeNull();
      expect(loginLogoEn?.getAttribute('src')).toBe('/assets/vera-online-logo.png');
      expect(loginLogoEn?.getAttribute('draggable')).toBe('false');
      const loginLegalEn = document.getElementById('online-login-cover-legal');
      expect(loginLegalEn?.textContent).toContain('VERA20K © 2026 VERA20K contributors. All Rights Reserved.');
      expect(loginLegalEn?.textContent).toContain('You may share it under the GNU GPL v3. It has no warranty.');
      expect(loginLegalEn?.textContent).toContain('License and source: github.com/YuriPlanet/vera20k');
      expect(loginLegalEn?.classList.contains('vera-online-cover-legal')).toBe(true);
      expect(loginLegalEn?.classList.contains('text-[11px]')).toBe(false);
      const loginCaptionEn = document.getElementById('online-login-cover-caption');
      expect(loginCaptionEn?.textContent?.trim()).toBe(
        'Ranked Ladder · Global Lobbies · Live Relay'
      );
      expect(loginCaptionEn?.classList.contains('vera-online-cover-caption')).toBe(true);
      expect(loginCaptionEn?.classList.contains('text-[11px]')).toBe(false);
      expect(loginScreen?.querySelector('h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      expect(document.getElementById('online-login-cover-status-dot')).toBeNull();
      expect(loginScreen?.textContent).not.toContain('VERA ONLINE');
      expect(document.getElementById('empty-lobby-refresh')).toBeNull();
      expect(document.getElementById('empty-lobby-skirmish')).toBeNull();
      expect(document.getElementById('empty-lobby-direct')).toBeNull();
      expect(document.getElementById('empty-lobby-signin')).not.toBeNull();
      expect(document.getElementById('empty-lobby-guest')).not.toBeNull();

      // Opening the Sign In / password modal keeps the cover art only on the signed-out login prompt (omitted from the password dialog)
      document.getElementById('empty-lobby-signin')!.click();
      expect(document.querySelectorAll('#online-login-cover-art')).toHaveLength(1);
      expect(document.getElementById('auth-cover-art')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-cover"]')).toBeNull();
      expect(document.querySelector('#modal-root img[src*="vera-online-logo"]')).toBeNull();
      expect(document.getElementById('auth-pass')).not.toBeNull();
      expect(document.getElementById('modal-root')?.textContent).toContain('VERA 20000 Online');
      app.closeModal();

      // Connecting state (no public stats yet) renders maintenance alert cleanly,
      // while omitting the redundant online/in-game status strip from the signed-out login panel
      app.state.online.stats = null;
      app.state.online.maintenanceMessage = 'Scheduled maintenance window';
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')?.textContent).not.toContain('Connecting…');
      expect(document.getElementById('main-stage')?.textContent).toContain('Scheduled maintenance window');
      app.state.online.maintenanceMessage = null;

      // Stale snapshot channels and active liveMatches while disconnected must still render clean signed-out login screen
      app.state.online.liveChannels = [{ name: '#stale-room', users: 2, locked: false, topic: '' } as any];
      app.state.online.liveMatches = [{ match_id: 'live-1', name: 'Live Match' } as any];
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')).not.toBeNull();
      expect(document.getElementById('online-login-cover-art')).not.toBeNull();
      expect(document.getElementById('empty-lobby-watch')).toBeNull();
      expect(document.getElementById('empty-lobby-chat')).toBeNull();
      expect(document.getElementById('empty-lobby-skirmish')).toBeNull();
      expect(document.getElementById('empty-lobby-direct')).toBeNull();
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];

      // Localizes cover alt cleanly across de, zh-CN, th, vi while keeping "VERA 20000 Online" heading without "Join"
      app.setUiLang('de');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'Spezialagentin Tanya — Titelbild für VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 die Mitwirkenden an VERA20K. Alle Rechte vorbehalten.'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'Lizenz und Quellcode: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('zh-CN');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        '谭雅特工 — VERA 20000 Online 封面插画'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 VERA20K 贡献者。保留所有权利。'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        '许可证和源代码：github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('th');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'สายลับพิเศษทันย่า — ภาพปก VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 ผู้ร่วมพัฒนา VERA20K สงวนลิขสิทธิ์'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'สัญญาอนุญาตและซอร์สโค้ด: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('vi');
      expect(document.getElementById('online-login-cover-art')?.getAttribute('alt')).toBe(
        'Đặc vụ Tanya — Ảnh bìa VERA 20000 Online'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'VERA20K © 2026 Các cộng tác viên VERA20K. Bảo lưu mọi quyền.'
      );
      expect(document.getElementById('online-login-cover-legal')?.textContent).toContain(
        'Giấy phép và mã nguồn: github.com/YuriPlanet/vera20k'
      );
      expect(document.querySelector('#vera-online-login-screen h2')?.textContent?.trim()).toBe('VERA 20000 Online');
      app.setUiLang('en');

      // Once signed in with 0 real open lobbies, the signed-out login cover disappears and 1 standing VeraBOT lobby appears
      app.state.online.connected = true;
      app.renderAll();
      expect(document.getElementById('vera-online-login-screen')).toBeNull();
      expect(document.getElementById('online-login-cover-art')).toBeNull();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Join & Take Over');
      expect(document.getElementById('cta-create-lobby')).not.toBeNull();
      expect(document.getElementById('cta-spectate-lobby')).toBeNull();
    } finally {
      app.closeModal();
      app.setUiLang('en');
      app.state.online.connected = false;
      app.state.online.stats = null;
      app.state.online.maintenanceMessage = null;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('shows 1 standing VeraBOT open lobby when signed in with no games and lets a player join to take over as Host', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevLocalMaps = [...app.state.localMaps];
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.online.nickname = 'Commander';
      app.state.online.room.inRoom = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.localMaps = [
        {
          path: '/Games/RA2/heck.map',
          filename: 'heck.map',
          name: 'Heck Freeze Over',
          maxPlayers: 8,
          theater: 'SNOW',
          sizeBytes: 123456,
          modifiedEpochMs: 1700000000000,
          source: 'retail-loose',
        },
      ];
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'lobbies');

      // 1. Standing VeraBOT lobby renders with BOT badge, Join & Take Over CTA, no Spectate button, and non-clickable VeraBOT roster entry
      const botRow = document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]');
      expect(botRow).not.toBeNull();
      expect(botRow?.textContent).toContain('VeraBOT');
      expect(botRow?.textContent).toContain('BOT');
      expect(botRow?.textContent).toContain('Heck Freeze Over');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Join & Take Over');
      expect(document.getElementById('cta-spectate-lobby')).toBeNull();
      expect(document.querySelector('[data-lobby-player-card="VeraBOT"]')).toBeNull();

      // Localizes cleanly across all 5 languages
      app.setUiLang('zh-CN');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('加入并接管房主');
      app.setUiLang('de');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Beitreten & Host übernehmen');
      app.setUiLang('th');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('เข้าร่วมและรับช่วงโฮสต์');
      app.setUiLang('vi');
      expect(document.getElementById('cta-primary-lobby')?.textContent?.trim()).toBe('Vào phòng & Làm chủ');
      app.setUiLang('en');

      // 2. Arriving real room, watchable match, or running match removes the standing bot lobby automatically
      app.state.online.liveChannels = [
        {
          id: 'real-ch-1',
          name: "Alice's_game",
          kind: 41,
          users: 1,
          max_users: 8,
          flags: 0,
          game_flags: 0,
          ex_info: '',
          tournament: 1,
          ping: 24,
          room_summary: { map: 'Bay of Pigs', teams: [1, 0], observers: 0, computers: 0, forming: false },
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      expect(document.querySelector('[data-lobby-row="real-ch-1"]')).not.toBeNull();
      app.state.online.liveChannels = [];

      app.state.online.liveMatches = [
        {
          match_id: 'live-watch-1',
          name: "Bob's_game",
          map: 'Bay of Pigs',
          players: 2,
          names: ['Bob', 'Eve'],
          watchers: 0,
          max_watchers: 20,
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      app.state.online.liveMatches = [];

      app.state.online.liveRunning = [
        {
          match_id: 'live-run-1',
          name: "Carl's_game",
          map: 'Heck Freeze Over',
          players: 2,
          names: ['Carl', 'Dan'],
        },
      ];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      app.state.online.liveRunning = [];
      app.renderAll();
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();

      // joinAsSpectator ignores the standing bot lobby
      mocks.joinLobbyRoom.mockClear();
      app.joinAsSpectator('__verabot-open-lobby__');
      expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();

      // 3a. Rejection during takeover rolls back room state, preserves Quick Match queue, and re-enables CTAs
      app.state.online.qm.inQueue = true;
      app.state.online.room.localMapPath = '/prev/saved.map';
      app.state.activeRoom.mapId = 'bay';
      app.state.activeRoom.ranked = false;
      mocks.cancelQuickMatchQueue.mockClear();
      mocks.createLobbyRoom.mockRejectedValueOnce(new Error('Rate limited'));
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.activeRoom.mapId).toBe('bay');
      expect(app.state.activeRoom.ranked).toBe(false);
      expect(app.state.online.qm.inQueue).toBe(true);
      expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();
      expect((document.getElementById('cta-primary-lobby') as HTMLButtonElement).disabled).toBe(false);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(false);

      // 3b. Non-created error payload also rolls back cleanly and preserves Quick Match queue
      mocks.createLobbyRoom.mockResolvedValueOnce({
        cursor: 11,
        events: [{ sequence: 11, kind: 'error', payload: { message: 'Room name already in use' } }],
      } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.activeRoom.mapId).toBe('bay');
      expect(app.state.activeRoom.ranked).toBe(false);
      expect(app.state.online.qm.inQueue).toBe(true);
      expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();

      // 3c. Empty events payload also rolls back cleanly
      mocks.createLobbyRoom.mockResolvedValueOnce({ cursor: 12, events: [] } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(app.state.online.room.localMapPath).toBe('/prev/saved.map');
      expect(app.state.online.qm.inQueue).toBe(true);
      app.state.online.qm.inQueue = false;
      app.state.online.room.localMapPath = null;

      // 3d. Disconnect + re-sign-in while takeover is pending invalidates stale settlement and unlocks CTA
      let resolveStaleCreate!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveStaleCreate = resolve;
          })
      );
      app.state.online.playerId = 'p-alpha';
      app.state.online.nickname = 'Alpha';
      document.getElementById('cta-primary-lobby')!.click();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(true);
      app.openCreateRoomModal();
      expect(document.getElementById('cr-form')).toBeNull();

      app.applyLobbyStatus({
        connected: false,
        streamMode: 'offline',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: null,
        nickname: null,
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.localMapPath).toBeNull();

      // Re-sign in as Session B and start a fresh takeover before Session A settles
      app.applyLobbyStatus({
        connected: true,
        streamMode: 'ws',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: 'p-beta',
        nickname: 'Beta',
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      let resolveSessionB!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSessionB = resolve;
          })
      );
      document.getElementById('cta-primary-lobby')!.click();
      expect(app.state.online.botTakeoverPending).toBe(true);

      // Late resolution from Session A must NOT enter Alpha's room or clear Session B's pending flag
      resolveStaleCreate({
        cursor: 20,
        events: [
          {
            sequence: 20,
            kind: 'created',
            payload: {
              channel: { id: 'room-stale-alpha', name: "Alpha's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-alpha', name: 'Alpha', flags: 1 }],
            },
          },
        ],
      });
      await flushAsync();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect(app.state.online.room.inRoom).toBe(false);

      // Cancel Session B cleanly via empty response before main happy-path check
      resolveSessionB({ cursor: 21, events: [] });
      await flushAsync();
      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.inRoom).toBe(false);

      // 4. Stale prior-room RA2 ruleset/edition/hostOptions/roomProbe are cleared on takeover before publishHostOptions
      const prevBin = app.state.engine.veraBin;
      const prevRa2 = app.state.engine.ra2Dir;
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.online.playerId = 'p-cmd';
      app.state.online.nickname = 'Commander';
      app.state.online.room.roomEdition = 'ra2';
      app.state.online.room.officialRuleset = { version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] };
      app.state.online.room.hostOptions = {
        launch: { mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini' }, selected_map_file: 'BayOPigs.mmx' },
      };
      app.state.online.room.roomProbe = { key: 'stale', result: null, error: 'stale' };
      mocks.probeRoomMap.mockClear();
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest: 'a'.repeat(64),
        sourceSha256: 'b'.repeat(64),
        effectiveDigest: 'c'.repeat(64),
        mapDigest: 'd'.repeat(64),
        byteLength: 1000,
        maxStartWaypoints: 8,
        displayName: 'Heck Freeze Over',
        mapFileName: 'heck.map',
      });

      // Clicking Join & Take Over creates a real live room as Host (and ignores duplicate clicks while pending)
      let resolveCreate!: (val: any) => void;
      mocks.createLobbyRoom.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveCreate = resolve;
          })
      );
      mocks.createLobbyRoom.mockClear();
      mocks.joinLobbyRoom.mockClear();

      const cta = document.getElementById('cta-primary-lobby') as HTMLButtonElement;
      cta.click();
      expect(app.state.online.botTakeoverPending).toBe(true);
      expect((document.getElementById('cta-primary-lobby') as HTMLButtonElement).disabled).toBe(true);
      expect((document.getElementById('cta-create-lobby') as HTMLButtonElement).disabled).toBe(true);
      // Duplicate trigger while pending must be ignored
      document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]')!.dispatchEvent(
        new MouseEvent('dblclick', { bubbles: true })
      );
      expect(mocks.createLobbyRoom).toHaveBeenCalledTimes(1);
      expect(mocks.createLobbyRoom).toHaveBeenCalledWith("Commander's_game", 30, '', true, 0);
      expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();

      resolveCreate({
        cursor: 10,
        events: [
          {
            sequence: 10,
            kind: 'created',
            payload: {
              channel: { id: 'room-takeover-1', name: "Commander's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-cmd', name: 'Commander', flags: 1 }],
            },
          },
        ],
      });
      await flushAsync();

      expect(app.state.online.botTakeoverPending).toBe(false);
      expect(app.state.online.room.inRoom).toBe(true);
      expect(app.state.online.room.isHost).toBe(true);
      expect(app.state.online.room.channelName).toBe("Commander's_game");
      expect(app.state.online.room.localMapPath).toBe('/Games/RA2/heck.map');
      expect(app.state.online.room.roomEdition).toBe('yr');
      expect(app.state.online.room.officialRuleset).toBeNull();
      expect(app.state.online.room.roomProbe).toBeNull();
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/Games/RA2',
        app.state.user.activeMod,
        '/Games/RA2/heck.map',
        1
      );
      expect(app.state.subTab).toBe('room');
      expect(
        app.state.online.room.roomChatLines.some((l) => l.text.includes("You took over VeraBOT's lobby"))
      ).toBe(true);

      // Once in-room, switching back to Open Lobbies does not show the standing bot lobby
      app.setTopSection('multiplayer', 'lobbies');
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();

      // 5. Leaving the room restores the standing bot lobby; empty localMaps falls back cleanly
      mocks.leaveLobbyRoom.mockResolvedValueOnce({ cursor: 30, events: [] } as any);
      app.leaveActiveRoom();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(false);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();

      app.state.localMaps = [];
      app.renderAll();
      const fallbackRow = document.querySelector<HTMLElement>('[data-lobby-row="__verabot-open-lobby__"]');
      expect(fallbackRow).not.toBeNull();
      expect(fallbackRow?.textContent).toContain('4v4');
      mocks.createLobbyRoom.mockResolvedValueOnce({
        cursor: 31,
        events: [
          {
            sequence: 31,
            kind: 'created',
            payload: {
              channel: { id: 'room-takeover-2', name: "Commander's_game", kind: 41, max_users: 30 },
              members: [{ player_id: 'p-cmd', name: 'Commander', flags: 1 }],
            },
          },
        ],
      } as any);
      document.getElementById('cta-primary-lobby')!.click();
      await flushAsync();
      expect(app.state.online.room.inRoom).toBe(true);
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.activeRoom.mapId).toBe('heck');
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;

      // 6. Sign-in suppresses the standing bot lobby while initial snapshot is pending, then shows real games or bot lobby
      mocks.signOutLobby.mockResolvedValueOnce(undefined);
      await app.performSignOut();
      let resolveSnap!: (val: any) => void;
      mocks.signInLobby.mockResolvedValueOnce({
        connected: true,
        streamMode: 'ws',
        lobbyUrl: 'https://lobby.vera20k.org',
        playerId: 'p-snap',
        nickname: 'SnapCmd',
        account: false,
        features: [],
        motd: null,
        error: null,
      });
      mocks.refreshLobbySnapshot.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSnap = resolve;
          })
      );
      app.setTopSection('multiplayer', 'lobbies');
      await app.performSignIn({ mode: 'guest', nickname: 'SnapCmd' });
      expect(app.state.online.initialSnapshotPending).toBe(true);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).toBeNull();
      expect(document.getElementById('main-stage')?.textContent).toContain('Loading open lobbies…');
      resolveSnap({ channels: [], matches: [], running: [] });
      await flushAsync();
      expect(app.state.online.initialSnapshotPending).toBe(false);
      expect(document.querySelector('[data-lobby-row="__verabot-open-lobby__"]')).not.toBeNull();
    } finally {
      mocks.probeRoomMap.mockReset();
      app.state.online.connected = false;
      app.state.online.playerId = null;
      app.state.online.nickname = null;
      app.state.online.initialSnapshotPending = false;
      app.state.online.botTakeoverPending = false;
      app.state.online.qm.inQueue = false;
      app.state.online.liveChannels = [];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.state.online.room.inRoom = false;
      app.state.online.room.isHost = false;
      app.state.online.room.channelId = '';
      app.state.online.room.channelName = '';
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialRuleset = null;
      app.state.online.room.hostOptions = null;
      app.state.online.room.roomProbe = null;
      app.state.online.room.roomEdition = 'yr';
      app.state.activeRoom.joined = false;
      app.state.localMaps = prevLocalMaps;
      app.setUiLang('en');
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('hides Orbital Credits Roll UI entry points by default while keeping all wiring intact when enabled', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevMatches = app.state.online.liveMatches;
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.online.liveMatches = [];
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'watch');

      // 0. Default hidden state (CREDITS_UI_ENABLED = false): every visible credits entry point is hidden
      expect(document.getElementById('watch-empty-panel')).not.toBeNull();
      expect(document.getElementById('watch-credits-showcase')).toBeNull();
      expect(document.getElementById('watch-header-credits-btn')).toBeNull();
      const hiddenOrbitBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
      expect(hiddenOrbitBtn).not.toBeNull();
      expect(hiddenOrbitBtn!.classList.contains('hidden')).toBe(true);
      expect(hiddenOrbitBtn!.classList.contains('inline-flex')).toBe(false);
      expect(hiddenOrbitBtn!.innerHTML).toBe('');
      expect(hiddenOrbitBtn!.onclick).toBeNull();
      app.togglePlanetView();
      expect(document.getElementById('orbit-view-actions')!.getAttribute('aria-hidden')).toBe('false');
      (document.getElementById('orbit-show-ui-btn') as HTMLButtonElement).click();
      expect(app.state.planetView).toBe(false);
      app.openAccountModal('launcher');
      expect(document.getElementById('ln-open-credits-btn')).toBeNull();
      expect(document.getElementById('modal-root')?.textContent).not.toContain('VERA20K Credits & Contributors');
      app.closeModal();
      app.openCommandPalette();
      const hiddenCmdBtns = [...document.querySelectorAll<HTMLButtonElement>('#cmd-list [data-cmd-pos]')];
      expect(hiddenCmdBtns.some((b) => b.textContent?.includes('Orbital Credits Roll'))).toBe(false);
      app.closeModal();

      // Enable Credits UI to verify all wiring remains intact in code
      app.setCreditsUiEnabled(true);
      app.setTopSection('multiplayer', 'watch');

      // 1. Empty Watch Live state embeds the Orbital Credits showcase & Replays shortcut inside the single empty panel box
      const emptyPanel = document.getElementById('watch-empty-panel');
      const creditsShowcase = document.getElementById('watch-credits-showcase');
      expect(emptyPanel).not.toBeNull();
      expect(emptyPanel!.classList.contains('floating-glass')).toBe(true);
      expect(creditsShowcase).not.toBeNull();
      expect(emptyPanel!.contains(creditsShowcase)).toBe(true);
      expect(creditsShowcase!.classList.contains('floating-glass')).toBe(false);
      expect(document.querySelectorAll('#main-stage .floating-glass').length).toBe(1);
      expect(document.getElementById('watch-open-credits-btn')).not.toBeNull();
      expect(document.getElementById('watch-open-replays-btn')).not.toBeNull();
      expect(document.getElementById('watch-header-credits-btn')).not.toBeNull();
      assertNoDuplicateIds('empty watch live unified panel (connected)');

      // Background renderAll() while staying on Watch Live keeps the current 6 spotlight cards steady,
      // while clicking Refresh or leaving & returning to Watch Live draws a fresh random spotlight.
      const readWatchSpotlight = () =>
        Array.from(document.querySelectorAll('#watch-credits-showcase .grid > div > div:first-child')).map(
          (el) => el.textContent?.trim() || ''
        );
      const spotlightBeforePoll = readWatchSpotlight();
      expect(spotlightBeforePoll.length).toBe(6);
      app.renderAll();
      expect(readWatchSpotlight()).toEqual(spotlightBeforePoll);

      let randSeed = 12345;
      const randomSpy = vi.spyOn(Math, 'random').mockImplementation(() => {
        randSeed = (Math.imul(1664525, randSeed) + 1013904223) >>> 0;
        return randSeed / 0x100000000;
      });
      try {
        document.getElementById('watch-empty-refresh')!.click();
        const spotlightAfterRefresh = readWatchSpotlight();
        expect(spotlightAfterRefresh.length).toBe(6);
        expect(spotlightAfterRefresh).not.toEqual(spotlightBeforePoll);
        // Controls stay wired after Refresh re-render
        expect(document.getElementById('watch-open-credits-btn')).not.toBeNull();

        app.setTopSection('replays', 'replays');
        app.setTopSection('multiplayer', 'watch');
        const spotlightAfterRevisit = readWatchSpotlight();
        expect(spotlightAfterRevisit.length).toBe(6);
        expect(spotlightAfterRevisit).not.toEqual(spotlightAfterRefresh);
      } finally {
        randomSpy.mockRestore();
      }

      // Signed-out empty Watch Live also keeps sign-in/guest actions and credits inside the single panel
      app.state.online.connected = false;
      app.setTopSection('multiplayer', 'watch');
      const signedOutPanel = document.getElementById('watch-empty-panel');
      expect(signedOutPanel).not.toBeNull();
      expect(signedOutPanel!.contains(document.getElementById('watch-empty-signin'))).toBe(true);
      expect(signedOutPanel!.contains(document.getElementById('watch-empty-guest'))).toBe(true);
      expect(signedOutPanel!.contains(document.getElementById('watch-credits-showcase'))).toBe(true);
      expect(document.querySelectorAll('#main-stage .floating-glass').length).toBe(1);
      assertNoDuplicateIds('empty watch live unified panel (signed out)');
      app.state.online.connected = true;
      app.setTopSection('multiplayer', 'watch');

      document.getElementById('watch-open-credits-btn')!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      expect(document.body.classList.contains('credits-roll-active')).toBe(true);
      expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('hrusten');
      expect(document.getElementById('credits-roll-overlay')?.textContent).toContain('Ares Contributors');
      app.closeCreditsRoll();
      expect(app.creditsRollController.isOpen()).toBe(false);

      // Replays shortcut jumps cleanly to Replays
      document.getElementById('watch-open-replays-btn')!.click();
      expect(app.state.topSection).toBe('replays');
      expect(app.state.subTab).toBe('replays');

      // 2. Orbit View exposes #orbit-credits-btn with proper aria-hidden toggling and #orbit-show-ui-btn exit
      const orbitActions = document.getElementById('orbit-view-actions')!;
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');
      app.togglePlanetView();
      expect(app.state.planetView).toBe(true);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('false');
      const orbitCreditsBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
      expect(orbitCreditsBtn).not.toBeNull();
      orbitCreditsBtn!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');

      // Opening a modal (e.g. Command Palette) while credits are open closes credits cleanly first
      app.openCommandPalette();
      expect(app.creditsRollController.isOpen()).toBe(false);
      app.closeModal();

      expect(orbitActions.getAttribute('aria-hidden')).toBe('false');
      (document.getElementById('orbit-show-ui-btn') as HTMLButtonElement).click();
      expect(app.state.planetView).toBe(false);
      expect(orbitActions.getAttribute('aria-hidden')).toBe('true');

      // 3. Settings -> Launcher tab exposes #ln-open-credits-btn
      app.openAccountModal('launcher');
      const settingsCreditsBtn = document.getElementById('ln-open-credits-btn') as HTMLButtonElement | null;
      expect(settingsCreditsBtn).not.toBeNull();
      settingsCreditsBtn!.click();
      expect(document.getElementById('modal-root')?.classList.contains('hidden')).toBe(true);
      expect(app.creditsRollController.isOpen()).toBe(true);

      // syncMenuMusicState propagates music mute changes to open credits HUD
      app.state.engine.menuMusicEnabled = false;
      app.syncMenuMusicState();
      expect(document.getElementById('credits-music-toggle')?.textContent).toContain('Play Score');
      app.state.engine.menuMusicEnabled = true;
      app.syncMenuMusicState();
      app.closeCreditsRoll();

      // 4. Command Palette includes the Orbital Credits Roll action
      app.openCommandPalette();
      const cmdBtns = [...document.querySelectorAll<HTMLButtonElement>('#cmd-list [data-cmd-pos]')];
      const creditsCmd = cmdBtns.find((b) => b.textContent?.includes('Orbital Credits Roll'));
      expect(creditsCmd).toBeTruthy();
      creditsCmd!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      app.closeCreditsRoll();

      // 5. Non-empty Watch Live still offers #watch-header-credits-btn
      app.state.online.liveMatches = [
        {
          match_id: 'live-1',
          name: 'Pro 1v1',
          map_name: 'Heck Freeze Over',
          players: ['Alpha', 'Beta'],
          watchers: 2,
          max_watchers: 16,
          delay_seconds: 120,
        } as any,
      ];
      app.setTopSection('multiplayer', 'watch');
      expect(document.getElementById('watch-empty-panel')).toBeNull();
      expect(document.getElementById('watch-credits-showcase')).toBeNull();
      const headerCreditsBtn = document.getElementById('watch-header-credits-btn') as HTMLButtonElement | null;
      expect(headerCreditsBtn).not.toBeNull();
      headerCreditsBtn!.click();
      expect(app.creditsRollController.isOpen()).toBe(true);
      app.closeCreditsRoll();
    } finally {
      app.setCreditsUiEnabled(false);
      app.closeCreditsRoll();
      app.closeModal();
      if (app.state.planetView) app.togglePlanetView();
      app.state.online.liveMatches = prevMatches;
      app.state.online.connected = false;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('excludes multi-player, single-player, generated, and mislabeled maps from Quick Match pairing and showcase, and clears stale localMapPath', async () => {
    const prevMaps = app.state.localMaps;
    const prevHd = app.state.hdPreviews;
    const prevRoomMap = app.state.online.room.localMapPath;
    const prevProbe = app.state.online.room.localMapProbe;
    const prevProbeMode = app.state.online.room.localMapProbeModeId;
    const prevInRoom = app.state.online.room.inRoom;
    const prevIsHost = app.state.online.room.isHost;
    const prevIsQm = app.state.online.room.isQuickMatch;
    const prevPaired = app.state.online.qm.paired;
    const prevConnected = app.state.online.connected;
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevSkirmishMap = app.state.skirmish.mapPath;
    const prevCardPreviews = app.state.mapCardPreviews;
    const prevTauri = mocks.isTauriRuntime.getMockImplementation();
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = true;
      app.state.engine.veraBin = '/usr/local/bin/vera20k';
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      app.state.online.room.localMapPath = '/maps/stale-custom.map';
      app.state.skirmish.mapPath = '/maps/shitpostXL.map';
      app.state.online.qm.paired = {
        seed: 0,
        host: { name: 'Halvor', country: 0, color: 2 },
        guest: { name: 'Kironix', country: 1, color: 3 },
      };
      app.state.localMaps = [
        {
          name: '(Kecodon)(Evilneon)(rm0)(MCP) shitpostXL',
          filename: '(Kecodon)(Evilneon)(rm0)(MCP)_shitpostXL.map',
          path: '/maps/shitpostXL.map',
          theater: 'Temperate',
          maxPlayers: 5,
          sizeBytes: 615_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: false,
        },
        {
          name: 'ZDepth Occlusion Fixture',
          filename: 'zdepth.map',
          path: '/ra2/zdepth.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 12_000,
          modifiedEpochMs: 1,
          source: 'retail-loose',
          quickMatchEligible: false,
        },
        {
          name: 'Random 2P',
          filename: 'gen2p.yrm',
          path: '/gen/gen2p.yrm',
          theater: 'Snow',
          maxPlayers: 2,
          sizeBytes: 50_000,
          modifiedEpochMs: 1,
          source: 'generated',
          quickMatchEligible: false,
        },
        {
          name: '[2] Ancient Dune',
          filename: '2_Ancient_Dune.map',
          path: '/maps/2_Ancient_Dune.map',
          theater: 'Desert',
          maxPlayers: 2,
          sizeBytes: 98_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];

      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBe('/maps/2_Ancient_Dune.map');

      // When zero eligible local 2P maps exist, stale rm.localMapPath is cleared cleanly AND
      // publishHostOptions(true) must NOT fall back to skirmish.mapPath, localMaps[0], or non-QM matches.
      app.state.localMaps = [
        ...app.state.localMaps.slice(0, 3),
        {
          name: '[4] Official Tournament Map B',
          filename: '4_Official_Tournament_Map_B.map',
          path: '/maps/4_tournament.map',
          theater: 'Temperate',
          maxPlayers: 4,
          sizeBytes: 120_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: false,
        },
      ];
      mocks.probeRoomMap.mockClear();
      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBeNull();
      await app.publishHostOptions(true);
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(mocks.probeRoomMap).not.toHaveBeenCalled();

      // Showcase live-eviction: when a mislabeled 2P candidate finishes async HD rendering with 5 spawn pins,
      // qmShowcaseHdUnsub refreshes the showcase DOM and drops it from the rendered pool.
      app.state.online.room.inRoom = false;
      app.state.online.room.isQuickMatch = false;
      app.state.hdPreviews = {};
      app.state.mapCardPreviews = {};
      app.state.hdPreviewFailed.clear();
      app.state.qm.poolIndex = 0;
      const mislabeledPath = '/maps/mislabeled_5p_as_2p.map';
      app.state.localMaps = [
        {
          name: '(AAA) Mislabeled 5P',
          filename: 'mislabeled_5p_as_2p.map',
          path: mislabeledPath,
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 600_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
        {
          name: '[2] Ancient Dune',
          filename: '2_Ancient_Dune.map',
          path: '/maps/2_Ancient_Dune.map',
          theater: 'Desert',
          maxPlayers: 2,
          sizeBytes: 98_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];
      let resolveMislabeled!: (v: {
        sha256: string;
        dataUrl: string;
        markers: { n: number; x: number; y: number }[];
        cached: boolean;
      }) => void;
      mocks.renderMapPreview.mockImplementation(
        (_bin?: string, _ra2?: string, mapPath?: string) => {
          if (mapPath === mislabeledPath) {
            return new Promise((resolve) => {
              resolveMislabeled = resolve;
            });
          }
          return Promise.resolve({
            sha256: '2'.repeat(64),
            dataUrl: 'data:image/png;base64,DUNE2P',
            markers: [
              { n: 1, x: 20, y: 30 },
              { n: 2, x: 80, y: 70 },
            ],
            cached: true,
          });
        }
      );

      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-pool-showcase')?.textContent).toContain('(AAA) Mislabeled 5P');

      resolveMislabeled({
        sha256: '5'.repeat(64),
        dataUrl: 'data:image/png;base64,FIVEP',
        markers: [
          { n: 1, x: 10, y: 30 },
          { n: 2, x: 90, y: 60 },
          { n: 3, x: 12, y: 45 },
          { n: 4, x: 10, y: 70 },
          { n: 5, x: 12, y: 60 },
        ],
        cached: false,
      });
      await flushAsync();

      const updatedShowcaseText = document.getElementById('qm-pool-showcase')?.textContent ?? '';
      expect(updatedShowcaseText).not.toContain('(AAA) Mislabeled 5P');
      expect(updatedShowcaseText).toContain('[2] Ancient Dune');

      // Evicting the last remaining local 2P candidate falls back cleanly to the featured 1v1 pool.
      app.state.localMaps = [
        {
          name: '(BBB) Only Mislabeled',
          filename: 'only_mislabeled.map',
          path: '/maps/only_mislabeled.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 300_000,
          modifiedEpochMs: 1,
          source: 'vera-maps',
          quickMatchEligible: true,
        },
      ];
      app.state.hdPreviews = {};
      app.state.hdPreviewFailed.clear();
      app.state.qm.poolIndex = 0;
      let resolveOnly!: (v: {
        sha256: string;
        dataUrl: string;
        markers: { n: number; x: number; y: number }[];
        cached: boolean;
      }) => void;
      mocks.renderMapPreview.mockImplementationOnce(
        () => new Promise((resolve) => {
          resolveOnly = resolve;
        })
      );
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-pool-showcase')?.textContent).toContain('(BBB) Only Mislabeled');
      resolveOnly({
        sha256: '6'.repeat(64),
        dataUrl: 'data:image/png;base64,SIXP',
        markers: [
          { n: 1, x: 10, y: 10 },
          { n: 2, x: 20, y: 20 },
          { n: 3, x: 30, y: 30 },
          { n: 4, x: 40, y: 40 },
        ],
        cached: false,
      });
      await flushAsync();
      const fallbackText = document.getElementById('qm-pool-showcase')?.textContent ?? '';
      expect(fallbackText).not.toContain('(BBB) Only Mislabeled');
      expect(fallbackText.length).toBeGreaterThan(0);
    } finally {
      mocks.renderMapPreview.mockReset();
      if (prevTauri) mocks.isTauriRuntime.mockImplementation(prevTauri);
      else mocks.isTauriRuntime.mockReturnValue(false);
      app.state.online.connected = prevConnected;
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.skirmish.mapPath = prevSkirmishMap;
      app.state.localMaps = prevMaps;
      app.state.hdPreviews = prevHd;
      app.state.mapCardPreviews = prevCardPreviews;
      app.state.online.room.inRoom = prevInRoom;
      app.state.online.room.localMapPath = prevRoomMap;
      app.state.online.room.localMapProbe = prevProbe;
      app.state.online.room.localMapProbeModeId = prevProbeMode;
      app.state.online.room.isHost = prevIsHost;
      app.state.online.room.isQuickMatch = prevIsQm;
      app.state.online.qm.paired = prevPaired;
    }
  });

  it('resolveRoomRandomPicksBeforeStart excludes banned countries and re-rolls banned seats before start', () => {
    const prevSeats = app.state.activeRoom.seats;
    const prevBans = { ...app.state.activeRoom.options.bans };
    const prevInRoom = app.state.online.room.inRoom;
    const prevEdition = app.state.online.room.roomEdition;
    try {
      app.state.online.room.inRoom = true;
      app.state.online.room.roomEdition = 'yr';
      app.state.activeRoom.options.bans = { yuri: true, france: true, spy: false, stolenTech: false };

      for (let trial = 0; trial < 30; trial++) {
        app.state.activeRoom.seats = [
          { id: 'h1', name: 'Host', isHost: true, isMe: true, isAi: false, os: 20, badge: '', team: 0, country: 'Random', colorIdx: 0, start: 0, ready: true },
          { id: 'h2', name: 'Guest1', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 1, country: 'Yuri', colorIdx: 1, start: 0, ready: true },
          { id: 'h3', name: 'Guest2', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 1, country: 'France', colorIdx: 2, start: 0, ready: true },
          { id: 'h4', name: 'Guest3', isHost: false, isMe: false, isAi: false, os: 20, badge: '', team: 0, country: 'America', colorIdx: 3, start: 0, ready: true },
        ];
        expect(app.resolveRoomRandomPicksBeforeStart()).toBe(true);
        for (const s of app.state.activeRoom.seats) {
          expect(s.country).not.toBe('Random');
          expect(s.country).not.toBe('Yuri');
          expect(s.country).not.toBe('France');
        }
        expect(app.state.activeRoom.seats[3].country).toBe('America');
        const payload = app.buildHostOptionsPayload() as {
          launch: { humans: { slot: { country_random: boolean } }[] };
        };
        expect(payload.launch.humans.every((h) => h.slot.country_random === false)).toBe(true);
      }
    } finally {
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.options.bans = prevBans;
      app.state.online.room.inRoom = prevInRoom;
      app.state.online.room.roomEdition = prevEdition;
    }
  });

  it('syncGuestMapAndReady probes official retail MIX maps directly and preserves official flag on handover', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      mocks.downloadRoomMap.mockClear();
      mocks.probeRoomMap.mockClear();
      mocks.sendLobbyCommand.mockClear();
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = null;
      app.state.online.room.localMapProbe = null;
      app.state.online.room.roomProbe = null;

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      const rulesDigest = 'c'.repeat(64);
      const pinDigest = 'd'.repeat(64);
      app.state.online.room.officialRuleset = {
        version: 'yr-1.001-v1',
        source_sha256: pinDigest,
        byte_length: 100,
        files: [{ name: 'rulesmd.ini', byte_length: 10, source_sha256: pinDigest }, null, null, null, null],
      };
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: '',
        byteLength: 123456,
        maxStartWaypoints: 8,
        displayName: 'HECK.MAP',
        mapFileName: 'HECK.MAP',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      });

      const hostOptions = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'HECK.MAP',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: 'Heck Freezes Over',
          player_capacity: 8,
          official: true,
          byte_length: 123456,
          digest: 'orig-mix-digest-123',
          source_sha256: sha,
          effective_digest: eff,
        },
      };

      await app.syncGuestMapAndReady(7, hostOptions);

      expect(mocks.downloadRoomMap).not.toHaveBeenCalled();
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'HECK.MAP',
        1,
        { official_ruleset: app.state.online.room.officialRuleset, options: hostOptions }
      );
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.online.room.officialMapFileName).toBe('HECK.MAP');
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'map_status',
        expect.objectContaining({
          status: 1,
          revision: 7,
          map_digest: sha,
          effective_map_digest: eff,
          official_rules_version: 'yr-1.001-v1',
          official_rules_digest: pinDigest,
        })
      );
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({
          ready: true,
          revision: 7,
          rules_digest: rulesDigest,
          official_rules_version: 'yr-1.001-v1',
          official_rules_digest: pinDigest,
        })
      );

      // On host handover, buildHostOptionsPayload preserves official: true, digest, display_name, and HECK.MAP.
      app.state.online.room.hostOptions = hostOptions;
      app.state.online.room.isHost = true;
      const republished = app.buildHostOptionsPayload() as {
        launch: { selected_map_file: string };
        map_metadata: { official: boolean; digest: string; display_name: string };
      };
      expect(republished.launch.selected_map_file).toBe('HECK.MAP');
      expect(republished.map_metadata.official).toBe(true);
      expect(republished.map_metadata.digest).toBe('orig-mix-digest-123');
      expect(republished.map_metadata.display_name).toBe('Heck Freezes Over');
    } finally {
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('preserves Classic RA2 room edition, mode override file, and Yuri exclusion across hydration and handover', () => {
    expect(
      detectRoomEdition({ version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] }, null)
    ).toBe('ra2');
    expect(
      detectRoomEdition({ version: 'yr-1.001-v1', files: [{ name: 'rulesmd.ini' }] }, null)
    ).toBe('yr');
    expect(detectRoomEdition(null, { override_file: 'MPBattle.ini' })).toBe('ra2');
    expect(resolveOnlineGameModeForEdition(1, null, 'ra2').override_file).toBe('MPBattle.ini');
    expect(resolveOnlineGameModeForEdition(2, null, 'ra2').allies_allowed).toBe(true);

    const prevRoom = { ...app.state.online.room };
    const prevSeats = app.state.activeRoom.seats;
    const prevModeId = app.state.activeRoom.modeId;
    const prevGameModeId = app.state.activeRoom.gameModeId;
    try {
      app.state.online.room.inRoom = true;
      app.state.online.room.officialRuleset = {
        version: 'ra2-1.006-v1',
        files: [{ name: 'rules.ini' }],
      };
      app.hydrateActiveRoomFromHostOptions(3, {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'TN02T2.MAP',
          humans: [
            { name: 'Host', role: { Player: { group: 0 } }, slot: { country: 0, country_random: false, color_index: 0, color_random: false, start_position: 'Auto', team: 'None' } },
            { name: 'Guest', role: { Player: { group: 0 } }, slot: { country: 9, country_random: false, color_index: 1, color_random: false, start_position: 'Auto', team: 'None' } },
          ],
          opponents: [],
          options: { game_speed: 0, starting_credits: 10000 },
        },
        map_metadata: { display_name: 'Tour of Egypt', official: true },
      });
      expect(app.state.online.room.roomEdition).toBe('ra2');
      // Re-rolls Yuri (index 9) out of Classic RA2 seats
      expect(app.resolveRoomRandomPicksBeforeStart()).toBe(true);
      expect(app.state.activeRoom.seats[1].country).not.toBe('Yuri');
      const payload = app.buildHostOptionsPayload() as {
        launch: { mode: { override_file: string } };
      };
      expect(payload.launch.mode.override_file).toBe('MPBattle.ini');
    } finally {
      Object.assign(app.state.online.room, prevRoom);
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.modeId = prevModeId;
      app.state.activeRoom.gameModeId = prevGameModeId;
    }
  });

  it('serializes, hydrates, and clears upgrade_crate_limit and extra_upgrade_crates cleanly', () => {
    expect(normalizeUpgradeCrateLimit(0)).toBe(0);
    expect(normalizeUpgradeCrateLimit(1)).toBe(0);
    expect(normalizeUpgradeCrateLimit(2)).toBe(2);
    expect(normalizeUpgradeCrateLimit(1024)).toBe(1024);
    expect(normalizeUpgradeCrateLimit(1025)).toBe(0);
    expect(normalizeUpgradeCrateLimit('16')).toBe(16);

    const prevLimit = app.state.activeRoom.options.upgradeCrateLimit;
    const prevExtra = app.state.activeRoom.options.extraUpgradeCrates;
    const prevQm = app.state.online.room.isQuickMatch;
    try {
      app.state.online.room.isQuickMatch = false;
      app.state.activeRoom.options.upgradeCrateLimit = 0;
      app.state.activeRoom.options.extraUpgradeCrates = false;
      let opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect('upgrade_crate_limit' in opts).toBe(false);
      expect('extra_upgrade_crates' in opts).toBe(false);

      app.state.activeRoom.options.upgradeCrateLimit = 16;
      app.state.activeRoom.options.extraUpgradeCrates = true;
      opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect(opts.upgrade_crate_limit).toBe(16);
      expect(opts.extra_upgrade_crates).toBe(true);

      // Quick Match omits both VERA crate switches
      app.state.online.room.isQuickMatch = true;
      opts = (
        app.buildHostOptionsPayload() as { launch: { options: Record<string, unknown> } }
      ).launch.options;
      expect('upgrade_crate_limit' in opts).toBe(false);
      expect('extra_upgrade_crates' in opts).toBe(false);

      // Hydrating from incoming room options restores both values
      app.state.online.room.isQuickMatch = false;
      app.hydrateActiveRoomFromHostOptions(9, {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          humans: [],
          opponents: [],
          options: { game_speed: 0, upgrade_crate_limit: 64, extra_upgrade_crates: true },
        },
        map_metadata: { display_name: 'Heck' },
      });
      expect(app.state.activeRoom.options.upgradeCrateLimit).toBe(64);
      expect(app.state.activeRoom.options.extraUpgradeCrates).toBe(true);
    } finally {
      app.state.activeRoom.options.upgradeCrateLimit = prevLimit;
      app.state.activeRoom.options.extraUpgradeCrates = prevExtra;
      app.state.online.room.isQuickMatch = prevQm;
    }
  });

  it('rejects untrusted remote official map paths, handles official->custom same-SHA switches, and syncs handover before async probe', async () => {
    expect(isSafeBareLogicalMapName('XMP03T4.MAP')).toBe(true);
    expect(isSafeBareLogicalMapName('BayOPigs.mmx')).toBe(true);
    for (const bad of [
      '',
      ' ',
      '../secret.map',
      '/etc/passwd',
      '\\\\attacker\\share\\evil.map',
      'C:evil.map',
      'spawnmap.ini',
      'SPAWNMAP.INI',
      'CON',
      'NUL.map',
      'COM1',
      'LPT9.map',
      'bad\x00.map',
    ]) {
      expect(isSafeBareLogicalMapName(bad)).toBe(false);
    }

    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = false;
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = null;
      app.state.online.room.localMapProbe = null;
      app.state.online.room.roomProbe = null;

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      const rulesDigest = 'c'.repeat(64);
      const pinDigest = 'd'.repeat(64);
      app.state.online.room.officialRuleset = {
        version: 'yr-1.001-v1',
        source_sha256: pinDigest,
        byte_length: 100,
        files: [{ name: 'rulesmd.ini', byte_length: 10, source_sha256: pinDigest }, null, null, null, null],
      };

      // 1. Untrusted remote UNC/path in selected_map_file or display_name must never be passed to probeRoomMap
      mocks.probeRoomMap.mockClear();
      mocks.downloadRoomMap.mockClear();
      mocks.downloadRoomMap.mockRejectedValueOnce(new Error('not found'));
      const evilOpts = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          selected_map_file: '\\\\attacker\\share\\evil.map',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: '/etc/passwd',
          official: true,
          source_sha256: sha,
          effective_digest: eff,
        },
      };
      app.hydrateActiveRoomFromHostOptions(1, evilOpts);
      expect(app.state.online.room.officialMapFileName).toBeNull();
      await app.syncGuestMapAndReady(1, evilOpts);
      expect(mocks.probeRoomMap).not.toHaveBeenCalled();
      expect(mocks.downloadRoomMap).toHaveBeenCalledWith('/bin/vera20k', sha, 'custom.map');
      mocks.downloadRoomMap.mockClear();

      // 2. Synchronous hydration sets officialMapFileName before async syncGuestMapAndReady finishes (handover-safe)
      const officialOpts = {
        launch: {
          mode: { id: 1, class: 'Battle', override_file: 'MPBattleMD.ini' },
          selected_map_file: 'XMP03T4.MAP',
          humans: [],
          opponents: [],
          options: { game_speed: 0 },
        },
        map_metadata: {
          display_name: 'Official MIX',
          official: true,
          digest: 'mix-digest-42',
          source_sha256: sha,
          effective_digest: eff,
        },
      };
      app.hydrateActiveRoomFromHostOptions(2, officialOpts);
      expect(app.state.online.room.officialMapFileName).toBe('XMP03T4.MAP');
      expect(app.state.online.room.localMapPath).toBeNull();

      // Simulate completed official probe, then switching to official: false with the SAME SHA-256
      app.state.online.room.localMapProbe = {
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: '',
        byteLength: 1000,
        maxStartWaypoints: 4,
        displayName: 'XMP03T4.MAP',
        mapFileName: 'XMP03T4.MAP',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      };
      app.state.online.room.localMapProbeModeId = 1;

      const customSameShaOpts = {
        ...officialOpts,
        map_metadata: { ...officialOpts.map_metadata, official: false },
      };
      mocks.downloadRoomMap.mockResolvedValueOnce({ path: '/cache/same-sha.map', sha256: sha });
      mocks.probeRoomMap.mockResolvedValue({
        version: '0.4.8:abc',
        rulesDigest,
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: 'custom-digest',
        byteLength: 1000,
        maxStartWaypoints: 4,
        displayName: 'same-sha.map',
        mapFileName: 'same-sha.map',
        officialRulesVersion: 'yr-1.001-v1',
        officialRulesDigest: pinDigest,
      });
      mocks.sendLobbyCommand.mockClear();

      app.hydrateActiveRoomFromHostOptions(3, customSameShaOpts);
      expect(app.state.online.room.officialMapFileName).toBeNull();
      await app.syncGuestMapAndReady(3, customSameShaOpts);
      expect(mocks.downloadRoomMap).toHaveBeenCalledTimes(1);
      expect(app.state.online.room.localMapPath).toBe('/cache/same-sha.map');
      expect(mocks.sendLobbyCommand).toHaveBeenCalledWith(
        'ready',
        expect.objectContaining({ ready: true, revision: 3, official_rules_version: 'yr-1.001-v1' })
      );
    } finally {
      mocks.probeRoomMap.mockReset();
      mocks.downloadRoomMap.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('ensureHostMapProbed passes room pin for RA2 edition and publishHostOptions aborts on probe failure', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.roomEdition = 'ra2';
      app.state.online.room.localMapPath = null;
      app.state.online.room.officialMapFileName = 'BayOPigs.mmx';
      app.state.online.room.localMapProbe = null;
      app.state.online.room.localMapProbeModeId = null;
      const pin = {
        version: 'ra2-1.006-v1',
        source_sha256: 'd'.repeat(64),
        byte_length: 100,
        files: [{ name: 'rules.ini', byte_length: 10, source_sha256: 'd'.repeat(64) }, null, null, null, null],
      };
      const prevOpts = {
        launch: { mode: { id: 1, class: 'Battle', override_file: 'MPBattle.ini' }, selected_map_file: 'BayOPigs.mmx' },
        map_metadata: { official: true, display_name: 'Bay of Pigs', digest: 'orig-dig' },
      };
      app.state.online.room.officialRuleset = pin;
      app.state.online.room.hostOptions = prevOpts;

      // Probe failure must stop publishHostOptions instead of sending source_sha256: 0000...
      mocks.probeRoomMap.mockRejectedValueOnce(new Error('probe failed'));
      mocks.sendLobbyCommand.mockClear();
      await app.publishHostOptions(false);
      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'BayOPigs.mmx',
        expect.any(Number),
        { official_ruleset: pin, options: prevOpts }
      );
      expect(mocks.sendLobbyCommand).not.toHaveBeenCalledWith('options', expect.anything());
    } finally {
      mocks.probeRoomMap.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('filters Classic RA2 modes (no Team Game id 9), honors RA2 FFA allies_allowed, and clears residual bans in Quick Match', () => {
    const ra2Modes = getAvailableOnlineModesForEdition(null, 'ra2');
    expect(ra2Modes.some((m) => m.id === 9)).toBe(false);
    expect(ra2Modes.some((m) => m.id === 3)).toBe(false);
    expect(ra2Modes.find((m) => m.id === 2)?.allies_allowed).toBe(true);

    const prevRoom = { ...app.state.online.room };
    const prevOptions = structuredClone(app.state.activeRoom.options);
    const prevSeats = app.state.activeRoom.seats;
    const prevModeId = app.state.activeRoom.modeId;
    const prevGameModeId = app.state.activeRoom.gameModeId;
    const prevTeamsCount = app.state.activeRoom.teamsCount;
    const prevPaired = app.state.online.qm.paired;
    try {
      // Classic RA2 Free For All preserves allies_allowed switches and explicit teams
      app.state.online.room.inRoom = true;
      app.state.online.room.isQuickMatch = false;
      app.state.online.room.officialRuleset = { version: 'ra2-1.006-v1', files: [{ name: 'rules.ini' }] };
      app.hydrateActiveRoomFromHostOptions(4, {
        launch: {
          mode: { id: 2, class: 'FreeForAll', override_file: 'MPFreeForAll.ini', allies_allowed: true, must_ally: false },
          selected_map_file: 'BayOPigs.mmx',
          humans: [
            { name: 'Host', role: { Player: { group: 0 } }, slot: { country: 0, country_random: false, color_index: 0, color_random: false, start_position: 'Auto', team: { Team: 0 } } },
            { name: 'Guest', role: { Player: { group: 0 } }, slot: { country: 1, country_random: false, color_index: 1, color_random: false, start_position: 'Auto', team: { Team: 1 } } },
          ],
          opponents: [],
          options: { game_speed: 0, ally_change_allowed: true, build_off_ally: true },
        },
        map_metadata: { display_name: 'Bay of Pigs', official: true },
      });
      expect(app.state.activeRoom.teamsCount).toBe(2);
      const ra2FfaPayload = app.buildHostOptionsPayload() as {
        launch: {
          mode: { override_file: string; allies_allowed: boolean };
          options: { ally_change_allowed: boolean; build_off_ally: boolean };
        };
      };
      expect(ra2FfaPayload.launch.mode.override_file).toBe('MPFreeForAll.ini');
      expect(ra2FfaPayload.launch.mode.allies_allowed).toBe(true);
      expect(ra2FfaPayload.launch.options.ally_change_allowed).toBe(true);
      expect(ra2FfaPayload.launch.options.build_off_ally).toBe(true);

      // Quick Match clears residual custom-room bans/crates/edition and never sets country_random: true on Yuri/France
      app.state.activeRoom.options.bans = { yuri: true, france: true, spy: true, stolenTech: true };
      app.state.activeRoom.options.upgradeCrateLimit = 16;
      app.state.activeRoom.options.extraUpgradeCrates = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      app.state.online.qm.paired = {
        seed: 99,
        host: { name: 'Host', country: 9, color: 0 },
        guest: { name: 'Guest', country: 2, color: 1 },
      };
      app.applyResolvedQuickMatchSetup();
      expect(app.state.activeRoom.options.bans).toEqual({
        yuri: false,
        france: false,
        spy: false,
        stolenTech: false,
      });
      expect(app.state.activeRoom.options.upgradeCrateLimit).toBe(0);
      expect(app.state.activeRoom.options.extraUpgradeCrates).toBe(false);
      expect(app.state.online.room.roomEdition).toBe('yr');
      expect(app.state.online.room.officialMapFileName).toBeNull();
      const qmPayload = app.buildHostOptionsPayload() as {
        launch: { humans: { slot: { country: number; country_random: boolean } }[] };
      };
      expect(qmPayload.launch.humans[0].slot.country).toBe(9);
      expect(qmPayload.launch.humans[0].slot.country_random).toBe(false);
      expect(qmPayload.launch.humans[1].slot.country).toBe(2);
      expect(qmPayload.launch.humans[1].slot.country_random).toBe(false);
    } finally {
      Object.assign(app.state.online.room, prevRoom);
      app.state.activeRoom.options = prevOptions;
      app.state.activeRoom.seats = prevSeats;
      app.state.activeRoom.modeId = prevModeId;
      app.state.activeRoom.gameModeId = prevGameModeId;
      app.state.activeRoom.teamsCount = prevTeamsCount;
      app.state.online.qm.paired = prevPaired;
    }
  });

  it('picks from engine-probed official retail 2P Quick Match maps and publishes probe.mapDigest for in-game WOL parity', async () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevBin = app.state.engine.veraBin;
    const prevRa2 = app.state.engine.ra2Dir;
    const prevProbe = app.state.engine.liveProbeJson;
    const prevLocalMaps = [...app.state.localMaps];
    const prevConn = app.state.online.connected;
    const prevRoom = { ...app.state.online.room };
    const prevPaired = app.state.online.qm.paired;
    const prevSeats = [...app.state.activeRoom.seats];
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.engine.veraBin = '/bin/vera20k';
      app.state.engine.ra2Dir = '/game/ra2';
      app.state.online.connected = true;
      app.state.engine.liveProbeJson = {
        version: '0.4.8:abc',
        rules_digest: 'r'.repeat(64),
        quick_match_maps: [
          { file: 'XMP29U2.MAP', name: 'Urban Rush (2)' },
          { file: 'XMP02T2.MAP', name: 'Dustbowl (2)' },
        ],
      };
      // Even with a loose custom 2P map on disk, Quick Match prefers the official retail pool.
      app.state.localMaps = [
        {
          name: 'Custom Loose 2P',
          filename: 'custom2p.map',
          path: '/maps/custom2p.map',
          theater: 'Temperate',
          maxPlayers: 2,
          sizeBytes: 90_000,
          modifiedEpochMs: 1,
          source: 'custom',
          quickMatchEligible: true,
        },
      ];
      app.state.online.room.inRoom = true;
      app.state.online.room.isHost = true;
      app.state.online.room.isQuickMatch = true;
      // Stale previous-room metadata for a different official map must NOT leak onto the picked QM map.
      app.state.online.room.hostOptions = {
        launch: { selected_map_file: 'XMP03T4.MAP' },
        map_metadata: { official: true, display_name: 'Anytown, Amerika (2-4)', digest: 'stale-digest' },
      };
      app.state.online.qm.paired = {
        seed: 42, // 42 % 2 === 0 -> XMP29U2.MAP
        host: { name: 'LauncherHost', country: 0, color: 0 },
        guest: { name: 'WolGuest', country: 8, color: 1 },
      };

      app.applyResolvedQuickMatchSetup();
      expect(app.state.online.room.localMapPath).toBeNull();
      expect(app.state.online.room.officialMapFileName).toBe('XMP29U2.MAP');

      const sha = 'a'.repeat(64);
      const eff = 'b'.repeat(64);
      mocks.probeRoomMap.mockResolvedValueOnce({
        version: '0.4.8:abc',
        rulesDigest: 'r'.repeat(64),
        sourceSha256: sha,
        effectiveDigest: eff,
        mapDigest: 'oq62Q/p53TRlELkqP5Vwc/W87kk=',
        byteLength: 83573,
        maxStartWaypoints: 2,
        displayName: 'XMP29U2.MAP',
        mapFileName: 'XMP29U2.MAP',
        officialRulesVersion: '',
        officialRulesDigest: '',
      });
      mocks.sendLobbyCommand.mockResolvedValueOnce({ events: [] });
      mocks.uploadRoomMap.mockClear();

      await app.publishHostOptions(true);

      expect(mocks.probeRoomMap).toHaveBeenCalledWith(
        '/bin/vera20k',
        '/game/ra2',
        app.state.user.activeMod,
        'XMP29U2.MAP',
        1
      );
      expect(mocks.uploadRoomMap).not.toHaveBeenCalled();
      const sent = (mocks.sendLobbyCommand.mock.calls as unknown as [string, unknown][]).find(
        ([op]) => op === 'options'
      )?.[1] as {
        options: {
          launch: { selected_map_file: string };
          map_metadata: { official: boolean; digest: string; display_name: string; source_sha256: string };
        };
      };
      expect(sent.options.launch.selected_map_file).toBe('XMP29U2.MAP');
      expect(sent.options.map_metadata.official).toBe(true);
      expect(sent.options.map_metadata.digest).toBe('oq62Q/p53TRlELkqP5Vwc/W87kk=');
      expect(sent.options.map_metadata.display_name).toBe('Urban Rush (2)');
      expect(sent.options.map_metadata.source_sha256).toBe(sha);

      // Stale previous-room metadata WITHOUT launch.selected_map_file must also NOT leak onto the new map.
      app.state.online.room.hostOptions = {
        map_metadata: { official: true, display_name: 'Stale Missing Launch', digest: 'stale-no-launch' },
      };
      const built = app.buildHostOptionsPayload() as {
        map_metadata: { display_name: string; digest: string };
      };
      expect(built.map_metadata.display_name).toBe('Urban Rush (2)');
      expect(built.map_metadata.digest).toBe('oq62Q/p53TRlELkqP5Vwc/W87kk=');

      // Entering a custom room (game_flags: 0) must clear any stale isQuickMatch flag.
      app.state.online.room.isQuickMatch = true;
      app.applyLobbyEvents({
        cursor: 9999,
        events: [
          {
            sequence: 9999,
            kind: 'joined',
            payload: {
              channel: { id: 'c-custom', name: 'Custom Room', kind: 41, max_users: 4, tournament: 0, game_flags: 0 },
              members: [{ player_id: 'p1', name: 'LauncherHost', flags: 1 }],
            },
          },
        ],
      });
      expect(app.state.online.room.isQuickMatch).toBe(false);
      expect(app.state.online.room.tournament).toBe(0);

      // Quick Match refuses queueing when a mod is active (matching Native WOL VERA:QuickMatchNoMod),
      // and awaits an initial --probe when liveProbeJson is null before calling startQuickMatchQueue.
      const prevMod = app.state.user.activeMod;
      const prevSearching = app.state.qm.searching;
      const prevInQueue = app.state.online.qm.inQueue;
      try {
        app.state.online.room.inRoom = false;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.user.activeMod = 'mo336';
        mocks.startQuickMatchQueue.mockClear();
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        expect(app.state.qm.searching).toBe(false);

        // Even if a mod is toggled after pairing, Quick Match launches with modFolder=null (--no-mod).
        mocks.launchOnlineMatch.mockClear();
        app.state.online.room.inRoom = true;
        app.state.online.room.isQuickMatch = true;
        app.state.online.room.tournament = 1;
        app.applyLobbyEvents({
          cursor: 10001,
          events: [
            {
              sequence: 10001,
              kind: 'game_started',
              payload: {
                match_id: '44444444-2222-3333-4444-555555555555',
                users: [{ name: 'LauncherHost' }, { name: 'WolGuest' }],
              },
            },
          ],
        });
        await flushAsync();
        expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
          '/bin/vera20k',
          '/game/ra2',
          null,
          expect.objectContaining({ match_id: '44444444-2222-3333-4444-555555555555' }),
          expect.any(Object),
          null,
          false,
          1
        );

        // When liveProbeJson is null, Start Quick Match runs --probe first and only then queues.
        app.state.user.activeMod = null;
        app.state.online.room.inRoom = false;
        app.state.online.room.isQuickMatch = false;
        app.state.engine.liveProbeJson = null;
        let resolveProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        resolveProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
        expect(
          (app.state.engine.liveProbeJson as { quick_match_maps?: unknown[] } | null)?.quick_match_maps?.length
        ).toBe(1);

        // Cancelling while --probe is still in flight aborts before startQuickMatchQueue is called.
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        mocks.cancelQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        let resolveCanceledProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveCanceledProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        // Click Cancel while probe is still pending
        document.getElementById('qm-cancel-btn')!.click();
        resolveCanceledProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        // Quick Co-op rooms (game_flags: 0x800, tournament: 0) preserve tournament=0 (never clobbered to 1).
        mocks.launchOnlineMatch.mockClear();
        app.applyLobbyEvents({
          cursor: 10002,
          events: [
            {
              sequence: 10002,
              kind: 'joined',
              payload: {
                channel: { id: 'c-coop', name: "CoopHost's_game", kind: 41, max_users: 2, tournament: 0, game_flags: 0x800 },
                members: [{ player_id: 'p1', name: 'CoopHost', flags: 1 }],
              },
            },
          ],
        });
        expect(app.state.online.room.isQuickMatch).toBe(true);
        expect(app.state.online.room.tournament).toBe(0);
        app.applyLobbyEvents({
          cursor: 10003,
          events: [
            {
              sequence: 10003,
              kind: 'game_started',
              payload: {
                match_id: '55555555-2222-3333-4444-555555555555',
                users: [{ name: 'CoopHost' }, { name: 'LauncherHost' }],
              },
            },
          ],
        });
        await flushAsync();
        expect(mocks.launchOnlineMatch).toHaveBeenLastCalledWith(
          '/bin/vera20k',
          '/game/ra2',
          null,
          expect.objectContaining({ match_id: '55555555-2222-3333-4444-555555555555' }),
          expect.any(Object),
          null,
          false,
          undefined
        );
        expect(app.state.online.resumableMatch?.tournament).toBe(0);

        // Activating a mod while queued in Quick Match cancels the queue cleanly (no stranded searching state).
        app.state.user.activeMod = null;
        app.state.online.room.inRoom = false;
        app.state.online.room.isQuickMatch = false;
        app.state.online.room.tournament = null;
        app.state.qm.searching = true;
        app.state.online.qm.inQueue = true;
        app.state.localMods = {
          mods: [{ folder: 'mo336', title: 'Mental Omega', path: '/mods/mo336' }],
        } as unknown as typeof app.state.localMods;
        mocks.cancelQuickMatchQueue.mockClear();
        mocks.cancelQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        mocks.runVeraProbe.mockResolvedValueOnce({ version: '0.4.8:abc', rules_digest: 'r'.repeat(64) });
        app.setTopSection('library', 'mods');
        const modBtn = document.querySelector<HTMLButtonElement>('[data-select-mod="mo336"]');
        expect(modBtn).not.toBeNull();
        modBtn!.click();
        expect(app.state.user.activeMod).toBe('mo336');
        expect(app.state.qm.searching).toBe(false);
        expect(app.state.online.qm.inQueue).toBe(false);
        expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
        await flushAsync();
        await flushAsync();

        // Selecting a mod while QM --probe is still in flight stops searching instead of stranding timer.
        app.state.user.activeMod = null;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        let resolveModRaceProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveModRaceProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(app.state.qm.searching).toBe(true);
        app.state.user.activeMod = 'mo336';
        resolveModRaceProbe({ version: '0.4.8:abc', rules_digest: 'r'.repeat(64) });
        await flushAsync();
        await flushAsync();
        expect(app.state.qm.searching).toBe(false);
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();

        // Awaiting an already-running refreshEngineProbe() reuses it instead of launching a second probe.
        app.state.user.activeMod = null;
        app.state.qm.searching = false;
        app.state.online.qm.inQueue = false;
        app.state.engine.liveProbeJson = null;
        mocks.startQuickMatchQueue.mockClear();
        mocks.runVeraProbe.mockClear();
        let resolveExistingProbe!: (v: Record<string, unknown>) => void;
        mocks.runVeraProbe.mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              resolveExistingProbe = resolve as (v: Record<string, unknown>) => void;
            })
        );
        app.setTopSection('library', 'mods');
        document.getElementById('rerun-probe-btn')!.click();
        await flushAsync();
        mocks.startQuickMatchQueue.mockResolvedValueOnce({ events: [] });
        app.setTopSection('multiplayer', 'quickmatch');
        document.getElementById('qm-start-btn')!.click();
        expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
        expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
        resolveExistingProbe({
          version: '0.4.8:abc',
          rules_digest: 'r'.repeat(64),
          quick_match_maps: [{ file: 'XMP29U2.MAP', name: 'The Alamo (2)' }],
        });
        await flushAsync();
        await flushAsync();
        expect(mocks.runVeraProbe).toHaveBeenCalledTimes(1);
        expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
      } finally {
        app.state.user.activeMod = prevMod;
        app.state.qm.searching = prevSearching;
        app.state.online.qm.inQueue = prevInQueue;
      }
    } finally {
      mocks.probeRoomMap.mockReset();
      mocks.sendLobbyCommand.mockReset();
      app.state.engine.veraBin = prevBin;
      app.state.engine.ra2Dir = prevRa2;
      app.state.engine.liveProbeJson = prevProbe;
      app.state.localMaps = prevLocalMaps;
      app.state.online.connected = prevConn;
      Object.assign(app.state.online.room, prevRoom);
      app.state.online.qm.paired = prevPaired;
      app.state.activeRoom.seats = prevSeats;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
    }
  });

  it('showcases 6 accomplishment medallions ahead of Service Record on Commander Profile', () => {
    const prevTauri = mocks.isTauriRuntime();
    const prevAch = app.state.achievements.record;
    const prevCampaignMedals = app.state.campaign.medals;
    try {
      mocks.isTauriRuntime.mockReturnValue(true);
      app.state.online.connected = false;
      app.state.achievements.record = {
        version: 1,
        skirmishWins: 2,
        skirmishBrutalWins: 1,
        skirmishOutnumberedWins: 0,
        skirmishNoSwWins: 0,
        fastWins: 0,
        marathonWins: 0,
        campaignWins: 1,
        replaysWatched: 0,
        rmgMapsGenerated: 0,
        onlineMapsDownloaded: 0,
        mapMastery: {
          heck: {
            key: 'heck',
            displayName: 'Heck Freeze Over',
            aliases: ['heck'],
            wins: 2,
            brutalWins: 1,
            fastWins: 0,
            bestWinSec: 420,
            lastWonAt: 1700000001000,
          },
        },
        unlockedAt: { first_blood: 1700000000000, brutal_slayer: 1700000001000 },
        onlineUnlockedByAccount: {},
        pinnedIds: ['first_blood'],
      };
      app.state.campaign.medals = { ALL01UMD: 2, SOV03UMD: 1 };
      app.setUiLang('en');
      app.setTopSection('multiplayer', 'profile');

      const showcase = document.getElementById('prof-pinned-badges');
      expect(showcase).not.toBeNull();
      expect(showcase!.textContent).toContain('Accomplishments');
      expect(document.getElementById('prof-kpi-campaign')?.textContent).toContain('2/14');
      expect(document.getElementById('prof-kpi-badges')?.textContent).toContain('/24');
      expect(document.getElementById('prof-kpi-skirmish')?.textContent).toContain('2');
      expect(document.getElementById('prof-kpi-maps')?.textContent).toContain('1');

      // Campaign progress card displays 14 Allied/Soviet mission pips (Brutal star on ALL01UMD) and offline activity shows Mastered Maps
      const campaignCard = document.getElementById('prof-campaign-progress');
      expect(campaignCard).not.toBeNull();
      expect(campaignCard!.textContent).toContain('2 / 14');
      expect(campaignCard!.querySelectorAll('[data-prof-open-campaign]').length).toBe(14);
      expect(campaignCard!.querySelector('[data-prof-open-campaign="ALL01UMD"]')?.textContent).toBe('★');
      const activityCard = document.getElementById('prof-recent-activity');
      expect(activityCard?.textContent).toContain('Mastered Maps');
      expect(activityCard?.textContent).toContain('Heck Freeze Over');

      // Appears above Recent Activity in document order without any static Rank Insignia legend chart
      expect(document.getElementById('prof-badge-inspector')).toBeNull();
      expect(document.querySelectorAll('[data-profile-badge-idx]').length).toBe(0);
      const openLbBtn = document.getElementById('prof-open-lb-btn');
      expect(openLbBtn).not.toBeNull();
      expect(
        Boolean(showcase!.compareDocumentPosition(openLbBtn!) & Node.DOCUMENT_POSITION_FOLLOWING)
      ).toBe(true);

      // Clicking a non-local Mastered Map Play button from Profile switches topSection to 'library' (not stuck on 'multiplayer')
      const prevLocalMaps = app.state.localMaps;
      const prevLibSearch = app.state.librarySearch;
      app.state.localMaps = [];
      document.querySelector<HTMLButtonElement>('[data-prof-play-map="heck"]')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      expect(app.state.librarySearch).toBe('Heck Freeze Over');

      // Clicking a local Mastered Map Play button from Profile opens Skirmish with that map selected
      app.state.localMaps = [
        { path: '/maps/heck.yrm', filename: 'heck.yrm', name: 'Heck Freeze Over', maxPlayers: 8, width: 120, height: 120, description: '', gameModes: ['Battle'] } as any,
      ];
      app.setTopSection('multiplayer', 'profile');
      document.querySelector<HTMLButtonElement>('[data-prof-play-map="heck"]')!.click();
      expect(app.state.topSection).toBe('skirmish');
      expect(app.state.skirmish.mapPath).toBe('/maps/heck.yrm');
      app.state.localMaps = prevLocalMaps;
      app.state.librarySearch = prevLibSearch;

      // Clicking a specific Soviet mission pip jumps straight to that Soviet mission in Campaign
      app.setTopSection('multiplayer', 'profile');
      document.querySelector<HTMLButtonElement>('[data-prof-open-campaign="SOV03UMD"]')!.click();
      expect(app.state.topSection).toBe('campaign');
      expect(app.state.subTab).toBe('campaign');
      expect(app.state.campaign.selectedScenario.toUpperCase()).toContain('SOV03UMD');

      // Hero KPI shortcuts navigate cleanly
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-kpi-maps')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-kpi-skirmish')!.click();
      expect(app.state.topSection).toBe('skirmish');
      app.setTopSection('multiplayer', 'profile');

      // 6 visual medallion tiles rendered; pinned badge comes first and resets stale Collection filters on click
      const tiles = document.querySelectorAll<HTMLButtonElement>('#prof-pinned-badges [data-prof-open-badge]');
      expect(tiles.length).toBe(6);
      expect(tiles[0].dataset.profOpenBadge).toBe('first_blood');
      expect(tiles[0].textContent).toContain('★');
      expect(tiles[0].querySelector('svg')).not.toBeNull();

      app.state.achievements.category = 'multiplayer';
      app.state.achievements.statusFilter = 'unlocked';
      const lockedTile = [...tiles].find((t) => t.classList.contains('locked'))!;
      expect(lockedTile).toBeTruthy();
      lockedTile.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('badges');
      expect(app.state.achievements.category).toBe('all');
      expect(app.state.achievements.statusFilter).toBe('all');
      expect(app.state.achievements.selectedId).toBe(lockedTile.dataset.profOpenBadge);
      expect(
        document.querySelector(`#ach-grid-scroll [data-ach-select="${lockedTile.dataset.profOpenBadge}"]`)
      ).not.toBeNull();

      // Clicking "All Badges ->" from Profile also clears stale category/status filters
      app.state.achievements.category = 'campaign';
      app.state.achievements.statusFilter = 'locked';
      app.setTopSection('multiplayer', 'profile');
      document.getElementById('prof-open-badges-btn')!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('badges');
      expect(app.state.achievements.category).toBe('all');
      expect(app.state.achievements.statusFilter).toBe('all');
    } finally {
      app.state.achievements.category = 'all';
      app.state.achievements.statusFilter = 'all';
      app.state.achievements.record = prevAch;
      app.state.campaign.medals = prevCampaignMedals;
      mocks.isTauriRuntime.mockReturnValue(prevTauri);
      app.setTopSection('multiplayer', 'profile');
    }
  });

  it('hides prototype demo maps, hardcoded Season 4 labels, 7 searching, YR 1.001 PIN, fake probe JSON, and 20ms ping fallbacks in live Tauri mode', async () => {
    const prevMapLibView = app.state.mapLibView;
    const prevConnected = app.state.online.connected;
    const prevLeaderboard = app.state.online.leaderboard;
    const prevSelectedSeason = app.state.online.selectedSeason;
    const prevStats = app.state.online.stats;
    const prevLiveChannels = app.state.online.liveChannels;
    const prevLiveMatches = app.state.online.liveMatches;
    const prevLiveRunning = app.state.online.liveRunning;
    const prevCatalog = app.state.online.catalog;
    const prevCatalogLoading = app.state.online.catalogLoading;
    const prevAchRecord = app.state.achievements.record;
    mocks.isTauriRuntime.mockReturnValue(true);
    try {
      // 1. Map Library hides Featured tab & fake Download button in Tauri; Room Map Picker shows empty local state instead of demo maps
      app.state.localMaps = [];
      app.state.mapLibView = 'featured';
      app.setTopSection('library', 'maps');
      expect(document.getElementById('ml-tab-feat')).toBeNull();
      expect(document.querySelector('[data-dl-map]')).toBeNull();
      expect(document.getElementById('main-stage')!.textContent).not.toContain('v0.4.6');

      app.openMapPickerModal();
      expect(document.getElementById('mp-empty-local')).not.toBeNull();
      expect(document.querySelector('#modal-root [data-pick-map]')).toBeNull();
      app.closeModal();

      // Clicking a non-local mastered map from Profile opens Online Map Library and fetches catalog when unloaded
      app.state.online.catalog = null;
      app.state.online.catalogLoading = false;
      app.state.achievements.record = {
        ...prevAchRecord,
        mapMastery: {
          ...prevAchRecord.mapMastery,
          heck: {
            key: 'heck',
            displayName: 'Heck Freezes Over',
            aliases: ['heck'],
            wins: 1,
            brutalWins: 0,
            fastWins: 0,
            bestWinSec: 300,
            lastWonAt: Date.now(),
          },
        },
      };
      mocks.fetchOnlineMapCatalog.mockClear();
      app.setTopSection('library', 'badges');
      const playMasteredBtn = document.querySelector<HTMLButtonElement>('[data-ach-play-map="heck"]');
      expect(playMasteredBtn).not.toBeNull();
      playMasteredBtn!.click();
      expect(app.state.topSection).toBe('library');
      expect(app.state.subTab).toBe('maps');
      expect(app.state.mapLibView).toBe('online');
      expect(mocks.fetchOnlineMapCatalog).toHaveBeenCalledTimes(1);
      await flushAsync();

      // 2 & 3. Quick Match shows '—' queue count (not '7 searching') and amber unconfigured install status (not green 'YR 1.001 PIN ✓')
      app.state.engine.veraBin = null;
      app.state.engine.ra2Dir = null;
      app.state.engine.ra2Valid = false;
      app.state.qm.pool = null;
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-in-queue-count')!.textContent).toBe('—');
      const installEl = document.getElementById('qm-install-check')!;
      expect(installEl.textContent).toContain('Engine not configured');
      expect(installEl.textContent).not.toContain('YR 1.001 PIN');
      expect(installEl.className).toContain('text-[#fbbf24]');

      // Configured binary with missing RA2 dir still warns; both configured shows green version
      app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
      app.renderAll();
      expect(document.getElementById('qm-install-check')!.textContent).toContain('RA2 folder needed');
      app.state.engine.ra2Dir = '/Games/RA2';
      app.state.engine.ra2Valid = true;
      app.renderAll();
      expect(document.getElementById('qm-install-check')!.className).toContain('text-[#5ef0a2]');

      // 4. No hardcoded 'Season 4' on Leaderboard, Quick Match searching banner, or Create Room modal; uses live season when present
      app.state.online.connected = true;
      app.state.online.selectedSeason = null;
      app.state.online.leaderboard = null;
      app.setTopSection('multiplayer', 'leaderboard');
      expect(document.getElementById('main-stage')!.textContent).not.toMatch(/Season 4/i);
      expect(document.querySelector('#main-stage h1')!.textContent).toBe('RANKED LEADERBOARD');

      app.state.online.leaderboard = {
        season: 7,
        started_at: null,
        ends_at: null,
        updated_at: null,
        total: 12,
        players: [],
        seasons: [],
        running: 0,
      };
      app.renderAll();
      expect(document.querySelector('#main-stage h1')!.textContent).toBe('SEASON 7 LEADERBOARD');

      app.state.qm.searching = true;
      app.setTopSection('multiplayer', 'quickmatch');
      expect(document.getElementById('qm-searching-heading')!.textContent).toBe('Searching Season 7 Pool…');
      app.state.qm.pool = 3;
      app.patchQuickMatchLiveDom();
      expect(document.getElementById('qm-searching-heading')!.textContent).toBe('Searching Season 7 Pool (3 waiting)…');
      expect(document.getElementById('qm-in-queue-count')!.textContent).toBe('3 searching');
      app.stopQuickMatchSearchTimer();
      expect(app.state.qm.pool).toBeNull();

      app.openCreateRoomModal();
      expect(document.getElementById('modal-root')!.textContent).not.toMatch(/Season 4/i);
      app.closeModal();

      // 5. Mods page never displays fake '0.4.6' / 'aaae22037c9e41ec' sample probe JSON in Tauri when unprobed
      app.state.engine.liveProbeJson = null;
      app.state.engine.probing = false;
      app.state.engine.veraBin = null;
      app.setTopSection('library', 'mods');
      const modsText = document.getElementById('main-stage')!.textContent || '';
      expect(modsText).not.toContain('0.4.6');
      expect(modsText).not.toContain('aaae22037c9e41ec');
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('NOT CONFIGURED');
      expect(document.getElementById('mods-probe-empty')).not.toBeNull();
      expect(document.getElementById('toggle-raw-probe')).toBeNull();

      app.state.engine.veraBin = '/Applications/VERA20k.app/Contents/MacOS/VERA20K';
      app.state.engine.probing = true;
      app.renderAll();
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('PROBING…');

      app.state.engine.probing = false;
      app.renderAll();
      expect(document.getElementById('mods-probe-tag')!.textContent?.trim()).toBe('NOT PROBED');

      app.state.engine.liveProbeJson = sampleProbe();
      app.renderAll();
      expect(document.getElementById('toggle-raw-probe')).not.toBeNull();

      // 6. Open Lobbies renders '—' instead of fake '20ms' when live room ping and server RTT are unknown
      app.state.online.stats = {
        ok: true,
        lobbyUrl: 'https://lobby.vera20k.org',
        protocol: 4,
        workerVersion: '1',
        rttMs: 0,
        online: 2,
        inGame: 0,
        openGames: 1,
        games24h: 0,
        gamesTotal: 0,
      };
      app.state.online.liveChannels = [
        {
          id: 'ch-live-no-ping',
          kind: 1,
          name: 'Test Room',
          users: 1,
          max_users: 4,
          flags: 0,
          game_flags: 0,
          tournament: 0,
          ping: 0,
          ex_info: '',
          room_summary: { map: 'Heck', teams: [2, 2] },
        },
      ];
      app.state.online.liveMatches = [];
      app.state.online.liveRunning = [];
      app.setTopSection('multiplayer', 'lobbies');
      const pingEl = document.querySelector<HTMLElement>('[data-lobby-ping="ch-live-no-ping"]')!;
      expect(pingEl).not.toBeNull();
      expect(pingEl.textContent).toBe('—');
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(true);
      expect(pingEl.textContent).not.toContain('20ms');

      app.state.online.stats = {
        ...app.state.online.stats,
        rttMs: 34,
      };
      app.patchOpenLobbiesTelemetryDom(document.getElementById('main-stage')!);
      expect(pingEl.textContent).toBe('34ms');
      expect(pingEl.classList.contains('text-[#f6c453]')).toBe(true);
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(false);

      app.state.online.stats = {
        ...app.state.online.stats,
        rttMs: 0,
      };
      app.patchOpenLobbiesTelemetryDom(document.getElementById('main-stage')!);
      expect(pingEl.textContent).toBe('—');
      expect(pingEl.classList.contains('text-[#6c8bb0]')).toBe(true);
    } finally {
      app.state.mapLibView = prevMapLibView;
      app.state.online.connected = prevConnected;
      app.state.online.leaderboard = prevLeaderboard;
      app.state.online.selectedSeason = prevSelectedSeason;
      app.state.online.stats = prevStats;
      app.state.online.liveChannels = prevLiveChannels;
      app.state.online.liveMatches = prevLiveMatches;
      app.state.online.liveRunning = prevLiveRunning;
      app.state.online.catalog = prevCatalog;
      app.state.online.catalogLoading = prevCatalogLoading;
      app.state.achievements.record = prevAchRecord;
      mocks.isTauriRuntime.mockReturnValue(false);
    }
  });
});

describe('Startup reveal', () => {
  beforeAll(async () => {
    // Boot creates the globe controller (the mock here) that the reveal waits for. It boots as an
    // already revealed launcher, so no reveal of its own runs on into the tests.
    app.setAppRevealState('revealed');
    mocks.isTauriRuntime.mockReturnValue(false);
    await app.boot();
  });

  /** Puts the page back in its startup state, once any reveal an earlier boot started has ended. */
  async function startCovered(): Promise<HTMLElement> {
    await vi.waitFor(() => expect(app.appRevealState()).not.toBe('revealing'), { timeout: 2000 });
    app.setAppRevealState('booting');
    const root = document.documentElement;
    root.classList.remove('app-revealing');
    root.classList.add('app-booting');
    return root;
  }

  it('shows the window and lifts the cover only once the globe and the pictures in view are ready', async () => {
    const root = await startCovered();
    const art = document.createElement('img');
    art.setAttribute('src', '/assets/art/lobby.webp');
    art.getBoundingClientRect = () => ({ top: 10, left: 10, bottom: 210, right: 310, width: 300, height: 200 }) as DOMRect;
    let artDecoded!: () => void;
    art.decode = () => new Promise<void>((resolve) => (artDecoded = resolve));
    document.body.appendChild(art);
    let globeDrawn!: () => void;
    mockEarthCtrl.whenFirstFrame.mockReturnValueOnce(new Promise<void>((resolve) => (globeDrawn = resolve)));
    vi.useFakeTimers();
    try {
      const reveal = app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(200);
      globeDrawn();
      await vi.advanceTimersByTimeAsync(150);
      expect(mocks.revealMainWindow, 'still waiting for the picture').not.toHaveBeenCalled();
      expect(root.classList.contains('app-booting')).toBe(true);

      artDecoded();
      await vi.advanceTimersByTimeAsync(200);
      await reveal;
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(root.classList.contains('app-revealing')).toBe(true);

      await vi.advanceTimersByTimeAsync(400);
      expect(root.classList.contains('app-revealing')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the launcher after a short cap when the globe never finishes', async () => {
    const root = await startCovered();
    mockEarthCtrl.whenFirstFrame.mockReturnValueOnce(new Promise<void>(() => {}));
    vi.useFakeTimers();
    try {
      void app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(1400);
      expect(mocks.revealMainWindow).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(800);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');

      // Only the first reveal does anything.
      await app.revealApp();
      await app.revealWhenReady();
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it('reveals the launcher once, after the saved settings have rendered', async () => {
    const root = await startCovered();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.lang = 'zh-CN';
    let langAtReveal = '';
    mocks.revealMainWindow.mockImplementationOnce(async () => {
      langAtReveal = document.documentElement.lang;
    });
    mocks.loadConfig.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
    });
    mocks.detectInstall.mockResolvedValue({
      veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
      ra2Dir: '/games/ra2',
      ra2Valid: true,
      platform: 'macos',
      isAppBundle: true,
      veraDataDir: '/opt/vera20k',
    });

    await app.boot();
    await vi.waitFor(() => expect(app.appRevealState()).toBe('revealed'), { timeout: 2000 });
    expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
    expect(langAtReveal).toBe('en');
    expect(root.classList.contains('app-booting')).toBe(false);
  });

  it('waits only briefly for a picture whose decode never finishes', async () => {
    const root = await startCovered();
    const art = document.createElement('img');
    art.setAttribute('src', '/assets/art/lobby.webp');
    art.getBoundingClientRect = () => ({ top: 10, left: 10, bottom: 210, right: 310, width: 300, height: 200 }) as DOMRect;
    art.decode = () => new Promise<void>(() => {});
    document.body.appendChild(art);
    vi.useFakeTimers();
    try {
      void app.revealWhenReady();
      await vi.advanceTimersByTimeAsync(300);
      expect(mocks.revealMainWindow).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(200);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(500);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
    } finally {
      vi.useRealTimers();
    }
  });

  it('lifts the cover even if the window call never answers', async () => {
    const root = await startCovered();
    mocks.revealMainWindow.mockReturnValueOnce(new Promise<void>(() => {}));
    vi.useFakeTimers();
    try {
      void app.revealApp();
      await vi.advanceTimersByTimeAsync(400);
      expect(root.classList.contains('app-booting')).toBe(true);
      await vi.advanceTimersByTimeAsync(1000);
      expect(root.classList.contains('app-booting')).toBe(false);
      expect(app.appRevealState()).toBe('revealed');
      expect(app.menuMusicController.shouldPlay() || !app.state.engine.menuMusicEnabled).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the launcher with the saved settings while a slow game folder search runs', async () => {
    const root = await startCovered();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.lang = 'zh-CN';
    app.state.engine.ra2Valid = false;
    let langAtReveal = '';
    mocks.revealMainWindow.mockImplementationOnce(async () => {
      langAtReveal = document.documentElement.lang;
    });
    mocks.loadConfig.mockResolvedValue({
      veraBin: null,
      ra2Dir: null,
      playerName: 'Halvor',
      uiLang: 'en',
      translateLang: 'EN',
      activeMod: null,
      customMapsDir: null,
      hideOnLaunch: false,
    });
    let finishSearch!: (found: unknown) => void;
    mocks.detectInstall.mockReturnValueOnce(new Promise((resolve) => (finishSearch = resolve)));
    vi.useFakeTimers();
    try {
      const booting = app.boot();
      await vi.advanceTimersByTimeAsync(700);
      expect(mocks.revealMainWindow, 'still within the short wait for the search').not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(600);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(langAtReveal).toBe('en');
      expect(app.state.engine.ra2Valid).toBe(false);

      finishSearch({
        veraBin: '/Applications/VERA20k.app/Contents/MacOS/VERA20K',
        ra2Dir: '/games/ra2',
        ra2Valid: true,
        platform: 'macos',
        isAppBundle: true,
        veraDataDir: '/opt/vera20k',
      });
      await vi.advanceTimersByTimeAsync(500);
      await booting;
      expect(app.state.engine.ra2Dir).toBe('/games/ra2');
      expect(app.state.engine.ra2Valid).toBe(true);
      expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
      expect(root.classList.contains('app-booting')).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('still shows the launcher when boot fails or stalls', async () => {
    const quiet = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      let root = await startCovered();
      mocks.isTauriRuntime.mockReturnValue(true);
      mocks.onEngineStarted.mockRejectedValueOnce(new Error('bridge down'));
      vi.useFakeTimers();
      try {
        app.startLauncher();
        await vi.advanceTimersByTimeAsync(600);
        expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
        expect(root.classList.contains('app-booting')).toBe(false);
        expect(app.appRevealState()).toBe('revealed');
      } finally {
        vi.useRealTimers();
      }

      root = await startCovered();
      mocks.revealMainWindow.mockClear();
      mocks.onEngineStarted.mockReturnValueOnce(new Promise<() => void>(() => {}));
      vi.useFakeTimers();
      try {
        app.startLauncher();
        await vi.advanceTimersByTimeAsync(9000);
        expect(mocks.revealMainWindow).not.toHaveBeenCalled();
        await vi.advanceTimersByTimeAsync(1600);
        expect(mocks.revealMainWindow).toHaveBeenCalledTimes(1);
        expect(root.classList.contains('app-booting')).toBe(false);
        expect(app.appRevealState()).toBe('revealed');
      } finally {
        vi.useRealTimers();
      }
    } finally {
      quiet.mockRestore();
    }
  });
});
