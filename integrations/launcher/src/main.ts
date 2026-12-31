import './styles.css';
import './features/play.css';
import './features/socialDock.css';
import {
  DEFAULT_AUDIO_CUE_EVENTS,
  DEFAULT_ENGINE_SETTINGS,
  configureDiscordRpc,
  detectInstall,
  fetchLobbyStats,
  fetchLobbyStatus,
  getDiscordRpcStatus,
  getEngineStatus,
  isTauriRuntime,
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
  pickRa2FolderDialog,
  pickVeraBinaryDialog,
  sendLobbyChat,
  sendLobbyCommand,
  takePendingDeepLinks,
  type DeepLinkAction,
} from './backend/tauriBridge';
import { createAudioAndPresenceController } from './controllers/audioAndPresenceController';
import { createEngineController } from './controllers/engineController';
import {
  APP_REVEAL_FAILSAFE_MS,
  APP_REVEAL_INSTALL_WAIT_MS,
  createFileDropAndStartupController,
} from './controllers/fileDropAndStartupController';
import { createOnlineController, type LiveTickDirtyFlags } from './controllers/onlineController';
import { createRoomActions, onlineSeqRuntime } from './controllers/roomActions';
import { createUpdatesController } from './controllers/updatesController';
import { initSpinningEarth, type EarthController } from './earth/spinningEarth';
import { clampAudioVolume } from './features/audioCues';
import { normalizeAvatarId, saveLocalPreviewAvatarId } from './features/avatars';
import {
  captureOpenColorPicker,
  closeColorPickerMenuIfDetached,
  restoreOrCloseColorPicker,
} from './features/colorPicker';
import {
  captureOpenCustomSelect,
  closeCustomSelectMenuIfDetached,
  installCustomSelects,
  restoreOrCloseCustomSelect,
} from './features/customSelect';
import { saveLocalRecentMaps } from './features/mapLibraryTools';
import { DEFAULT_MENU_MUSIC_VOLUME, clampMenuMusicVolume } from './features/menuMusic';
import { resolvePageRecipient } from './features/onlineCompat';
import type { PreflightBannerHandlers, PreflightEngineSnapshot } from './features/preflight';
import {
  DEFAULT_RMG_ADVANCED,
  RMG_HISTORY_MAX,
  normalizeTranslateLang,
  parseChatCommand,
} from './features/rmgAndChat';
import type { SettingsTab } from './features/settingsModal';
import { updateLiveDownloadProgressDom } from './features/updateModal';
import { detectSystemUiLang, normalizeUiLang, type UiLang } from './i18n/translations';
import type { ChatMessage, HostMapDraft } from './state/catalog';
import { applyManualInstallDetection, programSelection, selectGameProgram } from './state/gameProgram';
import { hydrateSkirmishSetup, persistConfig, recordRecentMap } from './state/persistence';
import { hydratePreferences, isPage, pages } from './state/playPreferences';
import { L, hasActiveRoom, isLiveOnline, state } from './state/store';
import {
  applyUiScale,
  normalizeBackdropMode,
  preserveFocusedInputSelection,
  restoreScrollPositions,
  setStageDelegation,
  showToast,
  snapshotScrollPositions,
  syncLauncherViewport,
} from './ui/dom';
import {
  cleanupActiveTeamDrag,
  cleanupMapLibraryObservers,
  clearTeamDragOnContainer,
  ensureHdPreview,
  registerMapPreviewHooks,
  resetPreviewStabilityState,
  setHtmlPreservingImages,
} from './ui/mapPreviews';
import { getDisplayLobbies, getFilteredLobbies } from './ui/rosterAndLobbyFormat';
import { renderBadgesCollection } from './views/badges';
import { renderCampaignPreview } from './views/campaign';
import {
  appendLocalChatNotice as appendLocalChatNoticeWithCtx,
  patchChatMessageTranslationDom,
  patchChatSenderBadgesDom,
  patchSocialListRatingsDom,
  renderChatDrawer as renderChatDrawerWithCtx,
  renderChatHeaderIndicators,
  renderSocialList as renderSocialListWithCtx,
  setChatChannel as setChatChannelWithCtx,
  toggleChatDrawer as toggleChatDrawerWithCtx,
  togglePlayersDrawer as togglePlayersDrawerWithCtx,
  wireSocialDock,
  type ChatDrawersContext,
} from './views/chatDrawers';
import {
  closeLangMenu,
  getSubTabsFor,
  patchChromeTelemetryDom,
  renderChrome as renderChromeWithCtx,
  renderLiveActivityHud as renderLiveActivityHudWithCtx,
  setUiLang as setUiLangWithCtx,
  toggleLangMenu as toggleLangMenuWithCtx,
  togglePlanetView as togglePlanetViewWithCtx,
  toggleUiLang as toggleUiLangWithCtx,
  type ChromeViewContext,
} from './views/chrome';
import { patchLeaderboardStatsDom, renderLeaderboard } from './views/leaderboard';
import { renderMapLibrary } from './views/mapLibrary';
import { createAuthAndPlayerModals, type OnlineAuthTab } from './views/modals/authAndPlayerModals';
import { createCommandAndSettingsModals } from './views/modals/commandAndSettingsModals';
import { createMapModals } from './views/modals/mapModals';
import {
  closeModal,
  openModal,
  refreshActiveModal,
  registerModalHostHooks,
  renderLaunchOverlay,
} from './views/modals/modalHost';
import { bindModPicker, renderModsProbe } from './views/mods';
import { patchOpenLobbiesTelemetryDom, renderOpenLobbies } from './views/openLobbies';
import { openMasteredMapInLauncher, renderProfile } from './views/profile';
import {
  cleanupQuickMatchObservers,
  handleQuickMatchCardsInspected,
  patchQuickMatchLiveDom,
  renderQuickMatch,
} from './views/quickMatch';
import { renderReplays } from './views/replays';
import { patchRoomStudioLiveDom, renderRoomStudio } from './views/roomStudio';
import { renderSkirmishPreview } from './views/skirmish';
import { renderHome } from './views/home';
import { renderWatchLive, resetWatchLiveSpotlight } from './views/watchLive';

let earthCtrl: EarthController | null = null;

function syncEarthBackdropState(): void {
  earthCtrl?.setMode(state.engine.backdropMode);
  earthCtrl?.setPaused('engine-running', Boolean(state.engine.running) && state.engine.pauseBackdropInGame);
}

function getPreflightSnapshot(): PreflightEngineSnapshot {
  return {
    veraBin: state.engine.veraBin,
    rejectedVeraBin: state.engine.rejectedVeraBin,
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

function hostRoomWithMap(draft: HostMapDraft): void {
  if (isLiveOnline() && state.online.room.inRoom) {
    showToast(
      L(
        'Leave your current room before hosting a new room.',
        '请先离开当前房间，再创建新房间。',
        'Verlasse zuerst deinen aktuellen Raum, bevor du einen neuen erstellst.',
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
    authModals.openOnlineAuthModal('signin', '', {
      tone: 'ok',
      text: L(
        `Sign in to host a room with "${draft.name}".`,
        `登录后即可使用「${draft.name}」创建在线房间。`,
        `Melde dich an, um einen Raum mit „${draft.name}“ zu hosten.`,
        `ลงชื่อเข้าใช้เพื่อสร้างห้องด้วยแผนที่ "${draft.name}"`,
        `Đăng nhập để tạo phòng với bản đồ "${draft.name}".`
      ),
    });
    return;
  }
  mapModals.openCreateRoomModal({ preselectedMap: draft });
}

function toggleFavoriteMap(key: string): void {
  const idx = state.favoriteMaps.indexOf(key);
  if (idx >= 0) state.favoriteMaps.splice(idx, 1);
  else state.favoriteMaps.unshift(key);
  engineCtrl.syncAchievementsNow({ notify: true });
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

function selectUserAvatar(avatarId: string): void {
  const normalized = normalizeAvatarId(avatarId);
  if (state.user.avatarId === normalized) return;
  state.user.avatarId = normalized;
  saveLocalPreviewAvatarId(normalized);
  void persistConfig();
  renderAll();
}

// =========================================================================
// Navigation & Quick Match Timer
// =========================================================================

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
      .then((ev) => onlineCtrl.applyLobbyEvents(ev))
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
      .then((ev) => onlineCtrl.applyLobbyEvents(ev))
      .catch(() => {});
  }
}

// The game may have outlived the previous launcher. This process won't
// receive its exit event, so check again once the player returns here.
function checkForInterruptedGame(): void {
  if (!isLiveOnline() || state.online.connected || state.online.rejoining ||
      state.online.signInBusy || state.online.rejoinOffer || state.engine.running) return;
  void onlineCtrl.refreshRejoinOffer().then((found) => {
    if (found) renderAll();
  });
}

function maybeVisitLobbyIfSeated(targetSub: string): void {
  if (targetSub === 'room') {
    if (state.chatChannel === 'room') {
      maybeEndLobbyVisit();
    }
    return;
  }
  if (targetSub === 'lobbies') {
    checkForInterruptedGame();
    maybeStartLobbyVisit();
  }
}

function rememberPage(id: string) {
  const page = id === 'room' ? 'lobbies' : id;
  if (!isPage(page) || state.lastPage === page) return;
  state.lastPage = page;
  if (isTauriRuntime()) void persistConfig();
}

function setTopSection(section: string, preferredSub?: string): void {
  if (state.planetView) togglePlanetView();
  const norm = section === 'custom' ? 'multiplayer' : section;
  state.topSection = norm;
  const subs = getSubTabsFor(norm, engineCtrl.getEvaluatedAchievements);
  const nextSub =
    preferredSub && subs.some((s) => s.id === preferredSub) ? preferredSub : subs[0].id;
  state.subTab = nextSub;
  rememberPage(nextSub);
  if (nextSub === 'room') state.chatChannel = 'room';
  maybeVisitLobbyIfSeated(nextSub);
  if (nextSub === 'profile' || nextSub === 'badges') void onlineCtrl.ensureMyProfileLoaded(false);
  renderAll();
  if (nextSub === 'maps' && state.mapLibView === 'online') void onlineCtrl.ensureOnlineMapCatalog(false);
  if (nextSub === 'mods') void engineCtrl.refreshMods();
}

function setSubTab(id: string): void {
  rememberPage(id);
  if (state.planetView) togglePlanetView();
  state.subTab = id;
  if (id === 'room') state.chatChannel = 'room';
  maybeVisitLobbyIfSeated(id);
  if (id === 'profile' || id === 'badges') void onlineCtrl.ensureMyProfileLoaded(false);
  renderAll();
  if (id === 'maps' && state.mapLibView === 'online') void onlineCtrl.ensureOnlineMapCatalog(false);
  if (id === 'mods') void engineCtrl.refreshMods();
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

function stopQuickMatchSearchTimer(): void {
  onlineSeqRuntime.qmQueueStartSeq += 1;
  state.qm.searching = false;
  state.qm.elapsed = 0;
  state.qm.pool = null;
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
    onlineCtrl.cancelQuickMatch();
  }
}

async function handleDeepLinkAction(action: DeepLinkAction, replayed = false): Promise<void> {
  if (!replayed) {
    audioCtrl.triggerLobbyCue(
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
    mapModals.openRandomMapModal(action.shareCode);
    showToast(
      L(
        `Loaded map seed from invite: ${action.shareCode}`,
        `已从邀请链接加载地图种子：${action.shareCode}`,
        `Karten-Seed aus Einladung geladen: ${action.shareCode}`,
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
        roomActions.triggerLobbyPrimary(match.id);
      } else {
        showToast(
          L(
            `Preview mode: received room invite "${action.roomName}"`,
            `预览模式：收到房间邀请「${action.roomName}」`,
            `Vorschaumodus: Raumeinladung „${action.roomName}“ erhalten`,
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
          `Bei VERA 20000 Online anmelden, um „${action.roomName}“ beizutreten`,
          `ลงชื่อเข้าใช้ VERA 20000 Online เพื่อเข้าร่วมห้อง "${action.roomName}"`,
          `Đăng nhập VERA 20000 Online để tham gia phòng "${action.roomName}"`
        ),
        'info'
      );
      authModals.openOnlineAuthModal('signin');
      return;
    }
    const targetLower = action.roomName.toLowerCase();
    // Joining the room again would bring it back without its settings.
    if (onlineCtrl.staysIn(action.roomName)) {
      leaveQuickMatchQueueIfActive(true);
      openActiveRoom();
      return;
    }
    const joined = () => {
      // The page of a search begun since stays open, and the room may have closed.
      if (state.qm.searching || !hasActiveRoom()) return;
      openActiveRoom();
      showToast(
        L(
          `Joined room from invite: ${action.roomName}`,
          `已通过邀请链接加入房间：${action.roomName}`,
          `Raum über Einladung beigetreten: ${action.roomName}`,
          `เข้าร่วมห้องจากคำเชิญแล้ว: ${action.roomName}`,
          `Đã vào phòng qua lời mời: ${action.roomName}`
        ),
        'success'
      );
    };
    const locked = !action.password && getDisplayLobbies().find(
      (r) => r.name.toLowerCase() === targetLower && r.locked
    );
    if (locked) authModals.openJoinPasswordModal(locked.name, joined);
    else await onlineCtrl.joinRoom(action.roomName, action.password || '', joined);
    return;
  }

  if (action.kind === 'watch') {
    setTopSection('multiplayer', 'watch');
    if (!isTauriRuntime()) {
      authModals.openWatchLaunchModal(action.matchId);
      return;
    }
    if (!state.online.connected) {
      state.pendingHostMap = null;
      state.pendingDeepLink = action;
      showToast(
        L(
          'Sign in to VERA 20000 Online to watch this live match',
          '请先登录 VERA 20000 Online 以观战该对局',
          'Bei VERA 20000 Online anmelden, um dieses Live-Match anzusehen',
          'ลงชื่อเข้าใช้ VERA 20000 Online เพื่อชมแมตช์สดนี้',
          'Đăng nhập VERA 20000 Online để xem trực tiếp trận này'
        ),
        'info'
      );
      authModals.openOnlineAuthModal('signin');
      return;
    }
    const existing = getDisplayLobbies().find((x) => x.id === action.matchId);
    if (existing) {
      if (existing.status === 'watch') {
        authModals.openWatchLaunchModal(existing.id);
      } else if (existing.otherVersion) {
        showToast(
          existing.version
            ? L(
                `This game runs VERA20k v${existing.version} (different from your version)`,
                `该对局运行 VERA20k v${existing.version}（与您的版本不同）`,
                `Dieses Spiel läuft auf VERA20k v${existing.version} (andere Version)`,
                `เกมนี้ใช้ VERA20k v${existing.version} (ต่างจากเวอร์ชันของคุณ)`,
                `Trận này chạy VERA20k v${existing.version} (khác phiên bản của bạn)`
              )
            : L(
                'This game runs a different VERA20k version',
                '该对局运行不同版本的 VERA20k',
                'Dieses Spiel läuft auf einer anderen VERA20k-Version',
                'เกมนี้ใช้ VERA20k คนละเวอร์ชัน',
                'Trận này chạy phiên bản VERA20k khác'
              ),
          'warning'
        );
      } else {
        showToast(
          L(
            'This match is not watchable.',
            '该对局无法观战。',
            'Dieses Match kann nicht angesehen werden.',
            'แมตช์นี้ไม่สามารถรับชมได้',
            'Trận đấu này không thể xem trực tiếp.'
          ),
          'info'
        );
      }
    } else {
      void onlineCtrl.triggerRealWatchMatch(action.matchId);
    }
  }
}

// =========================================================================
// Controllers & Modals Composition
// =========================================================================

const audioCtrl = createAudioAndPresenceController({
  renderChrome: () => renderChrome(),
  toggleChatDrawer: (force) => toggleChatDrawer(force),
  togglePlayersDrawer: (force) => togglePlayersDrawer(force),
});

const engineCtrl = createEngineController({
  onModChanged: () => {
    if (state.user.activeMod && isQuickMatchQueued()) leaveQuickMatchQueueIfActive(true);
    onlineCtrl.refreshRoomMod();
  },
  renderAll: () => renderAll(),
  setTopSection: (s, sub) => setTopSection(s, sub),
  openAccountModal: (tab?: SettingsTab) => commandModals.openAccountModal(tab),
  syncEarthBackdropState,
  syncMenuMusicState: (fromGesture) => audioCtrl.syncMenuMusicState(fromGesture),
  publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
  promoteRoomQueue: () => roomActions.promoteRoomQueue(),
  balanceTeamsByOs: () => roomActions.balanceTeamsByOs(),
  applyTeamStarts: () => roomActions.applyTeamStarts(),
  applyTeamColors: () => roomActions.applyTeamColors(),
  applyLobbyEvents: (ev) => onlineCtrl.applyLobbyEvents(ev),
  applyLobbySnapshot: (snap) => onlineCtrl.applyLobbySnapshot(snap),
  ensureMyProfileLoaded: (force) => onlineCtrl.ensureMyProfileLoaded(force),
  abandonUnstartedMatch: (matchId) => onlineCtrl.abandonUnstartedMatch(matchId),
  leaveQuickMatchRoom: (match) => onlineCtrl.leaveQuickMatchRoom(match),
});

const dropAndStartupCtrl = createFileDropAndStartupController({
  renderAll: () => renderAll(),
  refreshEngineProbe: (silent) => engineCtrl.refreshEngineProbe(silent),
  refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
  triggerRealReplayLaunch: (path) => engineCtrl.triggerRealReplayLaunch(path),
  getEarthCtrl: () => earthCtrl,
  menuMusicController: audioCtrl.menuMusicController,
});

const updatesCtrl = createUpdatesController({
  renderChrome: () => renderChrome(),
  refreshEngineProbe: (silent) => engineCtrl.refreshEngineProbe(silent),
});

const onlineCtrl = createOnlineController({
  renderAll: () => renderAll(),
  renderChrome: () => renderChrome(),
  applyLiveTickDomPatches: (flags) => applyLiveTickDomPatches(flags),
  patchChatMessageTranslation: (msg: ChatMessage) => patchChatMessageTranslationDom(msg, chatCtx),
  openAccountModal: (tab?: SettingsTab) => commandModals.openAccountModal(tab),
  openOnlineAuthModal: (tab?: OnlineAuthTab) => authModals.openOnlineAuthModal(tab),
  openCreateRoomModal: (opts) => mapModals.openCreateRoomModal(opts),
  openJoinPasswordModal: (roomName, joined) => authModals.openJoinPasswordModal(roomName, joined),
  getInstalledEngineVersionString: () => updatesCtrl.getInstalledEngineVersionString(),
  refreshUpdates: (silent) => updatesCtrl.refreshUpdates(silent),
  ensureQuickMatchProbeReady: () => engineCtrl.ensureQuickMatchProbeReady(),
  ensureQuickMatchSearchTimerStarted,
  stopQuickMatchSearchTimer,
  leaveQuickMatchQueueIfActive,
  invalidatePendingBotTakeover: () => roomActions.invalidatePendingBotTakeover(),
  promoteRoomQueue: () => roomActions.promoteRoomQueue(),
  syncAchievementsNow: (opts) => engineCtrl.syncAchievementsNow(opts),
  triggerLobbyCue: (kind, title, body, force) => audioCtrl.triggerLobbyCue(kind, title, body, force),
  handleDeepLinkAction,
});

const roomActions = createRoomActions({
  renderAll: () => renderAll(),
  openActiveRoom,
  openOnlineAuthModal: (tab?: OnlineAuthTab) => authModals.openOnlineAuthModal(tab),
  openJoinPasswordModal: (roomName, joined) => authModals.openJoinPasswordModal(roomName, joined),
  openWatchLaunchModal: (id) => authModals.openWatchLaunchModal(id),
  applyLobbyEvents: (ev) => onlineCtrl.applyLobbyEvents(ev),
  joinRoom: (name, key, joined) => onlineCtrl.joinRoom(name, key, joined),
  moveTo: (name, ask) => onlineCtrl.moveTo(name, ask),
  newPicks: () => onlineCtrl.newPicks(),
  outdatePicks: (heard) => onlineCtrl.outdatePicks(heard),
  staysIn: (name) => onlineCtrl.staysIn(name),
  failQuickMatch: (err) => onlineCtrl.failQuickMatch(err),
  publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
  sendGuestChoice: (obs) => onlineCtrl.sendGuestChoice(obs),
  isQuickMatchQueued,
  ensureQuickMatchSearchTimerStarted,
  stopQuickMatchSearchTimer,
  leaveQuickMatchQueueIfActive,
  ensureQuickMatchProbeReady: () => engineCtrl.ensureQuickMatchProbeReady(),
});

const authModals = createAuthAndPlayerModals({
  renderAll: () => renderAll(),
  applyLobbyEvents: (ev) => onlineCtrl.applyLobbyEvents(ev),
  joinRoom: (name, key, joined) => onlineCtrl.joinRoom(name, key, joined),
  clearLocalOnlineSessionState: () => onlineCtrl.clearLocalOnlineSessionState(),
  openAccountModal: (tab?: SettingsTab) => commandModals.openAccountModal(tab),
  performSignIn: (req) => onlineCtrl.performSignIn(req),
  performSignOut: () => onlineCtrl.performSignOut(),
  toggleChatDrawer: (force) => toggleChatDrawer(force),
  triggerRealSkirmishLaunch: () => engineCtrl.triggerRealSkirmishLaunch(),
  triggerRealWatchMatch: (matchId, password) => onlineCtrl.triggerRealWatchMatch(matchId, password),
});

const mapModals = createMapModals({
  renderAll: () => renderAll(),
  refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
  publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
  openActiveRoom,
  setTopSection,
  hostRoomWithMap,
  syncAchievementsNow: (opts) => engineCtrl.syncAchievementsNow(opts),
  moveTo: (name, ask) => onlineCtrl.moveTo(name, ask),
  enterRoom: (r, asSpec) => roomActions.enterRoom(r, asSpec),
  openAccountModal: (tab?: SettingsTab) => commandModals.openAccountModal(tab),
  openOnlineAuthModal: (tab, prefill, inlineMsg, initialDeleteMode) =>
    authModals.openOnlineAuthModal(tab, prefill, inlineMsg, initialDeleteMode),
  pickMyStart: (n) => roomActions.pickMyStart(n),
  useMapInRoom: (id) => roomActions.useMapInRoom(id),
});

const commandModals = createCommandAndSettingsModals({
  refreshGameRules: () => engineCtrl.ensureSkirmishRulesReady(true),
  renderAll: () => renderAll(),
  setTopSection,
  openActiveRoom,
  openUpdatesCenter: () => updatesCtrl.openUpdatesCenter(),
  openOnlineAuthModal: (tab) => authModals.openOnlineAuthModal(tab),
  openCreateRoomModal: () => mapModals.openCreateRoomModal(),
  openRandomMapModal: (code, target) => mapModals.openRandomMapModal(code, target),
  openCreditsRoll: () => audioCtrl.openCreditsRoll(),
  isCreditsUiEnabled: () => audioCtrl.isCreditsUiEnabled(),
  getPendingUpdateSummary: () => updatesCtrl.getPendingUpdateSummary(),
  getCurrentDiscordPresence: () => audioCtrl.getCurrentDiscordPresence(),
  syncDiscordPresence: (force) => audioCtrl.syncDiscordPresence(force),
  syncEarthBackdropState,
  syncMenuMusicState: (fromGesture) => audioCtrl.syncMenuMusicState(fromGesture),
  menuMusicController: audioCtrl.menuMusicController,
  selectMenuMusicTrack: (idx) => audioCtrl.selectMenuMusicTrack(idx),
  skipMenuMusicTrack: () => audioCtrl.skipMenuMusicTrack(),
  setMenuMusicExtraTracks: (en) => audioCtrl.setMenuMusicExtraTracks(en),
  toggleMenuMusicMute: () => audioCtrl.toggleMenuMusicMute(),
  toggleAudioCuesMute: () => audioCtrl.toggleAudioCuesMute(),
  triggerLobbyCue: (kind, title, body, force) => audioCtrl.triggerLobbyCue(kind, title, body, force),
  playUiButtonClick: (force) => audioCtrl.playUiButtonClick(force),
  setUiLang: (lang) => setUiLang(lang),
  toggleUiLang: () => toggleUiLang(),
  togglePlanetView: () => togglePlanetView(),
  importDroppedOrPickedMaps: (paths) => dropAndStartupCtrl.importDroppedOrPickedMaps(paths),
  handleDeepLinkAction,
  refreshEngineProbe: (silent) => engineCtrl.refreshEngineProbe(silent),
  refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
  refreshOnlinePublicData: () => onlineCtrl.refreshOnlinePublicData(),
  refreshUpdates: (silent) => updatesCtrl.refreshUpdates(silent),
  triggerRealDirectLaunch: () => engineCtrl.triggerRealDirectLaunch(),
  triggerRealReplayLaunch: (path) => engineCtrl.triggerRealReplayLaunch(path),
});

// =========================================================================
// View Contexts & Lifecycle Hook Registration
// =========================================================================

const chromeCtx: ChromeViewContext = {
  renderAll: () => renderAll(),
  setTopSection,
  setSubTab,
  toggleQuickMatch: () => roomActions.toggleQuickMatch(),
  openAccountModal: (tab) => commandModals.openAccountModal(tab),
  openUpdatesCenter: () => updatesCtrl.openUpdatesCenter(),
  getPendingUpdateSummary: () => updatesCtrl.getPendingUpdateSummary(),
  getEvaluatedAchievements: () => engineCtrl.getEvaluatedAchievements(),
  renderMenuMusicButton: () => audioCtrl.renderMenuMusicButton(),
  renderLaunchOverlay,
  isCreditsUiEnabled: () => audioCtrl.isCreditsUiEnabled(),
  openCreditsRoll: () => audioCtrl.openCreditsRoll(),
  refreshCreditsLocale: () => audioCtrl.creditsRollController.refreshLocale(),
  syncOrbitViewActionsVisibility: () => audioCtrl.syncOrbitViewActionsVisibility(),
  refreshEngineProbe: (silent) => engineCtrl.refreshEngineProbe(silent),
};

const chatCtx: ChatDrawersContext = {
  setTopSection,
  openOnlineAuthModal: (tab, prefill) => authModals.openOnlineAuthModal(tab, prefill),
  performSignIn: (req) => onlineCtrl.performSignIn(req),
  openPlayerCard: (name) => authModals.openPlayerCard(name),
  maybeStartLobbyVisit,
  maybeEndLobbyVisit,
};

function getPreflightBannerHandlers(): PreflightBannerHandlers {
  return {
    onAutoDetect: () => {
      const { veraBin, ra2Dir } = state.engine;
      const selection = programSelection();
      void detectInstall(veraBin, ra2Dir).then(async (det) => {
        if (!det || selection !== programSelection() || ra2Dir !== state.engine.ra2Dir) return;
        if (!await selectGameProgram(det.veraBin, () => ra2Dir === state.engine.ra2Dir)) {
          renderAll();
          return;
        }
        state.engine.ra2Dir = det.ra2Dir;
        applyManualInstallDetection(det);
        state.hdPreviewFailed.clear();
        void persistConfig();
        renderAll();
        if (det.veraBin || det.ra2Valid) {
          showToast(
            L('Auto-detect completed', '自动检测完成', 'Auto-Erkennung abgeschlossen', 'ตรวจหาอัตโนมัติเสร็จสมบูรณ์', 'Tự động dò tìm hoàn tất'),
            det.veraBin && det.ra2Valid ? 'success' : 'info'
          );
          void engineCtrl.refreshEngineProbe(true);
          void engineCtrl.refreshLocalCatalogs();
        } else {
          showToast(
            L(
              'Could not auto-detect paths — use Browse to pick them',
              '未自动找到安装路径，请手动浏览选择',
              'Pfade konnten nicht automatisch erkannt werden — bitte per „Durchsuchen“ wählen',
              'ไม่พบเส้นทางอัตโนมัติ — กรุณาคลิกเลือกไฟล์ด้วยตนเอง',
              'Không tự dò được đường dẫn — hãy nhấn Duyệt để chọn'
            ),
            'warning'
          );
        }
      });
    },
    onDownloadVera: () => {
      updatesCtrl.openUpdatesCenter();
      if (isTauriRuntime() && !state.updates.checking && !state.updates.result) {
        void updatesCtrl.refreshUpdates(true);
      }
    },
    onPickBin: () => {
      void pickVeraBinaryDialog().then(async (picked) => {
        if (!picked) return;
        if (!await selectGameProgram(picked)) {
          renderAll();
          return;
        }
        const { ra2Dir } = state.engine;
        await persistConfig();
        const det = await detectInstall(picked, ra2Dir).catch(() => null);
        if (state.engine.veraBin !== picked || state.engine.ra2Dir !== ra2Dir) return;
        applyManualInstallDetection(det);
        renderAll();
        void engineCtrl.refreshEngineProbe(true);
        void engineCtrl.refreshLocalCatalogs();
      });
    },
    onPickRa2: () => {
      void pickRa2FolderDialog().then(async (picked) => {
        if (!picked) return;
        state.engine.ra2Dir = picked;
        state.engine.ra2Valid = false;
        state.engine.retailArchives = [];
        state.hdPreviewFailed.clear();
        await persistConfig();
        const det = await detectInstall(state.engine.veraBin, state.engine.ra2Dir).catch(() => null);
        applyManualInstallDetection(det);
        renderAll();
        void engineCtrl.refreshEngineProbe(true);
        void engineCtrl.refreshLocalCatalogs();
      });
    },
    onOpenSettings: () => commandModals.openAccountModal('install'),
    onDismiss: () => {
      state.engine.preflightBannerDismissed = true;
      renderAll();
    },
  };
}

registerMapPreviewHooks({
  onRequestRenderAll: () => renderAll(),
  onQuickMatchCardsInspected: (returnedPaths) => handleQuickMatchCardsInspected(returnedPaths),
});

registerModalHostHooks({
  onCloseCreditsIfOpen: () => {
    if (audioCtrl.creditsRollController.isOpen()) audioCtrl.closeCreditsRoll();
  },
  onRequestRenderAll: () => renderAll(),
});

function renderChrome(): void {
  renderChromeWithCtx(chromeCtx);
}

function renderLiveActivityHud(): void {
  renderLiveActivityHudWithCtx(chromeCtx);
}

function setUiLang(lang: UiLang): void {
  setUiLangWithCtx(lang, chromeCtx);
}

function toggleUiLang(): void {
  toggleUiLangWithCtx(chromeCtx);
}

function toggleLangMenu(): void {
  toggleLangMenuWithCtx(chromeCtx);
}

function togglePlanetView(): void {
  togglePlanetViewWithCtx(chromeCtx);
}

function toggleChatDrawer(force?: boolean): void {
  toggleChatDrawerWithCtx(chatCtx, force);
}

function togglePlayersDrawer(force?: boolean): void {
  togglePlayersDrawerWithCtx(chatCtx, force);
}

function setChatChannel(ch: 'lobby' | 'room'): void {
  setChatChannelWithCtx(ch, chatCtx);
}

function appendLocalChatNotice(text: string): void {
  appendLocalChatNoticeWithCtx(text, chatCtx);
}

function renderChatDrawer(): void {
  renderChatDrawerWithCtx(chatCtx);
}

function renderSocialList(q: string): void {
  renderSocialListWithCtx(q, chatCtx);
}

function applyLiveTickDomPatches(flags: LiveTickDirtyFlags): void {
  const stage = document.getElementById('main-stage');
  let needsFullRender = false;
  let chromePatched = false;
  const patchChromeOnce = () => {
    if (!chromePatched) {
      chromePatched = true;
      patchChromeTelemetryDom(chromeCtx);
    }
  };

  if (flags.snapshotDirty) {
    patchChromeOnce();
    if (state.subTab === 'lobbies' || state.subTab === 'watch') {
      needsFullRender = true;
    } else if (state.subTab === 'leaderboard' && stage) {
      patchLeaderboardStatsDom(stage);
    }
  }

  if (flags.membersDirty) {
    patchChromeOnce();
    if (state.playersOpen) {
      renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '');
    }
  }

  if (flags.roomLiveDirty) {
    patchChromeOnce();
    if (state.subTab === 'room') {
      if (!stage || !patchRoomStudioLiveDom(stage)) {
        needsFullRender = true;
      }
    } else if (state.subTab === 'lobbies') {
      needsFullRender = true;
    }
  }

  if (flags.qmLiveDirty) {
    patchChromeOnce();
    if (state.subTab === 'quickmatch') {
      if (!patchQuickMatchLiveDom()) {
        needsFullRender = true;
      }
    }
  }

  if (flags.ladderRatingsDirty) {
    patchChromeOnce();
    if (state.chatOpen) {
      patchChatSenderBadgesDom();
    }
    if (!patchSocialListRatingsDom() && state.playersOpen) {
      renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '');
    }
    if (state.subTab === 'room') {
      if (!stage || !patchRoomStudioLiveDom(stage)) {
        needsFullRender = true;
      }
    } else if (state.subTab === 'quickmatch') {
      if (!patchQuickMatchLiveDom()) {
        needsFullRender = true;
      }
    } else if (
      state.subTab === 'lobbies' ||
      state.subTab === 'watch' ||
      state.subTab === 'leaderboard' ||
      state.subTab === 'profile' ||
      state.subTab === 'badges'
    ) {
      needsFullRender = true;
    }
  }

  if (needsFullRender) {
    renderAll();
    return;
  }

  if (flags.chatDirty) {
    renderChatHeaderIndicators();
    if (state.chatOpen) {
      renderChatDrawer();
    }
  }
  audioCtrl.syncDiscordPresence(false);
}

// =========================================================================
// Main Render Cycle & Bootstrap
// =========================================================================

let lastRenderedViewKey = '';

function renderAll(): void {
  preserveFocusedInputSelection(() => {
    cleanupActiveTeamDrag();
    closeCustomSelectMenuIfDetached();
    closeColorPickerMenuIfDetached();
    if (state.subTab !== 'maps') {
      cleanupMapLibraryObservers();
    }
    if (state.subTab !== 'quickmatch') {
      cleanupQuickMatchObservers();
    }
    if (state.subTab !== 'watch') {
      resetWatchLiveSpotlight();
    }
    renderChrome();
    const stage = document.getElementById('main-stage');
    const nextViewKey = `${state.topSection}:${state.subTab}:${
      state.subTab === 'maps'
        ? state.mapLibView
        : state.subTab === 'room'
          ? state.activeRoom.id
          : ''
    }`;
    const sameView = Boolean(stage && lastRenderedViewKey === nextViewKey);
    const savedScroll = stage && sameView ? snapshotScrollPositions(stage) : null;
    const openSelectSnap = stage && sameView ? captureOpenCustomSelect(stage) : null;
    const openColorSnap = stage && sameView ? captureOpenColorPicker(stage) : null;
    lastRenderedViewKey = nextViewKey;
    if (stage) {
      stage.dataset.view = state.subTab;
      setStageDelegation(stage, {});
      clearTeamDragOnContainer(stage);
      if (state.subTab === 'home') {
        renderHome(stage, getPreflightSnapshot(), getPreflightBannerHandlers(), {
          setTopSection,
          options: () => commandModals.openAccountModal(state.engine.ra2Valid && state.engine.veraBin ? 'game' : 'install'),
          commands: () => commandModals.openCommandPalette(),
        });
      } else if (state.subTab === 'lobbies') {
        renderOpenLobbies(stage, {
          renderAll,
          closeModal,
          refreshActiveModal,
          refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
          publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
          openActiveRoom,
          setTopSection,
          hostRoomWithMap,
          syncAchievementsNow: (opts) => engineCtrl.syncAchievementsNow(opts),
          openUpdatesCenter: () => updatesCtrl.openUpdatesCenter(),
          triggerResumeOnlineMatch: () => onlineCtrl.triggerResumeOnlineMatch(),
          setSubTab,
          toggleChatDrawer,
          openOnlineAuthModal: (tab, prefill) => authModals.openOnlineAuthModal(tab, prefill),
          performSignIn: (req) => onlineCtrl.performSignIn(req),
          applyLobbySnapshot: (snap) => onlineCtrl.applyLobbySnapshot(snap),
          refreshOnlinePublicData: () => onlineCtrl.refreshOnlinePublicData(),
          ensureOnlineMapCatalog: (force, silent) => onlineCtrl.ensureOnlineMapCatalog(force, silent),
          openCreateRoomModal: (opts) => mapModals.openCreateRoomModal(opts),
          triggerRealDirectLaunch: () => engineCtrl.triggerRealDirectLaunch(),
          triggerLobbyPrimary: (id) => roomActions.triggerLobbyPrimary(id),
          joinAsSpectator: (id) => roomActions.joinAsSpectator(id),
          openMapLightbox: (id, interactive) => mapModals.openMapLightbox(id, interactive),
          openLocalMapLightbox: (entry, path, preview) => mapModals.openLocalMapLightbox(entry, path, preview),
          openOnlineMapLightbox: (entry) => mapModals.openOnlineMapLightbox(entry),
          openPlayerCard: (name) => authModals.openPlayerCard(name),
        });
      } else if (state.subTab === 'room') {
        renderRoomStudio(stage, {
          renderAll,
          setTopSection,
          setSubTab,
          applyLobbyEvents: (ev) => onlineCtrl.applyLobbyEvents(ev),
          publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
          sendGuestChoice: (obs) => onlineCtrl.sendGuestChoice(obs),
          syncGuestMapAndReady: (rev, opts, retry) => onlineCtrl.syncGuestMapAndReady(rev, opts, retry),
          retryMapUpload: () => onlineCtrl.retryMapUpload(),
          toggleGuestReady: () => onlineCtrl.toggleGuestReady(),
          startOnlineRoomMatch: () => onlineCtrl.startOnlineRoomMatch(),
          triggerResumeOnlineMatch: () => onlineCtrl.triggerResumeOnlineMatch(),
          openLaunchMatchModal: (custom) => authModals.openLaunchMatchModal(custom),
          openMapLightbox: (id, interactive) => mapModals.openMapLightbox(id, interactive),
          openMapPickerModal: () => mapModals.openMapPickerModal(),
          openPlayerCard: (name) => authModals.openPlayerCard(name),
          leaveActiveRoom: () => roomActions.leaveActiveRoom(),
          applyRoomTeamTool: (tool) => engineCtrl.applyRoomTeamTool(tool),
          applyRoomSeatAction: (action) => engineCtrl.applyRoomSeatAction(action),
          promoteRoomQueue: () => roomActions.promoteRoomQueue(),
          toggleRoomJoinQueue: () => roomActions.toggleRoomJoinQueue(),
          giveSeatToSpectator: (specId) => roomActions.giveSeatToSpectator(specId),
          joinTeam: (idx) => roomActions.joinTeam(idx),
          moveMeToSpectators: () => roomActions.moveMeToSpectators(),
          moveSeatToSpectators: (seatId) => roomActions.moveSeatToSpectators(seatId),
          kickSeatFromRoom: (seatId, keepOut) => roomActions.kickSeatFromRoom(seatId, keepOut),
          addAiToTeam: (idx) => roomActions.addAiToTeam(idx),
          pickMyStart: (n) => roomActions.pickMyStart(n),
          removeSeat: (id) => roomActions.removeSeat(id),
        });
      } else if (state.subTab === 'quickmatch') {
        renderQuickMatch(stage, {
          renderAll,
          isQuickMatchQueued,
          toggleQuickMatch: () => roomActions.toggleQuickMatch(),
          openLaunchMatchModal: (custom) => authModals.openLaunchMatchModal(custom),
          openMapLightbox: (id, interactive) => mapModals.openMapLightbox(id, interactive),
          openLocalMapLightbox: (entry, path, preview) => mapModals.openLocalMapLightbox(entry, path, preview),
        });
      } else if (state.subTab === 'watch') {
        renderWatchLive(stage, {
          isCreditsUiEnabled: () => audioCtrl.isCreditsUiEnabled(),
          openCreditsRoll: () => audioCtrl.openCreditsRoll(),
          setTopSection,
          openWatchLaunchModal: (id) => authModals.openWatchLaunchModal(id),
          openOnlineAuthModal: (tab, prefill) => authModals.openOnlineAuthModal(tab, prefill),
          performSignIn: (req) => onlineCtrl.performSignIn(req),
          ensureOnlineMapCatalog: (force, silent) => onlineCtrl.ensureOnlineMapCatalog(force, silent),
          applyLobbySnapshot: (snap) => onlineCtrl.applyLobbySnapshot(snap),
          refreshOnlinePublicData: () => onlineCtrl.refreshOnlinePublicData(),
        });
      } else if (state.subTab === 'leaderboard') {
        renderLeaderboard(stage, {
          renderAll,
          loadLeaderboard: onlineCtrl.loadLeaderboard,
          setSubTab,
          openOnlineAuthModal: (tab, prefill) => authModals.openOnlineAuthModal(tab, prefill),
          openPlayerCard: (name) => authModals.openPlayerCard(name),
        });
      } else if (state.subTab === 'profile') {
        renderProfile(stage, {
          renderAll,
          renderChrome,
          setTopSection,
          setSubTab,
          ensureMyProfileLoaded: (force) => onlineCtrl.ensureMyProfileLoaded(force),
          getEvaluatedAchievements: () => engineCtrl.getEvaluatedAchievements(),
          openOnlineAuthModal: (tab, prefill) => authModals.openOnlineAuthModal(tab, prefill),
          performSignOut: () => onlineCtrl.performSignOut(),
          selectUserAvatar,
        });
      } else if (state.subTab === 'maps') {
        renderMapLibrary(stage, {
          renderAll,
          closeModal,
          refreshActiveModal,
          refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
          publishHostOptions: (upload) => onlineCtrl.publishHostOptions(upload),
          openActiveRoom,
          setTopSection,
          hostRoomWithMap,
          syncAchievementsNow: (opts) => engineCtrl.syncAchievementsNow(opts),
          ensureOnlineMapCatalog: (force, silent) => onlineCtrl.ensureOnlineMapCatalog(force, silent),
          getPreflightSnapshot,
          getPreflightBannerHandlers,
          importDroppedOrPickedMaps: (paths) => dropAndStartupCtrl.importDroppedOrPickedMaps(paths),
          openMapLightbox: (id, interactive) => mapModals.openMapLightbox(id, interactive),
          openLocalMapLightbox: (entry, path, preview) => mapModals.openLocalMapLightbox(entry, path, preview),
          openOnlineMapLightbox: (entry) => mapModals.openOnlineMapLightbox(entry),
          openRandomMapModal: (code, target) => mapModals.openRandomMapModal(code, target),
          toggleFavoriteMap,
          useMapInRoom: (id) => roomActions.useMapInRoom(id),
        });
      } else if (state.subTab === 'badges') {
        renderBadgesCollection(stage, {
          renderAll,
          setTopSection,
          setSubTab,
          ensureOnlineMapCatalog: (force, silent) => onlineCtrl.ensureOnlineMapCatalog(force, silent),
          getEvaluatedAchievements: () => engineCtrl.getEvaluatedAchievements(),
          openMasteredMapInLauncher: (key) => openMasteredMapInLauncher(key, setTopSection),
        });
      } else if (state.subTab === 'mods') {
        renderModsProbe(stage, {
          renderAll,
          setTopSection,
          openSetup: () => commandModals.openAccountModal('install'),
          selectMod: engineCtrl.selectMod,
          canChangeMod: engineCtrl.canChangeMod,
          openGameMenu: engineCtrl.triggerRealDirectLaunch,
          refreshEngineProbe: (silent) => engineCtrl.refreshEngineProbe(silent),
          refreshMods: engineCtrl.refreshMods,
        });
      } else if (state.subTab === 'replays') {
        renderReplays(stage, {
          renderAll,
          setTopSection,
          openModal,
          closeModal,
          refreshLocalCatalogs: () => engineCtrl.refreshLocalCatalogs(),
          toggleFavoriteReplay,
          triggerRealReplayLaunch: (path) => engineCtrl.triggerRealReplayLaunch(path),
        });
      } else if (state.subTab === 'campaign') {
        renderCampaignPreview(stage, {
          renderAll,
          getPreflightSnapshot,
          getPreflightBannerHandlers,
          triggerRealCampaignLaunch: (scenario, diff, title) =>
            engineCtrl.triggerRealCampaignLaunch(scenario, diff, title),
        });
      } else {
        renderSkirmishPreview(stage, {
          renderAll,
          getPreflightSnapshot,
          getPreflightBannerHandlers,
          addSkirmishAiToTeam: (teamIdx, maxSeats, diff) =>
            engineCtrl.addSkirmishAiToTeam(teamIdx, maxSeats, diff),
          applySkirmishSeatAction: (action, maxSeats, wp) =>
            engineCtrl.applySkirmishSeatAction(action, maxSeats, wp),
          applySkirmishTeamTool: (tool, maxSeats, maxTeams, spawns) =>
            engineCtrl.applySkirmishTeamTool(tool, maxSeats, maxTeams, spawns),
          openLocalMapLightbox: (entry, path, preview) => mapModals.openLocalMapLightbox(entry, path, preview),
          openRandomMapModal: (code, target) => mapModals.openRandomMapModal(code, target),
          openSkirmishMapPickerModal: () => mapModals.openSkirmishMapPickerModal(),
          triggerRealSkirmishLaunch: () => engineCtrl.triggerRealSkirmishLaunch(),
        });
      }
      bindModPicker(stage, engineCtrl.selectMod, () => setTopSection('library', 'mods'), engineCtrl.canChangeMod());
      if (savedScroll) {
        restoreScrollPositions(stage, savedScroll);
      } else {
        stage.scrollTop = 0;
        stage.scrollLeft = 0;
      }
      restoreOrCloseCustomSelect(stage, openSelectSnap);
      restoreOrCloseColorPicker(stage, openColorSnap);
    }

    renderChatDrawer();
    renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '');
    dropAndStartupCtrl.syncOverlayOnRender();
    audioCtrl.syncDiscordPresence(false);
  });
}

let keydownListenerWired = false;
const wiredStaticStages = new WeakSet<Element>();
let telemetryPollTimer: ReturnType<typeof setInterval> | null = null;

function stopTelemetryPoll(): void {
  if (telemetryPollTimer !== null) {
    clearInterval(telemetryPollTimer);
    telemetryPollTimer = null;
  }
}

function wireStaticListeners(): void {
  installCustomSelects();
  const stageRoot = document.getElementById('main-stage');
  if (!stageRoot || !wiredStaticStages.has(stageRoot)) {
    if (stageRoot) wiredStaticStages.add(stageRoot);
  document.getElementById('brand-home-btn')?.addEventListener('click', () => setTopSection('home'));
  document.getElementById('menu-music-btn')?.addEventListener('click', () => audioCtrl.toggleMenuMusicMute());
  document.getElementById('audio-cues-btn')?.addEventListener('click', () => audioCtrl.toggleAudioCuesMute());
  document.getElementById('lang-toggle-btn')?.addEventListener('click', (e) => {
    e.stopPropagation();
    toggleLangMenu();
  });
  document.getElementById('top-auth-btn')?.addEventListener('click', () => authModals.openOnlineAuthModal());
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

  wireSocialDock();

  document.getElementById('bottom-chat-form')?.addEventListener('submit', (e) => {
    e.preventDefault();
    const inp = document.getElementById('bottom-chat-input') as HTMLInputElement;
    const text = inp.value.trim();
    if (!text) return;
    inp.value = '';
    const cmd = parseChatCommand(text, state.lastPagerName || state.online.lastPageSender);

    if (cmd.kind === 'balance') {
      roomActions.balanceTeamsByOs();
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
        authModals.openOnlineAuthModal('signin');
        return;
      }
      if (cmd.kind === 'locate') {
        state.pendingLocateName = cmd.name;
        toggleChatDrawer(true);
        void sendLobbyCommand('locate', { name: cmd.name })
          .then((ev) => onlineCtrl.applyLobbyEvents(ev))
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
              `Spieler „${cmd.name}“ befindet sich nicht in deinem Raum oder der besuchten Lobby.`,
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
            'Du befindest dich derzeit in keinem Spielraum.',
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
        .then((ev) => onlineCtrl.applyLobbyEvents(ev))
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
              `${found.name} ist online (${found.status}).`,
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
  }

  if (!keydownListenerWired) {
    keydownListenerWired = true;
    window.addEventListener('keydown', (e) => {
      const tag = document.activeElement?.tagName;
      const inInput = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
      if (e.key === 'Escape' && document.activeElement instanceof HTMLInputElement &&
          document.activeElement.type === 'search' && document.activeElement.value) {
        e.preventDefault();
        document.activeElement.value = '';
        document.activeElement.dispatchEvent(new Event('input', { bubbles: true }));
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        if (!document.getElementById('modal-root')?.classList.contains('hidden')) return;
        commandModals.openCommandPalette();
        return;
      }
      if (e.key === 'Escape') {
        dropAndStartupCtrl.hideFileDropOverlay();
        closeLangMenu();
        audioCtrl.closeCreditsRoll();
        // The settings close action guards pending edits even when focus has
        // moved outside the options panel, for example to a tab in its header.
        const settingsClose = document.querySelector<HTMLButtonElement>('#modal-root #acc-close');
        if (settingsClose) {
          settingsClose.click();
          return;
        }
        if (!document.getElementById('modal-root')?.classList.contains('hidden')) {
          closeModal();
          return;
        }
        if (state.chatOpen) {
          if (document.activeElement?.id === 'bottom-chat-input') document.getElementById('chat-toggle-btn')?.focus();
          toggleChatDrawer(false);
        } else if (state.playersOpen) {
          togglePlayersDrawer(false);
        }
        return;
      }
      if (document.activeElement?.closest('#social-bar, .chat-drawer-panel')) return;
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
          roomActions.triggerLobbyPrimary(list[idx].id);
        }
      }
    });
    document.addEventListener('visibilitychange', () => {
      earthCtrl?.setPaused('doc-hidden', document.hidden);
      audioCtrl.menuMusicController.setPaused('doc-hidden', document.hidden);
      audioCtrl.syncCreditsRollExternalPause();
      if (document.hidden) {
        audioCtrl.setLauncherWindowFocused(false);
        dropAndStartupCtrl.hideFileDropOverlay();
      } else if (typeof document.hasFocus === 'function') {
        audioCtrl.setLauncherWindowFocused(document.hasFocus());
      }
    });
    window.addEventListener('blur', () => {
      audioCtrl.setLauncherWindowFocused(false);
      dropAndStartupCtrl.hideFileDropOverlay();
      earthCtrl?.setPaused('window-blur', true);
    });
    window.addEventListener('focus', () => {
      audioCtrl.setLauncherWindowFocused(true);
      if (state.subTab === 'mods' && !state.engine.importingMod) void engineCtrl.refreshMods();
      checkForInterruptedGame();
      earthCtrl?.setPaused('window-blur', false);
    });
    dropAndStartupCtrl.wireWindowDragDropListeners();
    audioCtrl.wireGlobalAudioUnlockAndClickListeners();
  }
}

function startLauncher(): void {
  window.setTimeout(() => void dropAndStartupCtrl.revealApp(), APP_REVEAL_FAILSAFE_MS);
  boot().catch((err: unknown) => {
    console.error('[boot]', err);
    void dropAndStartupCtrl.revealApp();
  });
}

async function boot(): Promise<void> {
  performance.mark?.('vera:boot');
  if (dropAndStartupCtrl.getAppRevealState() === 'booting') {
    audioCtrl.menuMusicController.setPaused('booting', true);
  }
  audioCtrl.refreshLauncherWindowFocused();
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
  syncLauncherViewport();
  window.addEventListener('resize', syncLauncherViewport);
  document.addEventListener('fullscreenchange', syncLauncherViewport);
  applyUiScale(state.engine.uiScale);
  renderAll();
  if (state.engine.audioCuesEnabled && state.engine.uiClickSoundsEnabled) {
    audioCtrl.uiClickSound.preload();
  }
  earthCtrl = initSpinningEarth(state.engine.backdropMode) ?? null;
  earthCtrl?.setPaused('doc-hidden', document.hidden);
  syncEarthBackdropState();

  if (!isTauriRuntime()) {
    audioCtrl.syncMenuMusicState();
    if (urlView === 'credits') {
      audioCtrl.openCreditsRoll();
    }
    void dropAndStartupCtrl.revealWhenReady();
    return;
  }

  await onEngineStarted((runningState) => {
    state.engine.running = runningState;
    state.engine.handoffPhase = 'starting';
    if (audioCtrl.creditsRollController.isOpen()) {
      audioCtrl.closeCreditsRoll();
    }
    syncEarthBackdropState();
    audioCtrl.syncMenuMusicState();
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
    engineCtrl.handleEngineExit(exitEvent);
    if (exitEvent.mode === 'online' && !exitEvent.watch && !state.online.resumableMatch) {
      void onlineCtrl.refreshRejoinOffer().then(() => renderAll());
    }
    document.querySelector('[data-game-options]')?.dispatchEvent(new Event('engine-exit'));
  });
  if (typeof onNativeDragDropEvent === 'function') {
    await onNativeDragDropEvent((ev) => {
      dropAndStartupCtrl.handleNativeDragDropEvent(ev);
    });
  } else {
    await onNativeFileDrop((paths) => {
      void dropAndStartupCtrl.handleNativeFileDrop(paths);
    });
  }
  await onInstallerDownloadProgress((progress) => {
    state.updates.downloadProgress = progress;
    updateLiveDownloadProgressDom(progress, state.lang);
  });
  await onDeepLink((action) => {
    void handleDeepLinkAction(action);
  });
  await onLobbyStatus((status) => onlineCtrl.applyLobbyStatus(status));
  await onLobbyEvents((payload) => onlineCtrl.applyLobbyEvents(payload));
  await onLobbySnapshot((snap) => onlineCtrl.applyLobbySnapshot(snap));
  await onLobbyUpgradeRequired((ev) => {
    state.online.upgradeRequiredMessage = ev.message;
    state.engine.skippedEngineVersion = null;
    showToast(ev.message, 'warning');
    renderAll();
    void updatesCtrl.refreshUpdates(false);
  });
  await onLobbyMaintenance((ev) => {
    state.online.maintenanceMessage = ev.message;
    showToast(ev.message, 'warning');
    renderAll();
  });

  const [cfg, runningNow] = await Promise.all([
    loadConfig().catch(() => null),
    getEngineStatus().catch(() => null),
  ]);
  state.engine.running = runningNow;
  if (runningNow) {
    state.engine.handoffPhase = 'dismissed';
  }

  if (cfg) {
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
      audioCtrl.uiClickSound.preload();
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
    syncEarthBackdropState();
    audioCtrl.syncMenuMusicState();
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
  } else {
    state.savedUiLang = null;
    if (!parsedUrlLang) {
      state.lang = detectSystemUiLang();
      document.documentElement.lang = state.lang;
    }
    syncEarthBackdropState();
    audioCtrl.syncMenuMusicState();
  }

  if (!urlView && isTauriRuntime() && !state.lastPage && !state.engine.running && !state.online.connected) {
    state.topSection = 'home';
    state.subTab = 'home';
  }
  if (urlView === 'credits') {
    audioCtrl.openCreditsRoll();
  } else if (audioCtrl.creditsRollController.isOpen()) {
    audioCtrl.creditsRollController.refreshLocale();
    audioCtrl.creditsRollController.syncMusicDisplay();
  }

  const { ra2Dir } = state.engine;
  const selection = programSelection();
  const savedBin = cfg ? cfg.veraBin : state.engine.veraBin;
  const detecting = detectInstall(savedBin, ra2Dir).catch(() => null);
  let installKnown = false;
  window.setTimeout(() => {
    if (installKnown) return;
    renderAll();
    void dropAndStartupCtrl.revealWhenReady();
  }, APP_REVEAL_INSTALL_WAIT_MS);
  const det = await detecting;
  // The player can change the retail folder while the program is being
  // verified. Only a newer program selection supersedes the version check.
  if (selection === programSelection()) {
    const candidate = det ? det.veraBin : savedBin;
    const result = await selectGameProgram(candidate);
    if (det && result !== undefined && ra2Dir === state.engine.ra2Dir) {
      state.engine.ra2Dir = det.ra2Dir;
      applyManualInstallDetection(det);
    }
  }
  installKnown = true;
  engineCtrl.syncAchievementsNow({ notify: false });
  renderAll();
  void dropAndStartupCtrl.revealWhenReady();

  if (isLiveOnline()) {
    state.qm.pool = null;
    const existingLobbyStatus = await fetchLobbyStatus(state.online.lobbyUrl).catch(() => null);
    if (existingLobbyStatus) onlineCtrl.applyLobbyStatus(existingLobbyStatus);
    if (await onlineCtrl.refreshRejoinOffer()) {
      if (!urlView) setTopSection('multiplayer', 'lobbies');
      renderAll();
    }
  }

  await Promise.all([
    state.engine.veraBin ? engineCtrl.refreshEngineProbe(true) : Promise.resolve(),
    engineCtrl.refreshLocalCatalogs(),
    isLiveOnline() ? onlineCtrl.refreshOnlinePublicData() : Promise.resolve(),
  ]);

  if (state.engine.discordRpcEnabled) {
    void configureDiscordRpc(true, state.engine.discordAppId)
      .then((st) => {
        if (st) state.discord.status = st;
        audioCtrl.syncDiscordPresence(true);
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
    void updatesCtrl.refreshUpdates(true);
  }

  const coldLinks = await takePendingDeepLinks().catch(() => []);
  if (coldLinks.length > 0) {
    void handleDeepLinkAction(coldLinks[coldLinks.length - 1]);
  }

  stopTelemetryPoll();
  if (isLiveOnline()) {
    telemetryPollTimer = setInterval(() => {
      if (!state.online.connected) {
        if (state.subTab === 'lobbies') checkForInterruptedGame();
        void fetchLobbyStats(state.online.lobbyUrl)
          .then((st) => {
            if (st) {
              state.online.stats = st;
              patchChromeTelemetryDom(chromeCtx);
              const stage = document.getElementById('main-stage');
              if (stage && state.subTab === 'lobbies') {
                patchOpenLobbiesTelemetryDom(stage);
              }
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
  revealApp: dropAndStartupCtrl.revealApp,
  revealWhenReady: dropAndStartupCtrl.revealWhenReady,
  appRevealState: dropAndStartupCtrl.getAppRevealState,
  setAppRevealState: dropAndStartupCtrl.setAppRevealState,
  stopTelemetryPoll,
  renderAll,
  setTopSection,
  setSubTab,
  setUiLang,
  toggleUiLang,
  toggleLangMenu,
  closeLangMenu,
  openAccountModal: commandModals.openAccountModal,
  openCommandPalette: commandModals.openCommandPalette,
  openUpdatesCenter: updatesCtrl.openUpdatesCenter,
  refreshUpdates: updatesCtrl.refreshUpdates,
  handleDeepLinkAction,
  syncDiscordPresence: audioCtrl.syncDiscordPresence,
  applyLobbyStatus: onlineCtrl.applyLobbyStatus,
  applyLobbyEvents: onlineCtrl.applyLobbyEvents,
  applyLobbySnapshot: onlineCtrl.applyLobbySnapshot,
  handleQuickMatchPairing: onlineCtrl.handleQuickMatchPairing,
  handleGameStartedEvent: onlineCtrl.handleGameStartedEvent,
  audioCueManager: audioCtrl.audioCueManager,
  uiClickSound: audioCtrl.uiClickSound,
  toggleAudioCuesMute: audioCtrl.toggleAudioCuesMute,
  menuMusicController: audioCtrl.menuMusicController,
  syncMenuMusicState: audioCtrl.syncMenuMusicState,
  toggleMenuMusicMute: audioCtrl.toggleMenuMusicMute,
  selectMenuMusicTrack: audioCtrl.selectMenuMusicTrack,
  skipMenuMusicTrack: audioCtrl.skipMenuMusicTrack,
  setMenuMusicExtraTracks: audioCtrl.setMenuMusicExtraTracks,
  handleNativeFileDrop: dropAndStartupCtrl.handleNativeFileDrop,
  handleNativeDragDropEvent: dropAndStartupCtrl.handleNativeDragDropEvent,
  showFileDropOverlay: dropAndStartupCtrl.showFileDropOverlay,
  hideFileDropOverlay: dropAndStartupCtrl.hideFileDropOverlay,
  recordRecentMap,
  hostRoomWithMap,
  openMapLightbox: mapModals.openMapLightbox,
  openLocalMapLightbox: mapModals.openLocalMapLightbox,
  openOnlineMapLightbox: mapModals.openOnlineMapLightbox,
  openActiveRoom,
  buildHostOptionsPayload: onlineCtrl.buildHostOptionsPayload,
  hydrateActiveRoomFromHostOptions: onlineCtrl.hydrateActiveRoomFromHostOptions,
  handleEngineExit: engineCtrl.handleEngineExit,
  refreshLocalCatalogs: engineCtrl.refreshLocalCatalogs,
  ensureHdPreview,
  setHtmlPreservingImages,
  resetPreviewStabilityState,
  openSkirmishMapPickerModal: mapModals.openSkirmishMapPickerModal,
  openMapPickerModal: mapModals.openMapPickerModal,
  openRandomMapModal: mapModals.openRandomMapModal,
  openCreateRoomModal: mapModals.openCreateRoomModal,
  persistConfig,
  closeModal,
  openOnlineAuthModal: authModals.openOnlineAuthModal,
  openPlayerCard: authModals.openPlayerCard,
  ensureMyProfileLoaded: onlineCtrl.ensureMyProfileLoaded,
  performSignIn: onlineCtrl.performSignIn,
  performSignOut: onlineCtrl.performSignOut,
  joinAsSpectator: roomActions.joinAsSpectator,
  leaveActiveRoom: roomActions.leaveActiveRoom,
  refreshRejoinOffer: onlineCtrl.refreshRejoinOffer,
  triggerResumeOnlineMatch: onlineCtrl.triggerResumeOnlineMatch,
  ensureHostMapProbed: onlineCtrl.ensureHostMapProbed,
  toggleRoomJoinQueue: roomActions.toggleRoomJoinQueue,
  toggleQuickMatch: roomActions.toggleQuickMatch,
  togglePlanetView,
  creditsRollController: audioCtrl.creditsRollController,
  openCreditsRoll: audioCtrl.openCreditsRoll,
  closeCreditsRoll: audioCtrl.closeCreditsRoll,
  setCreditsUiEnabled: audioCtrl.setCreditsUiEnabled,
  stopQuickMatchSearchTimer,
  cleanupQuickMatchObservers,
  renderLiveActivityHud,
  patchQuickMatchLiveDom,
  patchRoomStudioLiveDom,
  patchOpenLobbiesTelemetryDom,
  patchChromeTelemetryDom: () => patchChromeTelemetryDom(chromeCtx),
  patchSocialListRatingsDom,
  patchChatMessageTranslationDom: (msg: ChatMessage) => patchChatMessageTranslationDom(msg, chatCtx),
  toggleChatDrawer,
  togglePlayersDrawer,
  applyResolvedQuickMatchSetup: onlineCtrl.applyResolvedQuickMatchSetup,
  resolveRoomRandomPicksBeforeStart: onlineCtrl.resolveRoomRandomPicksBeforeStart,
  syncGuestMapAndReady: onlineCtrl.syncGuestMapAndReady,
  toggleGuestReady: onlineCtrl.toggleGuestReady,
  startOnlineRoomMatch: onlineCtrl.startOnlineRoomMatch,
  publishHostOptions: onlineCtrl.publishHostOptions,
  syncAchievementsNow: engineCtrl.syncAchievementsNow,
  triggerRealSkirmishLaunch: engineCtrl.triggerRealSkirmishLaunch,
};

if (
  typeof window !== 'undefined' &&
  !(window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__
) {
  startLauncher();
}
