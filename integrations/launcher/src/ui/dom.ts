import type { BackdropMode } from '../earth/spinningEarth';
import { renderRankBadgeSvg } from '../features/rankBadges';
import { esc, state } from '../state/store';

export { esc };

/**
 * Root font size at 100% UI scale: 1.3 × the 16px browser default.
 */
export const UI_SCALE_BASE_FONT_PX = 20.8;

// Measure the usable webview in CSS pixels. A window can be large on
// either axis alone, so keep enough room for both columns and the footer.
export function launcherViewportScale(width: number, height: number): number {
  return Math.max(1, Math.min(width / 1680, height / 1000));
}

export function syncLauncherViewport(): void {
  const scale = launcherViewportScale(window.innerWidth, window.innerHeight);
  document.documentElement.style.setProperty('--viewport-scale', String(scale));
}

export interface StageDelegatedHandlers {
  onClick?: (e: MouseEvent, target: HTMLElement) => void;
  onDblClick?: (e: MouseEvent, target: HTMLElement) => void;
  onChange?: (e: Event, target: HTMLElement) => void;
  onInput?: (e: Event, target: HTMLElement) => void;
  onContextMenu?: (e: MouseEvent, target: HTMLElement) => void;
}

const stageDelegationMap = new WeakMap<HTMLElement, StageDelegatedHandlers>();

/**
 * Normalizes a DOM `EventTarget` (`Element`, `SVGElement`, or WebKit `Text` node)
 * into its nearest `HTMLElement` / `Element` so `.closest(...)` is always safe.
 */
export function resolveEventElement(raw: EventTarget | null): HTMLElement | null {
  if (raw instanceof Element) return raw as HTMLElement;
  if (raw && typeof (raw as Node).parentElement === 'object') {
    return (raw as Node).parentElement;
  }
  return null;
}

/**
 * Installs a single set of delegated event listeners (`click`, capture-phase `change`
 * and `input`, plus `contextmenu`) on a stage/container element and swaps the active
 * view's handler table in O(1) without accumulating listeners across tab switches or re-renders.
 */
export function setStageDelegation(
  container: HTMLElement,
  handlers: StageDelegatedHandlers
): void {
  const alreadyBound = stageDelegationMap.has(container);
  stageDelegationMap.set(container, handlers);
  if (alreadyBound) return;

  container.addEventListener('click', (e) => {
    const h = stageDelegationMap.get(container)?.onClick;
    if (!h) return;
    const t = resolveEventElement(e.target);
    if (t) h(e, t);
  });
  container.addEventListener('dblclick', (e) => {
    const h = stageDelegationMap.get(container)?.onDblClick;
    if (!h) return;
    const t = resolveEventElement(e.target);
    if (t) h(e, t);
  });
  container.addEventListener(
    'change',
    (e) => {
      const h = stageDelegationMap.get(container)?.onChange;
      if (!h) return;
      const t = resolveEventElement(e.target);
      if (t) h(e, t);
    },
    true
  );
  container.addEventListener(
    'input',
    (e) => {
      const h = stageDelegationMap.get(container)?.onInput;
      if (!h) return;
      const t = resolveEventElement(e.target);
      if (t) h(e, t);
    },
    true
  );
  container.addEventListener('contextmenu', (e) => {
    const h = stageDelegationMap.get(container)?.onContextMenu;
    if (!h) return;
    const t = resolveEventElement(e.target);
    if (t) h(e, t);
  });
}

/**
 * Ensures delegated event listeners on a stable DOM container element (`#main-stage`,
 * `#primary-nav`, `#sub-nav`, `#chat-messages`, `#social-list`, etc.) are attached
 * once per DOM node instance—never duplicated across re-renders, while still
 * cleanly binding if tests replace `document.body.innerHTML`.
 */
export function wireOncePerElement<T extends Element>(
  el: T,
  wiredSet: WeakSet<Element>,
  setup: (container: T) => void
): void {
  if (wiredSet.has(el)) return;
  wiredSet.add(el);
  setup(el);
}

/**
 * Preserves any active text `<input>` selection/cursor position across a structural
 * DOM swap that recreates an input sharing the same `id`.
 */
export function preserveFocusedInputSelection(run: () => void): void {
  const activeEl = document.activeElement as HTMLInputElement | null;
  const focusedId = activeEl && activeEl.tagName === 'INPUT' && activeEl.id ? activeEl.id : null;
  const selStart = focusedId ? activeEl?.selectionStart : null;
  const selEnd = focusedId ? activeEl?.selectionEnd : null;

  run();

  if (focusedId) {
    const el = document.getElementById(focusedId) as HTMLInputElement | null;
    if (el) {
      el.focus({ preventScroll: true });
      if (selStart != null && selEnd != null) el.setSelectionRange(selStart, selEnd);
    }
  }
}

export interface ScrollSnapshot {
  rootTop: number;
  rootLeft: number;
  byId: Map<string, { top: number; left: number }>;
  byKey: Map<string, { top: number; left: number }>;
  byIndex: Map<number, { top: number; left: number }>;
}

const SCROLLABLE_SELECTOR = '[data-scroll-key], .overflow-y-auto, .overflow-auto';

export function snapshotScrollPositions(root: HTMLElement): ScrollSnapshot {
  const byId = new Map<string, { top: number; left: number }>();
  const byKey = new Map<string, { top: number; left: number }>();
  const byIndex = new Map<number, { top: number; left: number }>();
  const nodes = root.querySelectorAll<HTMLElement>(SCROLLABLE_SELECTOR);
  nodes.forEach((el, idx) => {
    const top = el.scrollTop;
    const left = el.scrollLeft;
    if (top <= 0 && left <= 0) return;
    if (el.id) byId.set(el.id, { top, left });
    if (el.dataset.scrollKey) byKey.set(el.dataset.scrollKey, { top, left });
    if (!el.id && !el.dataset.scrollKey) byIndex.set(idx, { top, left });
  });
  return {
    rootTop: root.scrollTop,
    rootLeft: root.scrollLeft,
    byId,
    byKey,
    byIndex,
  };
}

export function restoreScrollPositions(root: HTMLElement, snap: ScrollSnapshot): void {
  if (snap.rootTop > 0) root.scrollTop = snap.rootTop;
  if (snap.rootLeft > 0) root.scrollLeft = snap.rootLeft;
  if (snap.byId.size === 0 && snap.byKey.size === 0 && snap.byIndex.size === 0) return;
  const nodes = root.querySelectorAll<HTMLElement>(SCROLLABLE_SELECTOR);
  nodes.forEach((el, idx) => {
    const saved =
      el.id || el.dataset.scrollKey
        ? (el.id ? snap.byId.get(el.id) : undefined) ??
          (el.dataset.scrollKey ? snap.byKey.get(el.dataset.scrollKey) : undefined)
        : snap.byIndex.get(idx);
    if (!saved) return;
    if (saved.top > 0) el.scrollTop = saved.top;
    if (saved.left > 0) el.scrollLeft = saved.left;
  });
}

export function normalizeUiScale(raw: number | undefined): number {
  const allowed = [90, 100, 110, 120];
  const val = typeof raw === 'number' && Number.isFinite(raw) ? raw : 100;
  return allowed.reduce((best, cand) => (Math.abs(cand - val) < Math.abs(best - val) ? cand : best), 100);
}

export function normalizeBackdropMode(raw: string | undefined): BackdropMode {
  if (raw === 'low-power' || raw === 'static') return raw;
  return 'full';
}

export function applyUiScale(scale: number): void {
  const clamped = normalizeUiScale(scale);
  state.engine.uiScale = clamped;
  document.documentElement.style.setProperty('--ui-scale', String(clamped / 100));
  // Multiply before dividing so the sizes stay round (18.72px … 24.96px).
  document.documentElement.style.fontSize = `${(clamped * UI_SCALE_BASE_FONT_PX) / 100}px`;
}

export function normalizePathForCompare(p: string | null | undefined): string {
  return (p || '').trim().replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

export function joinSubdirPath(base: string, sub: string): string {
  const sep = base.includes('\\') && !base.includes('/') ? '\\' : '/';
  return base.endsWith('/') || base.endsWith('\\') ? `${base}${sub}` : `${base}${sep}${sub}`;
}

export function formatTimeFromEpoch(sec?: number): string {
  const d = typeof sec === 'number' && sec > 0 ? new Date(sec * 1000) : new Date();
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

export function formatElapsedFromEpoch(sec?: number): string {
  if (typeof sec !== 'number' || sec <= 0) return '00:00';
  const diff = Math.max(0, Math.floor(Date.now() / 1000 - sec));
  const mins = Math.floor(diff / 60);
  const rem = diff % 60;
  return `${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatEpochShort(ms: number): string {
  if (!ms) return '';
  const d = new Date(ms);
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  const hh = String(d.getHours()).padStart(2, '0');
  const mi = String(d.getMinutes()).padStart(2, '0');
  return `${mm}-${dd} ${hh}:${mi}`;
}

export function shortVersionLabel(): string {
  const pkg = state.engine.liveProbeJson?.build_identity?.package_version;
  const commit = state.engine.liveProbeJson?.build_identity?.commit;
  if (pkg) return commit ? `v${pkg} (${commit.slice(0, 7)})` : `v${pkg}`;
  if (state.engine.versionStr) {
    const [ver] = state.engine.versionStr.split(':');
    return `v${ver}`;
  }
  return 'VERA20K ✓';
}

export function pickLongestLabel(...labels: string[]): string {
  return labels.reduce((best, cur) => (cur.length > best.length ? cur : best), '');
}

export function isLightHexColor(hex: string): boolean {
  const clean = hex.replace(/^#/, '');
  if (clean.length !== 6) return false;
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return 0.299 * r + 0.587 * g + 0.114 * b > 148;
}

export function showToast(msg: string, tone: 'info' | 'success' | 'warning' = 'info'): void {
  const root = document.getElementById('toast-root');
  if (!root) return;
  const el = document.createElement('div');
  const border = tone === 'success' ? '#36e388' : tone === 'warning' ? '#f59e0b' : '#5cb8ff';
  el.className =
    'glass-modal px-4 py-2 rounded-[3px] text-xs font-medium text-white flex items-center gap-2 pointer-events-auto transition-opacity duration-200';
  el.style.borderColor = border;
  el.innerHTML = `<span class="w-2 h-2 rounded-full shrink-0" style="background:${border}; box-shadow: 0 0 8px ${border};"></span><span>${esc(msg)}</span>`;
  root.appendChild(el);
  setTimeout(() => {
    el.style.opacity = '0';
    setTimeout(() => el.remove(), 220);
  }, 2800);
}

export function rankChevronSvg(badge: string | number | null | undefined, size = 18, extraClass?: string): string {
  return renderRankBadgeSvg(badge, size, { lang: state.lang, className: extraClass });
}
