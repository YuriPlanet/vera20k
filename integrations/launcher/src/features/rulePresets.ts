import type { SkirmishPreset } from '../backend/tauriBridge';
import { persistConfig } from '../state/persistence';
import { currentDefaults, isSpeed, skirmishSpeed } from '../state/matchDefaults';
import { esc, state, tr } from '../state/store';
import { offlineSpeedLabel } from '../ui/matchChoices';
import { playText as t } from './playText';
import { BUILTIN_SKIRMISH_PRESETS, DEFAULT_SKIRMISH_RULES, applyPresetToSkirmish, createPresetFromSkirmish } from './presets';

/** Keep the same team transition for the mode picker and a preset. */
export function alignSkirmishTeams() {
  const sk = state.skirmish;
  if (sk.gameMode === 2) {
    sk.teamsCount = 0;
    sk.seats.forEach(seat => { seat.team = -1; });
  } else if (sk.teamsCount === 0 && sk.seats.every(seat => seat.team < 0)) {
    sk.teamsCount = 2;
    sk.seats.forEach((seat, index) => { seat.team = index % 2; });
  }
}

function describe(rules: SkirmishPreset) {
  return [
    tr().gameModes[rules.gameMode], offlineSpeedLabel(rules.gameSpeed),
    '$' + rules.credits.toLocaleString(state.lang), rules.unitCount + ' ' + tr().engineUi.unitsLabel,
    rules.superweapons ? tr().room.optSuperweapons : t('noSw'),
  ].filter(Boolean).join(' · ');
}

export function openRulePresets(modes: number[], render: () => void, setOriginalAi: (enabled: boolean) => Promise<void>) {
  const dialog = document.createElement('dialog');
  dialog.className = 'rule-presets floating-glass';
  dialog.setAttribute('aria-labelledby', 'preset-title');
  const current = (name: string) => createPresetFromSkirmish(name, { ...state.skirmish, gameSpeed: skirmishSpeed() });
  const defaults = { ...DEFAULT_SKIRMISH_RULES, gameMode: modes.includes(1) ? 1 : modes[0] };
  const names = [t('competitive'), t('chaos'), t('noSw')];
  let removing = -1;

  function draw() {
    const choices = [...BUILTIN_SKIRMISH_PRESETS, ...state.skirmishPresets];
    const count = BUILTIN_SKIRMISH_PRESETS.length;
    dialog.innerHTML = `
      <header><h2 id="preset-title">${esc(tr().nav.skirmish)} · ${esc(t('presets'))}</h2>
      <button type="button" class="mode-link" data-dismiss aria-label="${esc(tr().modals.close)}">✕</button></header>
      <section>${choices.map((p, index) => {
        const name = names[index] ?? p.name;
        const custom = index >= count;
        return `<div class="rule-choice">
          <button type="button" data-choose="${index}" ${!modes.includes(p.gameMode) || !isSpeed(p.gameSpeed) ? 'disabled' : ''}>
            <strong>${esc(name)}</strong><small>${esc(describe(p))}</small>
          </button>
          ${custom ? `<button class="mode-link" type="button" data-delete="${index}" aria-label="${esc(t('remove') + ' ' + name)}">
            ${esc(t('remove'))}${removing === index ? '?' : ''}
          </button>` : ''}
        </div>`;
      }).join('')}</section>
      <form>
        <label for="preset-name">${esc(t('yourRules'))}</label>
        <small>${esc(describe(current('')))}</small>
        <small>${esc(t('presetScope'))}</small>
        <div><input id="preset-name" class="sc-input" maxlength="40" required placeholder="${esc(t('name'))}" />
        <button class="btn-cobalt" type="submit">${esc(t('save'))}</button></div>
      </form>
      <footer><button class="mode-link" type="button" data-defaults>↺ ${esc(t('restore'))}</button>
      <button type="button" class="btn-steel" data-dismiss>${esc(tr().modals.close)}</button></footer>`;
  }
  dialog.onclose = () => {
    dialog.remove();
    document.getElementById('sk-presets')?.focus();
  };
  dialog.addEventListener('keydown', e => e.stopPropagation());
  dialog.onclick = event => {
    const button = (event.target as Element).closest('button');
    if (!button || button.disabled) return;
    if (button.hasAttribute('data-dismiss')) return dialog.close();
    if (button.dataset.delete !== undefined) {
      const index = Number(button.dataset.delete);
      if (removing === index) {
        state.skirmishPresets.splice(index - BUILTIN_SKIRMISH_PRESETS.length, 1);
        removing = -1;
        void persistConfig();
      } else removing = index;
      draw();
      return;
    }
    const reset = button.hasAttribute('data-defaults');
    if (!reset && button.dataset.choose === undefined) return;
    const preset = reset ? defaults :
      [...BUILTIN_SKIRMISH_PRESETS, ...state.skirmishPresets][Number(button.dataset.choose)];
    const previousMode = state.skirmish.gameMode;
    applyPresetToSkirmish(state.skirmish, preset);
    if (previousMode !== preset.gameMode) alignSkirmishTeams();
    if (reset) {
      state.skirmish.cheats = false;
      if (currentDefaults()?.originalAi) void setOriginalAi(false);
    }
    void persistConfig();
    dialog.close();
    render();
  };
  const matchByName = (name: string) => state.skirmishPresets.findIndex(
    p => p.name.trim().toLocaleLowerCase(state.lang) === name.trim().toLocaleLowerCase(state.lang),
  );
  dialog.oninput = () => {
    const name = dialog.querySelector<HTMLInputElement>('#preset-name')!.value;
    dialog.querySelector<HTMLButtonElement>('[type=submit]')!.textContent =
      t(matchByName(name) < 0 ? 'save' : 'replace');
  };
  dialog.onsubmit = e => {
    e.preventDefault();
    const input = dialog.querySelector<HTMLInputElement>('#preset-name')!;
    const name = input.value.trim();
    if (!name) return input.focus();
    const existing = matchByName(name);
    if (existing >= 0) state.skirmishPresets.splice(existing, 1);
    state.skirmishPresets.unshift(current(name));
    removing = -1;
    void persistConfig();
    draw();
    dialog.querySelector<HTMLButtonElement>('[data-choose="' + BUILTIN_SKIRMISH_PRESETS.length + '"]')?.focus();
  };
  draw();
  document.body.append(dialog);
  dialog.showModal();
}
