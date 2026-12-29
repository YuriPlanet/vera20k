// SPDX-License-Identifier: GPL-3.0-only
// One bounded, explicitly acknowledged presentation baseline per local session.
// Adapted conceptually from the frozen regional runtime's Rect/Stamp/Replica
// contract. Native world coordinates replace that prototype's sliced geometry.
import { randomBytes } from 'node:crypto';

const MAX_CELLS = 4096, MAX_ACTORS = 4096;
const MAX_VIEWPORT_CELLS = 16_384, MAX_REPLICA_ACTORS = 32_768, MAX_VIEW_PAGES = 160;
const MAX_PAGE_ACTOR_ROWS = 256, MAX_PAGE_ACTOR_REMOVALS = 512;
const MAX_PAGE_CELL_ROWS = 512, MAX_PAGE_CELL_REMOVALS = 1024;
export const VIEW_SCHEMA = 'vera20k.spatial.view.v1';
export const VIEW_V2_SCHEMA = 'vera20k.spatial.view.v2';
export const ATTACH_SCHEMA = 'vera20k.spatial.attach.v1';
const MAX_SAFE = Number.MAX_SAFE_INTEGER;
const uint = (n, max = MAX_SAFE) => Number.isSafeInteger(n) && n >= 0 && n <= max;
const exactId = id => typeof id === 'string' && /^(0|[1-9]\d{0,19})$/.test(id) && BigInt(id) <= 0xffffffffffffffffn;
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const cellKey = row => `${row.x},${row.y}`;
const inRect = (row, r) => uint(row?.x, 65535) && uint(row?.y, 65535) && row.x >= r.x && row.x < r.x + r.width && row.y >= r.y && row.y < r.y + r.height;
const exactCounter = (text) => typeof text === 'string' && /^(0|[1-9]\d{0,15})$/.test(text) && BigInt(text) <= BigInt(MAX_SAFE);
const validLabel = text => typeof text === 'string' && text.length > 0 && text.length <= 128 && !/[\u0000-\u001f\u007f]/.test(text);
const CONTROLLERS = new Set(['human', 'ai', 'bot', 'observer']);
function validRosterSeat(roster, seat) {
  if (!Array.isArray(roster) || roster.length === 0 || roster.length > 256 || !seat ||
      typeof seat !== 'object' || Array.isArray(seat) ||
      Object.keys(seat).sort().join(',') !== 'can_issue_orders,house_key,house_name,observer' ||
      typeof seat.can_issue_orders !== 'boolean' || typeof seat.observer !== 'boolean' ||
      !validLabel(seat.house_key) || !validLabel(seat.house_name) || (seat.observer && seat.can_issue_orders)) return false;
  const keys = new Set();
  for (let i = 0; i < roster.length; i++) {
    const entry = roster[i];
    if (!entry || typeof entry !== 'object' || Array.isArray(entry) ||
        Object.keys(entry).sort().join(',') !== 'controller,house_key,house_name,observer,seat_index' ||
        entry.seat_index !== i || !validLabel(entry.house_key) || !validLabel(entry.house_name) ||
        !CONTROLLERS.has(entry.controller) || typeof entry.observer !== 'boolean' ||
        entry.observer !== (entry.controller === 'observer') || keys.has(entry.house_key)) return false;
    keys.add(entry.house_key);
  }
  return roster.some(entry => entry.house_key === seat.house_key && entry.house_name === seat.house_name && entry.observer === seat.observer);
}
export function validRect(r) {
  return r && Object.keys(r).length === 4 && uint(r.x, 65535) && uint(r.y, 65535) &&
    uint(r.width, 65535) && uint(r.height, 65535) && r.width > 0 && r.height > 0 &&
    r.width * r.height <= MAX_CELLS && r.x + r.width <= 65535 && r.y + r.height <= 65535;
}
export function validViewport(r) {
  return r && Object.keys(r).length === 4 && uint(r.x, 65535) && uint(r.y, 65535) &&
    uint(r.width, 65535) && uint(r.height, 65535) && r.width > 0 && r.height > 0 &&
    r.width * r.height <= MAX_VIEWPORT_CELLS && r.x + r.width <= 65535 && r.y + r.height <= 65535;
}
function index(rows, max, key, validate, label) {
  if (!Array.isArray(rows) || rows.length > max) throw new Error(`${label} view row budget exceeded`);
  const out = new Map();
  for (const row of rows) {
    if (!validate(row)) throw new Error(`invalid ${label} view row`);
    const id = key(row);
    if (out.has(id)) throw new Error(`duplicate ${label} view identity`);
    out.set(id, row);
  }
  return out;
}
function diff(previous, next) {
  return { upsert: [...next].filter(([id, row]) => !same(previous.get(id), row)).map(([, row]) => row),
    remove: [...previous.keys()].filter(id => !next.has(id)) };
}
function validate(view, rect) {
  const invalid = reason => { throw new Error(`invalid native view manifest: ${reason}`); };
  if (view?.schema !== VIEW_SCHEMA) invalid('schema');
  if (!uint(view.tick) || !uint(view.binary_frame, 0xffffffff)) invalid('tick or binary_frame');
  if (!uint(view.map_width, 65535) || !uint(view.map_height, 65535) ||
      view.map_width === 0 || view.map_height === 0) invalid('map dimensions');
  if (!validRect(view.rect) || !['x', 'y', 'width', 'height'].every(k => view.rect[k] === rect[k]))
    invalid('native rectangle differs from requested rectangle');
  if (rect.x + rect.width > view.map_width || rect.y + rect.height > view.map_height)
    invalid(`rectangle outside native map (${view.map_width}x${view.map_height})`);
  if (!/^[0-9a-f]{64}$/i.test(view.map_source_sha256 ?? '')) invalid('missing or invalid map_source_sha256');
  if (!/^[0-9a-f]{16}$/i.test(view.rules_hash ?? '')) invalid('missing or invalid rules_hash');
  if (!view.house || !Array.isArray(view.factories) || !Array.isArray(view.build_options))
    invalid('missing house, factories or build_options');
  for (const factory of view.factories) {
    if (!factory || typeof factory !== 'object' || Array.isArray(factory)) invalid('factory shape');
    if (factory.ready_product_id !== undefined &&
        (!exactId(factory.ready_product_id) || BigInt(factory.ready_product_id) === 0n)) invalid('ready product identity');
  }
  const hasRoster = view.roster !== undefined || view.seat !== undefined;
  if (hasRoster && !validRosterSeat(view.roster, view.seat)) invalid('roster or seat');
  const actors = index(view.actors, MAX_ACTORS, a => a.id, a => inRect(a, rect) && exactId(a.id) && BigInt(a.id) !== 0n, 'actor');
  const cells = index(view.cells, MAX_CELLS, cellKey, c => inRect(c, rect) && typeof c.visible === 'boolean' && typeof c.revealed === 'boolean', 'cell');
  const { actors: _a, cells: _c, ...header } = view;
  return { header, actors, cells };
}

export class ViewStream {
  #match; #last; #revision = 0; #busy = false;
  constructor(match) { this.#match = match; }
  async poll({ rect, baseline = null } = {}) {
    if (!validRect(rect) || (baseline !== null && !uint(baseline))) throw new Error('invalid view request');
    if (this.#busy) throw new Error('view poll already in progress');
    this.#busy = true;
    try {
      const event = await this.#match.submit({ cmd: 'view', rect });
      if (event?.event === 'error') throw new Error(event.message);
      if (event?.event !== 'view') throw new Error('unexpected view response');
      const next = validate(event.view, rect), last = this.#last;
      if (last && (next.header.tick < last.header.tick ||
        ['map_source_sha256', 'rules_hash', 'map_width', 'map_height'].some(k => next.header[k] !== last.header[k]))) {
        throw new Error('native view identity or time regressed');
      }
      const isDelta = last && baseline === last.revision && ['x', 'y', 'width', 'height'].every(k => rect[k] === last.header.rect[k]);
      const revision = ++this.#revision;
      const patch = { revision, baseline: isDelta ? baseline : null, ...next.header,
        actors: diff(isDelta ? last.actors : new Map(), next.actors),
        cells: diff(isDelta ? last.cells : new Map(), next.cells) };
      this.#last = { ...next, revision };
      return patch;
    } finally { this.#busy = false; }
  }
}

function chunk(list, size) {
  const out = [];
  for (let i = 0; i < list.length; i += size) out.push(list.slice(i, i + size));
  return out;
}
function byActorId(a, b) {
  const x = a?.id ?? a, y = b?.id ?? b;
  return BigInt(x) < BigInt(y) ? -1 : BigInt(x) > BigInt(y) ? 1 : 0;
}
function byCell(a, b) {
  const ax = a?.x ?? Number(a.split(',')[0]), ay = a?.y ?? Number(a.split(',')[1]);
  const bx = b?.x ?? Number(b.split(',')[0]), by = b?.y ?? Number(b.split(',')[1]);
  return ay - by || ax - bx;
}
function clone(value) { return JSON.parse(JSON.stringify(value)); }
function recoverableViewError(message, code) {
  const error = new Error(message);
  error.code = code; error.recoverable = true;
  return error;
}

// V2 paged presentation receiver. Every native tile is read at one committed
// clock revision; the gateway holds the immutable assembled snapshot and sends
// bounded row pages that the Rust client publishes atomically only when all
// pages are present. Legacy ViewStream above remains untouched for /view.
export class ViewStreamV2 {
  #match; #sessionId; #publish; #maxPending; #ttlMs; #now;
  #revision = 0; #last = null; #identity = null; #identityView = null;
  #handshakePromise = null; #handshake = null; #pending = new Map(); #capturing = false;
  constructor(match, { sessionId = randomBytes(16).toString('hex'), publish = null,
    maxPending = 4, ttlMs = 60_000, now = () => Date.now() } = {}) {
    if (typeof sessionId !== 'string' || !/^[0-9a-f]{32}$/.test(sessionId)) throw new Error('invalid gateway session identity');
    if (publish !== null && typeof publish !== 'function') throw new Error('invalid view publish callback');
    if (!Number.isInteger(maxPending) || maxPending < 1 || maxPending > 8) throw new Error('invalid pending snapshot bound');
    if (!Number.isFinite(ttlMs) || ttlMs < 1) throw new Error('invalid pending snapshot lifetime');
    this.#match = match; this.#sessionId = sessionId; this.#publish = publish;
    this.#maxPending = maxPending; this.#ttlMs = ttlMs; this.#now = now;
  }
  get sessionId() { return this.#sessionId; }

  async handshake() {
    if (this.#handshake) return clone(this.#handshake);
    if (this.#handshakePromise) return clone(await this.#handshakePromise);
    this.#handshakePromise = (async () => {
      const rect = { x: 0, y: 0, width: 1, height: 1 };
      const snapshot = await this.#match.captureView(rect);
      if (!snapshot || snapshot.error) throw new Error(snapshot?.error ?? 'native view snapshot failed');
      const merged = this.#mergeTiles(snapshot, rect, true);
      const identity = this.#identityFromHeader(merged.header);
      const committedRevision = String(snapshot.committed_revision ?? '');
      const committedTick = String(snapshot.committed_tick ?? '');
      if (!exactCounter(committedRevision) || !exactCounter(committedTick) || committedTick !== String(merged.tick)) {
        throw new Error('invalid committed view identity');
      }
      const handshake = {
        schema: ATTACH_SCHEMA, view_schema: VIEW_V2_SCHEMA,
        session_id: this.#sessionId,
        map_source_sha256: merged.header.map_source_sha256,
        rules_hash: merged.header.rules_hash,
        map_width: merged.header.map_width,
        map_height: merged.header.map_height,
        committed_revision: committedRevision,
        committed_tick: committedTick,
        roster: merged.header.roster,
        seat: merged.header.seat,
      };
      this.#identity = identity;
      this.#identityView = { committed_revision: committedRevision, committed_tick: committedTick };
      this.#handshake = handshake;
      return handshake;
    })();
    try { return clone(await this.#handshakePromise); }
    catch (error) { this.#handshakePromise = null; throw error; }
  }

  #identityFromHeader(header) {
    return { map_source_sha256: header.map_source_sha256, rules_hash: header.rules_hash,
      map_width: header.map_width, map_height: header.map_height,
      roster: header.roster, seat: header.seat };
  }

  #mergeTiles(snapshot, rect, requireAttach) {
    if (!Array.isArray(snapshot.views) || snapshot.views.length === 0) throw new Error('empty native view snapshot');
    const tick = snapshot.tick, committedRevision = String(snapshot.committed_revision ?? '');
    const committedTick = String(snapshot.committed_tick ?? '');
    if (!uint(tick) || !exactCounter(committedRevision) || !exactCounter(committedTick) || committedTick !== String(tick)) {
      throw new Error('invalid snapshot tick or committed revision');
    }
    let area = 0, header = null, binaryFrame = snapshot.binary_frame, traceResults;
    const actors = new Map(), cells = new Map();
    const seenRects = new Set();
    for (const event of snapshot.views) {
      if (event?.event !== 'view') throw new Error('invalid native view event');
      const view = event.view;
      const tile = view?.rect;
      if (!validRect(tile) || tile.x < rect.x || tile.y < rect.y ||
          tile.x + tile.width > rect.x + rect.width || tile.y + tile.height > rect.y + rect.height) {
        throw new Error('tile outside requested viewport');
      }
      const key = ['x', 'y', 'width', 'height'].map(k => tile[k]).join(',');
      if (seenRects.has(key)) throw new Error('duplicate native view tile');
      seenRects.add(key);
      area += tile.width * tile.height;
      const checked = validate(view, tile);
      if (!requireAttach && !view.roster && !view.seat) throw new Error('missing native roster or seat projection');
      if (!validRosterSeat(view.roster, view.seat)) throw new Error('invalid native roster or seat projection');
      if (view.tick !== tick || view.binary_frame !== binaryFrame) throw new Error('native tiles are not one committed revision');
      if (!header) { header = checked.header; traceResults = view.trace_results; }
      else {
        if (!['map_source_sha256', 'rules_hash', 'map_width', 'map_height', 'house', 'factories', 'build_options', 'roster', 'seat']
            .every(k => same(view[k], header[k]))) throw new Error('native tile headers differ');
      }
      for (const [id, row] of checked.actors) {
        if (actors.has(id)) throw new Error('duplicate actor across native tiles');
        actors.set(id, row);
      }
      for (const [id, row] of checked.cells) {
        if (cells.has(id)) throw new Error('duplicate cell across native tiles');
        cells.set(id, row);
      }
    }
    if (area !== rect.width * rect.height) throw new Error('native tiles do not cover requested viewport');
    if (actors.size > MAX_REPLICA_ACTORS) throw new Error('replica actor budget exceeded');
    if (cells.size > MAX_VIEWPORT_CELLS) throw new Error('replica cell budget exceeded');
    if (!header || !header.roster || !header.seat) throw new Error('missing native roster or seat projection');
    const identity = this.#identityFromHeader(header);
    if (this.#identity && !same(this.#identity, identity)) throw new Error('native view identity changed');
    if (this.#identityView) {
      const oldRev = BigInt(this.#identityView.committed_revision), oldTick = BigInt(this.#identityView.committed_tick);
      const nextRev = BigInt(committedRevision), nextTick = BigInt(committedTick);
      if (nextRev < oldRev || nextTick < oldTick || (nextTick === oldTick) !== (nextRev === oldRev)) {
        throw new Error('native committed revision regressed or changed without tick');
      }
    }
    return { header, actors, cells, tick, binaryFrame, committedRevision, committedTick, traceResults };
  }

  async poll(request) {
    if (!request || typeof request !== 'object' || Array.isArray(request)) throw new Error('invalid view request');
    const keys = Object.keys(request).sort();
    if (keys.join(',') === 'page,revision') {
      const { revision, page } = request;
      if (!uint(revision, MAX_SAFE) || revision === 0 || !uint(page, MAX_VIEW_PAGES)) throw new Error('invalid view page request');
      const now = this.#now();
      for (const [key, entry] of this.#pending) if (entry.expires <= now) this.#pending.delete(key);
      const entry = this.#pending.get(revision);
      if (!entry) throw recoverableViewError('view snapshot expired; request keyframe', 'snapshot_expired');
      if (page >= entry.pages.length) throw recoverableViewError('view page missing; request keyframe', 'page_missing');
      return clone(entry.pages[page]);
    }
    if (keys.join(',') !== 'baseline,rect') throw new Error('invalid view request');
    const { rect, baseline = null } = request;
    if (!validViewport(rect) || (baseline !== null && !uint(baseline, MAX_SAFE))) throw new Error('invalid view request');
    if (this.#capturing) throw new Error('view poll already in progress');
    this.#capturing = true;
    try {
      const snapshot = await this.#match.captureView(rect);
      if (!snapshot || snapshot.error) throw new Error(snapshot?.error ?? 'native view snapshot failed');
      const merged = this.#mergeTiles(snapshot, rect, true);
      const last = this.#last;
      if (last && (merged.tick < last.tick ||
        (merged.tick === last.tick && BigInt(merged.committedRevision) !== BigInt(last.committedRevision)) ||
        (merged.tick > last.tick && BigInt(merged.committedRevision) <= BigInt(last.committedRevision)))) {
        throw new Error('native view identity or committed time regressed');
      }
      const isDelta = last !== null && baseline === last.revision && same(rect, last.rect);
      const actorChanges = isDelta ? diff(last.actors, merged.actors) : {
        upsert: [...merged.actors.values()], remove: [] };
      const cellChanges = isDelta ? diff(last.cells, merged.cells) : {
        upsert: [...merged.cells.values()], remove: [] };
      actorChanges.upsert.sort(byActorId); actorChanges.remove.sort(byActorId);
      cellChanges.upsert.sort(byCell); cellChanges.remove.sort(byCell);
      const revision = ++this.#revision;
      if (!Number.isSafeInteger(revision) || revision > MAX_SAFE) throw new Error('view revision exhausted');
      const baselineOut = isDelta ? baseline : null;
      let outcomes;
      if (this.#publish) {
        try { outcomes = this.#publish(merged.traceResults, merged.tick); }
        catch { outcomes = []; }
      }
      const au = chunk(actorChanges.upsert, MAX_PAGE_ACTOR_ROWS);
      const ar = chunk(actorChanges.remove, MAX_PAGE_ACTOR_REMOVALS);
      const cu = chunk(cellChanges.upsert, MAX_PAGE_CELL_ROWS);
      const cr = chunk(cellChanges.remove, MAX_PAGE_CELL_REMOVALS);
      const pageCount = Math.max(1, au.length, ar.length, cu.length, cr.length);
      if (pageCount > MAX_VIEW_PAGES) throw new Error('view snapshot exceeds bounded page count');
      const header = {
        map_source_sha256: merged.header.map_source_sha256,
        rules_hash: merged.header.rules_hash,
        map_width: merged.header.map_width,
        map_height: merged.header.map_height,
        house: merged.header.house,
        factories: merged.header.factories,
        build_options: merged.header.build_options,
        roster: merged.header.roster,
        seat: merged.header.seat,
      };
      const pages = [];
      for (let i = 0; i < pageCount; i++) {
        const page = {
          schema: VIEW_V2_SCHEMA, session_id: this.#sessionId,
          revision, baseline: baselineOut, page: i, pages: pageCount,
          committed_revision: merged.committedRevision,
          committed_tick: merged.committedTick,
          tick: merged.tick, binary_frame: merged.binaryFrame, rect,
          actors: { upsert: au[i] ?? [], remove: ar[i] ?? [] },
          cells: { upsert: cu[i] ?? [], remove: cr[i] ?? [] },
        };
        if (i === 0) {
          page.header = header;
          if (Array.isArray(outcomes) && outcomes.length) page.trace_outcomes = outcomes;
        }
        pages.push(page);
      }
      const expires = this.#now() + this.#ttlMs;
      if (this.#pending.size >= this.#maxPending) {
        while (this.#pending.size >= this.#maxPending) this.#pending.delete(this.#pending.keys().next().value);
      }
      this.#pending.set(revision, { pages, expires });
      this.#last = {
        revision, tick: merged.tick, binaryFrame: merged.binaryFrame,
        committedRevision: merged.committedRevision, committedTick: merged.committedTick,
        rect: clone(rect), actors: merged.actors, cells: merged.cells, header,
      };
      if (!this.#identity) {
        this.#identity = this.#identityFromHeader(header);
        this.#identityView = { committed_revision: merged.committedRevision, committed_tick: merged.committedTick };
      }
      return clone(pages[0]);
    } finally { this.#capturing = false; }
  }
}
