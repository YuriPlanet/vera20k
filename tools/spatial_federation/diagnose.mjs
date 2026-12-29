// SPDX-License-Identifier: GPL-3.0-only
// Read-only loopback probe. Run after closing the preview client: /view has
// one acknowledged baseline and a probe must not compete with live polling.
const address = process.env.VERA20K_SPATIAL_PREVIEW_ADDR ?? '';
const token = process.env.VERA20K_SPATIAL_PREVIEW_TOKEN ?? '';
const port = Number(address.match(/^127\.0\.0\.1:(\d{1,5})$/)?.[1]);
if (!Number.isInteger(port) || port < 1 || port > 65535 || !/^[0-9a-f]{64}$/i.test(token)) {
  console.error('Set VERA20K_SPATIAL_PREVIEW_ADDR and VERA20K_SPATIAL_PREVIEW_TOKEN locally first.');
  process.exit(2);
}
const headers = { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' };
const safe = value => typeof value === 'string'
  ? value.split(token).join('[redacted]').replace(/[\x00-\x1f\x7f]/g, ' ').slice(0, 512) : undefined;
const print = value => console.log(JSON.stringify(value));
async function request(path, body) {
  const res = await fetch(`http://127.0.0.1:${port}${path}`, {
    headers, redirect: 'error', signal: AbortSignal.timeout(15000),
    ...(body === undefined ? {} : { method: 'POST', body: JSON.stringify(body) }),
  });
  let data;
  try { data = await res.json(); } catch { throw new Error(`${path} HTTP ${res.status}: non-JSON reply`); }
  if (!res.ok) throw new Error(`${path} HTTP ${res.status}: ${safe(data?.error) ?? 'unknown error'}`);
  return data;
}
try {
  const s = await request('/state');
  const o = s.observation;
  print({ event: 'state', phase: s.phase, error: safe(s.error), finish_reason: s.finish_reason,
    tick: o?.tick, map_width: o?.map_width, map_height: o?.map_height,
    house: o?.house?.name, unit_count: o?.units?.length });
  if (s.phase !== 'running') throw new Error('match is not running; inspect state above');
  if (![o?.map_width, o?.map_height].every(n => Number.isInteger(n) && n > 0 && n <= 65535))
    throw new Error('server did not report valid native map dimensions');
  const args = process.argv.slice(2);
  if (args.length !== 0 && (args.length !== 4 || !args.every(a => /^\d+$/.test(a))))
    throw new Error('usage: node diagnose.mjs [x y width height]');
  const unit = o.units?.find(u => /MCV/i.test(u.type_name)) ?? o.units?.[0];
  const w = Math.min(64, o.map_width), h = Math.min(64, o.map_height);
  const clamp = (n, max) => Math.max(0, Math.min(n, max));
  const rect = args.length ? Object.fromEntries(['x','y','width','height'].map((k,i) => [k, Number(args[i])])) :
    { x: clamp((unit?.x ?? 0) - Math.floor(w/2), o.map_width-w),
      y: clamp((unit?.y ?? 0) - Math.floor(h/2), o.map_height-h), width: w, height: h };
  print({ event: 'view_request', rect });
  const v = await request('/view', { rect, baseline: null });
  print({ event: 'view_ok', tick: v.tick, rect: v.rect, map_width: v.map_width, map_height: v.map_height,
    map_source_sha256: v.map_source_sha256, rules_hash: v.rules_hash,
    actors: v.actors?.upsert?.length, cells: v.cells?.upsert?.length,
    revealed: v.cells?.upsert?.filter(c => c.revealed).length });
} catch (error) {
  print({ event: 'probe_failed', error: safe(error.message) });
  process.exitCode = 1;
}
