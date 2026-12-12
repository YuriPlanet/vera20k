import { isTauriRuntime, stopRunningEngine } from '../backend/tauriBridge';
import type { AchievementSummary, EvaluatedAchievement } from '../features/achievementBadges';
import { clampAudioVolume } from '../features/audioCues';
import { renderFlagSvg, resolveChatLangFlagCode, uiLangFlagCode } from '../features/flags';
import { computeLiveHudModel } from '../features/liveHudAndQm';
import { rankBadgeLabel, renderRankBadgeSvg, resolveRankBadge } from '../features/rankBadges';
import { CHAT_TRANSLATION_LANGUAGES, normalizeTranslateLang } from '../features/rmgAndChat';
import type { SettingsTab } from '../features/settingsModal';
import { playText } from '../features/playText';
import {
  DEFAULT_UI_LANG,
  UI_LANG_OPTIONS,
  normalizeUiLang,
  type UiLang,
} from '../i18n/translations';
import { MAPS } from '../state/catalog';
import { currentAvatarUrl, persistConfig } from '../state/persistence';
import { L, esc, hasActiveRoom, isLiveOnline, mapText, state, tr } from '../state/store';
import { pickLongestLabel, resolveEventElement, showToast, wireOncePerElement } from '../ui/dom';
import { getActiveRoomMapPreview } from '../ui/mapPreviews';
import { localizeRoomTitle } from '../ui/rosterAndLobbyFormat';
import { renderChatHeaderIndicators } from './chatDrawers';

export interface PendingUpdateSummary {
  hasEngine: boolean;
  hasLauncher: boolean;
  hasAny: boolean;
  badgeLabel: string;
  summaryText: string;
}

export interface ChromeViewContext {
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  setSubTab: (id: string) => void;
  openActiveRoom: () => void;
  toggleQuickMatch: () => void;
  openAccountModal: (initialTab?: SettingsTab) => void;
  openUpdatesCenter: () => void;
  getPendingUpdateSummary: () => PendingUpdateSummary;
  getEvaluatedAchievements: () => { items: readonly EvaluatedAchievement[]; summary: AchievementSummary };
  renderMenuMusicButton: () => void;
  renderLaunchOverlay: () => void;
  isCreditsUiEnabled: () => boolean;
  openCreditsRoll: () => void;
  refreshCreditsLocale: () => void;
  syncOrbitViewActionsVisibility: () => void;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
}

const wiredPrimaryNavs = new WeakSet<Element>();
const wiredSubNavs = new WeakSet<Element>();
const wiredHudPills = new WeakSet<Element>();
let activeChromeCtx: ChromeViewContext | null = null;
let langMenuCleanup: (() => void) | null = null;

export function getSubTabsFor(
  section: string,
  getEvaluatedAchievements: ChromeViewContext['getEvaluatedAchievements']
): { id: string; label: string }[] {
  const s = tr().subNav;
  if (section === 'home') return [{ id: 'home', label: playText('home') }];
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

export function closeLangMenu(): void {
  if (langMenuCleanup) {
    langMenuCleanup();
    langMenuCleanup = null;
  }
  const existing = document.getElementById('lang-menu-popover');
  existing?.remove();
  const btn = document.getElementById('lang-toggle-btn');
  if (btn) btn.setAttribute('aria-expanded', 'false');
}

export function setUiLang(lang: UiLang, ctx: ChromeViewContext): void {
  const next = normalizeUiLang(lang) ?? DEFAULT_UI_LANG;
  closeLangMenu();
  const changedLang = state.lang !== next;
  const changedSaved = state.savedUiLang !== next;
  if (!changedLang && !changedSaved) return;
  state.lang = next;
  state.savedUiLang = next;
  document.documentElement.lang = state.lang;
  void persistConfig();
  if (!changedLang) return;
  ctx.renderAll();
  ctx.refreshCreditsLocale();
  if (
    isTauriRuntime() &&
    state.engine.veraBin &&
    (state.engine.ra2Dir || state.engine.liveProbeJson || state.engine.probing)
  ) {
    void ctx.refreshEngineProbe(true);
  }
}

export function toggleUiLang(ctx: ChromeViewContext): void {
  const order = UI_LANG_OPTIONS.map((o) => o.code);
  const idx = order.indexOf(state.lang);
  setUiLang(order[(idx + 1) % order.length], ctx);
}

export function toggleLangMenu(ctx: ChromeViewContext): void {
  const existing = document.getElementById('lang-menu-popover');
  if (existing) {
    closeLangMenu();
    return;
  }
  if (langMenuCleanup) {
    langMenuCleanup();
    langMenuCleanup = null;
  }
  const btn = document.getElementById('lang-toggle-btn');
  if (!btn) {
    toggleUiLang(ctx);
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
    'fixed z-50 glass-modal rounded-[4px] p-1 min-w-[216px] max-h-[min(72vh,460px)] overflow-y-auto border border-[#52a0f2]/50 shadow-[0_12px_32px_rgba(2,8,20,0.75)] flex flex-col gap-0.5';
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  const topPx = Math.min(Math.max(8, Math.round((rect.bottom || 56) + 6)), Math.max(8, vh - 320));
  const rawRight = Math.round(vw - (rect.right || vw - 160));
  const rightPx = Math.min(Math.max(8, rawRight), Math.max(8, vw - 224));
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
  menu.addEventListener('click', (ev) => {
    const btnEl = resolveEventElement(ev.target)?.closest<HTMLButtonElement>('[data-lang-choice]');
    if (!btnEl) return;
    ev.stopPropagation();
    const choice = btnEl.dataset.langChoice as UiLang | undefined;
    if (choice) setUiLang(choice, ctx);
    else closeLangMenu();
  });
  document.body.appendChild(menu);
  btn.setAttribute('aria-expanded', 'true');
  const activeItem = items.find((el) => el.dataset.langChoice === state.lang) || items[0];
  activeItem?.focus?.({ preventScroll: true });
  activeItem?.scrollIntoView?.({ block: 'nearest' });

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

export function togglePlanetView(ctx: ChromeViewContext): void {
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
  renderLiveActivityHud(ctx);
  ctx.syncOrbitViewActionsVisibility();
}

export function renderLiveActivityHud(ctx: ChromeViewContext): void {
  activeChromeCtx = ctx;
  const hud = document.getElementById('live-activity-hud');
  if (!hud) return;

  wireOncePerElement(hud, wiredHudPills, (el) => {
    el.addEventListener('click', (e) => {
      const target = resolveEventElement(e.target);
      if (!target || !activeChromeCtx) return;
      if (target.closest('#hud-pill-cancel-qm')) {
        activeChromeCtx.toggleQuickMatch();
        return;
      }
      if (target.closest('#hud-pill-jump-btn')) {
        if (el.dataset.hudKind === 'qm') {
          activeChromeCtx.setTopSection('multiplayer', 'quickmatch');
        } else {
          activeChromeCtx.openActiveRoom();
        }
      }
    });
  });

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
}

function patchTopCommanderAndPlayersTelemetry(): void {
  const t = tr();
  const topName = document.getElementById('top-player-name');
  if (topName) {
    topName.textContent = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
  }
  const topBadgeHost = document.getElementById('top-player-badge');
  const topRankSub = document.getElementById('top-player-rank-sub');
  const live = isLiveOnline();
  const isGuestLive = live && state.online.connected && state.user.isGuest;
  const isOfflineLive = live && !state.online.connected;
  const hasBadge = !live ? Boolean(state.user.badge) : state.online.connected && !state.user.isGuest && Boolean(state.user.badge);
  const myBadgeInfo = hasBadge ? resolveRankBadge(state.user.badge) : null;
  if (topBadgeHost) {
    const nextBadgeKey = myBadgeInfo ? `${myBadgeInfo.nameEn}|${state.lang}` : '';
    if (topBadgeHost.dataset.badgeKey !== nextBadgeKey) {
      topBadgeHost.dataset.badgeKey = nextBadgeKey;
      topBadgeHost.innerHTML = myBadgeInfo
        ? renderRankBadgeSvg(myBadgeInfo, 18, { lang: state.lang })
        : '';
    }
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
  const topDot = document.getElementById('top-online-dot');
  if (topDot && live) {
    topDot.className = state.online.connected
      ? 'w-3 h-3 rounded-full bg-[#2de37e] border border-[#05101f] absolute bottom-0.5 right-0.5 shadow-[0_0_8px_#2de37e]'
      : 'w-3 h-3 rounded-full bg-[#64748b] border border-[#05101f] absolute bottom-0.5 right-0.5';
  }

  const pTitle = document.getElementById('players-drawer-title');
  const pCount = live
    ? state.online.connected
      ? state.online.members.length
      : state.online.stats?.online ?? 0
    : 142;
  if (pTitle) {
    const dot =
      state.online.connected || !live
        ? `<span class="w-1.5 h-1.5 rounded-full bg-[#36e388] shadow-[0_0_6px_rgba(54,227,136,0.75)] shrink-0"></span>`
        : `<span class="w-1.5 h-1.5 rounded-full bg-[#6a8eb5] shrink-0"></span>`;
    pTitle.innerHTML = `${dot}<span>${esc(t.chat.onlineCommanders)}</span><span data-chrome-online-count class="text-[11px] font-medium text-[#7abdf8]">(${pCount})</span>`;
  }
  const pToggle = document.getElementById('players-toggle-btn');
  if (pToggle) pToggle.title = `${t.chat.onlineCommanders} (${pCount})`;
}

function patchSubNavDom(ctx: ChromeViewContext): void {
  activeChromeCtx = ctx;
  const subs = getSubTabsFor(state.topSection, ctx.getEvaluatedAchievements);
  const subBar = document.getElementById('sub-bar');
  if (subBar) {
    subBar.classList.toggle('hidden', subs.length <= 1);
  }
  const sNav = document.getElementById('sub-nav');
  if (!sNav) return;
  wireOncePerElement(sNav, wiredSubNavs, (el) => {
    el.addEventListener('click', (e) => {
      const btn = resolveEventElement(e.target)?.closest<HTMLButtonElement>('[data-sub]');
      if (btn?.dataset.sub && activeChromeCtx) {
        activeChromeCtx.setSubTab(btn.dataset.sub);
      }
    });
  });
  const sNavSig = subs.map((s) => `${s.id}:${s.label}`).join('|');
  if (sNav.dataset.navSig !== sNavSig) {
    sNav.dataset.navSig = sNavSig;
    sNav.innerHTML = subs
      .map(
        (s) => `
      <button data-sub="${s.id}" class="sub-nav-tab ${state.subTab === s.id ? 'active' : ''} h-full flex items-center text-[0.8125rem] font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer">
        ${esc(s.label)}
      </button>
    `
      )
      .join('');
  } else {
    sNav.querySelectorAll<HTMLButtonElement>('[data-sub]').forEach((b) => {
      b.classList.toggle('active', state.subTab === b.dataset.sub);
    });
  }
}

/**
 * Targeted in-place chrome telemetry patch for high-frequency ticks (30s `fetchLobbyStats`,
 * `ready` / `map_status` HUD transitions, and `ladder` rank/badge updates), avoiding rebuilding
 * `#primary-nav` or `#main-stage` while refreshing `#sub-nav` only if a sub-tab count changed.
 */
export function patchChromeTelemetryDom(ctx: ChromeViewContext): void {
  patchTopCommanderAndPlayersTelemetry();
  patchSubNavDom(ctx);
  renderLiveActivityHud(ctx);
}

export function renderChrome(ctx: ChromeViewContext): void {
  activeChromeCtx = ctx;
  document.documentElement.lang = state.lang;
  const t = tr();
  document.title = 'VERA 20000 LAUNCHER';

  const langBtn = document.getElementById('lang-toggle-btn');
  if (langBtn) {
    const langTitle = L(
      'Switch Display Language',
      '切换界面语言',
      'Anzeigesprache wechseln',
      'เปลี่ยนภาษาที่แสดง',
      'Đổi ngôn ngữ hiển thị'
    );
    if (langBtn.dataset.renderedLang !== state.lang) {
      langBtn.dataset.renderedLang = state.lang;
      langBtn.innerHTML = `${renderFlagSvg(uiLangFlagCode(state.lang), {
        cover: true,
      })}<span class="lang-flag-gloss pointer-events-none absolute inset-0" aria-hidden="true"></span><span data-lang-label class="sr-only">${esc(t.langButton)}</span>`;
    }
    langBtn.title = `${langTitle} — ${t.langButton}`;
    langBtn.setAttribute('aria-label', `${langTitle}: ${t.langButton}`);
  }

  ctx.renderMenuMusicButton();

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
    const nextAudioIconState = audioOn ? 'on' : 'off';
    if (audioBtn.dataset.iconState !== nextAudioIconState) {
      audioBtn.dataset.iconState = nextAudioIconState;
      audioBtn.innerHTML = audioOn
        ? `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path><path d="M19.07 4.93a10 10 0 0 1 0 14.14"></path></svg>`
        : `<svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line></svg>`;
    }
  }

  const updBtn = document.getElementById('update-badge-btn') as HTMLButtonElement | null;
  if (updBtn) {
    const pending = ctx.getPendingUpdateSummary();
    updBtn.classList.toggle('hidden', !pending.hasAny);
    updBtn.classList.toggle('flex', pending.hasAny);
    if (pending.hasAny) {
      updBtn.textContent = pending.badgeLabel;
      updBtn.title = pending.summaryText;
      updBtn.onclick = () => ctx.openUpdatesCenter();
    }
  }

  const pvBtn = document.getElementById('planet-view-btn');
  if (pvBtn) {
    pvBtn.title = state.planetView ? t.showUi : t.orbitView;
    pvBtn.setAttribute('aria-label', t.orbitView);
    pvBtn.setAttribute('aria-pressed', String(state.planetView));
    pvBtn.classList.toggle('drawer-toggle-active', state.planetView);
  }
  const creditsUiEnabled = ctx.isCreditsUiEnabled();
  const orbitCreditsBtn = document.getElementById('orbit-credits-btn') as HTMLButtonElement | null;
  if (orbitCreditsBtn) {
    orbitCreditsBtn.classList.toggle('hidden', !creditsUiEnabled);
    orbitCreditsBtn.classList.toggle('inline-flex', creditsUiEnabled);
    if (creditsUiEnabled) {
      orbitCreditsBtn.innerHTML = `<span aria-hidden="true">▶</span><span>${esc(
        L('Roll Credits', '播放制作人员名单', 'Abspann starten', 'เล่นเครดิต', 'Chạy Danh Sách Đóng Góp')
      )}</span>`;
      orbitCreditsBtn.onclick = () => ctx.openCreditsRoll();
    } else {
      orbitCreditsBtn.innerHTML = '';
      orbitCreditsBtn.onclick = null;
    }
  }
  const orbitShowUiBtn = document.getElementById('orbit-show-ui-btn') as HTMLButtonElement | null;
  if (orbitShowUiBtn) {
    orbitShowUiBtn.textContent = t.showUi;
    orbitShowUiBtn.onclick = () => {
      if (state.planetView) togglePlanetView(ctx);
    };
  }
  ctx.syncOrbitViewActionsVisibility();

  const topTabs = [
    { id: 'campaign', label: t.nav.campaign },
    { id: 'skirmish', label: t.nav.skirmish },
    { id: 'multiplayer', label: t.nav.multiplayer },
    { id: 'library', label: t.nav.library },
    { id: 'replays', label: t.nav.replays },
  ];
  const home = document.getElementById('brand-home-btn');
  if (home) {
    home.title = playText('home');
    home.setAttribute('aria-label', home.title);
    home.setAttribute('aria-current', state.topSection === 'home' ? 'page' : 'false');
  }
  const pNav = document.getElementById('primary-nav');
  if (pNav) {
    wireOncePerElement(pNav, wiredPrimaryNavs, (el) => {
      el.addEventListener('click', (e) => {
        const btn = resolveEventElement(e.target)?.closest<HTMLButtonElement>('[data-top]');
        if (btn?.dataset.top && activeChromeCtx) {
          activeChromeCtx.setTopSection(btn.dataset.top);
        }
      });
    });
    const pNavSig = topTabs.map((tab) => `${tab.id}:${tab.label}`).join('|');
    if (pNav.dataset.navSig !== pNavSig) {
      pNav.dataset.navSig = pNavSig;
      pNav.innerHTML = topTabs
        .map(
          (tab) => `
        <button data-top="${tab.id}" class="top-nav-tab ${state.topSection === tab.id ? 'active' : ''} px-3.5 lg:px-4 xl:px-5 2xl:px-6 h-full text-[0.8125rem] xl:text-sm font-semibold uppercase whitespace-nowrap shrink-0 cursor-pointer inline-flex items-center justify-center">
          ${esc(tab.label)}
        </button>
      `
        )
        .join('');
    } else {
      pNav.querySelectorAll<HTMLButtonElement>('[data-top]').forEach((b) => {
        b.classList.toggle('active', state.topSection === b.dataset.top);
      });
    }
  }

  patchSubNavDom(ctx);
  for (const item of document.querySelectorAll<HTMLElement>('#primary-nav [data-top], #sub-nav [data-sub]')) {
    item.setAttribute('aria-current', item.classList.contains('active') ? 'page' : 'false');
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

  patchTopCommanderAndPlayersTelemetry();

  const topProfileBtn = document.getElementById('account-top-btn');
  if (topProfileBtn) {
    topProfileBtn.title = L(
      'Commander Profile & Rank Badges',
      '查看指挥官档案与军衔徽章',
      'Kommandantenprofil & Rangabzeichen',
      'โปรไฟล์ผู้บัญชาการ & เหรียญยศ',
      'Hồ sơ chỉ huy & Cấp hiệu'
    );
    topProfileBtn.onclick = () => ctx.setTopSection('multiplayer', 'profile');
  }
  const topSettingsBtn = document.getElementById('settings-top-btn');
  if (topSettingsBtn) {
    topSettingsBtn.title = L('Settings & Engine', '设置与引擎路径', 'Einstellungen & Engine', 'ตั้งค่า & เอนจิน', 'Cài đặt & Engine');
    topSettingsBtn.setAttribute('aria-label', topSettingsBtn.title);
    topSettingsBtn.onclick = () => ctx.openAccountModal(state.engine.ra2Valid && state.engine.veraBin ? 'game' : 'install');
  }

  const topAvatar = document.getElementById('account-top-avatar') as HTMLImageElement | null;
  if (topAvatar) {
    const nextAvatarSrc = currentAvatarUrl();
    if (topAvatar.getAttribute('src') !== nextAvatarSrc) {
      topAvatar.setAttribute('src', nextAvatarSrc);
    }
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

  ctx.renderLaunchOverlay();
  renderLiveActivityHud(ctx);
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
  const sFilter = document.getElementById('social-filter') as HTMLInputElement | null;
  if (sFilter) sFilter.placeholder = t.chat.filterCommanders;
}
