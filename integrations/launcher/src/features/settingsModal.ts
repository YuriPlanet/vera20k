import type { BackdropMode } from '../earth/spinningEarth';
import type { AudioCueEvents, DiscordRpcStatus, EngineSettings, RetailArchiveStatus } from '../backend/tauriBridge';
import { UI_LANG_OPTIONS, pickLang, type UiLang } from '../i18n/translations';
import { renderFlagSvg, uiLangFlagCode } from './flags';
import {
  AUDIO_CUE_ORDER,
  clampAudioVolume,
  getAudioCueLabel,
  requestBrowserNotificationPermission,
  type AudioCueKind,
} from './audioCues';
import { OFFICIAL_DISCORD_INVITE_URL } from './invites';
import { COMMANDER_AVATARS, avatarLabel, resolveAvatar } from './avatars';
import {
  DEFAULT_MENU_MUSIC_VOLUME,
  clampMenuMusicVolume,
  getMenuMusicPlaylist,
  type MenuMusicTrack,
} from './menuMusic';

export type SettingsTab = 'install' | 'engine' | 'launcher';

export interface SettingsModalContext {
  lang: UiLang;
  avatarId: string;
  avatarUrl: string;
  onSelectAvatar: (avatarId: string) => void;
  user: {
    name: string;
    isGuest: boolean;
    rank: number;
    os: number;
  };
  online: {
    connected: boolean;
    nickname: string | null;
    lobbyUrl: string;
    onlineSubline: string;
    accountBtnLabel: string;
  };
  engine: {
    veraBin: string | null;
    ra2Dir: string | null;
    ra2Valid: boolean;
    isAppBundle: boolean;
    veraDataDir: string | null;
    customMapsDir: string | null;
    versionStr: string | null;
    hideOnLaunch: boolean;
    backdropMode: BackdropMode;
    pauseBackdropInGame: boolean;
    uiScale: number;
    autoCheckUpdates: boolean;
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
    retailArchives: RetailArchiveStatus[];
    engineSettings: EngineSettings;
  };
  updateSummary: string;
  hasPendingUpdate: boolean;
  discordStatus: DiscordRpcStatus | null;
  discordPreview: string;
  shortVersionLabel: () => string;
  isTauri: boolean;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  persistConfig: () => Promise<void>;
  clearHdPreviewFailed: () => void;
  renderAll: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'warning') => void;
  toggleUiLang: () => void;
  setUiLang?: (lang: UiLang) => void;
  applyUiScale: (scale: number) => void;
  syncEarthBackdropState: () => void;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshLocalCatalogs: () => Promise<void>;
  triggerRealDirectLaunch: () => Promise<void>;
  onAccountAction: () => void | Promise<void>;
  onManageAccount?: () => void | Promise<void>;
  onLobbyUrlChange: (url: string) => void;
  onPlayerNameChange: (name: string) => void;
  onPickBin: () => Promise<void>;
  onPickRa2: () => Promise<void>;
  onPickCustomMaps: () => Promise<void>;
  onAutoDetect: () => Promise<void>;
  onOpenFolder: (path: string, createDir?: boolean) => Promise<void>;
  onOpenUpdates: () => void;
  onToggleAutoCheckUpdates: (enabled: boolean) => void;
  onConfigureDiscordRpc: (enabled: boolean, appId: string | null) => Promise<void>;
  onTestAudioCue: (kind: AudioCueKind) => void;
  onSyncMenuMusic: () => void;
  getMenuMusicTrackState?: () => {
    track: MenuMusicTrack;
    index: number;
    total: number;
    tracks: readonly MenuMusicTrack[];
  };
  onNextMenuMusicTrack?: () => void;
  onSelectMenuMusicTrack?: (index: number) => void;
  onToggleMenuMusicExtraTracks?: (enabled: boolean) => void;
  onTestUiClickSound: () => void;
  onOpenExternalUrl: (url: string) => Promise<void>;
  onOpenCredits?: () => void;
  onAfterSave?: () => void;
}

function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function joinSubdir(base: string, sub: string): string {
  const sep = base.includes('\\') && !base.includes('/') ? '\\' : '/';
  return base.endsWith('/') || base.endsWith('\\') ? `${base}${sub}` : `${base}${sep}${sub}`;
}

export function applyMenuMusicTrackPillState(btn: HTMLButtonElement, active: boolean): void {
  btn.setAttribute('aria-pressed', String(active));
  btn.classList.toggle('bg-[#12325e]', active);
  btn.classList.toggle('border-[#58adff]', active);
  btn.classList.toggle('text-white', active);
  btn.classList.toggle('bg-[#09182e]/80', !active);
  btn.classList.toggle('border-[#52a0f2]/25', !active);
  btn.classList.toggle('text-[#9bc3ea]', !active);
  btn.classList.toggle('hover:border-[#58adff]/60', !active);
  btn.classList.toggle('hover:text-white', !active);
}

export function renderMenuMusicTrackPillsHtml(
  tracks: readonly MenuMusicTrack[],
  activeIndex: number
): string {
  return tracks
    .map((tr, idx) => {
      const active = idx === activeIndex;
      return `<button type="button" data-music-track-idx="${idx}" data-music-track-id="${esc(tr.id)}" aria-pressed="${
        active ? 'true' : 'false'
      }" class="px-2 py-0.5 rounded-[2px] border text-[11px] font-medium cursor-pointer transition-colors ${
        active
          ? 'bg-[#12325e] border-[#58adff] text-white'
          : 'bg-[#09182e]/80 border-[#52a0f2]/25 text-[#9bc3ea] hover:border-[#58adff]/60 hover:text-white'
      }">${esc(`${idx + 1}. ${tr.title}`)}</button>`;
    })
    .join('');
}

export function syncMenuMusicTrackPillsEl(
  root: ParentNode,
  tracks: readonly MenuMusicTrack[],
  activeIndex: number
): void {
  const container = root.querySelector('#ln-music-track-pills') as HTMLElement | null;
  if (!container) return;
  const existing = Array.from(container.querySelectorAll<HTMLButtonElement>('[data-music-track-idx]'));
  const sameTracks =
    existing.length === tracks.length &&
    existing.every((btn, idx) => btn.dataset.musicTrackId === tracks[idx].id);
  if (sameTracks) {
    for (const btn of existing) {
      const btnIdx = Number(btn.dataset.musicTrackIdx);
      applyMenuMusicTrackPillState(btn, btnIdx === activeIndex);
    }
  } else {
    container.innerHTML = renderMenuMusicTrackPillsHtml(tracks, activeIndex);
  }
}

export function formatMenuMusicTrackCredit(track: MenuMusicTrack, lang: UiLang): string {
  if (!track.artist) return '';
  const prefix = pickLang(lang, 'Credit: ', '署名：', 'Urheber: ', 'เครดิต: ', 'Ghi công: ');
  const parts = [`${prefix}${track.artist}`];
  if (track.license && !track.licenseUrl) parts.push(track.license);
  return parts.join(' · ');
}

export function syncMenuMusicTrackCreditEl(root: ParentNode, track: MenuMusicTrack, lang: UiLang): void {
  const row = root.querySelector('#ln-music-track-credit-row') as HTMLElement | null;
  const textEl = root.querySelector('#ln-music-track-credit');
  const licenseBtn = root.querySelector('#ln-music-track-license') as HTMLButtonElement | null;
  const sourceBtn = root.querySelector('#ln-music-track-source') as HTMLButtonElement | null;
  const creditText = formatMenuMusicTrackCredit(track, lang);
  if (row) {
    row.style.display = creditText ? '' : 'none';
  }
  if (textEl) {
    textEl.textContent = creditText;
  }
  if (licenseBtn) {
    if (track.license && track.licenseUrl) {
      licenseBtn.style.display = '';
      licenseBtn.textContent = track.license;
      licenseBtn.dataset.url = track.licenseUrl;
      licenseBtn.title = track.licenseUrl;
    } else {
      licenseBtn.style.display = 'none';
      licenseBtn.textContent = '';
      delete licenseBtn.dataset.url;
      licenseBtn.title = '';
    }
  }
  if (sourceBtn) {
    if (track.sourceUrl && track.sourceLabel) {
      sourceBtn.style.display = '';
      sourceBtn.textContent = track.sourceLabel;
      sourceBtn.dataset.url = track.sourceUrl;
      sourceBtn.title = track.sourceUrl;
    } else {
      sourceBtn.style.display = 'none';
      sourceBtn.textContent = '';
      delete sourceBtn.dataset.url;
      sourceBtn.title = '';
    }
  }
}

export function openSettingsModal(ctx: SettingsModalContext, initialTab: SettingsTab = 'install'): void {
  let activeTab: SettingsTab = initialTab;
  let closed = false;

  const render = () => {
    const L = <T>(en: T, zh: T, de: T, th?: T, vi?: T): T => pickLang(ctx.lang, en, zh, de, th, vi);
    const ready = Boolean(ctx.engine.veraBin && ctx.engine.ra2Dir && ctx.engine.ra2Valid);
    const es = ctx.engine.engineSettings;
    const dataDir = ctx.engine.veraDataDir;
    const fallbackPlaylist = getMenuMusicPlaylist(ctx.engine.menuMusicExtraTracks);
    const musicTrackState = ctx.getMenuMusicTrackState?.() ?? {
      track: fallbackPlaylist[0],
      index: 0,
      total: fallbackPlaylist.length,
      tracks: fallbackPlaylist,
    };

    const tabBtn = (id: SettingsTab, label: string) => `
      <button data-settings-tab="${id}" class="px-3.5 py-2 text-xs font-semibold uppercase tracking-wider cursor-pointer border-b-2 transition ${
        activeTab === id
          ? 'border-[#60b8ff] text-white bg-[#0d2240]/70'
          : 'border-transparent text-[#88b2dc] hover:text-white'
      }">${esc(label)}</button>
    `;

    const archivesHtml =
      ctx.engine.retailArchives.length > 0
        ? `<div class="flex flex-wrap gap-1.5 pt-1">
            ${ctx.engine.retailArchives
              .map((a) => {
                const cls = a.present
                  ? 'bg-[#0c3120] border-[#34d399]/40 text-[#6ee7b7]'
                  : a.required
                    ? 'bg-[#311317] border-[#f87171]/45 text-[#fca5a5]'
                    : 'bg-[#1a2234] border-[#52a0f2]/25 text-[#8eaad0]';
                const tag = a.present ? '✓' : a.required ? '✗' : '○';
                return `<span class="px-1.5 py-0.5 rounded-[2px] border font-mono text-[11px] ${cls}" title="${esc(
                  a.required
                    ? L('Required retail archive', '核心必需文件', 'Erforderliches Spielarchiv', 'ไฟล์หลักที่จำเป็นของเกม', 'Tệp lưu trữ bắt buộc')
                    : L('Optional music archive', '可选音乐文件', 'Optionales Musikarchiv', 'ไฟล์เพลงประกอบเสริม', 'Tệp nhạc nền tùy chọn')
                )}">${tag} ${esc(a.filename)}</span>`;
              })
              .join('')}
          </div>`
        : '';

    const displayName = ctx.online.connected && ctx.online.nickname ? ctx.online.nickname : ctx.user.name;
    const activeAvatar = resolveAvatar(ctx.avatarId);

    const installTabHtml = `
      <div class="recessed-panel rounded-[4px] p-3 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0 flex-1">
            <div class="portrait-frame w-12 h-12 rounded-[3px] overflow-hidden shrink-0"><img id="acc-avatar-preview" src="${esc(ctx.avatarUrl)}" alt="" class="w-full h-full object-cover" /></div>
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex items-center gap-2 flex-wrap">
                <input id="acc-player-name" value="${esc(displayName)}" maxlength="32" ${ctx.online.connected ? 'readonly' : ''} class="sc-input h-7 px-2 rounded-[2px] text-xs font-semibold text-white w-44" placeholder="${esc(L('Commander Name', '指挥官昵称', 'Kommandantenname', 'ชื่อผู้บัญชาการ', 'Tên chỉ huy'))}" />
                <span class="text-[11px] text-[#92b8e2]">${esc(ctx.online.onlineSubline)}</span>
              </div>
              <div class="text-[11px] text-[#7ca2cc]">${esc(L('Synced to config.toml [profile] name and offline skirmish seat', '同步到 config.toml [profile] name 与单机遭遇战席位', 'Wird mit config.toml [profile] name und dem Offline-Gefechtssitz synchronisiert', 'ซิงก์กับ config.toml [profile] name และที่นั่งศึกประลองออฟไลน์', 'Đồng bộ với config.toml [profile] name và vị trí Giao tranh ngoại tuyến'))}</div>
            </div>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            ${
              ctx.onManageAccount
                ? `<button id="acc-manage-account" type="button" class="btn-steel h-8 px-3 rounded-[2px] font-semibold cursor-pointer shrink-0">${esc(
                    L('Manage / Delete', '管理 / 删除账号', 'Konto / Löschen', 'จัดการ / ลบบัญชี', 'Quản lý / Xóa')
                  )}</button>`
                : ''
            }
            <button id="acc-guest" class="${ctx.isTauri && !ctx.online.connected ? 'btn-amber' : 'btn-steel'} h-8 px-3 rounded-[2px] font-semibold cursor-pointer shrink-0">${esc(
              ctx.online.accountBtnLabel
            )}</button>
          </div>
        </div>

        <div class="pt-2.5 border-t border-[#52a0f2]/18 space-y-2">
          <div class="flex items-center justify-between text-[11px]">
            <span class="text-[#8cb6e4] uppercase tracking-wider font-semibold">${esc(L('Commander Portrait', '指挥官头像', 'Kommandantenporträt', 'ภาพประจำตัวผู้บัญชาการ', 'Ảnh đại diện chỉ huy'))}</span>
            <span id="acc-avatar-name" class="text-[#bfe2ff] font-medium">${esc(avatarLabel(activeAvatar, ctx.lang))}</span>
          </div>
          <div class="grid grid-cols-7 gap-1.5" role="radiogroup" aria-label="${esc(L('Choose Commander Portrait', '选择指挥官头像', 'Kommandantenporträt wählen', 'เลือกภาพประจำตัวผู้บัญชาการ', 'Chọn ảnh đại diện chỉ huy'))}">
            ${COMMANDER_AVATARS.map((av) => {
              const isSelected = av.id === activeAvatar.id;
              const label = avatarLabel(av, ctx.lang);
              return `<button type="button" data-avatar-id="${esc(av.id)}" role="radio" aria-checked="${isSelected ? 'true' : 'false'}" aria-label="${esc(label)}" title="${esc(label)}" class="avatar-tile cursor-pointer ${isSelected ? 'active' : ''}"><img src="${esc(av.src)}" alt="${esc(label)}" loading="lazy" /></button>`;
            }).join('')}
          </div>
        </div>
      </div>

      <div class="space-y-1.5">
        <span class="text-[#94bce6]">${esc(L('Online Lobby Server URL (Protocol v4)', '在线大厅服务器地址 (Protocol v4)', 'Online-Lobby-Server-URL (Protokoll v4)', 'URL เซิร์ฟเวอร์ล็อบบี้ออนไลน์ (โปรโตคอล v4)', 'Địa chỉ máy chủ sảnh trực tuyến (Giao thức v4)'))}</span>
        <input id="acc-lobby-url" value="${esc(ctx.online.lobbyUrl)}" placeholder="https://lobby.vera20k.org" class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono text-xs" />
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[#94bce6]">${esc(L('VERA20k Executable (vera20k / vera20k.exe)', 'VERA20k 可执行文件 (vera20k / vera20k.exe)', 'VERA20k-Programmdatei (vera20k / vera20k.exe)', 'ไฟล์โปรแกรม VERA20k (vera20k / vera20k.exe)', 'Tệp thực thi VERA20k (vera20k / vera20k.exe)'))}</span>
          <div class="flex items-center gap-1.5">
            ${ctx.engine.versionStr ? `<span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] bg-[#0e3622] text-[#5ef0a2]">${esc(ctx.shortVersionLabel())}</span>` : ''}
            ${ctx.engine.isAppBundle ? `<span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] bg-[#0e2340] text-[#84b8ee]">${esc(L('macOS .app', 'macOS 应用包', 'macOS .app', 'แอป macOS', 'macOS .app'))}</span>` : ''}
          </div>
        </div>
        <div class="flex gap-2">
          <input id="acc-vera-bin" value="${esc(ctx.engine.veraBin || '')}" placeholder="/Applications/VERA20k.app/Contents/MacOS/VERA20K" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-bin" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกไฟล์…', 'Chọn…'))}</button>
        </div>
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[#94bce6]">${esc(L("Retail Yuri's Revenge Folder (ra2_dir)", '原版《尤里的复仇》游戏目录 (ra2_dir)', 'Original-Ordner „Yuris Rache“ (ra2_dir)', "โฟลเดอร์เกมต้นฉบับ Yuri's Revenge (ra2_dir)", "Thư mục Yuri's Revenge gốc (ra2_dir)"))}</span>
          ${
            ctx.engine.ra2Dir
              ? `<span class="font-mono text-[11px] ${ctx.engine.ra2Valid ? 'text-[#5ef0a2]' : 'text-[#fbbf24]'}">${esc(
                  ctx.engine.ra2Valid
                    ? L('ra2md.mix verified ✓', '已验证 ra2md.mix ✓', 'ra2md.mix geprüft ✓', 'ตรวจสอบ ra2md.mix แล้ว ✓', 'Đã xác minh ra2md.mix ✓')
                    : L('ra2md.mix not found', '未检测到 ra2md.mix', 'ra2md.mix nicht gefunden', 'ไม่พบ ra2md.mix', 'Không tìm thấy ra2md.mix')
                )}</span>`
              : ''
          }
        </div>
        <div class="flex gap-2">
          <input id="acc-ra2-dir" value="${esc(ctx.engine.ra2Dir || '')}" placeholder="C:\\Games\\Command and Conquer Red Alert II" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-ra2" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกโฟลเดอร์…', 'Chọn…'))}</button>
        </div>
        ${archivesHtml}
      </div>

      <div class="space-y-1.5">
        <span class="text-[#94bce6]">${esc(L('Custom Maps Folder (Optional)', '自定义地图目录（可选）', 'Eigener Kartenordner (Optional)', 'โฟลเดอร์แผนที่กำหนดเอง (ไม่บังคับ)', 'Thư mục bản đồ riêng (Tùy chọn)'))}</span>
        <div class="flex gap-2">
          <input id="acc-custom-maps" value="${esc(ctx.engine.customMapsDir || '')}" placeholder="${esc(dataDir ? joinSubdir(dataDir, 'Maps') : '')}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-maps" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกโฟลเดอร์…', 'Chọn…'))}</button>
        </div>
      </div>

      <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer pt-0.5">
        <input id="acc-hide-on-launch" type="checkbox" ${ctx.engine.hideOnLaunch ? 'checked' : ''} class="accent-[#3698ff]" />
        <span>${esc(L('Hide launcher window while game runs', '游戏运行时自动隐藏启动器窗口', 'Launcher-Fenster ausblenden, während das Spiel läuft', 'ซ่อนหน้าต่างลอนเชอร์ขณะกำลังเล่นเกม', 'Ẩn cửa sổ trình khởi chạy khi trò chơi đang chạy'))}</span>
      </label>

      ${
        ctx.isTauri && (dataDir || ctx.engine.ra2Dir)
          ? `<div class="space-y-1.5">
              <span class="text-[#94bce6]">${esc(L('Reveal Folders', '在文件管理器中打开目录', 'Ordner anzeigen', 'เปิดโฟลเดอร์ในระบบ', 'Mở thư mục'))}</span>
              <div class="flex flex-wrap gap-1.5">
                ${dataDir ? `<button data-open-dir="${esc(dataDir)}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('VERA20k Data', 'VERA 数据目录', 'VERA20k-Daten', 'ข้อมูล VERA20k', 'Dữ liệu VERA20k'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'Maps'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Maps', '地图 Maps', 'Karten', 'แผนที่ Maps', 'Bản đồ Maps'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'Mods'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Mods', '模组 Mods', 'Mods', 'ม็อด Mods', 'Bản Mod'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'replays'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Replays', '录像 Replays', 'Replays', 'รีเพลย์', 'Phát lại'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'logs'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Logs', '日志 Logs', 'Protokolle', 'บันทึก Logs', 'Nhật ký Logs'))}</button>` : ''}
                ${ctx.engine.ra2Dir ? `<button data-open-dir="${esc(ctx.engine.ra2Dir)}" data-create-dir="0" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('RA2 Folder', '原版 RA2 目录', 'RA2-Ordner', 'โฟลเดอร์ RA2', 'Thư mục RA2'))}</button>` : ''}
              </div>
            </div>`
          : ''
      }

      <div class="recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2">
        <span class="${ready ? 'text-[#5ef0a2]' : 'text-[#96bce6]'}">${esc(
          ready
            ? L('Engine ready for -SPAWN and live --probe ✓', '引擎路径就绪，可直接运行 -SPAWN 与 --probe ✓', 'Engine bereit für -SPAWN und Live --probe ✓', 'เอนจินพร้อมสำหรับ -SPAWN และ --probe ✓', 'Engine sẵn sàng cho -SPAWN và --probe ✓')
            : L('Configure vera20k binary and ra2_dir to launch real matches', '配置 vera20k 程序路径与 ra2_dir 即可启动真实对局', 'vera20k-Programm und ra2_dir konfigurieren, um echte Partien zu starten', 'ตั้งค่าไฟล์ vera20k และ ra2_dir เพื่อเริ่มแมตช์จริง', 'Hãy chọn tệp vera20k và thư mục ra2_dir để vào trận thật')
        )}</span>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="acc-reprobe" class="btn-steel h-7 px-2.5 rounded-[2px] cursor-pointer">${esc(L('Re-probe', '重新探测', 'Neu prüfen', 'ตรวจใหม่', 'Quét lại'))}</button>
          <button id="acc-autodetect" class="btn-steel h-7 px-2.5 rounded-[2px] cursor-pointer">${esc(L('Auto-Detect', '自动检测', 'Auto-Erkennung', 'ตรวจหาอัตโนมัติ', 'Tự động dò'))}</button>
        </div>
      </div>
    `;

    const engineTabHtml = `
      <div class="recessed-panel rounded-[2px] p-3 flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="font-semibold text-white">${esc(L('Engine Presentation Presets (config.toml)', '引擎画质与规则预设 (config.toml)', 'Engine-Darstellungsvorlagen (config.toml)', 'ชุดตั้งค่ากราฟิกเอนจิน (config.toml)', 'Cấu Hình Đồ Họa Engine (config.toml)'))}</div>
          <div class="text-[11px] text-[#8ab2dc] mt-0.5">${esc(
            L(
              'Applied on every launch under [graphics] / [gameplay] / [profile] without overwriting custom [ini] sections.',
              '每次启动游戏自动写入 [graphics] / [gameplay] / [profile]，不会破坏原有 [ini] 配置。',
              'Wird bei jedem Start unter [graphics] / [gameplay] / [profile] angewendet, ohne eigene [ini]-Abschnitte zu überschreiben.',
              'ใช้ทุกครั้งที่เริ่มเกมภายใต้ [graphics] / [gameplay] / [profile] โดยไม่เขียนทับส่วน [ini] ที่กำหนดเอง',
              'Áp dụng mỗi lần mở game dưới [graphics] / [gameplay] / [profile] mà không ghi đè mục [ini] tùy chỉnh.'
            )
          )}</div>
        </div>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="es-preset-authentic" class="btn-steel h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(
            L('Authentic Original', '原版经典', 'Originalgetreu', 'ต้นฉบับคลาสสิก', 'Nguyên bản cổ điển')
          )}</button>
          <button id="es-preset-modern" class="btn-cobalt h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(
            L('Modern Enhanced', '现代增强', 'Modern erweitert', 'ทันสมัยคมชัด', 'Hiện đại nâng cao')
          )}</button>
        </div>
      </div>

      <div class="space-y-2.5">
        <div class="text-[11px] font-bold uppercase tracking-wider text-[#84c0f8]">[graphics]</div>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-extra-anim" type="checkbox" ${es.extraAnimations ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white">extra_animations — ${esc(L('Extra Animations', '额外动画特效', 'Zusätzliche Animationen', 'เอฟเฟกต์แอนิเมชันเสริม', 'Hiệu ứng hoạt ảnh phụ'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Cosmetic water/ore sparkles and visual flourishes (matches retail default).',
                '启用水面反光、矿石闪烁等装饰动画（与原版默认一致）。',
                'Kosmetisches Wasser-/Erzglitzern und visuelle Effekte (entspricht dem Originalstandard).',
                'เปิดประกายน้ำและแร่ระยิบระยับตามค่ามาตรฐานของเกมต้นฉบับ',
                'Bật hiệu ứng lấp lánh mặt nước và quặng (khớp mặc định bản gốc).'
              )
            )}</div>
          </div>
        </label>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-translucent-fog" type="checkbox" ${es.translucentFog ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white">translucent_fog — ${esc(L('Translucent Fog of War', '半透明战争迷雾', 'Halbtransparenter Kriegsnebel', 'หมอกสงครามแบบโปร่งแสง', 'Sương mù chiến tranh bán trong suốt'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Show explored terrain through translucent fog while keeping unseen enemies concealed (visual only).',
                '透过迷雾显示已探索地形，未发现的敌军单位仍保持隐藏（仅客户端表现，不影响联机同步）。',
                'Zeigt erkundetes Gelände durch halbtransparenten Nebel, während unentdeckte Gegner verborgen bleiben (rein visuell).',
                'แสดงพื้นที่ที่สำรวจแล้วผ่านหมอกโปร่งแสง โดยยังซ่อนยูนิตศัตรูที่อยู่นอกระยะสายตา',
                'Hiện địa hình đã mở qua lớp sương mờ nhưng vẫn che khuất quân địch ngoài tầm nhìn.'
              )
            )}</div>
          </div>
        </label>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-high-lift" type="checkbox" ${es.highTerrainBuildingLift ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white">high_terrain_building_lift — ${esc(L('High-Terrain Building Lift', '高地建筑对齐修正', 'Hochland-Gebäudeausrichtung', 'จัดแนวอาคารบนพื้นที่สูง', 'Căn chỉnh công trình trên đồi cao'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Align buildings on terrain level 15+ to their tile row (original draws 1–2 px lower).',
                '将海拔 15 级以上高地建筑严格对齐到格行绘制（原版会低 1–2 像素）。',
                'Richtet Gebäude ab Höhenstufe 15 exakt an der Kachelreihe aus (im Original 1–2 px tiefer).',
                'จัดตำแหน่งอาคารบนพื้นที่ระดับความสูง 15+ ให้ตรงกับแถวช่องแผนที่พอดี',
                'Căn thẳng công trình ở độ cao 15+ khớp hàng ô bản đồ (bản gốc lệch 1–2 px).'
              )
            )}</div>
          </div>
        </label>
      </div>

      <div class="space-y-2.5">
        <div class="text-[11px] font-bold uppercase tracking-wider text-[#84c0f8]">[gameplay]</div>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-pause-focus" type="checkbox" ${es.pauseOnFocusLoss ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white">pause_on_focus_loss — ${esc(L('Pause on Focus Loss', '切换窗口时暂停游戏', 'Bei Fokusverlust pausieren', 'หยุดเกมชั่วคราวเมื่อสลับหน้าต่าง', 'Tạm dừng khi chuyển cửa sổ'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Freeze local match simulation while the game window is in the background.',
                '切出游戏窗口时冻结本地仿真时钟（关闭时后台继续运行，仅静音）。',
                'Friert die lokale Spielsimulation ein, solange das Spielfenster im Hintergrund ist.',
                'หยุดการจำลองแมตช์ออฟไลน์ไว้ชั่วคราวเมื่อหน้าต่างเกมอยู่เบื้องหลัง',
                'Tạm dừng mô phỏng trận đấu ngoại tuyến khi cửa sổ trò chơi ở nền.'
              )
            )}</div>
          </div>
        </label>
        <div class="recessed-panel rounded-[2px] p-2.5 space-y-1.5">
          <div class="flex items-center justify-between">
            <span class="font-semibold text-white">input_delay_ticks — ${esc(L('Input Delay Ticks', '指令输入缓冲帧', 'Eingabeverzögerung (Ticks)', 'เฟรมหน่วงคำสั่งควบคุม', 'Độ trễ khung lệnh (Ticks)'))}</span>
            <span id="es-delay-val" class="font-mono text-[#78c6ff]">${es.inputDelayTicks} ${esc(L('ticks', '帧', 'Ticks', 'ติก', 'tick'))}</span>
          </div>
          <input id="es-input-delay" type="range" min="0" max="30" step="1" value="${es.inputDelayTicks}" class="w-full accent-[#3698ff] cursor-pointer" />
          <div class="flex items-center justify-between text-[11px] text-[#8ab2dc]">
            <span>0 (${esc(L('Instant / Solo', '零延迟/单机', 'Sofort / Solo', 'ทันที / เล่นคนเดียว', 'Tức thì / Đơn'))})</span>
            <span>15 (${esc(L('Retail Default', '原版默认', 'Originalstandard', 'ค่าเดิมต้นฉบับ', 'Mặc định bản gốc'))})</span>
            <span>30</span>
          </div>
        </div>
      </div>

      <div class="text-[11px] text-[#7ea4cc] px-1">
        ${esc(
          L(
            'Note: Fullscreen, zoom, 4:3 aspect ratio, and VSync are stored in VERA.INI via the in-game Options menu.',
            '提示：全屏模式、画面缩放、4:3 比例与垂直同步 (VSync) 保存在 VERA.INI 中，可在游戏内“选项”界面调整。',
            'Hinweis: Vollbild, Zoom, 4:3-Seitenverhältnis und VSync werden über das Optionen-Menü im Spiel in VERA.INI gespeichert.',
            'หมายเหตุ: โหมดเต็มจอ ซูม สัดส่วน 4:3 และ VSync จะถูกบันทึกไว้ใน VERA.INI ผ่านเมนูตัวเลือกภายในเกม',
            'Lưu ý: Toàn màn hình, thu phóng, tỉ lệ 4:3 và VSync được lưu trong VERA.INI qua menu Tùy Chọn trong game.'
          )
        )}
      </div>
    `;

    const currentLangOpt = UI_LANG_OPTIONS.find((o) => o.code === ctx.lang) ?? UI_LANG_OPTIONS[0];

    const launcherTabHtml = `
      <div class="space-y-2">
        <div class="text-[#94bce6] font-semibold">${esc(L('8K Orbital Earth Backdrop Mode', '8K 轨道地球背景渲染模式', '8K-Erdhintergrund-Modus', 'โหมดพื้นหลังโลกวงโคจร 8K', 'Chế Độ Nền Địa Cầu 8K'))}</div>
        <div class="grid grid-cols-3 gap-2">
          ${(
            [
              [
                'full',
                L('Full 8K (60 FPS)', '全画质 60 FPS', 'Voll 8K (60 FPS)', 'เต็ม 8K (60 FPS)', 'Đầy đủ 8K (60 FPS)'),
                L('Full WebGL2 + high DPR', '完整 8K/4K 实时渲染', 'Volles WebGL2 + hohe DPR', 'WebGL2 เต็มความคมชัด', 'WebGL2 độ nét cao'),
              ],
              [
                'low-power',
                L('Low-Power (20 FPS)', '低功耗 20 FPS', 'Energiesparmodus (20 FPS)', 'ประหยัดพลังงาน (20 FPS)', 'Tiết kiệm điện (20 FPS)'),
                L('Lower GPU & 1× DPR', '笔记本与核显推荐', 'Geringere GPU-Last & 1× DPR', 'ลดภาระ GPU เหมาะกับโน้ตบุ๊ก', 'Giảm tải GPU & 1× DPR'),
              ],
              [
                'static',
                L('Static / Off', '静态 / 关闭动画', 'Statisch / Aus', 'ภาพนิ่ง / ปิดแอนิเมชัน', 'Tĩnh / Tắt chuyển động'),
                L('Single frame, 0 FPS', '0 FPS 静态地球画面', 'Einzelbild, 0 FPS', 'แสดงภาพเดียว 0 FPS', 'Một khung hình, 0 FPS'),
              ],
            ] as [BackdropMode, string, string][]
          )
            .map(
              ([mode, title, sub]) => `
            <button data-backdrop-mode="${mode}" class="p-2.5 rounded-[3px] text-left cursor-pointer border transition ${
              ctx.engine.backdropMode === mode
                ? 'bg-[#123361]/85 border-[#64bcff] text-white'
                : 'recessed-panel border-[#52a0f2]/25 text-[#9bc0e6] hover:border-[#64bcff]/60'
            }">
              <div class="font-bold text-xs">${esc(title)}</div>
              <div class="text-[11px] text-[#8ab2dc] mt-0.5">${esc(sub)}</div>
            </button>
          `
            )
            .join('')}
        </div>
      </div>

      <div class="space-y-2">
        <div class="text-[#94bce6] font-semibold">${esc(L('Interface Zoom (UI Scale)', '界面缩放比例 (UI Scale)', 'Oberflächen-Zoom (UI-Skalierung)', 'ขนาดการแสดงผลหน้าจอ (UI Scale)', 'Thu Phóng Giao Diện (UI Scale)'))}</div>
        <div class="grid grid-cols-4 gap-2">
          ${[90, 100, 110, 120]
            .map(
              (scale) => `
            <button data-ui-scale="${scale}" class="h-8 rounded-[2px] font-mono text-xs font-semibold cursor-pointer ${
              ctx.engine.uiScale === scale ? 'btn-cobalt' : 'btn-steel'
            }">${scale}%</button>
          `
            )
            .join('')}
        </div>
      </div>

      <div class="space-y-2 pt-1">
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="ln-pause-in-game" type="checkbox" ${ctx.engine.pauseBackdropInGame ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white">${esc(L('Auto-pause 8K Earth while VERA20k runs (0 FPS)', '游戏运行时自动暂停 8K 地球动画 (0 FPS)', '8K-Erde automatisch pausieren, solange VERA20k läuft (0 FPS)', 'หยุดหมุนโลก 8K อัตโนมัติขณะเล่น VERA20k (0 FPS)', 'Tự dừng địa cầu 8K khi VERA20k đang chạy (0 FPS)'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Recommended: frees ~100% of launcher GPU usage during matches. Also pauses automatically when minimized or unfocused.',
                '强烈建议开启：避免启动器在游戏对局期间占用显卡资源。窗口失焦或最小化时也会自动暂停。',
                'Empfohlen: gibt während Partien fast 100 % der Launcher-GPU-Last frei. Pausiert auch automatisch bei Minimierung oder im Hintergrund.',
                'แนะนำ: คืนทรัพยากร GPU ของลอนเชอร์เกือบ 100% ระหว่างแข่ง และหยุดพักอัตโนมัติเมื่อย่อหน้าต่าง',
                'Khuyên dùng: giải phóng gần 100% GPU của trình khởi chạy khi đang đấu hoặc thu nhỏ cửa sổ.'
              )
            )}</div>
          </div>
        </label>
      </div>

      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Engine & Launcher Updates', '引擎与启动器更新', 'Engine- & Launcher-Updates', 'อัปเดตเอนจิน & ลอนเชอร์', 'Cập Nhật Engine & Launcher'))}</div>
            <div class="text-[11px] ${ctx.hasPendingUpdate ? 'text-[#fcd34d]' : 'text-[#8ab2dc]'}">${esc(ctx.updateSummary)}</div>
          </div>
          <button id="ln-check-updates" class="${ctx.hasPendingUpdate ? 'btn-amber' : 'btn-steel'} h-7 px-3 rounded-[2px] font-semibold cursor-pointer shrink-0">${esc(
            L('Check for Updates', '检查更新', 'Nach Updates suchen', 'ตรวจหาอัปเดต', 'Kiểm tra cập nhật')
          )}</button>
        </div>
        <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer pt-1 border-t border-[#52a0f2]/15">
          <input id="ln-auto-updates" type="checkbox" ${ctx.engine.autoCheckUpdates ? 'checked' : ''} class="accent-[#3698ff]" />
          <span class="text-[11px]">${esc(L('Check for updates automatically on startup', '启动时自动静默检查新版本', 'Beim Start automatisch nach Updates suchen', 'ตรวจหาอัปเดตอัตโนมัติเมื่อเปิดลอนเชอร์', 'Tự động kiểm tra bản mới khi khởi động'))}</span>
        </label>
      </div>

      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Discord Rich Presence & Community', 'Discord 状态同步与社区', 'Discord Rich Presence & Community', 'สถานะ Discord & ชุมชนผู้เล่น', 'Trạng Thái Discord & Cộng Đồng'))}</div>
            <div class="text-[11px] text-[#8ab2dc] font-mono">${esc(ctx.discordPreview)}</div>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] ${
              !ctx.engine.discordRpcEnabled
                ? 'bg-[#1a2234] text-[#8eaad0]'
                : ctx.discordStatus?.connected
                  ? 'bg-[#0c3120] border border-[#34d399]/40 text-[#6ee7b7]'
                  : !ctx.discordStatus?.hasAppId
                    ? 'bg-[#3a2508] border border-[#f59e0b]/50 text-[#fcd34d]'
                    : 'bg-[#0e2340] text-[#8ab2dc]'
            }">${esc(
              !ctx.engine.discordRpcEnabled
                ? L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt')
                : ctx.discordStatus?.connected
                  ? L('Connected ✓', '已连接 Discord ✓', 'Verbunden ✓', 'เชื่อมต่อแล้ว ✓', 'Đã kết nối ✓')
                  : !ctx.discordStatus?.hasAppId
                    ? L('App ID needed', '需填写 App ID', 'App-ID fehlt', 'ต้องใส่ App ID', 'Cần App ID')
                    : L('Discord not running', '未检测到 Discord', 'Discord läuft nicht', 'ยังไม่ได้เปิด Discord', 'Chưa mở Discord')
            )}</span>
            <button id="ln-join-discord" class="btn-steel h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer">${esc(
              L('Join Discord', '加入 Discord', 'Discord beitreten', 'เข้าร่วม Discord', 'Vào Discord')
            )}</button>
          </div>
        </div>
        <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer pt-1 border-t border-[#52a0f2]/15">
          <input id="ln-discord-rpc" type="checkbox" ${ctx.engine.discordRpcEnabled ? 'checked' : ''} class="accent-[#3698ff]" />
          <span class="text-[11px]">${esc(
            L(
              'Enable local Discord Rich Presence (shows lobby, Quick Match queue, match, and watch status)',
              '启用本地 Discord Rich Presence（显示房间、排位队列、对局与观战状态）',
              'Lokale Discord Rich Presence aktivieren (zeigt Lobby-, Schnellspiel-, Match- und Zuschauerstatus)',
              'เปิดแสดงสถานะบน Discord (แสดงห้อง คิวจับคู่ด่วน แมตช์ และการชมสด)',
              'Bật Discord Rich Presence (hiển thị phòng, hàng chờ Đấu Nhanh, trận đấu và trạng thái xem)'
            )
          )}</span>
        </label>
        <div class="flex items-center gap-2">
          <input id="ln-discord-app-id" value="${esc(ctx.engine.discordAppId || '')}" placeholder="${esc(
            L(
              'Discord Application ID (17-22 digits, or set VERA20K_DISCORD_APP_ID)',
              'Discord Application ID（17-22 位数字，留空使用环境变量）',
              'Discord-Anwendungs-ID (17–22 Ziffern oder VERA20K_DISCORD_APP_ID setzen)',
              'Discord Application ID (ตัวเลข 17–22 หลัก หรือใช้ VERA20K_DISCORD_APP_ID)',
              'Discord Application ID (17–22 chữ số hoặc đặt biến VERA20K_DISCORD_APP_ID)'
            )
          )}" class="sc-input flex-1 h-7 px-2 rounded-[2px] font-mono text-[11px]" />
          <button id="ln-discord-apply" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] font-semibold cursor-pointer shrink-0">${esc(
            L('Apply', '应用', 'Anwenden', 'ใช้งาน', 'Áp dụng')
          )}</button>
        </div>
        ${
          ctx.engine.discordRpcEnabled && ctx.discordStatus?.lastError
            ? `<div class="text-[11px] text-[#fbbf24]">${esc(ctx.discordStatus.lastError)}</div>`
            : ''
        }
      </div>

      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white flex items-center flex-wrap gap-2">
              <span>${esc(L('Main Menu Music', '主菜单背景音乐', 'Hauptmenü-Musik', 'เพลงประกอบเมนูหลัก', 'Nhạc Nền Menu Chính'))}</span>
              <span id="ln-music-track-badge" class="px-1.5 py-0.5 rounded-[2px] font-mono text-[10px] bg-[#0a1d38] border border-[#52a0f2]/35 text-[#8cc8ff]">${esc(`${musicTrackState.index + 1}/${musicTrackState.total} · ${musicTrackState.track.title}`)}</span>
            </div>
            <div class="text-[11px] text-[#8ab2dc] mt-0.5">${esc(
              L(
                'Loops the launcher themes continuously while browsing menus; automatically pauses when VERA20k runs or the window is hidden.',
                '在启动器界面循环播放主题配乐；游戏启动或窗口隐藏时自动暂停。',
                'Spielt die Launcher-Themen in den Menüs in Endlosschleife ab und pausiert automatisch, sobald VERA20k läuft oder das Fenster ausgeblendet ist.',
                'เล่นเพลงธีมของลอนเชอร์วนซ้ำขณะอยู่ในเมนู และหยุดพักอัตโนมัติเมื่อเริ่มเกม VERA20k หรือซ่อนหน้าต่าง',
                'Phát lặp liên tục danh sách nhạc chủ đề khi duyệt menu; tự động tạm dừng khi VERA20k đang chạy hoặc ẩn cửa sổ.'
              )
            )}</div>
          </div>
          <label class="flex items-center gap-1.5 text-xs font-semibold text-[#d4ebff] cursor-pointer shrink-0">
            <input id="ln-music-enabled" type="checkbox" aria-label="${esc(L('Main Menu Music', '主菜单背景音乐', 'Hauptmenü-Musik', 'เพลงประกอบเมนูหลัก', 'Nhạc Nền Menu Chính'))}" ${ctx.engine.menuMusicEnabled && clampMenuMusicVolume(ctx.engine.menuMusicVolume) > 0 ? 'checked' : ''} class="accent-[#3698ff]" />
            <span id="ln-music-enabled-label">${esc(
              ctx.engine.menuMusicEnabled && clampMenuMusicVolume(ctx.engine.menuMusicVolume) > 0
                ? L('On', '已开启', 'Ein', 'เปิด', 'Bật')
                : L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt')
            )}</span>
          </label>
        </div>

        <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/15">
          <div id="ln-music-track-pills" class="flex items-center flex-wrap gap-1.5 min-w-0">
            ${renderMenuMusicTrackPillsHtml(musicTrackState.tracks, musicTrackState.index)}
          </div>
          <button id="ln-music-next" type="button" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold cursor-pointer shrink-0">${esc(
            L('Next', '下一首', 'Weiter', 'ถัดไป', 'Tiếp')
          )}</button>
        </div>

        <div id="ln-music-track-credit-row" class="text-[10px] text-[#7ca5cf] flex items-center flex-wrap gap-x-1.5 gap-y-0.5" ${
          formatMenuMusicTrackCredit(musicTrackState.track, ctx.lang) ? '' : 'style="display:none"'
        }>
          <span id="ln-music-track-credit">${esc(formatMenuMusicTrackCredit(musicTrackState.track, ctx.lang))}</span>
          <button id="ln-music-track-license" type="button" class="underline text-[#8cc8ff] hover:text-white cursor-pointer" ${
            musicTrackState.track.license && musicTrackState.track.licenseUrl
              ? `data-url="${esc(musicTrackState.track.licenseUrl)}" title="${esc(musicTrackState.track.licenseUrl)}"`
              : 'style="display:none"'
          }>${esc(musicTrackState.track.license || '')}</button>
          <button id="ln-music-track-source" type="button" class="underline text-[#8cc8ff] hover:text-white cursor-pointer" ${
            musicTrackState.track.sourceUrl && musicTrackState.track.sourceLabel
              ? `data-url="${esc(musicTrackState.track.sourceUrl)}" title="${esc(musicTrackState.track.sourceUrl)}"`
              : 'style="display:none"'
          }>${esc(musicTrackState.track.sourceLabel || '')}</button>
        </div>

        <label class="flex items-center gap-2 pt-1.5 border-t border-[#52a0f2]/15 text-[#c8e4ff] cursor-pointer">
          <input id="ln-music-extra-tracks" type="checkbox" ${ctx.engine.menuMusicExtraTracks ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
          <span class="text-[11px]">${esc(
            L(
              'Include bonus rock/metal themes (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              '启用额外工业 / 金属配乐（Circuits & Anemo — Alexander Nakarada，CC BY 4.0）',
              'Zusätzliche Rock-/Metal-Themen aktivieren (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              'เปิดเพลงโบนัสแนวร็อก/เมทัล (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              'Bật thêm nhạc nền rock/metal (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)'
            )
          )}</span>
        </label>

        <div class="space-y-1.5 pt-1 border-t border-[#52a0f2]/15">
          <div class="flex items-center justify-between">
            <span class="text-[#c8e4ff]">${esc(L('Music Volume', '背景音乐音量', 'Musiklautstärke', 'ระดับเสียงเพลง', 'Âm lượng nhạc'))}</span>
            <span id="ln-music-vol-val" class="font-mono text-[#78c6ff]">${clampMenuMusicVolume(ctx.engine.menuMusicVolume)}%</span>
          </div>
          <input id="ln-music-vol" type="range" min="0" max="100" step="5" value="${clampMenuMusicVolume(ctx.engine.menuMusicVolume)}" aria-label="${esc(L('Music Volume', '背景音乐音量', 'Musiklautstärke', 'ระดับเสียงเพลง', 'Âm lượng nhạc'))}" class="w-full accent-[#3698ff] cursor-pointer" />
        </div>
      </div>

      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Lobby Audio Cues & Desktop Alerts', '大厅提示音与后台桌面提醒', 'Lobby-Signaltöne & Desktop-Hinweise', 'เสียงแจ้งเตือนล็อบบี้ & การแจ้งเตือนเดสก์ท็อป', 'Âm Báo Sảnh & Cảnh Báo Màn Hình'))}</div>
            <div class="text-[11px] text-[#8ab2dc]">${esc(
              L(
                'Play crisp synthesized cues and flash the taskbar / dock while waiting in queues, rooms, or chat.',
                '切屏等待快速匹配、房间开局、玩家加入或私聊时自动播放合成提示音并闪烁任务栏 / 图标。',
                'Spielt präzise Signaltöne ab und lässt Taskleiste / Dock beim Warten in Warteschlangen, Räumen oder im Chat aufblinken.',
                'เล่นเสียงสัญญาณแจ้งเตือนและกะพริบไอคอนแถบงาน / Dock ขณะรอคิว ห้อง หรือแชต',
                'Phát âm hiệu rõ nét và nháy thanh tác vụ / Dock khi đang chờ hàng đợi, phòng hoặc tin nhắn.'
              )
            )}</div>
          </div>
          <label class="flex items-center gap-1.5 text-xs font-semibold text-[#d4ebff] cursor-pointer shrink-0">
            <input id="ln-audio-enabled" data-ui-click-silent="1" type="checkbox" ${ctx.engine.audioCuesEnabled ? 'checked' : ''} class="accent-[#3698ff]" />
            <span id="ln-audio-enabled-label">${esc(ctx.engine.audioCuesEnabled ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Muted', '已静音', 'Stumm', 'ปิดเสียง', 'Tắt tiếng'))}</span>
          </label>
        </div>

        <div class="space-y-1.5 pt-1 border-t border-[#52a0f2]/15">
          <div class="flex items-center justify-between">
            <span class="text-[#c8e4ff]">${esc(L('Cue Volume', '提示音音量', 'Signallautstärke', 'ระดับเสียงแจ้งเตือน', 'Âm lượng âm báo'))}</span>
            <span id="ln-audio-vol-val" class="font-mono text-[#78c6ff]">${clampAudioVolume(ctx.engine.audioCuesVolume)}%</span>
          </div>
          <input id="ln-audio-vol" type="range" min="0" max="100" step="5" value="${clampAudioVolume(ctx.engine.audioCuesVolume)}" class="w-full accent-[#3698ff] cursor-pointer" />
        </div>

        <div class="space-y-1.5 pt-1 border-t border-[#52a0f2]/15">
          <div class="flex items-center justify-between gap-2">
            <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer min-w-0 flex-1">
              <input id="ln-ui-click-sounds" data-ui-click-silent="1" type="checkbox" ${ctx.engine.uiClickSoundsEnabled ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
              <span class="text-[11px]">${esc(
                L(
                  'Subtle button click sounds (soft feather tick when pressing UI controls)',
                  '按钮轻柔点击音效（点击界面控件时播放细微轻触音）',
                  'Dezente Klickgeräusche für Schaltflächen (sanfter Tick beim Klicken)',
                  'เสียงคลิกปุ่มแบบนุ่มนวลเมื่อกดปุ่มและตัวควบคุมต่าง ๆ',
                  'Âm nhấn nút nhẹ nhàng khi thao tác trên giao diện'
                )
              )}</span>
            </label>
            <button id="ln-ui-click-test" data-ui-click-silent="1" type="button" class="btn-steel h-6 px-2 rounded-[2px] text-[10px] font-mono font-semibold cursor-pointer shrink-0" title="${esc(
              L('Preview button click sound', '试听按钮点击音效', 'Klickgeräusch testen', 'ทดสอบเสียงคลิกปุ่ม', 'Nghe thử âm nhấn nút')
            )}">▶ ${esc(L('Test', '试听', 'Test', 'ทดสอบ', 'Thử'))}</button>
          </div>
          <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer">
            <input id="ln-audio-unfocused" type="checkbox" ${ctx.engine.audioCuesOnlyWhenUnfocused ? 'checked' : ''} class="accent-[#3698ff]" />
            <span class="text-[11px]">${esc(
              L(
                'Only play audio cues when the launcher is unfocused or minimized',
                '仅在启动器处于后台 / 最小化时播放提示音',
                'Signaltöne nur abspielen, wenn der Launcher im Hintergrund oder minimiert ist',
                'เล่นเสียงแจ้งเตือนเฉพาะเมื่อลอนเชอร์อยู่เบื้องหลังหรือถูกย่อหน้าต่าง',
                'Chỉ phát âm báo khi cửa sổ trình khởi chạy ở nền hoặc thu nhỏ'
              )
            )}</span>
          </label>
          <div class="flex items-center justify-between gap-2">
            <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer min-w-0 flex-1">
              <input id="ln-desktop-alerts" type="checkbox" ${ctx.engine.desktopAlertsEnabled ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
              <span class="text-[11px]">${esc(
                L(
                  'Flash taskbar / bounce dock icon when unfocused (+ OS notification banners if allowed)',
                  '后台时闪烁任务栏 / 跳动程序坞图标（授权后同时显示系统横幅通知）',
                  'Taskleiste blinken / Dock-Symbol hüpfen lassen im Hintergrund (+ System-Banner falls erlaubt)',
                  'กะพริบแถบงาน / เด้งไอคอน Dock เมื่ออยู่เบื้องหลัง (พร้อมแบนเนอร์ระบบหากอนุญาต)',
                  'Nháy thanh tác vụ / nảy biểu tượng Dock khi ở nền (kèm thông báo hệ thống nếu cho phép)'
                )
              )}</span>
            </label>
            ${
              typeof window !== 'undefined' &&
              typeof window.Notification === 'function' &&
              window.Notification.permission === 'default'
                ? `<button id="ln-enable-banners" type="button" class="btn-steel h-6 px-2 rounded-[2px] text-[10px] font-semibold cursor-pointer shrink-0">${esc(
                    L('Allow Banners', '启用横幅', 'Banner erlauben', 'อนุญาตแบนเนอร์', 'Cho phép thông báo')
                  )}</button>`
                : ''
            }
          </div>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5 pt-1.5 border-t border-[#52a0f2]/15">
          ${AUDIO_CUE_ORDER.map((kind) => {
            const { label, desc } = getAudioCueLabel(kind, ctx.lang);
            const checked = ctx.engine.audioCueEvents[kind];
            return `
              <div class="flex items-center justify-between gap-2 px-2 py-1.5 rounded-[2px] bg-[#061224]/70 border border-[#52a0f2]/15" title="${esc(desc)}">
                <label class="flex items-center gap-2 text-[11px] text-[#d4ebff] cursor-pointer min-w-0 flex-1">
                  <input data-audio-event="${kind}" type="checkbox" ${checked ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
                  <span class="truncate">${esc(label)}</span>
                </label>
                <button data-audio-test="${kind}" type="button" class="btn-steel h-6 px-2 rounded-[2px] text-[10px] font-mono font-semibold cursor-pointer shrink-0" title="${esc(
                  L('Preview audio cue', '试听提示音', 'Signalton testen', 'ทดสอบเสียงแจ้งเตือน', 'Nghe thử âm báo')
                )}">▶ ${esc(L('Test', '试听', 'Test', 'ทดสอบ', 'Thử'))}</button>
              </div>
            `;
          }).join('')}
        </div>
      </div>

      <div class="recessed-panel rounded-[2px] p-2.5 flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="font-semibold text-white">${esc(L('Display Language', '界面语言 / Display Language', 'Anzeigesprache', 'ภาษาที่แสดง', 'Ngôn ngữ hiển thị'))}</div>
          <div class="text-[11px] text-[#8ab2dc]">${esc(
            L(
              `Current: ${currentLangOpt.nativeLabel}`,
              `当前：${currentLangOpt.nativeLabel}`,
              `Aktuell: ${currentLangOpt.nativeLabel}`,
              `ปัจจุบัน: ${currentLangOpt.nativeLabel}`,
              `Hiện tại: ${currentLangOpt.nativeLabel}`
            )
          )}</div>
        </div>
        <div class="flex flex-wrap items-center gap-1.5" role="group" aria-label="${esc(L('Display Language', '界面语言', 'Anzeigesprache', 'ภาษาที่แสดง', 'Ngôn ngữ hiển thị'))}">
          ${UI_LANG_OPTIONS.map((opt) => {
            const active = ctx.lang === opt.code;
            return `<button type="button" data-ui-lang="${opt.code}" aria-pressed="${active ? 'true' : 'false'}" class="${
              active ? 'btn-cobalt' : 'btn-steel'
            } h-7 px-3 rounded-[2px] font-semibold cursor-pointer inline-flex items-center gap-1.5">${renderFlagSvg(
              uiLangFlagCode(opt.code),
              { width: 18, height: 12 }
            )}<span>${esc(opt.nativeLabel)}</span></button>`;
          }).join('')}
        </div>
      </div>

      ${
        ctx.onOpenCredits
          ? `<div class="recessed-panel rounded-[2px] p-2.5 flex flex-wrap items-center justify-between gap-2">
              <div>
                <div class="font-semibold text-white">${esc(
                  L(
                    'VERA20K Credits & Contributors',
                    'VERA20K 制作人员与贡献者名单',
                    'VERA20K-Abspann & Mitwirkende',
                    'เครดิตและผู้ร่วมพัฒนา VERA20K',
                    'Danh Sách Đóng Góp & Tác Giả VERA20K'
                  )
                )}</div>
                <div class="text-[11px] text-[#8ab2dc]">${esc(
                  L(
                    'Watch the live orbital credits roll — every VERA20K contributor, active projects, Ares, Phobos, Kratos PP, NPatch, and soundtrack credits.',
                    '观看轨道地球滚动制作人员名单 — 收录全部 VERA20K 贡献者、进行中项目以及 Ares、Phobos、Kratos PP、NPatch 与配乐署名。',
                    'Sieh dir den orbitalen Abspann an — alle VERA20K-Mitwirkenden, aktive Arbeiten sowie Ares-, Phobos-, Kratos-PP-, NPatch- und Musik-Credits.',
                    'รับชมเครดิตเหนือวงโคจร — รวมผู้ร่วมพัฒนา VERA20K ทุกคน งานที่กำลังทำ พร้อมเครดิต Ares, Phobos, Kratos PP, NPatch และเพลงประกอบ',
                    'Xem danh sách đóng góp quỹ đạo — mọi thành viên VERA20K, phần việc đang làm cùng ghi công Ares, Phobos, Kratos PP, NPatch và nhạc nền.'
                  )
                )}</div>
              </div>
              <button id="ln-open-credits-btn" type="button" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer shrink-0 inline-flex items-center gap-1.5">
                <span aria-hidden="true">▶</span>
                <span>${esc(
                  L('Watch Credits Roll', '观看制作人员名单', 'Abspann ansehen', 'ชมเครดิต', 'Xem Danh Sách')
                )}</span>
              </button>
            </div>`
          : ''
      }
    `;

    const root = ctx.openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,780px)] max-h-[88vh] flex flex-col overflow-hidden">
        <div class="px-5 pt-3.5 pb-0 border-b border-[#52a0f2]/30 bg-[#08162c]/85 shrink-0">
          <div class="flex items-center justify-between pb-2.5">
            <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(
              L('VERA20k Control Center & Settings', 'VERA20k 控制中心与设置', 'VERA20k-Kontrollzentrum & Einstellungen', 'ศูนย์ควบคุม & การตั้งค่า VERA20k', 'Trung Tâm Điều Khiển & Cài Đặt VERA20k')
            )}</h2>
            <button id="acc-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
          </div>
          <div class="flex items-center gap-1 -mx-1">
            ${tabBtn('install', L('Install & Paths', '安装与路径', 'Installation & Pfade', 'การติดตั้ง & โฟลเดอร์', 'Cài Đặt & Đường Dẫn'))}
            ${tabBtn('engine', L('Engine & Graphics', '引擎与画质', 'Engine & Grafik', 'เอนจิน & กราฟิก', 'Engine & Đồ Họa'))}
            ${tabBtn('launcher', L('Launcher & Performance', '启动器与性能', 'Launcher & Leistung', 'ลอนเชอร์ & ประสิทธิภาพ', 'Trình Khởi Chạy & Hiệu Năng'))}
          </div>
        </div>

        <div class="p-5 space-y-3.5 text-xs overflow-y-auto flex-1 min-h-0">
          ${activeTab === 'install' ? installTabHtml : activeTab === 'engine' ? engineTabHtml : launcherTabHtml}
        </div>

        <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex items-center justify-between shrink-0">
          <button id="acc-launch-direct" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
            L('Launch VERA20k', '直接启动游戏', 'VERA20k starten', 'เปิด VERA20k', 'Mở VERA20k')
          )}</button>
          <button id="acc-save-close" class="btn-cobalt h-8 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
            L('Save & Close', '保存并关闭', 'Speichern & Schließen', 'บันทึก & ปิด', 'Lưu & Đóng')
          )}</button>
        </div>
      </div>
    `);

    const syncInstallInputs = () => {
      const binEl = root.querySelector('#acc-vera-bin') as HTMLInputElement | null;
      const ra2El = root.querySelector('#acc-ra2-dir') as HTMLInputElement | null;
      const mapsEl = root.querySelector('#acc-custom-maps') as HTMLInputElement | null;
      const hideEl = root.querySelector('#acc-hide-on-launch') as HTMLInputElement | null;
      const urlEl = root.querySelector('#acc-lobby-url') as HTMLInputElement | null;
      const nameEl = root.querySelector('#acc-player-name') as HTMLInputElement | null;
      if (binEl) ctx.engine.veraBin = binEl.value.trim() || null;
      if (ra2El) ctx.engine.ra2Dir = ra2El.value.trim() || null;
      if (mapsEl) ctx.engine.customMapsDir = mapsEl.value.trim() || null;
      if (hideEl) ctx.engine.hideOnLaunch = hideEl.checked;
      if (urlEl) {
        ctx.onLobbyUrlChange(urlEl.value.trim().replace(/\/+$/, '') || 'https://lobby.vera20k.org');
      }
      if (nameEl && !ctx.online.connected) {
        const nm = nameEl.value.trim();
        if (nm) ctx.onPlayerNameChange(nm);
      }
      ctx.clearHdPreviewFailed();
    };

    const syncLauncherDiscordInputs = async (): Promise<void> => {
      const cb = root.querySelector('#ln-discord-rpc') as HTMLInputElement | null;
      const inp = root.querySelector('#ln-discord-app-id') as HTMLInputElement | null;
      if (!cb && !inp) return;
      const enabled = cb ? cb.checked : ctx.engine.discordRpcEnabled;
      const rawId = inp ? inp.value.trim() || null : ctx.engine.discordAppId;
      if (enabled !== ctx.engine.discordRpcEnabled || rawId !== ctx.engine.discordAppId) {
        await ctx.onConfigureDiscordRpc(enabled, rawId);
      }
    };

    root.querySelectorAll<HTMLButtonElement>('[data-settings-tab]').forEach((btn) => {
      btn.onclick = () => {
        if (activeTab === 'install') syncInstallInputs();
        else if (activeTab === 'launcher') void syncLauncherDiscordInputs();
        activeTab = btn.dataset.settingsTab as SettingsTab;
        render();
      };
    });

    root.querySelector('#acc-close')?.addEventListener('click', () => {
      closed = true;
      ctx.closeModal();
    });

    // Install tab bindings
    const avatarTiles = root.querySelectorAll<HTMLButtonElement>('[data-avatar-id]');
    const avatarNameEl = root.querySelector('#acc-avatar-name');
    const avatarPreviewEl = root.querySelector('#acc-avatar-preview') as HTMLImageElement | null;
    avatarTiles.forEach((tile) => {
      const id = tile.dataset.avatarId!;
      const av = resolveAvatar(id);
      tile.addEventListener('mouseenter', () => {
        if (avatarNameEl) avatarNameEl.textContent = avatarLabel(av, ctx.lang);
      });
      tile.addEventListener('mouseleave', () => {
        if (avatarNameEl) avatarNameEl.textContent = avatarLabel(resolveAvatar(ctx.avatarId), ctx.lang);
      });
      tile.addEventListener('click', () => {
        ctx.onSelectAvatar(id);
        const current = resolveAvatar(ctx.avatarId);
        if (avatarPreviewEl) avatarPreviewEl.src = current.src;
        if (avatarNameEl) avatarNameEl.textContent = avatarLabel(current, ctx.lang);
        avatarTiles.forEach((b) => {
          const on = b.dataset.avatarId === current.id;
          b.classList.toggle('active', on);
          b.setAttribute('aria-checked', on ? 'true' : 'false');
        });
      });
    });

    root.querySelector('#acc-hide-on-launch')?.addEventListener('change', (e) => {
      ctx.engine.hideOnLaunch = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#acc-manage-account')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.onManageAccount?.();
    });
    root.querySelector('#acc-guest')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.onAccountAction();
    });
    root.querySelector('#acc-player-name')?.addEventListener('change', (e) => {
      if (ctx.online.connected) return;
      const nm = (e.target as HTMLInputElement).value.trim();
      if (nm) {
        ctx.onPlayerNameChange(nm);
        void ctx.persistConfig();
        ctx.renderAll();
      }
    });
    root.querySelector('#acc-pick-bin')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.onPickBin();
      render();
    });
    root.querySelector('#acc-pick-ra2')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.onPickRa2();
      render();
    });
    root.querySelector('#acc-pick-maps')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.onPickCustomMaps();
      render();
    });
    root.querySelector('#acc-reprobe')?.addEventListener('click', async () => {
      syncInstallInputs();
      await ctx.persistConfig();
      void ctx.refreshEngineProbe(false);
      void ctx.refreshLocalCatalogs();
    });
    root.querySelector('#acc-autodetect')?.addEventListener('click', async () => {
      await ctx.onAutoDetect();
      render();
    });
    root.querySelectorAll<HTMLButtonElement>('[data-open-dir]').forEach((btn) => {
      btn.onclick = () => {
        const dir = btn.dataset.openDir!;
        const createDir = btn.dataset.createDir === '1';
        void ctx.onOpenFolder(dir, createDir);
      };
    });

    // Engine tab bindings
    root.querySelector('#es-preset-authentic')?.addEventListener('click', () => {
      ctx.engine.engineSettings = {
        extraAnimations: true,
        translucentFog: false,
        highTerrainBuildingLift: false,
        pauseOnFocusLoss: false,
        inputDelayTicks: 15,
      };
      void ctx.persistConfig();
      ctx.showToast(
        L('Applied Authentic Original preset', '已应用：原版经典预设', 'Vorlage „Originalgetreu“ angewendet', 'ใช้ชุดตั้งค่าต้นฉบับคลาสสิกแล้ว', 'Đã áp dụng cấu hình Nguyên bản cổ điển'),
        'success'
      );
      render();
    });
    root.querySelector('#es-preset-modern')?.addEventListener('click', () => {
      ctx.engine.engineSettings = {
        extraAnimations: true,
        translucentFog: true,
        highTerrainBuildingLift: true,
        pauseOnFocusLoss: false,
        inputDelayTicks: 15,
      };
      void ctx.persistConfig();
      ctx.showToast(
        L('Applied Modern Enhanced preset', '已应用：现代增强预设', 'Vorlage „Modern erweitert“ angewendet', 'ใช้ชุดตั้งค่าทันสมัยคมชัดแล้ว', 'Đã áp dụng cấu hình Hiện đại nâng cao'),
        'success'
      );
      render();
    });
    root.querySelector('#es-extra-anim')?.addEventListener('change', (e) => {
      ctx.engine.engineSettings.extraAnimations = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#es-translucent-fog')?.addEventListener('change', (e) => {
      ctx.engine.engineSettings.translucentFog = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#es-high-lift')?.addEventListener('change', (e) => {
      ctx.engine.engineSettings.highTerrainBuildingLift = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#es-pause-focus')?.addEventListener('change', (e) => {
      ctx.engine.engineSettings.pauseOnFocusLoss = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#es-input-delay')?.addEventListener('input', (e) => {
      const val = Math.max(0, Math.min(30, Number((e.target as HTMLInputElement).value) || 0));
      ctx.engine.engineSettings.inputDelayTicks = val;
      const lbl = root.querySelector('#es-delay-val');
      if (lbl) lbl.textContent = `${val} ${L('ticks', '帧', 'Ticks', 'ติก', 'tick')}`;
    });
    root.querySelector('#es-input-delay')?.addEventListener('change', (e) => {
      const val = Math.max(0, Math.min(30, Number((e.target as HTMLInputElement).value) || 0));
      ctx.engine.engineSettings.inputDelayTicks = val;
      void ctx.persistConfig();
    });

    // Launcher tab bindings
    root.querySelectorAll<HTMLButtonElement>('[data-backdrop-mode]').forEach((btn) => {
      btn.onclick = () => {
        ctx.engine.backdropMode = btn.dataset.backdropMode as BackdropMode;
        ctx.syncEarthBackdropState();
        void ctx.persistConfig();
        render();
      };
    });
    root.querySelectorAll<HTMLButtonElement>('[data-ui-scale]').forEach((btn) => {
      btn.onclick = () => {
        ctx.applyUiScale(Number(btn.dataset.uiScale));
        void ctx.persistConfig();
        render();
      };
    });
    root.querySelector('#ln-pause-in-game')?.addEventListener('change', (e) => {
      ctx.engine.pauseBackdropInGame = (e.target as HTMLInputElement).checked;
      ctx.syncEarthBackdropState();
      void ctx.persistConfig();
    });
    root.querySelector('#ln-check-updates')?.addEventListener('click', () => {
      ctx.onOpenUpdates();
    });
    root.querySelector('#ln-auto-updates')?.addEventListener('change', (e) => {
      ctx.onToggleAutoCheckUpdates((e.target as HTMLInputElement).checked);
    });
    const applyDiscordInputs = async () => {
      const cb = root.querySelector('#ln-discord-rpc') as HTMLInputElement | null;
      const inp = root.querySelector('#ln-discord-app-id') as HTMLInputElement | null;
      const enabled = Boolean(cb?.checked);
      const rawId = inp?.value.trim() || null;
      await ctx.onConfigureDiscordRpc(enabled, rawId);
      if (!closed && document.querySelector('#modal-root #ln-discord-rpc')) {
        render();
      }
    };
    root.querySelector('#ln-discord-rpc')?.addEventListener('change', () => {
      void applyDiscordInputs();
    });
    root.querySelector('#ln-discord-apply')?.addEventListener('click', () => {
      void applyDiscordInputs();
    });
    root.querySelector('#ln-join-discord')?.addEventListener('click', () => {
      void ctx.onOpenExternalUrl(OFFICIAL_DISCORD_INVITE_URL);
    });
    const syncMusicControlsInModal = () => {
      const fallback = getMenuMusicPlaylist(ctx.engine.menuMusicExtraTracks);
      const st = ctx.getMenuMusicTrackState?.() ?? {
        track: fallback[0],
        index: 0,
        total: fallback.length,
        tracks: fallback,
      };
      const badge = root.querySelector('#ln-music-track-badge');
      if (badge) badge.textContent = `${st.index + 1}/${st.total} · ${st.track.title}`;
      syncMenuMusicTrackPillsEl(root, st.tracks, st.index);
      syncMenuMusicTrackCreditEl(root, st.track, ctx.lang);
      const extraCb = root.querySelector('#ln-music-extra-tracks') as HTMLInputElement | null;
      if (extraCb) extraCb.checked = ctx.engine.menuMusicExtraTracks;
      const vol = clampMenuMusicVolume(ctx.engine.menuMusicVolume);
      const active = ctx.engine.menuMusicEnabled && vol > 0;
      const cb = root.querySelector('#ln-music-enabled') as HTMLInputElement | null;
      const enLbl = root.querySelector('#ln-music-enabled-label');
      const slider = root.querySelector('#ln-music-vol') as HTMLInputElement | null;
      const volLbl = root.querySelector('#ln-music-vol-val');
      if (cb) cb.checked = active;
      if (enLbl) enLbl.textContent = active ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt');
      if (slider) slider.value = String(vol);
      if (volLbl) volLbl.textContent = `${vol}%`;
    };
    root.querySelector('#ln-music-next')?.addEventListener('click', () => {
      ctx.onNextMenuMusicTrack?.();
      syncMusicControlsInModal();
    });
    root.querySelector('#ln-music-track-license')?.addEventListener('click', (e) => {
      const url = (e.currentTarget as HTMLButtonElement).dataset.url;
      if (url) void ctx.onOpenExternalUrl(url);
    });
    root.querySelector('#ln-music-track-source')?.addEventListener('click', (e) => {
      const url = (e.currentTarget as HTMLButtonElement).dataset.url;
      if (url) void ctx.onOpenExternalUrl(url);
    });
    root.querySelector('#ln-music-extra-tracks')?.addEventListener('change', (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      ctx.engine.menuMusicExtraTracks = checked;
      ctx.onToggleMenuMusicExtraTracks?.(checked);
      syncMusicControlsInModal();
    });
    root.querySelector('#ln-music-track-pills')?.addEventListener('click', (e) => {
      const btn = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-music-track-idx]');
      if (!btn) return;
      const idx = Number(btn.dataset.musicTrackIdx);
      if (Number.isFinite(idx)) {
        ctx.onSelectMenuMusicTrack?.(idx);
        syncMusicControlsInModal();
      }
    });
    root.querySelector('#ln-music-enabled')?.addEventListener('change', (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      ctx.engine.menuMusicEnabled = checked;
      if (checked && clampMenuMusicVolume(ctx.engine.menuMusicVolume) <= 0) {
        ctx.engine.menuMusicVolume = DEFAULT_MENU_MUSIC_VOLUME;
        const slider = root.querySelector('#ln-music-vol') as HTMLInputElement | null;
        if (slider) slider.value = String(DEFAULT_MENU_MUSIC_VOLUME);
        const volLbl = root.querySelector('#ln-music-vol-val');
        if (volLbl) volLbl.textContent = `${DEFAULT_MENU_MUSIC_VOLUME}%`;
      }
      const lbl = root.querySelector('#ln-music-enabled-label');
      if (lbl) lbl.textContent = checked ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt');
      ctx.onSyncMenuMusic();
      void ctx.persistConfig();
      ctx.renderAll();
    });
    root.querySelector('#ln-music-vol')?.addEventListener('input', (e) => {
      const val = clampMenuMusicVolume(Number((e.target as HTMLInputElement).value));
      ctx.engine.menuMusicVolume = val;
      if (val > 0 && !ctx.engine.menuMusicEnabled) {
        ctx.engine.menuMusicEnabled = true;
      }
      const lbl = root.querySelector('#ln-music-vol-val');
      if (lbl) lbl.textContent = `${val}%`;
      const cb = root.querySelector('#ln-music-enabled') as HTMLInputElement | null;
      const enLbl = root.querySelector('#ln-music-enabled-label');
      const active = ctx.engine.menuMusicEnabled && val > 0;
      if (cb) cb.checked = active;
      if (enLbl) enLbl.textContent = active ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt');
      ctx.onSyncMenuMusic();
    });
    root.querySelector('#ln-music-vol')?.addEventListener('change', (e) => {
      const val = clampMenuMusicVolume(Number((e.target as HTMLInputElement).value));
      ctx.engine.menuMusicVolume = val;
      if (val > 0 && !ctx.engine.menuMusicEnabled) {
        ctx.engine.menuMusicEnabled = true;
      }
      const lbl = root.querySelector('#ln-music-vol-val');
      if (lbl) lbl.textContent = `${val}%`;
      const cb = root.querySelector('#ln-music-enabled') as HTMLInputElement | null;
      const enLbl = root.querySelector('#ln-music-enabled-label');
      const active = ctx.engine.menuMusicEnabled && val > 0;
      if (cb) cb.checked = active;
      if (enLbl) enLbl.textContent = active ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt');
      ctx.onSyncMenuMusic();
      void ctx.persistConfig();
      ctx.renderAll();
    });
    root.querySelector('#ln-audio-enabled')?.addEventListener('change', (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      ctx.engine.audioCuesEnabled = checked;
      const lbl = root.querySelector('#ln-audio-enabled-label');
      if (lbl) lbl.textContent = checked ? L('On', '已开启', 'Ein', 'เปิด', 'Bật') : L('Muted', '已静音', 'Stumm', 'ปิดเสียง', 'Tắt tiếng');
      void ctx.persistConfig();
      ctx.renderAll();
      if (checked) ctx.onTestAudioCue('playerJoined');
    });
    root.querySelector('#ln-audio-vol')?.addEventListener('input', (e) => {
      const val = clampAudioVolume(Number((e.target as HTMLInputElement).value));
      ctx.engine.audioCuesVolume = val;
      const lbl = root.querySelector('#ln-audio-vol-val');
      if (lbl) lbl.textContent = `${val}%`;
    });
    root.querySelector('#ln-audio-vol')?.addEventListener('change', (e) => {
      const val = clampAudioVolume(Number((e.target as HTMLInputElement).value));
      ctx.engine.audioCuesVolume = val;
      void ctx.persistConfig();
      ctx.renderAll();
      if (val > 0) ctx.onTestAudioCue('playerJoined');
    });
    root.querySelector('#ln-ui-click-sounds')?.addEventListener('change', (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      ctx.engine.uiClickSoundsEnabled = checked;
      void ctx.persistConfig();
      if (checked && ctx.engine.audioCuesEnabled && clampAudioVolume(ctx.engine.audioCuesVolume) > 0) {
        ctx.onTestUiClickSound();
      }
    });
    const uiClickTestBtn = root.querySelector('#ln-ui-click-test') as HTMLButtonElement | null;
    if (uiClickTestBtn) {
      let flashTimer: ReturnType<typeof setTimeout> | null = null;
      uiClickTestBtn.addEventListener('click', () => {
        if (clampAudioVolume(ctx.engine.audioCuesVolume) <= 0) {
          ctx.showToast(
            L(
              'Cue volume is 0% — raise the slider to preview audio',
              '提示音音量为 0%，请先调高音量滑块再试听',
              'Signallautstärke ist 0 % — Regler erhöhen, um den Ton zu testen',
              'ระดับเสียงแจ้งเตือนเป็น 0% — โปรดเพิ่มระดับเสียงก่อนทดสอบ',
              'Âm lượng âm báo đang ở 0% — hãy kéo thanh trượt lên để nghe thử'
            ),
            'info'
          );
          return;
        }
        if (flashTimer !== null) clearTimeout(flashTimer);
        uiClickTestBtn.classList.remove('btn-steel');
        uiClickTestBtn.classList.add('btn-cobalt');
        flashTimer = setTimeout(() => {
          uiClickTestBtn.classList.remove('btn-cobalt');
          uiClickTestBtn.classList.add('btn-steel');
          flashTimer = null;
        }, 220);
        ctx.onTestUiClickSound();
      });
    }
    root.querySelector('#ln-audio-unfocused')?.addEventListener('change', (e) => {
      ctx.engine.audioCuesOnlyWhenUnfocused = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#ln-desktop-alerts')?.addEventListener('change', (e) => {
      const checked = (e.target as HTMLInputElement).checked;
      ctx.engine.desktopAlertsEnabled = checked;
      if (checked) requestBrowserNotificationPermission();
      void ctx.persistConfig();
    });
    root.querySelector('#ln-enable-banners')?.addEventListener('click', (e) => {
      requestBrowserNotificationPermission();
      (e.currentTarget as HTMLButtonElement).remove();
    });
    root.querySelectorAll<HTMLInputElement>('[data-audio-event]').forEach((cb) => {
      cb.addEventListener('change', () => {
        const kind = cb.dataset.audioEvent as AudioCueKind | undefined;
        if (!kind) return;
        ctx.engine.audioCueEvents[kind] = cb.checked;
        void ctx.persistConfig();
      });
    });
    root.querySelectorAll<HTMLButtonElement>('[data-audio-test]').forEach((btn) => {
      let flashTimer: ReturnType<typeof setTimeout> | null = null;
      btn.addEventListener('click', () => {
        const kind = btn.dataset.audioTest as AudioCueKind | undefined;
        if (!kind) return;
        if (clampAudioVolume(ctx.engine.audioCuesVolume) <= 0) {
          ctx.showToast(
            L(
              'Cue volume is 0% — raise the slider to preview audio',
              '提示音音量为 0%，请先调高音量滑块再试听',
              'Signallautstärke ist 0 % — Regler erhöhen, um den Ton zu testen',
              'ระดับเสียงแจ้งเตือนเป็น 0% — โปรดเพิ่มระดับเสียงก่อนทดสอบ',
              'Âm lượng âm báo đang ở 0% — hãy kéo thanh trượt lên để nghe thử'
            ),
            'info'
          );
          return;
        }
        if (flashTimer !== null) clearTimeout(flashTimer);
        btn.classList.remove('btn-steel');
        btn.classList.add('btn-cobalt');
        flashTimer = setTimeout(() => {
          btn.classList.remove('btn-cobalt');
          btn.classList.add('btn-steel');
          flashTimer = null;
        }, 280);
        ctx.onTestAudioCue(kind);
      });
    });
    root.querySelectorAll<HTMLButtonElement>('[data-ui-lang]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const nextLang = btn.dataset.uiLang as UiLang | undefined;
        if (!nextLang || nextLang === ctx.lang) return;
        if (ctx.setUiLang) ctx.setUiLang(nextLang);
        else ctx.toggleUiLang();
        render();
      });
    });
    root.querySelector('#ln-open-credits-btn')?.addEventListener('click', () => {
      closed = true;
      ctx.closeModal();
      ctx.onOpenCredits?.();
    });

    // Footer actions
    root.querySelector('#acc-launch-direct')?.addEventListener('click', async () => {
      closed = true;
      if (activeTab === 'install') syncInstallInputs();
      else {
        if (activeTab === 'launcher') await syncLauncherDiscordInputs();
        ctx.clearHdPreviewFailed();
      }
      await ctx.persistConfig();
      ctx.closeModal();
      void ctx.triggerRealDirectLaunch();
    });
    root.querySelector('#acc-save-close')?.addEventListener('click', async () => {
      closed = true;
      if (activeTab === 'install') syncInstallInputs();
      else {
        if (activeTab === 'launcher') await syncLauncherDiscordInputs();
        ctx.clearHdPreviewFailed();
      }
      await ctx.persistConfig();
      ctx.closeModal();
      ctx.renderAll();
      void ctx.refreshEngineProbe(true);
      void ctx.refreshLocalCatalogs();
      ctx.onAfterSave?.();
    });
  };

  render();
}
