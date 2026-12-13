import type { LocalMapEntry } from '../../backend/tauriBridge';
import {
  capacityMatches, filterSelect, generatedMap, isChoice, mapWords, readView, rememberView, sizeMatches
} from '../../features/mapBrowser';
import { sortLocalMaps, type MapSortMode } from '../../features/mapLibraryTools';
import { state, tr } from '../../state/store';
import { esc } from '../../ui/dom';

const views = ['choice', 'all', 'favorites', 'random'] as const;
type View = typeof views[number];

// Both dialogs preview the selection. Only their existing confirmation handlers
// may change a skirmish or publish new room options.
export function createMapBrowser(context: 'skirmish' | 'room') {
  const hasChoices = state.localMaps.some(isChoice);
  const previous = readView(context);
  const labels = mapWords[state.lang];
  const titles = { choice: labels[0], all: labels[1], favorites: labels[9], random: labels[2] };
  let view: View = views.find(id => id === previous) ?? 'choice';
  if (!hasChoices && view === 'choice') view = 'all';
  const selector = context === 'room' ? '#mp-local-search' : '#sk-map-search';
  const pageSize = 120;
  let limit = pageSize;

  function tabs() {
    return `<div class="picker-collections">${views.map(id =>
      `<button type="button" data-map-view="${id}" ${id === 'favorites' && context === 'skirmish' ? 'id="sk-fav-only"' : ''}
        aria-pressed="${view === id}">${id === 'favorites' ? '★ ' : ''}${esc(titles[id])}</button>`
    ).join('')}</div>`;
  }

  function filters() {
    return filterSelect(state.lang, 'picker-size', 'size') + filterSelect(state.lang, 'picker-players', 'capacity');
  }

  function bind(root: HTMLElement, currentPath: string, render: () => void) {
    const search = root.querySelector<HTMLInputElement>(selector)!;
    const size = root.querySelector<HTMLSelectElement>('#picker-size')!;
    const players = root.querySelector<HTMLSelectElement>('#picker-players')!;
    const buttons = root.querySelectorAll<HTMLButtonElement>('[data-map-view]');
    const list = root.querySelector<HTMLElement>('#skmp-list, #mp-local-list')!;
    function change(next: View, reset: boolean) {
      if (reset) {
        size.value = players.value = 'all';
        search.value = '';
      }
      if (next !== view) rememberView(context, next);
      view = next;
      buttons.forEach(b => b.setAttribute('aria-pressed', String(b.dataset.mapView === view)));
      limit = pageSize;
      list.scrollTop = 0;
      render();
    }
    for (const b of buttons) b.onclick = () => change(b.dataset.mapView as View, true);
    // Widen a search from the short editorial list to every installed map.
    search.oninput = size.onchange = players.onchange = () => change(view === 'choice' ? 'all' : view, false);
    list.addEventListener('click', event => {
      if (!(event.target instanceof Element)) return;
      if (event.target.closest('[data-clear-map-search]')) {
        change('all', true);
        search.focus();
      } else if (event.target.closest('[data-more-maps]')) {
        limit += pageSize;
        render();
      }
    });

    return (sort: MapSortMode) => {
      const q = search.value.trim().toLowerCase();
      const stars = new Set(state.favoriteMaps);
      const matches = (m: LocalMapEntry) => {
        if (view === 'favorites' && !stars.has(m.path) && !stars.has(m.filename)) return false;
        if (view === 'choice' && !isChoice(m)) return false;
        if (view === 'random' && !generatedMap(m)) return false;
        if (!sizeMatches(m, size.value) || !capacityMatches(m.maxPlayers, players.value)) return false;
        return !q || [m.name, m.filename, m.path, m.author, m.theater, tr().theaters[m.theater]].some(
          field => field?.toLowerCase().includes(q)
        );
      };
      const maps = sortLocalMaps(state.localMaps.filter(matches), sort, state.recentMaps);
      // A map beyond page one must not lose its preview to the first result.
      // Keep that one row stable across pagination, even while hovering others.
      const current = maps.findIndex(m => m.path === currentPath);
      if (current >= pageSize) maps.unshift(...maps.splice(current, 1));
      const recent = root.querySelector<HTMLElement>('#skmp-recent-strip, #mp-recent-strip')!;
      recent.hidden = view !== 'all' || !!q || size.value !== 'all' || players.value !== 'all';
      const more = maps.length > limit
        ? `<button type="button" data-more-maps class="btn-steel w-full py-2">+ ${Math.min(pageSize, maps.length - limit)} · ${limit} / ${maps.length}</button>`
        : '';
      return { maps: maps.slice(0, limit), more };
    };
  }
  return { tabs, filters, bind };
}
