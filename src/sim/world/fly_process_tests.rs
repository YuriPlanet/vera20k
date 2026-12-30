//! Fly Process (`0x004CCB40`) frame by frame, its map-edge admission and
//! Stop_Moving (`0x004CCFD0`) against the original executable:
//! `tools/spatial_oracle/fly_process.json`, `fly_map_edge.json` and
//! `fly_stop.json`.

use super::{FlyMapEdge, fly_map_edge, rear_approach_destination};
use super::{fly_landing_trigger, paid_fly_speed};
use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::rules::art_data::ArtRegistry;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::movement::fly_height::FlyRuntime;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::fly_orders::fly_stop_order;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::clear_lifecycle_test_events_for_test;
use crate::sim::world::lifecycle_tests::{insert_entity, install_common_raw_terrain};
use crate::sim::world::sim_map_services::set_input_delay_ticks;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_playfield_size_height_for_test;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

const AIRCRAFT: u64 = 1;
const TARGET: u64 = 2;
const DOCK: u64 = 3;

/// Original grounded ORCA MoveTo4CCC80 -> Process4CCB40 -> speed4CFE20.
/// The native nonzero ramp pays 13 at its fourth step and reaches 35 at11.
#[test]
fn retail_harrier_move_preserves_native_acceleration_across_save() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::snapshot::GameSnapshot;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
    let owner = sim.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        ..crate::sim::arena_fixture::OPEN_PLAYFIELD
    }));
    set_playfield_size_height_for_test(&mut sim.playfield_size_height, Some(64));
    set_input_delay_ticks(&mut sim.input_delay_ticks, 0);
    for (kind, house, cell) in [
        ("GAPOWR", "Americans", (40, 48)),
        ("NAPOWR", "Russians", (90, 80)),
    ] {
        sim.spawn_object(kind, house, cell.0, cell.1, 0, &rules)
            .unwrap();
    }
    let plane = sim
        .spawn_object("ORCA", "Americans", 50, 64, 0, &rules)
        .unwrap();
    let type_speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(
        rules.object("ORCA").unwrap().speed,
    );
    assert_eq!(type_speed, 35);
    let mut commands = vec![CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: plane,
            target_rx: 100,
            target_ry: 64,
        },
    )];
    let native_paid = [3, 7, 10, 13, 17, 20, 24, 27, 31, 34, 35];
    let mut step = 0;
    let mut physical_step = 0;
    let mut restored = None;
    for _ in 0..160 {
        let frame = sim.session.binary_frame();
        let (before, before_status) = sim.entities().get_with_status(plane).unwrap();
        let before_xyz = ground_pose::object_location(
            before,
            before_status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        let before_facing = sim.entities().body_facing_current(plane, frame).unwrap();
        let before_fly = before.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        let before_paid = crate::sim::movement::air_movement::current_fly_speed(
            type_speed,
            before_fly.current_speed(),
        );
        if before_paid > 0 {
            assert!(!before_fly.has_phase_callback());
            assert!(before_xyz.z > 0);
            assert!(before_fly.destination().x - before_xyz.x > 0x300);
            assert_eq!(
                before_paid,
                native_paid[physical_step],
                "native pre-motion payment{}",
                physical_step + 1
            );
        }
        let grid = path_grid_snapshot(&sim.map.path_grid);
        sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
        if let Some(restored) = restored.as_mut() {
            let restored: &mut Simulation = restored;
            let grid = path_grid_snapshot(&restored.map.path_grid);
            restored.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            let (continued, continued_status) = sim.entities().get_with_status(plane).unwrap();
            let (loaded, loaded_status) = restored.entities().get_with_status(plane).unwrap();
            assert_eq!(
                ground_pose::object_location(
                    loaded,
                    loaded_status.on_bridge(),
                    restored.map.resolved_terrain.as_ref()
                ),
                ground_pose::object_location(
                    continued,
                    continued_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref()
                )
            );
            assert_eq!(
                loaded.locomotor.as_ref().unwrap().fly_runtime(),
                continued.locomotor.as_ref().unwrap().fly_runtime()
            );
        }
        commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        let (plane, plane_status) = sim
            .entities()
            .get_with_status(plane)
            .expect("moving Harrier survives");
        if before_paid > 0 {
            // Motion pays the retained pre-tick current before the late ramp.
            // Use the independently recorded native budget with the live
            // facing; the full-heading trig has its separate native corpus.
            let expected = crate::util::native_trig::facing_step_world_xy(
                [before_xyz.x, before_xyz.y],
                before_facing,
                native_paid[physical_step],
            );
            let actual = ground_pose::object_location(
                plane,
                plane_status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            );
            assert_eq!(
                [actual.x, actual.y],
                expected,
                "admitted native movement{} facing{before_facing:04x}",
                physical_step + 1
            );
            physical_step += 1;
        }
        let speed = plane
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .current_speed();
        let paid = crate::sim::movement::air_movement::current_fly_speed(type_speed, speed);
        if step == 0 && paid == 0 {
            continue;
        }
        if step < native_paid.len() {
            assert_eq!(paid, native_paid[step], "native ramp step{}", step + 1);
            step += 1;
        }
        if step == 3 && restored.is_none() {
            // Save the live, non-dyadic acceleration state without changing it.
            let bytes = GameSnapshot::save(&sim, 0, 0, "Fly acceleration", 0);
            let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
            retain_process_state_for_load(
                &mut loaded.substrate.raw_cell_occupation,
                &mut loaded.session,
                &mut loaded.main_rng,
                &mut loaded.mapgen_rng,
                &mut loaded.map.resolved_terrain,
                &mut loaded.map.shared_cell_dummy,
                crate::sim::world::SnapshotProcessState::Live(&sim),
            );
            loaded.map.resolved_terrain = sim.map.resolved_terrain.clone();
            loaded.restore_after_snapshot_load().unwrap();
            let (loaded_plane, loaded_plane_status) = loaded
                .entities()
                .get_with_status(plane.stable_id())
                .unwrap();
            assert_eq!(
                ground_pose::object_location(
                    loaded_plane,
                    loaded_plane_status.on_bridge(),
                    loaded.map.resolved_terrain.as_ref()
                ),
                ground_pose::object_location(
                    plane,
                    plane_status.on_bridge(),
                    sim.map.resolved_terrain.as_ref()
                )
            );
            assert_eq!(
                loaded
                    .entities()
                    .get(plane.stable_id())
                    .unwrap()
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .fly_runtime(),
                plane.locomotor.as_ref().unwrap().fly_runtime()
            );
            restored = Some(loaded);
        }
        if step == native_paid.len() && physical_step == native_paid.len() {
            return;
        }
    }
    panic!("ordinary Move must produce the complete nonzero speed ramp");
}

fn int(input: &serde_json::Value, key: &str, default: i64) -> i64 {
    input[key].as_i64().unwrap_or(default)
}

fn flag(input: &serde_json::Value, key: &str, default: bool) -> bool {
    input[key].as_bool().unwrap_or(default)
}

fn ints<const N: usize>(value: &serde_json::Value, default: [i32; N]) -> [i32; N] {
    value.as_array().map_or(default, |values| {
        std::array::from_fn(|i| values[i].as_i64().unwrap() as i32)
    })
}

fn coord([x, y, z]: [i32; 3]) -> DriveCoord {
    DriveCoord { x, y, z }
}

/// The oracle's dock: a 3x2 Helipad with four DockingOffsets unless the row
/// says otherwise.
fn dock_offsets(dock: &serde_json::Value) -> Vec<[i32; 3]> {
    dock["offsets"].as_array().map_or_else(
        || vec![[0, -128, 0], [0, 128, 0], [-256, -128, 0], [-256, 128, 0]],
        |offsets| offsets.iter().map(|o| ints(o, [0; 3])).collect(),
    )
}

/// The oracle's BuildingTypes by index: a row's `docks` and buildings name
/// them so.
const BUILDING_TYPES: [&str; 2] = ["PAD", "DEPOT"];

/// The row's types: `TEST` (Speed through the production reader, `Dock=`
/// from the row's `docks`), the `VICTIM` its Target is, the `PAD` its dock
/// is and a `DEPOT`. A Projectile ROT of 0 makes the weapon strafe
/// (`0x0041B7F0`). Clear ground costs Track and Foot 1.0, as the oracle's
/// land cost table.
fn rules_for(input: &serde_json::Value) -> RuleSet {
    let dock = &input["dock"];
    let offsets = dock_offsets(dock);
    let [width, height] = ints(&dock["foundation"], [3, 2]);
    let docks: Vec<&str> = input["docks"].as_array().map_or_else(Vec::new, |docks| {
        docks
            .iter()
            .map(|index| BUILDING_TYPES[index.as_u64().unwrap() as usize])
            .collect()
    });
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nFlightLevel=1500\n[AudioVisual]\nPoseDir={}\n\
         [AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=VICTIM\n\
         [BuildingTypes]\n0=PAD\n1=DEPOT\n\
         [TEST]\nStrength={}\nSpeed={}\nFlightLevel={}\nSlowdownDistance={}\n\
         HunterSeeker={}\nIsDropship={}\nFlyBy={}\nFighter={}\nLandable={}\n\
         AirportBound={}\nPitchAngle=0\nAmmo=1\nPrimary=TestGun\nDock={}\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [TestGun]\nDamage=10\nRange=5\nROF=10\nProjectile=TestShot\nWarhead=TestWH\n\
         [TestShot]\nROT={}\n[TestWH]\nVerses=100%\n[VICTIM]\nStrength=100\n\
         [PAD]\nHelipad={}\nUnitRepair={}\nNumberOfDocks={}\n[DEPOT]\nStrength=500\n\
         [Clear]\nTrack=100%\nFoot=100%\n",
        int(input, "pose_dir", 2),
        int(input, "strength", 150),
        int(input, "ini_speed", 14),
        int(input, "flight_level", -1),
        int(input, "slowdown", 500),
        flag(input, "hunter_seeker", false),
        flag(input, "dropship", false),
        flag(input, "fly_by", false),
        flag(input, "fighter", false),
        flag(input, "landable", true),
        flag(input, "airport_bound", false),
        docks.join(","),
        if flag(input, "strafe", false) { 0 } else { 3 },
        flag(dock, "helipad", true),
        flag(dock, "unit_repair", false),
        offsets.len(),
    )))
    .unwrap();
    rules.general.blockage_path_delay_ticks = 11;
    let mut art = format!("[PAD]\nFoundation={width}x{height}\n");
    for (index, [x, y, z]) in offsets.iter().enumerate() {
        art += &format!("DockingOffset{index}={x},{y},{z}\n");
    }
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(&art)));
    rules
}

/// One living aircraft in the row's in-flight state at its first frame, as
/// `fly_process.py` builds it: over flat ground of 128x128 cells with MapSize
/// 64x64 and LocalSize 0,0,64,64 (or the row's), registered in the air tracker and Display
/// at its height; a Target and a dock building where the row has them.
fn fixture(input: &serde_json::Value) -> (Simulation, RuleSet) {
    let rules = rules_for(input);
    let frame = int(input, "frame", 1000) as u32;
    let mut sim = Simulation::with_seed(0);
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    let [left, top, local_width, local_height] = ints(&input["local"], [0, 0, 64, 64]);
    sim.playfield_bounds = Some(PlayfieldBounds::from_normalized_local_size(
        64,
        left,
        top,
        local_width,
        local_height,
    ));
    sim.playfield_size_height = Some(64);
    install_common_raw_terrain(&mut sim, 128, 128, 0, None);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
    sim.scenario_rng = SimRng::new(31);
    sim.session.set_binary_frame_for_test(frame);
    let [x, y] = ints(&input["cell"], [60, 64]);
    assert_eq!(sim.substrate.allocate_stable_id(), AIRCRAFT);
    insert_entity(&mut sim, AIRCRAFT, EntityCategory::Aircraft);
    let facing = int(input, "facing", 0x4000) as u16;
    let rot = int(input, "rot", 3) as i32;
    *sim.substrate
        .entities
        .body_facing_mut_for_test(AIRCRAFT)
        .unwrap() = FacingClass::new(facing, rot);
    if input["target"].is_array() {
        sim.substrate
            .entities
            .attack_target_mut_for_test(AIRCRAFT)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(TARGET)));
    }
    let (entity, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(AIRCRAFT)
        .unwrap();
    hot.status_mut()
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    hot.status_mut()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    entity.position.set_rx_for_test(x as u16);
    entity.position.set_ry_for_test(y as u16);
    entity.position.set_sub_x_for_test(SimFixed::from_num(128));
    entity.position.set_sub_y_for_test(SimFixed::from_num(128));
    entity
        .position
        .set_exact_z_leptons_for_test(Some(int(input, "z", 1500) as i32));
    hot.health_mut()
        .set_for_test(int(input, "health", 150) as i32);
    entity.barrel_facing = Some(FacingClass::new(facing, rot));
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(int(input, "mission", 2) as i32),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(int(input, "queued", -1) as i32),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(frame),
    });
    let mut ammo = TechnoAmmo::new(1);
    ammo.set_current_for_test(int(input, "ammo", 1) as i32);
    entity.install_ammo_for_test(Some(ammo));
    entity
        .navigation
        .set_nav_com_for_test(match &input["nav_com"] {
            serde_json::Value::String(kind) if kind == "dock" => {
                Some(NavTargetRef::Object { id: DOCK })
            }
            serde_json::Value::Bool(true) => Some(NavTargetRef::cell(80, 64)),
            _ => None,
        });
    if flag(input, "loaner", false) {
        entity.seldom.mission_only.mark();
    }
    hot.status_mut()
        .set_in_playfield_for_test(flag(input, "in_playfield", true));
    entity
        .mission_leaf
        .set_aircraft_action_latch(flag(input, "locked", false));
    entity
        .mission_leaf
        .set_aircraft_transition_ready(u8::from(flag(input, "ready", false)));
    entity.locomotor = Some(LocomotorState::from_object_type(
        rules.object("TEST").unwrap(),
        0,
    ));
    let destination = ints(&input["destination"], [80 * 256 + 128, 64 * 256 + 128, 0]);
    let fly = entity
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap();
    *fly = serde_json::from_value::<FlyRuntime>(serde_json::json!({
        "target_height": int(input, "target_height", 1500),
        "taking_off": flag(input, "taking_off", false),
        "landing": flag(input, "landing", false),
        "destination": destination,
        "cruise_mode": flag(input, "cruise", false),
        "moving": flag(input, "moving", true),
        "airport_bound": flag(input, "airport_bound", false),
    }))
    .unwrap();
    // The original Process fixture packs binary64 priors directly; these
    // inputs do not carry the Q16 restriction of the paid-step corpus.
    fly.set_target_speed_bits_for_test(NativeF64Bits::from_bits(
        input["target_speed"].as_f64().unwrap_or(1.0).to_bits(),
    ));
    fly.set_current_speed_bits_for_test(NativeF64Bits::from_bits(
        input["speed"].as_f64().unwrap_or(1.0).to_bits(),
    ));
    Simulation::aircraft_tracker_add(&sim.session, &mut sim.substrate, AIRCRAFT);
    sim.add_entity_occupancy(AIRCRAFT);
    Simulation::submit_entity_display(
        &sim.interner,
        &mut sim.substrate,
        &sim.map.resolved_terrain,
        AIRCRAFT,
        &rules,
    );

    let owner = sim.substrate.entities.get(AIRCRAFT).unwrap().owner();
    if input["target"].is_array() {
        let [tx, ty, tz] = ints(&input["target"], [0; 3]);
        let (mut target, target_hot) = GameEntity::new_at_frame_zero_for_test(
            TARGET,
            (tx / 256) as u16,
            (ty / 256) as u16,
            0,
            0,
            sim.interner.intern("Russians"),
            Health::new(100),
            sim.interner.intern("VICTIM"),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        target
            .position
            .set_sub_x_for_test(SimFixed::from_num(tx % 256));
        target
            .position
            .set_sub_y_for_test(SimFixed::from_num(ty % 256));
        target.position.set_exact_z_leptons_for_test(Some(tz));
        sim.substrate
            .entities
            .insert_with_hot_for_test(target, target_hot);
        sim.substrate
            .entities
            .status_mut_for_test(TARGET)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
    }
    let dock = &input["dock"];
    if dock.is_object() {
        let [bx, by] = ints(&dock["origin"], [0, 0]);
        let [width, height] = ints(&dock["foundation"], [3, 2]);
        let (mut building, building_hot) = GameEntity::new_at_frame_zero_for_test(
            DOCK,
            bx as u16,
            by as u16,
            0,
            0,
            owner,
            Health::new(1000),
            sim.interner.intern("PAD"),
            EntityCategory::Structure,
            0,
            5,
            true,
        );
        building
            .seldom
            .type_facts
            .set_foundation_for_test(format!("{width}x{height}").into());
        building.position.set_exact_z_leptons_for_test(Some(0));
        building
            .seldom
            .radio_contacts
            .set_capacity(dock_offsets(dock).len());
        if let Some(slot) = dock["slot"].as_u64() {
            building
                .seldom
                .radio_contacts
                .set_slot(slot as usize, AIRCRAFT);
            sim.substrate
                .entities
                .get_mut(AIRCRAFT)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(DOCK);
        }
        sim.substrate
            .entities
            .insert_with_hot_for_test(building, building_hot);
        sim.substrate
            .entities
            .status_mut_for_test(DOCK)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        sim.add_entity_occupancy(DOCK);
    }
    (sim, rules)
}

/// A Stop row's world as `fly_stop.py` builds it: the Process fixture with
/// the row's pitch and Location, its Units (`technos`, not Marked) and its
/// buildings (Marked unless in Limbo), in the oracle's ObjectClass order
/// (aircraft, Units, buildings), the buildings also the House's list in row
/// order.
fn stop_fixture(input: &serde_json::Value) -> (Simulation, RuleSet) {
    let (mut sim, rules) = fixture(input);
    let owner = sim.substrate.entities.get(AIRCRAFT).unwrap().owner();
    let enemy = sim.interner.intern("Russians");
    let entity = sim.substrate.entities.get_mut(AIRCRAFT).unwrap();
    if let Some(pitch) = input["pitch"].as_f64() {
        *entity.flight_attitude_mut() =
            serde_json::from_value(serde_json::json!({ "pitch": SimFixed::from_num(pitch) }))
                .unwrap();
    }
    if input["location"].is_array() {
        let [x, y, z] = ints(&input["location"], [0; 3]);
        entity
            .position
            .set_rx_for_test((x.div_euclid(256)).max(0) as u16);
        entity
            .position
            .set_ry_for_test((y.div_euclid(256)).max(0) as u16);
        entity.position.set_sub_x_for_test(SimFixed::from_num(
            x - i32::from(entity.position.rx()) * 256,
        ));
        entity.position.set_sub_y_for_test(SimFixed::from_num(
            y - i32::from(entity.position.ry()) * 256,
        ));
        entity.position.set_exact_z_leptons_for_test(Some(z));
    }
    let empty = Vec::new();
    for (n, techno) in input["technos"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .enumerate()
    {
        let [x, y, z] = ints(&techno["xyz"], [0; 3]);
        let (mut unit, unit_hot) = GameEntity::new_at_frame_zero_for_test(
            10 + n as u64,
            (x / 256) as u16,
            (y / 256) as u16,
            0,
            0,
            if flag(techno, "enemy", false) {
                enemy
            } else {
                owner
            },
            Health::new(100),
            sim.interner.intern("VICTIM"),
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        unit.position
            .set_sub_x_for_test(SimFixed::from_num(x % 256));
        unit.position
            .set_sub_y_for_test(SimFixed::from_num(y % 256));
        unit.position.set_exact_z_leptons_for_test(Some(z));
        sim.substrate
            .entities
            .insert_with_hot_for_test(unit, unit_hot);
        {
            let status = sim
                .substrate
                .entities
                .status_mut_for_test(10 + n as u64)
                .unwrap();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(true);
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(flag(techno, "limbo", false));
        }
    }
    let mut list = Vec::new();
    for (n, building) in input["buildings"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .enumerate()
    {
        let id = 20 + n as u64;
        let [bx, by] = ints(&building["origin"], [0, 0]);
        let [width, height] = ints(&building["foundation"], [2, 2]);
        let kind = BUILDING_TYPES[int(building, "type", 0) as usize];
        let (mut structure, structure_hot) = GameEntity::new_at_frame_zero_for_test(
            id,
            bx as u16,
            by as u16,
            0,
            0,
            if flag(building, "enemy", false) {
                enemy
            } else {
                owner
            },
            Health::new(1000),
            sim.interner.intern(kind),
            EntityCategory::Structure,
            0,
            5,
            true,
        );
        structure
            .seldom
            .type_facts
            .set_foundation_for_test(format!("{width}x{height}").into());
        structure.position.set_exact_z_leptons_for_test(Some(0));
        sim.substrate
            .entities
            .insert_with_hot_for_test(structure, structure_hot);
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(true);
        if flag(building, "limbo", false) {
            sim.substrate
                .entities
                .status_mut_for_test(id)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(true);
        } else {
            sim.add_entity_occupancy(id);
        }
        list.push(id);
    }
    sim.houses
        .get_or_register_for_test(owner, || {
            crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 1)
        })
        .base_projection_mut()
        .replace_buildings_for_test(list);
    (sim, rules)
}

/// Where a frame differs from native, for the failure message. `idle_calls`
/// counts the frame's Enter_Idle_Mode calls, which both sides record.
fn frame_mismatch(
    sim: &Simulation,
    frame: u32,
    expected: &serde_json::Value,
    idle_calls: u32,
) -> Option<String> {
    let (entity, hot) = sim.substrate.entities.get_with_hot(AIRCRAFT)?;
    let status = hot.status();
    let body_facing = hot.body_facing();
    let fly = entity.locomotor.as_ref()?.fly_runtime()?;
    let xyz = ground_pose::object_location(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let secondary = entity.barrel_facing.as_ref()?;
    let destination = fly.destination();
    let actual = serde_json::json!({
        "xyz": [xyz.x, xyz.y, xyz.z],
        "primary": [body_facing.current(frame), body_facing.destination()],
        "secondary": [secondary.current(frame), secondary.destination()],
        "flight_level": fly.target_height(),
        "destination": [destination.x, destination.y, destination.z],
        "moving": u8::from(fly.moving()),
        "phase": [
            u8::from(fly.taking_off()),
            u8::from(fly.landing()),
            u8::from(fly.landing_effect_latched()),
        ],
        "cruise": u8::from(fly.cruise_mode()),
        "mission": [hot.mission().current().raw(), hot.mission().queued().raw()],
        "locked": entity.mission_leaf.as_aircraft()?.action_latch(),
        "in_playfield": u8::from(status.in_playfield()),
    });
    for (key, value) in actual.as_object()? {
        if &expected[key] != value {
            return Some(format!("{key}: {value} vs native {}", expected[key]));
        }
    }
    // Python's saved decimal values carry the original binary64 stores.
    for (key, value) in [
        ("target_speed", fly.target_speed()),
        ("speed", fly.current_speed()),
    ] {
        let native = expected[key].as_f64()?;
        if value.bits() != native.to_bits() {
            return Some(format!(
                "{key}: {:016x} vs native {:016x} ({native})",
                value.bits(),
                native.to_bits()
            ));
        }
    }
    // Begin_Landing's refusal calls Enter_Idle_Mode(0, 1), which the oracle
    // records.
    let refused = expected["calls"]
        .as_array()?
        .iter()
        .filter(|call| call[0] == "enter_idle_mode")
        .count();
    (refused != idle_calls as usize)
        .then(|| format!("Enter_Idle_Mode calls: {idle_calls} vs native {refused}"))
}

/// Every frame of every row of `fly_process.json` through the production
/// object-turn entry (`tick_air_movement_with_cell_lists_one`): the
/// aircraft's coordinates, both facings, speeds, flight level, destination,
/// moving byte, phase flags, cruise mode, mission, lock, playfield latch and
/// Begin_Landing's refusal, and the Scenario RNG after the last frame.
#[test]
#[ignore = "slow; CI runs it"]
fn fly_process_matches_native_frames() {
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_process.json",
    ))
    .unwrap();
    let rows = oracle["process"].as_array().unwrap();
    assert_eq!(rows.len(), 25);
    let mut failures = Vec::new();
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        // The oracle is stock gamemd. Under Ares a `HunterSeeker=` Fly takes
        // the Ares flight instead: Process (1004D7A0, hook 0x4CCB84),
        // UpdateTarget (1004DA90, hook 0x4CD9C8), Horizontal_Step (1004DC30,
        // hook 0x4CF3D0) and the climb (1004D930/1004DA20, hooks 0x4CDE64/
        // 0x4CDF54), which `sim::hunter_seeker` and `fly_height` test.
        if crate::rules::ares_switch::ares_way() && flag(input, "hunter_seeker", false) {
            continue;
        }
        let (mut sim, rules) = fixture(input);
        let start = sim.session.binary_frame();
        let frames = row["frames"].as_array().unwrap();
        let mut failed = false;
        for (n, expected) in frames.iter().enumerate() {
            let frame = start + n as u32;
            sim.session.set_binary_frame_for_test(frame);
            let ((), idle_calls) = crate::sim::aircraft::record_idle_calls_for_test(|| {
                sim.tick_air_movement_with_cell_lists_one(
                    AIRCRAFT,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            });
            if let Some(mismatch) = frame_mismatch(&sim, frame, expected, idle_calls) {
                failures.push(format!("{name} frame {n}: {mismatch}"));
                failed = true;
                break;
            }
        }
        if !failed && u64::from(sim.scenario_rng.next_u32()) != row["next_random"].as_u64().unwrap()
        {
            failures.push(format!("{name}: Scenario RNG diverged"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every row of `fly_map_edge.json`: In_Bounds, the push toward the middle
/// column (LocalSize X, `0x00565660`), the scatter's one Scenario draw, the
/// skipped SetLocation, and the stream after it. vt+0x4DC is given native's
/// answer, which the push shows: [`fly_map_edge_gate_matches_native_rows`]
/// compares VERA's.
#[test]
fn fly_map_edge_matches_native_rows() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_map_edge.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 78);
    for row in &rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let [width, height] = ints(&input["size"], [64, 64]);
        let [left, top, local_width, local_height] = ints(&input["local"], [2, 2, 60, 56]);
        let edge = FlyMapEdge {
            width,
            height,
            bounds: PlayfieldBounds::from_normalized_local_size(
                width,
                left,
                top,
                local_width,
                local_height,
            ),
            span: int(input, "span_12c", 127) as i32,
        };
        let calls: Vec<&str> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|call| call.as_str().unwrap())
            .collect();
        let fly_by = flag(input, "fly_by", false);
        let may_leave = calls.contains(&"to_local") || fly_by;
        let candidate = coord(ints(&input["proposed"], [128 * 256, 64 * 256, 1500]));
        let mut rng = SimRng::new(int(input, "seed", 31) as u64);
        let (placed, committed) = fly_map_edge(candidate, &edge, may_leave, fly_by, &mut rng);
        assert_eq!(committed, row["commit"].as_bool().unwrap(), "{name}");
        assert_eq!(
            [placed.x, placed.y, placed.z],
            ints(&row["candidate"], [0; 3]),
            "{name}"
        );
        if let Some(local) = row["local_coords"].as_array().and_then(|l| l.first()) {
            let cell = ((candidate.x / 256) as i16, (candidate.y / 256) as i16);
            let (x, y) = crate::map::playfield::cell_to_local_packed(edge.bounds, cell);
            assert_eq!([i32::from(x), i32::from(y)], ints(local, [0; 2]), "{name}");
        }
        assert_eq!(
            u64::from(rng.next_u32()),
            row["next_random"].as_u64().unwrap(),
            "{name}"
        );
    }
}

/// vt+0x4DC (`AircraftClass @ 0x0041B890`) where `fly_map_edge.json` shows
/// native's answer: the push follows a true one, a placement without it a
/// false one. Team rows ask `0x006EC300`, whose waypoint read VERA does not
/// make (`aircraft_may_leave_map`'s RESIDUAL); they are left out.
#[test]
fn fly_map_edge_gate_matches_native_rows() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_map_edge.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in &rows {
        let input = &row["input"];
        let calls = row["calls"].as_array().unwrap();
        if !calls.iter().any(|call| call == "aircraft_gate")
            || input["team"].is_object()
            || flag(input, "fly_by", false)
        {
            continue;
        }
        let native = calls.iter().any(|call| call == "to_local");
        let mut sim = Simulation::with_seed(0);
        insert_entity(&mut sim, AIRCRAFT, EntityCategory::Aircraft);
        let (entity, mut hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(AIRCRAFT)
            .unwrap();
        hot.mission_mut().apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(int(input, "mission", 5) as i32),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(int(input, "queued_mission", -1) as i32),
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        if flag(input, "mission_only", true) {
            entity.seldom.mission_only.mark();
        }
        hot.status_mut()
            .set_in_playfield_for_test(flag(input, "in_playfield", true));
        if flag(input, "target", false) {
            sim.substrate
                .entities
                .attack_target_mut_for_test(AIRCRAFT)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(TARGET)));
            let target = GameEntity::new_at_frame_zero_for_test(
                TARGET,
                64,
                64,
                0,
                0,
                sim.interner.intern("Russians"),
                Health::new(100),
                sim.interner.intern("VICTIM"),
                EntityCategory::Unit,
                0,
                5,
                true,
            );
            sim.substrate.entities.insert_pair(target);
            sim.substrate
                .entities
                .status_mut_for_test(TARGET)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(true);
        }
        assert_eq!(
            aircraft_may_leave_map(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.terrain_objects,
                &sim.session,
                &*sim.team_script_vm,
                sim.map.resolved_terrain.as_ref(),
                AIRCRAFT
            ),
            native,
            "{}",
            input["name"]
        );
        compared += 1;
    }
    assert_eq!(compared, 46);
}

/// Every row of `fly_stop.json`: what Stop_Moving (`0x004CCFD0`) does
/// ([`Simulation::fly_stop_order`]) against the call native made in place
/// of its stubbed class setter or ReceiveDamage, and the Scenario RNG after
/// it. The airfield search's zone calls all ask MovementZone Normal without
/// bridge resolution, as VERA's does.
#[test]
#[ignore = "slow; CI runs it"]
fn fly_stop_matches_native_rows() {
    use crate::sim::world::fly_orders::FlyStopOrder;
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_stop.json",
    ))
    .unwrap();
    let rows: Vec<_> = oracle["stop"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["stun"].as_bool() != Some(true))
        .collect();
    assert_eq!(rows.len(), 30);
    let mut failures = Vec::new();
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        for zone in row["zones"].as_array().unwrap() {
            assert_eq!(
                (&zone[2], &zone[3]),
                (&serde_json::json!(0), &serde_json::json!(0))
            );
        }
        let (mut sim, rules) = stop_fixture(input);
        let order = fly_stop_order(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            AIRCRAFT,
            &rules,
        );
        let native = row["calls"].as_array().unwrap();
        let expected = match native.first() {
            None => None,
            Some(call) if call[0] == "receive_damage" => Some(FlyStopOrder::SelfDestruct),
            Some(call) => {
                let [x, y] = [call[1][1].as_i64().unwrap(), call[1][2].as_i64().unwrap()];
                Some(FlyStopOrder::Destination(Some(NavTargetRef::cell(
                    x as u16, y as u16,
                ))))
            }
        };
        if order != expected {
            failures.push(format!("{name}: {order:?} vs native {expected:?}"));
        }
        if u64::from(sim.scenario_rng.next_u32()) != row["next_random"].as_u64().unwrap() {
            failures.push(format!("{name}: Scenario RNG diverged"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The death arm's Stun (`FootClass::Stun @ 0x004D5660`, then
/// `TechnoClass::Stun @ 0x006FCD40`) on the Stop rows' aircraft at Health 0:
/// the re-targets Fly's Stop_Moving makes through both NULL destinations and
/// Stop_Driver, in order (none for an Attack aircraft's first NULL while it
/// holds its TarCom), and the Scenario draws Find_Attack_Cell takes around
/// an occupied cell each time.
#[test]
fn fly_death_stun_matches_native_rows() {
    use crate::sim::world::LifecycleTestEvent;
    use crate::sim::world::fly_orders::FlyStopOrder;
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_stop.json",
    ))
    .unwrap();
    let rows: Vec<_> = oracle["stop"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["input"]["stun"].as_bool() == Some(true))
        .collect();
    assert_eq!(rows.len(), 6);
    let cell = |at: &serde_json::Value| {
        FlyStopOrder::Destination(Some(NavTargetRef::cell(
            at[1].as_u64().unwrap() as u16,
            at[2].as_u64().unwrap() as u16,
        )))
    };
    let mut failures = Vec::new();
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let (mut sim, rules) = stop_fixture(input);
        sim.substrate
            .entities
            .health_mut_for_test(AIRCRAFT)
            .unwrap()
            .set_for_test(0);
        if let Some(n) = input["target"].as_u64() {
            sim.substrate
                .entities
                .attack_target_mut_for_test(AIRCRAFT)
                .unwrap()
                .set_for_test(Some(TargetKind::Entity(10 + n)));
        }
        clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);
        sim.stun(AIRCRAFT, crate::sim::world::UninitContext::new(&rules));
        let orders: Vec<_> = sim
            .lifecycle_test_events_for_test()
            .iter()
            .filter_map(|event| match event {
                LifecycleTestEvent::FlyStopOrdered {
                    id: AIRCRAFT,
                    order,
                } => Some(*order),
                _ => None,
            })
            .collect();
        let native: Vec<_> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call[0] == "assign_destination" && !call[1].is_null())
            .map(|call| cell(&call[1]))
            .collect();
        if orders != native {
            failures.push(format!("{name}: {orders:?} vs native {native:?}"));
        }
        if u64::from(sim.scenario_rng.next_u32()) != row["next_random"].as_u64().unwrap() {
            failures.push(format!("{name}: Scenario RNG diverged"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `0x004CD571..0x004CD5BC` deletes the passengers of an aircraft that
/// retreats off the map one by one; the aircraft itself is only UnInit. In an
/// ordinary match its passengers wait for the end of the frame as well.
#[test]
fn a_recorded_aircraft_that_retreats_takes_its_passengers_out_at_once() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::passenger::{PassengerCargo, PassengerRole};
    use crate::sim::world::FrameEffects;
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[AircraftTypes]\n0=PLANE\n\
             [E1]\nStrength=100\nSpeed=4\n\
             [PLANE]\nStrength=100\nSpeed=10\nPassengers=2\n\
             Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        let plane = sim
            .spawn_object("PLANE", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let mut hold = PassengerCargo::new(2, 0.0);
        let cargo = [11, 12].map(|x| {
            let soldier = sim
                .spawn_object_limbo_at_height("E1", "Americans", x, 10, 0, 0, &rules)
                .unwrap();
            hold.board_forced_chain(&[(soldier, 1.0)]);
            let entity = sim.substrate.entities.get_mut(soldier).unwrap();
            entity.set_passenger_role_for_test(PassengerRole::boarded_for_test(plane, false));
            soldier
        });
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.set_passenger_role_for_test(PassengerRole::transport(hold));

        sim.fly_retreat_teardown(plane, &rules, &mut FrameEffects::default());

        for id in cargo {
            assert_eq!(sim.entities().contains(id), client.is_none(), "{client:?}");
            assert!(!sim.entities().is_object_alive(id), "{client:?}");
        }
        assert!(sim.entities().contains(plane), "{client:?}");
        sim.process_pending_delete();
        assert!(!sim.entities().contains(plane), "{client:?}");
        assert!(cargo.iter().all(|&id| !sim.entities().contains(id)));
    }
}

/// Fly's Power_Off (`0x004CFD20`) through Deactivate, as Ares EMP reaches
/// it on an aircraft at height 0: a Harrier given a destination spins at a
/// SpinRate of 20 to 30 either way. Unpowered, each Process's spin step
/// (`0x004CE5A0`) turns its PrimaryFacing by `SpinRate << 8` and steps
/// SpinRate one toward 0; once Reactivate powers it on, the next Process
/// ends the spin.
#[test]
fn a_harrier_powered_off_while_moving_spins_until_power_returns() {
    use crate::sim::world::FrameEffects;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
    let plane = sim
        .spawn_object("ORCA", "Americans", 50, 64, 0, &rules)
        .unwrap();
    sim.assign_aircraft_destination(
        plane,
        Some(NavTargetRef::Cell { rx: 100, ry: 64 }),
        &rules,
        &mut FrameEffects::default(),
    );
    sim.techno_deactivate(plane, &rules, &mut FrameEffects::default());
    let spin = |sim: &Simulation| {
        let entity = sim.entities().get(plane).unwrap();
        entity
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .spin()
    };
    let facing = |sim: &Simulation| {
        let frame = sim.session.binary_frame();
        sim.entities().body_facing_current(plane, frame).unwrap()
    };
    let step = |sim: &mut Simulation| {
        let grid = path_grid_snapshot(&sim.map.path_grid);
        sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 33);
    };
    let rate = spin(&sim).expect("a moving Fly spins");
    assert!((20..=30).contains(&rate.abs()), "{rate}");
    for turned in [rate, rate - rate.signum()] {
        let before = facing(&sim);
        step(&mut sim);
        assert_eq!(facing(&sim), before.wrapping_add((turned << 8) as u16));
        assert_eq!(spin(&sim), Some(turned - turned.signum()));
    }
    sim.techno_reactivate(plane, &rules);
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    step(&mut sim);
    assert_eq!(spin(&sim), None);
}

/// Reactivate (`0x0070FBE0`) resets orders to Guard before Power_On, so the
/// re-target its null destination makes through Fly's Stop_Moving
/// (`0x004CCFD0`) reaches Move_To while the Fly is still unpowered, and
/// Move_To refuses it (`0x004CCD35`): a Fly heading elsewhere keeps its
/// destination.
#[test]
fn a_fly_reactivated_while_heading_elsewhere_keeps_its_destination() {
    use crate::sim::world::FrameEffects;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
    let plane = sim
        .spawn_object("ORCA", "Americans", 50, 64, 0, &rules)
        .unwrap();
    sim.assign_aircraft_destination(
        plane,
        Some(NavTargetRef::Cell { rx: 100, ry: 64 }),
        &rules,
        &mut FrameEffects::default(),
    );
    let destination = |sim: &Simulation| {
        sim.entities()
            .get(plane)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .destination()
    };
    let heading_for = destination(&sim);
    // Unpowered while it heads there: the base's flag (`0x0055A910`).
    sim.substrate
        .entities
        .get_mut(plane)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .power_off();
    sim.techno_reactivate(plane, &rules);
    sim.apply_call_follow_ups(&rules, &mut FrameEffects::default());
    assert_eq!(destination(&sim), heading_for);
    assert!(
        sim.entities()
            .get(plane)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .is_powered()
    );
}

#[test]
fn rear_approach_offsets_the_last_arc_along_the_pad_side() {
    let destination = DriveCoord { x: 0, y: 0, z: 100 };
    let owner = DriveCoord {
        x: 0,
        y: 1000,
        z: 0,
    };
    // North landing direction, aircraft due south: the face turns to the
    // far (south) side of the pad and the destination moves one cell south.
    let rear = rear_approach_destination(destination, owner, 0, 256, 100, 0);
    assert_eq!(
        rear,
        DriveCoord {
            x: 0,
            y: 256,
            z: 100
        }
    );
}

#[test]
fn rear_approach_offsets_the_opposite_approach_toward_the_side() {
    let destination = DriveCoord { x: 0, y: 0, z: 100 };
    let owner = DriveCoord {
        x: 0,
        y: -1000,
        z: 0,
    };
    // South approach against a north landing direction: the extra side
    // offset carries both the pad face and the side face.
    let rear = rear_approach_destination(destination, owner, 0, 256, 100, 0);
    assert_eq!(
        rear,
        DriveCoord {
            x: -256,
            y: 256,
            z: 100
        }
    );
}

/// Phobos `PoseDir.Field` is a 256ths-of-a-circle `DirType`: its byte becomes
/// the high byte of the 16-bit facing, without the eight-way `<<13` rounding.
/// A stock fallback (`PoseDir * 32`) reaches the same facing as the old
/// `Landing_Direction() << 13`.
#[test]
fn field_pose_dir_uses_the_256ths_of_a_circle_facing() {
    for (field, expected) in [(0u8, 0x0000u16), (2, 0x0200), (64, 0x4000), (255, 0xFF00)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AudioVisual]\nPoseDir=2\nPoseDir.Field={field}\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=100\n"
        )))
        .expect("field pose rules");
        let mut sim = Simulation::new();
        let plane_ref = sim.interner.intern("ORCA");
        let mut entity = GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            1,
            1,
            EntityCategory::Aircraft,
        );
        entity.set_type_ref_for_test(plane_ref);
        let entities = crate::sim::entity_store::EntityStore::default();
        assert_eq!(
            crate::sim::aircraft::landing_base::landing_direction(
                &entity,
                &entities,
                0,
                rules.general.pose_dir,
                &rules,
                &sim.interner,
            ),
            expected,
            "PoseDir.Field={field}"
        );
    }
}

/// The clients' Phobos (hook at `0x4CF31C`) turns an arriving aircraft north
/// until it is over its destination, then to `PoseDir=`, and does not ask
/// whether it holds its facing.
#[test]
fn a_recorded_aircraft_turns_to_land_over_its_destination() {
    use crate::rules::{cncnet_client::CncnetClient, recording_rules::RecordingRules};
    // The barrel's destination after one step, from a facing of 0x4000.
    let turned = |client: Option<CncnetClient>, x: i32, mission: MissionType, locked: bool| {
        let (mut sim, mut rules) = fixture(&serde_json::json!({
            "pose_dir": 5, "mission": MissionId::from_known(mission).raw(),
            "destination": [x, 64 * 256 + 128, 0], "locked": locked,
        }));
        rules.set_phobos_for_test(true);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let effects = &mut crate::sim::world::FrameEffects::default();
        sim.tick_air_movement_with_cell_lists_one(AIRCRAFT, &rules, None, effects)
            .unwrap();
        let entity = sim.substrate.entities.get(AIRCRAFT).unwrap();
        entity.barrel_facing.as_ref().unwrap().destination()
    };
    let (near, over) = (61 * 256 + 10, 60 * 256 + 240);
    assert_eq!(turned(None, near, MissionType::Move, false), 0xA000);
    assert_eq!(turned(None, over, MissionType::Move, true), 0x4000);
    for client in CncnetClient::ALL.map(Some) {
        assert_eq!(turned(client, near, MissionType::Move, false), 0);
        assert_eq!(turned(client, near, MissionType::Move, true), 0);
        assert_eq!(turned(client, near, MissionType::Enter, false), 0x0500);
        assert_eq!(turned(client, over, MissionType::Move, false), 0x0500);
        assert_eq!(turned(client, over, MissionType::Move, true), 0x0500);
    }
}

/// Phobos `0x4CE42A`: an extended mission aircraft suppresses the stock
/// Begin_Landing trigger except during Mission_Enter.
#[test]
fn no_landing_suppresses_the_landing_trigger_for_extended_aircraft() {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nExtendedAircraftMissions=yes\n\
             [AircraftTypes]\n0=ORCA\n1=PLAIN\n\
             [ORCA]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\n\
             ExtendedAircraftMissions=yes\n\
             [PLAIN]\nStrength=150\nSpeed=8\nAmmo=1\nAirportBound=yes\n\
             ExtendedAircraftMissions=no\n",
        ),
        &IniFile::from_str(""),
    )
    .expect("aircraft rules");
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str("")));
    let mut sim = Simulation::new();
    for (id, type_name, mission) in [
        (1, "ORCA", MissionType::Guard),
        (2, "ORCA", MissionType::Enter),
        (3, "PLAIN", MissionType::Guard),
    ] {
        let type_ref = sim.interner.intern(type_name);
        let mut entity = GameEntity::test_default_of_category(
            id,
            type_name,
            "Americans",
            1,
            1,
            EntityCategory::Aircraft,
        );
        entity.set_type_ref_for_test(type_ref);
        entity.locomotor = Some(LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Fly,
        ));
        entity
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 1, ry: 1 }));
        let location = ground_pose::object_location(&entity, false, None);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut_for_test()
            .unwrap()
            .set_destination_for_test(location, false);
        assert!(entity.locomotor.as_ref().unwrap().fly_runtime().is_some());
        sim.substrate.entities.insert(entity);
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(mission), 1);
        let trigger = fly_landing_trigger(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            id,
            &rules,
        );
        assert_eq!(
            trigger,
            !(type_name == "ORCA" && mission == MissionType::Guard),
            "{type_name} {mission:?}"
        );
    }
}

/// Phobos `0x4CF3F9`: in the last 768 leptons of a cruise the level is the
/// destination's height over the ground, less the deck when the aircraft is
/// in the destination's cell and that cell has a bridge.
#[test]
fn a_cruise_onto_a_bridge_cell_drops_the_deck_height_with_phobos() {
    for (dx, dy, height, bridge, cruise, phobos, expected) in [
        (0, 0, 900, true, true, false, 900),
        (0, 0, 900, true, true, true, 484),
        (0, 0, 416, true, true, true, 0),
        (0, 0, 415, true, true, true, 415),
        (0, 0, 900, false, true, true, 900),
        (128, 0, 900, true, true, true, 900),
        (0, 128, 900, true, true, true, 900),
        (768, 0, 900, true, true, true, 1500),
        (0, 0, 900, true, false, true, 1500),
    ] {
        // Speed 0 keeps the aircraft at the middle of (60, 64).
        let (mut sim, mut rules) = fixture(&serde_json::json!({
            "destination": [15488 + dx, 16512 + dy, height],
            "cruise": cruise, "locked": true, "ini_speed": 0,
        }));
        rules.set_phobos_for_test(phobos);
        install_common_raw_terrain(&mut sim, 128, 128, 0, bridge.then_some((60, 64)));
        sim.tick_air_movement_with_cell_lists_one(
            AIRCRAFT,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let aircraft = sim.substrate.entities.get(AIRCRAFT).unwrap();
        let fly = aircraft.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        assert_eq!(
            fly.target_height(),
            expected,
            "({dx}, {dy}) height {height} bridge {bridge} cruise {cruise} Phobos {phobos}"
        );
    }
}

#[test]
fn landing_coordinate_uses_ninth_contact() {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[BuildingTypes]\n0=PAD\n[PAD]\nStrength=1000\nNumberOfDocks=9\nHelipad=yes\n[AircraftTypes]\n0=JET\n[JET]\nStrength=100\nDock=PAD\n",
    );
    let art = IniFile::from_str(
        "[PAD]\nFoundation=3x3\nDockingOffset0=-256,-256,0\nDockingOffset8=256,256,64\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 691);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let pad = sim
        .spawn_object("PAD", "Americans", 14, 14, 0, &rules)
        .unwrap();
    let jet = sim
        .spawn_object("JET", "Americans", 10, 8, 0, &rules)
        .unwrap();
    let contacts = &mut sim
        .substrate
        .entities
        .get_mut(pad)
        .unwrap()
        .seldom
        .radio_contacts;
    assert_eq!(contacts.capacity(), 9);
    contacts.set_slot(8, jet);
    let dock = |who| {
        crate::sim::movement::building_dock_coordinate(
            sim.entities(),
            pad,
            who,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            &sim.interner,
        )
        .unwrap()
    };
    let center = dock(None);
    let land = dock(Some(jet));
    assert_eq!(
        (land.x - center.x, land.y - center.y, land.z - center.z),
        (256, 256, 64)
    );
}

#[test]
#[ignore = "requires retail rules and art"]
fn retail_airfield_keeps_all_four_pad_positions() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let airfield = rules.object("GAAIRC").unwrap();
    let offsets: Vec<_> = airfield.pads.iter().map(|pad| pad.lepton_offset).collect();
    assert_eq!(
        offsets,
        [(0, -128, 0), (0, 128, 0), (256, -128, 0), (256, 128, 0)]
    );
}

/// Phobos `0x4CDA78`: a Fly's paid speed takes the house, crate and `FASTER`
/// factors, truncated once at the end; the stock one takes none.
#[test]
fn paid_fly_speed_takes_the_ground_speed_factors_with_phobos() {
    for (phobos, faster, rank, crate_factor, fraction, expected) in [
        // Speed=12 is 30 leptons a frame.
        (false, true, 100, 1.2, 1.0, 30),
        (true, true, 0, 1.0, 1.0, 30),
        (true, true, 100, 1.0, 1.0, 36),
        (true, false, 100, 1.0, 1.0, 30),
        (true, false, 0, 1.2, 1.0, 36),
        // 30 * 0.75 * 1.44 = 32.4; truncating 22.5 first would give 31.
        (true, true, 100, 1.2, 0.75, 32),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos={phobos}\nVeteranSpeed=1.2\n[AircraftTypes]\n0=ORCA\n\
             [ORCA]\nStrength=150\nSpeed=12\n{}",
            if faster {
                "VeteranAbilities=FASTER\n"
            } else {
                ""
            }
        )))
        .unwrap();
        assert_eq!(rules.phobos(), phobos);
        let sim = Simulation::new();
        let mut plane = GameEntity::test_default_of_category(
            1,
            "ORCA",
            "Americans",
            1,
            1,
            EntityCategory::Aircraft,
        );
        let mut locomotor =
            LocomotorState::for_test_kind(crate::rules::locomotor_type::LocomotorKind::Fly);
        locomotor.set_current_fly_speed_for_test(SimFixed::from_num(fraction));
        plane.locomotor = Some(locomotor);
        plane.veterancy.set_rank_for_test(rank);
        assert!(
            plane
                .foot_speed
                .accept_speed_crate(NativeF64Bits::from_bits(f64::to_bits(crate_factor)))
        );
        assert_eq!(
            paid_fly_speed(&sim.houses, &plane, rules.object("ORCA"), &rules),
            expected,
            "Phobos={phobos} FASTER={faster} rank {rank} crate {crate_factor} at {fraction}"
        );
    }
}

/// A veteran whose type has `VeteranAbilities=FASTER` cruises at
/// `VeteranSpeed=` times its speed with Phobos on, and as a rookie without.
#[cfg(tests_sim_world_a_b)]
#[test]
fn a_faster_veteran_aircraft_cruises_faster_with_phobos() {
    for (phobos, rank, cruise) in [(false, 100, 30), (true, 0, 30), (true, 100, 36)] {
        let (mut sim, rules, registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(&format!(
                "[General]\nPhobos={phobos}\nVeteranSpeed=1.2\n\
                 [HORNET]\nVeteranAbilities=FASTER\n"
            ));
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().short_game = false;
        let plane = sim
            .spawn_object_with_overlay_registry("HORNET", "Americans", 8, 15, 0, &rules, &registry)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.veterancy.set_rank_for_test(rank);
        let order = crate::sim::command::Command::Move {
            entity_id: plane,
            target_rx: 22,
            target_ry: 15,
        };
        assert!(sim.apply_command("Americans", &order, Some(&rules)));
        let grid = path_grid_snapshot(&sim.map.path_grid);
        let place = |sim: &Simulation| {
            ground_pose::position_world_coord(&sim.entities().get(plane).unwrap().position)
        };
        let mut fastest = 0;
        for _ in 0..120 {
            let before = place(&sim);
            let due = take_due_commands(&sim.session, &mut sim.pending_commands);
            sim.advance_tick(&due, Some(&rules), grid.as_deref(), Some(&registry), 67);
            let after = place(&sim);
            fastest = fastest.max(crate::sim::cell_kernel::native_xy_distance(
                after.x - before.x,
                after.y - before.y,
            ));
        }
        // The step's trigonometry may lose a lepton.
        assert!(
            (cruise - 1..=cruise).contains(&fastest),
            "Phobos={phobos} rank {rank}: {fastest} of {cruise}"
        );
    }
}
