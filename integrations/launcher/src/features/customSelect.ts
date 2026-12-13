// Global dark orbital-glass dropdown portal for every native <select>.
// Keeps native <select> DOM elements, values, and onchange listeners 100% intact
// while replacing the jarring OS light-grey popup sheet on macOS/Windows/Linux.

import { isFlagCode, renderFlagSvg } from './flags';

interface SelectEntry {
  kind: 'group' | 'option';
  label: string;
  value?: string;
  flag?: string;
  disabled?: boolean;
  selected?: boolean;
  optionEl?: HTMLOptionElement;
}

let installed = false;
let menuEl: HTMLDivElement | null = null;
let activeSelect: HTMLSelectElement | null = null;
let activeOptionButtons: HTMLButtonElement[] = [];
let activeOptionEntries: SelectEntry[] = [];
let activeMenuSignature = '';
let highlightedIdx = -1;
let typeaheadBuf = '';
let typeaheadTimer: number | null = null;
const suppressedRestoreScrolls = new Map<Element, { top: number; left: number }>();

export interface OpenCustomSelectSnapshot {
  select: HTMLSelectElement;
  id: string | null;
  dataAttr: { name: string; value: string } | null;
  wasFocused: boolean;
  scrollTop: number;
  highlightedValue: string | undefined;
  ancestorScrolls: Map<Element, { top: number; left: number }>;
}

interface OpenCustomSelectOptions {
  preserveScrollTop?: number;
  preserveHighlightValue?: string;
  suppressAnimation?: boolean;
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
  el.id = 'vera-select-menu';
  el.className = 'vera-select-menu hidden';
  el.setAttribute('role', 'listbox');
  el.addEventListener('mousedown', (e) => {
    // Keep focus stable on item clicks while allowing native scrollbar thumb dragging on el itself.
    if (e.target !== el) e.preventDefault();
    e.stopPropagation();
  });
  el.addEventListener('wheel', (e) => guardMenuWheel(el, e), { passive: false });
  document.body.appendChild(el);
  menuEl = el;
  return el;
}

export function closeCustomSelectMenu(): void {
  if (activeSelect) {
    activeSelect.removeAttribute('data-dropdown-open');
    activeSelect = null;
  }
  activeOptionButtons = [];
  activeOptionEntries = [];
  activeMenuSignature = '';
  highlightedIdx = -1;
  typeaheadBuf = '';
  suppressedRestoreScrolls.clear();
  if (typeaheadTimer !== null) {
    window.clearTimeout(typeaheadTimer);
    typeaheadTimer = null;
  }
  if (menuEl) {
    menuEl.style.animation = '';
    menuEl.classList.add('hidden');
    menuEl.innerHTML = '';
  }
}

export function closeCustomSelectMenuIfDetached(): void {
  if (activeSelect && !activeSelect.isConnected) {
    closeCustomSelectMenu();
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

export function captureOpenCustomSelect(container: HTMLElement): OpenCustomSelectSnapshot | null {
  if (!activeSelect || !activeSelect.isConnected || !container.contains(activeSelect)) {
    return null;
  }
  const id = activeSelect.id || null;
  let dataAttr: { name: string; value: string } | null = null;
  if (!id) {
    for (const attr of Array.from(activeSelect.attributes)) {
      if (
        attr.name.startsWith('data-') &&
        attr.name !== 'data-dropdown-open' &&
        attr.name !== 'data-dropdown-max-height'
      ) {
        dataAttr = { name: attr.name, value: attr.value };
        break;
      }
    }
  }
  return {
    select: activeSelect,
    id,
    dataAttr,
    wasFocused: Boolean(document.activeElement && activeSelect.contains(document.activeElement)),
    scrollTop: menuEl ? menuEl.scrollTop : 0,
    highlightedValue: highlightedIdx >= 0 ? activeOptionEntries[highlightedIdx]?.value : undefined,
    ancestorScrolls: snapshotAncestorScrolls(activeSelect),
  };
}

function findMatchingReplacementSelect(
  container: HTMLElement,
  snapshot: OpenCustomSelectSnapshot
): HTMLSelectElement | null {
  if (snapshot.id) {
    const byId = document.getElementById(snapshot.id);
    return byId instanceof HTMLSelectElement && container.contains(byId) ? byId : null;
  }
  if (snapshot.dataAttr) {
    const { name, value } = snapshot.dataAttr;
    for (const cand of Array.from(container.querySelectorAll<HTMLSelectElement>('select'))) {
      if (cand.getAttribute(name) === value) return cand;
    }
  }
  return null;
}

function buildMenuSignature(
  select: HTMLSelectElement,
  entries: readonly SelectEntry[],
  hasSelectableSelected: boolean
): string {
  const isMono = select.classList.contains('font-mono') ? '1' : '0';
  const selCol = hasSelectableSelected ? '1' : '0';
  return `${isMono}:${selCol}:${entries
    .map(
      (e) =>
        `${e.kind}\x1f${e.label}\x1f${e.value ?? ''}\x1f${e.flag ?? ''}\x1f${e.disabled ? '1' : '0'}\x1f${e.selected ? '1' : '0'}`
    )
    .join('\x1e')}`;
}

function recordSuppressedAncestorScrolls(
  el: HTMLElement,
  preRenderScrolls: ReadonlyMap<Element, { top: number; left: number }>
): void {
  suppressedRestoreScrolls.clear();
  let ancestor = el.parentElement;
  while (ancestor) {
    const prev = preRenderScrolls.get(ancestor);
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
}

export function restoreOrCloseCustomSelect(
  container: HTMLElement,
  snapshot: OpenCustomSelectSnapshot | null
): void {
  if (!activeSelect) return;
  if (activeSelect.isConnected) return;
  if (snapshot && snapshot.select === activeSelect) {
    const replacement = findMatchingReplacementSelect(container, snapshot);
    if (replacement && isEnhanceableSelect(replacement)) {
      const { entries, hasSelectableSelected } = collectEntries(replacement);
      const optionEntries = entries.filter((e) => e.kind === 'option');
      if (!optionEntries.length) {
        closeCustomSelectMenu();
        return;
      }
      const nextSig = buildMenuSignature(replacement, entries, hasSelectableSelected);
      if (
        menuEl &&
        menuEl.isConnected &&
        !menuEl.classList.contains('hidden') &&
        nextSig === activeMenuSignature &&
        optionEntries.length === activeOptionEntries.length
      ) {
        if (snapshot.wasFocused) {
          replacement.focus({ preventScroll: true });
        }
        activeSelect = replacement;
        replacement.setAttribute('data-dropdown-open', 'true');
        activeOptionEntries = optionEntries;
        menuEl.style.animation = 'none';
        positionMenu(replacement, menuEl);
        menuEl.scrollTop = snapshot.scrollTop;
        recordSuppressedAncestorScrolls(replacement, snapshot.ancestorScrolls);
        return;
      }
      if (snapshot.wasFocused) {
        replacement.focus({ preventScroll: true });
      }
      openCustomSelectMenu(replacement, {
        preserveScrollTop: snapshot.scrollTop,
        preserveHighlightValue: snapshot.highlightedValue,
        suppressAnimation: true,
      });
      if (activeSelect !== replacement) {
        closeCustomSelectMenu();
        return;
      }
      recordSuppressedAncestorScrolls(replacement, snapshot.ancestorScrolls);
      return;
    }
  }
  closeCustomSelectMenu();
}

function collectEntries(select: HTMLSelectElement): { entries: SelectEntry[]; hasSelectableSelected: boolean } {
  const entries: SelectEntry[] = [];
  let hasSelectableSelected = false;

  const pushOption = (opt: HTMLOptionElement) => {
    // Hide empty-value disabled title placeholders (e.g. the Quick Team Setup / Bulk Seat Actions names)
    if (opt.disabled && opt.value === '') return;
    if (opt.selected && !opt.disabled) hasSelectableSelected = true;
    entries.push({
      kind: 'option',
      label: opt.textContent || opt.label || opt.value,
      value: opt.value,
      flag: opt.dataset.flag || undefined,
      disabled: opt.disabled,
      selected: opt.selected,
      optionEl: opt,
    });
  };

  for (const child of Array.from(select.children)) {
    if (child.tagName === 'OPTGROUP') {
      const grp = child as HTMLOptGroupElement;
      if (grp.label) {
        entries.push({ kind: 'group', label: grp.label });
      }
      for (const opt of Array.from(grp.children)) {
        if (opt.tagName === 'OPTION') pushOption(opt as HTMLOptionElement);
      }
    } else if (child.tagName === 'OPTION') {
      pushOption(child as HTMLOptionElement);
    }
  }

  return { entries, hasSelectableSelected };
}

function setHighlight(nextIdx: number, scrollIntoView = true): void {
  if (!activeOptionButtons.length) return;
  highlightedIdx = nextIdx;
  activeOptionButtons.forEach((btn, idx) => {
    btn.classList.toggle('is-highlighted', idx === highlightedIdx);
  });
  const activeBtn = activeOptionButtons[highlightedIdx];
  if (scrollIntoView && activeBtn && menuEl) {
    // Scroll only the dropdown menu itself — avoid Element.scrollIntoView() which can
    // also shift ancestor scroll containers on WKWebView.
    const itemTop = activeBtn.offsetTop;
    const itemBottom = itemTop + activeBtn.offsetHeight;
    const viewTop = menuEl.scrollTop;
    const viewBottom = viewTop + menuEl.clientHeight;
    if (itemTop < viewTop) {
      menuEl.scrollTop = Math.max(0, itemTop - 4);
    } else if (itemBottom > viewBottom) {
      menuEl.scrollTop = itemBottom - menuEl.clientHeight + 4;
    }
  }
}

function moveHighlight(delta: number): void {
  const len = activeOptionButtons.length;
  if (!len) return;
  let idx = highlightedIdx;
  for (let tries = 0; tries < len; tries++) {
    idx = (idx + delta + len) % len;
    if (!activeOptionEntries[idx]?.disabled) {
      setHighlight(idx, true);
      return;
    }
  }
}

function commitIndex(idx: number): void {
  const sel = activeSelect;
  const entry = activeOptionEntries[idx];
  if (!sel || !entry || entry.disabled || entry.value === undefined) {
    closeCustomSelectMenu();
    return;
  }
  const prevValue = sel.value;
  sel.value = entry.value;
  if (entry.optionEl) entry.optionEl.selected = true;
  closeCustomSelectMenu();
  if (sel.value !== prevValue) {
    sel.dispatchEvent(new Event('input', { bubbles: true }));
    sel.dispatchEvent(new Event('change', { bubbles: true }));
  }
}

function positionMenu(select: HTMLSelectElement, el: HTMLDivElement): void {
  const rect = select.getBoundingClientRect();
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  const gap = 4;
  const pad = 8;

  const isInline = select.classList.contains('inline-select');
  // A list sized to its name (.name-sized-select) opens as wide as its longest item.
  const fitsItems = select.parentElement?.classList.contains('name-sized-select') ?? false;
  const minW = Math.min(vw - pad * 2, Math.max(Math.ceil(rect.width), isInline ? 112 : Math.ceil(rect.width)));
  el.style.minWidth = `${minW}px`;
  el.style.maxWidth = `${fitsItems ? vw - pad * 2 : Math.min(280, vw - pad * 2)}px`;
  const maxCap = Math.max(120, Math.min(360, Number(select.dataset.dropdownMaxHeight) || 280));
  el.style.left = '0px';
  el.style.top = '0px';
  el.style.maxHeight = `${maxCap}px`;
  el.classList.remove('hidden', 'open-up');

  const menuRect = el.getBoundingClientRect();
  const menuW = Math.max(minW, Math.ceil(menuRect.width));
  const naturalH = Math.ceil(menuRect.height);

  const spaceBelow = vh - rect.bottom - gap - pad;
  const spaceAbove = rect.top - gap - pad;
  const flipUp = spaceBelow < Math.min(naturalH, 168) && spaceAbove > spaceBelow;

  const maxH = Math.max(96, Math.min(maxCap, flipUp ? spaceAbove : spaceBelow));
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

function isEnhanceableSelect(select: HTMLSelectElement): boolean {
  const size = Number(select.size || select.getAttribute('size') || 0);
  return !select.disabled && !select.multiple && size <= 1;
}

export function openCustomSelectMenu(
  select: HTMLSelectElement,
  opts?: OpenCustomSelectOptions
): void {
  if (!isEnhanceableSelect(select)) return;
  const { entries, hasSelectableSelected } = collectEntries(select);
  const optionEntries = entries.filter((e) => e.kind === 'option');
  if (!optionEntries.length) return;

  suppressedRestoreScrolls.clear();
  if (activeSelect && activeSelect !== select) {
    activeSelect.removeAttribute('data-dropdown-open');
  }
  activeSelect = select;
  activeMenuSignature = buildMenuSignature(select, entries, hasSelectableSelected);
  select.setAttribute('data-dropdown-open', 'true');

  const el = ensureMenuEl();
  el.style.animation = opts?.suppressAnimation ? 'none' : '';
  const isMono = select.classList.contains('font-mono');
  el.classList.toggle('font-mono', isMono);

  let optIdx = 0;
  let initialHighlight = -1;
  highlightedIdx = -1;
  activeOptionEntries = [];
  const hasAnyFlag = optionEntries.some((e) => isFlagCode(e.flag));

  const html = entries
    .map((entry) => {
      if (entry.kind === 'group') {
        return `<div class="vera-select-group">${esc(entry.label)}</div>`;
      }
      const myIdx = optIdx++;
      activeOptionEntries.push(entry);
      if (entry.selected && !entry.disabled) initialHighlight = myIdx;
      const checkCol = hasSelectableSelected
        ? `<span class="vera-select-check" aria-hidden="true">${
            entry.selected
              ? `<svg class="w-3 h-3" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5l3 3 6-6.5"/></svg>`
              : ''
          }</span>`
        : '';
      const flagHtml = hasAnyFlag
        ? isFlagCode(entry.flag)
          ? renderFlagSvg(entry.flag, { width: 18, height: 12 })
          : '<span class="inline-block w-[18px] shrink-0" aria-hidden="true"></span>'
        : '';
      return `<button type="button" role="option" data-select-opt-idx="${myIdx}" aria-selected="${entry.selected ? 'true' : 'false'}" ${
        entry.disabled ? 'disabled' : ''
      } class="vera-select-item ${entry.selected ? 'is-selected' : ''} ${entry.disabled ? 'is-disabled' : ''}">${checkCol}${flagHtml}<span class="truncate">${esc(entry.label)}</span></button>`;
    })
    .join('');

  el.innerHTML = html;
  activeOptionButtons = Array.from(el.querySelectorAll<HTMLButtonElement>('[data-select-opt-idx]'));

  activeOptionButtons.forEach((btn, idx) => {
    btn.addEventListener('mouseenter', () => {
      if (!activeOptionEntries[idx]?.disabled) setHighlight(idx, false);
    });
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      commitIndex(idx);
    });
  });

  positionMenu(select, el);

  if (opts?.preserveScrollTop !== undefined) {
    el.scrollTop = opts.preserveScrollTop;
    let preservedIdx = -1;
    if (opts.preserveHighlightValue !== undefined) {
      preservedIdx = activeOptionEntries.findIndex(
        (e) => !e.disabled && e.value === opts.preserveHighlightValue
      );
    }
    if (preservedIdx < 0) {
      preservedIdx =
        initialHighlight >= 0 ? initialHighlight : activeOptionEntries.findIndex((e) => !e.disabled);
    }
    if (preservedIdx >= 0) {
      setHighlight(preservedIdx, false);
    }
    return;
  }

  if (initialHighlight < 0) {
    initialHighlight = activeOptionEntries.findIndex((e) => !e.disabled);
  }
  if (initialHighlight >= 0) {
    setHighlight(initialHighlight, true);
  }
}

export function installCustomSelects(): void {
  if (installed) return;
  installed = true;

  document.addEventListener(
    'mousedown',
    (e) => {
      const target = e.target as HTMLElement | null;
      if (menuEl && target && menuEl.contains(target)) return;

      const select = target?.closest?.('select') as HTMLSelectElement | null;
      if (select && e.button === 0 && isEnhanceableSelect(select)) {
        e.preventDefault();
        if (activeSelect === select) {
          closeCustomSelectMenu();
        } else {
          select.focus({ preventScroll: true });
          openCustomSelectMenu(select);
        }
        return;
      }

      if (activeSelect) {
        closeCustomSelectMenu();
      }
    },
    true
  );

  document.addEventListener(
    'keydown',
    (e) => {
      if (activeSelect) {
        if (!activeSelect.isConnected) {
          closeCustomSelectMenu();
          return;
        }
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          const prev = activeSelect;
          closeCustomSelectMenu();
          prev.focus({ preventScroll: true });
          return;
        }
        if (e.key === 'Tab') {
          closeCustomSelectMenu();
          return;
        }
        if (e.key === 'ArrowDown') {
          e.preventDefault();
          e.stopPropagation();
          moveHighlight(1);
          return;
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          e.stopPropagation();
          moveHighlight(-1);
          return;
        }
        if (e.key === 'Home') {
          e.preventDefault();
          e.stopPropagation();
          const first = activeOptionEntries.findIndex((opt) => !opt.disabled);
          if (first >= 0) setHighlight(first, true);
          return;
        }
        if (e.key === 'End') {
          e.preventDefault();
          e.stopPropagation();
          for (let i = activeOptionEntries.length - 1; i >= 0; i--) {
            if (!activeOptionEntries[i].disabled) {
              setHighlight(i, true);
              break;
            }
          }
          return;
        }
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          e.stopPropagation();
          if (highlightedIdx >= 0) commitIndex(highlightedIdx);
          else closeCustomSelectMenu();
          return;
        }
        if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          typeaheadBuf = (typeaheadBuf + e.key).toLowerCase();
          if (typeaheadTimer !== null) window.clearTimeout(typeaheadTimer);
          typeaheadTimer = window.setTimeout(() => {
            typeaheadBuf = '';
            typeaheadTimer = null;
          }, 500);
          const matchIdx = activeOptionEntries.findIndex(
            (opt) => !opt.disabled && opt.label.trim().toLowerCase().startsWith(typeaheadBuf)
          );
          if (matchIdx >= 0) {
            e.preventDefault();
            setHighlight(matchIdx, true);
          }
          return;
        }
        return;
      }

      const target = e.target as HTMLElement | null;
      if (
        target &&
        target.tagName === 'SELECT' &&
        (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowDown' || e.key === 'ArrowUp')
      ) {
        const select = target as HTMLSelectElement;
        if (isEnhanceableSelect(select)) {
          e.preventDefault();
          e.stopPropagation();
          openCustomSelectMenu(select);
        }
      }
    },
    true
  );

  document.addEventListener(
    'scroll',
    (e) => {
      if (!activeSelect) return;
      const target = e.target as Node | null;
      if (menuEl && target && (target === menuEl || menuEl.contains(target))) return;
      if (
        target &&
        target !== document &&
        target !== document.documentElement &&
        !(target instanceof Element && target.contains(activeSelect))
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
      closeCustomSelectMenu();
    },
    true
  );

  window.addEventListener('resize', () => {
    if (activeSelect) closeCustomSelectMenu();
  });

  window.addEventListener('blur', () => {
    if (activeSelect) closeCustomSelectMenu();
  });
}
