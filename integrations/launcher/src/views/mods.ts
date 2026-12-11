import { persistConfig } from '../state/persistence';
import { esc, state, tr } from '../state/store';
import { setStageDelegation, shortVersionLabel } from '../ui/dom';

export interface ModsViewContext {
  renderAll: () => void;
  isQuickMatchQueued: () => boolean;
  leaveQuickMatchQueueIfActive: (notifyServer: boolean) => void;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshLocalCatalogs: () => Promise<void>;
}

export function renderModsProbe(stage: HTMLElement, ctx: ModsViewContext): void {
  const t = tr().library;
  const eu = tr().engineUi;
  const probe = state.engine.liveProbeJson;
  const modCat = state.localMods;
  const files = probe?.rules_parts?.files || [];

  const sampleProbe = {
    version: state.engine.versionStr || '0.4.6',
    rules_digest: 'aaae22037c9e41ec',
    mod: state.user.activeMod,
    shared_starts: true,
    generate_map: true,
  };
  const probePayload = probe || sampleProbe;

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.modsTitle)}</h1>
      <div class="flex items-center gap-2">
        <button id="mods-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
        <button id="rerun-probe-btn" data-size-label="${esc(t.rerunProbe)}" ${state.engine.probing ? 'disabled' : ''} class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer stable-label-btn ${state.engine.probing ? 'opacity-65 cursor-wait' : ''}"><span>${state.engine.probing ? '…' : esc(t.rerunProbe)}</span></button>
      </div>
    </div>
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-2.5 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${!state.user.activeMod ? 'border-[#64beff]' : ''}">
          <div class="space-y-1">
            <div class="font-bold text-sm text-white">${esc(eu.stockYrName)}</div>
            <p class="text-xs text-[#98bce4]">${esc(eu.stockYrDesc)}</p>
            ${probe?.rules_digest ? `<div class="text-xs font-mono text-[#769ec8]">digest ${esc(probe.rules_digest.slice(0, 16))} · ${esc(shortVersionLabel())}</div>` : ''}
          </div>
          <button data-select-mod="" class="${!state.user.activeMod ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(!state.user.activeMod ? t.activeBtn : t.selectBtn)}</button>
        </div>

        ${
          modCat && !modCat.available
            ? `<div class="recessed-panel rounded-[3px] p-3 text-xs text-[#fcd34d] space-y-1">
                <div>${esc(eu.modsUnavailable)}</div>
                <div class="font-mono text-[11px] text-[#9ec4ea] break-all">${esc(modCat.modsDir)}</div>
              </div>`
            : ''
        }

        ${(modCat?.mods || [])
          .map((mod) => {
            const active = state.user.activeMod === mod.folder;
            return `
            <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${active ? 'border-[#64beff]' : ''}">
              <div class="space-y-1 min-w-0">
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="font-bold text-sm text-white">${esc(mod.title)}</span>
                  ${mod.version ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#0e2340] text-[#94c8fa]">${esc(mod.version)}</span>` : ''}
                  ${mod.requiresAres ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#2a183b] text-[#d8b4fe]">Ares</span>` : ''}
                </div>
                ${mod.description ? `<p class="text-xs text-[#98bce4]">${esc(mod.description)}</p>` : ''}
                <div class="text-xs font-mono text-[#769ec8] truncate">${esc(mod.folder)}</div>
              </div>
              <button data-select-mod="${esc(mod.folder)}" class="${active ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(active ? t.activeBtn : t.selectBtn)}</button>
            </div>
          `;
          })
          .join('')}
      </div>

      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-3 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <span class="text-xs font-bold uppercase tracking-wider text-[#98ceff]">${esc(eu.rulesBreakdownTitle)}</span>
            <span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono ${probe ? 'bg-[#0e3622] text-[#5ef0a2]' : 'bg-[#0e2340] text-[#84b8ee]'}">
              ${esc(probe ? t.probeLiveTag : t.probeDemoTag)}
            </span>
          </div>
          <button id="toggle-raw-probe" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs cursor-pointer">${esc(eu.rawProbeToggle)}</button>
        </div>

        ${
          files.length > 0 && !state.engine.showRawProbe
            ? `<div class="space-y-1.5 text-xs">
                ${files
                  .map(
                    (f) => `
                  <div class="recessed-panel rounded-[2px] px-3 py-2 flex items-center justify-between gap-2">
                    <div class="min-w-0">
                      <span class="font-mono text-white">${esc(f.name)}</span>
                      <span class="text-[#789ec8] font-mono ml-2">${esc(f.source)}</span>
                      ${f.changed && f.sections?.length ? `<div class="text-[11px] font-mono text-[#fcd34d] truncate mt-0.5">${esc(f.sections.slice(0, 6).join(', '))}${f.sections_more ? ` +${f.sections_more}` : ''}</div>` : ''}
                    </div>
                    <div class="flex items-center gap-2 shrink-0">
                      <span class="font-mono text-[11px] text-[#7ca4ce]">${esc(f.digest.slice(0, 10))}</span>
                      <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] ${f.changed ? 'bg-[#3b2508] text-[#fbbf24]' : 'bg-[#0d3220] text-[#5ef0a2]'}">${esc(f.changed ? eu.changedStatus : eu.retailStatus)}</span>
                    </div>
                  </div>
                `
                  )
                  .join('')}
              </div>`
            : `<pre class="p-3 rounded-[2px] bg-[#030812]/80 border border-[#52a0f2]/30 text-xs font-mono text-[#a4d6ff] overflow-x-auto max-h-80 leading-relaxed select-text">${esc(JSON.stringify(probePayload, null, 2))}</pre>`
        }
      </div>
    </div>
  `;

  setStageDelegation(stage, {
    onClick: (_e, target) => {
      if (target.closest('#rerun-probe-btn')) {
        void ctx.refreshEngineProbe(false);
        return;
      }
      if (target.closest('#mods-refresh-btn')) {
        void ctx.refreshLocalCatalogs();
        return;
      }
      if (target.closest('#toggle-raw-probe')) {
        state.engine.showRawProbe = !state.engine.showRawProbe;
        ctx.renderAll();
        return;
      }
      const modBtn = target.closest<HTMLButtonElement>('[data-select-mod]');
      if (modBtn) {
        state.user.activeMod = modBtn.dataset.selectMod || null;
        if (state.user.activeMod && ctx.isQuickMatchQueued()) {
          ctx.leaveQuickMatchQueueIfActive(true);
        }
        state.engine.liveProbeJson = null;
        state.campaign.search = '';
        void persistConfig();
        ctx.renderAll();
        void ctx.refreshEngineProbe(false);
      }
    },
  });
}
