import {
  isTauriRuntime,
  requestWindowAttention,
  setDiscordPresence,
  type DiscordPresencePayload,
} from '../backend/tauriBridge';
import {
  LobbyAudioCueManager,
  clampAudioVolume,
  type AudioCueConfig,
  type AudioCueKind,
} from '../features/audioCues';
import { CREDITS_UI_ENABLED, createCreditsRollController } from '../features/creditsRoll';
import { computeDiscordPresence } from '../features/invites';
import {
  DEFAULT_MENU_MUSIC_VOLUME,
  MenuMusicController,
  clampMenuMusicVolume,
  getMenuMusicPlaylist,
} from '../features/menuMusic';
import {
  syncMenuMusicTrackCreditEl,
  syncMenuMusicTrackPillsEl,
} from '../features/settingsModal';
import {
  UiClickSoundPlayer,
  findUiClickTarget,
  type UiClickSoundConfig,
} from '../features/uiClickSound';
import { MAPS } from '../state/catalog';
import { persistConfig } from '../state/persistence';
import { L, hasActiveRoom, mapText, state } from '../state/store';
import { showToast } from '../ui/dom';
import { closeLangMenu } from '../views/chrome';
import { closeModal } from '../views/modals/modalHost';
import { resetWatchLiveSpotlight } from '../views/watchLive';

export interface AudioAndPresenceDeps {
  renderChrome: () => void;
  toggleChatDrawer: (force?: boolean) => void;
  togglePlayersDrawer: (force?: boolean) => void;
}

export function createAudioAndPresenceController(deps: AudioAndPresenceDeps) {
  const { renderChrome, toggleChatDrawer, togglePlayersDrawer } = deps;

  function readDocumentFocused(): boolean {
    if (typeof document === 'undefined') return true;
    if (document.hidden) return false;
    return typeof document.hasFocus === 'function' ? document.hasFocus() : true;
  }

  let launcherWindowFocused = readDocumentFocused();

  function setLauncherWindowFocused(focused: boolean): void {
    launcherWindowFocused = focused;
  }

  function refreshLauncherWindowFocused(): void {
    launcherWindowFocused = readDocumentFocused();
  }

  function isLauncherUnfocused(): boolean {
    return Boolean((typeof document !== 'undefined' && document.hidden) || !launcherWindowFocused);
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

  function isCreditsUiEnabled(): boolean {
    return creditsUiEnabled;
  }

  function setCreditsUiEnabled(enabled: boolean): void {
    creditsUiEnabled = enabled;
    if (!enabled) {
      resetWatchLiveSpotlight();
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

  function wireGlobalAudioUnlockAndClickListeners(): void {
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

  return {
    audioCueManager,
    menuMusicController,
    creditsRollController,
    uiClickSound,
    isCreditsUiEnabled,
    setCreditsUiEnabled,
    setLauncherWindowFocused,
    refreshLauncherWindowFocused,
    syncOrbitViewActionsVisibility,
    syncCreditsRollExternalPause,
    openCreditsRoll,
    closeCreditsRoll,
    renderMenuMusicButton,
    syncMenuMusicState,
    setMenuMusicExtraTracks,
    toggleMenuMusicMute,
    selectMenuMusicTrack,
    skipMenuMusicTrack,
    playUiButtonClick,
    triggerLobbyCue,
    toggleAudioCuesMute,
    getCurrentDiscordPresence,
    syncDiscordPresence,
    wireGlobalAudioUnlockAndClickListeners,
  };
}
