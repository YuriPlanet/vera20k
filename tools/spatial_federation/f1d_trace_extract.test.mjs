// SPDX-License-Identifier: GPL-3.0-only
import test from 'node:test';
import assert from 'node:assert/strict';
import { extractLine } from './f1d_trace_extract.mjs';
test('extractor ignores unrelated output and does not turn view observation into trace', () => {
  const row = { schema: 'vera20k.spatial.f1d.trace.v1', event: 'native_input_received' };
  assert.deepEqual(extractLine('[INFO] spatial_f1d_trace ' + JSON.stringify(row)), row);
  assert.equal(extractLine('spatial_f1d_view_observed {}'), null);
  assert.equal(extractLine('spatial order admitted'), null);
  assert.throws(() => extractLine('spatial_f1d_trace {'));
  assert.throws(() => extractLine('spatial_f1d_trace {}'));
});
