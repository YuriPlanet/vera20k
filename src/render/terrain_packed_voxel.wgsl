// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Unit 0073B140 resolves the entire indexed cache once, after layer composition.
// Translucent tinted slots forward to plain copies; keep the colour-word OR
// with the ordinary resolver, as BlitPolicy::ors_colour_word requires (reading).
struct PackedSource { @location(0) word: u32, @location(1) candidate: u32 };
@fragment
fn fs_packed(input: VertexOutput) -> PackedSource {
    if ((input.fx_flags & 128u) != 0u && input.world_pos.y >= input.sinking_row) { discard; }
    let index = voxel_byte_at(input.atlas_uv);
    if index == 0u { discard; }
    let rgb = voxel_source_rgb(index, input.remap_row, input.source_palette);
    var word = native_palette_word(vec3u(round(rgb * 255.0)), index,
        input.palette_light, tactical_a_at(input.clip_position.xy));
    if (u32(input.fx_params.y) & 6u) == 0u {
        word = native_colour_word(word, index, input.palette_light);
    }
    return PackedSource(word | 0x10000u, bitcast<u32>(f32(native_candidate(input))));
}
