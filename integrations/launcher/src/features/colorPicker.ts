// Orbital Glass floating color picker list for Skirmish and Online Room seats.
// Replaces blind 30-click cycling with a scrollable swatch + name list that
// automatically flips upward near the bottom of the viewport.

export interface ColorPickerOption {
  index: number;
  label: string;
  hex: string;
  usedByOther?: boolean;
}

export interface OpenColorPickerOptions {
  anchor: HTMLElement;
  colors: readonly ColorPickerOption[];
  selectedIndex: number;
  isRandom?: boolean;
  allowRandom?: boolean;
  randomLabel?: string;
  extendedHeading?: string;
  inUseLabel?: string;
  onSelectColor: (colorIndex: number) => void;
  onSelectRandom?: () => void;
}

const RETAIL_COLOR_COUNT = 8;

let menuEl: HTMLDivElement | null = null;
let activeAnchor: HTMLElement | null = null;
let activeItems: Array<{ btn: HTMLButtonElement; action: () => void }> = [];
let highlightedIdx = -1;
let globalListenersBound = false;
const suppressedRestoreScrolls = new Map<Element, { top: number; left: number }>();

export interface OpenColorPickerSnapshot {
  anchor: HTMLElement;
  id: string | null;
  dataAttr: { name: string; value: string } | null;
  wasFocused: boolean;
  scrollTop: number;
  ancestorScrolls: Map<Element, { top: number; left: number }>;
}

function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function guardMenuWheel(el: HTMLElement, e: WheelEvent): void {
  if (e.ctrlKey) return;
  const maxScroll = el.scrollHeight - el.clientHeight;
  if (e.deltaY === 0) {
    if (e.deltaX !== 0) e.preventDefault();
    return;
  }
  if (maxScroll <= 0) {
    e.preventDefault();
    return;
  }
  const atTop = e.deltaY < 0 && el.scrollTop <= 0;
  const atBottom = e.deltaY > 0 && el.scrollTop + el.clientHeight >= el.scrollHeight - 0.5;
  if (atTop || atBottom) {
    e.preventDefault();
    return;
  }
  if (e.deltaMode === 0) {
    const nextTop = el.scrollTop + e.deltaY;
    if (nextTop < 0 || nextTop > maxScroll) {
      e.preventDefault();
      el.scrollTop = Math.max(0, Math.min(maxScroll, nextTop));
    }
  }
}

function ensureMenuEl(): HTMLDivElement {
  if (menuEl && menuEl.isConnected) return menuEl;
  const el = document.createElement('div');
  el.id = 'vera-color-menu';
  el.className = 'vera-select-menu vera-color-menu hidden';
  el.setAttribute('role', 'listbox');
  el.addEventListener('mousedown', (e) => {
    if (e.target !== el) e.preventDefault();
    e.stopPropagation();
  });
  el.addEventListener('wheel', (e) => guardMenuWheel(el, e), { passive: false });
  document.body.appendChild(el);
  menuEl = el;
  return el;
}

function keepItemVisible(container: HTMLElement, item: HTMLElement): void {
  const itemTop = item.offsetTop;
  const itemBottom = itemTop + item.offsetHeight;
  const viewTop = container.scrollTop;
  const viewBottom = viewTop + container.clientHeight;
  if (itemTop < viewTop) {
    container.scrollTop = Math.max(0, itemTop - 4);
  } else if (itemBottom > viewBottom) {
    container.scrollTop = itemBottom - container.clientHeight + 4;
  }
}

function setHighlight(nextIdx: number, scrollIntoView = true): void {
  if (!activeItems.length) return;
  highlightedIdx = nextIdx;
  activeItems.forEach((entry, idx) => {
    entry.btn.classList.toggle('is-highlighted', idx === highlightedIdx);
  });
  if (scrollIntoView && menuEl && activeItems[highlightedIdx]) {
    keepItemVisible(menuEl, activeItems[highlightedIdx].btn);
  }
}

export function closeColorPickerMenu(): void {
  if (activeAnchor) {
    activeAnchor.removeAttribute('data-color-menu-open');
    activeAnchor.setAttribute('aria-expanded', 'false');
    activeAnchor = null;
  }
  activeItems = [];
  highlightedIdx = -1;
  suppressedRestoreScrolls.clear();
  if (menuEl) {
    menuEl.style.animation = '';
    menuEl.classList.add('hidden');
    menuEl.innerHTML = '';
  }
}

export function closeColorPickerMenuIfDetached(): void {
  if (activeAnchor && !activeAnchor.isConnected) {
    closeColorPickerMenu();
  }
}

function snapshotAncestorScrolls(el: HTMLElement): Map<Element, { top: number; left: number }> {
  const scrolls = new Map<Element, { top: number; left: number }>();
  let ancestor = el.parentElement;
  while (ancestor) {
    if (ancestor.scrollTop > 0 || ancestor.scrollLeft > 0) {
      scrolls.set(ancestor, { top: ancestor.scrollTop, left: ancestor.scrollLeft });
    }
    ancestor = ancestor.parentElement;
  }
  return scrolls;
}

export function captureOpenColorPicker(container: HTMLElement): OpenColorPickerSnapshot | null {
  if (!activeAnchor || !activeAnchor.isConnected || !container.contains(activeAnchor)) {
    return null;
  }
  const id = activeAnchor.id || null;
  let dataAttr: { name: string; value: string } | null = null;
  if (!id) {
    for (const attr of Array.from(activeAnchor.attributes)) {
      if (attr.name.startsWith('data-') && attr.name !== 'data-color-menu-open') {
        dataAttr = { name: attr.name, value: attr.value };
        break;
      }
    }
  }
  return {
    anchor: activeAnchor,
    id,
    dataAttr,
    wasFocused: Boolean(document.activeElement && activeAnchor.contains(document.activeElement)),
    scrollTop: menuEl ? menuEl.scrollTop : 0,
    ancestorScrolls: snapshotAncestorScrolls(activeAnchor),
  };
}

function findMatchingReplacementAnchor(
  container: HTMLElement,
  snapshot: OpenColorPickerSnapshot
): HTMLElement | null {
  if (snapshot.id) {
    const byId = document.getElementById(snapshot.id);
    return byId instanceof HTMLElement && container.contains(byId) ? byId : null;
  }
  if (snapshot.dataAttr) {
    const { name, value } = snapshot.dataAttr;
    for (const cand of Array.from(container.querySelectorAll<HTMLElement>(`[${name}]`))) {
      if (cand.getAttribute(name) === value) return cand;
    }
  }
  return null;
}

function isEnabledAnchor(el: HTMLElement): boolean {
  return !(el instanceof HTMLButtonElement && el.disabled) && !el.hasAttribute('disabled');
}

export function restoreOrCloseColorPicker(
  container: HTMLElement,
  snapshot: OpenColorPickerSnapshot | null
): void {
  if (!activeAnchor) return;
  if (activeAnchor.isConnected) return;
  if (snapshot && snapshot.anchor === activeAnchor && menuEl && menuEl.isConnected && !menuEl.classList.contains('hidden')) {
    const replacement = findMatchingReplacementAnchor(container, snapshot);
    if (replacement && isEnabledAnchor(replacement)) {
      if (snapshot.wasFocused) {
        replacement.focus({ preventScroll: true });
      }
      activeAnchor = replacement;
      replacement.setAttribute('data-color-menu-open', 'true');
      replacement.setAttribute('aria-expanded', 'true');
      menuEl.style.animation = 'none';
      positionMenu(replacement, menuEl);
      menuEl.scrollTop = snapshot.scrollTop;
      suppressedRestoreScrolls.clear();
      let ancestor = replacement.parentElement;
      while (ancestor) {
        const prev = snapshot.ancestorScrolls.get(ancestor);
        if (
          ancestor.scrollTop > 0 ||
          ancestor.scrollLeft > 0 ||
          (prev && (prev.top !== ancestor.scrollTop || prev.left !== ancestor.scrollLeft))
        ) {
          suppressedRestoreScrolls.set(ancestor, {
            top: ancestor.scrollTop,
            left: ancestor.scrollLeft,
          });
        }
        ancestor = ancestor.parentElement;
      }
      return;
    }
  }
  closeColorPickerMenu();
}

function ensureGlobalListeners(): void {
  if (globalListenersBound) return;
  globalListenersBound = true;

  document.addEventListener(
    'mousedown',
    (e) => {
      if (!activeAnchor) return;
      const target = e.target as Node | null;
      if (target && (menuEl?.contains(target) || activeAnchor.contains(target))) return;
      closeColorPickerMenu();
    },
    true
  );

  document.addEventListener(
    'keydown',
    (e) => {
      if (!activeAnchor) return;
      if (!activeAnchor.isConnected) {
        closeColorPickerMenu();
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        const prev = activeAnchor;
        closeColorPickerMenu();
        prev.focus({ preventScroll: true });
        return;
      }
      if (e.key === 'Tab') {
        closeColorPickerMenu();
        return;
      }
      if (!activeItems.length) return;
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        setHighlight((highlightedIdx + 1 + activeItems.length) % activeItems.length, true);
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        e.stopPropagation();
        setHighlight((highlightedIdx - 1 + activeItems.length) % activeItems.length, true);
        return;
      }
      if (e.key === 'Home') {
        e.preventDefault();
        e.stopPropagation();
        setHighlight(0, true);
        return;
      }
      if (e.key === 'End') {
        e.preventDefault();
        e.stopPropagation();
        setHighlight(activeItems.length - 1, true);
        return;
      }
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        e.stopPropagation();
        const item = activeItems[highlightedIdx];
        if (item) item.action();
        else closeColorPickerMenu();
      }
    },
    true
  );

  document.addEventListener(
    'scroll',
    (e) => {
      if (!activeAnchor) return;
      const target = e.target as Node | null;
      if (menuEl && target && (target === menuEl || menuEl.contains(target))) return;
      if (
        target &&
        target !== document &&
        target !== document.documentElement &&
        !(target instanceof Element && target.contains(activeAnchor))
      ) {
        return;
      }
      if (target instanceof Element) {
        const suppressed = suppressedRestoreScrolls.get(target);
        if (suppressed) {
          suppressedRestoreScrolls.delete(target);
          if (
            Math.abs(target.scrollTop - suppressed.top) <= 1 &&
            Math.abs(target.scrollLeft - suppressed.left) <= 1
          ) {
            return;
          }
        }
      }
      closeColorPickerMenu();
    },
    true
  );

  window.addEventListener('resize', () => {
    if (activeAnchor) closeColorPickerMenu();
  });

  window.addEventListener('blur', () => {
    if (activeAnchor) closeColorPickerMenu();
  });
}

function positionMenu(anchor: HTMLElement, el: HTMLDivElement): void {
  const rect = anchor.getBoundingClientRect();
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  const gap = 4;
  const pad = 8;

  const minW = Math.min(vw - pad * 2, 188);
  el.style.minWidth = `${minW}px`;
  el.style.maxWidth = `${Math.min(240, vw - pad * 2)}px`;
  el.style.left = '0px';
  el.style.top = '0px';
  el.style.maxHeight = '300px';
  el.classList.remove('hidden', 'open-up');

  const menuRect = el.getBoundingClientRect();
  const menuW = Math.max(minW, Math.ceil(menuRect.width));
  const naturalH = Math.ceil(menuRect.height);

  const spaceBelow = vh - rect.bottom - gap - pad;
  const spaceAbove = rect.top - gap - pad;
  const flipUp = spaceBelow < Math.min(naturalH, 190) && spaceAbove > spaceBelow;

  const maxH = Math.max(120, Math.min(300, flipUp ? spaceAbove : spaceBelow));
  el.style.maxHeight = `${maxH}px`;
  const finalH = Math.min(naturalH, maxH);

  let left = rect.left;
  if (left + menuW > vw - pad) {
    left = rect.right - menuW;
  }
  left = Math.max(pad, Math.min(vw - menuW - pad, left));

  const top = flipUp
    ? Math.max(pad, rect.top - finalH - gap)
    : Math.min(vh - finalH - pad, rect.bottom + gap);

  el.style.left = `${Math.round(left)}px`;
  el.style.top = `${Math.round(top)}px`;
  el.classList.toggle('open-up', flipUp);
}

export function openColorPickerMenu(opts: OpenColorPickerOptions): void {
  ensureGlobalListeners();
  if (activeAnchor === opts.anchor) {
    closeColorPickerMenu();
    return;
  }
  closeColorPickerMenu();

  activeAnchor = opts.anchor;
  opts.anchor.setAttribute('data-color-menu-open', 'true');
  opts.anchor.setAttribute('aria-expanded', 'true');

  const el = ensureMenuEl();
  el.style.animation = '';
  const classicColors = opts.colors.filter((c) => c.index < RETAIL_COLOR_COUNT);
  const extraColors = opts.colors.filter((c) => c.index >= RETAIL_COLOR_COUNT);

  const checkSvg =
    '<svg class="w-3 h-3" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5l3 3 6-6.5"/></svg>';

  const parts: string[] = [];
  const actions: Array<() => void> = [];
  let initialHighlight = 0;

  const pushOptionHtml = (cfg: {
    keyAttr: string;
    selected: boolean;
    swatchHtml: string;
    label: string;
    usedByOther?: boolean;
    action: () => void;
  }) => {
    const idx = actions.length;
    actions.push(cfg.action);
    if (cfg.selected) initialHighlight = idx;
    parts.push(`
      <button type="button" role="option" data-color-opt-idx="${idx}" ${cfg.keyAttr} aria-selected="${cfg.selected ? 'true' : 'false'}" class="vera-select-item ${cfg.selected ? 'is-selected' : ''}">
        <span class="vera-select-check" aria-hidden="true">${cfg.selected ? checkSvg : ''}</span>
        ${cfg.swatchHtml}
        <span class="truncate flex-1 text-left">${esc(cfg.label)}</span>
        ${cfg.usedByOther && !cfg.selected ? `<span class="text-[10px] font-mono text-[#6a90b8] shrink-0" title="${esc(opts.inUseLabel || 'In use')}">•</span>` : ''}
      </button>
    `);
  };

  if (opts.allowRandom && opts.onSelectRandom) {
    const onRandom = opts.onSelectRandom;
    pushOptionHtml({
      keyAttr: 'data-color-pick="random"',
      selected: Boolean(opts.isRandom),
      swatchHtml:
        '<span class="color-list-swatch is-random shrink-0" aria-hidden="true">?</span>',
      label: opts.randomLabel || 'Random',
      action: () => {
        closeColorPickerMenu();
        onRandom();
      },
    });
  }

  const addColorList = (list: readonly ColorPickerOption[]) => {
    for (const c of list) {
      const isSelected = !opts.isRandom && c.index === opts.selectedIndex;
      pushOptionHtml({
        keyAttr: `data-color-pick="${c.index}"`,
        selected: isSelected,
        swatchHtml: `<span class="color-list-swatch shrink-0" style="background:${esc(c.hex)};" aria-hidden="true"></span>`,
        label: c.label,
        usedByOther: c.usedByOther,
        action: () => {
          closeColorPickerMenu();
          opts.onSelectColor(c.index);
        },
      });
    }
  };

  addColorList(classicColors);
  if (extraColors.length > 0) {
    parts.push(`<div class="vera-select-group">${esc(opts.extendedHeading || 'More Colors')}</div>`);
    addColorList(extraColors);
  }

  el.innerHTML = parts.join('');
  const btns = Array.from(el.querySelectorAll<HTMLButtonElement>('[data-color-opt-idx]'));
  activeItems = btns.map((btn, idx) => ({ btn, action: actions[idx] }));
  activeItems.forEach((entry, idx) => {
    entry.btn.addEventListener('mouseenter', () => setHighlight(idx, false));
    entry.btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      entry.action();
    });
  });

  positionMenu(opts.anchor, el);
  setHighlight(initialHighlight, true);
}
