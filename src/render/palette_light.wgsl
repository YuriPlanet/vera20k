// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Shared native palette conversion: 00556090 -> 007DE200 (active MMX565),
// row LUT 00420140. Sources and executable oracle are cited in palette_light.rs.
// Source colours here are encoded: the palette's bytes over 255. Tile, palette
// row and voxel palette textures are Rgba8Unorm, so they read that way; RGBA
// pages are sRGB and call srgb_encode once, where they are read.
fn srgb_encode(c: vec3f) -> vec3f {
    return select(1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055,
                  c * 12.92, c <= vec3f(0.0031308));
}
fn srgb_decode(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92,
                  c <= vec3f(0.04045));
}
// Branchless degree-4 polynomial approximation of `srgb_decode` for multi-tap
// zoom-out sprite and voxel filtering loops (avoids per-tap `pow()`). Exact at
// 0 and 1, strictly monotonic on [0, 1], with <= 1/255 round-trip error across
// all 256 sRGB bytes when paired with `srgb_encode`.
fn srgb_decode_fast(c: vec3f) -> vec3f {
    return c * (vec3f(0.050005662) + c * (vec3f(0.4559552) + c * (vec3f(0.694116209) - 0.200077071 * c)));
}
fn palette_light(encoded: vec3f, tint: vec3f) -> vec3f {
    return srgb_decode(clamp(encoded * tint, vec3f(0.0), vec3f(1.0)));
}
fn native_palette_word(rgb: vec3u, index: u32, light: vec4u, a: u32) -> u32 {
    if index == 0u { return 0u; }
    let n = light.x >> 24u;
    let brightness = u32(max(bitcast<i32>(light.w), 0));
    let q = min((min(brightness, 2000u) * 261u) >> 11u, 254u);
    let row = min(a * q * (n - 1u) / 32258u, n - 1u);
    var scale = light.xyz & vec3u(0x3ffffu);
    // scale * 2 * row / (n - 1), where n is 27 or 53 (`PaletteLight`). A constant
    // divisor lets shader compilers multiply instead of dividing per channel.
    if n > 1u { scale = ((scale * row) >> vec3u(n >> 5u)) / 13u; }
    if light.y >> 31u != 0u && index >= 240u && index <= 254u {
        let d = min(max(i32(n * 30u / 200u) - 1, 0), i32((n - 1u) / 2u));
        var neutral = 65536u;
        if n > 1u && row <= u32(d) { neutral = row * 65536u / u32(d); }
        scale = vec3u(neutral);
    }
    var lit = min((rgb * (scale >> vec3u(4u))) >> vec3u(12u), vec3u(255u));
    if (light.y & 0x40000000u) != 0u { lit = min((rgb * scale) >> vec3u(16u), vec3u(255u)); }
    return ((lit.r >> 3u) << 11u) | ((lit.g >> 2u) << 5u) | (lit.b >> 3u);
}
// Original tinted copies494CD9/498293/4993C2. Translucent slots forward
// to plain leaves; callers select whether the opaque colour word applies.
fn native_colour_word(word: u32, index: u32, light: vec4u) -> u32 {
    if index == 0u { return word; }
    return word | (((light.x >> 18u) & 31u) << 11u) | (((light.y >> 18u) & 63u) << 5u)
        | ((light.z >> 18u) & 31u);
}
// The RGB565 word a native palette draw (`light` rows nonzero) stores.
fn native_light_word(encoded: vec3f, light: vec4u, index: u32, a: u32) -> u32 {
    let rgb = vec3u(round(clamp(encoded, vec3f(0.0), vec3f(1.0)) * 255.0));
    // 493E52/494BDD/4991F4 read A only after source-hole/Z admission. A=0
    // still stores palette row zero; N1 and special indices keep their rules.
    let word = native_palette_word(rgb, index, light, a);
    return native_colour_word(word, index, light);
}
// The byte the retail surface presents for a 5- or 6-bit channel value:
// rounded, less the codebook's step (`palette_light::retail_low_bits`).
fn retail_byte5(i: u32) -> u32 {
    return (i * 255u + 15u) / 31u - ((RETAIL_FIVE_LOW >> i) & 1u);
}
fn retail_byte6(i: u32) -> u32 {
    let bits = select(RETAIL_SIX_LOW.x, RETAIL_SIX_LOW.y, i >= 32u) >> (i & 31u);
    return (i * 255u + 31u) / 63u - (bits & 1u);
}
// The linear colour whose encoding is what the retail surface presents for an
// RGB565 word. Computed, not looked up: see `palette_light::shader_source`.
fn retail_linear(word: u32) -> vec3f {
    let bytes = vec3u(retail_byte5((word >> 11u) & 31u), retail_byte6((word >> 5u) & 63u),
                      retail_byte5(word & 31u));
    return srgb_decode(vec3f(bytes) / 255.0);
}
// Linear colour for either a classic RGB565 word or a smooth RGB888 word
// tagged with bit 31 (`SMOOTH_WORD_BIT`). Classic words take `retail_linear`
// untouched.
fn word_linear(word: u32) -> vec3f {
    if (word & 0x80000000u) != 0u {
        let bytes = vec3f(
            f32((word >> 16u) & 255u),
            f32((word >> 8u) & 255u),
            f32(word & 255u),
        );
        return srgb_decode(bytes / 255.0);
    }
    return retail_linear(word);
}
fn resolve_palette(encoded: vec3f, tint: vec3f, light: vec4u, index: u32, a: u32) -> vec3f {
    if light.x >> 24u == 0u {
        // Precomposed RGBA, alpha and FX lack native palette/packed-composition
        // metadata. Retain their compatibility source shading, now at the
        // source store rather than multiplying previously drawn surface lines.
        // Surface/UI bindings supply neutral A. This is not native alpha parity.
        return palette_light(encoded, tint) * (f32(a) / 127.0);
    }
    return retail_linear(native_light_word(encoded, light, index, a));
}

// Map the stock full-shroud floor (A <= 2) cleanly to pitch black while
// keeping neutral unshrouded A = 127 at exact 1.0x and glows (A > 127)
// linear. The continuous (smooth and zoomed-out) lighting paths read A
// through this; the RGB565 row path already truncates A <= 2 to row 0.
fn full_shroud_floor_a(a_f: f32) -> f32 {
    return select(a_f, max(a_f - 2.0, 0.0) * (127.0 / 125.0), a_f < 127.0);
}

// Slack below 100% zoom so wheel notches in and back out that land a rounding
// error short of 1.0 stay on the pixel-exact RGB565 path.
const LIGHT_ZOOM_EXACT_MIN: f32 = 1.0 - 1e-4;

// Whether `light` carries a nonzero RGB565 colour-word tint whose bitwise-OR
// semantics stay on the exact packed word path.
fn palette_has_colour_word(light: vec4u) -> bool {
    return (((light.x >> 18u) & 31u) | ((light.y >> 18u) & 63u) | ((light.z >> 18u) & 31u)) != 0u;
}

// Continuous floating-point palette lighting for zoomed-out views
// (`camera.zoom < LIGHT_ZOOM_EXACT_MIN`), matching the brightness curve of
// `native_palette_word` without integer row stepping or RGB565 5-6-5 banding.
//
// `emissive_weight`:
// - `< 0.0`: single-index mode (baked RGBA atlases); checks `index` in 240..=254.
// - `0.0..=1.0`: footprint coverage fraction of full-bright indices (240..=254)
//   from indexed SHP / voxel filtering; lights `encoded` (normal) and `emissive`
//   (full-bright) separately and mixes them in linear light so 1-px glowing
//   windows and lamps stay steady instead of strobing during pan/zoom.
fn resolve_palette_zoom_out(
    encoded: vec3f,
    emissive: vec3f,
    emissive_weight: f32,
    tint: vec3f,
    light: vec4u,
    index: u32,
    a_f: f32,
) -> vec3f {
    let n = light.x >> 24u;
    if n == 0u {
        var base = palette_light(encoded, tint);
        if emissive_weight > 0.0 {
            base = mix(base, palette_light(emissive, tint), clamp(emissive_weight, 0.0, 1.0));
        }
        return base * (a_f / 127.0);
    }
    if index == 0u {
        return vec3f(0.0);
    }
    if palette_has_colour_word(light) {
        return retail_linear(native_light_word(
            encoded,
            light,
            index,
            u32(round(clamp(a_f, 0.0, 255.0))),
        ));
    }
    let brightness = u32(max(bitcast<i32>(light.w), 0));
    let q = min((min(brightness, 2000u) * 261u) >> 11u, 254u);
    let a_eff = full_shroud_floor_a(a_f);
    let base_scale = vec3f(light.xyz & vec3u(0x3ffffu)) / 65536.0;
    var row_f = 0.0;
    var normal_scale = base_scale;
    if n > 1u {
        let n_span = f32(n - 1u);
        row_f = min(a_eff * f32(q) * n_span / 32258.0, n_span);
        normal_scale = base_scale * (2.0 * row_f / n_span);
    }

    let color_scheme = (light.y >> 31u) != 0u;
    var fb_w = 0.0;
    if color_scheme {
        if emissive_weight < 0.0 {
            fb_w = select(0.0, 1.0, index >= 240u && index <= 254u);
        } else {
            fb_w = clamp(emissive_weight, 0.0, 1.0);
        }
    }
    if fb_w <= 0.0 {
        return srgb_decode(clamp(encoded * normal_scale, vec3f(0.0), vec3f(1.0)));
    }
    let d = min(max(i32(n * 30u / 200u) - 1, 0), i32((n - 1u) / 2u));
    var neutral = 1.0;
    if n > 1u && d > 0 && row_f < f32(d) {
        neutral = clamp(row_f / f32(d), 0.0, 1.0);
    }
    let fb_color = select(emissive, encoded, emissive_weight < 0.0);
    let fb_lit = srgb_decode(clamp(fb_color * neutral, vec3f(0.0), vec3f(1.0)));
    if fb_w >= 1.0 {
        return fb_lit;
    }
    let norm_lit = srgb_decode(clamp(encoded * normal_scale, vec3f(0.0), vec3f(1.0)));
    return mix(norm_lit, fb_lit, fb_w);
}

// This increment owns opaque, unmodified source pixels. Packed native alpha
// compositing and cloak/effect routing retain their compatibility paths.
fn opaque_palette(light: vec4u, alpha: f32, flags: u32) -> vec4u {
    if (alpha < 1.0 || flags != 0u) { return vec4u(0u); }
    return light;
}
