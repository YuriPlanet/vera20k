// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// The source page every SHP-family blitter reads. An RGBA page binds its
// colour at binding 0 and, when it has one, its palette-index plane at
// binding 3 (a 1x1 placeholder otherwise). A palette-indexed SHP atlas page
// stores only the index plane: binding 0 then holds the atlas's palette rows,
// and the instance's `source_palette` names the row, plus one, that its
// indices resolve through. RGBA instances carry `source_palette` 0, or a
// picture's house colour (`picture_house.wgsl`).
@group(1) @binding(0) var t_sprite: texture_2d<f32>;
@group(1) @binding(1) var s_sprite: sampler;
@group(1) @binding(3) var source_indices: texture_2d<u32>;
// VERA-only, experimental (docs/en/zoom-one-pass.md): an RGBA HD page's
// binding (a picture page, `picture_zoom::PictureHdPage`, the only binding
// it has; or the overlay atlas's HD art twin, `hd_terrain::RgbaTwin`) binds
// premultiplied encoded colour with mipmaps at 0 and a linear sampler at 1,
// its level-0 index plane at 3, its house layer at 4 and the house ramps
// (`picture_house.wgsl`) at 5. An indexed SHP page's HD page
// (`hd_art::ShpHd`) keeps the palette rows at 0 and binds two planes of twice
// its frames' size: their indices at 3 and their colours at 4 (`shp_hd_texel`);
// one of shadows has the 1x1 placeholder at 3 and only their covers at 4.
// Every other page, the model page among them, binds 1x1 placeholders at 4
// and 5.
@group(1) @binding(4) var source_house: texture_2d<f32>;
@group(1) @binding(5) var source_ramps: texture_2d<f32>;

// Slack below 100% zoom so wheel notches in and back out that land a rounding
// error short of 1.0 stay on the pixel-exact path (matches hd_art::ZOOM_SLACK).
const SPRITE_ZOOM_EXACT_MIN: f32 = 1.0 - 1e-4;

// Whether the page bound is an RGBA HD page: only such a binding binds
// house ramps bigger than the 1x1 placeholder.
fn source_hd() -> bool {
    return textureDimensions(source_ramps).x > 1u;
}

// Whether VERA's HD art draws (`BatchRenderer::set_hd_edges`).
fn hd_edges() -> bool {
    return camera.pad1 > 0.1 && camera.pad1 < 0.5;
}

// Whether the page bound is an RGBA atlas's HD art twin with pictures that
// bring their own outline (`hd_terrain::RgbaTwin::own_cover`): the 1x indices
// only say how the pixels under them are lit. Only such a page binds a house
// layer of two texels (`BatchRenderer::create_twin_binding`).
fn source_twin() -> bool {
    return source_hd() && textureDimensions(source_house).x == 2u;
}

// Whether the pictures of the RGBA HD page bound cut themselves out by their
// own coverage, with soft edges: such a twin's, and while HD art draws a
// picture page's, its vehicles among them. Any other twin is larger than its
// index plane, whose holes its pictures keep.
fn source_cover() -> bool {
    return source_twin() || (source_hd() && hd_edges()
        && textureDimensions(t_sprite).x == textureDimensions(source_indices).x);
}

// A twin's texel under `uv` at the level of the camera's zoom, for blitters
// that take no derivatives: handles both 2x and 4x twins via the ratio of the
// twin texture to its 1x index plane. Shadows clamp to the 1x level.
fn cover_texel(uv: vec2f, shadow: bool) -> vec4f {
    let scale = max(
        f32(textureDimensions(t_sprite).x) / max(f32(textureDimensions(source_indices).x), 1.0),
        1.0,
    );
    let level = max(log2(scale / max(camera.zoom, 1e-6)), 0.0);
    return textureSampleLevel(
        t_sprite,
        s_sprite,
        uv,
        select(level, min(level, log2(scale)), shadow),
    );
}

// Whether the page bound is an indexed SHP page's HD page (`hd_art::ShpHd`),
// with its colours at binding 4: an indexed draw (`source_palette` nonzero and
// not a picture house) with the 1x1 ramps placeholder beside colours bigger
// than 1x1.
fn source_shp_hd_for(source_palette: u32) -> bool {
    return source_palette != 0u
        && !picture_house(source_palette)
        && textureDimensions(source_ramps).x <= 1u
        && textureDimensions(source_house).x > 1u;
}

// Whether the page bound cuts its sprites out by their own cover, with soft
// edges, instead of by the holes of its index plane.
fn soft_cover(source_palette: u32) -> bool {
    return source_cover() || source_shp_hd_for(source_palette);
}

// Whether the page bound is an RGBA atlas page (`OverlayAtlas`, `BridgeAtlas`)
// carrying a multi-level dilated sRGB mip chain at binding 4 (`source_house`)
// and its `max_lod` byte in the 1x1 binding-5 texture (`source_ramps`).
fn source_rgba_mip(source_palette: u32) -> bool {
    return source_palette == 0u
        && textureDimensions(source_ramps).x <= 1u
        && any(textureDimensions(source_house) > vec2u(1u));
}

// Clamp `uv` to the texel-centre bounds of one sprite's aligned slot at mip
// level `level` so hardware bilinear filtering never samples across a slot
// boundary into a neighbouring sprite in the atlas.
fn clamp_sprite_uv(
    uv: vec2f,
    origin_px: vec2f,
    size_px: vec2f,
    atlas_size: vec2f,
    level: f32,
) -> vec2f {
    let scale = exp2(level);
    let min_texel = round(origin_px / scale);
    let span_texels = floor(max(size_px - vec2f(1.0), vec2f(0.0)) / scale);
    let max_texel = min_texel + span_texels;
    let uv_min = (min_texel + vec2f(0.5)) * scale / atlas_size;
    let uv_max = (max_texel + vec2f(0.5)) * scale / atlas_size;
    return clamp(uv, uv_min, uv_max);
}

// Sample a mipmapped RGBA atlas page (`OverlayAtlas`, `BridgeAtlas`):
// - Level-0 `t_sprite` owns both pixel-exact 100%/zoomed-in colour and the
//   crisp sprite cutout at every zoom level.
// - Below 100% zoom, `source_house` (`Rgba8UnormSrgb` mip chain) is sampled at
//   integer levels `l0`/`l1` with per-level slot UV clamping and blended in
//   linear light, then re-encoded with `srgb_encode`.
fn rgba_mip_sample(uv: vec2f, source_rect: vec4f, span: f32) -> vec4f {
    let sprite_dims = vec2f(textureDimensions(t_sprite));
    let rect_min = min(source_rect.xy, source_rect.xy + source_rect.zw);
    let rect_size = abs(source_rect.zw);
    let origin_px = round(rect_min * sprite_dims);
    let size_px = max(round(rect_size * sprite_dims), vec2f(1.0));
    let min_px = clamp(origin_px, vec2f(0.0), sprite_dims - vec2f(1.0));
    let max_px = clamp(origin_px + size_px - vec2f(1.0), min_px, sprite_dims - vec2f(1.0));
    let texel = vec2i(clamp(uv * sprite_dims, min_px, max_px));
    let base = textureLoad(t_sprite, texel, 0);
    if base.a < 0.01 {
        return vec4f(0.0);
    }
    let max_lod = round(textureLoad(source_ramps, vec2i(0, 0), 0).r * 255.0);
    if camera.zoom < SPRITE_ZOOM_EXACT_MIN && max_lod > 0.0 {
        let lod = clamp(log2(max(span, 1e-6)), 0.0, max_lod);
        let l0 = floor(lod);
        let l1 = min(l0 + 1.0, max_lod);
        let blend = lod - l0;
        let uv0 = clamp_sprite_uv(uv, origin_px, size_px, sprite_dims, l0);
        var lin = textureSampleLevel(source_house, s_sprite, uv0, l0).rgb;
        if blend > 0.0 && l1 > l0 {
            let uv1 = clamp_sprite_uv(uv, origin_px, size_px, sprite_dims, l1);
            let lin1 = textureSampleLevel(source_house, s_sprite, uv1, l1).rgb;
            lin = mix(lin, lin1, blend);
        }
        return vec4f(srgb_encode(lin), base.a);
    }
    if is_fractional_zoom_in(camera.zoom) && max_lod > 0.0 && span < 1.0 - 1e-3 {
        let scale = vec2f(1.0 / max(span, 1e-6));
        let sharp_uv = sharp_bilinear_uv(uv * sprite_dims, scale, min_px, max_px, sprite_dims);
        let lin = textureSampleLevel(source_house, s_sprite, sharp_uv, 0.0).rgb;
        return vec4f(srgb_encode(lin), base.a);
    }
    return rgba_source_color(base);
}

// One texel of an SHP HD page in `source_palette`'s row: its encoded colour
// times its cover, which is its alpha. The page holds the HD art as it differs
// from the pack's reference palette at each texel's own index
// (`hd_outline::compose`): for house colours (16..31) the ratio of its
// brightest channel to the reference's, over 2.5; otherwise the difference,
// halved around 128/255. So the row's own colours (theater, house) come
// through, and a texel with no HD art is the 1x colour exactly. A shadow drawn
// as a body has its index's colour, which is 1.
fn shp_hd_texel(texel: vec2i, source_palette: u32) -> vec4f {
    var stored = textureLoad(source_house, texel, 0);
    var index = 1u;
    if shp_hd_covers() {
        stored = vec4f(vec3f(128.0 / 255.0), stored.r);
    } else {
        index = textureLoad(source_indices, texel, 0).r;
    }
    if stored.a <= 0.0 {
        return vec4f(0.0);
    }
    let own = indexed_color(index, source_palette);
    var rgb: vec3f;
    if index >= 16u && index < 32u {
        rgb = own.rgb * (stored.r * 2.5);
    } else {
        rgb = own.rgb + (stored.rgb - 128.0 / 255.0) * 2.0;
    }
    return vec4f(clamp(rgb, vec3f(0.0), vec3f(1.0)), 1.0) * (own.a * stored.a);
}

// Whether the SHP HD page bound is one of shadows, which holds covers alone.
fn shp_hd_covers() -> bool {
    return textureDimensions(source_indices).x <= 1u;
}

// Texel scale (2.0 or 4.0) of the bound SHP HD page (`batch::shp_hd_4x_ramps`).
fn shp_hd_scale() -> f32 {
    return max(round(textureLoad(source_ramps, vec2i(0, 0), 0).r * 255.0), 2.0);
}

// The texels of an SHP HD page a target pixel at `uv` covers: `low` the first
// corner of its square and `width` its sides, one to `shp_hd_scale()` texels
// long (`span` texels a target pixel). At exact integer zooms the square aligns
// to whole texels.
struct HdFootprint { low: vec2f, width: vec2f };
fn shp_hd_footprint(uv: vec2f, span: vec2f) -> HdFootprint {
    let width = clamp(span, vec2f(1.0), vec2f(shp_hd_scale()));
    let corner = uv * vec2f(textureDimensions(source_house)) - 0.5 * width;
    let whole = round(corner);
    return HdFootprint(select(corner, whole, abs(corner - whole) < vec2f(0.02)), width);
}

// The texels a target pixel of an unscaled quad spans, for blitters that take
// no derivatives.
fn shp_hd_zoom_span() -> vec2f {
    return vec2f(shp_hd_scale() / max(camera.zoom, 1e-6));
}

// How much of the target pixel at `uv` an SHP HD page's sprite covers.
fn shp_hd_cover(uv: vec2f) -> f32 {
    let print = shp_hd_footprint(uv, shp_hd_zoom_span());
    let high = print.low + print.width;
    let first = vec2i(floor(print.low));
    let alone = shp_hd_covers();
    var cover = 0.0;
    var area = 0.0;
    if print.width.x <= 2.01 && print.width.y <= 2.01 {
        for (var y = first.y; y < first.y + 3; y++) {
            let wy = min(high.y, f32(y + 1)) - max(print.low.y, f32(y));
            for (var x = first.x; x < first.x + 3; x++) {
                let wx = min(high.x, f32(x + 1)) - max(print.low.x, f32(x));
                if wx > 0.001 && wy > 0.001 {
                    let stored = textureLoad(source_house, vec2i(x, y), 0);
                    cover += select(stored.a, stored.r, alone) * wx * wy;
                    area += wx * wy;
                }
            }
        }
    } else {
        for (var y = first.y; y < first.y + 5; y++) {
            let wy = min(high.y, f32(y + 1)) - max(print.low.y, f32(y));
            for (var x = first.x; x < first.x + 5; x++) {
                let wx = min(high.x, f32(x + 1)) - max(print.low.x, f32(x));
                if wx > 0.001 && wy > 0.001 {
                    let stored = textureLoad(source_house, vec2i(x, y), 0);
                    cover += select(stored.a, stored.r, alone) * wx * wy;
                    area += wx * wy;
                }
            }
        }
    }
    return cover / max(area, 1e-6);
}

// The colour an SHP HD page's sprite gives the target pixel at `uv`, which
// spans `span` texels: encoded, with its cover for alpha.
fn shp_hd_color(uv: vec2f, span: vec2f, source_palette: u32) -> vec4f {
    let print = shp_hd_footprint(uv, span);
    let high = print.low + print.width;
    let first = vec2i(floor(print.low));
    var sum = vec4f(0.0);
    var area = 0.0;
    if print.width.x <= 2.01 && print.width.y <= 2.01 {
        for (var y = first.y; y < first.y + 3; y++) {
            let wy = min(high.y, f32(y + 1)) - max(print.low.y, f32(y));
            for (var x = first.x; x < first.x + 3; x++) {
                let wx = min(high.x, f32(x + 1)) - max(print.low.x, f32(x));
                if wx > 0.001 && wy > 0.001 {
                    sum += shp_hd_texel(vec2i(x, y), source_palette) * (wx * wy);
                    area += wx * wy;
                }
            }
        }
    } else {
        for (var y = first.y; y < first.y + 5; y++) {
            let wy = min(high.y, f32(y + 1)) - max(print.low.y, f32(y));
            for (var x = first.x; x < first.x + 5; x++) {
                let wx = min(high.x, f32(x + 1)) - max(print.low.x, f32(x));
                if wx > 0.001 && wy > 0.001 {
                    sum += shp_hd_texel(vec2i(x, y), source_palette) * (wx * wy);
                    area += wx * wy;
                }
            }
        }
    }
    return shp_hd_straight(sum / max(area, 1e-6));
}

// `shp_hd_color` in four texels at most, for windowed replays
// (`source_color_rect_fast`): exact at 100% and at 200% and in.
fn shp_hd_color_fast(uv: vec2f, source_palette: u32) -> vec4f {
    let print = shp_hd_footprint(uv, shp_hd_zoom_span());
    if print.width.x < 1.02 {
        return shp_hd_straight(shp_hd_texel(vec2i(floor(print.low + 0.5)), source_palette));
    }
    let near = vec2i(floor(print.low + 0.25 * print.width));
    let far = vec2i(floor(print.low + 0.75 * print.width));
    return shp_hd_straight(0.25 * (shp_hd_texel(near, source_palette)
        + shp_hd_texel(vec2i(far.x, near.y), source_palette)
        + shp_hd_texel(vec2i(near.x, far.y), source_palette)
        + shp_hd_texel(far, source_palette)));
}

// A premultiplied colour with its cover for alpha, clear below a faint one.
fn shp_hd_straight(premultiplied: vec4f) -> vec4f {
    if premultiplied.a < 0.03 {
        return vec4f(0.0);
    }
    return vec4f(min(premultiplied.rgb / premultiplied.a, vec3f(1.0)), min(premultiplied.a, 1.0));
}

// The level of an HD page of `size` texels to sample for UV derivatives
// `uv_dx`, `uv_dy`: log2 of the page texels a target pixel spans, which for
// an unscaled quad is the page's scale over the camera zoom (a picture page
// at zoom 1: its one-texel-per-game-pixel level; zoomed out: a zoom-out
// level). The sampler clamps it to the page's last mip; textureNumLevels has
// no GLSL ES form.
fn twin_lod(size: vec2u, uv_dx: vec2f, uv_dy: vec2f) -> f32 {
    let dims = vec2f(size);
    let span = max(length(uv_dx * dims), length(uv_dy * dims));
    return max(log2(max(span, 1e-6)), 0.0);
}

// An HD page's `premultiplied` colour and `house` layer at a pixel whose
// nearest level-0 index is `index`, as `source_color` returns a 1x pixel:
// encoded colour, opaque. A pixel less than half covered at the level
// sampled, or whose nearest level-0 texel is a hole, is a hole, except on a
// page with soft edges (`source_cover`), where its cover is its alpha.
// House-colour texels are black on the page; their owner's ramp colour,
// from the house ramps, comes in by their coverage at the step their
// filtered layer gives.
fn hd_source_color(premultiplied: vec4f, house: vec4f, index: u32, source_palette: u32) -> vec4f {
    let soft = source_cover();
    if select(premultiplied.a < 0.5 || index == 0u, premultiplied.a < 0.03, soft) {
        return vec4f(0.0);
    }
    var colour = premultiplied.rgb;
    if picture_house(source_palette) && house.g > 0.0 {
        let step = u32(round(house.r / house.g * 15.0));
        let ramp = textureLoad(source_ramps, picture_ramp_texel(source_palette, step), 0).rgb;
        colour = colour + srgb_encode(ramp) * house.g;
    }
    return vec4f(min(colour / premultiplied.a, vec3f(1.0)), select(1.0, premultiplied.a, soft));
}

// The index-plane texel `uv` addresses.
fn source_texel(uv: vec2f) -> vec2i {
    let dims = vec2f(textureDimensions(source_indices));
    return vec2i(clamp(uv * dims, vec2f(0.0), dims - 1.0));
}

// An indexed page's encoded colour for `index`: its palette row's entry, with
// index 0 transparent because the SHP blitters skip it (`ShpFile::frame_to_rgba`).
fn indexed_color(index: u32, source_palette: u32) -> vec4f {
    let color = textureLoad(t_sprite, vec2i(i32(index), i32(source_palette) - 1), 0);
    return vec4f(color.rgb, select(color.a, 0.0, index == 0u));
}

// How much of the pixel at `uv` the sprite covers: all of it on a page without
// soft edges, whose index plane has the holes.
fn sprite_cover(uv: vec2f, source_palette: u32, shadow: bool) -> f32 {
    if source_twin() {
        return cover_texel(uv, shadow).a;
    }
    if source_shp_hd_for(source_palette) {
        return shp_hd_cover(uv);
    }
    return 1.0;
}

// The palette index of the pixel under `uv`, 0 where the sprite has none, for
// blitters without soft edges: a page with them is cut at half a cover.
fn stencil_index(uv: vec2f, source_palette: u32, shadow: bool) -> u32 {
    let index = textureLoad(source_indices, source_texel(uv), 0).r;
    if source_twin() || source_shp_hd_for(source_palette) {
        return select(0u, max(index, 1u), sprite_cover(uv, source_palette, shadow) >= 0.5);
    }
    return index;
}

// The index the pixel under `uv` is lit by. A twin's own picture also covers
// places the 1x one leaves clear: they are lit as any body pixel, where the
// clear index 0 would leave them black.
fn lit_index(uv: vec2f) -> u32 {
    let index = textureLoad(source_indices, source_texel(uv), 0).r;
    return select(index, max(index, 1u), source_cover());
}

// The encoded colour of the source texel at `texel` (of the index plane),
// whose palette index is `index`, for blitters that load texels instead of
// sampling them. An RGBA HD twin larger than the index plane gives the twin
// texel at the index texel's top-left; `source_color_at` takes the one under
// a UV.
fn source_color(texel: vec2i, index: u32, source_palette: u32) -> vec4f {
    let planes = vec2i(textureDimensions(source_indices));
    let twin = vec2i(textureDimensions(t_sprite));
    return loaded_source_color(texel, texel * twin / planes, index, source_palette);
}

// `source_color` for the texels under `uv`: the index plane's and, on an RGBA
// HD twin, the twin's own.
fn source_color_at(uv: vec2f, index: u32, source_palette: u32) -> vec4f {
    let twin = vec2f(textureDimensions(t_sprite));
    let twin_texel = vec2i(clamp(uv * twin, vec2f(0.0), twin - 1.0));
    return loaded_source_color(source_texel(uv), twin_texel, index, source_palette);
}

// Filtered sprite source output carrying optional separated full-bright
// (indices 240..=254) colour and coverage weight (`emissive_weight < 0.0`
// denotes single-index / RGBA paths without footprint emissive separation).
struct FilteredSource {
    color: vec4f,
    emissive: vec3f,
    emissive_weight: f32,
};

fn plain_filtered_source(color: vec4f) -> FilteredSource {
    return FilteredSource(color, vec3f(0.0), -1.0);
}

// `source_color_at` with per-sprite `source_rect` for post-discard blitters
// (`terrain_edit.wgsl`, `terrain_packed_shp.wgsl`). Uses `1 / camera.zoom` for
// mip/filter footprint so no screen-space derivatives are needed.
fn source_lit_rect(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    source_palette: u32,
    split_emissive: bool,
) -> FilteredSource {
    if source_palette != 0u && !picture_house(source_palette) && !source_shp_hd_for(source_palette) {
        let span = 1.0 / max(camera.zoom, 1e-6);
        return indexed_mip_lit(uv, source_rect, index, source_palette, vec2f(span, span), split_emissive);
    }
    if source_shp_hd_for(source_palette) {
        return plain_filtered_source(shp_hd_color(uv, shp_hd_zoom_span(), source_palette));
    }
    if source_rgba_mip(source_palette) {
        return plain_filtered_source(rgba_mip_sample(uv, source_rect, 1.0 / max(camera.zoom, 1e-6)));
    }
    if source_twin() {
        return plain_filtered_source(hd_source_color(cover_texel(uv, false), vec4f(0.0), index, source_palette));
    }
    return plain_filtered_source(source_color_at(uv, index, source_palette));
}

fn source_color_rect(uv: vec2f, source_rect: vec4f, index: u32, source_palette: u32) -> vec4f {
    return source_lit_rect(uv, source_rect, index, source_palette, false).color;
}

// Bounded-cost variant of `source_color_rect` for windowed translucent replay
// (`terrain_translucent.wgsl`), where one fragment can replay dozens of
// overlapping draws. Caps indexed SHP filtering at a 4-tap rotated 2x2 grid
// while keeping hardware mip sampling for `OverlayAtlas` / `BridgeAtlas`.
fn source_color_rect_fast(uv: vec2f, source_rect: vec4f, index: u32, source_palette: u32) -> vec4f {
    if source_palette != 0u && !picture_house(source_palette) && !source_shp_hd_for(source_palette) {
        let span = 1.0 / max(camera.zoom, 1e-6);
        return indexed_mip_sample_4tap(uv, source_rect, index, source_palette, vec2f(span, span));
    }
    if source_shp_hd_for(source_palette) {
        return shp_hd_color_fast(uv, source_palette);
    }
    if source_rgba_mip(source_palette) {
        return rgba_mip_sample(uv, source_rect, 1.0 / max(camera.zoom, 1e-6));
    }
    if source_twin() {
        return hd_source_color(cover_texel(uv, false), vec4f(0.0), index, source_palette);
    }
    return source_color_at(uv, index, source_palette);
}

// Sharp-bilinear linear-light filtering for palette-indexed SHP sprites at
// fractional zoom-in (`is_fractional_zoom_in` and `span < 1.0`): keeps texel
// interiors on the zero-cost 1-tap path and blends only covered opaque taps
// strictly inside `source_rect`. When `split_emissive` is enabled, keeps
// emissive (`240..=254`) and ambient-lit texels from blending across seams
// before RGB565 lighting so glowing windows do not shift on dark/tinted maps.
fn indexed_sharp_bilinear_lit(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    center: vec4f,
    source_palette: u32,
    span_xy: vec2f,
    split_emissive: bool,
) -> FilteredSource {
    let dims = vec2f(textureDimensions(source_indices));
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

    // Texel interior fast path: single active texel equals `center` exactly.
    if (t.x <= 1e-4 || t.x >= 1.0 - 1e-4) && (t.y <= 1e-4 || t.y >= 1.0 - 1e-4) {
        return plain_filtered_source(center);
    }

    let min_px_i = vec2i(min_px);
    let max_px_i = vec2i(max_px);
    let b = vec2i(base);
    let row = i32(source_palette) - 1;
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
            let s_idx = textureLoad(source_indices, vec2i(px, py), 0).r;
            if s_idx == 0u {
                continue;
            }
            if split_emissive && ((s_idx >= 240u && s_idx <= 254u) != center_emissive) {
                continue;
            }
            let rgba = textureLoad(t_sprite, vec2i(i32(s_idx), row), 0);
            if rgba.a < 0.01 {
                continue;
            }
            let w = wx * wy;
            lin_sum += srgb_decode_fast(rgba.rgb) * w;
            weight_sum += w;
        }
    }

    if weight_sum <= 0.0 {
        return plain_filtered_source(center);
    }
    return plain_filtered_source(vec4f(srgb_encode(lin_sum / weight_sum), center.a));
}

// 4-tap rotated-grid linear-light filter for translucent indexed SHP replay.
// Exact 2x2 average at 50% zoom and balanced 2/2 parity on 1-px stripes and
// checkerboards at 25% zoom while capping work to at most 4 index/palette pairs.
fn indexed_mip_sample_4tap(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    source_palette: u32,
    span_xy: vec2f,
) -> vec4f {
    let center = indexed_color(index, source_palette);
    if index == 0u || center.a < 0.01 {
        return center;
    }
    if is_fractional_zoom_in(camera.zoom) && max(span_xy.x, span_xy.y) < 1.0 - 1e-3 {
        return indexed_sharp_bilinear_lit(
            uv,
            source_rect,
            index,
            center,
            source_palette,
            span_xy,
            false,
        ).color;
    }
    if camera.zoom >= SPRITE_ZOOM_EXACT_MIN
        || (span_xy.x <= 1.0 + 1e-4 && span_xy.y <= 1.0 + 1e-4)
    {
        return center;
    }

    let dims = vec2f(textureDimensions(source_indices));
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
        return center;
    }

    let row = i32(source_palette) - 1;
    let min_px_i = vec2i(min_px);
    let max_px_i = vec2i(max_px);
    var offsets = array<vec2f, 4>(
        vec2f(0.375, 0.125),
        vec2f(0.875, 0.375),
        vec2f(0.625, 0.875),
        vec2f(0.125, 0.625),
    );
    var lin_sum = vec3f(0.0);
    var weight_sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let sample_px = clamp(
            vec2i(floor(box_min + offsets[i] * box_size)),
            min_px_i,
            max_px_i,
        );
        let s_idx = textureLoad(source_indices, sample_px, 0).r;
        if s_idx == 0u {
            continue;
        }
        let rgba = textureLoad(t_sprite, vec2i(i32(s_idx), row), 0);
        if rgba.a < 0.01 {
            continue;
        }
        lin_sum += srgb_decode_fast(rgba.rgb);
        weight_sum += 1.0;
    }
    if weight_sum <= 0.0 {
        return center;
    }
    return vec4f(srgb_encode(lin_sum / weight_sum), center.a);
}

// Downsample an indexed SHP sprite (`SpriteAtlas`) across its pixel footprint
// below 100% zoom, resolving each covered opaque palette index through the
// sprite's `source_palette` row in linear light so house colours, palettes and
// mid-match growth pages filter smoothly with zero extra VRAM or atlas bleed.
//
// - At >= 100% zoom (or footprints <= 1 texel), returns the single level-0
//   `indexed_color` for bit-for-bit parity.
// - Level-0 `index` owns the crisp cutout and Z-depth silhouette at every zoom.
// - Footprints covering up to 3x3 / 5x5 integer texels (down to 50% / 25% zoom)
//   use exact 2D box-overlap weights for continuous filtering without
//   transition pops; deeper zoom-outs use a 16-tap rotated orthogonal 4x4 grid
//   to avoid axis and checkerboard parity aliasing while capping tap count.
fn indexed_mip_lit(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    source_palette: u32,
    span_xy: vec2f,
    split_emissive: bool,
) -> FilteredSource {
    let center = indexed_color(index, source_palette);
    if index == 0u || center.a < 0.01 {
        return plain_filtered_source(center);
    }
    if is_fractional_zoom_in(camera.zoom) && max(span_xy.x, span_xy.y) < 1.0 - 1e-3 {
        return indexed_sharp_bilinear_lit(
            uv,
            source_rect,
            index,
            center,
            source_palette,
            span_xy,
            split_emissive,
        );
    }
    if camera.zoom >= SPRITE_ZOOM_EXACT_MIN
        || (span_xy.x <= 1.0 + 1e-4 && span_xy.y <= 1.0 + 1e-4)
    {
        return plain_filtered_source(center);
    }

    let dims = vec2f(textureDimensions(source_indices));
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
        return plain_filtered_source(center);
    }

    let row = i32(source_palette) - 1;
    let split = split_emissive && center.a >= 1.0;
    let house_boost = select(1.0, deep_zoom_house_boost(camera.zoom), split_emissive);
    let min_px_i = vec2i(min_px);
    let max_px_i = vec2i(max_px);
    let base = vec2i(floor(box_min));
    let last = min(vec2i(floor(max(box_max - vec2f(1e-4), box_min))), max_px_i);
    let span_texels = last - base + vec2i(1);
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
                let s_idx = textureLoad(source_indices, vec2i(px, py), 0).r;
                if s_idx == 0u {
                    continue;
                }
                let rgba = textureLoad(t_sprite, vec2i(i32(s_idx), row), 0);
                if rgba.a < 0.01 {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let w = wx * wy * boost;
                let lin = srgb_decode_fast(rgba.rgb) * w;
                if split && s_idx >= 240u && s_idx <= 254u {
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
                let s_idx = textureLoad(source_indices, vec2i(px, py), 0).r;
                if s_idx == 0u {
                    continue;
                }
                let rgba = textureLoad(t_sprite, vec2i(i32(s_idx), row), 0);
                if rgba.a < 0.01 {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let w = wx * wy * boost;
                let lin = srgb_decode_fast(rgba.rgb) * w;
                if split && s_idx >= 240u && s_idx <= 254u {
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
                let s_idx = textureLoad(source_indices, sample_px, 0).r;
                if s_idx == 0u {
                    continue;
                }
                let rgba = textureLoad(t_sprite, vec2i(i32(s_idx), row), 0);
                if rgba.a < 0.01 {
                    continue;
                }
                let boost = select(1.0, house_boost, s_idx >= 16u && s_idx < 32u);
                let lin = srgb_decode_fast(rgba.rgb) * boost;
                if split && s_idx >= 240u && s_idx <= 254u {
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
        return plain_filtered_source(center);
    }
    if !split || fb_weight_sum <= 0.0 {
        let norm_enc = srgb_encode(lin_sum / max(weight_sum, 1e-6));
        return FilteredSource(vec4f(norm_enc, center.a), vec3f(0.0), select(0.0, -1.0, !split));
    }
    let fb_enc = srgb_encode(fb_lin_sum / fb_weight_sum);
    if weight_sum <= 0.0 {
        return FilteredSource(vec4f(fb_enc, center.a), fb_enc, 1.0);
    }
    let norm_enc = srgb_encode(lin_sum / weight_sum);
    return FilteredSource(vec4f(norm_enc, center.a), fb_enc, fb_weight_sum / total_weight);
}

// `source_color` with the index plane's `texel` and an RGBA HD twin's
// `twin_texel`.
fn loaded_source_color(texel: vec2i, twin_texel: vec2i, index: u32, source_palette: u32) -> vec4f {
    if source_palette != 0u && !picture_house(source_palette) {
        if source_shp_hd_for(source_palette) {
            return shp_hd_straight(shp_hd_texel(texel, source_palette));
        }
        return indexed_color(index, source_palette);
    }
    if source_hd() {
        let house_texel = min(twin_texel, vec2i(textureDimensions(source_house)) - 1);
        return hd_source_color(
            textureLoad(t_sprite, twin_texel, 0),
            textureLoad(source_house, house_texel, 0),
            index,
            source_palette,
        );
    }
    return rgba_source_color(textureLoad(t_sprite, texel, 0));
}

// A plain RGBA page's `color`, encoded. Only HD pages hold picture house
// colour.
fn rgba_source_color(color: vec4f) -> vec4f {
    return vec4f(srgb_encode(color.rgb), color.a);
}

// `source_color` for blitters that sample `uv` with the sprite's `source_rect`
// (`uv_origin`, `uv_size`). A plain page has one mip and one filter; indexed
// SHP pages (`SpriteAtlas`) filter in linear light across their footprint
// below 100% zoom while staying pixel-exact at >= 100%; mipmapped RGBA atlas
// pages (`OverlayAtlas`, `BridgeAtlas`) sample their linear-light mip chain
// below 100%; RGBA HD pages (`source_hd`) sample at `twin_lod`, SHP ones
// average the texels under the pixel. Derivatives are taken first in uniform
// control flow.
fn sampled_source_lit_rect(
    uv: vec2f,
    source_rect: vec4f,
    index: u32,
    source_palette: u32,
    split_emissive: bool,
) -> FilteredSource {
    let uv_dx = dpdx(uv);
    let uv_dy = dpdy(uv);
    if source_palette != 0u && !picture_house(source_palette) {
        let dims = vec2f(textureDimensions(source_indices));
        let raw_span = vec2f(
            length(vec2f(uv_dx.x, uv_dy.x)),
            length(vec2f(uv_dx.y, uv_dy.y)),
        ) * dims;
        if source_shp_hd_for(source_palette) {
            return plain_filtered_source(shp_hd_color(uv, raw_span, source_palette));
        }
        let inv_zoom = 1.0 / max(camera.zoom, 1e-6);
        // Snap 1:1 world quads back to `1 / camera.zoom` when subpixel vertex
        // snapping nudges non-dyadic derivatives slightly past 2.0 or 4.0.
        let tol = vec2f(max(0.05 * inv_zoom, 0.05));
        let span_xy = select(
            raw_span,
            vec2f(inv_zoom, inv_zoom),
            abs(raw_span - vec2f(inv_zoom)) <= tol,
        );
        return indexed_mip_lit(uv, source_rect, index, source_palette, span_xy, split_emissive);
    }
    if source_hd() {
        let lod = twin_lod(textureDimensions(t_sprite), uv_dx, uv_dy);
        return plain_filtered_source(hd_source_color(
            textureSampleLevel(t_sprite, s_sprite, uv, lod),
            textureSampleLevel(source_house, s_sprite, uv, lod),
            index,
            source_palette,
        ));
    }
    if source_rgba_mip(source_palette) {
        let dims = vec2f(textureDimensions(t_sprite));
        let span = max(length(uv_dx * dims), length(uv_dy * dims));
        return plain_filtered_source(rgba_mip_sample(uv, source_rect, span));
    }
    return plain_filtered_source(rgba_source_color(textureSampleLevel(t_sprite, s_sprite, uv, 0.0)));
}

fn sampled_source_color_rect(uv: vec2f, source_rect: vec4f, index: u32, source_palette: u32) -> vec4f {
    return sampled_source_lit_rect(uv, source_rect, index, source_palette, false).color;
}
