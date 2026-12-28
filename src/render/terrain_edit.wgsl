// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Terrain DrawIt 0071C304/0071C34E and Bullet DrawIt 00468090. Shared palette,
// native row walker and SHP projection precede this source. Terrain stores Z;
// Bullet uses the same signed admission with pipeline depth writes disabled.
@group(2) @binding(0) var old_words: texture_2d<u32>;
@group(2) @binding(1) var old_depth: texture_2d<u32>;

struct TerrainOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
};

struct AdmittedPixel { index: u32, candidate: i32 };

// Native Z of the row `world_y` falls in, for a blit whose top row and height
// are `top_height` (world pixels), walked with `z_gradient` and `z_adjust`
// from the rows it seeds from in a view `view_height` high (fx_params.w).
// `candidate_range` in terrain_draw.rs bounds this walk on the CPU.
fn edit_z(world_y: f32, top_height: vec2f, z_adjust: f32, z_gradient: u32, view_height: f32) -> i32 {
    let top = i32(round(top_height.x));
    let seed = shp_seed_rows(vec2i(top, top + max(i32(round(top_height.y)), 1)), z_gradient,
        tactical_view_rows(view_height));
    let height = max(seed.y - seed.x, 1);
    let row = clamp(i32(floor(world_y)) - seed.x, 0, height - 1);
    return native_row_z(z_gradient & 0xFFu,
        seed.x - native_z_origin_row(camera.camera_pos.y + camera.native_z_origin_y, camera.native_z_pan),
        height, i32(round(z_adjust)), row);
}

fn own_pixel(input: VertexOutput, shadow: bool) -> AdmittedPixel {
    var index = textureLoad(source_indices, source_texel(input.uv), 0).r;
    // An HD twin's picture is cut out where it covers half a pixel, with no
    // soft edge: the Z of a faint pixel would keep out what is drawn there
    // next, the object's own shadow or the tree behind it, and leave a line of
    // bare ground. It clears the index instead of discarding: a second discard
    // here makes optimizing FXC stop with an internal error (terrain_depth.wgsl).
    if source_cover() {
        index = select(0u, max(index, 1u), cover_texel(input.uv, shadow).a >= 0.5);
    }
    // Native compressed zero runs advance both destinations without touching
    // either one. The source index owns this stencil, including black colors.
    if index == 0u { discard; }
    return AdmittedPixel(index, edit_z(input.world_pos.y, input.rect.yw, input.z_adjust,
        input.z_gradient, input.fx_params.w));
}

fn snapshot_z(input: VertexOutput) -> i32 {
    return decoded_native_z_bits(textureLoad(old_depth, vec2i(input.position.xy), 0).r);
}

// Native flat Z decreases one unit per world row. At this pixel the
// difference between the visible surface and the casting deck is therefore
// the vertical distance to project, including on slopes and lower bridges.
@fragment
fn fs_projected_bridge_shadow(input: VertexOutput) -> @location(0) vec4f {
    let deck_z = edit_z(input.world_pos.y, input.rect.yw, input.z_adjust,
        input.z_gradient, input.fx_params.w);
    // At a flat TMP pixel z_byte = 29 - local_y, so its Z bias is one
    // row, versus two for a bridge SHP. Correct that one-row discrepancy
    // at 15-pixel level boundaries without rounding slopes to whole levels.
    let delta = snapshot_z(input) - deck_z;
    let distance = delta - select(0, 1, delta % 15 == 1);
    let row = i32(floor(input.world_pos.y - input.rect.y)) - distance;
    let height = i32(round(input.source_rect.w * f32(textureDimensions(source_indices).y)));
    // The quad extends below the stencil. Never sample neighbouring frames
    // or shadow the caster itself (SHP has a two-row bias over terrain).
    if distance <= 2 || row < 0 || row >= height { discard; }
    let uv = vec2f(input.uv.x, input.source_rect.y +
        (f32(row) + 0.5) * input.source_rect.w / f32(height));
    var covered = textureLoad(source_indices, source_texel(uv), 0).r != 0u;
    if source_cover() {
        covered = cover_texel(uv, true).a >= 0.5;
    }
    if !covered { discard; }
    let original = textureLoad(old_words, vec2i(input.position.xy), 0).r;
    return vec4f(word_linear(half_word(original)), 1.0);
}

fn admit(own: AdmittedPixel, previous: i32) -> AdmittedPixel {
    // 004990E0 / 00497390 compare signed candidate against zero-extended old
    // u16 BEFORE the Terrain store truncates. Bullet 00494B60/00497FD0 and
    // 00492D20/00496820 use this same comparison but never store Z. A repeated
    // negative candidate can pass; repeated Bullet shadows darken again.
    if own.candidate >= previous { discard; }
    return own;
}

fn admitted_pixel(input: VertexOutput, shadow: bool) -> AdmittedPixel {
    return admit(own_pixel(input, shadow), snapshot_z(input));
}

fn body_color(input: VertexOutput, index: u32) -> vec3f {
    let split_emissive = (input.palette_light.y >> 31u) != 0u
        && (is_smooth_light(input.palette_light) || !palette_has_colour_word(input.palette_light));
    let src = source_lit_rect(
        input.uv,
        input.source_rect,
        index,
        input.source_palette,
        split_emissive,
    );
    return resolve_world_palette(
        src.color.rgb,
        src.emissive,
        src.emissive_weight,
        input.tint,
        input.palette_light,
        index,
        input.position.xy,
        0.0,
    );
}

// The RGB565 word a read-only body leaf (00494B60/00497FD0) stores for `color`,
// the bound native Convert/LightConvert result.
fn body_word(color: vec3f) -> u32 {
    return native_rgb565_word(vec3u(round(clamp(srgb_encode(color), vec3f(0.0), vec3f(1.0)) * 255.0)));
}

// One window of a read-write wave in draw order (VERA scheduling only,
// `TerrainDrawRenderer::draw_wave`). Each edit first replays, at its own
// pixel, the earlier edits of its window it overlaps, so overlapping edits
// share one snapshot and one pass and still compose as one pass each would.
struct EditRecord {
    // Instance position and size, world pixels.
    quad: vec4f,
    // Instance uv_origin and uv_size.
    uv: vec4f,
    // The edit's scissor: x, y, width, height.
    rect: vec4u,
    light: vec4u,
    // z_adjust bits, z_gradient, source_palette, 1 for a shadow.
    params: vec4u,
    // A bit per earlier edit of the window this one replays.
    earlier: vec2u,
    // The instance's fx_params.w, the view height a raw frame clips to.
    view_height: f32,
};
@group(3) @binding(1) var<uniform> edits: array<EditRecord, 64>;

struct ReplayedPixel { index: u32, texel: vec2i, candidate: i32 };

// What `edit` draws at the pixel centre `position`; index 0 where it draws
// nothing. Only quads on whole pixels at zoom 1 with a texel per pixel are
// replayed (`replays` in terrain_draw.rs): every centre lies half a texel and
// half a row inside them, so these equal the edit's own interpolated values.
// A zoomed world camera never replays (its overlapping edits draw a wave
// each), so `position` here is always a world pixel.
fn replayed_pixel(edit: EditRecord, position: vec2f) -> ReplayedPixel {
    var none: ReplayedPixel;
    let p = vec2u(position);
    if any(p < edit.rect.xy) || any(p >= edit.rect.xy + edit.rect.zw) { return none; }
    let local = position - (edit.quad.xy - camera.camera_pos);
    if any(local < vec2f(0.0)) || any(local >= edit.quad.zw) { return none; }
    let t = local / edit.quad.zw;
    let texel = source_texel(edit.uv.xy + t * edit.uv.zw);
    let world_y = edit.quad.y + t.y * edit.quad.w;
    return ReplayedPixel(textureLoad(source_indices, texel, 0).r, texel,
        edit_z(world_y, edit.quad.yw, bitcast<f32>(edit.params.x), edit.params.y, edit.view_height));
}

// The pixel as the earlier edits of this window left it: its Z, the last
// admitted body (slot + 1; 0 keeps the snapshot word) and the shadows
// admitted after that body.
struct Replayed { z: i32, body: u32, halves: u32 };
fn replay_earlier(input: VertexOutput) -> Replayed {
    var state = Replayed(snapshot_z(input), 0u, 0u);
    let slot = input.command_ordinal - 1u;
    let earlier = edits[slot].earlier;
    for (var j = 0u; j < slot; j++) {
        if ((select(earlier.x, earlier.y, j >= 32u) >> (j % 32u)) & 1u) == 0u { continue; }
        let edit = edits[j];
        let pixel = replayed_pixel(edit, input.position.xy);
        if pixel.index == 0u || pixel.candidate >= state.z { continue; }
        // The store keeps the low 16 bits, which the next edit reads back.
        state.z = i32(bitcast<u32>(pixel.candidate) & 65535u);
        if edit.params.w == 0u {
            state.body = j + 1u;
            state.halves = 0u;
        } else {
            state.halves += 1u;
        }
    }
    return state;
}

fn terrain_pixel(input: VertexOutput, shadow: bool) -> TerrainOutput {
    let own = own_pixel(input, shadow);
    let state = replay_earlier(input);
    let admitted = admit(own, state.z);
    var output: TerrainOutput;
    output.depth = stored_native_depth(admitted.candidate);
    if shadow {
        var word = textureLoad(old_words, vec2i(input.position.xy), 0).r;
        if state.body != 0u {
            // A body a shadow replays is a native palette draw. Every presented
            // channel packs back to its own word, so the word it stores reads
            // back unchanged, as each halved word does.
            let edit = edits[state.body - 1u];
            let pixel = replayed_pixel(edit, input.position.xy);
            let color = source_color(pixel.texel, pixel.index, edit.params.z);
            word = smooth_packed_word(color.rgb, edit.light, pixel.index,
                tactical_a_at(input.position.xy), input.position.xy, true);
        }
        for (var i = 0u; i <= state.halves; i++) { word = half_word(word); }
        output.color = vec4f(word_linear(word), 1.0);
    } else {
        output.color = vec4f(body_color(input, admitted.index), 1.0);
    }
    return output;
}
@fragment
fn fs_body(input: VertexOutput) -> TerrainOutput { return terrain_pixel(input, false); }
@fragment
fn fs_shadow(input: VertexOutput) -> TerrainOutput { return terrain_pixel(input, true); }
