import fs from 'node:fs';
import path from 'node:path';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { closeColorPickerMenu } from '../features/colorPicker';
import {
  captureOpenCustomSelect,
  closeCustomSelectMenu,
  installCustomSelects,
  restoreOrCloseCustomSelect,
} from '../features/customSelect';

const mocks = vi.hoisted(() => ({
  DEFAULT_AUDIO_CUE_EVENTS: {
    matchFound: true,
    matchStarting: true,
    playerJoined: true,
    allReady: true,
    whisper: true,
    roomAlert: true,
  },
  DEFAULT_ENGINE_SETTINGS: {
    fullscreen: false,
    windowWidth: 1600,
    windowHeight: 900,
    vsync: true,
    fpsCap: 120,
    gpuPreference: 'high-performance' as const,
    masterVolume: 85,
    musicVolume: 55,
    sfxVolume: 85,
    voiceVolume: 90,
    scrollSpeed: 5,
    extraCliArgs: '',
  },
  isTauriRuntime: vi.fn(() => true),
  isSimulatedLobby: vi.fn(() => false),
  detectInstall: vi.fn(async () => null),
  loadConfig: vi.fn(async () => null),
  saveConfig: vi.fn(async () => {}),
  listLocalMaps: vi.fn(async () => ({ maps: [], dirsScanned: [] })),
  listLocalMods: vi.fn(async () => ({ modsDir: '/mods', available: true, mods: [] })),
  listLocalReplays: vi.fn(async () => ({ replaysDir: '/replays', replays: [] })),
  deleteReplayFile: vi.fn(async () => {}),
  renameReplayFile: vi.fn(async (p: string) => p),
  importMapFiles: vi.fn(async () => []),
  inspectMapCardPreviews: vi.fn(async () => ({})),
  renderMapPreview: vi.fn(async () => null),
  getCachedMapPreviewPaths: vi.fn(async () => []),
  queryVeraVersion: vi.fn(async () => ({ version: '0.4.6:abc1234' })),
  runVeraProbe: vi.fn(async () => null),
  runVeraGenerateMap: vi.fn(async () => ({ mapPath: '/tmp/rmg.map', seed: 1, stdout: '' })),
  launchSkirmish: vi.fn(async () => ({ pid: 1, runDir: '/tmp', spawnIniPath: '/tmp/spawn.ini', commandPreview: '', usedBundleDir: false })),
  launchCampaign: vi.fn(async () => ({ pid: 2, runDir: '/tmp', spawnIniPath: '/tmp/spawn.ini', commandPreview: '', usedBundleDir: false })),
  launchVeraDirect: vi.fn(async () => ({ pid: 3, runDir: '/tmp', spawnIniPath: '', commandPreview: '', usedBundleDir: false })),
  launchReplay: vi.fn(async () => ({ pid: 4, runDir: '/tmp', spawnIniPath: '', commandPreview: '', usedBundleDir: false })),
  stopRunningEngine: vi.fn(async () => true),
  getEngineStatus: vi.fn(async () => null),
  exportDiagnosticsZip: vi.fn(async () => '/tmp/diag.zip'),
  openInFileManager: vi.fn(async () => {}),
  openExternalUrl: vi.fn(async () => {}),
  checkUpdates: vi.fn(async () => null),
  downloadEngineInstaller: vi.fn(async () => null),
  downloadLauncherInstaller: vi.fn(async () => null),
  installEngineInstaller: vi.fn(async () => ({ mode: 'opened', installedBin: null })),
  installLauncherInstaller: vi.fn(async () => ({ mode: 'opened' })),
  cancelEngineDownload: vi.fn(async () => true),
  openDownloadedInstaller: vi.fn(async () => {}),
  configureDiscordRpc: vi.fn(async () => ({ enabled: false, connected: false, appId: '', lastError: null })),
  setDiscordPresence: vi.fn(async () => ({ enabled: false, connected: false, appId: '', lastError: null })),
  getDiscordRpcStatus: vi.fn(async () => ({ enabled: false, connected: false, appId: '', lastError: null })),
  requestWindowAttention: vi.fn(async () => {}),
  takePendingDeepLinks: vi.fn(async () => []),
  onDeepLink: vi.fn(async () => () => {}),
  onInstallerDownloadProgress: vi.fn(async () => () => {}),
  pickVeraBinaryDialog: vi.fn(async () => null),
  pickRa2FolderDialog: vi.fn(async () => null),
  pickCustomMapsFolderDialog: vi.fn(async () => null),
  pickMapFileDialog: vi.fn(async () => null),
  pickMapFilesMultiDialog: vi.fn(async () => null),
  pickReplayFileDialog: vi.fn(async () => null),
  pickSaveDiagZipDialog: vi.fn(async () => null),
  onEngineStarted: vi.fn(async () => () => {}),
  onEngineHandoff: vi.fn(async () => () => {}),
  onEngineExited: vi.fn(async () => () => {}),
  onNativeFileDrop: vi.fn(async () => () => {}),
  onNativeDragDropEvent: vi.fn(async () => () => {}),
  fetchLobbyStatus: vi.fn(async () => null),
  fetchLobbyStats: vi.fn(async () => null),
  fetchRememberedAccount: vi.fn(async () => null),
  forgetRememberedAccount: vi.fn(async () => null),
  signInLobby: vi.fn(async () => null),
  signOutLobby: vi.fn(async () => null),
  registerLobbyAccount: vi.fn(async () => null),
  verifyLobbyAccount: vi.fn(async () => null),
  forgotLobbyPassword: vi.fn(async () => ({ ok: true })),
  resetLobbyPassword: vi.fn(async () => ({ ok: true })),
  requestDeleteAccountCode: vi.fn(async () => ({ ok: true })),
  deleteLobbyAccount: vi.fn(async () => ({ ok: true })),
  renameLobbyAccount: vi.fn(async () => ({ name: 'NewCommander' })),
  sendLobbyChat: vi.fn(async () => ({ events: [] })),
  sendLobbyCommand: vi.fn(async () => ({ events: [] })),
  translateLobbyText: vi.fn(async () => ({ text: '', source: 'en' })),
  refreshLobbySnapshot: vi.fn(async () => null),
  fetchLobbyLeaderboard: vi.fn(async () => null),
  fetchLobbyPlayerProfile: vi.fn(async () => null),
  fetchOnlineMapCatalog: vi.fn(async () => null),
  downloadOnlineMap: vi.fn(async () => null),
  watchLiveMatch: vi.fn(async () => null),
  resumeLobbyMatch: vi.fn(async () => null),
  createLobbyRoom: vi.fn(async () => ({ events: [] })),
  joinLobbyRoom: vi.fn(async () => ({ events: [] })),
  leaveLobbyRoom: vi.fn(async () => ({ events: [] })),
  startQuickMatchQueue: vi.fn(async () => ({ events: [] })),
  cancelQuickMatchQueue: vi.fn(async () => ({ events: [] })),
  joinPairedQuickMatch: vi.fn(async () => ({ events: [] })),
  probeRoomMap: vi.fn(async () => null),
  uploadRoomMap: vi.fn(async () => null),
  downloadRoomMap: vi.fn(async () => null),
  launchOnlineMatch: vi.fn(async () => null),
  resumeOnlineMatch: vi.fn(async () => ({ pid: 8888, runDir: '/tmp', spawnIniPath: '/tmp/s.ini', commandPreview: '', usedBundleDir: false })),
  onLobbyStatus: vi.fn(async () => () => {}),
  onLobbyEvents: vi.fn(async () => () => {}),
  onLobbySnapshot: vi.fn(async () => () => {}),
  onLobbyUpgradeRequired: vi.fn(async () => () => {}),
  onLobbyMaintenance: vi.fn(async () => () => {}),
  revealMainWindow: vi.fn(async () => {}),
}));

vi.mock('../backend/tauriBridge', () => mocks);
vi.mock('../earth/spinningEarth', () => ({
  initSpinningEarth: vi.fn(() => ({
    setPaused: vi.fn(),
    setMode: vi.fn(),
    isPaused: vi.fn(() => false),
    getMode: vi.fn(() => 'full' as const),
    whenFirstFrame: vi.fn(() => Promise.resolve()),
  })),
}));

const repoRoot = path.resolve(__dirname, '../..');
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const bodyMatch = indexHtml.match(/<body[^>]*>([\s\S]*?)<\/body>/i);
const BODY_HTML = (bodyMatch ? bodyMatch[1] : indexHtml).replace(/<script[\s\S]*?<\/script>/gi, '');

type TestApp = (typeof import('../main'))['__test'];
let app: TestApp;

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  const mod = await import('../main');
  app = mod.__test;
});

beforeEach(() => {
  vi.clearAllMocks();
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.isSimulatedLobby.mockReturnValue(false);
  document.body.innerHTML = BODY_HTML;
  closeCustomSelectMenu();
  closeColorPickerMenu();
  app.closeModal();
  app.stopQuickMatchSearchTimer();
  app.cleanupQuickMatchObservers();
  app.state.lang = 'en';
  app.state.topSection = 'multiplayer';
  app.state.subTab = 'lobbies';
  app.state.socialPanels = { multiplayer: null, other: null };
  app.state.chatChannel = 'lobby';
  app.state.translateLang = 'off';
  app.state.online.connected = true;
  app.state.online.nickname = 'Halvor';
  app.state.online.account = true;
  app.state.user.name = 'Halvor';
  app.state.user.isGuest = false;
  app.state.online.seenSeqs.clear();
  app.state.online.ladderMap = {};
  app.state.online.ladderRequestedNames.clear();
  app.state.online.chatLines = [];
  app.state.online.room.inRoom = false;
  app.state.online.room.isHost = false;
  app.state.online.room.hostName = '';
  app.state.online.room.channelName = '';
  app.state.online.room.channelId = '';
  app.state.online.room.revision = 1;
  app.state.online.room.readyMap = {};
  app.state.online.room.mapStatusMap = {};
  app.state.online.room.autoReady = true;
  app.state.online.room.startSuppressedAutoReady = false;
  app.state.online.room.pendingReadyPayload = null;
  app.state.online.room.readyTogglePending = false;
  app.state.online.room.roomChatLines = [];
  app.state.online.room.activeMatchId = null;
  app.state.online.room.startPending = false;
  app.state.online.resumableMatch = null;
});

describe('Modular frontend architecture, event delegation, and targeted live DOM updates', () => {
  it('keeps src/main.ts decomposed into state, ui, views, modals, and controllers', () => {
    const srcDir = path.join(repoRoot, 'src');
    const mainLines = fs.readFileSync(path.join(srcDir, 'main.ts'), 'utf8').split('\n').length;
    expect(mainLines).toBeLessThan(1900);

    for (const rel of [
      'state/catalog.ts',
      'state/store.ts',
      'state/persistence.ts',
      'ui/dom.ts',
      'ui/mapPreviews.ts',
      'ui/rosterAndLobbyFormat.ts',
      'views/chrome.ts',
      'views/chatDrawers.ts',
      'views/openLobbies.ts',
      'views/roomStudio.ts',
      'views/quickMatch.ts',
      'views/watchLive.ts',
      'views/leaderboard.ts',
      'views/profile.ts',
      'views/mapLibrary.ts',
      'views/badges.ts',
      'views/mods.ts',
      'views/replays.ts',
      'views/campaign.ts',
      'views/skirmish.ts',
      'views/modals/modalHost.ts',
      'views/modals/mapModals.ts',
      'views/modals/authAndPlayerModals.ts',
      'views/modals/commandAndSettingsModals.ts',
      'controllers/updatesController.ts',
      'controllers/engineController.ts',
      'controllers/roomActions.ts',
      'controllers/onlineController.ts',
      'controllers/audioAndPresenceController.ts',
      'controllers/fileDropAndStartupController.ts',
    ]) {
      expect(fs.existsSync(path.join(srcDir, rel)), `Expected ${rel} to exist`).toBe(true);
    }
  });

  it('patches Room Studio ready, map_status, ladder badges, start_rejected, and relay_renewed ticks in-place without tearing down seat DOM nodes', () => {
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.hostName = 'Halvor';
    app.state.online.room.channelName = 'Arctic Studio';
    app.state.online.room.channelId = 'room-arctic';
    app.state.online.room.revision = 3;
    app.state.online.room.readyMap = { Halvor: true, Tanya: false };
    app.state.online.room.mapStatusMap = { Halvor: 1, Tanya: 0 };
    app.state.activeRoom.spectators = [];
    app.state.activeRoom.joined = true;
    app.state.activeRoom.id = 'room-arctic';
    app.state.activeRoom.name = 'Arctic Studio';
    app.state.activeRoom.teamsCount = 2;
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24.5,
        badge: 'Colonel',
        team: 0,
        country: 'America',
        colorIdx: 2,
        start: 1,
        ready: true,
      },
      {
        id: 'human-Tanya',
        name: 'Tanya',
        isHost: false,
        isMe: false,
        isAi: false,
        os: null,
        badge: '',
        team: 1,
        country: 'Korea',
        colorIdx: 5,
        start: 2,
        ready: false,
      },
    ];

    app.openActiveRoom();
    const stage = document.getElementById('main-stage')!;
    const tanyaRowBefore = stage.querySelector<HTMLElement>('[data-room-seat-row="human-Tanya"]')!;
    const countrySelectBefore = stage.querySelector<HTMLSelectElement>('[data-seat-country="human-Halvor"]')!;
    const startBtnBefore = document.getElementById('room-start-btn') as HTMLButtonElement;
    expect(tanyaRowBefore).not.toBeNull();
    expect(countrySelectBefore).not.toBeNull();
    expect(startBtnBefore.disabled).toBe(false);
    expect(stage.textContent).not.toMatch(/Avg OS|24\.5/);
    expect(tanyaRowBefore.querySelector('[data-room-seat-ready]')?.classList.contains('bg-[#f59e0b]')).toBe(true);
    expect(stage.querySelector('[data-room-verified-count]')?.textContent).toBe('1/2 Ready');
    const status = tanyaRowBefore.querySelector<HTMLElement>('[data-room-status-for]')!;
    expect(status.textContent).toBe('Needs map');
    const report = (revision: number, status: number) => app.applyLobbyEvents({
      cursor: 0, events: [{ kind: 'map_status', payload: { from: 'Tanya', status, revision } }],
    });
    report(3, 2);
    expect(status.textContent).toBe('Downloading map');
    report(2, 1);
    expect(status.textContent).toBe('Downloading map');
    report(3, 1);
    expect(status.textContent).toBe('Syncing');

    // 1. Live `ready` + `map_status` ticks update dots and verified count WITHOUT replacing DOM nodes
    app.applyLobbyEvents({
      cursor: 1,
      events: [
        { sequence: 1, kind: 'map_status', payload: { from: 'Tanya', status: 1, revision: 3 } },
        { sequence: 2, kind: 'ready', payload: { from: 'Tanya', ready: true, revision: 3 } },
      ],
    });

    expect(stage.querySelector('[data-room-seat-row="human-Tanya"]')).toBe(tanyaRowBefore);
    expect(stage.querySelector('[data-seat-country="human-Halvor"]')).toBe(countrySelectBefore);
    expect(document.getElementById('room-start-btn')).toBe(startBtnBefore);
    expect(stage.querySelector('[data-room-verified-count]')?.textContent).toBe('2/2 Ready');
    expect(status.textContent).toBe('');
    expect(tanyaRowBefore.querySelector('[data-room-seat-ready]')?.classList.contains('bg-[#36e388]')).toBe(true);

    // 2. Live ladder updates still inform team balancing and badges without exposing numeric ratings.
    app.applyLobbyEvents({
      cursor: 2,
      events: [
        {
          sequence: 3,
          kind: 'ladder',
          payload: {
            records: [{ name: 'Tanya', os: 41.2, rank: 2, wins: 35, losses: 5 }],
          },
        },
      ],
    });

    expect(stage.querySelector('[data-room-seat-row="human-Tanya"]')).toBe(tanyaRowBefore);
    expect(stage.querySelector('[data-seat-country="human-Halvor"]')).toBe(countrySelectBefore);
    expect(app.state.activeRoom.seats[1].os).toBe(41.2);
    expect(tanyaRowBefore.querySelector('[data-room-seat-badge] svg')).not.toBeNull();
    expect(stage.textContent).not.toMatch(/Avg OS|41\.2/);
    expect(stage.querySelector('[data-room-seat-os], [data-room-team-avg]')).toBeNull();

    // 3. `start_rejected` resets `startPending` and re-enables `#room-start-btn` in-place
    app.state.online.room.startPending = true;
    app.patchRoomStudioLiveDom(stage);
    expect(startBtnBefore.disabled).toBe(true);

    app.applyLobbyEvents({
      cursor: 3,
      events: [{ sequence: 4, kind: 'start_rejected', payload: { message: 'Guest revising map' } }],
    });
    expect(stage.querySelector('[data-room-seat-row="human-Tanya"]')).toBe(tanyaRowBefore);
    expect(startBtnBefore.disabled).toBe(false);

    // 4. `relay_renewed` injects Resume Match CTA in-place without replacing seat rows
    app.applyLobbyEvents({
      cursor: 4,
      events: [{ sequence: 5, kind: 'relay_renewed', payload: { match_id: 'match-live-9', relay: { url: 'wss://relay' } } }],
    });
    expect(stage.querySelector('[data-room-seat-row="human-Tanya"]')).toBe(tanyaRowBefore);
    expect(document.getElementById('room-resume-match-btn')).not.toBeNull();
  });

  it('appends live chat messages incrementally, preserves scroll position when reading history, and patches async translations in-place', async () => {
    let resolveTranslation!: (res: { text: string; source: string }) => void;
    mocks.translateLobbyText.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTranslation = resolve;
        })
    );
    app.state.translateLang = 'en';
    app.toggleChatDrawer(true);

    const chatBox = document.getElementById('chat-messages')!;
    Object.defineProperty(chatBox, 'clientHeight', { value: 200, configurable: true });
    Object.defineProperty(chatBox, 'scrollHeight', { value: 600, configurable: true });
    chatBox.scrollTop = 400; // near bottom

    app.applyLobbyEvents({
      cursor: 10,
      events: [
        {
          sequence: 10,
          kind: 'chat',
          payload: { from: { name: 'Kironix' }, text: 'Guten Abend Kommandanten!' },
        },
      ],
    });

    const firstRow = chatBox.querySelector<HTMLElement>('[data-chat-msg-id]')!;
    expect(firstRow).not.toBeNull();
    expect(firstRow.textContent).toContain('Guten Abend Kommandanten!');

    // User scrolls up to read older chat history (`scrollHeight - scrollTop - clientHeight > 36`)
    chatBox.scrollTop = 120;

    app.applyLobbyEvents({
      cursor: 11,
      events: [
        {
          sequence: 11,
          kind: 'chat',
          payload: { from: { name: 'FrostByte' }, text: 'Ready for 2v2 on Heck' },
        },
      ],
    });

    // First message DOM node is untouched (incremental append) AND scrollTop stays at 120!
    const allRows = chatBox.querySelectorAll<HTMLElement>('[data-chat-msg-id]');
    expect(allRows.length).toBe(2);
    expect(allRows[0]).toBe(firstRow);
    expect(chatBox.scrollTop).toBe(120);

    // Async translation resolves and patches `[data-chat-msg-translation]` on `firstRow` in-place
    resolveTranslation({ text: 'Good evening commanders!', source: 'de' });
    await Promise.resolve();
    await Promise.resolve();

    expect(chatBox.querySelectorAll('[data-chat-msg-id]')[0]).toBe(firstRow);
    expect(firstRow.querySelector('[data-chat-msg-trans]')?.textContent).toContain(
      'Good evening commanders!'
    );
  });

  it('patches Quick Match matchbot ticks, Social List badges, and Open Lobbies telemetry in-place', () => {
    // 1. Quick Match live matchbot ticks preserve `#qm-radar-card`
    app.state.qm.searching = true;
    app.state.online.qm.inQueue = true;
    app.state.qm.pool = 4;
    app.setTopSection('multiplayer', 'quickmatch');

    const radarBefore = document.getElementById('qm-radar-card')!;
    expect(radarBefore).not.toBeNull();

    app.applyLobbyEvents({
      cursor: 20,
      events: [
        { sequence: 20, kind: 'chat', payload: { from: { name: 'matchbot' }, text: 'Pool 19' } },
        { sequence: 21, kind: 'chat', payload: { from: { name: 'matchbot' }, text: 'Info Expanding rating window to ±250' } },
      ],
    });

    expect(document.getElementById('qm-radar-card')).toBe(radarBefore);
    expect(document.getElementById('qm-in-queue-count')?.textContent).toContain('19');
    expect(document.getElementById('qm-status-lines')?.textContent).toContain('Expanding rating window to ±250');

    // 2. Social list badges update in place without adding a score.
    app.state.online.members = [
      { player_id: 'p1', name: 'Halvor', flags: 0 },
      { player_id: 'p2', name: 'NordicTank', flags: 0 },
    ];
    app.togglePlayersDrawer(true);
    const socialList = document.getElementById('social-list')!;
    const nordicRowBefore = socialList.querySelector<HTMLElement>('[data-social-player="NordicTank"]')!;
    expect(nordicRowBefore).not.toBeNull();

    app.applyLobbyEvents({
      cursor: 22,
      events: [
        {
          sequence: 22,
          kind: 'ladder',
          payload: {
            records: [{ name: 'NordicTank', os: 33.7, rank: 8, wins: 22, losses: 9 }],
          },
        },
      ],
    });

    expect(socialList.querySelector('[data-social-player="NordicTank"]')).toBe(nordicRowBefore);
    expect(nordicRowBefore.textContent).not.toContain('33.7');
    expect(nordicRowBefore.querySelector('[data-social-badge] svg')).not.toBeNull();

    const makeStats = (online: number, inGame: number, rttMs: number) => ({
      ok: true,
      lobbyUrl: 'https://lobby.example',
      protocol: 4,
      workerVersion: '1.0.0',
      rttMs,
      online,
      inGame,
      openGames: 1,
      games24h: 10,
      gamesTotal: 100,
    });

    // 3a. Open Lobbies telemetry patch updates gameplay ping in-place while preserving lobby rows
    app.state.online.stats = makeStats(42, 12, 1365);
    app.state.online.liveChannels = [
      {
        id: 'chan-1',
        kind: 41,
        max_users: 4,
        users: 2,
        tournament: 1,
        flags: 0,
        game_flags: 0,
        ping: 28,
        name: 'Euro Tourney',
        ex_info: '',
      },
    ];
    app.state.online.liveMatches = [{ match_id: 'watch-1', name: 'Watch' }];
    app.state.online.liveRunning = [{ match_id: 'run-1', name: 'Running' }];
    app.setTopSection('multiplayer', 'lobbies');
    const stage = document.getElementById('main-stage')!;
    const roomRowBefore = stage.querySelector<HTMLElement>('[data-lobby-row="chan-1"]')!;
    expect(roomRowBefore).not.toBeNull();
    expect(roomRowBefore.querySelector('[data-lobby-ping]')?.textContent).toContain('28ms');

    for (const id of ['watch-1', 'run-1']) {
      expect(stage.querySelector(`[data-lobby-ping="${id}"]`)?.textContent).toBe('—');
    }

    app.state.online.stats = makeStats(58, 16, 19);
    expect(app.patchOpenLobbiesTelemetryDom(stage)).toBe(true);
    expect(roomRowBefore.querySelector('[data-lobby-ping]')?.textContent).toBe('28ms');
    app.state.online.liveChannels[0].ping = 1365;
    expect(app.patchOpenLobbiesTelemetryDom(stage)).toBe(true);
    expect(stage.querySelector('[data-lobby-row="chan-1"]')).toBe(roomRowBefore);
    expect(roomRowBefore.querySelector('[data-lobby-ping]')?.textContent).toBe('1365ms');

    app.state.online.liveMatches = [];
    app.state.online.liveRunning = [];
    app.state.online.liveChannels = [];
    app.state.online.initialSnapshotPending = false;
    app.renderAll();
    expect(stage.querySelector('[data-lobby-ping="__verabot-open-lobby__"]')?.textContent).toBe('—');

    // 3b. Empty-lobbies state (`initialSnapshotPending` with 0 channels) patches online & in-game counts in-place
    app.state.online.initialSnapshotPending = true;
    app.renderAll();
    const createBtnBefore = document.getElementById('empty-lobby-create')!;
    expect(createBtnBefore).not.toBeNull();
    app.state.online.stats = makeStats(71, 24, 17);
    expect(app.patchOpenLobbiesTelemetryDom(stage)).toBe(true);
    expect(document.getElementById('empty-lobby-create')).toBe(createBtnBefore);
    expect(stage.querySelector('[data-open-lobbies-online-count]')?.textContent).toBe('71');
    expect(stage.querySelector('[data-open-lobbies-ingame-count]')?.textContent).toBe('24');
  });

  it('delegates stage events in capture/bubble phases without accumulating duplicate listeners across tab switches', () => {
    mocks.isTauriRuntime.mockReturnValue(false);
    for (let i = 0; i < 6; i++) {
      app.setTopSection('multiplayer', 'lobbies');
      app.setTopSection('skirmish', 'skirmish');
      app.setTopSection('campaign', 'campaign');
      app.setTopSection('library', 'maps');
      app.setTopSection('library', 'mods');
      app.setTopSection('replays', 'replays');
      app.openActiveRoom();
    }

    // Non-bubbling synthetic `new Event('change')` still fires once via capture-phase delegation
    const teamsSel = document.getElementById('room-teams-sel') as HTMLSelectElement;
    expect(teamsSel).not.toBeNull();
    const revBefore = app.state.activeRoom.revision;
    teamsSel.value = '4';
    teamsSel.dispatchEvent(new Event('change')); // bubbles === false
    expect(app.state.activeRoom.teamsCount).toBe(4);
    expect(app.state.activeRoom.revision).toBe(revBefore + 1);

    // Contextmenu delegation toggles random color once per right-click
    const seatId = app.state.activeRoom.seats[0].id;
    const colorBtn = document.querySelector<HTMLElement>(`[data-seat-color="${seatId}"]`)!;
    const wasRandom = Boolean(app.state.activeRoom.seats[0].colorRandom);
    colorBtn.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(Boolean(app.state.activeRoom.seats[0].colorRandom)).toBe(!wasRandom);
  });

  it('covers critic review invariants: Quick Match live OS/rank/badge, late chat sender badges & 250-cap group eviction, cross-tab delegation reset, Text-node targets, special-char seat IDs, and Leaderboard host escaping', () => {
    // 1. Quick Match hero card updates OS, rank, and badge SVG in-place when `ladder` arrives without replacing `#qm-country-sel`
    app.state.user.os = 0;
    app.state.user.rank = 0;
    app.state.user.badge = '';
    app.setTopSection('multiplayer', 'quickmatch');
    const qmCountryBefore = document.getElementById('qm-country-sel')!;
    expect(qmCountryBefore).not.toBeNull();
    expect(document.querySelector('[data-qm-hero-os]')?.textContent?.trim()).toBe('—');
    expect(document.querySelector('[data-qm-hero-rank]')?.textContent?.trim()).toBe('—');
    expect(document.querySelector('[data-qm-hero-badge] svg')).toBeNull();

    app.applyLobbyEvents({
      cursor: 100,
      events: [
        {
          sequence: 100,
          kind: 'ladder',
          payload: {
            records: [{ name: 'Halvor', os: 39.4, rank: 3, wins: 28, losses: 4 }],
          },
        },
      ],
    });

    expect(document.getElementById('qm-country-sel')).toBe(qmCountryBefore);
    expect(document.querySelector('[data-qm-hero-os]')?.textContent?.trim()).toBe('39.4');
    expect(document.querySelector('[data-qm-hero-rank]')?.textContent?.trim()).toBe('#3');
    expect(document.querySelector('[data-qm-hero-badge] svg')).not.toBeNull();

    // 2. Chat Drawer patches late-arriving `ladder` sender badges in-place & updates group header timestamp on 250-cap eviction
    app.toggleChatDrawer(true);
    const chatBox = document.getElementById('chat-messages')!;
    app.applyLobbyEvents({
      cursor: 101,
      events: [
        {
          sequence: 101,
          kind: 'chat',
          payload: { from: { name: 'LateRankedCmdr' }, text: 'First line at 10:00', sent_at: 1_700_000_000 },
        },
        {
          sequence: 102,
          kind: 'chat',
          payload: { from: { name: 'LateRankedCmdr' }, text: 'Second line at 10:05', sent_at: 1_700_000_300 },
        },
      ],
    });
    const groupBefore = chatBox.querySelector<HTMLElement>('[data-chat-block="group"]')!;
    const badgeHost = groupBefore.querySelector<HTMLElement>('[data-chat-group-badge="LateRankedCmdr"]')!;
    const initialTimeText = groupBefore.querySelector('[data-chat-group-time]')?.textContent;
    const secondMsgTime = groupBefore.querySelectorAll<HTMLElement>('[data-chat-msg-id]')[1]?.dataset.chatMsgTime;
    expect(badgeHost.querySelector('svg')).toBeNull();
    expect(initialTimeText).not.toBe(secondMsgTime);

    // Late ladder record arrives -> sender rank badge SVG appears on existing group node without rebuilding `#chat-messages`
    app.applyLobbyEvents({
      cursor: 103,
      events: [
        {
          sequence: 103,
          kind: 'ladder',
          payload: {
            records: [{ name: 'LateRankedCmdr', os: 44.0, rank: 1, wins: 50, losses: 2 }],
          },
        },
      ],
    });
    expect(chatBox.querySelector('[data-chat-block="group"]')).toBe(groupBefore);
    expect(badgeHost.querySelector('svg')).not.toBeNull();

    // Push 249 more messages from another user so total hits 251 -> evicts line 1 of `LateRankedCmdr`, keeping line 2 and updating group timestamp!
    const bulkEvents = Array.from({ length: 249 }, (_, idx) => ({
      sequence: 200 + idx,
      kind: 'chat' as const,
      payload: { from: { name: 'Chatter2' }, text: `Msg ${idx}`, sent_at: 1_700_001_000 + idx },
    }));
    app.applyLobbyEvents({ cursor: 350, events: bulkEvents });
    expect(chatBox.querySelector('[data-chat-block="group"]')).toBe(groupBefore);
    expect(groupBefore.querySelectorAll('[data-chat-msg-id]').length).toBe(1);
    expect(groupBefore.querySelector('[data-chat-group-time]')?.textContent).toBe(secondMsgTime);

    // 3. Switching from delegated `room` into `profile`, `maps`, `badges`, and `skirmish` clears prior delegation & handles Text-node targets safely
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.hostName = 'Halvor';
    app.state.activeRoom.joined = true;
    app.state.activeRoom.spectators = [{ id: 'sp-unseen', name: 'UnseenSpec', os: 0, isMe: false }];
    app.state.activeRoom.seats = [
      {
        id: 'human-a"b\\c',
        name: 'a"b\\c',
        isHost: false,
        isMe: false,
        isAi: false,
        os: null,
        badge: '',
        team: 0,
        country: 'America',
        colorIdx: 2,
        start: 1,
        ready: false,
      },
    ];
    app.openActiveRoom();
    const stage = document.getElementById('main-stage')!;
    // Special-character seat ID + spectator badge live patch work without CSS.escape issues
    app.applyLobbyEvents({
      cursor: 500,
      events: [
        { kind: 'map_status', payload: { from: app.state.activeRoom.seats[0].name, status: 1, revision: app.state.online.room.revision } },
        { sequence: 500, kind: 'ready', payload: { from: 'a"b\\c', ready: true, revision: app.state.online.room.revision } },
        {
          sequence: 501,
          kind: 'ladder',
          payload: {
            records: [{ name: 'UnseenSpec', os: 36.5, rank: 5, wins: 20, losses: 4 }],
          },
        },
      ],
    });
    expect(stage.querySelector('[data-room-seat-ready]')?.classList.contains('bg-[#36e388]')).toBe(true);
    expect(stage.querySelector('[data-room-spec-badge="UnseenSpec"] svg')).not.toBeNull();

    // Switch into non-delegated tabs (`profile` -> `skirmish`) and dispatch click/contextmenu directly on a Text node
    app.setTopSection('multiplayer', 'profile');
    const textNode = Array.from(stage.querySelectorAll('h1, span, div'))
      .map((el) => Array.from(el.childNodes).find((n) => n.nodeType === Node.TEXT_NODE))
      .find(Boolean)!;
    expect(textNode).toBeTruthy();
    expect(() => {
      textNode.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      textNode.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true }));
    }).not.toThrow();

    // 4. Leaderboard escapes `lobbyHostLabel()` when `lobbyUrl` contains HTML metacharacters and `stats === null`
    const prevUrl = app.state.online.lobbyUrl;
    try {
      app.state.online.lobbyUrl = 'https://evil.example/<img id="xss-probe" src=x>';
      app.state.online.stats = null;
      app.state.user.rank = 0;
      app.setTopSection('multiplayer', 'leaderboard');
      expect(document.getElementById('xss-probe')).toBeNull();
      expect(stage.textContent).toContain('evil.example/<img id="xss-probe" src=x>');
    } finally {
      app.state.online.lobbyUrl = prevUrl;
    }
  });

  it('preserves scroll positions across same-view renderAll updates and resets scroll when switching views', () => {
    mocks.isTauriRuntime.mockReturnValue(false);
    app.openActiveRoom();
    const stage = document.getElementById('main-stage')!;
    const roster = stage.querySelector<HTMLElement>('[data-scroll-key="room-roster-scroll"]')!;
    const options = stage.querySelector<HTMLElement>('[data-scroll-key="room-options-scroll"]')!;
    stage.scrollTop = 64;
    roster.scrollTop = 240;
    options.scrollTop = 140;

    // Background same-view re-render preserves scroll positions instead of jumping to top
    app.renderAll();
    expect(stage.scrollTop).toBe(64);
    expect(stage.querySelector<HTMLElement>('[data-scroll-key="room-roster-scroll"]')!.scrollTop).toBe(240);
    expect(stage.querySelector<HTMLElement>('[data-scroll-key="room-options-scroll"]')!.scrollTop).toBe(140);

    // Swapping keyed right-panel panes (`More Options` <-> core view) does NOT leak scrollTop across different scroll keys
    document.getElementById('room-more-options-btn')!.click();
    const moreScroll = stage.querySelector<HTMLElement>('[data-scroll-key="room-more-options-scroll"]')!;
    expect(moreScroll.scrollTop).toBe(0);
    moreScroll.scrollTop = 110;
    document.getElementById('room-more-options-back')!.click();
    expect(stage.querySelector<HTMLElement>('[data-scroll-key="room-options-scroll"]')!.scrollTop).toBe(0);

    // Color picker stays open on unrelated container scroll, closes on ancestor scroll, and supports keyboard selection
    const colorBtn = stage.querySelector<HTMLButtonElement>('[data-seat-color]')!;
    colorBtn.click();
    const colorMenu = document.getElementById('vera-color-menu')!;
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    const chatBox = document.getElementById('chat-messages')!;
    chatBox.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(colorMenu.classList.contains('hidden')).toBe(true);
    colorBtn.click();
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    stage.querySelector<HTMLElement>('[data-scroll-key="room-roster-scroll"]')!.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(colorMenu.classList.contains('hidden')).toBe(true);

    // Switching to another view resets stage scroll to the top
    app.setTopSection('skirmish', 'skirmish');
    expect(stage.scrollTop).toBe(0);
    expect(stage.querySelector<HTMLElement>('[data-scroll-key="sk-roster-scroll"]')!.scrollTop).toBe(0);
  });

  it('keeps Quick Team Setup and color picker open across background lobby snapshots, public member churn, streamMode flaps, unrelated scroll, and same-view room refreshes', () => {
    installCustomSelects();
    mocks.isTauriRuntime.mockReturnValue(true);
    app.state.online.connected = true;
    app.state.online.streamMode = 'ws';
    app.state.online.nickname = 'Halvor';
    app.state.online.playerId = 'p-halvor';
    app.state.online.account = true;
    app.state.online.members = [{ player_id: 'p-halvor', name: 'Halvor', flags: 0 }];
    const makeStats = (online: number, inGame: number, games24h: number, gamesTotal: number, rttMs: number) => ({
      ok: true,
      lobbyUrl: app.state.online.lobbyUrl,
      protocol: 4,
      workerVersion: '1.0.0',
      rttMs,
      online,
      inGame,
      openGames: 1,
      games24h,
      gamesTotal,
    });
    app.state.online.room.inRoom = true;
    app.state.online.room.isHost = true;
    app.state.online.room.channelName = 'Test Room';
    app.state.online.room.hostName = 'Halvor';
    app.state.activeRoom.joined = true;
    app.state.activeRoom.teamsCount = 2;
    app.state.activeRoom.seats = [
      {
        id: 'human-Halvor',
        name: 'Halvor',
        isHost: true,
        isMe: true,
        isAi: false,
        os: 24,
        badge: 'Major',
        team: 0,
        country: 'America',
        colorIdx: 0,
        start: 1,
        ready: true,
      },
      {
        id: 'ai-1',
        name: 'VERA AI (#1)',
        isHost: false,
        isMe: false,
        isAi: true,
        os: 20,
        badge: 'AI',
        team: 1,
        country: 'Random',
        colorIdx: 1,
        start: 0,
        ready: true,
        aiDifficulty: 1,
      },
    ];
    app.setTopSection('multiplayer', 'room');

    const stage = document.getElementById('main-stage')!;
    const roomTeamMenuBefore = document.getElementById('room-team-menu') as HTMLSelectElement;
    expect(roomTeamMenuBefore).not.toBeNull();
    roomTeamMenuBefore.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    const selectMenu = document.getElementById('vera-select-menu')!;
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(document.activeElement).toBe(roomTeamMenuBefore);

    // 1. Periodic 5s lobby-snapshot updates chrome telemetry without tearing down Room Studio or closing Quick Team Setup
    app.applyLobbySnapshot({
      channels: [],
      matches: [
        {
          match_id: 'watch-live-1',
          name: 'Showmatch',
          map: 'Heck',
          players: 2,
          names: ['A', 'B'],
          watchers: 3,
        },
      ],
      running: [],
      stats: makeStats(88, 14, 210, 9999, 22),
    });
    expect(document.getElementById('room-team-menu')).toBe(roomTeamMenuBefore);
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(document.querySelector('#sub-nav [data-sub="watch"]')?.textContent).toContain('(1)');

    // 2. Public lobby member_joined / member_left / buddies / visit-joined and streamMode-only lobby-status flaps
    // patch chrome + social drawer without tearing down #main-stage or closing Quick Team Setup
    app.togglePlayersDrawer(true);
    app.applyLobbyEvents({
      cursor: 10,
      events: [
        { sequence: 101, kind: 'joined', payload: { channel: { name: 'Lob_41_2', kind: 40 }, visit: true, members: [{ player_id: 'p-halvor', name: 'Halvor', flags: 0 }, { player_id: 'p2', name: 'Tanya', flags: 0 }] } },
        { sequence: 102, kind: 'member_joined', payload: { visit: true, member: { player_id: 'p3', name: 'Boris', flags: 0 } } },
        { sequence: 103, kind: 'buddies', payload: { names: ['Tanya'] } },
        { sequence: 104, kind: 'member_left', payload: { visit: true, name: 'Boris' } },
      ],
    });
    app.applyLobbyStatus({
      connected: true,
      streamMode: 'poll',
      lobbyUrl: app.state.online.lobbyUrl,
      playerId: 'p-halvor',
      nickname: 'Halvor',
      account: true,
      features: app.state.online.features,
      motd: app.state.online.motd,
      error: app.state.online.error,
    });
    expect(document.getElementById('room-team-menu')).toBe(roomTeamMenuBefore);
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(document.querySelector('[data-chrome-online-count]')?.textContent).toBe('(2)');
    expect(document.querySelector('#social-list [data-social-player="Tanya"]')).not.toBeNull();
    expect(document.querySelector('#social-list [data-social-player="Boris"]')).toBeNull();

    // 3. Unrelated scroll (chat auto-scroll or sibling roster list behind Quick Team Setup) keeps the dropdown open
    document.getElementById('chat-messages')!.dispatchEvent(new Event('scroll', { bubbles: false }));
    stage.querySelector<HTMLElement>('[data-scroll-key="room-roster-scroll"]')!.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);

    // Wheel boundary, horizontal drift, and single-tick overshoot clamping prevent scroll chaining into #main-stage
    Object.defineProperty(selectMenu, 'scrollHeight', { value: 320, configurable: true });
    Object.defineProperty(selectMenu, 'clientHeight', { value: 280, configurable: true });
    selectMenu.scrollTop = 0;
    const wheelUpAtTop = new WheelEvent('wheel', { deltaY: -40, bubbles: true, cancelable: true });
    selectMenu.dispatchEvent(wheelUpAtTop);
    expect(wheelUpAtTop.defaultPrevented).toBe(true);
    const wheelHoriz = new WheelEvent('wheel', { deltaX: 15, deltaY: 0, bubbles: true, cancelable: true });
    selectMenu.dispatchEvent(wheelHoriz);
    expect(wheelHoriz.defaultPrevented).toBe(true);
    const wheelDownMid = new WheelEvent('wheel', { deltaY: 20, bubbles: true, cancelable: true });
    selectMenu.dispatchEvent(wheelDownMid);
    expect(wheelDownMid.defaultPrevented).toBe(false);
    const wheelOvershoot = new WheelEvent('wheel', { deltaY: 120, deltaMode: 0, bubbles: true, cancelable: true });
    selectMenu.dispatchEvent(wheelOvershoot);
    expect(wheelOvershoot.defaultPrevented).toBe(true);
    expect(selectMenu.scrollTop).toBe(40);
    const wheelDownAtBottom = new WheelEvent('wheel', { deltaY: 20, bubbles: true, cancelable: true });
    selectMenu.dispatchEvent(wheelDownAtBottom);
    expect(wheelDownAtBottom.defaultPrevented).toBe(true);

    // 4. Same-view renderAll with identical options preserves exact menu button nodes, scrollTop, focus, and suppresses deferred scroll-restore close (including subpixel & clamp-to-0)
    const playersVsAiBtnBefore = Array.from(selectMenu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).find(
      (b) => b.textContent?.includes('Players vs AI')
    )!;
    expect(playersVsAiBtnBefore).not.toBeNull();
    playersVsAiBtnBefore.dispatchEvent(new MouseEvent('mouseenter', { bubbles: true }));
    selectMenu.scrollTop = 18;
    stage.scrollTop = 48;
    expect(document.activeElement).toBe(roomTeamMenuBefore);
    app.renderAll();
    const roomTeamMenuAfter = document.getElementById('room-team-menu') as HTMLSelectElement;
    expect(roomTeamMenuAfter).not.toBe(roomTeamMenuBefore);
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(roomTeamMenuAfter.getAttribute('data-dropdown-open')).toBe('true');
    expect(document.activeElement).toBe(roomTeamMenuAfter);
    expect(selectMenu.scrollTop).toBe(18);
    expect(selectMenu.contains(playersVsAiBtnBefore)).toBe(true);
    // Deferred scroll event matching the restored stage.scrollTop (within 1px) does NOT dismiss the restored menu
    stage.scrollTop = 48.5;
    stage.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    // Clicking a preserved fast-path button commits cleanly onto the replacement <select>
    app.state.activeRoom.seats[1].team = 0; // put AI on team 0 first so Players vs AI makes a visible change
    playersVsAiBtnBefore.click();
    expect(selectMenu.classList.contains('hidden')).toBe(true);
    expect(app.state.activeRoom.seats[0].team).toBe(0);
    expect(app.state.activeRoom.seats[1].team).toBe(1);

    // Ancestor scroll clamping to 0 across same-view renderAll still suppresses its deferred scroll event, while a real scroll closes the menu
    const teamMenuForClamp = document.getElementById('room-team-menu') as HTMLSelectElement;
    teamMenuForClamp.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    stage.scrollTop = 48;
    const clampSnap = captureOpenCustomSelect(stage);
    expect(clampSnap?.ancestorScrolls.get(stage)).toEqual({ top: 48, left: 0 });
    // Simulate shorter re-rendered content clamping stage.scrollTop down to 0
    const replacementClone = teamMenuForClamp.cloneNode(true) as HTMLSelectElement;
    teamMenuForClamp.replaceWith(replacementClone);
    stage.scrollTop = 0;
    restoreOrCloseCustomSelect(stage, clampSnap);
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    // Deferred scroll event at clamped 0 is suppressed; a real subsequent scroll closes the menu
    stage.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    stage.scrollTop = 24;
    stage.dispatchEvent(new Event('scroll', { bubbles: false }));
    expect(selectMenu.classList.contains('hidden')).toBe(true);
    app.renderAll();

    // 4b. data-*-matched selects (no id, e.g. data-seat-country) stay open across same-view renderAll and commit cleanly
    const countrySelBefore = stage.querySelector<HTMLSelectElement>('[data-seat-country="human-Halvor"]')!;
    countrySelBefore.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    app.renderAll();
    const countrySelAfter = stage.querySelector<HTMLSelectElement>('[data-seat-country="human-Halvor"]')!;
    expect(countrySelAfter).not.toBe(countrySelBefore);
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(countrySelAfter.getAttribute('data-dropdown-open')).toBe('true');
    expect(document.activeElement).toBe(countrySelAfter);
    const koreaBtn = Array.from(selectMenu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).find(
      (b) => b.textContent?.trim() === 'Korea'
    )!;
    koreaBtn.click();
    expect(selectMenu.classList.contains('hidden')).toBe(true);
    expect(app.state.activeRoom.seats[0].country).toBe('Korea');

    // 5. Same-view renderAll when options change (adding a 2nd AI enables "2 AI Teams") preserves scrollTop & highlight while refreshing items live
    const teamMenuForSlow = document.getElementById('room-team-menu') as HTMLSelectElement;
    teamMenuForSlow.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    const pvaSlowBtn = Array.from(selectMenu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).find((b) =>
      b.textContent?.includes('Players vs AI')
    )!;
    pvaSlowBtn.dispatchEvent(new MouseEvent('mouseenter', { bubbles: true }));
    selectMenu.scrollTop = 14;
    const twoAiBefore = Array.from(selectMenu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).find((b) =>
      b.textContent?.includes('2 AI Teams')
    )!;
    expect(twoAiBefore.disabled).toBe(true);
    app.state.activeRoom.seats.push({
      id: 'ai-2',
      name: 'VERA AI (#2)',
      isHost: false,
      isMe: false,
      isAi: true,
      os: 20,
      badge: 'AI',
      team: 0,
      country: 'Random',
      colorIdx: 2,
      start: 0,
      ready: true,
      aiDifficulty: 1,
    });
    app.renderAll();
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    expect(selectMenu.scrollTop).toBe(14);
    expect(
      selectMenu.querySelector<HTMLButtonElement>('.vera-select-item.is-highlighted')?.textContent
    ).toContain('Players vs AI');
    const twoAiAfter = Array.from(selectMenu.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]')).find((b) =>
      b.textContent?.includes('2 AI Teams')
    )!;
    expect(twoAiAfter.disabled).toBe(false);
    twoAiAfter.click();
    expect(selectMenu.classList.contains('hidden')).toBe(true);
    const aiTeams = app.state.activeRoom.seats.filter((s) => s.isAi).map((s) => s.team);
    expect(new Set(aiTeams).size).toBe(2);

    // 5b. Color picker stays open across 5s snapshot, wheel boundaries, and same-view renderAll (even when seat objects are replaced) and commits onto live seat
    const colorBtnBefore = stage.querySelector<HTMLButtonElement>('[data-seat-color="human-Halvor"]')!;
    colorBtnBefore.click();
    const colorMenu = document.getElementById('vera-color-menu')!;
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    Object.defineProperty(colorMenu, 'scrollHeight', { value: 420, configurable: true });
    Object.defineProperty(colorMenu, 'clientHeight', { value: 300, configurable: true });
    colorMenu.scrollTop = 0;
    const colorWheelUp = new WheelEvent('wheel', { deltaY: -30, bubbles: true, cancelable: true });
    colorMenu.dispatchEvent(colorWheelUp);
    expect(colorWheelUp.defaultPrevented).toBe(true);
    const colorWheelHoriz = new WheelEvent('wheel', { deltaX: 20, deltaY: 0, bubbles: true, cancelable: true });
    colorMenu.dispatchEvent(colorWheelHoriz);
    expect(colorWheelHoriz.defaultPrevented).toBe(true);
    colorMenu.scrollTop = 32;
    app.applyLobbySnapshot({
      channels: [],
      matches: [],
      running: [],
      stats: makeStats(90, 15, 215, 10005, 21),
    });
    expect(stage.querySelector('[data-seat-color="human-Halvor"]')).toBe(colorBtnBefore);
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    // Replace seats array with cloned seat objects (as options hydration does) and trigger same-view renderAll
    app.state.activeRoom.seats = app.state.activeRoom.seats.map((seat) => ({ ...seat }));
    app.renderAll();
    const colorBtnAfter = stage.querySelector<HTMLButtonElement>('[data-seat-color="human-Halvor"]')!;
    expect(colorBtnAfter).not.toBe(colorBtnBefore);
    expect(colorMenu.classList.contains('hidden')).toBe(false);
    expect(colorBtnAfter.getAttribute('data-color-menu-open')).toBe('true');
    expect(colorMenu.scrollTop).toBe(32);
    colorMenu.querySelector<HTMLButtonElement>('[data-color-pick="5"]')!.click();
    expect(colorMenu.classList.contains('hidden')).toBe(true);
    expect(app.state.activeRoom.seats[0].colorIdx).toBe(5);

    // 5c. Host handover removing/disabling a select or switching to another room closes the open dropdown cleanly
    const teamMenuBeforeHandover = document.getElementById('room-team-menu') as HTMLSelectElement;
    teamMenuBeforeHandover.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    app.state.online.room.isHost = false;
    app.renderAll();
    expect(document.getElementById('room-team-menu')).toBeNull();
    expect(selectMenu.classList.contains('hidden')).toBe(true);

    app.state.online.room.isHost = true;
    app.state.activeRoom.id = 'room-alpha';
    app.renderAll();
    (document.getElementById('room-team-menu') as HTMLSelectElement).dispatchEvent(
      new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true })
    );
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    app.state.activeRoom.id = 'room-beta';
    app.renderAll();
    expect(selectMenu.classList.contains('hidden')).toBe(true);

    // 6. Skirmish view stays intact on 5s lobby-snapshot and non-visit public lobby churn (!inRoom), while switching views closes an open menu
    app.state.online.room.inRoom = false;
    app.setTopSection('skirmish', 'skirmish');
    const skTeamMenu = document.getElementById('sk-team-menu') as HTMLSelectElement;
    skTeamMenu.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
    expect(selectMenu.classList.contains('hidden')).toBe(false);
    app.applyLobbySnapshot({
      channels: [],
      matches: [],
      running: [],
      stats: makeStats(95, 18, 225, 10050, 20),
    });
    app.applyLobbyEvents({
      cursor: 11,
      events: [
        { sequence: 105, kind: 'member_joined', payload: { member: { player_id: 'p4', name: 'Yuri', flags: 0 } } },
        { sequence: 106, kind: 'member_left', payload: { name: 'Yuri' } },
      ],
    });
    expect(document.getElementById('sk-team-menu')).toBe(skTeamMenu);
    expect(selectMenu.classList.contains('hidden')).toBe(false);

    // Navigating away closes the dropdown cleanly; Leaderboard patches stats in-place; Open Lobbies refreshes on snapshot
    app.setTopSection('multiplayer', 'leaderboard');
    expect(selectMenu.classList.contains('hidden')).toBe(true);
    const lbSearch = document.getElementById('lb-search') as HTMLInputElement;
    app.applyLobbySnapshot({
      channels: [],
      matches: [],
      running: [],
      stats: makeStats(101, 22, 312, 12345, 19),
    });
    expect(document.getElementById('lb-search')).toBe(lbSearch);
    expect(document.querySelector('[data-lb-stats-summary]')?.textContent).toContain('312');

    // Profile view DOES re-render on streamMode change (since profile displays ws vs poll)
    app.setTopSection('multiplayer', 'profile');
    app.applyLobbyStatus({
      connected: true,
      streamMode: 'ws',
      lobbyUrl: app.state.online.lobbyUrl,
      playerId: 'p-halvor',
      nickname: 'Halvor',
      account: true,
      features: app.state.online.features,
      motd: app.state.online.motd,
      error: app.state.online.error,
    });
    expect(stage.textContent).toContain('WS');

    // Open Lobbies DOES refresh its channel list on lobby-snapshot
    app.setTopSection('multiplayer', 'lobbies');
    app.applyLobbySnapshot({
      channels: [
        {
          id: 'chan-live-99',
          kind: 41,
          max_users: 4,
          users: 1,
          tournament: 0,
          flags: 0,
          game_flags: 0,
          ping: 15,
          name: 'Snapshot Room 99',
          ex_info: '25,0,0,0,0,',
        },
      ],
      matches: [],
      running: [],
      stats: makeStats(102, 23, 315, 12348, 18),
    });
    expect(stage.textContent).toContain('Snapshot Room 99');
  });
});
