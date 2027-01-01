import { modPickerHtml } from './mods';
import { playText } from '../features/playText';
import {
  isTauriRuntime,
  refreshLobbySnapshot,
  type HdMapPreview,
  type LobbySignInRequest,
  type LobbySnapshotEvent,
  type LocalMapEntry,
  type OnlineCatalogMap,
} from '../backend/tauriBridge';
import { renderRankBadgeSvg } from '../features/rankBadges';
import { MAPS, type HostMapDraft } from '../state/catalog';
import { L, esc, hasActiveRoom, isLiveOnline, mapText, state, tr } from '../state/store';
import { formatBytes, setStageDelegation, showToast } from '../ui/dom';
import {
  buildCurrentMapPreviewIndex,
  previewRuntime,
  renderRa2SpawnPinHtml,
  resolvePreviewForMapName,
  setHtmlPreservingImages,
  wirePreviewFallbackImages,
} from '../ui/mapPreviews';
import {
  getDisplayLobbies,
  getFilteredLobbies,
  isGenericRosterPlaceholder,
  localizeGenericRosterLabel,
  localizePreviewOdds,
  localizePreviewTeamTitle,
  localizeRoomRules,
  localizeRoomTitle,
  resolvePlayerBadgeForDisplay,
} from '../ui/rosterAndLobbyFormat';
import { downloadOnlineCatalogMapEntry, type OnlineMapDownloadHooks } from './mapLibrary';
import type { OnlineAuthTab, SignInInput } from './modals/authAndPlayerModals';
import {
  handleOnlineStatusAlertClick,
  renderOnlineStatusAlertsHtml,
  renderVeraOnlineCoverPanelHtml,
  type OnlineAlertsCallbacks,
} from './onlineAlerts';

export interface OpenLobbiesViewContext extends OnlineAlertsCallbacks, OnlineMapDownloadHooks {
  setSubTab: (id: string) => void;
  toggleChatDrawer: (force?: boolean) => void;
  openOnlineAuthModal: (tab?: OnlineAuthTab, prefill?: string) => void;
  performSignIn: (req: SignInInput) => Promise<string | null>;
  applyLobbySnapshot: (snap: LobbySnapshotEvent) => void;
  refreshOnlinePublicData: () => Promise<void>;
  ensureOnlineMapCatalog: (force?: boolean, silent?: boolean) => Promise<void>;
  openCreateRoomModal: (opts?: { preselectedMap?: HostMapDraft | null }) => void;
  triggerRealDirectLaunch: () => Promise<void>;
  triggerLobbyPrimary: (id: string) => void;
  joinAsSpectator: (id: string) => void;
  openMapLightbox: (mapId: string, interactive?: boolean) => void;
  openLocalMapLightbox: (entry: LocalMapEntry | null, mapPath: string, preview: HdMapPreview | null) => void;
  openOnlineMapLightbox: (entry: OnlineCatalogMap) => void;
  openPlayerCard: (name: string) => void;
}

/**
 * Targeted in-place DOM update for live server telemetry (`online`, `inGame`, and room ping RTT)
 * while the Open Lobbies view is active, avoiding tearing down `#lobby-filter-input` or table scroll.
 */
export function patchOpenLobbiesTelemetryDom(stage: HTMLElement): boolean {
  const st = state.online.stats;
  let patched = false;
  if (st) {
    const onlineEl = stage.querySelector<HTMLElement>('[data-open-lobbies-online-count]');
    if (onlineEl) {
      onlineEl.textContent = String(st.online);
      patched = true;
    }
    const inGameEl = stage.querySelector<HTMLElement>('[data-open-lobbies-ingame-count]');
    if (inGameEl) {
      inGameEl.textContent = String(st.inGame);
      patched = true;
    }
  }
  const rowsById = new Map(getDisplayLobbies().map((r) => [r.id, r]));
  stage.querySelectorAll<HTMLElement>('[data-lobby-ping]').forEach((pingEl) => {
    const roomId = pingEl.dataset.lobbyPing;
    const room = roomId ? rowsById.get(roomId) : undefined;
    if (!room) return;
    const hasPing = room.ping != null && room.ping > 0;
    pingEl.textContent = hasPing ? `${room.ping}ms` : '—';
    pingEl.classList.toggle('text-[#5ef0a2]', hasPing && room.ping! < 30);
    pingEl.classList.toggle('text-[#f6c453]', hasPing && room.ping! >= 30);
    pingEl.classList.toggle('text-[#6c8bb0]', !hasPing);
    patched = true;
  });
  return patched;
}

export function renderOpenLobbies(stage: HTMLElement, ctx: OpenLobbiesViewContext): void {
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
          <div class="flex items-center flex-wrap gap-3"><h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
          ${modPickerHtml()}
        </div>
        </div>

        <div id="vera-online-login-screen" class="floating-glass rounded-[6px] lg:flex-1 min-h-0 md:min-h-[360px] lg:min-h-0 lg:max-h-[620px] overflow-hidden flex flex-col md:flex-row">
          ${renderVeraOnlineCoverPanelHtml({
            imgId: 'online-login-cover-art',
            logoId: 'online-login-cover-logo',
            legalId: 'online-login-cover-legal',
            captionId: 'online-login-cover-caption',
            panelClass: 'h-52 md:h-auto lg:h-full md:w-auto md:min-w-[180px] lg:min-w-0 md:max-w-[44%] md:aspect-[2/3]',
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

    setStageDelegation(stage, {
      onClick: (_e, target) => {
        if (handleOnlineStatusAlertClick(target, ctx)) return;
        if (target.closest('#empty-lobby-signin')) {
          ctx.openOnlineAuthModal();
          return;
        }
        if (target.closest('#empty-lobby-guest')) {
          void ctx.performSignIn({ mode: 'guest', nickname: state.user.name });
        }
      },
    });
    return;
  }

  if (isLiveOnline() && allLobbies.length === 0) {
    const st = state.online.stats;
    const watchCount = state.online.liveMatches.length;
    const statusStatsHtml = st
      ? `
        <span class="text-[#44678e]">·</span>
        <span><strong data-open-lobbies-online-count class="font-semibold text-[#cde6ff]">${st.online}</strong> ${esc(L('online', '在线', 'online', 'ออนไลน์', 'trực tuyến'))}</span>
        <span class="text-[#44678e]">·</span>
        <span><strong data-open-lobbies-ingame-count class="font-semibold text-[#cde6ff]">${st.inGame}</strong> ${esc(L('in game', '对局中', 'im Spiel', 'กำลังเล่น', 'trong trận'))}</span>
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
        <div class="flex items-center flex-wrap gap-3"><h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
          ${modPickerHtml()}
        </div>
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

    setStageDelegation(stage, {
      onClick: (_e, target) => {
        if (handleOnlineStatusAlertClick(target, ctx)) return;
        if (target.closest('#empty-lobby-refresh')) {
          void refreshLobbySnapshot()
            .then((snap) => {
              ctx.applyLobbySnapshot(snap);
              showToast(
                L('Live lobbies refreshed', '大厅列表已刷新', 'Live-Lobbys aktualisiert', 'รีเฟรชรายการห้องสดแล้ว', 'Đã làm mới danh sách phòng'),
                'success'
              );
            })
            .catch((e) => showToast(String(e), 'warning'));
          return;
        }
        if (target.closest('#empty-lobby-create')) {
          ctx.openCreateRoomModal();
          return;
        }
        if (target.closest('#empty-lobby-qm')) {
          ctx.setSubTab('quickmatch');
          return;
        }
        if (target.closest('#empty-lobby-watch')) {
          ctx.setSubTab('watch');
          return;
        }
        if (target.closest('#empty-lobby-chat')) {
          ctx.toggleChatDrawer(true);
          return;
        }
        if (target.closest('#empty-lobby-skirmish')) {
          ctx.setTopSection('skirmish', 'skirmish');
          return;
        }
        if (target.closest('#empty-lobby-direct')) {
          void ctx.triggerRealDirectLaunch();
        }
      },
    });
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
  const animateLobbyFade = Boolean(selPrev.src) && selPrev.src !== previewRuntime.lastLobbyMapImgSrc;
  previewRuntime.lastLobbyMapImgSrc = selPrev.src || '';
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
  const crowdedPreview = selPrev.spawns.length > 16;
  const showStarts = crowdedPreview ? state.showLargeMapStarts : state.showSpawnOverlay;

  const isCurrent = hasActiveRoom() && state.activeRoom.id === sel.id;
  const selQueueKey = sel.roomId || sel.id;
  const isQueued = state.queuedRunningIds.has(selQueueKey) || state.queuedRunningIds.has(sel.id);
  const canQueueRunning = sel.status === 'running' && sel.roomId !== null;
  const primaryCtaLabel = sel.otherVersion
    ? L('Other Version', '版本不同', 'Andere Version', 'เวอร์ชันอื่น', 'Khác phiên bản')
    : sel.status === 'open'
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
        : !canQueueRunning
          ? L('In Progress', '进行中', 'Läuft', 'กำลังแข่งขัน', 'Đang diễn ra')
          : isQueued
            ? t.leaveQueue
            : t.queueForMatch;
  const primaryCtaDisabled = !rows.length || Boolean(sel.isBotTakeover && state.online.botTakeoverPending);

  setHtmlPreservingImages(
    stage,
    `
    <div class="match-heading">
      ${statusAlertsHtml}
      <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center flex-wrap gap-3"><h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
          ${modPickerHtml()}
        </div>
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
    </div>

    <div class="match-columns grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-7 floating-glass rounded-[4px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <div class="shrink-0 p-2.5 flex items-center gap-2 border-b border-[#52a0f2]/28 bg-[#050d1c]/55">
          <div class="relative flex-1 min-w-0">
            <input type="search" id="lobby-filter-input" value="${esc(state.lobbyFilter.search)}" placeholder="${esc(playText('filterGames'))}" title="${esc(t.filterPlaceholder)}" aria-label="${esc(t.filterPlaceholder)}" class="sc-input w-full h-8 pl-3 pr-8 rounded-[2px] text-xs" />
            <svg class="w-3.5 h-3.5 text-[#72a4dc] absolute right-2.5 top-1/2 -translate-y-1/2 pointer-events-none" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"></polygon></svg>
          </div>
          <select id="lobby-cat-select" class="sc-input h-8 px-2.5 rounded-[2px] text-xs w-auto min-w-[9rem] cursor-pointer">
            <option value="all" ${state.lobbyFilter.category === 'all' ? 'selected' : ''}>${esc(t.allLobbies)}</option>
            <option value="open" ${state.lobbyFilter.category === 'open' ? 'selected' : ''}>${esc(t.openRooms)}</option>
            <option value="ranked" ${state.lobbyFilter.category === 'ranked' ? 'selected' : ''}>${esc(t.rankedOnly)}</option>
            <option value="watch" ${state.lobbyFilter.category === 'watch' ? 'selected' : ''}>${esc(t.watchLive)}</option>
            <option value="running" ${state.lobbyFilter.category === 'running' ? 'selected' : ''}>${esc(t.runningQueue)}</option>
          </select>
          <button id="refresh-lobbies-btn" aria-label="${esc(tr().engineUi.refreshBtn)}" class="btn-steel h-8 w-8 rounded-[2px] flex items-center justify-center cursor-pointer shrink-0">
            <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>
          </button>
        </div>

        <div class="lobby-headings shrink-0 grid grid-cols-12 gap-2 px-3 py-2 text-xs font-semibold uppercase tracking-wider text-[#98c2ee] border-b border-[#52a0f2]/28 bg-[#061124]/60">
          <div class="col-span-4">${esc(t.colMap)}</div>
          <div class="col-span-4">${esc(t.colLobby)}</div>
          <div class="col-span-1 text-center"><svg class="w-3.5 h-3.5 mx-auto" viewBox="0 0 24 24" fill="currentColor"><path d="M16 11c1.66 0 2.99-1.34 2.99-3S17.66 5 16 5c-1.66 0-3 1.34-3 3s1.34 3 3 3zm-8 0c1.66 0 2.99-1.34 2.99-3S9.66 5 8 5C6.34 5 5 6.34 5 8s1.34 3 3 3zm0 2c-2.33 0-7 1.17-7 3.5V19h14v-2.5c0-2.33-4.67-3.5-7-3.5zm8 0c-.29 0-.62.02-.97.05 1.16.84 1.97 1.97 1.97 3.45V19h6v-2.5c0-2.33-4.67-3.5-7-3.5z"/></svg></div>
          <div class="col-span-2">${esc(t.colHost)}</div>
          <div class="col-span-1 text-right">${esc(t.colPing)}</div>
        </div>

        <div data-scroll-key="lobbies-list-scroll" class="flex-1 min-h-0 overflow-y-auto">
          ${
            rows.length === 0
              ? `<div class="py-12 text-center text-xs text-[#afcdeb]">
                  <p>${esc(t.noMatch)}</p>
                  <button type="button" class="mode-presets btn-cobalt mt-3" id="lobby-clear-filters">${esc(playText('clearFilters'))}</button>
                </div>`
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
                    <div data-lobby-row="${esc(r.id)}" class="lobby-row ${isSel ? 'selected' : ''} grid grid-cols-12 gap-2 px-3 py-1.5 items-center cursor-pointer text-xs ${r.status === 'running' || r.otherVersion ? 'opacity-75' : ''}">
                      <div class="col-span-4 flex items-center gap-2.5 min-w-0">
                        <img src="${esc(rowPrev.src)}" alt="" decoding="sync" ${rowPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(rowPrev.fallbackSrc)}" ${rowPrev.isWeb && rowPrev.onlineSha ? `data-preview-online-sha="${esc(rowPrev.onlineSha)}"` : ''} class="w-11 h-7 object-cover rounded-[2px] border border-[#68b6ff]/50 shrink-0 shadow bg-[#040a14]" />
                        <div class="min-w-0">
                          <div class="flex items-center gap-1 min-w-0">
                            ${r.locked ? `<svg class="w-3 h-3 text-[#f59e0b] shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>` : ''}
                            <span title="${esc(mt.name)}" class="${isSel ? 'text-white font-semibold' : 'text-[#e0efff] font-medium'} truncate">${esc(mt.name)}</span>
                          </div>
                          <div class="flex items-center gap-1.5 text-xs leading-tight">
                            <span class="font-mono text-[#84c4ff]">${esc(r.format)}</span>
                            ${r.isBotTakeover ? `<span class="px-1 py-px rounded-[2px] font-mono text-[10px] font-bold uppercase bg-[#0d284d]/90 border border-[#5cb6ff]/50 text-[#8fd4ff]">BOT</span>` : ''}
                            ${r.ranked ? `<span class="text-[#fbbf24]">★</span>` : ''}
                            ${r.status === 'watch' ? `<span class="text-[#ff6b6b] font-mono font-semibold">${esc(t.badgeLive)}</span>` : ''}
                            ${r.otherVersion ? `<span class="text-[#f59e0b] font-mono">${esc(r.version ? `v${r.version}` : L('Other version', '其他版本', 'Andere Version', 'เวอร์ชันอื่น', 'Khác phiên bản'))}</span>` : ''}
                            ${qd ? `<span class="text-[#5ee89c] font-semibold">${esc(t.badgeQueued)}</span>` : ''}
                            ${seated ? `<span class="text-[#5ee89c] font-semibold">${esc(t.badgeSeated)}</span>` : ''}
                          </div>
                        </div>
                      </div>
                      <div title="${esc(rName)}" class="col-span-4 min-w-0 truncate ${isSel ? 'text-white' : 'text-[#9ac6f2]'}">${esc(rName)}</div>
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
                      <div data-lobby-ping="${esc(r.id)}" class="col-span-1 text-right font-mono tabular-nums ${r.ping != null && r.ping > 0 ? (r.ping < 30 ? 'text-[#5ef0a2]' : 'text-[#f6c453]') : 'text-[#6c8bb0]'}">${r.ping != null && r.ping > 0 ? `${r.ping}ms` : '—'}</div>
                    </div>
                  `;
                  })
                  .join('')
          }
        </div>
      </div>

      <div data-scroll-key="lobbies-inspector-scroll" class="lg:col-span-5 floating-glass rounded-[4px] flex flex-col min-h-0 p-3.5 gap-3 overflow-y-auto">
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
                  showStarts && selShowSpawnsBtn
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
            </div>
            <div class="lobby-map-tools">
              ${
                selCanExpand
                  ? `<button id="expand-map-btn" class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cce6ff] hover:text-white cursor-pointer" title="${esc(tr().engineUi.expandHdBtn)}">⤢</button>`
                  : `<span></span>`
              }
              ${
                selShowSpawnsBtn
                  ? `<button id="toggle-spawns-btn" class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cce6ff] hover:text-white cursor-pointer">
                      ${esc(showStarts ? t.spawnsOn : t.spawnsOff)}
                    </button>`
                  : ''
              }
            </div>
          </div>
        </div>

        <div class="flex-1 min-h-0 flex flex-col pt-2 border-t border-[#52a0f2]/25">
          <div class="flex items-center justify-between gap-2 mb-2">
            <span class="text-xs font-bold uppercase tracking-widest text-white">${esc(t.lobbyHeading)}</span>
            <span class="text-xs font-mono text-[#84c4ff]">${esc(localizePreviewOdds(sel.odds, sel.oddsZh, sel.oddsDe))}</span>
          </div>
          <div class="lobby-team-list grid grid-cols-3 gap-2 flex-1 min-h-[130px]">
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

    <div class="match-actions">
      <button id="cta-primary-lobby" ${primaryCtaDisabled ? 'disabled' : ''} class="btn-amber h-11 px-9 rounded-[3px] text-sm font-bold uppercase ${primaryCtaDisabled ? 'opacity-65 cursor-wait' : 'cursor-pointer'}">${esc(primaryCtaLabel)}</button>
      <button id="cta-create-lobby" ${state.online.botTakeoverPending ? 'disabled' : ''} class="btn-cobalt h-11 px-7 rounded-[3px] text-sm font-bold uppercase ${state.online.botTakeoverPending ? 'opacity-65 cursor-wait' : 'cursor-pointer'}">${esc(t.createLobby)}</button>
      ${sel.status === 'open' && !sel.isBotTakeover && !sel.otherVersion ? `<button id="cta-spectate-lobby" class="btn-steel h-11 px-5 rounded-[3px] text-xs font-semibold uppercase tracking-wider cursor-pointer">${esc(t.spectate)}</button>` : ''}
    </div>
  `
  );

  if (!rows.length) {
    // Nothing matches. Do not invite a join or spectate action on an
    // unrelated room that happened to be first before filtering.
    stage.querySelector('[data-scroll-key="lobbies-inspector-scroll"]')?.remove();
    stage.querySelector('[data-scroll-key="lobbies-list-scroll"]')?.parentElement?.classList.add('no-lobby-results');
    stage.querySelector('#cta-primary-lobby')?.remove();
    stage.querySelector('#cta-spectate-lobby')?.remove();
  }
  wirePreviewFallbackImages(stage);

  setStageDelegation(stage, {
    onInput: (_e, target) => {
      if (target.id === 'lobby-filter-input') {
        state.lobbyFilter.search = (target as HTMLInputElement).value;
        ctx.renderAll();
      }
    },
    onChange: (_e, target) => {
      if (target.id === 'chk-hide-full') {
        state.lobbyFilter.hideFull = !state.lobbyFilter.hideFull;
        ctx.renderAll();
        return;
      }
      if (target.id === 'chk-hide-locked') {
        state.lobbyFilter.hideLocked = !state.lobbyFilter.hideLocked;
        ctx.renderAll();
        return;
      }
      if (target.id === 'lobby-cat-select') {
        state.lobbyFilter.category = (target as HTMLSelectElement).value;
        ctx.renderAll();
      }
    },
    onDblClick: (_e, target) => {
      const row = target.closest<HTMLElement>('[data-lobby-row]');
      if (row?.dataset.lobbyRow) {
        ctx.triggerLobbyPrimary(row.dataset.lobbyRow);
      }
    },
    onClick: (_e, target) => {
      if (handleOnlineStatusAlertClick(target, ctx)) return;
      if (target.closest('#lobby-clear-filters')) {
        Object.assign(state.lobbyFilter, { search: '', category: 'all', hideLocked: false, hideFull: false });
        ctx.renderAll();
        return;
      }
      if (target.closest('#refresh-lobbies-btn')) {
        if (isLiveOnline() && state.online.connected) {
          if (!state.online.catalog) {
            state.online.catalogLastFailedMs = 0;
            void ctx.ensureOnlineMapCatalog(false, true);
          }
          void refreshLobbySnapshot()
            .then((snap) => {
              ctx.applyLobbySnapshot(snap);
              showToast(
                L(
                  'Lobby list refreshed (Protocol v4)',
                  '房间列表已刷新（协议 v4）',
                  'Lobbyliste aktualisiert (Protokoll v4)',
                  'รีเฟรชรายการล็อบบี้แล้ว (โปรโตคอล v4)',
                  'Đã làm mới danh sách phòng (Giao thức v4)'
                ),
                'success'
              );
            })
            .catch((err) => showToast(String(err), 'warning'));
        } else if (isLiveOnline()) {
          state.online.catalogLastFailedMs = 0;
          void ctx.refreshOnlinePublicData().then(() =>
            showToast(
              L('Server status refreshed', '服务器状态已刷新', 'Serverstatus aktualisiert', 'รีเฟรชสถานะเซิร์ฟเวอร์แล้ว', 'Đã làm mới trạng thái máy chủ'),
              'success'
            )
          );
        } else {
          showToast(
            L(
              'Lobby list refreshed (Protocol v4)',
              '房间列表已刷新（协议 v4）',
              'Lobbyliste aktualisiert (Protokoll v4)',
              'รีเฟรชรายการล็อบบี้แล้ว (โปรโตคอล v4)',
              'Đã làm mới danh sách phòng (Giao thức v4)'
            ),
            'success'
          );
        }
        return;
      }
      if (target.closest('#ins-tab-map')) {
        state.inspectorTab = 'map';
        ctx.renderAll();
        return;
      }
      if (target.closest('#ins-tab-mod')) {
        state.inspectorTab = 'mod';
        ctx.renderAll();
        return;
      }
      if (target.closest('#expand-map-btn')) {
        if (selPrev.localMap) {
          if (selPrev.isWeb && selPrev.onlineMap) {
            ctx.openOnlineMapLightbox(selPrev.onlineMap);
          } else {
            ctx.openLocalMapLightbox(
              selPrev.localMap,
              selPrev.localMap.path,
              state.hdPreviews[selPrev.localMap.path] || null
            );
          }
        } else if (selPrev.onlineMap) {
          ctx.openOnlineMapLightbox(selPrev.onlineMap);
        } else if (isDemoRoom) {
          ctx.openMapLightbox(map.id, false);
        }
        return;
      }
      if (target.closest('#ins-dl-online-map-btn')) {
        if (selPrev.onlineMap) {
          void downloadOnlineCatalogMapEntry(selPrev.onlineMap, ctx, {});
        }
        return;
      }
      if (target.closest('#toggle-spawns-btn')) {
        if (crowdedPreview) state.showLargeMapStarts = !state.showLargeMapStarts;
        else state.showSpawnOverlay = !state.showSpawnOverlay;
        ctx.renderAll();
        return;
      }
      const ctaPrimary = target.closest<HTMLButtonElement>('#cta-primary-lobby');
      if (ctaPrimary && !ctaPrimary.disabled) {
        ctx.triggerLobbyPrimary(sel.id);
        return;
      }
      const ctaCreate = target.closest<HTMLButtonElement>('#cta-create-lobby');
      if (ctaCreate && !ctaCreate.disabled) {
        ctx.openCreateRoomModal();
        return;
      }
      if (target.closest('#cta-spectate-lobby')) {
        ctx.joinAsSpectator(sel.id);
        return;
      }
      const playerCardEl = target.closest<HTMLElement>('[data-lobby-player-card]');
      if (playerCardEl?.dataset.lobbyPlayerCard) {
        const targetName = playerCardEl.dataset.lobbyPlayerCard;
        const selfName = state.online.connected && state.online.nickname ? state.online.nickname : state.user.name;
        if (selfName && targetName.toLowerCase() === selfName.toLowerCase()) {
          ctx.setTopSection('multiplayer', 'profile');
        } else {
          ctx.openPlayerCard(targetName);
        }
        return;
      }
      const row = target.closest<HTMLElement>('[data-lobby-row]');
      if (row?.dataset.lobbyRow) {
        state.selectedRoomId = row.dataset.lobbyRow;
        ctx.renderAll();
      }
    },
  });
}
