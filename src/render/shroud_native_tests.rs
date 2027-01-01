//! Native SHROUD leaf, selector and ordinary full-rebuild prerequisites.
use super::*;
use serde_json::Value;

fn fixture() -> &'static Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/shroud.json")
}
fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
fn dimensions(row: &Value) -> [u32; 2] {
    std::array::from_fn(|i| row[i].as_u64().unwrap() as u32)
}
fn point(row: &Value) -> [i32; 2] {
    std::array::from_fn(|i| row[i].as_i64().unwrap() as i32)
}
fn stock_frames(native: &Value) -> Option<(Vec<Vec<u8>>, [u32; 2])> {
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let source = assets.get("shroud.shp").expect("retail SHROUD.SHP");
    assert_eq!(
        crate::util::sha256::sha256_hex(&source),
        native["stock"]["sha256"].as_str().unwrap()
    );
    let shp = crate::assets::shp_file::ShpFile::from_bytes(&source).unwrap();
    let (frames, width, height) = extract_shp_brightness(&shp);
    assert_eq!([width, height], dimensions(&native["stock"]["canvas"]));
    assert_eq!(
        frames.len() as u64,
        native["stock"]["frame_count"].as_u64().unwrap()
    );
    Some((frames, [width, height]))
}

/// 47EFE0 leaf stores through the production compositor: each draw copies
/// one frame at `point` into `plane` (`size` wide) within its `clip`, the
/// way the old CPU leaf wrote a clipped sub-slice. The clip's bytes go up
/// to a plane of the clip's size, the blit lands at `point - clip`, and the
/// composed bytes come back.
fn compose_leaf(
    gpu: &crate::render::terrain_draw_gpu_tests::Gpu,
    compositor: &mut Compositor,
    frames: &mut FrameAtlas,
    plane: &mut [u8],
    size: [u32; 2],
    clip: [i32; 4],
    frame: u16,
    point: [i32; 2],
) {
    let x = clip[0].max(0);
    let y = clip[1].max(0);
    let right = (clip[0] + clip[2]).min(size[0] as i32);
    let bottom = (clip[1] + clip[3]).min(size[1] as i32);
    if x >= right || y >= bottom {
        return;
    }
    let extent = [(right - x) as u32, (bottom - y) as u32];
    let rows = |row: u32| {
        let start = ((y as u32 + row) * size[0] + x as u32) as usize;
        start..start + extent[0] as usize
    };
    let texture = create_a_plane(&gpu.device, extent, PLANE_FORMAT);
    let initial: Vec<u8> = (0..extent[1])
        .flat_map(|row| plane[rows(row)].to_vec())
        .collect();
    crate::render::atlas_growth::write_texels(&gpu.queue, &texture, [0, 0], extent, 1, &initial);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    compositor.encode_cells(
        &gpu.device,
        &gpu.queue,
        &mut encoder,
        &texture.create_view(&Default::default()),
        PlaneLayout {
            size: extent,
            scale: 1.0,
        },
        frames,
        &[CellBlits {
            origin: [point[0] - x, point[1] - y],
            frames: [frame, NO_FRAME],
            unit_light: 0,
        }],
        false,
        None,
    );
    let pending = crate::render::frame_readback::PendingTextureReadback::encode_r8(
        &gpu.device,
        &mut encoder,
        &texture,
        [0, 0],
        extent,
    )
    .unwrap();
    let submission = gpu.queue.submit([encoder.finish()]);
    let composed = pending
        .finish(&gpu.device, submission, std::time::Duration::from_secs(30))
        .unwrap();
    for (row, bytes) in composed.chunks_exact(extent[0] as usize).enumerate() {
        plane[rows(row as u32)].copy_from_slice(bytes);
    }
}

#[test]
#[ignore = "requires GPU and retail assets; FogOfWar A-buffer source/blend/defeat"]
fn retail_fog_source_and_defeat_gate_reach_the_shared_a_texture() {
    use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainCell, ResolvedTerrainGrid};
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let decode = |name| {
        let bytes = assets.get(name).unwrap();
        let shp = crate::assets::shp_file::ShpFile::from_bytes(&bytes).unwrap();
        extract_shp_brightness(&shp)
    };
    let (shroud, width, height) = decode("shroud.shp");
    let (fog_frames, fog_width, fog_height) = decode("fog.shp");
    let center = (fog_height / 2 * fog_width + fog_width / 2) as usize;
    let bright = fog_frames[0][center];
    let dim = fog_frames[15][center];
    assert_eq!((bright, dim), (0x7f, 0x42)); // Physical FOG.SHP bytes.
    let dark = shroud[15][(height / 2 * width + width / 2) as usize];
    let terrain = ResolvedTerrainGrid::from_cells(
        16,
        16,
        (0..16)
            .flat_map(|y| (0..16).map(move |x| ResolvedTerrainCell::clear_for_test(x, y)))
            .collect(),
    );
    let before = terrain.shared_cell_dummy().snapshot();
    let cells = NativeCellQuery::isolated(&terrain);
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let size = [640, 360];
    let mut source = ShroudBuffer::new(
        &gpu.device,
        &gpu.queue,
        size,
        [16, 16],
        shroud,
        [width, height],
        SHROUD_EDGE_LUT,
    );
    source.install_fog_frames(&gpu.device, &gpu.queue, fog_frames, [fog_width, fog_height]);
    let mut names = crate::sim::intern::StringInterner::new();
    let owner = names.intern("Local");
    let mut fog = FogState::new(16, 16);
    // Ground remains explored after regrowth clears the separate Cell140
    // fog channel. The center's selectors are -1 (ground), -2 (fog).
    for y in 7..=9 {
        for x in 7..=9 {
            fog.set_ground_bits_for_test(owner, x, y, 0x18);
        }
    }
    assert_eq!(
        fog.map_cell_edge_frame(owner, (8, 8), false, Some(&cells)),
        -1
    );
    assert_eq!(
        fog.map_cell_edge_frame(owner, (8, 8), true, Some(&cells)),
        -2
    );
    let pixel = |cell: (u16, u16)| {
        let (x, y) = iso_to_screen(cell.0, cell.1, 0);
        ((y as u32 + 15) * size[0] + (x as i32 + 320 + 30) as u32) as usize
    };
    //47EFE0's source changes with the flag. 47F250 blends only before
    //defeat; expected intensities here are retail source bytes, not a model.
    for (options, explored, unexplored) in [
        (FogDrawOptions::default(), bright, Some(dark)),
        (
            FogDrawOptions {
                fog_of_war: true,
                current_house_defeated: false,
            },
            dim,
            None,
        ),
        (
            FogDrawOptions {
                fog_of_war: true,
                current_house_defeated: true,
            },
            bright,
            Some(dim),
        ),
    ] {
        source.rebuild_submitted(
            &gpu.device,
            &gpu.queue,
            &fog,
            owner,
            -320.0,
            0.0,
            size[0],
            size[1],
            1.0,
            Some(&cells),
            options,
        );
        let pixels = gpu.read_float_texels(source.gpu_source().0, [0, 0], size);
        assert_eq!((pixels[pixel((8, 8))][0] * 255.0).round() as u8, explored);
        if let Some(expected) = unexplored {
            assert_eq!((pixels[pixel((4, 4))][0] * 255.0).round() as u8, expected);
        }
    }
    assert_eq!(terrain.shared_cell_dummy().snapshot(), before);
}

#[test]
fn retail_shroud_pixels_and_clipping_match_original_47efe0() {
    let native = fixture();
    let Some((frames, canvas)) = stock_frames(&native) else {
        return;
    };
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let mut frames = FrameAtlas::new(&gpu.device, &gpu.queue, frames, canvas);
    let mut compositor = Compositor::new(&gpu.device, PLANE_FORMAT);
    let size = dimensions(&native["size"]);
    for row in native["leaf_cases"].as_array().unwrap() {
        let mut pixels =
            vec![native["initial_value"].as_u64().unwrap() as u8; (size[0] * size[1]) as usize];
        for draw in row["draws"].as_array().unwrap() {
            compose_leaf(
                &gpu,
                &mut compositor,
                &mut frames,
                &mut pixels,
                size,
                std::array::from_fn(|i| draw["clip"][i].as_i64().unwrap() as i32),
                draw["frame"].as_u64().unwrap() as u16,
                point(&draw["point"]),
            );
        }
        assert_eq!(
            pixels,
            bytes(row["alpha_hex"].as_str().unwrap()),
            "{}",
            row["input"]
        );
    }
}

#[test]
fn native_shroud_selector_matches_every_retained_neighbor_mask() {
    let native = fixture();
    for row in native["selector_cases"].as_array().unwrap() {
        let mask = row["mask"].as_u64().unwrap() as usize;
        let selected = match SHROUD_EDGE_LUT[mask] {
            0xff => 0,
            0xfe => 15,
            frame => frame,
        };
        assert_eq!(
            u64::from(selected),
            row["frame"].as_u64().unwrap(),
            "native mask{mask}"
        );
    }
    // The native unrevealed/gap path chooses frame15 independently of mask.
    let mut fog = FogState::new(32, 32);
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("Local");
    fog.mark_visible_for_owner(owner, 1, 1);
    assert_eq!(
        cell_fill(&fog, owner, 10, 20, &SHROUD_EDGE_LUT),
        CellFill::Frame(15)
    );
}

#[test]
#[ignore = "requires retail archives and GPU; full production A rebuild and actual source texture readback"]
fn production_shroud_rebuild_matches_original_tactical_scenes() {
    let native = fixture();
    let (frames, canvas) = stock_frames(&native).expect("RA2_DIR supplies stock SHROUD");
    let size = dimensions(&native["size"]);
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let mut source = ShroudBuffer::new(
        &gpu.device,
        &gpu.queue,
        size,
        [64, 64],
        frames,
        canvas,
        SHROUD_EDGE_LUT,
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    let owner = interner.intern("Local");
    for row in native["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["full_redraw"] != false)
    {
        let input = &row["input"];
        let mut fog = FogState::new(64, 64);
        let default_clear = input["default_flags"].as_u64() == Some(24);
        let rectangle = input["revealed_rectangle"].as_array();
        for ry in 0..64 {
            for rx in 0..64 {
                let inside = rectangle.is_some_and(|r| {
                    i64::from(rx) >= r[0].as_i64().unwrap()
                        && i64::from(ry) >= r[1].as_i64().unwrap()
                        && i64::from(rx) <= r[2].as_i64().unwrap()
                        && i64::from(ry) <= r[3].as_i64().unwrap()
                });
                if default_clear || inside {
                    fog.mark_visible_for_owner(owner, rx, ry);
                }
            }
        }
        let camera = input.get("camera").map(point).unwrap_or([-320, 440]);
        // Each row installs a different map with a restarted view generation.
        // Use the same invalidation as a load, then the ordinary dirty gate
        // and upload, rather than writing private camera/cache fields.
        source.mark_stale();
        source.rebuild_submitted(
            &gpu.device,
            &gpu.queue,
            &fog,
            owner,
            camera[0] as f32,
            (camera[1] + native["world_y_bias"].as_i64().unwrap() as i32) as f32,
            size[0],
            size[1],
            1.0,
            None,
            Default::default(),
        );
        let pixels = gpu
            .read_float_texels(source.gpu_source().0, [0, 0], size)
            .into_iter()
            .map(|texel| (texel[0] * 255.0).round() as u8)
            .collect::<Vec<_>>();
        assert_eq!(
            pixels,
            bytes(row["alpha_hex"].as_str().unwrap()),
            "{}",
            input["name"]
        );
        // The stock frontier feeds native rally admission with nonzero A2,
        // not the former synthesized zero. This applies throughout the plane.
        assert!(!pixels.contains(&0), "{}", input["name"]);
    }
}

#[test]
fn clear_tile_shroud_edge_matches_original_a_producer() {
    let packet: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/tmp_clear_render.json",
    ))
    .unwrap();
    let native = fixture();
    let Some((frames, canvas)) = stock_frames(&native) else {
        return;
    };
    let edge = &packet["inputs"]["shroud_edge"];
    assert_eq!(edge["source"]["sha256"], native["stock"]["sha256"]);
    let size = [
        packet["surface"]["width"].as_u64().unwrap() as u32,
        packet["surface"]["height"].as_u64().unwrap() as u32,
    ];
    assert_eq!(edge["clip"], serde_json::json!([0, 0, size[0], size[1]]));
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let mut pixels = vec![edge["initial"].as_u64().unwrap() as u8; (size[0] * size[1]) as usize];
    compose_leaf(
        &gpu,
        &mut Compositor::new(&gpu.device, PLANE_FORMAT),
        &mut FrameAtlas::new(&gpu.device, &gpu.queue, frames, canvas),
        &mut pixels,
        size,
        [0, 0, size[0] as i32, size[1] as i32],
        edge["frame"].as_u64().unwrap() as u16,
        point(&edge["point"]),
    );
    let row = packet["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["input"]["name"] == "physical_shroud_edge")
        .unwrap();
    assert_eq!(
        pixels,
        bytes(row["input"]["a_hex"].as_str().unwrap()),
        "same physical A bytes consumed by Cell/TMP GPU comparison"
    );
}

/// A small map zoomed out shows the view past the map's cells. Those take the full shroud frame like an unseen cell, or the
/// neutral A would draw smoke drifting there fully lit.
#[test]
#[ignore = "requires a GPU; actual shroud A source readback past the map"]
fn the_view_past_the_map_is_full_shroud() {
    const DARK: u8 = 2;
    let canvas = [60, 30];
    let mut diamond = vec![TRANSPARENT; 60 * 30];
    for row in 0..30usize {
        let half = if row < 15 {
            2 * row + 1
        } else {
            2 * (29 - row) + 1
        };
        for col in (30 - half)..(30 + half) {
            diamond[row * 60 + col] = DARK;
        }
    }
    let frames = (0..16)
        .map(|frame| {
            if frame == 15 {
                diamond.clone()
            } else {
                vec![TRANSPARENT; 60 * 30]
            }
        })
        .collect();
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let size = [640, 360];
    let mut source = ShroudBuffer::new(
        &gpu.device,
        &gpu.queue,
        size,
        [4, 4],
        frames,
        canvas,
        SHROUD_EDGE_LUT,
    );
    let mut names = crate::sim::intern::StringInterner::new();
    let owner = names.intern("Local");
    let mut fog = FogState::new(4, 4);
    for ry in 0..4 {
        for rx in 0..4 {
            fog.mark_visible_for_owner(owner, rx, ry);
        }
    }
    // Independent Z=0 cell origin formula ((rx-ry)*30 - 30, (rx+ry)*15 + 15) + center (30, 15).
    let pixel = |cell: (i32, i32)| {
        let sx = (cell.0 - cell.1) * 30 - 30;
        let sy = (cell.0 + cell.1) * 15 + 15;
        ((sy + 15) as u32 * size[0] + (sx + 320 + 30) as u32) as usize
    };
    source.rebuild_submitted(
        &gpu.device,
        &gpu.queue,
        &fog,
        owner,
        -320.0,
        0.0,
        size[0],
        size[1],
        1.0,
        None,
        FogDrawOptions::default(),
    );
    let pixels = gpu.read_float_texels(source.gpu_source().0, [0, 0], size);
    let a = |cell| (pixels[pixel(cell)][0] * 255.0).round() as u8;
    for seen in [(2, 2), (3, 2), (0, 2), (2, 0), (2, 3)] {
        assert_eq!(a(seen), NEUTRAL, "seen cell {seen:?} keeps the neutral A");
    }
    for cell in [
        (4, 2),
        (-1, 2),
        (2, -1),
        (2, 4),
        (6, 6),
        (-2, 2),
        (2, -2),
        (2, 7),
    ] {
        assert_eq!(a(cell), DARK, "cell {cell:?} past the map is shrouded");
    }
}

#[test]
#[ignore = "requires a GPU for the full and screen-sized shroud readbacks"]
fn distant_shroud_samples_the_same_world_pixels_including_fog_and_glows() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let mut names = crate::sim::intern::StringInterner::new();
    let owner = names.intern("Local");
    let mut fog = FogState::new(12, 12);
    for y in 1..8 {
        for x in 3..10 {
            fog.mark_visible_for_owner(owner, x, y);
        }
    }
    // A patterned diamond exposes even one-pixel offsets and atlas bleed.
    let frames = || {
        (0..16)
            .map(|frame| {
                (0..1800)
                    .map(|i: i32| {
                        let (x, y) = (i % 60, i / 60);
                        if (2 * x - 59).abs() + 2 * (2 * y - 29).abs() > 59 {
                            TRANSPARENT
                        } else {
                            (1 + (i * 13 + frame * 23) % 126) as u8
                        }
                    })
                    .collect()
            })
            .collect()
    };
    let screen = [149, 103];
    let mut source = ShroudBuffer::new(
        device,
        queue,
        screen,
        [12, 12],
        frames(),
        [60, 30],
        SHROUD_EDGE_LUT,
    );
    source.install_fog_frames(device, queue, frames(), [60, 30]);
    let glow = Arc::new(AlphaImage::for_test(
        [64, 32],
        [2, 1, 60, 30],
        (0..1800).map(|i| (i % 241) as u8).collect(),
    ));
    source.set_alpha_shapes(
        [[-312, -45], [-45, 114], [-37, 125]].map(|origin| AlphaShapeDraw {
            origin,
            image: glow.clone(),
            frame: 0,
        }),
    );
    for (zoom, fog_of_war) in [(0.0625, false), (0.1731, true), (0.413, false)] {
        let options = FogDrawOptions {
            fog_of_war,
            current_house_defeated: false,
        };
        let full = virtual_dimensions(screen, zoom);
        source.rebuild_submitted(
            device, queue, &fog, owner, -310., -43., full[0], full[1], 1., None, options,
        );
        let reference = source.read_plane(device, queue, [0, 0], full).unwrap();
        source.rebuild_submitted(
            device, queue, &fog, owner, -310.25, -42.75, screen[0], screen[1], zoom, None, options,
        );
        assert_eq!(source.layout.size, screen);
        let actual = source.read_plane(device, queue, [0, 0], screen).unwrap();
        assert!(actual.iter().any(|&v| v < NEUTRAL));
        for y in 0..screen[1] {
            for x in 0..screen[0] {
                let [wx, wy] = [x, y].map(|v| ((v as f32 + 0.5 - 1. / 64.) / zoom).floor() as u32);
                assert_eq!(
                    actual[(y * screen[0] + x) as usize],
                    reference[(wy * full[0] + wx) as usize],
                    "zoom {zoom}, target {x},{y}, world offset {wx},{wy}"
                );
            }
        }
        let rebuild = |source: &mut ShroudBuffer| {
            source.rebuild_submitted(
                device, queue, &fog, owner, -310.25, -42.75, screen[0], screen[1], zoom, None,
                options,
            )
        };
        assert!(!rebuild(&mut source));
        // A shifted playable rectangle changes the work, never a sample
        // inside it. Removing the border restores the full plane.
        let original_count = source.drawn_blits.len();
        source.set_world_clip(Some([-90, 60, 120, 120]));
        assert!(rebuild(&mut source));
        assert!(source.drawn_blits.len() < original_count);
        let clipped = source.read_plane(device, queue, [0, 0], screen).unwrap();
        let [l, t, r, b] = source.layout.project_rect([220, 103, 340, 223]);
        for y in t..b {
            let row = (y as u32 * screen[0]) as usize;
            let range = row + l as usize..row + r as usize;
            assert_eq!(clipped[range.clone()], actual[range]);
        }
        source.set_world_clip(None);
        assert!(rebuild(&mut source));
        assert_eq!(
            source.read_plane(device, queue, [0, 0], screen).unwrap(),
            actual
        );
    }
}

#[test]
#[ignore = "requires GPU; full-width A addresses on the overview grid"]
fn surface_effects_read_distant_shroud_beyond_signed_sixteen_bit_coordinates() {
    use crate::render::batch::BatchRenderer;
    use crate::render::surface_line::{SurfaceDraw, SurfaceLineViewport};
    use crate::render::terrain_draw::TerrainDrawRenderer;
    use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};

    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = [1104, 4];
    let zoom = 1.0 / 32.0;
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(device, queue, format);
    let mut terrain = TerrainDrawRenderer::new(device, queue, format, &batch);
    let mut cam = camera(size);
    cam.zoom = zoom;
    batch.write_camera(queue, cam);
    let color = gpu.target(size, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    terrain.prepare(device, &color, &dv, batch.camera_uniform());

    // Only the sample at world x=33792 is dark. Clamping both addresses
    // to 32767 or reading a world pixel as a plane texel would light both.
    let mut pixels = vec![NEUTRAL; (size[0] * size[1]) as usize];
    pixels[1056] = 0;
    let mut source = ShroudBuffer::fixture(device, queue, size, [0.0; 2], &pixels);
    source.layout.scale = zoom;
    source.write_source_uniform(queue);
    terrain.bind_surface_line_a(device, Some(&source));
    terrain.begin_surface_lines();
    let rect = SurfaceDraw::GatedOpaqueRect {
        rect: [0, 0, 64, 32],
        word: u16::MAX,
        a_offset: [33_792, 0],
    };
    let lines = terrain.prepare_surface_lines(
        device,
        queue,
        std::iter::empty(),
        std::iter::once(rect),
        &[],
        &[],
        &[],
        SurfaceLineViewport {
            camera: [0; 2],
            clip: [0, 0, 35_328, 128],
            z_origin_y: 0,
            zoom,
        },
        |_| true,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        u16::MAX,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    terrain.draw_surface_lines(&mut encoder, &cv, &[lines]);
    let reads = [gpu.read(&mut encoder, &color)];
    let output = gpu.finish(encoder, &reads, size);
    assert_eq!(&output[0][..4], &encoded(0, format));
    assert_eq!(&output[0][4..8], &encoded(u16::MAX, format));
}

#[test]
fn cell_screen_origin_and_bounds_handle_past_map_and_extreme_cameras() {
    for rx in [0u16, 1, 15, 255] {
        for ry in [0u16, 1, 15, 255] {
            let (iso_x, iso_y) = crate::map::terrain::iso_to_screen(rx, ry, 0);
            assert_eq!(
                cell_screen_origin(i32::from(rx), i32::from(ry)),
                (iso_x as i32, iso_y as i32),
            );
        }
    }
    assert_eq!(cell_screen_origin(-1, 0), (-60, 0));
    assert_eq!(cell_screen_origin(0, -1), (0, 0));
    assert_eq!(cell_screen_origin(-2, -1), (-60, -30));

    // Past-map cells are included when the view reaches past the map edge.
    let ((rx_s, rx_e), (ry_s, ry_e)) =
        visible_cell_bounds_for(-320.0, 0.0, 640, 360, [60, 30], [4, 4])
            .expect("normal camera yields visible bounds");
    assert!(rx_s < 0 && rx_e >= 4 && ry_s < 0 && ry_e >= 4);

    // Empty map, non-finite camera, or extreme overflow coordinates return None cleanly.
    assert!(visible_cell_bounds_for(-320.0, 0.0, 640, 360, [60, 30], [0, 4]).is_none());
    assert!(visible_cell_bounds_for(f32::NAN, 0.0, 640, 360, [60, 30], [4, 4]).is_none());
    assert!(visible_cell_bounds_for(0.0, f32::INFINITY, 640, 360, [60, 30], [4, 4]).is_none());
    assert!(visible_cell_bounds_for(0.0, 3.5e10, 640, 360, [60, 30], [4, 4]).is_none());
}

#[test]
#[ignore = "requires GPU; translucent fog interpolation and retained terrain"]
fn smooth_fog_follows_world_coordinates_across_time_scroll_and_overview_zoom() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let mut interner = crate::sim::intern::StringInterner::new();
    let viewer = interner.intern("Player");
    let other = interner.intern("Other");
    let frontier = interner.intern("Frontier");
    let mut fog = FogState::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            fog.set_ground_bits_for_test(viewer, x, y, 0x18);
            fog.set_ground_bits_for_test(other, x, y, 0x18);
        }
    }
    let size = [256, 128];
    let mut plane = ShroudBuffer::new(
        device,
        queue,
        size,
        [64; 2],
        vec![],
        [0, 0],
        SHROUD_EDGE_LUT,
    );
    // A hard step between a bright and dim diamond must become a continuous
    // gradient, with no cracks in fully dim terrain even at fractional zoom.
    let frames = test_fog_diamonds();
    plane.install_fog_frames(device, queue, frames, [60, 30]);
    plane.set_translucent_fog(queue, true);
    let draw = |source: &mut ShroudBuffer, fog: &FogState, seat, x, zoom, clock| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let changed = source.rebuild_if_needed(
            device,
            queue,
            &mut encoder,
            fog,
            seat,
            x,
            640.,
            size[0],
            size[1],
            zoom,
            None,
            FogDrawOptions {
                fog_of_war: true,
                current_house_defeated: false,
            },
            clock,
        );
        let _ = queue.submit([encoder.finish()]);
        changed
    };
    let pixels = |source: &ShroudBuffer| source.read_plane(device, queue, [0; 2], size).unwrap();
    // The diagnostics can run before the encoder holding the first draw
    // is submitted. Changing format must not replace neutral light with zero.
    let mut first_draw = device.create_command_encoder(&Default::default());
    assert!(plane.rebuild_if_needed(
        device,
        queue,
        &mut first_draw,
        &fog,
        viewer,
        -128.,
        640.,
        size[0],
        size[1],
        1.,
        None,
        FogDrawOptions {
            fog_of_war: true,
            current_house_defeated: false
        },
        1,
    ));
    assert!(pixels(&plane).iter().all(|&byte| byte == NEUTRAL));
    let _ = queue.submit([first_draw.finish()]);
    assert!(pixels(&plane).iter().all(|&byte| byte == 66));
    assert!(!draw(&mut plane, &fog, viewer, -128., 1., 10_000));
    for y in 0..64 {
        for x in 0..=y {
            fog.begin_fog_reveal(viewer, (x, y), None);
            fog.set_ground_bits_for_test(frontier, x, y, 0x18);
            fog.begin_fog_reveal(frontier, (x, y), None);
        }
    }
    fog.bump_view_generation();
    assert!(draw(&mut plane, &fog, viewer, -128., 1., 10_022));
    let first = pixels(&plane);
    assert!(plane.is_fading() && (67..127).contains(&first[64 * 256 + 10]));
    let mut kept = KeptPlane::default();
    let area = [-80, 660, 100, 740];
    plane.keep(&mut kept);
    assert!(plane.shows_kept(&kept, area));
    assert!(!draw(&mut plane, &fog, viewer, -128., 1., 10_022));
    assert!(draw(&mut plane, &fog, viewer, -128., 1., 10_100));
    assert!(!plane.shows_kept(&kept, area));
    let second = pixels(&plane);
    assert!(second[64 * 256 + 10] > first[64 * 256 + 10]);
    // Panning at the same instant must not re-light the overlap.
    assert!(draw(&mut plane, &fog, viewer, -91., 1., 10_100));
    let moved = pixels(&plane);
    for (a, b) in second.chunks_exact(256).zip(moved.chunks_exact(256)) {
        assert!(a[37..].iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1));
    }
    plane.keep(&mut kept);
    assert!(draw(&mut plane, &fog, viewer, -91., 1., 11_000));
    assert!(!plane.is_fading() && !plane.shows_kept(&kept, area));
    assert!(!draw(&mut plane, &fog, viewer, -91., 1., 12_000));
    let settled = pixels(&plane);
    for row in settled.chunks_exact(256) {
        assert_eq!((row[0], row[255]), (127, 66));
        assert!(row.windows(2).all(|pair| pair[0].abs_diff(pair[1]) < 4));
    }
    assert!(draw(&mut plane, &fog, viewer, -300., 0.4, 12_000));
    for row in pixels(&plane).chunks_exact(256) {
        assert_eq!((row[0], row[255]), (127, 66));
        assert!(row.windows(2).all(|pair| pair[0].abs_diff(pair[1]) < 7));
    }
    assert!(draw(&mut plane, &fog, other, -300., 0.4, 12_001));
    assert!(pixels(&plane).iter().all(|&byte| byte == 66));
    assert!(!plane.is_fading());

    // This viewer has only direct sight and untouched shroud. Even the
    // outer taps that soften that boundary must contribute zero mist.
    for (x, zoom) in [(-128.0, 1.0), (-300.0, 0.4)] {
        assert!(draw(&mut plane, &fog, frontier, x, zoom, 12_002));
        let texels = gpu.read_float_texels(plane.gpu_source().0, [0; 2], size);
        assert!(texels.iter().any(|p| p[0] < 0.1));
        assert!(texels.iter().any(|p| p[0] > 0.49));
        assert!(texels.iter().all(|p| p[1] == 0.0));
    }
}
