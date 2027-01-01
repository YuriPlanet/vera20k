use super::*;
use crate::sim::house_diplomacy::install_house_alliances;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::occupancy::CellListInsertion;

/// Phobos mounts 0x73F495 on every Unit wall entry, not only when
/// `AllowWeaponSelectAgainstWalls` is on. `GetWeaponIndexAgainstWall` still
/// returns the current gattling-stage weapon, so a stage-1 GAT must enter a
/// wooden wall with `Weapon3` (Wall=yes) even though the default flag is off
/// and `Weapon1` (slot 0) cannot damage the wall.
#[test]
fn phobos_wall_entry_uses_gattling_stage_weapon_with_default_wall_flag() {
    let (mut sim, rules, _registry) =
        crate::sim::world::entry_test_fixture::gattling_wall_fixture();
    assert!(rules.phobos());
    assert!(!rules.phobos_globals.allow_weapon_select_against_walls);
    let gat = rules.object("GAT").unwrap();
    assert!(gat.is_gattling && gat.turret_count == 1);
    assert!(gat.weapon_at(2).is_some(), "Weapon3 is read");
    assert!(rules.overlay_registry().flags(0).unwrap().wall);
    let enemy = sim.intern("Russians");
    sim.session.set_binary_frame_for_test(100);
    {
        let grid = sim.map.overlay_grid.as_mut().unwrap();
        grid.place_overlay(11, 10, 0, 0);
        grid.cell_mut_for_test(11, 10).wall_owner = Some(enemy);
    }
    let mut mover = GameEntity::test_default(90, "GAT", "Americans", 10, 10);
    mover.set_owner_for_test(sim.intern("Americans"));
    mover.set_type_ref_for_test(sim.intern("GAT"));
    mover.set_category_for_test(EntityCategory::Unit);
    mover.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(mover);
    *sim.substrate.entities.gattling_mut(90).unwrap() =
        crate::sim::combat::gattling::GattlingState::from_fields(1, 600, true);
    sim.substrate
        .mission_assign_exact(90, crate::sim::mission::MissionId::from_raw(5), 100)
        .unwrap();
    let cell = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((11, 10));
    let live = EntryReadContext {
        playfield_bounds: sim.playfield_bounds(),
        object_placement_scope_depth: sim.object_placement_scope_depth(),
        occupancy: &sim.substrate.occupancy,
        raw_occupation: &sim.substrate.raw_cell_occupation,
        entities: &sim.substrate.entities,
        slave_managers: &sim.substrate.slave_managers,
        interner: &sim.interner,
        terrain_objects: &sim.terrain_objects,
        session: &sim.session,
        debug_tools: &sim.debug_tools,
        fog: &sim.fog,
        alliances: &sim.house_alliances,
        teams: &*sim.team_script_vm,
        houses: &sim.houses,
        terrain: sim.map.resolved_terrain.as_ref(),
        overlays: sim.map.overlay_grid.as_ref(),
        ares_firestorm: &sim.ares_firestorm,
        rules: &rules,
        facts: None,
    };
    let args = InfantryEntryArgs {
        direction: -1,
        height: -1,
        previous_cell: None,
    };
    assert_eq!(
        classify_entry(&live, CellObjectMember::Entity(90), cell, args),
        Ok(5),
        "stage-1 Weapon3 has Wall=yes, so enemy wooden wall entry succeeds"
    );
}

/// A closed gate's House asks about the mover (`IsAlliedWith @ 0x004F9A50`,
/// `0x0073F6F5..0x0073F702`). A gate whose House allies the mover one way
/// makes it wait (3, as for an own gate); the mover's one-way alliance alone
/// leaves the gate hostile, which refuses an unarmed mover (7). The codes are
/// the oracle's own-gate and enemy-gate rows in `unit_entry.json`.
#[test]
fn a_closed_gate_asks_its_own_house_about_the_mover() {
    use crate::map::houses::HouseAllianceMap;
    use crate::sim::house_diplomacy::HouseAllianceAdmission;

    let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[VehicleTypes]\n0=MOVER\n[BuildingTypes]\n1=GATE\n\
         [MOVER]\nSpeedType=Track\n[GATE]\nFoundation=1x1\nGate=yes\n",
    );
    sim.session.set_binary_frame_for_test(100);
    let mut mover = GameEntity::test_default(90, "MOVER", "Americans", 10, 10);
    mover.set_owner_for_test(sim.intern("Americans"));
    mover.set_type_ref_for_test(sim.intern("MOVER"));
    mover.set_category_for_test(EntityCategory::Unit);
    mover.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    sim.substrate.entities.insert(mover);
    sim.substrate
        .mission_assign_exact(90, crate::sim::mission::MissionId::from_raw(5), 100)
        .unwrap();
    let mut gate = GameEntity::test_default(91, "GATE", "Russians", 11, 10);
    gate.set_owner_for_test(sim.intern("Russians"));
    gate.set_type_ref_for_test(sim.intern("GATE"));
    gate.set_category_for_test(EntityCategory::Structure);
    gate.building.building_gate = Some(Default::default());
    sim.substrate.entities.insert(gate);
    sim.substrate.occupancy.add(
        11,
        10,
        91,
        MovementLayer::Ground,
        None,
        CellListInsertion::AppendBuilding,
    );
    let cell = sim
        .map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((11, 10));
    let classify = |sim: &Simulation| {
        let live = EntryReadContext {
            playfield_bounds: sim.playfield_bounds(),
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            occupancy: &sim.substrate.occupancy,
            raw_occupation: &sim.substrate.raw_cell_occupation,
            entities: &sim.substrate.entities,
            slave_managers: &sim.substrate.slave_managers,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            debug_tools: &sim.debug_tools,
            fog: &sim.fog,
            alliances: &sim.house_alliances,
            teams: &*sim.team_script_vm,
            houses: &sim.houses,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            ares_firestorm: &sim.ares_firestorm,
            rules: &rules,
            facts: None,
        };
        let args = InfantryEntryArgs {
            direction: -1,
            height: -1,
            previous_cell: None,
        };
        classify_entry(&live, CellObjectMember::Entity(90), cell, args)
    };
    let one_way = |asker: &str, other: &str| {
        HouseAllianceAdmission::Admitted(HouseAllianceMap::from([(
            asker.to_ascii_uppercase(),
            [other.to_ascii_uppercase()].into(),
        )]))
    };
    install_house_alliances(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        one_way("Russians", "Americans"),
        &rules,
    );
    assert_eq!(classify(&sim), Ok(3));
    install_house_alliances(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.terrain_objects,
        &sim.session,
        &mut sim.fog,
        &mut sim.house_alliances,
        &mut sim.houses,
        &mut sim.reveal_viewers,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        one_way("Americans", "Russians"),
        &rules,
    );
    assert_eq!(classify(&sim), Ok(7));
}

/// The walk's continuation (`0x0073FC24..0x0073FD43`) on the native controls
/// in `cell_entry_crush_tail.json`. Each enters at `0x0073FC24` with a crush
/// latch, a running code and the selected plane's raw byte, over GROUND and
/// deck lists that vary `Crushable=`, `OmniCrushResistant=`, `OmniCrusher=`,
/// the Iron Curtain timer (none, running, just expired) and alliance either
/// way.
#[test]
fn unit_post_walk_tail_matches_original_crush_controls() {
    use crate::map::houses::HouseAllianceMap;
    use crate::sim::house_diplomacy::HouseAllianceAdmission;
    use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/cell_entry_crush_tail.json",
    ))
    .unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 68);
    let mut mismatches = Vec::new();
    for case in cases {
        let input = &case["input"];
        let (mut sim, rules, _registry) =
            crate::sim::world::entry_test_fixture::fixture_with_rules(&format!(
                "[VehicleTypes]\n0=MOVER\n1=VICTIM\n[MOVER]\nSpeedType=Track\nCrusher=yes\n\
                 OmniCrusher={}\n",
                if input["omni"].as_bool().unwrap() {
                    "yes"
                } else {
                    "no"
                }
            ));
        sim.session.set_binary_frame_for_test(100);
        let nodes = |layer: &str| input[layer].as_array().unwrap().clone();
        // The oracle's houses: the mover's allies the third, and a
        // `reverse_allied` target's House allies the mover's one way.
        let mut alliances =
            HouseAllianceMap::from([("AMERICANS".to_string(), ["BRITISH".to_string()].into())]);
        if nodes("ground")
            .iter()
            .chain(&nodes("deck"))
            .any(|node| node["reverse_allied"] == true)
        {
            alliances.insert("RUSSIANS".to_string(), ["AMERICANS".to_string()].into());
        }
        install_house_alliances(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &mut sim.house_alliances,
            &mut sim.houses,
            &mut sim.reveal_viewers,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            HouseAllianceAdmission::Admitted(alliances),
            &rules,
        );
        let mut mover = GameEntity::test_default(90, "MOVER", "Americans", 10, 10);
        mover.set_owner_for_test(sim.intern("Americans"));
        mover.set_type_ref_for_test(sim.intern("MOVER"));
        mover.set_category_for_test(EntityCategory::Unit);
        sim.substrate.entities.insert(mover);
        let mut next_id = 91;
        for (key, layer) in [
            ("ground", MovementLayer::Ground),
            ("deck", MovementLayer::Bridge),
        ] {
            for node in nodes(key) {
                let id = if node["self"] == true {
                    90
                } else {
                    let id = next_id;
                    next_id += 1;
                    let (name, category) = if node["category"] == "infantry" {
                        ("ENGINEER", EntityCategory::Infantry)
                    } else {
                        ("VICTIM", EntityCategory::Unit)
                    };
                    let house = if node["allied"] == true {
                        "British"
                    } else {
                        "Russians"
                    };
                    let mut target = GameEntity::test_default(id, name, house, 11, 10);
                    target.set_owner_for_test(sim.intern(house));
                    target.set_type_ref_for_test(sim.intern(name));
                    target.set_category_for_test(category);
                    target
                        .seldom
                        .crushable_facts
                        .set_crushable_for_test(node["crushable"] == true);
                    // Timer start 90, read at frame 100.
                    let duration = match node["timer"].as_str().unwrap_or("none") {
                        "none" => 0,
                        "expired" => 10,
                        "active" => 20,
                        other => panic!("unknown timer {other}"),
                    };
                    let invulnerability = Some(InvulnerabilityState::new(
                        crate::sim::timer::CdTimer::started(90, duration),
                        InvulnKind::IronCurtain,
                    ));
                    sim.substrate.entities.insert(target);
                    assert!(
                        sim.substrate
                            .entities
                            .set_invulnerability_for_test(id, invulnerability)
                    );
                    sim.substrate
                        .entities
                        .mover_facts_mut_for_test(id)
                        .unwrap()
                        .set_omni_crush_resistant_for_test(node["resistant"] == true);
                    id
                };
                sim.substrate.occupancy.add(
                    11,
                    10,
                    id,
                    layer,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            }
        }
        let raw = input[if input["bits_layer"] == "ground" {
            "raw_ground"
        } else {
            "raw_deck"
        }]
        .as_u64()
        .unwrap() as u8;
        let live = EntryReadContext {
            playfield_bounds: sim.playfield_bounds(),
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            occupancy: &sim.substrate.occupancy,
            raw_occupation: &sim.substrate.raw_cell_occupation,
            entities: &sim.substrate.entities,
            slave_managers: &sim.substrate.slave_managers,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            debug_tools: &sim.debug_tools,
            fog: &sim.fog,
            alliances: &sim.house_alliances,
            teams: &*sim.team_script_vm,
            houses: &sim.houses,
            terrain: sim.map.resolved_terrain.as_ref(),
            overlays: sim.map.overlay_grid.as_ref(),
            ares_firestorm: &sim.ares_firestorm,
            rules: &rules,
            facts: None,
        };
        let mover = EntryMover::new(
            &live,
            sim.substrate.entities.slot_of(90).unwrap(),
            sim.substrate.entities.get(90).unwrap(),
            rules.object("MOVER").unwrap(),
        );
        let actual = unit_post_walk_tail(
            &live,
            &mover,
            (11, 10),
            UnitWalk {
                running_code: input["running_code"].as_u64().unwrap() as u8,
                crush_latch: true,
                bits: raw,
                vehicle_occupied: raw & 0x20 != 0,
                owner: None,
            },
        );
        let expected = case["result"].as_u64().unwrap() as u8;
        if actual != expected {
            mismatches.push(format!(
                "{}: expected {expected}, actual {actual}",
                input["name"]
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// An unarmed `IsTrain=` Unit answers 5 where an unarmed Unit answers 7, both
/// over an enemy infantryman in the cell's list, which the walk refuses only
/// for a non-train (`0x0073FB71..0x0073FB90`) and otherwise raises to 5
/// (`0x0073FBE3`), and over an enemy's raw infantry bit with no object, which
/// the tail answers after its Crusher test (`0x0073FC91`). No retail type sets
/// `IsTrain=`.
#[test]
fn an_unarmed_train_answers_five_where_an_unarmed_unit_answers_seven() {
    for (train, expected) in [("no", 7), ("yes", 5)] {
        for listed in [false, true] {
            let (mut sim, rules, _registry) =
                crate::sim::world::entry_test_fixture::fixture_with_rules(&format!(
                    "[VehicleTypes]\n0=MOVER\n[MOVER]\nSpeedType=Track\nIsTrain={train}\n"
                ));
            sim.session.set_binary_frame_for_test(100);
            let mut mover = GameEntity::test_default(90, "MOVER", "Americans", 10, 10);
            mover.set_owner_for_test(sim.intern("Americans"));
            mover.set_type_ref_for_test(sim.intern("MOVER"));
            mover.set_category_for_test(EntityCategory::Unit);
            mover.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
            sim.substrate.entities.insert(mover);
            sim.substrate
                .mission_assign_exact(90, crate::sim::mission::MissionId::from_raw(5), 100)
                .unwrap();
            let enemy = sim.intern("Russians");
            if listed {
                let mut infantry = GameEntity::test_default(91, "ENGINEER", "Russians", 11, 10);
                infantry.set_owner_for_test(enemy);
                infantry.set_type_ref_for_test(sim.intern("ENGINEER"));
                infantry.set_category_for_test(EntityCategory::Infantry);
                sim.substrate.entities.insert(infantry);
                sim.substrate.occupancy.add(
                    11,
                    10,
                    91,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            } else {
                sim.substrate
                    .raw_cell_occupation
                    .mark_ground_infantry_for_test(11, 10, 0x04, enemy);
            }
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity((11, 10));
            // A path batch's kept facts walk the infantryman's list too.
            let kept =
                EntryFacts::fitted(&sim.substrate.entities, sim.map.resolved_terrain.as_ref());
            for facts in [None, Some(&kept)] {
                let live = EntryReadContext {
                    playfield_bounds: sim.playfield_bounds(),
                    object_placement_scope_depth: sim.object_placement_scope_depth(),
                    occupancy: &sim.substrate.occupancy,
                    raw_occupation: &sim.substrate.raw_cell_occupation,
                    entities: &sim.substrate.entities,
                    slave_managers: &sim.substrate.slave_managers,
                    interner: &sim.interner,
                    terrain_objects: &sim.terrain_objects,
                    session: &sim.session,
                    debug_tools: &sim.debug_tools,
                    fog: &sim.fog,
                    alliances: &sim.house_alliances,
                    teams: &*sim.team_script_vm,
                    houses: &sim.houses,
                    terrain: sim.map.resolved_terrain.as_ref(),
                    overlays: sim.map.overlay_grid.as_ref(),
                    ares_firestorm: &sim.ares_firestorm,
                    rules: &rules,
                    facts,
                };
                let args = InfantryEntryArgs {
                    direction: -1,
                    height: -1,
                    previous_cell: None,
                };
                assert_eq!(
                    classify_entry(&live, CellObjectMember::Entity(90), cell, args),
                    Ok(expected),
                    "IsTrain={train}, listed={listed}, kept={}",
                    facts.is_some()
                );
            }
        }
    }
}

fn row_entry_input(
    branch: VehicleBuildingEntryBranch,
    candidate_x: u16,
) -> LiveVehicleBuildingEntry {
    LiveVehicleBuildingEntry {
        branch,
        checked_building_id: 100,
        candidate_building_id: Some(100),
        candidate_x,
        building_origin_x: 10,
        number_impassable_rows: 1,
        is_unit_repair: false,
        is_bunker: false,
        bunker_occupied: false,
    }
}

/// The live vehicle-building entry decision: a contacted mover skips the
/// east columns but keeps the west, an empty bunker skips where an occupied
/// one blocks, and the row skip needs the same candidate building and a rows
/// value.
#[test]
fn live_vehicle_building_entry_rows_contact_and_bunker_occupancy() {
    let contacted = VehicleBuildingEntryBranch::RadioContact {
        mover_has_contact: true,
    };
    assert_eq!(
        decide_live_vehicle_building_entry(row_entry_input(contacted, 10,)),
        BuildingOccupantEntryDecision::KeepBlocker
    );
    assert_eq!(
        decide_live_vehicle_building_entry(row_entry_input(contacted, 11,)),
        BuildingOccupantEntryDecision::SkipBlocker
    );
    assert_eq!(
        decide_live_vehicle_building_entry(row_entry_input(
            VehicleBuildingEntryBranch::RadioContact {
                mover_has_contact: false,
            },
            11,
        )),
        BuildingOccupantEntryDecision::KeepBlocker
    );

    let mut empty = row_entry_input(VehicleBuildingEntryBranch::UnitRepairOrBunker, 10);
    empty.number_impassable_rows = 0;
    empty.is_bunker = true;

    assert_eq!(
        decide_live_vehicle_building_entry(empty),
        BuildingOccupantEntryDecision::SkipBlocker
    );

    let occupied = LiveVehicleBuildingEntry {
        bunker_occupied: true,
        ..empty
    };
    assert_eq!(
        decide_live_vehicle_building_entry(occupied),
        BuildingOccupantEntryDecision::KeepBlocker
    );

    let mut other_building = row_entry_input(VehicleBuildingEntryBranch::UnitRepairOrBunker, 11);
    other_building.is_unit_repair = true;
    other_building.candidate_building_id = Some(200);
    assert_eq!(
        decide_live_vehicle_building_entry(other_building),
        BuildingOccupantEntryDecision::KeepBlocker
    );

    assert_eq!(
        decide_live_vehicle_building_entry(LiveVehicleBuildingEntry {
            branch: VehicleBuildingEntryBranch::RadioContact {
                mover_has_contact: true
            },
            ..other_building
        }),
        BuildingOccupantEntryDecision::SkipBlocker,
        "73F5A2 consumes false458A00 as skip even for a different first Building"
    );
    let no_rows = LiveVehicleBuildingEntry {
        candidate_building_id: Some(100),
        number_impassable_rows: -1,
        ..other_building
    };
    assert_eq!(
        decide_live_vehicle_building_entry(no_rows),
        BuildingOccupantEntryDecision::KeepBlocker
    );
}
