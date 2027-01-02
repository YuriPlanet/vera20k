import { importMod, isTauriRuntime, openInFileManager } from '../backend/tauriBridge';
import { playText as text } from '../features/playText';
import { L, esc, state, tr } from '../state/store';
import { setStageDelegation, shortVersionLabel, showToast } from '../ui/dom';

export interface ModsViewContext {
  setTopSection: (id: string) => void;
  openSetup: () => void;
  renderAll: () => void;
  selectMod: (folder: string | null) => Promise<void>;
  canChangeMod: () => boolean;
  openGameMenu: () => Promise<void>;
  refreshEngineProbe: (silent?: boolean) => Promise<void>;
  refreshMods: () => Promise<void>;
}

export function modPickerHtml(): string {
  const mods = state.localMods?.mods || [];
  const active = state.user.activeMod;
  const busy = state.engine.checkingMod !== undefined || state.engine.importingMod;
  return `<div class="play-mod-picker">
    <button type="button" class="mode-link" data-manage-mods title="${esc(text('manageMods'))}">${esc(text('mods'))}</button>
    <select id="play-mod" aria-label="${esc(text('mods'))}" class="inline-select h-8 pl-2 text-xs font-semibold text-white cursor-pointer" ${busy ? 'disabled' : ''}>
      <option value="" ${!active ? 'selected' : ''}>${esc(tr().engineUi.stockYrName)}</option>
      ${active && !mods.some(m => m.folder === active) ? `<option selected disabled>${esc(active)} · ${esc(text('missing'))}</option>` : ''}
      ${mods.map(m => `<option value="${esc(m.folder)}" ${active === m.folder ? 'selected' : ''}>${esc(m.title)}${m.version ? ' · ' + esc(m.version) : ''}</option>`).join('')}
      <option value="/manage">＋ ${esc(text('manageMods'))}…</option>
    </select>
    ${busy ? `<span role="status">${esc(text('check'))}</span>` : ''}
  </div>`;
}

export function bindModPicker(
  stage: HTMLElement,
  selectMod: ModsViewContext['selectMod'],
  manage: () => void,
  canChange: boolean
): void {
  const picker = stage.querySelector<HTMLSelectElement>('#play-mod');
  if (!picker) return;
  stage.querySelector('[data-manage-mods]')?.addEventListener('click', manage);
  picker.disabled ||= !canChange;
  picker.addEventListener('change', () => {
    if (picker.value === '/manage') manage();
    else void selectMod(picker.value || null);
  });
}

async function addMod(directory: boolean, ctx: ModsViewContext): Promise<void> {
  if (state.engine.importingMod || !ctx.canChangeMod()) return;
  const bin = state.engine.veraBin;
  state.engine.importingMod = true;
  ctx.renderAll();
  try {
    const folder = await importMod(bin, directory);
    if (!folder || state.engine.veraBin !== bin) return;
    await ctx.refreshMods();
    if (state.engine.veraBin === bin) await ctx.selectMod(folder);
  } catch (err) {
    showToast(String(err), 'warning');
  } finally {
    state.engine.importingMod = false;
    ctx.renderAll();
  }
}

export function renderModsProbe(stage: HTMLElement, ctx: ModsViewContext): void {
  const t = tr().library;
  const eu = tr().engineUi;
  const probe = state.engine.liveProbeJson;
  const modCat = state.localMods;
  const active = modCat?.mods.find(m => m.folder === state.user.activeMod)?.title
    || state.user.activeMod || eu.stockYrName;
  const files = probe?.rules_parts?.files || [];
  const inTauri = isTauriRuntime();
  const checking = state.engine.checkingMod;
  const busy = checking !== undefined || state.engine.importingMod;
  const locked = busy || !ctx.canChangeMod() ? 'disabled' : '';
  const failed = state.user.activeMod && state.engine.modError;

  const sampleProbe = {
    version: state.engine.versionStr || 'preview',
    rules_digest: 'aaae22037c9e41ec',
    mod: state.user.activeMod,
    shared_starts: true,
    generate_map: true,
  };
  const probePayload = probe || (inTauri ? null : sampleProbe);
  const probeTagClass = probe
    ? 'bg-[#0e3622] text-[#5ef0a2]'
    : inTauri
      ? state.engine.probing
        ? 'bg-[#0e2340] text-[#84b8ee]'
        : !state.engine.veraBin
          ? 'bg-[#3b2508] text-[#fbbf24]'
          : 'bg-[#101c30] text-[#8eb4dc]'
      : 'bg-[#0e2340] text-[#84b8ee]';
  const probeTagText = probe
    ? t.probeLiveTag
    : inTauri
      ? state.engine.probing
        ? text('check')
        : !state.engine.veraBin
          ? L('NOT CONFIGURED', '未配置引擎', 'NICHT KONFIGURIERT', 'ยังไม่ได้ตั้งค่า', 'CHƯA CẤU HÌNH')
          : L('Not checked', '尚未检查', 'Noch nicht geprüft', 'ยังไม่ตรวจสอบ', 'Chưa kiểm tra')
      : t.probeDemoTag;
  const emptyTauriProbeMessage = state.engine.probing
    ? L(
        'Checking the active game rules…',
        '正在运行 vera20k --probe 检测当前规则集…',
        'vera20k --probe wird ausgeführt, um das aktive Regelwerk zu prüfen…',
        'กำลังรัน vera20k --probe เพื่อตรวจสอบชุดกฎปัจจุบัน…',
        'Đang chạy vera20k --probe để kiểm tra bộ luật hiện tại…'
      )
    : !state.engine.veraBin
      ? L(
          'Configure your VERA20k executable in Settings to inspect live rules and mod compatibility.',
          '请在设置中配置 VERA20k 可执行文件以查看实时规则和模组兼容性。',
          'Konfiguriere deine VERA20k-Programmdatei in den Einstellungen, um Live-Regeln und Mod-Kompatibilität zu prüfen.',
          'ตั้งค่าไฟล์โปรแกรม VERA20k ในการตั้งค่าเพื่อตรวจสอบกฎจริงและความเข้ากันได้ของม็อด',
          'Cấu hình tệp thực thi VERA20k trong Cài đặt để kiểm tra luật trực tiếp và khả năng tương thích mod.'
        )
      : L(
          'Select Check rules to verify the current game files.',
          '尚无实时探测数据。请点击“重新探测”以检测当前规则集。',
          'Noch keine Live-Probe-Ausgabe vorhanden. Klicke auf „Probe neu ausführen“, um das aktive Regelwerk zu prüfen.',
          'ยังไม่มีผลลัพธ์จาก probe จริง คลิกตรวจสอบใหม่เพื่อดูชุดกฎปัจจุบัน',
          'Chưa có kết quả probe trực tiếp. Nhấp Chạy lại Probe để kiểm tra bộ luật hiện tại.'
        );

  stage.innerHTML = `
    <div class="shrink-0 mb-3 flex items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.modsTitle)}</h1>
      <div class="flex items-center gap-2">
        <button id="mods-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs uppercase cursor-pointer">${esc(eu.refreshBtn)}</button>
        <button id="rerun-probe-btn" data-size-label="${esc(text('checkRules'))}" ${state.engine.probing ? 'disabled' : ''} class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-semibold uppercase cursor-pointer stable-label-btn ${state.engine.probing ? 'opacity-65 cursor-wait' : ''}"><span>${state.engine.probing ? '…' : esc(text('checkRules'))}</span></button>
      </div>
    </div>
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5 flex-1 min-h-0 lg:max-h-[860px]">
      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-2.5 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <div class="mods-controls">
          <span>${esc(text('chooseMod'))}</span>
          ${modCat?.modsDir ? `<button id="mods-open" class="mode-link">${esc(text('openMods'))} ↗</button>` : ''}
        </div>
        ${inTauri ? `<div class="flex flex-wrap items-center gap-2 pb-1">
          <button id="mods-add-folder" class="btn-cobalt mode-presets" ${locked}>＋ ${esc(text('addFolder'))}</button>
          <button id="mods-add-zip" class="btn-steel mode-presets" ${locked}>＋ ${esc(text('addZip'))}</button>
          ${busy ? `<span role="status" class="text-sm text-[#94c8fa]">${esc(text('check'))}</span>` : ''}
        </div>` : ''}
        <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${!state.user.activeMod ? 'border-[#64beff]' : ''}">
          <div class="space-y-1">
            <div class="font-bold text-sm text-white">${esc(eu.stockYrName)}</div>
            <p class="text-xs text-[#98bce4]">${esc(eu.stockYrDesc)}</p>
          </div>
          <button data-select-mod="" ${locked} class="${!state.user.activeMod ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(checking === null ? text('check') : !state.user.activeMod ? t.activeBtn : t.selectBtn)}</button>
        </div>

        ${
          modCat && state.user.activeMod && !modCat.available
            ? `<div class="recessed-panel rounded-[3px] p-3 text-xs text-[#fcd34d] space-y-1">
                <div>${esc(eu.modsUnavailable)}</div>
                <div class="font-mono text-[11px] text-[#9ec4ea] break-all">${esc(modCat.modsDir)}</div>
              </div>`
            : modCat && !state.user.activeMod && !modCat.mods.length
              ? `<p class="text-xs text-[#9ec4ea]">${esc(text('noMods'))}</p>`
              : ''
        }

        ${(modCat?.mods || [])
          .map((mod) => {
            const active = state.user.activeMod === mod.folder && !failed;
            return `
            <div class="recessed-panel rounded-[3px] p-3.5 flex items-start justify-between gap-3 ${active ? 'border-[#64beff]' : ''}">
              <div class="space-y-1 min-w-0">
                <div class="flex items-center gap-2 flex-wrap">
                  <span class="font-bold text-sm text-white">${esc(mod.title)}</span>
                  ${mod.version ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#0e2340] text-[#94c8fa]">${esc(mod.version)}</span>` : ''}
                  ${mod.requiresAres ? `<span class="px-1.5 py-0.5 rounded-[2px] text-xs font-mono bg-[#2a183b] text-[#d8b4fe]">Ares</span>` : ''}
                </div>
                ${mod.description ? `<p class="text-xs text-[#98bce4]">${esc(mod.description)}</p>` : ''}
                ${mod.path ? `<div class="text-xs font-mono text-[#769ec8] truncate">${esc(mod.folder)}</div>` : ''}
              </div>
              <button data-select-mod="${esc(mod.folder)}" ${locked} class="${active ? 'btn-steel !text-[#5ef0a2] !border-[#35e285]/50' : 'btn-cobalt'} h-8 px-4 rounded-[2px] text-xs font-semibold uppercase cursor-pointer shrink-0">${esc(checking === mod.folder ? text('check') : active ? t.activeBtn : t.selectBtn)}</button>
            </div>
          `;
          })
          .join('')}
      </div>

      <div class="lg:col-span-6 floating-glass rounded-[4px] p-4 space-y-3 min-h-[260px] lg:min-h-0 lg:h-full overflow-y-auto">
        <section class="mod-play">
          <small>${esc(text(failed ? 'checkFailed' : 'active'))}</small>
          <h2>${esc(active)}</h2>
          ${failed ? `<p role="alert" class="text-sm text-[#fcd34d] break-words">${esc(failed)}</p>` : ''}
          <div class="mods-controls">
            ${inTauri && (!state.engine.veraBin || !state.engine.ra2Valid)
              ? `<button class="btn-amber mode-presets" id="mods-setup">${esc(text('setup'))}</button>`
              : `<button class="btn-cobalt mode-presets" data-mod-go="campaign">${esc(tr().nav.campaign)} →</button>
                 <button class="btn-cobalt mode-presets" data-mod-go="skirmish">${esc(tr().nav.skirmish)} →</button>
                 <button class="btn-steel mode-presets" id="mods-play" ${locked}>${esc(text('openMenu'))} →</button>`}
          </div>
        </section>
        <details class="settings-extra mod-files" ${state.engine.showRawProbe || !probe ? 'open' : ''}>
          <summary>${esc(text('fileDetails'))} <span id="mods-probe-tag" class="font-mono ${probeTagClass}">${esc(probeTagText)}</span></summary>
            ${probe?.rules_digest ? `<div class="text-xs font-mono text-[#769ec8]">digest ${esc(probe.rules_digest.slice(0, 16))} · ${esc(shortVersionLabel())}</div>` : ''}
        <div class="mods-controls">
          <span class="font-semibold text-[#98ceff]">${esc(eu.rulesBreakdownTitle)}</span>
          ${probePayload ? `<button id="toggle-raw-probe" class="btn-steel mode-presets">${esc(eu.rawProbeToggle)}</button>` : ''}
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
            : probePayload
              ? `<pre class="p-3 rounded-[2px] bg-[#030812]/80 border border-[#52a0f2]/30 text-xs font-mono text-[#a4d6ff] overflow-x-auto max-h-80 leading-relaxed select-text">${esc(JSON.stringify(probePayload, null, 2))}</pre>`
              : `<div id="mods-probe-empty" class="recessed-panel rounded-[3px] p-4 text-xs text-[#98bce4] leading-relaxed">${esc(emptyTauriProbeMessage)}</div>`
        }
        </details>
      </div>
    </div>
  `;

  setStageDelegation(stage, {
    onClick: (_e, target) => {
      const go = target.closest<HTMLButtonElement>('[data-mod-go]')?.dataset.modGo;
      if (go) return ctx.setTopSection(go);
      if (target.closest('#mods-play')) return void ctx.openGameMenu();
      if (target.closest('#mods-add-folder')) return void addMod(true, ctx);
      if (target.closest('#mods-add-zip')) return void addMod(false, ctx);
      if (target.closest('#mods-setup')) return ctx.openSetup();
      if (target.closest('#mods-open') && modCat?.modsDir) {
        void openInFileManager(modCat.modsDir, true)
          .catch(error => showToast(String(error), 'warning'));
        return;
      }
      if (target.closest('#rerun-probe-btn')) {
        void ctx.refreshEngineProbe(false);
        return;
      }
      if (target.closest('#mods-refresh-btn')) {
        void ctx.refreshMods();
        return;
      }
      if (target.closest('#toggle-raw-probe')) {
        state.engine.showRawProbe = !state.engine.showRawProbe;
        ctx.renderAll();
        const details = stage.querySelector<HTMLDetailsElement>('.mod-files');
        if (details) details.open = true;
        return;
      }
      const modBtn = target.closest<HTMLButtonElement>('[data-select-mod]');
      if (modBtn) {
        void ctx.selectMod(modBtn.dataset.selectMod || null);
      }
    },
  });
}
