//! Ordinary paid Soviet opening and live ore depletion through the retained
//! minimap's actual queue upload, batch texture consumer and runtime ack.
//! Native Cell colors and weighted stores are separate consumed comparisons;
//! this does not certify a whole native GoldSt minimap/bootstrap.

use crate::headless_scenario::HeadlessScenario;
use crate::map::houses::HouseColorMap;
use crate::render::batch::BatchRenderer;
use crate::render::batch::InstanceBufferPool;
use crate::render::batch::SpriteInstance;
use crate::render::overlay_atlas::OverlayRadarColors;
use crate::render::radar::helpers::COLOR_SHROUD;
use crate::render::radar::helpers::MINIMAP_HEIGHT;
use crate::render::radar::helpers::MINIMAP_WIDTH;
use crate::render::radar::helpers::set_pixel;
use crate::render::radar::minimap::*;
use crate::render::radar::projection::aperture_pixel;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::{FrameEffects, TickLane};
use serde_json::Value;

const ORE: (u16, u16) = (123, 33);

fn ordinary_frame(scene: &mut HeadlessScenario, payload: Option<Command>) {
    let owner = scene.sim().session().current_house().unwrap();
    let commands: Vec<_> = payload
        .into_iter()
        .map(|payload| CommandEnvelope::new(owner, scene.sim().session().tick(), payload))
        .collect();
    scene
        .runtime
        .advance_frame(
            &commands,
            crate::app::types::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
}

fn one_owned(scene: &HeadlessScenario, name: &str) -> u64 {
    let owner = scene.sim().session().current_house().unwrap();
    let ids: Vec<_> = scene
        .sim()
        .entities()
        .iter_sorted()
        .filter_map(|(id, entity)| {
            (entity.owner() == owner
                && scene.sim().interner().resolve(entity.type_ref()) == name
                && !scene.sim().entities().in_limbo(id))
            .then_some(id)
        })
        .collect();
    assert_eq!(ids.len(), 1, "one normal live {name}");
    ids[0]
}

fn paid_soviet_opening(root: &std::path::Path) -> HeadlessScenario {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};
    let mut launch = crate::headless_scenario::battle_session(
        "GoldSt.mmx",
        &[(LaunchCountry::France, AiDifficulty::Easy)],
    );
    launch.local_slot_mut().country = LaunchCountry::Russia;
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(3);
    launch.options.starting_credits = 50_000;
    launch.options.unit_count = 0;
    launch.options.tech_level = 10;
    launch.options.shroud = false;
    launch.options.fog_of_war = false;
    let mut scene =
        crate::headless_scenario::load_session(root, "GoldSt.mmx", 305419896, launch).unwrap();
    let mcv = one_owned(&scene, "SMCV");
    for frame in 0..4200 {
        let payload = match frame {
            0 => Some(Command::Move {
                entity_id: mcv,
                target_rx: 108,
                target_ry: 30,
            }),
            300 => Some(Command::DeployMcv { entity_id: mcv }),
            400 | 1200 | 3000 => {
                let name = match frame {
                    400 => "NAPOWR",
                    1200 => "NAREFN",
                    _ => "NARADR",
                };
                Some(Command::QueueProduction {
                    type_id: scene.sim().interner().get(name).unwrap(),
                })
            }
            1100 | 2800 | 4000 => {
                let (name, rx, ry) = match frame {
                    1100 => ("NAPOWR", 110, 33),
                    2800 => ("NAREFN", 112, 35),
                    _ => ("NARADR", 110, 37),
                };
                let owner = scene.sim().session().current_house().unwrap();
                let type_id = scene.sim().interner().get(name).unwrap();
                assert!(
                    crate::sim::production::ready_building_entity_for_owner(
                        scene.sim(),
                        &scene.runtime.resources.rules,
                        owner,
                        type_id,
                    )
                    .is_some(),
                    "normal paid {name} ready before the fixture click"
                );
                Some(Command::PlaceReadyBuilding { type_id, rx, ry })
            }
            2900 => Some(Command::Stop {
                entity_id: one_owned(&scene, "HARV"),
            }),
            _ => None,
        };
        ordinary_frame(&mut scene, payload);
    }
    for name in ["NACNST", "NAPOWR", "NAREFN", "NARADR", "HARV"] {
        one_owned(&scene, name);
    }
    let owner = scene.sim().session().current_house().unwrap();
    assert!(crate::sim::radar::has_radar_for_owner(
        scene.sim(),
        &scene.runtime.resources.rules,
        scene.sim().interner().resolve(owner),
    ));
    scene
}

struct Presented {
    format: wgpu::TextureFormat,
    batch: BatchRenderer,
    minimap: MinimapRenderer,
}

fn new_presentation(gpu: &Gpu, scene: &HeadlessScenario, format: wgpu::TextureFormat) -> Presented {
    let overlay_colors = OverlayRadarColors::default();
    let overlay_data = crate::app::presentation::overlay_index::build_minimap_overlay_data(
        &scene.map.overlays,
        &scene.map.terrain_objects,
        Some(scene.runtime.resources.rules.overlay_registry()),
        Some(&scene.runtime.resources.rules),
    );
    let view = scene.runtime.view();
    let grid = crate::map::terrain::build_terrain_grid_from_resolved(
        view.resolved_terrain().unwrap(),
        None,
    );
    let (bounds, revision) = view.playfield_authority();
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera([MINIMAP_WIDTH, MINIMAP_HEIGHT]));
    let minimap = MinimapRenderer::new(
        &gpu.device,
        &gpu.queue,
        &batch,
        &grid,
        Some(
            crate::render::radar::current_cell::CurrentRadarCellAuthority::new(
                scene.runtime.simulation.resolved_terrain(),
                scene.runtime.simulation.overlay_grid(),
                Some(&scene.runtime.resources.rules),
            ),
        ),
        &overlay_data,
        &overlay_colors,
        &scene.map.header.theater,
        bounds,
        revision,
    );
    Presented {
        format,
        batch,
        minimap,
    }
}

/// Compose the pending picture, then sample it through the ordinary UI batch.
/// This needs neither COPY_SRC on the picture nor a fake window context.
fn read_uploaded(gpu: &Gpu, presented: &mut Presented) -> Vec<u8> {
    let size = [MINIMAP_WIDTH, MINIMAP_HEIGHT];
    let instance = SpriteInstance {
        position: [0.0, 0.0],
        size: size.map(|v| v as f32),
        uv_size: [1.0; 2],
        alpha: 1.0,
        tint: [1.0; 3],
        ..Default::default()
    };
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(&gpu.device, &gpu.queue, "minimap-upload", &[instance]);
    let (buffer, count) = pool.get("minimap-upload").unwrap();
    let color = gpu.target(size, presented.format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    presented
        .minimap
        .encode_composition(&gpu.device, &mut encoder);
    clear(
        &mut encoder,
        &cv,
        &dv,
        u16::MAX,
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
    );
    {
        let mut pass = crate::render::main_pass::begin_main_load_pass(&mut encoder, &cv, &dv);
        presented.batch.draw_with_buffer_ui_passthrough(
            &mut pass,
            presented.minimap.map_texture(),
            buffer,
            count,
        );
    }
    let read = gpu.read(&mut encoder, &color);
    gpu.finish(encoder, &[read], size).remove(0)
}

/// The picture a revealed generated surface composes to, in the target's
/// byte order: each word unpacked at its aperture pixel, the shroud fill
/// around it, then the update's stores (`RadarClass::Update @ 0x00656EC0`).
fn revealed_picture(presented: &Presented) -> Vec<u8> {
    let minimap = &presented.minimap;
    let terrain = minimap.native_radar_terrain.as_ref().unwrap();
    let geometry = terrain.geometry();
    let width = geometry.generated_size().0 as u32;
    let mut rgba = COLOR_SHROUD.repeat((MINIMAP_WIDTH * MINIMAP_HEIGHT) as usize);
    for (index, &word) in terrain.generated_rgb565().iter().enumerate() {
        let pixel = (index as u32 % width, index as u32 / width);
        let [red, green, blue] = crate::render::native_surface_format::RGB565.unpack_rgb8(word);
        if let Some((x, y)) = aperture_pixel(Some(geometry), pixel) {
            set_pixel(&mut rgba, MINIMAP_WIDTH, x, y, [red, green, blue, 255]);
        }
    }
    for store in &minimap.stores {
        let (x, y) = store.pixel();
        set_pixel(&mut rgba, MINIMAP_WIDTH, x, y, store.color());
    }
    if presented.format == wgpu::TextureFormat::Bgra8UnormSrgb {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    rgba
}

fn present(
    gpu: &Gpu,
    scene: &mut HeadlessScenario,
    presentations: &mut [Presented],
) -> crate::app::presentation::render::minimap_transaction::MinimapPresentationCommit {
    present_with_visibility(gpu, scene, presentations, true)
}

fn present_with_visibility(
    gpu: &Gpu,
    scene: &mut HeadlessScenario,
    presentations: &mut [Presented],
    full_visibility: bool,
) -> crate::app::presentation::render::minimap_transaction::MinimapPresentationCommit {
    present_with_beacons(gpu, scene, presentations, full_visibility, None)
}

fn present_with_beacons(
    gpu: &Gpu,
    scene: &mut HeadlessScenario,
    presentations: &mut [Presented],
    full_visibility: bool,
    beacons: Option<(
        &crate::render::beacon_art::BeaconArt,
        &[crate::render::beacon_art::BeaconDraw],
    )>,
) -> crate::app::presentation::render::minimap_transaction::MinimapPresentationCommit {
    let before = scene.sim().state_hash();
    // As a client frame does: move the simulation's marks into each
    // minimap's own backlog, then draw from the backlog.
    let cells = scene.runtime.take_radar_terrain_dirty();
    let visibility = scene.runtime.take_radar_visibility_marks();
    for presented in presentations.iter_mut() {
        presented
            .minimap
            .queue_radar_terrain_cells(cells.iter().copied());
        presented
            .minimap
            .queue_radar_visibility_marks(visibility.clone());
    }
    let runtime = &scene.runtime;
    let view = runtime.view();
    let frame = crate::app::presentation::frame::PresentationFrame::capture(
        runtime,
        &Default::default(),
        false,
    );
    let colors = HouseColorMap::new();
    let overlay_colors = OverlayRadarColors::default();
    let mut first = None;
    for presented in presentations.iter_mut() {
        let commit = crate::app::presentation::render::minimap_transaction::present_minimap_frame(
            &mut presented.minimap,
            |minimap| {
                Ok::<_, std::convert::Infallible>(minimap.update_unit_dots(
                    &gpu.device,
                    &gpu.queue,
                    &frame,
                    view.houses(),
                    &colors,
                    view.session().tick(),
                    view.session().binary_frame(),
                    view.session().current_house(),
                    view.fog(),
                    view.house_alliances(),
                    full_visibility,
                    view.control_projection(),
                    Some(&runtime.resources.rules),
                    Some(view.interner()),
                    view.overlay_grid(),
                    &overlay_colors,
                    view.resolved_terrain(),
                    beacons,
                    0,
                    false,
                ))
            },
        )
        .unwrap();
        match first {
            None => first = Some(commit),
            Some(first) => assert_eq!(commit, first, "both target formats consume the same batch"),
        }
    }
    assert_eq!(
        scene.sim().state_hash(),
        before,
        "presentation/ack preserves simulation/RNG"
    );
    first.expect("at least one presentation")
}

#[test]
#[ignore = "requires retail XMP03T4 and a GPU"]
fn shroud_regrowth_waits_for_a_radar_repaint() {
    use crate::render::radar::terrain::{DUMMY_CELL, NO_CELL};
    use crate::sim::world::UninitContext;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    use crate::util::native_x87::NativeF64Bits;

    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let mut launch = crate::headless_scenario::battle_session(
        "XMP03T4.MAP",
        &[(LaunchCountry::France, AiDifficulty::Easy)],
    );
    launch.options.shroud = true;
    launch.options.fog_of_war = false;
    launch.options.unit_count = 0;
    let mut scene =
        crate::headless_scenario::load_session(&root, "XMP03T4.MAP", 0x12345678, launch).unwrap();
    let owner = scene.sim().session().current_house().unwrap();
    let gpu = Gpu::new();
    let mut presentations = [new_presentation(
        &gpu,
        &scene,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    )];
    let surface = presentations[0]
        .minimap
        .native_radar_terrain
        .as_ref()
        .unwrap();
    let geometry = surface.geometry();
    let (width, height) = geometry.generated_size();
    let pick = |columns: std::ops::Range<i32>| {
        (height / 3..height * 2 / 3)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .find_map(|(x, y)| {
                let index = (y * width + x) as usize;
                let pair = surface.shroud_cells()[index];
                if pair.contains(&DUMMY_CELL) || surface.generated_rgb565()[index] == 0 {
                    return None;
                }
                let shroud_cells: Vec<_> = pair
                    .into_iter()
                    .filter(|&cell| cell != NO_CELL)
                    .map(|cell| (cell as u16, (cell >> 16) as u16))
                    .collect();
                let terrain_cell = surface.visibility_cell((x, y));
                let [left, top, right, bottom] = geometry.terrain_patch_pixels(terrain_cell)?;
                let is_marked = (left..right).contains(&x) && (top..bottom).contains(&y);
                let is_hidden = shroud_cells
                    .iter()
                    .all(|&(rx, ry)| !scene.sim().fog().is_cell_revealed(owner, rx, ry));
                (is_marked && is_hidden).then(|| {
                    (
                        terrain_cell,
                        shroud_cells,
                        aperture_pixel(Some(geometry), (x as u32, y as u32)).unwrap(),
                    )
                })
            })
            .expect("an initially isolated, shrouded terrain pixel")
    };
    let (first, first_cells, first_pixel) = pick(width / 8..width * 3 / 8);
    let (second, second_cells, second_pixel) = pick(width * 5 / 8..width * 7 / 8);
    let (beacon_cell, beacon_cells, beacon_pixel) = pick(width * 3 / 8..width * 5 / 8);
    for &(x, y) in first_cells.iter().chain(&second_cells).chain(&beacon_cells) {
        // Supply Cell+0x12C's visible-only value, eligible for the growth pass.
        scene
            .runtime
            .simulation
            .fog_mut_for_test()
            .set_ground_bits_for_test(owner, x, y, 0x08);
    }
    let color_at = |picture: &[u8], (x, y)| {
        let index = ((y * MINIMAP_WIDTH + x) * 4) as usize;
        <[u8; 4]>::try_from(&picture[index..index + 4]).unwrap()
    };
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let before = read_uploaded(&gpu, &mut presentations[0]);
    assert_ne!(color_at(&before, first_pixel), COLOR_SHROUD);
    assert_ne!(color_at(&before, second_pixel), COLOR_SHROUD);

    let general = &mut scene.runtime.resources_mut().rules.general;
    general.shroud_grow = true;
    general.shroud_rate = NativeF64Bits::ONE;
    ordinary_frame(&mut scene, None);
    assert!(scene.sim().fog().radar_regrowth());
    for &(x, y) in first_cells.iter().chain(&second_cells) {
        assert!(!scene.sim().fog().is_cell_revealed(owner, x, y));
    }
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let after_growth = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(
        color_at(&after_growth, first_pixel),
        color_at(&before, first_pixel)
    );
    assert_eq!(
        color_at(&after_growth, second_pixel),
        color_at(&before, second_pixel)
    );

    // Place a real RDRBEACN over a third region after growth. Its marks
    // are emitted after the pixel drain; erasing the beacon then exposes
    // current shroud even at transparent points inside its full canvas.
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let (unit_palette, _) =
        crate::map::theater::load_theater_unit_and_iso_palettes(&assets, "TEMPERATE").unwrap();
    let art = crate::render::beacon_art::BeaconArt::new(
        &gpu.device,
        &gpu.queue,
        &presentations[0].batch,
        &assets,
        0,
        false,
        Some(&unit_palette),
        &[*scene
            .runtime
            .resources
            .rules
            .house_color_ramps
            .ramp(crate::rules::house_colors::HouseColorIndex(0))],
        crate::render::interface_picture::PictureSizes::None,
    );
    let (ox, oy) = geometry.aperture_offset();
    let bp = (beacon_pixel.0 as i32 - ox, beacon_pixel.1 as i32 - oy);
    let coord = (0..16)
        .map(|d| {
            [
                (i32::from(beacon_cell.0) + d) * 256 + 128,
                (i32::from(beacon_cell.1) - d) * 256 + 128,
                0,
            ]
        })
        .find(|coord| {
            let p = geometry.world_to_surface_pixel(coord[0], coord[1], true);
            (4..=7).contains(&(p.0 - bp.0)) && (p.1 - bp.1).abs() <= 7
        })
        .expect("a transparent point in the 15-pixel retail beacon canvas");
    let record = crate::render::beacon_art::BeaconDraw {
        house: 0,
        coord,
        selected: false,
    };
    ordinary_frame(&mut scene, None);
    present_with_beacons(
        &gpu,
        &mut scene,
        &mut presentations,
        false,
        Some((&art, &[record])),
    );
    let beacon_pic = read_uploaded(&gpu, &mut presentations[0]);
    let center = geometry.world_to_surface_pixel(coord[0], coord[1], true);
    let frame = scene.sim().session().binary_frame();
    let rect = art.radar_erase_rect(center, Some(frame)).unwrap();
    assert_eq!(presentations[0].minimap.pending_beacon_rects, [rect]);
    assert!((rect[0]..rect[2]).contains(&bp.0) && (rect[1]..rect[3]).contains(&bp.1));
    let mut stores = 0;
    art.blit_radar(0, frame, center, |point, color| {
        assert_ne!(
            point, bp,
            "the control pixel must be transparent in this frame"
        );
        assert_eq!(
            color_at(&beacon_pic, ((point.0 + ox) as u32, (point.1 + oy) as u32)),
            color
        );
        stores += 1;
    });
    assert!(stores > 0);
    assert_ne!(color_at(&before, beacon_pixel), COLOR_SHROUD);
    assert_eq!(
        color_at(&beacon_pic, beacon_pixel),
        color_at(&before, beacon_pixel)
    );
    // The executable schedules the last visible frame and first dark frame
    // of this eight-frame SHP. Later dark frames only mark on deletion.
    assert_eq!(art.radar_erase_rect(center, Some(7)), Some(rect));
    assert_eq!(art.radar_erase_rect(center, Some(8)), Some(rect));
    assert_eq!(art.radar_erase_rect(center, Some(9)), None);
    assert_eq!(art.radar_erase_rect(center, None), Some(rect));
    ordinary_frame(&mut scene, None);
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let erased = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(color_at(&erased, beacon_pixel), COLOR_SHROUD);
    assert_eq!(
        color_at(&erased, second_pixel),
        color_at(&before, second_pixel)
    );
    scene
        .runtime
        .simulation
        .mark_radar_terrain_dirty_for_test([first]);
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let after_mark = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(color_at(&after_mark, first_pixel), COLOR_SHROUD);
    assert_eq!(
        color_at(&after_mark, second_pixel),
        color_at(&before, second_pixel)
    );

    let waypoint = crate::map::waypoints::Waypoint {
        index: 9,
        rx: first.0,
        ry: first.1,
    };
    scene
        .runtime
        .simulation
        .install_waypoints(&[(waypoint.index, waypoint)].into_iter().collect());
    assert!(
        scene
            .runtime
            .simulation
            .trigger_reveal_at_waypoint(9, UninitContext::new(&scene.runtime.resources.rules),)
    );
    assert!(scene.runtime.has_radar_visibility_marks());
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let waypoint_reveal = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(
        color_at(&waypoint_reveal, first_pixel),
        color_at(&before, first_pixel)
    );

    // A deletion on an otherwise idle picture has its own mark, even if the
    // beacon was already dark and has no previous drawing mark left.
    assert!(presentations[0].minimap.pending_beacon_rects.is_empty());
    let remote = [
        i32::from(second.0) * 256 + 128,
        i32::from(second.1) * 256 + 128,
        0,
    ];
    presentations[0].minimap.erase_beacon(&art, remote);
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    assert_eq!(
        color_at(&read_uploaded(&gpu, &mut presentations[0]), second_pixel),
        COLOR_SHROUD
    );
    scene
        .runtime
        .simulation
        .mark_radar_terrain_dirty_for_test([second]);
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let after_second_mark = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(color_at(&after_second_mark, second_pixel), COLOR_SHROUD);

    scene.runtime.simulation.reveal_entire_map(
        Some(owner),
        UninitContext::new(&scene.runtime.resources.rules),
    );
    present_with_visibility(&gpu, &mut scene, &mut presentations, false);
    let revealed = read_uploaded(&gpu, &mut presentations[0]);
    assert_eq!(
        color_at(&revealed, first_pixel),
        color_at(&before, first_pixel)
    );
    assert_eq!(
        color_at(&revealed, second_pixel),
        color_at(&before, second_pixel)
    );
}

fn backlogs_empty(presentations: &mut [Presented]) -> bool {
    presentations.iter_mut().all(|presented| {
        AsMut::<crate::render::radar::RadarTerrainBacklog>::as_mut(&mut presented.minimap)
            .cells()
            .is_empty()
    })
}

#[test]
#[ignore = "requires retail XMP03T4 and GPU; natural first-frame ore, texture publication and retained acknowledgement"]
fn retail_authored_ore_spread_reaches_uploaded_minimap() {
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let profile = crate::test_fixture::json("tools/map_observation.ore-spread.example.json");
    let launch = serde_json::from_value(profile["launch"].clone()).unwrap();
    let mut scene =
        crate::headless_scenario::load_session(&root, "XMP03T4.MAP", 0x12345678, launch).unwrap();
    let targets = [(71, 24), (72, 24), (73, 24), (71, 25), (71, 26)];
    for &(rx, ry) in &targets {
        assert!(
            scene
                .runtime
                .view()
                .overlay_grid()
                .unwrap()
                .cell(rx, ry)
                .overlay_id
                .is_none()
        );
    }
    let gpu = Gpu::new();
    let mut presentations: Vec<_> = [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ]
    .into_iter()
    .map(|format| new_presentation(&gpu, &scene, format))
    .collect();
    // This exercises the terrain texture owner, whose presenter is enabled here.
    // The normal MCV-only opening does not yet have an online radar building.
    present(&gpu, &mut scene, &mut presentations);
    let before = presentations[0]
        .minimap
        .native_radar_terrain
        .as_ref()
        .unwrap()
        .raw_rgb()
        .to_vec();
    ordinary_frame(&mut scene, None);
    let grown: Vec<_> = targets
        .into_iter()
        .filter(|&(rx, ry)| {
            scene
                .runtime
                .view()
                .overlay_grid()
                .unwrap()
                .cell(rx, ry)
                .overlay_id
                .is_some()
        })
        .collect();
    assert!(
        !grown.is_empty(),
        "ordinary first frame creates ore without supplied queues/RNG/timers"
    );
    let dirty = scene.sim().radar_terrain_dirty_cells().to_vec();
    for cell in &grown {
        assert!(
            dirty.contains(cell),
            "new resource membership publishes {cell:?}"
        );
    }
    let commit = present(&gpu, &mut scene, &mut presentations);
    assert!(commit.consumed_generation.is_some());
    assert!(commit.acknowledged);
    assert!(scene.sim().radar_terrain_dirty_cells().is_empty());
    assert!(backlogs_empty(&mut presentations));
    let hash = scene.sim().state_hash();
    for presented in &mut presentations {
        let surface = presented.minimap.native_radar_terrain.as_ref().unwrap();
        let geometry = surface.geometry();
        for &cell in &grown {
            let (x, y) = geometry.cell_to_raw_pixel(cell);
            let index = (y * geometry.raw_size().0 + x) as usize;
            assert_ne!(
                &surface.raw_rgb()[index..index + 2],
                &before[index..index + 2]
            );
        }
        let expected = revealed_picture(presented);
        assert_eq!(
            read_uploaded(&gpu, presented),
            expected,
            "uploaded natural ore/{:?}",
            presented.format
        );
        let surface = presented.minimap.native_radar_terrain.as_ref().unwrap();
        // Original initialization654650/Fill654EA0 consumes current Cell47C060.
        // Retaining authored map overlays must not hide naturally added cells.
        let mut fresh = new_presentation(&gpu, &scene, presented.format);
        assert_eq!(
            fresh
                .minimap
                .native_radar_terrain
                .as_ref()
                .unwrap()
                .raw_rgb(),
            surface.raw_rgb(),
            "reconstruction and incremental publication share live Cell authority"
        );
        let expected = revealed_picture(&fresh);
        assert_eq!(
            read_uploaded(&gpu, &mut fresh),
            expected,
            "constructor uploads current terrain"
        );
    }
    assert_eq!(scene.sim().state_hash(), hash);
    let again = present(&gpu, &mut scene, &mut presentations);
    assert_eq!(again.consumed_generation, None);
    assert!(!again.acknowledged);
}

#[test]
#[ignore = "requires retail GoldSt and GPU; paid radar, real HARV depletion, texture upload and acknowledgement"]
fn retail_ore_depletion_reaches_uploaded_minimap_and_acknowledges_once() {
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("physical retail root"));
    let mut scene = paid_soviet_opening(&root);
    let gpu = Gpu::new();
    let mut presentations: Vec<_> = [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ]
    .into_iter()
    .map(|format| new_presentation(&gpu, &scene, format))
    .collect();
    present(&gpu, &mut scene, &mut presentations);
    let miner = one_owned(&scene, "HARV");
    ordinary_frame(
        &mut scene,
        Some(Command::clicked_mission(
            miner,
            crate::sim::mission::MissionType::Harvest,
            crate::sim::combat::TargetKind::Cell(ORE.0, ORE.1),
        )),
    );
    let packet: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/ore_render.json",
    ))
    .unwrap();
    let native = &packet["radar"]["depletion"];
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..2400 {
        let cell = *scene
            .runtime
            .view()
            .overlay_grid()
            .unwrap()
            .cell(ORE.0, ORE.1);
        let name = if cell.overlay_id.is_none() {
            "empty"
        } else if cell.overlay_data == 0 {
            "density_0"
        } else if cell.overlay_data == 1 {
            "density_1"
        } else {
            "other"
        };
        if name != "other" && seen.insert(name) {
            let row = native["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == name)
                .unwrap();
            let view = scene.runtime.view();
            let terrain = view.resolved_terrain().unwrap().cell(ORE.0, ORE.1).unwrap();
            assert_eq!(
                serde_json::json!([
                    terrain.final_tile_index,
                    terrain.final_sub_tile as u16,
                    terrain.level as u16,
                    terrain.slope_type as u16,
                ]),
                serde_json::json!([
                    row["state"]["tile"],
                    row["state"]["subtile"],
                    row["state"]["level"],
                    row["state"]["slope"],
                ]),
                "actual current terrain at {name}"
            );
            let entity = view.entities().get(miner).unwrap();
            assert_eq!((entity.position.rx(), entity.position.ry()), ORE);
            let cells = scene.sim().radar_terrain_dirty_cells().to_vec();
            // Partial reduction itself is tactical-only, but fresh sight
            // notifications (original5865F0) independently enqueue radar cells
            // during this unpresented HARV journey. Consume that real pending
            // batch too; only full removal requires ORE to be in it.
            if name == "empty" {
                assert!(cells.contains(&ORE), "identity removal dirties this Cell");
            }
            let pending = !cells.is_empty();
            let commit = present(&gpu, &mut scene, &mut presentations);
            if pending {
                assert!(commit.consumed_generation.is_some());
                assert!(
                    commit.acknowledged,
                    "the pending terrain upload is acknowledged"
                );
                assert!(
                    backlogs_empty(&mut presentations),
                    "the successful upload retires the drained batch"
                );
            } else {
                assert_eq!(commit.consumed_generation, None);
                assert!(!commit.acknowledged);
            }
            for presented in &mut presentations {
                let surface = presented.minimap.native_radar_terrain.as_ref().unwrap();
                let geometry = surface.geometry();
                let (x, y) = geometry.cell_to_raw_pixel(ORE);
                let index = (y * geometry.raw_size().0 + x) as usize;
                assert_eq!(
                    serde_json::json!(&surface.raw_rgb()[index..index + 2]),
                    row["color_pair"]
                );
                let expected = revealed_picture(presented);
                assert_eq!(
                    read_uploaded(&gpu, presented),
                    expected,
                    "actual uploaded minimap {name}/{:?}",
                    presented.format
                );
            }
            let again = present(&gpu, &mut scene, &mut presentations);
            assert_eq!(again.consumed_generation, None);
            assert!(!again.acknowledged);
        }
        if seen.contains("empty") {
            break;
        }
        ordinary_frame(&mut scene, None);
    }
    assert_eq!(
        seen,
        std::collections::BTreeSet::from(["density_1", "density_0", "empty"])
    );
    assert_eq!(one_owned(&scene, "HARV"), miner);

    // Native full initialization/rebuild654650 -> Fill654EA0 calls current
    // Cell47C060 at654F99. Reconstruct from the actually depleted world while
    // retaining authored map overlays: a stale startup snapshot revives ore.
    // This tests reconstruction authority, not a native allocation on harvest.
    let before = scene.sim().state_hash();
    let empty = native["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "empty")
        .unwrap();
    for presented in &presentations {
        let mut fresh = new_presentation(&gpu, &scene, presented.format);
        let surface = fresh.minimap.native_radar_terrain.as_ref().unwrap();
        let geometry = surface.geometry();
        let (x, y) = geometry.cell_to_raw_pixel(ORE);
        let index = (y * geometry.raw_size().0 + x) as usize;
        assert_eq!(
            serde_json::json!(&surface.raw_rgb()[index..index + 2]),
            empty["color_pair"],
            "fresh constructor uses current Cell colors"
        );
        let expected = revealed_picture(&fresh);
        assert_eq!(
            read_uploaded(&gpu, &mut fresh),
            expected,
            "constructor uploads its current terrain before a dirty update"
        );
    }
    assert_eq!(scene.sim().state_hash(), before);
}
