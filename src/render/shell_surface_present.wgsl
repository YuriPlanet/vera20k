// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Encoded-byte RGB565 presentation for the stock main-menu shell.

@group(0) @binding(0) var source: texture_2d<f32>;

@group(0) @binding(1)
var<storage, read> codebook: array<u32>;

// Native 16-bit surface operations applied to RGB565 unit values before the
// presentation codebook (see `SurfaceEffects`).
struct SurfaceEffects {
    fade_rows: u32,
    height: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(2)
var<uniform> effects: SurfaceEffects;

// Show_Credits 0x004C3E30 band fade: row r from the edge keeps floor(v*f/256)
// with f = 255 - min(256 - 8r, 255) (row 0 black, row r >= 1 f = 8r - 1).
fn credits_fade_factor(row: u32) -> u32 {
    return 255u - min(256u - 8u * row, 255u);
}

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
) -> @builtin(position) vec4f {
    let x = f32((vertex_index << 1u) & 2u);
    let y = f32(vertex_index & 2u);
    return vec4f(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

// The stored bytes at `pixel` as RGB565 units, and their alpha byte.
fn encoded_units(pixel: vec2i) -> vec4u {
    let encoded = textureLoad(source, pixel, 0);
    let encoded_bytes = vec4u(round(encoded * 255.0));
    return vec4u(encoded_bytes.r >> 3u, encoded_bytes.g >> 2u, encoded_bytes.b >> 3u, encoded_bytes.a);
}

// `units` through the presentation codebooks.
fn presented_bytes(units: vec4u) -> vec4f {
    let presented = vec4u(codebook[units.r], codebook[32u + units.g], codebook[units.b], units.a);
    return vec4f(presented) / 255.0;
}

// Ordinary presentation. It does not read `effects`: on an Adreno 540
// (OnePlus 5T) a draw reading that always-zero uniform saw a nonzero
// `fade_rows` on most frames once a few matches had been played, faded every
// pixel to unit 0 and left each shell page black.
@fragment
fn fs_main(
    @builtin(position) position: vec4f,
) -> @location(0) vec4f {
    return presented_bytes(encoded_units(vec2i(position.xy)));
}

// VERA's HD art (`hd_switch::interface`): the surface as it was drawn, in all
// its colours.
@fragment
fn fs_whole(
    @builtin(position) position: vec4f,
) -> @location(0) vec4f {
    let encoded = textureLoad(source, vec2i(position.xy), 0);
    return encoded;
}

// Presentation with `effects` (the credits roll).
@fragment
fn fs_effects(
    @builtin(position) position: vec4f,
) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    var units = encoded_units(pixel);
    if (effects.fade_rows > 0u) {
        let y = u32(pixel.y);
        var row = effects.fade_rows;
        if (y < effects.fade_rows) {
            row = y;
        } else if (y + effects.fade_rows >= effects.height) {
            row = effects.height - 1u - y;
        }
        if (row < effects.fade_rows) {
            // Map output rows back to Show_Credits' 32 logical fade rows
            // before the native arithmetic (0x004C3E30). Larger windows must
            // stretch the band, not feed rows >= 32 into its unsigned math.
            let native_row = row * 32u / effects.fade_rows;
            units = vec4u((units.rgb * credits_fade_factor(native_row)) >> vec3u(8u), units.a);
        }
    }
    return presented_bytes(units);
}
