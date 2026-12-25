// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Voxel sprite fragment shader.
//
// Atlas tiles store post-VPL, pre-house-remap palette indices (R8Uint).
// At fragment time:
//   byte = textureLoad(atlas, uv);
//   if (byte == 0) discard;
//   if (16 <= byte < 32) → rgb = house_ramp[house_idx][byte - 16]
//   else                 → rgb = palette[byte]
//   color = apply_fx(color, fx_flags, fx_params);
//   return palette_light(rgb, tint), alpha;  (tint applied in sRGB byte space)
//
// Bind groups:
//   group 0: camera uniform
//   group 1: atlas (R8Uint), and VERA's HD page beside it (R8Uint, 1x1 when
//   the page has none)
//   group 2: palette (Rgba8UnormSrgb) + house_ramp (Rgba8UnormSrgb) + sampler
//   (sRGB format → sampler returns linear RGB; the tint is applied after
//   re-encoding to sRGB, the space gamemd's LightConvert scales in)

struct Camera {
    screen_size: vec2f,
    camera_pos: vec2f,
    zoom: f32,
    // Depth axis: depth = 1 - (row - world_origin_y) / world_height.
    world_origin_y: f32,
    world_height: f32,
    pad1: f32,
    native_z_origin_y: f32,
    native_z_pan: f32,
    subpixel_offset: vec2f,
};

@group(0) @binding(0) var<uniform> camera: Camera;

@group(1) @binding(0) var atlas: texture_2d<u32>;
// VERA-only, experimental (docs/en/zoom-one-pass.md): the page's pictures at
// twice the resolution (`vxl_raster::VxlHd`, `UnitAtlas::upload`), 0 where a
// picture has none; a 1x1 placeholder on a page without any.
@group(1) @binding(1) var atlas_hd: texture_2d<u32>;

@group(2) @binding(0) var palette: texture_2d<f32>;
@group(2) @binding(1) var house_ramp: texture_2d<f32>;
@group(2) @binding(2) var palette_sampler: sampler;

struct Instance {
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    @location(2) uv_origin: vec2f,
    @location(3) uv_size: vec2f,
    // No `depth` (location 4): fs_main writes frag_depth itself, and WebGL2
    // has room for 15 inputs beside `vertex_index`.
    // tint in rgb, alpha in a (one attribute, `SpriteInstance::tint` + `alpha`).
    @location(5) tint_alpha: vec4f,
    // `SpriteInstance::affine`: the quad's 2x2 shape about its top left.
    @location(6) affine: vec4f,
    @location(7) remap_row: u32,
    @location(8) fx_flags: u32,
    @location(9) fx_params: vec4f,
    @location(10) sinking_row: f32,
    @location(11) z_adjust: f32,
    @location(12) z_gradient: u32,
    // (top, height) of the composite blit rect this layer belongs to; zero
    // height means the layer's own quad. A turreted unit's hull, turret and
    // barrel are one native cache blit (`0x0073B140`), so they share one seed.
    @location(13) z_rect: vec2f,
    @location(14) palette_light: vec4u,
    @location(15) source_palette: u32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4f,
    @location(0) atlas_uv: vec2f,
    @location(1) tint: vec3f,
    @location(2) alpha: f32,
    @location(3) @interpolate(flat) remap_row: u32,
    @location(4) @interpolate(flat) fx_flags: u32,
    @location(5) fx_params: vec4f,
    @location(6) @interpolate(flat) sinking_row: f32,
    // World-pixel position of this fragment (unpadded quad).
    @location(7) world_pos: vec2f,
    // Blit rect top row and height in world pixels.
    @location(8) @interpolate(flat) rect_top_height: vec2f,
    @location(9) @interpolate(flat) z_adjust: f32,
    @location(10) @interpolate(flat) z_gradient: u32,
    @location(11) @interpolate(flat) palette_light: vec4u,
    @location(12) @interpolate(flat) source_palette: u32,
    // The voxel sprite's UV rectangle (uv_origin, uv_size) for per-slot
    // zoom-out filtering clamping.
    @location(13) @interpolate(flat) source_rect: vec4f,
};

// One row per 16 x 16 cell page with its neighbors, as packed by
// foot_depth::gpu. The CPU handles bridges, tunnels and special rules.
@group(0) @binding(6) var depth_pages: texture_2d<u32>;

fn terrain_word(cell: vec2i, offset: i32) -> u32 {
    return textureLoad(depth_pages, cell + vec2i(offset, 0), 0).r;
}

fn terrain_level(word: u32) -> i32 {
    return bitcast<i32>(word << 24u) >> 24u;
}

fn terrain_cell(key: u32) -> vec2i {
    let x = i32((key >> 17u) & 15u);
    let y = i32((key >> 21u) & 15u);
    return vec2i((y + 1) * 19 + x + 1, i32(key >> 25u));
}

fn terrain_z(key: u32) -> f32 {
    let axis = (key >> 15u) & 3u;
    if (axis == 0u) {
        return 0.0;
    }
    let cell = terrain_cell(key);
    let center = terrain_word(cell, 0);
    let se = terrain_word(cell, 20);
    let high = terrain_level(center) + 4;
    // A cliff two cells away takes priority over an adjacent cliff.
    let cliff = select(select(0.0, 20.0, terrain_level(se) >= high),
        10.0, terrain_level(terrain_word(cell, 40)) >= high);
    if ((center & 256u) != 0u) {
        let south = terrain_word(cell, 19);
        let east = terrain_word(cell, 1);
        // The first overlay in south, east, southeast order decides.
        let first = select(select(se, east, (east & 1024u) != 0u),
            south, (south & 1024u) != 0u);
        return cliff + select(-1.0, 2.0, (first & 2048u) != 0u);
    }
    if (axis != 1u) {
        let step = select(1, 19, axis == 2u);
        let side = select(19, 1, axis == 2u);
        let selected = se | terrain_word(cell, step) | terrain_word(cell, step - side);
        if ((selected & 768u) == 512u) {
            let opposite = terrain_word(cell, -20) | terrain_word(cell, -step)
                | terrain_word(cell, side - step);
            if ((opposite & 256u) == 0u) {
                return cliff - 2.0;
            }
        }
    }
    return cliff - 1.0;
}

@vertex
fn vs_main(
    @builtin(vertex_index) idx: u32,
    instance: Instance,
) -> VertexOutput {
    return voxel_vertex(idx, instance);
}

// Each row holds the hull, one or two gun parts and the shadow. A zero
// width leaves the second gun slot empty for types without a barrel.
// The last texel gives the unpadded depth rectangles at the two anchors.
@group(0) @binding(7) var unit_shapes: texture_2d<f32>;

// Only these lanes of a SpriteInstance are inputs to a grouped draw.
// Bounds stay on the CPU for scheduling. The source rectangles, flags
// and alpha are supplied here.
struct GroupInstance {
    @location(2) center: vec2f,
    @location(3) shadow: vec2f,
    @location(5) tint: vec3f,
    @location(7) remap_row: u32,
    @location(9) fx_params: vec4f,
    @location(11) z_adjust: f32,
    @location(12) z_gradient: u32,
    @location(14) palette_light: vec4u,
    @location(15) slot: u32,
};

@vertex
fn vs_group(@builtin(vertex_index) idx: u32, group: GroupInstance) -> VertexOutput {
    return group_vertex(idx, group);
}

fn group_vertex(idx: u32, group: GroupInstance) -> VertexOutput {
    let row = i32(group.slot);
    let layer = i32(idx / 6u);
    let geom = textureLoad(unit_shapes, vec2i(2 * layer + 1, row), 0);
    let rects = textureLoad(unit_shapes, vec2i(8, row), 0);
    var sprite: Instance;
    sprite.tint_alpha = vec4f(group.tint, 1.0);
    sprite.remap_row = group.remap_row;
    sprite.fx_params = group.fx_params;
    sprite.z_adjust = group.z_adjust;
    sprite.z_gradient = group.z_gradient;
    sprite.palette_light = group.palette_light;
    if (layer == 3) {
        let shadow = group.shadow;
        sprite.position = shadow + geom.xy;
        sprite.fx_flags = 64u;
        sprite.z_rect = vec2f(floor(shadow.y + 0.5) + rects.z, rects.w);
        sprite.z_gradient &= ~4096u;
    } else {
        sprite.position = group.center + geom.xy;
        sprite.z_rect = vec2f(trunc(group.center.y) + rects.x, rects.y);
    }
    // Leave boundary pixels to the normal projection and scissor.
    let corner = sprite.position - camera.camera_pos;
    let margin = vec2f(2.0) + (vec2f(2.0) + abs(camera.subpixel_offset)) / camera.zoom;
    if (geom.z == 0.0 || any(corner + geom.zw < -margin) ||
        any(corner > camera.screen_size / camera.zoom + margin)) {
        var clipped: VertexOutput;
        clipped.clip_position = vec4f(2., 2., 0., 1.);
        return clipped;
    }
    let uv = textureLoad(unit_shapes, vec2i(2 * layer, row), 0);
    sprite.uv_origin = uv.xy;
    sprite.uv_size = uv.zw;
    sprite.size = geom.zw;
    sprite.source_palette = 0u;
    return voxel_vertex(idx % 6u, sprite);
}

fn voxel_vertex(idx: u32, instance: Instance) -> VertexOutput {
    // Quad vertices: 6 vertices forming 2 triangles (matches batch_shader.wgsl).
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
    let pixel_pos: vec2f = world_block_corner(instance.position + sprite_affine(local * instance.size, instance.affine)
        - camera.camera_pos);

    // Convert pixel to clip space (matches batch_shader convention).
    let clip_x: f32 = (pixel_pos.x / camera.screen_size.x) * 2.0 - 1.0;
    let clip_y: f32 = -((pixel_pos.y / camera.screen_size.y) * 2.0 - 1.0);

    var out: VertexOutput;
    // frag_depth overrides this.
    out.clip_position = vec4f(clip_x, clip_y, 0.5, 1.0);
    out.atlas_uv = instance.uv_origin + quad_uv[idx] * instance.uv_size;
    out.tint = instance.tint_alpha.rgb;
    out.alpha = instance.tint_alpha.a;
    out.remap_row = instance.remap_row;
    out.fx_flags = instance.fx_flags;
    out.fx_params = instance.fx_params;
    out.sinking_row = instance.sinking_row;
    out.world_pos = instance.position + sprite_affine(local * instance.size, instance.affine);
    out.rect_top_height = select(
        vec2f(instance.position.y, instance.size.y),
        instance.z_rect,
        instance.z_rect.y > 0.0,
    );
    // Higher bits address a terrain page. Bit 13 on a voxel carries
    // the optional signed per-cell light stored above its terrain flags.
    out.z_adjust = instance.z_adjust + terrain_z(instance.z_gradient);
    out.z_gradient = instance.z_gradient & 0x5fffu;
    out.palette_light = instance.palette_light;
    if ((instance.z_gradient & 0x2000u) != 0u && (instance.z_gradient >> 15u) != 0u) {
        let light = terrain_word(terrain_cell(instance.z_gradient), 0) >> 12u;
        out.palette_light.w += light - 524288u;
    }
    out.source_palette = instance.source_palette;
    out.source_rect = vec4f(instance.uv_origin, instance.uv_size);
    return out;
}

// Native Z of row `row` (0 = top) of a blit; mirrors `native_z::sprite_row_z`
// and the copy in zsprite_shader.wgsl. The VXL cache blit walks the same
// gradient table (`VXL_CacheBlit @ 0x00707480` -> extended blitter).


fn native_candidate(in: VertexOutput) -> i32 {
    // fx_params.w is this voxel body's tactical clip height in world pixels,
    // supplied from the actual scissor. Zero retains the whole viewport for
    // offscreen callers. Do not bake the sidebar/footer size into this
    // shader or infer it from atlas storage padding.
    // A sinking unit intersects its clip rectangle with the retained waterline
    // before the destination blit seeds the bottom-seeded vertical gradient.
    let view_top: f32 = camera.camera_pos.y + camera.native_z_origin_y;
    var clip_rows: vec2i = view_rows(view_top, in.fx_params.w, camera.screen_size.y / camera.zoom);
    if ((in.fx_flags & 128u) != 0u) {
        clip_rows.y = min(clip_rows.y, i32(round(in.sinking_row)));
    }
    let candidate: vec2i = unit_composite_candidate(in.rect_top_height, in.world_pos.y,
        in.z_gradient, in.z_adjust,
        clip_rows,
        native_z_origin_row(view_top, camera.native_z_pan));
    if (candidate.y == 0) {
        discard;
    }
    return candidate.x;
}

// PackedSpriteGpu keeps this shared prefix up to apply_fx; source-palette
// selection must stay in the prefix alongside the shared projection/Z owner.
// The global Convert (Init_Game52BFCE; VoxelAnim749E5A) reads UNITSNO
// directly, including indices16..31. The ordinary and packed blitters share
// this selection so representation cannot introduce a house substitution.
// Both tables are Rgba8Unorm: the result is the encoded colour.
fn voxel_source_rgb(index: u32, remap_row: u32, source_palette: u32) -> vec3f {
    if source_palette == 0u && index >= 16u && index < 32u {
        return textureLoad(house_ramp, vec2i(i32(index - 16u), i32(remap_row)), 0).rgb;
    }
    return textureLoad(palette, vec2i(i32(index), i32(source_palette)), 0).rgb;
}

// The palette index at `uv`. VERA-only, experimental (docs/en/zoom-one-pass.md):
// while the camera zooms in (only the one-pass battlefield draws with a zoom
// above 1) a page with an HD page reads the HD index there instead, so a
// model with more voxels than its 1x picture has pixels shows them. The 1x
// picture keeps the silhouette: a 1x hole stays a hole, and an HD hole shows
// the 1x index. Palette, house ramp, light and Z are the 1x pixel's. Before
// `apply_fx`: the packed voxel raster shares this prefix (`terrain_packed_voxel.wgsl`).
fn voxel_byte_at(uv: vec2f) -> u32 {
    let atlas_size: vec2f = vec2f(textureDimensions(atlas));
    let byte = textureLoad(atlas, vec2i(uv * atlas_size), 0).r;
    let hd_size = textureDimensions(atlas_hd);
    if byte == 0u || camera.zoom <= 1.0 || hd_size.x <= 1u {
        return byte;
    }
    let hd_coord = vec2i(clamp(uv * vec2f(hd_size), vec2f(0.0), vec2f(hd_size) - 1.0));
    let hd = textureLoad(atlas_hd, hd_coord, 0).r;
    return select(byte, hd, hd != 0u);
}

// True when `atlas_hd` actually supplies an HD voxel index at `uv` (checking
// per pixel rather than per page so pre-existing 1x poses sharing a page with
// newer HD poses still receive sharp bilinear at fractional zoom-in).
fn voxel_has_hd(uv: vec2f) -> bool {
    let hd_size = textureDimensions(atlas_hd);
    if hd_size.x <= 1u {
        return false;
    }
    let hd_coord = vec2i(clamp(uv * vec2f(hd_size), vec2f(0.0), vec2f(hd_size) - 1.0));
    return textureLoad(atlas_hd, hd_coord, 0).r != 0u;
}

// Slack below 100% zoom so wheel notches in and back out that land a rounding
// error short of 1.0 stay on the pixel-exact path (matches sprite_source.wgsl).
const VOXEL_ZOOM_EXACT_MIN: f32 = 1.0 - 1e-4;

// Screen-space footprint in voxel atlas texels, computed in uniform control
// flow before any fragment discards. Snaps 1:1 world quads back to
// `1 / camera.zoom` when subpixel vertex snapping nudges non-dyadic
// derivatives slightly past 2.0 or 4.0.
fn voxel_uv_span(uv: vec2f) -> vec2f {
    let uv_dx = dpdx(uv);
    let uv_dy = dpdy(uv);
    let dims = vec2f(textureDimensions(atlas));
    let inv_zoom = 1.0 / max(camera.zoom, 1e-6);
    let raw_span = vec2f(
        length(vec2f(uv_dx.x, uv_dy.x)),
        length(vec2f(uv_dx.y, uv_dy.y)),
    ) * dims;
    let tol = vec2f(max(0.05 * inv_zoom, 0.05));
    return select(
        raw_span,
        vec2f(inv_zoom, inv_zoom),
        abs(raw_span - vec2f(inv_zoom)) <= tol,
    );
}

// Downsample a palette-indexed voxel unit pose across its pixel footprint
// below 100% zoom, resolving each covered opaque index through `house_ramp` or
// `palette` in linear light so tanks, harvesters, ships and aircraft filter
// smoothly with zero extra VRAM or atlas bleed.
//
// - At >= 100% zoom (or footprints <= 1 texel), returns the single level-0
//   `voxel_source_rgb` for bit-for-bit parity (and preserves >100% HD voxels).
// - Level-0 `index` owns the crisp cutout and Z-depth silhouette at every zoom.
// - Footprints covering up to 3x3 / 5x5 integer texels (down to 50% / 25% zoom)
//   use exact 2D box-overlap weights; deeper zoom-outs use a 16-tap rotated
//   orthogonal 4x4 grid to avoid axis and checkerboard parity aliasing.
struct VoxelFiltered {
    color: vec3f,
    emissive: vec3f,
    emissive_weight: f32,
};

// Sharp-bilinear linear-light filtering for 1x voxel units at fractional
// zoom-in (`is_fractional_zoom_in`, no HD texel at `uv`, and `span < 1.0`):
// keeps texel interiors on the zero-cost 1-tap path and blends only covered
// opaque taps strictly inside `source_rect`. When `split_emissive` is enabled,
// avoids blending across emissive (`240..=254`) vs ambient-lit seams before
// RGB565 lighting.
fn voxel_sharp_bilinear_lit(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    remap_row: u32,
    source_palette: u32,
    span_xy: vec2f,
    split_emissive: bool,
) -> VoxelFiltered {
    let dims = vec2f(textureDimensions(atlas));
    let rect_min = min(source_rect.xy, source_rect.xy + source_rect.zw);
    let rect_size = abs(source_rect.zw);
    let min_px = clamp(round(rect_min * dims), vec2f(0.0), dims - vec2f(1.0));
    let size_px = max(round(rect_size * dims), vec2f(1.0));
    let max_px = clamp(min_px + size_px - vec2f(1.0), min_px, dims - vec2f(1.0));
    let p = clamp(uv * dims, min_px, max_px + vec2f(1.0));
    let shifted = p - vec2f(0.5);
    let base = floor(shifted);
    let frac = shifted - base;
    let scale = vec2f(1.0) / max(span_xy, vec2f(1e-6));
    let t = clamp((frac - vec2f(0.5)) * scale + vec2f(0.5), vec2f(0.0), vec2f(1.0));

    if (t.x <= 1e-4 || t.x >= 1.0 - 1e-4) && (t.y <= 1e-4 || t.y >= 1.0 - 1e-4) {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }

    let min_px_i = vec2i(min_px);
    let max_px_i = vec2i(max_px);
    let b = vec2i(base);
    let center_emissive = index >= 240u && index <= 254u;
    var lin_sum = vec3f(0.0);
    var weight_sum = 0.0;

    for (var dy = 0; dy < 2; dy++) {
        let wy = select(1.0 - t.y, t.y, dy == 1);
        if wy <= 1e-4 {
            continue;
        }
        let py = clamp(b.y + dy, min_px_i.y, max_px_i.y);
        for (var dx = 0; dx < 2; dx++) {
            let wx = select(1.0 - t.x, t.x, dx == 1);
            if wx <= 1e-4 {
                continue;
            }
            let px = clamp(b.x + dx, min_px_i.x, max_px_i.x);
            let s_idx = textureLoad(atlas, vec2i(px, py), 0).r;
            if s_idx == 0u {
                continue;
            }
            if split_emissive && ((s_idx >= 240u && s_idx <= 254u) != center_emissive) {
                continue;
            }
            let w = wx * wy;
            lin_sum += srgb_decode_fast(voxel_source_rgb(s_idx, remap_row, source_palette)) * w;
            weight_sum += w;
        }
    }

    if weight_sum <= 0.0 {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }
    return VoxelFiltered(srgb_encode(lin_sum / weight_sum), vec3f(0.0), -1.0);
}

fn voxel_mip_lit(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    remap_row: u32,
    source_palette: u32,
    span_xy: vec2f,
    split_emissive: bool,
) -> VoxelFiltered {
    if index == 0u {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }
    if is_fractional_zoom_in(camera.zoom)
        && !voxel_has_hd(uv)
        && max(span_xy.x, span_xy.y) < 1.0 - 1e-3
    {
        return voxel_sharp_bilinear_lit(
            uv,
            source_rect,
            index,
            remap_row,
            source_palette,
            span_xy,
            split_emissive,
        );
    }
    if camera.zoom >= VOXEL_ZOOM_EXACT_MIN
        || (span_xy.x <= 1.0 + 1e-4 && span_xy.y <= 1.0 + 1e-4)
    {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }

    let dims = vec2f(textureDimensions(atlas));
    let rect_min = min(source_rect.xy, source_rect.xy + source_rect.zw);
    let rect_size = abs(source_rect.zw);
    let min_px = clamp(round(rect_min * dims), vec2f(0.0), dims - vec2f(1.0));
    let size_px = max(round(rect_size * dims), vec2f(1.0));
    let max_px = clamp(min_px + size_px - vec2f(1.0), min_px, dims - vec2f(1.0));
    let slot_max = max_px + vec2f(1.0);

    let pos = clamp(uv * dims, min_px, slot_max);
    let half_span = max(span_xy, vec2f(1.0)) * 0.5;
    let box_min = clamp(pos - half_span, min_px, slot_max);
    let box_max = clamp(pos + half_span, min_px, slot_max);
    let box_size = box_max - box_min;
    if box_size.x <= 1e-5 || box_size.y <= 1e-5 {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }

    let min_px_i = vec2i(min_px);
    let max_px_i = vec2i(max_px);
    let base = vec2i(floor(box_min));
    let last = min(vec2i(floor(max(box_max - vec2f(1e-4), box_min))), max_px_i);
    let span_texels = last - base + vec2i(1);
    let house_boost = select(
        1.0,
        deep_zoom_house_boost(camera.zoom),
        source_palette == 0u && split_emissive && remap_row != 0u,
    );
    var lin_sum = vec3f(0.0);
    var weight_sum = 0.0;
    var fb_lin_sum = vec3f(0.0);
    var fb_weight_sum = 0.0;

    if span_texels.x <= 3 && span_texels.y <= 3 {
        for (var dy = 0; dy < 3; dy++) {
            let py = base.y + dy;
            let wy = min(box_max.y, f32(py + 1)) - max(box_min.y, f32(py));
            if wy <= 0.0 || py > max_px_i.y {
                continue;
            }
            for (var dx = 0; dx < 3; dx++) {
                let px = base.x + dx;
                let wx = min(box_max.x, f32(px + 1)) - max(box_min.x, f32(px));
                if wx <= 0.0 || px > max_px_i.x {
                    continue;
                }
                let s_idx = textureLoad(atlas, vec2i(px, py), 0).r;
                if s_idx == 0u {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let w = wx * wy * boost;
                let lin = srgb_decode_fast(voxel_source_rgb(s_idx, remap_row, source_palette)) * w;
                if split_emissive && s_idx >= 240u && s_idx <= 254u {
                    fb_lin_sum += lin;
                    fb_weight_sum += w;
                } else {
                    lin_sum += lin;
                    weight_sum += w;
                }
            }
        }
    } else if span_texels.x <= 5 && span_texels.y <= 5 {
        for (var dy = 0; dy < 5; dy++) {
            let py = base.y + dy;
            let wy = min(box_max.y, f32(py + 1)) - max(box_min.y, f32(py));
            if wy <= 0.0 || py > max_px_i.y {
                continue;
            }
            for (var dx = 0; dx < 5; dx++) {
                let px = base.x + dx;
                let wx = min(box_max.x, f32(px + 1)) - max(box_min.x, f32(px));
                if wx <= 0.0 || px > max_px_i.x {
                    continue;
                }
                let s_idx = textureLoad(atlas, vec2i(px, py), 0).r;
                if s_idx == 0u {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let w = wx * wy * boost;
                let lin = srgb_decode_fast(voxel_source_rgb(s_idx, remap_row, source_palette)) * w;
                if split_emissive && s_idx >= 240u && s_idx <= 254u {
                    fb_lin_sum += lin;
                    fb_weight_sum += w;
                } else {
                    lin_sum += lin;
                    weight_sum += w;
                }
            }
        }
    } else {
        for (var iy = 0; iy < 4; iy++) {
            for (var ix = 0; ix < 4; ix++) {
                let fx = (f32(ix) + (f32(iy) + 0.5) * 0.25) * 0.25;
                let fy = (f32(iy) + (3.5 - f32(ix)) * 0.25) * 0.25;
                let sample_px = clamp(
                    vec2i(floor(box_min + vec2f(fx, fy) * box_size)),
                    min_px_i,
                    max_px_i,
                );
                let s_idx = textureLoad(atlas, sample_px, 0).r;
                if s_idx == 0u {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let lin = srgb_decode_fast(voxel_source_rgb(s_idx, remap_row, source_palette)) * boost;
                if split_emissive && s_idx >= 240u && s_idx <= 254u {
                    fb_lin_sum += lin;
                    fb_weight_sum += boost;
                } else {
                    lin_sum += lin;
                    weight_sum += boost;
                }
            }
        }
    }

    let total_weight = weight_sum + fb_weight_sum;
    if total_weight <= 0.0 {
        return VoxelFiltered(voxel_source_rgb(index, remap_row, source_palette), vec3f(0.0), -1.0);
    }
    if !split_emissive || fb_weight_sum <= 0.0 {
        return VoxelFiltered(
            srgb_encode(lin_sum / max(weight_sum, 1e-6)),
            vec3f(0.0),
            select(0.0, -1.0, !split_emissive),
        );
    }
    let fb_enc = srgb_encode(fb_lin_sum / fb_weight_sum);
    if weight_sum <= 0.0 {
        return VoxelFiltered(fb_enc, fb_enc, 1.0);
    }
    return VoxelFiltered(
        srgb_encode(lin_sum / weight_sum),
        fb_enc,
        fb_weight_sum / total_weight,
    );
}

fn apply_fx(color: vec4f, _flags: u32, params: vec4f) -> vec4f {
    // Original location: `RA2-GAME.EXE-IDB` canon,
    // `rendering.drawStateEffects.ra2yr.json`; the same branch exists in the
    // SHP shader so representation does not affect active visual state.
    // Match the SHP path exactly: selector opacity, with no inferred EMP or
    // mirror styling. An effect on the object's light, such as the Iron
    // Curtain's tint, scales the intensity its PaletteLight carries
    // (natively GetEffectTintIntensity 0x0070E360 scales the intensity
    // argument, which selects the LightConvert row); only opacity is applied
    // here.
    return vec4f(color.rgb, color.a * params.x);
}


// Palette and stored-depth mechanisms are supplied by tactical_shader::source.


// RA2_DEBUG_DEPTH_VIEW (camera.pad1 > 0.5): depth as grey, wrapping every
// 128 world rows, so depth ordering can be read off a screenshot.
fn debug_depth_color(depth: f32) -> vec4f {
    let rows: f32 = world_row_from_native_depth(depth,
        native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan));
    let g: f32 = fract(rows / 128.0);
    return vec4f(g, g, g, 1.0);
}

struct FragOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

// Whether `in` is a ground shadow whose 1x steps are drawn smooth: VERA's HD art
// draws (`BatchRenderer::set_hd_edges`; docs/en/hd-art.md).
fn smooth_shadow(in: VertexOutput) -> bool {
    return (in.fx_flags & 64u) != 0u && camera.pad1 > 0.1 && camera.pad1 < 0.5;
}

// How far a smooth shadow's B-spline is stretched, in texels: enough to close
// the one-texel teeth a slanted voxel edge leaves in its stencil.
const SHADOW_SPREAD: f32 = 1.25;

// The cubic B-spline of that width, `d` texels from its middle.
fn shadow_weight(d: f32) -> f32 {
    let x = abs(d) / SHADOW_SPREAD;
    let near = 2.0 / 3.0 - x * x * (1.0 - 0.5 * x);
    let far = max(2.0 - x, 0.0);
    return select(far * far * far / 6.0, near, x < 1.0) / SHADOW_SPREAD;
}

// How much of its target pixel a smooth shadow covers: the 1x stencil spread
// by the B-spline and cut a little under half, so that a line one pixel wide
// holds together. A straight edge crosses there at 2/3 over the width a texel.
fn shadow_cover(in: VertexOutput) -> f32 {
    let dims = vec2f(textureDimensions(atlas));
    let low = vec2i(round(in.source_rect.xy * dims));
    let high = low + max(vec2i(round(in.source_rect.zw * dims)), vec2i(1)) - 1;
    let at = in.atlas_uv * dims - 0.5;
    let first = vec2i(floor(at - 2.0 * SHADOW_SPREAD)) + 1;
    var spread = 0.0;
    for (var y = first.y; y < first.y + 5; y++) {
        let wy = shadow_weight(at.y - f32(y));
        for (var x = first.x; x < first.x + 5; x++) {
            let texel = vec2i(x, y);
            if all(texel >= low) && all(texel <= high) && textureLoad(atlas, texel, 0).r != 0u {
                spread += wy * shadow_weight(at.x - f32(x));
            }
        }
    }
    return clamp((spread - 0.42) * 1.5 * SHADOW_SPREAD * camera.zoom + 0.5, 0.0, 1.0);
}

// The palette index `in` draws, 0 for none; any for a shadow, which draws none.
fn voxel_byte(in: VertexOutput) -> u32 {
    if smooth_shadow(in) {
        return select(0u, 1u, shadow_cover(in) >= 0.03);
    }
    return voxel_byte_at(in.atlas_uv);
}

// The Z-read pipeline. A candidate above 65535 never draws and a negative
// one always does (signed compare; zsprite_shader.wgsl `fs_main`), here
// tested as 0. merge_passes replays an opaque body that can reach either
// through the signed manual compare (`voxel_needs_manual_depth`).
@fragment
fn fs_main(in: VertexOutput) -> FragOutput {
    let span_xy = voxel_uv_span(in.atlas_uv);
    // Sinking naval units intersect their clip rectangle with the retained
    // waterline before blitting. Discard pixels at or below the waterline here
    // and clamp the bottom clip row inside native_candidate so bottom-seeded
    // depth stays anchored at the waterline.
    if ((in.fx_flags & 128u) != 0u && in.world_pos.y >= in.sinking_row) {
        discard;
    }
    let byte = voxel_byte(in);
    // Color 0 = transparent (matches gamemd visibility-map invariant).
    if (byte == 0u) {
        discard;
    }
    let z = native_candidate(in);
    if (z > 65535) {
        discard;
    }
    return voxel_pixel(in, byte, max(z, 0), span_xy);
}

// The colour/A-only pipeline (compare Always): no Z decision to make.
@fragment
fn fs_unread(in: VertexOutput) -> FragOutput {
    let span_xy = voxel_uv_span(in.atlas_uv);
    if ((in.fx_flags & 128u) != 0u && in.world_pos.y >= in.sinking_row) {
        discard;
    }
    let byte = voxel_byte(in);
    if (byte == 0u) {
        discard;
    }
    return voxel_pixel(in, byte, native_candidate(in), span_xy);
}

fn voxel_pixel(in: VertexOutput, byte: u32, z: i32, span_xy: vec2f) -> FragOutput {
    var out: FragOutput;
    out.depth = stored_native_depth(z);

    // Ground shadow stencil (FX_SHADOW = 1 << 6): every non-zero atlas byte
    // darkens the destination. The native darken blitter halves the encoded
    // 16-bit word; this pass alpha-blends black in linear space against an
    // sRGB target, so the alpha that halves an encoded value is
    // 1 - 0.5^2.2 = 0.782 rather than 0.5 (the bridge shadow's 128/255 is a
    // recorded lighter drift; this path takes the closer value).
    if ((in.fx_flags & 64u) != 0u) {
        var cover = 1.0;
        if smooth_shadow(in) { cover = shadow_cover(in); }
        out.color = vec4f(0.0, 0.0, 0.0, 0.782 * in.alpha * cover);
        return out;
    }

    // The waterline changes geometry admission only. It must not opt an
    // otherwise opaque body out of the native packed-palette conversion.
    let color_flags = in.fx_flags & ~128u;
    let light = opaque_palette(in.palette_light, in.alpha, color_flags);
    let split_emissive =
        (light.y >> 31u) != 0u && (is_smooth_light(light) || !palette_has_colour_word(light));
    let src = voxel_mip_lit(
        in.atlas_uv,
        in.source_rect,
        byte,
        in.remap_row,
        in.source_palette,
        span_xy,
        split_emissive,
    );
    var color: vec4f = vec4f(
        resolve_world_palette(
            src.color,
            src.emissive,
            src.emissive_weight,
            in.tint,
            light,
            byte,
            in.clip_position.xy,
            0.0,
        ),
        in.alpha,
    );
    color = apply_fx(color, in.fx_flags, in.fx_params);
    out.color = color;
    if (camera.pad1 > 0.5) {
        out.color = debug_depth_color(out.depth);
    }
    return out;
}

// Crowded groups can shade just the last covering body at each pixel. The
// ordinal follows the layer instance buffer. Zero means untouched. The
// ordinary voxel shader always uses palette zero for these units, so its
// palette selector can carry the ordinal between these two stages.
@vertex
fn vs_ordered_group(
    @builtin(vertex_index) idx: u32,
    @builtin(instance_index) unit: u32,
    group: GroupInstance,
) -> VertexOutput {
    var out = group_vertex(idx, group);
    out.source_palette = unit * 4u + idx / 6u + 1u;
    return out;
}

struct Coverage {
    @location(0) ordinal: u32,
    @builtin(frag_depth) depth: f32,
};

// Only the hull and gun quads participate. A shadow never hides a body.
@fragment
fn fs_coverage(in: VertexOutput) -> Coverage {
    if (voxel_byte(in) == 0u) { discard; }
    let z = native_candidate(in);
    if (z > 65535) { discard; }
    return Coverage(in.source_palette, stored_native_depth(max(z, 0)));
}

@group(3) @binding(0) var coverage: texture_2d<u32>;

@fragment
fn fs_visible_group(in: VertexOutput) -> FragOutput {
    let span_xy = voxel_uv_span(in.atlas_uv);
    let last = textureLoad(coverage, vec2i(in.clip_position.xy), 0).r;
    let shadow = (in.fx_flags & 64u) != 0u;
    // All stencils after the winning body still darken the destination
    // in order, including shadows on empty terrain.
    if (select(last != in.source_palette, last > in.source_palette, shadow)) {
        discard;
    }
    let byte = voxel_byte(in);
    if (byte == 0u) { discard; }
    let z = native_candidate(in);
    if (z > 65535) { discard; }
    var pixel = in;
    pixel.source_palette = 0u;
    return voxel_pixel(pixel, byte, max(z, 0), span_xy);
}
