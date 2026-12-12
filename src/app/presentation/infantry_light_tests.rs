//! Infantry DrawIt518F90 light boundaries and production SHP forwarding.

use super::*;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{test_grid, test_smudge_cell};
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::scenario_session::{ScenarioLightProfileUnits, ScenarioLightingState};
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;

#[test]
fn infantry_body_light_respects_side_threshold_signed_height_and_weather() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nExtraInfantryLight=.2\n[InfantryTypes]\n0=E1\n",
    ))
    .unwrap();
    assert_eq!(rules.general.extra_infantry_light, 200);
    // Observed whole GI DrawIt outputs with top1000, Extra200, cell level0
    // and Normal/Ion/Dominator Level32/-12/77. The last control activates
    // all three weather effects; Ion wins over Dominator and Nuke fade-in.
    for (flags, z, on_bridge, all_weather, height, total) in [
        (0x10000, 208, false, false, 208, 700),  // side_equal208
        (0x10000, 209, false, false, 209, 1232), // side_above208
        (0x100, 416, true, false, 0, 1200),      // bridge_deck_height0
        (0x100, 209, true, false, -207, 1200),   // bridge_height_minus207
        (0x100, 208, true, false, -208, 1168),   // bridge_height_minus208
        (0x100, 832, true, true, 416, 1176),     // bridge_all_weather_ion_wins
    ] {
        let terrain = test_grid(32, 32, |x, y| {
            let mut cell = test_smudge_cell(x, y);
            if (x, y) == (10, 20) {
                cell.bridge_facts.raw_flags = flags;
            }
            cell
        });
        let mut sim = Simulation::new();
        let owner = sim.intern("OWNER");
        let kind = sim.intern("E1");
        let mut infantry = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            20,
            0,
            0,
            owner,
            Health::new(125),
            kind,
            EntityCategory::Infantry,
            0,
            5,
            false,
        );
        infantry.position.put_location(DriveCoord {
            x: 2688,
            y: 5248,
            z,
        });
        let mut status = crate::sim::entity_store::HotStatus::default();
        status.set_on_bridge_for_test(on_bridge);
        let mut normal = ScenarioLightProfileUnits::normal_default();
        normal.level_units = 32;
        let mut ion = ScenarioLightProfileUnits::ion_default();
        ion.level_units = -12;
        let mut dominator = ScenarioLightProfileUnits::dominator_default();
        dominator.level_units = 77;
        *sim.session_mut_for_test().lighting_mut() =
            ScenarioLightingState::new(normal, ion, dominator, 1, 1);
        if all_weather {
            sim.session_mut_for_test()
                .lighting_mut()
                .set_nuke_flash_for_test(1, 0, 30);
            *sim.psychic_dominator_mut_for_test() =
                PsychicDominatorState::for_test(5, (0, 0), None, None);
            *sim.lightning_storm_mut_for_test() = LightningStorm::raging_for_test(owner, (0, 0));
        }
        // Check live state/RNG/shared-Dummy nonmutation once, on the weather
        // control that exercises both height and profile selection.
        let before = all_weather.then(|| {
            (
                sim.state_hash(),
                sim.rng_state(),
                terrain.shared_cell_dummy().snapshot(),
            )
        });
        let cells = NativeCellQuery::isolated(&terrain);
        assert_eq!(
            crate::sim::movement::air_movement::queried_flight_height(
                &infantry,
                on_bridge,
                Some(&cells)
            ),
            height,
            "z={z}, OnBridge={on_bridge}: deck-relative height",
        );
        let record = ObjectRecord::of_test_in_with_hot(
            &infantry,
            crate::sim::movement::FacingClass::default(),
            status,
            Some(&terrain),
            &rules,
        );
        let extra = body_extra_light(&record, &rules, &sim, Some(&cells));
        // An empty light grid explicitly supplies the native top1000 prior.
        assert_eq!(
            body_palette_light(&CellLightGrid::new(), (10, 20), extra).brightness(),
            total,
            "flags={flags:x}, z={z}, OnBridge={on_bridge}",
        );
        if let Some(before) = before {
            assert_eq!(body_extra_light(&record, &rules, &sim, None), 200);
            assert_eq!(
                (
                    sim.state_hash(),
                    sim.rng_state(),
                    terrain.shared_cell_dummy().snapshot()
                ),
                before,
            );
        }
    }
}

fn assert_shp_light(runtime: &mut SimRuntime, id: u64, light: &CellLightGrid, expected: i32) {
    let sim = &runtime.simulation;
    let before = (
        sim.state_hash(),
        sim.rng_state(),
        sim.resolved_terrain()
            .unwrap()
            .shared_cell_dummy()
            .snapshot(),
    );
    let frame = PresentationFrame::capture(runtime, &Default::default(), false);
    let viewer = sim.session().current_house();
    let presentation = runtime.presentation_copy(viewer, None);
    assert_shp_light_on_frame(&presentation, &frame, id, light, expected);
    let sim = &runtime.simulation;
    assert_eq!(
        (
            sim.state_hash(),
            sim.rng_state(),
            sim.resolved_terrain()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
        ),
        before,
    );
}

fn assert_shp_light_on_frame(
    runtime: &SimRuntime,
    frame: &PresentationFrame,
    id: u64,
    light: &CellLightGrid,
    expected: i32,
) {
    let [x, y] = frame.object(id).unwrap().pose.screen;
    let body = shp_body_in_view(runtime, frame, id, light, [x - 400., y - 300.], 1.0)
        .expect("ordinary Display emits the GI body");
    assert_eq!(body.palette_light.brightness(), expected);
    for channel in body.tint {
        assert!((channel - expected as f32 / 1000.0).abs() < 0.000_001);
    }
}

/// Keep real Display admission and SHP emission. The minimal atlas covers the
/// authored six-frame Ready/Walk and retail GI's eight-facing Ready block.
fn shp_body_in_view(
    runtime: &SimRuntime,
    frame: &PresentationFrame,
    id: u64,
    light: &CellLightGrid,
    camera: [f32; 2],
    zoom: f32,
) -> Option<crate::render::batch::SpriteInstance> {
    use crate::app::presentation::instances::{ShpInputs, build_shp_instances_from_inputs};
    use crate::app::presentation::render::draw_plan_lowering::{ObjectTexture, PlannedObjects};
    use crate::render::sprite_atlas::{
        ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
    };
    use crate::rules::house_colors::HouseColorIndex;

    let actor = frame.object(id).unwrap();
    let owner_name = runtime.simulation.resolve(actor.owner());
    let entry = ShpSpriteEntry {
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [4.0; 2],
        offset_x: 0.0,
        offset_y: 0.0,
        canvas_rect: [0.0, 0.0, 4.0, 4.0],
        extended: true,
        page: 7,
        source_palette: 1,
    };
    let atlas = SpriteAtlas::from_test_entries(
        (0..8)
            .map(|frame| {
                (
                    ShpSpriteKey {
                        palette_context: ShpPaletteContext::Legacy,
                        type_id: "E1".into(),
                        facing: 0,
                        frame,
                        house_color: HouseColorIndex(0),
                    },
                    entry,
                )
            })
            .collect(),
    );
    let voxel_images = std::cell::RefCell::default();
    let zshape_skips = std::cell::RefCell::default();
    let colors =
        crate::map::houses::HouseColorMap::from([(owner_name.to_owned(), HouseColorIndex(0))]);
    let mut draws = PlannedObjects::default();
    build_shp_instances_from_inputs(
        &ShpInputs {
            motion: None,
            diagnostics: None,
            runtime,
            frame,
            atlas: Some(&atlas),
            overlay_atlas: None,
            unit_atlas: None,
            voxel_images: &voxel_images,
            zshape_skips: &zshape_skips,
            depth_tested_images: None,
            camera,
            render_size: [800, 600],
            zoom,
            building_viewport: crate::app::presentation::render::tactical_world_viewport(
                camera,
                [
                    0,
                    0,
                    (800.0 / zoom).ceil() as u32,
                    (600.0 / zoom).ceil() as u32,
                ],
            ),
            axis: crate::render::batch::DepthAxis {
                origin_y: 0.0,
                world_height: 10_000.0,
            },
            local_owner: Some(owner_name),
            ignore_visibility: true,
            lighting: light,
            house_colors: &colors,
            building_zshape: None,
            model_frame: None,
        },
        &mut draws,
        frame.display_order(),
    );
    let draws = draws.into_owned();
    let mut bodies = draws
        .iter()
        .filter(|draw| draw.parent.id == id)
        .flat_map(|draw| &draw.pieces)
        .filter(|piece| piece.target == ObjectTexture::ShpPage(7));
    let body = bodies.next().map(|piece| piece.instance);
    assert!(
        bodies.next().is_none(),
        "at most one GI body per display entry"
    );
    body
}

fn gi_render_fixture() -> (SimRuntime, u64) {
    // Deliberate component-scene rules/art, not a retail type-load claim.
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[AudioVisual]\nExtraInfantryLight=.2\n[InfantryTypes]\n0=E1\n\
             [E1]\nImage=GI\nStrength=125\nSpeed=4\nMovementZone=Infantry\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        ),
        &IniFile::from_str("[GI]\nSequence=GISequence\n[GISequence]\nReady=0,6,0\nWalk=0,6,0\n"),
    )
    .unwrap();
    assert_eq!(rules.general.extra_infantry_light, 200);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    sim.set_input_delay_ticks(0);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let id = sim
        .spawn_object("E1", "Americans", 10, 20, 0, &rules)
        .unwrap();
    (
        SimRuntime {
            simulation: sim,
            resources: SimResources::new(rules).into(),
        },
        id,
    )
}

#[cfg(debug_assertions)]
#[test]
fn debug_first_frame_draws_infantry_from_the_published_snapshot() {
    use crate::app::match_runtime::sim_host::SimHost;

    let (runtime, id) = gi_render_fixture();
    let mut host = SimHost::default();
    let mut cache = crate::app::presentation::frame_cache::PresentationFrameCache::default();
    host.install(Some(runtime));
    cache.ensure_frame(&mut host);
    let presentation = host.presentation().unwrap();
    assert!(!std::ptr::eq(presentation, host.home_runtime().unwrap()));

    let mut light = CellLightGrid::new();
    let profile = light.profiles().default_profile_id();
    light.insert_light(
        (10, 20),
        crate::map::lighting::CellLight::compatibility(profile, [1000; 3], 500),
    );
    // The first draw asks for Display order and emits the GI from the
    // host's snapshot, whose world has no live entity store.
    assert_shp_light_on_frame(presentation, &cache.frame(&host).unwrap(), id, &light, 700);
}

#[test]
fn a_camera_jump_draws_the_newly_visible_gi_on_the_same_lent_frame() {
    use crate::app::match_runtime::sim_host::SimHost;

    let (runtime, id) = gi_render_fixture();
    let mut host = SimHost::default();
    let mut cache = crate::app::presentation::frame_cache::PresentationFrameCache::default();
    host.install(Some(runtime));
    let prep = cache.prepare_lend(&mut host);
    assert!(host.lend_prepared(Box::new(|_| Box::new(())), prep));
    let runtime = host.presentation().unwrap();
    let frame = cache.frame(&host).unwrap();
    let [x, y] = frame.object(id).unwrap().pose.screen;
    let light = CellLightGrid::new();
    let distant = [x - 1450., y - 300.];
    assert!(shp_body_in_view(runtime, &frame, id, &light, distant, 1.0).is_none());
    for (camera, zoom) in [([x - 400., y - 300.], 1.0), (distant, 0.5)] {
        let body = shp_body_in_view(runtime, &frame, id, &light, camera, zoom)
            .expect("a pan or a wider view reveals the GI on the same simulation frame");
        assert_eq!(body.palette_light.brightness(), 1200);
    }
    assert!(host.take_job_result().is_some());
}

#[test]
fn infantry_shp_top_light_follows_public_move_head_production() {
    use crate::sim::command::Command;

    let (mut runtime, id) = gi_render_fixture();
    // Observed whole GI draws: null-head/destination-only700; a produced
    // head over top1000 gives1200, or700 when only the two tops are swapped.
    let sample = |runtime: &mut SimRuntime, current_top, head_top, expected| {
        let mut light = CellLightGrid::new();
        let profile = light.profiles().default_profile_id();
        for (cell, top) in [((10, 20), current_top), ((11, 20), head_top)] {
            light.insert_light(
                cell,
                crate::map::lighting::CellLight::compatibility(profile, [1000; 3], top),
            );
        }
        assert_shp_light(runtime, id, &light, expected);
    };
    sample(&mut runtime, 500, 1000, 700);
    assert!(runtime.simulation.apply_command(
        "Americans",
        &Command::Move {
            entity_id: id,
            target_rx: 11,
            target_ry: 20
        },
        Some(&runtime.resources.rules),
    ));
    let loco = runtime
        .simulation
        .entities()
        .get(id)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    assert_eq!(loco.walk_destination_cell(), Some((11, 20)));
    assert!(
        loco.step_head().is_none(),
        "a destination does not supply a head"
    );
    sample(&mut runtime, 500, 1000, 700);

    let mut produced = false;
    for _ in 0..128 {
        runtime
            .advance_frame_for_tooling(&[], 67)
            .expect("ordinary Move frame");
        let sim = &runtime.simulation;
        let actor = sim.entities().get(id).unwrap();
        let navigation = sim.foot_navigation_coordinate(id).unwrap();
        if (actor.position.rx(), actor.position.ry()) == (10, 20)
            && (navigation.x / 256, navigation.y / 256) == (11, 20)
        {
            sample(&mut runtime, 500, 1000, 1200);
            sample(&mut runtime, 1000, 500, 700);
            produced = true;
            break;
        }
    }
    assert!(produced, "public Move must produce physical10,20/head11,20");
}

#[test]
#[ignore = "slow; physical Hills loader and ordinary Infantry placement"]
fn retail_gi_body_light_on_the_physical_hills_bridge_side() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut launch = crate::headless_scenario::battle_session(
        "Hills.mmx",
        &[(LaunchCountry::America, AiDifficulty::Easy)],
    );
    launch.options.bases = false;
    launch.options.unit_count = 0;
    launch.options.short_game = false;
    let mut scene =
        crate::headless_scenario::load_session(&retail, "Hills.mmx", 0x0051_8F90, launch).unwrap();
    let owner = scene.sim().session().current_house().unwrap();
    let owner_name = scene.sim().resolve(owner).to_owned();
    let rt = &mut scene.runtime;
    let id = rt
        .simulation
        .spawn_object_with_map_overlays("E1", &owner_name, 78, 76, 0, &rt.resources.rules)
        .unwrap();
    let sim = scene.sim();
    let terrain = sim.resolved_terrain().unwrap();
    let (actor, actor_status) = sim.entities().get_with_status(id).unwrap();
    let cell = terrain.cell(78, 76).unwrap();
    assert_eq!(cell.bridge_facts.raw_flags & 0x10B00, 0x10B00);
    assert_eq!(cell.level, 2);
    assert!(!actor_status.on_bridge());
    let cells = NativeCellQuery::isolated(terrain);
    assert_eq!(
        crate::sim::movement::air_movement::queried_flight_height(
            actor,
            actor_status.on_bridge(),
            Some(&cells)
        ),
        0
    );
    assert_eq!(
        scene.runtime.resources.rules.general.extra_infantry_light,
        200
    );
    // Original GI draw projected these physical flags/level into sparse
    // cells: top1000 + extra(-300) = observed700. This is not a claim about
    // native Hills traversal or the physical map's lighting scalar.
    let frame = PresentationFrame::capture(&scene.runtime, &Default::default(), false);
    assert_eq!(
        body_extra_light(
            frame.object(id).unwrap(),
            &scene.runtime.resources.rules,
            sim,
            Some(&cells),
        ),
        -300
    );
    assert_shp_light(&mut scene.runtime, id, &CellLightGrid::new(), 700);
}
