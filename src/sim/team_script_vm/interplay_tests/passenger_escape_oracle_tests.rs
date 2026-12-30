//! Team-script tests moved from `sim/world/passenger_escape_oracle_tests.rs`.
//!
//! Replay of `tools/spatial_oracle/passenger_escape.json`: every original row
//! of a dying Unit's passenger block (`UnitClass::ReceiveDamage
//! 0x00737F80..0x007381BC`) runs against its Rust owner
//! (`crew_survival::release_dying_unit_passengers`) on the refinery_dock map
//! (33x33 clear level-0 cells) with the row's ramp, water and bridge cells.
//!
//! The scene is built like the oracle's: a transport of the row's type flags
//! in limbo at the row's coordinate (its Mark(UP) already done), unarmed
//! infantry passengers that boarded through the production Limbo (Doing
//! Ready, not prone) with passenger 0 at the cargo head, the row's standing
//! infantry revealed in their spots, a second house allied both ways only
//! when the row says, and the Scenario stream seeded 31 at the row's frame.
//!
//! Compared per row: the cargo left, the RNG cursors, the ground and deck
//! occupation bits and owners of the transport's cell; and for each
//! passenger: dead (RecordKill and UnInit) or still aboard or out, its
//! Unlimbo coordinate, facing and OnBridge, the transporter link, the queued
//! mission, the NavCom its Scatter installed, the target an open-topped
//! transport of another house makes it drop, and its selection.
//!
//! A killed passenger's kill credit is compared with RecordKill's source.
//! Not compared: the current mission (the oracle answers FootClass::Unlimbo,
//! so its Enter_Idle_Mode never runs), RecordKill's other effects (it is
//! answered), and Team Add_Member (no VERA owner). Residual rows
//! (`crew_survival` residuals): the ramp rows that Unlimbo at the exact
//! coordinate compare the floor under the XY: native keeps the cell centre's
//! Z, VERA's reveal grounds the object.
//!
//! The dropped-as-bomb row includes the retained +8F passenger kill gate.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::RawCellKey;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::rng::SimRng;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation, UninitContext,
};
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

/// The passengers' type is the oracle's unarmed InfantryType (Strength 125,
/// MovementZone Infantry, SpeedType Foot, Walk); the transport's flags are
/// the row's.
const RULES: &str = "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=APC\n\
    [E1]\nStrength=125\nSpeed=4\nMovementZone=Infantry\n\
    Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
    [APC]\nStrength=200\nSpeed=6\nPassengers=5\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n";

/// PlaceInfantryInCell's spot offsets (`0x0089E9F0`).
const SPOT_OFFSETS: [(i32, i32); 5] = [(128, 128), (64, 64), (192, 64), (64, 192), (192, 192)];
const MISSION_HUNT: i64 = 15;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/passenger_escape.json")
}

struct Scene {
    sim: Simulation,
    rules: RuleSet,
    transport: u64,
    passengers: Vec<u64>,
    attacker: u64,
}

fn rules_ini(input: &Value) -> IniFile {
    let mut text = String::from(RULES);
    for (flag, key) in [
        ("crashable", "Crashable"),
        ("open_topped", "OpenTopped"),
        ("gunner", "Gunner"),
    ] {
        if input[flag] == true {
            text = text.replacen("[APC]\n", &format!("[APC]\n{key}=yes\n"), 1);
        }
    }
    for land in crate::rules::terrain_rules::LandType::ALL.iter().take(9) {
        text.push_str(&format!(
            "[{}]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=100%\nAmphibious=100%\n\
             FloatBeach=100%\nHover=100%\nBuildable=yes\n",
            land.section_name()
        ));
    }
    IniFile::from_str(&text)
}

/// The row's cells: a slope under the transport, a bridge (the structural
/// flag `0x100`) on three cells in a west-east line through it, and water
/// (LandType 2, no SpeedType crosses it) under the bridge or the transport.
fn edit_cells(input: &Value, terrain: &mut ResolvedTerrainGrid) {
    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let bridge: Vec<(u16, u16)> = if input["bridge"] == true {
        vec![(x - 1, y), (x, y), (x + 1, y)]
    } else {
        Vec::new()
    };
    for &(bx, by) in &bridge {
        let c = terrain.cell_mut_for_test(bx, by).unwrap();
        c.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
        c.has_bridge_deck = true;
        c.bridge_walkable = true;
        c.bridge_deck_level = c.level + 4;
    }
    if input["water"] == true {
        let water: Vec<(u16, u16)> = if bridge.is_empty() {
            vec![(x, y)]
        } else {
            bridge.clone()
        };
        let none = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            hover: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        for (wx, wy) in water {
            let c = terrain.cell_mut_for_test(wx, wy).unwrap();
            c.land_type = 2;
            c.base_land_type = 2;
            c.speed_costs = none;
            c.base_speed_costs = none;
        }
    }
    if let Some(slope) = input["slope"].as_u64() {
        // The ramp is a tile with the row's ramp type, which the Recalc(-1)
        // an escapee's Place_Down runs reads back.
        crate::map::resolved_terrain::install_clear_test_catalog(terrain, slope as u8);
        let c = terrain.cell_mut_for_test(x, y).unwrap();
        c.final_tile_index = 1;
        c.final_sub_tile = 0;
        c.slope_type = slope as u8;
        c.has_ramp = true;
    }
}

fn scene(input: &Value) -> Scene {
    let ini = rules_ini(input);
    let rules = RuleSet::from_ini(&ini).expect("passenger escape rules");
    let mut sim =
        Simulation::dock_oracle_world_for_test(&rules, &ini, |terrain| edit_cells(input, terrain));
    let human = input["human"] == true;
    let americans = sim.interner_mut_for_test().intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(americans, 0, None, human, 0, 10);
    house.set_player_control_for_test(human);
    sim.houses_mut_for_test().register(house);
    let foreign = sim.interner_mut_for_test().intern("Foreign");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            foreign, 1, None, false, 0, 10,
        ));
    if input["foreign_allied"] == true {
        for (a, b) in [("AMERICANS", "FOREIGN"), ("FOREIGN", "AMERICANS")] {
            sim.house_alliances_mut_for_test()
                .entry(a.to_string())
                .or_default()
                .insert(b.to_string());
        }
    }
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    // A selected human transport is the local player's (IsHumanPlayer
    // `0x0050B6F0` in a nonzero mode); its escapees pass Select's
    // ownership gate (`0x006FBFA0`).
    if human {
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(americans));
    }
    sim.session_mut_for_test()
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap_or(200) as u32);
    let frame = sim.session().binary_frame();

    // The transport: in limbo at its coordinate, as its Mark(UP) leaves it.
    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let on_bridge = input["on_bridge"] == true;
    let transport = sim
        .construct_object_limbo_at_height(
            "APC",
            "Americans",
            x,
            y,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("transport");
    let sub = input.get("sub").map_or((128, 128), |sub| {
        (
            sub[0].as_i64().unwrap() as i32,
            sub[1].as_i64().unwrap() as i32,
        )
    });
    let world_xy = [i32::from(x) * 256 + sub.0, i32::from(y) * 256 + sub.1];
    let floor = crate::sim::test_hooks::ground_surface_z_at_for_test(
        world_xy,
        false,
        sim.resolved_terrain(),
        None,
    )
    .unwrap();
    let height = input["height"].as_i64().unwrap_or(0) as i32;
    let facing = input["facing"].as_u64().unwrap_or(0xC000) as u16;
    {
        let (unit, status) = sim
            .entities_mut_for_test()
            .get_mut_with_status_for_test(transport)
            .unwrap();
        // make_fixture supplies the transport's full Object+9C XYZ after
        // construction; the held constructor itself leaves Location zero.
        unit.position.put_location(DriveCoord {
            x: world_xy[0],
            y: world_xy[1],
            z: floor + if on_bridge { 416 } else { 0 } + height,
        });
        unit.position.set_z_for_test(if on_bridge { 4 } else { 0 });
        status.set_on_bridge_for_test(on_bridge);
        if input["gunner"] == true {
            unit.set_gunner_selection_for_test(0, -1);
        }
        if unit.passenger_role().cargo().is_none() {
            unit.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(5, 0.0)));
        }
        // Settle the unit's body facing on the row's facing.
        let mut body = crate::sim::movement::FacingClass::new(facing, 0);
        body.snap(facing, frame);
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(transport)
            .unwrap() = body;
    }
    if input["dropped"] == true {
        sim.entities_mut_for_test().begin_bomb_fall(transport);
    }
    let attacker = sim
        .spawn_object("APC", "Foreign", 28, 28, 0, &rules)
        .expect("attacker");

    // The passengers board through the production Limbo, last first.
    let specs = input["passengers"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![Value::Object(Default::default())]);
    let mut passengers = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let owner = if spec["foreign"] == true {
            "Foreign"
        } else {
            "Americans"
        };
        let id = sim
            .spawn_object("E1", owner, 18 + index as u16, 12, 0, &rules)
            .expect("passenger");
        passengers.push(id);
    }
    for &id in passengers.iter().rev() {
        assert_eq!(
            sim.techno_limbo_with_rules(id, &rules),
            crate::sim::world::ConcealOutcome::Concealed
        );
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::boarded_for_test(
                transport,
                input["open_topped"] == true,
            ));
        sim.entities_mut_for_test()
            .get_mut(transport)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .board_forced_chain(&[(id, 1.0)]);
        if input["open_topped"] == true {
            assert!(sim.register_open_topped_passenger_for_test(id));
            // A target to drop: Assign_Target(NULL) is the only writer here.
            let stored = crate::sim::test_hooks::assign_target_stored_for_test(
                sim.entities(),
                sim.terrain_objects().objects(),
                id,
                Some(TargetKind::Entity(attacker)),
                None,
            );
            let mission = sim.entities().mission(id).unwrap();
            let mut attack_target = sim.entities().attack_target(id).unwrap();
            let (entity, passive_scan) = sim
                .entities_mut_for_test()
                .get_mut_with_passive_scan_for_test(id)
                .unwrap();
            crate::sim::test_hooks::represented_assign_target_admitted_for_test(
                entity,
                mission,
                &mut attack_target,
                passive_scan,
                Some(TargetKind::Entity(attacker)),
                stored,
                rules.ares_form(),
                rules.npatch_fixes(),
            );
            *sim.entities_mut_for_test()
                .attack_target_mut_for_test(id)
                .unwrap() = attack_target;
        }
    }

    // The standing infantry, each revealed in its spot.
    for spec in input["occupants"].as_array().into_iter().flatten() {
        let owner = if spec["foreign"] == true {
            "Foreign"
        } else {
            "Americans"
        };
        let spot = spec["spot"].as_u64().unwrap() as u8;
        let id = sim
            .construct_object_limbo_at_height(
                "E1",
                owner,
                x,
                y,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("occupant");
        sim.entities_mut_for_test()
            .get_mut(id)
            .unwrap()
            .set_sub_cell_for_test(Some(spot));
        let (dx, dy) = SPOT_OFFSETS[usize::from(spot)];
        let outcome = sim.try_reveal_entity_with_context_for_test(
            id,
            RevealRequest {
                position: RevealPosition::new(
                    x,
                    y,
                    0,
                    None,
                    SimFixed::from_num(dx),
                    SimFixed::from_num(dy),
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            UninitContext::new(&rules),
        );
        assert!(matches!(outcome, RevealOutcome::Revealed { .. }));
    }
    if input["team"] == true {
        crate::sim::team_script_vm::attach(&mut sim);
        let script = sim.interner_mut_for_test().intern("ESCAPE");
        sim.team_script_vm_mut()
            .vm_mut()
            .create_team(americans, script, vec![transport], 0);
    }
    // The oracle seeds the Scenario stream 31 and draws nothing before the
    // block.
    *sim.scenario_rng_mut_for_test() = SimRng::new(31);
    sim.clear_pending_delete_for_test();
    Scene {
        sim,
        rules,
        transport,
        passengers,
        attacker,
    }
}

fn house_index(sim: &Simulation, owner: Option<crate::sim::intern::InternedId>) -> i64 {
    match owner.map(|owner| sim.interner().resolve(owner).to_string()) {
        None => -1,
        Some(name) if name == "Americans" => 0,
        Some(name) if name == "Foreign" => 1,
        Some(other) => panic!("occupation owner {other}"),
    }
}

/// The rows whose escapees Unlimbo at the exact coordinate on a ramp: VERA
/// grounds them on the floor under their XY instead of the centre's Z.
const RAMP_EXACT: &[&str] = &[
    "ramp_off_centre",
    "ramp_2_off_centre",
    "corner_ramp_off_centre",
];

fn compare(row: &Value) {
    let input = &row["input"];
    let name = input["name"].as_str().unwrap();
    let native = &row["state"];
    let events = row["events"].as_array().unwrap();
    let Scene {
        mut sim,
        rules,
        transport,
        passengers,
        attacker,
    } = scene(input);
    // The oracle answers the Walk Process slot (`0x0075AC80`) as not moving.
    crate::sim::movement::answered_process::install();
    sim.release_dying_unit_passengers_for_test(
        &rules,
        None,
        transport,
        (input["attacker"] != false).then_some(attacker),
        input["ignore_defenses"] == true,
        input["selected"] == true,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let processed = crate::sim::movement::answered_process::finish();
    let expected_processed: Vec<u64> = events
        .iter()
        .filter(|event| event[0] == "process")
        .map(|event| passengers[event[1].as_u64().unwrap() as usize])
        .collect();
    assert_eq!(
        processed, expected_processed,
        "row {name}: Walk Process calls"
    );

    let context = format!("row {name}");
    let cargo = sim
        .entities()
        .get(transport)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap()
        .passengers()
        .to_vec();
    let head = cargo.first().map_or(Value::Null, |id| {
        passengers.iter().position(|p| p == id).into()
    });
    assert_eq!(
        serde_json::json!([cargo.len(), head]),
        native["cargo"],
        "{context}: cargo"
    );
    let rng = sim.scenario_rng().logical_state();
    assert_eq!(
        serde_json::json!([rng.index_a, rng.index_b]),
        native["random_indices"],
        "{context}: RNG cursors"
    );
    let (x, y) = input.get("cell").map_or((15, 15), cell);
    let key = RawCellKey::Real(x, y);
    let raw = sim.raw_cell_occupation();
    let occupation = serde_json::json!({
        "ground": raw.bits_at(key, MovementLayer::Ground),
        "deck": raw.bits_at(key, MovementLayer::Bridge),
        "owners": [
            house_index(&sim, raw.occupant_at_for_test(key, MovementLayer::Ground).1),
            house_index(&sim, raw.occupant_at_for_test(key, MovementLayer::Bridge).1),
        ],
    });
    assert_eq!(occupation, native["occupation"], "{context}: occupation");

    for (index, &id) in passengers.iter().enumerate() {
        let context = format!("{context}: passenger {index}");
        let expected = &native["passengers"][index];
        let of = |kind: &str| {
            events
                .iter()
                .find(|event| event[0] == kind && event[1] == index)
        };
        let killed = of("uninit").is_some();
        assert_eq!(
            sim.pending_delete().contains_object(&id),
            killed,
            "{context}: UnInit"
        );
        if killed {
            // RecordKill's source (`0x00702D40`, answered): the attacker's
            // house takes the credit, or nobody without an attacker.
            let record = of("record_kill").expect("a killed passenger records its kill");
            let credited =
                (record[2] == "attacker").then(|| sim.interner_mut_for_test().intern("Foreign"));
            assert_eq!(
                sim.entities().get(id).unwrap().killer_for_test(),
                credited,
                "{context}: kill credit"
            );
            continue;
        }
        let (entity, status) = sim.entities().get_with_status(id).unwrap();
        assert_eq!(
            u64::from(status.in_limbo()),
            expected["limbo"].as_u64().unwrap(),
            "{context}: limbo"
        );
        // Transporter (`+0x11C`) is cleared after a successful Unlimbo
        // (`0x007380FA`); the carrier relation ends with it.
        let aboard = entity.passenger_role().inside_transport_id() == Some(transport);
        assert_eq!(
            entity.passenger_role().transporter() == Some(transport),
            expected["transporter"] == "transport",
            "{context}: transporter"
        );
        assert_eq!(
            aboard,
            expected["transporter"] == "transport",
            "{context}: aboard"
        );
        if aboard {
            continue;
        }
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let mut want: Vec<i64> = expected["coord"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        if RAMP_EXACT.contains(&name) {
            want[2] = i64::from(
                crate::sim::test_hooks::ground_surface_z_at_for_test(
                    [want[0] as i32, want[1] as i32],
                    false,
                    sim.resolved_terrain(),
                    None,
                )
                .unwrap(),
            );
        }
        assert_eq!(
            vec![i64::from(coord.x), i64::from(coord.y), i64::from(coord.z)],
            want,
            "{context}: coordinate"
        );
        assert_eq!(
            u64::from(status.on_bridge()),
            expected["on_bridge"].as_u64().unwrap(),
            "{context}: OnBridge"
        );
        let unlimbo = of("unlimbo").expect("an escapee Unlimboes");
        assert_eq!(
            u64::from(
                sim.entities()
                    .body_facing(entity.stable_id())
                    .unwrap()
                    .destination()
                    >> 8
            ),
            unlimbo[3].as_u64().unwrap(),
            "{context}: Unlimbo facing"
        );
        let queued = sim
            .entities()
            .mission(entity.stable_id())
            .unwrap()
            .queued()
            .raw() as i64;
        let queued = if queued == MISSION_HUNT { queued } else { -1 };
        assert_eq!(
            queued,
            expected["queued"].as_i64().unwrap(),
            "{context}: queued mission"
        );
        let nav = match entity.navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
            None => Value::Null,
            Some(other) => panic!("{context}: NavCom {other:?}"),
        };
        assert_eq!(nav, expected["nav"], "{context}: NavCom");
        assert_eq!(
            sim.entities().is_selected(entity.stable_id()),
            of("select").is_some(),
            "{context}: selected"
        );
        if input["open_topped"] == true {
            assert_eq!(
                sim.entities()
                    .attack_target_of(entity.stable_id())
                    .is_none(),
                of("assign_target").is_some(),
                "{context}: target"
            );
        }
    }
    if input["gunner"] == true {
        assert_eq!(
            sim.entities()
                .get(transport)
                .unwrap()
                .current_weapon_number(),
            0,
            "{context}: the emptying pop hands the gunner's weapon back"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn passenger_escape_matches_the_original_rows() {
    let corpus = corpus();
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 40);
    let mut failures = Vec::new();
    for row in rows {
        let name = row["input"]["name"].as_str().unwrap().to_string();
        if let Err(cause) = std::panic::catch_unwind(|| compare(row)) {
            let message = cause
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| cause.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            failures.push(format!("{name}: {message}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// #2958: gamemd keeps a grounded `Crashable=` transport's passengers aboard
/// (this row natively leaves cargo at 2, which the corpus test above plays)
/// and its UnInit then kills them. NPatch's fixes and Fix Original Gameplay
/// Bugs let them out like any other transport's.
#[test]
fn a_grounded_crashable_transport_lets_its_passengers_out() {
    a_grounded_crashable_transport_lets_its_passengers_out_with(true, false);
}

#[test]
fn fix_original_bugs_a_grounded_crashable_transport_lets_its_passengers_out() {
    a_grounded_crashable_transport_lets_its_passengers_out_with(false, true);
}

/// Without either fix the grounded transport keeps both passengers aboard.
#[test]
fn a_grounded_crashable_transport_keeps_its_passengers_natively() {
    a_grounded_crashable_transport_lets_its_passengers_out_with(false, false);
}

fn a_grounded_crashable_transport_lets_its_passengers_out_with(npatch: bool, fix: bool) {
    let corpus = corpus();
    let row = corpus["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "crashable")
        .unwrap();
    let Scene {
        mut sim,
        mut rules,
        transport,
        passengers,
        attacker,
    } = scene(&row["input"]);
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    crate::sim::movement::answered_process::install();
    sim.release_dying_unit_passengers_for_test(
        &rules,
        None,
        transport,
        Some(attacker),
        false,
        false,
        &mut crate::sim::world::FrameEffects::default(),
    );
    crate::sim::movement::answered_process::finish();
    let cargo = sim
        .entities()
        .get(transport)
        .unwrap()
        .passenger_role()
        .cargo()
        .unwrap()
        .count();
    if !(npatch || fix) {
        assert_eq!(cargo, 2, "gamemd keeps both passengers aboard");
        return;
    }
    assert_eq!(cargo, 0, "both passengers left the cargo");
    for id in passengers {
        let (entity, status) = sim.entities().get_with_status(id).unwrap();
        assert!(!status.in_limbo(), "passenger {id} is on the map");
        assert_eq!(entity.passenger_role().transporter(), None);
        assert!(!sim.pending_delete().contains_object(&id));
    }
}

fn cell(v: &Value) -> (u16, u16) {
    (v[0].as_u64().unwrap() as u16, v[1].as_u64().unwrap() as u16)
}
