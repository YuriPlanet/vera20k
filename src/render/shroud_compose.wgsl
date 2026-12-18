// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Tactical A composition into the shared R8 plane: the cell loop
// (6D7312..6D7532 -> 4801F0 -> 47EFE0 copy / 47F250 fog blend) and then
// AlphaShapeClass::DrawAll_NoMask 421350. Integer math only; the plane holds
// each native byte as byte/255, which every unorm conversion round-trips.

fn target_clip(pixel: vec2f, size: vec2f) -> vec4f {
    return vec4f(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0, 0.0, 1.0);
}

// The quad's corner for a four-vertex strip.
fn strip_corner(vertex: u32) -> vec2f {
    return vec2f(f32(vertex & 1u), f32(vertex >> 1u));
}

// Match the camera's world_block_corner shift for every sampled pixel.
// Native planes keep integral positions at all ordinary zooms.
fn world_sample(center: vec2f, scale: f32) -> vec2i {
    if scale == 1.0 { return vec2i(floor(center)); }
    return vec2i(floor((center - vec2f(1.0 / 64.0)) / scale));
}

// Match the 32-byte Rust uniform on WebGL2. The scale and its three
// padding words occupy the second 16-byte block.
struct ComposeParams {
    target_size: vec2f,
    canvas: vec2f,
    @size(16) scale: f32,
};
@group(0) @binding(0) var<uniform> cell: ComposeParams;
@group(0) @binding(1) var frames: texture_2d<u32>;

struct CellOutput {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) origin: vec2i,
    @location(1) @interpolate(flat) atlas: vec2i,
};

@vertex
fn vs_cell(@builtin(vertex_index) vertex: u32, @location(0) origin: vec2i,
           @location(1) atlas: vec2u) -> CellOutput {
    var out: CellOutput;
    let corner = strip_corner(vertex);
    var edge = vec2f(origin) + corner * cell.canvas;
    if cell.scale != 1.0 {
        // Cover the outer pixels and check their exact sample below. This
        // avoids a hardware subpixel tie dropping an entire cell edge.
        let projected = edge * cell.scale + vec2f(1.0 / 64.0);
        edge = mix(floor(projected), ceil(projected), corner);
    }
    out.position = target_clip(edge, cell.target_size);
    out.origin = origin;
    out.atlas = vec2i(atlas);
    return out;
}

fn frame_byte(input: CellOutput) -> u32 {
    let local = world_sample(input.position.xy, cell.scale) - input.origin;
    if any(local < vec2i(0)) || any(local >= vec2i(cell.canvas)) { return 254u; }
    return textureLoad(frames, input.atlas + local, 0).r;
}

// 47EFE0 stores every source byte except the transparent FE.
@fragment
fn fs_copy(input: CellOutput) -> @location(0) vec4f {
    let byte = frame_byte(input);
    if byte == 254u { discard; }
    return vec4f(f32(byte) / 255.0, 0.0, 0.0, 1.0);
}

// 47F403..47F43D / 47F4A2..47F4DE: bytes above 127 are skipped; the rest
// store max(A + byte - 127, 0). The pipeline's reverse-subtract blend stores
// A - (127 - byte), which the unorm target clamps at zero.
@fragment
fn fs_blend(input: CellOutput) -> @location(0) vec4f {
    let byte = frame_byte(input);
    if byte > 127u { discard; }
    return vec4f(f32(127u - byte) / 255.0, 0.0, 0.0, 0.0);
}

// Distinct binding numbers keep one module free of shared resource slots.
@group(0) @binding(2) var<uniform> glow: ComposeParams;
@group(0) @binding(3) var plane: texture_2d<f32>;
@group(1) @binding(0) var glow_image: texture_2d<u32>;

struct GlowOutput {
    @builtin(position) position: vec4f,
    // Plane minus scratch pixel, and the world offset of image texel 0.
    @location(0) @interpolate(flat) plane_offset: vec2i,
    @location(1) @interpolate(flat) image_origin: vec2i,
};

@vertex
fn vs_glow(@builtin(vertex_index) vertex: u32, @location(0) scratch: vec2i,
           @location(1) size: vec2i, @location(2) plane_origin: vec2i,
           @location(3) image_origin: vec2i) -> GlowOutput {
    var out: GlowOutput;
    out.position = target_clip(vec2f(scratch) + strip_corner(vertex) * vec2f(size), glow.target_size);
    out.plane_offset = plane_origin - scratch;
    out.image_origin = image_origin;
    return out;
}

// Table 0x0088A118 (built at 0x00420A71): min(255, byte * A / 127). The
// scratch holds the result until it is copied back over the same rectangle.
@fragment
fn fs_glow(input: GlowOutput) -> @location(0) vec4f {
    let pixel = vec2i(floor(input.position.xy)) + input.plane_offset;
    let a = u32(round(textureLoad(plane, pixel, 0).r * 255.0));
    let local = world_sample(vec2f(pixel) + vec2f(0.5), glow.scale) - input.image_origin;
    let byte = textureLoad(glow_image, local, 0).r;
    return vec4f(f32(min(byte * a / 127u, 255u)) / 255.0, 0.0, 0.0, 1.0);
}
