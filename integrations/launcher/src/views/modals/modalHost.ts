import { stopRunningEngine } from '../../backend/tauriBridge';
import { closeColorPickerMenu } from '../../features/colorPicker';
import { closeCustomSelectMenu } from '../../features/customSelect';
import { L, state, tr } from '../../state/store';
import { previewRuntime } from '../../ui/mapPreviews';
import { closeLangMenu } from '../chrome';

export interface ModalHostHooks {
  onCloseCreditsIfOpen: () => void;
  onRequestRenderAll: () => void;
}

let modalHooks: ModalHostHooks = {
  onCloseCreditsIfOpen: () => {},
  onRequestRenderAll: () => {},
};

export function registerModalHostHooks(hooks: ModalHostHooks): void {
  modalHooks = hooks;
}

let modalGeneration = 0;
let activeModalRefresh: (() => void) | null = null;
let activeModalCleanup: (() => void) | null = null;

export function setActiveModalCleanup(cleanup: (() => void) | null): void {
  activeModalCleanup = cleanup;
}

export function runAndClearActiveModalCleanup(): void {
  activeModalCleanup?.();
  activeModalCleanup = null;
}

export function refreshActiveModal(): void {
  activeModalRefresh?.();
}

export function isModalOpen(): boolean {
  const root = document.getElementById('modal-root');
  return Boolean(root && !root.classList.contains('hidden'));
}

export function createModalSession(): {
  open: (html: string, onRefresh?: () => void) => HTMLElement;
  isActive: () => boolean;
} {
  let ownedGen = -1;
  return {
    open: (html: string, onRefresh?: () => void) => {
      const root = openModal(html);
      ownedGen = modalGeneration;
      activeModalRefresh = onRefresh ?? null;
      return root;
    },
    isActive: () => ownedGen === modalGeneration && isModalOpen(),
  };
}

export function openModal(html: string): HTMLElement {
  closeLangMenu();
  closeColorPickerMenu();
  closeCustomSelectMenu();
  modalHooks.onCloseCreditsIfOpen();
  activeModalCleanup?.();
  activeModalCleanup = null;
  modalGeneration += 1;
  activeModalRefresh = null;
  const root = document.getElementById('modal-root')!;
  root.innerHTML = html;
  root.classList.remove('hidden');
  root.onclick = (e) => {
    if (e.target === root) closeModal();
  };
  return root;
}

export function closeModal(): void {
  closeLangMenu();
  closeColorPickerMenu();
  closeCustomSelectMenu();
  activeModalCleanup?.();
  activeModalCleanup = null;
  modalGeneration += 1;
  activeModalRefresh = null;
  const root = document.getElementById('modal-root');
  if (!root) return;
  root.classList.add('hidden');
  root.innerHTML = '';
  if (previewRuntime.pendingStageRenderAfterModal) {
    previewRuntime.pendingStageRenderAfterModal = false;
    modalHooks.onRequestRenderAll();
  }
}

export function renderLaunchOverlay(): void {
  const overlay = document.getElementById('launch-transition-overlay');
  if (!overlay) return;
  const eu = tr().engineUi;
  const show =
    state.engine.previewOverlay ||
    (Boolean(state.engine.running) &&
      state.engine.handoffPhase !== 'hidden' &&
      state.engine.handoffPhase !== 'dismissed');

  overlay.classList.toggle('hidden', !show);
  if (!show) return;

  const titleEl = document.getElementById('launch-overlay-title');
  const labelEl = document.getElementById('launch-overlay-label');
  const statusEl = document.getElementById('launch-overlay-status');
  const cancelBtn = document.getElementById('launch-overlay-cancel');

  if (titleEl) titleEl.textContent = eu.launchingTitle;
  if (labelEl) {
    labelEl.textContent =
      state.engine.running?.label ||
      L(
        'Skirmish: Heck Freezes Over (VERA20K -SPAWN)',
        '遭遇战：冰天雪地 (VERA20K -SPAWN)',
        'Gefecht: Die Hölle friert zu (VERA20K -SPAWN)',
        'ศึกประลอง: Heck Freezes Over (VERA20K -SPAWN)',
        'Giao tranh: Heck Freezes Over (VERA20K -SPAWN)'
      );
  }
  if (statusEl) {
    statusEl.textContent =
      state.engine.handoffPhase === 'starting' ? eu.launchingSub : eu.launchingHandoff;
  }
  if (cancelBtn) {
    cancelBtn.textContent = eu.cancelLaunchBtn;
    cancelBtn.onclick = () => {
      if (state.engine.previewOverlay) {
        state.engine.previewOverlay = false;
        renderLaunchOverlay();
        return;
      }
      void stopRunningEngine();
    };
  }
}
