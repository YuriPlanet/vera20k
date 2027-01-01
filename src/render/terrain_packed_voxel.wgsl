// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Unit 0073B140 resolves the entire indexed cache once, after layer composition.
// Translucent tinted slots forward to plain copies; keep the colour-word OR
// with the ordinary resolver, as BlitPolicy::ors_colour_word requires (reading).
struct PackedSource { @location(0) word: u32, @location(1) candidate: u32 };
@fragment
fn fs_packed(input: VertexOutput) -> PackedSource {
    let span_xy = voxel_uv_span(input.atlas_uv);
    if ((input.fx_flags & 128u) != 0u && input.world_pos.y >= input.sinking_row) { discard; }
    let index = voxel_byte_at(input.atlas_uv);
    if index == 0u { discard; }
    let selector = u32(input.fx_params.y) & 7u;
    var rgb = vec3f(0.0);
    if selector == 1u {
        rgb = voxel_source_rgb(index, input.remap_row, input.source_palette);
    } else {
        // `smooth_packed_word` resolves a single index, so guard emissive
        // seams at fractional zoom-in without splitting emissives out of
        // `.color` when downsampling below 100% zoom.
        let split_emissive = (input.palette_light.y >> 31u) != 0u
            && (is_smooth_light(input.palette_light) || !palette_has_colour_word(input.palette_light))
            && is_fractional_zoom_in(camera.zoom);
        rgb = voxel_mip_lit(
            input.atlas_uv,
            input.source_rect,
            index,
            input.remap_row,
            input.source_palette,
            span_xy,
            split_emissive,
        ).color;
    }
    let apply_cw = (selector & 6u) == 0u;
    let word = smooth_packed_word(rgb, input.palette_light, index,
        tactical_a_at(input.clip_position.xy), input.clip_position.xy, apply_cw);
    let tagged = select(word | 0x10000u, word, (word & SMOOTH_WORD_BIT) != 0u);
    return PackedSource(tagged, bitcast<u32>(f32(native_candidate(input))));
}
