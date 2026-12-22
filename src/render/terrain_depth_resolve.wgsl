// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Shadow halves after a depth-tested interval (terrain_depth.wgsl).
// Bodies already stored their colour and, outside read-only intervals, every
// admitted piece its Z; per pixel, the shadows admitted after its last admitted
// body remain counted.
// Shadow496250 halves the packed word once per shadow, in sequence, so the
// result is that many halvings of the word the interval left.
@group(0) @binding(0) var old_words: texture_2d<u32>;
@group(1) @binding(0) var shadow_counts: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @location(0) rect: vec4f) -> @builtin(position) vec4f {
    let corners = array<vec2f, 6>(
        vec2f(rect.x, rect.y), vec2f(rect.z, rect.y), vec2f(rect.x, rect.w),
        vec2f(rect.x, rect.w), vec2f(rect.z, rect.y), vec2f(rect.z, rect.w),
    );
    return vec4f(corners[vertex], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = vec2i(position.xy);
    let shadows = u32(round(textureLoad(shadow_counts, p, 0).r * 255.0));
    // Preserve untouched attachment bytes, including colors outside RGB565.
    if shadows == 0u { discard; }
    var word = textureLoad(old_words, p, 0).r;
    // Every native RGB565 word reaches zero after six original half operations,
    // and every smooth RGB888 word reaches zero after eight.
    for (var i = 0u; i < min(shadows, 8u); i += 1u) { word = half_word(word); }
    return vec4f(word_linear(word), 1.0);
}
