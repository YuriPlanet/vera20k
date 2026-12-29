// SPDX-License-Identifier: GPL-3.0-only
// One bounded, explicitly acknowledged presentation baseline per local session.
// Adapted conceptually from the frozen regional runtime's Rect/Stamp/Replica
// contract. Native world coordinates replace that prototype's sliced geometry.
const MAX_CELLS = 4096, MAX_ACTORS = 4096;
const uint = (n, max = Number.MAX_SAFE_INTEGER) => Number.isSafeInteger(n) && n >= 0 && n <= max;
const exactId = id => typeof id === 'string' && /^(0|[1-9]\d{0,19})$/.test(id) && BigInt(id) <= 0xffffffffffffffffn;
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const cellKey = row => `${row.x},${row.y}`;
const inRect = (row, r) => uint(row?.x, 65535) && uint(row?.y, 65535) && row.x >= r.x && row.x < r.x + r.width && row.y >= r.y && row.y < r.y + r.height;
export function validRect(r) {
  return r && Object.keys(r).length === 4 && uint(r.x, 65535) && uint(r.y, 65535) &&
    uint(r.width, 65535) && uint(r.height, 65535) && r.width > 0 && r.height > 0 &&
    r.width * r.height <= MAX_CELLS && r.x + r.width <= 65535 && r.y + r.height <= 65535;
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
  if (view?.schema !== 'vera20k.spatial.view.v1') invalid('schema');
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
  const actors = index(view.actors, MAX_ACTORS, a => a.id, a => inRect(a, rect) && exactId(a.id), 'actor');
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
