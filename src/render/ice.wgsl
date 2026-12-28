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

// The exposed sheet mixes in deeper colour from the ice underneath.
const ICE_BOLD_MIX: f32 = 0.20;

// Refrozen plates vary the tint without outlining their boundaries.
fn ice_plate_tint(q: vec2f) -> f32 {
    let pos = floor(q);
    let uv = fract(q);
    var nearest = 8.0;
    var tint = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let step_xy = vec2f(f32(x), f32(y));
            let seed = ice_hash(pos + step_xy);
            let jitter = fract(seed * vec2f(137.17, 471.83));
            let rel = step_xy + vec2f(0.105) + 0.79 * jitter - uv;
            let d = dot(rel, rel);
            if (d < nearest) {
                nearest = d;
                tint = seed;
            }
        }
    }
    return tint;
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

fn ice_refrozen(
    p: vec2f, coarse: f32, cloud: f32, mid: f32, chips: f32,
    wisp: f32, fleck: f32, grain_scale: f32,
) -> vec3f {
    let warp = vec2f(coarse * 23.0 + mid * 11.0, cloud * 12.0 + chips * 3.0);
    let tint = ice_plate_tint((p + warp) / vec2f(59.0, 35.0));
    let density = cloud * 0.52 + coarse * 0.19 + tint * 0.29
        + mid * 0.21 + wisp * 0.096 + fleck * 0.058;
    let old = smoothstep(0.30, 0.73, density);
    let clear = 1.0 - smoothstep(0.23, 0.495, density);
    var sheet = mix(vec3f(0.392, 0.611, 0.70), vec3f(0.719, 0.809, 0.856), old);
    sheet = mix(sheet, vec3f(0.236, 0.545, 0.648), clear * 0.79);
    sheet += vec3f((coarse - 0.5) * 0.08 + mid * 0.071 + wisp * 0.04);

    let air = ice_air(p);
    sheet = mix(sheet, vec3f(0.92, 0.986, 1.0), air * grain_scale);
    return sheet;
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

// Broad patches of packed snow, with shorter broken ridges on top.
fn ice_snow_depth(flow: vec2f) -> f32 {
    let body = vec2f(flow.x + 0.49 * flow.y, flow.y - 0.10 * flow.x);
    let grooves = vec2f(flow.x - 0.61 * flow.y, flow.y + 0.07 * flow.x);
    return ice_noise(body / vec2f(62.0, 22.0)) * 0.68
        + ice_noise(grooves / vec2f(24.0, 8.5)) * 0.32;
}

fn frozen_lake(base: vec3f, mask: u32, snow: vec4f, origin: vec2f, local: vec2f, ice_uvs: vec4f) -> vec3f {
    let p = origin + local;
    let delta = local - vec2f(30.0, 15.0);
    let uv = clamp(vec2f(delta.x, -delta.x) / 60.0 + vec2f(local.y / 30.0),
        vec2f(0.0), vec2f(1.0));
    let x = ice_weights(uv.x);
    let y = ice_weights(uv.y);
    let sheet_weight = ice_tile_weight(mask, x, y);
    let channel = ice_uvs.z >= 0.0;
    if (sheet_weight < 0.002 && !channel) { return base; }
    let water = ice_tile_weight(mask >> 9u, x, y);
    let cover = select(sheet_weight, 1.0 - water, channel);
    // Confine dark undercuts to open tiles so a stray shadow on a
    // neighbouring solid tile cannot show through beyond the lip.
    let opening = (mask & (16u << 9u)) != 0u;
    let lake = opening || (mask & 16u) != 0u;
    let value = dot(base, vec3f(0.2, 0.65, 0.15));
    if ((!channel && opening && value <= 0.32) || (!lake && water >= 0.25)) { return base; }

    // A continuous ragged lip, with occasional groups of loose facets
    // farther out. Both follow the same map-space grain across diamonds.
    let mid = ice_noise(p / vec2f(31.0, 19.0)) - 0.5;
    let chips = ice_noise(p / vec2f(12.0, 7.0)) - 0.5;
    let fleck = ice_noise(p / vec2f(4.0, 3.0)) - 0.5;
    var edge = 1.0;
    var below = base;
    var bank_ice = 0.0;
    if (channel && cover < 0.5) {
        // Keep the facets of a larger piece together. Smaller grain can
        // chip the bank without cutting every loose floe into specks.
        let cluster = ice_noise(p / vec2f(18.0, 11.0)) + mid * 0.16 + chips * 0.13;
        let loose = smoothstep(0.552, 0.655, cluster) * 0.96;
        let roughness = mid * 0.16 + chips * 0.20 + fleck * 0.075;
        edge = max(smoothstep(0.163, 0.28, cover + roughness), loose);

        // Only two sides connect along a single lane. The two banks
        // contribute a combined quarter of the weight at its centre.
        // Keep a clear strip there, including around a bend.
        if (countOneBits((mask >> 9u) & 0xAAu) <= 2u) {
            let lip = smoothstep(0.302, 0.398, cover + roughness * 0.52);
            edge = max(lip, loose) * smoothstep(0.25, 0.329, cover);
        }
    }
    // Where the channel meets land, carry snow a few pixels past the
    // projecting corners. Use the continuous dry-land weight, even
    // where the tile artwork has dark water right up to its boundary.
    if (channel) {
        let dry = cover - sheet_weight;
        let shore = dry - 0.42 * sheet_weight;
        if (shore > 0.0) {
            let contact = smoothstep(0.0, 0.115, shore);
            let line = shore + mid * 0.078 + chips * 0.124 + fleck * 0.074;
            let snow_lip = smoothstep(0.132, 0.224, line);
            edge = mix(edge, max(snow_lip, edge * 0.22), contact);
            bank_ice = contact * smoothstep(0.02, 0.31, snow_lip);
        }
        if (edge < 1.0) {
            below = ice_terrain(ice_uvs.zw, local, base);
            if (edge == 0.0) { return below; }
        }
    }
    // Let the shadow of each floe disappear with its bright face.
    if (opening && value <= 0.32 && bank_ice == 0.0) { return mix(below, base, edge); }
    let surface = select(cover, cover + water, lake);
    let near_water = smoothstep(0.002, 0.10, water);
    let bank = mix(mix(snow.x, snow.y, uv.x), mix(snow.z, snow.w, uv.x), uv.y);

    // Keep the directions of the drift and the snow grain independent.
    let grain = ice_hash(floor(p)) - 0.5;
    let wind = vec2f(p.x - 0.42 * p.y, p.y + 0.32 * p.x);
    let coarse = ice_noise(wind / vec2f(113.0, 69.0));
    let drift = wind + vec2f(mid * 12.0, coarse * 32.0 + mid * 8.0 + fleck * 1.8);
    let cloud = ice_noise(drift / vec2f(78.0, 25.0));
    let wisp = ice_noise(drift / vec2f(34.0, 6.5)) - 0.5;
    let rime = ice_noise(drift / vec2f(9.0, 2.1)) - 0.5;

    // Keep the snow atlas grain at map zoom, even when the fine
    // scratches and bubbles are too small to resolve.
    let grain_scale = smoothstep(0.26, 0.92, camera.zoom);
    let snow_scale = mix(0.67, 1.0, grain_scale);
    let crystals = grain * 0.19 + fleck * 0.09 + rime * 0.06;
    let cold = vec3f(170.0, 193.0, 208.0) / 255.0;
    let pale = vec3f(204.0, 218.0, 230.0) / 255.0;
    let frost = vec3f(222.0, 232.0, 241.0) / 255.0;
    let snow_art = ice_terrain(ice_uvs.xy, local, frost + vec3f(crystals * 0.72));
    let crust = mix(frost, snow_art, snow_scale);
    let deposits = ice_noise((p + vec2f(29.0 * mid, 13.0 * wisp)) / vec2f(125.0, 63.0));
    let swath = cloud * 0.26 + coarse * 0.42 + deposits * 0.32 + mid * 0.08 + wisp * 0.04;
    let mottling = grain * 0.39 + fleck * 0.20 + rime * 0.12;
    let shade = clamp(swath + 0.04 + mottling * snow_scale, 0.0, 1.0);
    let tone = mix(shade, floor(shade * 5.0 + 0.5) / 5.0, snow_scale);
    var sheet = mix(cold, pale, tone) + (crust - frost) * 0.92;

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
    let cracks = (mask >> 18u) & 511u;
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

    // Expose the deeper ice in wind-scoured runs. Banks keep their own
    // snow texture and the ridges below lie over both ice colours.
    let exposed = smoothstep(0.49, 0.92, surface) * (1.0 - powder);
    if (exposed > 0.0) {
        let bold = ice_refrozen(p, coarse, cloud, mid, chips, wisp, fleck, grain_scale);
        sheet = mix(sheet, bold, ICE_BOLD_MIX * exposed);

        // Thin ice shows darker blue runs with a few pale stress lines
        // before a vehicle crosses. The simulation supplies the corners.
        let weak = mask >> 27u;
        if (weak != 0u) {
            let corners = vec4f((vec4u(weak) >> vec4u(0, 1, 2, 3)) & vec4u(1));
            let weight = mix(mix(corners.x, corners.y, uv.x), mix(corners.z, corners.w, uv.x), uv.y);
            let thin = smoothstep(0.18, 0.80, weight + chips * 0.20 + fleck * 0.10) * exposed;
            sheet = mix(sheet, vec3f(0.37, 0.60, 0.72), thin * 0.37);
            let warning = thin * (1.0 - max(damage, near_water)) * grain_scale;
            if (warning > 0.0) {
                let hairline = ice_hairlines(p) * warning * (0.88 + grain * 0.24 + mid * 0.25);
                sheet = mix(sheet, frost, hairline.y * 0.54);
                sheet = mix(sheet, vec3f(0.26, 0.43, 0.56), hairline.x * 0.28);
            }
        }

        // The broad wind pattern leaves clear patches in the channel.
        // Let snow settle more thickly in the shelter of either bank.
        let scoured = (1.0 - shelter) * (1.0 - smoothstep(0.22, 0.64, swath));
        let flow = wind + vec2f(mid * 11.0 + chips * 4.0 + fleck * 1.7,
            coarse * 18.0 + mid * 7.0 + chips * 2.4 + fleck * 1.1);
        // Sample either side of the ridge for the sunlit and shaded faces.
        let step_px = vec2f(0.4, 1.45);
        let relief = vec3f(ice_snow_depth(flow),
            ice_snow_depth(flow - step_px), ice_snow_depth(flow + step_px));
        let buildup = (cloud - 0.5) * 0.16 + (coarse - 0.5) * 0.08
            + mid * 0.13 + rime * 0.09 + chips * 0.12
            + mix(-0.094, 0.04 + 0.23 * deposit, shelter) - 0.13 * scoured;
        let layer = relief + vec3f(buildup);
        let depth = layer.x + (grain * 0.19 + fleck * 0.10) * snow_scale;
        let packed = smoothstep(0.65, 0.87, depth);
        let dust = smoothstep(0.51, 0.76, depth);
        let slope = clamp((layer.z - layer.y) * 3.8, -1.0, 1.0);
        let crest = crust + vec3f(0.062, 0.055, 0.037) * slope;
        // Snow scatters the light. Clear stretches catch a broad, cool
        // reflection fixed to the ice, fading out at cracks and open water.
        let bare = exposed * (1.0 - dust) * (1.0 - shelter) * (1.0 - near_water)
            * (1.0 - damage);
        if (bare > 0.0 && (mask & 16u) != 0u) {
            let plane = vec2f(p.x - p.y * 0.56, p.y + p.x * 0.21);
            let sky = ice_noise(plane / vec2f(128.0, 24.0));
            let sheen = smoothstep(0.53, 0.86, sky + mid * 0.14 + wisp * 0.16);
            let light = vec3f(-1.0, 5.5, 12.0) + vec3f(21.0, 20.0, 16.0) * sheen;
            sheet += light * (bare / 255.0);

            // Long facets catch the sky, with thinner, broken highlights
            // at the same angle. Sample in world space so they never blink.
            let facet = vec2f(p.x - 0.3 * p.y, p.y + 0.155 * p.x);
            let reflect_dir = facet + vec2f(6.0 * mid, 4.0 * mid + 1.5 * chips + 8.0 * cloud);
            let window = ice_noise(reflect_dir / vec2f(166.0, 32.0));
            let band = ice_noise(reflect_dir / vec2f(88.0, 6.8));
            let ridge = ice_noise((facet + vec2f(78.0,0.6 * chips + 3.0 * cloud)) / vec2f(37.0, 1.55));
            let facet_light = smoothstep(0.43, 0.85, window + (band - 0.5) * 0.37);
            let stripe = smoothstep(0.53, 0.88, band + (window - 0.46) * 0.50 + fleck * 0.06);
            let glint = smoothstep(0.62, 0.91, ridge + 0.18 * (band - 0.45))
                * smoothstep(0.33, 0.76, window + 0.17 * mid) * grain_scale;
            let shine = facet_light * 0.32 + stripe * 0.30 + glint * 0.57;
            let gleam = mix(vec3f(0.871, 0.948, 0.989), vec3f(1.0), max(glint, stripe * 0.85));
            sheet = mix(sheet, gleam, min(0.92, shine * bare));
        }
        let shadow = smoothstep(0.63, 0.84, layer.y) * (1.0 - dust);
        sheet -= vec3f(0.078, 0.065, 0.043) * shadow * exposed;
        let drift_cover = mix(0.41 + deposit * 0.43, 1.0, shelter);
        sheet = mix(sheet, crest, exposed * drift_cover * (0.29 * dust + 0.53 * packed));
    }

    // Keep the chips tight to the waterline. A tank's trail of
    // cracked ice can extend farther, independently of the opening.
    let lip = smoothstep(0.38, 0.57, water);
    let relief = mix(max(damage, lip), 0.18, bank_ice);
    if (relief > 0.0) {
        sheet = mix(sheet, ice_relief(sheet, base), relief);
    }

    let ice = select(1.0, max(bank_ice, smoothstep(0.32, 0.54, value)), opening);
    let opacity = smoothstep(0.002, 0.235, surface + (chips + fleck) * min(0.115, surface * 0.8));
    let rim = mix(base, clamp(sheet, vec3f(0.0), vec3f(1.0)), opacity * ice);
    return mix(below, rim, edge);
}
