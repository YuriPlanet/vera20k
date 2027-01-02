// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Use the tile's own ice and fracture art on drivers that cannot compile
// the procedural ice. Keep the water visible in openings and distinguish
// new and weak ice using the centre bits and corners from ice_surface.
fn frozen_lake(
    art: vec3f, mask: u32, coast_flags: u32, snow: vec4f,
    origin: vec2f, local: vec2f, ice_uvs: vec4f, icy_uv: vec2f,
) -> vec3f {
    let centre = 16u;
    if ((mask & (centre << 9u)) != 0u) {
        let sea = ice_terrain(ice_uvs.zw, local, art);
        let value = dot(art, vec3f(0.2, 0.65, 0.15));
        return mix(sea, art, smoothstep(0.32, 0.40, value));
    }
    if ((mask & centre) == 0u) {
        // A fracture with no sheet is a newly frozen channel.
        let thin = (mask & (centre << 18u)) != 0u;
        return select(art, mix(art, vec3f(0.20, 0.44, 0.58), 0.58), thin);
    }
    let weak = (mask >> 27u) & 15u;
    let corners = vec4f((vec4u(weak) >> vec4u(0, 1, 2, 3)) & vec4u(1));
    let x = (local.x - 30.0) / 60.0;
    let uv = clamp(vec2f(x, -x) + vec2f(local.y / 30.0), vec2f(0.0), vec2f(1.0));
    let weight = mix(mix(corners.x, corners.y, uv.x), mix(corners.z, corners.w, uv.x), uv.y);
    return max(art - vec3f(0.088, 0.061, 0.022) * weight, vec3f(0.0));
}
