// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// VERA-only, part of HD art (`render::hd_ground`): the ground drawn from
// seamless materials laid over the whole map instead of from 60x30 tiles.
// Each tile only says which material is where (its plan). Appended to
// `zdepth_shader.wgsl`, whose fragment calls `ground_over` with the tile's
// own colour; Z, cutout and light stay the tile's.

// The tile atlas's plans, laid out as the atlas is: the weights of a tile's
// three materials, and its shade over 2. Weights that sum to less than 1
// leave the rest to the tile's own picture, or to a fourth material.
@group(2) @binding(0) var ground_plan: texture_2d<f32>;
// The materials those weights are of: layers of `ground_materials`,
// GROUND_WATER or GROUND_NONE. One texel per `ground.info.y` plan texels.
@group(2) @binding(1) var ground_ids: texture_2d<u32>;
// Seamless pictures GROUND_PERIOD world pixels wide: encoded colour, height.
@group(2) @binding(2) var ground_materials: texture_2d_array<f32>;
// The sea's slopes along x and y, its height, and slow noise for the land.
@group(2) @binding(3) var ground_waves: texture_2d<f32>;
@group(2) @binding(4) var ground_clamped: sampler;
@group(2) @binding(5) var ground_repeat: sampler;

struct GroundParams {
    // x: the shore's breath (radians); y: plan texels per id texel;
    // z: material texels per world pixel; w: wave texels per world pixel.
    info: vec4f,
    // The two wave layers' drift, in periods.
    drift: vec4f,
    deep: vec4f,
    middle: vec4f,
    shallow: vec4f,
};
@group(2) @binding(6) var<uniform> ground: GroundParams;

const GROUND_PERIOD: f32 = 512.0;
// Water whose weight is its depth, from the beach (0) to the open sea (1).
const GROUND_WATER: u32 = 254u;
// Open sea: its weight is only how much of the ground it covers.
const GROUND_SEA: u32 = 253u;
// The tile's own picture of water: waves of this strength pass over it.
const GROUND_SHALLOWS: u32 = 252u;
const GROUND_NONE: u32 = 255u;
// Added to the fourth layer when it only grains the tile's own picture.
const GROUND_GRAIN: u32 = 128u;
// `hd_ground::MIN_ZOOM`.
const GROUND_MIN_ZOOM: f32 = 0.30;

// Mip levels sharper than one texel a pixel. From 100% in, where the camera
// moves by whole pixels, the ground is read almost a level finer than a plain
// trilinear read; zoomed out less, so it does not shimmer.
fn ground_sharpen() -> f32 {
    return mix(0.45, 0.9, smoothstep(0.7, 1.0, camera.zoom));
}

// A material at `world`, from one of two places in its picture so its period
// does not show; `second` picks the place and is almost always 0 or 1.
fn ground_material(layer: u32, world: vec2f, lod: f32, second: f32) -> vec4f {
    let uv = world / GROUND_PERIOD;
    var texel = vec4f(0.0);
    if second < 0.999 {
        texel += textureSampleLevel(ground_materials, ground_repeat, uv, layer, lod) * (1.0 - second);
    }
    if second > 0.001 {
        texel += textureSampleLevel(ground_materials, ground_repeat, uv + vec2f(0.41, 0.63), layer, lod)
            * second;
    }
    return texel;
}

fn ground_wave(uv: vec2f, lod: f32) -> vec4f {
    let texel = textureSampleLevel(ground_waves, ground_repeat, uv, max(lod, 0.0));
    return (texel - vec4f(0.5)) * 6.0;
}

struct Waves {
    // How bright the sun makes the water, about 0.86, and how much sky it
    // mirrors.
    lit: f32,
    mirror: f32,
    glint: f32,
    // The two layers' heights and the slow swell, in deviations.
    heights: vec3f,
};

// The sea's surface at `world`, `calm` (0 to 1) of its waves high.
fn ground_waves_at(world: vec2f, calm: f32) -> Waves {
    let lod = log2(ground.info.w / camera.zoom) - ground_sharpen();
    let uv = world / GROUND_PERIOD;
    let a = ground_wave(uv + ground.drift.xy, lod);
    let b = ground_wave(uv * 1.63 + ground.drift.zw + vec2f(0.37, 0.11), lod + 0.7);
    let swell = ground_wave(uv * 0.23, lod - 2.0).z;
    let slope = (a.xy + 0.7 * b.xy) * 0.10 * calm;
    // The camera looks 30 degrees down; the sun is the materials' own.
    let normal = normalize(vec3f(-slope, 1.0));
    let view = vec3f(0.0, -0.866, 0.5);
    let sun = vec3f(-0.609, -0.426, 0.669);
    let away = 1.0 - clamp(dot(normal, view), 0.02, 1.0);
    var waves: Waves;
    waves.lit = 0.86 + 0.62 * (dot(normal, sun) - 0.669) / 0.35;
    waves.mirror = 0.02 + 0.98 * away * away * away * away * away;
    waves.glint = pow(clamp(dot(normal, normalize(sun + view)), 0.0, 1.0), 160.0);
    waves.heights = vec3f(a.z, b.z, swell);
    return waves;
}

// Water of the colour `body` under those waves.
fn ground_wet(body: vec3f, waves: Waves, open: f32) -> vec3f {
    let up = clamp(1.0 - 1.2 * waves.mirror, 0.0, 1.0);
    let sky = vec3f(0.42, 0.53, 0.70) + vec3f(0.26, 0.23, 0.14) * (1.0 - up);
    let lit = clamp(waves.lit + 0.03 * waves.heights.z * open, 0.4, 1.6);
    return body * lit * (1.0 - waves.mirror) + sky * waves.mirror * 0.70
        + vec3f(waves.glint * 0.75 * open);
}

// Foam that breathes along the line where `depth` is `line`, broken up by
// the waves.
fn ground_foam(waves: Waves, depth: f32, line: f32) -> f32 {
    let breath = sin(ground.info.x + waves.heights.z * 2.2) * 0.035;
    let off = (depth - line - breath) / 0.045;
    return smoothstep(0.98, 1.28, 0.5 + 0.22 * waves.heights.x + 0.2 * waves.heights.y + exp(-off * off) * 0.95)
        * smoothstep(line - 0.17, line - 0.07, depth) * (1.0 - smoothstep(line + 0.15, line + 0.35, depth));
}

// Water `depth` deep (0 the beach, 1 the open sea).
fn ground_water(world: vec2f, depth: f32) -> vec3f {
    let waves = ground_waves_at(world, 0.55 + 0.45 * smoothstep(0.3, 0.95, depth));
    var body = mix(ground.shallow.rgb, ground.middle.rgb, smoothstep(0.18, 0.62, depth));
    body = mix(body, ground.deep.rgb, smoothstep(0.60, 1.0, depth));
    let colour = ground_wet(body, waves, smoothstep(0.25, 0.7, depth));
    return mix(colour, vec3f(0.93), ground_foam(waves, depth, 0.27) * 0.85);
}

// The ground's colour over the tile's own `tile` (encoded): `plan_px` is the
// fragment's place on the plan page, in the tile's slot from `slot_min` over
// `slot_size` texels, and `world` its world pixel.
fn ground_over(tile: vec4f, plan_px: vec2f, slot_min: vec2f, slot_size: vec2f, world: vec2f) -> vec4f {
    let slot_max = slot_min + slot_size - vec2f(1.0);
    let inside = clamp(plan_px, slot_min + vec2f(0.5), slot_max + vec2f(0.5));
    let ids = textureLoad(ground_ids, vec2i(slot_min / ground.info.y), 0);
    // Far out the materials are their own mean colours: the tiles take over.
    let near = smoothstep(GROUND_MIN_ZOOM, 0.45, camera.zoom);
    if near <= 0.0 {
        return tile;
    }
    // Slow light and shade over the land, the same on every tile: those of
    // their own picture too, or they would stand out as diamonds.
    let slow = textureSampleLevel(ground_waves, ground_repeat, world / GROUND_PERIOD * 0.137 + vec2f(0.3, 0.0), 0.0).w - 0.5;
    let slower = textureSampleLevel(ground_waves, ground_repeat, world / GROUND_PERIOD * 0.061 + vec2f(0.7, 0.2), 0.0).w - 0.5;
    let drift = 1.0 + (0.10 * slow + 0.09 * slower) * near;
    if all(ids == vec4u(GROUND_NONE)) {
        return vec4f(tile.rgb * drift, tile.a);
    }
    let plan = textureSampleLevel(ground_plan, ground_clamped,
        inside / vec2f(textureDimensions(ground_plan)), 0.0);
    let lod = log2(ground.info.z / camera.zoom) - ground_sharpen();
    let second = smoothstep(0.35, 0.65, slow * 3.0 + 0.5);

    // The fourth material has what the other three leave.
    let fourth = ids.w < GROUND_GRAIN || (ids.w >= GROUND_SHALLOWS && ids.w <= GROUND_WATER);
    let weights = vec4f(plan.rgb, select(0.0, clamp(1.0 - plan.r - plan.g - plan.b, 0.0, 1.0), fourth));
    var colours = array<vec4f, 4>(vec4f(0.0), vec4f(0.0), vec4f(0.0), vec4f(0.0));
    var rises = vec4f(-1.0);
    var depth = 0.0;
    var land = 0.0;
    var sea = 0.0;
    var shallows = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let id = ids[i];
        let weight = weights[i];
        if id == GROUND_NONE || weight < 0.01 {
            continue;
        }
        if id == GROUND_WATER {
            depth = weight;
            continue;
        }
        if id == GROUND_SEA {
            sea = weight;
            continue;
        }
        if id == GROUND_SHALLOWS {
            shallows = weight;
            continue;
        }
        land += weight;
        colours[i] = ground_material(id, world, lod, second);
        rises[i] = weight + (colours[i].a - 0.5) * 0.55;
    }
    // Where two grounds meet, the one that stands higher shows: blades over
    // sand, stones over earth, with an edge as sharp as the screen.
    let top = max(max(rises.x, rises.y), max(rises.z, rises.w));
    let shares = max(rises - vec4f(top - 0.16), vec4f(0.0)) * vec4f(rises > vec4f(-1.0));
    var colour = (colours[0].rgb * shares.x + colours[1].rgb * shares.y + colours[2].rgb * shares.z
        + colours[3].rgb * shares.w) / max(shares.x + shares.y + shares.z + shares.w, 1e-4);
    colour *= drift;

    let under = smoothstep(0.13, 0.24, depth);
    colour *= 1.0 - 0.38 * smoothstep(0.02, 0.14, depth) * (1.0 - under);
    if under > 0.0 {
        colour = mix(colour, ground_water(world, depth), under);
    }
    colour *= plan.w * 2.0;
    let drawn = smoothstep(0.35, 0.65, land + under) * near;
    // What stays the tile's own picture takes a material's grain, at the
    // target's resolution: how light the material is over its own mean. Its
    // colours are left out, they would show as specks on another ground; under
    // shallow water little of it is seen.
    var own = tile.rgb * mix(drift, 1.0, max(sea, shallows));
    if ids.w >= GROUND_GRAIN && ids.w < GROUND_SHALLOWS && drawn < 0.999 {
        let layer = ids.w - GROUND_GRAIN;
        let grain = ground_material(layer, world, lod, second).rgb;
        let mean = textureSampleLevel(ground_materials, ground_repeat, vec2f(0.5), layer, 16.0).rgb;
        let luma = vec3f(0.299, 0.587, 0.114);
        let light = dot(grain, luma) / max(dot(mean, luma), 0.05);
        own *= 1.0 + (light - 1.0) * near * (1.0 - 0.75 * shallows);
    }
    if sea + shallows > 0.0 {
        let waves = ground_waves_at(world, 1.0);
        // The picture of shallow water under the waves' light, and a thin
        // wash that comes and goes on the beach.
        let play = shallows * near;
        own *= 1.0 + (waves.lit / 0.86 - 1.0) * 0.8 * play;
        own += vec3f(waves.glint * 0.35 * play);
        let broken = smoothstep(0.1, 1.3, waves.heights.x + 0.6 * waves.heights.z);
        own = mix(own, vec3f(0.90, 0.91, 0.88), ground_foam(waves, shallows, 0.30) * broken * 0.5 * near);
        colour = mix(own, colour, drawn);
        colour = mix(colour, ground_wet(ground.deep.rgb, waves, 1.0), smoothstep(0.02, 0.98, sea) * near);
        return vec4f(clamp(colour, vec3f(0.0), vec3f(1.0)), tile.a);
    }
    return vec4f(mix(own, clamp(colour, vec3f(0.0), vec3f(1.0)), drawn), tile.a);
}
