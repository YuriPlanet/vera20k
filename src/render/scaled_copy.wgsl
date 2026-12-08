// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// A scaled copy of a surface: the match frame's bars and the active-game
// shells (`upscale_pass`) and the sidebar's size (`sidebar_surface`).
//
// Source pixel (0, 0) lands at `origin`, and each source pixel covers
// `scale` x `scale` target pixels. A whole scale copies blocks. Between whole
// scales a target pixel can straddle two source pixels on an axis; it blends
// them by how much of it each covers (a box filter), so a source pixel keeps
// its own colour wherever it covers a target pixel alone and only the seams
// soften. When shrinking, integrate every source texel covered by the target
// pixel instead of dropping thin details through nearest-neighbor sampling.
// The draw's scissor covers exactly the scaled surface.

struct Params {
    origin: vec2f,   // target pixel where source pixel (0, 0) lands
    scale: f32,      // target pixels per source pixel, positive
    sharp: f32,      // 1 for a whole scale
};

struct FrameParams {
    rect: vec4f,         // target-pixel (x, y, width, height) of the rounded frame
    border_color: vec4f, // target-space RGB + linear alpha
    style: vec4f,        // x = corner_radius (px), y = border_width (px)
};

@group(0) @binding(0) var t_source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;
@group(0) @binding(2) var<uniform> frame: FrameParams;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4f {
    // One triangle that covers the whole target.
    let x = f32((idx << 1u) & 2u);
    let y = f32(idx & 2u);
    return vec4f(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn texel(at: vec2i) -> vec4f {
    let last = vec2i(textureDimensions(t_source)) - 1;
    return textureLoad(t_source, clamp(at, vec2i(0), last), 0);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return scaled(position.xy);
}

// Scaled copy clipped to a rounded rectangle with an anti-aliased inner border.
@fragment
fn fs_framed(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let half_size = frame.rect.zw * 0.5;
    let center = frame.rect.xy + half_size;
    let radius = clamp(frame.style.x, 0.0, min(half_size.x, half_size.y));
    let stroke = max(frame.style.y, 0.0);
    let p = position.xy - center;
    let q = abs(p) - (half_size - vec2f(radius));
    let dist = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    let outer = clamp(0.5 - dist, 0.0, 1.0);
    if outer <= 0.0 {
        discard;
    }
    let inner = clamp(0.5 - (dist + stroke), 0.0, 1.0);
    let border_cov = clamp((outer - inner) / outer, 0.0, 1.0);
    let src = scaled(position.xy);
    let rgb = mix(src.rgb, frame.border_color.rgb, frame.border_color.a * border_cov);
    return vec4f(rgb, outer);
}

// The target pixel centred on `position`.
fn scaled(position: vec2f) -> vec4f {
    // `position` is the pixel centre; here it is in source pixels.
    let centre = (position - params.origin) / params.scale;
    if params.sharp != 0.0 {
        // The floor names the block.
        return texel(vec2i(floor(centre)));
    }
    if params.scale < 1.0 {
        // Area resampling of the completed image: palette, transparent holes,
        // depth and destination-dependent blits have already been resolved.
        // textureLoad addresses texels directly:
        // https://www.w3.org/TR/WGSL/#textureload
        let lo = (position - vec2f(0.5) - params.origin) / params.scale;
        let hi = (position + vec2f(0.5) - params.origin) / params.scale;
        var sum = vec4f(0.0);
        let first = vec2i(floor(lo));
        if all(vec2i(ceil(hi)) - first <= vec2i(4)) {
            // Down to a scale of 1/3 a pixel touches at most 4 texels per
            // axis: the loops run a fixed 4 x 4, each texel weighted by how
            // much of it the pixel covers (none past `hi`). Bounds read from
            // `lo` and `hi` made an Adreno 540 (OnePlus 5T) lose its GPU
            // within minutes while the sidebar was copied at 0.8.
            for (var j = 0; j < 4; j += 1) {
                let y = first.y + j;
                let wy = max(min(hi.y, f32(y + 1)) - max(lo.y, f32(y)), 0.0);
                for (var i = 0; i < 4; i += 1) {
                    let x = first.x + i;
                    let wx = max(min(hi.x, f32(x + 1)) - max(lo.x, f32(x)), 0.0);
                    sum += texel(vec2i(x, y)) * (wx * wy);
                }
            }
            return sum * (params.scale * params.scale);
        }
        // Shrinks below 1/3 (desktop zooms above 300%) touch more texels.
        for (var y = first.y; y < i32(ceil(hi.y)); y += 1) {
            let wy = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
            for (var x = first.x; x < i32(ceil(hi.x)); x += 1) {
                let wx = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
                sum += texel(vec2i(x, y)) * (wx * wy);
            }
        }
        return sum * (params.scale * params.scale);
    }
    // The target pixel spans 1 / scale source pixels, so at most two per
    // axis: `first` holds its top-left corner, `t` is its share past the seam.
    let half = 0.5 / params.scale;
    let first = floor(centre - half);
    let t = clamp((centre + half - (first + 1.0)) * params.scale, vec2f(0.0), vec2f(1.0));
    let at = vec2i(first);
    let top = mix(texel(at), texel(at + vec2i(1, 0)), t.x);
    let bottom = mix(texel(at + vec2i(0, 1)), texel(at + vec2i(1, 1)), t.x);
    return mix(top, bottom, t.y);
}
