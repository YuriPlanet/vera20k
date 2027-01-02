// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Per-pixel Z-depth shader for TMP terrain tiles.
//
// Each tile's ground row is canvas_top - (z_adjust + byte), where z_adjust
// carries draw_offset.y - tileH - 15*level. One native Z unit is one world
// row; low16 storage shares the sprite paths' attachment axis.

struct Camera {
    screen_size: vec2f,
    camera_pos: vec2f,
    zoom: f32,
    world_origin_y: f32,
    world_height: f32,
    pad1: f32,
    native_z_origin_y: f32,
    native_z_pan: f32,
    subpixel_offset: vec2f,
};
@group(0) @binding(0) var<uniform> camera: Camera;

// The tile atlas (encoded colour), its sampler, its R8 depth plane, its sRGB
// mipmap view for linear-light zoom-out filtering, and mip parameters
// (`zdepth_mip.x = max_lod`, 0 when no zoom-out mips are bound).
// VERA-only, experimental (docs/en/zoom-one-pass.md): while the battlefield
// draws zoomed in with HD art on, the atlas's HD binding
// (`TileAtlas::bind_hd_twin`) binds its 2x or 4x twin at 0 (premultiplied,
// mipmapped) with a linear sampler; the depth plane stays the 1x one, so a
// colour page larger than the depth plane is the twin.
@group(1) @binding(0) var t_sprite: texture_2d<f32>;
@group(1) @binding(1) var s_sprite: sampler;
@group(1) @binding(2) var t_zdepth: texture_2d<f32>;
@group(1) @binding(3) var t_mip: texture_2d<f32>;
@group(1) @binding(4) var<uniform> zdepth_mip: vec4f;

// Sample an unlit snow or water diamond. The ground pass then lights
// both sides of the transition together.
fn ice_terrain(art_uv: vec2f, local: vec2f, fallback: vec3f) -> vec3f {
    if (art_uv.x < 0.0) { return fallback; }
    let dims = vec2f(textureDimensions(t_sprite));
    let scale = dims / vec2f(textureDimensions(t_zdepth));
    let texel = round(art_uv * dims) + floor(local * scale);
    let sample_color = textureLoad(t_sprite, vec2i(texel), 0);
    if (sample_color.a < 0.5) { return fallback; }
    return sample_color.rgb / sample_color.a;
}

// Slack below 100% zoom so wheel notches in and back out that land a rounding
// error short of 1.0 stay on the pixel-exact path (matches hd_art::ZOOM_SLACK).
const ZOOM_EXACT_MIN: f32 = 1.0 - 1e-4;

// The deepest level a 2x HD twin can have (`hd_terrain::MAX_LEVELS - 1`); a 4x
// twin adds one finer level. The sampler stops at the last level present.
const TWIN_LAST_LEVEL: f32 = 4.0;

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
    @location(7) ice_mask: u32,
    @location(8) water_uv: u32,
    @location(9) snow: vec4f,
    @location(10) coast: f32,
    @location(11) z_adjust: f32,
    @location(12) icy_uv: u32,
    @location(13) snow_uv: vec2f,
    @location(14) palette_light: vec4u,
};

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) tint: vec3f,
    @location(2) @interpolate(flat) canvas_top: f32,
    @location(3) @interpolate(flat) z_adjust: f32,
    @location(4) @interpolate(flat) uv_origin: vec2f,
    @location(5) @interpolate(flat) uv_size: vec2f,
    @location(6) @interpolate(flat) world_rect: vec4f,
    @location(7) @interpolate(flat) ice_mask: u32,
    @location(8) @interpolate(flat) ice_origin: vec2f,
    @location(9) @interpolate(flat) snow: vec4f,
    @location(10) @interpolate(flat) ice_uvs: vec4f,
    @location(11) @interpolate(flat) palette_light: vec4u,
    @location(12) @interpolate(flat) coast: u32,
    @location(13) @interpolate(flat) icy_uv: vec2f,
};

@vertex
fn vs_main(
    @builtin(vertex_index) idx: u32,
    instance: Instance,
) -> VertexOutput {
    var quad_pos = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    var quad_uv = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );

    let local: vec2f = quad_pos[idx];
    // Snap the corners to whole world pixels, then scale by the zoom: each
    // world pixel is one zoom-sized block (docs/en/zoom-one-pass.md), the same
    // rounding as the other tactical blitters; at zoom 1 the plain rounding.
    let origin_rel: vec2f = floor(instance.position - camera.camera_pos + vec2f(0.5, 0.5));
    let corner_rel: vec2f = floor(instance.position + instance.size - camera.camera_pos
        + vec2f(0.5, 0.5));
    let pixel_pos: vec2f = world_block_corner(instance.position + sprite_affine(local * instance.size, instance.affine)
        - camera.camera_pos);

    let clip_x: f32 = (pixel_pos.x / camera.screen_size.x) * 2.0 - 1.0;
    let clip_y: f32 = 1.0 - (pixel_pos.y / camera.screen_size.y) * 2.0;

    var output: VertexOutput;
    // Set position.z to 0.5 (midpoint) — frag_depth overrides the actual depth.
    output.position = vec4f(clip_x, clip_y, 0.5, 1.0);
    output.uv = instance.uv_origin + quad_uv[idx] * instance.uv_size;
    output.tint = instance.tint_alpha.rgb;
    output.canvas_top = instance.position.y;
    output.z_adjust = instance.z_adjust;
    output.uv_origin = instance.uv_origin;
    output.uv_size = instance.uv_size;
    output.world_rect = vec4f(origin_rel, corner_rel - origin_rel);
    output.ice_mask = instance.ice_mask;
    output.ice_origin = instance.position;
    output.snow = instance.snow;
    output.coast = u32(instance.coast);
    let water_uv = select(vec2f(-1.0), unpack2x16unorm(instance.water_uv - 1u),
        instance.water_uv != 0u);
    output.ice_uvs = vec4f(instance.snow_uv, water_uv);
    output.icy_uv = select(instance.snow_uv, unpack2x16unorm(instance.icy_uv - 1u),
        instance.icy_uv != 0u);
    output.palette_light = instance.palette_light;
    return output;
}


// RA2_DEBUG_DEPTH_VIEW (camera.pad1 > 0.5): depth as grey, wrapping every
// 128 world rows, so depth ordering can be read off a screenshot.
fn debug_depth_color(depth: f32) -> vec4f {
    let rows: f32 = world_row_from_native_depth(depth,
        native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan));
    let g: f32 = fract(rows / 128.0);
    return vec4f(g, g, g, 1.0);
}

// Clamp `uv` to the texel-centre bounds of this tile's aligned slot at mip
// level `level` so hardware bilinear filtering never samples across a slot
// boundary into a neighbouring tile in the atlas.
fn clamp_tile_uv(
    uv: vec2f,
    tile_origin_px: vec2f,
    tile_size_px: vec2f,
    atlas_size: vec2f,
    level: f32,
) -> vec2f {
    let scale = exp2(level);
    let min_texel = round(tile_origin_px / scale);
    let span_texels = floor(max(tile_size_px - vec2f(1.0), vec2f(0.0)) / scale);
    let max_texel = min_texel + span_texels;
    let uv_min = (min_texel + vec2f(0.5)) * scale / atlas_size;
    let uv_max = (max_texel + vec2f(0.5)) * scale / atlas_size;
    return clamp(uv, uv_min, uv_max);
}

struct FragOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};


// Palette and stored-depth mechanisms are supplied by tactical_shader::source.

@fragment
fn fs_main(input: VertexOutput) -> FragOutput {
    // Derivatives first, in uniform control flow.
    let uv_dx = dpdx(input.uv);
    let uv_dy = dpdy(input.uv);
    let depth_size = textureDimensions(t_zdepth);
    let page_size = textureDimensions(t_sprite);
    let depth_dims = vec2f(depth_size);
    let tile_origin_px = round(input.uv_origin * depth_dims);
    let tile_size_px = max(round(input.uv_size * depth_dims), vec2f(1.0));
    let tile_min_px = clamp(tile_origin_px, vec2f(0.0), depth_dims - vec2f(1.0));
    let tile_max_px = clamp(tile_origin_px + tile_size_px - vec2f(1.0), tile_min_px, depth_dims - vec2f(1.0));
    // Derive 1:1 terrain texels from the fragment's shared world coordinate
    // (`block_world`) so neighbouring diamond tiles always agree on the exact
    // same integer world pixel instead of disagreeing across subpixel vertex
    // snapping boundaries at fractional zooms.
    let shared_world: vec2f = block_world(input.position.xy);
    let local_world: vec2f = shared_world - input.world_rect.xy;
    let world_span: vec2f = max(input.world_rect.zw, vec2f(1.0));
    let is_one_to_one: bool = all(abs(world_span - tile_size_px) < vec2f(0.5));
    let local_px: vec2f = select(
        input.uv * depth_dims - tile_origin_px,
        floor(shared_world) - input.world_rect.xy,
        is_one_to_one,
    );
    let depth_texel = vec2i(clamp(tile_origin_px + local_px, tile_min_px, tile_max_px));

    var color: vec4f;
    if (page_size.x > depth_size.x) {
        // The HD twin. Its cutout is the 1x page's: the level-0 texel under
        // the tile pixel, whose coverage is that pixel's. A filtered coverage
        // falls below half for every tile that meets at a corner, and leaves
        // a hole there.
        let twin_scale = vec2f(page_size / depth_size);
        let base = textureLoad(t_sprite, depth_texel * vec2i(twin_scale), 0);
        if (base.a < 0.5) {
            discard;
        }
        // The colour, at the level whose texels match the target's pixels
        // (log2 of the twin texels a target pixel spans), kept off the
        // neighbouring slots. An unscaled tile spans two texels but for a
        // rounding error, which must not count as the next level: that one
        // keeps further off the tile's own corners.
        let dims = vec2f(page_size);
        let span = max(length(uv_dx * dims), length(uv_dy * dims));
        let last_level = select(TWIN_LAST_LEVEL, TWIN_LAST_LEVEL + 1.0, twin_scale.x > 2.5);
        let level = clamp(log2(max(span, 1e-6)), 0.0, last_level);
        let lod = select(level, floor(level), level > 1.0 && fract(level) < 1e-3);
        let uv = clamp_tile_uv(
            input.uv,
            tile_origin_px * twin_scale,
            tile_size_px * twin_scale,
            dims,
            ceil(lod),
        );
        let filtered = textureSampleLevel(t_sprite, s_sprite, uv, lod);
        let twin = select(base, filtered, filtered.a >= 0.01);
        color = vec4f(min(twin.rgb / twin.a, vec3f(1.0)), 1.0);
    } else {
        // Level-0 texel owns both the pixel-exact 100%/zoomed-in colour and
        // the crisp tile cutout at every zoom level.
        let base = textureLoad(t_sprite, depth_texel, 0);
        if (base.a < 0.01) {
            discard;
        }
        let max_lod = zdepth_mip.x;
        if (camera.zoom < ZOOM_EXACT_MIN && max_lod > 0.0) {
            let span = select(
                max(length(uv_dx * depth_dims), length(uv_dy * depth_dims)),
                1.0 / max(camera.zoom, 1e-6),
                is_one_to_one,
            );
            let sample_uv = select(
                input.uv,
                (tile_origin_px + local_world) / depth_dims,
                is_one_to_one,
            );
            let lod = clamp(log2(max(span, 1e-6)), 0.0, max_lod);
            let l0 = floor(lod);
            let l1 = min(l0 + 1.0, max_lod);
            let blend = lod - l0;
            let uv0 = clamp_tile_uv(sample_uv, tile_origin_px, tile_size_px, depth_dims, l0);
            // `t_mip` is Rgba8UnormSrgb, so hardware bilinear filtering and
            // the trilinear blend both execute in linear light.
            var lin = textureSampleLevel(t_mip, s_sprite, uv0, l0).rgb;
            if (blend > 0.0 && l1 > l0) {
                let uv1 = clamp_tile_uv(sample_uv, tile_origin_px, tile_size_px, depth_dims, l1);
                let lin1 = textureSampleLevel(t_mip, s_sprite, uv1, l1).rgb;
                lin = mix(lin, lin1, blend);
            }
            color = vec4f(srgb_encode(lin), base.a);
        } else if (max_lod > 0.0 && is_one_to_one && is_fractional_zoom_in(camera.zoom)) {
            // Fractional zoom-in (e.g. 119%-195%): sharp-bilinear sample level-0
            // dilated sRGB `t_mip` in linear light so texel interiors stay crisp
            // while 1-screen-pixel texel seams avoid uneven pixel widths/crawl.
            let sharp_uv = sharp_bilinear_uv(
                tile_origin_px + local_world,
                vec2f(camera.zoom),
                tile_min_px,
                tile_max_px,
                depth_dims,
            );
            let lin = textureSampleLevel(t_mip, s_sprite, sharp_uv, 0.0).rgb;
            color = vec4f(srgb_encode(lin), base.a);
        } else {
            color = base;
        }
    }
    if (color.a < 0.01) {
        discard;
    }
    // GROUND_OVER
    if (input.ice_mask != 0u) {
        let pixel = floor(local_world) + vec2f(0.5);
        color = vec4f(frozen_lake(color.rgb, input.ice_mask, input.coast, input.snow,
            input.ice_origin, pixel, input.ice_uvs, input.icy_uv), color.a);
    }

    // R8 depth atlas: byte 0..255 stored as 0..1, at the same level-0 texel.
    let z_byte: f32 = round(textureLoad(t_zdepth, depth_texel, 0).r * 255.0);
    let ground_row: f32 = input.canvas_top - (input.z_adjust + z_byte);
    let frag_depth: f32 = stored_native_depth(32768
        + native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan)
        - i32(round(ground_row)));

    var output: FragOutput;
    output.color = vec4f(
        resolve_world_palette(
            color.rgb,
            vec3f(0.0),
            -1.0,
            input.tint,
            opaque_palette(input.palette_light, color.a, 0u),
            1u,
            input.position.xy,
            ground_row - 0.5,
        ),
        color.a,
    );
    output.depth = frag_depth;
    if (camera.pad1 > 0.5) {
        output.color = debug_depth_color(frag_depth);
    }
    return output;
}
