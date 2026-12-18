// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Native Convert palette/A precedes 004984D0/004986D0/004988C0.
// Translucent tinted slots forward to plain copies (instruction reading;
// BlitPolicy::ors_colour_word). Use the untinted conversion even when an
// opaque source producer retained a colour word in its PaletteLight.
struct PackedSource { @location(0) word: u32, @location(1) candidate: u32 };
@fragment
fn fs_packed(input: VertexOutput) -> PackedSource {
    let texel = source_texel(input.uv);
    let index = textureLoad(source_indices, texel, 0).r;
    if index == 0u { discard; }
    let candidate = native_candidate(input);
    // An HD twin's texel under the UV, or a mipmapped overlay/bridge atlas's
    // slot-clamped linear-light mip below 100% zoom.
    let color = source_color_rect(input.uv, input.source_rect, index, input.source_palette);
    let rgb = vec3u(round(color.rgb * 255.0));
    let word = native_palette_word(rgb, index, input.palette_light, tactical_a_at(input.position.xy));
    // R32Uint candidate: the OpenGL compatibility mode has no float colour
    // target, so the float bits are stored raw.
    return PackedSource(word | 0x10000u, bitcast<u32>(f32(candidate)));
}
