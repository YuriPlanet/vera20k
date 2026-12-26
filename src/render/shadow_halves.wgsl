// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// What one whole shadow adds to a depth-tested interval's R8Unorm count
// (terrain_depth.wgsl), and the most the soft edge of an HD one does: two edges
// make no whole shadow, and ten whole ones still count apart.
const SHADOW_COUNT_STEP: f32 = 24.0 / 255.0;
const SHADOW_COUNT_EDGE: f32 = 11.0 / 255.0;

// The colour `word` is left at under what a pixel counted (`count`), linear:
// each whole shadow halves it. An edge shows only where no whole one lies: it is
// what is left of the shadow beside it, which another's may run into.
fn shadowed_linear(word: u32, count: f32) -> vec3f {
    let bytes = round(count * 255.0);
    let whole = u32(bytes / 24.0);
    if whole == 0u {
        return mix(word_linear(word), word_linear(half_word(word)), min(bytes / 11.0, 1.0));
    }
    var dark = word;
    // Every native RGB565 word reaches zero after six original half operations,
    // and every smooth RGB888 word reaches zero after eight.
    for (var i = 0u; i < min(whole, 8u); i += 1u) { dark = half_word(dark); }
    return word_linear(dark);
}
