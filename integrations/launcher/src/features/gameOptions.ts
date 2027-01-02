import { syncRangeFill } from '../ui/range';
import './gameOptions.css';
import {
  gameOptions, type GameBinding, type GameOptions, type GameRow,
  type GameValue, type OptionsRequest, type OptionsTarget,
} from '../backend/gameOptions';
import { gameText } from './gameOptionsText';
import { playText } from './playText';
import { I18N } from '../i18n/translations';

const pages = ['Quick settings', 'Display', 'Audio', 'Gameplay', 'Interface', 'Controls',
  'Keyboard', 'offline', 'General', 'menu', 'Extensions', 'Experimental'] as const;
type Page = typeof pages[number];
const quick = ['Zoom', 'FullScreen', 'MouseWheelZoom', 'InGameMusic', 'Score', 'Sound', 'Voice'];
const names = { Score: 'Music volume', Sound: 'Sound effects', Voice: 'Voice volume',
  InGameMusic: 'In-game music', Playback: 'Playback' } as const;

function section(row: GameRow): Page {
  switch (row.id) {
    case 'GameSpeed': case 'Difficulty': case 'AllowCheats': return 'menu';
    case 'BuildingProductionQueue': return 'offline';
    case 'RenderInterpolation': return 'Display';
    case 'Ares': case 'Kratos': case 'Npatch': case 'Phobos': case 'CommanderFeedback':
    case 'CustomEndGameBanner': case 'CustomEndGameScore': case 'CustomEndGameMovie': return 'Extensions';
    default: return pages.find(p => p === row.page) ?? 'General';
  }
}

function element<K extends keyof HTMLElementTagNameMap>(
  parent: HTMLElement, tag: K, className = '', text = '',
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  parent.append(node);
  return node;
}

function button(parent: HTMLElement, label: string, action: () => void, className = '') {
  const b = element(parent, 'button', className, label);
  b.type = 'button';
  b.onclick = action;
  return b;
}

interface OptionsContext {
  target: OptionsTarget;
  onMode?: (mode: 'campaign' | 'skirmish' | 'multiplayer') => void;
  onProfile?: (target: OptionsTarget, snapshot: GameOptions) => void;
  running: boolean;
  refreshRules: () => Promise<boolean>;
  onSetup: () => void;
}

export function mountGameOptions(host: HTMLElement, ctx: OptionsContext) {
  const t = (key: Parameters<typeof gameText>[1]) => gameText(ctx.target.lang, key);
  const text = (key: Parameters<typeof playText>[0]) => playText(key, ctx.target.lang);
  const pageTitle = (name: Page) => name === 'offline' || name === 'menu' ? text(name) : t(name);
  const words = I18N[ctx.target.lang];
  const zh = ctx.target.lang.startsWith('zh');
  const msg = (english: string, chinese: string) => zh ? chinese : english;
  const title = (row: GameRow) => {
    if (row.id === 'GameSpeed') return words.room.gameSpeed;
    if (row.id === 'Difficulty') return words.engineUi.difficulty;
    if (row.id === 'AllowCheats') return text('cheats');
    const key = names[row.id as keyof typeof names];
    return typeof key === 'string' ? t(key) : row.label;
  };
  let snapshot: GameOptions;
  let page: Page = 'Quick settings';
  let running = ctx.running;
  let pending = false;
  let stale = false;
  let keyboardGroup = '';
  let resetKeys = false;
  let savedBindings: GameBinding[] | null = null;
  let bindings: GameBinding[] = [];
  // Send only the final draft. A rejected shortcut must disappear when the
  // player corrects it, including after a failed Apply. Free moved keys first
  // so swaps do not depend on the command list's display order.
  function assignments(): NonNullable<OptionsRequest['bindings']> {
    const clear = [];
    const assign = [];
    for (const [index, binding] of bindings.entries()) {
      const original = resetKeys ? binding.defaultKey : savedBindings?.[index]?.key;
      if (binding.key === original) continue;
      if (original) clear.push({ command: binding.command, key: 0 });
      if (binding.key) assign.push({ command: binding.command, key: binding.key });
    }
    return [...clear, ...assign];
  }
  let serial = 0;
  const edits = new Map<string, GameValue>();
  const rows = new Map<string, GameRow>();
  const value = (id: string) => edits.has(id) ? edits.get(id) : rows.get(id)?.value;
  const dirty = () => edits.size > 0 || resetKeys || assignments().length > 0;
  const main = element(host, 'div', 'go-main');
  const sidebar = element(main, 'aside', 'go-sidebar');
  const search = element(sidebar, 'input', 'go-find');
  search.disabled = true;
  search.type = 'search';
  search.placeholder = text('find');
  search.setAttribute('aria-label', text('find'));
  search.oninput = () => render();
  search.onkeydown = e => {
    if (e.key === 'Escape' && search.value) {
      e.stopPropagation();
      e.preventDefault();
      search.value = '';
      render();
    }
  };
  const nav = element(sidebar, 'nav', 'go-nav');
  nav.setAttribute('aria-label', t('Game Options'));
  const contents = element(main, 'section', 'go-contents');
  const footer = element(host, 'footer', 'go-footer');
  const status = element(footer, 'div', 'go-status');
  status.setAttribute('role', 'status');
  const discard = button(footer, t('Discard'), () => {
    if (stale) return void reload();
    revert();
    render();
  });
  const apply = button(footer, t('Apply'), () => void save(), 'btn-amber go-apply');

  function message(text: string, warning = false) {
    status.textContent = text;
    status.classList.toggle('go-warning', warning);
  }

  function update() {
    discard.disabled = pending || !(dirty() || stale);
    discard.textContent = stale ? t('Reload') : t('Discard');
    apply.disabled = pending || running || stale || !snapshot?.installed || !dirty();
    main.toggleAttribute('inert', pending);
    search.disabled = !snapshot || pending;
    for (const b of nav.querySelectorAll<HTMLButtonElement>('button')) {
      const current = b.dataset.page as Page;
      const changed = current === 'Keyboard' ? resetKeys || assignments().length > 0
        : pageRows(current).some(r => edits.has(r.id));
      b.toggleAttribute('data-edited', changed);
    }
    if (pending) return;
    if (stale) message(msg('The game profile changed. Reload to review its latest values.', '游戏配置已更改，请重新加载。'), true);
    else if (running) message(msg('Close the running game to edit these settings.', '请先退出运行中的游戏。'));
    else if (dirty()) message(msg('Unsaved changes', '尚未保存'));
    else message(snapshot?.installed ? msg('Shared with the game', '与游戏共用设置') : '');
  }

  function revert() {
    edits.clear();
    resetKeys = false;
    bindings = (savedBindings ?? []).map(b => ({ ...b }));
  }

  function accept(result: GameOptions) {
    snapshot = result;
    ctx.onProfile?.(ctx.target, result);
    savedBindings = result.keyboard;
    stale = false;
    rows.clear();
    for (const row of result.rows) {
      // Older engines may still advertise the retired skirmish override.
      if (row.id !== 'OriginalAi' && row.id !== 'OriginalAI') rows.set(row.id, row);
    }
    revert();
    render();
  }

  function errorText(error: unknown) {
    const code = String(error);
    if (code.includes('PROFILE_BUSY')) return msg('The game is using this profile. Close it and retry.', '游戏正在使用此配置，请关闭游戏后重试。');
    if (code.includes('OPTIONS_UNSUPPORTED')) return msg('Update VERA20k to edit game options here. You can still change them in the game.', '请更新 VERA20k 以在此处编辑选项。你仍可在游戏中进行设置。');
    return code;
  }

  async function reload() {
    const seq = ++serial;
    pending = true;
    update();
    message(msg('Reading game options…', '正在读取游戏选项…'));
    try {
      const result = await gameOptions(ctx.target);
      if (seq !== serial) return;
      pending = false;
      if (!result.installed) throw new Error(msg('Verify your game installation first.', '请先检查游戏安装。'));
      accept(result);
    } catch (error) {
      if (seq !== serial) return;
      pending = false;
      nav.replaceChildren();
      contents.replaceChildren();
      element(contents, 'h3', '', t('Game Options'));
      element(contents, 'p', 'go-note', errorText(error));
      button(contents, t('Reload'), () => void reload(), 'go-secondary');
      button(contents, msg('Install & Paths', '安装与路径'), ctx.onSetup, 'go-secondary');
      update();
    }
  }

  async function save() {
    if (apply.disabled) return;
    pending = true;
    update();
    message(msg('Saving…', '正在保存…'));
    try {
      const result = await gameOptions(ctx.target, {
        revision: snapshot.revision, changes: Object.fromEntries(edits),
        bindings: assignments(), resetKeys,
      });
      // Commit the new revision even if the follow-up rules check fails.
      accept(result);
      if (result.rulesChanged) {
        message(msg('Checking game rules…', '正在检查游戏规则…'));
        if (!(await ctx.refreshRules())) {
          pending = false;
          update();
          message(msg('Saved. Game rules must refresh before starting a skirmish.', '已保存。遭遇战开始前需要重新检查规则。'), true);
          return;
        }
      }
      pending = false;
      update();
      message(t('Saved'));
    } catch (e) {
      pending = false;
      stale = String(e).includes('PROFILE_CHANGED');
      update();
      if (!stale) message(errorText(e), true);
    }
  }

  function pageRows(current: Page) {
    if (current === 'Quick settings') return quick.flatMap(id => rows.get(id) ?? []);
    const items = [...rows.values()].filter(row => category(row) === current);
    if (current === 'Audio') {
      const order = ['AudioOutput','InGameMusic','MixEditionPlaylists','Playback','Score','Sound','DistanceSound','Voice'];
      items.sort((a,b) => order.indexOf(a.id) - order.indexOf(b.id));
    }
    return items;
  }

  function enabled(row: GameRow) {
    if (running || stale || row.disabled) return false;
    if (row.page !== 'Experimental' || row.id === 'ExperimentalMaster') return true;
    if (!value('ExperimentalMaster')) return false;
    if (row.id === 'ChatBoxTopLeft') return Boolean(value('ChatBox'));
    return !['LeftSupportPowerNumbers','LeftSupportPowerLayout','LeftSupportPowerScale'].includes(row.id)
      || Boolean(value('LeftSupportPowerBar'));
  }

  function activeScreen() {
    const screens = snapshot.screens;
    const sizes = screens.filter(s => s.id !== null && s.fullscreen === Boolean(value('FullScreen')));
    return sizes.find(s => s.id === value('Display')) ?? sizes[0] ?? screens[0];
  }

  function choices(row: GameRow) {
    const screen = activeScreen();
    if (row.id === 'Zoom' && screen) {
      return screen.zooms.map(z => ({ value: z.value, label: value('OriginalShape') ? z.original : z.label }));
    }
    if (row.id === 'Sidebar' && screen) {
      const zoom = screen.zooms.find(z => z.value === value('Zoom')) ?? screen.zooms.at(-1);
      return row.choices?.filter(c => zoom?.sidebar.includes(c.value)) ?? [];
    }
    return row.choices ?? [];
  }

  function addRow(row: GameRow) {
    const current = value(row.id);
    const line = element(contents, 'div', 'go-row');
    line.dataset.setting = row.id;
    line.toggleAttribute('data-edited', edits.has(row.id));
    const label = element(line, 'label', 'go-title', title(row));
    label.htmlFor = 'go-' + row.id;
    if (row.help) label.title = row.help;
    if (row.id === 'Zoom' && activeScreen()) {
      const s = activeScreen();
      element(label,'small','',s.width + ' × ' + s.height + ' · ' +
        (value('FullScreen') ? msg('Full screen','全屏') : msg('Windowed','窗口模式')));
    }
    if (search.value.trim()) element(label, 'small', '', pageTitle(category(row)));
    if (row.id === 'HdLook' && row.disabled) element(label,'small','',msg('Requires HD artwork','需要高清素材包'));
    const field = element(line, 'div', 'go-field');
    if (row.kind === 'live') {
      element(field,'span','go-muted',msg('In game only','仅限游戏内'));
      return;
    }
    const change = (next: GameValue) => {
      if (next === row.value && !row.missingSelection) edits.delete(row.id);
      else edits.set(row.id, next);
      line.toggleAttribute('data-edited', edits.has(row.id));
      if (['ExperimentalMaster','LeftSupportPowerBar','ChatBox','Zoom','FullScreen','Display','OriginalShape'].includes(row.id)) {
        const pos = contents.scrollTop;
        render(pos);
        document.getElementById('go-' + row.id)?.focus({ preventScroll: true });
      } else update();
    };
    let control: HTMLSelectElement | HTMLInputElement;
    if (row.kind === 'select') {
      const select = element(field, 'select', 'game-select');
      for (const item of choices(row)) {
        const text = row.id === 'Playback' ? t(item.label as 'Normal'|'Repeat'|'Shuffle') : item.label;
        element(select, 'option', '', text).value = item.value;
      }
      if (![...select.options].some(o => o.value === current)) {
        const saved = row.choices?.find(o => o.value === current)?.label ?? String(current);
        const fallback = element(select, 'option', '', saved + msg(' (unavailable)','（当前不可用）'));
        fallback.value = String(current);
        fallback.disabled = true;
      }
      select.value = String(current);
      if (row.missingSelection && !edits.has(row.id)) {
        // Keep Off a distinct, deliberate choice when a saved file is gone.
        const missing = element(select, 'option', '', msg('Not installed','未安装'));
        missing.disabled = true;
        missing.hidden = true;
        missing.selected = true;
      }
      select.onchange = () => change(select.value);
      control = select;
    } else {
      const input = element(field, 'input');
      if (row.kind === 'toggle') {
        input.type = 'checkbox';
        input.setAttribute('role','switch');
        input.checked = Boolean(current);
        input.onchange = () => change(input.checked);
      } else {
        input.type = 'range';
        input.min = String(row.min);
        input.max = String(row.max);
        input.step = String(row.step);
        input.value = String(current);
        const out = element(field, 'output');
        out.setAttribute('for', label.htmlFor);
        const refresh = () => {
          const n = Number(input.value);
          out.textContent = row.names?.[n] ?? input.value + (row.unit ?? '');
          input.setAttribute('aria-valuetext', out.textContent);
          syncRangeFill(input);
        };
        input.oninput = () => { refresh(); change(Number(input.value)); };
        refresh();
      }
      control = input;
    }
    control.id = label.htmlFor;
    control.setAttribute('aria-label', title(row));
    control.disabled = !enabled(row);
    line.toggleAttribute('data-disabled', control.disabled);
    if (row.help) control.title = row.help;
  }

  async function fetchKeys() {
    const seq = ++serial;
    contents.replaceChildren();
    element(contents,'h3','',t('Keyboard'));
    element(contents,'p','go-note',msg('Loading game commands…','正在加载游戏指令…'));
    try {
      const result = await gameOptions(ctx.target,{keyboard:true, revision:snapshot.revision});
      if (seq !== serial || page !== 'Keyboard') return;
      savedBindings = result.keyboard ?? [];
      bindings = savedBindings.map(b => ({...b}));
      render();
    } catch (error) {
      if (seq !== serial || page !== 'Keyboard') return;
      stale = String(error).includes('PROFILE_CHANGED');
      contents.replaceChildren();
      element(contents,'p','go-note',errorText(error));
      if (!stale) button(contents,t('Reload'),() => void fetchKeys(),'go-secondary');
      update();
    }
  }

  function keyboard() {
    if (savedBindings === null) return void fetchKeys();
    const groups = [...new Set(bindings.map(b => b.group))];
    if (!groups.includes(keyboardGroup)) keyboardGroup = groups[0] ?? '';
    const tools = element(contents,'div','go-key-tools');
    const select = element(tools,'select','game-select');
    select.setAttribute('aria-label',t('Keyboard'));
    for (const group of groups) element(select,'option','',group).value=group;
    select.value = keyboardGroup;
    select.onchange = () => { keyboardGroup = select.value; render(); };
    button(tools,msg('Restore defaults','恢复默认'),() => {
      resetKeys = true;
      for (const b of bindings) { b.key = b.defaultKey; b.name = b.defaultName; }
      render();
    },'go-secondary').disabled = running || stale;
    element(contents,'p','go-note',msg('Select a shortcut and press a key. Delete clears it. Esc cancels.',
      '选择快捷键并按下新键。Delete 清除，Esc 取消。'));
    for (const binding of bindings.filter(b => b.group === keyboardGroup)) {
      const line = element(contents,'div','go-row');
      const label = element(line,'span','go-title',binding.label);
      label.title = binding.help;
      const caption = binding.name || msg('Unassigned','未分配');
      const key = button(line,caption,() => {
        key.focus();
        key.textContent = msg('Press a key…','请按键…');
        key.setAttribute('aria-pressed','true');
      },'go-key');
      key.disabled = running || stale;
      key.setAttribute('aria-label',binding.label + ' · ' + caption);
      key.onblur = () => { key.textContent=caption; key.removeAttribute('aria-pressed'); };
      key.onkeydown = event => {
        if (!key.hasAttribute('aria-pressed') || event.key === 'Tab') return;
        event.preventDefault();
        event.stopPropagation();
        const modified = event.shiftKey || event.ctrlKey || event.altKey || event.metaKey;
        if (event.key === 'Escape' && !modified) return key.blur();
        if (event.repeat || ['Shift','Control','Meta','Alt'].includes(event.key)) return;
        // The desktop keyboard contract uses a virtual key in the low byte.
        const vk = event.keyCode;
        if (event.metaKey || !vk || vk >= 255 || event.isComposing) {
          message(msg('Unsupported key','不支持此按键'),true);
          return;
        }
        if (!modified && (vk === 32 || (event.key === 'Delete' && [27,32,46].includes(binding.key)))) {
          message(msg('The game reserves Esc, Space and Delete. Choose another key or add a modifier.',
            '游戏保留 Esc、空格和 Delete。请选择其他按键或使用组合键。'),true);
          return;
        }
        const code = event.key === 'Delete' && !modified ? 0
          : vk | (event.shiftKey ? 256 : 0) | (event.ctrlKey ? 512 : 0) | (event.altKey ? 1024 : 0);
        const owner = bindings.find(b => b !== binding && b.key === code && code);
        if (owner) {
          message(msg('Already assigned to ','此键已分配给 ') + owner.label,true);
          return;
        }
        if (binding.key !== code) {
          binding.key = code;
          binding.name = code ? [event.altKey && 'Alt',event.ctrlKey && 'Ctrl',event.shiftKey && 'Shift',
            event.key === ' ' ? 'Space' : event.key.toUpperCase()].filter(Boolean).join('+') : '';
        }
        render(contents.scrollTop);
      };
    }
  }

  function category(row: GameRow): Page {
    if (row.id === 'AllowCheats' && snapshot.matchDefaults?.offlineCheats === undefined) return 'offline';
    return section(row);
  }

  function goToMode(mode: 'campaign' | 'skirmish' | 'multiplayer') {
    if (dirty()) return message(msg('Apply or discard your changes first.', '请先应用或撤销更改。'), true);
    ctx.onMode?.(mode);
  }

  function modeLinks() {
    if (!ctx.onMode) return;
    const group = element(contents, 'div', 'go-play-links');
    element(group, 'span', '', text('settingsInMode'));
    for (const id of ['campaign', 'skirmish', 'multiplayer'] as const) {
      button(group, words.nav[id], () => goToMode(id), 'go-secondary');
    }
  }

  let moreOpen = false;
  const secondary: readonly Page[] = ['offline', 'menu', 'Extensions', 'Experimental'];

  function render(scroll = 0) {
    serial++;
    const query = search.value.trim().toLocaleLowerCase();
    const previousTop = nav.scrollTop;
    nav.replaceChildren();
    contents.replaceChildren();
    const available = pages.filter(name =>
      name === 'Quick settings' || name === 'Keyboard' || pageRows(name).length);
    function addTab(parent: HTMLElement, name: Page) {
      const tab = button(parent, pageTitle(name), () => {
        search.value = '';
        page = name;
        if (!secondary.includes(name)) moreOpen = false;
        render();
      });
      tab.dataset.page = name;
      tab.setAttribute('aria-current',!query && name === page ? 'page' : 'false');
    }
    for (const name of available) if (!secondary.includes(name)) addTab(nav, name);
    if (available.some(name => secondary.includes(name))) {
      const more = element(nav, 'details', 'go-more');
      element(more, 'summary', '', text('moreSettings'));
      more.open = moreOpen || (!query && secondary.includes(page));
      more.ontoggle = () => {
        if (!more.isConnected) return;
        if (more.open && !moreOpen) nav.scrollTop = nav.scrollHeight;
        moreOpen = more.open;
      };
      for (const name of available) if (secondary.includes(name)) addTab(more, name);
    }
    nav.scrollTop = previousTop;
    if (query) {
      const results = [...rows.values()].filter(row =>
        [title(row), row.label, row.id, row.help, pageTitle(category(row))]
          .some(label => label?.toLocaleLowerCase().includes(query)));
      element(contents, 'h3', '', results.length ? text('find') : text('noResults'));
      if (!results.length || results.some(row => category(row) === 'menu')) modeLinks();
      for (const row of results) addRow(row);
    } else if (page === 'Keyboard') keyboard();
    else {
      element(contents,'h3','',pageTitle(page));
      if (page === 'menu' || page === 'offline') {
        element(contents, 'p', 'go-note', text(page === 'menu' ? 'direct' : 'sharedOffline'));
        modeLinks();
      }
      for (const row of pageRows(page)) {
        if (page === 'Quick settings' && row.id === 'Zoom') element(contents,'h4','',t('Display'));
        if (page === 'Quick settings' && row.id === 'InGameMusic') element(contents,'h4','',t('Audio'));
        addRow(row);
      }
      if (page === 'Gameplay') modeLinks();
    }
    contents.scrollTop = scroll;
    update();
  }

  host.addEventListener('engine-exit', () => {
    running = false;
    if (dirty()) { stale = true; update(); }
    else void reload();
  });
  host.addEventListener('keydown', e => {
    if (e.key === 'Escape' && dirty()) {
      e.stopPropagation();
      message(msg('Apply or discard your changes first.', '请先应用或撤销更改。'),true);
    }
  });
  void reload();
  return {
    canLeave: () => {
      if (pending && dirty()) return false;
      if (!dirty()) return true;
      message(msg('Apply or discard your changes first.', '请先应用或撤销更改。'),true);
      return false;
    },
  };
}
