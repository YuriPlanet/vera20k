// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Electrical detail in a selected array's ground sweep. The pattern lives in
// projected map pixels at native zoom, independent of camera and antenna motion.
const VEINS = 0.035;
const FROST = 0.02;
const ION_DUST = 0.015;
const CURRENT_GAIN = 1.15;

fn current_seeds(tile: vec2i) -> vec4u {
    let cell = bitcast<vec2u>(tile);
    let x = cell.x + vec4u(0u, 1u, 0u, 1u);
    let y = cell.y + vec4u(0u, 0u, 1u, 1u);
    var h = (x * 1597334677u) ^ (y * 3812015801u);
    h = (h ^ (h >> vec4u(16u))) * 2246822519u;
    return (h ^ (h >> vec4u(13u))) * 3266489917u;
}

fn current_noise(p: vec2f) -> f32 {
    let samples = vec4f(current_seeds(vec2i(floor(p))) >> vec4u(8u)) * (2.0 / 16777215.0) - 1.0;
    let f = smoothstep(vec2f(0.), vec2f(1.), fract(p));
    let rows = mix(samples.xz, samples.yw, vec2f(f.x));
    return mix(rows.x, rows.y, f.y);
}

fn current_veins(p: vec2f, wave: f32, drift: vec3f) -> vec2f {
    let folds = dot(p, vec2f(.016, -.010)) + 1.94 * current_noise(.013 * p + vec2f(32., 0.));
    let charge = .85 * current_noise(p * .009) + .46 * current_noise(.02 * p - vec2f(16., 0.));
    let cloud = saturate(.45 + .63 * (cos(folds - drift.z) + charge));
    let gain = VEINS * cloud * (.11 + .89 * wave * wave);
    if gain <= .002 { return vec2f(0., cloud); }

    let warp = 1.05 * current_noise(.023 * p) + .42 * current_noise(.074 * p)
        + .17 * current_noise(.15 * p);
    let u = dot(p, vec2f(.066, .041)) + 1.72 * sin(dot(p, vec2f(-.011, .035)))
        + .69 * sin(dot(p, vec2f(.054, .103))) + warp;
    let v = dot(p, vec2f(-.024, .082)) + 1.33 * sin(dot(p, vec2f(.042, .031)))
        + .58 * cos(dot(p, vec2f(-.043, .081))) + .6 * warp;
    let grain = .23 * current_noise(p * vec2f(.176, .205)) + .14 * sin(dot(p, vec2f(.27, .043)));
    let z = sin(u + drift.x) + sin(v - drift.y) + grain;
    let d = z * z;
    let line = .042 + .18 / (1. + 3. * d) + .38 / (1. + 37. * d) + 1.21 / (1. + 348. * d);
    // Let dim threads dissolve as the wave recedes instead of cutting off abruptly.
    return vec2f(gain * smoothstep(.002, .005, gain) * line, cloud);
}

// The two nearest grains form a seam. A third nearby grain makes the
// intersection catch a little more of the passing wave.
fn current_frost(p: vec2f, charge: f32, cloud: f32, phase: f32) -> f32 {
    let bend = vec2f(
        13. * current_noise(.016 * p) + 3.5 * current_noise(.047 * p),
        12. * current_noise(p * vec2f(.012, .014) + vec2f(14., 0.)) + 3.5 * current_noise(.064 * p),
    );
    let q = (p + bend) / 49.;
    let cell = vec2i(floor(q));
    var best = vec3f(10.);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let tile = cell + vec2i(x, y);
            let h = current_seeds(tile).x;
            let seed = vec2f(vec2u(h, h >> 16u) & vec2u(65535u)) / 65535.;
            let delta = vec2f(tile) + .08 + .84 * seed - q;
            let d = dot(delta, delta);
            best = min(best, max(vec3f(d), vec3f(0., best.xy)));
        }
    }
    let distances = sqrt(best);
    let seam = (distances.y - distances.x) * 24.5;
    let corner = distances.z - distances.x;
    let w = seam * seam;
    let ice = .016 + .117 / (1. + .038 * w) + .45 / (1. + .77 * w)
        + 1.25 / (1. + 8.3 * w) + 1.35 / (1. + 143. * corner * corner);
    let glint = dot(p, vec2f(.031, .042)) + 2.03 * current_noise(.018 * p);
    let shine = .5 + .5 * cos(glint - phase);
    return FROST * ice * (.1 + .9 * charge * charge) * (.15 + 1.34 * shine * shine) * (.45 + .55 * cloud);
}

// Each small patch releases a mote on every second, third or fourth wave.
// Keep its short path inside the patch so a neighbouring seed cannot cut it off.
fn ion_dust(p: vec2f, source: vec2f, cycles: f32) -> f32 {
    let tile = vec2i(floor(p / 18.));
    let seed = vec4f(current_seeds(tile) >> vec4u(8u)) / 16777215.;
    let centre = (vec2f(tile) + .5) * 18.;
    let offset = (centre - source) * vec2f(1., 2.);
    let radius = length(offset);
    let beat = 2. + min(2., floor(seed.x * 3.));
    let wavelength = 2.5 * 30. * sqrt(2.);
    let arrival = radius / wavelength + .26 * (seed.y - .5) + floor(seed.z * beat);
    let age = fract((cycles * 2. - arrival) / beat) * beat;
    if age >= .58 { return 0.; }
    let along = offset / max(radius, 1.);
    let t = age / .58;
    let sway = seed.w * 6.2831853 + 3.2 * t;
    let drift = along * (t - .5) * 8. + vec2f(along.y, -along.x) * 2.4 * sin(sway);
    let delta = p - centre - (seed.yz - .5) * 4. - drift * vec2f(1., .5);
    let trail = delta + along * vec2f(2.1, 1.05);
    let core = 1. + .83 * dot(delta, delta * vec2f(1., 1.21));
    let tail = 1. + .55 * dot(trail, trail * vec2f(1., 1.4));
    let pulse = sin(3.14159265 * t);
    let fade = 1. - smoothstep(6., 9., max(abs(p.x - centre.x), abs(p.y - centre.y)));
    return ION_DUST * pulse * pulse * fade * (.77 + .23 * sin(1.85 * sway))
        * (3.48 / (core * core) + .4 / (1. + .2 * dot(delta, delta)) + .53 / (tail * tail));
}

fn current_position(at: vec2f) -> vec2f {
    return vec2f(at.x - at.y, at.x + at.y) * vec2f(30., 15.);
}

fn ground_current(at: vec2f, source: vec2f, cycles: f32, wave: vec2f) -> vec3f {
    let p = current_position(at);
    // Whole turns over 96 cycles keep the slower currents continuous at wrap.
    let drift = vec4f(41., 28., 34., 71.) * (cycles * (6.2831853 / 96.));
    let veins = current_veins(p * vec2f(1., 1.47), wave.x, drift.xyz);
    let frost = current_frost(p * vec2f(1., 1.66), .03 + .94 * wave.x + .17 * wave.y, veins.y, drift.w);
    let glow = veins.x + frost + ion_dust(p, current_position(source), cycles);
    // The ground pass blends premultiplied linear light. Preserve its opacity.
    let light = glow / (.80 + glow);
    return CURRENT_GAIN * light * (vec3f(.014, .42, .20) + light * vec3f(.24, .42, .30));
}
