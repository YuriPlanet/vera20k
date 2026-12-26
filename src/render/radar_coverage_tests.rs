//! Regression scans through both production shaders. The targets contain one row.
use super::*;
use crate::render::main_pass::begin_main_load_pass;
use crate::render::terrain_draw_gpu_tests::{Gpu, clear};

const SIZE: [u32; 2] = [30, 1];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const LEVEL: i16 = GROUND_LEVEL_HEIGHT_LEPTONS as i16;

// Make the signal uniform so the battlefield test fails if the shader
// reads the minimap byte instead of the ground projection.
fn ground_mask(mask: [u8; 4]) -> [CoverageSample; 4] {
    mask.map(|ground| CoverageSample {
        signal: 255,
        ground,
    })
}

fn green_row(
    gpu: &Gpu,
    renderer: &mut RadarCoverageRenderer,
    view: CoverageView,
    native_row: u16,
    field: CoverageField<'_>,
    heights: &[[i16; 4]],
    focus_strength: f32,
) -> Vec<u8> {
    field_row(
        gpu,
        renderer,
        view,
        native_row,
        field,
        None,
        heights,
        CoverageMoment {
            satellite: None,
            selection: None,
            network_strength: 0.,
            mobile_network: false,
            change: 1.,
            focus_strength,
            focus_idle: 0.,
        },
    )
}

fn field_row(
    gpu: &Gpu,
    renderer: &mut RadarCoverageRenderer,
    view: CoverageView,
    native_row: u16,
    field: CoverageField<'_>,
    station: Option<CoverageField<'_>>,
    heights: &[[i16; 4]],
    moment: CoverageMoment,
) -> Vec<u8> {
    let focus_strength = moment.focus_strength;
    let target = gpu.target(SIZE, renderer.format);
    let color = target.create_view(&Default::default());
    let depth = gpu
        .target(SIZE, wgpu::TextureFormat::Depth32Float)
        .create_view(&Default::default());
    let empty = CoverageField {
        width: 0,
        corners: &[],
        ..field
    };
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        view,
        moment,
        [
            empty,
            field,
            if focus_strength > 0. {
                station.unwrap_or(field)
            } else {
                empty
            },
        ],
        CoverageField {
            origin: [0; 2],
            width: field.width,
            corners: heights,
            revision: field.revision,
        },
        &[],
    );
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &color,
        &depth,
        32768 - native_row,
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    );
    let area = [0, 0, SIZE[0], SIZE[1]];
    if view.level == 0. {
        renderer.prepare_minimap(&gpu.queue, view);
        renderer.draw_minimap(&mut begin_main_load_pass(&mut encoder, &color, &depth));
    } else if renderer.has_ground_sheet() {
        renderer.draw_sheet(&gpu.device, &mut encoder, &color, &depth, area);
    } else if moment.selection.is_some_and(|s| s.has_air_beams()) {
        renderer.draw_air_beams(&mut begin_main_load_pass(&mut encoder, &color, &depth));
    }
    let read = gpu.read(&mut encoder, &target);
    gpu.finish(encoder, &[read], SIZE)[0]
        .chunks_exact(4)
        .map(|p| p[1])
        .collect()
}

#[test]
#[ignore = "requires a wgpu adapter for both radar projections"]
fn satellite_tints_only_the_minimap_with_no_leading_line() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    for level in [15., 0.] {
        let mut draw = |satellite| {
            let row = field_row(
                &gpu,
                &mut renderer,
                CoverageView {
                    target_size: [30., 1.],
                    origin: [15.5, 0.5],
                    cell: [1.; 2],
                    level,
                    ui_scale: 1.,
                    icon_radius: 1.,
                    z_origin: 0,
                },
                31,
                CoverageField {
                    origin: [0; 2],
                    width: 0,
                    corners: &[],
                    revision: 1,
                },
                None,
                &[],
                CoverageMoment {
                    satellite,
                    selection: None,
                    network_strength: 0.,
                    mobile_network: false,
                    change: 1.,
                    focus_strength: 0.,
                    focus_idle: 0.,
                },
            );
            assert!(!renderer.has_ground_sheet());
            assert_eq!(renderer.has_minimap_sheet(), satellite.is_some());
            row
        };
        let right = draw(Some([0., -8., -2., 2., -9., 9.]));
        let left = draw(Some([-8., 0., -2., 2., -9., 9.]));
        assert_eq!(
            right, left,
            "the same area looks identical in either direction"
        );
        if level == 0. {
            // The centre is faint, both ends fade to zero and neither
            // direction paints a stroke at the edge of the footprint.
            assert!((20..=32).contains(&right[11]));
            assert_eq!(right[7], 0);
            assert_eq!(right[15], 0);
            assert!(right[7..=11].windows(2).all(|w| w[0] < w[1]));
            assert!(right[11..=15].windows(2).all(|w| w[0] > w[1]));
        } else {
            assert_eq!(right, [0; 30]);
        }
        assert_eq!(draw(Some([0., -8., 4., 6., -9., 9.])), [0; 30]);
        assert_eq!(draw(None), [0; 30]);
        draw(Some([0., -8., -2., 2., -9., 9.]));
        // A new match with the HUD disabled never uploads an empty field.
        renderer.clear();
        assert!(!renderer.has_minimap_sheet());
    }
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn unselected_network_draws_only_a_fine_edge_even_before_the_first_selection() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    // The terrain is one level up. Missing the initial height upload
    // would project the edge to the wrong row until the first selection.
    let view = CoverageView {
        target_size: [30., 1.],
        origin: [15.5, 0.5],
        cell: [30., 15.],
        level: 15.,
        ui_scale: 1.,
        icon_radius: 1.,
        z_origin: 0,
    };
    let mut scan = |revision, strength| {
        let field = CoverageField {
            origin: [0; 2],
            width: 1,
            corners: &[ground_mask([0, 255, 0, 255])],
            revision,
        };
        green_row(
            &gpu,
            &mut renderer,
            view,
            31,
            field,
            &[[LEVEL; 4]],
            strength,
        )
    };
    let quiet = scan(1, 0.);
    // Linear green 0.66 at 15% opacity over a transparent target.
    assert!((24..=26).contains(&quiet[15]), "resting line {quiet:?}");
    assert!(quiet[..13].iter().chain(&quiet[18..]).all(|&g| g == 0));
    let fading = scan(2, 0.5);
    let selected = scan(3, 1.);
    assert!(quiet[15] < fading[15] && fading[15] < selected[15]);
    assert!(selected[15] > 150 && selected[23] > 0);
    assert_eq!(scan(4, 0.), quiet);
    renderer.clear();
    assert!(!renderer.has_ground_sheet());
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn a_ramp_has_a_continuous_edge_and_a_vertical_face_has_no_stroke() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    let mut revision = 0;
    let mut scan = |delta_y: f32, row: u16, terrain: [i16; 4], mask: [u8; 4]| {
        revision += 1;
        let view = CoverageView {
            target_size: [30., 1.],
            origin: [15., 0.5 - 15. * delta_y],
            cell: [30., 15.],
            level: 15.,
            ui_scale: 1.,
            icon_radius: 1.,
            z_origin: 0,
        };
        let field = CoverageField {
            origin: [0; 2],
            width: 1,
            corners: &[ground_mask(mask)],
            revision,
        };
        green_row(&gpu, &mut renderer, view, row, field, &[terrain], 1.)
    };

    // A ramp rising along x projects every point at y=0.5 to the same
    // scanline. The artwork stores the base row over the full ramp.
    let edge = [0, 0, 255, 255];
    let green = scan(0.5, 23, [0, LEVEL, 0, LEVEL], edge);
    assert!(green.iter().all(|g| *g > 140), "interrupted ramp {green:?}");

    // The same depth at the face of a four-level cliff is not ground.
    assert_eq!(scan(0.5, 23, [4 * LEVEL; 4], edge), [0; 30]);
    assert_eq!(scan(0.5, 23, [0; 4], [255; 4]), [0; 30]);

    // A corner triangle rising along both axes is parallel to the ray.
    // Even a varying but entirely covered field used to draw a bright dash.
    let green = scan(0., 24, [0, LEVEL, LEVEL, LEVEL], [160, 225, 225, 255]);
    assert!(green.iter().all(|g| *g < 90), "false stroke {green:?}");

    // With the opposite corner raised, the contour crosses near
    // (0.62, 0.62). Projecting the upper triangle to one row loses it.
    let green = scan(0.8556, 28, [0, 0, 0, LEVEL], [0, 0, 206, 206]);
    assert!(green[14] > 125 && green[15] > 125, "lost corner {green:?}");
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn adjoining_ramps_meet_at_the_lower_shoulder() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    // The projection lowers just one corner of the left ramp. Where it
    // meets the straight ramp the seam crosses the middle of the row.
    let view = CoverageView {
        target_size: [30., 1.],
        origin: [0., -7.],
        cell: [30., 15.],
        level: 15.,
        ui_scale: 1.,
        icon_radius: 1.,
        z_origin: 0,
    };
    let field = CoverageField {
        origin: [0; 2],
        width: 2,
        corners: &[ground_mask([0, 0, 255, 255]); 2],
        revision: 1,
    };
    let heights = [[2 * LEVEL, LEVEL, LEVEL, LEVEL], [LEVEL, 0, LEVEL, 0]];
    let green = green_row(&gpu, &mut renderer, view, 38, field, &heights, 1.);
    assert!(green[14] > 125 && green[15] > 125, "gap at seam {green:?}");
    assert_eq!(&green[21..], &[0; 9], "stroke on the far side {green:?}");
}

#[test]
#[ignore = "requires a wgpu adapter for the minimap pass"]
fn subpixel_cells_keep_a_thin_minimap_edge_without_tinting_the_interior() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    // One side of a cliff is covered. No cell by itself straddles the
    // threshold. The projection puts (16,16) at the centre of pixel 16.
    let mask: Vec<_> = (0..32 * 32)
        .map(|i| {
            let signal = if i % 32 < 16 { 255 } else { 0 };
            [CoverageSample { signal, ground: 0 }; 4]
        })
        .collect();
    let view = CoverageView {
        target_size: [30., 1.],
        origin: [16.5, -7.5],
        cell: [0.25; 2],
        level: 0.,
        ui_scale: 0.7,
        icon_radius: 1.,
        z_origin: 0,
    };
    let field = CoverageField {
        origin: [0; 2],
        width: 32,
        corners: &mask,
        revision: 1,
    };
    let quiet = green_row(&gpu, &mut renderer, view, 0, field, &[], 0.);
    assert!(
        quiet[16] > 70,
        "minimap dimmed with the battlefield {quiet:?}"
    );
    let green = green_row(
        &gpu,
        &mut renderer,
        view,
        0,
        CoverageField {
            revision: 2,
            ..field
        },
        &[],
        1.,
    );
    assert!(green[16] > 100, "missed edge {green:?}");
    assert_eq!(&green[11..15], &[0; 4]);
    assert_eq!(&green[18..22], &[0; 4]);
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn only_the_selected_footprint_pulses_and_blind_spots_stay_clear() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    let view = CoverageView {
        target_size: [30., 1.],
        origin: [15.5, 0.5],
        cell: [30., 15.],
        level: 15.,
        ui_scale: 1.,
        icon_radius: 1.,
        z_origin: 0,
    };
    let draw = |renderer: &mut RadarCoverageRenderer,
                view,
                revision,
                own,
                network,
                phase,
                directional,
                idle,
                satellite| {
        let field = CoverageField {
            origin: [0; 2],
            width: 1,
            corners: &[ground_mask(network)],
            revision,
        };
        let selected = CoverageField {
            corners: &[ground_mask(own)],
            ..field
        };
        field_row(
            &gpu,
            renderer,
            view,
            31,
            field,
            Some(selected),
            &[[LEVEL; 4]],
            CoverageMoment {
                satellite,
                selection: Some(SelectedRadar {
                    air_beams: [None; MAX_AIR_TRACKS],
                    air_only: false,
                    center: [-4.5, 0.5],
                    axis: [1., 0.],
                    ground_axis: [1., 0.],
                    half_angle: if directional {
                        std::f32::consts::FRAC_PI_3
                    } else {
                        0.
                    },
                    sweep_radius: 12.,
                    pulse_phase: phase,
                }),
                network_strength: 1.,
                mobile_network: directional,
                change: 1.,
                focus_strength: 1.,
                focus_idle: idle,
            },
        )
    };
    let mut scan = |revision, own, network, phase, directional, idle, satellite| {
        draw(
            &mut renderer,
            view,
            revision,
            own,
            network,
            phase,
            directional,
            idle,
            satellite,
        )
    };
    let full = [255; 4];
    let dark = [0; 4];
    let ramp = [0, 255, 0, 255];
    let edge = scan(1, ramp, ramp, 0., true, 0., None);
    assert_eq!(edge[..=15], [0; 16], "no glow beyond the coverage edge");
    assert!(
        edge[16] < edge[21] && edge[21] < edge[28],
        "soft inside fade {edge:?}"
    );
    assert!((3..=4).contains(&edge[29]), "directional falloff {edge:?}");
    assert!(edge.iter().all(|&v| v <= 4), "bright stroke {edge:?}");
    let crest = scan(2, full, full, 0., true, 0., None);
    assert_eq!(scan(5, full, full, 0., false, 0., None)[15], 9);
    assert_eq!(scan(11, full, full, 0.5, false, 0., None)[15], 7);
    let fixed_edge = scan(12, ramp, ramp, 0., false, 0., None);
    assert!(
        fixed_edge.iter().all(|&v| v <= 5),
        "fixed edge {fixed_edge:?}"
    );
    let allied = scan(6, dark, full, 0., true, 0., None);
    assert_eq!(allied[15], 2, "subdued allied fill");
    assert_eq!(scan(7, dark, full, 0.5, true, 0., None), allied);
    assert_eq!(scan(8, dark, dark, 0., true, 0., None), [0; 30]);
    assert_eq!(scan(9, full, dark, 0., true, 1., None), [0; 30]);
    let satellite = Some([0., -8., -2., 2., -9., 9.]);
    assert_eq!(scan(10, full, full, 0., true, 0., satellite), crest);

    // The quieter shimmer and wave can round to the same byte in a
    // linear target. Use sRGB to resolve their small changes in light.
    let mut srgb = RadarCoverageRenderer::new(wgpu::TextureFormat::Bgra8UnormSrgb);
    let mut shimmer = |phase| draw(&mut srgb, view, 1, full, full, phase, true, 0., None);
    let first = shimmer(0.);
    assert_ne!(shimmer(1.), first, "currents restarted at the next crest");
    assert!(
        first
            .iter()
            .zip(shimmer(96.))
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "shimmer jumped at the four-minute wrap"
    );

    // At strategic zoom only the base wave remains.
    let far = CoverageView {
        cell: [6., 3.],
        level: 3.,
        ..view
    };
    let mut pulse = |phase| draw(&mut srgb, far, 1, full, full, phase, true, 0., None);
    let crest = pulse(0.);
    let shoulder = pulse(0.125);
    let trough = pulse(0.25);
    assert!(trough[15] < shoulder[15] && shoulder[15] < crest[15]);
    assert!((2..=4).contains(&(crest[15] - trough[15])));
    assert_eq!(pulse(0.5), crest);
    assert_eq!(pulse(1.), crest);
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn fan_shading_leaves_both_side_fades_alone() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(wgpu::TextureFormat::Bgra8UnormSrgb);
    // Hold the coverage and electrical detail fixed while moving the same
    // point from one side of the fan to the other. At 20 cells from the
    // source, seven degrees inside either side is 2.44 cells into the fade.
    let mut tiles = [ground_mask([255; 4]); 16];
    tiles[0] = ground_mask([231; 4]);
    let mut sample = |angle: f32| {
        let (sin, cos) = angle.to_radians().sin_cos();
        field_row(
            &gpu,
            &mut renderer,
            CoverageView {
                target_size: [30., 1.],
                origin: [15.5, 0.5],
                cell: [30., 15.],
                level: 15.,
                ui_scale: 1.,
                icon_radius: 1.,
                z_origin: 0,
            },
            31,
            CoverageField {
                origin: [0; 2],
                width: 4,
                corners: &tiles,
                revision: 1,
            },
            None,
            &[[LEVEL; 4]; 16],
            CoverageMoment {
                satellite: None,
                selection: Some(SelectedRadar {
                    air_beams: [None; MAX_AIR_TRACKS],
                    air_only: false,
                    center: [-19.5, 0.5],
                    // Keep the minimap bearing fixed as the displayed fan turns.
                    axis: [1., 0.],
                    ground_axis: [cos, sin],
                    half_angle: std::f32::consts::FRAC_PI_4,
                    sweep_radius: 12.,
                    pulse_phase: 0.,
                }),
                network_strength: 1.,
                mobile_network: true,
                change: 1.,
                focus_strength: 1.,
                focus_idle: 0.,
            },
        )[15]
    };
    let left = sample(-38.);
    let right = sample(38.);
    assert_eq!(left, right, "lighting crossed into the side fade");
    assert!(sample(0.) > left, "missing light on the crown");
}

#[test]
#[ignore = "requires a wgpu adapter for the air beam pass"]
fn air_beam_opens_near_the_dish_and_has_one_soft_highlight_per_cycle() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    // Pixel 15 lies at (2, 2) on a beam that projects vertically. Move
    // only the aircraft to compare widths at the same map position.
    let mut scan = |slot: usize, phase, end| {
        let mut beams = [None; MAX_AIR_TRACKS];
        beams[slot] = Some(AirBeam {
            origin: [0., 0., 0.],
            contact: [end, end, 0.],
            strength: 1.,
        });
        field_row(
            &gpu,
            &mut renderer,
            CoverageView {
                target_size: [30., 1.],
                origin: [15.5, -59.5],
                cell: [30., 15.],
                level: 15.,
                ui_scale: 1.,
                icon_radius: 1.,
                z_origin: 0,
            },
            0,
            CoverageField {
                origin: [0; 2],
                width: 0,
                corners: &[],
                revision: 1,
            },
            None,
            &[],
            CoverageMoment {
                satellite: None,
                selection: Some(SelectedRadar {
                    air_beams: beams,
                    air_only: true,
                    center: [0., 0.],
                    axis: [1., 0.],
                    ground_axis: [1., 0.],
                    half_angle: 0.,
                    sweep_radius: 0.,
                    pulse_phase: phase,
                }),
                network_strength: 0.,
                mobile_network: false,
                change: 1.,
                focus_strength: 1.,
                focus_idle: 0.,
            },
        )
    };
    let near = scan(0, 0., 32.);
    let middle = scan(0, 0., 4.);
    let far = scan(0, 0., 2.5);
    assert!(
        near[9] > middle[9] && near[21] > middle[21],
        "wider opening"
    );
    assert!(middle[12] > middle[18], "missing directional shading");
    assert!(
        middle.iter().zip(far).all(|(a, b)| a.abs_diff(b) <= 1),
        "changed outer width"
    );

    let mut sample = |slot, phase| scan(slot, phase, 4.)[15];
    let steady = sample(0, 0.);
    let crest = sample(0, 0.48);
    assert!((25..=28).contains(&steady), "steady beam {steady}");
    assert!(
        (9..=12).contains(&crest.saturating_sub(steady)),
        "crest {crest}"
    );
    assert_eq!(sample(0, 0.98), steady);
    assert_eq!(sample(1, 0.48), steady);
    assert_eq!(sample(1, 0.48 - 1. / 3.), crest);
}

#[test]
#[ignore = "requires a wgpu adapter for the terrain depth and coverage passes"]
fn pinned_mobile_coverage_has_no_bright_band_at_the_limit() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    let green = field_row(
        &gpu,
        &mut renderer,
        CoverageView {
            target_size: [30., 1.],
            origin: [15.5, 0.5],
            cell: [30., 15.],
            level: 15.,
            ui_scale: 1.,
            icon_radius: 1.,
            z_origin: 0,
        },
        31,
        CoverageField {
            origin: [0; 2],
            width: 1,
            corners: &[ground_mask([0, 255, 0, 255])],
            revision: 1,
        },
        None,
        &[[LEVEL; 4]],
        CoverageMoment {
            selection: None,
            satellite: None,
            network_strength: 1.,
            mobile_network: true,
            change: 1.,
            focus_strength: 0.,
            focus_idle: 0.,
        },
    );
    assert!(green[0] < green[15] && green[15] < green[29], "{green:?}");
    assert!(
        green.windows(2).all(|p| p[0] <= p[1]),
        "bright edge {green:?}"
    );
}

#[test]
#[ignore = "requires a wgpu adapter for the minimap pass"]
fn minimap_front_reaches_the_far_sector_only_when_powered_and_unblocked() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    let mut scan = |revision, cell: f32, signal, radius, axis, idle| {
        // The centre pixel represents (16,16), 22 cells from the truck.
        let view = CoverageView {
            target_size: [30., 1.],
            origin: [15.5, 0.5 - 32. * cell],
            cell: [cell; 2],
            level: 0.,
            ui_scale: 1.,
            icon_radius: 1.,
            z_origin: 0,
        };
        let mask = vec![[CoverageSample { signal, ground: 0 }; 4]; 32 * 32];
        let field = CoverageField {
            origin: [0; 2],
            width: 32,
            corners: &mask,
            revision,
        };
        field_row(
            &gpu,
            &mut renderer,
            view,
            0,
            field,
            None,
            &[],
            CoverageMoment {
                satellite: None,
                selection: Some(SelectedRadar {
                    air_beams: [None; MAX_AIR_TRACKS],
                    air_only: false,
                    center: [-6., 16.],
                    axis,
                    ground_axis: [-1., 0.],
                    sweep_radius: radius,
                    pulse_phase: 0.,
                    half_angle: std::f32::consts::FRAC_PI_3,
                }),
                network_strength: 1.,
                mobile_network: true,
                change: 1.,
                focus_strength: 1.,
                focus_idle: idle,
            },
        )[15]
    };
    for (i, cell) in [0.45, 1.5].into_iter().enumerate() {
        let revision = 10 * i as u64;
        let east = [1., 0.];
        assert_eq!(scan(revision + 1, cell, 255, 13., east, 0.), 0);
        assert!(scan(revision + 2, cell, 255, 22., east, 0.) > 75);
        assert_eq!(scan(revision + 3, cell, 255, 22., east, 1.), 0);
        assert_eq!(scan(revision + 4, cell, 0, 22., east, 0.), 0);
        assert_eq!(scan(revision + 5, cell, 255, 22., [-1., 0.], 0.), 0);
        assert_eq!(scan(revision + 6, cell, 255, 29., east, 0.), 0);
    }
}

#[test]
#[ignore = "requires a wgpu adapter for the production contact shader"]
fn contact_keeps_its_house_hue_and_has_no_idle_halo() {
    let gpu = Gpu::new();
    let mut renderer = RadarCoverageRenderer::new(FORMAT);
    let mut scan = |tint, hover, echo| {
        let target = gpu.target(SIZE, FORMAT);
        let color = target.create_view(&Default::default());
        let depth = gpu
            .target(SIZE, wgpu::TextureFormat::Depth32Float)
            .create_view(&Default::default());
        let empty = CoverageField {
            origin: [0; 2],
            width: 0,
            corners: &[],
            revision: 1,
        };
        renderer.prepare(
            &gpu.device,
            &gpu.queue,
            CoverageView {
                target_size: [30., 1.],
                origin: [15.5, 0.5],
                cell: [30., 15.],
                level: 15.,
                ui_scale: 1.,
                icon_radius: 12.,
                z_origin: 0,
            },
            CoverageMoment {
                satellite: None,
                selection: None,
                network_strength: 0.,
                mobile_network: true,
                change: 1.,
                focus_strength: 0.,
                focus_idle: 0.,
            },
            [empty; 3],
            CoverageField {
                origin: [0; 2],
                width: 0,
                corners: &[],
                revision: 1,
            },
            &[ContactInstance {
                at: [0.; 3],
                icon: ContactIcon::Unknown as u32,
                color: tint,
                age: 1.,
                hover,
                echo,
            }],
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &color,
            &depth,
            32768,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        renderer.draw_contacts(&mut begin_main_load_pass(&mut encoder, &color, &depth));
        let read = gpu.read(&mut encoder, &target);
        gpu.finish(encoder, &[read], SIZE).remove(0)
    };
    let red = [1., 0., 0., 1.];
    let idle = scan(red, 0., 0.);
    let refreshed = scan(red, 0., 1.);
    let pointed = scan(red, 1., 0.);
    let blue = scan([0., 0., 1., 1.], 0., 0.);
    // BGRA at the centre of the dot and 13 pixels out from it.
    let dot = 15 * 4;
    let outer = 28 * 4;
    assert_eq!(&idle[outer..outer + 4], &[0; 4]);
    assert!(pointed[outer + 2] > 100);
    assert!(idle[dot + 2] > 90 && idle[dot + 2] < 180);
    assert_eq!(blue[dot], idle[dot + 2]);
    assert_eq!(blue[dot + 2], 0);
    assert!(refreshed[dot + 2] > idle[dot + 2]);
    assert_eq!(&refreshed[dot..dot + 2], &[0, 0]);
}
