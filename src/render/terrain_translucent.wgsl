// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Translucent non-Z-writing SHP replay (VERA scheduling only).
// Original Convert490E50 / 004984D0 / 004986D0 / 004988C0 / 004950C0 /
// 00495250 / 00494F20 pixel semantics. Overlapping non-warping, non-Z-writing
// SHP draws share one destination snapshot and one instanced live pass per
// wave: each admitted fragment replays its window's earlier overlapping draws
// from `old_words` and `old_depth` in ascending order, then blends itself on
// top.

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

@group(2) @binding(0) var old_words: texture_2d<u32>;
@group(2) @binding(1) var old_depth: texture_2d<u32>;

struct TranslucentRecord {
    // Instance position and size, world pixels.
    quad: vec4f,
    // Instance uv_origin and uv_size.
    uv: vec4f,
    // Packed scissor: [x | (y << 16), width | (height << 16)].
    rect_packed: vec2u,
    // The instance's fx_params.w, the view height a raw frame clips to.
    view_height: f32,
    _pad: u32,
    light: vec4u,
    // z_adjust bits, z_gradient, source_palette, (selector & 7) | (reads_depth << 3).
    params: vec4u,
    // 128-bit mask of earlier window members this draw overlaps and replays.
    earlier: vec4u,
};
@group(3) @binding(0) var<uniform> records: array<TranslucentRecord, 128>;

struct TranslucentVertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) world_pos: vec2f,
    @location(2) @interpolate(flat) slot: u32,
};

@vertex
fn vs_translucent(
    @builtin(vertex_index) idx: u32,
    @builtin(instance_index) slot: u32,
) -> TranslucentVertexOutput {
    var quad_pos = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    let rec = records[slot];
    let local = quad_pos[idx];
    let subpixel = (rec.params.w & 16u) != 0u;
    let pixel_pos =
        world_sprite_corner(rec.quad.xy + local * rec.quad.zw - camera.camera_pos, subpixel);
    let clip_x = (pixel_pos.x / camera.screen_size.x) * 2.0 - 1.0;
    let clip_y = 1.0 - (pixel_pos.y / camera.screen_size.y) * 2.0;

    var output: TranslucentVertexOutput;
    output.position = vec4f(clip_x, clip_y, 0.5, 1.0);
    output.uv = rec.uv.xy + local * rec.uv.zw;
    output.world_pos = rec.quad.xy + local * rec.quad.zw;
    output.slot = slot;
    return output;
}

fn tactical_view_rows(view_height: f32) -> vec2i {
    return view_rows(
        camera.camera_pos.y + camera.native_z_origin_y,
        view_height,
        camera.screen_size.y / camera.zoom,
    );
}

fn translucent_z(
    world_y: f32,
    top_height: vec2f,
    z_adjust: f32,
    z_gradient: u32,
    view_height: f32,
) -> i32 {
    let top = i32(round(top_height.x));
    let seed = shp_seed_rows(
        vec2i(top, top + max(i32(round(top_height.y)), 1)),
        z_gradient,
        tactical_view_rows(view_height),
    );
    let height = max(seed.y - seed.x, 1);
    let row = clamp(i32(floor(world_y)) - seed.x, 0, height - 1);
    return native_row_z(
        z_gradient & 0xFFu,
        seed.x - native_z_origin_row(
            camera.camera_pos.y + camera.native_z_origin_y,
            camera.native_z_pan,
        ),
        height,
        i32(round(z_adjust)),
        row,
    );
}

fn blend_packed_word(source: u32, destination: u32, selector_bits: u32) -> u32 {
    return blend_word(source, destination, selector_bits);
}

// `over` on `under` by the `cover` of an HD page's pixel, which has soft edges;
// every other page's pixels are whole.
fn edged_word(under: u32, over: u32, cover: f32, source_palette: u32) -> u32 {
    return covered_word(under, over, select(1.0, cover, soft_cover(source_palette)));
}

fn in_packed_rect(p: vec2u, rect_packed: vec2u) -> bool {
    let rx = rect_packed.x & 0xffffu;
    let ry = rect_packed.x >> 16u;
    let rw = rect_packed.y & 0xffffu;
    let rh = rect_packed.y >> 16u;
    return p.x >= rx && p.y >= ry && p.x < rx + rw && p.y < ry + rh;
}

fn apply_replayed(
    rec: TranslucentRecord,
    position: vec2f,
    old_z: i32,
    a: u32,
    dst: u32,
) -> u32 {
    if !in_packed_rect(vec2u(position), rec.rect_packed) {
        return dst;
    }
    let subpixel = (rec.params.w & 16u) != 0u;
    let p0 = world_sprite_corner(rec.quad.xy - camera.camera_pos, subpixel);
    let p1 = world_sprite_corner(rec.quad.xy + rec.quad.zw - camera.camera_pos, subpixel);
    let span = p1 - p0;
    if span.x <= 0.0 || span.y <= 0.0
        || position.x < p0.x || position.y < p0.y
        || position.x >= p1.x || position.y >= p1.y
    {
        return dst;
    }
    let t = (position - p0) / span;
    let uv = rec.uv.xy + t * rec.uv.zw;
    let texel = source_texel(uv);
    let index = textureLoad(source_indices, texel, 0).r;
    if index == 0u {
        return dst;
    }
    if (rec.params.w & 8u) != 0u {
        let world_y = rec.quad.y + t.y * rec.quad.w;
        let candidate = translucent_z(
            world_y,
            rec.quad.yw,
            bitcast<f32>(rec.params.x),
            rec.params.y,
            rec.view_height,
        );
        if candidate >= old_z {
            return dst;
        }
    }
    let color = source_color_rect_fast(uv, rec.uv, index, rec.params.z);
    let src = smooth_packed_word(color.rgb, rec.light, index, a, position, false);
    return edged_word(dst, blend_packed_word(src, dst, rec.params.w & 7u), color.a, rec.params.z);
}

fn replay_mask(
    mask_in: u32,
    base: u32,
    position: vec2f,
    old_z: i32,
    a: u32,
    dst: u32,
) -> u32 {
    var word = dst;
    var mask = mask_in;
    var j = base;
    while mask != 0u {
        if (mask & 1u) != 0u {
            word = apply_replayed(records[j], position, old_z, a, word);
        }
        mask >>= 1u;
        j += 1u;
    }
    return word;
}

fn translucent_finish(
    input: TranslucentVertexOutput,
    rec: TranslucentRecord,
    index: u32,
    p: vec2i,
    old_z: i32,
) -> vec4f {
    var word = textureLoad(old_words, p, 0).r;
    let a = tactical_a_at(input.position.xy);
    let earlier = rec.earlier;
    if earlier.x != 0u { word = replay_mask(earlier.x, 0u, input.position.xy, old_z, a, word); }
    if earlier.y != 0u { word = replay_mask(earlier.y, 32u, input.position.xy, old_z, a, word); }
    if earlier.z != 0u { word = replay_mask(earlier.z, 64u, input.position.xy, old_z, a, word); }
    if earlier.w != 0u { word = replay_mask(earlier.w, 96u, input.position.xy, old_z, a, word); }
    let own_color = source_color_rect_fast(input.uv, rec.uv, index, rec.params.z);
    let own_word = smooth_packed_word(own_color.rgb, rec.light, index, a, input.position.xy, false);
    word = edged_word(word, blend_packed_word(own_word, word, rec.params.w & 7u), own_color.a, rec.params.z);
    return vec4f(word_linear(word), 1.0);
}

// Keep all discards at top level of the fragment entry point: nesting a
// discard inside `if reads_depth { ... }` miscompiles under Naga/Metal
// (writing zero alpha instead of discarding) and also hits FXC discard limits.
@fragment
fn fs_translucent(input: TranslucentVertexOutput) -> @location(0) vec4f {
    let rec = records[input.slot];
    if !in_packed_rect(vec2u(input.position.xy), rec.rect_packed) { discard; }
    let index = textureLoad(source_indices, source_texel(input.uv), 0).r;
    if index == 0u { discard; }
    let p = vec2i(input.position.xy);
    let old_z = decoded_native_z_bits(textureLoad(old_depth, p, 0).r);
    let candidate = translucent_z(
        input.world_pos.y,
        rec.quad.yw,
        bitcast<f32>(rec.params.x),
        rec.params.y,
        rec.view_height,
    );
    if select(false, candidate >= old_z, (rec.params.w & 8u) != 0u) { discard; }
    return translucent_finish(input, rec, index, p, old_z);
}
