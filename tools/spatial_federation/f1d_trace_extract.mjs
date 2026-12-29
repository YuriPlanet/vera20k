// SPDX-License-Identifier: GPL-3.0-only
// Extract only the opt-in trace records from ordinary client/server logs.
// Keep the originals privately; the checker is not a producer-authentication tool.
import { createReadStream } from 'node:fs';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const marker = 'spatial_f1d_trace ';
export function extractLine(line) {
  const index = line.indexOf(marker);
  if (index === -1) return null;
  const text = line.slice(index + marker.length);
  if (Buffer.byteLength(text) > 16 * 1024) throw new Error('oversized trace record');
  const row = JSON.parse(text);
  if (!row || row.schema !== 'vera20k.spatial.f1d.trace.v1') throw new Error('invalid trace schema');
  return row;
}
async function main(paths) {
  if (!paths.length) throw new Error('expected one or more log paths');
  for (const path of paths) {
    const lines = createInterface({ input: createReadStream(path, { encoding: 'utf8' }), crlfDelay: Infinity });
    for await (const line of lines) {
      const row = extractLine(line);
      if (row) process.stdout.write(JSON.stringify(row) + '\n');
    }
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try { await main(process.argv.slice(2)); }
  catch { console.error('trace extraction failed'); process.exitCode = 1; }
}
