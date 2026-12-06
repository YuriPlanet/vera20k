// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// The radar's primary surface (RadarClass::Update 0x00656EC0): each aperture
// pixel's generated terrain under its cell's shroud and fog (RenderCellPixel
// 0x00655C50), then the object, radar-event and beacon stores in update
// order, the last store winning. Composite texels hold a pixel's RGBA bytes
// packed little-endian, so VERA's HD radar compares them exactly.

struct Params {
    // Aperture pixel of generated-surface pixel (0, 0), and the surface size.
    offset: vec2i,
    size: vec2i,
    // VERA's HD radar: its surface's origin in the HD aperture, and its size.
    hd_origin: vec2i,
    hd_size: vec2i,
    plane_size: vec2u,
    hd_scale: u32,
    // 0: revealed, 1: viewer's cell flags, 2: shrouded, 3: cached pixel flags.
    visibility: u32,
    // The plane's flag bits (sim::vision), and the flags of the map's
    // fallback Cell.
    revealed: u32,
    gap_fog: u32,
    dummy_flags: u32,
    pad: u32,
};
@group(0) @binding(0) var<uniform> params: Params;
// Generated surface: R5G6B5 words, and each pixel's shroud Cells
// (terrain::RadarShroudLattice), each rx | ry << 16 or a mark.
@group(0) @binding(1) var terrain: texture_2d<u32>;
@group(0) @binding(2) var cells: texture_2d<u32>;
@group(0) @binding(3) var plane: texture_2d<u32>;
@group(0) @binding(4) var hd_terrain: texture_2d<u32>;
@group(0) @binding(5) var hd_cells: texture_2d<u32>;
@group(0) @binding(6) var hd_flags: texture_2d<u32>;
@group(1) @binding(0) var composite: texture_2d<u32>;

// COLOR_SHROUD, opaque black.
const SHROUD: u32 = 0xff000000u;

// RGB565.unpack_rgb8 zero-fills each channel; the pixel is opaque.
fn rgb565_bytes(word: u32) -> u32 {
    let red = ((word >> 11u) & 31u) << 3u;
    let green = ((word >> 5u) & 63u) << 2u;
    let blue = (word & 31u) << 3u;
    return red | (green << 8u) | (blue << 16u) | 0xff000000u;
}

// terrain::DUMMY_CELL and terrain::NO_CELL.
const DUMMY_CELL: u32 = 0xffffffffu;
const NO_CELL: u32 = 0xfffffffeu;

// A Cell's flags; a Cell off the plane has none.
fn cell_flags(cell: u32) -> u32 {
    if cell == DUMMY_CELL {
        return params.dummy_flags;
    }
    let at = vec2u(cell & 0xffffu, cell >> 16u);
    if all(at < params.plane_size) {
        return textureLoad(plane, vec2i(at), 0).r;
    }
    return 0u;
}

// What a surface pixel shows, in RenderCellPixel's order
// (0x00655D06..0x00656089): half-bright where IsFogged, else black where
// IsShrouded, else the terrain. Both test the pixel's Cell raised by its
// ground height; an odd level tests two Cells, fogged only when both are and
// shrouded only when neither is open. Half-bright halves each R5G6B5 channel.
fn shade_pixel(word: u32, fogged: bool, open: bool) -> u32 {
    if fogged {
        return rgb565_bytes((word >> 1u) & 0x7befu);
    }
    if open {
        return rgb565_bytes(word);
    }
    return SHROUD;
}

fn cell_pixel(word: u32, cells: vec2u, cached: texture_2d<u32>, pixel: vec2i) -> u32 {
    if params.visibility == 0u {
        return rgb565_bytes(word);
    }
    if params.visibility == 3u {
        let flags = textureLoad(cached, pixel, 0).r;
        return shade_pixel(word, (flags & params.gap_fog) != 0u, (flags & params.revealed) != 0u);
    }
    if params.visibility != 1u {
        return SHROUD;
    }
    let first = cell_flags(cells.x);
    var fogged = (first & params.gap_fog) != 0u;
    var open = (first & params.revealed) != 0u;
    if cells.y != NO_CELL {
        let next = cell_flags(cells.y);
        fogged = fogged && (next & params.gap_fog) != 0u;
        open = open || (next & params.revealed) != 0u;
    }
    return shade_pixel(word, fogged, open);
}

// A native aperture pixel before the stores: the shroud fill around the
// centred generated surface.
fn native_terrain(pixel: vec2i) -> u32 {
    let local = pixel - params.offset;
    if any(local < vec2i(0)) || any(local >= params.size) {
        return SHROUD;
    }
    return cell_pixel(textureLoad(terrain, local, 0).r, textureLoad(cells, local, 0).rg, plane, local);
}

// One triangle over the whole target.
@vertex
fn vs_fullscreen(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_terrain(@builtin(position) position: vec4f) -> @location(0) u32 {
    return native_terrain(vec2i(position.xy));
}

struct StoreOutput {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) color: u32,
};

// One aperture pixel per store: x | y << 16, then its bytes.
@vertex
fn vs_store(@builtin(vertex_index) vertex: u32, @location(0) store: vec2u) -> StoreOutput {
    let pixel = vec2f(f32(store.x & 0xffffu), f32(store.x >> 16u));
    let at = (pixel + vec2f(f32(vertex & 1u), f32(vertex >> 1u))) / APERTURE;
    var out: StoreOutput;
    out.position = vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    out.color = store.y;
    return out;
}

@fragment
fn fs_store(input: StoreOutput) -> @location(0) u32 {
    return input.color;
}

// Bytes into an sRGB target, which stores them unchanged.
fn presented(bytes: u32) -> vec4f {
    let rgba = vec4f(vec4u(bytes, bytes >> 8u, bytes >> 16u, bytes >> 24u) & vec4u(255u)) / 255.0;
    return vec4f(srgb_decode(rgba.rgb), rgba.a);
}

@fragment
fn fs_present(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return presented(textureLoad(composite, vec2i(position.xy), 0).r);
}

// A native store covers its whole HD block. Terrain retains each fine texel separately.
@fragment
fn fs_hd(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let native = pixel / i32(params.hd_scale);
    let stored = textureLoad(composite, native, 0).r;
    if stored != native_terrain(native) {
        return presented(stored);
    }
    let local = pixel - params.hd_origin;
    if any(local < vec2i(0)) || any(local >= params.hd_size) {
        return presented(SHROUD);
    }
    return presented(cell_pixel(textureLoad(hd_terrain, local, 0).r,
                                textureLoad(hd_cells, local, 0).rg, hd_flags, local));
}
