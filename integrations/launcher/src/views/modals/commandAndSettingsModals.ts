import {
  configureDiscordRpc,
  getDiscordRpcStatus,
  detectInstall,
  exportDiagnosticsZip,
  isTauriRuntime,
  openExternalUrl,
  openInFileManager,
  pickCustomMapsFolderDialog,
  pickMapFilesMultiDialog,
  pickRa2FolderDialog,
  pickReplayFileDialog,
  pickSaveDiagZipDialog,
  pickVeraBinaryDialog,
  type DeepLinkAction,
  type DiscordPresencePayload,
} from "../../backend/tauriBridge";
import type { BackdropMode } from "../../earth/spinningEarth";
import { clampAudioVolume, type AudioCueKind } from "../../features/audioCues";
import { findDeepLinkInText, formatPresencePreview } from "../../features/invites";
import { clampMenuMusicVolume, getMenuMusicPlaylist, type MenuMusicController } from "../../features/menuMusic";
import { openTextPromptModal } from "../../features/modals";
import { openSettingsModal, type SettingsTab } from "../../features/settingsModal";
import { playText } from '../../features/playText';
import { UI_LANG_OPTIONS, type UiLang } from "../../i18n/translations";
import { applyManualInstallDetection, programSelection, selectGameProgram } from "../../state/gameProgram";
import { persistConfig } from "../../state/persistence";
import { L, esc, hasActiveRoom, isLiveOnline, state, tr } from "../../state/store";
import { applyUiScale, joinSubdirPath, shortVersionLabel, showToast } from "../../ui/dom";
import {
  getDisplayLobbies,
  localizeRoomTitle,
  resetLiveUserLadderStats,
  resetOnlineLadderAndProfileState,
  setSkirmishMapPath,
} from "../../ui/rosterAndLobbyFormat";
import type { PendingUpdateSummary } from "../chrome";
import type { OnlineAuthTab } from "./authAndPlayerModals";
import { closeModal, openModal } from "./modalHost";
import { gameText } from "../../features/gameOptionsText";

export interface CommandAndSettingsModalsDeps {
  refreshGameRules: () => Promise<boolean>;
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  openActiveRoom: () => void;
  openUpdatesCenter: () => void;
  openOnlineAuthModal: (initialTab?: OnlineAuthTab) => void;
  openCreateRoomModal: () => void;
  openRandomMapModal: (initialShareCode?: string, target?: "skirmish" | "room") => void;
  openCreditsRoll: () => void;
  isCreditsUiEnabled: () => boolean;
  getPendingUpdateSummary: () => PendingUpdateSummary;
  getCurrentDiscordPresence: () => DiscordPresencePayload;
  syncDiscordPresence: (force?: boolean) => void;
  syncEarthBackdropState: () => void;
  syncMenuMusicState: (fromUserGesture?: boolean) => void;
  menuMusicController: MenuMusicController;
  selectMenuMusicTrack: (index: number) => void;
  skipMenuMusicTrack: () => void;
  setMenuMusicExtraTracks: (enabled: boolean) => void;
  toggleMenuMusicMute: () => void;
  toggleAudioCuesMute: () => void;
  triggerLobbyCue: (kind: AudioCueKind, title?: string, body?: string, force?: boolean) => void;
  playUiButtonClick: (force?: boolean) => void;
  setUiLang: (lang: UiLang) => void;
  toggleUiLang: () => void;
  togglePlanetView: () => void;
  importDroppedOrPickedMaps: (paths: string[]) => Promise<void>;
  handleDeepLinkAction: (action: DeepLinkAction, replayed?: boolean) => Promise<void>;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshLocalCatalogs: () => Promise<void>;
  refreshOnlinePublicData: () => Promise<void>;
  refreshUpdates: (silent?: boolean) => Promise<unknown>;
  triggerRealDirectLaunch: () => Promise<void>;
  triggerRealReplayLaunch: (replayPath: string) => Promise<void>;
}

export function createCommandAndSettingsModals(deps: CommandAndSettingsModalsDeps) {
  const {
    renderAll,
    setTopSection,
    openActiveRoom,
    openUpdatesCenter,
    openOnlineAuthModal,
    openCreateRoomModal,
    openRandomMapModal,
    openCreditsRoll,
    isCreditsUiEnabled,
    getPendingUpdateSummary,
    getCurrentDiscordPresence,
    syncDiscordPresence,
    syncEarthBackdropState,
    syncMenuMusicState,
    menuMusicController,
    selectMenuMusicTrack,
    skipMenuMusicTrack,
    setMenuMusicExtraTracks,
    toggleMenuMusicMute,
    toggleAudioCuesMute,
    triggerLobbyCue,
    playUiButtonClick,
    setUiLang,
    toggleUiLang,
    togglePlanetView,
    importDroppedOrPickedMaps,
    handleDeepLinkAction,
    refreshEngineProbe,
    refreshLocalCatalogs,
    refreshOnlinePublicData,
    refreshUpdates,
    triggerRealDirectLaunch,
    triggerRealReplayLaunch,
  } = deps;

  function openAccountModal(initialTab: SettingsTab = 'install'): void {
    async function validateSelection() {
      const { veraBin, ra2Dir } = state.engine;
      if (!isTauriRuntime()) return;
      const det = await detectInstall(veraBin, ra2Dir).catch(() => null);
      if (veraBin !== state.engine.veraBin || ra2Dir !== state.engine.ra2Dir) return;
      applyManualInstallDetection(det);
      renderAll();
    }

    openSettingsModal(
      {
        get lang() {
          return state.lang;
        },
        get online() {
          return { lobbyUrl: state.online.lobbyUrl };
        },
        engine: state.engine,
        activeMod: state.user.activeMod,
        get modsDir() {
          return state.localMods?.modsDir;
        },
        openMode: (id) => {
          closeModal();
          if (id === 'skirmish') state.skirmish.moreOptionsOpen = false;
          if (id === 'multiplayer' && hasActiveRoom()) return openActiveRoom();
          setTopSection(id);
        },
        refreshGameRules: deps.refreshGameRules,
        get updateSummary() {
          return getPendingUpdateSummary().summaryText;
        },
        get hasPendingUpdate() {
          return getPendingUpdateSummary().hasAny;
        },
        async refreshDiscordStatus() {
          const previous = state.discord.status;
          const status = await getDiscordRpcStatus().catch(() => null);
          if (status && state.discord.status === previous) state.discord.status = status;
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
            state.online.rejoinOffer = null;
            state.online.catalog = null;
            state.online.catalogLastFailedMs = 0;
            resetOnlineLadderAndProfileState();
            if (isLiveOnline()) resetLiveUserLadderStats();
            state.onlinePreviewFailed.clear();
            state.onlineMapVisibleLimit = 60;
          }
        },
        onValidateInstall: validateSelection,
        onPickBin: async () => {
          const picked = await pickVeraBinaryDialog();
          if (!picked) return;
          if (!await selectGameProgram(picked)) {
            renderAll();
            return;
          }
          await persistConfig();
          await validateSelection();
          void refreshEngineProbe(true);
          void refreshLocalCatalogs();
        },
        onPickRa2: async () => {
          const picked = await pickRa2FolderDialog();
          if (!picked) return;
          state.engine.ra2Dir = picked;
          state.engine.ra2Valid = false;
          state.engine.retailArchives = [];
          state.hdPreviewFailed.clear();
          await persistConfig();
          await validateSelection();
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
          const { veraBin, ra2Dir } = state.engine;
          const selection = programSelection();
          const det = await detectInstall(veraBin, ra2Dir);
          if (selection !== programSelection() || ra2Dir !== state.engine.ra2Dir) return;
          if (det) {
            if (!await selectGameProgram(det.veraBin, () => ra2Dir === state.engine.ra2Dir)) {
              renderAll();
              return;
            }
            state.engine.ra2Dir = det.ra2Dir;
            applyManualInstallDetection(det);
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
        onToggleLauncherCounts: (enabled: boolean) => {
          state.engine.shareLauncherCounts = enabled;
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
        onOpenCredits: isCreditsUiEnabled()
          ? () => {
              openCreditsRoll();
            }
          : undefined,
        onAfterSave: () => {
          if (!state.engine.ra2Dir) {
            state.engine.ra2Valid = false;
            state.engine.retailArchives = [];
            renderAll();
          } else {
            void validateSelection();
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
      ...[
        ['home', 'home', playText('home')],
        ['campaign', 'campaign', tr().nav.campaign],
        ['skirmish', 'skirmish', tr().nav.skirmish],
        ['library', 'maps', tr().subNav.maps],
        ['multiplayer', 'leaderboard', tr().subNav.leaderboard],
        ['replays', 'replays', tr().nav.replays],
      ].map(([section, page, label]) => ({
        label, hint: playText('shortcuts'),
        fn: () => { closeModal(); setTopSection(section, page); },
      })),
      {
        label: L('Sign In / VERA 20000 Online Account', '登录 / 管理 VERA 20000 Online 账号', 'Anmelden / Konto für VERA 20000 Online', 'เข้าสู่ระบบ / บัญชี VERA 20000 Online', 'Đăng nhập / Tài khoản VERA 20000 Online'),
        hint: tr().nav.multiplayer,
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
        label: playText('mods'),
        hint: tr().nav.library,
        fn: () => { closeModal(); setTopSection('library', 'mods'); },
      },
      {
        label: playText('setup'),
        hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
        fn: () => { closeModal(); openAccountModal('install'); },
      },
      {
        label: gameText(state.lang, 'Game Options'),
        hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
        fn: () => { closeModal(); openAccountModal('game'); },
      },
      {
        label: playText('advanced') + ' · ' + L('Engine & Graphics', '引擎与画质', 'Engine & Grafik', 'เอนจินและกราฟิก', 'Engine & Đồ họa'),
        hint: L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt'),
        fn: () => { closeModal(); openAccountModal('engine'); },
      },
      {
        label: playText('launcher'),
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
            maxLength: 2048,
            openModal,
            closeModal,
            onSubmit: (val) => {
              const parsed = findDeepLinkInText(val);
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
      ...(isCreditsUiEnabled()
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
          'Cycle Display Language',
          '循环切换界面语言',
          'Anzeigesprache durchschalten',
          'สลับภาษาที่แสดง',
          'Chuyển đổi ngôn ngữ hiển thị'
        ),
        hint: 'i18n',
        fn: () => { closeModal(); toggleUiLang(); },
      },
      ...UI_LANG_OPTIONS.map((opt) => ({
        label:
          opt.nativeLabel === opt.englishName
            ? `Language: ${opt.nativeLabel} (${opt.shortLabel})`
            : `Language: ${opt.nativeLabel} (${opt.shortLabel} / ${opt.englishName})`,
        hint: state.lang === opt.code ? `✓ ${opt.shortLabel}` : opt.shortLabel,
        fn: () => { closeModal(); setUiLang(opt.code); },
      })),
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
      const dynamicLink = findDeepLinkInText(trimmed);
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

  return {
    openAccountModal,
    openCommandPalette,
  };
}
