// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// The xBR smoothing helpers (`smooth_corner`, `smooth_chrome`) are derived from
// FFmpeg's `libavfilter/vf_xbr.c` (GPL-3.0-or-later; see `src/render/xbr.rs`):
// Copyright (c) 2011, 2012 Hyllian/Jararaca <sergiogdb@gmail.com>
// Copyright (c) 2014 Arwa Arif <arwaarif1994@gmail.com>
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply to VERA20K-authored portions where applicable; see LEGAL.md.

// Camera uniform: viewport size, scroll position, and depth parameters.
struct Camera {
    screen_size: vec2f,
    camera_pos: vec2f,
    // Zoom level: 1.0 = native, >1.0 = zoomed in, <1.0 = zoomed out.
    zoom: f32,
    world_origin_y: f32,
    world_height: f32,
    pad1: f32,
    native_z_origin_y: f32,
    native_z_pan: f32,
    subpixel_offset: vec2f,
};
@group(0) @binding(0) var<uniform> camera: Camera;

// The source page bindings (nearest-neighbor sampler for pixel art) are
// supplied by sprite_source.wgsl.

// Per-instance data from the instance buffer.
struct Instance {
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    @location(2) uv_origin: vec2f,
    @location(3) uv_size: vec2f,
    @location(4) depth: f32,
    // tint in rgb, alpha in a (one attribute, `SpriteInstance::tint` + `alpha`).
    @location(5) tint_alpha: vec4f,
    // `SpriteInstance::affine`: the quad's 2x2 shape about its top left.
    @location(6) affine: vec4f,
    @location(7) remap_row: u32,
    @location(8) fx_flags: u32,
    @location(9) fx_params: vec4f,
    @location(14) palette_light: vec4u,
    @location(15) source_palette: u32,
};

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) tint: vec3f,
    @location(2) alpha: f32,
    @location(3) @interpolate(flat) fx_flags: u32,
    @location(4) fx_params: vec4f,
    // The quad's UV rectangle, used by `fs_shell_smooth` and per-slot zoom-out
    // filtering (`sampled_source_color_rect`).
    @location(5) @interpolate(flat) source_rect: vec4f,
    // A health row can span several copies of the same source frame.
    @location(6) @interpolate(flat) frame_width: f32,
    @location(11) @interpolate(flat) palette_light: vec4u,
    @location(13) @interpolate(flat) source_palette: u32,
};

// At whole multiples the original texels already fall on pixel boundaries.
// Filter fractional scales in either direction to keep thin pips even.
fn filter_frame_art() -> bool {
    let integral = max(1.0, round(camera.zoom));
    return abs(camera.zoom - integral) > 1.0 - SPRITE_ZOOM_EXACT_MIN;
}

const FX_SUBPIXEL: u32 = 512u;

// Frame strips already share one aligned origin. Preserve the spacing
// between their pieces through the entire zoom range.
fn vertex_impl(
    idx: u32,
    instance: Instance,
    on_frame: bool,
) -> VertexOutput {
    // Quad vertex positions: (0,0) top-left to (1,1) bottom-right.
    var quad_pos = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    var quad_uv = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );

    let local: vec2f = quad_pos[idx];
    let subpixel: bool = (instance.fx_flags & FX_SUBPIXEL) != 0u;
    // Keep the source-to-screen scale exact. Padding a quad while keeping its
    // UV range stretches every sprite independently, distorting pixel spacing
    // and misaligning neighboring terrain texels. Nearest sampling needs no
    // extra coverage; shared world boundaries project to the same screen edge.
    // Corners snap to whole world pixels, then scale by the zoom, so each
    // world pixel is one zoom-sized block (docs/en/zoom-one-pass.md); at zoom 1
    // this is the plain rounding to target pixels. Smoothed units with
    // FX_SUBPIXEL keep their target-pixel quantized anchor at zoom > 1.
    let world_rel: vec2f = instance.position + sprite_affine(local * instance.size, instance.affine) - camera.camera_pos;
    var pixel_pos: vec2f = select(
        world_sprite_corner(world_rel, subpixel),
        world_rel * camera.zoom + camera.subpixel_offset,
        on_frame,
    );
    var uv = instance.uv_origin + quad_uv[idx] * instance.uv_size;
    if on_frame && filter_frame_art() {
        // Cover every pixel touched by the original artwork, even when a
        // pip is narrower than one pixel. Extrapolate its UV by the same
        // half pixel so its actual scale and the texture bounds stay exact.
        let edge = local - vec2f(0.5);
        pixel_pos += edge;
        uv += edge * instance.uv_size / (instance.size * camera.zoom);
    }

    // Convert pixel coordinates to clip space.
    // Screen: (0,0) = top-left, (screen_size) = bottom-right.
    // Clip: (-1,-1) = bottom-left, (1,1) = top-right.
    let clip_x: f32 = (pixel_pos.x / camera.screen_size.x) * 2.0 - 1.0;
    let clip_y: f32 = 1.0 - (pixel_pos.y / camera.screen_size.y) * 2.0;

    var output: VertexOutput;
    output.position = vec4f(clip_x, clip_y, instance.depth, 1.0);
    output.uv = uv;
    output.source_rect = vec4f(instance.uv_origin, instance.uv_size);
    output.frame_width = instance.size.x;
    output.tint = instance.tint_alpha.rgb;
    output.alpha = instance.tint_alpha.a;
    output.fx_flags = instance.fx_flags & ~FX_SUBPIXEL;
    output.fx_params = instance.fx_params;
    output.palette_light = instance.palette_light;
    output.source_palette = instance.source_palette;
    return output;
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, instance: Instance) -> VertexOutput {
    return vertex_impl(idx, instance, false);
}

// Deferred health strips keep their world geometry at every zoom.
@vertex
fn vs_frame(@builtin(vertex_index) idx: u32, instance: Instance) -> VertexOutput {
    return vertex_impl(idx, instance, true);
}

// Shared native storage conversion is used only by pipelines that test Z.
@vertex
fn vs_depth(@builtin(vertex_index) idx: u32, instance: Instance) -> VertexOutput {
    var output = vertex_impl(idx, instance, false);
    output.position.z = compatibility_depth_on_native_axis(
        instance.depth,
        native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan),
        camera.world_origin_y, camera.world_height);
    return output;
}

fn apply_fx(color: vec4f, _flags: u32, params: vec4f) -> vec4f {
    // Original location: `RA2-GAME.EXE-IDB` canon,
    // `rendering.drawStateEffects.ra2yr.json`; this representation-neutral
    // branch mirrors the voxel shader so SHP and VXL share one DrawState ABI.
    // YR resolves selector opacity before either SHP or VXL submission. EMP
    // and mirror deliberately remain no-op residuals. An effect on the
    // object's light, such as the Iron Curtain's tint, scales the intensity
    // its PaletteLight carries (natively GetEffectTintIntensity 0x0070E360
    // scales the intensity argument, which selects the LightConvert row);
    // only opacity is applied here.
    return vec4f(color.rgb, color.a * params.x);
}


// Color resolution is supplied by palette_light::shader_source.

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4f {
    return shade_lit(input, false);
}

// Health strips are made of many tiny adjacent sprites. Average the actual
// colours and transparent holes under this pixel in linear light. Only this
// frame's part of the sheet contributes, including at fractional zoom.
@fragment
fn fs_frame(input: VertexOutput) -> @location(0) vec4f {
    let a = tactical_a_at(input.position.xy);
    if source_hd() {
        // Replacement pictures already have their own filtered mip chain.
        let color = shade(input, a);
        let offset = input.uv - input.source_rect.xy;
        if any(offset < vec2f(0.0)) || any(offset >= input.source_rect.zw) { discard; }
        return color;
    }
    let dims = vec2f(textureDimensions(t_sprite));
    let rect = round(input.source_rect * dims.xyxy);
    // Work in row-local pixels. Wrap reads within the pip frame, but
    // clamp coverage only at the outside of the entire row.
    let width = max(rect.z, 1.0);
    let tiled = input.frame_width > width;
    let local = (input.uv - input.source_rect.xy) * dims;
    let center = vec2f(local.x * (input.frame_width / width), local.y);
    if !filter_frame_art() {
        var source = input;
        if tiled {
            source.uv.x = (rect.x + center.x % width) / dims.x;
        }
        return shade(source, a);
    }
    let reach = vec2f(0.5 / camera.zoom);
    let lo = max(center - reach, vec2f(0.0));
    let hi = min(center + reach, vec2f(input.frame_width, rect.w));
    if any(hi <= lo) { discard; }
    let start = floor(lo);
    // Exact through quarter zoom, bounded work on very large maps.
    var stride = max(ceil((hi - start) / 5.0), vec2f(1.0));
    // Step by single texels across a short repeating row. An even stride
    // would sample just the dark edge of each two-pixel pip at low zoom.
    if tiled && hi.x - start.x <= 64.0 { stride.x = 1.0; }
    var sum = vec4f(0.0);
    for (var y = start.y; y < hi.y; y += stride.y) {
        for (var x = start.x; x < hi.x; x += stride.x) {
            let cell_lo = max(lo, vec2f(x, y));
            let cell_hi = min(hi, vec2f(x, y) + stride);
            let cell = vec2i(floor((cell_lo + cell_hi) * 0.5));
            let texel = vec2i(rect.xy) + vec2i(cell.x % i32(width), cell.y);
            let sample = textureLoad(t_sprite, texel, 0);
            if sample.a > 0.0 {
                let index = textureLoad(source_indices, texel, 0).r;
                let color = resolve_palette(srgb_encode(sample.rgb), input.tint,
                    input.palette_light, index, a);
                let span = cell_hi - cell_lo;
                sum += vec4f(color, 1.0) * (span.x * span.y * sample.a);
            }
        }
    }
    if sum.a <= 0.0 { discard; }
    let coverage = saturate(sum.a * camera.zoom * camera.zoom);
    return apply_fx(vec4f(sum.rgb / sum.a, coverage * input.alpha), input.fx_flags, input.fx_params);
}

// Surface stores at neutral A (the ground marks). The stored color reads no
// palette row. The line strokes draw through `surface_strokes.wgsl`.
@fragment
fn fs_surface_store(input: VertexOutput) -> @location(0) vec4f {
    return shade_lit(input, true);
}

fn shade_lit(input: VertexOutput, neutral_a: bool) -> vec4f {
    let index: u32 = lit_index(input.uv);
    let light = opaque_palette(input.palette_light, input.alpha, input.fx_flags);
    let split_emissive =
        (light.y >> 31u) != 0u && (is_smooth_light(light) || !palette_has_colour_word(light));
    let src = sampled_source_lit_rect(
        input.uv,
        input.source_rect,
        index,
        input.source_palette,
        split_emissive,
    );
    if (src.color.a < 0.01) {
        discard;
    }
    let out_alpha = src.color.a * input.alpha;
    let final_light = opaque_palette(input.palette_light,
        select(out_alpha, input.alpha, soft_cover(input.source_palette)), input.fx_flags);
    var lit: vec3f;
    if neutral_a {
        if camera.zoom < LIGHT_ZOOM_EXACT_MIN {
            lit = resolve_world_palette_zoom_out(
                src.color.rgb,
                src.emissive,
                src.emissive_weight,
                input.tint,
                final_light,
                index,
                127.0,
                input.position.xy,
                0.0,
            );
        } else {
            lit = resolve_palette_smooth(
                src.color.rgb,
                input.tint,
                final_light,
                index,
                127u,
                input.position.xy,
                0.0,
            );
        }
    } else {
        lit = resolve_world_palette(
            src.color.rgb,
            src.emissive,
            src.emissive_weight,
            input.tint,
            final_light,
            index,
            input.position.xy,
            0.0,
        );
    }
    return apply_fx(vec4f(lit, out_alpha), input.fx_flags, input.fx_params);
}

fn shade(input: VertexOutput, a: u32) -> vec4f {
    let index: u32 = lit_index(input.uv);
    return shade_color(
        input,
        sampled_source_color_rect(input.uv, input.source_rect, index, input.source_palette),
        index,
        a,
    );
}

// What an encoded source colour stores: the shared end of every colour path here.
fn shade_color(input: VertexOutput, color: vec4f, index: u32, a: u32) -> vec4f {
    // Discard fully transparent pixels so they don't write to the depth buffer.
    // Without this, transparent regions of sprite quads would occlude objects behind them.
    if (color.a < 0.01) {
        discard;
    }
    // Map lighting happens before the shared DrawState effect branch, matching
    // the voxel fragment path. Alpha 1.0 = opaque; no draw state changes order.
    return apply_fx(
        vec4f(resolve_palette_smooth(color.rgb, input.tint, opaque_palette(input.palette_light, color.a * input.alpha, input.fx_flags), index, a, input.position.xy, 0.0), color.a * input.alpha),
        input.fx_flags,
        input.fx_params,
    );
}

// VERA's smooth online client (`[VERA] SmoothOnlineMenus=`, off by default),
// for RGBA chrome pages. Nearest sampling at a fractional scale gives source
// pixels uneven widths, and stair-steps on every curve. Here each enlarged
// pixel is the box-filtered average of the source pixels under it, so its
// pixels stay even at any scale, plus 40% of the rounding xBR gives corners.
// A quad drawn at its own size stays exactly as it was. Text and the cursor
// never come here.
//
// `smooth_corner` is one turn of the corner test in `render::xbr`: FFmpeg's
// vf_xbr rule, with its colour distance and threshold. FFmpeg's blends fill
// fixed sub-pixel slots for 2x, 3x and 4x; this draws the same corners as
// lines through the source pixel, as Hyllian's xBR-lv2 shader does, so they
// fit any scale. Presentation only.

// Source pixels a screen pixel spans, at and above which a quad is not enlarged.
const SMOOTH_NATIVE_FOOTPRINT: f32 = 0.995;
// Rounding strength for enlarged online menu art.
const SMOOTH_STRENGTH: f32 = 0.4;
// FFmpeg's `eq` threshold of 155, on these 0..1 channels.
const SMOOTH_EQUAL: f32 = 0.6078;
// A corner takes the nearer of its two neighbours' colours, so where either
// neighbour is closer than this its rounding would move the pixel by at most
// 40% of this. Too little to see, and leaving those pixels out spares the
// costly part of the test on most of the art's fine grain.
const SMOOTH_CONTRAST: f32 = 0.06;

struct SmoothTexel {
    // Premultiplied so that clear pixels add no colour. Square roots stand in
    // for sRGB's curve: xBR and its mix work on stored bytes, not on light.
    color: vec4f,
    // FFmpeg's YUV, and alpha so a clear pixel differs from a black one.
    yuva: vec4f,
}

struct SmoothCorner {
    px: vec4f,
    blend: f32,
}

// The texel `offset` from `cell`, kept inside the quad's source rectangle:
// past it a piece's edge repeats, as `render::xbr` reads past a piece's edge.
fn smooth_texel(cell: vec2f, offset: vec2f, bounds: vec4f) -> SmoothTexel {
    let source = textureLoad(t_sprite, vec2i(clamp(cell + offset, bounds.xy, bounds.zw)), 0);
    let rgb = sqrt(source.rgb) * source.a;
    return SmoothTexel(
        vec4f(rgb, source.a),
        vec4f(
            dot(rgb, vec3f(0.299, 0.587, 0.114)),
            dot(rgb, vec3f(-0.169, -0.331, 0.5)),
            dot(rgb, vec3f(0.5, -0.419, -0.081)),
            source.a,
        ),
    );
}

fn smooth_df(a: SmoothTexel, b: SmoothTexel) -> f32 {
    return dot(abs(a.yuva - b.yuva), vec4f(1.0));
}

fn smooth_eq(a: SmoothTexel, b: SmoothTexel) -> bool {
    return smooth_df(a, b) < SMOOTH_EQUAL;
}

fn smooth_same(a: SmoothTexel, b: SmoothTexel) -> bool {
    return all(a.yuva == b.yuva);
}

// One turn of the rule, named as in `render::xbr::corner`, for a corner whose
// `ph` and `pf` both differ from `pe`. `right` and `down` are the turn's axes
// in the page. `at` is the fragment's place in the source pixel with the
// corner this turn rounds at (1, 1); `pixel` is a screen pixel's size there.
fn smooth_corner(
    cell: vec2f, bounds: vec4f, right: vec2f, down: vec2f,
    pe: SmoothTexel, pi: SmoothTexel, ph: SmoothTexel, pf: SmoothTexel,
    pg: SmoothTexel, pc: SmoothTexel, pd: SmoothTexel, pb: SmoothTexel,
    at: vec2f, pixel: f32,
) -> SmoothCorner {
    var corner: SmoothCorner;
    let f4 = smooth_texel(cell, 2.0 * right, bounds);
    let i4 = smooth_texel(cell, 2.0 * right + down, bounds);
    let h5 = smooth_texel(cell, 2.0 * down, bounds);
    let i5 = smooth_texel(cell, right + 2.0 * down, bounds);
    let e = smooth_df(pe, pc) + smooth_df(pe, pg) + smooth_df(pi, h5) + smooth_df(pi, f4)
        + 4.0 * smooth_df(ph, pf);
    let i = smooth_df(ph, pd) + smooth_df(ph, i5) + smooth_df(pf, i4) + smooth_df(pf, pb)
        + 4.0 * smooth_df(pe, pi);
    if e > i {
        return corner;
    }
    corner.px = select(ph.color, pf.color, smooth_df(pe, pf) <= smooth_df(pe, ph));
    // Each edge is a line through the pixel, anti-aliased over a screen pixel;
    // the unsure case rounds only the corner's tip.
    let sum = at.x + at.y;
    corner.blend = saturate((sum + pixel - 1.75) / (2.0 * pixel));
    let sharp = e < i
        && ((!smooth_eq(pf, pb) && !smooth_eq(ph, pd))
            || (smooth_eq(pe, pi) && !smooth_eq(pf, i4) && !smooth_eq(ph, i5))
            || smooth_eq(pe, pg)
            || smooth_eq(pe, pc));
    if sharp {
        corner.blend = max(corner.blend, saturate((sum + pixel - 1.5) / (2.0 * pixel)));
        let ke = smooth_df(pf, pg);
        let ki = smooth_df(ph, pc);
        if 2.0 * ke <= ki && !smooth_same(pe, pg) && !smooth_same(pd, pg) {
            let line = at.y + 0.5 * at.x;
            corner.blend = max(corner.blend, saturate((line + 0.5 * pixel - 1.0) / pixel));
        }
        if ke >= 2.0 * ki && !smooth_same(pe, pc) && !smooth_same(pb, pc) {
            let line = at.y + 2.0 * at.x;
            corner.blend = max(corner.blend, saturate((line + pixel - 2.0) / (2.0 * pixel)));
        }
    }
    return corner;
}

// A premultiplied smooth colour as the linear straight alpha `shade_color` takes.
fn smooth_store(color: vec4f) -> vec4f {
    let rgb = saturate(color.rgb / max(color.a, 0.001));
    return vec4f(rgb * rgb, saturate(color.a));
}

// The smoothed colour at `position` in source pixels. `rect` is the quad's
// source rectangle in pixels and `scale` the screen pixels per source pixel.
fn smooth_chrome(position: vec2f, rect: vec4f, scale: vec2f) -> vec4f {
    let cell = floor(position);
    let at = position - cell;
    let first = floor(rect.xy + vec2f(0.001));
    let bounds = vec4f(first, max(ceil(rect.xy + rect.zw - vec2f(0.001)) - vec2f(1.0), first));

    let pa = smooth_texel(cell, vec2f(-1.0, -1.0), bounds);
    let pb = smooth_texel(cell, vec2f(0.0, -1.0), bounds);
    let pc = smooth_texel(cell, vec2f(1.0, -1.0), bounds);
    let pd = smooth_texel(cell, vec2f(-1.0, 0.0), bounds);
    let pe = smooth_texel(cell, vec2f(0.0, 0.0), bounds);
    let pf = smooth_texel(cell, vec2f(1.0, 0.0), bounds);
    let pg = smooth_texel(cell, vec2f(-1.0, 1.0), bounds);
    let ph = smooth_texel(cell, vec2f(0.0, 1.0), bounds);
    let pi = smooth_texel(cell, vec2f(1.0, 1.0), bounds);

    // How much of the screen pixel lies over the source pixels before and
    // after this one along each axis.
    let before = saturate(vec2f(0.5) - at * scale);
    let after = saturate((at - vec2f(1.0)) * scale + vec2f(0.5));
    let middle = vec2f(1.0) - before - after;
    let box_filtered = (pa.color * before.x + pb.color * middle.x + pc.color * after.x) * before.y
        + (pd.color * before.x + pe.color * middle.x + pf.color * after.x) * middle.y
        + (pg.color * before.x + ph.color * middle.x + pi.color * after.x) * after.y;

    // A stretched bar's corners would smear along it, and a corner needs two
    // neighbours that meet there and differ from this pixel; most have none.
    let differs_h = smooth_df(pe, ph) > SMOOTH_CONTRAST;
    let differs_f = smooth_df(pe, pf) > SMOOTH_CONTRAST;
    let differs_b = smooth_df(pe, pb) > SMOOTH_CONTRAST;
    let differs_d = smooth_df(pe, pd) > SMOOTH_CONTRAST;
    let round_bottom_right = differs_h && differs_f;
    let round_top_right = differs_f && differs_b;
    let round_top_left = differs_b && differs_d;
    let round_bottom_left = differs_d && differs_h;
    if max(scale.x, scale.y) > 2.0 * min(scale.x, scale.y)
        || !(round_bottom_right || round_top_right || round_top_left || round_bottom_left)
    {
        return smooth_store(box_filtered);
    }

    let pixel = 2.0 / (scale.x + scale.y);
    var bottom_right: SmoothCorner;
    var top_right: SmoothCorner;
    var top_left: SmoothCorner;
    var bottom_left: SmoothCorner;
    if round_bottom_right {
        bottom_right = smooth_corner(cell, bounds, vec2f(1.0, 0.0), vec2f(0.0, 1.0),
            pe, pi, ph, pf, pg, pc, pd, pb, at, pixel);
    }
    if round_top_right {
        top_right = smooth_corner(cell, bounds, vec2f(0.0, -1.0), vec2f(1.0, 0.0),
            pe, pc, pf, pb, pi, pa, ph, pd, vec2f(1.0 - at.y, at.x), pixel);
    }
    if round_top_left {
        top_left = smooth_corner(cell, bounds, vec2f(-1.0, 0.0), vec2f(0.0, -1.0),
            pe, pa, pb, pd, pc, pg, pf, ph, vec2f(1.0) - at, pixel);
    }
    if round_bottom_left {
        bottom_left = smooth_corner(cell, bounds, vec2f(0.0, 1.0), vec2f(-1.0, 0.0),
            pe, pg, pd, ph, pa, pi, pb, pf, vec2f(at.y, 1.0 - at.x), pixel);
    }

    // Opposite corners combine; of the two diagonals, the one that moves this
    // pixel most is the edge it lies on.
    let falling = mix(mix(pe.color, bottom_right.px, bottom_right.blend), top_left.px, top_left.blend);
    let rising = mix(mix(pe.color, top_right.px, top_right.blend), bottom_left.px, bottom_left.blend);
    let rounded = select(
        rising,
        falling,
        dot(abs(falling - pe.color), vec4f(1.0)) > dot(abs(rising - pe.color), vec4f(1.0)),
    );
    return smooth_store(box_filtered + SMOOTH_STRENGTH * (rounded - pe.color));
}

@fragment
fn fs_shell_smooth(input: VertexOutput) -> @location(0) vec4f {
    let dims = vec2f(textureDimensions(t_sprite));
    let position = input.uv * dims;
    let footprint = abs(vec2f(dpdx(position.x), dpdy(position.y)));
    var color = textureLoad(t_sprite, vec2i(position), 0);
    if any(footprint < vec2f(SMOOTH_NATIVE_FOOTPRINT)) {
        color = smooth_chrome(
            position,
            input.source_rect * dims.xyxy,
            vec2f(1.0) / clamp(footprint, vec2f(0.001), vec2f(1.0)),
        );
    }
    let index: u32 = textureLoad(source_indices, source_texel(input.uv), 0).r;
    let encoded = vec4f(srgb_encode(color.rgb), color.a);
    return shade_color(input, encoded, index, tactical_a_at(input.position.xy));
}

// VERA's HD art (`render::hd_interface`): a draw from a page of interface art
// reads the page's HD twin, bound in its place, with the page itself at
// `source_house` to tell the twin's scale. The quad's source rectangle rounds
// to whole texels as the twin's pictures lie, so a picture drawn at the twin's
// scale is one texel a pixel; at any other, a pixel is the average of the
// texels under it, weighed by their coverage.
@fragment
fn fs_shell_hd(input: VertexOutput) -> @location(0) vec4f {
    let page = vec2f(textureDimensions(source_house));
    let dims = vec2f(textureDimensions(t_sprite));
    let scale = dims.x / page.x;
    let one = input.source_rect.xy;
    let other = one + input.source_rect.zw;
    let low = clamp(round(min(one, other) * page * scale), vec2f(0.0), dims - 1.0);
    let high = clamp(round(max(one, other) * page * scale), low + 1.0, dims);
    let part = saturate((input.uv - min(one, other)) / max(abs(input.source_rect.zw), vec2f(1e-9)));
    let texel = low + part * (high - low);
    // At most four texels each way: a page's twin is at most 4x.
    let reach = 0.5 * clamp(abs(vec2f(dpdx(texel.x), dpdy(texel.y))), vec2f(1.0), vec2f(3.0));
    let from_texel = texel - reach;
    let to_texel = texel + reach;
    let first = floor(from_texel + 0.001);
    var sum = vec4f(0.0);
    var area = 0.0;
    for (var y = 0; y < 4; y++) {
        let row = first.y + f32(y);
        let down = min(to_texel.y, row + 1.0) - max(from_texel.y, row);
        for (var x = 0; x < 4; x++) {
            let column = first.x + f32(x);
            let across = min(to_texel.x, column + 1.0) - max(from_texel.x, column);
            if across > 0.001 && down > 0.001 {
                let at = clamp(vec2f(column, row), low, high - 1.0);
                let sample = textureLoad(t_sprite, vec2i(at), 0);
                sum += vec4f(srgb_encode(sample.rgb) * sample.a, sample.a) * (across * down);
                area += across * down;
            }
        }
    }
    let encoded = vec4f(sum.rgb / max(sum.a, 1e-6), sum.a / max(area, 1e-6));
    return shade_color(input, encoded, 0u, tactical_a_at(input.position.xy));
}

// VERA (`render::ui_pictures`): a client module layer that shows a picture
// file is drawn through the composition's encoded view
// (`BatchRenderer::draw_ui_encoded`), so a partly covered pixel blends with
// what is under it on the stored bytes, as an image editor's normal layer
// does, not on linear light. An opaque pixel stores what `fs_main` stores
// for the layer: the encoded colour times the tint (`palette_light` at the
// UI's neutral A).
@fragment
fn fs_ui_encoded(input: VertexOutput) -> @location(0) vec4f {
    let index: u32 = textureLoad(source_indices, source_texel(input.uv), 0).r;
    let color = sampled_source_color_rect(input.uv, input.source_rect, index, input.source_palette);
    if (color.a < 0.01) {
        discard;
    }
    return apply_fx(
        vec4f(clamp(color.rgb * input.tint, vec3f(0.0), vec3f(1.0)), color.a * input.alpha),
        input.fx_flags,
        input.fx_params,
    );
}

// A picture file's texels for one target pixel, through the encoded view as
// `fs_ui_encoded`. At a whole scale the pixel lies in one texel and takes it
// as it is; between (150%) it takes the texels under it weighted by how much
// of it each covers, so every picture pixel keeps its width where nearest
// sampling would make some wider than others. Colours are averaged by their
// coverage (premultiplied) on the encoded values, as an editor resamples,
// within the quad's own texels; nothing is discarded, a clear texel adds
// nothing to the blend.
@fragment
fn fs_ui_picture(input: VertexOutput) -> @location(0) vec4f {
    let dims = vec2f(textureDimensions(t_sprite));
    let texel = input.uv * dims;
    let across = dpdx(texel);
    let down = dpdy(texel);
    let reach = 0.5 * vec2f(abs(across.x) + abs(down.x), abs(across.y) + abs(down.y));
    let low = texel - reach;
    let high = texel + reach;
    let first = vec2i(floor(low));
    let rect = input.source_rect * dims.xyxy;
    let rect_low = vec2i(floor(rect.xy + vec2f(0.5)));
    let rect_high = max(vec2i(floor(rect.xy + rect.zw + vec2f(0.5))) - vec2i(1), rect_low);
    var sum = vec4f(0.0);
    var weight = 0.0;
    for (var dy = 0; dy < 3; dy++) {
        let y = first.y + dy;
        let wy = min(high.y, f32(y + 1)) - max(low.y, f32(y));
        for (var dx = 0; dx < 3; dx++) {
            let x = first.x + dx;
            let wx = min(high.x, f32(x + 1)) - max(low.x, f32(x));
            if (wx > 0.0 && wy > 0.0) {
                let sample = textureLoad(t_sprite, clamp(vec2i(x, y), rect_low, rect_high), 0);
                let w = wx * wy;
                sum += vec4f(srgb_encode(sample.rgb) * sample.a, sample.a) * w;
                weight += w;
            }
        }
    }
    let alpha = sum.a / max(weight, 1e-6);
    let rgb = select(vec3f(0.0), sum.rgb / max(sum.a, 1e-6), sum.a > 0.0);
    return apply_fx(
        vec4f(clamp(rgb * input.tint, vec3f(0.0), vec3f(1.0)), alpha * input.alpha),
        input.fx_flags,
        input.fx_params,
    );
}
