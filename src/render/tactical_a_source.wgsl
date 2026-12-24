// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// One tactical A source as its readers bind it: the plane's world origin,
// texels per world pixel (0 reads neutral 127) and VERA's client-only
// translucent-fog strength. 1000 keeps the native A; 500 lifts it halfway to
// the neutral 127, as ShroudBuffer's readback lifts it. The second block
// offsets the two interior noise layers independently of the camera.
struct TacticalASource {
    origin: vec2f,
    scale: f32,
    fog_strength: u32,
    mist_drift: vec4f,
};
fn fog_lifted_a(a: u32, strength: u32) -> u32 {
    if strength == 1000u { return a; }
    let delta = i32(a) - 127;
    return u32(clamp(127 + delta * i32(strength) / 1000, 0, 255));
}
fn fog_lifted_a_f(a: f32, strength: u32) -> f32 {
    if strength == 1000u { return a; }
    return clamp(127.0 + (a - 127.0) * (f32(strength) / 1000.0), 0.0, 255.0);
}
