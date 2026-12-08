//! Radar clicks resolved against the app's tactical camera and captured
//! frame (moved from `render::radar::interaction`'s tests, which cannot reach
//! the app).

use crate::render::radar::geometry::NativeRadarSurfaceGeometry;
use crate::render::radar::interaction::*;
use crate::render::radar::tracker::{RadarObjectUpdate, RetainedRadarTracker};
use crate::render::radar::visibility::{
    RadarMobileVisibilityFacts, RadarRegistrationVisibilityFacts,
};
use crate::sim::intern::test_intern;

fn tracker_update(stable_id: u64, foundation: Option<(u32, u32)>) -> RadarObjectUpdate {
    RadarObjectUpdate {
        stable_id,
        owner: test_intern("Enemy"),
        origin: (40, 60),
        event_source_cell: None,
        enemy_sensed_prefilter: true,
        sensor_array_warn: true,
        foundation,
        radar_scale: 1.0,
        discovery_observed: true,
        visibility: RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            type_invisible: false,
            sinking: false,
            object_alive: true,
            in_limbo: false,
            owner_is_human_player: false,
            fresh_in_playfield: true,
            shrouded: false,
            cloak_state: 0,
            has_sensor: false,
            allied_with_current_player: false,
            height_leptons: 0,
            veteran_radar_invisible: false,
        }),
        local_front: false,
        surface_edge: None,
    }
}

#[test]
#[ignore = "requires retail assets; ordinary moving AMCV radar hit must use its navigation cell"]
fn retail_moving_radar_hit_uses_navigation_cell_before_camera_center() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition};

    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let mut launch = crate::headless_scenario::battle_session(
        "GoldSt.mmx",
        &[(LaunchCountry::France, AiDifficulty::Easy)],
    );
    launch.local_player_mut().name = "VERA-OBSERVER".into();
    launch.local_slot_mut().start_position = LaunchStartPosition::Position(3);
    launch.opponents[0].start_position = LaunchStartPosition::Position(0);
    launch.options.unit_count = 0;
    let mut scene =
        crate::headless_scenario::load_session(&root, "GoldSt.mmx", 0x1234_5678, launch).unwrap();
    let owner = scene.sim().session().current_house().unwrap();
    let id = scene
        .sim()
        .entities()
        .iter_sorted()
        .find(|(_, entity)| {
            entity.owner() == owner && scene.sim().resolve(entity.type_ref()) == "AMCV"
        })
        .map(|(id, _)| id)
        .unwrap();
    let command = CommandEnvelope::new(
        owner,
        scene.sim().session().tick() + 1,
        Command::Move {
            entity_id: id,
            target_rx: 111,
            target_ry: 27,
        },
    );
    let packet = crate::test_fixture::json("tools/input_oracle/radar_click.json");
    let row = |name: &str| {
        packet["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == name)
            .unwrap()
    };
    let mut moving_checked = false;
    for frame in 0..160 {
        scene
            .runtime
            .advance_frame(
                if frame == 0 {
                    std::slice::from_ref(&command)
                } else {
                    &[]
                },
                22,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let sim = scene.sim();
        let entity = sim.entities().get(id).unwrap();
        let navigation = sim.foot_navigation_coordinate(id).unwrap();
        let navigation_cell = ((navigation.x / 256) as i16, (navigation.y / 256) as i16);
        if !moving_checked
            && (entity.position.rx(), entity.position.ry()) == (110, 27)
            && navigation_cell == (111, 27)
        {
            // Independent original Move-produced states; compare the event,
            // not the fixture's absolute frame or supplied tracker lifetime.
            assert_native_radar_camera_case(
                sim,
                &scene.runtime.resources.rules,
                id,
                row("moving_occupied"),
            );
            moving_checked = true;
        }
    }
    assert!(
        moving_checked,
        "ordinary Move must distinguish physical and navigation cells"
    );
    let stop = CommandEnvelope::new(
        owner,
        scene.sim().session().tick() + 1,
        Command::Stop { entity_id: id },
    );
    scene
        .runtime
        .advance_frame(
            &[stop],
            22,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .unwrap();
    for _ in 0..3 {
        assert_native_radar_camera_case(
            scene.sim(),
            &scene.runtime.resources.rules,
            id,
            row("stopped_occupied"),
        );
        scene
            .runtime
            .advance_frame(&[], 22, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    assert_native_radar_camera_case(
        scene.sim(),
        &scene.runtime.resources.rules,
        id,
        row("empty_physical_ramp"),
    );
}

fn assert_native_radar_camera_case(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    row: &serde_json::Value,
) {
    let hash = sim.state_hash();
    let input = &row["input"];
    let calls = row["calls"].as_array().unwrap();
    let call = |name: &str| calls.iter().find(|call| call["name"] == name).unwrap();
    let pair = |value: &serde_json::Value| {
        (
            value[0].as_i64().unwrap() as i32,
            value[1].as_i64().unwrap() as i32,
        )
    };
    let pixel = pair(&row["pixel"]);
    let surface = NativeRadarSurfaceGeometry::from_raw_rect(
        input["column_base"].as_i64().unwrap() as i32,
        input["row_base"].as_i64().unwrap() as i32,
        input["image_rect"][2].as_i64().unwrap() as i32,
        input["image_rect"][3].as_i64().unwrap() as i32,
    )
    .unwrap();
    assert_eq!(
        surface.zoom().to_bits(),
        input["zoom_bits"].as_u64().unwrap() as u32
    );
    let mut tracker = RetainedRadarTracker::default();
    if input["tracked"] != false {
        let mut update = tracker_update(id, None);
        update.origin = pixel;
        tracker.update_object(update, false);
    }
    let input_target = native_input_target_at_pixel(
        RadarPick::native(surface, pixel),
        &tracker,
        &crate::app::presentation::frame::PresentationFrame::of_test(sim, rules),
    );
    assert_eq!(
        input_target.tracker_hit,
        (input["tracked"] != false).then_some(id)
    );
    let signed = (input_target.cell.0 as i16, input_target.cell.1 as i16);
    let expected = pair(&call("radar_pick")["cell"]);
    assert_eq!(
        (i32::from(signed.0), i32::from(signed.1)),
        expected,
        "{}",
        input["name"]
    );
    let target = native_camera_target_from_signed(
        signed,
        pair(&input["map_size"]),
        pair(&input["viewport"]),
        sim.resolved_terrain().unwrap(),
    )
    .unwrap();
    let xyz = &call("cell_center")["xyz"];
    assert_eq!(
        target.world_leptons,
        (
            xyz[0].as_i64().unwrap() as i32,
            xyz[1].as_i64().unwrap() as i32,
            xyz[2].as_i64().unwrap() as i32
        )
    );
    assert_eq!(call("set_view")["xyz"], *xyz);
    let (x, y, z) = target.world_leptons;
    let world = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
    let native_center = pair(&row["after"]["committed"]);
    // VERA's established world-pixel frame has the common row bias;
    // original6D6070/6D8B30 store native pixels without that frame origin.
    let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
    assert_eq!(
        world,
        (
            native_center.0 as f32 + bias.0,
            native_center.1 as f32 + bias.1
        )
    );
    let viewport = pair(&input["viewport"]);
    let top_left = crate::app::input::camera::tactical_camera_top_left(
        world,
        viewport.0 as f32,
        viewport.1 as f32,
        1.0,
    );
    let native_top_left = pair(&row["after"]["top_left"]);
    assert_eq!(
        top_left,
        (
            native_top_left.0 as f32 + bias.0,
            native_top_left.1 as f32 + bias.1
        )
    );
    assert_eq!(
        sim.state_hash(),
        hash,
        "radar/camera queries must not mutate simulation"
    );
}

#[test]
fn native_click_cellclass_xyz_uses_the_full_6d6070_camera_projection() {
    // Cell (55,55), Level=2, slope 1 at center: 208 base + 52 slope.
    // Get_Center_Coords 0x00480A30 passes this complete XYZ to 0x006D6070;
    // the latter projects/AdjustForZ before writing current and desired to
    // one identical immediate top-left (represented by Rust's one point).
    let world = crate::util::lepton::absolute_leptons_to_screen(14_208, 14_208, 260);
    assert_eq!(world, (0.0, 1_643.0));
    let camera = crate::app::input::camera::tactical_camera_top_left(world, 856.0, 736.0, 1.0);
    assert_eq!(camera, (-428.0, 1_275.0));
    assert_eq!(((world.0 - camera.0), (world.1 - camera.1)), (428.0, 368.0),);

    let level_only = crate::util::lepton::absolute_leptons_to_screen(14_208, 14_208, 208);
    assert_eq!(level_only, (0.0, 1_650.0));
    assert_ne!(
        world, level_only,
        "the slope contribution cannot be reconstructed from Level"
    );
}
