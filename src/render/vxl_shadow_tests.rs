use super::*;
use serde_json::Value;

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| u8::from_str_radix(std::str::from_utf8(v).unwrap(), 16).unwrap())
        .collect()
}

fn check(sprite: &VxlSprite, case: &Value, label: &str) {
    let rect: Vec<i32> = case["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(
        [
            sprite.offset_x as i32,
            sprite.offset_y as i32,
            sprite.width as i32,
            sprite.height as i32
        ],
        [rect[0], rect[1], rect[4], rect[5]],
        "{label} crop/placement"
    );
    let mut full = vec![0; 65536];
    for p in case["pixels"].as_array().unwrap() {
        full[p[0].as_u64().unwrap() as usize] = p[1].as_u64().unwrap() as u8;
    }
    let mut expected = Vec::new();
    for y in rect[3]..rect[3] + rect[5] {
        let p = (y * 256 + rect[2]) as usize;
        expected.extend_from_slice(&full[p..p + rect[4] as usize]);
    }
    let errors = sprite
        .palette_indices
        .iter()
        .zip(&expected)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(errors, 0, "{label} complete cropped stencil");
}

#[test]
fn native_generated_shadow_geometry_and_body_mask() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(fixture["hva"].as_str().unwrap())).unwrap();
    let body = bytes(fixture["body"].as_str().unwrap());
    for case in fixture["cases"].as_array().unwrap() {
        let step = case["step"].as_u64().unwrap() as u8;
        let mut sprite = render(
            &vxl,
            Some(&hva),
            &VxlRenderParams {
                facing: step * 8,
                ..Default::default()
            },
            0,
            false,
        )
        .unwrap();
        if case["masked"].as_bool().unwrap() {
            mask_body(
                &mut sprite.palette_indices,
                sprite.width,
                [sprite.offset_x as i32, sprite.offset_y as i32],
                &body,
                [0, 0],
            )
            .unwrap();
        }
        check(
            &sprite,
            case,
            &format!("synthetic step{step} masked{}", case["masked"]),
        );
    }
    assert_eq!(fixture["cases"].as_array().unwrap().len(), 64);
    assert!(
        render(
            &vxl,
            Some(&hva),
            &VxlRenderParams {
                frame: 1,
                ..Default::default()
            },
            0,
            false,
        )
        .is_none()
    );
    assert!(
        render(
            &vxl,
            Some(&hva),
            &VxlRenderParams {
                slope_type: 17,
                ..Default::default()
            },
            0,
            false,
        )
        .is_none()
    );
}

fn aircraft_params(caller: &Value) -> VxlRenderParams {
    let input = &caller["input"];
    let fly = input["locomotor"] == "Fly";
    let facing = input[if fly { "secondary" } else { "primary" }]
        .as_u64()
        .unwrap() as u16;
    VxlRenderParams {
        facing: super::super::voxel_facing_step_u16(facing) * 8,
        slope_type: if fly && input["dropship"].as_bool().unwrap_or(false) {
            0
        } else {
            input["slope"].as_u64().unwrap_or(0) as u8
        },
        ..Default::default()
    }
}

#[test]
fn native_aircraft_shadow_half_viewer_selected_section_and_slope() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/aircraft_shadow.json",
    ))
    .unwrap();
    let data = &fixture["generated"];
    let vxl = VxlFile::from_bytes(&bytes(data["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(data["hva"].as_str().unwrap())).unwrap();
    for case in data["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let sprite = render(
            &vxl,
            Some(&hva),
            &aircraft_params(caller),
            case["shadow_index"].as_i64().unwrap() as i32,
            case["considered_aircraft"].as_bool().unwrap(),
        )
        .unwrap();
        check(&sprite, case, &format!("aircraft generated {case}"));
    }
    assert!(render(&vxl, Some(&hva), &Default::default(), -1, true).is_none());
    assert!(render(&vxl, Some(&hva), &Default::default(), 4, true).is_none());
}

#[test]
fn phobos_jumpjet_tilt_rotates_shadow_past_the_native_gate() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(fixture["hva"].as_str().unwrap())).unwrap();
    let params = VxlRenderParams::default();
    let render_with = |tilt| {
        render_sections_with_hd_tilt(
            &vxl,
            Some(&hva),
            &params,
            &[ShadowSection::single(0)],
            1.0,
            false,
            tilt,
        )
        .unwrap()
    };
    let base = render_with(None);
    let below_gate = render_with(Some([0.004, -0.004]));
    assert_eq!(
        (
            below_gate.width,
            below_gate.height,
            below_gate.offset_x,
            below_gate.offset_y
        ),
        (base.width, base.height, base.offset_x, base.offset_y),
        "native hook ignores both angles below 0.005"
    );
    assert_eq!(
        below_gate.palette_indices, base.palette_indices,
        "native hook ignores both angles below 0.005"
    );
    let tilt = [0.12, 0.2];
    let tilted = render_with(Some(tilt));
    assert!(
        tilted.width != base.width
            || tilted.height != base.height
            || tilted.offset_x != base.offset_x
            || tilted.offset_y != base.offset_y
            || tilted.palette_indices != base.palette_indices,
        "Phobos shadow tilt must change the stencil"
    );
    let expected = {
        let matrix = draw_matrix(&vxl, Some(&hva), &params, 0, Some(0), None).unwrap();
        let (sin, cos) = crate::util::voxel_pose::voxel_table_rotation(tilt[0]);
        let matrix = crate::util::native_affine::rotate_x(matrix, sin, cos);
        let (sin, cos) = crate::util::voxel_pose::voxel_table_rotation(tilt[1]);
        crate::util::native_affine::rotate_y(matrix, sin, cos)
    };
    let actual = draw_matrix(&vxl, Some(&hva), &params, 0, Some(0), Some(tilt)).unwrap();
    for column in 0..4 {
        for row in 0..4 {
            assert!(
                (actual.col(column)[row] - expected.col(column)[row]).abs() < 1e-6,
                "column {column} row {row}: {} vs {}",
                actual.col(column)[row],
                expected.col(column)[row]
            );
        }
    }
}

fn unit_shadow_params(caller: &Value) -> VxlRenderParams {
    VxlRenderParams {
        facing: super::super::voxel_facing_step_u16(
            caller["input"]["primary"].as_u64().unwrap() as u16
        ) * 8,
        slope_type: caller["input"]["slope"].as_u64().unwrap_or(0) as u8,
        ..Default::default()
    }
}

#[test]
fn native_jumpjet_unit_shadow_low_flight_mask_offsets() {
    let fixture = crate::test_fixture::json("tools/voxel_oracle/unit_shadow.json");
    let data = &fixture["generated"];
    let vxl = VxlFile::from_bytes(&bytes(data["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(data["hva"].as_str().unwrap())).unwrap();
    let body = bytes(data["body"].as_str().unwrap());
    for case in data["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let mut sprite = render(&vxl, Some(&hva), &unit_shadow_params(caller), 0, true).unwrap();
        if caller["body_mask_present"].as_bool().unwrap() {
            let fractional_center =
                center(&vxl, Some(&hva), &unit_shadow_params(caller), 0, 0.5).unwrap();
            let sample_offset = body_sample_offset(
                fractional_center,
                std::array::from_fn(|i| {
                    caller["renderer"]["mask_offset"][i].as_i64().unwrap() as i32
                }),
            )
            .unwrap();
            assert_eq!(
                std::array::from_fn::<_, 2, _>(|i| ftol(load(fractional_center[i]).unwrap())
                    .unwrap()
                    + sample_offset[i]),
                std::array::from_fn(|i| case["quad_origin_after"][i].as_i64().unwrap() as i32),
                "native final body-sample origin"
            );
            mask_body(
                &mut sprite.palette_indices,
                sprite.width,
                [sprite.offset_x as i32, sprite.offset_y as i32],
                &body,
                sample_offset,
            )
            .unwrap();
        }
        check(
            &sprite,
            case,
            &format!("Unit native caller {}", case["caller"]),
        );
    }
    assert_eq!(data["cases"].as_array().unwrap().len(), 7);
}

#[test]
fn retail_kirov_shadow_matches_original_unit_caller_and_stencil() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let fixture = crate::test_fixture::json("tools/voxel_oracle/unit_shadow.json");
    let data = &fixture["retail"];
    for name in ["ZEP.VXL", "ZEP.HVA", "VOXELS.VPL"] {
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(name).unwrap()),
            data["sha256"][name].as_str().unwrap(),
            "{name}"
        );
    }
    let vxl = VxlFile::from_bytes(assets.get_ref("ZEP.VXL").unwrap()).unwrap();
    let hva = HvaFile::from_bytes(assets.get_ref("ZEP.HVA").unwrap()).unwrap();
    for case in data["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let sprite = render(&vxl, Some(&hva), &unit_shadow_params(caller), 0, true).unwrap();
        check(
            &sprite,
            case,
            &format!("retail Unit ZEP caller {}", case["caller"]),
        );
    }
    assert_eq!(data["cases"].as_array().unwrap().len(), 4);
}

#[test]
fn retail_harrier_shadow_matches_original_caller_and_stencil() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/aircraft_shadow.json",
    ))
    .unwrap();
    let stock = &fixture["retail"];
    for name in ["FALC.VXL", "FALC.HVA", "VOXELS.VPL"] {
        let raw = assets.get_ref(name).expect(name);
        assert_eq!(
            crate::util::sha256::sha256_hex(raw),
            stock["sha256"][name].as_str().unwrap(),
            "{name}"
        );
    }
    let vxl = VxlFile::from_bytes(assets.get_ref("FALC.VXL").unwrap()).unwrap();
    let hva = HvaFile::from_bytes(assets.get_ref("FALC.HVA").unwrap()).unwrap();
    for case in stock["cases"].as_array().unwrap() {
        let caller = &fixture["callers"][case["caller"].as_u64().unwrap() as usize];
        let sprite = render(&vxl, Some(&hva), &aircraft_params(caller), 0, true).unwrap();
        check(
            &sprite,
            case,
            &format!("retail ORCA caller {}", case["caller"]),
        );
    }
}

/// `VoxelAnimClass::DrawIt`'s shadow (`0x00749CBE..0x00749CE8`): the bounce
/// drawing matrix itself, the identity viewer, no HVA and no mask.
#[test]
fn tumbling_piece_shadow_matches_original_execution() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/tumble_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    for case in cases {
        let shadow = &case["shadow"];
        let bits: Vec<u32> = shadow["input_matrix_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|word| word.as_u64().unwrap() as u32)
            .collect();
        let matrix =
            super::super::hva_to_mat4(&std::array::from_fn(|i| f32::from_bits(bits[i])), 1.0);
        let sprite = render_matrix(&vxl, matrix, 0, 1.0).unwrap();
        check(
            &sprite,
            shadow,
            &format!("flight {} tick {}", case["flight"], case["tick"]),
        );
    }
    assert_eq!(cases.len(), 24);
}

#[test]
#[ignore = "requires original stock shadow evidence and extracted art in VERA20K_SHADOW_PROBE_DIR"]
fn stock_shadow_geometry_and_native_composed_body_masks() {
    let root = std::path::PathBuf::from(
        std::env::var_os("VERA20K_SHADOW_PROBE_DIR").expect("set rendering-parity root"),
    );
    let mut compared = 0;
    for (file, masked) in [
        ("shadow-geometry-native.json", false),
        ("shadow-mask-geometry-native.json", true),
    ] {
        let fixture: Value = serde_json::from_slice(
            &std::fs::read(root.join("voxel-shadow-proof").join(file)).unwrap(),
        )
        .unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let model = case["model"].as_str().unwrap();
            let step = case["facing_step"].as_u64().unwrap() as u8;
            let (folder, prefix, ve, he) = if model == "GTNK" {
                ("grizzly-raster-proof/extract", "gtnk", "vxl", "hva")
            } else {
                ("grizzly-part-composition/extract", "HTNK", "VXL", "HVA")
            };
            let vxl = VxlFile::from_bytes(
                &std::fs::read(root.join(folder).join(format!("{prefix}.{ve}"))).unwrap(),
            )
            .unwrap();
            let hva = HvaFile::from_bytes(
                &std::fs::read(root.join(folder).join(format!("{prefix}.{he}"))).unwrap(),
            )
            .unwrap();
            let mut sprite = render(
                &vxl,
                Some(&hva),
                &VxlRenderParams {
                    facing: step * 8,
                    ..Default::default()
                },
                0,
                false,
            )
            .unwrap();
            if masked {
                let folder = if model == "GTNK" {
                    "aligned-native"
                } else {
                    "rhino-neutral-native"
                };
                let body = std::fs::read(
                    root.join("grizzly-part-composition")
                        .join(folder)
                        .join(format!("{step:02}.bin")),
                )
                .unwrap();
                mask_body(
                    &mut sprite.palette_indices,
                    sprite.width,
                    [sprite.offset_x as i32, sprite.offset_y as i32],
                    &body,
                    [0, 0],
                )
                .unwrap();
            }
            check(&sprite, case, &format!("{model} {step} masked{masked}"));
            compared += 1;
        }
    }
    assert_eq!(compared, 80);
    eprintln!("native stock shadow stencil/crop: 64 unmasked + 16 actual native body masks passed");
}

fn plain_sprite(offset: [f32; 2], width: u32, height: u32, marked: &[(u32, u32)]) -> VxlSprite {
    let mut palette_indices = vec![0u8; (width * height) as usize];
    for (x, y) in marked {
        palette_indices[(y * width + x) as usize] = 1;
    }
    VxlSprite {
        palette_indices,
        depth: Vec::new(),
        width,
        height,
        offset_x: offset[0],
        offset_y: offset[1],
        hd: None,
    }
}

/// Phobos `ShadowIndices=` composes every listed section's stencil into one
/// sprite over the union of their crops.
#[test]
fn shadow_sections_compose_the_union_of_their_crops() {
    let left = plain_sprite([10.0, 20.0], 3, 2, &[(0, 0), (2, 1)]);
    let right = plain_sprite([12.0, 18.0], 2, 4, &[(1, 0), (0, 3)]);
    let composed = compose(left, right);
    assert_eq!(
        [
            composed.offset_x as i32,
            composed.offset_y as i32,
            composed.width as i32,
            composed.height as i32
        ],
        [10, 18, 4, 4]
    );
    let mark = |x: i32, y: i32| {
        composed.palette_indices
            [((y - 18) as usize) * (composed.width as usize) + (x - 10) as usize]
    };
    // The left sprite's marks, shifted into the union's origin.
    assert_eq!(mark(10, 20), 1);
    assert_eq!(mark(12, 21), 1);
    // The right sprite's marks.
    assert_eq!(mark(13, 18), 1);
    // Untouched pixels stay transparent.
    assert_eq!(mark(11, 18), 0);
    assert!(composed.depth.is_empty(), "stencils carry no depth buffer");
}

#[test]
fn distant_shadow_sections_cannot_exceed_the_stencil_buffer() {
    let point = |x, y| plain_sprite([x, y], 1, 1, &[(0, 0)]);
    let full = compose(point(0.0, 0.0), point(255.0, 255.0));
    assert_eq!((full.width, full.height), (256, 256));
    for (x, y) in [(256.0, 0.0), (0.0, -256.0), (i32::MAX as f32, 0.0)] {
        let kept = compose(point(0.0, 0.0), point(x, y));
        assert_eq!((kept.width, kept.height), (1, 1));
        assert_eq!((kept.offset_x, kept.offset_y), (0.0, 0.0));
        assert_eq!(kept.palette_indices, [1]);
    }
}

#[test]
fn one_section_renders_exactly_the_stock_shadow() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(fixture["hva"].as_str().unwrap())).unwrap();
    let params = VxlRenderParams {
        facing: 64,
        ..Default::default()
    };
    let stock = render(&vxl, Some(&hva), &params, 0, false).unwrap();
    let sections =
        render_sections(&vxl, Some(&hva), &params, &[ShadowSection::single(0)], 1.0).unwrap();
    assert_eq!(stock.palette_indices, sections.palette_indices);
    assert_eq!(
        [
            stock.offset_x,
            stock.offset_y,
            stock.width as f32,
            stock.height as f32
        ],
        [
            sections.offset_x,
            sections.offset_y,
            sections.width as f32,
            sections.height as f32
        ]
    );
    // `AirShadowBaseScale=` submits its own viewer scale; the stock halving
    // is the same multiplication with 0.5.
    let halved = render(&vxl, Some(&hva), &params, 0, true).unwrap();
    let scaled =
        render_sections(&vxl, Some(&hva), &params, &[ShadowSection::single(0)], 0.5).unwrap();
    assert_eq!(halved.palette_indices, scaled.palette_indices);
    assert!(halved.width < stock.width, "the half viewer crops smaller");
}

/// `ShadowIndices.Frame=` reaches the HVA lookup: a frame the HVA does not
/// hold draws nothing, while the body's own frame does.
#[test]
fn a_section_frame_selects_the_hva_transform() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(fixture["hva"].as_str().unwrap())).unwrap();
    assert_eq!(hva.frame_count, 1);
    let params = VxlRenderParams::default();
    assert!(
        render_sections(
            &vxl,
            Some(&hva),
            &params,
            &[ShadowSection {
                index: 0,
                frame: Some(0),
            }],
            1.0,
        )
        .is_some()
    );
    assert!(
        render_sections(
            &vxl,
            Some(&hva),
            &params,
            &[ShadowSection {
                index: 0,
                frame: Some(1),
            }],
            1.0,
        )
        .is_none()
    );
    // `ShadowIndices.Frame=-1` is `None`: it samples the frame the shadow is
    // drawn for, so the params' frame reaches the HVA lookup too.
    let body_frame = VxlRenderParams { frame: 1, ..params };
    assert!(
        render_sections(
            &vxl,
            Some(&hva),
            &body_frame,
            &[ShadowSection {
                index: 0,
                frame: None,
            }],
            1.0,
        )
        .is_none(),
        "a -1 frame follows the drawn frame into the HVA"
    );
    assert!(
        render_sections(
            &vxl,
            Some(&hva),
            &params,
            &[ShadowSection {
                index: 0,
                frame: None,
            }],
            1.0,
        )
        .is_some(),
        "frame zero exists, so the default resolves"
    );
}

/// A mod's `ShadowIndices=` can name a section the VXL does not have; that
/// entry draws nothing without erasing the shadows the other entries give.
#[test]
fn a_missing_section_does_not_erase_the_others() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let hva = HvaFile::from_bytes(&bytes(fixture["hva"].as_str().unwrap())).unwrap();
    let params = VxlRenderParams {
        facing: 64,
        ..Default::default()
    };
    let only =
        render_sections(&vxl, Some(&hva), &params, &[ShadowSection::single(0)], 1.0).unwrap();
    let with_missing = render_sections(
        &vxl,
        Some(&hva),
        &params,
        &[ShadowSection::single(0), ShadowSection::single(9)],
        1.0,
    )
    .unwrap();
    assert_eq!(only.palette_indices, with_missing.palette_indices);
    assert_eq!(
        [
            only.offset_x,
            only.offset_y,
            only.width as f32,
            only.height as f32
        ],
        [
            with_missing.offset_x,
            with_missing.offset_y,
            with_missing.width as f32,
            with_missing.height as f32
        ]
    );
    assert!(
        render_sections(&vxl, Some(&hva), &params, &[ShadowSection::single(9)], 1.0,).is_none(),
        "a list of nothing but missing sections has no shadow"
    );
}

#[test]
fn cropped_shadow_keeps_row_carry_and_rejects_surface_overflow() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let mut raster = StencilRaster {
        limb: 0,
        origin: [255 * 256, 19 * 256],
        step_x: [0; 2],
        step_y: [0; 2],
        rect: [0, 0, 0, 20, 2, 1],
    };
    assert_eq!(
        render_raster(&vxl, &raster).unwrap().palette_indices,
        [1, 0]
    );
    raster.origin[1] = 255 * 256;
    assert!(rasterize(&vxl, &raster, true).is_none());
}

#[test]
fn hd_shadow_projects_fractional_columns_without_changing_native_coverage() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/voxel_oracle/shadow_fixtures.json",
    ))
    .unwrap();
    let vxl = VxlFile::from_bytes(&bytes(fixture["vxl"].as_str().unwrap())).unwrap();
    let raster = StencilRaster {
        limb: 0,
        origin: [128 * 256 + 128; 2],
        step_x: [0; 2],
        step_y: [0; 2],
        rect: [-4, -4, 124, 124, 8, 8],
    };
    let native = render_raster(&vxl, &raster).unwrap();
    let double = rasterize(&vxl, &raster, true).unwrap();
    assert_eq!(double.palette_indices, native.palette_indices);
    assert_eq!(&native.palette_indices[36..38], &[1, 1]);
    let pixels = &double.hd.as_ref().unwrap().palette_indices;
    assert_eq!(pixels.len(), 256);
    for (i, &v) in pixels.iter().enumerate() {
        assert_eq!(
            v,
            u8::from((9..13).contains(&(i % 16)) && (9..11).contains(&(i / 16)))
        );
    }
}

#[test]
fn hd_shadow_unions_offset_sections_at_double_resolution() {
    let mut left = plain_sprite([-1., 0.], 1, 1, &[(0, 0)]);
    let mut right = plain_sprite([0., -1.], 1, 1, &[(0, 0)]);
    left.hd = Some(hd_stencil(vec![1, 0, 1, 1]));
    right.hd = Some(hd_stencil(vec![0, 1, 1, 0]));
    let sprite = compose(left, right);
    assert_eq!(sprite.palette_indices, [0, 1, 1, 0]);
    assert_eq!(
        sprite.hd.unwrap().palette_indices,
        [0, 0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 0, 1, 1, 0, 0]
    );
}
