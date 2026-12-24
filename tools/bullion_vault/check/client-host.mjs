// Drive the shipped client through its events, nodes and order packets.
import { readFileSync } from 'node:fs';
const wasm = new WebAssembly.Module(readFileSync('../../data/Mods/BullionVault/ui.wasm'));
const P = {
  Type: 0,
  Owner: 1,
  Health: 3,
  X: 6,
  Y: 7,
  Mission: 12,
  Selected: 31,
  Name: 78,
  Money: 82,
  Height: 93,
  Enabled: 101,
  Label: 151,
  Art: 152,
  Width: 153,
  Visible: 156,
  Dismissable: 157,
  Clickable: 158,
  Hoverable: 159,
  Tint: 166,
  Viewer: 170,
  UnderConstruction: 184,
  Backdrop: 229,
  OnMap: 239,
  Draggable: 250,
  ArtFit: 251,
};
export class Game {
  constructor({ w = 1024, h = 768, side = 168, bar = 32, cash = 12400, ox = 0, oy = 0, now = 13200 } = {}) {
    Object.assign(this, {
      w,
      h,
      ox,
      oy,
      bar,
      vw: w - side - ox,
      vh: h - bar - oy,
      cash,
      now,
      nodes: new Map(),
      next: 1,
      vars: new Map(),
      names: new Map(),
      store: new Map(),
      log: [],
      sent: [],
      hover: 0,
      held: 0,
      px: 0,
      py: 0,
      events: [],
      writes: 0,
      owner: 1n,
      BTN: 1,
      NOTIFY: 6,
      CLICK: 0,
      HOVER: 1,
      SEL: 5,
      site: true,
      selected: [],
    });
    const mem = () => new DataView(this.x.memory.buffer),
      str = (p, l) => Buffer.from(this.x.memory.buffer, p, l).toString('utf8'),
      out64 = (p, v) => mem().setBigInt64(p, BigInt(v), true);
    const id = (n) => {
      if (!this.names.has(n)) this.names.set(n, this.names.size + 1);
      return this.names.get(n);
    };
    this.id = id;
    const g = this;
    const imp = {
      client_frame: () => g.now,
      client_log: (p, l) => {
        g.log.push(str(p, l));
      },
      client_lookup: (k, p, l, o) => {
        out64(o, 0);
        mem().setInt32(o, id(str(p, l)), true);
        return 0;
      },
      client_var_get: (s, v, o) => {
        const n = [...g.names].find((e) => e[1] === v)?.[0];
        out64(o, g.vars.get(n) ?? 0);
        return 0;
      },
      client_find: (q, l, o, cap, r) => {
        const m = mem();
        if (l !== 80 || m.getInt32(q + 68, true) !== P.Selected || m.getBigInt64(q + 72, true) !== 1n)
          throw Error('Expected a selected-object query');
        const page = Number(m.getBigInt64(q + 48, true));
        const pages = g.selectionPages ?? [g.selected];
        const hits = pages[page].filter((h) => h !== 77n || g.site).slice(0, cap);
        hits.forEach((h, i) => m.setBigInt64(o + i * 8, h, true));
        m.setInt32(r, hits.length, true);
        m.setInt32(r + 4, 0, true);
        m.setBigInt64(r + 8, page + 1 < pages.length ? BigInt(page + 1) : 0n, true);
        return 0;
      },
      client_node_find: (p, l, o) => {
        const n = str(p, l),
          r = { Battlefield: 9999n, Repair: 9998n }[n];
        out64(o, r ?? 0n);
        return r ? 0 : 1;
      },
      client_node_create: (kind, parent, ps, n, o) => {
        const i = g.next++;
        const N = {
          i,
          kind,
          X: 0,
          Y: 0,
          Width: 0,
          Height: 0,
          Visible: 1,
          Enabled: 1,
          Clickable: 0,
          Hoverable: 0,
          Draggable: 0,
          Dismissable: 0,
          Tint: -1,
          ArtFit: 0,
          Backdrop: 1,
          art: '',
          label: '',
        };
        g.nodes.set(i, N);
        const m = mem();
        for (let k = 0; k < n / 16; k++) {
          g.write(N, m.getInt32(ps + k * 16, true), m.getBigInt64(ps + k * 16 + 8, true));
        }
        out64(o, BigInt(i));
        return 0;
      },
      client_set: (r, p, v) => {
        const N = g.nodes.get(Number(r));
        g.writes++;
        if (!N) throw Error('set on no node ' + r);
        return g.write(N, p, v);
      },
      client_set_bytes: (r, p, ptr, l) => {
        const N = g.nodes.get(Number(r)),
          s = str(ptr, l);
        g.writes++;
        if (p === P.Art) N.art = s;
        else if (p === P.Label) N.label = s;
        else throw Error('bytes ' + p);
        return 0;
      },
      client_get: (r, p, o) => {
        let v = 0n;
        if (r === 9999n && ![P.X, P.Y, P.Width, P.Height].includes(p)) throw Error('battlefield prop ' + p);
        if (r === 9999n) v = BigInt({ [P.X]: g.ox, [P.Y]: g.oy, [P.Width]: g.vw, [P.Height]: g.vh }[p]);
        else if (r === 9998n) v = BigInt(Math.round(((p === P.Height ? 31 : 52) * g.bar) / 32));
        else if (r === 77n || r === 78n)
          v = BigInt(
            {
              [P.Type]: (1n << 48n) | BigInt(id(r === 77n ? 'VTRDC' : 'GAPOWR')),
              [P.Owner]: g.owner,
              [P.Health]: 900,
              [P.OnMap]: +g.site,
              [P.UnderConstruction]: 0,
              [P.Mission]: 5,
              [P.Selected]: +g.selected.includes(r),
            }[p] ?? 0
          );
        else if (p === P.Viewer) v = 1n;
        else if (p === P.Money) v = BigInt(g.cash);
        out64(o, v);
        return 0;
      },
      client_send_message: (p, l) => {
        const m = mem();
        g.sent.push({
          data: Buffer.from(new Uint8Array(g.x.memory.buffer, p, l)),
          mode: m.getUint8(p),
          site: Number(m.getBigInt64(p + 1, true)),
          offer: m.getInt32(p + 9, true),
        });
        return 0;
      },
      client_storage_read: (k, kl, o, cap, lo) => {
        const v = g.store.get(str(k, kl)) ?? '';
        const b = Buffer.from(v);
        Buffer.from(g.x.memory.buffer).set(b.subarray(0, cap), o);
        mem().setInt32(lo, b.length, true);
        return b.length ? 0 : 1;
      },
      client_storage_write: (k, kl, p, l) => {
        g.store.set(str(k, kl), str(p, l));
        return 0;
      },
      client_action: (k, t, p) => {
        if (k === 5) {
          if (mem().getInt32(p + 68, true) !== 0 || mem().getBigInt64(p + 16, true) !== 0n)
            throw Error('Unexpected selection command');
          g.select();
        }
        return 0;
      },
    };
    this.x = new WebAssembly.Instance(wasm, { 'vera:client@1.0': imp }).exports;
  }
  write(N, p, v) {
    v = Number(v);
    const n = Object.keys(P).find((k) => P[k] === p);
    if (!(n in N)) throw Error('prop ' + p);
    if (n === 'ArtFit' && !(v >= 0 && v <= 2)) throw Error('fit ' + v);
    N[n] = v;
    return 0;
  }
  select(...objects) {
    if (this.selected.toString() === objects.toString()) return;
    this.selected = objects;
    this.send(this.SEL, 0);
  }
  send(kind, ref, id = 0, value = 0, data = null, source = 0) {
    this.events.push({ kind, ref: BigInt(ref), id, value, data, source });
  }
  frame(n = 1) {
    for (; n--; ) {
      const ev = this.events.splice(0);
      if (ev.length) {
        const need = ev.length * 32 + ev.reduce((s, e) => s + (e.data?.length ?? 0) + 8, 0);
        const at = 65536 * 200;
        const mem = this.x.memory;
        if (mem.buffer.byteLength < at + need) mem.grow(Math.ceil((at + need - mem.buffer.byteLength) / 65536));
        const d = new DataView(mem.buffer);
        let tail = at + ev.length * 32;
        ev.forEach((e, i) => {
          const r = at + i * 32;
          d.setInt32(r, e.kind, true);
          d.setInt32(r + 4, e.source, true);
          d.setBigInt64(r + 8, e.ref, true);
          d.setInt32(r + 16, e.id, true);
          d.setInt32(r + 20, e.value, true);
          d.setInt32(r + 24, e.data ? tail : 0, true);
          d.setInt32(r + 28, e.data?.length ?? 0, true);
          if (e.data) {
            Buffer.from(mem.buffer).set(e.data, tail);
            tail += e.data.length + 8 - (e.data.length % 8);
          }
        });
        this.x.client_on_events(at, ev.length);
      }
      this.x.client_on_render(0.016, 0);
      this.now++;
    }
  }
  start() {
    this.x.client_init?.();
    this.x.client_on_start?.();
    this.frame(3);
  }
  live(N) {
    return N.Visible && N.Width > 0 && N.Height > 0;
  }
  at(x, y, test) {
    let hit = null;
    for (const N of this.nodes.values())
      if (N.Visible && x >= N.X && y >= N.Y && x < N.X + N.Width && y < N.Y + N.Height && test(N)) hit = N;
    return hit;
  }
  takes(N) {
    return N.Enabled && (N.kind === this.BTN || N.Clickable || N.Draggable);
  }
  move(x, y) {
    this.px = x;
    this.py = y;
    if (this.held) {
      const N = this.held;
      if (!this.dragging && Math.hypot(x - this.sx, y - this.sy) >= 4) {
        this.dragging = true;
        this.send(10, N.i, this.sx, this.sy);
      }
      if (this.dragging) this.send(11, N.i, x, y);
      return this.frame();
    }
    const N = this.at(x, y, (n) => n.Hoverable || this.takes(n)),
      h = N && N.Hoverable ? N.i : 0;
    if (h !== this.hover) {
      if (this.hover) this.send(this.HOVER, this.hover, 0, 0);
      if (h) this.send(this.HOVER, h, 0, 1);
      this.hover = h;
    }
    this.frame();
  }
  down() {
    const N = this.at(this.px, this.py, (n) => this.takes(n));
    this.press = N;
    if (!N) {
      this.map = true;
      return this.frame();
    }
    if (N.Draggable) {
      this.held = N;
      this.sx = this.px;
      this.sy = this.py;
      this.dragging = false;
    } else this.send(this.CLICK, N.i);
    this.frame();
  }
  up() {
    const N = this.held;
    if (N) {
      if (this.dragging) this.send(12, N.i, -1, 1);
      else if (N.Clickable) this.send(this.CLICK, N.i);
    }
    this.held = 0;
    this.dragging = false;
    this.press = null;
    this.frame(2);
  }
  click(x, y) {
    this.move(x, y);
    this.down();
    this.up();
  }
  drag(x, y, X, Y, steps = 8, hold = false) {
    this.move(x, y);
    this.down();
    for (let i = 1; i <= steps; i++)
      this.move(Math.round(x + ((X - x) * i) / steps), Math.round(y + ((Y - y) * i) / steps));
    if (!hold) this.up();
  }
  notify(name, data) {
    this.send(this.NOTIFY, 0, this.id(name), 0, Buffer.from(data));
    this.frame();
  }
}
