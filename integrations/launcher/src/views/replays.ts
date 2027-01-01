import {
  deleteReplayFile,
  isTauriRuntime,
  openInFileManager,
  pickReplayFileDialog,
  renameReplayFile,
} from '../backend/tauriBridge';
import { openConfirmModal, openTextPromptModal } from '../features/modals';
import { MAPS } from '../state/catalog';
import { persistConfig } from '../state/persistence';
import { playText, replayFormatMessage } from '../features/playText';
import { L, esc, mapText, state, tr } from '../state/store';
import {
  formatBytes,
  formatEpochShort,
  joinSubdirPath,
  setStageDelegation,
  showToast,
} from '../ui/dom';
import {
  buildCurrentMapPreviewIndex,
  resolvePreviewForMapName,
  setHtmlPreservingImages,
  wirePreviewFallbackImages,
} from '../ui/mapPreviews';
import {
  guessFeaturedMapId,
  localizeDemoReplayDate,
  localizeDemoReplayPlayers,
  localizeGameModeLabel,
  setSkirmishMapPath,
} from '../ui/rosterAndLobbyFormat';

export interface ReplaysViewContext {
  renderAll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  refreshLocalCatalogs: () => Promise<void>;
  toggleFavoriteReplay: (filename: string) => void;
  triggerRealReplayLaunch: (replayPath: string) => Promise<void>;
}

export function renderReplays(stage: HTMLElement, ctx: ReplaysViewContext): void {
  const t = tr().replays;
  const eu = tr().engineUi;
  const useLive = isTauriRuntime() || state.localReplays.length > 0;
  const busy = Boolean(state.engine.running);
  const rf = state.replayFilter;
  const q = rf.search.trim().toLowerCase();
  const favSet = new Set(state.favoriteReplays);
  const replayPreviewIdx = buildCurrentMapPreviewIndex();

  const replayVersion = state.engine.liveProbeJson?.replay_version ?? 0;
  const incompatible = (rp: (typeof state.localReplays)[number]) =>
    rp.playable && replayVersion > 0 && rp.version > 0 && rp.version !== replayVersion;
  const mismatches = state.localReplays.filter(incompatible);
  const diagCount = state.localReplays.filter(rp => !rp.playable).length;
  const playableCount = state.localReplays.length - diagCount - mismatches.length;

  const filteredLocalReplays = state.localReplays.filter((rp) => {
    if (rf.playableOnly && (!rp.playable || incompatible(rp))) return false;
    if (rf.onlyFavorites && !favSet.has(rp.filename)) return false;
    if (q && !rp.mapName.toLowerCase().includes(q) && !rp.filename.toLowerCase().includes(q)) {
      return false;
    }
    return true;
  });

  const hasActiveFilter = Boolean(q || rf.onlyFavorites || (rf.playableOnly && playableCount < state.localReplays.length));

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-2.5 flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        ${
          useLive && state.localReplays.length > 0
            ? `<p class="text-xs text-[#9ec4ea] mt-1">${esc(
                L(
                  `${playableCount} playable ${playableCount === 1 ? 'replay' : 'replays'}${diagCount > 0 ? ` · ${diagCount} diagnostic` : ''}`,
                  `${playableCount} 场可回放录像${diagCount > 0 ? ` · ${diagCount} 份诊断记录` : ''}`,
                  `${playableCount} ${playableCount === 1 ? 'abspielbares Replay' : 'abspielbare Replays'}${diagCount > 0 ? ` · ${diagCount} Diagnose` : ''}`,
                  `รีเพลย์ที่เล่นได้ ${playableCount} รายการ${diagCount > 0 ? ` · บันทึกวิเคราะห์ ${diagCount} ไฟล์` : ''}`,
                  `${playableCount} replay xem được${diagCount > 0 ? ` · ${diagCount} tệp chẩn đoán` : ''}`
                )
              )}${mismatches.length ? ` · ${mismatches.length} ${esc(playText('incompatible'))}` : ''}</p>`
            : ''
        }
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <input type="search" id="rp-search" value="${esc(rf.search)}" placeholder="${esc(L('Search map or replay…', '搜索地图或录像名称…', 'Karte oder Replay suchen…', 'ค้นหาชื่อแผนที่หรือรีเพลย์…', 'Tìm bản đồ hoặc replay…'))}" class="sc-input h-8 px-3 rounded-[2px] text-xs w-48 backdrop-blur-md" />
        ${
          useLive
            ? `<button id="rp-playable-toggle" aria-pressed="${rf.playableOnly}" class="h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer ${rf.playableOnly ? 'btn-cobalt' : 'btn-steel'}" title="${esc(
                diagCount > 0
                  ? L(
                      `Hide non-playable diagnostic dumps (${diagCount} diagnostic files)`,
                      `隐藏非可回放的诊断日志录像（${diagCount} 个诊断文件）`,
                      `Nicht abspielbare Diagnose-Dateien ausblenden (${diagCount} Dateien)`,
                      `ซ่อนไฟล์บันทึกวิเคราะห์ที่เล่นไม่ได้ (${diagCount} ไฟล์)`,
                      `Ẩn các tệp chẩn đoán không phát được (${diagCount} tệp)`
                    )
                  : L(
                      'Hide non-playable diagnostic dumps',
                      '隐藏非可回放的诊断日志录像',
                      'Nicht abspielbare Diagnose-Dateien ausblenden',
                      'ซ่อนไฟล์บันทึกวิเคราะห์ที่เล่นไม่ได้',
                      'Ẩn các tệp chẩn đoán không phát được'
                    )
              )}">${esc(L('Playable Only', '仅可回放', 'Nur abspielbare', 'เฉพาะที่เล่นได้', 'Chỉ bản phát được'))}</button>`
            : ''
        }
        ${useLive ? `<button id="rp-fav-toggle" aria-pressed="${rf.onlyFavorites}" class="h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer ${rf.onlyFavorites ? 'btn-amber' : 'btn-steel'}">★ (${state.favoriteReplays.length})</button>` : ''}
        ${isTauriRuntime() && state.engine.veraDataDir ? `<button id="rp-open-dir-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Open Replays Folder', '打开录像目录', 'Replay-Ordner öffnen', 'เปิดโฟลเดอร์รีเพลย์', 'Mở thư mục Replay'))}">📂</button>` : ''}
        <button id="rp-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
        <button id="rp-browse-btn" class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(eu.openReplayFileBtn)}</button>
      </div>
    </div>
    <div class="floating-glass rounded-[4px] flex-1 min-h-[320px] lg:min-h-0 lg:max-h-[860px] overflow-y-auto">
      ${
        useLive
          ? filteredLocalReplays.length === 0
            ? `<div class="h-full flex flex-col items-center justify-center text-center gap-3 p-8 text-xs text-[#92b8e2]">
                <div class="text-sm font-semibold text-white">${esc(
                  !q && !rf.onlyFavorites && mismatches.length && new Set(mismatches.map(rp => rp.version)).size === 1
                    ? replayFormatMessage(mismatches[0].version, replayVersion)
                    : state.localReplays.length > 0 && hasActiveFilter
                    ? L(
                        'No replays match the active filters',
                        '当前筛选条件下没有匹配的录像',
                        'Keine Replays entsprechen den aktiven Filtern',
                        'ไม่พบรีเพลย์ที่ตรงกับตัวกรองปัจจุบัน',
                        'Không có replay nào khớp bộ lọc đang chọn'
                      )
                    : eu.noReplaysFound
                )}</div>
                ${
                  state.localReplays.length > 0 && hasActiveFilter
                    ? `<button id="rp-reset-filters-btn" type="button" class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(
                        L('Show All Replays', '显示全部录像', 'Alle Replays anzeigen', 'แสดงรีเพลย์ทั้งหมด', 'Hiện tất cả Replay')
                      )}</button>`
                    : `<button id="rp-first-skirmish" class="btn-cobalt mode-presets">${esc(tr().nav.skirmish)} →</button>`
                }
              </div>`
            : filteredLocalReplays
                .map((rp) => {
                  const mismatch = incompatible(rp);
                  const canWatch = rp.playable && !mismatch && !busy;
                  const isFav = favSet.has(rp.filename);
                  const fallbackMap = MAPS[guessFeaturedMapId(rp.mapName)] || MAPS.heck;
                  const rpPrev = resolvePreviewForMapName(rp.mapName, fallbackMap, replayPreviewIdx, {
                    fullSize: false,
                    warmLocal: false,
                    allowFeaturedFallback: false,
                  });
                  const durationStr =
                    rp.ticksHint && rp.tickHz > 0
                      ? `${Math.floor(rp.ticksHint / rp.tickHz / 60)}m ${Math.floor((rp.ticksHint / rp.tickHz) % 60)}s`
                      : '';
                  const metaParts = [
                    durationStr,
                    rp.modifiedEpochMs ? formatEpochShort(rp.modifiedEpochMs) : '',
                    formatBytes(rp.sizeBytes),
                  ].filter(Boolean);
                  const customStem = rp.filename.replace(/\.(json(\.gz)?|vrep)$/i, '');
                  const showCustomStem =
                    customStem.length > 0 &&
                    customStem.toLowerCase() !== rp.mapName.trim().toLowerCase() &&
                    rp.filename.trim().toLowerCase() !== rp.mapName.trim().toLowerCase() &&
                    !/^(?:replay|match|game)[-_]?(?:tick)?\d+/i.test(customStem);
                  return `
                  <div class="lobby-row px-4 py-2.5 flex flex-wrap items-center justify-between gap-3" title="${esc(rp.filename)}">
                    <div class="flex items-center gap-3.5 min-w-0 flex-1">
                      <div class="relative w-20 h-[50px] rounded-[3px] overflow-hidden border border-[#52a0f2]/40 bg-[#040a14] shrink-0 shadow">
                        <img src="${esc(rpPrev.src)}" alt="${esc(rp.mapName)}" ${rpPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(rpPrev.fallbackSrc)}" ${rpPrev.isWeb && rpPrev.onlineSha ? `data-preview-online-sha="${esc(rpPrev.onlineSha)}"` : ''} class="w-full h-full object-cover" loading="lazy" />
                      </div>
                      <div class="min-w-0 space-y-1">
                        <div class="replay-name flex items-center gap-2">
                          <button data-fav-replay="${esc(rp.filename)}" class="text-sm leading-none cursor-pointer ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(L('Favorite replay', '收藏录像', 'Replay als Favorit markieren', 'ติดดาวรีเพลย์โปรด', 'Đánh dấu replay yêu thích'))}">${isFav ? '★' : '☆'}</button>
                          <span class="font-bold text-sm text-white truncate" title="${esc(rp.mapName)}">${esc(rp.mapName)}</span>
                          <span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono uppercase ${rp.playable && !mismatch ? 'bg-[#0d3220] border border-[#36e388]/30 text-[#5ef0a2]' : 'bg-[#1a2234] border border-[#64748b]/30 text-[#8ba6c7]'}">${esc(mismatch ? playText('incompatible') : rp.playable ? eu.playableBadge : eu.diagnosticBadge)}</span>
                        </div>
                        ${mismatch ? `<p class="text-[13px] text-[#ffcf94]">${esc(replayFormatMessage(rp.version, replayVersion))}</p>` : ''}
                        <div class="text-xs text-[#92b8e2] flex items-center gap-1.5 flex-wrap">
                          ${showCustomStem ? `<span class="text-[#c8e4ff] truncate max-w-[180px]">${esc(customStem)}</span><span class="text-[#4a6f98]">·</span>` : ''}
                          <span class="font-mono text-[11px]">${esc(metaParts.join(' · '))}</span>
                        </div>
                      </div>
                    </div>
                    <div class="flex items-center gap-1.5 shrink-0">
                      ${
                        rpPrev.localMap
                          ? `<button data-play-replay-map="${esc(rpPrev.localMap.path)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs font-semibold cursor-pointer" title="${esc(L('Play this map in Skirmish', '在遭遇战中游玩此地图', 'Diese Karte im Gefecht spielen', 'เล่นแผนที่นี้ในโหมดศึกประลอง', 'Chơi bản đồ này trong Giao tranh'))}">${esc(L('Play Map', '游玩同图', 'Karte spielen', 'เล่นแผนที่นี้', 'Chơi bản đồ'))}</button>`
                          : ''
                      }
                      ${
                        isTauriRuntime()
                          ? `<button data-reveal-replay="${esc(rp.path)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Reveal in folder', '在文件夹中显示', 'Im Ordner anzeigen', 'แสดงในโฟลเดอร์', 'Hiện trong thư mục'))}">📂</button>
                             <button data-rename-replay="${esc(rp.path)}" data-rename-cur="${esc(rp.filename)}" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}">${esc(L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}</button>
                             <button data-delete-replay="${esc(rp.path)}" data-delete-name="${esc(rp.filename)}" class="btn-steel hover:border-[#f87171]/60 hover:text-[#fca5a5] h-8 px-2.5 rounded-[2px] text-xs cursor-pointer" title="${esc(L('Delete', '删除录像', 'Löschen', 'ลบ', 'Xóa'))}">✕</button>`
                          : ''
                      }
                      <button data-watch-replay="${esc(rp.path)}" ${!canWatch ? 'disabled' : ''} class="${canWatch ? 'btn-cobalt cursor-pointer' : 'btn-steel opacity-45 cursor-not-allowed'} h-8 px-4 rounded-[2px] text-xs font-bold uppercase shrink-0">${esc(t.watchBtn)}</button>
                    </div>
                  </div>
                `;
                })
                .join('')
          : state.replays
              .map((rp) => {
                const m = MAPS[rp.mapId] || MAPS.heck;
                return `
                <div class="lobby-row px-4 py-3 flex flex-wrap items-center justify-between gap-3">
                  <div class="flex items-center gap-3.5">
                    <img src="${m.art}" alt="" class="w-20 h-[50px] object-cover rounded-[3px] border border-[#64b6ff]/45" />
                    <div>
                      <div class="flex items-center gap-2">
                        <span class="font-bold text-sm text-white">${esc(mapText(m.id).name)}</span>
                        <span class="font-mono text-xs text-[#84c0f8]">${esc(rp.format)}</span>
                        <span class="text-xs font-semibold ${rp.victory ? 'text-[#5ef0a2]' : 'text-[#ff7878]'}">${esc(rp.victory ? t.victory : t.defeat)}</span>
                      </div>
                      <div class="text-xs text-[#92b8e2] mt-0.5">${esc(localizeGameModeLabel(rp.mode))} · ${esc(localizeDemoReplayPlayers(rp.players))} · ${esc(rp.duration)} · ${esc(localizeDemoReplayDate(rp.date))}</div>
                    </div>
                  </div>
                  <button data-demo-replay class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(t.watchBtn)}</button>
                </div>
              `;
              })
              .join('')
      }
    </div>
  `
  );

  wirePreviewFallbackImages(stage);

  setStageDelegation(stage, {
    onInput: (_e, target) => {
      if (target.id === 'rp-search') {
        state.replayFilter.search = (target as HTMLInputElement).value;
        ctx.renderAll();
      }
    },
    onClick: (_e, target) => {
      if (target.closest('#rp-playable-toggle')) {
        state.replayFilter.playableOnly = !state.replayFilter.playableOnly;
        ctx.renderAll();
        return;
      }
      if (target.closest('#rp-fav-toggle')) {
        state.replayFilter.onlyFavorites = !state.replayFilter.onlyFavorites;
        ctx.renderAll();
        return;
      }
      if (target.closest('#rp-first-skirmish')) {
        ctx.setTopSection('skirmish');
        return;
      }
      if (target.closest('#rp-reset-filters-btn')) {
        state.replayFilter.search = '';
        state.replayFilter.playableOnly = false;
        state.replayFilter.onlyFavorites = false;
        ctx.renderAll();
        return;
      }
      if (target.closest('#rp-open-dir-btn')) {
        if (state.engine.veraDataDir) {
          void openInFileManager(joinSubdirPath(state.engine.veraDataDir, 'replays'), true).catch((err) =>
            showToast(String(err), 'warning')
          );
        }
        return;
      }
      if (target.closest('#rp-refresh-btn')) {
        void ctx.refreshLocalCatalogs();
        return;
      }
      if (target.closest('#rp-browse-btn')) {
        void pickReplayFileDialog().then((picked) => {
          if (picked) void ctx.triggerRealReplayLaunch(picked);
        });
        return;
      }
      const playMapBtn = target.closest<HTMLButtonElement>('[data-play-replay-map]');
      if (playMapBtn?.dataset.playReplayMap) {
        setSkirmishMapPath(playMapBtn.dataset.playReplayMap);
        ctx.setTopSection('skirmish', 'skirmish');
        return;
      }
      const favBtn = target.closest<HTMLButtonElement>('[data-fav-replay]');
      if (favBtn?.dataset.favReplay) {
        ctx.toggleFavoriteReplay(favBtn.dataset.favReplay);
        return;
      }
      const revealBtn = target.closest<HTMLButtonElement>('[data-reveal-replay]');
      if (revealBtn?.dataset.revealReplay) {
        void openInFileManager(revealBtn.dataset.revealReplay, false).catch((err) =>
          showToast(String(err), 'warning')
        );
        return;
      }
      const renameBtn = target.closest<HTMLButtonElement>('[data-rename-replay]');
      if (renameBtn?.dataset.renameReplay) {
        const rpPath = renameBtn.dataset.renameReplay;
        const curName = renameBtn.dataset.renameCur || '';
        const initialStem = curName.replace(/\.(json(\.gz)?|vrep)$/i, '');
        openTextPromptModal({
          title: L('Rename Replay', '重命名录像文件', 'Replay umbenennen', 'เปลี่ยนชื่อไฟล์รีเพลย์', 'Đổi tên Replay'),
          label: L(
            'New name (.vrep / .json / .json.gz extension preserved)',
            '新名称（将自动保留 .vrep / .json / .json.gz 扩展名）',
            'Neuer Name (Endung .vrep / .json / .json.gz bleibt erhalten)',
            'ชื่อใหม่ (คงนามสกุล .vrep / .json / .json.gz ให้อัตโนมัติ)',
            'Tên mới (tự động giữ đuôi .vrep / .json / .json.gz)'
          ),
          initialValue: initialStem,
          confirmLabel: L('Rename', '重命名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'),
          cancelLabel: tr().modals.cancel,
          openModal: ctx.openModal,
          closeModal: ctx.closeModal,
          onSubmit: async (newName) => {
            try {
              const newPath = await renameReplayFile(state.engine.veraBin, rpPath, newName);
              const newFilename = newPath.split(/[\\/]/).pop() || '';
              const favIdx = state.favoriteReplays.indexOf(curName);
              if (favIdx >= 0 && newFilename) {
                state.favoriteReplays[favIdx] = newFilename;
                void persistConfig();
              }
              await ctx.refreshLocalCatalogs();
              showToast(
                L(`Renamed to ${newFilename}`, `已重命名为 ${newFilename}`, `Umbenannt in ${newFilename}`, `เปลี่ยนชื่อเป็น ${newFilename} แล้ว`, `Đã đổi tên thành ${newFilename}`),
                'success'
              );
            } catch (err) {
              showToast(String(err), 'warning');
            }
          },
        });
        return;
      }
      const deleteBtn = target.closest<HTMLButtonElement>('[data-delete-replay]');
      if (deleteBtn?.dataset.deleteReplay) {
        const rpPath = deleteBtn.dataset.deleteReplay;
        const rpName = deleteBtn.dataset.deleteName || '';
        openConfirmModal({
          title: L('Delete Replay', '删除录像文件', 'Replay löschen', 'ลบไฟล์รีเพลย์', 'Xóa Replay'),
          message: L(
            'Permanently delete this replay file? This cannot be undone.',
            '确定要永久删除此录像文件吗？此操作无法撤销。',
            'Diese Replay-Datei endgültig löschen? Dies kann nicht rückgängig gemacht werden.',
            'ต้องการลบไฟล์รีเพลย์นี้ถาวรหรือไม่? การดำเนินการนี้ไม่สามารถย้อนกลับได้',
            'Xóa vĩnh viễn tệp replay này? Thao tác này không thể hoàn tác.'
          ),
          detail: rpName,
          confirmLabel: L('Delete', '确认删除', 'Löschen', 'ลบ', 'Xóa'),
          cancelLabel: tr().modals.cancel,
          danger: true,
          openModal: ctx.openModal,
          closeModal: ctx.closeModal,
          onConfirm: async () => {
            try {
              await deleteReplayFile(state.engine.veraBin, rpPath);
              state.favoriteReplays = state.favoriteReplays.filter((f) => f !== rpName);
              void persistConfig();
              await ctx.refreshLocalCatalogs();
              showToast(
                L(`Deleted ${rpName}`, `已删除 ${rpName}`, `${rpName} gelöscht`, `ลบ ${rpName} แล้ว`, `Đã xóa ${rpName}`),
                'info'
              );
            } catch (err) {
              showToast(String(err), 'warning');
            }
          },
        });
        return;
      }
      const watchBtn = target.closest<HTMLButtonElement>('[data-watch-replay]');
      if (watchBtn?.dataset.watchReplay && !watchBtn.disabled) {
        void ctx.triggerRealReplayLaunch(watchBtn.dataset.watchReplay);
        return;
      }
      if (target.closest('[data-demo-replay]')) {
        showToast(
          L(
            'Run in the native Tauri desktop app to watch local replays',
            '请在桌面端应用中直接播放本地录像',
            'Starte die native Desktop-App, um lokale Replays abzuspielen',
            'เปิดในแอปเดสก์ท็อปเพื่อรับชมไฟล์รีเพลย์ในเครื่อง',
            'Chạy ứng dụng máy tính để xem các tệp replay trên máy'
          ),
          'info'
        );
      }
    },
  });
}
