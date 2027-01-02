use super::super::{BatchRenderer, UnitAtlas, UnitRaster, VxlLayer};
use super::*;

#[test]
#[ignore = "requires extracted original parts in VERA20K_SHADOW_PROBE_DIR"]
fn stock_shadow_mask_uses_production_part_pixels_and_offsets() {
    use crate::assets::{hva_file::HvaFile, vpl_file::VplFile, vxl_file::VxlFile};
    use crate::render::vxl_raster::{self, VxlRenderParams};
    let root = std::path::PathBuf::from(
        std::env::var_os("VERA20K_SHADOW_PROBE_DIR").expect("set rendering-parity root"),
    );
    let vpl = VplFile::from_bytes(
        &std::fs::read(root.join("grizzly-raster-proof/extract/voxels.vpl")).unwrap(),
    )
    .unwrap();
    for (model, folder) in [("GTNK", "aligned-native"), ("HTNK", "rhino-neutral-native")] {
        for step in (0..32u8).step_by(4) {
            let mut body = vec![0; 65536];
            for suffix in ["", "TUR", "BARL"] {
                let base = if model == "GTNK" && suffix.is_empty() {
                    root.join("grizzly-raster-proof/extract/gtnk")
                } else {
                    root.join("grizzly-part-composition/extract")
                        .join(format!("{model}{suffix}"))
                };
                let vxl = VxlFile::from_bytes(&std::fs::read(base.with_extension("VXL")).unwrap())
                    .unwrap();
                let hva = HvaFile::from_bytes(&std::fs::read(base.with_extension("HVA")).unwrap())
                    .unwrap();
                let sprite = vxl_raster::render_vxl(
                    &vxl,
                    Some(&hva),
                    &VxlRenderParams {
                        facing: step * 8,
                        ..Default::default()
                    },
                    Some(&vpl),
                    false,
                );
                // Retail GTNK/HTNK TurretOffset is zero in these static scenes.
                // Each production part's own native/padded offset is its anchor.
                composite_mask_part(
                    &mut body,
                    &sprite.palette_indices,
                    sprite.width,
                    sprite.height,
                    [128 + sprite.offset_x as i32, 128 + sprite.offset_y as i32],
                );
            }
            let native = std::fs::read(
                root.join("grizzly-part-composition")
                    .join(folder)
                    .join(format!("{step:02}.bin")),
            )
            .unwrap();
            assert_eq!(
                body.iter()
                    .zip(native)
                    .filter(|(a, b)| (**a != 0) != (*b != 0))
                    .count(),
                0,
                "{model} {step} all body mask pixels"
            );
        }
    }
    eprintln!(
        "16 original Unit composed masks match current production part offsets/nonzero pixels"
    );
}

fn sample_indices(
    gpu: &crate::render::terrain_draw_gpu_tests::Gpu,
    atlas: &UnitAtlas,
    key: &UnitSpriteKey,
) -> Vec<u8> {
    let entry = atlas.get(key).unwrap();
    let texture = &atlas.pages[entry.page];
    let origin = [
        (entry.uv_origin[0] * texture.width as f32).round() as u32,
        (entry.uv_origin[1] * texture.height as f32).round() as u32,
    ];
    gpu.read_uint_texels(&texture.view, origin, entry.pixel_size.map(|v| v as u32))
}

#[test]
#[ignore = "requires GPU; native Jumpjet mask controls through atlas and pose-page upload"]
fn jumpjet_native_masks_keep_ground_flight_and_frame_payloads_separate() {
    use crate::assets::{hva_file::HvaFile, vxl_file::VxlFile};
    use crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG;
    use crate::render::unit_pose_cache::VxlPoseFrameCache;
    use crate::render::vxl_raster::{self, VxlRenderParams};
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let fixture = crate::test_fixture::json("tools/voxel_oracle/unit_shadow.json");
    let data = &fixture["generated"];
    let decode = |s: &str| {
        s.as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>()
    };
    let vxl = VxlFile::from_bytes(&decode(data["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&decode(data["hva"].as_str().unwrap())).unwrap();
    let body_key = UnitSpriteKey {
        type_id: "native-unit".into(),
        turret_index: 0,
        facing: 0,
        layer: VxlLayer::Body,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let mut cached = vec![UnitRaster::from_pixels(
        body_key.clone(),
        decode(data["body"].as_str().unwrap()),
        [256, 256],
        [-128., -128.],
    )];
    let key_for = |caller: &serde_json::Value| UnitSpriteKey {
        type_id: "native-unit".into(),
        turret_index: 0,
        facing: vxl_raster::voxel_facing_step_u16(
            caller["input"]["primary"].as_u64().unwrap() as u16
        ) * 8,
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: caller["input"]["slope"].as_u64().unwrap_or(0) as u8,
        barrel_pitch: 0,
    };
    for case in data["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let key = key_for(caller);
        if cached.iter().any(|s| s.key == key) {
            continue;
        }
        let params = VxlRenderParams {
            facing: key.facing,
            slope_type: key.slope_type,
            ..Default::default()
        };
        let sprite = vxl_raster::shadow::render(&vxl, Some(&hva), &params, 0, true).unwrap();
        let center = vxl_raster::shadow::center(&vxl, Some(&hva), &params, 0, 0.5);
        for frame in [0, GROUNDED_SHADOW_FRAME_FLAG] {
            let mut key = key.clone();
            key.frame = frame;
            cached.push(UnitRaster {
                key,
                sprite: sprite.clone(),
                native_draw_bounds: Some([
                    sprite.offset_x as i32,
                    sprite.offset_y as i32,
                    sprite.width as i32,
                    sprite.height as i32,
                ]),
                shadow_center: center,
            });
        }
    }
    let mut atlas = UnitAtlas::from_test_sprites(cached);
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    let expected = |case: &serde_json::Value| {
        let r = &case["rect"];
        let [x, y, w, h] = [2, 3, 4, 5].map(|i| r[i].as_u64().unwrap() as usize);
        let mut full = vec![0; 65536];
        for p in case["pixels"].as_array().unwrap() {
            full[p[0].as_u64().unwrap() as usize] = p[1].as_u64().unwrap() as u8;
        }
        (y..y + h)
            .flat_map(|row| full[row * 256 + x..row * 256 + x + w].iter().copied())
            .collect::<Vec<_>>()
    };
    let parts = [UnitShadowPart {
        entry: atlas.get(&body_key).unwrap(),
        point: [0, 0],
        posed: false,
    }];
    let mut poses = VxlPoseFrameCache::default();
    // The body page fills first: shadow upload must select its own later page.
    let opaque = poses.fill_test_page();
    let mut fresh_first = None;
    for case in data["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let key = key_for(caller);
        if !caller["body_mask_present"].as_bool().unwrap() {
            assert_eq!(sample_indices(&gpu, &atlas, &key), expected(case));
            continue;
        }
        let offset =
            std::array::from_fn(|i| caller["renderer"]["mask_offset"][i].as_i64().unwrap() as i32);
        let entry = poses
            .render_unit_shadow(&atlas, &key, offset, parts)
            .unwrap();
        fresh_first.get_or_insert(entry);
        poses.submit(&gpu.device, &gpu.queue, &batch);
        let tex = poses.page_texture(entry.page).unwrap();
        assert_eq!(
            gpu.read_uint_texels(
                &tex.view,
                entry
                    .uv_origin
                    .map(|v| (v * tex.width as f32).round() as u32),
                entry.pixel_size.map(|v| v as u32)
            ),
            expected(case)
        );
        let repeated = poses
            .render_unit_shadow(&atlas, &key, offset, parts)
            .unwrap();
        assert_eq!(
            (repeated.page, repeated.uv_origin),
            (entry.page, entry.uv_origin)
        );
    }
    let key = key_for(&fixture["callers"][0]);
    let mut grounded = key.clone();
    grounded.frame |= GROUNDED_SHADOW_FRAME_FLAG;
    assert!(atlas.prepare_native_shadow_with(&grounded, 0, |body| {
        poses.stamp_shadow_parts(&atlas, parts, body)
    }));
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    assert_eq!(
        sample_indices(&gpu, &atlas, &grounded),
        expected(&data["cases"][0])
    );
    assert_eq!(
        sample_indices(&gpu, &atlas, &key),
        expected(&data["cases"][4]),
        "ground upload cannot mutate the high-flight stencil"
    );
    assert!(
        atlas.prepare_native_shadow_with(&grounded, 0, |_| panic!("retained mask reread source"))
    );
    let posed = [UnitShadowPart {
        entry: opaque,
        point: [0, 0],
        posed: true,
    }];
    let masked = poses
        .render_unit_shadow(&atlas, &key, [0, 15], posed)
        .unwrap();
    poses.submit(&gpu.device, &gpu.queue, &batch);
    let tex = poses.page_texture(masked.page).unwrap();
    assert!(
        gpu.read_uint_texels(
            &tex.view,
            masked
                .uv_origin
                .map(|v| (v * tex.width as f32).round() as u32),
            masked.pixel_size.map(|v| v as u32)
        )
        .iter()
        .all(|&p| p == 0),
        "frame-local body pixels must participate in the mask"
    );
    let first = fresh_first.unwrap();
    let started = std::time::Instant::now();
    for _ in 0..20_000 {
        let hit = poses
            .render_unit_shadow(&atlas, &key, [0, 0], parts)
            .unwrap();
        assert_eq!((hit.page, hit.uv_origin), (first.page, first.uv_origin));
    }
    eprintln!(
        "20k shared same-frame low-flight masks: {:?}",
        started.elapsed()
    );
    poses.begin_frame();
    let next = poses
        .render_unit_shadow(&atlas, &key, [0, 0], parts)
        .unwrap();
    assert_eq!(
        (next.page, next.uv_origin),
        (first.page, first.uv_origin),
        "stable atlas-only shadow masks survive begin_frame without re-uploading"
    );
    let posed_after = poses
        .render_unit_shadow(&atlas, &key, [0, 15], posed)
        .unwrap();
    assert_ne!(
        posed_after.page, masked.page,
        "begin_frame must discard frame-local posed shadow-source identities"
    );
    poses.submit(&gpu.device, &gpu.queue, &batch);
    let tex = poses.page_texture(next.page).unwrap();
    assert_eq!(
        gpu.read_uint_texels(
            &tex.view,
            next.uv_origin
                .map(|v| (v * tex.width as f32).round() as u32),
            next.pixel_size.map(|v| v as u32)
        ),
        expected(&data["cases"][0])
    );
    let posed_tex = poses.page_texture(posed_after.page).unwrap();
    assert!(
        gpu.read_uint_texels(
            &posed_tex.view,
            posed_after
                .uv_origin
                .map(|v| (v * posed_tex.width as f32).round() as u32),
            posed_after.pixel_size.map(|v| v as u32)
        )
        .iter()
        .any(|&p| p != 0),
        "cleared frame-local page must not reuse the previous frame's opaque mask"
    );
}

#[test]
#[ignore = "requires GPU; actual atlas placement/upload, mask first fill/hit and a later picture"]
fn shadow_first_fill_hits_and_later_pictures_keep_payloads() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let make = |layer, pixels: Vec<u8>, width, height, offset: [f32; 2]| {
        UnitRaster::from_pixels(
            UnitSpriteKey {
                type_id: "generated".into(),
                turret_index: 0,
                facing: 0,
                layer,
                frame: 0,
                slope_type: 0,
                barrel_pitch: 0,
            },
            pixels,
            [width, height],
            offset,
        )
    };
    let mut shadow = make(VxlLayer::Shadow, vec![1; 24], 6, 4, [-3., -2.]);
    let hd = std::sync::Arc::new(crate::render::vxl_raster::VxlHd {
        palette_indices: vec![1; 96],
        depth: Vec::new(),
    });
    shadow.sprite.hd = Some(hd.clone());
    let cache = vec![
        make(
            VxlLayer::Body,
            vec![33, 0, 33, 0, 0, 33, 0, 33],
            4,
            2,
            [-2., -1.],
        ),
        shadow,
    ];
    let shadow_key = cache[1].key.clone();
    let body_key = cache[0].key.clone();
    let mut atlas = UnitAtlas::from_test_sprites(cache);
    let body = atlas.get(&body_key).unwrap();
    let read_hd = |atlas: &UnitAtlas| {
        let entry = atlas.get(&shadow_key).unwrap();
        let view = atlas.hd_pages[entry.page].as_ref().unwrap();
        let page = &atlas.pages[entry.page];
        let size = [page.width, page.height];
        let origin =
            std::array::from_fn(|i| 2 * (size[i] as f32 * entry.uv_origin[i]).round() as u32);
        gpu.read_uint_texels(view, origin, [12, 8])
    };
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    assert!(
        atlas.hd_pages.is_empty(),
        "normal zoom allocated an HD texture"
    );
    atlas.set_hd_voxels(true);
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    assert_eq!(read_hd(&atlas), hd.palette_indices);
    let page = atlas.get(&shadow_key).unwrap().page;
    assert_ne!(
        page, body.page,
        "native-only body must use the fallback binding"
    );
    assert!(atlas.hd_pages[body.page].is_none());
    assert_eq!(atlas.pages[page].view, atlas.pages[body.page].view);
    assert_eq!(atlas.statistics().unwrap().pages.len(), 1);
    let origin = atlas.get(&shadow_key).unwrap().uv_origin;
    assert_eq!(origin, [5.0 / atlas.pages[page].width as f32, 0.0]);
    let texture = atlas.hd_pages[page].as_ref().unwrap().texture();
    assert_eq!(texture.format(), wgpu::TextureFormat::R8Uint);
    let first_height = texture.height();
    assert!(first_height < 2 * atlas.pages[page].height);
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, [(body, [0., 0.])]));
    atlas.upload(&gpu.device, &gpu.queue, &batch);

    let expected = vec![
        1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1,
    ];
    let expected_hd: Vec<_> = (0..96)
        .map(|i| expected[(i / 24) * 6 + (i % 12) / 2])
        .collect();
    assert_eq!(read_hd(&atlas), expected_hd);
    assert_eq!(sample_indices(&gpu, &atlas, &shadow_key), expected);
    let pool_size = |pixels: &[u8]| {
        crate::render::voxel_image_cache::sprite_pool_bytes(pixels, [6, 4], [-3., -2.], None)
    };
    assert_eq!(
        atlas.shadow_pool_bytes(&shadow_key),
        Some(pool_size(&expected))
    );
    assert_eq!(atlas.pool_bytes(&shadow_key), Some(pool_size(&[1; 24])));
    let bomb = std::iter::from_fn(|| -> Option<(UnitSpriteEntry, [f32; 2])> {
        panic!("cache hit read new body")
    });
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, bomb));
    // A picture drawn later goes beside the resident ones on their shelf and
    // moves nothing, so the uploaded mask stays where queued draws reference
    // it, and its own upload overwrites none of their texels.
    let resident_shadow = atlas.get(&shadow_key).unwrap();
    let mut turret = make(VxlLayer::Turret, vec![57; 320], 40, 8, [-20., -4.]);
    turret.sprite.hd = Some(std::sync::Arc::new(crate::render::vxl_raster::VxlHd {
        palette_indices: vec![57; 4 * 320],
        depth: Vec::new(),
    }));
    let turret_key = turret.key.clone();
    atlas.place_test_sprite(turret);
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    assert!(atlas.hd_pages[page].as_ref().unwrap().texture().height() > first_height);
    assert_eq!(
        read_hd(&atlas),
        expected_hd,
        "growth lost the earlier masked shadow"
    );
    assert!(
        atlas
            .resident
            .borrow()
            .pictures
            .iter()
            .all(|p| p.pending_hd.is_none())
    );
    let grown_shadow = atlas.get(&shadow_key).unwrap();
    assert_eq!(
        (grown_shadow.page, grown_shadow.uv_origin),
        (resident_shadow.page, resident_shadow.uv_origin)
    );
    assert_eq!(atlas.get(&turret_key).unwrap().page, resident_shadow.page);
    assert!(atlas.prepare_native_shadow(&shadow_key, 0, []));
    assert_eq!(sample_indices(&gpu, &atlas, &shadow_key), expected);
    assert_eq!(
        sample_indices(&gpu, &atlas, &body_key),
        vec![33, 0, 33, 0, 0, 33, 0, 33]
    );
    assert_eq!(sample_indices(&gpu, &atlas, &turret_key), vec![57; 320]);
    let start = std::time::Instant::now();
    for _ in 0..20_000 {
        assert!(atlas.prepare_native_shadow(&shadow_key, 0, []));
    }
    eprintln!(
        "20k stable shadow cache-hit CPU lookup: {:?}; no mask reads/uploads",
        start.elapsed()
    );
    // A flush composes from the untouched template, even after upload.
    assert!(atlas.prepare_native_shadow(&shadow_key, 1, [(body, [50., 50.])]));
    atlas.upload(&gpu.device, &gpu.queue, &batch);
    assert_eq!(sample_indices(&gpu, &atlas, &shadow_key), [1; 24]);
    assert_eq!(
        read_hd(&atlas),
        hd.palette_indices,
        "flush lost the stencil template"
    );
    assert_eq!(
        atlas.shadow_pool_bytes(&shadow_key),
        Some(pool_size(&[1; 24]))
    );
}

/// Shadow composition finds a part's source by its atlas placement and a
/// template by key, through the index placement keeps, without walking every
/// resident sprite; an unknown rectangle stamps nothing.
#[test]
fn shadow_sources_are_found_by_placement_and_key() {
    let key = |layer| UnitSpriteKey {
        type_id: "indexed".into(),
        turret_index: 0,
        facing: 0,
        layer,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let sprite =
        |layer, pixels: Vec<u8>| UnitRaster::from_pixels(key(layer), pixels, [2, 2], [0., 0.]);
    let atlas = UnitAtlas::from_test_sprites(vec![
        sprite(VxlLayer::Body, vec![7, 0, 0, 7]),
        sprite(VxlLayer::Shadow, vec![0, 9, 9, 0]),
    ]);
    let shadow = atlas.get(&key(VxlLayer::Shadow)).unwrap();

    let mut body = ShadowBody::new(false);
    assert!(atlas.stamp_shadow_part(&mut body, &shadow, [10, 20]));
    let stamped =
        [20 * 256 + 10, 20 * 256 + 11, 21 * 256 + 10, 21 * 256 + 11].map(|i| body.native[i]);
    assert_eq!(stamped, [0, 1, 1, 0]);
    let elsewhere = UnitSpriteEntry {
        page: shadow.page + 1,
        ..shadow
    };
    assert!(!atlas.stamp_shadow_part(&mut body, &elsewhere, [0, 0]));
    // A new placement changes the lookup rectangle. Source lookup still
    // uses the first template, just as a walk in insertion order would.
    atlas.place_test_sprite(sprite(VxlLayer::Shadow, vec![1; 4]));
    let moved = atlas.get(&key(VxlLayer::Shadow)).unwrap();
    assert_ne!(shadow.uv_origin, moved.uv_origin);
    assert!(!atlas.stamp_shadow_part(&mut body, &shadow, [0, 0]));
    assert!(atlas.stamp_shadow_part(&mut body, &moved, [0, 0]));
    assert_eq!(
        [
            body.native[0],
            body.native[1],
            body.native[256],
            body.native[257]
        ],
        [0, 1, 1, 0]
    );
    let resident = atlas.resident.borrow();
    let template = resident.rendered_by_key(&key(VxlLayer::Body)).unwrap();
    assert_eq!(template.pixels, [7, 0, 0, 7]);
}

#[test]
fn hd_shadow_keeps_subpixel_edges_through_a_deferred_first_upload() {
    let part = |layer, pixels, samples| {
        let key = UnitSpriteKey {
            type_id: "generated".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let mut raster = UnitRaster::from_pixels(key, pixels, [2, 1], [0., 0.]);
        raster.sprite.hd = Some(std::sync::Arc::new(crate::render::vxl_raster::VxlHd {
            palette_indices: samples,
            depth: Vec::new(),
        }));
        raster
    };
    // A hole in the left native pixel, and a barrel extending into the
    // transparent right one. Neither may be rounded to the native outline.
    let body = part(VxlLayer::Body, vec![3, 0], vec![0, 2, 3, 0, 3, 0, 0, 4]);
    let shadow = part(VxlLayer::Shadow, vec![1; 2], vec![1; 8]);
    let key = shadow.key.clone();
    let body_key = body.key.clone();
    let atlas = UnitAtlas::from_test_sprites(vec![body, shadow]);
    let entry = atlas.get(&body_key).unwrap();
    assert!(atlas.prepare_native_shadow(&key, 0, [(entry, [0., 0.])]));
    let masked = atlas
        .masked_shadow(&key, [0, 0], true, |mask| {
            atlas.stamp_shadow_part(mask, &entry, [128, 128])
        })
        .unwrap();
    assert_eq!(masked.palette_indices, [0, 1]);
    let expected = [1, 0, 0, 1, 0, 1, 1, 0];
    assert_eq!(masked.hd.unwrap().palette_indices, expected);
    assert_eq!(
        atlas.picture(&key).unwrap().pending_hd.as_deref(),
        Some(expected.as_slice())
    );
    assert!(atlas.prepare_native_shadow(&key, 1, [(entry, [50., 0.])]));
    assert_eq!(atlas.resident.borrow().hd_uploads.len(), 2);
    assert_eq!(
        atlas.picture(&key).unwrap().pending_hd.as_deref(),
        Some([1; 8].as_slice())
    );
}

#[test]
fn hd_shadow_refreshes_only_the_pose_coverage_on_first_zoom() {
    let key = UnitSpriteKey {
        type_id: "generated".into(),
        turret_index: 0,
        facing: 0,
        layer: VxlLayer::Shadow,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let mut shadow = UnitRaster::from_pixels(key.clone(), vec![1], [1, 1], [0., 0.]);
    shadow.sprite.hd = Some(std::sync::Arc::new(crate::render::vxl_raster::VxlHd {
        palette_indices: vec![1; 4],
        depth: Vec::new(),
    }));
    let mut atlas = UnitAtlas::from_test_sprites(vec![shadow]);
    let native = |body: &mut ShadowBody| {
        body.stamp_pose(&[3], None, [1, 1], [128, 128]);
        true
    };
    let zoomed = |body: &mut ShadowBody| {
        body.stamp_pose(&[3], Some(&[3, 0, 0, 3]), [1, 1], [128, 128]);
        true
    };
    // A temporary native pose needs neither a second mask nor HD output.
    let local = atlas
        .masked_shadow(&key, [0, 0], false, |body| {
            assert!(!body.needs_coverage());
            native(body)
        })
        .unwrap();
    assert_eq!(local.palette_indices, [0]);
    assert!(local.hd.is_none());

    assert!(atlas.prepare_native_shadow_with(&key, 0, native));
    assert!(atlas.prepare_native_shadow_with(&key, 0, |_| panic!("native cache miss")));
    let pending = atlas.resident.borrow().uploads.len();
    let pool = atlas.shadow_pool_bytes(&key);
    let first_zoom = atlas
        .masked_shadow(&key, [0, 0], true, zoomed)
        .unwrap()
        .hd
        .unwrap();
    assert_eq!(first_zoom.palette_indices, [0, 1, 1, 0]);
    atlas.set_hd_voxels(true);
    assert!(atlas.prepare_native_shadow_with(&key, 0, zoomed));
    assert_eq!(
        atlas.picture(&key).unwrap().pending_hd.as_deref(),
        Some(first_zoom.palette_indices.as_slice())
    );
    assert_eq!(atlas.resident.borrow().uploads.len(), pending);
    assert_eq!(atlas.shadow_pool_bytes(&key), pool);
    assert!(atlas.prepare_native_shadow_with(&key, 0, |_| panic!("repeated HD refresh")));
}

#[test]
fn packed_coverage_preserves_each_sample_across_odd_rows() {
    // Every nibble occurs, including a partially filled final byte.
    let mut samples = vec![0; 5 * 5 * 4];
    for i in 0..25 {
        let at = (i / 5) * 20 + (i % 5) * 2;
        for (bit, offset) in [0, 1, 10, 11].into_iter().enumerate() {
            samples[at + offset] = ((i >> bit) & 1) as u8;
        }
    }
    let coverage = Coverage::new(&samples, 5);
    for i in 0..25 {
        assert_eq!(coverage.mask(i), (i & 15) as u8);
    }
    assert_eq!(coverage.masked(5, |_, _| 0), samples);
    assert_eq!(coverage.masked(5, |_, _| 15), vec![0; 100]);
}

#[test]
fn tilted_shadow_template_masks_body_pixels_with_offset() {
    let template = || crate::render::vxl_raster::VxlSprite {
        palette_indices: vec![9; 16],
        depth: Vec::new(),
        width: 4,
        height: 4,
        offset_x: -2.0,
        offset_y: -2.0,
        hd: None,
    };
    let masked = masked_shadow_sprite(template(), None, [0, 0], false, |body| {
        body.stamp(&[1], None, [1, 1], [127, 127]);
        true
    })
    .unwrap();
    let mut expected = vec![9; 16];
    expected[5] = 0;
    assert_eq!(masked.palette_indices, expected);
    assert!(masked_shadow_sprite(template(), None, [0, 0], false, |_| false).is_none());
    let shifted = masked_shadow_sprite(template(), Some([0.0, 0.0]), [1, 0], false, |body| {
        body.stamp(&[1], None, [1, 1], [127, 127]);
        true
    })
    .unwrap();
    let mut expected = vec![9; 16];
    expected[4] = 0;
    assert_eq!(shifted.palette_indices, expected);
}
