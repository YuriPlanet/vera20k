import {
  createLobbyRoom,
  isTauriRuntime,
  openInFileManager,
  pickMapFileDialog,
  runVeraGenerateMap,
  type HdMapPreview,
  type LobbyEventsPayload,
  type LocalMapEntry,
  type OnlineCatalogMap,
} from "../../backend/tauriBridge";
import {
  lookupMapMastery,
  recordLauncherAchievementAction,
  renderMapMasteryPipsHtml,
  saveAchievementRecord,
} from "../../features/achievementBadges";
import { buildDiscordSeedInviteText, copyTextToClipboard } from "../../features/invites";
import {
  getMapSortOptions,
  normalizeMapSortMode,
  resolveRecentLocalMaps,
  sortLocalMaps,
  sortOnlineMaps,
  type MapSortMode,
} from "../../features/mapLibraryTools";
import { getAvailableOnlineModes } from "../../features/onlineCompat";
import {
  DEFAULT_RMG_ADVANCED,
  ONLINE_MAP_CATEGORIES,
  RMG_ADVANCED_FIELDS,
  RMG_HISTORY_MAX,
  RMG_PLAYER_OPTIONS,
  RMG_PRESETS,
  RMG_RESOURCES,
  RMG_SIZES,
  RMG_TIMES,
  buildRmgOptionsPayload,
  formatOnlineMapCardTags,
  matchesOnlineMapCategory,
  type RmgAdvancedValues,
  type RmgHistoryEntry,
} from "../../features/rmgAndChat";
import type { SettingsTab } from "../../features/settingsModal";
import { I18N } from "../../i18n/translations";
import {
  MAPS,
  STOCK_ROOM_MODES,
  getStockRoomModeById,
  getStockRoomModeByName,
  type HostMapDraft,
  type RoomSeat,
  type RoomSummary,
} from "../../state/catalog";
import { bookmarkRandomSeed, persistConfig, recordRecentMap } from "../../state/persistence";
import {
  L,
  canEditActiveRoomMap,
  esc,
  getActiveRoomMode,
  hasActiveRoom,
  isLiveOnline,
  mapText,
  state,
  tr,
} from "../../state/store";
import { formatBytes, normalizePathForCompare, pickLongestLabel, showToast } from "../../ui/dom";
import {
  ensureHdPreview,
  findMatchingLocalMapForFeatured,
  getActiveRoomMapPreview,
  getFeaturedMapPreview,
  getMapCardVisual,
  loadedOnlinePreviewSrcs,
  previewRuntime,
  renderRa2SpawnPinHtml,
  setHtmlPreservingImages,
  subscribeHdPreview,
  theaterFallbackArt,
  wirePreviewFallbackImages,
} from "../../ui/mapPreviews";
import {
  getActiveRoomSpawns,
  getColorByIndex,
  guessFeaturedMapId,
  lobbyHostLabel,
  setSkirmishMapPath,
} from "../../ui/rosterAndLobbyFormat";
import {
  applyOnlineMapToActiveRoom,
  buildLocalMapIndex,
  downloadOnlineCatalogMapEntry,
  findLocalMapForOnlineEntry,
  getOnlineMapVisual,
  onlineMapRuntime,
  resolveOnlineMapLocalTarget,
  type OnlineMapDownloadHooks,
} from "../mapLibrary";
import type { OnlineAuthTab } from "./authAndPlayerModals";
import { closeModal, createModalSession, openModal, refreshActiveModal, setActiveModalCleanup } from "./modalHost";

export interface MapModalsDeps extends Omit<OnlineMapDownloadHooks, "closeModal" | "refreshActiveModal"> {
  applyLobbyEvents: (payload: LobbyEventsPayload) => void;
  enterRoom: (r: RoomSummary, asSpec: boolean) => void;
  leaveQuickMatchQueueIfActive: (notifyServer: boolean) => void;
  openAccountModal: (initialTab?: SettingsTab) => void;
  openOnlineAuthModal: (
    initialTab?: OnlineAuthTab,
    prefillUser?: string,
    inlineMsg?: { tone: "error" | "ok"; text: string } | null,
    initialDeleteMode?: "password" | "code"
  ) => void;
  pickMyStart: (n: number) => void;
  useMapInRoom: (id: string) => void;
}

export function createMapModals(rawDeps: MapModalsDeps) {
  const deps: OnlineMapDownloadHooks & MapModalsDeps = {
    ...rawDeps,
    closeModal,
    refreshActiveModal,
  };
  const {
    renderAll,
    refreshLocalCatalogs,
    publishHostOptions,
    openActiveRoom,
    setTopSection,
    hostRoomWithMap,
    syncAchievementsNow,
    applyLobbyEvents,
    enterRoom,
    leaveQuickMatchQueueIfActive,
    openAccountModal,
    openOnlineAuthModal,
    pickMyStart,
    useMapInRoom,
  } = deps;

  function recordRmgHistory(entry: RmgHistoryEntry): void {
    state.rmgHistory = [
      entry,
      ...state.rmgHistory.filter((h) => h.code !== entry.code),
    ].slice(0, RMG_HISTORY_MAX);
    state.achievements.record = recordLauncherAchievementAction(
      state.achievements.record,
      'rmg_generated'
    );
    saveAchievementRecord(state.achievements.record);
    syncAchievementsNow({ notify: true });
  }

  function openRandomMapModal(
    initialShareCode = '',
    target: 'skirmish' | 'room' = 'skirmish'
  ): void {
    const eu = tr().engineUi;
    let modeTab: 'basic' | 'advanced' | 'history' | 'code' = initialShareCode ? 'code' : 'basic';
    let seed = Math.floor(Math.random() * 65535);
    let players = 4;
    let size = 2;
    let mapType = 1;
    let theater = 0;
    let time = 1;
    let resources = 1;
    let fairStarts = true;
    let useAdvanced = false;
    let advanced: RmgAdvancedValues = { ...DEFAULT_RMG_ADVANCED };
    let activePresetId: string | null = null;
    let shareCode = initialShareCode;
    let bookmarkOnGenerate = true;
    let generating = false;

    const applyGeneratedPath = async (outputPath: string, resCode: string, resSha: string) => {
      await refreshLocalCatalogs();
      if (target === 'room' && hasActiveRoom()) {
        state.online.room.localMapPath = outputPath;
        state.online.room.officialMapFileName = null;
        state.online.room.localMapProbe = null;
        state.online.room.localMapProbeModeId = null;
        state.online.room.randomMapMeta = null;
        state.online.room.stagingDigest = '';
        state.activeRoom.revision++;
        ensureHdPreview(outputPath, true);
        if (isTauriRuntime() && state.online.room.inRoom && state.online.room.isHost) {
          void publishHostOptions(true);
        }
        openActiveRoom();
      } else {
        setSkirmishMapPath(outputPath);
        setTopSection('skirmish', 'skirmish');
      }
      showToast(
        `${L('Generated map', '已生成随机地图', 'Karte generiert', 'สร้างแผนที่สุ่มแล้ว', 'Đã tạo bản đồ ngẫu nhiên')}: ${resCode} (${resSha.slice(0, 10)}…)`,
        'success'
      );
    };

    const renderModal = () => {
      const historyItems = state.rmgHistory;
      const terrainFields = RMG_ADVANCED_FIELDS.filter((f) => f.group === 'terrain');
      const objectFields = RMG_ADVANCED_FIELDS.filter((f) => f.group === 'objects');
      const tabBtn = (id: string, tab: typeof modeTab, label: string, activeDot = false) =>
        `<button id="${id}" type="button" class="relative px-3 py-1.5 rounded-[2px] text-[11px] font-bold uppercase tracking-wider cursor-pointer transition-colors ${modeTab === tab ? 'bg-[#173966]/90 text-white' : 'text-[#82aad4] hover:text-white'}">${esc(label)}${activeDot ? `<span data-rm-adv-dot class="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-[#62c2ff] pointer-events-none"></span>` : ''}</button>`;

      const root = openModal(`
        <div class="glass-modal rounded-[4px] w-[min(94vw,640px)] max-h-[88vh] flex flex-col overflow-hidden">
          <div class="shrink-0 px-5 py-3 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <h2 class="font-bold text-sm uppercase tracking-wider text-white truncate">${esc(eu.randomMapTitle)}</h2>
              ${target === 'room' ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#0d2747] text-[#8bc6ff] shrink-0">${esc(L('FOR ACTIVE ROOM', '应用到当前房间', 'FÜR AKTIVEN RAUM', 'ใช้กับห้องปัจจุบัน', 'CHO PHÒNG HIỆN TẠI'))}</span>` : ''}
            </div>
            <button id="rm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
          </div>
          <div class="shrink-0 px-5 pt-2.5 pb-2 border-b border-[#52a0f2]/20 bg-[#051021]/65 flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-1">
              ${tabBtn('rm-tab-opt', 'basic', L('Basic', '基础', 'Basis', 'พื้นฐาน', 'Cơ bản'))}
              ${tabBtn('rm-tab-adv', 'advanced', L('Advanced', '高级', 'Erweitert', 'ขั้นสูง', 'Nâng cao'), useAdvanced)}
              ${tabBtn('rm-tab-hist', 'history', L(`History (${historyItems.length})`, `历史 (${historyItems.length})`, `Verlauf (${historyItems.length})`, `ประวัติ (${historyItems.length})`, `Lịch sử (${historyItems.length})`))}
              ${tabBtn('rm-tab-code', 'code', eu.tabShareCode)}
            </div>
            ${
              modeTab === 'basic' || modeTab === 'advanced'
                ? `<button id="rm-reset-btn" type="button" class="ghost-action h-6 px-2 text-[11px] text-[#8ab4de] hover:text-white cursor-pointer">${esc(L('Reset', '重置默认', 'Zurücksetzen', 'รีเซ็ต', 'Đặt lại'))}</button>`
                : ''
            }
          </div>
          <div class="p-5 space-y-3.5 text-xs overflow-y-auto min-h-0">
            ${
              modeTab === 'basic' || modeTab === 'advanced'
                ? `
              <div class="flex flex-wrap items-center gap-1.5 pb-2 border-b border-[#52a0f2]/18">
                <span class="text-[10px] font-bold uppercase tracking-wider text-[#6f96be] mr-1">${esc(L('Presets', '预设', 'Vorlagen', 'ชุดตั้งค่า', 'Mẫu sẵn'))}</span>
                ${RMG_PRESETS.map(
                  (p) =>
                    `<button type="button" data-rm-preset="${p.id}" class="h-6 px-2.5 rounded-[2px] text-[11px] font-medium cursor-pointer transition-colors ${activePresetId === p.id ? 'btn-cobalt text-white' : 'btn-steel text-[#b8daf8]'}">${esc(L(p.labelEn, p.labelZh, p.labelDe, p.labelTh, p.labelVi))}</button>`
                ).join('')}
              </div>`
                : ''
            }
            ${
              modeTab === 'basic'
                ? `
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(eu.seedLabel)}</span>
                  <div class="flex gap-1.5">
                    <input id="rm-seed" type="number" min="0" max="65535" value="${seed}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono" />
                    <button id="rm-dice" type="button" class="btn-steel h-8 px-2.5 rounded-[2px] cursor-pointer" title="${esc(L('Randomize seed', '随机种子', 'Zufälliger Seed', 'สุ่มค่า Seed', 'Ngẫu nhiên hạt giống'))}">🎲</button>
                  </div>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(eu.playersLabel)}</span>
                  <select id="rm-players" class="sc-input w-full h-8 px-2 rounded-[2px] font-mono">
                    ${RMG_PLAYER_OPTIONS.map((n) => `<option value="${n}" ${players === n ? 'selected' : ''}>${n}P</option>`).join('')}
                  </select>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(eu.sizeLabel)}</span>
                  <select id="rm-size" class="sc-input w-full h-8 px-2 rounded-[2px]">
                    ${RMG_SIZES.map((s) => `<option value="${s.value}" ${size === s.value ? 'selected' : ''}>${esc(L(s.labelEn, s.labelZh, s.labelDe, s.labelTh, s.labelVi))}</option>`).join('')}
                  </select>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(eu.mapTypeLabel)}</span>
                  <select id="rm-type" class="sc-input w-full h-8 px-2 rounded-[2px]">
                    <option value="0" ${mapType === 0 ? 'selected' : ''}>${esc(L('Archipelago', '群岛 (Archipelago)', 'Archipel', 'หมู่เกาะ', 'Quần đảo'))}</option>
                    <option value="1" ${mapType === 1 ? 'selected' : ''}>${esc(L('Continent', '大陆 (Continent)', 'Kontinent', 'ทวีปใหญ่', 'Lục địa'))}</option>
                    <option value="2" ${mapType === 2 ? 'selected' : ''}>${esc(L('Team Continents', '阵营大陆 (Team Continents)', 'Team-Kontinente', 'ทวีปแยกตามทีม', 'Lục địa theo đội'))}</option>
                    <option value="3" ${mapType === 3 ? 'selected' : ''}>${esc(L('Inland', '内陆 (Inland)', 'Binnenland', 'แผ่นดินตอนใน', 'Nội địa'))}</option>
                    <option value="4" ${mapType === 4 ? 'selected' : ''}>${esc(L('Mountainous', '山地 (Mountainous)', 'Gebirgig', 'เทือกเขา', 'Đồi núi'))}</option>
                  </select>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(eu.theaterLabel)}</span>
                  <select id="rm-theater" class="sc-input w-full h-8 px-2 rounded-[2px]">
                    <option value="0" ${theater === 0 ? 'selected' : ''}>${esc(tr().theaters.Temperate)}</option>
                    <option value="1" ${theater === 1 ? 'selected' : ''}>${esc(tr().theaters.Snow)}</option>
                  </select>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(L('Time of Day', '时间段 (Time of Day)', 'Tageszeit', 'ช่วงเวลาของวัน', 'Thời gian trong ngày'))}</span>
                  <select id="rm-time" class="sc-input w-full h-8 px-2 rounded-[2px]">
                    ${RMG_TIMES.map((tm) => `<option value="${tm.value}" ${time === tm.value ? 'selected' : ''}>${esc(L(tm.labelEn, tm.labelZh, tm.labelDe, tm.labelTh, tm.labelVi))}</option>`).join('')}
                  </select>
                </label>
                <label class="block space-y-1">
                  <span class="text-[#94bce6]">${esc(L('Resources', '资源丰富度 (Resources)', 'Ressourcen', 'ทรัพยากรแร่', 'Tài nguyên'))}</span>
                  <select id="rm-resources" class="sc-input w-full h-8 px-2 rounded-[2px]">
                    ${RMG_RESOURCES.map((rs) => `<option value="${rs.value}" ${resources === rs.value ? 'selected' : ''}>${esc(L(rs.labelEn, rs.labelZh, rs.labelDe, rs.labelTh, rs.labelVi))}</option>`).join('')}
                  </select>
                </label>
                <label class="flex items-center gap-2 pt-5 cursor-pointer text-[#d4ebff]">
                  <input id="rm-fair" type="checkbox" ${fairStarts ? 'checked' : ''} class="accent-[#3698ff]" />
                  <span>${esc(eu.fairStartsLabel)}</span>
                </label>
              </div>
            `
                : modeTab === 'advanced'
                  ? `
              <div class="space-y-3">
                <label class="flex items-center justify-between gap-2 pb-2 border-b border-[#52a0f2]/18 cursor-pointer text-[#d4ebff]">
                  <span>${esc(L('Apply custom terrain & object sliders', '启用自定义地形与物体滑块', 'Eigene Gelände- & Objektregler anwenden', 'ปรับแต่งแถบเลื่อนภูมิประเทศและวัตถุเอง', 'Áp dụng thanh trượt địa hình & vật thể tùy chỉnh'))}</span>
                  <input id="rm-use-adv" type="checkbox" ${useAdvanced ? 'checked' : ''} class="accent-[#3698ff]" />
                </label>
                <div class="space-y-1.5">
                  <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('Terrain & Resources', '地形参数', 'Gelände & Ressourcen', 'ภูมิประเทศ & ทรัพยากร', 'Địa hình & Tài nguyên'))}</div>
                  <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2">
                    ${terrainFields
                      .map(
                        (f) => `
                      <label class="block space-y-0.5">
                        <div class="flex items-center justify-between text-[11px]">
                          <span class="text-[#b8d8f6]">${esc(L(f.labelEn, f.labelZh, f.labelDe, f.labelTh, f.labelVi))}</span>
                          <span data-rm-adv-val="${f.key}" class="font-mono text-[#7ec6ff]">${advanced[f.key]}%</span>
                        </div>
                        <input type="range" data-rm-adv="${f.key}" min="${f.min}" max="${f.max}" value="${advanced[f.key]}" class="w-full accent-[#3aa0ff] cursor-pointer" />
                      </label>
                    `
                      )
                      .join('')}
                  </div>
                </div>
                <div class="space-y-1.5 pt-2 border-t border-[#52a0f2]/18">
                  <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('VERA Map Objects', 'VERA 扩展物体', 'VERA-Kartenobjekte', 'วัตถุเสริมบนแผนที่ VERA', 'Vật thể bản đồ VERA'))}</div>
                  <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2">
                    ${objectFields
                      .map(
                        (f) => `
                      <label class="block space-y-0.5">
                        <div class="flex items-center justify-between text-[11px]">
                          <span class="text-[#b8d8f6]">${esc(L(f.labelEn, f.labelZh, f.labelDe, f.labelTh, f.labelVi))}</span>
                          <span data-rm-adv-val="${f.key}" class="font-mono text-[#7ec6ff]">${advanced[f.key]}%</span>
                        </div>
                        <input type="range" data-rm-adv="${f.key}" min="${f.min}" max="${f.max}" value="${advanced[f.key]}" class="w-full accent-[#3aa0ff] cursor-pointer" />
                      </label>
                    `
                      )
                      .join('')}
                  </div>
                </div>
              </div>
            `
                  : modeTab === 'history'
                    ? `
              <div class="space-y-2">
                ${
                  historyItems.length === 0
                    ? `<div class="py-10 text-center text-[#7ca4cc]">${esc(L('No random maps generated yet. Your last 12 generated maps appear here.', '尚未生成过随机地图。生成后的最近 12 张地图会自动保存在这里。', 'Noch keine Zufallskarten generiert. Die letzten 12 generierten Karten erscheinen hier.', 'ยังไม่มีประวัติการสร้างแผนที่สุ่ม แผนที่ล่าสุด 12 รายการจะแสดงที่นี่', 'Chưa tạo bản đồ ngẫu nhiên nào. 12 bản đồ tạo gần nhất sẽ xuất hiện tại đây.'))}</div>`
                    : historyItems
                        .map(
                          (h, idx) => `
                        <div class="recessed-panel rounded-[3px] px-3 py-2 flex items-center justify-between gap-2">
                          <div class="min-w-0">
                            <div class="font-semibold text-white truncate">${esc(h.label)}</div>
                            <div class="text-[11px] font-mono text-[#7ca4cc] truncate">${esc(h.code)}</div>
                          </div>
                          <div class="flex items-center gap-1.5 shrink-0">
                            <button type="button" data-rm-hist-restore="${idx}" class="btn-steel h-7 px-2.5 rounded-[2px] text-[11px] cursor-pointer">${esc(L('Restore', '载入参数', 'Laden', 'โหลดค่า', 'Khôi phục'))}</button>
                            <button type="button" data-rm-hist-copy="${esc(h.code)}" class="btn-steel h-7 px-2 rounded-[2px] text-[11px] cursor-pointer" title="${esc(L('Copy VR1 code', '复制 VR1 码', 'VR1-Code kopieren', 'คัดลอกรหัส VR1', 'Sao chép mã VR1'))}">📋</button>
                            ${h.mapPath ? `<button type="button" data-rm-hist-use="${idx}" class="btn-cobalt h-7 px-2.5 rounded-[2px] text-[11px] font-semibold cursor-pointer">${esc(L('Use', '使用', 'Nutzen', 'ใช้', 'Dùng'))}</button>` : ''}
                          </div>
                        </div>
                      `
                        )
                        .join('')
                }
              </div>
            `
                    : `
              <label class="block space-y-1.5">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-[#94bce6]">${esc(tr().modals.shareCode)}</span>
                  <button id="rm-copy-seed-link" type="button" class="btn-steel h-6 px-2.5 rounded-[2px] text-[11px] font-semibold cursor-pointer">${esc(
                    L('Copy Discord Seed Link', '复制 Discord 种子链接', 'Discord-Seed-Link kopieren', 'คัดลอกลิงก์ซี้ดสำหรับ Discord', 'Sao chép liên kết seed Discord')
                  )}</button>
                </div>
                <input id="rm-code" value="${esc(shareCode)}" placeholder="VR1-..." class="sc-input w-full h-9 px-3 rounded-[2px] font-mono text-xs" />
              </label>
            `
            }
            <div class="flex items-center justify-between gap-2 pt-2.5 border-t border-[#52a0f2]/25">
              <label class="flex items-center gap-1.5 text-[#b4d6f8] cursor-pointer">
                <input id="rm-bookmark" type="checkbox" ${bookmarkOnGenerate ? 'checked' : ''} class="accent-[#3698ff]" />
                <span>${esc(L('Bookmark VR1 seed', '收藏 VR1 种子到地图库', 'VR1-Seed merken', 'บันทึกซี้ด VR1', 'Lưu mã seed VR1'))}</span>
              </label>
              <div class="flex gap-2">
                <button id="rm-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.cancel)}</button>
                <button id="rm-run" ${generating ? 'disabled' : ''} class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer ${generating ? 'opacity-60' : ''}">
                  ${esc(generating ? eu.generatingBtn : eu.generateActionBtn)}
                </button>
              </div>
            </div>
          </div>
        </div>
      `);

      const playersSel = root.querySelector<HTMLSelectElement>('#rm-players');
      if (playersSel) playersSel.value = String(players);
      const sizeSel = root.querySelector<HTMLSelectElement>('#rm-size');
      if (sizeSel) sizeSel.value = String(size);
      const typeSel = root.querySelector<HTMLSelectElement>('#rm-type');
      if (typeSel) typeSel.value = String(mapType);
      const theaterSel = root.querySelector<HTMLSelectElement>('#rm-theater');
      if (theaterSel) theaterSel.value = String(theater);
      const timeSel = root.querySelector<HTMLSelectElement>('#rm-time');
      if (timeSel) timeSel.value = String(time);
      const resSel = root.querySelector<HTMLSelectElement>('#rm-resources');
      if (resSel) resSel.value = String(resources);

      root.querySelector('#rm-close')?.addEventListener('click', closeModal);
      root.querySelector('#rm-cancel')?.addEventListener('click', closeModal);
      root.querySelector('#rm-tab-opt')?.addEventListener('click', () => {
        modeTab = 'basic';
        renderModal();
      });
      root.querySelector('#rm-tab-adv')?.addEventListener('click', () => {
        modeTab = 'advanced';
        renderModal();
      });
      root.querySelector('#rm-tab-hist')?.addEventListener('click', () => {
        modeTab = 'history';
        renderModal();
      });
      root.querySelector('#rm-tab-code')?.addEventListener('click', () => {
        modeTab = 'code';
        renderModal();
      });
      root.querySelector('#rm-reset-btn')?.addEventListener('click', () => {
        players = 4;
        size = 2;
        mapType = 1;
        theater = 0;
        time = 1;
        resources = 1;
        fairStarts = true;
        useAdvanced = false;
        advanced = { ...DEFAULT_RMG_ADVANCED };
        activePresetId = null;
        renderModal();
      });
      root.querySelectorAll<HTMLButtonElement>('[data-rm-preset]').forEach((btn) => {
        btn.onclick = () => {
          const preset = RMG_PRESETS.find((p) => p.id === btn.dataset.rmPreset);
          if (!preset) return;
          activePresetId = preset.id;
          players = preset.players;
          mapType = preset.mapType;
          size = preset.size;
          resources = preset.resources;
          if (preset.theater !== null) theater = preset.theater;
          fairStarts = preset.fairStarts;
          advanced = { ...preset.advanced };
          useAdvanced = true;
          renderModal();
        };
      });
      root.querySelector('#rm-copy-seed-link')?.addEventListener('click', async () => {
        const inp = root.querySelector<HTMLInputElement>('#rm-code');
        const code = (inp?.value || shareCode).trim().toUpperCase();
        if (code.length < 5 || code.length > 64 || !/^VR1-[A-Z0-9-]+$/i.test(code)) {
          showToast(
            L(
              'Enter a valid VR1-… share code first',
              '请先输入有效的 VR1-… 种子码',
              'Bitte zuerst einen gültigen VR1-…-Freigabecode eingeben'
            ,
              'กรุณากรอกรหัสแชร์ VR1-… ที่ถูกต้องก่อน',
              'Hãy nhập mã chia sẻ VR1-… hợp lệ trước'
            ),
            'warning'
          );
          return;
        }
        const txt = buildDiscordSeedInviteText({ label: code, shareCode: code, lang: state.lang });
        const ok = await copyTextToClipboard(txt);
        showToast(
          ok
            ? L(
                'Copied Discord map seed invite link ✓',
                '已复制 Discord 地图种子邀请链接 ✓',
                'Discord-Karten-Seed-Link kopiert ✓'
              ,
                'คัดลอกลิงก์ซี้ดแผนที่สำหรับ Discord แล้ว ✓',
                'Đã sao chép liên kết mời seed bản đồ Discord ✓'
              )
            : L('Failed to copy to clipboard', '复制失败', 'Kopieren in die Zwischenablage fehlgeschlagen', 'คัดลอกไปยังคลิปบอร์ดไม่สำเร็จ', 'Không thể sao chép vào bộ nhớ tạm'),
          ok ? 'success' : 'warning'
        );
      });
      root.querySelector('#rm-dice')?.addEventListener('click', () => {
        seed = Math.floor(Math.random() * 65535);
        renderModal();
      });
      root.querySelector('#rm-seed')?.addEventListener('input', (e) => {
        seed = Math.max(0, Math.min(65535, Number((e.target as HTMLInputElement).value) || 0));
      });
      root.querySelector('#rm-players')?.addEventListener('change', (e) => {
        players = Number((e.target as HTMLSelectElement).value);
        activePresetId = null;
      });
      root.querySelector('#rm-size')?.addEventListener('change', (e) => {
        size = Number((e.target as HTMLSelectElement).value);
        activePresetId = null;
      });
      root.querySelector('#rm-type')?.addEventListener('change', (e) => {
        mapType = Number((e.target as HTMLSelectElement).value);
        activePresetId = null;
      });
      root.querySelector('#rm-theater')?.addEventListener('change', (e) => {
        theater = Number((e.target as HTMLSelectElement).value);
      });
      root.querySelector('#rm-time')?.addEventListener('change', (e) => {
        time = Number((e.target as HTMLSelectElement).value);
      });
      root.querySelector('#rm-resources')?.addEventListener('change', (e) => {
        resources = Number((e.target as HTMLSelectElement).value);
        activePresetId = null;
      });
      root.querySelector('#rm-fair')?.addEventListener('change', (e) => {
        fairStarts = (e.target as HTMLInputElement).checked;
      });
      root.querySelector('#rm-use-adv')?.addEventListener('change', (e) => {
        useAdvanced = (e.target as HTMLInputElement).checked;
        renderModal();
      });
      root.querySelectorAll<HTMLInputElement>('[data-rm-adv]').forEach((inp) => {
        inp.oninput = () => {
          const key = inp.dataset.rmAdv as keyof RmgAdvancedValues;
          const val = Number(inp.value);
          advanced[key] = val;
          if (!useAdvanced) {
            useAdvanced = true;
            const cb = root.querySelector<HTMLInputElement>('#rm-use-adv');
            if (cb) cb.checked = true;
          }
          const readout = root.querySelector<HTMLElement>(`[data-rm-adv-val="${key}"]`);
          if (readout) readout.textContent = `${val}%`;
        };
      });
      root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-restore]').forEach((b) => {
        b.onclick = () => {
          const h = state.rmgHistory[Number(b.dataset.rmHistRestore)];
          if (!h) return;
          seed = h.seed;
          players = h.players;
          size = h.size;
          mapType = h.mapType;
          theater = h.theater;
          time = h.time;
          resources = h.resources;
          fairStarts = h.fairStarts;
          useAdvanced = h.useAdvanced;
          advanced = { ...h.advanced };
          shareCode = h.code;
          modeTab = 'basic';
          renderModal();
        };
      });
      root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-copy]').forEach((b) => {
        b.onclick = async () => {
          const code = b.dataset.rmHistCopy || '';
          const ok = await copyTextToClipboard(code);
          showToast(
            ok
              ? L(`Copied ${code} ✓`, `已复制 ${code} ✓`, `${code} kopiert ✓`, `คัดลอก ${code} แล้ว ✓`, `Đã sao chép ${code} ✓`)
              : L('Copy failed', '复制失败', 'Kopieren fehlgeschlagen', 'คัดลอกไม่สำเร็จ', 'Sao chép thất bại'),
            ok ? 'success' : 'warning'
          );
        };
      });
      root.querySelectorAll<HTMLButtonElement>('[data-rm-hist-use]').forEach((b) => {
        b.onclick = () => {
          const h = state.rmgHistory[Number(b.dataset.rmHistUse)];
          if (!h || !h.mapPath) return;
          closeModal();
          void applyGeneratedPath(h.mapPath, h.code, '');
        };
      });
      root.querySelector('#rm-code')?.addEventListener('input', (e) => {
        shareCode = (e.target as HTMLInputElement).value;
      });
      root.querySelector('#rm-bookmark')?.addEventListener('change', (e) => {
        bookmarkOnGenerate = (e.target as HTMLInputElement).checked;
      });
      root.querySelector('#rm-run')?.addEventListener('click', async () => {
        if (!isTauriRuntime() || !state.engine.veraBin || !state.engine.ra2Dir) {
          closeModal();
          showToast(
            L(
              'Configure vera20k & ra2_dir in Settings first',
              '请先在设置中配置 vera20k 与原版游戏目录',
              'Bitte zuerst vera20k & ra2_dir in den Einstellungen konfigurieren'
            ,
              'กรุณาตั้งค่า vera20k และโฟลเดอร์เกมในตั้งค่าก่อน',
              'Hãy cấu hình vera20k & thư mục game trong Cài đặt trước'
            ),
            'warning'
          );
          openAccountModal();
          return;
        }
        generating = true;
        renderModal();
        try {
          const payloadOpts =
            modeTab === 'code'
              ? null
              : buildRmgOptionsPayload({
                  seed,
                  players,
                  size,
                  mapType,
                  theater,
                  time,
                  resources,
                  fairStarts,
                  useAdvanced,
                  advanced,
                });
          const res = await runVeraGenerateMap({
            veraBin: state.engine.veraBin,
            ra2Dir: state.engine.ra2Dir,
            modFolder: state.user.activeMod,
            shareCode: modeTab === 'code' ? shareCode.trim() : null,
            options: payloadOpts,
          });
          const sizeObj = RMG_SIZES.find((s) => s.value === size) || RMG_SIZES[2];
          const label = `${res.players}P · ${L(sizeObj.labelEn, sizeObj.labelZh.split(' ')[0], sizeObj.labelDe, sizeObj.labelTh, sizeObj.labelVi)} · #${res.seed}`;
          if (res.code) {
            recordRmgHistory({
              code: res.code,
              label,
              seed: res.seed,
              players: res.players,
              size,
              mapType,
              theater,
              time,
              resources,
              fairStarts,
              useAdvanced,
              advanced: { ...advanced },
              mapPath: res.outputPath,
              createdEpochMs: Date.now(),
            });
          }
          if (bookmarkOnGenerate && res.code) {
            bookmarkRandomSeed({
              code: res.code,
              label,
              players: res.players,
              seed: res.seed,
              mapPath: res.outputPath,
              createdEpochMs: Date.now(),
            });
          }
          closeModal();
          await applyGeneratedPath(res.outputPath, res.code, res.sha256);
        } catch (err) {
          generating = false;
          renderModal();
          showToast(String(err), 'warning');
        }
      });
    };
    renderModal();
  }


  function openMapLightbox(mapId: string, interactive = false): void {
    const m = MAPS[mapId] || MAPS.heck;
    const mt = mapText(m.id);
    const prev = interactive ? getActiveRoomMapPreview(m) : getFeaturedMapPreview(m, true);
    const localEntry: LocalMapEntry | null =
      interactive && 'localEntry' in prev ? (prev.localEntry as LocalMapEntry | null) : null;
    const displayTitle = localEntry ? localEntry.name : mt.name;
    const displayCap = localEntry ? localEntry.maxPlayers : m.capacity;
    const displayTheater = localEntry ? localEntry.theater : m.theater;
    const seatStarts: Record<number, RoomSeat[]> = {};
    if (interactive) {
      state.activeRoom.seats.forEach((s) => {
        if (s.start > 0) {
          if (!seatStarts[s.start]) seatStarts[s.start] = [];
          seatStarts[s.start].push(s);
        }
      });
    }
    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
        <div class="relative bg-[#030812] flex items-center justify-center max-h-[88vh]">
          <div class="relative inline-flex max-w-full items-center justify-center">
            <img src="${prev.src}" alt="${esc(displayTitle)}" class="block max-w-full max-h-[82vh] w-auto h-auto ${prev.isLoading ? 'opacity-65' : ''}" />
            ${prev.spawns
              .map((sp) => {
                const occs = seatStarts[sp.n] || [];
                const primary = occs[0];
                const pinLabel = occs.length >= 2 ? `${sp.n}+` : String(sp.n);
                return renderRa2SpawnPinHtml({
                  n: sp.n,
                  label: pinLabel,
                  x: sp.x,
                  y: sp.y,
                  attr: interactive ? `data-lb-spawn="${sp.n}"` : '',
                  title: occs.length ? `#${pinLabel} · ${occs.map((o) => o.name).join(' + ')}` : `#${sp.n}`,
                  occ: primary
                    ? {
                        hex: getColorByIndex(primary.colorIdx).hex,
                        isSelf: occs.some((o) => o.isMe),
                        name: primary.name,
                      }
                    : null,
                  size: 'lg',
                });
              })
              .join('')}
          </div>
          <div class="absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#040a16]/95 via-[#040a16]/50 to-transparent pointer-events-none"></div>
          <button id="modal-close-x" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
          <div class="absolute bottom-4 left-5 right-5 flex items-end justify-between gap-3">
            <div>
              <div class="text-xl font-bold text-white flex items-center gap-2">
                <span>${esc(displayTitle)}</span>
                ${
                  prev.isLoading
                    ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/90 border border-[#5cb0ff]/50 text-[#9ad0ff]">${esc(tr().engineUi.renderingHdPreview)}</span>`
                    : ''
                }
              </div>
              <div class="text-xs text-[#9ec4ea]">${displayCap}P · ${esc(tr().theaters[displayTheater] || displayTheater)}${localEntry ? ` · ${formatBytes(localEntry.sizeBytes)}` : ` · ${esc(mt.author)} · ${esc(m.size)}`}</div>
            </div>
          </div>
        </div>
      </div>
    `);
    if (prev.localPath && !prev.isLiveHd) {
      const watchPath = prev.localPath;
      const unsub = subscribeHdPreview((donePath) => {
        if (donePath === watchPath) openMapLightbox(mapId, interactive);
      });
      setActiveModalCleanup(unsub);
    }
    root.querySelector('#modal-close-x')?.addEventListener('click', closeModal);
    if (interactive) {
      root.querySelectorAll<HTMLButtonElement>('[data-lb-spawn]').forEach((b) => {
        b.onclick = () => {
          pickMyStart(Number(b.dataset.lbSpawn));
          openMapLightbox(mapId, true);
        };
      });
    }
  }

  function openLocalMapLightbox(
    entry: LocalMapEntry | null,
    mapPath: string,
    preview: HdMapPreview | null
  ): void {
    const title = entry?.name || mapPath.split(/[/\\]/).pop() || 'Map';
    const fullPreview = preview || state.hdPreviews[mapPath] || null;
    const cardPreview = state.mapCardPreviews[mapPath] || null;
    const imgSrc = fullPreview?.dataUrl || cardPreview?.dataUrl || (isTauriRuntime() ? null : theaterFallbackArt(entry?.theater));
    const markers = fullPreview?.markers?.length ? fullPreview.markers : cardPreview?.markers || [];
    const isFullHd = Boolean(fullPreview);

    if (!isFullHd && isTauriRuntime() && state.engine.veraBin && state.engine.ra2Dir && !state.hdPreviewFailed.has(mapPath)) {
      ensureHdPreview(mapPath, true, false);
    }
    const isLoading = !isFullHd && state.hdPreviewLoading.has(mapPath);
    const canRoom = canEditActiveRoomMap();

    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
        <div class="relative bg-[#02050a] flex items-center justify-center max-h-[88vh] min-h-[320px]">
          <div class="relative inline-flex max-w-full items-center justify-center">
            ${
              imgSrc
                ? `<img src="${imgSrc}" alt="${esc(title)}" class="block max-w-full max-h-[82vh] w-auto h-auto map-fade" />`
                : `<div class="w-[640px] max-w-full h-[54vh] bg-[#02050a]"></div>`
            }
            ${markers
              .map((sp) =>
                renderRa2SpawnPinHtml({
                  n: sp.n,
                  x: sp.x,
                  y: sp.y,
                  size: 'lg',
                })
              )
              .join('')}
          </div>
          <div class="absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#040a16]/95 via-[#040a16]/50 to-transparent pointer-events-none"></div>
          <button id="local-lb-close" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
          <div class="absolute bottom-4 left-5 right-5 flex flex-wrap items-end justify-between gap-3">
            <div>
              <div class="text-xl font-bold text-white flex items-center gap-2">
                <span>${esc(title)}</span>
                ${
                  isLoading
                    ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#061224]/90 border border-[#5cb0ff]/45 text-[#9dd4ff] inline-flex items-center gap-1.5"><span class="w-1.5 h-1.5 rounded-full bg-[#62c0ff] animate-pulse"></span>${esc(L('Loading full HD…', '正在加载高清大图…', 'Lade volle HD-Vorschau…', 'กำลังโหลดภาพ HD เต็ม…', 'Đang tải ảnh HD đầy đủ…'))}</span>`
                    : ''
                }
              </div>
              <div class="text-xs text-[#9ec4ea]">${entry ? `${entry.maxPlayers}P · ${esc(tr().theaters[entry.theater] || entry.theater)} · ${formatBytes(entry.sizeBytes)} · ${esc(entry.filename)}` : esc(mapPath)}</div>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              ${canRoom ? `<button id="local-lb-room" type="button" class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Use in Room', '用于当前房间', 'Im Raum verwenden', 'ใช้ในห้องนี้', 'Dùng cho phòng'))}</button>` : ''}
              <button id="local-lb-host" type="button" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(L('Host Room', '创建房间', 'Raum hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
              <button id="local-lb-play" type="button" class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.playInSkirmish)}</button>
            </div>
          </div>
        </div>
      </div>
    `);
    if (!isFullHd && isTauriRuntime() && !state.hdPreviewFailed.has(mapPath)) {
      const unsub = subscribeHdPreview((donePath) => {
        if (donePath === mapPath && state.hdPreviews[mapPath]) {
          openLocalMapLightbox(entry, mapPath, state.hdPreviews[mapPath]);
        }
      });
      setActiveModalCleanup(unsub);
    }
    root.querySelector('#local-lb-close')?.addEventListener('click', closeModal);
    root.querySelector('#local-lb-room')?.addEventListener('click', () => {
      closeModal();
      applyOnlineMapToActiveRoom(mapPath, title, { publishHostOptions, openActiveRoom });
    });
    root.querySelector('#local-lb-host')?.addEventListener('click', () => {
      closeModal();
      hostRoomWithMap({
        path: mapPath,
        name: title,
        maxPlayers: entry?.maxPlayers,
        theater: entry?.theater,
      });
    });
    root.querySelector('#local-lb-play')?.addEventListener('click', () => {
      closeModal();
      setSkirmishMapPath(mapPath);
      setTopSection('skirmish', 'skirmish');
    });
  }

  function openOnlineMapLightbox(initialEntry: OnlineCatalogMap): void {
    const session = createModalSession();
    const sha = initialEntry.sha256;
    const renderLb = () => {
      const entry = state.online.catalog?.maps.find((m) => m.sha256 === sha) || initialEntry;
      const busy = state.online.downloadingSha.has(sha);
      const { localPath } = resolveOnlineMapLocalTarget(entry);
      const isInstalled = entry.installed || Boolean(localPath);
      // Lightbox always requests full resolution: local full HD -> 1200x574 web PNG -> local card fallback
      const vis = getOnlineMapVisual(entry, localPath, true);
      const canRoom = canEditActiveRoomMap();
      // Only overlay local spawn markers when showing a local HD render (web PNG framing can differ)
      const markers =
        !vis.isWeb && localPath && state.hdPreviews[localPath]?.markers?.length
          ? state.hdPreviews[localPath].markers
          : [];

      const root = session.open(
        `
        <div class="glass-modal rounded-[4px] w-[min(94vw,1260px)] max-h-[90vh] overflow-hidden">
          <div class="relative bg-[#02050a] flex items-center justify-center max-h-[88vh] min-h-[340px]">
            <div class="relative inline-flex max-w-full items-center justify-center">
              ${
                vis.src
                  ? `<img id="online-lb-img" src="${esc(vis.src)}" alt="${esc(entry.name)}" referrerpolicy="no-referrer" class="block max-w-full max-h-[82vh] w-auto h-auto map-fade" />`
                  : `<div class="w-[640px] max-w-full h-[54vh] bg-[#040c18] flex items-center justify-center text-xs font-mono text-[#6e94bc]">${esc(L('Map preview unavailable', '暂无地图预览', 'Kartenvorschau nicht verfügbar', 'ไม่มีภาพตัวอย่างแผนที่', 'Không có ảnh xem trước bản đồ'))}</div>`
              }
              ${markers
                .map((sp) =>
                  renderRa2SpawnPinHtml({
                    n: sp.n,
                    x: sp.x,
                    y: sp.y,
                    size: 'lg',
                  })
                )
                .join('')}
            </div>
            <div class="absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#040a16]/96 via-[#040a16]/60 to-transparent pointer-events-none"></div>
            <button id="online-lb-close" type="button" class="absolute top-3.5 right-3.5 btn-steel w-8 h-8 rounded-[2px] cursor-pointer">✕</button>
            <div class="absolute bottom-4 left-5 right-5 flex flex-wrap items-end justify-between gap-3">
              <div class="min-w-0 max-w-[68%]">
                <div class="text-lg sm:text-xl font-bold text-white flex flex-wrap items-center gap-2">
                  <span class="break-words">${esc(entry.name)}</span>
                  ${
                    isInstalled
                      ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-semibold bg-[#062418]/90 border border-[#36e388]/55 text-[#5ef0a2]">✓ ${esc(L('Installed', '已安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}</span>`
                      : ''
                  }
                </div>
                <div class="text-xs text-[#9ec4ea] mt-1 flex flex-wrap items-center gap-1.5">
                  <span class="font-mono text-[#7cc8ff]">${entry.players}P</span>
                  <span>·</span>
                  <span>${formatBytes(entry.byteLength)}</span>
                  <span>·</span>
                  <span class="font-mono text-[#7ca2cc]">${esc(entry.fileName)}</span>
                  ${formatOnlineMapCardTags(entry, state.lang)
                    .map((tag) => `<span class="px-1.5 py-0.5 rounded-[2px] bg-[#0d223c]/90 border border-[#52a0f2]/25 text-[#88c8ff] text-[10px]">${esc(tag)}</span>`)
                    .join('')}
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-2 shrink-0">
                ${
                  isInstalled && localPath
                    ? `${canRoom ? `<button id="online-lb-room" type="button" class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(L('Use in Room', '用于当前房间', 'Im Raum verwenden', 'ใช้ในห้องนี้', 'Dùng cho phòng'))}</button>` : ''}
                       <button id="online-lb-host" type="button" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(L('Host Room', '创建房间', 'Raum hosten', 'สร้างห้อง', 'Tạo phòng'))}</button>
                       <button id="online-lb-play" type="button" class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.playInSkirmish)}</button>`
                    : `<button id="online-lb-dl" type="button" ${busy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : tr().library.download)}</button>
                       <button id="online-lb-dl-host" type="button" ${busy ? 'disabled' : ''} class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : L('Download & Host', '下载并建房', 'Laden & Hosten', 'ดาวน์โหลดและสร้างห้อง', 'Tải & Tạo phòng'))}</button>
                       <button id="online-lb-dl-play" type="button" ${busy ? 'disabled' : ''} class="btn-cobalt h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer ${busy ? 'opacity-60 cursor-wait' : ''}">${esc(busy ? tr().onlineUi.downloadingTag : L('Download & Play', '下载并游玩', 'Herunterladen & Spielen', 'ดาวน์โหลดและเล่น', 'Tải & Chơi ngay'))}</button>`
                }
              </div>
            </div>
          </div>
        </div>
        `,
        () => {
          if (session.isActive()) renderLb();
        }
      );
      onlineMapRuntime.activeOnlineLightboxSha = sha;
      setActiveModalCleanup(() => {
        if (onlineMapRuntime.activeOnlineLightboxSha === sha) onlineMapRuntime.activeOnlineLightboxSha = null;
      });

      const imgEl = root.querySelector<HTMLImageElement>('#online-lb-img');
      if (imgEl && vis.isWeb) {
        imgEl.addEventListener(
          'error',
          () => {
            state.onlinePreviewFailed.add(sha);
            if (vis.fallbackSrc && imgEl.src !== vis.fallbackSrc) {
              imgEl.addEventListener(
                'error',
                () => {
                  if (session.isActive()) renderLb();
                },
                { once: true }
              );
              imgEl.src = vis.fallbackSrc;
              return;
            }
            if (session.isActive()) renderLb();
          },
          { once: true }
        );
      }

      root.querySelector('#online-lb-close')?.addEventListener('click', closeModal);
      root.querySelector('#online-lb-play')?.addEventListener('click', () => {
        if (!localPath) return;
        closeModal();
        setSkirmishMapPath(localPath);
        setTopSection('skirmish', 'skirmish');
      });
      root.querySelector('#online-lb-room')?.addEventListener('click', () => {
        if (!localPath) return;
        closeModal();
        applyOnlineMapToActiveRoom(localPath, entry.name, { publishHostOptions, openActiveRoom });
      });
      root.querySelector('#online-lb-host')?.addEventListener('click', () => {
        if (!localPath) return;
        closeModal();
        hostRoomWithMap({
          path: localPath,
          name: entry.name,
          maxPlayers: entry.players,
          onlineSha: entry.sha256,
        });
      });
      root.querySelector('#online-lb-dl')?.addEventListener('click', () => {
        void downloadOnlineCatalogMapEntry(entry, deps, { initiatorSession: session });
      });
      root.querySelector('#online-lb-dl-host')?.addEventListener('click', () => {
        void downloadOnlineCatalogMapEntry(entry, deps, {
          hostAfterDownload: true,
          initiatorSession: session,
        });
      });
      root.querySelector('#online-lb-dl-play')?.addEventListener('click', () => {
        void downloadOnlineCatalogMapEntry(entry, deps, {
          playAfterDownload: true,
          initiatorSession: session,
        });
      });
    };
    renderLb();
  }

  function openCreateRoomModal(opts?: { preselectedMap?: HostMapDraft | null }): void {
    if (isLiveOnline() && state.online.botTakeoverPending) return;
    if (isLiveOnline() && !state.online.connected) {
      if (opts?.preselectedMap) {
        hostRoomWithMap(opts.preselectedMap);
        return;
      }
      openOnlineAuthModal('signin');
      return;
    }
    let selectedMap: HostMapDraft | null = opts?.preselectedMap ? { ...opts.preselectedMap } : null;
    const m = tr().modals;
    const rTr = tr().room;
    const nick = state.online.nickname || state.user.name;
    const availableModes = getAvailableOnlineModes(state.engine.liveProbeJson);
    const preselectedThumb = selectedMap
      ? state.hdPreviews[selectedMap.path]?.dataUrl ||
        state.mapCardPreviews[selectedMap.path]?.dataUrl ||
        (isTauriRuntime() ? null : theaterFallbackArt(selectedMap.theater))
      : null;
    const selectedMapBannerHtml = selectedMap
      ? `<div id="cr-map-banner" class="recessed-panel rounded-[3px] p-2.5 flex items-center justify-between gap-2.5 border border-[#52a0f2]/40 bg-[#071932]/75">
           <div class="flex items-center gap-2.5 min-w-0">
             ${
               preselectedThumb
                 ? `<img src="${preselectedThumb}" alt="${esc(selectedMap.name)}" class="w-14 h-9 rounded-[2px] object-cover border border-[#64b6ff]/45 shrink-0" />`
                 : `<div class="w-14 h-9 rounded-[2px] bg-[#040d1e] border border-[#52a0f2]/30 flex items-center justify-center font-mono text-[10px] text-[#7cc4ff] shrink-0">${selectedMap.maxPlayers ? `${selectedMap.maxPlayers}P` : 'MAP'}</div>`
             }
             <div class="min-w-0">
               <div class="text-[10px] font-mono uppercase tracking-wider text-[#78c4ff]">${esc(L('Preselected Map', '已选房间地图', 'Vorausgewählte Karte', 'แผนที่ที่เลือกไว้', 'Bản đồ đã chọn sẵn'))}</div>
               <div class="font-bold text-xs text-white truncate" title="${esc(selectedMap.name)}">${esc(selectedMap.name)}</div>
               ${selectedMap.maxPlayers ? `<div class="text-[11px] font-mono text-[#8eb6e0]">${selectedMap.maxPlayers}P${selectedMap.theater ? ` · ${esc(tr().theaters[selectedMap.theater] || selectedMap.theater)}` : ''}</div>` : ''}
             </div>
           </div>
           <button type="button" id="cr-clear-map" class="text-[#7ea4cc] hover:text-white px-1.5 py-1 rounded-[2px] cursor-pointer shrink-0" title="${esc(L('Clear preselected map', '清除已选地图', 'Vorausgewählte Karte entfernen', 'ล้างแผนที่ที่เลือกไว้', 'Bỏ chọn bản đồ'))}">✕</button>
         </div>`
      : '';
    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,500px)] max-h-[88vh] flex flex-col overflow-hidden">
        <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
          <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(m.createTitle)}</h2>
          <button id="cr-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <form id="cr-form" class="p-5 space-y-3.5 text-xs overflow-y-auto min-h-0">
          <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.lobbyName)}</span><input id="cr-name" required value="${esc(nick)}'s_game" class="sc-input w-full h-9 px-3 rounded-[2px] text-sm" /></label>
          ${selectedMapBannerHtml}
          <div class="grid grid-cols-2 gap-3">
            <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.mode)}</span><select id="cr-mode" class="sc-input w-full h-8 px-2.5 rounded-[2px]">${availableModes.map((sm) => `<option value="${sm.id}" ${sm.id === 1 ? 'selected' : ''}>${esc(tr().gameModes[sm.id] || sm.label)}</option>`).join('')}</select></label>
            <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.maxPlayers)}</span><select id="cr-max" class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono">${Array.from({ length: 29 }, (_, i) => i + 2).map((n) => `<option value="${n}" ${n === 30 ? 'selected' : ''}>${n}</option>`).join('')}</select></label>
          </div>
          <div class="grid grid-cols-2 gap-3">
            <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.watching)}</span><select id="cr-watch" class="sc-input w-full h-8 px-2.5 rounded-[2px]"><option value="live" selected>${esc(rTr.watchLive)}</option><option value="delayed">${esc(rTr.watchDelayed)}</option><option value="off">${esc(rTr.watchOff)}</option></select></label>
            <label class="block space-y-1"><span class="text-[#94bce6]">${esc(m.passwordOpt)}</span><input id="cr-pass" type="password" placeholder="${esc(m.publicPlaceholder)}" class="sc-input w-full h-8 px-2.5 rounded-[2px]" /></label>
          </div>
          <div class="space-y-2">
            <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer">
              <input id="cr-allow-spec" type="checkbox" checked class="accent-[#3698ff]" />
              <span>${esc(rTr.allowSpectators)}</span>
            </label>
            <label class="flex items-center gap-2 text-[#d4ebff] cursor-pointer">
              <input id="cr-ranked" type="checkbox" checked class="accent-[#3698ff]" />
              <span>${esc(m.rankedCheck)}</span>
            </label>
          </div>
          <div class="flex justify-end gap-2.5 pt-3 border-t border-[#52a0f2]/25">
            <button type="button" id="cr-cancel" class="btn-steel h-9 px-4 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(m.cancel)}</button>
            <button type="submit" class="btn-amber h-9 px-6 rounded-[2px] font-bold uppercase cursor-pointer">${esc(m.createBtn)}</button>
          </div>
        </form>
      </div>
    `);
    const crMaxSel = root.querySelector('#cr-max') as HTMLSelectElement | null;
    if (crMaxSel) crMaxSel.value = '30';
    root.querySelector('#cr-clear-map')?.addEventListener('click', () => {
      selectedMap = null;
      root.querySelector('#cr-map-banner')?.remove();
    });
    root.querySelector('#cr-close')?.addEventListener('click', closeModal);
    root.querySelector('#cr-cancel')?.addEventListener('click', closeModal);
    root.querySelector('#cr-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const name = (document.getElementById('cr-name') as HTMLInputElement).value.trim();
      const modeId = Number((document.getElementById('cr-mode') as HTMLSelectElement).value) || 1;
      const pickedMode = getStockRoomModeById(modeId);
      const rawMax = Number((document.getElementById('cr-max') as HTMLSelectElement).value) || 30;
      const maxUsers = pickedMode.setup_player_limit ? Math.min(rawMax, pickedMode.setup_player_limit) : rawMax;
      const watching = (document.getElementById('cr-watch') as HTMLSelectElement).value;
      const password = (document.getElementById('cr-pass') as HTMLInputElement).value;
      const allowSpectators =
        pickedMode.observers_allowed &&
        Boolean((document.getElementById('cr-allow-spec') as HTMLInputElement | null)?.checked ?? true);
      const ranked = (document.getElementById('cr-ranked') as HTMLInputElement).checked;
      const boundMap = selectedMap;

      if (isLiveOnline()) {
        const prevChannelId = state.online.room.channelId;
        const prevOnlineRoom = {
          localMapPath: state.online.room.localMapPath,
          officialMapFileName: state.online.room.officialMapFileName,
          localMapProbe: state.online.room.localMapProbe,
          localMapProbeModeId: state.online.room.localMapProbeModeId,
          randomMapMeta: state.online.room.randomMapMeta,
          stagingDigest: state.online.room.stagingDigest,
          seed: state.online.room.seed,
          isQuickMatch: state.online.room.isQuickMatch,
          tournament: state.online.room.tournament,
        };
        const prevActiveRoom = {
          gameModeId: state.activeRoom.gameModeId,
          modeId: state.activeRoom.modeId,
          mode: state.activeRoom.mode,
          teamsCount: state.activeRoom.teamsCount,
          watching: state.activeRoom.watching,
          allowSpectators: state.activeRoom.allowSpectators,
          ranked: state.activeRoom.ranked,
          queue: [...state.activeRoom.queue],
          spectatorQueue: [...state.activeRoom.spectatorQueue],
          mapId: state.activeRoom.mapId,
        };
        state.activeRoom.gameModeId = pickedMode.id;
        state.activeRoom.modeId = pickedMode.id;
        state.activeRoom.mode = pickedMode.name;
        state.activeRoom.teamsCount = pickedMode.class === 'FreeForAll' || pickedMode.class === 'Cooperative' ? 0 : 2;
        state.activeRoom.watching = watching;
        state.activeRoom.allowSpectators = allowSpectators;
        state.activeRoom.ranked = ranked;
        state.activeRoom.queue = [];
        state.activeRoom.spectatorQueue = [];
        state.online.room.isQuickMatch = false;
        state.online.room.tournament = 0;
        state.online.room.localMapProbe = null;
        state.online.room.localMapProbeModeId = null;
        state.online.room.seed = Math.floor(Math.random() * 0x7fffffff);
        if (boundMap) {
          state.online.room.localMapPath = boundMap.path;
          state.online.room.officialMapFileName = null;
          state.online.room.randomMapMeta = null;
          state.online.room.stagingDigest = '';
          state.activeRoom.mapId = guessFeaturedMapId(boundMap.name);
          ensureHdPreview(boundMap.path, true);
        }
        closeModal();
        try {
          const ev = await createLobbyRoom(name, maxUsers, password, ranked, 0);
          leaveQuickMatchQueueIfActive(false);
          applyLobbyEvents(ev);
        } catch (err) {
          if (state.online.room.channelId === prevChannelId) {
            state.online.room.isQuickMatch = prevOnlineRoom.isQuickMatch;
            state.online.room.tournament = prevOnlineRoom.tournament;
            state.online.room.localMapPath = prevOnlineRoom.localMapPath;
            state.online.room.officialMapFileName = prevOnlineRoom.officialMapFileName;
            state.online.room.localMapProbe = prevOnlineRoom.localMapProbe;
            state.online.room.localMapProbeModeId = prevOnlineRoom.localMapProbeModeId;
            state.online.room.randomMapMeta = prevOnlineRoom.randomMapMeta;
            state.online.room.stagingDigest = prevOnlineRoom.stagingDigest;
            state.online.room.seed = prevOnlineRoom.seed;
            state.activeRoom.gameModeId = prevActiveRoom.gameModeId;
            state.activeRoom.modeId = prevActiveRoom.modeId;
            state.activeRoom.mode = prevActiveRoom.mode;
            state.activeRoom.teamsCount = prevActiveRoom.teamsCount;
            state.activeRoom.watching = prevActiveRoom.watching;
            state.activeRoom.allowSpectators = prevActiveRoom.allowSpectators;
            state.activeRoom.ranked = prevActiveRoom.ranked;
            state.activeRoom.queue = prevActiveRoom.queue;
            state.activeRoom.spectatorQueue = prevActiveRoom.spectatorQueue;
            state.activeRoom.mapId = prevActiveRoom.mapId;
          }
          showToast(String(err), 'warning');
        }
        return;
      }

      const id = 'room-' + Date.now();
      const room: RoomSummary = {
        id,
        status: 'open',
        mapId: boundMap ? guessFeaturedMapId(boundMap.name) : maxUsers > 8 ? 'arctic30' : 'heck',
        name,
        nameZh: name,
        nameDe: name,
        host: state.user.name,
        format: pickedMode.class === 'FreeForAll' ? 'FFA' : `${Math.floor(maxUsers / 2)}v${Math.floor(maxUsers / 2)}`,
        mode: pickedMode.name,
        users: 1,
        maxUsers,
        ping: 19,
        region: 'EU',
        locked: Boolean(password),
        ranked,
        watching,
        mod: null,
        odds: 'Teams forming · Ranked',
        oddsZh: '队伍组建中 · 排位赛',
        oddsDe: 'Teams bilden sich · Rangliste',
        rules: ['Official YR 1.001 Pin'],
        rulesZh: ['官方 YR 1.001 规则验证'],
        rulesDe: ['Offizieller YR 1.001 Pin'],
        previewTeams: [
          { title: 'Team 1', titleZh: '队伍 1', titleDe: 'Team 1', slots: [{ name: state.user.name, os: state.user.os, color: '#3B82F6' }, null] },
          { title: 'Team 2', titleZh: '队伍 2', titleDe: 'Team 2', slots: [null, null] },
          { title: 'Spectators', titleZh: '观战席', titleDe: 'Zuschauer', slots: [null] },
        ],
      };
      state.rooms.unshift(room);
      state.selectedRoomId = id;
      closeModal();
      enterRoom(room, false);
      if (boundMap) {
        state.online.room.localMapPath = boundMap.path;
        state.online.room.officialMapFileName = null;
        state.online.room.localMapProbe = null;
        state.online.room.localMapProbeModeId = null;
        state.online.room.randomMapMeta = null;
        state.online.room.stagingDigest = '';
        ensureHdPreview(boundMap.path, true);
      }
      state.activeRoom.allowSpectators = allowSpectators;
      renderAll();
    });
  }

  function renderPickerHdPreviewHtml(entry: LocalMapEntry | null): string {
    const eu = tr().engineUi;
    if (!entry) {
      return `<div class="h-full flex items-center justify-center text-xs text-[#7da2cc] text-center p-4">${esc(eu.noLocalMapsFound)}</div>`;
    }
    const hd = state.hdPreviews[entry.path];
    const isLoading = state.hdPreviewLoading.has(entry.path);
    const cardThumb = state.mapCardPreviews[entry.path];
    const fallbackArt = cardThumb?.dataUrl || (isTauriRuntime() ? null : theaterFallbackArt(entry.theater));
    const animatePickerFade = Boolean(hd && hd.dataUrl !== previewRuntime.lastPickerMapImgSrc);
    if (hd) previewRuntime.lastPickerMapImgSrc = hd.dataUrl;
    else previewRuntime.lastPickerMapImgSrc = '';
    return `
      <div class="space-y-2.5 flex flex-col h-full">
        <div class="map-art-frame relative aspect-[16/10] w-full flex items-center justify-center [container-type:size]">
          ${
            hd
              ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                  <img src="${hd.dataUrl}" alt="${esc(entry.name)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animatePickerFade ? 'map-fade' : ''}" />
                  ${hd.markers
                    .map((sp) =>
                      renderRa2SpawnPinHtml({
                        n: sp.n,
                        x: sp.x,
                        y: sp.y,
                        size: 'sm',
                      })
                    )
                    .join('')}
                </div>`
              : fallbackArt
                ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                    <img src="${fallbackArt}" alt="${esc(entry.name)}" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${isLoading ? 'opacity-65' : 'opacity-90'}" />
                  </div>`
                : `<div class="w-full h-full rounded-[4px] bg-[#02050a] border border-[#52a0f2]/20 shadow-[0_8px_22px_rgba(0,0,0,0.48)]"></div>`
          }
          ${
            isLoading
              ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(eu.renderingHdPreview)}</span></div>`
              : ''
          }
        </div>
        <div class="space-y-1 text-xs">
          <div class="font-bold text-sm text-white truncate" title="${esc(entry.name)}">${esc(entry.name)}</div>
          <div class="text-[#8cb4de] font-mono">${entry.maxPlayers}P · ${esc(tr().theaters[entry.theater] || entry.theater)} · ${formatBytes(entry.sizeBytes)}</div>
          <div class="text-[11px] font-mono text-[#6a90b8] truncate">${esc(entry.filename)}</div>
        </div>
        <button type="button" id="picker-confirm-btn" class="mt-auto btn-amber h-9 w-full rounded-[3px] text-xs font-bold uppercase cursor-pointer">${esc(L('Select This Map', '使用此地图', 'Diese Karte wählen', 'เลือกแผนที่นี้', 'Chọn bản đồ này'))}</button>
      </div>
    `;
  }

  function renderRecentMapsStripHtml(
    recentEntries: readonly LocalMapEntry[],
    selectedPath: string,
    dataAttr: 'data-skmp-recent-map' | 'data-mp-recent-map'
  ): string {
    if (recentEntries.length === 0) return '';
    const heading = L('Recently Played', '最近游玩', 'Zuletzt gespielt', 'เล่นล่าสุด', 'Chơi gần đây');
    return `
      <div class="flex items-center gap-1.5 mb-1.5 text-[10px] font-bold uppercase tracking-wider text-[#7ec4ff]">
        <svg class="w-3 h-3 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15 14"></polyline></svg>
        <span>${esc(heading)}</span>
      </div>
      <div class="flex items-center gap-1.5 overflow-x-auto pb-0.5">
        ${recentEntries
          .map((mp) => {
            const active = mp.path === selectedPath;
            const thumb =
              state.hdPreviews[mp.path]?.dataUrl ||
              state.mapCardPreviews[mp.path]?.dataUrl ||
              (isTauriRuntime() ? null : theaterFallbackArt(mp.theater));
            return `
              <button type="button" ${dataAttr}="${esc(mp.path)}" data-recent-name="${esc(mp.name)}" class="shrink-0 max-w-[190px] inline-flex items-center gap-2 pl-1.5 pr-2.5 py-1 rounded-[3px] border text-left cursor-pointer transition-colors ${
                active
                  ? 'bg-[#154586]/90 border-[#72c6ff]/80 text-white shadow-[0_0_10px_rgba(68,162,255,0.28)]'
                  : 'bg-[#08172e]/85 border-[#52a0f2]/28 text-[#cde4ff] hover:text-white hover:bg-[#102c54]/90 hover:border-[#72c6ff]/55'
              }" title="${esc(mp.name)} (${mp.maxPlayers}P)">
                ${
                  thumb
                    ? `<img src="${thumb}" alt="" class="w-7 h-5 rounded-[2px] object-cover border border-[#5cb0ff]/35 shrink-0" />`
                    : `<span class="w-7 h-5 rounded-[2px] bg-[#040d1d] border border-[#52a0f2]/30 flex items-center justify-center font-mono text-[9px] text-[#7cc4ff] shrink-0">${mp.maxPlayers}P</span>`
                }
                <span class="text-[11px] font-semibold truncate">${esc(mp.name)}</span>
                <span class="font-mono text-[10px] text-[#7ec4ff] shrink-0">${mp.maxPlayers}P</span>
              </button>
            `;
          })
          .join('')}
      </div>
    `;
  }

  function openSkirmishMapPickerModal(): void {
    const m = tr().modals;
    const eu = tr().engineUi;
    const sk = state.skirmish;
    const sortOptions = getMapSortOptions(state.lang);
    let playerFilter: 'all' | '2' | '4' | '6' | '8' | '9+' = 'all';
    let previewPath = sk.mapPath || state.localMaps[0]?.path || '';
    let hoverTimer: number | null = null;

    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,1120px)] h-[min(86vh,780px)] flex flex-col overflow-hidden">
        <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
          <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(eu.selectMapHeading)} (${state.localMaps.length})</h2>
          <button id="skmp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <div class="shrink-0 px-4 py-3 border-b border-[#52a0f2]/20 bg-[#061224]/65 flex flex-wrap items-center gap-2 text-xs">
          <input id="sk-map-search" value="${esc(sk.mapSearch)}" placeholder="${esc(eu.filterLocalMaps)}" class="sc-input flex-1 min-w-[180px] h-8 px-2.5 rounded-[2px] text-xs" />
          <select id="skmp-sort" class="sc-input h-8 px-2 rounded-[2px] text-xs shrink-0" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
            ${sortOptions.map((opt) => `<option value="${opt.id}" ${sk.mapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
          </select>
          <button id="sk-fav-only" type="button" class="h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer shrink-0 ${sk.onlyFavorites ? 'btn-cobalt text-[#fbbf24]' : 'btn-steel text-[#98bce4]'}" title="${esc(eu.favoritesOnly)}">★ ${esc(eu.favoritesOnly)}</button>
          <div class="flex items-center gap-1" id="skmp-players-bar">
            ${(['all', '2', '4', '6', '8', '9+'] as const)
              .map(
                (p) =>
                  `<button type="button" data-skmp-players="${p}" class="h-7 px-2 rounded-[2px] font-mono font-semibold text-[11px] cursor-pointer ${playerFilter === p ? 'btn-cobalt text-white' : 'btn-steel text-[#9ec2e8]'}">${p === 'all' ? esc(L('All', '全部', 'Alle', 'ทั้งหมด', 'Tất cả')) : `${p}P`}</button>`
              )
              .join('')}
          </div>
        </div>
        <div class="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
          <div class="flex-1 min-h-0 flex flex-col overflow-hidden">
            <div id="skmp-recent-strip" class="hidden shrink-0 px-3.5 pt-2.5 pb-2 border-b border-[#52a0f2]/18 bg-[#051022]/55"></div>
            <div id="skmp-list" class="p-3.5 flex-1 min-h-0 overflow-y-auto space-y-1.5"></div>
          </div>
          <div id="skmp-preview-pane" class="w-full md:w-[clamp(300px,38%,460px)] shrink-0 p-3.5 border-t md:border-t-0 md:border-l border-[#52a0f2]/20 bg-[#040c1a]/55 flex flex-col overflow-y-auto"></div>
        </div>
        <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div class="flex items-center gap-2">
            <button id="sk-browse-map" type="button" class="btn-steel h-8 px-3 rounded-[2px] font-semibold cursor-pointer">${esc(eu.browseMapBtn)}</button>
            <button id="skmp-gen-btn" type="button" class="btn-cobalt h-8 px-3 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(eu.generateMapBtn)}</button>
          </div>
          <button id="skmp-done" type="button" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(m.close)}</button>
        </div>
      </div>
    `);

    const renderPreviewPane = (triggerRender = true) => {
      const pane = root.querySelector<HTMLElement>('#skmp-preview-pane');
      if (!pane) return;
      const entry = state.localMaps.find((mp) => mp.path === previewPath) || null;
      if (entry && triggerRender) ensureHdPreview(entry.path, true);
      setHtmlPreservingImages(pane, renderPickerHdPreviewHtml(entry));
      pane.querySelector('#picker-confirm-btn')?.addEventListener('click', () => {
        if (!entry) return;
        setSkirmishMapPath(entry.path);
        closeModal();
        renderAll();
      });
    };

    const scheduleHoverPreview = (nextPath: string) => {
      if (nextPath === previewPath) return;
      previewPath = nextPath;
      if (hoverTimer != null) clearTimeout(hoverTimer);
      if (state.hdPreviews[nextPath]) {
        renderPreviewPane(false);
      } else {
        renderPreviewPane(false);
        hoverTimer = window.setTimeout(() => {
          if (previewPath === nextPath) {
            ensureHdPreview(nextPath, true);
            renderPreviewPane(false);
          }
        }, 180);
      }
    };

    const renderRecentStrip = () => {
      const stripEl = root.querySelector<HTMLElement>('#skmp-recent-strip');
      if (!stripEl) return;
      const recentEntries = resolveRecentLocalMaps(state.recentMaps, state.localMaps, 6);
      if (recentEntries.length === 0) {
        stripEl.classList.add('hidden');
        stripEl.innerHTML = '';
        return;
      }
      stripEl.classList.remove('hidden');
      setHtmlPreservingImages(
        stripEl,
        renderRecentMapsStripHtml(recentEntries, sk.mapPath, 'data-skmp-recent-map')
      );
      stripEl.querySelectorAll<HTMLButtonElement>('[data-skmp-recent-map]').forEach((btn) => {
        const mpPath = btn.dataset.skmpRecentMap!;
        btn.addEventListener('mouseenter', () => scheduleHoverPreview(mpPath));
        btn.onclick = () => {
          setSkirmishMapPath(mpPath);
          closeModal();
          renderAll();
        };
      });
    };

    const renderList = () => {
      const listEl = root.querySelector<HTMLElement>('#skmp-list');
      if (!listEl) return;
      const q = sk.mapSearch.trim().toLowerCase();
      const favSet = new Set(state.favoriteMaps);
      const filtered = sortLocalMaps(
        state.localMaps.filter((mp) => {
          if (sk.onlyFavorites && !favSet.has(mp.path)) return false;
          if (playerFilter === '2' && mp.maxPlayers !== 2) return false;
          if (playerFilter === '4' && mp.maxPlayers !== 4) return false;
          if (playerFilter === '6' && mp.maxPlayers !== 6) return false;
          if (playerFilter === '8' && mp.maxPlayers !== 8) return false;
          if (playerFilter === '9+' && mp.maxPlayers < 9) return false;
          return (
            !q ||
            mp.name.toLowerCase().includes(q) ||
            mp.filename.toLowerCase().includes(q) ||
            mp.theater.toLowerCase().includes(q)
          );
        }),
        sk.mapSort,
        state.recentMaps
      );
      if (filtered.length > 0 && !filtered.some((mp) => mp.path === previewPath)) {
        previewPath = filtered[0].path;
      }

      const favBtn = root.querySelector<HTMLButtonElement>('#sk-fav-only');
      if (favBtn) {
        favBtn.className = `h-8 px-3 rounded-[2px] text-xs font-semibold cursor-pointer shrink-0 ${
          sk.onlyFavorites ? 'btn-cobalt text-[#fbbf24]' : 'btn-steel text-[#98bce4]'
        }`;
      }
      root.querySelectorAll<HTMLButtonElement>('[data-skmp-players]').forEach((b) => {
        const active = b.dataset.skmpPlayers === playerFilter;
        b.className = `h-7 px-2 rounded-[2px] font-mono font-semibold text-[11px] cursor-pointer ${
          active ? 'btn-cobalt text-white' : 'btn-steel text-[#9ec2e8]'
        }`;
      });

      const prevScrollTop = listEl.scrollTop;
      listEl.innerHTML =
        filtered.length === 0
          ? `<div class="p-6 text-center text-xs text-[#8eb4dc]">${esc(eu.noLocalMapsFound)}</div>`
          : filtered
              .slice(0, 150)
              .map((mp) => {
                const sel = mp.path === sk.mapPath;
                const isFav = favSet.has(mp.path);
                const hasHd = Boolean(state.hdPreviews[mp.path]);
                return `
                <div data-sk-hover-map="${esc(mp.path)}" class="lobby-row recessed-panel rounded-[2px] px-2.5 py-2 flex items-center justify-between gap-2.5 text-xs ${sel ? 'selected' : ''}">
                  <button type="button" data-sk-fav-map="${esc(mp.path)}" class="text-sm leading-none cursor-pointer shrink-0 ${isFav ? 'text-[#fbbf24]' : 'text-[#5b7da6] hover:text-[#fbbf24]'}" title="${esc(eu.favoritesOnly)}">${isFav ? '★' : '☆'}</button>
                  <button type="button" data-sk-map="${esc(mp.path)}" class="flex-1 min-w-0 text-left cursor-pointer">
                    <div class="font-bold text-white truncate">${esc(mp.name)}</div>
                    <div class="text-[11px] font-mono text-[#84b2e0] mt-0.5">${mp.maxPlayers}P · ${esc(tr().theaters[mp.theater] || mp.theater)} · ${formatBytes(mp.sizeBytes)}</div>
                  </button>
                  ${hasHd ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#082418]/90 border border-[#35e285]/45 text-[#5ef0a2] shrink-0">HD</span>` : ''}
                  ${mp.source === 'generated' ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#241b07] text-[#fbbf24] shrink-0">${esc(eu.sourceGenerated)}</span>` : ''}
                </div>
              `;
              })
              .join('');
      listEl.scrollTop = prevScrollTop;

      listEl.querySelectorAll<HTMLElement>('[data-sk-hover-map]').forEach((row) => {
        row.addEventListener('mouseenter', () => scheduleHoverPreview(row.dataset.skHoverMap!));
      });
      listEl.querySelectorAll<HTMLButtonElement>('[data-sk-fav-map]').forEach((b) => {
        b.onclick = () => {
          const key = b.dataset.skFavMap!;
          const idx = state.favoriteMaps.indexOf(key);
          if (idx >= 0) state.favoriteMaps.splice(idx, 1);
          else state.favoriteMaps.unshift(key);
          syncAchievementsNow({ notify: true });
          void persistConfig();
          renderList();
        };
      });
      listEl.querySelectorAll<HTMLButtonElement>('[data-sk-map]').forEach((b) => {
        b.onclick = () => {
          setSkirmishMapPath(b.dataset.skMap!);
          closeModal();
          renderAll();
        };
      });
    };

    const unsub = subscribeHdPreview((donePath) => {
      if (donePath === previewPath) renderPreviewPane(false);
      else if (root.querySelector(`[data-sk-hover-map]`)) renderList();
      renderRecentStrip();
    });
    setActiveModalCleanup(() => {
      unsub();
      if (hoverTimer != null) clearTimeout(hoverTimer);
    });

    renderRecentStrip();
    renderList();
    renderPreviewPane(true);
    root.querySelector('#skmp-close')?.addEventListener('click', closeModal);
    root.querySelector('#skmp-done')?.addEventListener('click', closeModal);
    root.querySelector<HTMLInputElement>('#sk-map-search')?.addEventListener('input', (e) => {
      sk.mapSearch = (e.target as HTMLInputElement).value;
      renderList();
      renderPreviewPane(false);
    });
    root.querySelector<HTMLSelectElement>('#skmp-sort')?.addEventListener('change', (e) => {
      sk.mapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
      renderList();
      renderPreviewPane(false);
    });
    root.querySelector('#sk-fav-only')?.addEventListener('click', () => {
      sk.onlyFavorites = !sk.onlyFavorites;
      renderList();
      renderPreviewPane(false);
    });
    root.querySelectorAll<HTMLButtonElement>('[data-skmp-players]').forEach((b) => {
      b.onclick = () => {
        playerFilter = (b.dataset.skmpPlayers as typeof playerFilter) || 'all';
        renderList();
        renderPreviewPane(false);
      };
    });
    root.querySelector('#sk-browse-map')?.addEventListener('click', async () => {
      const picked = await pickMapFileDialog();
      if (picked) {
        setSkirmishMapPath(picked);
        closeModal();
        renderAll();
      }
    });
    root.querySelector('#skmp-gen-btn')?.addEventListener('click', () => {
      closeModal();
      openRandomMapModal();
    });
  }

  function openMapPickerModal(): void {
    const m = tr().modals;
    const eu = tr().engineUi;
    const inTauri = isTauriRuntime();
    const useLocalMaps = inTauri && state.localMaps.length > 0;
    const sortOptions = getMapSortOptions(state.lang);
    let searchQ = '';
    let previewPath =
      state.online.room.localMapPath ||
      findMatchingLocalMapForFeatured(state.activeRoom.mapId)?.path ||
      state.localMaps[0]?.path ||
      '';
    let hoverTimer: number | null = null;

    const selectLocalMap = (path: string, name: string) => {
      state.online.room.localMapPath = path;
      state.online.room.officialMapFileName = null;
      state.online.room.localMapProbe = null;
      state.online.room.localMapProbeModeId = null;
      state.online.room.randomMapMeta = null;
      state.online.room.stagingDigest = '';
      state.activeRoom.mapId = guessFeaturedMapId(name);
      state.activeRoom.revision++;
      ensureHdPreview(path, true);
      closeModal();
      renderAll();
      if (state.online.room.inRoom && state.online.room.isHost) {
        void publishHostOptions(true);
      }
    };

    const root = openModal(`
      <div class="glass-modal rounded-[4px] ${useLocalMaps ? 'w-[min(94vw,1120px)] h-[min(86vh,780px)]' : 'w-[min(94vw,760px)] max-h-[86vh]'} flex flex-col overflow-hidden">
        <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
          <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(m.chooseMapTitle)}${useLocalMaps ? ` (${state.localMaps.length})` : ''}</h2>
          <button id="mp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        ${
          useLocalMaps
            ? `<div class="shrink-0 px-4 py-2.5 border-b border-[#52a0f2]/20 bg-[#061224]/65 flex flex-wrap items-center gap-2 text-xs">
                <input id="mp-local-search" placeholder="${esc(eu.filterLocalMaps)}" class="sc-input flex-1 min-w-[180px] h-8 px-2.5 rounded-[2px] text-xs" />
                <select id="mp-sort" class="sc-input h-8 px-2 rounded-[2px] text-xs shrink-0" aria-label="${esc(L('Sort maps', '地图排序', 'Karten sortieren', 'เรียงลำดับแผนที่', 'Sắp xếp bản đồ'))}">
                  ${sortOptions.map((opt) => `<option value="${opt.id}" ${state.roomMapSort === opt.id ? 'selected' : ''}>${esc(opt.label)}</option>`).join('')}
                </select>
              </div>
              <div class="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
                <div class="flex-1 min-h-0 flex flex-col overflow-hidden">
                  <div id="mp-recent-strip" class="hidden shrink-0 px-3.5 pt-2.5 pb-2 border-b border-[#52a0f2]/18 bg-[#051022]/55"></div>
                  <div id="mp-local-list" class="p-3.5 flex-1 min-h-0 overflow-y-auto space-y-1.5"></div>
                </div>
                <div id="mp-preview-pane" class="w-full md:w-[clamp(300px,38%,460px)] shrink-0 p-3.5 border-t md:border-t-0 md:border-l border-[#52a0f2]/20 bg-[#040c1a]/55 flex flex-col overflow-y-auto"></div>
              </div>`
            : inTauri
              ? `<div id="mp-empty-local" class="p-8 text-center space-y-2 text-xs text-[#9ec4ea]">
                  <div class="font-semibold text-white">${esc(eu.noLocalMapsFound)}</div>
                  <p class="text-[#88b2dc]">${esc(
                    L(
                      'Browse for a local .map/.yrm file below, download maps from the Online Map Library, or generate a random map.',
                      '点击下方浏览本地 .map/.yrm 地图文件，从在线地图库下载地图，或生成一张随机地图。',
                      'Wähle unten eine lokale .map/.yrm-Datei, lade Karten aus der Online-Kartenbibliothek herunter oder erzeuge eine Zufallskarte.',
                      'เลือกไฟล์แผนที่ .map/.yrm ในเครื่องด้านล่าง ดาวน์โหลดจากคลังแผนที่ออนไลน์ หรือสร้างแผนที่สุ่ม',
                      'Chọn tệp bản đồ .map/.yrm cục bộ bên dưới, tải từ Thư viện Bản đồ Trực tuyến hoặc tạo bản đồ ngẫu nhiên.'
                    )
                  )}</p>
                </div>`
              : `<div class="p-4 overflow-y-auto grid grid-cols-1 sm:grid-cols-2 gap-3">
                ${Object.values(MAPS)
                  .map((mp) => {
                    const mt = mapText(mp.id);
                    const fp = getFeaturedMapPreview(mp, false);
                    return `
                    <div data-pick-map="${mp.id}" class="lobby-row recessed-panel rounded-[2px] p-2.5 flex items-center gap-3 cursor-pointer ${state.activeRoom.mapId === mp.id ? 'selected' : ''}">
                      <img src="${fp.src}" alt="" class="w-20 h-14 object-cover rounded-[2px] border border-[#64b6ff]/45 shrink-0" />
                      <div class="min-w-0">
                        <div class="font-bold text-sm text-white truncate">${esc(mt.name)}</div>
                        <div class="text-xs text-[#94bce6]">${mp.capacity}P · ${esc(tr().theaters[mp.theater] || mp.theater)}</div>
                        <div class="text-xs font-mono text-[#769ec8]">${mp.digest.slice(0, 10)}</div>
                      </div>
                    </div>
                  `;
                  })
                  .join('')}
              </div>`
        }
        <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex items-center justify-between gap-2 text-xs">
          ${
            isTauriRuntime()
              ? `<button id="mp-browse-file" class="btn-steel h-8 px-3 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(eu.browseMapBtn)}</button>`
              : `<span class="font-mono text-[#88b2dc]">${esc(m.shareCode)} <strong class="text-white">VR1-8P-SNW-4242</strong></span>`
          }
          <button id="mp-gen-random" class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(m.randomMapBtn)}</button>
        </div>
      </div>
    `);

    root.querySelector('#mp-close')?.addEventListener('click', closeModal);
    if (useLocalMaps) {
      const renderPreviewPane = (triggerRender = true) => {
        const pane = root.querySelector<HTMLElement>('#mp-preview-pane');
        if (!pane) return;
        const entry = state.localMaps.find((mp) => mp.path === previewPath) || null;
        if (entry && triggerRender) ensureHdPreview(entry.path, true);
        setHtmlPreservingImages(pane, renderPickerHdPreviewHtml(entry));
        pane.querySelector('#picker-confirm-btn')?.addEventListener('click', () => {
          if (entry) selectLocalMap(entry.path, entry.name);
        });
      };

      const scheduleHoverPreview = (nextPath: string) => {
        if (nextPath === previewPath) return;
        previewPath = nextPath;
        if (hoverTimer != null) clearTimeout(hoverTimer);
        renderPreviewPane(false);
        if (!state.hdPreviews[nextPath]) {
          hoverTimer = window.setTimeout(() => {
            if (previewPath === nextPath) {
              ensureHdPreview(nextPath, true);
              renderPreviewPane(false);
            }
          }, 180);
        }
      };

      const renderRecentStrip = () => {
        const stripEl = root.querySelector<HTMLElement>('#mp-recent-strip');
        if (!stripEl) return;
        const recentEntries = resolveRecentLocalMaps(state.recentMaps, state.localMaps, 6);
        if (recentEntries.length === 0) {
          stripEl.classList.add('hidden');
          stripEl.innerHTML = '';
          return;
        }
        stripEl.classList.remove('hidden');
        setHtmlPreservingImages(
          stripEl,
          renderRecentMapsStripHtml(
            recentEntries,
            state.online.room.localMapPath || '',
            'data-mp-recent-map'
          )
        );
        stripEl.querySelectorAll<HTMLButtonElement>('[data-mp-recent-map]').forEach((btn) => {
          const mpPath = btn.dataset.mpRecentMap!;
          const mpName = btn.dataset.recentName || '';
          btn.addEventListener('mouseenter', () => scheduleHoverPreview(mpPath));
          btn.onclick = () => selectLocalMap(mpPath, mpName);
        });
      };

      const renderLocalList = () => {
        const listEl = root.querySelector<HTMLElement>('#mp-local-list');
        if (!listEl) return;
        const q = searchQ.trim().toLowerCase();
        const filtered = sortLocalMaps(
          state.localMaps.filter(
            (mp) =>
              !q ||
              mp.name.toLowerCase().includes(q) ||
              mp.filename.toLowerCase().includes(q) ||
              mp.theater.toLowerCase().includes(q)
          ),
          state.roomMapSort,
          state.recentMaps
        );
        if (filtered.length > 0 && !filtered.some((mp) => mp.path === previewPath)) {
          previewPath = filtered[0].path;
        }
        const prevScrollTop = listEl.scrollTop;
        listEl.innerHTML =
          filtered.length === 0
            ? `<div class="p-6 text-center text-xs text-[#8eb4dc]">${esc(eu.noLocalMapsFound)}</div>`
            : filtered
                .slice(0, 120)
                .map((mp) => {
                  const hasHd = Boolean(state.hdPreviews[mp.path]);
                  return `
                <div data-pick-local-map="${esc(mp.path)}" data-pick-local-name="${esc(mp.name)}" class="lobby-row recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2.5 cursor-pointer ${state.online.room.localMapPath === mp.path ? 'selected' : ''}">
                  <div class="min-w-0">
                    <div class="font-bold text-xs text-white truncate">${esc(mp.name)}</div>
                    <div class="text-[11px] font-mono text-[#84b2e0] mt-0.5">${mp.maxPlayers}P · ${esc(tr().theaters[mp.theater] || mp.theater)} · ${formatBytes(mp.sizeBytes)}</div>
                  </div>
                  ${hasHd ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#082418]/90 border border-[#35e285]/45 text-[#5ef0a2] shrink-0">HD</span>` : ''}
                </div>
              `;
                })
                .join('');
        listEl.scrollTop = prevScrollTop;

        listEl.querySelectorAll<HTMLElement>('[data-pick-local-map]').forEach((el) => {
          el.addEventListener('mouseenter', () => scheduleHoverPreview(el.dataset.pickLocalMap!));
          el.onclick = () => selectLocalMap(el.dataset.pickLocalMap!, el.dataset.pickLocalName || '');
        });
      };

      const unsub = subscribeHdPreview((donePath) => {
        if (donePath === previewPath) renderPreviewPane(false);
        else if (root.querySelector('[data-pick-local-map]')) renderLocalList();
        renderRecentStrip();
      });
      setActiveModalCleanup(() => {
        unsub();
        if (hoverTimer != null) clearTimeout(hoverTimer);
      });

      renderRecentStrip();
      renderLocalList();
      renderPreviewPane(true);
      root.querySelector<HTMLInputElement>('#mp-local-search')?.addEventListener('input', (e) => {
        searchQ = (e.target as HTMLInputElement).value;
        renderLocalList();
        renderPreviewPane(false);
      });
      root.querySelector<HTMLSelectElement>('#mp-sort')?.addEventListener('change', (e) => {
        state.roomMapSort = normalizeMapSortMode((e.target as HTMLSelectElement).value);
        renderLocalList();
        renderPreviewPane(false);
      });
    } else if (!inTauri) {
      root.querySelectorAll<HTMLElement>('[data-pick-map]').forEach((el) => {
        el.onclick = () => useMapInRoom(el.dataset.pickMap!);
      });
    }
    root.querySelector('#mp-browse-file')?.addEventListener('click', async () => {
      const picked = await pickMapFileDialog();
      if (picked) {
        selectLocalMap(picked, picked);
      }
    });
    root.querySelector('#mp-gen-random')?.addEventListener('click', () => {
      closeModal();
      openRandomMapModal('', 'room');
    });
  }

  return {
    recordRmgHistory,
    openRandomMapModal,
    openMapLightbox,
    openLocalMapLightbox,
    openOnlineMapLightbox,
    openCreateRoomModal,
    openSkirmishMapPickerModal,
    openMapPickerModal,
  };
}
