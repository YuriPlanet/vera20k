use super::*;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::{FacingClass, locomotor::LocomotorState};
use crate::sim::world::owner_is_human;

fn no_rules() -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap()
}

fn mission_fixture(mission: MissionType) -> crate::sim::mission::MissionCom {
    let mut com = crate::sim::mission::MissionCom::default();
    com.apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
        current: MissionId::from_known(mission),
        queued: MissionId::NONE,
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
    });
    com
}

/// The cells a tank in the middle lane of a four-lane high bridge may be told to
/// scatter to, over the frames that pick among them. The lane at y 12 is the
/// side units cannot drive onto.
fn deck_scatter_cells(phobos: bool) -> std::collections::BTreeSet<(u16, u16)> {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=400\nArmor=heavy\nSpeed=7\nROT=5\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let tank = sim
        .spawn_object("MTNK", "Americans", 16, 11, 0, &rules)
        .unwrap();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    for (x, y) in (4..28).flat_map(|x| (9..=12).map(move |y| (x, y))) {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.bridge_facts.raw_flags = if y == 12 { 0x100 } else { 0x300 };
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_transition = y != 12;
        cell.bridge_deck_level = 4;
    }
    sim.set_input_delay_ticks(0);
    let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
    let _ = sim.advance_tick(&[], Some(&rules), Some(&grid), None, 33);
    sim.substrate
        .entities
        .status_mut_for_test(tank)
        .unwrap()
        .set_on_bridge_for_test(true);
    sim.substrate.raw_cell_occupation.mark_deck(16, 11, 0x20);
    (0..64)
        .filter_map(|frame| {
            scatter_nearby_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                frame,
                tank,
                &rules,
            )
        })
        .collect()
}

#[test]
fn a_unit_on_a_high_bridge_scatters_to_a_lane_it_can_drive_onto_with_phobos() {
    let original = deck_scatter_cells(false);
    assert!(original.iter().any(|cell| cell.1 == 12), "{original:?}");
    let phobos = deck_scatter_cells(true);
    assert!(!phobos.is_empty());
    assert!(phobos.iter().all(|cell| cell.1 != 12), "{phobos:?}");
}

/// The Unit receiver's refusals before its coordinate, with both flags set so
/// neither the mission's `Scatter=` nor a NavCom decides (the corpus leaves
/// them to the flags). A refusal draws no RNG and writes nothing.
#[test]
fn unit_refusals_match_native_and_leave_orders_and_rng_untouched() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_scatter_state.json",
    ))
    .unwrap();
    let rules = no_rules();
    let flags = ScatterFlags::new(true, true);
    let mut checked = 0;
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let mission =
            |key: &str, default| MissionId::from_raw(input[key].as_i64().unwrap_or(default) as i32);
        let frame = input["frame"].as_u64().unwrap_or(100) as u32;
        let now = frame.wrapping_add(input["elapsed"].as_u64().unwrap_or(0) as u32);
        let mut actor = GameEntity::test_default(1, "MTNK", "Allies", 5, 5);
        actor.set_category_for_test(EntityCategory::Unit);
        let mut actor_mission = crate::sim::mission::MissionCom::default();
        actor_mission.apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: mission("mission", 5),
            queued: mission("queued", -1),
            suspended: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
        actor.locomotor = Some(LocomotorState::for_test_kind(if flag("teleport") {
            LocomotorKind::Teleport
        } else {
            LocomotorKind::Drive
        }));
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .set_powered_for_test(!flag("power_off"));
        actor.set_unit_simple_deploy_for_test(
            flag("deployed"),
            flag("deploying"),
            flag("undeploying"),
        );
        if flag("nav") {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(8, 8)));
        }
        let mut facing = FacingClass::new(0, input["rot"].as_i64().unwrap_or(5) as i32);
        if flag("turn") {
            facing.set(0x4000, frame);
        }
        let admitted = unit_scatter_admitted(
            &StringInterner::new(),
            &actor,
            actor_mission,
            facing,
            flags,
            &rules,
            now,
        );
        assert_eq!(admitted, row["admitted"].as_bool().unwrap(), "{input}");
        if !admitted {
            // The production receiver, not only the predicate: a refusal
            // precedes the search, the setter and every write.
            let before = serde_json::to_value(&actor).unwrap();
            let mut sim = Simulation::new();
            sim.session.set_binary_frame_for_test(now);
            sim.substrate.entities.insert(actor);
            *sim.substrate.entities.mission_mut_for_test(1).unwrap() = actor_mission;
            *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = facing;
            let rng = sim.scenario_rng.state();
            sim.scatter(
                    1,
                    None,
                    flags,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert!(!sim.navigation_requests_bridges_for_test());
            assert_eq!(
                serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap(),
                before,
                "{input}"
            );
            assert_eq!(sim.scenario_rng.state(), rng, "{input}");
        }
        checked += 1;
    }
    assert_eq!(checked, 69);
}

#[test]
fn unit_checks_active_locomotor_and_body_rotation_not_stashed_slot_or_turret() {
    let rules = no_rules();
    let flags = ScatterFlags::new(true, true);
    let mut actor = GameEntity::test_default(1, "CMIN", "Allies", 5, 5);
    actor.set_category_for_test(EntityCategory::Unit);
    let actor_mission = mission_fixture(MissionType::Move);
    actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    assert!(!unit_scatter_admitted(
        &StringInterner::new(),
        &actor,
        actor_mission,
        FacingClass::default(),
        flags,
        &rules,
        100
    ));
    assert!(crate::sim::movement::locomotor_owner::begin_drive_for_teleporter(&mut actor, 100));
    actor
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(8, 8)));
    assert!(
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_head_to_for_test(Some(DriveCoord::cell(6, 5, 0)))
            ))
    );
    assert!(
        unit_scatter_admitted(
            &StringInterner::new(),
            &actor,
            actor_mission,
            FacingClass::default(),
            flags,
            &rules,
            100
        ),
        "no moving or turret gate, and no-kidding passes the NavCom"
    );
}

/// Stock skirmish gate values: `[CombatDamage] PlayerScatter=no`,
/// `[IQ] Scatter=2`.
fn stock_eligibility() -> ScatterEligibility {
    ScatterEligibility {
        phobos: false,
        player_scatter: false,
        iq_scatter: 2,
    }
}

#[test]
fn scatter_dispatch_gate_matches_the_native_disjunction() {
    let stock = stock_eligibility();
    let techno = |house_iq| {
        Some(ScatterTechno {
            has_scatter_ability: false,
            human_house: false,
            house_iq,
        })
    };
    // Nothing set: no dispatch.
    assert!(!scatter_dispatch_allowed(stock, false, false, techno(0)));
    // No-kidding (every locomotor blocked-cell caller) always dispatches.
    assert!(scatter_dispatch_allowed(stock, true, false, techno(0)));
    // An elite in the cell releases it.
    assert!(scatter_dispatch_allowed(stock, false, true, techno(0)));
    // An AI house at MaxIQLevels=5 clears [IQ] Scatter=2.
    assert!(scatter_dispatch_allowed(stock, false, false, techno(5)));
    // Exactly at the threshold: `IQ.Scatter <= house.IQ`.
    assert!(scatter_dispatch_allowed(stock, false, false, techno(2)));
    assert!(!scatter_dispatch_allowed(stock, false, false, techno(1)));
}

/// The original `Scatter_Objects` dispatch (tools/spatial_oracle/cell_scatter):
/// each row's Techno list through the production walk; a non-Techno, which VERA
/// never lists, through the gate's cell-wide terms alone.
#[test]
fn cell_scatter_dispatch_matches_original_execution() {
    use crate::rules::ini_parser::IniFile;
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/cell_scatter.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in corpus.as_array().unwrap() {
        let input = &row["input"];
        let objects = input["objects"].as_array().unwrap();
        let flag = |value: &serde_json::Value, key: &str, default: bool| {
            value[key].as_bool().unwrap_or(default)
        };
        let mut ini = format!(
            "[General]\nFixtureOnly=1\n[IQ]\nScatter={}\n[CombatDamage]\nPlayerScatter={}\n[VehicleTypes]\n",
            input["threshold"].as_i64().unwrap_or(2),
            flag(input, "player_scatter", false),
        );
        for (n, object) in objects.iter().enumerate() {
            ini.push_str(&format!("{n}=T{}\n", object["id"]));
        }
        for object in objects {
            let ability = |key| {
                if flag(object, key, false) {
                    "SCATTER"
                } else {
                    ""
                }
            };
            ini.push_str(&format!(
                "[T{}]\nVeteranAbilities={}\nEliteAbilities={}\n",
                object["id"],
                ability("veteran_scatter"),
                ability("elite_scatter"),
            ));
        }
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
        let mut interner = StringInterner::new();
        let mut entities = EntityStore::new();
        let mut houses = crate::sim::houses::Houses::default();
        let bridge = flag(input, "bridge", false);
        let mut technos = Vec::new();
        let mut others = Vec::new();
        for object in objects
            .iter()
            .filter(|object| flag(object, "bridge", false) == bridge)
        {
            let id = object["id"].as_u64().unwrap();
            if !flag(object, "techno", true) {
                others.push(id);
                continue;
            }
            let owner = interner.intern(&format!("H{id}"));
            let kind = interner.intern(&format!("T{id}"));
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                5,
                5,
                0,
                0,
                owner,
                crate::sim::combat::Health::new(100),
                kind,
                EntityCategory::Unit,
                0,
                5,
                true,
            );
            entity
                .veterancy
                .set_rank_for_test(object["rank"].as_u64().unwrap_or(0) as u16 * 100);
            let mut house = HouseState::new(owner, 0, None, true, 0, 10);
            house.set_current_iq_for_test(object["iq"].as_i64().unwrap_or(0) as i32);
            houses.register(house);
            entities.insert_pair((entity, hot));
            technos.push(id);
        }
        let expected: Vec<u64> = row["dispatch"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_u64().unwrap())
            .collect();
        let no_kidding = flag(input, "dispatch_all", false);
        let mut dispatched = technos.clone();
        retain_scatter_admitted(
            &mut dispatched,
            if no_kidding {
                CellScatter::Insist
            } else {
                CellScatter::Ask(crate::rules::rule_policy::RulePolicy::stock_multiplayer())
            },
            &rules,
            &entities,
            &houses,
            &interner,
        );
        let expected_technos: Vec<u64> = expected
            .iter()
            .copied()
            .filter(|id| technos.contains(id))
            .collect();
        assert_eq!(dispatched, expected_technos, "{}", input["name"]);
        let elite = technos
            .iter()
            .any(|&id| entities.get(id).unwrap().veterancy.rank() >= RANK_ELITE_U16);
        for id in others {
            assert_eq!(
                scatter_dispatch_allowed(
                    ScatterEligibility::from_rules(&rules),
                    no_kidding,
                    elite,
                    None
                ),
                expected.contains(&id),
                "{}",
                input["name"]
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 62);
}

/// The Unit null arm (tools/spatial_oracle/unit_null_scatter) executes
/// Foot+4C, the nearby-cell search from its cell and `SetDestination(cell,
/// 1)` for any answer but NullCell, with no draw, no queued mission and no
/// Process, whatever the flags that passed its gates. The production
/// receiver on a Drive unit spawned on land finds a cell; for the NullCell
/// row it stands on a map without a native Size, where the search answers
/// nothing, and nothing about it changes.
#[test]
fn unit_null_arm_matches_original_execution() {
    use crate::rules::ini_parser::IniFile;
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_null_scatter.json",
    ))
    .unwrap();
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=200\nSpeed=6\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut checked = 0;
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let found = !row["destination"].is_null();
        let calls = ["coordinate", "fnpc", "destination"];
        let calls = if found { &calls[..] } else { &calls[..2] };
        assert_eq!(row["events"], serde_json::json!(calls), "{input}");
        if found {
            assert_eq!(row["destination"], serde_json::json!([input["answer"], 1]));
        }
        assert_eq!(
            row["random_indices"][0], row["random_indices"][1],
            "{input}"
        );
        let flag = |i: usize| input["flags"][i].as_i64().unwrap_or(1) == 1;
        let flags = ScatterFlags::new(flag(0), flag(1));
        let mut sim = Simulation::new();
        let unit = if found {
            crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            let at = |i: usize| input["actor"][i].as_i64().unwrap_or(2688) as u16 / 256;
            sim.spawn_object("MTNK", "Americans", at(0), at(1), 0, &rules)
                .unwrap()
        } else {
            let mut actor = GameEntity::test_default(1, "MTNK", "Allies", 10, 10);
            actor.set_category_for_test(EntityCategory::Unit);
            actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
            sim.substrate.entities.insert(actor);
            *sim.substrate.entities.mission_mut_for_test(1).unwrap() =
                mission_fixture(MissionType::Guard);
            sim.interner = crate::sim::intern::test_interner();
            1
        };
        let nav = foot_navigation_coordinate(
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            unit,
        )
        .unwrap();
        assert_eq!(
            serde_json::json!([nav.x / 256, nav.y / 256]),
            row["fnpc_seed"]
        );
        let cell = scatter_nearby_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            unit,
            &rules,
        );
        assert_eq!(cell.is_some(), found, "{input}");
        let before = serde_json::to_value(sim.substrate.entities.get(unit).unwrap()).unwrap();
        let rng = sim.scenario_rng.state();
        sim.scatter(
                unit,
                None,
                flags,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(!sim.navigation_requests_bridges_for_test());
        let (unit, hot) = sim.substrate.entities.get_with_hot(unit).unwrap();
        match cell {
            Some((x, y)) => {
                assert_eq!(unit.navigation.nav_com(), Some(NavTargetRef::cell(x, y)));
                assert_eq!(hot.mission().queued(), MissionId::NONE, "{input}");
            }
            None => assert_eq!(serde_json::to_value(unit).unwrap(), before, "{input}"),
        }
        assert_eq!(sim.scenario_rng.state(), rng, "{input}");
        checked += 1;
    }
    assert_eq!(checked, 4);
}

/// `TechnoClass::ReceiveDamage`'s scatter tail on both retaliation arms
/// (tools/spatial_oracle/receive_damage_scatter): every executed row through
/// the production gate with the same class, owner, rank and Foot facts. An
/// admitted row is native's `Scatter(null, 1, 0)` call; a null locomotor
/// past the mission and tether gates is its E_POINTER call. Infantry rows
/// also take the production call: a refusal leaves the man and the Scenario
/// stream untouched, and an admitted stationary man's null arm spends its
/// draw (headless, it finds no cell).
#[test]
fn receive_damage_scatter_gates_match_original_execution() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/receive_damage_scatter.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let ability = |key: &str| if flag(key) { "SCATTER" } else { "" };
        let type_keys = format!(
            "VeteranAbilities={}\nEliteAbilities={}\n",
            ability("veteran_scatter"),
            ability("elite_scatter"),
        );
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[General]\nFixture=1\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n\
             [AircraftTypes]\n0=ORCA\n\
             [BuildingTypes]\n0=GAPOWR\n[E1]\n{type_keys}[MTNK]\n{type_keys}[ORCA]\n{type_keys}\
             [GAPOWR]\n[Guard]\nScatter={}\n[CombatDamage]\nPlayerScatter={}\n",
            input["mission_scatter"].as_bool().unwrap_or(true),
            flag("player_scatter"),
        )))
        .unwrap();
        let (type_name, category) = match input["kind"].as_str().unwrap_or("infantry") {
            "infantry" => ("E1", EntityCategory::Infantry),
            "unit" => ("MTNK", EntityCategory::Unit),
            "aircraft" => ("ORCA", EntityCategory::Aircraft),
            "building" => ("GAPOWR", EntityCategory::Structure),
            other => panic!("unknown receiver {other}"),
        };
        let mut actor =
            GameEntity::test_default_of_category(1, type_name, "Allies", 5, 5, category);
        actor
            .veterancy
            .set_rank_for_test(input["rank"].as_u64().unwrap_or(0) as u16 * 100);
        if !flag("null_locomotor") {
            let mut locomotor = LocomotorState::for_test_kind(LocomotorKind::Walk);
            locomotor.set_walk_destination(flag("moving").then(|| DriveCoord::cell(6, 5, 0)));
            actor.locomotor = Some(locomotor);
        }
        if flag("tether") {
            actor.seldom.tether.set_for_test(Some(9));
        }
        if flag("nav") {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(9, 9)));
        }
        let owner = actor.owner();
        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let mut house = HouseState::new(owner, 0, None, flag("human"), 0, 10);
        house.set_player_control_for_test(flag("player_control"));
        sim.houses.register(house);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                input["game_mode_nonzero"].as_bool().unwrap_or(true),
            ),
        );
        sim.substrate.entities.insert(actor);
        *sim.substrate.entities.mission_mut_for_test(1).unwrap() =
            mission_fixture(MissionType::Guard);
        if flag("target") {
            sim.substrate
                .entities
                .attack_target_mut_for_test(1)
                .unwrap()
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(9)));
        }
        let retaliation = match input["retaliation"].as_str().unwrap() {
            "accepted" => DamageRetaliation::Accepted,
            "refused" => DamageRetaliation::Refused,
            other => panic!("unknown retaliation {other}"),
        };
        let human = owner_is_human(&sim.session, &sim.houses, owner);
        let blocks_landing = sim.substrate.entities.flight_attitude(1).blocks_landing();
        let (actor_ref, hot) = sim.substrate.entities.get_with_hot(1).unwrap();
        let admitted = receive_damage_scatter_admitted(
            actor_ref,
            hot.mission(),
            hot.attack_target().target().is_some(),
            retaliation,
            human,
            &rules,
            &sim.interner,
            blocks_landing,
        );
        let scatter = row["scatter"].as_bool().unwrap();
        match row["stop"].as_str().unwrap() {
            "0x702c3f" => assert!(admitted.is_err(), "{input}"),
            _ => assert_eq!(admitted, Ok(scatter), "{input}"),
        }
        if scatter {
            let arguments = &row["arguments"];
            assert_eq!(arguments["coordinate_xyz"], serde_json::json!([0, 0, 0]));
            assert_eq!(
                (arguments["forced"] == 1, arguments["no_kidding"] == 1),
                (
                    RECEIVE_DAMAGE_SCATTER_FLAGS.forced,
                    RECEIVE_DAMAGE_SCATTER_FLAGS.no_kidding
                ),
            );
        }
        if category.is_infantry() && admitted.is_ok() {
            let before = serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap();
            let rng = sim.scenario_rng.state();
            receive_damage_scatter(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.session,
                &sim.houses,
                1,
                retaliation,
                &rules,
            )
            .unwrap();
            sim.apply_call_follow_ups(&rules, &mut crate::sim::world::FrameEffects::default());
            if !scatter {
                let after = serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap();
                assert_eq!(after, before, "{input}");
                assert_eq!(sim.scenario_rng.state(), rng, "{input}");
            } else if !flag("moving") {
                assert_ne!(sim.scenario_rng.state(), rng, "{input}");
            }
        }
        checked += 1;
    }
    assert_eq!(checked, 263);
}

/// The Unit coordinate arm (tools/spatial_oracle/unit_source_scatter): every
/// executed row through the production receiver on a Drive tank at (10, 10)
/// of a flat 32x32 map. Each candidate's `Can_Enter_Cell` answers the code
/// the original recorded for it (the live rows' codes come from the original
/// Unit73F0A0, which the unit_entry corpora pin); the gates, both Scenario
/// draws, the heading, the navigation seed, the walk and the queued Move with
/// its destination are VERA's own.
#[test]
fn unit_source_arm_matches_original_execution() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::TargetKind;
    use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_source_scatter.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in rows.as_array().unwrap() {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap_or(false);
        let coord = |key: &str, default: [i32; 3]| {
            input[key].as_array().map_or(default, |v| {
                std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
            })
        };
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=200\nSpeed=6\nSpeedType=Track\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [Guard]\nScatter={}\nParalyzed={}\n",
            input["mission_scatter"].as_bool().unwrap_or(true),
            flag("paralyzed"),
        )))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        for cell in input["cells"].as_array().into_iter().flatten() {
            let at = |i: usize| cell[i].as_u64().unwrap();
            let out = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(at(0) as u16, at(1) as u16)
                .unwrap();
            out.level = at(2) as u8;
            out.bridge_facts.raw_flags = at(3) as u32;
        }
        assert_eq!(coord("actor", [2688, 2688, 0]), [2688, 2688, 0]);
        let unit = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        *sim.substrate.entities.mission_mut_for_test(unit).unwrap() =
            mission_fixture(MissionType::Guard);
        if flag("unload_active") {
            let mut miner = crate::sim::miner::Miner::new(
                crate::sim::miner::MinerKind::War,
                &crate::sim::miner::MinerConfig::default(),
                0,
            );
            miner.set_unload_active_for_test(true);
            sim.substrate.install_miner_record(unit, miner);
        }
        let (actor, attack_target) = sim
            .substrate
            .entities
            .get_mut_with_attack_target(unit)
            .unwrap();
        if flag("nav") {
            actor
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(8, 8)));
        }
        if flag("target") {
            attack_target.set_for_test(Some(TargetKind::Cell(5, 5)));
        }
        let head = coord("head", [0, 0, 0]);
        if head != [0, 0, 0] {
            let head = DriveCoord {
                x: head[0],
                y: head[1],
                z: head[2],
            };
            assert!(
                actor
                    .locomotor
                    .as_mut()
                    .unwrap()
                    .install_drive_state_for_test(Some(
                        crate::sim::movement::DriveLocomotionRuntime::default()
                            .with_head_to_for_test(Some(head))
                    ))
            );
        }
        let nav_before = actor.navigation.nav_com();
        let actor_id = actor.stable_id();
        sim.substrate
            .entities
            .turret_rotation_latch_mut_for_test(actor_id)
            .unwrap()
            .set_for_test(flag("turret_latch"));
        sim.scenario_rng = crate::sim::rng::SimRng::new(input["seed"].as_u64().unwrap_or(1));
        let checks = row["checks"].as_array().unwrap();
        fresh_oracle_seam::install(
            checks
                .iter()
                .map(|c| c[3].as_u64().unwrap() as u8)
                .collect(),
            Vec::new(),
        );
        let [x, y, z] = coord("source", [1000, 2688, 0]);
        let flags = ScatterFlags::new(input["force"].as_bool().unwrap_or(true), flag("second"));
        sim.scatter(
                unit,
                Some(DriveCoord { x, y, z }),
                flags,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(!sim.navigation_requests_bridges_for_test());
        let (records, unused) = fresh_oracle_seam::finish();
        assert_eq!(unused, 0, "{input}");
        let expected: Vec<_> = checks
            .iter()
            .map(|c| FreshCallRecord::CanEnter {
                cell: (
                    c[0][0].as_i64().unwrap() as i16,
                    c[0][1].as_i64().unwrap() as i16,
                ),
                direction: c[1].as_i64().unwrap() as i32,
                height: c[2].as_i64().unwrap() as i32,
                code: c[3].as_u64().unwrap() as u8,
            })
            .collect();
        assert_eq!(records, expected, "candidate order: {input}");
        let (unit, hot) = sim.substrate.entities.get_with_hot(unit).unwrap();
        match row["destination"].as_array() {
            Some(cell) => {
                let at = |i: usize| cell[i].as_u64().unwrap() as u16;
                assert_eq!(
                    unit.navigation.nav_com(),
                    Some(NavTargetRef::cell(at(0), at(1))),
                    "{input}"
                );
                assert_eq!(
                    hot.mission().queued(),
                    MissionId::from_known(MissionType::Move),
                    "{input}"
                );
            }
            None => {
                assert_eq!(unit.navigation.nav_com(), nav_before, "{input}");
                assert_eq!(hot.mission().queued(), MissionId::NONE, "{input}");
            }
        }
        let state = sim.scenario_rng.logical_state();
        assert_eq!(
            serde_json::json!([state.index_a, state.index_b]),
            row["random_indices"],
            "{input}"
        );
        checked += 1;
    }
    assert_eq!(checked, 58);
}

#[test]
fn phobos_asks_each_occupant_of_a_scattered_cell() {
    let gate = |phobos, player_scatter| ScatterEligibility {
        phobos,
        player_scatter,
        iq_scatter: 2,
    };
    let techno = |has_scatter_ability, human_house, house_iq| {
        Some(ScatterTechno {
            has_scatter_ability,
            human_house,
            house_iq,
        })
    };
    let human = techno(false, true, 5);
    let computer = techno(false, false, 2);
    // (gate, no_kidding, elite in the cell, occupant, original, Phobos)
    for (player_scatter, no_kidding, elite, occupant, original, phobos) in [
        (false, false, true, human, true, false),
        (false, false, true, None, true, false),
        (false, false, false, human, true, false),
        (true, false, false, human, true, true),
        (false, false, false, computer, true, true),
        (false, false, true, techno(false, false, 1), true, false),
        (true, false, false, techno(false, false, 1), true, false),
        (false, false, false, techno(true, true, 0), true, true),
        (false, true, false, techno(false, true, 0), true, true),
        (false, false, false, techno(false, true, 0), false, false),
    ] {
        for (switch, expected) in [(false, original), (true, phobos)] {
            assert_eq!(
                scatter_dispatch_allowed(gate(switch, player_scatter), no_kidding, elite, occupant),
                expected,
                "{switch} {player_scatter} {no_kidding} {elite} {occupant:?}"
            );
        }
    }
}

/// Three soldiers in one cell with a rival's tank driving through it: which of
/// them were told to scatter. `ranks` gives each one's veterancy, `iq` their
/// house's.
fn told_to_scatter(phobos: bool, human: bool, iq: i32, kind: &str, ranks: [u16; 3]) -> [bool; 3] {
    use crate::sim::command::{Command, CommandEnvelope};

    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nFixtureOnly=1\n[IQ]\nScatter=2\nMaxIQLevels=5\n\
         [InfantryTypes]\n0=E1\n1=SEAL\n[VehicleTypes]\n0=MTNK\n\
         [E1]\nStrength=125\nArmor=none\nSpeed=4\nCrushable=yes\nTrainable=yes\n\
         VeteranAbilities=STRONGER,FIREPOWER\nEliteAbilities=SELF_HEAL\nMovementZone=Infantry\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [SEAL]\nStrength=125\nArmor=none\nSpeed=5\nCrushable=yes\nTrainable=yes\n\
         VeteranAbilities=STRONGER,SCATTER\nMovementZone=Infantry\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [MTNK]\nStrength=400\nArmor=heavy\nSpeed=7\nROT=5\nCrusher=yes\nMovementZone=Crusher\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    let mut sim = crate::sim::world::Simulation::with_seed(7);
    for (owner, human) in [("Americans", human), ("Russians", true)] {
        let owner = sim.interner.intern(owner);
        let mut house = HouseState::new(owner, 0, None, human, 0, 10);
        house.set_current_iq_for_test(iq);
        sim.houses.register(house);
    }
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let men = ranks.map(|rank| {
        let id = sim
            .spawn_object(kind, "Americans", 14, 10, 0, &rules)
            .unwrap();
        let man = sim.substrate.entities.get_mut(id).unwrap();
        man.veterancy.set_rank_for_test(rank);
        id
    });
    let tank = sim
        .spawn_object("MTNK", "Russians", 8, 10, 64, &rules)
        .unwrap();
    let owner = sim.substrate.entities.get(tank).unwrap().owner();
    let tick = sim.session.tick() + 1;
    sim.queue_command(CommandEnvelope::new(
        owner,
        tick,
        Command::Move {
            entity_id: tank,
            target_rx: 20,
            target_ry: 10,
        },
    ));
    let mut told = [false; 3];
    let mut passed = false;
    for _ in 0..400 {
        let commands = sim.take_due_commands();
        let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid).unwrap();
        let _ = sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        for (told, id) in told.iter_mut().zip(men) {
            *told |= sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|man| man.navigation.nav_com().is_some());
        }
        if sim.substrate.entities.get(tank).unwrap().position.rx() > 15 {
            passed = true;
            break;
        }
    }
    let tank = sim.substrate.entities.get(tank).unwrap();
    assert!(
        passed,
        "the tank drives through the cell: at ({}, {}) for {:?}",
        tank.position.rx(),
        tank.position.ry(),
        tank.navigation.nav_com()
    );
    told
}

/// PlayerControl is local to one machine in a network match, whose policy does
/// not count it.
#[test]
fn a_network_match_ignores_player_control_in_a_cells_scatter() {
    use crate::rules::rule_policy::RulePolicy;
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[IQ]\nScatter=2\n[InfantryTypes]\n0=E1\n[E1]\nStrength=125\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(true);
    let mut interner = crate::sim::intern::test_interner();
    let owner = interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, false, 0, 10);
    house.set_player_control_for_test(true);
    house.set_current_iq_for_test(5);
    let mut houses = crate::sim::houses::Houses::default();
    houses.register(house);
    let mut man = GameEntity::test_default(1, "E1", "Americans", 5, 5);
    man.set_owner_for_test(owner);
    for (policy, human) in [
        (RulePolicy::stock_campaign(), true),
        (RulePolicy::stock_multiplayer(), false),
    ] {
        let facts = ScatterTechno::from_entity(&man, &rules, &houses, policy, &interner);
        assert_eq!(facts.human_house, human);
    }
}

#[test]
fn an_elite_soldier_no_longer_moves_his_cell_out_of_a_tanks_way_with_phobos() {
    for phobos in [false, true] {
        // A human's house has IQ 0: only the elite moves the cell.
        assert_eq!(
            told_to_scatter(phobos, true, 0, "E1", [0, 0, 0]),
            [false; 3]
        );
        assert_eq!(
            told_to_scatter(phobos, true, 0, "E1", [0, 200, 0]),
            [!phobos; 3]
        );
        // With Phobos an IQ does not count for a human.
        assert_eq!(
            told_to_scatter(phobos, true, 5, "E1", [0, 0, 0]),
            [!phobos; 3]
        );
        // The ability moves its owner alone, either way.
        assert_eq!(
            told_to_scatter(phobos, true, 0, "SEAL", [0, 100, 0]),
            [false, true, false]
        );
        // A computer's soldiers go by its IQ.
        assert_eq!(
            told_to_scatter(phobos, false, 5, "E1", [0, 0, 0]),
            [true; 3]
        );
    }
}
