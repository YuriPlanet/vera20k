import { isTauriRuntime } from '../backend/tauriBridge';
import { offlineCheats } from '../state/matchDefaults';
import { persistConfig } from '../state/persistence';
import { playText } from '../features/playText';
import { difficultyChoices, offlineSpeedChoices } from '../ui/matchChoices';
import {
  CAMPAIGN_THEATER_SCRIM_CSS,
  buildCampaignUiGroups,
  getCampaignFactionStyle,
  getMissionFlavor,
  normalizeCampaignScenarioKey,
  renderCampaignMedalBadgeHtml,
  resolveLocalizedMissionBriefing,
  resolveLocalizedMissionName,
} from '../features/campaignMeta';
import {
  renderPreflightBannerHtml,
  wirePreflightBanner,
  type PreflightBannerHandlers,
  type PreflightEngineSnapshot,
} from '../features/preflight';
import { L, esc, state, tr } from '../state/store';
import { setStageDelegation } from '../ui/dom';
import { getProbeCampaigns } from '../ui/rosterAndLobbyFormat';

export interface CampaignViewContext {
  renderAll: () => void;
  getPreflightSnapshot: () => PreflightEngineSnapshot;
  getPreflightBannerHandlers: () => PreflightBannerHandlers;
  triggerRealCampaignLaunch: (scenario: string, difficulty: number | null, missionTitle: string) => Promise<void>;
}

export function renderCampaignPreview(stage: HTMLElement, ctx: CampaignViewContext): void {
  const t = tr().campaign;
  const eu = tr().engineUi;
  const campaigns = getProbeCampaigns();
  const groups = buildCampaignUiGroups(campaigns, {
    alliedTag: t.alliedTag,
    sovietTag: t.sovietTag,
    lang: state.lang,
  });
  const activeGroup =
    groups.find((g) => g.id === state.campaign.selectedCampaignId) ||
    groups.find((g) =>
      g.missions.some(
        (m) =>
          m.sourceCampaignId === state.campaign.selectedCampaignId ||
          m.scenario === state.campaign.selectedScenario
      )
    ) ||
    groups[0];
  if (activeGroup && state.campaign.selectedCampaignId !== activeGroup.id) {
    state.campaign.selectedCampaignId = activeGroup.id;
  }
  const missions = activeGroup?.missions || [];
  const activeIdx = Math.max(
    0,
    missions.findIndex((m) => m.scenario === state.campaign.selectedScenario)
  );
  const activeMission = missions[activeIdx] || missions[0];
  if (activeMission && state.campaign.selectedScenario !== activeMission.scenario) {
    state.campaign.selectedScenario = activeMission.scenario;
  }
  const busy = Boolean(state.engine.running) || state.engine.probing;
  const cheats = offlineCheats('campaign');
  const faction = activeGroup?.faction || 'allied';
  const fStyle = getCampaignFactionStyle(faction, activeGroup?.label);
  const showSearch = missions.length > 8;
  const searchQuery = showSearch ? state.campaign.search.trim().toLowerCase() : '';
  const visibleMissions = searchQuery
    ? missions
        .map((m, idx) => ({ m, idx }))
        .filter(({ m }) => {
          const flav = getMissionFlavor(m.scenario, fStyle.fallbackArt);
          const localizedName = resolveLocalizedMissionName(m, flav, state.lang).toLowerCase();
          return (
            localizedName.includes(searchQuery) ||
            m.name.toLowerCase().includes(searchQuery) ||
            m.scenario.toLowerCase().includes(searchQuery)
          );
        })
    : missions.map((m, idx) => ({ m, idx }));

  const activeFlavor = getMissionFlavor(activeMission?.scenario || 'ALL01UMD.MAP', fStyle.fallbackArt);
  const activeMissionTitle = activeMission
    ? resolveLocalizedMissionName(activeMission, activeFlavor, state.lang)
    : '';
  const activeMedal = activeMission
    ? state.campaign.medals[normalizeCampaignScenarioKey(activeMission.scenario)]
    : undefined;
  const clearedCount = missions.filter(
    (m) => state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)] !== undefined
  ).length;
  const briefingText = activeMission
    ? resolveLocalizedMissionBriefing(activeMission, activeFlavor, state.lang, eu.noProbeCampaignHint)
    : L(
        activeFlavor.briefingEn,
        activeFlavor.briefingZh,
        activeFlavor.briefingDe,
        activeFlavor.briefingTh,
        activeFlavor.briefingVi
      ) || eu.noProbeCampaignHint;

  const heroEyebrow = activeFlavor.locationEn
    ? L(
        `Mission ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationEn}`,
        `第 ${activeIdx + 1} 关 · ${activeFlavor.locationZh}`,
        `Mission ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationDe}`,
        `ภารกิจ ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationTh}`,
        `Nhiệm vụ ${String(activeIdx + 1).padStart(2, '0')} · ${activeFlavor.locationVi}`
      )
    : missions.length > 1
      ? L(
          `${activeGroup?.label || ''} · ${activeIdx + 1} / ${missions.length}`,
          `${activeGroup?.label || ''} · 第 ${activeIdx + 1} / ${missions.length} 关`,
          `${activeGroup?.label || ''} · ${activeIdx + 1} / ${missions.length}`,
          `${activeGroup?.label || ''} · ด่าน ${activeIdx + 1} / ${missions.length}`,
          `${activeGroup?.label || ''} · Màn ${activeIdx + 1} / ${missions.length}`
        )
      : activeGroup?.label || '';

  stage.innerHTML = `
    ${renderPreflightBannerHtml(state.lang, ctx.getPreflightSnapshot(), isTauriRuntime(), state.engine.preflightBannerDismissed)}
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-2.5">
      <div class="flex items-center gap-3 shrink-0">
        <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
        <span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#08172e]/85 border border-[#52a0f2]/35 text-[#9ad4ff]">${esc(
          L(
            `${clearedCount} / ${missions.length} Cleared`,
            `已完成 ${clearedCount} / ${missions.length}`,
            `${clearedCount} / ${missions.length} abgeschlossen`,
            `ผ่านแล้ว ${clearedCount} / ${missions.length}`,
            `Hoàn thành ${clearedCount} / ${missions.length}`
          )
        )}</span>
      </div>
      <div class="flex flex-wrap items-center gap-1.5 min-w-0">
        ${groups
          .map((g) => {
            const active = g.id === activeGroup?.id;
            const activeBtnCls = g.faction === 'soviet' ? 'btn-amber' : 'btn-cobalt';
            const gCleared = g.missions.filter(
              (m) => state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)] !== undefined
            ).length;
            const countBadge =
              g.isGroupedFlatList
                ? `<span class="ml-1.5 px-1.5 py-0.2 rounded-[2px] text-[10px] font-mono ${active ? 'bg-black/25 text-white' : 'bg-[#081529]/80 text-[#86b4e4]'}">${gCleared > 0 ? `${gCleared}/` : ''}${g.missions.length}</span>`
                : '';
            return `<button data-camp-id="${esc(g.id)}" class="${active ? activeBtnCls : 'btn-steel'} h-8 px-3.5 rounded-[2px] text-xs font-bold uppercase cursor-pointer inline-flex items-center whitespace-nowrap shrink-0 max-w-[220px]" title="${esc(g.label)}"><span class="truncate">${esc(g.label)}</span>${countBadge}</button>`;
          })
          .join('')}
      </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-5 floating-glass rounded-[4px] flex flex-col min-h-[260px] lg:min-h-0 lg:h-full overflow-hidden">
        <!-- Campaign Faction Banner -->
        <div data-campaign-faction-banner="${esc(faction)}" class="relative shrink-0 h-28 sm:h-32 overflow-hidden border-b" style="border-color:${fStyle.borderRgba};">
          <img src="${esc(fStyle.bannerArt)}" alt="" class="w-full h-full object-cover object-[50%_38%] opacity-95 scale-[1.01]" />
          <div class="absolute inset-0" style="background:${fStyle.gradientCss};"></div>
          <div class="absolute inset-0 px-4 py-3 flex flex-col justify-between">
            <div class="flex items-center justify-between gap-2">
              <div class="inline-flex items-center gap-2 px-2 py-0.5 rounded-[3px] bg-[#040c1a]/70 backdrop-blur-sm border" style="border-color:${fStyle.borderRgba};">
                ${fStyle.crestSvg}
                <span class="text-[11px] font-bold uppercase tracking-widest" style="color:${fStyle.accentHex};">${esc(L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</span>
              </div>
              <span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono font-semibold bg-[#040c1a]/75 border border-white/15 text-[#dceeff]">${clearedCount} / ${missions.length}</span>
            </div>
            <div class="space-y-1.5">
              <div class="text-sm font-bold text-white title-glow truncate">${esc(activeGroup?.label || L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</div>
              <div class="h-1 w-full rounded-full bg-[#040c1a]/75 overflow-hidden border border-white/10">
                <div class="h-full rounded-full transition-all" style="width:${missions.length > 0 ? Math.round((clearedCount / missions.length) * 100) : 0}%; background:${fStyle.accentHex}; box-shadow:0 0 8px ${fStyle.glowRgba};"></div>
              </div>
            </div>
          </div>
        </div>
        ${
          showSearch
            ? `<div class="shrink-0 p-2.5 border-b border-[#52a0f2]/25 bg-[#050d1c]/55 flex items-center gap-2">
                <input type="search" id="camp-mission-search" value="${esc(state.campaign.search)}" placeholder="${esc(L(`Filter ${missions.length} missions…`, `搜索 ${missions.length} 个任务…`, `${missions.length} Missionen filtern…`, `กรอง ${missions.length} ภารกิจ…`, `Lọc ${missions.length} nhiệm vụ…`))}" class="sc-input flex-1 min-w-0 h-8 px-3 rounded-[2px] text-xs" />
                ${state.campaign.search ? `<button id="camp-clear-search-btn" type="button" class="btn-steel h-8 px-2.5 rounded-[2px] text-xs cursor-pointer shrink-0">✕</button>` : ''}
              </div>`
            : ''
        }
        <div class="flex-1 min-h-0 overflow-y-auto p-2.5 space-y-1.5">
          ${
            visibleMissions.length === 0
              ? `<div class="py-10 text-center text-xs text-[#8eb6e0] space-y-2">
                  <div>${esc(L('No missions match your filter', '未找到匹配的任务', 'Keine Missionen entsprechen dem Filter', 'ไม่พบภารกิจที่ตรงกับคำค้นหา', 'Không có nhiệm vụ nào khớp bộ lọc'))}</div>
                  <button id="camp-reset-search-btn" type="button" class="btn-cobalt h-7 px-3 rounded-[2px] text-[11px] font-bold uppercase cursor-pointer">${esc(L('Show All', '显示全部任务', 'Alle anzeigen', 'แสดงทั้งหมด', 'Hiện tất cả'))}</button>
                </div>`
              : visibleMissions
                  .map(({ m, idx }) => {
                    const sel = m.scenario === activeMission?.scenario;
                    const flav = getMissionFlavor(m.scenario, fStyle.fallbackArt);
                    const medal = state.campaign.medals[normalizeCampaignScenarioKey(m.scenario)];
                    const numStr = String(idx + 1).padStart(2, '0');
                    const hasLocation = Boolean(flav.locationEn);
                    const displayMissionName = resolveLocalizedMissionName(m, flav, state.lang);
                    return `
            <button data-camp-scenario="${esc(m.scenario)}" class="w-full text-left lobby-row recessed-panel rounded-[3px] px-3.5 ${hasLocation ? 'py-2.5' : 'py-2'} flex items-center justify-between gap-3 cursor-pointer ${sel ? 'selected' : ''}" title="${esc(m.scenario)}">
              ${
                hasLocation
                  ? `<div class="min-w-0">
                      <div class="flex items-center gap-1.5 text-[11px] text-[#7ec2ff]">
                        <span class="font-mono font-semibold">${esc(L(`Mission ${numStr}`, `第 ${idx + 1} 关`, `Mission ${numStr}`, `ภารกิจ ${numStr}`, `Nhiệm vụ ${numStr}`))}</span>
                        <span class="text-[#4a6f98]">·</span>
                        <span class="truncate text-[#92bae4]">${esc(L(flav.locationEn, flav.locationZh, flav.locationDe, flav.locationTh, flav.locationVi))}</span>
                      </div>
                      <div class="font-bold text-sm text-white truncate mt-0.5">${esc(displayMissionName)}</div>
                    </div>`
                  : `<div class="min-w-0 flex items-center gap-2.5">
                      <span class="font-mono text-[11px] font-semibold px-1.5 py-0.5 rounded-[2px] bg-[#071428]/85 border border-[#52a0f2]/25 text-[#8cc6ff] shrink-0">${numStr}</span>
                      <span class="font-semibold text-[13px] text-white truncate">${esc(displayMissionName)}</span>
                    </div>`
              }
              <div class="flex items-center gap-2 shrink-0">
                ${renderCampaignMedalBadgeHtml(medal, state.lang)}
                ${sel ? `<span class="w-2 h-2 rounded-full" style="background:${fStyle.accentHex}; box-shadow:0 0 8px ${fStyle.accentHex};"></span>` : ''}
              </div>
            </button>
          `;
                  })
                  .join('')
          }
        </div>
      </div>

      <div class="lg:col-span-7 floating-glass rounded-[4px] overflow-hidden flex flex-col justify-between min-h-[300px] lg:min-h-0 lg:h-full">
        <div class="flex-1 min-h-0 overflow-y-auto">
          <!-- Theater & Mission Hero Backdrop -->
          <div data-campaign-theater-hero="${esc(activeFlavor.theater || faction)}" class="relative h-48 sm:h-56 overflow-hidden border-b" style="border-color:${fStyle.borderRgba};">
            <img src="${esc(activeFlavor.art)}" alt="" class="w-full h-full object-cover object-[50%_28%] opacity-95 scale-[1.01]" />
            <div class="absolute inset-0" style="background:${activeFlavor.theater ? CAMPAIGN_THEATER_SCRIM_CSS : fStyle.gradientCss};"></div>
            <div class="absolute inset-0 p-5 flex flex-col justify-between">
              <div class="flex items-center justify-between gap-2">
                <div class="inline-flex items-center gap-2 px-2.5 py-1 rounded-[3px] bg-[#040c1a]/75 backdrop-blur-sm border" style="border-color:${fStyle.borderRgba};">
                  ${fStyle.crestSvg}
                  <span class="text-[11px] font-bold uppercase tracking-widest" style="color:${fStyle.accentHex};">${esc(L(fStyle.badgeEn, fStyle.badgeZh, fStyle.badgeDe, fStyle.badgeTh, fStyle.badgeVi))}</span>
                </div>
                <div class="flex items-center gap-2">
                  ${renderCampaignMedalBadgeHtml(activeMedal, state.lang)}
                  ${
                    activeFlavor.theater
                      ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#040c1a]/80 backdrop-blur-sm border border-[#52a0f2]/40 text-[#d8edff]">${esc(
                          tr().theaters[activeFlavor.theater] || activeFlavor.theater
                        )}</span>`
                      : ''
                  }
                </div>
              </div>
              <div class="max-w-[85%]">
                ${heroEyebrow ? `<div class="text-xs font-mono uppercase tracking-wider text-[#cfe7ff] drop-shadow-[0_1px_4px_rgba(0,0,0,0.9)]">${esc(heroEyebrow)}</div>` : ''}
                <h2 class="text-xl sm:text-2xl font-bold text-white title-glow mt-0.5 leading-tight drop-shadow-[0_2px_8px_rgba(0,0,0,0.85)]">${esc(activeMissionTitle)}</h2>
              </div>
            </div>
          </div>

          <!-- Briefing Body -->
          <div class="p-5 space-y-3">
            <div class="recessed-panel rounded-[3px] p-4 space-y-2">
              <div class="text-[11px] font-mono uppercase tracking-wider text-[#7ebef8]">${esc(eu.missionBriefing)}</div>
              <p class="text-[13px] text-[#d0e6fc] leading-relaxed whitespace-pre-line">${esc(briefingText)}</p>
            </div>
          </div>
        </div>

        <div class="campaign-setup">
          <div class="campaign-controls">
            <label class="flex flex-col gap-1">
              <span class="text-[11px] text-[#94bce6] uppercase font-semibold tracking-wider">${esc(eu.difficulty)}</span>
              <select id="camp-difficulty" class="inline-select h-7 pl-0 text-[14px] font-semibold cursor-pointer">
                ${difficultyChoices()}
              </select>
            </label>
              <label class="flex flex-col gap-1">
                <span class="text-[11px] text-[#94bce6] uppercase font-semibold tracking-wider">${esc(tr().room.gameSpeed)}</span>
                <select id="camp-speed" class="inline-select h-7 pl-0 text-[14px] font-semibold cursor-pointer">
                  ${offlineSpeedChoices(state.campaign.gameSpeed)}
                </select>
              </label>
            ${cheats !== undefined ? `<label class="mode-check"><input id="camp-cheats" type="checkbox" ${cheats ? 'checked' : ''} />${esc(playText('cheats'))}</label>` : ''}
            <button type="button" class="mode-link" id="camp-reset" title="${esc(playText('restore'))}">↺ ${esc(playText('reset'))}</button>
          </div>
          <button id="launch-camp-mission-btn" ${busy ? 'disabled' : ''} class="btn-amber h-10 px-6 rounded-[3px] text-xs font-bold uppercase cursor-pointer ${busy ? 'opacity-50 cursor-not-allowed' : ''}">${esc(eu.launchMissionBtn)}</button>
        </div>
      </div>
    </div>
  `;

  wirePreflightBanner(stage, ctx.getPreflightBannerHandlers());

  setStageDelegation(stage, {
    onChange: (_e, target) => {
      if (target instanceof HTMLInputElement && target.id === 'camp-cheats') state.campaign.cheats = target.checked;
      else if (target instanceof HTMLSelectElement && target.id === 'camp-difficulty') state.campaign.difficulty = Number(target.value);
      else if (target instanceof HTMLSelectElement && target.id === 'camp-speed') state.campaign.gameSpeed = Number(target.value);
      else return;
      void persistConfig();
    },
    onInput: (_e, target) => {
      if (target.id === 'camp-mission-search') {
        state.campaign.search = (target as HTMLInputElement).value;
        ctx.renderAll();
      }
    },
    onClick: (_e, target) => {
      if (target.closest('#camp-reset')) {
        Object.assign(state.campaign, { difficulty: 1, gameSpeed: 3, cheats: false });
        void persistConfig();
        ctx.renderAll();
        return;
      }
      const campBtn = target.closest<HTMLButtonElement>('[data-camp-id]');
      if (campBtn?.dataset.campId) {
        state.campaign.selectedCampaignId = campBtn.dataset.campId;
        state.campaign.search = '';
        const g = groups.find((x) => x.id === state.campaign.selectedCampaignId);
        state.campaign.selectedScenario = g?.missions[0]?.scenario || 'ALL01UMD.MAP';
        void persistConfig();
        ctx.renderAll();
        return;
      }
      if (target.closest('#camp-clear-search-btn') || target.closest('#camp-reset-search-btn')) {
        state.campaign.search = '';
        ctx.renderAll();
        return;
      }
      const scenBtn = target.closest<HTMLButtonElement>('[data-camp-scenario]');
      if (scenBtn?.dataset.campScenario) {
        state.campaign.selectedScenario = scenBtn.dataset.campScenario;
        void persistConfig();
        ctx.renderAll();
        return;
      }
      const launchBtn = target.closest<HTMLButtonElement>('#launch-camp-mission-btn');
      if (launchBtn && !launchBtn.disabled && activeMission) {
        void ctx.triggerRealCampaignLaunch(activeMission.scenario, state.campaign.difficulty, activeMissionTitle);
      }
    },
  });
}
