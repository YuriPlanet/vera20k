import { Node, NodeKind, NodeProps, NO_HANDLE, Prop, Ui } from '@vera20k/sdk/client';
import { A } from './assets';
const TEXT = 0xffffff;
@external("vera:client@1.0","client_set")
declare function setValue(node: i64, prop: i32, value: i64): i32;
@external("vera:client@1.0","client_set_bytes")
declare function setBytes(node: i64, prop: i32, at: usize, len: i32): i32;
@external("vera:client@1.0","client_storage_write")
declare function saveBytes(key: usize, keyLen: i32, at: usize, len: i32): i32;

// Append-only node properties added after the pinned SDK revision.
export const Draggable: Prop = 250,
  ArtFit: Prop = 251;
export const OWN = 0,
  STRETCH = 1,
  CUT = 2;
export const SHADE = 0;
function nameOf(i: i32): Pen {
  return say('Q').num(i);
}
const FILES: usize = memory.data(A.COUNT * 16);
function setArt(node: i64, art: i32): void {
  const at = FILES + ((<usize>art) << 4);
  setBytes(node, Prop.Art, at, load<u8>(at, 15));
}

const WIDE: usize = memory.data<u8>([
  4, 2, 5, 6, 5, 9, 8, 2, 3, 3, 3, 6, 2, 4, 2, 3, 5, 4, 5, 5, 5, 5, 5, 5, 5, 5, 2, 2, 5, 5, 5, 5, 10, 7, 6, 6, 6, 5,
  5, 6, 6, 2, 5, 6, 5, 7, 6, 6, 6, 7, 6, 6, 6, 6, 7, 11, 7, 6, 5, 3, 3, 3, 5, 6, 3, 5, 6, 5, 6, 5, 3, 6, 6, 2, 2, 5,
  2, 8, 6, 6, 6, 6, 4, 5, 3, 6, 5, 9, 6, 5, 5, 4, 2, 4, 6, 0,
]);
const MOST = 240,
  PAD: usize = memory.data(256);

export class Pen {
  n: i32 = 0;
  w: i32 = 0;
  mark: u64 = 0;
  @inline
  add(c: u32): void {
    store<u8>(PAD + <usize>this.n, c);
    this.n++;
    this.w += (this.w ? 1 : 0) + <i32>load<u8>(WIDE + <usize>c - 32);
    this.mark = (this.mark ^ c) * 0x100000001b3;
  }
  s(words: string): Pen {
    let from = changetype<usize>(words),
      to = PAD + <usize>this.n,
      w = this.w + (this.w ? 1 : 0),
      mark = this.mark;
    const len = min(words.length, MOST - this.n),
      end = from + ((<usize>len) << 1);
    if (len <= 0) return this;
    while (from < end) {
      const c = <usize>load<u16>(from);
      store<u8>(to, <u8>c);
      w += <i32>load<u8>(WIDE + c - 32) + 1;
      mark = (mark ^ c) * 0x100000001b3;
      from += 2;
      to++;
    }
    this.n += len;
    this.w = w - 1;
    this.mark = mark;
    return this;
  }
  raw(from: usize, len: i32): Pen {
    for (let i = 0; i < len && this.n < MOST; i++) this.add(load<u8>(from + i));
    return this;
  }
  num(v: i32): Pen {
    if (v < 0) {
      this.add(45);
      v = -v;
    }
    if (v >= 10) this.num(v / 10);
    this.add(48 + (v % 10));
    return this;
  }
  money(v: i32): Pen {
    v = abs(v);
    this.add(36);
    if (v < 1000) return this.num(v);
    this.num(v / 1000);
    this.add(44);
    v %= 1000;
    this.add(48 + v / 100);
    this.add(48 + ((v / 10) % 10));
    this.add(48 + (v % 10));
    return this;
  }
  signedMoney(v: i32): Pen {
    this.add(v < 0 ? 45 : 43);
    return this.money(v);
  }
  rate(v: i32): Pen {
    this.add(v < 0 ? 45 : 43);
    return this.money(v).s('/min');
  }
  rateShort(v: i32): Pen {
    this.add(v < 0 ? 45 : 43);
    return this.money(v).s('/m');
  }
  clock(seconds: i32): Pen {
    const s = max(0, seconds);
    this.num(s / 60);
    this.add(58);
    this.add(48 + (s % 60) / 10);
    this.add(48 + ((s % 60) % 10));
    return this;
  }
  store(key: string): void {
    const k = min(key.length, 15);
    for (let i = 0; i < k; i++) store<u8>(KEY + i, key.charCodeAt(i));
    saveBytes(KEY, k, PAD, this.n);
  }
  keep(to: usize, room: i32): i32 {
    const n = min(this.n, room);
    memory.copy(to, PAD, n);
    return n;
  }
}
const pen = new Pen();
const KEY: usize = memory.data(16);
export function say(words: string = ''): Pen {
  pen.n = 0;
  pen.w = 0;
  pen.mark = 0xcbf29ce484222325;
  return pen.s(words);
}

@unmanaged
class Spot {
  node: i64;
  mark: u64;
  x: i32;
  y: i32;
  w: i32;
  h: i32;
  art: i32;
  fit: i32;
  color: i32;
  on: bool;
  live: bool;
  used: bool;
  make(kind: NodeKind, props: NodeProps): void {
    this.node = Ui.createWith(kind, NO_HANDLE, props.with(Prop.Visible, 0));
    this.art = -1;
    this.color = -1;
    this.live = true;
  }
  @inline
  put(x: i32, y: i32, w: i32, h: i32): void {
    if (this.x != x) {
      setValue(this.node, Prop.X, x);
      this.x = x;
    }
    if (this.y != y) {
      setValue(this.node, Prop.Y, y);
      this.y = y;
    }
    if (this.w != w) {
      setValue(this.node, Prop.Width, w);
      this.w = w;
    }
    if (this.h != h) {
      setValue(this.node, Prop.Height, h);
      this.h = h;
    }
    if (!this.on) {
      setValue(this.node, Prop.Visible, 1);
      this.on = true;
    }
  }
  @inline
  hide(): void {
    if (this.on) {
      setValue(this.node, Prop.Visible, 0);
      this.on = false;
    }
  }
}

const EACH = 64,
  ROOM = 900,
  PILE: usize = memory.data(EACH * ROOM, 8);
let taken = 0;
function some(n: i32): i32 {
  const first = taken;
  taken += n;
  assert(taken <= ROOM);
  return first;
}
@inline
function spot(i: i32): Spot {
  return changetype<Spot>(PILE + ((<usize>i) << 6));
}

export class Shelf {
  private a: i32;
  private b: i32;
  private p: i32 = 0;
  private t: i32 = 0;
  private wasP: i32 = 0;
  private wasT: i32 = 0;
  constructor(
    private size: i32,
    private lines: i32
  ) {
    this.a = some(size);
    this.b = some(lines);
  }
  makePics(): void {
    for (let i = 0; i < this.size; i++) spot(this.a + i).make(NodeKind.Image, new NodeProps());
  }
  makeWords(): void {
    for (let i = 0; i < this.lines; i++) {
      const s = spot(this.b + i);
      s.make(NodeKind.Text, new NodeProps());
      Node.setBackdrop(s.node, false);
    }
  }
  pic(art: i32, x: i32, y: i32, w: i32, h: i32, fit: i32 = STRETCH): void {
    if (w < 1 || h < 1 || this.p >= this.size) return;
    const s = spot(this.a + this.p++);
    if (s.art != art) {
      setArt(s.node, art);
      s.art = art;
    }
    if (s.fit != fit) {
      setValue(s.node, ArtFit, fit);
      s.fit = fit;
    }
    s.put(x, y, w, h);
  }
  text(words: Pen, x: i32, y: i32, color: i32 = TEXT, side: i32 = 0): i32 {
    const w = words.w;
    if (words.n == 0 || this.t >= this.lines) return w;
    const s = spot(this.b + this.t++);
    if (s.mark != words.mark) {
      setBytes(s.node, Prop.Label, PAD, words.n);
      s.mark = words.mark;
    }
    if (s.color != color) {
      setValue(s.node, Prop.Tint, color);
      s.color = color;
    }
    s.put(side == 1 ? x - w / 2 : side == 2 ? x - w : x, y - 4, 0, 0);
    return w;
  }
  stamp(words: Pen, x: i32, y: i32, color: i32, side: i32 = 0): i32 {
    this.text(words, x + 1, y + 1, SHADE, side);
    return this.text(words, x, y, color, side);
  }
  box(art: i32, x: i32, y: i32, w: i32, h: i32): void {
    this.pic(art, x, y, w, 1);
    this.pic(art, x, y + h - 1, w, 1);
    this.pic(art, x, y + 1, 1, h - 2);
    this.pic(art, x + w - 1, y + 1, 1, h - 2);
  }
  done(): void {
    for (let i = this.p; i < this.wasP; i++) spot(this.a + i).hide();
    for (let i = this.t; i < this.wasT; i++) spot(this.b + i).hide();
    this.wasP = this.p;
    this.wasT = this.t;
    this.p = 0;
    this.t = 0;
  }
}

export class Holds {
  private a: i32;
  private n: i32 = 0;
  constructor(room: i32) {
    this.a = some(room);
  }
  add(clickable: bool, draggable: bool): Node {
    const s = spot(this.a + this.n++);
    s.make(
      NodeKind.Image,
      new NodeProps()
        .with(Prop.Clickable, clickable ? 1 : 0)
        .with(Draggable, draggable ? 1 : 0)
        .with(Prop.Hoverable, 1)
    );
    return s.node;
  }
  button(art: i32): Node {
    const s = spot(this.a + this.n++);
    s.make(NodeKind.Button, new NodeProps());
    setArt(s.node, art);
    s.art = art;
    return s.node;
  }
  at(i: i32): Node {
    return spot(this.a + i).node;
  }
  warm(): void {
    const spare = Ui.createWith(NodeKind.Image, NO_HANDLE, new NodeProps().with(Prop.Visible, 0));
    for (let i = 0; i < A.COUNT; i++) {
      const at = FILES + ((<usize>i) << 4);
      store<u8>(at, nameOf(i).s('.png').keep(at, 15), 15);
    }
    for (let i = 0; i < A.COUNT; i++) setArt(spare, i);
  }
  find(node: Node): i32 {
    for (let i = 0; i < this.n; i++) if (spot(this.a + i).node == node) return i;
    return -1;
  }
  put(i: i32, x: i32, y: i32, w: i32, h: i32): void {
    const s = spot(this.a + i);
    s.used = true;
    s.put(x, y, w, h);
  }
  press(i: i32, art: i32, x: i32, y: i32, w: i32, h: i32, live: bool = true, fit: i32 = OWN): void {
    const s = spot(this.a + i);
    if (s.fit != fit) {
      setValue(s.node, ArtFit, fit);
      s.fit = fit;
    }
    if (s.art != art) {
      setArt(s.node, art);
      s.art = art;
    }
    if (s.live != live) {
      setValue(s.node, Prop.Enabled, live ? 1 : 0);
      s.live = live;
    }
    s.used = true;
    s.put(x, y, w, h);
  }
  done(keep: i32): void {
    for (let i = 0; i < this.n; i++) {
      const s = spot(this.a + i);
      if (!s.used && i != keep) s.hide();
      s.used = false;
    }
  }
}
