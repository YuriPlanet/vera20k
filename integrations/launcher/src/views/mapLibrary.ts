import { capacityMatches, filterSelect, generatedMap, isChoice, mapDimensions, mapWords, rememberView, sizeMatches } from '../features/mapBrowser';
import { playText } from '../features/playText';
import {
  downloadOnlineMap,
  isTauriRuntime,
  openInFileManager,
  pickMapFilesMultiDialog,
  type HdMapPreview,
  type LocalMapEntry,
  type OnlineCatalogMap,
} from "../backend/tauriBridge";
import {
  lookupMapMastery,
  recordLauncherAchievementAction,
  renderMapMasteryPipsHtml,
  saveAchievementRecord,
  type EvaluatedAchievement,
} from "../features/achievementBadges";
import { buildDiscordSeedInviteText, copyTextToClipboard } from "../features/invites";
import { I18N } from "../i18n/translations";
import {
  getMapSortOptions,
  normalizeMapSortMode,
  sortLocalMaps,
  sortOnlineMaps,
  type MapSortMode,
} from "../features/mapLibraryTools";
import {
  renderPreflightBannerHtml,
  wirePreflightBanner,
  type PreflightBannerHandlers,
  type PreflightEngineSnapshot,
} from "../features/preflight";
import {
  ONLINE_MAP_CATEGORIES,
  formatOnlineMapCardTags,
  matchesOnlineMapCategory,
} from "../features/rmgAndChat";
import { MAPS, type HostMapDraft } from "../state/catalog";
import { persistConfig, recordRecentMap } from "../state/persistence";
import {
  L,
  canEditActiveRoomMap,
  esc,
  hasActiveRoom,
  isLiveOnline,
  mapText,
  state,
  tr,
} from "../state/store";
import {
  formatBytes,
  joinSubdirPath,
  normalizePathForCompare,
  showToast,
} from "../ui/dom";
import {
  cancelQueuedCollectionThumb,
  cleanupMapLibraryObservers,
  countLocalCachedHdMaps,
  ensureHdPreview,
  flushInspectMapCardBatch,
  getBatchHdButtonLabels,
  getFeaturedMapPreview,
  getMapCardVisual,
  loadedOnlinePreviewSrcs,
  patchMapLibraryToolbarStats,
  previewRuntime,
  pumpCollectionBatchRender,
  refreshCachedHdMapPaths,
  renderMapCardStatusBadgeHtml,
  scheduleMapCardInspect,
  setHtmlPreservingImages,
  theaterFallbackArt,
  visibleMapLibPaths,
} from "../ui/mapPreviews";
import {
  guessFeaturedMapId,
  lobbyHostLabel,
  setSkirmishMapPath,
} from "../ui/rosterAndLobbyFormat";

export function stripMapExtLower(fileName: string): string {
  return fileName.trim().toLowerCase().replace(/\.(map|yrm|mpr)$/i, '');
}

export interface LocalMapLookupIndex {
  byNormPath: Map<string, LocalMapEntry>;
  byLowerFile: Map<string, LocalMapEntry[]>;
  byStem: Map<string, LocalMapEntry[]>;
  byLowerName: Map<string, LocalMapEntry[]>;
}

export function buildLocalMapIndex(localMaps: readonly LocalMapEntry[]): LocalMapLookupIndex {
  const byNormPath = new Map<string, LocalMapEntry>();
  const byLowerFile = new Map<string, LocalMapEntry[]>();
  const byStem = new Map<string, LocalMapEntry[]>();
  const byLowerName = new Map<string, LocalMapEntry[]>();
  const push = (map: Map<string, LocalMapEntry[]>, key: string, entry: LocalMapEntry) => {
    const arr = map.get(key);
    if (arr) arr.push(entry);
    else map.set(key, [entry]);
  };
  for (const m of localMaps) {
    byNormPath.set(normalizePathForCompare(m.path), m);
    push(byLowerFile, m.filename.toLowerCase(), m);
    push(byStem, stripMapExtLower(m.filename), m);
    push(byLowerName, m.name.trim().toLowerCase(), m);
  }
  return { byNormPath, byLowerFile, byStem, byLowerName };
}

export function findLocalMapForOnlineEntry(
  om: OnlineCatalogMap,
  index?: LocalMapLookupIndex
): LocalMapEntry | null {
  if (state.localMaps.length === 0) return null;
  const idx = index || buildLocalMapIndex(state.localMaps);
  const matchesSize = (m: LocalMapEntry) => !om.byteLength || m.sizeBytes === om.byteLength;

  if (om.installedPath) {
    const byPath = idx.byNormPath.get(normalizePathForCompare(om.installedPath));
    if (byPath) return byPath;
  }

  const targetStem = stripMapExtLower(om.fileName);
  const shaLower = om.sha256.trim().toLowerCase();
  // Prefer content-disambiguated `<stem>-<sha8>.map` ahead of exact/stem filenames on collisions.
  if (/^[0-9a-f]{64}$/.test(shaLower)) {
    const shaCandidates = idx.byStem.get(`${targetStem}-${shaLower.slice(0, 8)}`);
    const byShaStem = shaCandidates?.find(matchesSize);
    if (byShaStem) return byShaStem;
  }

  const fileCandidates = idx.byLowerFile.get(om.fileName.toLowerCase());
  const byFile = fileCandidates?.find(matchesSize);
  if (byFile) return byFile;

  const stemCandidates = idx.byStem.get(targetStem);
  const byStem = stemCandidates?.find(matchesSize);
  if (byStem) return byStem;

  if (om.installed) {
    const nameCandidates = idx.byLowerName.get(om.name.trim().toLowerCase());
    const byName = nameCandidates?.find(matchesSize) || nameCandidates?.[0];
    if (byName) return byName;
  }
  return null;
}

export function resolveOnlineMapLocalTarget(
  om: OnlineCatalogMap,
  index?: LocalMapLookupIndex
): {
  localEntry: LocalMapEntry | null;
  localPath: string | null;
} {
  const localEntry = findLocalMapForOnlineEntry(om, index);
  const localPath = localEntry?.path || om.installedPath || null;
  return { localEntry, localPath };
}

export function resolveOnlineMapPreviewUrl(om: OnlineCatalogMap): string | null {
  if (om.previewUrl && /^https?:\/\//i.test(om.previewUrl.trim())) {
    return om.previewUrl.trim();
  }
  const sha = om.sha256.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(sha)) return null;
  const base = (state.online.lobbyUrl || '').trim().replace(/\/+$/, '');
  if (!/^https?:\/\//i.test(base)) return null;
  return `${base}/v1/library/previews/${sha}.png`;
}

export function getOnlineMapVisual(
  om: OnlineCatalogMap,
  localPath: string | null,
  fullSize = false
): { src: string | null; isWeb: boolean; fallbackSrc: string | null } {
  if (localPath) {
    const hd = state.hdPreviews[localPath];
    if (hd?.dataUrl) return { src: hd.dataUrl, isWeb: false, fallbackSrc: null };
    if (!fullSize) {
      const card = state.mapCardPreviews[localPath];
      if (card?.kind === 'hd' && card.dataUrl) return { src: card.dataUrl, isWeb: false, fallbackSrc: null };
    }
  }
  const localFallback = localPath ? state.mapCardPreviews[localPath]?.dataUrl || null : null;
  const webUrl = !state.onlinePreviewFailed.has(om.sha256) ? resolveOnlineMapPreviewUrl(om) : null;
  if (webUrl) {
    return { src: webUrl, isWeb: true, fallbackSrc: localFallback };
  }
  return { src: localFallback, isWeb: false, fallbackSrc: null };
}

export interface OnlineMapDownloadHooks {
  renderAll: () => void;
  closeModal: () => void;
  refreshActiveModal: () => void;
  refreshLocalCatalogs: () => Promise<void>;
  publishHostOptions: (uploadMapIfNeeded?: boolean) => Promise<void>;
  openActiveRoom: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  hostRoomWithMap: (draft: HostMapDraft) => void;
  syncAchievementsNow: (opts?: { notify?: boolean }) => EvaluatedAchievement[];
}

export function applyOnlineMapToActiveRoom(
  path: string,
  name: string,
  hooks: Pick<OnlineMapDownloadHooks, "publishHostOptions" | "openActiveRoom">
): void {
  const { publishHostOptions, openActiveRoom } = hooks;
  if (isLiveOnline() && state.online.room.inRoom && !state.online.room.isHost) return;
  state.online.room.localMapPath = path;
  state.online.room.officialMapFileName = null;
  state.online.room.localMapProbe = null;
  state.online.room.localMapProbeModeId = null;
  state.online.room.randomMapMeta = null;
  state.online.room.stagingDigest = '';
  state.activeRoom.mapId = guessFeaturedMapId(name);
  state.activeRoom.revision++;
  ensureHdPreview(path, true);
  if (state.online.room.inRoom && state.online.room.isHost) {
    void publishHostOptions(true);
  }
  openActiveRoom();
}

export const onlineMapRuntime = { activeOnlineLightboxSha: null as string | null };

export async function downloadOnlineCatalogMapEntry(
  om: OnlineCatalogMap,
  hooks: OnlineMapDownloadHooks,
  opts: {
    playAfterDownload?: boolean;
    useInRoomAfterDownload?: boolean;
    hostAfterDownload?: boolean;
    initiatorSession?: { isActive: () => boolean };
  } = {}
): Promise<string | null> {
  const {
    renderAll,
    closeModal,
    refreshActiveModal,
    refreshLocalCatalogs,
    publishHostOptions,
    openActiveRoom,
    setTopSection,
    hostRoomWithMap,
    syncAchievementsNow,
  } = hooks;
  const sha = om.sha256;
  if (state.online.downloadingSha.has(sha)) return null;
  const initiatedOnOnlineLibrary =
    !opts.initiatorSession && state.subTab === 'maps' && state.mapLibView === 'online';
  state.online.downloadingSha.add(sha);
  renderAll();
  if (onlineMapRuntime.activeOnlineLightboxSha === sha) refreshActiveModal();
  let navigatedAway = false;
  try {
    const savedPath = await downloadOnlineMap(state.online.lobbyUrl, state.engine.veraBin, sha, om.fileName);
    const found = state.online.catalog?.maps.find((m) => m.sha256 === sha) || om;
    found.installed = true;
    if (savedPath) found.installedPath = savedPath;
    state.achievements.record = recordLauncherAchievementAction(
      state.achievements.record,
      'online_map_downloaded'
    );
    saveAchievementRecord(state.achievements.record);
    syncAchievementsNow({ notify: true });
    showToast(`${tr().library.download}: ${found.name}`, 'success');
    await refreshLocalCatalogs();
    const resolvedPath = savedPath || resolveOnlineMapLocalTarget(found).localPath;
    const modalRootEl = document.getElementById('modal-root');
    const noOtherModalOpen = !modalRootEl || modalRootEl.classList.contains('hidden');
    const initiatorStillOpen = opts.initiatorSession
      ? opts.initiatorSession.isActive()
      : onlineMapRuntime.activeOnlineLightboxSha === sha;
    const stillOnOnlineLibrary =
      state.subTab === 'maps' && state.mapLibView === 'online' && noOtherModalOpen;
    const notInLiveRoom = !(isLiveOnline() && state.online.room.inRoom);
    const canHostAfterDownload =
      notInLiveRoom &&
      (opts.initiatorSession
        ? opts.initiatorSession.isActive()
        : (initiatedOnOnlineLibrary && stillOnOnlineLibrary) || onlineMapRuntime.activeOnlineLightboxSha === sha);
    if (opts.playAfterDownload && resolvedPath && initiatorStillOpen) {
      closeModal();
      setSkirmishMapPath(resolvedPath);
      setTopSection('skirmish', 'skirmish');
      navigatedAway = true;
    } else if (opts.useInRoomAfterDownload && resolvedPath && initiatorStillOpen) {
      closeModal();
      applyOnlineMapToActiveRoom(resolvedPath, found.name, { publishHostOptions, openActiveRoom });
      navigatedAway = true;
    } else if (opts.hostAfterDownload && resolvedPath && canHostAfterDownload) {
      if (onlineMapRuntime.activeOnlineLightboxSha === sha || opts.initiatorSession?.isActive()) {
        closeModal();
      }
      navigatedAway = true;
      hostRoomWithMap({
        path: resolvedPath,
        name: found.name,
        maxPlayers: found.players,
        onlineSha: found.sha256,
      });
    }
    return resolvedPath;
  } catch (err) {
    showToast(String(err), 'warning');
    return null;
  } finally {
    state.online.downloadingSha.delete(sha);
    renderAll();
    if (!navigatedAway && onlineMapRuntime.activeOnlineLightboxSha === sha) {
      refreshActiveModal();
    }
  }
}

export interface MapLibraryViewContext extends OnlineMapDownloadHooks {
  ensureOnlineMapCatalog: (force?: boolean, silent?: boolean) => Promise<void>;
  getPreflightSnapshot: () => PreflightEngineSnapshot;
  getPreflightBannerHandlers: () => PreflightBannerHandlers;
  importDroppedOrPickedMaps: (paths: string[]) => Promise<void>;
  openMapLightbox: (mapId: string, interactive?: boolean) => void;
  openLocalMapLightbox: (entry: LocalMapEntry | null, mapPath: string, preview: HdMapPreview | null) => void;
  openOnlineMapLightbox: (entry: OnlineCatalogMap) => void;
  openRandomMapModal: (initialShareCode?: string, target?: "skirmish" | "room") => void;
  toggleFavoriteMap: (key: string) => void;
  useMapInRoom: (id: string) => void;
}

export function renderMapLibrary(stage: HTMLElement, ctx: MapLibraryViewContext): void {
  const {
    renderAll,
    closeModal,
    refreshActiveModal,
    refreshLocalCatalogs,
    publishHostOptions,
    openActiveRoom,
    setTopSection,
    hostRoomWithMap,
    syncAchievementsNow,
    ensureOnlineMapCatalog,
    getPreflightSnapshot,
    getPreflightBannerHandlers,
    importDroppedOrPickedMaps,
    openMapLightbox,
    openLocalMapLightbox,
    openOnlineMapLightbox,
    openRandomMapModal,
    toggleFavoriteMap,
    useMapInRoom,
  } = ctx;
  const prevScrollBox = document.getElementById('ml-scroll-box');
  const prevScrollTop = prevScrollBox ? prevScrollBox.scrollTop : 0;
  cleanupMapLibraryObservers();

  const t = tr().library;
  const eu = tr().engineUi;
  const ou = tr().onlineUi;
  const q = state.librarySearch.trim().toLowerCase();
  const mf = state.mapFilter;
  const hasLocal = state.localMaps.length > 0;
  const filteredOut = hasLocal && Boolean(q || mf.onlyFavorites || mf.players !== 'all' || mf.size !== 'all' || mf.theater !== 'all' || mf.source !== 'all');
  const inTauri = isTauriRuntime();
  const view =
    inTauri && state.mapLibView === 'featured'
      ? 'local'
      : !inTauri && state.mapLibView === 'local' && !hasLocal
        ? 'featured'
        : state.mapLibView;
  const favSet = new Set(state.favoriteMaps);

  const sortOptions = getMapSortOptions(state.lang);
  const theaters = Array.from(new Set(state.localMaps.map((m) => m.theater))).sort();
  const localList = sortLocalMaps(
    state.localMaps.filter((m) => {
      if (mf.onlyFavorites && !favSet.has(m.path) && !favSet.has(m.filename)) return false;
      if (!capacityMatches(m.maxPlayers, mf.players) || !sizeMatches(m, mf.size)) return false;
      if (mf.theater !== 'all' && m.theater !== mf.theater) return false;
      if (mf.source === 'choice' ? !isChoice(m) : mf.source === 'generated' ? !generatedMap(m)
          : mf.source !== 'all' && m.source !== mf.source) return false;
      if (
        q &&
        !m.name.toLowerCase().includes(q) &&
        !m.filename.toLowerCase().includes(q) &&
        !m.path.toLowerCase().includes(q) &&
        !m.author?.toLowerCase().includes(q) &&
        !m.theater.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    }),
    mf.sort,
    state.recentMaps
  );
  const onlineAll = state.online.catalog?.maps || [];
  const onlineCatCounts: Record<string, number> = { all: onlineAll.length };
  for (const cat of ONLINE_MAP_CATEGORIES) {
    if (cat.id !== 'all') onlineCatCounts[cat.id] = 0;
  }
  let onlineList: OnlineCatalogMap[] = [];
  let onlineInstalledTotal = 0;
  const onlineLocalPathBySha = new Map<string, string | null>();
  if (view === 'online') {
    const localIdx = buildLocalMapIndex(state.localMaps);
    for (const m of onlineAll) {
      const { localPath } = resolveOnlineMapLocalTarget(m, localIdx);
      onlineLocalPathBySha.set(m.sha256, localPath);
      const isInst = m.installed || Boolean(localPath);
      if (isInst) onlineInstalledTotal += 1;
      for (const cat of ONLINE_MAP_CATEGORIES) {
        if (cat.id !== 'all' && matchesOnlineMapCategory(m, cat.id)) {
          onlineCatCounts[cat.id] += 1;
        }
      }
    }
    if (state.onlineMapCategory === 'choice' && onlineAll.length && (!onlineCatCounts.choice || q)) {
      state.onlineMapCategory = 'all';
    }
    onlineList = sortOnlineMaps(
      onlineAll.filter((m) => {
        if (state.onlineMapHideInstalled) {
          const lp = onlineLocalPathBySha.get(m.sha256) ?? null;
          if (m.installed || Boolean(lp)) return false;
        }
        if (state.onlineMapCategory !== 'all' && !matchesOnlineMapCategory(m, state.onlineMapCategory)) {
          return false;
        }
        if (!capacityMatches(m.players, state.onlineMapPlayers) || !sizeMatches(m, state.onlineMapSize)) return false;
        if (
          q &&
          !m.name.toLowerCase().includes(q) &&
          !m.fileName.toLowerCase().includes(q) &&
          !m.author?.toLowerCase().includes(q) &&
          !m.categories.some((c) => c.toLowerCase().includes(q)) &&
          !formatOnlineMapCardTags(m, state.lang).some((tag) => tag.toLowerCase().includes(q))
        ) {
          return false;
        }
        return true;
      }),
      state.onlineMapSort,
      onlineLocalPathBySha,
      state.recentMaps
    );
  }
  const visibleOnlineSlice = onlineList.slice(0, state.onlineMapVisibleLimit);
  const remainingOnlineCount = Math.max(0, onlineList.length - visibleOnlineSlice.length);
  const featuredList = Object.values(MAPS).filter((m) => {
    const mt = mapText(m.id);
    return !q || mt.name.toLowerCase().includes(q) || m.theater.toLowerCase().includes(q);
  });

  const cachedHdTotal = countLocalCachedHdMaps();
  const totalLocalCount = state.localMaps.length;
  const allLocalHdReady = totalLocalCount > 0 && cachedHdTotal >= totalLocalCount;
  const visibleLocalSlice = localList.slice(0, state.mapLibVisibleLimit);
  const remainingLocalCount = Math.max(0, localList.length - visibleLocalSlice.length);

  const sourceBadge = (src: string) => {
    if (src === 'generated') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#241b07] text-[#fbbf24]">${esc(mapWords[state.lang][2])}</span>`;
    if (src === 'retail-loose') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#0d223c] text-[#7cc4ff]">${esc(eu.sourceRetail)}</span>`;
    if (src === 'custom') return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#182138] text-[#c4b5fd]">${esc(eu.sourceCustom)}</span>`;
    return `<span class="px-1.5 py-0.5 rounded-[2px] font-mono bg-[#0b2a24] text-[#5ee89c]">${esc(eu.sourceVeraMaps)}</span>`;
  };

  const seedsExpanded = stage.querySelector<HTMLDetailsElement>('.saved-map-seeds')?.open;
  const seedsHtml =
    state.savedMapSeeds.length > 0
      ? `<details class="saved-map-seeds recessed-panel rounded-[3px]" ${seedsExpanded ? 'open' : ''}>
          <summary>★ ${esc(
            L(
              `Saved VR1 Map Seeds (${state.savedMapSeeds.length})`,
              `已收藏的 VR1 随机种子 (${state.savedMapSeeds.length})`,
              `Gespeicherte VR1-Karten-Seeds (${state.savedMapSeeds.length})`
            ,
              `ซี้ดแผนที่ VR1 ที่บันทึกไว้ (${state.savedMapSeeds.length})`,
              `Mã seed bản đồ VR1 đã lưu (${state.savedMapSeeds.length})`
            )
          )}</summary>
          <div class="flex flex-wrap gap-1.5">
            ${state.savedMapSeeds
              .slice(0, 12)
              .map(
                (s) => `
              <div class="flex items-center gap-1 bg-[#081529]/90 border border-[#52a0f2]/35 rounded-[2px] pl-2 pr-1 py-1">
                <button data-seed-use="${esc(s.code)}" data-seed-path="${esc(s.mapPath || '')}" class="font-mono text-[11px] text-[#cde6ff] hover:text-white cursor-pointer" title="${esc(s.code)}">${esc(s.label)} · ${esc(s.code.slice(0, 12))}</button>
                <button data-copy-seed-link="${esc(s.code)}" data-copy-seed-label="${esc(s.label)}" data-copy-seed-players="${s.players}" class="text-[#82c0f8] hover:text-white px-1 cursor-pointer text-[11px]" title="${esc(L('Copy Discord Seed Link', '复制 Discord 种子链接', 'Discord-Seed-Link kopieren', 'คัดลอกลิงก์ซี้ดสำหรับ Discord', 'Sao chép liên kết seed Discord'))}">🔗</button>
                <button data-seed-del="${esc(s.code)}" class="text-[#789ec8] hover:text-[#ff7878] px-1 cursor-pointer" title="${esc(L('Remove bookmark', '删除收藏', 'Lesezeichen entfernen', 'ลบบุ๊กมาร์ก', 'Xóa dấu trang'))}">✕</button>
              </div>
            `
              )
              .join('')}
          </div>
        </details>`
      : '';

  setHtmlPreservingImages(
    stage,
    `
    ${renderPreflightBannerHtml(state.lang, getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(view === 'local' ? eu.localMapsTab : t.mapsTitle)}</h1>
      <div class="map-library-tools flex flex-wrap items-center gap-2">
        <div class="flex rounded-[2px] overflow-hidden border border-[#52a0f2]/35">
          <button id="ml-tab-local" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'local' ? 'btn-cobalt' : 'btn-steel'}">${esc(eu.localMapsTab)} (${state.localMaps.length})</button>
          ${
            isTauriRuntime() || Boolean(state.online.catalog)
              ? `<button id="ml-tab-online" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'online' ? 'btn-cobalt' : 'btn-steel'}">${esc(ou.onlineLibraryTab)}${state.online.catalog ? ` (${state.online.catalog.total.toLocaleString()})` : ''}</button>`
              : ''
          }
          ${
            !inTauri
              ? `<button id="ml-tab-feat" class="h-8 px-3 text-xs font-semibold uppercase cursor-pointer ${view === 'featured' ? 'btn-cobalt' : 'btn-steel'}">${esc(eu.featuredMapsTab)}</button>`
              : ''
          }
        </div>
        ${isTauriRuntime() ? `<button id="ml-import-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Import Maps…', '导入地图…', 'Karten importieren…', 'นำเข้าแผนที่…', 'Nhập bản đồ…'))}</button>` : ''}
        ${isTauriRuntime() && state.engine.veraDataDir ? `<button id="ml-open-dir-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Open Maps Folder', '打开 Maps 目录', 'Kartenordner öffnen', 'เปิดโฟลเดอร์แผนที่', 'Mở thư mục bản đồ'))}">📂</button>` : ''}
        <button id="ml-gen-btn" class="btn-amber h-8 px-3 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
        <input type="search" id="map-lib-search" value="${esc(state.librarySearch)}" placeholder="${esc(t.mapsSearch)}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-44 backdrop-blur-md" />
      </div>
    </div>
    ${
      view === 'local'
        ? `<div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div class="flex flex-wrap items-center gap-1.5">
              <button id="ml-fav-toggle" class="h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer ${mf.onlyFavorites ? 'btn-amber' : 'btn-steel'}" aria-pressed="${mf.onlyFavorites}">★ ${esc(L('Favorites', '收藏', 'Favoriten', 'รายการโปรด', 'Yêu thích'))} (${state.favoriteMaps.length})</button>
              ${filterSelect(state.lang, 'ml-size', 'size', mf.size)}
              ${filterSelect(state.lang, 'ml-players', 'capacity', mf.players)}
              <select id="ml-theater-sel" class="sc-input h-7 px-2 rounded-[2px] text-xs">
                <option value="all" ${mf.theater === 'all' ? 'selected' : ''}>${esc(L('All Theaters', '全部气候', 'Alle Gebiete', 'ทุกสมรภูมิ', 'Mọi địa hình'))}</option>
                ${theaters.map((th) => `<option value="${esc(th)}" ${mf.theater === th ? 'selected' : ''}>${esc(tr().theaters[th] || th)}</option>`).join('')}
              </select>
              <select id="ml-source-sel" class="sc-input h-7 px-2 rounded-[2px] text-xs">
                <option value="all" ${mf.source === 'all' ? 'selected' : ''}>${esc(L('All Sources', '全部来源', 'Alle Quellen', 'ทุกแหล่งที่มา', 'Mọi nguồn'))}</option>
                <option value="choice" ${mf.source === 'choice' ? 'selected' : ''}>${esc(mapWords[state.lang][0])}</option>
                <option value="vera-maps" ${mf.source === 'vera-maps' ? 'selected' : ''}>${esc(eu.sourceVeraMaps)}</option>
                <option value="generated" ${mf.source === 'generated' ? 'selected' : ''}>${esc(mapWords[state.lang][2])}</option>
                <option value="retail-loose" ${mf.source === 'retail-loose' ? 'selected' : ''}>${esc(eu.sourceRetail)}</option>
                <option value="custom" ${mf.source === 'custom' ? 'selected' : ''}>${esc(eu.sourceCustom)}</option>
              </select>
              <select id="ml-local-sort" class="sc-input h-7 px-2 rounded-[2px] text-xs" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
                ${sortOptions.map((opt) => `<option value="${opt.id}" ${mf.sort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
              </select>
            </div>
            ${
              isTauriRuntime() && totalLocalCount > 0
                ? (() => {
                    const labels = getBatchHdButtonLabels();
                    const activeText = state.collectionBatchRendering
                      ? labels.stop
                      : allLocalHdReady
                        ? labels.ready
                        : labels.missing;
                    return `<div class="flex items-center gap-2">
                    <span id="ml-hd-progress" class="font-mono text-[11px] text-[#8bc4f8]">${esc(L(`${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} 高清已缓存`, `${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} HD`, `${cachedHdTotal} / ${totalLocalCount} HD`))}</span>
                    <button id="ml-batch-hd-btn" data-size-label="${esc(labels.sizeLabel)}" ${allLocalHdReady && !state.collectionBatchRendering ? 'disabled' : ''} class="h-7 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer stable-label-btn ${state.collectionBatchRendering ? 'btn-amber' : allLocalHdReady ? 'btn-steel opacity-55 cursor-default' : 'btn-steel'}"><span>${esc(activeText)}</span></button>
                  </div>`;
                  })()
                : ''
            }
          </div>`
        : view === 'online'
          ? `<div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
              <div class="flex flex-wrap items-center gap-1">
                ${ONLINE_MAP_CATEGORIES.map((cat) => {
                  const cnt = onlineCatCounts[cat.id] ?? 0;
                  const active = state.onlineMapCategory === cat.id;
                  return `<button type="button" data-ml-online-cat="${cat.id}" class="h-7 px-2.5 rounded-[3px] border font-semibold cursor-pointer transition-colors ${
                    active
                      ? 'bg-[#154586]/90 border-[#72c6ff]/75 text-white shadow-[0_0_10px_rgba(68,162,255,0.28)]'
                      : 'bg-[#061224]/70 border-[#52a0f2]/20 text-[#98bfe6] hover:text-white hover:bg-[#0d2444]/80 hover:border-[#6ebbff]/45'
                  }">${esc(cat.id === 'choice' ? mapWords[state.lang][0] : L(cat.labelEn, cat.labelZh, cat.labelDe, cat.labelTh, cat.labelVi))}<span class="font-mono text-[10px] opacity-70 ml-1.5">${cnt}</span></button>`;
                }).join('')}
              </div>
              <div class="flex flex-wrap items-center gap-1.5 shrink-0">
                <select id="ml-online-sort" class="sc-input h-7 px-2 rounded-[3px] text-xs" aria-label="${esc(L('Sort online maps', '在线地图排序', 'Online-Karten sortieren', 'เรียงลำดับแผนที่ออนไลน์', 'Sắp xếp bản đồ trực tuyến'))}">
                  ${sortOptions.map((opt) => `<option value="${opt.id}" ${state.onlineMapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
                </select>
                <button type="button" id="ml-online-hide-installed" aria-pressed="${state.onlineMapHideInstalled}" class="h-7 px-2.5 rounded-[3px] border font-semibold cursor-pointer transition-colors ${
                  state.onlineMapHideInstalled
                    ? 'bg-[#5a3506]/90 border-[#f6ad3c]/75 text-[#ffe3a8]'
                    : 'bg-[#061224]/70 border-[#52a0f2]/20 text-[#98bfe6] hover:text-white hover:bg-[#0d2444]/80 hover:border-[#6ebbff]/45'
                }" title="${esc(L('Hide maps you already have installed', '只看尚未下载的新地图', 'Bereits installierte Karten ausblenden', 'ซ่อนแผนที่ที่ติดตั้งไว้ในเครื่องแล้ว', 'Ẩn các bản đồ đã cài trên máy'))}">${esc(
                  L(`Hide Installed (${onlineInstalledTotal})`, `隐藏已安装 (${onlineInstalledTotal})`, `Installierte ausblenden (${onlineInstalledTotal})`, `ซ่อนที่ติดตั้งแล้ว (${onlineInstalledTotal})`, `Ẩn đã cài (${onlineInstalledTotal})`)
                )}</button>
                ${filterSelect(state.lang, 'ml-online-size', 'size', state.onlineMapSize)}
                ${filterSelect(state.lang, 'ml-online-players', 'capacity', state.onlineMapPlayers)}
              </div>
            </div>`
          : ''
    }
    <div id="ml-scroll-box" class="floating-glass rounded-[4px] flex-1 min-h-[320px] lg:min-h-0 p-4 overflow-y-auto">
      ${view === 'local' ? seedsHtml : ''}
      ${
        view === 'local'
          ? localList.length === 0
            ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                <p>${esc(filteredOut ? playText('noResults') : eu.noLocalMapsFound)}</p>
                ${filteredOut ? `<button id="ml-reset-filters" type="button" class="btn-cobalt mode-presets">${esc(playText('clearFilters'))}</button>`
                  : `<div class="flex gap-2">
                  <button id="ml-empty-gen" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
                  <button id="ml-empty-refresh" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                </div>`}
              </div>`
            : `<div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5 gap-3">
                ${visibleLocalSlice
                  .map((m) => {
                    const isFav = favSet.has(m.path) || favSet.has(m.filename);
                    const vis = getMapCardVisual(m.path, m.theater);
                    const mapMastery = lookupMapMastery(state.achievements.record, [m.path, m.filename, m.name]);
                    const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                    return `
                  <div data-map-card-path="${esc(m.path)}" data-preview-kind="${vis.kind}" class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group transition-colors hover:border-[#62b8ff]/55">
                    <button type="button" data-lightbox-local-map="${esc(m.path)}" class="relative aspect-[16/10] w-full bg-[#02050a] border-b border-[#52a0f2]/20 overflow-hidden cursor-pointer block text-left">
                      <img data-map-card-img ${vis.src ? `src="${vis.src}" decoding="sync"` : 'loading="lazy"'} alt="${esc(m.name)}" class="w-full h-full object-cover ${vis.src ? 'transition-transform duration-300 opacity-100' : 'transition-[opacity,transform] duration-300 opacity-0'} group-hover:scale-[1.03]" />
                      <span data-map-card-badge class="absolute top-1.5 left-1.5">${renderMapCardStatusBadgeHtml(vis.kind, vis.isRendering)}</span>
                      ${masteryPipHtml ? `<span class="absolute bottom-1.5 left-1.5 z-[2]">${masteryPipHtml}</span>` : ''}
                      <span class="absolute bottom-1.5 right-1.5 w-6 h-6 rounded-[2px] text-[11px] font-mono bg-[#061224]/82 border border-[#5cb0ff]/35 text-[#cde6ff] flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity">⤢</span>
                    </button>
                    <div class="p-2.5 flex-1 flex flex-col justify-between gap-2 text-xs">
                      <div class="min-w-0">
                        <div class="flex items-center gap-1.5">
                          <button data-fav-map="${esc(m.path)}" class="text-sm leading-none cursor-pointer shrink-0 ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(L('Favorite map', '收藏地图', 'Karte favorisieren', 'ติดดาวแผนที่โปรด', 'Đánh dấu bản đồ yêu thích'))}">${isFav ? '★' : '☆'}</button>
                          <div class="font-bold text-[13px] text-white truncate" title="${esc(m.filename)}">${esc(m.name)}</div>
                        </div>
                      </div>
                      <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/18">
                        <div class="flex items-center gap-1.5 text-[10px] text-[#8cb2dc] min-w-0 truncate">
                          <span class="font-mono text-[#78c4ff]">${m.maxPlayers}P${esc(mapDimensions(m))}</span>
                          <span>·</span>
                          <span>${esc(tr().theaters[m.theater] || m.theater)}</span>
                          <span>·</span>
                          <span>${formatBytes(m.sizeBytes)}</span>
                        </div>
                        <div class="flex items-center gap-1 shrink-0">
                          <button type="button" data-host-local-map="${esc(m.path)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer" title="${esc(L('Host an online room with this map', '用此地图创建在线房间', 'Online-Raum mit dieser Karte hosten', 'สร้างห้องออนไลน์ด้วยแผนที่นี้', 'Tạo phòng trực tuyến với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                          <button type="button" data-play-local-map="${esc(m.path)}" class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi'))}</button>
                        </div>
                      </div>
                    </div>
                  </div>
                `;
                  })
                  .join('')}
              </div>
              ${
                remainingLocalCount > 0
                  ? `<div class="mt-4 flex justify-center">
                      <button id="ml-show-more-btn" class="btn-steel h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                        L(
                          `Show More Maps (${remainingLocalCount} remaining)`,
                          `加载更多地图（剩余 ${remainingLocalCount} 张）`,
                          `Mehr Karten anzeigen (${remainingLocalCount} verbleibend)`
                        ,
                          `แสดงแผนที่เพิ่มเติม (เหลืออีก ${remainingLocalCount})`,
                          `Xem thêm bản đồ (còn ${remainingLocalCount})`
                        )
                      )}</button>
                    </div>`
                  : ''
              }`
          : view === 'online'
            ? state.online.catalogLoading && !state.online.catalog
              ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                  <div class="w-6 h-6 rounded-full border-2 border-[#5cc0ff] border-t-transparent animate-spin"></div>
                  <div>${esc(ou.loadingCatalog)}</div>
                </div>`
              : onlineList.length === 0
                ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 text-xs text-[#92b8e2]">
                    <div>${esc(
                      onlineAll.length > 0
                        ? L('No maps match the active filters.', '当前筛选条件下没有匹配的在线地图。', 'Keine Karten entsprechen den aktiven Filtern.', 'ไม่พบแผนที่ที่ตรงกับตัวกรองปัจจุบัน', 'Không có bản đồ nào khớp bộ lọc đang chọn.')
                        : L('Online map catalog is empty.', '在线地图库当前为空。', 'Der Online-Kartenkatalog ist leer.', 'คลังแผนที่ออนไลน์ว่างเปล่า', 'Danh mục bản đồ trực tuyến đang trống.')
                    )}</div>
                    <div class="flex items-center gap-2">
                      ${
                        onlineAll.length > 0
                          ? `<button type="button" id="ml-online-reset-filters" class="btn-cobalt h-8 px-4 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(
                              L('Reset Filters', '重置筛选', 'Filter zurücksetzen', 'ล้างตัวกรอง', 'Đặt lại bộ lọc')
                            )}</button>`
                          : ''
                      }
                      <button type="button" id="ml-online-refresh" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                    </div>
                  </div>`
                : `<div class="mb-3 flex flex-wrap items-center justify-between gap-2 text-xs text-[#8eb6e0]">
                    <span title="rev ${state.online.catalog?.revision ?? 0} (${esc(lobbyHostLabel())})">${esc(
                      L(
                        `Showing ${visibleOnlineSlice.length} of ${onlineList.length.toLocaleString()} maps · Click any preview to inspect full size`,
                        `显示 ${visibleOnlineSlice.length} / ${onlineList.length.toLocaleString()} 张在线地图 · 点击地图预览可放大查看或直接下载游玩`,
                        `Zeige ${visibleOnlineSlice.length} von ${onlineList.length.toLocaleString()} Karten · Vorschau anklicken für Vollbild`
                      ,
                        `แสดง ${visibleOnlineSlice.length} จาก ${onlineList.length.toLocaleString()} แผนที่ · คลิกภาพตัวอย่างเพื่อขยายดูขนาดเต็ม`,
                        `Hiển thị ${visibleOnlineSlice.length} / ${onlineList.length.toLocaleString()} bản đồ · Nhấp vào ảnh xem trước để phóng to`
                      )
                    )}</span>
                    <button id="ml-online-refresh" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
                  </div>
                  <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5 gap-3">
                    ${visibleOnlineSlice
                      .map((m) => {
                        const busy = state.online.downloadingSha.has(m.sha256);
                        const localPath = onlineLocalPathBySha.get(m.sha256) ?? null;
                        const isInstalled = m.installed || Boolean(localPath);
                        const vis = getOnlineMapVisual(m, localPath);
                        const mapMastery = lookupMapMastery(state.achievements.record, [localPath, m.fileName, m.name]);
                        const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                        const alreadyLoaded = Boolean(
                          vis.src && (!vis.isWeb || loadedOnlinePreviewSrcs.has(vis.src))
                        );
                        const previewClasses = alreadyLoaded
                          ? 'w-full h-full object-cover transition-transform duration-300 opacity-100 group-hover:scale-[1.03]'
                          : vis.isWeb
                            ? 'w-full h-full object-cover transition-[opacity,transform] duration-300 opacity-0 group-hover:scale-[1.03]'
                            : `w-full h-full object-cover transition-[opacity,transform] duration-300 ${vis.src ? 'opacity-100' : 'opacity-0'} group-hover:scale-[1.03]`;
                        return `
                      <div data-online-card-sha="${esc(m.sha256)}" class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group transition-colors hover:border-[#62b8ff]/55">
                        <button type="button" data-lightbox-online-sha="${esc(m.sha256)}" class="relative aspect-[16/10] w-full bg-[#030914] border-b border-[#52a0f2]/20 overflow-hidden cursor-pointer block text-left">
                          <div data-online-preview-skeleton class="${alreadyLoaded ? 'hidden ' : ''}absolute inset-0 ${vis.src ? 'map-preview-shimmer' : 'bg-[#040c18]'} flex items-center justify-center">
                            <span class="text-[11px] font-mono text-[#5278a4] uppercase tracking-wider">${esc(vis.src ? L('Loading preview…', '加载预览…', 'Lade Vorschau…', 'กำลังโหลดตัวอย่าง…', 'Đang tải ảnh xem trước…') : `${m.players}P`)}</span>
                          </div>
                          ${
                            vis.src
                              ? `<img data-map-card-img data-online-preview-img="${esc(m.sha256)}" ${vis.fallbackSrc ? `data-fallback-src="${esc(vis.fallbackSrc)}"` : ''} src="${esc(vis.src)}" alt="${esc(m.name)}" ${alreadyLoaded ? 'decoding="sync"' : 'loading="lazy" decoding="async"'} referrerpolicy="no-referrer" class="relative z-[1] ${previewClasses}" />`
                              : ''
                          }
                          ${
                            isInstalled
                              ? `<span class="absolute top-1.5 left-1.5 z-[2] px-1.5 py-0.5 rounded-[2px] text-[10px] font-semibold bg-[#062418]/90 border border-[#36e388]/55 text-[#5ef0a2] shadow">✓ ${esc(L('Installed', '已安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}</span>`
                              : ''
                          }
                          <span class="absolute top-1.5 right-1.5 z-[2] px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#d4ecff]">${m.players}P${esc(mapDimensions(m))}</span>
                          ${masteryPipHtml ? `<span class="absolute bottom-1.5 left-1.5 z-[2]">${masteryPipHtml}</span>` : ''}
                          <span class="absolute bottom-1.5 right-1.5 z-[2] w-6 h-6 rounded-[2px] text-[11px] font-mono bg-[#061224]/85 border border-[#5cb0ff]/40 text-[#cde6ff] flex items-center justify-center opacity-0 group-hover:opacity-100 transition-opacity">⤢</span>
                        </button>
                        <div class="p-2.5 flex-1 flex flex-col justify-between gap-2 text-xs">
                          <div class="min-w-0">
                            <div class="font-bold text-[13px] leading-snug text-white line-clamp-2" title="${esc(m.name)} (${esc(m.fileName)})">${esc(m.name)}</div>
                          </div>
                          <div class="flex items-center justify-between gap-2 pt-1.5 border-t border-[#52a0f2]/18">
                            <div class="flex items-center gap-1.5 text-[10px] text-[#8cb2dc] min-w-0 truncate">
                              <span class="font-mono shrink-0">${formatBytes(m.byteLength)}</span>
                              ${formatOnlineMapCardTags(m, state.lang)
                                .slice(0, 2)
                                .map((tag) => `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#0d223c]/85 text-[#88c8ff] truncate">${esc(tag)}</span>`)
                                .join('')}
                            </div>
                            ${
                              isInstalled
                                ? localPath
                                  ? `<div class="flex items-center gap-1 shrink-0">
                                       <button type="button" data-host-online-local="${esc(localPath)}" data-host-online-name="${esc(m.name)}" data-host-online-players="${m.players}" data-host-online-sha="${esc(m.sha256)}" class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer" title="${esc(L('Host an online room with this map', '用此地图创建在线房间', 'Online-Raum mit dieser Karte hosten', 'สร้างห้องออนไลน์ด้วยแผนที่นี้', 'Tạo phòng trực tuyến với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                                       <button type="button" data-play-local-map="${esc(localPath)}" class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer">${esc(L('Play', '游玩', 'Spielen', 'เล่น', 'Chơi'))}</button>
                                     </div>`
                                  : `<span class="text-[11px] font-semibold text-[#5ef0a2] shrink-0">✓</span>`
                                : `<div class="flex items-center gap-1 shrink-0">
                                     <button type="button" data-host-online-sha="${esc(m.sha256)}" data-host-online-file="${esc(m.fileName)}" data-host-online-name="${esc(m.name)}" data-host-online-players="${m.players}" ${busy ? 'disabled' : ''} class="btn-steel h-6 px-2 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer ${busy ? 'opacity-65 cursor-wait' : ''}" title="${esc(L('Download & Host a room with this map', '下载并用此地图创建房间', 'Herunterladen & Raum mit dieser Karte hosten', 'ดาวน์โหลดและสร้างห้องด้วยแผนที่นี้', 'Tải về & Tạo phòng với bản đồ này'))}">${esc(L('Host', '建房', 'Hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                                     <button type="button" data-dl-online-sha="${esc(m.sha256)}" data-dl-online-file="${esc(m.fileName)}" data-dl-online-name="${esc(m.name)}" ${busy ? 'disabled' : ''} class="btn-cobalt h-6 px-2.5 rounded-[2px] text-[11px] font-semibold uppercase cursor-pointer ${busy ? 'opacity-65 cursor-wait' : ''}">${esc(busy ? ou.downloadingTag : t.download)}</button>
                                   </div>`
                            }
                          </div>
                        </div>
                      </div>
                    `;
                      })
                      .join('')}
                  </div>
                  ${
                    remainingOnlineCount > 0
                      ? `<div class="mt-4 flex items-center justify-center gap-2">
                          <button type="button" id="ml-online-show-more-btn" class="btn-steel h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(
                            L(
                              `Show More Maps (${remainingOnlineCount} remaining)`,
                              `加载更多地图（剩余 ${remainingOnlineCount} 张）`,
                              `Mehr Karten anzeigen (${remainingOnlineCount} verbleibend)`
                            ,
                              `แสดงแผนที่เพิ่มเติม (เหลืออีก ${remainingOnlineCount})`,
                              `Xem thêm bản đồ (còn ${remainingOnlineCount})`
                            )
                          )}</button>
                          <button type="button" id="ml-online-show-all-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer text-[#8bc6ff]">${esc(
                            L('Show All', '显示全部', 'Alle anzeigen', 'แสดงทั้งหมด', 'Hiện tất cả')
                          )}</button>
                        </div>`
                      : ''
                  }`
            : `<div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-4 gap-3.5">
                ${featuredList
                  .map((m) => {
                    const mt = mapText(m.id);
                    const prev = getFeaturedMapPreview(m, false);
                    const mapMastery = lookupMapMastery(state.achievements.record, [
                      prev.localPath,
                      m.id,
                      I18N.en.maps[m.id]?.name,
                      mt.name,
                    ]);
                    const masteryPipHtml = renderMapMasteryPipsHtml(mapMastery, state.lang);
                    return `
                    <div ${prev.localPath ? `data-map-card-path="${esc(prev.localPath)}"` : ''} class="recessed-panel rounded-[3px] overflow-hidden flex flex-col group">
                      <button type="button" data-featured-lightbox="${m.id}" class="relative aspect-[4/3] w-full border-b border-[#52a0f2]/30 overflow-hidden cursor-pointer block text-left">
                        <img data-map-card-img src="${prev.src}" alt="" class="w-full h-full object-cover transition-transform duration-300 group-hover:scale-[1.03]" />
                        <span data-map-card-badge class="absolute top-2 left-2">${prev.isLiveHd ? renderMapCardStatusBadgeHtml('hd', false) : prev.isLoading ? renderMapCardStatusBadgeHtml('fallback', true) : ''}</span>
                        <span class="absolute top-2 right-2 px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/85 border border-[#5cb0ff]/45 text-[#c8e4ff]">${m.capacity}P · ${esc(tr().theaters[m.theater] || m.theater)}</span>
                        ${masteryPipHtml ? `<span class="absolute bottom-2 left-2 z-[2]">${masteryPipHtml}</span>` : ''}
                      </button>
                      <div class="p-3 flex-1 flex flex-col justify-between gap-2 text-xs">
                        <div>
                          <div class="font-bold text-sm text-white truncate">${esc(mt.name)}</div>
                          <div class="text-[#8cb2dc] mt-0.5">${esc(mt.author)} · ${esc(m.size)}</div>
                        </div>
                        <div class="flex items-center justify-between pt-2 border-t border-[#52a0f2]/20">
                          <span class="font-mono text-[#769ec8]">${m.capacity}P · ${esc(m.size)}</span>
                          ${
                            m.installed
                              ? canEditActiveRoomMap()
                                ? `<button data-use-map="${m.id}" class="btn-steel h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(t.useInRoom)}</button>`
                                : ''
                              : `<button data-dl-map="${m.id}" class="btn-cobalt h-7 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(t.download)}</button>`
                          }
                        </div>
                      </div>
                    </div>
                  `;
                  })
                  .join('')}
              </div>`
      }
    </div>
  `
  );

  const scrollBox = document.getElementById('ml-scroll-box');
  if (scrollBox && prevScrollTop > 0) {
    scrollBox.scrollTop = prevScrollTop;
  }

  wirePreflightBanner(stage, getPreflightBannerHandlers());
  document.getElementById('ml-tab-local')!.onclick = () => {
    state.mapLibView = 'local';
    renderAll();
  };
  document.getElementById('ml-tab-online')?.addEventListener('click', () => {
    state.mapLibView = 'online';
    renderAll();
    void ensureOnlineMapCatalog(false);
  });
  document.getElementById('ml-tab-feat')?.addEventListener('click', () => {
    state.mapLibView = 'featured';
    renderAll();
  });
  document.getElementById('ml-online-refresh')?.addEventListener('click', () => {
    state.onlinePreviewFailed.clear();
    void ensureOnlineMapCatalog(true);
  });
  document.getElementById('ml-online-reset-filters')?.addEventListener('click', () => {
    state.onlineMapCategory = 'all';
    rememberView('online', 'all');
    state.onlineMapSize = state.onlineMapPlayers = 'all';
    state.onlineMapHideInstalled = false;
    state.onlineMapSort = 'players';
    state.librarySearch = '';
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-sort')?.addEventListener('change', (e) => {
    state.onlineMapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-hide-installed')?.addEventListener('click', () => {
    state.onlineMapHideInstalled = !state.onlineMapHideInstalled;
    state.onlineMapVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-online-show-more-btn')?.addEventListener('click', () => {
    state.onlineMapVisibleLimit += 60;
    renderAll();
  });
  document.getElementById('ml-online-show-all-btn')?.addEventListener('click', () => {
    state.onlineMapVisibleLimit = Math.max(state.onlineMapVisibleLimit, onlineList.length);
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-ml-online-cat]').forEach((b) => {
    b.onclick = () => {
      state.onlineMapCategory = b.dataset.mlOnlineCat || 'all';
      if (state.onlineMapCategory === 'choice') {
        state.librarySearch = '';
        state.onlineMapSize = state.onlineMapPlayers = 'all';
      }
      rememberView('online', state.onlineMapCategory === 'choice' ? 'choice' : 'all');
      state.onlineMapVisibleLimit = 60;
      renderAll();
    };
  });
  for (const [id, key] of [['ml-online-players', 'onlineMapPlayers'], ['ml-online-size', 'onlineMapSize']] as const) {
    document.getElementById(id)?.addEventListener('change', e => {
      state[key] = (e.target as HTMLSelectElement).value;
      if (state.onlineMapCategory === 'choice') state.onlineMapCategory = 'all';
      state.onlineMapVisibleLimit = 60;
      renderAll();
    });
  }
  stage.querySelectorAll<HTMLImageElement>('[data-online-preview-img]').forEach((img) => {
    const sha = img.dataset.onlinePreviewImg || '';
    const skeleton = img.parentElement?.querySelector<HTMLElement>('[data-online-preview-skeleton]');
    const markLoaded = () => {
      const loadedSrc = img.getAttribute('src');
      if (loadedSrc) loadedOnlinePreviewSrcs.add(loadedSrc);
      img.classList.remove('opacity-0');
      img.classList.add('opacity-100');
      if (skeleton) skeleton.classList.add('hidden');
    };
    const markUnavailable = () => {
      img.classList.add('hidden');
      if (skeleton) {
        skeleton.classList.remove('hidden', 'map-preview-shimmer');
        skeleton.classList.add('bg-[#040c18]');
        const lbl = skeleton.querySelector('span');
        if (lbl) lbl.textContent = L('Preview unavailable', '暂无预览', 'Keine Vorschau', 'ไม่มีภาพตัวอย่าง', 'Chưa có ảnh xem trước');
      }
    };
    const handleError = () => {
      const failedSrc = img.getAttribute('src');
      if (failedSrc) loadedOnlinePreviewSrcs.delete(failedSrc);
      if (sha) state.onlinePreviewFailed.add(sha);
      const fallback = img.dataset.fallbackSrc;
      if (fallback && img.src !== fallback) {
        delete img.dataset.fallbackSrc;
        img.addEventListener('load', markLoaded, { once: true });
        img.addEventListener('error', markUnavailable, { once: true });
        img.src = fallback;
        if (img.complete && img.naturalWidth > 0) markLoaded();
        return;
      }
      markUnavailable();
    };
    if (img.complete && img.naturalWidth > 0) {
      markLoaded();
    } else {
      img.addEventListener('load', markLoaded, { once: true });
      img.addEventListener('error', handleError, { once: true });
    }
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-lightbox-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.lightboxOnlineSha || '';
      const entry = state.online.catalog?.maps.find((m) => m.sha256 === sha);
      if (entry) openOnlineMapLightbox(entry);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-room-local-map]').forEach((b) => {
    b.onclick = () => {
      const path = b.dataset.roomLocalMap!;
      const name = b.dataset.roomLocalName || path;
      applyOnlineMapToActiveRoom(path, name, { publishHostOptions, openActiveRoom });
    };
  });
  document.getElementById('ml-gen-btn')!.onclick = () => openRandomMapModal();
  document.getElementById('ml-import-btn')?.addEventListener('click', async () => {
    const picked = await pickMapFilesMultiDialog();
    if (picked.length > 0) void importDroppedOrPickedMaps(picked);
  });
  document.getElementById('ml-open-dir-btn')?.addEventListener('click', () => {
    if (state.engine.veraDataDir) {
      void openInFileManager(joinSubdirPath(state.engine.veraDataDir, 'Maps'), true).catch((err) =>
        showToast(String(err), 'warning')
      );
    }
  });
  document.getElementById('ml-batch-hd-btn')?.addEventListener('click', () => {
    if (state.collectionBatchRendering) {
      state.collectionBatchRendering = false;
      patchMapLibraryToolbarStats();
      showToast(
        L('Paused background HD rendering', '已暂停后台高清预渲染', 'HD-Hintergrundrendering pausiert', 'หยุดพักการเรนเดอร์ HD เบื้องหลังแล้ว', 'Đã tạm dừng kết xuất HD chạy nền'),
        'info'
      );
    } else {
      state.collectionBatchRendering = true;
      patchMapLibraryToolbarStats();
      pumpCollectionBatchRender();
    }
  });
  document.getElementById('ml-show-more-btn')?.addEventListener('click', () => {
    state.mapLibVisibleLimit += 60;
    renderAll();
  });
  document.getElementById('ml-fav-toggle')?.addEventListener('click', () => {
    state.mapFilter.onlyFavorites = !state.mapFilter.onlyFavorites;
    renderAll();
  });
  for (const key of ['players', 'size'] as const) {
    document.getElementById('ml-' + key)?.addEventListener('change', e => {
      mf[key] = (e.target as HTMLSelectElement).value;
      if (mf.source === 'choice') mf.source = 'all';
      state.mapLibVisibleLimit = 60;
      renderAll();
    });
  }
  document.getElementById('ml-theater-sel')?.addEventListener('change', (e) => {
    state.mapFilter.theater = (e.target as HTMLSelectElement).value;
    renderAll();
  });
  document.getElementById('ml-source-sel')?.addEventListener('change', (e) => {
    state.mapFilter.source = (e.target as HTMLSelectElement).value;
    renderAll();
  });
  document.getElementById('ml-local-sort')?.addEventListener('change', (e) => {
    state.mapFilter.sort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-fav-map]').forEach((b) => {
    b.onclick = () => toggleFavoriteMap(b.dataset.favMap!);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-lightbox-local-map]').forEach((b) => {
    const mapPath = b.dataset.lightboxLocalMap!;
    b.onclick = () => {
      const entry = state.localMaps.find((m) => m.path === mapPath) || null;
      openLocalMapLightbox(entry, mapPath, state.hdPreviews[mapPath] || null);
    };
    b.onmouseenter = () => {
      if (previewRuntime.activeMapLibHoverTimer !== null) window.clearTimeout(previewRuntime.activeMapLibHoverTimer);
      if (state.hdPreviews[mapPath] || state.mapCardPreviews[mapPath]?.kind === 'hd') return;
      previewRuntime.activeMapLibHoverTimer = window.setTimeout(() => {
        previewRuntime.activeMapLibHoverTimer = null;
        ensureHdPreview(mapPath, true, true);
      }, 180);
    };
    b.onmouseleave = () => {
      if (previewRuntime.activeMapLibHoverTimer !== null) {
        window.clearTimeout(previewRuntime.activeMapLibHoverTimer);
        previewRuntime.activeMapLibHoverTimer = null;
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-featured-lightbox]').forEach((b) => {
    b.onclick = () => openMapLightbox(b.dataset.featuredLightbox!, false);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seed-use]').forEach((b) => {
    b.onclick = () => {
      const existingPath = b.dataset.seedPath;
      if (existingPath && state.localMaps.some((m) => m.path === existingPath)) {
        setSkirmishMapPath(existingPath);
        setTopSection('skirmish', 'skirmish');
      } else {
        openRandomMapModal(b.dataset.seedUse || '');
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-copy-seed-link]').forEach((b) => {
    b.onclick = async () => {
      const code = b.dataset.copySeedLink!;
      const txt = buildDiscordSeedInviteText({
        label: b.dataset.copySeedLabel || code,
        shareCode: code,
        players: Number(b.dataset.copySeedPlayers) || undefined,
        lang: state.lang,
      });
      const ok = await copyTextToClipboard(txt);
      showToast(
        ok
          ? L(
              `Copied Discord seed invite (${code}) ✓`,
              `已复制种子链接 ${code} ✓`,
              `Discord-Seed-Link kopiert (${code}) ✓`
            ,
              `คัดลอกลิงก์เชิญซี้ดแผนที่ (${code}) แล้ว ✓`,
              `Đã sao chép liên kết mời seed (${code}) ✓`
            )
          : L('Failed to copy invite', '复制邀请失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
        ok ? 'success' : 'warning'
      );
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-seed-del]').forEach((b) => {
    b.onclick = () => {
      const code = b.dataset.seedDel!;
      state.savedMapSeeds = state.savedMapSeeds.filter((s) => s.code !== code);
      void persistConfig();
      renderAll();
    };
  });
  document.getElementById('ml-reset-filters')?.addEventListener('click', () => {
    state.librarySearch = '';
    Object.assign(mf, { onlyFavorites: false, players: 'all', size: 'all', theater: 'all', source: 'all' });
    state.mapLibVisibleLimit = 60;
    renderAll();
  });
  document.getElementById('ml-empty-gen')?.addEventListener('click', () => openRandomMapModal());
  document.getElementById('ml-empty-refresh')?.addEventListener('click', () => void refreshLocalCatalogs());
  (document.getElementById('map-lib-search') as HTMLInputElement).oninput = (e) => {
    state.librarySearch = (e.target as HTMLInputElement).value;
    if (view === 'local' && mf.source === 'choice') mf.source = 'all';
    state.onlineMapVisibleLimit = 60;
    renderAll();
  };
  stage.querySelectorAll<HTMLButtonElement>('[data-play-local-map]').forEach((b) => {
    b.onclick = () => {
      setSkirmishMapPath(b.dataset.playLocalMap!);
      setTopSection('skirmish', 'skirmish');
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-local-map]').forEach((b) => {
    b.onclick = () => {
      const mapPath = b.dataset.hostLocalMap!;
      const entry = state.localMaps.find((m) => m.path === mapPath);
      hostRoomWithMap({
        path: mapPath,
        name: entry?.name || mapPath.split(/[/\\]/).pop() || 'Map',
        maxPlayers: entry?.maxPlayers,
        theater: entry?.theater,
      });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-online-local]').forEach((b) => {
    b.onclick = () => {
      const localPath = b.dataset.hostOnlineLocal!;
      const name = b.dataset.hostOnlineName || localPath.split(/[/\\]/).pop() || 'Map';
      const maxPlayers = Number(b.dataset.hostOnlinePlayers) || undefined;
      const onlineSha = b.dataset.hostOnlineSha || undefined;
      hostRoomWithMap({ path: localPath, name, maxPlayers, onlineSha });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-host-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.hostOnlineSha!;
      const fileName = b.dataset.hostOnlineFile!;
      const name = b.dataset.hostOnlineName || fileName;
      const players = Number(b.dataset.hostOnlinePlayers) || 2;
      const entry =
        state.online.catalog?.maps.find((m) => m.sha256 === sha) || {
          sha256: sha,
          name,
          fileName,
          players,
          byteLength: 0,
          categories: [],
          installed: false,
        };
      void downloadOnlineCatalogMapEntry(entry, ctx, { hostAfterDownload: true });
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-dl-online-sha]').forEach((b) => {
    b.onclick = () => {
      const sha = b.dataset.dlOnlineSha!;
      const fileName = b.dataset.dlOnlineFile!;
      const name = b.dataset.dlOnlineName || fileName;
      const entry =
        state.online.catalog?.maps.find((m) => m.sha256 === sha) || {
          sha256: sha,
          name,
          fileName,
          players: 2,
          byteLength: 0,
          categories: [],
          installed: false,
        };
      void downloadOnlineCatalogMapEntry(entry, ctx);
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-use-map]').forEach((b) => {
    b.onclick = () => useMapInRoom(b.dataset.useMap!);
  });
  if (!inTauri) {
    stage.querySelectorAll<HTMLButtonElement>('[data-dl-map]').forEach((b) => {
      b.onclick = () => {
        const id = b.dataset.dlMap!;
        MAPS[id].installed = true;
        renderAll();
        showToast(`${t.download}: ${mapText(id).name}`, 'success');
      };
    });
  }

  // Visible-first preview hydration for Local Maps (cached HD + built-in [PreviewPack] + lazy HD rendering)
  if (isTauriRuntime() && view === 'local') {
    refreshCachedHdMapPaths(false);
    const cardEls = Array.from(stage.querySelectorAll<HTMLElement>('[data-map-card-path]'));
    // Immediately hydrate the first viewport batch so cached HD & [PreviewPack] pop in on frame 1
    for (const el of cardEls.slice(0, 12)) {
      const p = el.dataset.mapCardPath;
      if (p) {
        visibleMapLibPaths.add(p);
        scheduleMapCardInspect(p);
      }
    }
    flushInspectMapCardBatch();

    if (typeof IntersectionObserver !== 'undefined' && scrollBox) {
      previewRuntime.activeMapLibObserver = new IntersectionObserver(
        (entries) => {
          for (const entry of entries) {
            const p = (entry.target as HTMLElement).dataset.mapCardPath;
            if (!p) continue;
            if (entry.isIntersecting) {
              visibleMapLibPaths.add(p);
              scheduleMapCardInspect(p);
            } else {
              visibleMapLibPaths.delete(p);
              cancelQueuedCollectionThumb(p);
            }
          }
        },
        { root: scrollBox, rootMargin: '220px 0px', threshold: 0.01 }
      );
      for (const el of cardEls) {
        previewRuntime.activeMapLibObserver.observe(el);
      }
    }
  }
}

