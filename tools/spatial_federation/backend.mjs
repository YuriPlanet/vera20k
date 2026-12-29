// SPDX-License-Identifier: GPL-3.0-only
// Private development adapter for the upstream native vera20k-play JSONL CLI.
// It is intentionally not the final native presentation wire protocol.
import { spawn } from 'node:child_process';
import { StringDecoder } from 'node:string_decoder';

const MAX_LINE = 8 * 1024 * 1024;
const MAX_REQUEST = 64 * 1024;
const SCHEMA = 'vera20k.play.v1';
const MAX_CAPTURE_TILES = 128;
const MAX_CAPTURE_REQUESTS = 256;
const MAX_VIEWPORT_CELLS = 16_384;
const TILE_SIDE = 64;

function validCaptureRect(rect, width, height) {
  return rect && Object.keys(rect).length === 4 &&
    ['x', 'y', 'width', 'height'].every(k => Number.isSafeInteger(rect[k]) && rect[k] >= 0) &&
    rect.width > 0 && rect.height > 0 && rect.width * rect.height <= MAX_VIEWPORT_CELLS &&
    rect.x + rect.width <= width && rect.y + rect.height <= height;
}

function splitTile(rect) {
  if (rect.width > 1 && rect.height > 1) {
    const w = Math.floor(rect.width / 2), h = Math.floor(rect.height / 2);
    return [
      { x: rect.x, y: rect.y, width: w, height: h },
      { x: rect.x + w, y: rect.y, width: rect.width - w, height: h },
      { x: rect.x, y: rect.y + h, width: w, height: rect.height - h },
      { x: rect.x + w, y: rect.y + h, width: rect.width - w, height: rect.height - h },
    ];
  }
  if (rect.width > 1 && rect.width >= rect.height) {
    const first = Math.floor(rect.width / 2);
    return [
      { ...rect, width: first },
      { ...rect, x: rect.x + first, width: rect.width - first },
    ];
  }
  if (rect.height > 1) {
    const first = Math.floor(rect.height / 2);
    return [
      { ...rect, height: first },
      { ...rect, y: rect.y + first, height: rect.height - first },
    ];
  }
  return null;
}

// JSONL uses u64 IDs. This temporary JS adapter fails closed rather than
// silently rounding an ID; the future Rust wire must preserve all 64 bits.
export function parseSafeJson(text) {
  return JSON.parse(text, (_key, value) => {
    if (typeof value === 'number' && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
      throw new Error('unsafe JSON numeric value');
    }
    return value;
  });
}

export class NativeBackend {
  #child; #pending; #line = ''; #bytes = 0; #decoder = new StringDecoder('utf8');
  #fault; #timeout; #closed = false;
  constructor(executable, args, { timeoutMs = 30_000 } = {}) {
    this.#timeout = timeoutMs;
    this.#child = spawn(executable, args, { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true });
    this.ready = this.#wait();
    this.#child.on('error', error => this.#fail(error));
    this.#child.stdin.on('error', error => this.#fail(error));
    this.#child.stdout.on('data', chunk => this.#read(chunk));
    this.#child.on('close', (code, signal) => {
      this.#closed = true;
      if (this.#pending || this.#line.length || this.#bytes) this.#fail(new Error(`native worker closed: ${code ?? signal}`));
      if (code !== 0 && !this.#fault) this.#fail(new Error(`native worker closed: ${code ?? signal}`));
    });
  }
  get fault() { return this.#fault; }
  #fail(error) {
    this.#fault ??= error;
    if (this.#pending) {
      const { reject, timer } = this.#pending;
      this.#pending = undefined;
      clearTimeout(timer); reject(this.#fault);
    }
    this.stop();
  }
  #wait() {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.#fail(new Error('native worker response timeout')), this.#timeout);
      this.#pending = { resolve, reject, timer };
    });
  }
  #read(chunk) {
    if (this.#fault) return;
    for (let start = 0; start < chunk.length;) {
      const end = chunk.indexOf(10, start);
      const part = chunk.subarray(start, end < 0 ? chunk.length : end);
      this.#bytes += part.length;
      if (this.#bytes > MAX_LINE) return this.#fail(new Error('native worker response exceeds limit'));
      this.#line += this.#decoder.write(part);
      if (end < 0) break;
      if (!this.#pending) return this.#fail(new Error('unsolicited native worker response'));
      let event;
      try { event = parseNativeJson(this.#line + this.#decoder.end()); }
      catch (error) { return this.#fail(new Error(`invalid native worker JSON: ${error.message}`)); }
      this.#line = ''; this.#bytes = 0;
      const { resolve, timer } = this.#pending;
      this.#pending = undefined; clearTimeout(timer); resolve(event);
      start = end + 1;
    }
  }
  async request(request) {
    if (this.#fault) throw this.#fault;
    if (this.#closed || this.#pending) throw new Error('native worker unavailable or busy');
    const line = JSON.stringify(request) + '\n';
    if (Buffer.byteLength(line) > MAX_REQUEST) throw new Error('native request exceeds limit');
    const response = this.#wait();
    this.#child.stdin.write(line, error => { if (error) this.#fail(error); });
    return response;
  }
  stop() { if (!this.#closed) { this.#child.stdin.destroy(); this.#child.kill(); } }
}

function observation(event) {
  const value = event?.observation;
  if (!value || !Number.isSafeInteger(value.tick) || value.tick < 0 ||
      !Number.isInteger(value.binary_frame) || value.binary_frame < 0 ||
      !/^[0-9a-f]{16}$/i.test(value.state_hash) ||
      !Array.isArray(value.units) || !Array.isArray(value.contacts) || !Array.isArray(value.factories)) {
    throw new Error('invalid native observation');
  }
  return value;
}

// Native observations still use numeric u64 IDs in the legacy CLI. V8's
// reviver source preserves their original digits; all other unsafe numeric
// fields remain rejected. Client orders should use canonical decimal text.
export function parseNativeJson(text) {
  return JSON.parse(text, (key, value, context) => {
    if (typeof value === 'number' && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
      const raw = context?.source;
      if (key === 'id' && typeof raw === 'string' && /^(0|[1-9]\d{0,19})$/.test(raw) && BigInt(raw) <= 0xffffffffffffffffn) return raw;
      throw new Error('unsafe JSON numeric value');
    }
    return value;
  });
}

// One authoritative clock. Orders and queries serialize with ticks; polling
// the cached committed observation never steps the native simulation.
export class MatchClock {
  #backend; #queue = []; #timer; #running = false; #interval; #ticks; #limit;
  #state; #phase = 'starting'; #error; #sequence = 0; #finishReason; #committedRevision = 0;
  constructor(backend, { ticks = 3, intervalMs = 1000 / 15, maxQueue = 64 } = {}) {
    if (!Number.isInteger(ticks) || ticks < 1 || ticks > 45 || !Number.isFinite(intervalMs) || intervalMs < 1 ||
        !Number.isInteger(maxQueue) || maxQueue < 1) throw new Error('invalid clock configuration');
    this.#backend = backend; this.#ticks = ticks; this.#interval = intervalMs; this.#limit = maxQueue;
  }
  async start({ map, seed } = {}) {
    try {
      const event = await this.#backend.ready;
      if (this.#phase !== 'starting' || event?.event !== 'ready' || event.schema !== SCHEMA ||
          (map !== undefined && event.map !== map) || (seed !== undefined && event.seed !== seed)) throw new Error('native startup identity mismatch');
      this.#state = observation(event); this.#phase = 'running'; this.#schedule(0);
    } catch (error) { this.#fail(error); throw error; }
  }
  status() {
    if (this.#phase === 'running' && this.#backend.fault) this.#fail(this.#backend.fault);
    return { phase: this.#phase, error: this.#error, finish_reason: this.#finishReason,
      observation: this.#state, committed_revision: this.#committedRevision };
  }
  submit(request) {
    if (this.#phase !== 'running') return Promise.reject(new Error('match is not running'));
    if (!request || !['order', 'traced_deploy', 'build_options', 'placement', 'placement_held', 'cell', 'view'].includes(request.cmd)) return Promise.reject(new Error('unsupported client request'));
    if (this.#queue.length >= this.#limit) return Promise.reject(new Error('command queue full'));
    return new Promise((resolve, reject) => this.#queue.push({ request, resolve, reject }));
  }
  // Admission receipts are bound to the exact committed tick the client
  // observed. The check runs in the same serialized clock work as the native
  // request, so a tick advancing while the request waits cannot admit a stale order.
  submitAdmitted(request, observedTick) {
    if (this.#phase !== 'running') return Promise.reject(new Error('match is not running'));
    if (!request || !['order', 'traced_deploy'].includes(request.cmd)) return Promise.reject(new Error('unsupported admitted client request'));
    if (typeof observedTick !== 'string' || !/^(0|[1-9]\d{0,15})$/.test(observedTick) || BigInt(observedTick) > 0x1fffffffffffffn) {
      return Promise.reject(new Error('invalid observed tick'));
    }
    if (this.#queue.length >= this.#limit) return Promise.reject(new Error('command queue full'));
    return new Promise((resolve, reject) => this.#queue.push({ request, resolve, reject, observedTick }));
  }
  // One immutable native snapshot across bounded tiles, without ticking the
  // authoritative clock between tile queries. Native actor-budget refusals
  // subdivide the tile; an indivisible 1x1 refusal fails closed.
  captureView(rect) {
    if (this.#phase !== 'running') return Promise.reject(new Error('match is not running'));
    const width = this.#state?.map_width, height = this.#state?.map_height;
    if (!validCaptureRect(rect, width, height)) return Promise.reject(new Error('invalid view rectangle'));
    if (this.#queue.length >= this.#limit) return Promise.reject(new Error('command queue full'));
    return new Promise((resolve, reject) => this.#queue.push({ capture: rect, resolve, reject }));
  }
  async #capture(rect) {
    const width = this.#state.map_width, height = this.#state.map_height;
    if (!validCaptureRect(rect, width, height)) throw new Error('invalid view rectangle');
    const pending = [];
    for (let y = rect.y; y < rect.y + rect.height; y += TILE_SIDE) {
      for (let x = rect.x; x < rect.x + rect.width; x += TILE_SIDE) {
        pending.push({ x, y, width: Math.min(TILE_SIDE, rect.x + rect.width - x),
          height: Math.min(TILE_SIDE, rect.y + rect.height - y) });
      }
    }
    if (pending.length > MAX_CAPTURE_TILES) throw new Error('view viewport exceeds bounded tile count');
    const views = [];
    let requests = 0;
    while (pending.length) {
      if (++requests > MAX_CAPTURE_REQUESTS) throw new Error('view snapshot exceeds bounded native requests');
      const tile = pending.shift();
      const event = await this.#backend.request({ cmd: 'view', rect: tile });
      if (event?.event === 'error' && event.fatal === false) {
        if (/actor budget exceeded/i.test(String(event.message ?? ''))) {
          const split = splitTile(tile);
          if (!split) return { error: 'dense actor budget exceeded in a single cell' };
          if (pending.length + views.length + split.length > MAX_CAPTURE_TILES) {
            throw new Error('view snapshot exceeds bounded tile count');
          }
          pending.unshift(...split);
          continue;
        }
        return { error: String(event.message ?? 'native view refused') };
      }
      if (event?.event !== 'view' || event.view?.tick !== this.#state.tick ||
          !event.view?.rect || ['x', 'y', 'width', 'height'].some(k => event.view.rect[k] !== tile[k])) {
        throw new Error('invalid native view snapshot receipt');
      }
      views.push(event);
    }
    return { views, committed_revision: String(this.#committedRevision),
      committed_tick: String(this.#state.tick), tick: this.#state.tick,
      binary_frame: this.#state.binary_frame,
      trace_results: views[0]?.view?.trace_results };
  }
  #schedule(delay) { this.#timer = setTimeout(() => { void this.#cycle(); }, delay); }
  #fail(error) {
    if (this.#phase === 'stopped' || this.#phase === 'finished') return;
    this.#error = error.message; this.#phase = 'faulted'; this.#shutdown(error);
  }
  #shutdown(error) {
    clearTimeout(this.#timer); this.#backend.stop();
    for (const item of this.#queue.splice(0)) item.reject(error);
  }
  stop() { if (!['finished', 'faulted'].includes(this.#phase)) this.#phase = 'stopped'; this.#shutdown(new Error('match stopped')); }
  async #cycle() {
    if (this.#phase !== 'running' || this.#running) return;
    this.#running = true;
    const began = performance.now();
    try {
      // Bound work per cycle even if clients continually enqueue requests.
      const count = Math.min(this.#queue.length, 8);
      for (let i = 0; i < count && this.#phase === 'running'; i++) {
        const item = this.#queue.shift();
        try {
          if (item.capture) {
            const result = await this.#capture(item.capture);
            if (this.#phase !== 'running') throw new Error('match stopped');
            item.resolve(result);
            continue;
          }
          if (item.observedTick !== undefined &&
              BigInt(item.observedTick) !== BigInt(this.#state.tick)) {
            item.resolve({ event: 'error', fatal: false, message: 'stale observed tick' });
            continue;
          }
          const event = await this.#backend.request(item.request);
          if (this.#phase !== 'running') throw new Error('match stopped');
          const expected = { order: 'queued', traced_deploy: 'traced_queued', build_options: 'build_options', placement: 'placement', placement_held: 'placement_held', cell: 'cell', view: 'view' }[item.request.cmd];
          if (event?.event === 'error' && event.fatal === false) { item.resolve(event); continue; }
          const admission = expected === 'queued' || expected === 'traced_queued';
          if (event?.event !== expected || (admission && event.tick !== this.#state.tick) ||
              (expected === 'traced_queued' && (typeof event.native_ticket !== 'string' || (!/^n[1-9]\d{0,19}$/.test(event.native_ticket) || BigInt(event.native_ticket.slice(1)) > 0xffffffffffffffffn))) ||
              (expected === 'placement_held' && (event.tick !== this.#state.tick ||
                event.product !== item.request.product || event.type_name !== item.request.type_name ||
                event.x !== item.request.x || event.y !== item.request.y)) ||
              (expected === 'view' && event.view?.tick !== this.#state.tick)) throw new Error('invalid native command receipt');
          item.resolve(admission ? { ...event, sequence: ++this.#sequence } : event);
        } catch (error) { item.reject(error); throw error; }
      }
      if (this.#phase !== 'running') return;
      const event = await this.#backend.request({ cmd: 'tick', ticks: this.#ticks });
      if (this.#phase !== 'running') return;
      if (!['state', 'finished'].includes(event?.event)) throw new Error('native tick failed');
      const next = observation(event);
      const advance = next.tick - this.#state.tick;
      if (advance < 0 || advance > this.#ticks || (event.event === 'state' && advance !== this.#ticks)) throw new Error('native tick receipt out of range');
      this.#state = next;
      if (event.event === 'state' || advance > 0) this.#committedRevision++;
      if (event.event === 'finished') {
        this.#finishReason = event.reason; this.#phase = 'finished'; this.#shutdown(new Error('match finished'));
      }
    } catch (error) { this.#fail(error); }
    finally {
      this.#running = false;
      if (this.#phase === 'running') this.#schedule(Math.max(1, this.#interval - (performance.now() - began)));
    }
  }
}
