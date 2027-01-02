import { gameProgramStatus } from '../state/gameProgram';
import { gameText } from '../features/gameOptionsText';
import { playText as t } from '../features/playText';
import {
  gameFilesReady, renderPreflightBannerHtml, wirePreflightBanner, type PreflightBannerHandlers,
  type PreflightEngineSnapshot,
} from '../features/preflight';
import { esc, state, tr } from '../state/store';
import { setStageDelegation } from '../ui/dom';
import { isTauriRuntime } from '../backend/tauriBridge';

interface HomeActions {
  setTopSection(section: string, page?: string): void;
  options(): void;
  commands(): void;
  openGameMenu?: () => void;
}

export function renderHome(stage: HTMLElement, install: PreflightEngineSnapshot, setup: PreflightBannerHandlers, actions: HomeActions) {
  const ready = gameProgramStatus(install) === 'ready' && gameFilesReady(install);
  const modes = [
    ['campaign', tr().nav.campaign, t('missions'), 'missions/all01umd'],
    ['skirmish', tr().nav.skirmish, t('computer'), 'theaters/desert'],
    ['multiplayer', tr().nav.multiplayer, t('online'), 'theaters/snow'],
  ];
  const mac = navigator.platform.startsWith('Mac');
  stage.innerHTML = `<div class="play-home" data-scroll-key="play-home">
    <div class="home-content">
      <header>
        <h1 class="title-glow">${esc(t('play'))}</h1>
        ${ready ? `<button class="home-ready" data-go="setup"><span>✓</span> ${esc(t('ready'))}</button>` : ''}
      </header>
      ${renderPreflightBannerHtml(state.lang, install, isTauriRuntime(), false)}
      <nav class="play-modes">
        ${modes.map(([id, name, hint, art]) => `<button data-go="${id}">
          <img alt="" src="/assets/campaign/${art}.webp" />
          <span><strong>${esc(name)}</strong><small>${esc(hint)}</small></span>
          <b aria-hidden="true">›</b>
        </button>`).join('')}
      </nav>
      <footer>
        <button data-go="options">${esc(gameText(state.lang, 'Game Options'))}</button>
        <button data-go="maps">${esc(tr().subNav.maps)}</button>
        <button data-go="mods">${esc(t('mods'))}</button>
        <button data-go="replays">${esc(tr().nav.replays)}</button>
        ${actions.openGameMenu ? `<button data-go="classic">${esc(t('openMenu'))}</button>` : ''}
        <button data-go="commands">${esc(t('shortcuts'))}<kbd>${mac ? '⌘ K' : 'Ctrl K'}</kbd></button>
      </footer>
    </div>
  </div>`;
  wirePreflightBanner(stage, setup);
  setStageDelegation(stage, {
    onClick: (_, target) => {
      const go = target.closest<HTMLElement>('[data-go]')?.dataset.go;
      if (!go) return;
      if (go === 'options') return actions.options();
      if (go === 'commands') return actions.commands();
      if (go === 'classic') return actions.openGameMenu?.();
      if (go === 'setup') return setup.onOpenSettings();
      if (go === 'maps' || go === 'mods') return actions.setTopSection('library', go);
      actions.setTopSection(go);
    },
  });
}
