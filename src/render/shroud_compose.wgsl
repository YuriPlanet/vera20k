// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Tactical A composition into the red channel of the shared plane: the cell loop
// (6D7312..6D7532 -> 4801F0 -> 47EFE0 copy / 47F250 fog blend) and then
// AlphaShapeClass::DrawAll_NoMask 421350. The native path keeps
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

// Match the 32-byte Rust uniform on WebGL2.
struct ComposeParams {
    target_size: vec2f,
    canvas: vec2f,
    scale: f32,
    @size(12) dim_range: f32,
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

// The translucent option connects cell centers on the same flat lattice as
// the original diamonds. Nothing in the scene color buffer is filtered.
struct FogOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) row0: vec4f,
    @location(2) @interpolate(flat) row1: vec4f,
    @location(3) @interpolate(flat) row2: vec4f,
    @location(4) @interpolate(flat) row3: vec4f,
    @location(5) @interpolate(flat) explored: vec4u,
};

@vertex
fn vs_fog(@builtin(vertex_index) vertex: u32, @location(0) origin: vec2i,
          @location(1) row0: vec4f, @location(2) row1: vec4f,
          @location(3) row2: vec4f, @location(4) row3: vec4f,
          @location(5) explored: vec4u) -> FogOutput {
    let uv = strip_corner(vertex);
    let axes = vec2f(uv.x - uv.y, uv.x + uv.y);
    let world = vec2f(origin) + (vec2f(1.0) + axes) * (cell.canvas * 0.5);
    let pixel = select(world * cell.scale + vec2f(1.0 / 64.0), world, cell.scale == 1.0);
    return FogOutput(target_clip(pixel, cell.target_size), uv, row0, row1, row2, row3, explored);
}

// Cubic B-spline weights keep the slope continuous across cell boundaries.
// All are positive and sum to one, so edges cannot overshoot either tone.
fn fog_weights(t: f32) -> vec4f {
    let s = 1.0 - t;
    return vec4f(s*s*s, 4.0 + t*t*(3.0*t - 6.0),
                 4.0 + s*s*(3.0*s - 6.0), t*t*t) * (1.0 / 6.0);
}

// Unvisited samples contribute no mist, even when a neighbouring
// diamond sees their darkness through the outer taps of the filter.
fn explored_row(row: vec4f, mask: u32) -> vec4f {
    let known = (vec4u(mask) & vec4u(1u, 2u, 4u, 8u)) != vec4u(0u);
    return select(vec4f(127.0 / 255.0), row, known);
}

@fragment
fn fs_fog(input: FogOutput) -> @location(0) vec4f {
    let wx = fog_weights(input.uv.x);
    let rows = vec4f(dot(wx, input.row0), dot(wx, input.row1),
                     dot(wx, input.row2), dot(wx, input.row3));
    let wy = fog_weights(input.uv.y);
    let a = dot(rows, wy);
    let mask = input.explored;
    var fog_light = a;
    var coverage = 1.0;
    if any(mask != vec4u(15u)) {
        // On the boundary, feather only on explored ground. The nearest
        // corner always carries at least a quarter of the bilinear weight.
        let corners = (mask.yyzz & vec4u(2u, 4u, 2u, 4u)) != vec4u(0u);
        let known = select(vec4f(0.0), vec4f(1.0), corners);
        let side = mix(known.xz, known.yw, vec2f(input.uv.x));
        coverage = smoothstep(0.75, 1.0, mix(side.x, side.y, input.uv.y));
        if coverage == 0.0 { return vec4f(a, 0.0, 0.0, 1.0); }
        fog_light = dot(vec4f(
            dot(wx, explored_row(input.row0, mask.x)),
            dot(wx, explored_row(input.row1, mask.y)),
            dot(wx, explored_row(input.row2, mask.z)),
            dot(wx, explored_row(input.row3, mask.w)),
        ), wy);
    }
    let fog = clamp((127.0 - fog_light * 255.0) / cell.dim_range, 0.0, 1.0);
    return vec4f(a, coverage * fog, 0.0, 1.0);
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
    let src = textureLoad(plane, pixel, 0);
    let a = u32(round(src.r * 255.0));
    let local = world_sample(vec2f(pixel) + vec2f(0.5), glow.scale) - input.image_origin;
    let byte = textureLoad(glow_image, local, 0).r;
    return vec4f(f32(min(byte * a / 127u, 255u)) / 255.0, src.g, 0.0, 1.0);
}
