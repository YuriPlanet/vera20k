//! Tests for the building-entry seeks. The picks replay native
//! EnterBioReactor's, EnterBattleBunker's and EnterTankBunker's rows
//! (`tools/team_recruit_oracle.py`'s `bio_reactor`, `battle_bunker` and
//! `tank_bunker`, under Unicorn); the production callers below are Rust
//! regression tests.

use serde_json::{Value, json};

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::house_occupiables;

const RULES: &str = "\
[InfantryTypes]
0=INIT
1=OVERSIZE
2=E1
[VehicleTypes]
0=LTNK
1=TRNS
2=YTNK
3=CAOS
[BuildingTypes]
0=YAPOWR
1=GAPOWR
2=UABSORB
3=NABNKR
4=CAGAS01
5=NATBNK
[Guard]
Rate=.030
[Capture]
Rate=.016
[E1]
Strength=125
Speed=4
Occupier=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[NABNKR]
Strength=500
TechLevel=1
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=5
[CAGAS01]
Strength=400
TechLevel=-1
CanBeOccupied=yes
MaxNumberOccupants=5
[INIT]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[OVERSIZE]
Strength=100
Speed=4
Size=16
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[LTNK]
Strength=300
Speed=6
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[TRNS]
Strength=300
Speed=6
Passengers=2
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[YTNK]
Strength=375
Speed=6
Turret=yes
Primary=AGGattling
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[CAOS]
Strength=200
Speed=6
; Turret= unlike retail's, so that only Bunkerable= refuses it.
Turret=yes
Primary=ChaosAttack
Bunkerable=no
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[NATBNK]
Strength=1000
Bunker=yes
NumberImpassableRows=0
[YAPOWR]
Strength=700
InfantryAbsorb=yes
Passengers=5
SizeLimit=15
Power=50
ExtraPower=100
[GAPOWR]
Strength=750
[UABSORB]
Strength=700
UnitAbsorb=yes
Passengers=5
SizeLimit=15
";

const ART: &str = "[YAPOWR]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n[UABSORB]\nFoundation=2x2\n\
                   [NABNKR]\nFoundation=2x2\n[CAGAS01]\nFoundation=2x2\n[NATBNK]\nFoundation=2x2\n";

fn rules() -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(RULES),
        &IniFile::from_str(ART),
    )
    .expect("building entry rules")
}

/// The flat arena with the computer YuriCountry and the human Americans.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = Simulation::with_seed(0x4DFB70);
    for (name, side, human) in [("YuriCountry", 2, false), ("Americans", 0, true)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

/// Fills `count` of `building`'s passenger slots.
fn absorb(sim: &mut Simulation, rules: &RuleSet, building: u64, count: usize) {
    for _ in 0..count {
        let id = sim
            .construct_object_limbo_at_height(
                "INIT",
                "YuriCountry",
                1,
                1,
                0,
                0,
                rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("absorbed infantry");
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(building, false));
        let building = sim.substrate.entities.get_mut(building).unwrap();
        building
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .board_forced_chain(&[(id, 1.0)]);
    }
}

fn seek(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    let found = foot_enter_bio_reactor(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_tunnels,
        id,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    found
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.substrate.entities.get(id).unwrap()
}

/// Runs the production frame until `done` holds, for at most `frames`
/// frames; answers whether it held.
fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    frames: usize,
    done: impl Fn(&Simulation) -> bool,
) -> bool {
    for _ in 0..frames {
        if done(sim) {
            return true;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
    }
    done(sim)
}

fn garrison_seek(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    let found = foot_enter_battle_bunker(
        sim.playfield_bounds(),
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        id,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    found
}

fn whole_map_garrison_seek(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    let found = foot_enter_nearest_occupiable(
        sim.playfield_bounds(),
        &mut sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        id,
        rules,
    );
    sim.apply_call_follow_ups_for_test(rules);
    found
}

fn xyz(value: &Value) -> [i32; 3] {
    let axes: Vec<i32> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|axis| i32::try_from(axis.as_i64().unwrap()).unwrap())
        .collect();
    axes.try_into().unwrap()
}

/// Native EnterBioReactor (`0x004DFB70`), its CAN_LOAD answers supplied:
/// each absorber is asked from the list's last, and the pick, its reissue
/// (Queue_Mission(Enter, 0) and Assign_Destination(pick, 1)), the answer
/// and the latch are [`pick_bio_reactor`]'s over [`object_distance`]:
/// strictly nearer wins, ties to the later absorber, distances that differ
/// below a lepton tie, and a pick already the first radio contact or the
/// pending entry is not reissued.
#[test]
fn the_bio_reactor_pick_matches_native() {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/team_recruit_oracle.json")).unwrap();
    let rows = oracle["bio_reactor"].as_array().unwrap();
    assert_eq!(rows.len(), 129);
    let enter = MissionId::from_known(MissionType::Enter).raw();
    let mut picked_rows = 0;
    for (number, row) in rows.iter().enumerate() {
        let events = row["events"].as_array().unwrap();
        let of = |kinds: &[&str]| -> Vec<Value> {
            events
                .iter()
                .filter(|event| kinds.iter().any(|kind| event[0] == *kind))
                .cloned()
                .collect()
        };
        let absorbers = row["absorbers"].as_array().unwrap();
        let walk: Vec<u64> = (0..absorbers.len() as u64).rev().collect();
        let asked: Vec<Value> = walk
            .iter()
            .map(|&index| json!(["transmit", RadioMessage::CanEnter as u8, index]))
            .collect();
        assert_eq!(of(&["transmit"]), asked, "row {number}: the walk");

        let foot = xyz(&row["foot"]);
        let (best, reissue) = pick_bio_reactor(
            walk.iter().map(|&index| {
                let absorber = &absorbers[index as usize];
                let roger = absorber["answer"] == RadioResponse::Roger.code();
                let distance = if roger {
                    object_distance(foot, xyz(&absorber["xyz"]), None)
                } else {
                    i32::MAX
                };
                (index, roger, distance)
            }),
            row["contact"].as_u64(),
            row["pending"].as_u64(),
        );
        let native_pick = of(&["picked"]).first().and_then(|event| event[1].as_u64());
        assert_eq!(best, native_pick, "row {number}: the pick");
        let reissued: Vec<Value> = best
            .filter(|_| reissue)
            .map(|best| {
                vec![
                    json!(["queue_mission", enter, 0]),
                    json!(["assign_destination", best, 1]),
                ]
            })
            .unwrap_or_default();
        assert_eq!(
            of(&["queue_mission", "assign_destination"]),
            reissued,
            "row {number}: the reissue"
        );
        assert_eq!(
            row["result"] == 1,
            best.is_some(),
            "row {number}: the answer"
        );
        assert_eq!(
            row["latch_after"] == 1,
            best.is_some(),
            "row {number}: the latch"
        );
        picked_rows += usize::from(best.is_some());
    }
    assert_eq!(picked_rows, 89);
}

/// Native EnterBattleBunker (`0x004DFCB0`), its CanBeOccupiedBy answers
/// supplied: the walk runs from the list's last, only a strictly nearer
/// building is asked (with the Foot, or NULL for a vehicle, which refuses),
/// ties keep the later building, and the pick, its reissue
/// (Assign_Destination(pick, 1), then Queue_Mission(Capture, 1)), the answer
/// and the latch are [`pick_nearest_admitted`]'s and
/// [`garrison_seek_reissues`]' over [`object_distance`].
#[test]
fn the_battle_bunker_pick_matches_native() {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/team_recruit_oracle.json")).unwrap();
    let rows = oracle["battle_bunker"].as_array().unwrap();
    assert_eq!(rows.len(), 128);
    let capture = MissionId::from_known(MissionType::Capture).raw();
    let mut picked_rows = 0;
    for (number, row) in rows.iter().enumerate() {
        let events = row["events"].as_array().unwrap();
        let bunkers = row["bunkers"].as_array().unwrap();
        let foot = xyz(&row["foot"]);
        let infantry = row["infantry"] == true;
        let mut seen = Vec::new();
        let best = pick_nearest_admitted(
            (0..bunkers.len() as u64).rev().map(|index| {
                let to = xyz(&bunkers[index as usize]["xyz"]);
                (index, object_distance(foot, to, None))
            }),
            |index| {
                let occupant = if infantry { json!("foot") } else { Value::Null };
                seen.push(json!(["can_be_occupied_by", index, occupant]));
                infantry && bunkers[index as usize]["answer"] == true
            },
        );
        let nav_com = row["nav"].as_u64().map(NavTargetRef::object);
        let mission = MissionId::from_raw(i32::try_from(row["mission"].as_i64().unwrap()).unwrap());
        if let Some(best) = best
            && garrison_seek_reissues(best, nav_com, mission)
        {
            seen.push(json!(["assign_destination", best, 1]));
            seen.push(json!(["queue_mission", capture, 1]));
        }
        assert_eq!(&seen, events, "row {number}: the calls");
        assert_eq!(
            row["result"] == 1,
            best.is_some(),
            "row {number}: the answer"
        );
        assert_eq!(
            row["latch_after"] == 1,
            best.is_some(),
            "row {number}: the latch"
        );
        picked_rows += usize::from(best.is_some());
    }
    assert_eq!(picked_rows, 86);
}

/// Native EnterTankBunker (`0x004DFF40`): an admitted Foot walks from the
/// list's last bunker, only a strictly nearer one has its first radio
/// contact (`0x0065AD30`) and occupant read, and ties keep the later bunker,
/// as [`pick_nearest_admitted`] over [`object_distance`] picks; the pick
/// gets Assign_Destination(pick, 1), HELLO and Queue_Mission(Enter, 1). A
/// refused Foot walks nothing.
#[test]
fn the_tank_bunker_pick_matches_native() {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/team_recruit_oracle.json")).unwrap();
    let rows = oracle["tank_bunker"].as_array().unwrap();
    assert_eq!(rows.len(), 130);
    let enter = MissionId::from_known(MissionType::Enter).raw();
    let mut picked_rows = 0;
    for (number, row) in rows.iter().enumerate() {
        let events = row["events"].as_array().unwrap();
        if row["admitted"] == 0 {
            assert!(events.is_empty(), "row {number}: a refused walk");
            assert_eq!(row["result"], 0, "row {number}: a refused answer");
            continue;
        }
        let bunkers = row["bunkers"].as_array().unwrap();
        let foot = xyz(&row["foot"]);
        let seen = std::cell::RefCell::new(Vec::new());
        let best = pick_nearest_admitted(
            (0..bunkers.len() as u64).rev().map(|index| {
                seen.borrow_mut().push(json!(["coords", index]));
                let to = xyz(&bunkers[index as usize]["xyz"]);
                (index, object_distance(foot, to, None))
            }),
            |index| {
                seen.borrow_mut().push(json!(["contact", index, 0]));
                let bunker = &bunkers[index as usize];
                bunker["contact"] == false && bunker["occupied"] == false
            },
        );
        let mut seen = seen.into_inner();
        if let Some(best) = best {
            seen.push(json!(["assign_destination", best, 1]));
            seen.push(json!(["transmit", RadioMessage::Hello.code(), best]));
            seen.push(json!(["queue_mission", enter, 1]));
        }
        assert_eq!(&seen, events, "row {number}: the calls");
        assert_eq!(
            row["result"] == 1,
            best.is_some(),
            "row {number}: the answer"
        );
        picked_rows += usize::from(best.is_some());
    }
    assert_eq!(picked_rows, 85);
}

/// All three latches are saved and, while set, hashed.
#[test]
fn the_latches_are_saved_and_hashed() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let _reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 16, 10);
    let _bunker = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 16, 14);
    let foot = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    let occupier = spawn(&mut sim, &rules, "E1", "YuriCountry", 10, 14);
    assert!(seek(&mut sim, &rules, foot));
    assert!(garrison_seek(&mut sim, &rules, occupier));
    set_should_enter_nearest_occupiable_for_test(
        sim.substrate.entities.get_mut(occupier).unwrap(),
        true,
    );

    let bytes = crate::sim::snapshot::GameSnapshot::save_validated(&sim, 0, 0, "Seek", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    restored.restore_after_snapshot_load().unwrap();

    assert!(
        entity(&restored, foot)
            .seldom
            .building_entry
            .should_enter_absorber()
    );
    assert!(
        entity(&restored, occupier)
            .seldom
            .building_entry
            .should_enter_occupiable()
    );
    assert!(
        entity(&restored, occupier)
            .seldom
            .building_entry
            .should_enter_nearest_occupiable()
    );
    let latched = restored.state_hash();
    set_should_enter_absorber_for_test(restored.substrate.entities.get_mut(foot).unwrap(), false);
    let absorber_cleared = restored.state_hash();
    assert_ne!(absorber_cleared, latched);
    set_should_enter_occupiable_for_test(
        restored.substrate.entities.get_mut(occupier).unwrap(),
        false,
    );
    let house_garrison_cleared = restored.state_hash();
    assert_ne!(house_garrison_cleared, absorber_cleared);
    set_should_enter_nearest_occupiable_for_test(
        restored.substrate.entities.get_mut(occupier).unwrap(),
        false,
    );
    assert_ne!(restored.state_hash(), house_garrison_cleared);
}

/// Mission_Unload pops the cargo head before scanning; when all eight
/// adjacent cells fail it restores that same head, spends only the shared
/// Unload cadence draw, and retries successfully after a legal exit opens.
#[test]
fn a_blocked_bio_reactor_restores_and_retries_its_cargo_head() {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(
        "[AudioVisual]\nEnterBioReactorSound=BioReactorEnter\nLeaveBioReactorSound=BioReactorExit\n",
    ));
    assert_eq!(
        ini.section("AudioVisual")
            .unwrap()
            .read_name("EnterBioReactorSound", 0x80),
        Some("BioReactorEnter")
    );
    assert_eq!(
        ini.section("AudioVisual")
            .unwrap()
            .read_name("LeaveBioReactorSound", 0x80),
        Some("BioReactorExit")
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini.clone())
        .process_with_fixed_art(&IniFile::from_str(ART))
        .unwrap();
    assert_eq!(
        processed
            .ini()
            .section("AudioVisual")
            .unwrap()
            .read_name("LeaveBioReactorSound", 0x80),
        Some("BioReactorExit")
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART))
        .expect("Bio Reactor sound rules parse");
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=BioReactorEnter\n1=BioReactorExit\n\
         [BioReactorEnter]\nSounds=fixture.wav\n\
         [BioReactorExit]\nSounds=fixture.wav\n",
    ));
    rules.bind_type_sound_references(&ini, &sounds);
    assert_eq!(
        rules.general.leave_bio_reactor_sound.as_deref(),
        Some("BioReactorExit")
    );
    let (mut sim, grid) = arena(&rules);
    let owner = sim.interner.get("YuriCountry").unwrap();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_is_human_for_test(true);
    let reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 16, 10);
    let passenger = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
    assert!(seek(&mut sim, &rules, passenger));
    assert!(run_until(&mut sim, &rules, &grid, 300, |sim| {
        entity(sim, passenger)
            .passenger_role()
            .inside_transport_id()
            == Some(reactor)
    }));
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(
                event,
                crate::sim::world::SimSoundEvent::VocAt { sound_id, .. }
                    if sound_id.name_in(&rules) == "BioReactorEnter"
            ))
            .count(),
        1,
        "successful InfantryAbsorb boarding emits EnterBioReactorSound once"
    );
    let foot_coords = crate::sim::movement::ground_pose::object_get_coords(
        entity(&sim, passenger),
        sim.map.resolved_terrain.as_ref(),
    );
    let (foot_rx, foot_ry, foot_sub_x, foot_sub_y, _) = crate::sim::anim_class::AnimWorldCoord {
        x: foot_coords.x,
        y: foot_coords.y,
        z: foot_coords.z,
    }
    .to_cell_sub_z();
    assert!(
        sim.sound_events.iter().any(|event| matches!(
            event,
            crate::sim::world::SimSoundEvent::VocAt {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
                ..
            } if sound_id.name_in(&rules) == "BioReactorEnter"
                && (*rx, *ry) == (foot_rx, foot_ry)
                && *sub_x == foot_sub_x
                && *sub_y == foot_sub_y
                && *world_z_leptons == foot_coords.z
        )),
        "entry sound uses the arriving Foot's GetCoords"
    );
    sim.substrate
        .mission_assign_exact(
            reactor,
            MissionId::from_known(MissionType::Unload),
            sim.session.binary_frame(),
        )
        .unwrap();

    // Mission_Unload's scan uses the building Location (`vt+0x1B8`),
    // distinct from GetCoords' foundation center used by its sound tail.
    let base = (
        entity(&sim, reactor).position.rx(),
        entity(&sim, reactor).position.ry(),
    );
    let directions = crate::util::direction::DIRECTION_DELTAS;
    let neighbor = |from: (u16, u16), direction: (i32, i32)| {
        (
            (i32::from(from.0) + direction.0) as u16,
            (i32::from(from.1) + direction.1) as u16,
        )
    };
    let adjacent: Vec<_> = directions
        .iter()
        .map(|&delta| neighbor(base, delta))
        .collect();
    let block_foot = |sim: &mut Simulation, cell: (u16, u16), blocked: bool| {
        let cost = if blocked { 0 } else { 100 };
        let cell = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap();
        cell.speed_costs.foot = Some(crate::rules::terrain_rules::test_speed_percent(cost));
        cell.base_speed_costs.foot = Some(crate::rules::terrain_rules::test_speed_percent(cost));
    };
    for &cell in &adjacent {
        block_foot(&mut sim, cell, true);
    }

    let held = serde_json::to_value(entity(&sim, reactor).passenger_role().cargo()).unwrap();
    let health = entity(&sim, passenger).health.current();
    let mut expected_rng = sim.scenario_rng.clone();
    expected_rng.next_range_u32_inclusive(0, 2);
    let rate_only_state = expected_rng.logical_state();
    crate::sim::transport_unload::building_mission_unload_absorber(
        &mut sim,
        &rules,
        reactor,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(
        serde_json::to_value(entity(&sim, reactor).passenger_role().cargo()).unwrap(),
        held,
        "the failed search reinserts the popped passenger at the cargo head"
    );
    assert_eq!(
        entity(&sim, passenger)
            .passenger_role()
            .inside_transport_id(),
        Some(reactor)
    );
    assert!(entity(&sim, passenger).lifecycle.in_limbo());
    assert_eq!(entity(&sim, passenger).health.current(), health);
    assert_eq!(sim.scenario_rng.logical_state(), rate_only_state);
    assert!(!sim.sound_events.iter().any(|event| matches!(
        event,
        crate::sim::world::SimSoundEvent::VocAt { sound_id, .. }
            if sound_id.name_in(&rules) == "BioReactorExit"
    )));

    // The scan starts behind the facing; a foundation cell refuses the Foot
    // (its NavCom went with its entry, `0x004DF0D0`), so the first exit is
    // the first octant off the foundation.
    let facing = entity(&sim, reactor).body_facing_current(sim.session.binary_frame());
    let start = usize::from(crate::util::direction_tables::dir_from_facing16(
        facing.wrapping_add(0x7FFF),
    ));
    let octant = (0..8)
        .map(|index| (start + index) & 7)
        .find(|&octant| {
            let (x, y) = adjacent[octant];
            sim.substrate.occupancy.first_building_on_layer(
                x,
                y,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ) != Some(reactor)
        })
        .unwrap();
    let exit = adjacent[octant];
    let beyond = neighbor(exit, directions[octant]);
    block_foot(&mut sim, exit, false);
    block_foot(&mut sim, beyond, false);

    let mut expected_rng = sim.scenario_rng.clone();
    assert!(
        crate::sim::movement::bump_crush::pick_infantry_sublocation(
            sim.map.resolved_terrain.as_ref(),
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &rules,
            &sim.interner,
            &mut expected_rng,
            crate::sim::components::DriveCoord::cell(exit.0, exit.1, 0),
        )
        .is_some()
    );
    expected_rng.next_range_u32_inclusive(0, 2);
    let successful_state = expected_rng.logical_state();

    sim.power_states.map_mut_for_test().insert(
        owner,
        crate::sim::power_system::PowerState::settled_for_test(),
    );
    crate::sim::transport_unload::building_mission_unload_absorber(
        &mut sim,
        &rules,
        reactor,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        entity(&sim, reactor)
            .passenger_role()
            .cargo()
            .unwrap()
            .is_empty()
    );
    assert!(!entity(&sim, passenger).lifecycle.in_limbo());
    assert!(entity(&sim, passenger).lifecycle.cell_marked());
    assert_eq!(sim.scenario_rng.logical_state(), successful_state);
    let building_coords = crate::sim::movement::ground_pose::object_get_coords(
        entity(&sim, reactor),
        sim.map.resolved_terrain.as_ref(),
    );
    let (building_rx, building_ry, building_sub_x, building_sub_y, _) =
        crate::sim::anim_class::AnimWorldCoord {
            x: building_coords.x,
            y: building_coords.y,
            z: building_coords.z,
        }
        .to_cell_sub_z();
    assert!(sim.power_states[&owner].power_recheck_for_test());
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(
                event,
                crate::sim::world::SimSoundEvent::VocAt { sound_id, .. }
                    if sound_id.name_in(&rules) == "BioReactorExit"
            ))
            .count(),
        1
    );
    assert!(
        sim.sound_events.iter().any(|event| matches!(
            event,
            crate::sim::world::SimSoundEvent::VocAt {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
                ..
            } if sound_id.name_in(&rules) == "BioReactorExit"
                && (*rx, *ry) == (building_rx, building_ry)
                && *sub_x == building_sub_x
                && *sub_y == building_sub_y
                && *world_z_leptons == building_coords.z
        )),
        "leave sound uses the Bio Reactor's GetCoords"
    );
}

/// A legal Infantry exit spends the native placement draw before Unlimbo. If
/// reveal then refuses the passenger, Mission_Unload re-adds the cargo head
/// and still takes its shared rate draw; the success-only tail does not run.
#[test]
fn a_bio_reactor_unlimbo_failure_keeps_the_placement_draw_and_restores_cargo() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 16, 10);
    absorb(&mut sim, &rules, reactor, 1);
    let passenger = entity(&sim, reactor)
        .passenger_role()
        .cargo()
        .unwrap()
        .passengers()[0];
    let owner = entity(&sim, reactor).owner();
    sim.substrate
        .entities
        .get_mut(reactor)
        .unwrap()
        .body_facing
        .set(0, sim.session.binary_frame());

    // The first strict pair is north: Location (16,10), exit (16,9),
    // beyond (16,8). MarkSucceeded reaches reveal, whose lifecycle authority
    // rejects an already-marked object after the placement operation ran.
    // This injected state exercises Unlimbo's post-placement failure tail.
    let exit = (16, 9);
    let mut expected_rng = sim.scenario_rng.clone();
    assert!(
        crate::sim::movement::bump_crush::pick_infantry_sublocation(
            sim.map.resolved_terrain.as_ref(),
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &rules,
            &sim.interner,
            &mut expected_rng,
            crate::sim::components::DriveCoord::cell(exit.0, exit.1, 0),
        )
        .is_some()
    );
    expected_rng.next_range_u32_inclusive(0, 2);
    let expected_state = expected_rng.logical_state();

    let cargo_before =
        serde_json::to_value(entity(&sim, reactor).passenger_role().cargo()).unwrap();
    let health_before = entity(&sim, passenger).health.current();
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .lifecycle
        .set_cell_marked_for_test(true);
    sim.power_states.map_mut_for_test().insert(
        owner,
        crate::sim::power_system::PowerState::settled_for_test(),
    );

    crate::sim::transport_unload::building_mission_unload_absorber(
        &mut sim,
        &rules,
        reactor,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let released = entity(&sim, passenger);
    assert_eq!(
        serde_json::to_value(entity(&sim, reactor).passenger_role().cargo()).unwrap(),
        cargo_before
    );
    assert_eq!(
        released.passenger_role().inside_transport_id(),
        Some(reactor)
    );
    assert!(released.lifecycle.in_limbo());
    assert_eq!(released.health.current(), health_before);
    assert_eq!(sim.scenario_rng.logical_state(), expected_state);
    assert!(!sim.power_states[&owner].power_recheck_for_test());
}

/// A real Bio Reactor boarding first removes House+0x2F4 and clears the
/// once-counted latch. Both native successful-exit owners—SpawnSurvivors and
/// Selling—must restore that total exactly once while leaving the per-type
/// tracking count unchanged.
#[test]
fn absorbed_infantry_tracking_is_restored_after_building_death_and_sale() {
    for selling in [false, true] {
        let mut rules = rules();
        if selling {
            rules.set_buildup_control_for_test("YAPOWR", [0, 25, 2]);
        }
        let (mut sim, grid) = arena(&rules);
        let owner = sim.interner.get("YuriCountry").unwrap();
        let reactor = spawn(&mut sim, &rules, "YAPOWR", "YuriCountry", 16, 10);
        let passenger = spawn(&mut sim, &rules, "INIT", "YuriCountry", 10, 10);
        assert!(seek(&mut sim, &rules, passenger));
        assert!(run_until(&mut sim, &rules, &grid, 300, |sim| {
            entity(sim, passenger)
                .passenger_role()
                .inside_transport_id()
                == Some(reactor)
        }));
        let infantry_type = entity(&sim, passenger).type_ref();
        assert_eq!(sim.houses[&owner].tracking().infantry(), 0);
        assert_eq!(
            sim.houses[&owner]
                .tracking()
                .owned_count(EntityCategory::Infantry, infantry_type),
            1
        );
        assert!(
            !entity(&sim, passenger)
                .house_tracking_latches()
                .is_counted()
        );
        assert!(
            entity(&sim, passenger)
                .house_tracking_latches()
                .is_absorbed()
        );

        if selling {
            assert!(crate::sim::production::sell_building_now_for_test(
                &mut sim, &rules, reactor
            ));
        } else {
            sim.spawn_building_survivors(
                &rules,
                None,
                reactor,
                |_, _| {},
                &mut crate::sim::world::FrameEffects::default(),
            );
        }

        let released = entity(&sim, passenger);
        assert!(!released.lifecycle.in_limbo());
        assert!(released.lifecycle.cell_marked());
        assert!(released.house_tracking_latches().is_counted());
        assert!(!released.house_tracking_latches().is_absorbed());
        assert_eq!(sim.houses[&owner].tracking().infantry(), 1);
        assert_eq!(
            sim.houses[&owner]
                .tracking()
                .owned_count(EntityCategory::Infantry, infantry_type),
            1
        );
    }
}

/// House+0xE0 holds only a buildable occupiable (`TechLevel=` above -1); of
/// two the nearest takes the infantryman, which leaves on Capture toward it
/// with the latch set. A vehicle (NULL to CanBeOccupiedBy), a full bunker
/// and a red bunker are refused, which clears the latch.
#[test]
fn the_nearest_own_bunker_with_room_takes_an_occupier() {
    let rules = rules();
    let (mut sim, _) = arena(&rules);
    let owner = sim.interner.intern("YuriCountry");
    let far = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 22, 10);
    let near = spawn(&mut sim, &rules, "NABNKR", "YuriCountry", 16, 10);
    let civilian = spawn(&mut sim, &rules, "CAGAS01", "YuriCountry", 12, 14);
    assert_eq!(
        house_occupiables(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            owner,
            &rules
        ),
        [far, near]
    );
    let _ = civilian;
    let infantry = spawn(&mut sim, &rules, "E1", "YuriCountry", 10, 10);
    let tank = spawn(&mut sim, &rules, "LTNK", "YuriCountry", 10, 12);
    set_should_enter_occupiable_for_test(sim.substrate.entities.get_mut(tank).unwrap(), true);

    assert!(garrison_seek(&mut sim, &rules, infantry));
    assert!(!garrison_seek(&mut sim, &rules, tank));

    let foot = entity(&sim, infantry);
    assert!(foot.seldom.building_entry.should_enter_occupiable());
    assert_eq!(
        foot.mission.current(),
        MissionId::from_known(MissionType::Capture)
    );
    assert!(matches!(
        foot.navigation.nav_com(),
        Some(NavTargetRef::Object { id }) if id == near
    ));
    assert!(!entity(&sim, tank).seldom.building_entry.seeking());

    // Full, then red: neither admits, and the latch clears.
    for id in 1000..1005 {
        sim.substrate
            .entities
            .get_mut(near)
            .unwrap()
            .passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(id);
    }
    sim.substrate
        .entities
        .get_mut(far)
        .unwrap()
        .health
        .set_for_test(100);
    // Ares 3.0 10017060 (hook 0x457D58) refuses a red building only when it
    // is civilian (TechLevel -1).
    if !rules.ares_form() {
        assert!(!garrison_seek(&mut sim, &rules, infantry));
        assert!(!entity(&sim, infantry).seldom.building_entry.seeking());
    }
}

/// Nine original4DFE00 controls through the production seek. Ordinary
/// types supply the admission: CAGAS01 takes an occupier, GAPOWR refuses it.
#[test]
fn nearest_occupiable_production_matches_native_controls() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/team_nearest_occupiable.json",
    ))
    .unwrap();
    let rules = rules();
    for (number, row) in native.as_array().unwrap().iter().enumerate() {
        let (mut sim, _) = arena(&rules);
        let foot = spawn(
            &mut sim,
            &rules,
            if row["infantry"] == true {
                "E1"
            } else {
                "LTNK"
            },
            "YuriCountry",
            4,
            4,
        );
        let coord = xyz(&row["foot"]);
        {
            let entity = sim.substrate.entities.get_mut(foot).unwrap();
            entity.position.put_world_xy([coord[0], coord[1]]);
            entity.position.set_exact_z_leptons_for_test(Some(coord[2]));
        }
        let buildings: Vec<_> = row["bunkers"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let building = spawn(
                    &mut sim,
                    &rules,
                    if entry["answer"] == true {
                        "CAGAS01"
                    } else {
                        "GAPOWR"
                    },
                    "YuriCountry",
                    8 + 4 * index as u16,
                    20,
                );
                let coord = xyz(&entry["xyz"]);
                let entity = sim.substrate.entities.get_mut(building).unwrap();
                //1x1 makes Location the native fixture's substituted GetCoords.
                entity
                    .seldom
                    .type_facts
                    .set_foundation_for_test("1x1".to_owned().into());
                entity.position.put_world_xy([coord[0], coord[1]]);
                entity.position.set_exact_z_leptons_for_test(Some(coord[2]));
                building
            })
            .collect();
        let now = sim.session.binary_frame();
        sim.substrate
            .mission_assign_exact(
                foot,
                MissionId::from_raw(row["mission"].as_i64().unwrap() as i32),
                now,
            )
            .unwrap();
        let nav = row["nav"].as_u64().map(|index| buildings[index as usize]);
        sim.substrate
            .entities
            .get_mut(foot)
            .unwrap()
            .navigation
            .set_nav_com_for_test(nav.map(NavTargetRef::object));
        set_should_enter_nearest_occupiable_for_test(
            sim.substrate.entities.get_mut(foot).unwrap(),
            row["latch"] == true,
        );

        let returned = whole_map_garrison_seek(&mut sim, &rules, foot);

        assert_eq!(returned, row["result"] == 1, "row {number}: result");
        let actor = entity(&sim, foot);
        assert_eq!(
            actor
                .seldom
                .building_entry
                .should_enter_nearest_occupiable(),
            row["latch_after"] == 1,
            "row {number}: retained691"
        );
        let requested = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event[0] == "assign_destination")
            .map(|event| buildings[event[1].as_u64().unwrap() as usize]);
        assert_eq!(
            actor.navigation.nav_com(),
            requested.or(nav).map(NavTargetRef::object),
            "row {number}: destination"
        );
        if returned {
            assert_eq!(
                actor.mission.current(),
                MissionId::from_known(MissionType::Capture),
                "row {number}: mission"
            );
        }
    }
}
