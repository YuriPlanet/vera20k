import {
  isTauriRuntime,
  type HdMapPreview,
  type LocalMapEntry,
} from "../backend/tauriBridge";
import { openColorPickerMenu } from "../features/colorPicker";
import { currentDefaults, offlineCheats } from "../state/matchDefaults";
import { playText } from "../features/playText";
import { openRulePresets, alignSkirmishTeams } from "../features/rulePresets";
import { offlineSpeedChoices } from "../ui/matchChoices";
import { renderFlagSvg } from "../features/flags";
import {
  renderPreflightBannerHtml,
  wirePreflightBanner,
  type PreflightBannerHandlers,
  type PreflightEngineSnapshot,
} from "../features/preflight";
import {
  type AiDifficultyCode,
  type SeatActionId,
  type SeatActionItem,
  type SeatCounts,
  type SpawnPoint,
  type TeamSeatView,
  type TeamToolId,
} from "../features/teamTools";
import { scheduleSkirmishPersist } from "../state/persistence";
import { L, esc, state, tr } from "../state/store";
import {
  ensureHdPreview,
  previewRuntime,
  renderRa2SpawnPinHtml,
  setHtmlPreservingImages,
  theaterFallbackArt,
  wireTeamDragAndDrop,
} from "../ui/mapPreviews";
import {
  deduplicateSkirmishColors,
  getColorByIndex,
  getColorLabel,
  getSelectableColors,
  getSelectableCountries,
  getSkirmishMapWaypoints,
  getSkirmishMaxSeats,
  getSkirmishMaxTeams,
  localizeCountryLabel,
  renderNameSizedSelectHtml,
  renderSeatMenuOptionsHtml,
  renderTeamMenuOptionsHtml,
  resolveSkirmishCountryFlag,
} from "../ui/rosterAndLobbyFormat";

export interface SkirmishViewContext {
  setOriginalAi: (enabled: boolean) => Promise<void>;
  renderAll: () => void;
  getPreflightSnapshot: () => PreflightEngineSnapshot;
  getPreflightBannerHandlers: () => PreflightBannerHandlers;
  addSkirmishAiToTeam: (teamIdx: number, maxSeats: number, difficulty?: AiDifficultyCode) => void;
  applySkirmishSeatAction: (action: SeatActionId, maxSeats: number, mapWaypoints?: number) => void;
  applySkirmishTeamTool: (tool: TeamToolId, maxSeats: number, maxTeams: number, spawns: readonly SpawnPoint[]) => void;
  openLocalMapLightbox: (entry: LocalMapEntry | null, mapPath: string, preview: HdMapPreview | null) => void;
  openRandomMapModal: (initialShareCode?: string, target?: "skirmish" | "room") => void;
  openSkirmishMapPickerModal: () => void;
  triggerRealSkirmishLaunch: () => Promise<void>;
}

export function renderSkirmishPreview(stage: HTMLElement, ctx: SkirmishViewContext): void {
  const {
    renderAll,
    getPreflightSnapshot,
    getPreflightBannerHandlers,
    addSkirmishAiToTeam,
    applySkirmishSeatAction,
    applySkirmishTeamTool,
    openLocalMapLightbox,
    openRandomMapModal,
    openSkirmishMapPickerModal,
    triggerRealSkirmishLaunch,
  } = ctx;
  const t = tr().skirmish;
  const eu = tr().engineUi;
  const rTr = tr().room;
  const sk = state.skirmish;
  const countries = getSelectableCountries();
  const colors = getSelectableColors();
  const modes = state.engine.liveProbeJson?.game_modes?.length
    ? state.engine.liveProbeJson.game_modes
    : [1, 2, 3, 4, 5, 6, 7, 8].map((id) => ({ id, rules_digest: '' }));

  const selectedMap = state.localMaps.find((m) => m.path === sk.mapPath);
  const maxSeats = getSkirmishMaxSeats();
  const mapWaypoints = getSkirmishMapWaypoints(selectedMap);
  const maxTeams = getSkirmishMaxTeams();
  const isFfaMode = sk.gameMode === 2;
  const highestSeatTeam = sk.seats.reduce((acc, s) => Math.max(acc, s.team), -1);
  const effectiveTeamCount = isFfaMode
    ? 0
    : Math.min(maxTeams, Math.max(sk.teamsCount, highestSeatTeam + 1));
  const teamRange = Array.from({ length: Math.max(effectiveTeamCount, maxTeams) }, (_, i) => i);
  const hdForMap = sk.mapPath ? state.hdPreviews[sk.mapPath] : undefined;
  const spawnNumbers =
    hdForMap && hdForMap.markers.length > 0
      ? hdForMap.markers.map((sp) => sp.n)
      : Array.from({ length: mapWaypoints }, (_, i) => i + 1);
  const skSeatViews: TeamSeatView[] = sk.seats.map((s) => ({ isAi: s.isAi, team: s.team }));
  const skAiCount = sk.seats.filter((s) => s.isAi).length;
  const skSeatCounts: SeatCounts = {
    open: Math.max(0, mapWaypoints - sk.seats.length),
    closed: 0,
    ai: skAiCount,
    closable: false,
    aiAllowed: true,
  };
  const skExtraSeatActions: SeatActionItem[] =
    sk.seats.length < maxSeats
      ? [
          { id: 'add-4-ai', enabled: true },
          { id: 'add-8-ai', enabled: true },
        ]
      : [];
  const skSeatStarts: Record<number, { hex: string; name: string; isHuman: boolean }> = {};
  sk.seats.forEach((s, idx) => {
    if (s.start > 0) {
      const colObj = colors.find((c) => c.index === s.colorIndex) || colors[idx % colors.length];
      skSeatStarts[s.start] = {
        hex: colObj.hex,
        name: s.isAi ? s.name : state.user.name,
        isHuman: !s.isAi,
      };
    }
  });
  const humanSeat = sk.seats.find((s) => !s.isAi);
  const busy = Boolean(state.engine.running) || state.engine.probing || state.engine.savingSkirmishRules;

  // Build clean Room-Studio-style team groups
  type SkGroup = { idx: number; title: string; seats: typeof sk.seats; cap: number };
  const groups: SkGroup[] = [];
  if (effectiveTeamCount === 0) {
    groups.push({ idx: -1, title: rTr.ffa, seats: sk.seats, cap: Math.max(mapWaypoints, sk.seats.length) });
  } else {
    for (let i = 0; i < effectiveTeamCount; i++) {
      groups.push({
        idx: i,
        title: eu.teamLabel(i),
        seats: sk.seats.filter((s) => s.team === i),
        cap: Math.ceil(Math.max(mapWaypoints, sk.seats.length) / effectiveTeamCount),
      });
    }
    const soloSeats = sk.seats.filter((s) => s.team < 0);
    if (soloSeats.length > 0) {
      groups.push({ idx: -1, title: eu.teamNone, seats: soloSeats, cap: Math.max(mapWaypoints, sk.seats.length) });
    }
  }

  const mapTitle = selectedMap
    ? selectedMap.name
    : sk.mapPath
      ? sk.mapPath.split(/[/\\]/).pop() || sk.mapPath
      : eu.noMapSelected;
  const teamCountOptions = [2, 3, 4, 6, 8, 10, 12, 15, 0];

  const activeExtraTags: string[] = [];
  if (sk.gameMode !== 1) activeExtraTags.push(tr().gameModes[sk.gameMode] || `Mode ${sk.gameMode}`);
  if (sk.techLevel !== 10) activeExtraTags.push(`TL ${sk.techLevel}`);
  if (!sk.bases) activeExtraTags.push(L('No Bases', '无基地', 'Keine Basen', 'ไม่มีฐาน', 'Không căn cứ'));
  if (!sk.bridgeDestroy) activeExtraTags.push(L('Solid Bridges', '桥梁不可毁', 'Feste Brücken', 'สะพานไม่พัง', 'Cầu bất tử'));
  if (sk.fogOfWar) activeExtraTags.push(eu.optFogOfWar);
  if (sk.multiEngineer) activeExtraTags.push(eu.optMultiEngineer);
  if (sk.harvesterTruce) activeExtraTags.push(eu.optHarvesterTruce);
  if (!sk.alliesAllowed) activeExtraTags.push(L('No Allies', '禁结盟', 'Keine Bündnisse', 'ห้ามพันธมิตร', 'Cấm liên minh'));
  const showMoreOptions = Boolean(sk.moreOptionsOpen);
  const manyStarts = (hdForMap?.markers.length ?? 0) > 16;
  const cheats = offlineCheats('skirmish');
  const originalAi = currentDefaults()?.originalAi;
  if (originalAi) activeExtraTags.push(playText('originalAI'));
  if (cheats) activeExtraTags.push(playText('cheats'));

  const renderSkSwitch = (id: string, label: string, checked: boolean) => `
    <label class="flex items-center justify-between gap-2 cursor-pointer py-0.5 select-none">
      <span class="text-[#d8ecff] truncate">${esc(label)}</span>
      <input id="${id}" type="checkbox" ${checked ? 'checked' : ''} class="sr-only" />
      <div class="glow-switch shrink-0 ${checked ? 'on' : ''}"><div class="glow-switch-knob"></div></div>
    </label>
  `;

  setHtmlPreservingImages(
    stage,
    `
    ${renderPreflightBannerHtml(state.lang, getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-3 flex flex-wrap items-end justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
      <button id="sk-presets" type="button" class="btn-steel mode-presets">${esc(playText('presets'))} <span aria-hidden="true">▾</span></button>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4 xl:gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <!-- LEFT COLUMN: CLEAN ROSTER BOARD (mirrors Active Room) -->
      <div class="lg:col-span-7 floating-glass rounded-[5px] flex flex-col min-h-[320px] lg:min-h-0 overflow-hidden">
        <!-- Wraps onto a second row rather than hide tools in a narrow window, as the room's bar does -->
        <div id="sk-team-bar" class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex flex-wrap items-center justify-between gap-x-2 gap-y-1.5">
          <div class="flex flex-wrap items-center gap-1">
            <select id="sk-teams-sel" ${isFfaMode ? 'disabled' : ''} class="inline-select h-7 w-auto min-w-[5.8rem] pl-2 text-xs font-semibold text-white shrink-0 cursor-pointer ${isFfaMode ? 'opacity-45' : ''}">
              ${teamCountOptions
                .map((n) => {
                  const lbl =
                    n === 0
                      ? rTr.ffa
                      : n === 2
                        ? rTr.teams2
                        : n === 3
                          ? rTr.teams3
                          : n === 4
                            ? rTr.teams4
                            : L(`${n} Teams`, `${n} 队`, `${n} Teams`, `${n} ทีม`, `${n} Đội`);
                  const sel = effectiveTeamCount === n;
                  return `<option value="${n}" ${sel ? 'selected' : ''}>${esc(lbl)}</option>`;
                })
                .join('')}
            </select>
          </div>
          <div class="flex flex-wrap items-center justify-end gap-x-0.5 gap-y-1 ml-auto">
            ${renderNameSizedSelectHtml(
              'sk-team-menu',
              tr().teamTools.quickTeamSetup,
              renderTeamMenuOptionsHtml(skSeatViews, false, isFfaMode ? 0 : maxTeams, true)
            )}
            ${renderNameSizedSelectHtml('sk-seat-menu', tr().teamTools.bulkSeatActions, renderSeatMenuOptionsHtml(skSeatCounts, skExtraSeatActions))}
          </div>
        </div>

        <div data-scroll-key="sk-roster-scroll" class="flex-1 min-h-0 overflow-y-auto px-4 py-2.5 space-y-2.5">
          ${groups
            .map((g) => {
              const canJoin = g.idx >= 0 && (!humanSeat || humanSeat.team !== g.idx);
              const canAddHere = sk.seats.length < maxSeats;
              const isDropTarget = g.idx >= 0 && effectiveTeamCount > 0 && !isFfaMode;
              return `
              <section class="space-y-1 ${isDropTarget ? 'team-drop-zone' : ''}" ${isDropTarget ? `data-sk-team-drop="${g.idx}"` : ''}>
                <div class="flex items-center justify-between pb-1 border-b border-[#52a0f2]/18">
                  <div class="flex items-baseline gap-2.5">
                    <span class="text-[11px] font-bold uppercase tracking-[0.12em] text-[#8bc2f5]">${esc(g.title)}</span>
                    <span class="text-[11px] font-mono text-[#6a90b8]">${g.seats.length}/${g.cap}</span>
                  </div>
                  <div class="flex items-center gap-1">
                    ${canJoin ? `<button data-sk-join-team="${g.idx}" class="ghost-action h-6 px-2 text-xs font-medium text-[#7ec6ff] cursor-pointer">${esc(L('Join', '加入', 'Beitreten', 'เข้าร่วม', 'Vào đội'))}</button>` : ''}
                    ${canAddHere ? `<button data-sk-add-ai-team="${g.idx}" class="ghost-action h-6 px-2 text-xs cursor-pointer">${esc(L('+ AI', '+ AI', '+ KI', '+ AI', '+ AI'))}</button>` : ''}
                  </div>
                </div>
                <div class="space-y-1 ${g.seats.length === 0 ? 'min-h-[24px]' : ''}">
                  ${g.seats
                    .map((seat) => {
                      const colObj = getColorByIndex(seat.colorIndex);
                      const canDrag = effectiveTeamCount > 0 && !isFfaMode;
                      const safeSkSeatId = esc(seat.id);
                      return `
                      <div class="roster-row group h-8 px-3 flex items-center justify-between gap-3 ${!seat.isAi ? 'is-me' : ''}" style="--seat-color:${colObj.hex};" ${canDrag ? `data-sk-drag-seat="${safeSkSeatId}"` : ''}>
                        <div class="flex items-center gap-2 min-w-0 flex-1">
                          ${canDrag ? `<span class="text-[#5e84ad]/60 group-hover:text-[#98c6f2] text-[11px] leading-none select-none shrink-0" aria-hidden="true">⋮⋮</span>` : ''}
                          <span class="w-1.5 h-1.5 rounded-full shrink-0 ${!seat.isAi ? 'bg-[#36e388]' : 'bg-[#60a5fa]'}"></span>
                          <span class="font-semibold text-[13.5px] text-[#f2f8ff] truncate" title="${esc(seat.isAi ? seat.name : state.user.name)}">${esc(seat.isAi ? seat.name.replace(/^VERA AI #(?=\d+$)/, 'AI #') : state.user.name)}</span>
                          <span class="text-[10px] font-mono uppercase tracking-wider shrink-0 ${seat.isAi ? 'text-[#7a9ec4]' : 'text-[#5ef0a2]'}">${esc(seat.isAi ? eu.aiTag : eu.humanTag)}</span>
                        </div>
                        <div class="flex items-center gap-2 shrink-0">
                          ${
                            seat.isAi
                              ? `<select data-sk-diff="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs text-[#9ec4e8] cursor-pointer">
                                  <option value="2" ${seat.aiDifficulty === 2 ? 'selected' : ''}>${esc(eu.diffEasy)}</option>
                                  <option value="1" ${seat.aiDifficulty === 1 ? 'selected' : ''}>${esc(eu.diffNormal)}</option>
                                  <option value="0" ${seat.aiDifficulty === 0 ? 'selected' : ''}>${esc(eu.diffBrutal)}</option>
                                </select>`
                              : ''
                          }
                          ${(() => {
                            const matchedCountry =
                              seat.sideIndex < 0
                                ? null
                                : countries.find((c) => c.index === seat.sideIndex) || null;
                            const seatFlagCode = resolveSkirmishCountryFlag(matchedCountry);
                            const seatFlagHtml = renderFlagSvg(seatFlagCode, {
                              width: 18,
                              height: 12,
                            });
                            return `<span class="inline-flex items-center gap-1.5 shrink-0">
                              <span data-sk-country-flag="${safeSkSeatId}" class="inline-flex items-center justify-center w-[18px] shrink-0">${seatFlagHtml}</span>
                              <select data-sk-country="${safeSkSeatId}" class="inline-select h-6 pl-2 text-[13px] w-24 xl:w-28 cursor-pointer">
                                <option value="-1" data-flag="random" ${!matchedCountry ? 'selected' : ''}>${esc(tr().countries.Random || 'Random')}</option>
                                ${countries
                                  .map((c) => {
                                    const fl = resolveSkirmishCountryFlag(c);
                                    return `<option value="${c.index}"${fl ? ` data-flag="${fl}"` : ''} ${seat.sideIndex === c.index ? 'selected' : ''}>${esc(localizeCountryLabel(c.label, c.name))}</option>`;
                                  })
                                  .join('')}
                              </select>
                            </span>`;
                          })()}
                          <button type="button" data-sk-color-btn="${safeSkSeatId}" class="color-picker-btn shrink-0 cursor-pointer" title="${esc(getColorLabel(colObj))}" aria-label="${esc(getColorLabel(colObj))}" aria-haspopup="listbox" aria-expanded="false">
                            <span class="color-list-swatch shrink-0" style="background:${colObj.hex};"></span>
                            <svg class="w-2 h-1.5 opacity-80 shrink-0" viewBox="0 0 8 5" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M1 1l3 3 3-3"/></svg>
                          </button>
                          ${
                            effectiveTeamCount > 0
                              ? seat.isAi
                                ? `<select data-sk-team="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs font-mono w-10 cursor-pointer text-[#8ab4de]" title="${esc(eu.teamLabel(Math.max(0, seat.team)))}">
                                    <option value="-1" ${seat.team < 0 ? 'selected' : ''}>—</option>
                                    ${teamRange.map((tm) => `<option value="${tm}" ${seat.team === tm ? 'selected' : ''}>${String.fromCharCode(65 + tm)}</option>`).join('')}
                                  </select>`
                                : `<span class="w-10 shrink-0"></span>`
                              : ''
                          }
                          <select data-sk-start="${safeSkSeatId}" class="inline-select h-6 pl-1.5 text-xs font-mono w-14 cursor-pointer text-[#a8ccee]">
                            <option value="0" ${seat.start === 0 ? 'selected' : ''}>${esc(rTr.autoStart)}</option>
                            ${spawnNumbers.map((sp) => `<option value="${sp}" ${seat.start === sp ? 'selected' : ''}>#${sp}</option>`).join('')}
                          </select>
                          ${seat.isAi ? `<button data-sk-rm="${safeSkSeatId}" class="opacity-0 group-hover:opacity-80 hover:!opacity-100 text-[#7aa0ca] hover:text-[#ff6b6b] w-4 text-center cursor-pointer text-xs transition-opacity" title="${esc(L('Remove AI', '移除 AI', 'KI entfernen', 'ลบ AI', 'Xóa AI'))}">✕</button>` : `<span class="w-4"></span>`}
                        </div>
                      </div>
                    `;
                    })
                    .join('')}
                </div>
              </section>
            `;
            })
            .join('')}
        </div>
      </div>

      <!-- RIGHT COLUMN: BIG HD MAP PREVIEW + CLEAN MATCH OPTIONS (mirrors Active Room) -->
      <div class="lg:col-span-5 floating-glass rounded-[5px] flex flex-col min-h-0 overflow-hidden">
        ${
          !showMoreOptions
            ? `
        <div data-scroll-key="sk-options-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5 flex flex-col gap-3">
          <div class="space-y-1.5 shrink-0">
            <div class="flex items-center justify-between gap-2">
              <div class="min-w-0 flex items-baseline gap-2">
                <div class="text-sm font-bold text-white truncate" title="${esc(mapTitle)}">${esc(mapTitle)}</div>
                <span class="text-[11px] font-mono text-[#7ca4cc] shrink-0">${selectedMap ? `${selectedMap.maxPlayers}P · ${esc(tr().theaters[selectedMap.theater] || selectedMap.theater)}` : ''}</span>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <button id="sk-gen-map-btn" type="button" class="ghost-action h-7 px-2 text-xs font-medium text-[#8ab6e2] hover:text-white whitespace-nowrap cursor-pointer" title="${esc(eu.generateMapBtn)}">${esc(L('Random', '随机图', 'Zufall', 'สุ่มแผนที่', 'Ngẫu nhiên'))}</button>
              </div>
            </div>

          ${(() => {
            if (sk.mapPath) ensureHdPreview(sk.mapPath);
            const hd = hdForMap;
            const cardThumb = sk.mapPath ? state.mapCardPreviews[sk.mapPath] : null;
            const isLoading = Boolean(sk.mapPath && state.hdPreviewLoading.has(sk.mapPath));
            const fallbackArt = cardThumb?.dataUrl || (isTauriRuntime() && sk.mapPath ? null : theaterFallbackArt(selectedMap?.theater));
            const animateSkFade = Boolean(hd && hd.dataUrl !== previewRuntime.lastSkirmishMapImgSrc);
            if (hd) previewRuntime.lastSkirmishMapImgSrc = hd.dataUrl;
            else previewRuntime.lastSkirmishMapImgSrc = '';
            return `
            <div class="map-art-frame group/map relative aspect-[16/10] max-h-[clamp(150px,26vh,310px)] w-full flex items-center justify-center [container-type:size]">
              ${
                hd
                  ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                      <img src="${hd.dataUrl}" alt="${esc(mapTitle)}" decoding="sync" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${animateSkFade ? 'map-fade' : ''}" />
                      ${
                        hd.markers.length > 0
                          ? hd.markers
                              .filter(sp => !manyStarts || state.showLargeMapStarts || skSeatStarts[sp.n])
                              .map((sp) => {
                                const occ = skSeatStarts[sp.n];
                                return renderRa2SpawnPinHtml({
                                  n: sp.n,
                                  x: sp.x,
                                  y: sp.y,
                                  attr: `data-sk-pick-start="${sp.n}"`,
                                  title: occ ? `#${sp.n} · ${occ.name}` : `#${sp.n}`,
                                  occ: occ ? { hex: occ.hex, isSelf: occ.isHuman, name: occ.name } : null,
                                });
                              })
                              .join('')
                          : ''
                      }
                      ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                      ${manyStarts ? `<button type="button" id="sk-show-starts" class="large-map-toggle" aria-pressed="${state.showLargeMapStarts}">${esc(state.showLargeMapStarts ? tr().openLobbies.spawnsOn : tr().openLobbies.spawnsOff)}</button>` : ''}
                    </div>`
                  : fallbackArt
                    ? `<div class="relative inline-flex items-center justify-center rounded-[4px] overflow-hidden border border-[#52a0f2]/25 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                        <img src="${fallbackArt}" alt="${esc(mapTitle)}" class="block max-w-[100cqw] max-h-[100cqh] w-auto h-auto ${isLoading ? 'opacity-65' : 'opacity-90'}" />
                        ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                      </div>`
                    : `<div class="absolute inset-0 rounded-[4px] overflow-hidden bg-[#02050a] border border-[#52a0f2]/20 shadow-[0_8px_22px_rgba(0,0,0,0.48)]">
                        ${sk.mapPath ? `<button id="sk-expand-hd" type="button" class="absolute bottom-2 right-2 w-7 h-7 rounded-[3px] bg-[#061224]/82 border border-[#5cb0ff]/40 text-[#cce6ff] hover:text-white text-xs flex items-center justify-center opacity-0 group-hover/map:opacity-100 transition-opacity cursor-pointer" title="${esc(eu.expandHdBtn)}">⤢</button>` : ''}
                      </div>`
              }
              ${
                isLoading
                  ? `<div class="absolute top-2 left-2 pointer-events-none"><span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#061224]/88 border border-[#5cb0ff]/45 text-[#9ad0ff]">${esc(eu.renderingHdPreview)}</span></div>`
                  : ''
              }
            </div>`;
          })()}
        </div>

        <div class="recessed-panel rounded-[2px] p-3 space-y-2.5 text-xs">
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1.5 pb-2 border-b border-[#52a0f2]/15">
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(rTr.credits)}</span>
              <select id="sk-credits" class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0">
                ${[5000, 10000, 15000, 20000, 30000, 50000, 100000].map((v) => `<option value="${v}" ${sk.credits === v ? 'selected' : ''}>\$${v.toLocaleString()}</option>`).join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-2 min-w-0 text-[#8cb4de]">
              <span class="truncate">${esc(eu.unitsLabel)}</span>
              <select id="sk-units" class="inline-select h-6 pl-1.5 text-xs font-mono text-white cursor-pointer shrink-0">
                ${[0, 5, 10, 15, 25].map((v) => `<option value="${v}" ${sk.unitCount === v ? 'selected' : ''}>${v}</option>`).join('')}
              </select>
            </label>
            <label class="sm:col-span-2 flex flex-wrap items-center justify-between gap-x-2 gap-y-0 min-w-0 text-[#8cb4de]">
              <span>${esc(rTr.gameSpeed)}</span>
              <select id="sk-speed" class="inline-select h-6 pl-1.5 text-[14px] text-white cursor-pointer min-w-0 max-w-full">
                ${offlineSpeedChoices(sk.gameSpeed)}
              </select>
            </label>
          </div>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-1.5 pt-0.5">
            ${renderSkSwitch('sk-opt-short', rTr.optShortGame, sk.shortGame)}
            ${renderSkSwitch('sk-opt-sw', rTr.optSuperweapons, sk.superweapons)}
            ${renderSkSwitch('sk-opt-mcv', rTr.optMcvRepacks, sk.mcvRepacks)}
            ${renderSkSwitch('sk-opt-crates', eu.optCrates, sk.crates)}
            ${renderSkSwitch('sk-opt-build-ally', eu.optBuildOffAlly, sk.buildOffAlly)}
          </div>
        </div>
        </div>
          <div class="rule-strip">
            <div class="rule-tags">
              ${activeExtraTags
                .slice(0, 4)
                .map(
                  (tag) =>
                    `<button type="button" data-sk-open-more class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-medium bg-[#143058]/80 border border-[#5cb0ff]/35 text-[#9ad2ff] hover:text-white hover:border-[#82c8ff]/65 cursor-pointer transition-colors">${esc(tag)}</button>`
                )
                .join('')}
              ${
                activeExtraTags.length > 4
                  ? `<button type="button" data-sk-open-more class="px-1.5 py-0.5 rounded-[2px] text-[10px] font-mono bg-[#143058]/80 border border-[#5cb0ff]/35 text-[#9ad2ff] hover:text-white cursor-pointer">+${activeExtraTags.length - 4}</button>`
                  : ''
              }
            </div>
            <button id="sk-more-options-btn" type="button" class="ghost-action h-6 px-2 text-[11px] font-medium text-[#8ab6e2] hover:text-white inline-flex items-center gap-1 cursor-pointer shrink-0 ml-auto">
              <span>${esc(L('More Options', '更多选项', 'Weitere Optionen', 'ตัวเลือกเพิ่มเติม', 'Tùy chọn thêm'))}</span>
              <span aria-hidden="true">›</span>
            </button>
          </div>
            `
            : `
        <div class="shrink-0 px-3.5 py-2 border-b border-[#52a0f2]/20 bg-[#040b18]/50 flex items-center justify-between gap-2">
          <button id="sk-more-options-back" type="button" class="ghost-action h-7 px-2 -ml-1 text-xs font-semibold text-[#8bc6ff] hover:text-white inline-flex items-center gap-1 cursor-pointer shrink-0">
            <span aria-hidden="true">‹</span>
            <span>${esc(L('Back', '返回', 'Zurück', 'กลับ', 'Quay lại'))}</span>
          </button>
          <span class="text-xs font-bold uppercase tracking-[0.1em] text-white truncate">${esc(L('More Options', '更多选项', 'Weitere Optionen', 'ตัวเลือกเพิ่มเติม', 'Tùy chọn thêm'))}</span>
          <div class="flex items-center justify-end min-w-[3.5rem] shrink-0">
            ${
              activeExtraTags.length > 0
                ? `<button id="sk-more-options-reset" type="button" class="ghost-action h-7 px-2 text-xs text-[#8ab6e2] hover:text-white cursor-pointer">${esc(L('Reset', '重置', 'Zurücksetzen', 'รีเซ็ต', 'Đặt lại'))}</button>`
                : ''
            }
          </div>
        </div>
        <div data-scroll-key="sk-more-options-scroll" class="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-3 text-xs">
          ${cheats !== undefined || originalAi !== undefined ? `
            <div class="recessed-panel rounded-[3px] px-3.5 py-2 space-y-2">
              ${originalAi !== undefined ? `<div>
                ${renderSkSwitch('sk-original-ai', playText('originalAI'), originalAi)}
                <p class="text-[12px] text-[#98bbde]">${esc(state.engine.savingSkirmishRules ? playText('check') : playText('aiHelp'))}</p>
              </div>` : ''}
              ${cheats !== undefined ? renderSkSwitch('sk-cheats', playText('cheats'), cheats) : ''}
            </div>` : ''}
          <div class="recessed-panel rounded-[3px] p-3.5 space-y-2.5">
            <label class="flex items-center justify-between gap-3 min-w-0 text-[#98bce4]">
              <span class="truncate font-medium">${esc(eu.gameModeLabel)}</span>
              <select id="sk-mode-sel" class="game-select h-7 pl-2.5 rounded-[3px] text-xs font-semibold text-white cursor-pointer shrink-0">
                ${modes
                  .map(
                    (m) =>
                      `<option value="${m.id}" ${sk.gameMode === m.id ? 'selected' : ''}>${esc(tr().gameModes[m.id] || `Mode ${m.id}`)}</option>`
                  )
                  .join('')}
              </select>
            </label>
            <label class="flex items-center justify-between gap-3 min-w-0 text-[#98bce4]">
              <span class="truncate font-medium">${esc(eu.techLabel)}</span>
              <select id="sk-tech" class="game-select h-7 pl-2.5 rounded-[3px] text-xs font-mono text-white cursor-pointer shrink-0">
                ${Array.from({ length: 10 }, (_, i) => i + 1)
                  .map((v) => `<option value="${v}" ${sk.techLevel === v ? 'selected' : ''}>TL ${v}</option>`)
                  .join('')}
              </select>
            </label>
          </div>
          <div class="recessed-panel rounded-[3px] p-3.5 space-y-2">
            <div class="text-[10px] font-bold uppercase tracking-[0.12em] text-[#7ca4cc]">${esc(L('Additional Rules', '附加规则', 'Zusätzliche Regeln', 'กฎเพิ่มเติม', 'Quy tắc bổ sung'))}</div>
            <div class="space-y-1.5">
              ${renderSkSwitch('sk-opt-bases', eu.optBases, sk.bases)}
              ${renderSkSwitch('sk-opt-bridges', eu.optBridgeDestroy, sk.bridgeDestroy)}
              ${renderSkSwitch('sk-opt-fog', eu.optFogOfWar, sk.fogOfWar)}
              ${renderSkSwitch('sk-opt-multi-eng', eu.optMultiEngineer, sk.multiEngineer)}
              ${renderSkSwitch('sk-opt-harv-truce', eu.optHarvesterTruce, sk.harvesterTruce)}
              ${renderSkSwitch('sk-opt-allies', eu.optAlliesAllowed, sk.alliesAllowed)}
            </div>
          </div>
        </div>
            `
        }
      </div>
    </div>

    <div id="skirmish-footer-actions" class="shrink-0 mt-4 flex flex-wrap items-center gap-3">
      <button id="skirmish-spawn-btn" ${busy || !sk.mapPath || skAiCount === 0 ? 'disabled' : ''} class="btn-amber h-11 px-10 rounded-[3px] text-sm font-bold uppercase ${busy || !sk.mapPath || skAiCount === 0 ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer'}">
        ${esc(t.launchSkirmishBtn)}
      </button>
      <button id="sk-change-map" type="button" class="btn-cobalt h-11 px-7 rounded-[3px] text-sm font-bold uppercase cursor-pointer">
        ${esc(rTr.changeMap)}
      </button>
    </div>
  `
  );

  wirePreflightBanner(stage, getPreflightBannerHandlers());
  document.getElementById('sk-expand-hd')?.addEventListener('click', () => {
    openLocalMapLightbox(selectedMap || null, sk.mapPath, state.hdPreviews[sk.mapPath] || null);
  });
  const reason = !sk.mapPath ? playText('selectMap') : !skAiCount ? eu.needAiToLaunch : '';
  if (reason) {
    const tip = document.createElement('span');
    tip.id = 'sk-start-reason';
    tip.className = 'text-[13px] text-[#ffcf8f]';
    tip.textContent = reason;
    document.getElementById('skirmish-footer-actions')?.append(tip);
    document.getElementById('skirmish-spawn-btn')?.setAttribute('aria-describedby', tip.id);
  }
  document.getElementById('sk-change-map')?.addEventListener('click', () => openSkirmishMapPickerModal());
  document.getElementById('sk-show-starts')?.addEventListener('click', () => {
    state.showLargeMapStarts = !state.showLargeMapStarts;
    renderAll();
  });
  document.getElementById('sk-presets')?.addEventListener('click', () =>
    openRulePresets(modes.map(m => m.id), renderAll, ctx.setOriginalAi));
  document.getElementById('sk-more-options-btn')?.addEventListener('click', () => {
    sk.moreOptionsOpen = true;
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-open-more]').forEach((b) => {
    b.onclick = () => {
      sk.moreOptionsOpen = true;
      renderAll();
    };
  });
  document.getElementById('sk-more-options-back')?.addEventListener('click', () => {
    sk.moreOptionsOpen = false;
    renderAll();
  });
  document.getElementById('sk-more-options-reset')?.addEventListener('click', () => {
    const wasFfa = sk.gameMode === 2;
    if (originalAi) void ctx.setOriginalAi(false);
    sk.cheats = false;
    sk.gameMode = modes.some(m => m.id === 1) ? 1 : modes[0].id;
    sk.techLevel = 10;
    sk.bases = true;
    sk.bridgeDestroy = true;
    sk.fogOfWar = false;
    sk.multiEngineer = false;
    sk.harvesterTruce = false;
    sk.alliesAllowed = true;
    if (wasFfa || sk.gameMode === 2) alignSkirmishTeams();
    scheduleSkirmishPersist();
    renderAll();
  });
  document.getElementById('sk-gen-map-btn')?.addEventListener('click', () => openRandomMapModal());
  document.getElementById('sk-teams-sel')?.addEventListener('change', (e) => {
    if (isFfaMode) return;
    const nextCount = Number((e.target as HTMLSelectElement).value);
    sk.teamsCount = nextCount;
    if (nextCount === 0) {
      sk.seats.forEach((s) => {
        s.team = -1;
      });
    } else {
      sk.seats.forEach((s, idx) => {
        if (s.team < 0 || s.team >= nextCount) s.team = idx % nextCount;
      });
    }
    scheduleSkirmishPersist();
    renderAll();
  });
  document.getElementById('sk-team-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as TeamToolId | '';
    sel.value = '';
    if (val) {
      applySkirmishTeamTool(val, mapWaypoints, isFfaMode ? 0 : maxTeams, hdForMap?.markers ?? []);
      scheduleSkirmishPersist();
    }
  });
  document.getElementById('sk-seat-menu')?.addEventListener('change', (e) => {
    const sel = e.target as HTMLSelectElement;
    const val = sel.value as SeatActionId | '';
    sel.value = '';
    if (val) applySkirmishSeatAction(val, maxSeats, mapWaypoints);
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-join-team]').forEach((b) => {
    b.onclick = () => {
      const tm = Number(b.dataset.skJoinTeam);
      if (humanSeat && tm >= 0) {
        humanSeat.team = tm;
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  wireTeamDragAndDrop(stage, 'data-sk-drag-seat', 'data-sk-team-drop', (seatId, targetTeam) => {
    if (isFfaMode || effectiveTeamCount <= 0 || targetTeam < 0 || targetTeam >= effectiveTeamCount) return;
    const seat = sk.seats.find((s) => s.id === seatId);
    if (!seat || seat.team === targetTeam) return;
    seat.team = targetTeam;
    scheduleSkirmishPersist();
    renderAll();
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-add-ai-team]').forEach((b) => {
    b.onclick = () => {
      const tm = Number(b.dataset.skAddAiTeam);
      addSkirmishAiToTeam(tm, maxSeats);
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-country]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skCountry);
      if (s) {
        s.sideIndex = Number(el.value);
        const flagWrap = el.parentElement?.querySelector<HTMLElement>('[data-sk-country-flag]');
        if (flagWrap) {
          const nextCountry =
            s.sideIndex < 0 ? null : countries.find((c) => c.index === s.sideIndex) || null;
          const nextFlagCode = resolveSkirmishCountryFlag(nextCountry);
          flagWrap.innerHTML = renderFlagSvg(nextFlagCode, { width: 18, height: 12 });
        }
        scheduleSkirmishPersist();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-color-btn]').forEach((el) => {
    el.onclick = (e) => {
      e.stopPropagation();
      const s = sk.seats.find((x) => x.id === el.dataset.skColorBtn);
      if (!s) return;
      const usedByOthers = new Set(sk.seats.filter((x) => x.id !== s.id).map((x) => x.colorIndex));
      openColorPickerMenu({
        anchor: el,
        colors: colors.map((c) => ({
          index: c.index,
          label: getColorLabel(c),
          hex: c.hex,
          usedByOther: usedByOthers.has(c.index),
        })),
        selectedIndex: s.colorIndex,
        extendedHeading: L('More Colors', '更多颜色', 'Weitere Farben', 'สีเพิ่มเติม', 'Thêm màu'),
        inUseLabel: L('In use', '已使用', 'Belegt', 'ถูกใช้แล้ว', 'Đang dùng'),
        onSelectColor: (pickedIndex) => {
          if (s.colorIndex === pickedIndex) return;
          const prevColor = s.colorIndex;
          if (sk.seats.length <= colors.length) {
            const other = sk.seats.find((x) => x.id !== s.id && x.colorIndex === pickedIndex);
            if (other) {
              other.colorIndex = prevColor;
            }
          }
          s.colorIndex = pickedIndex;
          scheduleSkirmishPersist();
          renderAll();
        },
      });
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-team]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skTeam);
      if (s) {
        s.team = Number(el.value);
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-start]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skStart);
      if (s) {
        const nextStart = Number(el.value);
        if (nextStart > 0) {
          sk.seats.forEach((other) => {
            if (other.id !== s.id && other.start === nextStart) other.start = 0;
          });
        }
        s.start = nextStart;
        scheduleSkirmishPersist();
        renderAll();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-pick-start]').forEach((b) => {
    b.onclick = () => {
      const n = Number(b.dataset.skPickStart);
      if (!humanSeat || !n) return;
      if (humanSeat.start === n) {
        humanSeat.start = 0;
      } else {
        sk.seats.forEach((other) => {
          if (other.id !== humanSeat.id && other.start === n) other.start = 0;
        });
        humanSeat.start = n;
      }
      scheduleSkirmishPersist();
      renderAll();
    };
  });
  stage.querySelectorAll<HTMLSelectElement>('[data-sk-diff]').forEach((el) => {
    el.onchange = () => {
      const s = sk.seats.find((x) => x.id === el.dataset.skDiff);
      if (s) {
        s.aiDifficulty = Number(el.value);
        scheduleSkirmishPersist();
      }
    };
  });
  stage.querySelectorAll<HTMLButtonElement>('[data-sk-rm]').forEach((b) => {
    b.onclick = () => {
      sk.seats = sk.seats.filter((x) => x.id !== b.dataset.skRm);
      deduplicateSkirmishColors();
      scheduleSkirmishPersist();
      renderAll();
    };
  });
  const creditsSel = document.getElementById('sk-credits') as HTMLSelectElement | null;
  if (creditsSel) {
    creditsSel.onchange = (e) => {
      sk.credits = Number((e.target as HTMLSelectElement).value);
      scheduleSkirmishPersist();
    };
  }
  const speedSel = document.getElementById('sk-speed') as HTMLSelectElement | null;
  if (speedSel) {
    speedSel.onchange = (e) => {
      sk.gameSpeed = Number((e.target as HTMLSelectElement).value);
      scheduleSkirmishPersist();
    };
  }
  const unitsSel = document.getElementById('sk-units') as HTMLSelectElement | null;
  if (unitsSel) {
    unitsSel.onchange = (e) => {
      sk.unitCount = Number((e.target as HTMLSelectElement).value);
      scheduleSkirmishPersist();
    };
  }
  const modeSel = document.getElementById('sk-mode-sel') as HTMLSelectElement | null;
  if (modeSel) {
    modeSel.onchange = (e) => {
      sk.gameMode = Number((e.target as HTMLSelectElement).value);
      alignSkirmishTeams();
      scheduleSkirmishPersist();
      renderAll();
    };
  }
  const techSel = document.getElementById('sk-tech') as HTMLSelectElement | null;
  if (techSel) {
    techSel.onchange = (e) => {
      sk.techLevel = Number((e.target as HTMLSelectElement).value);
      scheduleSkirmishPersist();
      renderAll();
    };
  }
  const wireSkSwitch = (id: string, apply: (val: boolean) => void, rerender = false) => {
    const inp = document.getElementById(id) as HTMLInputElement | null;
    if (!inp) return;
    inp.onchange = () => {
      apply(inp.checked);
      inp.parentElement?.querySelector('.glow-switch')?.classList.toggle('on', inp.checked);
      scheduleSkirmishPersist();
      if (rerender) renderAll();
    };
  };
  const ai = stage.querySelector<HTMLInputElement>('#sk-original-ai');
  if (ai) {
    ai.disabled = busy;
    ai.onchange = () => { void ctx.setOriginalAi(ai.checked); };
  }
  wireSkSwitch('sk-cheats', (v) => { sk.cheats = v; });
  wireSkSwitch('sk-opt-short', (v) => {
    sk.shortGame = v;
  });
  wireSkSwitch('sk-opt-sw', (v) => {
    sk.superweapons = v;
  });
  wireSkSwitch('sk-opt-mcv', (v) => {
    sk.mcvRepacks = v;
  });
  wireSkSwitch('sk-opt-crates', (v) => {
    sk.crates = v;
  });
  wireSkSwitch('sk-opt-build-ally', (v) => {
    sk.buildOffAlly = v;
  });
  wireSkSwitch('sk-opt-bases', (v) => {
    sk.bases = v;
  }, true);
  wireSkSwitch('sk-opt-bridges', (v) => {
    sk.bridgeDestroy = v;
  }, true);
  wireSkSwitch('sk-opt-fog', (v) => {
    sk.fogOfWar = v;
  }, true);
  wireSkSwitch('sk-opt-multi-eng', (v) => {
    sk.multiEngineer = v;
  }, true);
  wireSkSwitch('sk-opt-harv-truce', (v) => {
    sk.harvesterTruce = v;
  }, true);
  wireSkSwitch('sk-opt-allies', (v) => {
    sk.alliesAllowed = v;
  }, true);
  document.getElementById('skirmish-spawn-btn')!.onclick = () => void triggerRealSkirmishLaunch();
}

// =========================================================================
