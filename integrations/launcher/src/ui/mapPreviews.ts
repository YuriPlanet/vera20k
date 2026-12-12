import {
  getCachedMapPreviewPaths,
  inspectMapCardPreviews,
  isTauriRuntime,
  renderMapPreview,
  type LocalMapEntry,
} from '../backend/tauriBridge';
import {
  buildMapPreviewLookupIndex,
  resolveNamedMapPreview,
  type MapPreviewLookupIndex,
  type NamedMapPreviewResult,
} from '../features/mapPreviewLookup';
import { ART, type MapEntry } from '../state/catalog';
import { L, state } from '../state/store';
import { esc, isLightHexColor, pickLongestLabel, resolveEventElement, showToast } from './dom';

interface HdPreviewJob {
  path: string;
  thumbnailOnly: boolean;
}

export interface MapPreviewLifecycleHooks {
  onRequestRenderAll: () => void;
  onQuickMatchCardsInspected?: (returnedPaths: ReadonlySet<string>) => void;
}

let previewHooks: MapPreviewLifecycleHooks = {
  onRequestRenderAll: () => {},
};

export function registerMapPreviewHooks(hooks: MapPreviewLifecycleHooks): void {
  previewHooks = hooks;
}

const hdPreviewQueue: HdPreviewJob[] = [];
let hdPreviewInFlight: HdPreviewJob | null = null;
const hdPreviewListeners = new Set<(mapPath: string) => void>();

let activeMapLibInspectTimer: number | null = null;
export const visibleMapLibPaths = new Set<string>();
const pendingInspectMapPaths = new Set<string>();
let inspectBatchInFlight = false;
let lastCachedHdScanKey = '';

export const loadedOnlinePreviewSrcs = new Set<string>();
const fallbackWiredImages = new WeakSet<HTMLImageElement>();

export const previewRuntime = {
  activeMapLibObserver: null as IntersectionObserver | null,
  activeMapLibHoverTimer: null as number | null,
  lastRoomMapImgSrc: '',
  lastSkirmishMapImgSrc: '',
  lastLobbyMapImgSrc: '',
  lastQmShowcaseImgSrc: '',
  lastPickerMapImgSrc: '',
  pendingStageRenderAfterModal: false,
};

export function cleanupMapLibraryObservers(): void {
  if (previewRuntime.activeMapLibObserver) {
    previewRuntime.activeMapLibObserver.disconnect();
    previewRuntime.activeMapLibObserver = null;
  }
  if (activeMapLibInspectTimer !== null) {
    window.clearTimeout(activeMapLibInspectTimer);
    activeMapLibInspectTimer = null;
  }
  if (previewRuntime.activeMapLibHoverTimer !== null) {
    window.clearTimeout(previewRuntime.activeMapLibHoverTimer);
    previewRuntime.activeMapLibHoverTimer = null;
  }
  visibleMapLibPaths.clear();
  pendingInspectMapPaths.clear();
}

export function subscribeHdPreview(fn: (mapPath: string) => void): () => void {
  hdPreviewListeners.add(fn);
  return () => hdPreviewListeners.delete(fn);
}

export function renderRa2SpawnPinHtml(opts: {
  n: number;
  label?: string;
  x: number;
  y: number;
  attr?: string;
  title?: string;
  occ?: { hex: string; isSelf?: boolean; name?: string } | null;
  size?: 'sm' | 'md' | 'lg';
}): string {
  const { n, label, x, y, attr = '', title, occ, size = 'md' } = opts;
  const sizeCls = size === 'lg' ? 'spawn-pin-lg' : size === 'sm' ? 'spawn-pin-sm' : '';
  const interactive = Boolean(attr);
  const tag = interactive ? 'button' : 'div';
  const occBg = occ?.hex || '';
  const lightBg = occBg ? isLightHexColor(occBg) : false;
  const fg = occBg ? (lightBg ? '#090d14' : '#ffffff') : '#ffd84d';
  const textShadow = occBg
    ? lightBg
      ? '0 1px 0 rgba(255,255,255,0.35)'
      : '0 1px 1px rgba(0,0,0,0.92)'
    : '0 1px 1px rgba(0,0,0,0.95)';
  const styleParts = [
    `left:${x}%`,
    `top:${y}%`,
    `color:${fg}`,
    `text-shadow:${textShadow}`,
  ];
  if (occBg) {
    styleParts.push(`background:${occBg}`);
  }
  const stateCls = occ?.isSelf
    ? 'spawn-pin-self'
    : occBg
      ? 'spawn-pin-taken'
      : 'spawn-pin-open';
  return `<${tag}${interactive ? ` type="button" ${attr}` : ''}${title ? ` title="${esc(title)}"` : ''} style="${styleParts.join('; ')};" class="spawn-pin ${sizeCls} ${stateCls} ${interactive ? '' : 'pointer-events-none'}">${esc(label ?? String(n))}</${tag}>`;
}

export function resetPreviewStabilityState(): void {
  previewRuntime.lastRoomMapImgSrc = '';
  previewRuntime.lastSkirmishMapImgSrc = '';
  previewRuntime.lastLobbyMapImgSrc = '';
  previewRuntime.lastQmShowcaseImgSrc = '';
  previewRuntime.lastPickerMapImgSrc = '';
  previewRuntime.pendingStageRenderAfterModal = false;
  loadedOnlinePreviewSrcs.clear();
  hdPreviewQueue.length = 0;
  hdPreviewInFlight = null;
}

// A zoomed webview can scale container units twice. Use the actual layout box
// for the image and its percentage-based markers, including after a dock resize.
function observeMapFrame(container: HTMLElement): void {
  if (typeof ResizeObserver === 'undefined') return;
  const frame = container.querySelector<HTMLElement>('.map-art-frame');
  if (!frame) return;
  const observer = new ResizeObserver(([entry]) => {
    if (!frame.isConnected) {
      observer.disconnect();
      return;
    }
    const { width, height } = entry.contentRect;
    frame.style.setProperty('--map-width', width + 'px');
    frame.style.setProperty('--map-height', height + 'px');
  });
  observer.observe(frame);
}

/**
 * Replaces `container.innerHTML` while recycling already-decoded `<img>` elements whose
 * `src` attribute is unchanged. Parses incoming markup inside an inert `<template>` first
 * so matched `<img>` elements never enter the live document or initiate wasted async decodes.
 */
export function setHtmlPreservingImages(container: HTMLElement, html: string): void {
  const reusableBySrc = new Map<string, HTMLImageElement[]>();
  container.querySelectorAll('img').forEach((img) => {
    const src = img.getAttribute('src');
    if (!src || !img.complete || img.naturalWidth <= 0 || img.classList.contains('hidden')) return;
    let pool = reusableBySrc.get(src);
    if (!pool) {
      pool = [];
      reusableBySrc.set(src, pool);
    }
    pool.push(img);
  });

  if (reusableBySrc.size === 0) {
    container.innerHTML = html;
    observeMapFrame(container);
    return;
  }

  const tpl = document.createElement('template');
  tpl.innerHTML = html;
  const swaps: Array<{ marker: HTMLSpanElement; img: HTMLImageElement }> = [];

  tpl.content.querySelectorAll('img').forEach((nextImg) => {
    const src = nextImg.getAttribute('src');
    if (!src) return;
    const prevImg = reusableBySrc.get(src)?.shift();
    if (!prevImg) return;

    for (const name of prevImg.getAttributeNames()) {
      if (name === 'src') continue;
      if (!nextImg.hasAttribute(name)) prevImg.removeAttribute(name);
    }
    for (const attr of Array.from(nextImg.attributes)) {
      if (attr.name === 'src') continue;
      if (prevImg.getAttribute(attr.name) !== attr.value) {
        prevImg.setAttribute(attr.name, attr.value);
      }
    }
    prevImg.classList.remove('map-fade');
    if (prevImg.hasAttribute('data-online-preview-img')) {
      prevImg.classList.remove('opacity-0');
      prevImg.classList.add('opacity-100');
    }
    const marker = document.createElement('span');
    nextImg.replaceWith(marker);
    swaps.push({ marker, img: prevImg });
  });

  container.replaceChildren(tpl.content);
  observeMapFrame(container);

  for (const { marker, img } of swaps) {
    marker.replaceWith(img);
    if (img.hasAttribute('data-online-preview-img')) {
      img.parentElement
        ?.querySelector<HTMLElement>('[data-online-preview-skeleton]')
        ?.classList.add('hidden');
    }
  }
}

export function theaterFallbackArt(theater?: string | null): string {
  if (theater === 'Snow') return ART.snow;
  if (theater === 'Desert') return ART.desert;
  if (theater === 'Urban' || theater === 'NewUrban') return ART.urban;
  return ART.veralive;
}

export function getMapCardVisual(mapPath: string, _theater?: string | null): {
  src: string | null;
  kind: 'hd' | 'preview-pack' | 'fallback';
  isRendering: boolean;
} {
  const full = state.hdPreviews[mapPath];
  if (full) {
    return {
      src: full.thumbDataUrl || full.dataUrl,
      kind: 'hd',
      isRendering: false,
    };
  }
  const card = state.mapCardPreviews[mapPath];
  if (card?.dataUrl && card.kind === 'hd') {
    return {
      src: card.dataUrl,
      kind: 'hd',
      isRendering: false,
    };
  }
  const isRendering = state.hdPreviewLoading.has(mapPath);
  if (card?.dataUrl && card.kind === 'preview-pack') {
    return {
      src: card.dataUrl,
      kind: 'preview-pack',
      isRendering,
    };
  }
  return {
    src: null,
    kind: 'fallback',
    isRendering,
  };
}

export function renderMapCardStatusBadgeHtml(_kind: 'hd' | 'preview-pack' | 'fallback', isRendering: boolean): string {
  if (isRendering) {
    return `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/85 border border-[#5cb0ff]/40 text-[#9dd4ff] inline-flex items-center gap-1"><span class="w-1.5 h-1.5 rounded-full bg-[#62c0ff] animate-pulse"></span>${esc(L('Rendering', '渲染中', 'Rendert', 'กำลังเรนเดอร์', 'Đang kết xuất'))}</span>`;
  }
  return '';
}

export function countLocalCachedHdMaps(): number {
  let count = 0;
  for (const m of state.localMaps) {
    if (
      state.cachedHdMapPaths.has(m.path) ||
      state.hdPreviews[m.path] ||
      state.mapCardPreviews[m.path]?.kind === 'hd'
    ) {
      count += 1;
    }
  }
  return count;
}

export function getBatchHdButtonLabels(): { stop: string; ready: string; missing: string; sizeLabel: string } {
  const stop = L('Stop HD Render', '停止高清预渲染', 'HD-Render stoppen', 'หยุดเรนเดอร์ HD', 'Dừng kết xuất HD');
  const ready = L('All HD Ready ✓', '全部高清就绪 ✓', 'Alle HD bereit ✓', 'HD ครบทุกแผนที่ ✓', 'Đã đủ ảnh HD ✓');
  const missing = L('Render Missing HD', '预渲染缺失高清', 'Fehlende HD rendern', 'เรนเดอร์ HD ที่ขาด', 'Kết xuất ảnh HD thiếu');
  return { stop, ready, missing, sizeLabel: pickLongestLabel(stop, ready, missing) };
}

export function patchMapLibraryToolbarStats(): void {
  const progressEl = document.getElementById('ml-hd-progress');
  const batchBtn = document.getElementById('ml-batch-hd-btn') as HTMLButtonElement | null;
  if (!progressEl && !batchBtn) return;
  const total = state.localMaps.length;
  const cached = countLocalCachedHdMaps();
  if (progressEl) {
    progressEl.textContent = L(`${cached} / ${total} HD`, `${cached} / ${total} 高清已缓存`, `${cached} / ${total} HD`, `${cached} / ${total} HD`, `${cached} / ${total} HD`);
  }
  if (batchBtn) {
    const allDone = total > 0 && cached >= total;
    const labels = getBatchHdButtonLabels();
    batchBtn.disabled = allDone && !state.collectionBatchRendering;
    batchBtn.className = `h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer stable-label-btn ${
      state.collectionBatchRendering
        ? 'btn-amber'
        : allDone
          ? 'btn-steel opacity-55 cursor-default'
          : 'btn-steel'
    }`;
    batchBtn.dataset.sizeLabel = labels.sizeLabel;
    const activeText = state.collectionBatchRendering
      ? labels.stop
      : allDone
        ? labels.ready
        : labels.missing;
    batchBtn.innerHTML = `<span>${esc(activeText)}</span>`;
  }
}

export function patchMapLibraryCardDom(mapPath: string): void {
  if (state.subTab !== 'maps') return;
  const stage = document.getElementById('main-stage');
  if (!stage) return;
  const localEntry = state.localMaps.find((m) => m.path === mapPath);
  const vis = getMapCardVisual(mapPath, localEntry?.theater);
  stage.querySelectorAll<HTMLElement>('[data-map-card-path]').forEach((cardEl) => {
    if (cardEl.dataset.mapCardPath !== mapPath || cardEl.hasAttribute('data-online-card-sha')) return;
    cardEl.dataset.previewKind = vis.kind;
    const img = cardEl.querySelector<HTMLImageElement>('[data-map-card-img]');
    if (img) {
      if (vis.src) {
        const nextSrc = vis.src;
        const curSrc = img.getAttribute('src');
        if (curSrc !== nextSrc) {
          img.dataset.pendingSrc = nextSrc;
          const canAsyncPredecode =
            Boolean(curSrc) &&
            typeof Image !== 'undefined' &&
            typeof Image.prototype.decode === 'function' &&
            !/jsdom/i.test(navigator.userAgent || '');
          if (canAsyncPredecode) {
            const pre = new Image();
            pre.src = nextSrc;
            void pre
              .decode()
              .catch(() => {})
              .finally(() => {
                if (cardEl.isConnected && img.dataset.pendingSrc === nextSrc) {
                  delete img.dataset.pendingSrc;
                  img.src = nextSrc;
                  img.classList.remove('opacity-0');
                  img.classList.add('opacity-100');
                }
              });
          } else {
            delete img.dataset.pendingSrc;
            img.src = nextSrc;
          }
        }
        img.classList.remove('opacity-0');
        img.classList.add('opacity-100');
      } else {
        delete img.dataset.pendingSrc;
        img.removeAttribute('src');
        img.classList.remove('opacity-100');
        img.classList.add('opacity-0');
      }
    }
    const badgeHost = cardEl.querySelector<HTMLElement>('[data-map-card-badge]');
    if (badgeHost) {
      badgeHost.innerHTML = renderMapCardStatusBadgeHtml(vis.kind, vis.isRendering);
    }
  });
  patchMapLibraryToolbarStats();
}

export function cancelQueuedCollectionThumb(mapPath: string): void {
  if (state.collectionBatchRendering) return;
  const idx = hdPreviewQueue.findIndex((j) => j.path === mapPath && j.thumbnailOnly);
  if (idx >= 0) {
    hdPreviewQueue.splice(idx, 1);
    if (hdPreviewInFlight?.path !== mapPath) {
      state.hdPreviewLoading.delete(mapPath);
      patchMapLibraryCardDom(mapPath);
    }
  }
}

export function pumpCollectionBatchRender(): void {
  if (!state.collectionBatchRendering) return;
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    state.collectionBatchRendering = false;
    patchMapLibraryToolbarStats();
    return;
  }
  if (hdPreviewInFlight || hdPreviewQueue.length > 0) return;

  const nextMissing = state.localMaps.find(
    (m) =>
      !state.cachedHdMapPaths.has(m.path) &&
      !state.hdPreviews[m.path] &&
      state.mapCardPreviews[m.path]?.kind !== 'hd' &&
      !state.hdPreviewFailed.has(m.path)
  );
  if (!nextMissing) {
    state.collectionBatchRendering = false;
    patchMapLibraryToolbarStats();
    showToast(
      L(
        'All local maps rendered in HD ✓',
        '所有本地地图高清预览已缓存 ✓',
        'Alle lokalen Karten in HD gerendert ✓',
        'เรนเดอร์ตัวอย่าง HD ครบทุกแผนที่ในเครื่องแล้ว ✓',
        'Đã kết xuất HD cho toàn bộ bản đồ trên máy ✓'
      ),
      'success'
    );
    return;
  }
  ensureHdPreview(nextMissing.path, false, true);
}

export function refreshCachedHdMapPaths(force = false): void {
  if (!isTauriRuntime() || state.localMaps.length === 0) return;
  const paths = state.localMaps.map((m) => m.path);
  const key = `${state.engine.veraBin || ''}|${paths.length}|${paths[0] || ''}|${paths[paths.length - 1] || ''}`;
  if (!force && key === lastCachedHdScanKey) return;
  lastCachedHdScanKey = key;
  void getCachedMapPreviewPaths(state.engine.veraBin, paths)
    .then((cached) => {
      if (lastCachedHdScanKey !== key) return;
      for (const p of cached) state.cachedHdMapPaths.add(p);
      patchMapLibraryToolbarStats();
    })
    .catch(() => {});
}

export function flushInspectMapCardBatch(): void {
  if (activeMapLibInspectTimer !== null) {
    window.clearTimeout(activeMapLibInspectTimer);
    activeMapLibInspectTimer = null;
  }
  if (inspectBatchInFlight || pendingInspectMapPaths.size === 0 || !isTauriRuntime()) return;
  const batch: string[] = [];
  for (const p of pendingInspectMapPaths) {
    batch.push(p);
    pendingInspectMapPaths.delete(p);
    if (batch.length >= 16) break;
  }
  if (batch.length === 0) return;
  inspectBatchInFlight = true;
  void inspectMapCardPreviews(state.engine.veraBin, batch)
    .then((items) => {
      for (const item of items) {
        state.mapCardInspected.add(item.path);
        const existing = state.mapCardPreviews[item.path];
        if (!existing || existing.kind !== 'hd' || item.kind === 'hd') {
          state.mapCardPreviews[item.path] = item;
        }
        if (item.kind === 'hd') {
          state.cachedHdMapPaths.add(item.path);
        }
        patchMapLibraryCardDom(item.path);
        if (
          item.kind !== 'hd' &&
          visibleMapLibPaths.has(item.path) &&
          !state.hdPreviewFailed.has(item.path)
        ) {
          ensureHdPreview(item.path, false, true);
        }
      }
      const returned = new Set(items.map((i) => i.path));
      for (const p of batch) {
        if (!returned.has(p)) {
          state.mapCardInspected.add(p);
          if (visibleMapLibPaths.has(p) && !state.hdPreviewFailed.has(p)) {
            ensureHdPreview(p, false, true);
          }
        }
      }
      if (state.subTab === 'quickmatch') {
        previewHooks.onQuickMatchCardsInspected?.(returned);
      }
      if (
        items.some((i) => Boolean(i.dataUrl)) &&
        (state.subTab === 'replays' || state.subTab === 'lobbies' || state.subTab === 'watch')
      ) {
        const modalOpen = !document.getElementById('modal-root')?.classList.contains('hidden');
        if (!modalOpen) {
          previewHooks.onRequestRenderAll();
        } else {
          previewRuntime.pendingStageRenderAfterModal = true;
        }
      }
    })
    .catch(() => {})
    .finally(() => {
      inspectBatchInFlight = false;
      if (pendingInspectMapPaths.size > 0) {
        flushInspectMapCardBatch();
      }
    });
}

export function scheduleMapCardInspect(mapPath: string): void {
  if (!isTauriRuntime() || !mapPath) return;
  if (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd') {
    patchMapLibraryCardDom(mapPath);
    return;
  }
  if (state.mapCardInspected.has(mapPath)) {
    if (visibleMapLibPaths.has(mapPath) && !state.hdPreviewFailed.has(mapPath)) {
      ensureHdPreview(mapPath, false, true);
    }
    return;
  }
  pendingInspectMapPaths.add(mapPath);
  if (activeMapLibInspectTimer !== null) return;
  activeMapLibInspectTimer = window.setTimeout(() => {
    activeMapLibInspectTimer = null;
    flushInspectMapCardBatch();
  }, 24);
}

export function pumpHdPreviewQueue(): void {
  if (hdPreviewInFlight) return;
  if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
    hdPreviewQueue.length = 0;
    return;
  }
  while (hdPreviewQueue.length > 0) {
    const job = hdPreviewQueue.shift()!;
    const alreadyDone = job.thumbnailOnly
      ? Boolean(state.hdPreviews[job.path] || state.mapCardPreviews[job.path]?.kind === 'hd')
      : Boolean(state.hdPreviews[job.path]);
    if (alreadyDone || state.hdPreviewFailed.has(job.path)) {
      state.hdPreviewLoading.delete(job.path);
      patchMapLibraryCardDom(job.path);
      continue;
    }
    hdPreviewInFlight = job;
    state.hdPreviewLoading.add(job.path);
    patchMapLibraryCardDom(job.path);

    const renderPromise = job.thumbnailOnly
      ? renderMapPreview(state.engine.veraBin, state.engine.ra2Dir, job.path, 1600, 1200, true)
      : renderMapPreview(state.engine.veraBin, state.engine.ra2Dir, job.path, 1600, 1200);

    void renderPromise
      .then((preview) => {
        if (preview) {
          state.cachedHdMapPaths.add(job.path);
          state.mapCardInspected.add(job.path);
          state.mapCardPreviews[job.path] = {
            path: job.path,
            sha256: preview.sha256,
            kind: 'hd',
            dataUrl: preview.thumbDataUrl || preview.dataUrl,
            markers: preview.markers,
          };
          if (!job.thumbnailOnly) {
            state.hdPreviews[job.path] = preview;
          }
        } else {
          state.hdPreviewFailed.add(job.path);
        }
      })
      .catch(() => {
        state.hdPreviewFailed.add(job.path);
      })
      .finally(() => {
        state.hdPreviewLoading.delete(job.path);
        if (hdPreviewInFlight === job) hdPreviewInFlight = null;
        hdPreviewListeners.forEach((cb) => cb(job.path));
        if (state.subTab === 'maps') {
          patchMapLibraryCardDom(job.path);
        } else if (!job.thumbnailOnly) {
          const modalOpen = !document.getElementById('modal-root')?.classList.contains('hidden');
          if (!modalOpen || hdPreviewListeners.size === 0) {
            previewRuntime.pendingStageRenderAfterModal = false;
            previewHooks.onRequestRenderAll();
          } else {
            previewRuntime.pendingStageRenderAfterModal = true;
          }
        }
        pumpHdPreviewQueue();
        if (!hdPreviewInFlight && hdPreviewQueue.length === 0 && state.collectionBatchRendering) {
          pumpCollectionBatchRender();
        }
      });
    return;
  }
  if (state.collectionBatchRendering) {
    pumpCollectionBatchRender();
  }
}

export function ensureHdPreview(
  mapPath: string | null | undefined,
  priority = true,
  thumbnailOnly = false
): void {
  if (!mapPath || !isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) return;
  if (state.hdPreviewFailed.has(mapPath)) return;
  if (!thumbnailOnly && state.hdPreviews[mapPath]) return;
  if (thumbnailOnly && (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd')) {
    return;
  }
  if (hdPreviewInFlight?.path === mapPath) {
    if (thumbnailOnly || !hdPreviewInFlight.thumbnailOnly) return;
  }
  const existingIdx = hdPreviewQueue.findIndex((j) => j.path === mapPath);
  if (existingIdx >= 0) {
    const existing = hdPreviewQueue[existingIdx];
    if (!thumbnailOnly) existing.thumbnailOnly = false;
    if (priority && existingIdx > 0) {
      hdPreviewQueue.splice(existingIdx, 1);
      hdPreviewQueue.unshift(existing);
    }
    return;
  }
  state.hdPreviewLoading.add(mapPath);
  const job: HdPreviewJob = { path: mapPath, thumbnailOnly };
  if (priority) hdPreviewQueue.unshift(job);
  else hdPreviewQueue.push(job);
  patchMapLibraryCardDom(mapPath);
  pumpHdPreviewQueue();
}

export function findMatchingLocalMapForFeatured(featuredId: string, previewCapacity?: number): LocalMapEntry | null {
  if (state.localMaps.length === 0) return null;
  const keywords: Record<string, string[]> = {
    heck: ['heck_freezes_over', 'heck freezes over', 'heck'],
    bayofpigs: ['bay_of_pigs', 'bay of pigs', 'bayopigs', 'malaboo_bay', 'octo_bay', 'bay'],
    tourofegypt: ['tour_of_egypt', 'tour of egypt', 'egypt'],
    tourneyb: ['official_tournament_map', 'tournament_map', 'tournament'],
    arctic30: ['arctic_circle_30', 'arctic_circle_16', 'arctic_circle', 'arctic circle', 'arctic'],
    survival5: ['winter_survival', 'hard_survival', 'survival'],
    countryswing: ['country_swing', 'country swing'],
    southpacific: ['south_pacific', 'south pacific', 'emerald_island', 'pacific'],
  };
  const keys = keywords[featuredId];
  if (!keys) return null;
  for (const kw of keys) {
    const found = state.localMaps.find(
      (m) => (previewCapacity === undefined || m.maxPlayers === previewCapacity)
        && (m.name.toLowerCase().includes(kw) || m.filename.toLowerCase().includes(kw))
    );
    if (found) return found;
  }
  return null;
}

export function getFeaturedMapPreview(map: MapEntry, priority = true): {
  src: string;
  isLiveHd: boolean;
  isLoading: boolean;
  spawns: { n: number; x: number; y: number }[];
  sha: string;
  localPath: string | null;
} {
  // A custom map may share a featured name but have a different set of starts.
  // Explicit room paths bypass this fallback in getActiveRoomMapPreview.
  const localMatch = findMatchingLocalMapForFeatured(map.id, map.capacity);
  if (localMatch) {
    const cached = state.hdPreviews[localMatch.path];
    if (cached) {
      return {
        src: cached.dataUrl,
        isLiveHd: true,
        isLoading: false,
        spawns: cached.markers.length > 0 ? cached.markers : map.spawns,
        sha: cached.sha256,
        localPath: localMatch.path,
      };
    }
    ensureHdPreview(localMatch.path, priority);
    return {
      src: map.art,
      isLiveHd: false,
      isLoading: state.hdPreviewLoading.has(localMatch.path),
      spawns: map.spawns,
      sha: map.digest,
      localPath: localMatch.path,
    };
  }
  return { src: map.art, isLiveHd: false, isLoading: false, spawns: map.spawns, sha: map.digest, localPath: null };
}

export function wirePreviewFallbackImages(container: ParentNode): void {
  container.querySelectorAll<HTMLImageElement>('img[data-preview-fallback-src]').forEach((img) => {
    if (fallbackWiredImages.has(img)) return;
    fallbackWiredImages.add(img);
    img.addEventListener('error', () => {
      if (img.dataset.fallbackApplied === '1') return;
      img.dataset.fallbackApplied = '1';
      const sha = img.dataset.previewOnlineSha;
      if (sha) state.onlinePreviewFailed.add(sha);
      const fb = img.dataset.previewFallbackSrc;
      if (fb && img.getAttribute('src') !== fb) {
        img.src = fb;
      }
    });
  });
}

export function buildCurrentMapPreviewIndex(): MapPreviewLookupIndex {
  return buildMapPreviewLookupIndex(state.localMaps, state.online.catalog?.maps || []);
}

export function resolvePreviewForMapName(
  rawMapName: string | null | undefined,
  featuredFallback: MapEntry,
  index: MapPreviewLookupIndex,
  opts: { fullSize?: boolean; warmLocal?: boolean; allowFeaturedFallback?: boolean } = {}
): NamedMapPreviewResult {
  const { fullSize = false, warmLocal = false, allowFeaturedFallback = false } = opts;
  const named = resolveNamedMapPreview({
    rawMapName,
    index,
    hdPreviews: state.hdPreviews,
    mapCardPreviews: state.mapCardPreviews,
    hdPreviewLoading: state.hdPreviewLoading,
    onlinePreviewFailed: state.onlinePreviewFailed,
    lobbyUrl: state.online.lobbyUrl,
    fallbackArt: featuredFallback.art,
    fallbackSpawns: allowFeaturedFallback ? featuredFallback.spawns : [],
    theaterFallbackArt,
    fullSize,
  });
  const capacity = named.localMap?.maxPlayers ?? named.onlineMap?.players;
  const wrongCapacity = capacity != null && capacity > 0 && capacity !== featuredFallback.capacity;
  if (allowFeaturedFallback && (wrongCapacity || (!named.localMap && !named.onlineMap))) {
    const feat = getFeaturedMapPreview(featuredFallback, warmLocal);
    return {
      src: feat.src,
      fallbackSrc: featuredFallback.art,
      isWeb: false,
      isLiveHd: feat.isLiveHd,
      isLoading: feat.isLoading,
      onlineSha: null,
      onlineMap: null,
      localMap: feat.localPath ? state.localMaps.find((lm) => lm.path === feat.localPath) || null : null,
      spawns: feat.spawns,
      sha: feat.sha,
    };
  }
  if (named.localMap) {
    if (warmLocal && !state.hdPreviews[named.localMap.path]) {
      ensureHdPreview(named.localMap.path, true);
      named.isLoading =
        !named.isWeb &&
        !state.hdPreviews[named.localMap.path] &&
        state.hdPreviewLoading.has(named.localMap.path);
    } else if (!warmLocal && !named.isLiveHd && !named.isWeb && !state.mapCardInspected.has(named.localMap.path)) {
      scheduleMapCardInspect(named.localMap.path);
    }
  }
  return named;
}

export function getActiveRoomMapPreview(map: MapEntry): {
  src: string;
  isLiveHd: boolean;
  isLoading: boolean;
  spawns: { n: number; x: number; y: number }[];
  sha: string;
  localPath: string | null;
  localEntry: LocalMapEntry | null;
} {
  const localPath = state.online.room.localMapPath;
  if (localPath) {
    const localEntry = state.localMaps.find((m) => m.path === localPath) || null;
    const cached = state.hdPreviews[localPath];
    if (cached) {
      return {
        src: cached.dataUrl,
        isLiveHd: true,
        isLoading: false,
        spawns: cached.markers.length > 0 ? cached.markers : map.spawns,
        sha: cached.sha256,
        localPath,
        localEntry,
      };
    }
    ensureHdPreview(localPath, true);
    return {
      src: localEntry ? theaterFallbackArt(localEntry.theater) : map.art,
      isLiveHd: false,
      isLoading: state.hdPreviewLoading.has(localPath),
      spawns: map.spawns,
      sha: map.digest,
      localPath,
      localEntry,
    };
  }
  const feat = getFeaturedMapPreview(map, true);
  const localEntry = feat.localPath ? state.localMaps.find((m) => m.path === feat.localPath) || null : null;
  return { ...feat, localEntry };
}

interface DelegatedTeamDragConfig {
  rowAttr: string;
  zoneAttr: string;
  onMoveSeat: (seatId: string, targetTeam: number) => void;
}

const teamDragConfigs = new WeakMap<HTMLElement, DelegatedTeamDragConfig>();
let activeTeamDragCleanup: (() => void) | null = null;

export function cleanupActiveTeamDrag(): void {
  activeTeamDragCleanup?.();
  activeTeamDragCleanup = null;
}

export function clearTeamDragOnContainer(root: HTMLElement): void {
  cleanupActiveTeamDrag();
  teamDragConfigs.delete(root);
}

/**
 * Delegated pointer drag-and-drop for team rosters (`Room Studio` and `Skirmish`).
 * Binds a single `pointerdown` listener per container element instead of attaching
 * per-row listeners on every render.
 */
export function wireTeamDragAndDrop(
  root: HTMLElement,
  rowAttr: string,
  zoneAttr: string,
  onMoveSeat: (seatId: string, targetTeam: number) => void
): void {
  cleanupActiveTeamDrag();
  const alreadyWired = teamDragConfigs.has(root);
  teamDragConfigs.set(root, { rowAttr, zoneAttr, onMoveSeat });
  if (alreadyWired) return;

  root.addEventListener('pointerdown', (downEvent) => {
    if (downEvent.button !== 0) return;
    const cfg = teamDragConfigs.get(root);
    if (!cfg) return;
    const targetEl = resolveEventElement(downEvent.target);
    if (targetEl?.closest('select, button, input, option, a')) return;
    const row = targetEl?.closest<HTMLElement>(`[${cfg.rowAttr}]`);
    if (!row || !root.contains(row)) return;
    const seatId = row.getAttribute(cfg.rowAttr);
    if (!seatId) return;

    cleanupActiveTeamDrag();

    const zones = Array.from(root.querySelectorAll<HTMLElement>(`[${cfg.zoneAttr}]`));
    const clearAllOver = () => zones.forEach((z) => z.classList.remove('drag-over'));

    const findDropZone = (x: number, y: number): HTMLElement | null => {
      if (typeof document.elementFromPoint === 'function') {
        const hit = document.elementFromPoint(x, y) as HTMLElement | null;
        const matched = hit?.closest<HTMLElement>(`[${cfg.zoneAttr}]`) || null;
        if (matched && zones.includes(matched)) return matched;
      }
      for (const z of zones) {
        const rect = z.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0 && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom) {
          return z;
        }
      }
      return null;
    };

    const startX = downEvent.clientX;
    const startY = downEvent.clientY;
    const rect = row.getBoundingClientRect();
    const offsetX = startX - rect.left;
    const offsetY = startY - rect.top;
    const pointerId = downEvent.pointerId;
    let dragging = false;
    let ghost: HTMLElement | null = null;
    let hoveredZone: HTMLElement | null = null;

    const updateHover = (x: number, y: number) => {
      const nextZone = findDropZone(x, y);
      if (nextZone !== hoveredZone) {
        hoveredZone?.classList.remove('drag-over');
        hoveredZone = nextZone;
        hoveredZone?.classList.add('drag-over');
      }
    };

    const startDrag = (x: number, y: number) => {
      dragging = true;
      row.classList.add('is-dragging');
      document.body.classList.add('is-dragging-seat');
      ghost = row.cloneNode(true) as HTMLElement;
      ghost.removeAttribute('id');
      ghost.removeAttribute(cfg.rowAttr);
      ghost.querySelectorAll('[id]').forEach((el) => el.removeAttribute('id'));
      ghost.setAttribute('aria-hidden', 'true');
      ghost.classList.remove('is-dragging');
      ghost.classList.add('roster-drag-ghost');
      if (rect.width > 0) ghost.style.width = `${rect.width}px`;
      if (rect.height > 0) ghost.style.height = `${rect.height}px`;
      ghost.style.transform = `translate3d(${x - offsetX}px, ${y - offsetY}px, 0) scale(1.015)`;
      document.body.appendChild(ghost);
      updateHover(x, y);
    };

    const onMove = (e: PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      if (!dragging) {
        if (Math.hypot(e.clientX - startX, e.clientY - startY) < 4) return;
        startDrag(e.clientX, e.clientY);
      } else if (ghost) {
        ghost.style.transform = `translate3d(${e.clientX - offsetX}px, ${e.clientY - offsetY}px, 0) scale(1.015)`;
        updateHover(e.clientX, e.clientY);
      }
    };

    const cleanup = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('blur', onCancel);
      window.removeEventListener('keydown', onKeyDown);
      row.classList.remove('is-dragging');
      document.body.classList.remove('is-dragging-seat');
      ghost?.remove();
      ghost = null;
      hoveredZone = null;
      clearAllOver();
      if (activeTeamDragCleanup === cleanup) activeTeamDragCleanup = null;
    };

    const onUp = (e: PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      const wasDragging = dragging;
      const dropZone = wasDragging ? findDropZone(e.clientX, e.clientY) || hoveredZone : null;
      cleanup();
      if (wasDragging && dropZone) {
        const targetTeam = Number(dropZone.getAttribute(cfg.zoneAttr));
        if (Number.isInteger(targetTeam) && targetTeam >= 0) {
          cfg.onMoveSeat(seatId, targetTeam);
        }
      }
    };

    const onCancel = () => cleanup();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') cleanup();
    };

    activeTeamDragCleanup = cleanup;
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
    window.addEventListener('blur', onCancel);
    window.addEventListener('keydown', onKeyDown);
  });
}
