// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// The authoritative A plane every world blitter, surface line and A-gated
// store reads. World origin belongs to ShroudBuffer; camera rounding belongs
// to BatchRenderer. Sampling texel centers through floor preserves native
// pixels at fractional zoom/scroll.
@group(0) @binding(1) var tactical_a: texture_2d<f32>;

// VERA-only, experimental (docs/en/zoom-one-pass.md): at zoom != 1 a world
// pixel is the block from `n * zoom` plus this shift, so no block edge falls
// on a target pixel's centre (1.25 puts every fifth one there) and each
// target pixel samples one world pixel's texel, Z row and A, without a
// rounding coin toss.
const ZOOM_BLOCK_SHIFT: f32 = 0.015625;

// A world blitter's corner at `world_rel` world pixels from the camera:
// snapped to whole world pixels, then a zoom-sized block (shifted by
// ZOOM_BLOCK_SHIFT plus the integer target-pixel subpixel_offset at zoom
// != 1); at zoom 1 the plain rounding to target pixels.
fn world_block_corner(world_rel: vec2f) -> vec2f {
    let snapped = floor(world_rel + vec2f(0.5, 0.5)) * camera.zoom;
    return select(
        snapped + vec2f(ZOOM_BLOCK_SHIFT) + camera.subpixel_offset,
        snapped,
        camera.zoom == 1.0,
    );
}

// A smoothed unit's corner when `FX_SUBPIXEL` is set at `zoom > 1.0`: keeps the
// CPU-quantized target-pixel anchor so moving units glide 1 physical pixel at
// a time without pixel crawl, while preserving `world_block_corner` at zoom
// <= 1.0 and on all static sprites.
fn world_sprite_corner(world_rel: vec2f, subpixel: bool) -> vec2f {
    if (subpixel && camera.zoom > 1.0) {
        return world_rel * camera.zoom + vec2f(ZOOM_BLOCK_SHIFT) + camera.subpixel_offset;
    }
    return world_block_corner(world_rel);
}

// VERA-only: a quad point `l` world pixels from its top left, shaped by the
// instance's affine (stored as its offset from identity, so zero is none).
fn sprite_affine(l: vec2f, a: vec4f) -> vec2f {
    return vec2f(l.x + a.x * l.x + a.y * l.y, l.y + a.z * l.x + a.w * l.y);
}

// The world pixels from the target's top left to target point `position`,
// the inverse of `world_block_corner`.
fn block_world(position: vec2f) -> vec2f {
    return select(
        (position - camera.subpixel_offset - vec2f(ZOOM_BLOCK_SHIFT)) / camera.zoom,
        position,
        camera.zoom == 1.0,
    );
}
@group(0) @binding(2) var<uniform> tactical_a_source: TacticalASource;
fn tactical_a_pixel(position: vec2f) -> vec2i {
    // A reduced plane uses the camera's exact target grid, including its
    // rounding and fractional block shift. The other path is one-to-one.
    var pixel = vec2i(floor(position));
    if tactical_a_source.scale == 1.0 {
        pixel = vec2i(floor(block_world(position) + camera.camera_pos - tactical_a_source.origin));
    }
    return pixel;
}

fn tactical_a_at(position: vec2f) -> u32 {
    if tactical_a_source.scale == 0.0 { return 127u; }
    let pixel = tactical_a_pixel(position);
    if any(pixel < vec2i(0)) || any(pixel >= vec2i(textureDimensions(tactical_a))) { return 127u; }
    let a = u32(round(textureLoad(tactical_a, pixel, 0).r * 255.0));
    return fog_lifted_a(a, tactical_a_source.fog_strength);
}

// Smooth sub-cell lepton lightmap shared on bind group 0 for world shaders.
// Neutral 1x1 zero texture with `enabled = 0.0` when classic lighting is active
// or on UI/surface cameras.
struct SmoothLightParams {
    enabled: f32,
    texels_per_lepton: f32,
    inv_size: vec2f,
    scenario_rgb: vec3f,
    override_mode: f32,
    scheme_rgb: vec3f,
    _pad: f32,
};
@group(0) @binding(3) var smooth_lightmap: texture_2d<f32>;
@group(0) @binding(4) var smooth_lightmap_sampler: sampler;
@group(0) @binding(5) var<uniform> smooth_light_params: SmoothLightParams;

fn is_smooth_light(light: vec4u) -> bool {
    return (light.x & 0x00800000u) != 0u && smooth_light_params.enabled > 0.5;
}

fn smooth_lift_px(light: vec4u) -> f32 {
    let bits = ((light.y >> 24u) & 0x3Fu) | (((light.z >> 23u) & 0x7Fu) << 6u);
    let signed = (bitcast<i32>(bits << 19u)) >> 19u;
    return f32(signed);
}

fn smooth_mode(light: vec4u) -> u32 {
    return light.z >> 30u;
}

// Snap fragment coordinates onto fixed world-pixel centres so smooth lightmap
// sampling is invariant across zoom levels and sub-pixel camera panning.
fn snapped_world_pixel(position: vec2f) -> vec2f {
    return floor(block_world(position)) + camera.camera_pos + vec2f(0.5);
}

// Exact inverse of the engine's isometric ground projection
// (`util::lepton::absolute_leptons_to_screen` at Z = 0, carrying +15 row bias).
fn world_ground_to_leptons(wx: f32, ground_row_y: f32) -> vec2f {
    let wy0 = ground_row_y - 15.0;
    let scale = 256.0 / 60.0;
    return vec2f((2.0 * wy0 + wx) * scale, (2.0 * wy0 - wx) * scale);
}

// Retain a faint trace of the original terrain diamonds. Both samples use
// the same signed light field, before ambient, fog and colour conversion.
const CLASSIC_LIGHT_SHARE: f32 = 0.03;

fn sample_smooth_lightmap(leptons: vec2f) -> vec4f {
    let texel = leptons * smooth_light_params.texels_per_lepton;
    let dims = vec2f(textureDimensions(smooth_lightmap));
    if any(texel < vec2f(-0.5)) || any(texel > dims) {
        return vec4f(0.0);
    }
    let pixel = clamp(texel, vec2f(0.0), dims - vec2f(1.0));
    // Snap in map coordinates so the cell centre follows the same terrain
    // height, camera and zoom as the per-pixel sample.
    let cell_size = 256.0 * smooth_light_params.texels_per_lepton;
    let centre = (floor(pixel / cell_size) + vec2f(0.5)) * cell_size;
    let uv = (pixel + vec2f(0.5)) * smooth_light_params.inv_size;
    let centre_uv = (centre + vec2f(0.5)) * smooth_light_params.inv_size;
    let continuous = textureSampleLevel(smooth_lightmap, smooth_lightmap_sampler, uv, 0.0);
    let classic = textureSampleLevel(smooth_lightmap, smooth_lightmap_sampler, centre_uv, 0.0);
    return mix(continuous, classic, CLASSIC_LIGHT_SHARE);
}

// Generate all four corners together. Integer lattice coordinates keep
// the same contour on either side of the camera and across world zero.
fn fog_noise(p: vec2f) -> f32 {
    let base = bitcast<vec2u>(vec2i(floor(p)));
    let x = base.x + vec4u(0u, 1u, 0u, 1u);
    let y = base.y + vec4u(0u, 0u, 1u, 1u);
    var h = (x * 1597334677u) ^ (y * 3812015801u);
    h = (h ^ (h >> vec4u(16u))) * 2246822519u;
    h = (h ^ (h >> vec4u(13u))) * 3266489917u;
    let values = vec4f(h >> vec4u(8u)) * (2.0 / 16777215.0) - 1.0;
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let row = mix(values.xz, values.yw, vec2f(w.x));
    return mix(row.x, row.y, w.y);
}

// Sample the fine folds and curls on the same isometric lattice.
fn mist_folds(fold: vec2f, turn: mat2x2f, swell: f32, offset: vec2f) -> vec2f {
    let body = fog_noise(fold);
    let curl = fog_noise(turn * fold * 2.3 + vec2f(body, swell) * 0.83 + offset);
    return vec2f(body, curl);
}

// The broad folds stay anchored to the isometric world. The smaller
// curls drift in the interior, lit from the upper left.
fn remembered_ground(rgb: vec3f, fog: f32, world: vec2f, height: f32) -> vec3f {
    let p = world / vec2f(178.0, 89.0);
    let turn = mat2x2f(vec2f(0.8, 0.6), vec2f(-0.6, 0.8));
    let wind = fog_noise(p);
    let swell = fog_noise(turn * p * 1.93 + vec2f(wind * 0.71, 7.25));
    let anchor = p * 4.27 + vec2f(swell, wind) * 1.1;
    let flow = smoothstep(0.76, 1.0, fog);
    let drift = tactical_a_source.mist_drift * flow;
    let fold = anchor + drift.xy;
    let detail = mist_folds(fold, turn, swell, drift.zw);
    let broad = 0.46 * wind + 0.42 * swell;
    let shape = broad + 0.30 * detail.x + 0.14 * detail.y;
    let cloud = smoothstep(-0.47, 0.48, shape);
    let slope = detail.x - fog_noise(fold - vec2f(0.26, 0.38));

    // The sight transition always uses the stationary contour. Only
    // the narrow overlap needs a second sample of the fine folds.
    var contour = shape;
    if flow > 0.0 && fog < 1.0 {
        let still_detail = mist_folds(anchor, turn, swell, vec2f(0.0));
        contour = broad + 0.30 * still_detail.x + 0.14 * still_detail.y;
    }
    let bend = clamp(1.8 * contour, -0.96, 0.96);
    let front = fog + bend * fog * (1.0 - fog);
    let veil = mix(front, smoothstep(0.025, 0.97, front), 0.56);
    let fringe = 4.0 * veil * (1.0 - veil);

    // Low ground catches more mist. Ease across several height levels so
    // the art on a ramp and the next terrace never pick different colours.
    let valley = 1.0 - 0.27 * smoothstep(0.0, 120.0, height);
    let grey = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
    let muted = mix(rgb, vec3f(grey), 0.22 * veil);
    let sky = vec3f(0.34, 0.413, 0.53) + 0.37 * (grey - 0.40);
    let thickness = valley * (0.12 + 0.16 * cloud) * veil;
    let base = mix(muted, sky, thickness);

    // Soft shadow under a fold and a diffuse silver crest. In the interior
    // the smaller changes in light preserve ore, roads and painted detail.
    let relief = (cloud - 0.5) * 0.107 + slope * 0.036;
    let scatter = relief * veil + fringe * (0.078 * cloud - 0.013);
    let light = scatter * valley * (0.55 + 0.72 * grey);
    let mist = clamp(base + vec3f(0.91, 0.98, 1.08) * light, vec3f(0.0), vec3f(1.0));
    // Retain a little more contrast at the sight boundary than across
    // broad stretches of remembered terrain.
    return mix(rgb, mist, 0.58 + 0.12 * fringe);
}

// Continuous encoded-sRGB lighting evaluation driven by the sub-cell lepton
// lightmap, eliminating 53/27-row palette quantization and RGB565 truncation.
fn smooth_lit_encoded(
    encoded: vec3f,
    light: vec4u,
    index: u32,
    a_f: f32,
    position: vec2f,
    terrain_ground_row: f32,
    apply_colour_word: bool,
) -> vec3f {
    if index == 0u { return vec3f(0.0); }
    let snapped = snapped_world_pixel(position);
    let ground_row = select(
        snapped.y + smooth_lift_px(light),
        terrain_ground_row,
        smooth_mode(light) == 1u,
    );
    let leptons = world_ground_to_leptons(snapped.x, ground_row);
    let delta = sample_smooth_lightmap(leptons);
    let base_intensity = f32(bitcast<i32>(light.w)) / 1000.0;
    let raw_intensity = clamp(base_intensity + delta.a, 0.0, 2.0);
    let is_scheme = (light.y >> 31u) != 0u;
    let is_plain = (light.y & 0x40000000u) != 0u;
    let n = light.x >> 24u;

    // The optional second channel follows fog alone, independently of
    // lighting and shroud. Preserve team colours and unlit palette entries.
    var fog = 0.0;
    if tactical_a_source.fog_strength < 1000u && !is_scheme && n > 1u && a_f < 127.0 {
        let pixel = tactical_a_pixel(position);
        if all(pixel >= vec2i(0)) && all(pixel < vec2i(textureDimensions(tactical_a))) {
            fog = textureLoad(tactical_a, pixel, 0).g;
        }
    }
    let a_factor = a_f / 127.0;

    // `PaletteLight` stores exact 16-bit fixed-point RGB (`65535 == 1.0`) in
    // `light.xyz & 0x3ffffu`, preserving both `ColorScheme` retints and
    // neutral-hue `AltPalette` schemes without 53-row quantization.
    let scheme_rgb = vec3f(light.xyz & vec3u(0x3ffffu)) / 65535.0;

    var scale: vec3f;
    if n == 1u {
        if is_plain {
            scale = vec3f(1.0);
        } else if is_scheme {
            scale = scheme_rgb;
        } else if smooth_light_params.override_mode > 0.5 {
            scale = smooth_light_params.scheme_rgb;
        } else {
            scale = clamp(smooth_light_params.scenario_rgb + delta.rgb, vec3f(0.0), vec3f(2.0));
        }
    } else if is_scheme && index >= 240u && index <= 254u {
        let emissive = clamp((raw_intensity * a_factor) / 0.30, 0.0, 1.0);
        scale = vec3f(emissive);
    } else if is_plain {
        scale = vec3f(min(raw_intensity * a_factor, 2.0));
    } else if is_scheme {
        scale = scheme_rgb * min(raw_intensity * a_factor, 2.0);
    } else {
        let raw_rgb = clamp(smooth_light_params.scenario_rgb + delta.rgb, vec3f(0.0), vec3f(2.0));
        let max_c = max(raw_rgb.r, max(raw_rgb.g, raw_rgb.b));
        if max_c < 0.001 {
            scale = vec3f(0.0);
        } else {
            let scaled_common = min(min(raw_intensity * max_c, 2.0) * a_factor, 2.0);
            let tint_rgb = select(
                raw_rgb / max_c,
                smooth_light_params.scheme_rgb,
                smooth_light_params.override_mode > 0.5,
            );
            scale = tint_rgb * scaled_common;
        }
    }

    var out = clamp(encoded * scale, vec3f(0.0), vec3f(1.0));
    if apply_colour_word {
        let cw_r = (light.x >> 18u) & 31u;
        let cw_g = (light.y >> 18u) & 63u;
        let cw_b = (light.z >> 18u) & 31u;
        if (cw_r | cw_g | cw_b) != 0u {
            let cw = vec3f(
                f32(retail_byte5(cw_r)),
                f32(retail_byte6(cw_g)),
                f32(retail_byte5(cw_b)),
            ) / 255.0 * min(a_factor, 1.0);
            out = out + cw * (vec3f(1.0) - out);
        }
    }
    if fog > 0.0 {
        out = remembered_ground(out, fog, snapped, ground_row - snapped.y);
    }
    return out;
}

fn resolve_palette_smooth(
    encoded: vec3f,
    tint: vec3f,
    light: vec4u,
    index: u32,
    a: u32,
    position: vec2f,
    terrain_ground_row: f32,
) -> vec3f {
    if light.x >> 24u != 0u && is_smooth_light(light) {
        return srgb_decode(smooth_lit_encoded(encoded, light, index, full_shroud_floor_a(f32(a)), position, terrain_ground_row, true));
    }
    return resolve_palette(encoded, tint, light, index, a);
}

fn smooth_packed_word(
    encoded: vec3f,
    light: vec4u,
    index: u32,
    a: u32,
    position: vec2f,
    apply_colour_word: bool,
) -> u32 {
    if light.x >> 24u != 0u && is_smooth_light(light) {
        let lit = smooth_lit_encoded(encoded, light, index, full_shroud_floor_a(f32(a)), position, 0.0, apply_colour_word);
        return pack_smooth_word(vec3u(round(lit * 255.0)));
    }
    let rgb = vec3u(round(clamp(encoded, vec3f(0.0), vec3f(1.0)) * 255.0));
    var word = native_palette_word(rgb, index, light, a);
    if apply_colour_word {
        word = native_colour_word(word, index, light);
    }
    return word;
}

// Smooth tactical A sample for zoomed-out continuous lighting: bilinearly
// interpolates the 4 clamped world texels when the A plane is at 1:1 world
// scale (`0.5 <= zoom < 1.0`), or reads the exact composed screen texel when
// the plane is already at screen resolution (`zoom < 0.5`). Clamping in-plane
// neighbor taps to the plane bounds prevents out-of-bounds neutral 127 from
// leaking onto shrouded viewport edges.
fn tactical_a_smooth_at(position: vec2f) -> f32 {
    if tactical_a_source.scale == 0.0 { return 127.0; }
    let dims = vec2i(textureDimensions(tactical_a));
    if tactical_a_source.scale == 1.0 {
        let sample = block_world(position) + camera.camera_pos - tactical_a_source.origin;
        let center = vec2i(floor(sample));
        if any(center < vec2i(0)) || any(center >= dims) { return 127.0; }
        let world = sample - vec2f(0.5);
        let p0 = vec2i(floor(world));
        let f = world - vec2f(p0);
        let hi = dims - vec2i(1);
        let c0 = clamp(p0, vec2i(0), hi);
        let c1 = clamp(p0 + vec2i(1), vec2i(0), hi);
        let a00 = round(textureLoad(tactical_a, c0, 0).r * 255.0);
        let a10 = round(textureLoad(tactical_a, vec2i(c1.x, c0.y), 0).r * 255.0);
        let a01 = round(textureLoad(tactical_a, vec2i(c0.x, c1.y), 0).r * 255.0);
        let a11 = round(textureLoad(tactical_a, c1, 0).r * 255.0);
        let a = mix(mix(a00, a10, f.x), mix(a01, a11, f.x), f.y);
        return fog_lifted_a_f(a, tactical_a_source.fog_strength);
    }
    let pixel = vec2i(floor(position));
    if any(pixel < vec2i(0)) || any(pixel >= dims) { return 127.0; }
    let a = round(textureLoad(tactical_a, pixel, 0).r * 255.0);
    return fog_lifted_a_f(a, tactical_a_source.fog_strength);
}

// True when zoomed in to a non-integer scale (e.g. 119%, 125%, 141%, 150%,
// 168%). Exact 100% and integer zooms (200%, 300%, 400%) stay pixel-exact.
fn is_fractional_zoom_in(zoom: f32) -> bool {
    return zoom > 1.0 + 1e-3 && abs(zoom - round(zoom)) > 1e-3;
}

// Compute the slot-clamped sharp-bilinear UV for continuous texel coordinate
// `p` magnified by `scale` (> 1.0): keeps texel interiors razor-sharp while
// blending linearly across the 1-screen-pixel seam between adjacent texels so
// fractional zoom-in avoids uneven pixel widths and panning crawl.
fn sharp_bilinear_uv(
    p: vec2f,
    scale: vec2f,
    min_px: vec2f,
    max_px: vec2f,
    dims: vec2f,
) -> vec2f {
    let shifted = p - vec2f(0.5);
    let base = floor(shifted);
    let frac = shifted - base;
    let t = clamp((frac - vec2f(0.5)) * scale + vec2f(0.5), vec2f(0.0), vec2f(1.0));
    let sample_px = clamp(base + vec2f(0.5) + t, min_px + vec2f(0.5), max_px + vec2f(0.5));
    return sample_px / dims;
}

// Subtle house-colour weight multiplier at deep zoom-out (`< 40%`, ramping up
// to `1.35x` at `<= 15%`) so thin faction-colour accents remain readable over
// dark hulls/structures without shifting solid areas or >= 40% zoom brightness.
fn deep_zoom_house_boost(zoom: f32) -> f32 {
    return 1.0 + 0.35 * clamp((0.40 - zoom) / 0.25, 0.0, 1.0);
}

// Zoomed-out palette resolver at an explicit continuous tactical A sample `a_f`:
// integrates footprint-separated full-bright emissives with both the smooth
// sub-cell lightmap and the classic continuous float lighting path.
fn resolve_world_palette_zoom_out(
    encoded: vec3f,
    emissive: vec3f,
    emissive_weight: f32,
    tint: vec3f,
    light: vec4u,
    index: u32,
    a_f: f32,
    position: vec2f,
    terrain_ground_row: f32,
) -> vec3f {
    if light.x >> 24u != 0u && is_smooth_light(light) {
        if index == 0u {
            return vec3f(0.0);
        }
        let a_eff = full_shroud_floor_a(a_f);
        let color_scheme = (light.y >> 31u) != 0u;
        if color_scheme && emissive_weight >= 0.0 {
            let fb_w = clamp(emissive_weight, 0.0, 1.0);
            if fb_w <= 0.0 {
                return srgb_decode(smooth_lit_encoded(
                    encoded, light, 1u, a_eff, position, terrain_ground_row, true,
                ));
            }
            let fb_lit = srgb_decode(smooth_lit_encoded(
                emissive, light, 240u, a_eff, position, terrain_ground_row, true,
            ));
            if fb_w >= 1.0 {
                return fb_lit;
            }
            let norm_lit = srgb_decode(smooth_lit_encoded(
                encoded, light, 1u, a_eff, position, terrain_ground_row, true,
            ));
            return mix(norm_lit, fb_lit, fb_w);
        }
        return srgb_decode(smooth_lit_encoded(
            encoded, light, index, a_eff, position, terrain_ground_row, true,
        ));
    }
    return resolve_palette_zoom_out(
        encoded,
        emissive,
        emissive_weight,
        tint,
        light,
        index,
        a_f,
    );
}

// World-blitter palette resolver: exact smooth/classic lighting + nearest
// tactical A at 100% and zoomed-in scales (`>= LIGHT_ZOOM_EXACT_MIN`);
// continuous band-free lighting + bilinear tactical A + footprint emissive
// blending below 100% zoom.
fn resolve_world_palette(
    encoded: vec3f,
    emissive: vec3f,
    emissive_weight: f32,
    tint: vec3f,
    light: vec4u,
    index: u32,
    position: vec2f,
    terrain_ground_row: f32,
) -> vec3f {
    if camera.zoom < LIGHT_ZOOM_EXACT_MIN {
        return resolve_world_palette_zoom_out(
            encoded,
            emissive,
            emissive_weight,
            tint,
            light,
            index,
            tactical_a_smooth_at(position),
            position,
            terrain_ground_row,
        );
    }
    return resolve_palette_smooth(
        encoded,
        tint,
        light,
        index,
        tactical_a_at(position),
        position,
        terrain_ground_row,
    );
}
