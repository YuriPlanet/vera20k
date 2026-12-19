// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

// Read the current attachments while neither is attached for writing.
// The color binding is explicitly non-sRGB: these are encoded display bytes.
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var live_depth: texture_depth_2d;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @location(0) rect: vec4f) -> @builtin(position) vec4f {
    let corners = array<vec2f, 6>(
        vec2f(rect.x, rect.y), vec2f(rect.z, rect.y), vec2f(rect.x, rect.w),
        vec2f(rect.x, rect.w), vec2f(rect.z, rect.y), vec2f(rect.z, rect.w),
    );
    return vec4f(corners[vertex], 0.0, 1.0);
}

struct Snapshot {
    @location(0) word: u32,
    @location(1) depth: u32,
};
fn snapshot_at(position: vec4f, smooth_word: bool) -> Snapshot {
    let p = vec2i(position.xy);
    let rgb = vec3u(round(textureLoad(scene, p, 0).rgb * 255.0));
    var output: Snapshot;
    output.word = select(native_rgb565_word(rgb), pack_smooth_word(rgb), smooth_word);
    // R32Uint, not R32Float: the OpenGL compatibility mode offers no float
    // colour target, and the float bits survive the move unchanged.
    output.depth = bitcast<u32>(textureLoad(live_depth, p, 0));
    return output;
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> Snapshot { return snapshot_at(position, false); }

@fragment
fn fs_main_smooth(@builtin(position) position: vec4f) -> Snapshot { return snapshot_at(position, true); }

// The packed source pass rasters its stencil into attachments 0 and 1 and
// takes this snapshot into 2 and 3 (terrain_packed.rs).
struct PackedSnapshot {
    @location(2) word: u32,
    @location(3) depth: u32,
};
@fragment
fn fs_packed_snapshot(@builtin(position) position: vec4f) -> PackedSnapshot {
    let snapshot = snapshot_at(position, false);
    return PackedSnapshot(snapshot.word, snapshot.depth);
}
@fragment
fn fs_packed_snapshot_smooth(@builtin(position) position: vec4f) -> PackedSnapshot {
    let snapshot = snapshot_at(position, true);
    return PackedSnapshot(snapshot.word, snapshot.depth);
}
