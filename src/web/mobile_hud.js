// The browser's touch HUD (experiment): a page overlay over the game canvas
// that stands in for the sidebar and the command bar on a phone or tablet.
// The engine publishes what it shows (updateMobileHud) and receives each
// press as one JSON line (the `send` callback); see src/web/mobile_hud.rs.

const TABS = ["建筑", "防御", "步兵", "载具"];
const ORDERS = [
  ["attackMove", "攻击移动"],
  ["forceFire", "强制攻击"],
  ["guard", "守卫"],
  ["deploy", "部署"],
  ["scatter", "散开"],
  ["stop", "停止"],
];
const LONG_PRESS_MS = 450;

let hud = null;

export function mobileHudWanted() {
  try {
    const query = new URLSearchParams(location.search).get("hud");
    if (query === "1") return true;
    if (query === "0") return false;
    const stored = localStorage.getItem("vera.touchHud");
    if (stored === "1") return true;
    if (stored === "0") return false;
  } catch (_) {
    // Storage can be unavailable; fall back to the pointer test.
  }
  return matchMedia("(hover: none) and (pointer: coarse)").matches;
}

const STYLE = `
.vhud{position:fixed;pointer-events:none;font:13px/1.25 system-ui,-apple-system,"PingFang SC","Microsoft YaHei",sans-serif;color:#e8edf2;user-select:none;-webkit-user-select:none;-webkit-touch-callout:none;touch-action:none}
.vhud[hidden],.vhud [hidden]{display:none!important}
.vhud *{box-sizing:border-box}
.vhud .p{pointer-events:auto}
.vhud .btn{background:rgba(14,20,26,.82);border:1px solid rgba(160,180,200,.28);border-radius:8px;color:inherit;padding:6px 10px;font:inherit;display:flex;align-items:center;justify-content:center;gap:4px;white-space:nowrap}
.vhud .btn:active{background:rgba(60,80,100,.9)}
.vhud .on{border-color:#e0b040;background:rgba(80,60,10,.88);color:#ffd970}
.vhud .warn{border-color:#d05050;color:#ff9090}
.vhud .row{position:absolute;display:flex;gap:6px}
.vhud .top{top:6px;left:50%;transform:translateX(-50%)}
.vhud .pill{padding:5px 10px;font-weight:600}
.vhud .money{color:#ffd970}
.vhud .radarbtns{position:absolute;display:flex;gap:6px}
.vhud .tr{position:absolute;top:6px;display:flex;gap:6px}
.vhud .side{position:absolute;top:0;right:0;bottom:0;width:188px;background:rgba(10,14,18,.9);border-left:1px solid rgba(160,180,200,.2);display:flex;flex-direction:column;padding:6px;gap:6px}
.vhud .tabs{display:grid;grid-template-columns:repeat(4,1fr);gap:4px;width:100%}
.vhud .tab{position:relative;padding:6px 0;font-size:12px}
.vhud .tab.sel{border-color:#3fb37f;background:rgba(20,60,40,.9)}
.vhud .tab.dis{opacity:.4}
.vhud .tab .dot{position:absolute;top:3px;right:4px;width:6px;height:6px;border-radius:3px;background:#3fdc8f}
.vhud .tools{display:flex;gap:4px}
.vhud .tools .btn{flex:1;padding:4px 0;font-size:12px}
.vhud .grid{flex:1;overflow-y:auto;display:grid;grid-template-columns:1fr 1fr;gap:5px;align-content:start;-webkit-overflow-scrolling:touch;touch-action:pan-y}
.vhud .card{position:relative;flex-direction:column;align-items:flex-start;justify-content:space-between;height:56px;padding:5px 6px;overflow:hidden}
.vhud .card .n{font-size:12px;font-weight:600;max-width:100%;overflow:hidden;text-overflow:ellipsis}
.vhud .card .s{display:flex;justify-content:space-between;width:100%;font-size:11px;color:#b8c4d0}
.vhud .card .bar{position:absolute;left:0;bottom:0;height:3px;width:0;background:#3fdc8f}
.vhud .card.ready{border-color:#3fdc8f}
.vhud .card.ready .st{color:#3fdc8f;font-weight:700}
.vhud .card.hold .st{color:#e0b040}
.vhud .card.off{opacity:.45}
.vhud .card .q{position:absolute;top:4px;right:5px;font-size:11px;color:#ffd970}
.vhud .hint{font-size:11px;color:#8a98a6;line-height:1.35}
.vhud .collapse{padding:7px 0}
.vhud .opener{position:absolute;right:0;top:50%;transform:translateY(-50%);border-radius:8px 0 0 8px;padding:14px 6px;writing-mode:vertical-rl}
.vhud .bl{position:absolute;left:8px;bottom:8px;display:flex;flex-direction:column;gap:6px}
.vhud .groups{display:flex;gap:5px}
.vhud .grp{flex-direction:column;width:38px;height:40px;padding:2px 0;gap:0}
.vhud .grp .c{font-size:10px;color:#9fb0c0}
.vhud .picked{position:absolute;bottom:8px;display:flex;gap:5px;align-items:stretch}
.vhud .unit{flex-direction:column;padding:4px 10px;gap:2px}
.vhud .unit .c{font-size:11px;color:#9fdcb8}
.vhud .orders{position:absolute;bottom:8px;display:grid;grid-template-columns:repeat(3,64px);gap:5px}
.vhud .orders .btn{height:38px;padding:0;font-size:12px}
.vhud .pop{position:absolute;display:flex;flex-direction:column;gap:5px;padding:6px;background:rgba(10,14,18,.96);border:1px solid rgba(160,180,200,.35);border-radius:10px;width:150px}
.vhud .pop .t{font-weight:700;font-size:12px;padding:2px 4px}
.vhud .toast{position:absolute;left:50%;top:48px;transform:translateX(-50%);background:rgba(10,14,18,.92);padding:6px 12px;border-radius:8px;font-size:12px;transition:opacity .3s}
`;

function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

// A control that takes taps and long presses and never lets the touch reach
// the canvas under the overlay.
function press(node, onTap, onLong) {
  node.classList.add("p");
  let timer = 0;
  let fired = false;
  let start = null;
  const stop = (event) => event.stopPropagation();
  node.addEventListener("pointerdown", (event) => {
    stop(event);
    fired = false;
    start = [event.clientX, event.clientY];
    if (onLong) {
      clearTimeout(timer);
      timer = setTimeout(() => {
        fired = true;
        onLong(event, node);
      }, LONG_PRESS_MS);
    }
  });
  node.addEventListener("pointermove", (event) => {
    stop(event);
    if (start && Math.hypot(event.clientX - start[0], event.clientY - start[1]) > 12) {
      clearTimeout(timer);
      start = null;
    }
  });
  node.addEventListener("pointerup", (event) => {
    stop(event);
    clearTimeout(timer);
    if (!fired && start) onTap(event, node);
    start = null;
  });
  node.addEventListener("pointercancel", (event) => {
    stop(event);
    clearTimeout(timer);
    start = null;
  });
  node.addEventListener("contextmenu", (event) => event.preventDefault());
  return node;
}

// Keep one node per key across updates, so a press in progress survives the
// next state; `make` builds a node, `fill` writes its current state.
function keyed(container, cache, entries, make, fill) {
  const live = new Set();
  const nodes = entries.map(([key, value]) => {
    live.add(key);
    let node = cache.get(key);
    if (!node) {
      node = make(key);
      cache.set(key, node);
    }
    node.__value = value;
    fill(node, value);
    return node;
  });
  for (const key of [...cache.keys()]) if (!live.has(key)) cache.delete(key);
  const same =
    container.children.length === nodes.length &&
    nodes.every((node, index) => container.children[index] === node);
  if (!same) container.replaceChildren(...nodes);
}

function money(value) {
  return "$" + Math.max(0, value | 0).toLocaleString("en-US");
}

export function mountMobileHud(canvas, send) {
  unmountMobileHud();
  const post = (command) => send(JSON.stringify(command));
  const style = el("style");
  style.textContent = STYLE;
  document.head.appendChild(style);
  const root = el("div", "vhud");
  root.hidden = true;
  document.body.appendChild(root);

  const state = { tab: null, collapsed: false, last: null, pop: null };
  const superNodes = new Map();
  const cardNodes = new Map();
  const unitNodes = new Map();

  // Top bar: money, power, superweapons.
  const top = el("div", "row top");
  const moneyPill = el("div", "btn pill money");
  const powerPill = el("div", "btn pill");
  const supers = el("div", "row");
  supers.style.position = "static";
  top.append(moneyPill, powerPill, supers);

  // Under the radar.
  const radarButtons = el("div", "radarbtns");
  radarButtons.append(
    press(el("div", "btn", "⌂ 回基地"), () => post({ c: "base" })),
    press(el("div", "btn", "◎ 事件"), () => post({ c: "event" })),
  );

  // Top right, left of the sidebar.
  const topRight = el("div", "tr");
  topRight.append(
    press(el("div", "btn", "💬"), () => post({ c: "chat" })),
    press(el("div", "btn", "☰"), () => post({ c: "menu" })),
  );

  // The production column.
  const side = el("div", "side p");
  const tabs = el("div", "tabs");
  const tabNodes = TABS.map((label, index) => {
    const node = press(el("div", "btn tab", label), () => {
      state.tab = index;
      post({ c: "tab", tab: index });
      render();
    });
    tabs.appendChild(node);
    return node;
  });
  const tools = el("div", "tools");
  const repair = press(el("div", "btn", "修理"), () => post({ c: "repair" }));
  const sell = press(el("div", "btn", "出售"), () => post({ c: "sell" }));
  tools.append(repair, sell);
  const grid = el("div", "grid");
  grid.addEventListener("pointerdown", (event) => event.stopPropagation());
  const hint = el("div", "hint", "点图标：排一个 · 长按：+5、暂停/取消");
  const collapse = press(el("div", "btn collapse", "收起生产栏 ›"), () => {
    state.collapsed = true;
    render();
  });
  side.append(tabs, tools, grid, hint, collapse);
  const opener = press(el("div", "btn opener", "生产栏 ‹"), () => {
    state.collapsed = false;
    render();
  });

  // Bottom left: the select box switch, all combatants, teams.
  const bottomLeft = el("div", "bl");
  const firstRow = el("div", "groups");
  const boxSelect = press(el("div", "btn"), () => {
    post({ c: "boxSelect", on: !(state.last && state.last.boxSelect) });
  });
  firstRow.append(
    boxSelect,
    press(el("div", "btn", "全选战斗单位"), () => post({ c: "combat" })),
  );
  const groups = el("div", "groups");
  const groupNodes = [1, 2, 3, 4, 5].map((n) => {
    const node = el("div", "btn grp");
    const label = el("div", "", String(n));
    const count = el("div", "c", "空");
    node.append(label, count);
    press(
      node,
      () => post({ c: "group", n }),
      () => {
        post({ c: "group", n, assign: true });
        toast(`已编为 ${n} 队`);
      },
    );
    groups.appendChild(node);
    return count;
  });
  bottomLeft.append(firstRow, groups);

  // Bottom middle: what is selected.
  const selection = el("div", "picked");

  // Bottom right: orders.
  const orders = el("div", "orders");
  const orderNodes = {};
  for (const [order, label] of ORDERS) {
    orderNodes[order] = press(el("div", "btn", label), () => post({ c: "order", order }));
    orders.appendChild(orderNodes[order]);
  }

  const toastNode = el("div", "toast");
  toastNode.style.opacity = "0";
  let toastTimer = 0;
  function toast(text) {
    toastNode.textContent = text;
    toastNode.style.opacity = "1";
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toastNode.style.opacity = "0"), 1200);
  }

  root.append(top, radarButtons, topRight, side, opener, bottomLeft, selection, orders, toastNode);

  function closePop() {
    if (state.pop) state.pop.remove();
    state.pop = null;
  }

  function openPop(item, anchor) {
    closePop();
    const pop = el("div", "pop p");
    pop.addEventListener("pointerdown", (event) => event.stopPropagation());
    pop.append(el("div", "t", item.name));
    const add = (label, command) =>
      pop.appendChild(
        press(el("div", "btn", label), () => {
          post(command);
          closePop();
        }),
      );
    add("+5", { c: "cameo", id: item.id, shift: true });
    add(item.building || item.hold || item.ready || item.queued ? "暂停 / 取消" : "取消", {
      c: "cameo",
      id: item.id,
      right: true,
    });
    pop.appendChild(press(el("div", "btn", "关闭"), closePop));
    const box = anchor.getBoundingClientRect();
    const rootBox = root.getBoundingClientRect();
    pop.style.right = `${rootBox.right - box.left + 6}px`;
    pop.style.top = `${Math.max(4, box.top - rootBox.top - 10)}px`;
    root.appendChild(pop);
    state.pop = pop;
  }

  function place() {
    const box = canvas.getBoundingClientRect();
    root.style.left = `${box.left}px`;
    root.style.top = `${box.top}px`;
    root.style.width = `${box.width}px`;
    root.style.height = `${box.height}px`;
    // Just above the canvas, whatever layer the page gave it.
    root.style.zIndex = String((parseInt(getComputedStyle(canvas).zIndex, 10) || 0) + 1);
    return box;
  }

  function render() {
    const s = state.last;
    if (!s || !s.inGame) {
      root.hidden = true;
      closePop();
      return;
    }
    root.hidden = false;
    const box = place();
    const sideWidth = state.collapsed || s.observer ? 0 : 188;
    side.hidden = sideWidth === 0;
    opener.hidden = !state.collapsed || !!s.observer;

    moneyPill.textContent = money(s.credits);
    const power = s.power || { out: 0, drain: 0, low: false };
    powerPill.textContent = `⚡ 电力 ${power.out} / ${power.drain}`;
    powerPill.classList.toggle("warn", !!power.low);

    keyed(
      supers,
      superNodes,
      (s.supers || []).map((sw) => [sw.section, sw]),
      () => press(el("div", "btn pill"), (event, node) => {
        const sw = node.__value;
        if (sw.ready) post({ c: "super", section: sw.section });
      }),
      (node, sw) => {
        const label = sw.ready ? "就绪" : sw.online ? `${Math.floor(sw.progress * 100)}%` : "离线";
        node.textContent = `${sw.name} ${label}`;
        node.classList.toggle("on", !!(sw.ready || sw.armed));
      },
    );

    // Radar buttons sit under the radar, the top-right ones left of the column.
    const radar = s.radar || [0, 0, 0.18, 0.28];
    radarButtons.style.left = `${radar[0] * box.width + 4}px`;
    radarButtons.style.top = `${(radar[1] + radar[3]) * box.height + 8}px`;
    topRight.style.right = `${sideWidth + 8}px`;
    orders.style.right = `${sideWidth + 8}px`;

    // Tabs: the engine's active tab unless the player just picked one.
    const items = s.items || [];
    const engineTab = (s.tabs || []).findIndex((tab) => tab.active);
    if (state.tab === null || engineTab === state.tab) state.tab = null;
    const shown = state.tab ?? Math.max(0, engineTab);
    tabNodes.forEach((node, index) => {
      node.classList.toggle("sel", index === shown);
      const tab = (s.tabs || [])[index];
      node.classList.toggle("dis", !!(tab && tab.disabled));
      const ready = items.some((item) => item.tab === index && item.ready);
      let dot = node.querySelector(".dot");
      if (ready && !dot) node.appendChild(el("span", "dot"));
      if (!ready && dot) dot.remove();
    });
    repair.classList.toggle("on", !!s.repair);
    sell.classList.toggle("on", !!s.sell);

    keyed(
      grid,
      cardNodes,
      items.filter((item) => item.tab === shown).map((item) => [item.id, item]),
      () => {
        const card = el("div", "btn card");
        card.append(el("div", "n"), el("div", "s"), el("div", "q"), el("div", "bar"));
        card.children[1].append(el("span"), el("span", "st"));
        return press(
          card,
          (event, node) => post({ c: "cameo", id: node.__value.id }),
          (event, node) => openPop(node.__value, node),
        );
      },
      (card, item) => {
        const [name, status, queued, bar] = card.children;
        name.textContent = item.name || item.id;
        let st = "";
        if (item.ready) st = "完成";
        else if (item.hold) st = "暂停";
        else if (item.building) st = `${Math.floor(item.progress * 100)}%`;
        status.children[0].textContent = item.cost != null ? `$${item.cost}` : "";
        status.children[1].textContent = st;
        queued.textContent = item.queued > 1 ? `×${item.queued}` : "";
        bar.style.width = item.building || item.hold ? `${Math.round(item.progress * 100)}%` : "0";
        card.classList.toggle("ready", !!item.ready);
        card.classList.toggle("hold", !!item.hold);
        card.classList.toggle("off", !item.enabled && !item.ready);
        card.classList.toggle("on", !!item.armed);
      },
    );

    boxSelect.textContent = `⬚ 框选：${s.boxSelect ? "开" : "关"}`;
    boxSelect.classList.toggle("on", !!s.boxSelect);
    (s.groups || []).forEach((count, index) => {
      groupNodes[index].textContent = count ? `×${count}` : "空";
    });

    const picked = s.selection || [];
    const entries = picked.slice(0, 4).map((unit) => [unit.id, unit]);
    if (picked.length) entries.push(["", null]);
    keyed(
      selection,
      unitNodes,
      entries,
      (key) =>
        key === ""
          ? press(el("div", "btn", "✕"), () => post({ c: "deselect" }))
          : press(el("div", "btn unit"), (event, node) =>
              post({ c: "selectType", id: node.__value.id }),
            ),
      (node, unit) => {
        if (!unit) return;
        if (!node.children.length) node.append(el("div"), el("div", "c"));
        node.children[0].textContent = unit.name;
        node.children[1].textContent = `×${unit.count}`;
      },
    );
    selection.hidden = picked.length === 0;
    // Between the teams and the orders.
    const leftEdge = bottomLeft.getBoundingClientRect().right - box.left + 8;
    selection.style.left = `${leftEdge}px`;

    orderNodes.attackMove.classList.toggle("on", !!s.attackMove);
    orderNodes.forceFire.classList.toggle("on", !!s.forceFire);
  }

  // Any press outside the open menu closes it first.
  const onOutside = (event) => {
    if (state.pop && !state.pop.contains(event.target)) closePop();
  };
  document.addEventListener("pointerdown", onOutside, true);

  const onResize = () => state.last && render();
  window.addEventListener("resize", onResize);
  hud = {
    root,
    style,
    onResize,
    onOutside,
    update(json) {
      try {
        state.last = JSON.parse(json);
      } catch (_) {
        return;
      }
      render();
    },
  };
}

export function updateMobileHud(json) {
  if (hud) hud.update(json);
}

export function unmountMobileHud() {
  if (!hud) return;
  window.removeEventListener("resize", hud.onResize);
  document.removeEventListener("pointerdown", hud.onOutside, true);
  hud.root.remove();
  hud.style.remove();
  hud = null;
}
