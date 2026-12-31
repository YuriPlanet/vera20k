import { syncRangeFill } from '../ui/range';
import type { BackdropMode } from '../earth/spinningEarth';
import type { AudioCueEvents, DiscordRpcStatus, EngineRunningState, EngineSettings, RetailArchiveStatus } from '../backend/tauriBridge';
import { I18N, UI_LANG_OPTIONS, pickLang, type UiLang } from '../i18n/translations';
import { renderFlagSvg, uiLangFlagCode } from './flags';
import {
  AUDIO_CUE_ORDER,
  clampAudioVolume,
  getAudioCueLabel,
  requestBrowserNotificationPermission,
  type AudioCueKind,
} from './audioCues';
import { OFFICIAL_DISCORD_INVITE_URL } from './invites';
import {
  DEFAULT_MENU_MUSIC_VOLUME,
  clampMenuMusicVolume,
  getMenuMusicPlaylist,
  type MenuMusicTrack,
} from './menuMusic';

import { mountGameOptions } from './gameOptions';
import { playText } from './playText';
import { gameFilesReady } from './preflight';
import { gameProgramStatus, hasGameFilename, selectGameProgram, windowsProgram } from '../state/gameProgram';
import { acceptMatchDefaults } from '../state/matchDefaults';
import { gameText } from './gameOptionsText';

export type SettingsTab = 'install' | 'game' | 'engine' | 'launcher';

export interface SettingsModalContext {
  lang: UiLang;
  activeMod: string | null;
  modsDir?: string | null;
  refreshGameRules: () => Promise<boolean>;
  online: {
    lobbyUrl: string;
  };
  engine: {
    veraBin: string | null;
    rejectedVeraBin: string | null;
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
    shareLauncherCounts: boolean;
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
    running?: EngineRunningState | null;
  };
  updateSummary: string;
  hasPendingUpdate: boolean;
  discordStatus: DiscordRpcStatus | null;
  refreshDiscordStatus: () => Promise<void>;
  discordPreview: string;
  shortVersionLabel: () => string;
  isTauri: boolean;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  openMode?: (mode: 'campaign' | 'skirmish' | 'multiplayer') => void;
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
  onLobbyUrlChange: (url: string) => void;
  onPickBin: () => Promise<void>;
  onPickRa2: () => Promise<void>;
  onPickCustomMaps: () => Promise<void>;
  onAutoDetect: () => Promise<void>;
  onValidateInstall: () => Promise<void>;
  onOpenFolder: (path: string, createDir?: boolean) => Promise<void>;
  onOpenUpdates: () => void;
  onToggleAutoCheckUpdates: (enabled: boolean) => void;
  onToggleLauncherCounts: (enabled: boolean) => void;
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
      }" class="px-2 py-0.5 rounded-[2px] border settings-note font-medium cursor-pointer transition-colors ${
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
  let launcherPage = 'appearance';
  let activeTab: SettingsTab = initialTab;
  let closed = false;

  const render = () => {
    const L = <T>(en: T, zh: T, de: T, th?: T, vi?: T): T => pickLang(ctx.lang, en, zh, de, th, vi);
    const program = gameProgramStatus(ctx.engine);
    const ready = program === 'ready' && gameFilesReady(ctx.engine);
    const rejected = program === 'invalid';
    const text = (key: Parameters<typeof playText>[0]) => playText(key, ctx.lang);
    const es = ctx.engine.engineSettings;
    const dataDir = ctx.engine.veraDataDir;
    const modsDir = ctx.modsDir || (dataDir && joinSubdir(dataDir, 'Mods'));
    const fallbackPlaylist = getMenuMusicPlaylist(ctx.engine.menuMusicExtraTracks);
    const musicTrackState = ctx.getMenuMusicTrackState?.() ?? {
      track: fallbackPlaylist[0],
      index: 0,
      total: fallbackPlaylist.length,
      tracks: fallbackPlaylist,
    };

    const tabBtn = (id: SettingsTab, label: string) => `
      <button data-settings-tab="${id}" aria-current="${activeTab === id ? 'page' : 'false'}" class="px-3.5 py-2 text-xs font-semibold uppercase tracking-wider cursor-pointer border-b-2 transition ${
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
                return `<span class="px-1.5 py-0.5 rounded-[2px] border font-mono settings-note ${cls}" title="${esc(
                  a.required
                    ? L('Required retail archive', '核心必需文件', 'Erforderliches Spielarchiv', 'ไฟล์หลักที่จำเป็นของเกม', 'Tệp lưu trữ bắt buộc')
                    : L('Optional music archive', '可选音乐文件', 'Optionales Musikarchiv', 'ไฟล์เพลงประกอบเสริม', 'Tệp nhạc nền tùy chọn')
                )}">${tag} ${esc(a.filename)}</span>`;
              })
              .join('')}
          </div>`
        : '';

    const locations = `
      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[#94bce6]">${esc(text('gameApp'))}</span>
          <div class="flex items-center gap-1.5">
            ${ctx.engine.isAppBundle ? `<span class="px-1.5 py-0.5 rounded-[2px] font-mono settings-note bg-[#0e2340] text-[#84b8ee]">${esc(L('macOS .app', 'macOS 应用包', 'macOS .app', 'แอป macOS', 'macOS .app'))}</span>` : ''}
          </div>
        </div>
        <div class="flex gap-2">
          <input id="acc-vera-bin" aria-label="${esc(text('gameApp'))}" value="${esc(ctx.engine.rejectedVeraBin || ctx.engine.veraBin || '')}" aria-invalid="${rejected}" aria-errormessage="acc-program-hint" placeholder="${navigator.platform.startsWith('Win') ? 'vera20k.exe' : 'VERA20k'}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-bin" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกไฟล์…', 'Chọn…'))}</button>
        </div>
        <p id="acc-program-hint" role="alert" class="text-[#ffcf82]" ${rejected ? '' : 'hidden'}>${esc(text('chooseGameExe'))}</p>
      </div>

      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="text-[#94bce6]">${esc(text('gameFiles'))}</span>
        </div>
        <div class="flex gap-2">
          <input id="acc-ra2-dir" aria-label="${esc(text('gameFiles'))}" value="${esc(ctx.engine.ra2Dir || '')}" placeholder="Yuri’s Revenge" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-ra2" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกโฟลเดอร์…', 'Chọn…'))}</button>
        </div>
        ${ctx.engine.ra2Dir && !gameFilesReady(ctx.engine) ? archivesHtml : ''}
      </div>
    `;
    const status = ready ? '✓ ' + text('ready') + (ctx.engine.versionStr ? ' · ' + ctx.shortVersionLabel() : '')
      : rejected ? text('checkFailed')
      : !ctx.engine.veraBin ? text('gameApp') + ' · ' + text('missing') : text('chooseFolder');
    const installTabHtml = `
      <div class="recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2">
        <span id="acc-install-status" class="${ready ? 'text-[#5ef0a2]' : 'text-[#96bce6]'}">${esc(status)}</span>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="acc-reprobe" class="btn-steel h-7 px-2.5 rounded-[2px] cursor-pointer">${esc(text('checkFiles'))}</button>
          <button id="acc-autodetect" class="btn-steel h-7 px-2.5 rounded-[2px] cursor-pointer">${esc(L('Auto-Detect', '自动检测', 'Auto-Erkennung', 'ตรวจหาอัตโนมัติ', 'Tự động dò'))}</button>
        </div>
      </div>
      ${ready
        ? `<details class="settings-extra">
            <summary>${esc(text('locations'))}</summary>
            <div class="space-y-3 pb-2">${locations}</div>
          </details>`
        : locations}
      <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer pt-0.5">
        <input id="acc-hide-on-launch" type="checkbox" ${ctx.engine.hideOnLaunch ? 'checked' : ''} class="accent-[#3698ff]" />
        <span>${esc(L('Hide launcher window while game runs', '游戏运行时自动隐藏启动器窗口', 'Launcher-Fenster ausblenden, während das Spiel läuft', 'ซ่อนหน้าต่างลอนเชอร์ขณะกำลังเล่นเกม', 'Ẩn cửa sổ trình khởi chạy khi trò chơi đang chạy'))}</span>
      </label>
      <details class="settings-extra">
        <summary>${esc(text('folders'))}</summary>
        <div class="space-y-3 pb-2">
      <div class="space-y-1.5">
        <span class="text-[#94bce6]">${esc(L('Custom Maps Folder (Optional)', '自定义地图目录（可选）', 'Eigener Kartenordner (Optional)', 'โฟลเดอร์แผนที่กำหนดเอง (ไม่บังคับ)', 'Thư mục bản đồ riêng (Tùy chọn)'))}</span>
        <div class="flex gap-2">
          <input id="acc-custom-maps" value="${esc(ctx.engine.customMapsDir || '')}" placeholder="${esc(dataDir ? joinSubdir(dataDir, 'Maps') : '')}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
          <button id="acc-pick-maps" class="btn-steel h-8 px-3 rounded-[2px] cursor-pointer shrink-0">${esc(L('Browse…', '浏览…', 'Durchsuchen…', 'เลือกโฟลเดอร์…', 'Chọn…'))}</button>
        </div>
      </div>
      ${
        ctx.isTauri && (dataDir || modsDir || ctx.engine.ra2Dir)
          ? `<div class="space-y-1.5">
              <span class="text-[#94bce6]">${esc(L('Reveal Folders', '在文件管理器中打开目录', 'Ordner anzeigen', 'เปิดโฟลเดอร์ในระบบ', 'Mở thư mục'))}</span>
              <div class="flex flex-wrap gap-1.5">
                ${dataDir ? `<button data-open-dir="${esc(dataDir)}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('VERA20k Data', 'VERA 数据目录', 'VERA20k-Daten', 'ข้อมูล VERA20k', 'Dữ liệu VERA20k'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'Maps'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('Maps', '地图 Maps', 'Karten', 'แผนที่ Maps', 'Bản đồ Maps'))}</button>` : ''}
                ${modsDir ? `<button data-open-dir="${esc(modsDir)}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('Mods', '模组 Mods', 'Mods', 'ม็อด Mods', 'Bản Mod'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'replays'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('Replays', '录像 Replays', 'Replays', 'รีเพลย์', 'Phát lại'))}</button>` : ''}
                ${dataDir ? `<button data-open-dir="${esc(joinSubdir(dataDir, 'logs'))}" data-create-dir="1" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('Logs', '日志 Logs', 'Protokolle', 'บันทึก Logs', 'Nhật ký Logs'))}</button>` : ''}
                ${ctx.engine.ra2Dir ? `<button data-open-dir="${esc(ctx.engine.ra2Dir)}" data-create-dir="0" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note cursor-pointer">${esc(L('RA2 Folder', '原版 RA2 目录', 'RA2-Ordner', 'โฟลเดอร์ RA2', 'Thư mục RA2'))}</button>` : ''}
              </div>
            </div>`
          : ''
      }
        </div>
      </details>
      <details class="settings-extra">
        <summary>${esc(text('filesAndServer'))}</summary>
      ${gameFilesReady(ctx.engine) ? archivesHtml : ''}
      <div class="space-y-1.5">
        <span class="text-[#94bce6]">${esc(L('Online Lobby Server URL (Protocol v4)', '在线大厅服务器地址 (Protocol v4)', 'Online-Lobby-Server-URL (Protokoll v4)', 'URL เซิร์ฟเวอร์ล็อบบี้ออนไลน์ (โปรโตคอล v4)', 'Địa chỉ máy chủ sảnh trực tuyến (Giao thức v4)'))}</span>
        <input id="acc-lobby-url" value="${esc(ctx.online.lobbyUrl)}" placeholder="https://lobby.vera20k.org" class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono text-xs" />
      </div>
      </details>
    `;

    const engineTabHtml = `
      <div class="recessed-panel rounded-[2px] p-3 flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="font-semibold text-white">${esc(text('presets'))}</div>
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
        <div class="settings-note font-bold uppercase tracking-wider text-[#84c0f8]">${esc(gameText(ctx.lang, 'Display'))}</div>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-extra-anim" type="checkbox" ${es.extraAnimations ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white" title="extra_animations">${esc(L('Extra Animations', '额外动画特效', 'Zusätzliche Animationen', 'เอฟเฟกต์แอนิเมชันเสริม', 'Hiệu ứng hoạt ảnh phụ'))}</div>
            <div class="settings-note text-[#8ab2dc]">${esc(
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
            <div class="font-semibold text-white" title="translucent_fog">${esc(L('Translucent Fog of War', '半透明战争迷雾', 'Halbtransparenter Kriegsnebel', 'หมอกสงครามแบบโปร่งแสง', 'Sương mù chiến tranh bán trong suốt'))}</div>
            <div class="settings-note text-[#8ab2dc]">${esc(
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
            <div class="font-semibold text-white" title="high_terrain_building_lift">${esc(L('High-Terrain Building Lift', '高地建筑对齐修正', 'Hochland-Gebäudeausrichtung', 'จัดแนวอาคารบนพื้นที่สูง', 'Căn chỉnh công trình trên đồi cao'))}</div>
            <div class="settings-note text-[#8ab2dc]">${esc(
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
        <div class="settings-note font-bold uppercase tracking-wider text-[#84c0f8]">${esc(gameText(ctx.lang, 'Gameplay'))}</div>
        <label class="recessed-panel rounded-[2px] p-2.5 flex items-start gap-2.5 cursor-pointer">
          <input id="es-pause-focus" type="checkbox" ${es.pauseOnFocusLoss ? 'checked' : ''} class="mt-0.5 accent-[#3698ff]" />
          <div>
            <div class="font-semibold text-white" title="pause_on_focus_loss">${esc(L('Pause on Focus Loss', '切换窗口时暂停游戏', 'Bei Fokusverlust pausieren', 'หยุดเกมชั่วคราวเมื่อสลับหน้าต่าง', 'Tạm dừng khi chuyển cửa sổ'))}</div>
            <div class="settings-note text-[#8ab2dc]">${esc(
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
            <span class="font-semibold text-white" title="input_delay_ticks">${esc(L('Input Delay Ticks', '指令输入缓冲帧', 'Eingabeverzögerung (Ticks)', 'เฟรมหน่วงคำสั่งควบคุม', 'Độ trễ khung lệnh (Ticks)'))}</span>
            <span id="es-delay-val" class="font-mono text-[#78c6ff]">${es.inputDelayTicks} ${esc(L('ticks', '帧', 'Ticks', 'ติก', 'tick'))}</span>
          </div>
          <input id="es-input-delay" type="range" min="0" max="30" step="1" value="${es.inputDelayTicks}" class="w-full accent-[#3698ff] cursor-pointer" />
          <div class="flex items-center justify-between settings-note text-[#8ab2dc]">
            <span>0 (${esc(L('Instant / Solo', '零延迟/单机', 'Sofort / Solo', 'ทันที / เล่นคนเดียว', 'Tức thì / Đơn'))})</span>
            <span>15 (${esc(L('Retail Default', '原版默认', 'Originalstandard', 'ค่าเดิมต้นฉบับ', 'Mặc định bản gốc'))})</span>
            <span>30</span>
          </div>
        </div>
      </div>

    `;

    const currentLangOpt = UI_LANG_OPTIONS.find((o) => o.code === ctx.lang) ?? UI_LANG_OPTIONS[0];

    const launcherPages = [
      ['appearance', text('appearance')], ['music', text('music')], ['alerts', text('alerts')],
      ['updates', text('updates')], ['discord', 'Discord'],
    ];
    const discordError = () => ctx.engine.discordRpcEnabled ? ctx.discordStatus?.lastError || '' : '';
    const discordBadge = () => `<span class="px-1.5 py-0.5 rounded-[2px] font-mono settings-note ${
              !ctx.engine.discordRpcEnabled
                ? 'bg-[#1a2234] text-[#8eaad0]'
                : ctx.discordStatus?.connected
                  ? 'bg-[#0c3120] border border-[#34d399]/40 text-[#6ee7b7]'
                  : ctx.discordStatus?.hasAppId === false
                    ? 'bg-[#3a2508] border border-[#f59e0b]/50 text-[#fcd34d]'
                    : 'bg-[#0e2340] text-[#8ab2dc]'
            }">${esc(
              !ctx.engine.discordRpcEnabled
                ? L('Off', '已关闭', 'Aus', 'ปิด', 'Tắt')
                : ctx.discordStatus?.connected
                  ? L('Connected ✓', '已连接 Discord ✓', 'Verbunden ✓', 'เชื่อมต่อแล้ว ✓', 'Đã kết nối ✓')
                  : ctx.discordStatus?.hasAppId === false
                    ? L('App ID needed', '需填写 App ID', 'App-ID fehlt', 'ต้องใส่ App ID', 'Cần App ID')
                    : L('Discord not running', '未检测到 Discord', 'Discord läuft nicht', 'ยังไม่ได้เปิด Discord', 'Chưa mở Discord')
            )}</span>`;
    const launcherTabHtml = `
      <div class="launcher-layout">
        <nav class="launcher-index" aria-label="${esc(text('launcher'))}">
          ${launcherPages.map(([id, label]) => `<button type="button" data-launcher-page="${id}" aria-current="${id === launcherPage ? 'page' : 'false'}">${esc(label)}</button>`).join('')}
        </nav>
        <div class="launcher-pages">
          <section data-launcher-panel="appearance">
            <details class="launcher-locales">
              <summary>
          <div class="font-semibold text-white">${esc(L('Display Language', '界面语言 / Display Language', 'Anzeigesprache', 'ภาษาที่แสดง', 'Ngôn ngữ hiển thị'))}</div>
                <span>${renderFlagSvg(uiLangFlagCode(ctx.lang), { width: 18, height: 12 })}${esc(currentLangOpt.nativeLabel)}</span>
              </summary>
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
            </details>
      <div class="space-y-2">
        <div class="text-[#94bce6] font-semibold">${esc(text('scale'))}</div>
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
      <div class="space-y-2">
        <div class="text-[#94bce6] font-semibold">${esc(text('background'))}</div>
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
            <button title="${esc(title + ' · ' + sub)}" aria-pressed="${ctx.engine.backdropMode === mode}" data-backdrop-mode="${mode}" class="p-2.5 rounded-[3px] text-left cursor-pointer border transition ${
              ctx.engine.backdropMode === mode
                ? 'bg-[#123361]/85 border-[#64bcff] text-white'
                : 'recessed-panel border-[#52a0f2]/25 text-[#9bc0e6] hover:border-[#64bcff]/60'
            }">
              <span>${esc(text(mode === 'full' ? 'animated' : mode === 'low-power' ? 'economy' : 'still'))}</span>
            </button>
          `
            )
            .join('')}
        </div>
      </div>
        <label class="mode-check">
          <input id="ln-pause-in-game" type="checkbox" ${ctx.engine.pauseBackdropInGame ? 'checked' : ''} />
          ${esc(text('pauseEarth'))}
        </label>
          </section>
          <section data-launcher-panel="music">
      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white flex items-center flex-wrap gap-2">
              <span>${esc(L('Main Menu Music', '主菜单背景音乐', 'Hauptmenü-Musik', 'เพลงประกอบเมนูหลัก', 'Nhạc Nền Menu Chính'))}</span>
              <span id="ln-music-track-badge" class="px-1.5 py-0.5 rounded-[2px] font-mono settings-note bg-[#0a1d38] border border-[#52a0f2]/35 text-[#8cc8ff]">${esc(`${musicTrackState.index + 1}/${musicTrackState.total} · ${musicTrackState.track.title}`)}</span>
            </div>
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

        <div class="space-y-1.5 pt-1 border-t border-[#52a0f2]/15">
          <div class="flex items-center justify-between">
            <span class="text-[#c8e4ff]">${esc(L('Music Volume', '背景音乐音量', 'Musiklautstärke', 'ระดับเสียงเพลง', 'Âm lượng nhạc'))}</span>
            <span id="ln-music-vol-val" class="font-mono text-[#78c6ff]">${clampMenuMusicVolume(ctx.engine.menuMusicVolume)}%</span>
          </div>
          <input id="ln-music-vol" type="range" min="0" max="100" step="5" value="${clampMenuMusicVolume(ctx.engine.menuMusicVolume)}" aria-label="${esc(L('Music Volume', '背景音乐音量', 'Musiklautstärke', 'ระดับเสียงเพลง', 'Âm lượng nhạc'))}" class="w-full accent-[#3698ff] cursor-pointer" />
        </div>
        <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/15">
          <div id="ln-music-track-pills" class="flex items-center flex-wrap gap-1.5 min-w-0">
            ${renderMenuMusicTrackPillsHtml(musicTrackState.tracks, musicTrackState.index)}
          </div>
          <button id="ln-music-next" type="button" class="btn-steel h-6 px-2 rounded-[2px] settings-note font-semibold cursor-pointer shrink-0">${esc(
            L('Next', '下一首', 'Weiter', 'ถัดไป', 'Tiếp')
          )}</button>
        </div>

        <div id="ln-music-track-credit-row" class="settings-note text-[#7ca5cf] flex items-center flex-wrap gap-x-1.5 gap-y-0.5" ${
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
          <span class="settings-note">${esc(
            L(
              'Include bonus rock/metal themes (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              '启用额外工业 / 金属配乐（Circuits & Anemo — Alexander Nakarada，CC BY 4.0）',
              'Zusätzliche Rock-/Metal-Themen aktivieren (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              'เปิดเพลงโบนัสแนวร็อก/เมทัล (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)',
              'Bật thêm nhạc nền rock/metal (Circuits & Anemo — Alexander Nakarada, CC BY 4.0)'
            )
          )}</span>
        </label>
      </div>
          </section>
          <section data-launcher-panel="alerts">
      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Lobby Audio Cues & Desktop Alerts', '大厅提示音与后台桌面提醒', 'Lobby-Signaltöne & Desktop-Hinweise', 'เสียงแจ้งเตือนล็อบบี้ & การแจ้งเตือนเดสก์ท็อป', 'Âm Báo Sảnh & Cảnh Báo Màn Hình'))}</div>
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
              <span title="${esc(
                L(
                  'Subtle button click sounds (soft feather tick when pressing UI controls)',
                  '按钮轻柔点击音效（点击界面控件时播放细微轻触音）',
                  'Dezente Klickgeräusche für Schaltflächen (sanfter Tick beim Klicken)',
                  'เสียงคลิกปุ่มแบบนุ่มนวลเมื่อกดปุ่มและตัวควบคุมต่าง ๆ',
                  'Âm nhấn nút nhẹ nhàng khi thao tác trên giao diện'
                )
              )}">${esc(text('clickSounds'))}</span>
            </label>
            <button id="ln-ui-click-test" data-ui-click-silent="1" type="button" class="btn-steel h-6 px-2 rounded-[2px] settings-note font-mono font-semibold cursor-pointer shrink-0" title="${esc(
              L('Preview button click sound', '试听按钮点击音效', 'Klickgeräusch testen', 'ทดสอบเสียงคลิกปุ่ม', 'Nghe thử âm nhấn nút')
            )}">▶ ${esc(L('Test', '试听', 'Test', 'ทดสอบ', 'Thử'))}</button>
          </div>
          <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer">
            <input id="ln-audio-unfocused" type="checkbox" ${ctx.engine.audioCuesOnlyWhenUnfocused ? 'checked' : ''} class="accent-[#3698ff]" />
              <span title="${esc(
              L(
                'Only play audio cues when the launcher is unfocused or minimized',
                '仅在启动器处于后台 / 最小化时播放提示音',
                'Signaltöne nur abspielen, wenn der Launcher im Hintergrund oder minimiert ist',
                'เล่นเสียงแจ้งเตือนเฉพาะเมื่อลอนเชอร์อยู่เบื้องหลังหรือถูกย่อหน้าต่าง',
                'Chỉ phát âm báo khi cửa sổ trình khởi chạy ở nền hoặc thu nhỏ'
              )
            )}">${esc(text('backgroundAlerts'))}</span>
          </label>
          <div class="flex items-center justify-between gap-2">
            <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer min-w-0 flex-1">
              <input id="ln-desktop-alerts" type="checkbox" ${ctx.engine.desktopAlertsEnabled ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
              <span title="${esc(
                L(
                  'Flash taskbar / bounce dock icon when unfocused (+ OS notification banners if allowed)',
                  '后台时闪烁任务栏 / 跳动程序坞图标（授权后同时显示系统横幅通知）',
                  'Taskleiste blinken / Dock-Symbol hüpfen lassen im Hintergrund (+ System-Banner falls erlaubt)',
                  'กะพริบแถบงาน / เด้งไอคอน Dock เมื่ออยู่เบื้องหลัง (พร้อมแบนเนอร์ระบบหากอนุญาต)',
                  'Nháy thanh tác vụ / nảy biểu tượng Dock khi ở nền (kèm thông báo hệ thống nếu cho phép)'
                )
              )}">${esc(text('desktopAlerts'))}</span>
            </label>
            ${
              typeof window !== 'undefined' &&
              typeof window.Notification === 'function' &&
              window.Notification.permission === 'default'
                ? `<button id="ln-enable-banners" type="button" class="btn-steel h-6 px-2 rounded-[2px] settings-note font-semibold cursor-pointer shrink-0">${esc(
                    L('Allow Banners', '启用横幅', 'Banner erlauben', 'อนุญาตแบนเนอร์', 'Cho phép thông báo')
                  )}</button>`
                : ''
            }
          </div>
        </div>

        <details class="settings-extra">
          <summary>${esc(text('events'))}</summary>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5 pt-1.5 border-t border-[#52a0f2]/15">
          ${AUDIO_CUE_ORDER.map((kind) => {
            const { label, desc } = getAudioCueLabel(kind, ctx.lang);
            const checked = ctx.engine.audioCueEvents[kind];
            return `
              <div class="flex items-center justify-between gap-2 px-2 py-1.5 rounded-[2px] bg-[#061224]/70 border border-[#52a0f2]/15" title="${esc(desc)}">
                <label class="flex items-center gap-2 settings-note text-[#d4ebff] cursor-pointer min-w-0 flex-1">
                  <input data-audio-event="${kind}" type="checkbox" ${checked ? 'checked' : ''} class="accent-[#3698ff] shrink-0" />
                  <span class="truncate">${esc(label)}</span>
                </label>
                <button data-audio-test="${kind}" type="button" class="btn-steel h-6 px-2 rounded-[2px] settings-note font-mono font-semibold cursor-pointer shrink-0" title="${esc(
                  L('Preview audio cue', '试听提示音', 'Signalton testen', 'ทดสอบเสียงแจ้งเตือน', 'Nghe thử âm báo')
                )}">▶ ${esc(L('Test', '试听', 'Test', 'ทดสอบ', 'Thử'))}</button>
              </div>
            `;
          }).join('')}
        </div>
        </details>
      </div>
          </section>
          <section data-launcher-panel="updates">
      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Engine & Launcher Updates', '引擎与启动器更新', 'Engine- & Launcher-Updates', 'อัปเดตเอนจิน & ลอนเชอร์', 'Cập Nhật Engine & Launcher'))}</div>
            <div class="settings-note ${ctx.hasPendingUpdate ? 'text-[#fcd34d]' : 'text-[#8ab2dc]'}">${esc(ctx.updateSummary)}</div>
          </div>
          <button id="ln-check-updates" class="${ctx.hasPendingUpdate ? 'btn-amber' : 'btn-steel'} h-7 px-3 rounded-[2px] font-semibold cursor-pointer shrink-0">${esc(
            L('Check for Updates', '检查更新', 'Nach Updates suchen', 'ตรวจหาอัปเดต', 'Kiểm tra cập nhật')
          )}</button>
        </div>
        <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer pt-1 border-t border-[#52a0f2]/15">
          <input id="ln-auto-updates" type="checkbox" ${ctx.engine.autoCheckUpdates ? 'checked' : ''} class="accent-[#3698ff]" />
          <span class="settings-note">${esc(L('Check for updates automatically on startup', '启动时自动静默检查新版本', 'Beim Start automatisch nach Updates suchen', 'ตรวจหาอัปเดตอัตโนมัติเมื่อเปิดลอนเชอร์', 'Tự động kiểm tra bản mới khi khởi động'))}</span>
        </label>
        <label class="flex items-start gap-2 text-[#c8e4ff] cursor-pointer">
          <input id="ln-launcher-counts" type="checkbox" ${ctx.engine.shareLauncherCounts ? 'checked' : ''} class="accent-[#3698ff] mt-1" />
          <span class="settings-note">${esc(L(
            'Share launcher opens, update outcomes and online game exit types with VERA20k. Optional. No account or device ID is sent.',
            '自愿向 VERA20k 分享启动器打开、更新结果及在线游戏退出类型。不含账号或设备标识。',
            'Launcher-Starts, Update-Ergebnisse und die Art des Online-Spielendes mit VERA20k teilen. Freiwillig, ohne Konto- oder Gerätekennung.',
            'เลือกแชร์การเปิดลอนเชอร์ ผลการอัปเดต และประเภทการออกจากเกมออนไลน์กับ VERA20k ไม่มีรหัสบัญชีหรืออุปกรณ์',
            'Tùy chọn chia sẻ lượt mở, kết quả cập nhật và kiểu thoát trò chơi trực tuyến với VERA20k. Không gửi ID tài khoản hay thiết bị.'
          ))}</span>
        </label>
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
          </section>
          <section data-launcher-panel="discord">
      <div class="recessed-panel rounded-[2px] p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <div>
            <div class="font-semibold text-white">${esc(L('Discord Rich Presence & Community', 'Discord 状态同步与社区', 'Discord Rich Presence & Community', 'สถานะ Discord & ชุมชนผู้เล่น', 'Trạng Thái Discord & Cộng Đồng'))}</div>
            <div class="settings-note text-[#8ab2dc] font-mono">${esc(ctx.discordPreview)}</div>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <span data-discord-status>${discordBadge()}</span>
            <button id="ln-join-discord" class="btn-steel h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer">${esc(
              L('Join Discord', '加入 Discord', 'Discord beitreten', 'เข้าร่วม Discord', 'Vào Discord')
            )}</button>
          </div>
        </div>
        <label class="flex items-center gap-2 text-[#c8e4ff] cursor-pointer pt-1 border-t border-[#52a0f2]/15">
          <input id="ln-discord-rpc" type="checkbox" ${ctx.engine.discordRpcEnabled ? 'checked' : ''} class="accent-[#3698ff]" />
          <span class="settings-note">${esc(
            L(
              'Show launcher, lobby and Quick Match activity on Discord. In-game activity has its own setting.',
              '在 Discord 显示启动器、大厅和快速匹配状态。游戏内状态可单独设置。',
              'Launcher, Lobby und Schnellsuche in Discord anzeigen. Im Spiel gilt eine eigene Einstellung.',
              'แสดงสถานะตัวเปิดเกม ห้อง และคิวจับคู่ด่วนใน Discord ตั้งค่าสถานะในเกมแยกได้',
              'Hiện trình khởi chạy, phòng và hàng chờ Đấu Nhanh trên Discord. Trong game có cài đặt riêng.'
            )
          )}</span>
        </label>
        <details class="settings-extra" ${ctx.engine.discordRpcEnabled && ctx.discordStatus?.hasAppId === false ? 'open' : ''}>
          <summary>${esc(text('advanced'))}</summary>
        <div class="flex items-center gap-2">
          <input id="ln-discord-app-id" value="${esc(ctx.engine.discordAppId || '')}" placeholder="${esc(
            L(
              'Optional Discord App ID (defaults to VERA20K)',
              'Discord 应用 ID（可选，默认为 VERA20K）',
              'Optionale Discord-App-ID (Standard VERA20K)',
              'Discord App ID (ไม่บังคับ ค่าเริ่มต้น VERA20K)',
              'Discord App ID (tùy chọn, mặc định VERA20K)'
            )
          )}" class="sc-input flex-1 h-7 px-2 rounded-[2px] font-mono settings-note" />
          <button id="ln-discord-apply" class="btn-steel h-7 px-2.5 rounded-[2px] settings-note font-semibold cursor-pointer shrink-0">${esc(
            L('Apply', '应用', 'Anwenden', 'ใช้งาน', 'Áp dụng')
          )}</button>
        </div>
        </details>
        <div data-discord-error class="settings-note text-[#fbbf24] empty:hidden">${esc(discordError())}</div>
      </div>
          </section>
        </div>
      </div>
    `;

    const root = ctx.openModal(`
      <div role="dialog" aria-modal="true" aria-label="${esc(text('settings'))}" class="glass-modal settings-dialog rounded-[4px] flex flex-col overflow-hidden">
        <div class="settings-head">
          <div class="control-center-tabs flex items-center gap-1">
            ${tabBtn('game', gameText(ctx.lang, 'Game Options'))}
            ${tabBtn('launcher', text('launcher'))}
            ${tabBtn('install', text('setup'))}
            ${tabBtn('engine', text('advanced'))}
          </div>
          <button id="acc-close" type="button" aria-label="${esc(I18N[ctx.lang].modals.close)}">✕</button>
        </div>

        ${activeTab === 'game' ? '<div data-game-options></div>' : `
        <div class="settings-body" data-settings-body="${activeTab}">
          ${activeTab === 'install' ? installTabHtml : activeTab === 'engine' ? engineTabHtml : launcherTabHtml}
        </div>

        <div class="settings-foot">
          ${activeTab === 'install' ? `<button id="acc-launch-direct" class="mode-link">${esc(text('openMenu'))} ↗</button>` : ''}
          <button id="acc-save-close" class="btn-amber h-8 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
            L('Save & Close', '保存并关闭', 'Speichern & Schließen', 'บันทึก & ปิด', 'Lưu & Đóng')
          )}</button>
        </div>`}
      </div>
    `);
    if (activeTab === 'launcher') {
      const tabs = root.querySelectorAll<HTMLButtonElement>('[data-launcher-page]');
      const panels = root.querySelectorAll<HTMLElement>('[data-launcher-panel]');
      const select = (page: string) => {
        launcherPage = page;
        for (const tab of tabs) tab.setAttribute('aria-current', tab.dataset.launcherPage === page ? 'page' : 'false');
        for (const panel of panels) panel.hidden = panel.dataset.launcherPanel !== page;
        root.querySelector('.launcher-pages')!.scrollTop = 0;
        if (page === 'discord' && ctx.isTauri && ctx.engine.discordRpcEnabled) {
          const badge = root.querySelector<HTMLElement>('[data-discord-status]')!;
          const error = root.querySelector<HTMLElement>('[data-discord-error]')!;
          void ctx.refreshDiscordStatus().then(() => {
            if (closed || !badge.isConnected) return;
            badge.innerHTML = discordBadge();
            error.textContent = discordError();
          });
        }
      };
      for (const tab of tabs) tab.onclick = () => select(tab.dataset.launcherPage!);
      select(launcherPage);
    }

    root.querySelectorAll<HTMLInputElement>('input[type=range]').forEach((slider) => {
      syncRangeFill(slider);
      slider.addEventListener('input', () => syncRangeFill(slider));
    });
    const gameHost = root.querySelector<HTMLElement>('[data-game-options]');
    const openInstall = () => { activeTab = 'install'; render(); };
    const game = gameHost && ctx.isTauri && ctx.engine.veraBin && ctx.engine.ra2Dir
      ? mountGameOptions(gameHost, {
          target: { veraBin: ctx.engine.veraBin, ra2Dir: ctx.engine.ra2Dir, modFolder: ctx.activeMod, lang: ctx.lang },
          running: Boolean(ctx.engine.running),
          onMode: ctx.openMode,
          onProfile: (target, snapshot) => {
            acceptMatchDefaults(target, snapshot);
            ctx.renderAll();
          },
          refreshRules: ctx.refreshGameRules,
          onSetup: openInstall,
        })
      : null;
    if (gameHost && !game) {
      const setup = document.createElement('button');
      setup.className = 'btn-cobalt go-setup';
      setup.textContent = L('Choose a game installation', '选择游戏安装路径', 'Spielinstallation wählen');
      setup.onclick = openInstall;
      gameHost.append(setup);
    }
    if (game) {
      const dismiss = root.onclick;
      root.onclick = e => {
        if (e.target === root && game.canLeave()) dismiss?.call(root, e);
      };
    }

    const binEl = root.querySelector<HTMLInputElement>('#acc-vera-bin');
    const installStatus = root.querySelector<HTMLElement>('#acc-install-status');
    binEl?.addEventListener('input', () => {
      const path = binEl.value.trim();
      const wrongName = Boolean(path && !hasGameFilename(path));
      binEl.setAttribute('aria-invalid', String(wrongName));
      root.querySelector<HTMLElement>('#acc-program-hint')!.hidden = !wrongName;
      if (installStatus) {
        installStatus.textContent = wrongName ? text('checkFailed') : text('gameApp');
        installStatus.className = 'text-[#96bce6]';
      }
    });

    const syncInstallInputs = (action: 'edit' | 'check' | 'replace' = 'edit') => {
      const ra2El = root.querySelector('#acc-ra2-dir') as HTMLInputElement | null;
      const mapsEl = root.querySelector('#acc-custom-maps') as HTMLInputElement | null;
      const hideEl = root.querySelector('#acc-hide-on-launch') as HTMLInputElement | null;
      const urlEl = root.querySelector('#acc-lobby-url') as HTMLInputElement | null;
      if (ra2El && ra2El.value.trim() !== (ctx.engine.ra2Dir ?? '')) {
        ctx.engine.ra2Dir = ra2El.value.trim() || null;
        ctx.engine.ra2Valid = false;
        ctx.engine.retailArchives = [];
      }
      if (mapsEl) ctx.engine.customMapsDir = mapsEl.value.trim() || null;
      if (hideEl) ctx.engine.hideOnLaunch = hideEl.checked;
      if (urlEl) {
        ctx.onLobbyUrlChange(urlEl.value.trim().replace(/\/+$/, '') || 'https://lobby.vera20k.org');
      }
      ctx.clearHdPreviewFailed();
      if (!binEl || action === 'replace') return;
      const path = binEl.value.trim() || null;
      const unchanged = path === (ctx.engine.rejectedVeraBin ?? ctx.engine.veraBin);
      if (unchanged && !(action === 'check' && path && windowsProgram(path))) return;
      if (installStatus) installStatus.textContent = text('check');
      const current = () => !closed && binEl.isConnected && (binEl.value.trim() || null) === path;
      return selectGameProgram(path, current).then(accepted => {
        if (accepted === undefined || !current()) return false;
        if (!accepted) {
          ctx.renderAll();
          render();
          root.querySelector<HTMLInputElement>('#acc-vera-bin')?.focus();
        }
        return accepted;
      });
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
      btn.onclick = async () => {
        if (activeTab === btn.dataset.settingsTab) return;
        if (game && !game.canLeave()) return;
        if (activeTab === 'install') {
          const validation = syncInstallInputs();
          if (validation && !await validation) return;
          if (!ctx.engine.ra2Valid) void ctx.onValidateInstall();
        } else if (activeTab === 'launcher') void syncLauncherDiscordInputs();
        activeTab = btn.dataset.settingsTab as SettingsTab;
        render();
      };
    });

    root.querySelector('#acc-close')?.addEventListener('click', () => {
      if (game && !game.canLeave()) return;
      closed = true;
      ctx.closeModal();
    });

    // Install tab bindings
    root.querySelector('#acc-hide-on-launch')?.addEventListener('change', (e) => {
      ctx.engine.hideOnLaunch = (e.target as HTMLInputElement).checked;
      void ctx.persistConfig();
    });
    root.querySelector('#acc-pick-bin')?.addEventListener('click', async () => {
      syncInstallInputs('replace');
      await ctx.onPickBin();
      if (!closed && binEl?.isConnected) render();
    });
    root.querySelector('#acc-pick-ra2')?.addEventListener('click', async () => {
      const validation = syncInstallInputs();
      if (validation && !await validation) return;
      await ctx.onPickRa2();
      if (!closed && binEl?.isConnected) render();
    });
    root.querySelector('#acc-pick-maps')?.addEventListener('click', async () => {
      const validation = syncInstallInputs();
      if (validation && !await validation) return;
      await ctx.onPickCustomMaps();
      if (!closed && binEl?.isConnected) render();
    });
    root.querySelector('#acc-reprobe')?.addEventListener('click', async e => {
      const button = e.currentTarget as HTMLButtonElement;
      const validation = syncInstallInputs('check');
      if (validation && !await validation) return;
      button.disabled = true;
      await ctx.persistConfig();
      await Promise.all([ctx.onValidateInstall(), ctx.refreshEngineProbe(false)]);
      void ctx.refreshLocalCatalogs();
      if (!closed && button.isConnected) render();
    });
    root.querySelector('#acc-autodetect')?.addEventListener('click', async () => {
      const validation = syncInstallInputs();
      if (validation && !await validation) return;
      await ctx.onAutoDetect();
      if (!closed && binEl?.isConnected) render();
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
    root.querySelector('#ln-launcher-counts')?.addEventListener('change', (e) => {
      ctx.onToggleLauncherCounts((e.target as HTMLInputElement).checked);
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
      if (slider) {
        slider.value = String(vol);
        syncRangeFill(slider);
      }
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
        if (slider) {
          slider.value = String(DEFAULT_MENU_MUSIC_VOLUME);
          syncRangeFill(slider);
        }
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
    const finish = async (launch: boolean) => {
      if (activeTab === 'install') {
        const validation = syncInstallInputs('check');
        if (validation && !await validation) return;
      } else {
        if (activeTab === 'launcher') await syncLauncherDiscordInputs();
        ctx.clearHdPreviewFailed();
      }
      closed = true;
      await ctx.persistConfig();
      ctx.closeModal();
      if (launch) {
        void ctx.triggerRealDirectLaunch();
        return;
      }
      ctx.renderAll();
      void ctx.refreshEngineProbe(true);
      void ctx.refreshLocalCatalogs();
      ctx.onAfterSave?.();
    };
    root.querySelector('#acc-launch-direct')?.addEventListener('click', () => void finish(true));
    root.querySelector('#acc-save-close')?.addEventListener('click', () => void finish(false));
  };

  render();
}
