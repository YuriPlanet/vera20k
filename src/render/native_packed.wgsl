// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Original RGB565 mask initializer004BAA73..004BAAC1 and shadow496250.
// Executed for every input word by tools/terrain_draw_oracle/leaf.py.
const SMOOTH_WORD_BIT: u32 = 0x80000000u;

fn native_half_word(word: u32) -> u32 {
    return (word >> 1u) & 0x7befu;
}

fn native_rgb565_word(rgb: vec3u) -> u32 {
    return ((rgb.r >> 3u) << 11u) | ((rgb.g >> 2u) << 5u) | (rgb.b >> 3u);
}

fn pack_smooth_word(rgb: vec3u) -> u32 {
    let c = min(rgb, vec3u(255u));
    return SMOOTH_WORD_BIT | (c.r << 16u) | (c.g << 8u) | c.b;
}

fn word_to_rgb8(word: u32) -> vec3u {
    if (word & SMOOTH_WORD_BIT) != 0u {
        return vec3u((word >> 16u) & 255u, (word >> 8u) & 255u, word & 255u);
    }
    return vec3u(((word >> 11u) & 31u) << 3u, ((word >> 5u) & 63u) << 2u, (word & 31u) << 3u);
}

fn word_to_rgb8_expanded(word: u32) -> vec3u {
    if (word & SMOOTH_WORD_BIT) != 0u {
        return vec3u((word >> 16u) & 255u, (word >> 8u) & 255u, word & 255u);
    }
    let r5 = (word >> 11u) & 31u;
    let g6 = (word >> 5u) & 63u;
    let b5 = word & 31u;
    return vec3u((r5 << 3u) | (r5 >> 2u), (g6 << 2u) | (g6 >> 4u), (b5 << 3u) | (b5 >> 2u));
}

fn half_word(word: u32) -> u32 {
    if (word & SMOOTH_WORD_BIT) != 0u {
        return pack_smooth_word(word_to_rgb8(word) >> vec3u(1u));
    }
    return native_half_word(word);
}

// The word of a pixel that held `under`, where a sprite with a soft edge covers
// `cover` of it and would leave `over`.
fn covered_word(under: u32, over: u32, cover: f32) -> u32 {
    if cover >= 0.998 { return over; }
    let mixed = vec3u(round(mix(vec3f(word_to_rgb8_expanded(under)),
        vec3f(word_to_rgb8_expanded(over)), cover)));
    if ((under | over) & SMOOTH_WORD_BIT) != 0u { return pack_smooth_word(mixed); }
    return native_rgb565_word(mixed);
}

fn blend_word(source: u32, destination: u32, selector_bits: u32) -> u32 {
    let selector = selector_bits & 6u;
    if ((source | destination) & SMOOTH_WORD_BIT) == 0u {
        if selector == 0u {
            if (selector_bits & 1u) != 0u { return native_half_word(destination); }
            return source & 0xffffu;
        }
        if selector == 4u {
            return (native_half_word(source) + native_half_word(destination)) & 0xffffu;
        }
        let s = (source >> 2u) & 0x39e7u;
        let d = (destination >> 2u) & 0x39e7u;
        return select(s + d * 3u, s * 3u + d, selector == 2u) & 0xffffu;
    }
    let d = word_to_rgb8_expanded(destination);
    if selector == 0u {
        if (selector_bits & 1u) != 0u { return pack_smooth_word(d >> vec3u(1u)); }
        if (source & SMOOTH_WORD_BIT) == 0u { return source & 0xffffu; }
        return source;
    }
    let s = word_to_rgb8_expanded(source);
    if selector == 4u {
        return pack_smooth_word((s + d) >> vec3u(1u));
    }
    let mixed = select((s + d * 3u) >> vec3u(2u), (s * 3u + d) >> vec3u(2u), selector == 2u);
    return pack_smooth_word(mixed);
}
