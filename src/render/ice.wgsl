// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Ice patterns are in projected map pixels. The signed coordinates matter
// west of the origin. Snow and ice stay fixed to the same surface.
fn ice_hash(p: vec2f) -> f32 {
    let cell = bitcast<vec2u>(vec2i(p));
    var n = cell.x * 1597334677u + cell.y * 3812015801u;
    n = (n ^ (n >> 16u)) * 2246822519u;
    n = (n ^ (n >> 13u)) * 3266489917u;
    return f32(n ^ (n >> 16u)) * (1.0 / 4294967296.0);
}

fn ice_noise(p: vec2f) -> f32 {
    let grid = floor(p);
    let t = smoothstep(vec2f(0.0), vec2f(1.0), fract(p));
    return mix(
        mix(ice_hash(grid), ice_hash(grid + vec2f(1, 0)), t.x),
        mix(ice_hash(grid + vec2f(0, 1)), ice_hash(grid + vec2f(1, 1)), t.x),
        t.y
    );
}

struct IcePlate {
    tint: f32,
    margin: f32,
    offset: vec2f,
}

// The two closest sites meet at a plate's edge. Their distance
// difference lets frost wear away there without drawing a crack.
fn ice_plate(q: vec2f) -> IcePlate {
    let pos = floor(q);
    let uv = fract(q);
    var nearest = 8.0;
    var second = 8.0;
    var tint = 0.0;
    var offset = vec2f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step_xy = vec2f(f32(x), f32(y));
            let seed = ice_hash(pos + step_xy);
            let jitter = fract(seed * vec2f(137.17, 471.83));
            let rel = step_xy + vec2f(0.105) + 0.79 * jitter - uv;
            let d = dot(rel, rel);
            second = min(second, max(nearest, d));
            if (d < nearest) {
                nearest = d;
                tint = seed;
                offset = -rel;
            }
        }
    }
    return IcePlate(tint, second - nearest, offset);
}

// Little lenses of trapped air. Each pocket has its own size, slope and
// scattering of smaller beads. The biggest ones have a lit upper rim.
fn ice_air(p: vec2f) -> f32 {
    let patch_uv = p / vec2f(39.0, 26.0);
    let seed = ice_hash(floor(patch_uv));
    if (seed < 0.79) { return 0.0; }
    let centre = vec2f(0.28) + fract(seed * vec2f(158.73, 61.23)) * 0.44;
    let d = (fract(patch_uv) - centre) * vec2f(39.0, 26.0);
    let size = 0.58 + fract(seed * 121.83) * 0.42;
    let slant = fract(seed * 98.2) * 0.74 - 0.37;
    let v = vec2f(d.x, (d.y + d.x * slant) * 1.65) / size;
    let radius = length(v);
    let ring = (1.0 - smoothstep(0.18, 0.95, abs(radius - 1.86))) * (0.53 - v.y * 0.12);
    let core = 0.23 * (1.0 - smoothstep(0.6, 1.95, radius));
    let small = min(length(v + vec2f(4.4, 1.3)), length(v - vec2f(3.8, -1.9)));
    let beads = 1.0 - smoothstep(0.52, 1.42, small);
    let dust = smoothstep(0.912, 1.0, ice_hash(floor(p + vec2f(31.0, 7.0))))
        * (1.0 - smoothstep(3.0, 10.0, length(v * vec2f(0.87, 1.34))));
    return max(max(core, ring), max(0.54 * beads, dust));
}

// A quadratic basis gives adjacent transition tiles the same value and
// tangent along their shared edge. Centre samples still favour their own
// terrain, so a single-cell hole or a narrow crossing remains legible.
fn ice_weights(t: f32) -> vec3f {
    let a = 0.5 * (1.0 - t) * (1.0 - t);
    let b = 0.5 * t * t;
    return vec3f(a, 1.0 - a - b, b);
}

fn ice_tile_weight(mask: u32, x: vec3f, y: vec3f) -> f32 {
    let bits = vec3u(mask);
    let top = vec3f((bits >> vec3u(0, 1, 2)) & vec3u(1));
    let mid = vec3f((bits >> vec3u(3, 4, 5)) & vec3u(1));
    let bot = vec3f((bits >> vec3u(6, 7, 8)) & vec3u(1));
    return dot(x, top * y.x + mid * y.y + bot * y.z);
}

// WebGL2 shaders have no countOneBits. This counts the low 16 bits.
fn ice_bit_count(bits: vec4u) -> vec4u {
    let pairs = (bits & vec4u(0x5555u)) + ((bits >> vec4u(1u)) & vec4u(0x5555u));
    let nibbles = (pairs & vec4u(0x3333u)) + ((pairs >> vec4u(2u)) & vec4u(0x3333u));
    let bytes = (nibbles + (nibbles >> vec4u(4u))) & vec4u(0x0f0fu);
    return (bytes + (bytes >> vec4u(8u))) & vec4u(0x1fu);
}

// A fault changes direction at coarse and fine scales. Keep the
// interpolation linear so that the turns stay angular at game zoom.
fn ice_bend(t: f32, key: f32) -> f32 {
    let i = vec2f(floor(t), key);
    return mix(ice_hash(i), ice_hash(i + vec2f(1, 0)), fract(t)) - 0.5;
}

// The dark split and the glint on one face taper together. Distances
// are in projected pixels so steep and shallow cuts have similar weight.
fn ice_stroke(d: f32, taper: f32) -> vec2f {
    let width = 0.58 * taper;
    let core = 1.0 - smoothstep(0.0, 0.61 + width, abs(d));
    let glint = 1.0 - smoothstep(0.0, 1.08, abs(d + width + 0.47));
    return vec2f(core, glint) * taper;
}

fn ice_fissure(delta: vec2f, seed: f32, span: f32) -> vec2f {
    let q = delta * vec2f(1.0, 1.75);
    if (dot(q, q) > (span + 4.0) * (span + 4.0)) { return vec2f(0.0); }

    let rand = fract(seed * vec4f(57.29, 123.7, 351.91, 417.23));
    let axis = normalize(rand.xy - vec2f(0.5));
    let normal = vec2f(-axis.y, axis.x);
    let s = dot(q, axis);
    let t = s / span;
    let key = floor(65535.0 * seed);
    let bend = ice_bend(s / (14.0 + 10.0 * rand.z), key) * 13.1
        + ice_bend(s / 4.7, key + 1.0) * 2.4;
    let side = dot(q, normal) - bend;
    let scale = length(normal * vec2f(1.0, 1.75));
    let face = select(-1.0, 1.0, normal.y > 0.0);
    let taper = 1.0 - smoothstep(0.29, 1.0, abs(t));
    var line = ice_stroke(side * face / scale, taper);

    // Project the two offshoots in their own directions. Their roots
    // follow the turns of the long split, without running parallel to it.
    let turn = select(-1.0, 1.0, rand.z < 0.5);
    let branch = vec2f(s + span * (0.08 + rand.w * 0.34), side * turn);
    let arm = normalize(vec2f(0.13 + rand.x, 0.91));
    let u = dot(branch, arm) / span;
    let reach = 0.37 + 0.56 * fract(seed * 86.71);
    if (u > 0.0 && u < reach) {
        let bend_at = 0.14 + 0.19 * rand.y;
        let d = dot(branch, vec2f(-arm.y, arm.x))
            + span * 0.33 * max(0.0, u - bend_at);
        let tip = 0.94 * (1.0 - smoothstep(0.14, reach, u));
        line = max(line, ice_stroke(d * face * turn / 1.4, tip));
    }
    let spur = vec2f(span * rand.y * 0.46 - s, -side * turn);
    let v = dot(spur, vec2f(0.54, 0.84)) / span;
    let short_reach = fract(seed * 126.7) * 0.65;
    if (v > 0.0 && v < short_reach) {
        let d = dot(spur, vec2f(-0.84, 0.54)) - span * 0.32 * max(0.0, v - 0.18);
        let tip = 0.81 * (1.0 - smoothstep(0.0, short_reach, v));
        line = max(line, ice_stroke(-d * face * turn / 1.26, tip));
    }
    return line;
}

// Scatter long, isolated hairlines across weak patches. The jitter and
// the cut together fit within one grid step of their anchor, so the
// four corners suffice even when a split runs through several tiles.
fn ice_hairlines(p: vec2f) -> vec2f {
    let step_px = vec2f(204.0, 117.0);
    let grid = floor(p / step_px);
    var line = vec2f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let point = grid + vec2f(f32(i & 1u), f32(i >> 1u));
        let seed = ice_hash(point);
        let jitter = (fract(seed * vec2f(274.35, 77.9)) - 0.5) * 0.55;
        let span = 78.0 + 62.0 * fract(seed * 22.3);
        let delta = p - (point + jitter) * step_px;
        line = max(line, ice_fissure(delta, seed, span));
    }
    return line;
}

// The middle shade of a cracked tile should still look like the
// surrounding ice. Only the facets change its brightness.
fn ice_relief(sheet: vec3f, art: vec3f) -> vec3f {
    let neutral = vec3f(148.0, 188.0, 212.0) / 255.0;
    let relief = dot(art - neutral, vec3f(0.2, 0.65, 0.15));
    let facet = min(relief, 0.0) * 0.84 + max(relief, 0.0) * 0.58;
    return sheet + vec3f(facet);
}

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

// A few slanted fracture planes cut each slab. The packed fragments
// around them are bluer than the flat, frost-covered faces.
fn ice_fragments(
    p: vec2f, depth: f32, chips: f32, fleck: f32, water: vec3f,
    snow_uv: vec2f, local: vec2f,
) -> vec3f {
    if (depth < -0.038) { return water; }
    let q = (p + vec2f(chips * 2.1 + fleck, fleck * 0.74 - chips * 1.3)) / vec2f(10.5, 6.4);
    var plate = -1.0;
    var cut = 0.0;
    var slope = 0.0;
    var shade = 0.0;
    // A shard stays within one grid step of its anchor, including
    // jitter. Both banks evaluate the same four sites in map space.
    for (var i = 0u; i < 4u; i++) {
        let grid = floor(q) + vec2f(f32(i & 1u), f32(i >> 1u));
        let seed = ice_hash(grid);
        let jitter = fract(seed * vec2f(319.8, 127.3)) - 0.5;
        let v = q - grid - jitter * 0.67;
        let r = fract(seed * vec4f(71.41, 227.31, 43.74, 391.67));
        let u = vec2f(v.x + v.y * (r.y - 0.5) * 0.81, v.y + v.x * (r.z - 0.5) * 1.32);
        let along = select(u.x, -u.x, r.w > 0.5);
        let sides = max(abs(along), abs(u.y) * (1.12 + 0.66 * r.y));
        let ends = max(along + 0.92 * u.y, -0.82 * along - 1.16 * u.y + 0.09);
        // Blend the silhouette before shading so the tips wear down
        // while the lit cuts and the blue underside stay distinct.
        let fractured = 0.285 + 0.307 * r.x - max(sides, ends);
        let extent = max(abs(v.x), abs(v.y));
        let worn = 0.23 + 0.35 * r.x - extent - 0.37 * min(abs(v.x), abs(v.y));
        let face = min(mix(fractured, worn, 0.5), 0.57 - extent);
        if (face > plate) {
            plate = face;
            cut = along - 0.59 * u.y + (r.w - 0.5) * 0.72;
            slope = u.y + 0.34 * v.x;
            shade = (r.z - 0.5) * 0.109;
        }
    }
    let grain = ice_hash(floor(p)) - 0.5;
    let facet = min(plate, depth * 4.6) + grain * 0.059;
    // A band of small chips joins the plates to the bank, with pockets
    // of open water between groups. Avoid a uniform dark outline.
    let grit = ice_noise((p + vec2f(p.y * 0.44, 0.0)) / vec2f(2.9, 1.85)) - 0.5;
    let rubble = min(depth * 3.3, plate + 0.21) + grit * 0.29 + grain * 0.143;
    let crushed = vec3f(0.37, 0.51, 0.68) + vec3f(grit * 0.38 + grain * 0.21);
    let bed = mix(water, crushed, smoothstep(-0.062, 0.134, rubble) * 0.86);
    if (facet < -0.09) { return bed; }

    // Pale horizontal faces, a narrow lit cut and a blue underside.
    let frost = ice_terrain(snow_uv, local, vec3f(0.863, 0.91, 0.945));
    let split = 0.062 * smoothstep(-0.045, 0.035, cut) - 0.035;
    let top = mix(vec3f(0.687, 0.777, 0.877), frost, 0.42)
        + vec3f(shade + split + grain * 0.067 + fleck * 0.076);
    let bevel = 1.0 - smoothstep(0.005, 0.14, facet);
    let side = mix(vec3f(0.36, 0.49, 0.67), top + vec3f(0.075), smoothstep(-0.12, 0.27, -slope));
    return mix(bed, mix(top, side, bevel), smoothstep(-0.09, 0.022, facet));
}

// Both the sheet and the faces of the floes use the snow theater's icy
// ground. At low zoom fade its fine grain towards the same pale blue.
fn ice_face(icy_uv: vec2f, local: vec2f, grain_scale: f32) -> vec3f {
    let pale = vec3f(0.805, 0.860, 0.935);
    let icy = ice_terrain(icy_uv, local, pale);
    return mix(pale, icy, 0.43 + 0.51 * grain_scale) + vec3f(0.016, 0.009, 0.005);
}

// Recover the distance across a straight edge from the two halves of its
// quadratic blend. Keep a little open water beyond the last floating ice.
fn ice_shelf(
    p: vec2f, wet: f32, mid: f32, chips: f32, fleck: f32,
    sea: vec3f, icy_uv: vec2f, local: vec2f, grain_scale: f32, cluster: f32,
) -> vec3f {
    let shore = sign(wet - 0.5) * (1.0 - sqrt(max(0.0, 1.0 - abs(2.0 * wet - 1.0))));
    if (shore >= 0.93) { return sea; }
    let grain = (ice_hash(floor(p)) - 0.5) * grain_scale;
    let reach = shore + mid * 0.17 + chips * 0.14 + fleck * 0.061;
    let drift = vec2f(p.x - 0.38 * p.y, p.y + 0.08 * p.x);
    let slab = ice_plate((drift + vec2f(mid * 5.2 + fleck, chips * 2.1)) / vec2f(43.0, 24.0));

    // Cut back the corners and separate the floes from the unbroken sheet.
    // Offset each one across the band so the dark gaps vary in width.
    let v = abs(slab.offset);
    let corner = max(v.x + 0.34 * v.y, v.y + 0.42 * v.x);
    // Some pieces have split right through, leaving a smaller island
    // in a patch of crushed ice.
    let split = smoothstep(0.58, 0.87, fract(slab.tint * 147.28));
    let size = 0.36 + 0.64 * smoothstep(0.09, 0.70, cluster + 0.33 * (slab.tint - 0.5));
    let radius = (0.45 + 0.21 * slab.tint - 0.29 * split) * size;
    let centre = 0.025 + 0.32 * fract(slab.tint * 37.05);
    let across = (0.31 + 0.22 * slab.tint - 0.16 * split) * size - abs(reach - centre);
    let edge = min(slab.margin - 0.105, radius - corner);
    let rim = min(edge, across * 0.68) + fleck * 0.056 + grain * 0.039;
    let face = ice_face(icy_uv, local, grain_scale)
        + vec3f(0.009 + (slab.tint - 0.5) * 0.044 + fleck * 0.031);
    let wash = 1.0 - smoothstep(0.41 + 0.29 * cluster, 0.67 + 0.26 * cluster, shore);
    if (rim > 0.065) { return mix(sea, face, wash); }

    // White-blue ice just below the surface, showing through a thin layer
    // of chips. Break it up before it fades to the map's own deep water.
    let grit = ice_noise(drift / vec2f(2.6, 1.8)) - 0.5;
    let haze = smoothstep(-0.29, 0.37, chips * 0.52 + fleck * 0.41 + grit * 0.72 + grain * 0.44);
    let blue = vec3f(0.242, 0.423, 0.697);
    let milk = mix(blue, vec3f(0.498, 0.674, 0.859), haze);
    let pool = mix(milk, sea, smoothstep(-0.24, 0.28 + 0.32 * cluster,
        reach - 0.20 * chips - 0.12 * grit));
    let depth = 0.055 + 0.20 * cluster - 0.56 * reach + 0.10 * chips + 0.06 * mid;
    let pieces = ice_fragments(p * 1.19, depth, chips, fleck, pool, icy_uv, local);
    let glints = smoothstep(0.20, 0.40, grain * 0.58 + grit * 0.69 + fleck * 0.20)
        * smoothstep(-0.036, 0.11, depth) * grain_scale * (0.30 + 0.35 * cluster);
    let rubble = mix(mix(pool, pieces, 0.27 + 0.29 * cluster), face + vec3f(0.054), glints);
    let light = 1.0 - smoothstep(-0.23, 0.17, slab.offset.y + 0.32 * slab.offset.x);
    let bevel = mix(blue, face + vec3f(0.082), light);
    let floe = mix(bevel, face, smoothstep(-0.004, 0.065, rim));
    return mix(sea, mix(rubble, floe, smoothstep(-0.054, 0.001, rim)), wash);
}

fn frozen_lake(
    art: vec3f, packed_mask: u32, coast_flags: u32, snow: vec4f,
    origin: vec2f, local: vec2f, ice_uvs: vec4f, icy_uv: vec2f,
) -> vec3f {
    let coast_mask = coast_flags & 511u;
    let map_picture = (coast_flags & 512u) != 0u;
    // Fracture without a sheet denotes new ice. Restore its coverage
    // for the waterline, keeping the ordinary crack art separate.
    let fragile = (packed_mask >> 18u) & 511u;
    let thin = fragile & ~packed_mask;
    let cracks = fragile & packed_mask;
    let small_break = (packed_mask & 0x80000000u) != 0u;
    let mask = (packed_mask & 0x7fffffffu) | thin;
    let p = origin + local;
    let delta = local - vec2f(30.0, 15.0);
    let uv = clamp(vec2f(delta.x, -delta.x) / 60.0 + vec2f(local.y / 30.0),
        vec2f(0.0), vec2f(1.0));
    let x = ice_weights(uv.x);
    let y = ice_weights(uv.y);
    let cover = ice_tile_weight(mask, x, y);
    let channel = ice_uvs.z >= 0.0 && !small_break;
    let opening = (mask & (16u << 9u)) != 0u;
    // Keep the painted fracture and floes, but show the normal theater's
    // water through the dark part of the mask, even in a single-cell hole.
    let value = dot(art, vec3f(0.2, 0.65, 0.15));
    let sea = ice_terrain(ice_uvs.zw, local, art);
    let base = select(art, mix(sea, art, smoothstep(0.32, 0.40, value)), opening);
    if (cover < 0.002 && !channel) { return base; }
    let water = ice_tile_weight(mask >> 9u, x, y);
    // Confine dark undercuts to open tiles so a stray shadow on a
    // neighbouring solid tile cannot show through beyond the lip.
    let lake = opening || (mask & 16u) != 0u;
    if (!lake && water >= 0.25 && coast_mask == 0u) { return base; }

    // A continuous ragged lip, with occasional groups of loose facets
    // farther out. Both follow the same map-space grain across diamonds.
    let mid = ice_noise(p / vec2f(31.0, 19.0)) - 0.5;
    let chips = ice_noise(p / vec2f(12.0, 7.0)) - 0.5;
    let fleck = ice_noise(p / vec2f(4.0, 3.0)) - 0.5;
    let bank = mix(mix(snow.x, snow.y, uv.x), mix(snow.z, snow.w, uv.x), uv.y);

    let grain_scale = smoothstep(0.26, 0.92, camera.zoom);
    // Follow the permanent sea through the last shared corner. Fade
    // according to the ice under the dry shore art on the other side,
    // so the edge cannot terminate along the diagonal of a shore tile.
    var shelf_mix = 0.0;
    var floes = sea;
    if (coast_mask != 0u) {
        let coast = ice_tile_weight(coast_mask, x, y);
        let contact = select(smoothstep(0.002, 0.19, cover), 1.0, lake);
        let lip = coast * (1.0 + 0.49 * chips + 0.33 * fleck + 0.25 * mid);
        // Floes gather in pockets. In the stretches between them, deep
        // water comes close to the sheet and only a thin blue lip remains.
        let pocket = ice_noise(p / vec2f(85.0, 52.0)) + 0.29 * mid + 0.10 * chips;
        let cluster = smoothstep(0.24, 0.73, pocket);
        let width = max(cluster, smoothstep(0.50, 0.91, bank));
        shelf_mix = smoothstep(mix(0.100, 0.027, width), mix(0.370, 0.167, width), lip) * contact
            * (1.0 - smoothstep(0.035, 0.32, water - coast));
        if (shelf_mix > 0.0) {
            floes = ice_shelf(p, water, mid, chips, fleck, sea, icy_uv, local, grain_scale, cluster);
            if (shelf_mix >= 1.0) { return floes; }
        }
    }
    if ((!lake && water >= 0.25) || (!channel && opening && value <= 0.32)) {
        return mix(base, floes, shelf_mix);
    }

    // Look for three wet neighbours sharing a vertex with this tile.
    // The four possible 2x2 blocks start at bits 0, 1, 3 and 4 of
    // the 3x3 mask. Leave straight banks and land transitions alone.
    let wet = (mask >> 9u) & 511u;
    let filled = wet | 16u;
    let pairs = filled & (filled >> 1u);
    let counts = ice_bit_count(vec4u(wet & 0xAAu, wet & 0x28u, 0u, 0u));
    let sides = counts.x;
    let corner = (pairs & (pairs >> 3u) & 0x1bu) != 0u
        && sides != 3u && all(snow == vec4f(0.0));
    // Two adjacent exits and water on the opposite diagonal form
    // the repeating bends of a narrow cut. The solid tips have a
    // water underlay only where the cut continues on both sides.
    let diagonal = (wet & 0x101u) == 0x101u || (wet & 0x44u) == 0x44u;
    let bend = diagonal && sides == 2u && counts.y == 1u;
    let lane = channel && (!opening || (bend && !corner && all(snow == vec4f(0.0))));
    var bank_rim = 0.0;
    var edge = 1.0;
    var below = base;
    if (lane && cover < 0.56) {
        // Let the same contour cut through the tips from both sides.
        // Keep clear water between groups of detached ice.
        let shore = cover + mid * 0.122 + chips * 0.164 + fleck * 0.091;
        edge = smoothstep(0.352, 0.415, shore);
        if (edge < 1.0) {
            let cluster = ice_noise(p / vec2f(21.0, 13.0)) + chips * 0.16;
            let reach = 0.145 * smoothstep(0.41, 0.76, cluster);
            let depth = cover - 0.329 + reach + chips * 0.077 + fleck * 0.055;
            below = ice_fragments(p, depth, chips, fleck, sea, ice_uvs.xy, local);
            if (edge == 0.0) { return mix(below, floes, shelf_mix); }
        }
    } else if (channel && (cover < 0.5 || bank > 0.20 || corner)) {
        // Keep the facets of a larger piece together. Smaller grain can
        // chip the bank without cutting every loose floe into specks.
        let cluster = ice_noise(p / vec2f(18.0, 11.0)) + mid * 0.16 + chips * 0.13;
        let loose = smoothstep(0.552, 0.655, cluster) * 0.96;
        let roughness = mid * 0.16 + chips * 0.20 + fleck * 0.075;

        if (corner) {
            // Adjacent corners can use identical painted floes.
            // Vary whole groups in map space and fade their shadows
            // into the ice where they meet the opposite face.
            let scatter = ice_noise(p / vec2f(50.0, 29.0)) - mid * 0.36;
            let pieces = loose * smoothstep(0.426, 0.632, scatter);
            let shelf = smoothstep(0.214, 0.306, cover + roughness * 0.55);
            edge = max(shelf, pieces);
            bank_rim = smoothstep(0.247, 0.365, cover) * 0.93;
        } else if (sides <= 2u) {
            // The two banks of a single lane give a combined quarter
            // of the weight at its centre. Leave a clear strip there.
            let lip = smoothstep(0.302, 0.398, cover + roughness * 0.52);
            edge = max(lip, loose) * smoothstep(0.25, 0.329, cover);
        } else {
            edge = max(smoothstep(0.163, 0.28, cover + roughness), loose);
        }

        // Each group is the four cells sharing one vertex. Three wet
        // cells leave a point of snow or ice sticking into the channel.
        // Blend across the shared corners so both banks round the turn
        // together without narrowing the straight run beyond it.
        if (bank > 0.20) {
            let groups = vec4u(wet) & vec4u(0x1bu, 0x36u, 0xd8u, 0x1b0u);
            let turns = select(vec4f(0.0), vec4f(1.0), ice_bit_count(groups) == vec4u(3u));
            let turn = mix(mix(turns.x, turns.y, uv.x), mix(turns.z, turns.w, uv.x), uv.y);
            let contact = smoothstep(0.20, 0.43, bank) * smoothstep(0.045, 0.44, turn);
            let line = mix(0.351, 0.240, smoothstep(0.115, 0.86, turn));
            let face = smoothstep(-0.028, 0.028, cover - line + roughness * 0.414 + fleck * 0.044);
            let nearby_chips = loose * smoothstep(line - 0.096, line + 0.002, cover);
            edge = mix(edge, max(face, nearby_chips), contact);
            bank_rim = contact * smoothstep(0.0, 0.3, face);
        }
        if (edge < 1.0) {
            below = sea;
            if (edge == 0.0) { return mix(below, floes, shelf_mix); }
        }
    }
    // The new pieces have their own shading. Keeping even a partial
    // shadow from the painted tile leaves dots behind the new bank.
    let painted_opening = opening && !lane;
    if (painted_opening && value <= 0.32 && bank_rim == 0.0) {
        return mix(mix(below, base, edge), floes, shelf_mix);
    }
    let surface = select(cover, cover + water, lake);
    let near_water = smoothstep(0.002, 0.10, water);

    // Keep the directions of the drift and the snow grain independent.
    let grain = ice_hash(floor(p)) - 0.5;
    let wind = vec2f(p.x - 0.42 * p.y, p.y + 0.32 * p.x);
    let coarse = ice_noise(wind / vec2f(113.0, 69.0));
    let drift = wind + vec2f(mid * 12.0, coarse * 32.0 + mid * 8.0 + fleck * 1.8);
    let cloud = ice_noise(drift / vec2f(78.0, 25.0));
    let wisp = ice_noise(drift / vec2f(34.0, 6.5)) - 0.5;
    let rime = ice_noise(drift / vec2f(9.0, 2.1)) - 0.5;

    // The wind clears small areas of frost on the same icy base. Snow
    // banks and drifts still take their colour from the plain snow tiles.
    let snow_scale = mix(0.67, 1.0, grain_scale);
    let crystals = grain * 0.19 + fleck * 0.09 + rime * 0.06;
    let frost = vec3f(222.0, 232.0, 241.0) / 255.0;
    let snow_art = ice_terrain(ice_uvs.xy, local, frost + vec3f(crystals * 0.72));
    let crust = mix(frost, snow_art, snow_scale);
    let deposits = ice_noise((p + vec2f(29.0 * mid, 13.0 * wisp)) / vec2f(125.0, 63.0));
    let icy_ground = ice_face(icy_uv, local, grain_scale);
    var sheet = icy_ground;

    // Scoured stretches run almost to land. Elsewhere the same deposits
    // that cover the bank break up into granular tongues on the ice.
    let deposit = smoothstep(0.20, 0.83, deposits * 0.68 + cloud * 0.32 + mid * 0.22);
    let shelter = smoothstep(0.0, 0.43, bank);
    let sweep = (deposit - 0.5) * 0.80 + mid * 0.36 + wisp * 0.18 + chips * 0.25;
    let scatter = (fleck * 0.23 + grain * 0.33 + rime * 0.10) * snow_scale;
    let bank_depth = bank * 0.83 + (sweep + scatter) * smoothstep(0.0, 0.24, bank);
    let land = 1.0 - smoothstep(0.29, 0.69, cover + water);
    let powder = max(land, smoothstep(0.35, 0.84, bank_depth));
    let fringe = smoothstep(0.17, 0.55, bank_depth) * (1.0 - powder);
    sheet -= vec3f(0.027, 0.021, 0.010) * fringe;
    let bank_snow = crust + (crust - frost) * 0.33 - vec3f(0.045, 0.031, 0.016) * (1.0 - deposit);
    sheet = mix(sheet, bank_snow, powder);

    // Blend the whole damaged patch once, including the fragments on
    // adjacent tiles. Keep its edge soft against snow and open water.
    var damage = 0.0;
    if (cracks != 0u && (mask & 16u) != 0u) {
        let stress = ice_tile_weight(cracks, x, y);
        let spread = smoothstep(0.024, 0.37, stress * (1.0 + 0.32 * chips + 0.13 * fleck));
        let sides = (vec4u(mask) >> vec4u(3, 5, 1, 7)) & vec4u(1);
        let extent = vec4f(uv.x, 1.0 - uv.x, uv.y, 1.0 - uv.y) + vec4f(sides);
        let margin = min(min(extent.x, extent.y), min(extent.z, extent.w));
        let feather = smoothstep(0.0, 0.32, margin * (1.0 + 0.55 * chips + 0.3 * fleck));
        damage = spread * feather * smoothstep(0.24, 0.66, cover) * (1.0 - powder * 0.62);
    }

    let exposed = smoothstep(0.49, 0.92, surface) * (1.0 - powder);
    if (exposed > 0.0) {
        // Carry the same surface under the fracture art. Only the broken
        // lip turns white, so exposing water cannot leave a ring of snow.
        let broken_lip = smoothstep(0.39, 0.75, water + chips * 0.08 + fleck * 0.04);
        let bare = exposed * (1.0 - shelter) * (1.0 - broken_lip);
        if (bare > 0.0) {
            // Follow the drifts across tiles. Keep the original lip and
            // fracture art clear of the extra grain and deeper colour.
            let solid = ice_tile_weight(mask & ~fragile, x, y);
            let interior = smoothstep(0.76, 0.99, solid * bare) * (1.0 - near_water);
            let density = cloud * 0.52 + coarse * 0.19 + deposits * 0.29
                + mid * 0.21 + wisp * 0.096 + fleck * 0.058;
            let scoured = 1.0 - smoothstep(0.18, 0.38, density);

            // Let clusters of icy snow break through the fine plain snow.
            // The wind-cleared patches keep a smoother, glassy surface.
            let clusters = smoothstep(-0.23, 0.23, mid * 0.80 + chips * 0.39
                + fleck * 0.12 + (deposit - 0.5) * 0.26);
            let grain_mix = (0.14 + 0.76 * clusters) * (1.0 - 0.77 * scoured) * interior;
            let fine = mix(crust, icy_ground, grain_mix) - vec3f(0.056, 0.044, 0.017);
            let clear = 1.0 - deposit;
            let blue = mix(vec3f(0.719, 0.809, 0.856), vec3f(0.236, 0.545, 0.648), clear);
            let glass = (vec3f(0.065, 0.365, 0.600) - frost) * (0.22 * scoured * interior);
            sheet = mix(sheet, fine + (blue - frost) * 0.08 + glass, 0.89 * bare);

            // Clear ice reflects a soft patch of sky with a few short,
            // brighter facets. Both stay fixed to the map as the view moves.
            let plane = vec2f(p.x - p.y * 0.28, p.y + p.x * 0.21);
            let sky = ice_noise(plane / vec2f(74.0, 15.0));
            let gleam = smoothstep(0.48, 0.90, sky + mid * 0.19 + wisp * 0.14);
            let facet = plane + vec2f(13.0 * coarse, 2.2 * mid + 0.88 * chips);
            let glint = ice_noise(facet / vec2f(22.0, 2.4));
            let flash = smoothstep(0.64, 0.91, glint + fleck * 0.09) * grain_scale;
            let reflection = gleam * (0.19 + 0.36 * flash) * (0.40 + 0.60 * clear);
            let shine = (reflection + 0.14 * ice_air(p) * grain_scale)
                * bare * (1.0 - max(damage, near_water));
            sheet = mix(sheet, vec3f(0.957, 0.987, 1.0), shine);
        }

        // A wider sweep of frost survives the overview's downsampling.
        // Colour follows the same corners on both sides of a tile boundary.
        if (map_picture) {
            let basin = ice_noise((p + vec2f(23.0 * mid, 12.0 * wisp)) / vec2f(174.0, 95.0));
            let powder_edge = bank * (1.0 + (basin - 0.5) * 0.78 + mid * 0.42 + chips * 0.22);
            let field = 1.0 - smoothstep(0.01, 0.64, powder_edge);
            let frost_depth = smoothstep(0.22, 0.77,
                basin * 0.53 + deposits * 0.24 + cloud * 0.17 + coarse * 0.06 + mid * 0.10);
            let tint = mix(vec3f(0.396, 0.714, 0.842), vec3f(0.749, 0.916, 0.961), frost_depth);
            // A pale broken rim catches the light on the ice side of the
            // cut. The water and detached pieces keep their own shading.
            let lip = smoothstep(0.012, 0.22, water * (1.0 + chips * 0.8 + mid * 0.55));
            let rim = mix(tint, vec3f(0.968, 0.989, 1.0), lip * (0.76 + 0.24 * cloud));
            sheet = mix(sheet, rim, 0.77 * exposed * field * (1.0 - damage));
        }

        // Thin ice shows darker blue runs with a few pale stress lines
        // before a vehicle crosses. The simulation supplies the corners.
        let weak = mask >> 27u;
        if (weak != 0u) {
            let corners = vec4f((vec4u(weak) >> vec4u(0, 1, 2, 3)) & vec4u(1));
            let weight = mix(mix(corners.x, corners.y, uv.x), mix(corners.z, corners.w, uv.x), uv.y);
            let thin = smoothstep(0.18, 0.80, weight + chips * 0.20 + fleck * 0.10) * exposed;
            sheet -= vec3f(0.088, 0.061, 0.022) * thin;
            let warning = thin * (1.0 - max(damage, near_water)) * grain_scale;
            if (warning > 0.0) {
                let hairline = ice_hairlines(p) * warning * (0.88 + grain * 0.24 + mid * 0.25);
                sheet = mix(sheet, frost, hairline.y * 0.54);
                sheet = mix(sheet, vec3f(0.26, 0.43, 0.56), hairline.x * 0.28);
            }
        }
    }

    // A translucent blue skin with pale stress seams shows where a cut
    // has just sealed. Interpolate the live neighbours across the whole
    // cut, and let frost drift over the margins as on older ice.
    if (thin != 0u && lake) {
        let coverage = ice_tile_weight(thin, x, y);
        let skin = smoothstep(0.04, 0.66, coverage * (1.0 + 0.28 * chips + 0.17 * fleck))
            * smoothstep(0.24, 0.64, cover) * (1.0 - powder * 0.78);
        if (skin > 0.0) {
            let clear = vec3f(0.20, 0.44, 0.58) + vec3f(0.10 * mid + 0.08 * chips + 0.06 * rime);
            let frost_line = ice_hairlines(p + vec2f(51.0, 23.0));
            let film = mix(sheet, clear, 0.58 + 0.16 * wisp);
            let veins = frost_line.x * 0.38 + frost_line.y * 0.16;
            sheet = mix(sheet, mix(film, crust, veins), skin);
        }
    }

    // Keep the chips tight to the waterline. A tank's trail of
    // cracked ice can extend farther, independently of the opening.
    let lip = smoothstep(0.38, 0.57, water) * select(1.0, 0.10, corner && !opening);
    let relief = select(mix(max(damage, lip), 0.105, bank_rim), damage, lane);
    if (relief > 0.0) {
        sheet = mix(sheet, ice_relief(sheet, base), relief);
    }

    let ice = select(1.0, max(bank_rim, smoothstep(0.32, 0.54, value)), painted_opening);
    let opacity = smoothstep(0.002, 0.235, surface + (chips + fleck) * min(0.115, surface * 0.8));
    let rim = mix(base, clamp(sheet, vec3f(0.0), vec3f(1.0)), opacity * ice);
    return mix(mix(below, rim, edge), floes, shelf_mix);
}
