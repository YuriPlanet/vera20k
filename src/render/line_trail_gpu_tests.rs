//! Original complete LineTrail→4BEAC0 pixels through the live production owner.
use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::sim::projectile::ProjectileCoord;
use serde_json::Value;

#[test]
#[ignore = "requires GPU; original LineTrail full ordered pixels and unchanged shared depth"]
fn production_line_trail_matches_original_full_line_pixels() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/line_trail.json",
    ))
    .unwrap();
    let gpu = Gpu::new();
    let size = [64, 96];
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        batch.write_camera(&gpu.queue, camera(size));
        let color = gpu.target(size, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        for row in native["pixels"].as_array().unwrap() {
            let input = &row["input"];
            let background = input["background"].as_u64().unwrap() as u16;
            let old_z = input["old_z"].as_u64().unwrap() as u16;
            let bytes = encoded(background, format).repeat((size[0] * size[1]) as usize);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &color,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size[0] * 4),
                    rows_per_image: Some(size[1]),
                },
                color.size(),
            );
            let final_visit = 2 + input["idle_visits"].as_u64().unwrap();
            let origin: [i32; 3] =
                std::array::from_fn(|i| input["origin"][i].as_i64().unwrap() as i32);
            let delta: [i32; 3] =
                std::array::from_fn(|i| input["delta"][i].as_i64().unwrap() as i32);
            let segments = row["draw_calls"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["visit"].as_u64() == Some(final_visit))
                .map(|call| LineTrailSegment {
                    from: ProjectileCoord::new(
                        origin[0] + delta[0],
                        origin[1] + delta[1],
                        origin[2] + delta[2],
                    ),
                    to: ProjectileCoord::new(origin[0], origin[1], origin[2]),
                    color: std::array::from_fn(|i| call["rgb"][i].as_u64().unwrap() as u8),
                    strength: call["intensity"].as_i64().unwrap() as i32,
                })
                .collect::<Vec<_>>();
            let viewport = SurfaceLineViewport {
                // Only the global coordinate convention differs: +15 on all
                // VERA world layers is absorbed by the same camera translation.
                camera: [
                    row["camera"][0].as_i64().unwrap() as i32,
                    row["camera"][1].as_i64().unwrap() as i32 + 15,
                ],
                clip: std::array::from_fn(|i| input["clip"][i].as_i64().unwrap() as i32),
                z_origin_y: input["z_origin_y"].as_i64().unwrap() as i32,
                zoom: 1.,
            };
            terrain.bind_surface_line_a_fixture(&gpu.device, &gpu.queue, size, |[x, y]| {
                if input["alpha"] == "mixed" {
                    [0, 1, 63, 127, 255][((x / 9 + y / 7) % 5) as usize]
                } else {
                    input["alpha"].as_u64().unwrap() as u16
                }
            });
            terrain.begin_surface_lines();
            let prepared_lines = terrain.prepare_surface_lines(
                &gpu.device,
                &gpu.queue,
                std::iter::empty(),
                std::iter::empty(),
                &segments,
                &[],
                &[],
                viewport,
                |_| true,
            );
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(&mut encoder, &cv, &dv, old_z, wgpu::LoadOp::Load);
            terrain.draw_surface_lines(&mut encoder, &cv, &[prepared_lines]);
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let output = gpu.finish(encoder, &reads, size);
            let mut expected = bytes;
            for p in row["changed_pixels"].as_array().unwrap() {
                let offset = (p[1].as_u64().unwrap() as usize * size[0] as usize
                    + p[0].as_u64().unwrap() as usize)
                    * 4;
                expected[offset..offset + 4]
                    .copy_from_slice(&encoded(p[2].as_u64().unwrap() as u16, format));
            }
            assert_eq!(output[0], expected, "{format:?} {}", row["name"]);
            assert_eq!(
                output[1],
                crate::render::native_z::stored_depth(old_z)
                    .to_le_bytes()
                    .repeat((size[0] * size[1]) as usize),
                "depth unchanged {format:?} {}",
                row["name"]
            );
        }
    }
}

fn overlapping_segments(row: &Value) -> Vec<LineTrailSegment> {
    let input = &row["input"];
    let origin: [i32; 3] = std::array::from_fn(|i| input["origin"][i].as_i64().unwrap() as i32);
    let delta: [i32; 3] = std::array::from_fn(|i| input["delta"][i].as_i64().unwrap() as i32);
    row["draw_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| LineTrailSegment {
            from: ProjectileCoord::new(
                origin[0] + delta[0],
                origin[1] + delta[1],
                origin[2] + delta[2],
            ),
            to: ProjectileCoord::new(origin[0], origin[1], origin[2]),
            color: std::array::from_fn(|i| call["rgb"][i].as_u64().unwrap() as u8),
            strength: call["intensity"].as_i64().unwrap() as i32,
        })
        .collect()
}

fn ordered_viewport(row: &Value) -> SurfaceLineViewport {
    SurfaceLineViewport {
        camera: [
            row["camera"][0].as_i64().unwrap() as i32,
            row["camera"][1].as_i64().unwrap() as i32 + 15,
        ],
        clip: [0, 0, 64, 96],
        z_origin_y: 0,
        zoom: 1.,
    }
}

#[test]
#[ignore = "requires GPU; original reverse-registry trail overlap and bounded operation chunks"]
fn production_line_trail_preserves_native_overlap_across_chunks() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/line_trail.json",
    ))
    .unwrap();
    let gpu = Gpu::new();
    let size = [64, 96];
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        batch.write_camera(&gpu.queue, camera(size));
        let color = gpu.target(size, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        for row in native["ordered_pixel_cases"].as_array().unwrap() {
            for forced_chunk in [None, Some(3)] {
                if forced_chunk.is_some() && (row["count"] != 8 || row["input"]["alpha"] != 127) {
                    continue;
                }
                terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
                terrain.surface_lines.test_operation_limit = forced_chunk;
                let segments = overlapping_segments(row);
                terrain.bind_surface_line_a_fixture(&gpu.device, &gpu.queue, size, |_| {
                    row["input"]["alpha"].as_u64().unwrap() as u16
                });
                terrain.begin_surface_lines();
                let prepared_lines = terrain.prepare_surface_lines(
                    &gpu.device,
                    &gpu.queue,
                    std::iter::empty(),
                    std::iter::empty(),
                    &segments,
                    &[],
                    &[],
                    ordered_viewport(row),
                    |_| true,
                );
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                clear(
                    &mut encoder,
                    &cv,
                    &dv,
                    65535,
                    wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                );
                terrain.draw_surface_lines(&mut encoder, &cv, &[prepared_lines]);
                let reads = [
                    gpu.read(&mut encoder, &color),
                    gpu.read(&mut encoder, &depth),
                ];
                let output = gpu.finish(encoder, &reads, size);
                let mut expected = encoded(65535, format).repeat((size[0] * size[1]) as usize);
                for p in row["changed_pixels"].as_array().unwrap() {
                    let offset = (p[1].as_u64().unwrap() as usize * 64
                        + p[0].as_u64().unwrap() as usize)
                        * 4;
                    expected[offset..offset + 4]
                        .copy_from_slice(&encoded(p[2].as_u64().unwrap() as u16, format));
                }
                assert_eq!(
                    output[0], expected,
                    "{format:?} trails={} chunk={forced_chunk:?}",
                    row["count"]
                );
                assert_eq!(
                    output[1],
                    1f32.to_le_bytes().repeat((size[0] * size[1]) as usize)
                );
                if forced_chunk.is_some() {
                    assert!(
                        terrain.submissions() > 0,
                        "forced chunks exercise bounded submit as well as operation grouping"
                    );
                }
            }
        }
    }
}

/// Pixels in opposite corners of a 1080p frame snapshot only their tiles,
/// clipped to the blends' scissor, not the box between them.
#[test]
fn surface_line_snapshot_copies_only_the_tiles_its_blends_read() {
    let mut cover = SnapshotCover::default();
    cover.reset([1920, 1080]);
    cover.add(5, 6, 6, 7);
    cover.add(1900, 1070, 1902, 1072);
    assert_eq!(cover.scissor(), [5, 6, 1897, 1066]);
    let mut rects = Vec::new();
    cover.snapshot_rects(&mut rects);
    assert_eq!(rects, [[5, 6, 27, 26], [1888, 1056, 14, 16]]);
}

/// A zoomed pixel across a tile edge reads both tiles, which one run copies;
/// a pixel past the target's edge copies nothing.
#[test]
fn surface_line_snapshot_joins_tile_runs_and_skips_pixels_off_the_target() {
    let mut cover = SnapshotCover::default();
    cover.reset([100, 50]);
    cover.add(31, 0, 33, 2);
    cover.add(70, 40, 71, 41);
    cover.add(120, 10, 121, 11);
    assert_eq!(cover.scissor(), [31, 0, 69, 41]);
    let mut rects = Vec::new();
    cover.snapshot_rects(&mut rects);
    assert_eq!(rects, [[31, 0, 33, 32], [64, 32, 32, 9]]);
}

/// Off-screen surface-line points spanning top and left can produce a non-empty
/// chunk scissor with zero snapshot rects; drawing them on a fresh renderer
/// (before any other pass allocates a rect buffer chunk) must not panic.
#[test]
#[ignore = "requires GPU; empty surface-line snapshot pass on a fresh TerrainDrawRenderer"]
fn offscreen_surface_line_points_with_empty_snapshot_do_not_panic_on_fresh_renderer() {
    let gpu = Gpu::new();
    let size = [64, 64];
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    batch.write_camera(&gpu.queue, camera(size));
    let color = gpu.target(size, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
    terrain.begin_surface_lines();
    let draws = [
        SurfaceDraw::Point(crate::render::tactical_compat::PreparedSparkPoint {
            screen: glam::IVec2::new(-2, 10),
            candidate_z: 0,
            rgb: [255, 0, 0],
        }),
        SurfaceDraw::Point(crate::render::tactical_compat::PreparedSparkPoint {
            screen: glam::IVec2::new(10, -2),
            candidate_z: 0,
            rgb: [0, 255, 0],
        }),
    ];
    let viewport = SurfaceLineViewport {
        camera: [0, 0],
        clip: [0, 0, size[0] as i32, size[1] as i32],
        z_origin_y: 0,
        zoom: 1.0,
    };
    let prepared = terrain.prepare_surface_lines(
        &gpu.device,
        &gpu.queue,
        std::iter::empty(),
        draws.into_iter(),
        &[],
        &[],
        &[],
        viewport,
        |_| true,
    );
    assert!(
        terrain.surface_lines.batches[prepared.start].scissor[2] > 0
            && terrain.surface_lines.batches[prepared.start].scissor[3] > 0
            && terrain.surface_lines.batches[prepared.start].snapshot.is_empty(),
        "test must exercise a non-empty chunk scissor with zero snapshot rects"
    );
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        0,
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    );
    terrain.draw_surface_lines(&mut encoder, &cv, &[prepared]);
    let reads = [gpu.read(&mut encoder, &color)];
    let output = gpu.finish(encoder, &reads, size);
    assert!(output[0].iter().all(|&b| b == 0));
}
