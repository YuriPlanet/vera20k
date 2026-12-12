import {
  isTauriRuntime,
  type HdMapPreview,
  type LocalMapEntry,
} from '../backend/tauriBridge';
import { renderFlagSvg, resolveCountryFlagCode } from '../features/flags';
import {
  buildQuickMatchPoolItems,
  formatElapsedMmSs,
  formatQmSearchWindowLabel,
  wrapPoolIndex,
  type FeaturedPoolSeed,
  type QuickMatchPoolItem,
} from '../features/liveHudAndQm';
import { renderRankBadgeSvg } from '../features/rankBadges';
import { COUNTRIES, MAPS, PLAYER_COLORS, type MapEntry } from '../state/catalog';
import { L, esc, isLiveOnline, mapText, state, tr } from '../state/store';
import {
  formatBytes,
  resolveEventElement,
  setStageDelegation,
  shortVersionLabel,
  wireOncePerElement,
} from '../ui/dom';
import {
  ensureHdPreview,
  getFeaturedMapPreview,
  previewRuntime,
  renderRa2SpawnPinHtml,
  setHtmlPreservingImages,
  subscribeHdPreview,
  theaterFallbackArt,
} from '../ui/mapPreviews';
import { getColorLabel } from '../ui/rosterAndLobbyFormat';
import { openColorPickerMenu } from '../features/colorPicker';
import { persistConfig } from '../state/persistence';
import { playText } from '../features/playText';
import { gameFilesReady } from '../features/preflight';

export interface QuickMatchViewContext {
  renderAll: () => void;
  isQuickMatchQueued: () => boolean;
  toggleQuickMatch: () => void;
  openLaunchMatchModal: (custom?: { title: string; subtitle: string }) => void;
  openMapLightbox: (mapId: string, interactive?: boolean) => void;
  openLocalMapLightbox: (entry: LocalMapEntry | null, mapPath: string, preview: HdMapPreview | null) => void;
}

const QM_FEATURED_POOL_IDS = ['tourneyb', 'tourofegypt', 'countryswing'] as const;
let qmShowcaseTimer: ReturnType<typeof setInterval> | null = null;
let qmShowcaseHdUnsub: (() => void) | null = null;
let qmShowcaseHovered = false;
let activeQmViewCtx: QuickMatchViewContext | null = null;
const wiredShowcaseHosts = new WeakSet<Element>();

export function cleanupQuickMatchObservers(): void {
  if (qmShowcaseTimer !== null) {
    clearInterval(qmShowcaseTimer);
    qmShowcaseTimer = null;
  }
  if (qmShowcaseHdUnsub !== null) {
    qmShowcaseHdUnsub();
    qmShowcaseHdUnsub = null;
  }
  qmShowcaseHovered = false;
}

export function getQuickMatchShowcasePool(): {
  items: QuickMatchPoolItem[];
  totalPoolCount: number;
  source: 'local' | 'featured';
} {
  const featuredSeeds: FeaturedPoolSeed[] = QM_FEATURED_POOL_IDS.map((id) => MAPS[id])
    .filter((m): m is MapEntry => Boolean(m))
    .map((m) => {
      const mt = mapText(m.id);
      const prev = getFeaturedMapPreview(m, false);
      return {
        id: m.id,
        name: mt.name,
        scenario: m.scenario,
        theater: m.theater,
        capacity: m.capacity,
        sizeLabel: m.size,
        previewSrc: prev.src,
        spawns: prev.spawns,
      };
    });

  return buildQuickMatchPoolItems({
    localMaps: state.localMaps,
    hdPreviews: state.hdPreviews,
    cardPreviews: state.mapCardPreviews,
    featuredSeeds,
    formatBytesFn: formatBytes,
    theaterFallbackFn: (th) => (isTauriRuntime() ? null : theaterFallbackArt(th)),
  });
}

function formatQmSearchingHeading(pool: number | null): string {
  const t = tr().quickMatch;
  const activeSeason =
    isLiveOnline() && state.online.selectedSeason == null ? state.online.leaderboard?.season : null;
  if (activeSeason != null) {
    return pool != null
      ? L(
          `Searching Season ${activeSeason} Pool (${pool} waiting)…`,
          `正在第 ${activeSeason} 赛季匹配池中搜索对手（当前 ${pool} 人排队）…`,
          `Suche im Saison-${activeSeason}-Pool (${pool} wartend)…`,
          `กำลังค้นหาในซีซัน ${activeSeason} (${pool} คนรอคิว)…`,
          `Đang tìm đối thủ Mùa ${activeSeason} (${pool} người đang chờ)…`
        )
      : L(
          `Searching Season ${activeSeason} Pool…`,
          `正在第 ${activeSeason} 赛季匹配池中搜索对手…`,
          `Suche im Saison-${activeSeason}-Pool…`,
          `กำลังค้นหาในซีซัน ${activeSeason}…`,
          `Đang tìm đối thủ Mùa ${activeSeason}…`
        );
  }
  return t.searching(pool);
}

function formatQmQueueCountText(pool: number | null): string {
  return pool != null ? tr().quickMatch.searchingCount(pool) : '—';
}

/**
 * Targeted in-place DOM patch for live Quick Match search ticks (`elapsed` 1 Hz timer,
 * `matchbot` `Pool <N>`, `Working`, and `Info ...` WebSocket status lines).
 * Returns `true` when the Quick Match view is mounted and patched without replacing `#main-stage`.
 */
export function patchQuickMatchLiveDom(): boolean {
  const elapsedEl = document.getElementById('qm-elapsed-timer');
  if (elapsedEl) {
    elapsedEl.textContent = formatElapsedMmSs(state.qm.elapsed);
  }
  const phaseEl = document.getElementById('qm-window-phase');
  if (phaseEl) {
    phaseEl.textContent = formatQmSearchWindowLabel(state.qm.elapsed, state.lang);
  }
  const fillEl = document.getElementById('qm-progress-fill') as HTMLElement | null;
  if (fillEl) {
    const pct = Math.min(100, 26 + state.qm.elapsed * 1.2);
    fillEl.style.width = `${pct}%`;
  }
  const searchingHeadingEl = document.getElementById('qm-searching-heading');
  if (searchingHeadingEl) {
    searchingHeadingEl.textContent = formatQmSearchingHeading(state.qm.pool);
  }
  const queueCountEl = document.getElementById('qm-in-queue-count');
  if (queueCountEl) {
    queueCountEl.textContent = formatQmQueueCountText(state.qm.pool);
  }
  const statusHost = document.getElementById('qm-status-lines-host');
  if (statusHost) {
    const lines = state.online.qm.statusLines;
    if (lines.length === 0) {
      statusHost.innerHTML = '';
    } else {
      let listEl = document.getElementById('qm-status-lines');
      if (!listEl) {
        statusHost.innerHTML =
          '<div id="qm-status-lines" class="space-y-1 pt-1 border-t border-[#52a0f2]/18 text-[11px] font-mono text-[#a8d2ff] max-h-24 overflow-y-auto"></div>';
        listEl = document.getElementById('qm-status-lines');
      }
      if (listEl) {
        listEl.innerHTML = lines.map((line) => `<div>› ${esc(line)}</div>`).join('');
        listEl.scrollTop = listEl.scrollHeight;
      }
    }
  }

  const heroBadgeHost = document.querySelector<HTMLElement>('[data-qm-hero-badge]');
  if (heroBadgeHost) {
    const showBadge =
      !state.user.isGuest && (!isLiveOnline() || (state.online.connected && Boolean(state.user.badge)));
    const nextBadgeKey = showBadge ? `${state.user.badge}|${state.lang}` : '';
    if (heroBadgeHost.dataset.badgeKey !== nextBadgeKey) {
      heroBadgeHost.dataset.badgeKey = nextBadgeKey;
      heroBadgeHost.innerHTML = showBadge
        ? renderRankBadgeSvg(state.user.badge, 38, { lang: state.lang, className: 'rank-badge-hero' })
        : '';
    }
  }
  const heroOsEl = document.querySelector<HTMLElement>('[data-qm-hero-os]');
  if (heroOsEl) {
    heroOsEl.textContent =
      state.user.isGuest ||
      (isLiveOnline() && (!state.online.connected || (state.user.os <= 0 && state.user.rank <= 0)))
        ? '—'
        : state.user.os.toFixed(1);
  }
  const heroRankEl = document.querySelector<HTMLElement>('[data-qm-hero-rank]');
  if (heroRankEl) {
    heroRankEl.textContent =
      !state.user.isGuest && (!isLiveOnline() || state.online.connected) && state.user.rank > 0
        ? `#${state.user.rank}`
        : '—';
  }

  return Boolean(elapsedEl || queueCountEl || heroOsEl);
}

function openQmPoolItemLightbox(item: QuickMatchPoolItem): void {
  if (!activeQmViewCtx) return;
  if (item.kind === 'local' && item.localEntry) {
    activeQmViewCtx.openLocalMapLightbox(
      item.localEntry,
      item.localEntry.path,
      state.hdPreviews[item.localEntry.path] || null
    );
  } else if (item.featuredId) {
    activeQmViewCtx.openMapLightbox(item.featuredId, false);
  }
}

function renderQmPoolShowcaseInnerHtml(
  poolData: ReturnType<typeof getQuickMatchShowcasePool>,
  activeIdx: number
): string {
  const items = poolData.items;
  const active = items[activeIdx] || items[0];
  if (!active) return '';
  const theaterLabel = tr().theaters[active.theater] || active.theater;
  const capacityBadge =
    active.maxPlayers === 2
      ? `1v1 (2P) · ${theaterLabel}`
      : L(
          `1v1 (${active.maxPlayers} Spawns) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} 出生点) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} Startpos.) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} จุดเกิด) · ${theaterLabel}`,
          `1v1 (${active.maxPlayers} vị trí) · ${theaterLabel}`
        );
  const poolBadge = L(
    `${poolData.totalPoolCount} Maps`,
    `${poolData.totalPoolCount} 张地图`,
    `${poolData.totalPoolCount} Karten`,
    `${poolData.totalPoolCount} แผนที่`,
    `${poolData.totalPoolCount} Bản đồ`
  );
  const inspectLabel = L('Inspect full map preview', '放大查看高清地图预览', 'Vollbild-Kartenvorschau öffnen', 'ขยายดูภาพแผนที่ขนาดเต็ม', 'Xem ảnh bản đồ cỡ lớn');

  return `
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        <span class="text-xs font-mono font-bold uppercase tracking-wider text-[#7cc4ff] truncate">${esc(playText(poolData.source === 'local' ? 'localPool' : 'featuredPool'))}</span>
        <span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#081c38]/90 border border-[#52a0f2]/35 text-[#a6d4ff] shrink-0">${esc(poolBadge)}</span>
      </div>
      ${
        items.length > 1
          ? `<div class="flex items-center gap-1 shrink-0">
              <button type="button" id="qm-pool-prev" class="btn-steel w-7 h-7 rounded-[2px] text-xs font-bold flex items-center justify-center cursor-pointer" aria-label="${esc(L('Previous pool map', '上一张地图', 'Vorherige Karte', 'แผนที่ก่อนหน้า', 'Bản đồ trước'))}">‹</button>
              <span class="font-mono text-[11px] text-[#8db8e4] px-1 tabular-nums">${activeIdx + 1}/${items.length}</span>
              <button type="button" id="qm-pool-next" class="btn-steel w-7 h-7 rounded-[2px] text-xs font-bold flex items-center justify-center cursor-pointer" aria-label="${esc(L('Next pool map', '下一张地图', 'Nächste Karte', 'แผนที่ถัดไป', 'Bản đồ tiếp theo'))}">›</button>
            </div>`
          : ''
      }
    </div>
    <div class="map-art-frame relative aspect-[16/10] rounded-[3px] overflow-hidden bg-[#040a14] border border-[#52a0f2]/28 group">
      <button type="button" id="qm-pool-preview-btn" class="relative w-full h-full block text-left cursor-pointer" title="${esc(inspectLabel)}">
        ${
          active.previewSrc
            ? (() => {
                const animateQmFade = active.previewSrc !== previewRuntime.lastQmShowcaseImgSrc;
                previewRuntime.lastQmShowcaseImgSrc = active.previewSrc;
                return `<img src="${esc(active.previewSrc)}" alt="${esc(active.name)}" decoding="sync" class="w-full h-full object-cover ${animateQmFade ? 'map-fade' : ''} transition-transform duration-500 group-hover:scale-[1.02]" />`;
              })()
            : (() => {
                previewRuntime.lastQmShowcaseImgSrc = '';
                return `<div class="w-full h-full bg-[#040c1a] flex items-center justify-center font-mono text-xs text-[#6f96c0]">${active.maxPlayers}P · ${esc(theaterLabel)}</div>`;
              })()
        }
        ${active.spawns
          .map((sp) =>
            renderRa2SpawnPinHtml({
              n: sp.n,
              x: sp.x,
              y: sp.y,
              size: 'sm',
            })
          )
          .join('')}
        <div class="absolute inset-0 bg-gradient-to-t from-[#030915]/92 via-[#030915]/18 to-transparent pointer-events-none"></div>
      </button>
      <div class="absolute top-2.5 left-2.5 pointer-events-none flex items-center gap-1.5">
        <span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold bg-[#061326]/88 border border-[#5cb4ff]/45 text-[#d4ecff]">${esc(capacityBadge)}</span>
      </div>
      <button type="button" id="qm-pool-inspect" class="absolute top-2.5 right-2.5 w-7 h-7 rounded-[2px] bg-[#061326]/88 hover:bg-[#11315e]/95 border border-[#62b8ff]/50 text-[#d8eeff] hover:text-white text-xs font-mono flex items-center justify-center cursor-pointer transition-colors" title="${esc(inspectLabel)}" aria-label="${esc(inspectLabel)}">⤢</button>
      <div class="absolute bottom-2.5 left-3 right-3 flex items-end justify-between gap-2 pointer-events-none">
        <div class="min-w-0">
          <div id="qm-pool-active-name" class="text-sm font-bold text-white truncate drop-shadow">${esc(active.name)}</div>
          <div class="text-[11px] font-mono text-[#8ec0ee] truncate">${esc(active.subtitle)}</div>
        </div>
        ${
          items.length > 1
            ? `<div class="flex items-center gap-1 pointer-events-auto pb-0.5">
                ${items
                  .map(
                    (it, idx) =>
                      `<button type="button" data-qm-pool-dot="${idx}" aria-label="${esc(it.name)}" class="h-1.5 rounded-full transition-all cursor-pointer ${
                        idx === activeIdx
                          ? 'w-4 bg-[#6ec6ff] shadow-[0_0_8px_rgba(110,198,255,0.85)]'
                          : 'w-1.5 bg-[#5282b8]/55 hover:bg-[#8ec8ff]'
                      }"></button>`
                  )
                  .join('')}
              </div>`
            : ''
        }
      </div>
    </div>
    ${
      items.length > 1
        ? `<div class="flex items-center gap-1.5 overflow-x-auto pb-0.5 no-scrollbar">
            ${items
              .map(
                (it, idx) =>
                  `<button type="button" data-qm-pool-idx="${idx}" class="shrink-0 max-w-[148px] px-2 py-1 rounded-[2px] border text-[11px] font-semibold truncate cursor-pointer transition-colors ${
                    idx === activeIdx
                      ? 'bg-[#154586]/90 border-[#72c6ff]/75 text-white shadow-[0_0_10px_rgba(68,162,255,0.24)]'
                      : 'bg-[#061224]/75 border-[#52a0f2]/22 text-[#96bee6] hover:text-white hover:bg-[#0e2648]/85'
                  }" title="${esc(it.name)}">${esc(it.name)}</button>`
              )
              .join('')}
          </div>`
        : ''
    }
  `;
}

function prepareQmPoolShowcaseRender(): {
  poolData: ReturnType<typeof getQuickMatchShowcasePool>;
  html: string;
} {
  const poolData = getQuickMatchShowcasePool();
  if (poolData.items.length === 0) {
    return { poolData, html: '' };
  }
  state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex, poolData.items.length);
  const active = poolData.items[state.qm.poolIndex];
  if (
    active?.kind === 'local' &&
    active.localEntry &&
    isTauriRuntime() &&
    state.engine.veraBin &&
    state.engine.ra2Dir &&
    !state.hdPreviews[active.localEntry.path] &&
    !state.hdPreviewFailed.has(active.localEntry.path)
  ) {
    ensureHdPreview(active.localEntry.path, false, true);
  }
  return {
    poolData,
    html: renderQmPoolShowcaseInnerHtml(poolData, state.qm.poolIndex),
  };
}

function ensureQmPoolShowcaseDelegation(host: HTMLElement): void {
  wireOncePerElement(host, wiredShowcaseHosts, (el) => {
    el.addEventListener('mouseenter', () => {
      qmShowcaseHovered = true;
    });
    el.addEventListener('mouseleave', () => {
      qmShowcaseHovered = false;
    });
    el.addEventListener('click', (e) => {
      const target = resolveEventElement(e.target);
      if (!target) return;
      const poolData = getQuickMatchShowcasePool();
      if (poolData.items.length === 0) return;
      const active = poolData.items[wrapPoolIndex(state.qm.poolIndex, poolData.items.length)];

      if (target.closest('#qm-pool-prev')) {
        state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex - 1, poolData.items.length);
        patchQmPoolShowcaseDom();
        return;
      }
      if (target.closest('#qm-pool-next')) {
        state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex + 1, poolData.items.length);
        patchQmPoolShowcaseDom();
        return;
      }
      if (target.closest('#qm-pool-inspect') || target.closest('#qm-pool-preview-btn')) {
        if (active) openQmPoolItemLightbox(active);
        return;
      }
      const idxBtn = target.closest<HTMLButtonElement>('[data-qm-pool-idx]');
      if (idxBtn?.dataset.qmPoolIdx !== undefined) {
        state.qm.poolIndex = wrapPoolIndex(Number(idxBtn.dataset.qmPoolIdx) || 0, poolData.items.length);
        patchQmPoolShowcaseDom();
        return;
      }
      const dotBtn = target.closest<HTMLButtonElement>('[data-qm-pool-dot]');
      if (dotBtn?.dataset.qmPoolDot !== undefined) {
        state.qm.poolIndex = wrapPoolIndex(Number(dotBtn.dataset.qmPoolDot) || 0, poolData.items.length);
        patchQmPoolShowcaseDom();
      }
    });
  });
}

export function patchQmPoolShowcaseDom(): void {
  const host = document.getElementById('qm-pool-showcase');
  if (!host) return;
  const { poolData, html } = prepareQmPoolShowcaseRender();
  if (poolData.items.length === 0) return;
  setHtmlPreservingImages(host, html);
  ensureQmPoolShowcaseDelegation(host);
}

export function handleQuickMatchCardsInspected(returnedPaths: ReadonlySet<string>): void {
  const affectsQm =
    state.localMaps.some((m) => m.maxPlayers === 2 && returnedPaths.has(m.path)) ||
    getQuickMatchShowcasePool().items.some(
      (it) => Boolean(it.localEntry?.path && returnedPaths.has(it.localEntry.path))
    );
  if (affectsQm) {
    patchQmPoolShowcaseDom();
  }
}

export function renderQuickMatch(stage: HTMLElement, ctx: QuickMatchViewContext): void {
  activeQmViewCtx = ctx;
  cleanupQuickMatchObservers();
  const t = tr().quickMatch;
  const qm = state.qm;
  const activeQm = ctx.isQuickMatchQueued();
  const col = PLAYER_COLORS[qm.colorIdx] || PLAYER_COLORS[2];
  const timerStr = formatElapsedMmSs(qm.elapsed);
  const phaseStr = formatQmSearchWindowLabel(qm.elapsed, state.lang);
  const pct = Math.min(100, 26 + qm.elapsed * 1.2);
  const activeSeason =
    state.online.selectedSeason == null ? state.online.leaderboard?.season : null;
  const seasonBadgeText = isLiveOnline()
    ? activeSeason != null
      ? L(
          `SEASON ${activeSeason} · RANKED 1v1`,
          `第 ${activeSeason} 赛季 · 排位 1v1`,
          `SAISON ${activeSeason} · RANGLISTE 1v1`,
          `ซีซัน ${activeSeason} · จัดอันดับ 1v1`,
          `MÙA ${activeSeason} · XẾP HẠNG 1v1`
        )
      : L('OFF-SEASON · UNRANKED 1v1', '休赛期 · 非排位 1v1', 'NEBENSAISON · UNGEWERTET 1v1', 'นอกซีซัน · ไม่จัดอันดับ 1v1', 'NGOÀI MÙA GIẢI · ĐẤU THƯỜNG 1v1')
    : t.seasonBadge;
  const inTauri = isTauriRuntime();
  const installCheckReady = inTauri
    ? Boolean(state.engine.veraBin && gameFilesReady(state.engine))
    : true;
  const installCheckText = inTauri
    ? installCheckReady
      ? shortVersionLabel()
      : state.engine.veraBin
        ? L('RA2 folder needed', '缺少原版目录', 'RA2-Ordner fehlt', 'ต้องระบุโฟลเดอร์ RA2', 'Thiếu thư mục RA2')
        : L('Engine not configured', '未配置引擎', 'Engine nicht konfiguriert', 'ยังไม่ได้ตั้งค่าเอนจิน', 'Chưa cấu hình engine')
    : state.engine.veraBin
      ? shortVersionLabel()
      : 'YR 1.001 PIN ✓';
  const installCheckClass = installCheckReady ? 'text-[#5ef0a2]' : 'text-[#fbbf24]';
  const showcaseInit = prepareQmPoolShowcaseRender();

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
    </div>
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 items-start">
      <div class="lg:col-span-7 floating-glass rounded-[4px] p-5 space-y-5">
        <div class="flex items-start justify-between gap-4 border-b border-[#52a0f2]/25 pb-4">
          <div>
            <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#2b1e08]/85 border border-[#f59e0b]/55 text-[#fbbf24]">${esc(seasonBadgeText)}</span>
            <h2 class="text-lg font-bold text-white mt-2">${esc(t.osHeading)}</h2>
            <p class="text-xs text-[#98c0e8] mt-1">${esc(t.osDesc)}</p>
          </div>
          <div class="flex items-center gap-3 shrink-0">
            <span data-qm-hero-badge data-badge-key="${esc(!state.user.isGuest && (!isLiveOnline() || (state.online.connected && Boolean(state.user.badge))) ? `${state.user.badge}|${state.lang}` : '')}" class="inline-flex items-center">${
              !state.user.isGuest && (!isLiveOnline() || (state.online.connected && Boolean(state.user.badge)))
                ? renderRankBadgeSvg(state.user.badge, 38, { lang: state.lang, className: 'rank-badge-hero' })
                : ''
            }</span>
            <div class="text-right">
              <div class="text-xs text-[#8cb4de]">${esc(t.yourOs)}</div>
              <div data-qm-hero-os class="text-2xl font-bold font-mono text-white">${
                state.user.isGuest || (isLiveOnline() && (!state.online.connected || (state.user.os <= 0 && state.user.rank <= 0)))
                  ? '—'
                  : state.user.os.toFixed(1)
              }</div>
              <div data-qm-hero-rank class="text-xs text-[#70c0ff] font-mono">${
                !state.user.isGuest && (!isLiveOnline() || state.online.connected) && state.user.rank > 0
                  ? `#${state.user.rank}`
                  : '—'
              }</div>
            </div>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-3 text-xs">
          <div class="space-y-1 text-[#96bce6]">
            <label for="qm-country-sel" class="block">${esc(t.preferredCountry)}</label>
            <div class="flex items-center gap-2">
              ${renderFlagSvg(resolveCountryFlagCode(qm.country), { width: 21, height: 14 })}
              <select id="qm-country-sel" class="sc-input flex-1 min-w-0 h-9 px-2.5 rounded-[2px] text-xs">
                ${COUNTRIES.map((c) => {
                  const fl = resolveCountryFlagCode(c);
                  return `<option value="${c}"${fl ? ` data-flag="${fl}"` : ''} ${qm.country === c ? 'selected' : ''}>${esc(tr().countries[c] || c)}</option>`;
                }).join('')}
              </select>
            </div>
          </div>
          <div class="space-y-1 text-[#96bce6]">
            <span>${esc(t.preferredColor)}</span>
            <button id="qm-color-btn" aria-haspopup="listbox" class="sc-input w-full h-9 px-3 rounded-[2px] text-xs flex items-center justify-between cursor-pointer">
              <span class="flex items-center gap-2"><span class="w-3.5 h-3.5 rounded-[2px]" style="background:${col.hex}; box-shadow:0 0 8px ${col.hex};"></span><span class="text-white">${esc(getColorLabel(col))}</span></span>
              <span class="text-[#7ab6f2]">${esc(t.change)}</span>
            </button>
          </div>
        </div>
        ${
          activeQm
            ? `
          <div id="qm-radar-card" class="p-4 rounded-[4px] border border-[#58b6ff]/60 bg-[#091e3e]/72 shadow-[inset_0_1px_0_rgba(164,218,255,0.18)] space-y-3.5">
            <div class="flex items-center gap-4">
              <div id="qm-radar-dial" class="qm-radar-dial w-[68px] h-[68px] shrink-0 flex items-center justify-center" aria-hidden="true">
                <svg class="absolute inset-0 w-full h-full text-[#5cb8ff]/28" viewBox="0 0 68 68" fill="none">
                  <circle cx="34" cy="34" r="11" stroke="currentColor" stroke-width="1" />
                  <circle cx="34" cy="34" r="21" stroke="currentColor" stroke-width="1" stroke-dasharray="2 2" />
                  <circle cx="34" cy="34" r="30" stroke="currentColor" stroke-width="1" />
                  <line x1="34" y1="3" x2="34" y2="65" stroke="currentColor" stroke-width="0.75" />
                  <line x1="3" y1="34" x2="65" y2="34" stroke="currentColor" stroke-width="0.75" />
                </svg>
                <div class="qm-radar-sweep"></div>
                <span class="qm-radar-blip" style="top: 18px; left: 45px;"></span>
                <span class="qm-radar-blip qm-radar-blip-delayed" style="top: 44px; left: 22px;"></span>
                <span class="relative z-[1] w-2 h-2 rounded-full bg-[#aee4ff] shadow-[0_0_8px_#6ec6ff]"></span>
              </div>
              <div class="flex-1 min-w-0 space-y-1.5">
                <div class="flex items-baseline justify-between gap-2">
                  <span id="qm-searching-heading" class="text-sm font-bold text-white truncate">${esc(formatQmSearchingHeading(qm.pool))}</span>
                  <span id="qm-elapsed-timer" class="font-mono text-lg font-bold text-[#84ceff] tabular-nums shrink-0">${esc(timerStr)}</span>
                </div>
                <div id="qm-window-phase" class="text-[11px] font-mono text-[#8ec2f0] truncate">${esc(phaseStr)}</div>
                <div class="h-1.5 rounded-full bg-[#050f20] overflow-hidden border border-[#52a0f2]/25">
                  <div id="qm-progress-fill" class="h-full bg-gradient-to-r from-[#2563eb] via-[#38bdf8] to-[#7dd3fc] transition-all duration-500" style="width:${pct}%"></div>
                </div>
              </div>
            </div>
            <div id="qm-status-lines-host">${
              state.online.qm.statusLines.length > 0
                ? `<div id="qm-status-lines" class="space-y-1 pt-1 border-t border-[#52a0f2]/18 text-[11px] font-mono text-[#a8d2ff] max-h-24 overflow-y-auto">
                    ${state.online.qm.statusLines.map((line) => `<div>› ${esc(line)}</div>`).join('')}
                  </div>`
                : ''
            }</div>
            <div class="flex items-center gap-2.5 pt-0.5">
              <button id="qm-cancel-btn" class="btn-steel h-9 px-4 rounded-[2px] text-xs font-semibold uppercase tracking-wider cursor-pointer">${esc(t.cancel)}</button>
              ${!isLiveOnline() ? `<button id="qm-sim-btn" class="btn-amber h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(t.simulateFound)}</button>` : ''}
            </div>
          </div>
        `
            : `<div class="pt-1 flex items-center gap-3">
                <button id="qm-start-btn" class="btn-amber h-11 px-10 rounded-[3px] text-sm font-bold uppercase cursor-pointer">${esc(isLiveOnline() && !state.online.connected ? tr().onlineUi.signInBtn + ' · ' + tr().subNav.quickmatch : t.findMatch)}</button>
              </div>`
        }
      </div>
      <div class="lg:col-span-5 floating-glass rounded-[4px] p-4 space-y-3.5">
        <div id="qm-pool-showcase" class="space-y-2.5">${showcaseInit.html}</div>
        <div class="recessed-panel rounded-[2px] p-3.5 space-y-2 text-xs text-[#a4c6ec]">
          <div class="flex justify-between"><span>${esc(t.installCheck)}</span><span id="qm-install-check" class="${installCheckClass} font-mono">${esc(installCheckText)}</span></div>
          <div class="flex justify-between"><span>${esc(t.inQueue)}</span><span id="qm-in-queue-count" class="text-white font-mono">${esc(formatQmQueueCountText(qm.pool))}</span></div>
          <div class="flex justify-between"><span>${esc(t.streamDelay)}</span><span class="text-white font-mono">${esc(t.delayRanked)}</span></div>
        </div>
      </div>
    </div>
  `
  );

  const showcaseHost = document.getElementById('qm-pool-showcase');
  if (showcaseHost && showcaseInit.poolData.items.length > 0) {
    ensureQmPoolShowcaseDelegation(showcaseHost);
  }
  qmShowcaseHdUnsub = subscribeHdPreview((donePath) => {
    if (state.subTab !== 'quickmatch') return;
    const pool = getQuickMatchShowcasePool();
    const isCandidateLocal2p = state.localMaps.some(
      (m) => m.path === donePath && m.maxPlayers === 2
    );
    if (isCandidateLocal2p || pool.items.some((it) => it.localEntry?.path === donePath)) {
      patchQmPoolShowcaseDom();
    }
  });
  qmShowcaseTimer = setInterval(() => {
    if (state.subTab !== 'quickmatch') {
      cleanupQuickMatchObservers();
      return;
    }
    if (
      qmShowcaseHovered ||
      document.hidden ||
      state.engine.backdropMode === 'static' ||
      Boolean(state.engine.running) ||
      document.body.classList.contains('backdrop-paused')
    ) {
      return;
    }
    const showcaseEl = document.getElementById('qm-pool-showcase');
    if (showcaseEl && document.activeElement && showcaseEl.contains(document.activeElement)) {
      return;
    }
    const modalRoot = document.getElementById('modal-root');
    if (modalRoot && !modalRoot.classList.contains('hidden')) return;
    const pool = getQuickMatchShowcasePool();
    if (pool.items.length <= 1) return;
    state.qm.poolIndex = wrapPoolIndex(state.qm.poolIndex + 1, pool.items.length);
    patchQmPoolShowcaseDom();
  }, 6000);

  setStageDelegation(stage, {
    onChange: (_e, target) => {
      if (target.id === 'qm-country-sel') {
        state.qm.country = (target as HTMLSelectElement).value;
        void persistConfig();
        ctx.renderAll();
      }
    },
    onClick: (_e, target) => {
      const colorButton = target.closest<HTMLButtonElement>('#qm-color-btn');
      if (colorButton) {
        openColorPickerMenu({
          anchor: colorButton,
          colors: PLAYER_COLORS.map((color, index) => ({ index, label: getColorLabel(color), hex: color.hex })),
          selectedIndex: state.qm.colorIdx,
          onSelectColor: (index) => {
            state.qm.colorIdx = index;
            void persistConfig();
            ctx.renderAll();
          },
        });
        return;
      }
      if (target.closest('#qm-start-btn') || target.closest('#qm-cancel-btn')) {
        ctx.toggleQuickMatch();
        return;
      }
      if (target.closest('#qm-sim-btn')) {
        if (state.qm.searching) ctx.toggleQuickMatch();
        ctx.openLaunchMatchModal({
          title: L(
            'QUICK MATCH FOUND — RANKED 1v1',
            '匹配成功 — 排位 1v1',
            'SCHNELLSPIEL GEFUNDEN — RANGLISTE 1v1',
            'พบคู่ต่อสู้จับคู่ด่วน — จัดอันดับ 1v1',
            'ĐÃ TÌM THẤY TRẬN — XẾP HẠNG 1v1'
          ),
          subtitle: `vs Kironix (OS 38.2) · ${mapText('tourneyb').name}`,
        });
      }
    },
  });
}
