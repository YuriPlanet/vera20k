use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::house_state::HouseState;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
use crate::sim::world::SnapshotProcessState;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

fn infantry() -> GameEntity {
    let mut e = GameEntity::test_default(1, "E1", "Allies", 5, 5);
    e.set_category_for_test(EntityCategory::Infantry);
    e.mission_leaf =
        crate::sim::mission::leaf::MissionLeafState::for_entity_category(EntityCategory::Infantry);
    e
}

fn set_mission(sim: &mut Simulation, id: u64, mission: MissionType) {
    sim.substrate
        .entities
        .mission_mut_for_test(id)
        .unwrap()
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: MissionId::from_known(mission),
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}

fn sim_with(entity: GameEntity) -> Simulation {
    let mut sim = Simulation::new();
    sim.substrate.entities.insert(entity);
    sim.interner = crate::sim::intern::test_interner();
    sim
}

/// Event7's original GI receiver and RNG prefix. This deliberately has no
/// map: the admitted receiver ends at nearby-cell search after the original
/// jitter draw. Native immediate Process's later placement draw and movement
/// are outside this prefix comparison and belong to their existing owners.
#[test]
fn player_scatter_event_gates_and_rng_prefix_match_native_gi() {
    use crate::sim::command::Command;
    use crate::sim::rng::SimRng;

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let controls: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/player_scatter.json",
    ))
    .unwrap();
    let mut checked = 0;
    for row in controls["rows"].as_array().unwrap() {
        let native_rng = |state: &serde_json::Value| {
            let reference = state["rng"]["scenario"].as_str().unwrap();
            row["complete_rng_states"][reference]["bytes"]
                .as_str()
                .unwrap()
        };
        for boundary in row["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|boundary| {
                boundary["label"]
                    .as_str()
                    .unwrap()
                    .starts_with("delivered_original_Scatter_Event")
            })
        {
            let before = &boundary["before"];
            let actor = &before["actors"]["E1"];
            let mut man = infantry();
            man.mission_leaf
                .set_infantry_doing_verified(actor["doing"].as_i64().unwrap() as i32)
                .unwrap();
            man.seldom
                .tether
                .set_for_test((actor["tether"].as_u64().unwrap() != 0).then_some(9));
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
            loco.set_walk_destination(
                (actor["moving"].as_u64().unwrap() != 0).then(|| DriveCoord::cell(6, 5, 0)),
            );
            man.locomotor = Some(loco);
            let mut sim = sim_with(man);
            set_mission(&mut sim, 1, MissionType::Guard);
            let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(actor["alive"].as_u64().unwrap() != 0);
            status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(actor["limbo"].as_u64().unwrap() != 0);
            intern_rule_type_ids(&mut sim.interner, &retail.rules);
            sim.resolve_type_handles(&retail.rules);
            let owner = sim.interner.intern("Allies");
            sim.houses
                .register(HouseState::new(owner, 0, None, true, 0, 10));
            sim.scenario_rng = SimRng::from_native_state_hex_for_test(native_rng(before));
            let initial_rng = sim.scenario_rng.native_state_hex();
            let reached = sim.apply_command(
                "DifferentIssuer",
                &Command::Scatter { entity_id: 1 },
                Some(&retail.rules),
            );
            assert_eq!(
                reached,
                actor["tether"].as_u64().unwrap() == 0,
                "{}",
                row["name"]
            );
            let first = boundary["first_sequence"].as_u64().unwrap();
            let last = boundary["last_sequence"].as_u64().unwrap();
            let draw = row["ordered_calls"]
                .as_array()
                .unwrap()
                .iter()
                .find(|call| {
                    let sequence = call["sequence"].as_u64().unwrap();
                    (first..=last).contains(&sequence) && call["kind"] == "RNG_RandomRanged"
                });
            let expected = if let Some(draw) = draw {
                assert_eq!(draw["args"], serde_json::json!([0, 4]));
                assert_eq!(native_rng(&draw["before"]), initial_rng);
                native_rng(&draw["after"])
            } else {
                assert_eq!(native_rng(&boundary["after"]), initial_rng);
                &initial_rng
            };
            assert_eq!(
                sim.scenario_rng.native_state_hex(),
                expected,
                "{}: receiver prefix",
                row["name"]
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .mission_leaf
                    .as_infantry()
                    .unwrap()
                    .doing(),
                actor["doing"].as_i64().unwrap() as i32
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}

/// A soldier inside a building who is told to scatter turns toward the cell he
/// would walk to in a recording. He stays where he is.
#[test]
fn a_recorded_soldier_inside_turns_to_scatter() {
    for (recorded, inside, turns) in [
        (true, true, true),
        (false, true, false),
        (false, false, true),
    ] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=BIOR\n\
             [E1]\nStrength=125\nSpeed=4\nSize=1\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [BIOR]\nStrength=900\nPassengers=5\nInfantryAbsorb=yes\nSizeLimit=15\n",
        ))
        .unwrap();
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let reactor = sim
            .spawn_object("BIOR", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let man = sim
            .spawn_object("E1", "Americans", 12, 12, 0, &rules)
            .unwrap();
        if inside {
            assert!(crate::sim::passenger::board_passenger(
                &mut sim,
                &rules,
                man,
                reactor,
                crate::sim::passenger::BoardingArm::InfantryBuilding,
                None,
                &mut FrameEffects::default(),
            ));
            // He walked in, so the nearest free cell is outside.
            let place = &mut sim.substrate.entities.get_mut(man).unwrap().position;
            place.set_rx_for_test(20);
            place.set_ry_for_test(20);
        }
        assert_eq!(sim.substrate.entities.in_limbo(man), inside);
        let facing = |sim: &Simulation| {
            sim.substrate
                .entities
                .body_facing(man)
                .unwrap()
                .destination()
        };
        // Look away from every cell he could be sent to.
        sim.substrate
            .entities
            .body_facing_mut_for_test(man)
            .unwrap()
            .snap(0x1234, 0);
        let place = crate::sim::movement::ground_pose::position_world_coord;
        let before = place(&sim.substrate.entities.get(man).unwrap().position);
        sim.scatter(
            man,
            None,
            ScatterFlags::new(true, true),
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
        let what = format!("recorded {recorded}, inside {inside}");
        assert_eq!(facing(&sim) != 0x1234, turns, "{what}");
        assert_eq!(sim.substrate.entities.in_limbo(man), inside, "{what}");
        if inside {
            let after = place(&sim.substrate.entities.get(man).unwrap().position);
            assert_eq!(after, before, "{what}");
        }
    }
}

/// Original51AA40 asks active718080, then the physical Cell4834A0 before
/// its current-Attack/same-reference exception. An armed CLEG transaction
/// cannot approve that prefix without map inputs. No admission is executed
/// by this preview and the complete owned state/RNG must remain unchanged.
#[test]
fn armed_teleport_destination_requires_the_current_cell_inputs() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=CLEG\n[CLEG]\nSpeed=5\nMovementZone=Infantry\n\
         Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    let id = sim
        .construct_object_limbo_at_height(
            "CLEG",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    set_mission(&mut sim, id, MissionType::Guard);
    let (actor, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(id)
        .unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    assert!(
        actor.infantry.is_some(),
        "fixture must reach the Infantry setter"
    );
    actor.install_teleport_state_for_test(Some(TeleportState::for_test(
        TeleportPhase::Relocate,
        12,
        10,
        16,
    )));
    assert_eq!(super::super::motion_query::is_moving(actor), Some(true));
    let before = serde_json::to_value(&*actor).unwrap();
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(sim.map.resolved_terrain.is_none());
    assert!(
        !infantry_destination_inputs_available(
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            id,
            NavTargetRef::cell(13, 10),
            &rules,
            None,
        ),
        "armed Teleport must require its physical current Cell"
    );
    assert_eq!(
        serde_json::to_value(sim.substrate.entities.get(id).unwrap()).unwrap(),
        before
    );
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng
    );
}

/// The hut caller's `Scatter(NULL, 1, 1)` rows (tools/spatial_oracle/hut_scatter)
/// through the production receiver: its gates on the man each row describes,
/// then its one `RandomRanged(0, 4)` from the corpus seed. This fixture has
/// no map, so the receiver ends at the search; the native Scenario indices
/// pin the gate answer and the draw together.
#[test]
fn forced_gates_and_draw_match_original_hut_caller() {
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/hut_scatter.json",
    ))
    .unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 12);
    for row in &rows[..8] {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap();
        // The corpus runs a computer man on Guard with `PlayerScatter=` set.
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nFraidycat={}\n[Guard]\n\
             Scatter={}\n[CombatDamage]\nPlayerScatter=yes\n",
            flag("fraidycat"),
            flag("mission_scatter"),
        )))
        .unwrap();
        let mut man = infantry();
        man.mission_leaf
            .set_infantry_doing_verified(input["doing"].as_i64().unwrap() as i32)
            .unwrap();
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
        loco.set_walk_destination(flag("moving").then(|| DriveCoord::cell(6, 5, 0)));
        man.locomotor = Some(loco);
        let mut sim = sim_with(man);
        set_mission(&mut sim, 1, MissionType::Guard);
        if flag("attack") {
            sim.substrate
                .entities
                .attack_target_mut_for_test(1)
                .unwrap()
                .set_for_test(Some(crate::sim::combat::TargetKind::Entity(9)));
        }
        sim.scenario_rng = crate::sim::rng::SimRng::new(31);
        assert!(
            !sim.infantry_scatter_null(
                1,
                ScatterFlags::new(true, true),
                true,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default()
            )
            .unwrap()
        );
        let state = sim.scenario_rng.logical_state();
        assert_eq!(
            serde_json::json!([state.index_a, state.index_b]),
            row["output"]["random_indices"],
            "{row}"
        );
    }
}

/// Native rows from `0x0051D162` with the second argument 1, both first
/// arguments, through the production fact reads: Walk
/// (tools/infantry_scatter_oracle.py) and Jumpjet
/// (tools/spatial_oracle/jumpjet_scatter_gates.py) Is_Moving. Neither gate
/// draws RNG or writes the man.
#[test]
fn forced_no_kidding_gates_match_native_walk_and_jumpjet_rows() {
    let walk: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/infantry_scatter_oracle.json",
    ))
    .unwrap();
    let jumpjet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_scatter_gates.json",
    ))
    .unwrap();
    let mut checked = 0;
    for (rows, kind) in [
        (
            walk["scatter_gates"].as_array().unwrap(),
            LocomotorKind::Walk,
        ),
        (jumpjet.as_array().unwrap(), LocomotorKind::Jumpjet),
    ] {
        for row in rows {
            let flag = |key: &str| row[key].as_bool().unwrap();
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nFraidycat={}\n[Move]\nRate=.016\n\
                 [Sleep]\nScatter=no\n[CombatDamage]\nPlayerScatter={}\n",
                flag("fraidycat"),
                flag("global_scatter"),
            )))
            .unwrap();
            let mut man = infantry();
            let mut loco = LocomotorState::for_test_kind(kind);
            if let Some(state) = loco.jumpjet_runtime_mut() {
                *state = state
                    .clone()
                    .with_moving_for_test(flag("moving"))
                    .with_phase_for_test(2);
            } else {
                loco.set_walk_destination(flag("moving").then(|| DriveCoord::cell(6, 5, 0)));
            }
            man.locomotor = Some(loco);
            let before = serde_json::to_value(&man).unwrap();
            let mut sim = sim_with(man);
            set_mission(
                &mut sim,
                1,
                if flag("mission_scatter") {
                    MissionType::Move
                } else {
                    MissionType::Sleep
                },
            );
            if flag("has_target") {
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(1)
                    .unwrap()
                    .set_for_test(Some(crate::sim::combat::TargetKind::Entity(9)));
            }
            let rng = sim.scenario_rng.state();
            let flags = ScatterFlags::new(flag("first_bool"), flag("second_bool"));
            let admitted = sim
                .infantry_scatter_admitted_for_test(1, flags, &rules)
                .unwrap();
            assert_eq!(admitted, flag("gate_admitted"), "{row}");
            assert_eq!(sim.scenario_rng.state(), rng, "{row}");
            assert_eq!(
                serde_json::to_value(sim.substrate.entities.get(1).unwrap()).unwrap(),
                before,
                "{row}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 128);
}

/// Without both flags, a deploy-family Doing refuses a human owner's man at
/// once (`0x0051D115..0x0051D148`); a computer's man reaches the Doing table,
/// which admits Doing 28. Forced and no-kidding would take
/// `Do_Action(Undeploy)` (`0x0051D103`) instead.
#[test]
fn deploy_doing_head_refuses_a_human_owner_without_both_flags() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nFraidycat=yes\n",
    ))
    .unwrap();
    let doing = *DEPLOY_DOINGS.start() + 1;
    assert_eq!(
        crate::rules::infantry_sequence::scatter_allowed_by_doing(doing),
        Some(true)
    );
    for human in [false, true] {
        for flags in [
            ScatterFlags::new(false, false),
            ScatterFlags::new(true, false),
        ] {
            let mut man = infantry();
            man.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
            man.mission_leaf.set_infantry_doing_verified(doing).unwrap();
            let owner = man.owner();
            let mut sim = sim_with(man);
            sim.houses
                .register(HouseState::new(owner, 0, None, human, 0, 10));
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            let admitted = sim
                .infantry_scatter_admitted_for_test(1, flags, &rules)
                .unwrap();
            assert_eq!(admitted, !human, "human={human} flags={flags:?}");
        }
    }
}

/// A Scatter record from another player can name any Foot. When the Scatter
/// body fails on the actor it names (here: a type the rules do not define),
/// the order is refused, the same way on every peer, instead of panicking.
#[test]
fn scatter_order_whose_body_fails_is_refused() {
    let mut man = infantry();
    man.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    let mut sim = sim_with(man);
    let status = sim.substrate.entities.status_mut_for_test(1).unwrap();
    status.lifecycle_mut_for_test().set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let rng = sim.scenario_rng.native_state_hex();
    let applied = sim.apply_command(
        "Allies",
        &crate::sim::command::Command::Scatter { entity_id: 1 },
        None,
    );
    assert!(!applied);
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
}

/// A rifleman just dropped from a plane, 600 leptons over open ground, in a
/// match's setup, whose path searches are batched.
fn paratrooper(owner: &str) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nSpeed=4\nMovementZone=Infantry\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [Hunt]\nRetaliate=no\n[Warheads]\n0=SA\n[SA]\nVerses=100%\n",
    ))
    .unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.batch_path_searches();
    let id = sim
        .spawn_object("E1", owner, 16, 16, 64, &rules)
        .expect("spawns");
    sim.techno_limbo_with_rules(id, &rules);
    let effects = &mut FrameEffects::default();
    let landing = DriveCoord::cell(16, 16, 600);
    crate::sim::aircraft::drop_payload::spawn_parachuted(&mut sim, &rules, id, landing, 0, effects)
        .unwrap();
    let man = sim.substrate.entities.get_mut(id).unwrap();
    man.set_attached_anim_flag(true);
    assert!(man.is_falling_down());
    (sim, rules, id)
}

fn head_cell(sim: &Simulation, id: u64) -> Option<(u16, u16)> {
    let man = sim.substrate.entities.get(id).unwrap();
    super::super::foot_coordinate::stored_head(man)
        .map(|head| ((head.x / 256) as u16, (head.y / 256) as u16))
}

/// The cells whose ground infantry hold, with their infantry counts.
fn held_cells(sim: &Simulation) -> Vec<((u16, u16), i32)> {
    let raw = &sim.substrate.raw_cell_occupation;
    (0..32)
        .flat_map(|y| (0..32).map(move |x| (x, y)))
        .filter(|&(x, y)| raw.ground_bits(x, y) != 0)
        .map(|(x, y)| ((x, y), raw.ground_infantry_count(x, y).unwrap()))
        .collect()
}

/// Scatter's own Process (`0x0051D478` -> `0x0075AC80`) finds a falling man's
/// route and takes the step's head before it returns. The falling test
/// (`0x004DA826`) is in Foot AI, whose Process still leaves him alone.
#[test]
fn a_falling_mans_step_starts_inside_the_scatter_call() {
    let (mut sim, rules, id) = paratrooper("Americans");
    let effects = &mut FrameEffects::default();
    sim.infantry_scatter_destination(id, (17, 16), &rules, None, false, effects)
        .unwrap();
    let ctx = &mut crate::sim::world::ObjectAiCtx::default();
    sim.process_active_locomotor(id, &rules, ctx).unwrap();
    assert_eq!(head_cell(&sim, id), None, "Foot AI skips a falling man");
    assert_eq!(held_cells(&sim), [], "a falling man holds no ground");

    sim.infantry_scatter_destination(id, (17, 16), &rules, None, true, effects)
        .unwrap();
    assert_eq!(
        head_cell(&sim, id),
        Some((17, 16)),
        "Scatter starts his step"
    );
    assert_eq!(held_cells(&sim), [((17, 16), 1)]);
    let man = sim.substrate.entities.get(id).unwrap();
    assert_eq!((man.position.rx(), man.position.ry()), (16, 16));
    assert_eq!(sim.pending_path_search_actor_ids().next(), None);
}

/// `scatter` reaches a paratrooper in the air over a cell another man has
/// walked into: he falls straight down, moves off on the frame he lands and
/// ends his walk in a neighbouring cell. The place he holds from the Scatter
/// on is in a game saved and loaded meanwhile too, and his walk leaves none
/// behind. (Over a free cell Scatter's search gives him that cell.)
fn lands_walking(owner: &str, scatter: impl FnOnce(&mut Simulation, &RuleSet, u64)) {
    let (mut sim, rules, id) = paratrooper(owner);
    let below = (16, 16);
    sim.spawn_object("E1", owner, below.0, below.1, 64, &rules)
        .expect("the man below spawns");
    for _ in 0..5 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let man = |sim: &Simulation| {
        let man = sim.substrate.entities.get(id).unwrap();
        let at = super::super::foot_coordinate::current_coordinate(man);
        (man.is_falling_down(), (at.x, at.y))
    };
    let start = man(&sim).1;
    assert_eq!(held_cells(&sim), [(below, 1)]);
    scatter(&mut sim, &rules, id);
    let step = head_cell(&sim, id).expect("his step starts in the air");
    assert_ne!(step, below);
    let mut held = vec![(below, 1), (step, 1)];
    held.sort_by_key(|&((x, y), _)| (y, x));
    assert_eq!(held_cells(&sim), held);

    let terrain = sim.map.resolved_terrain.clone().unwrap();
    let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "falling", 0);
    let (loaded, _) = GameSnapshot::load(&bytes)
        .unwrap()
        .restore_player_world(
            SnapshotProcessState::Live(&sim),
            &rules,
            terrain,
            Default::default(),
            PlayerSaveCells::FixtureBaseline,
        )
        .unwrap();
    assert!(man(&loaded).0);
    assert_eq!(held_cells(&loaded), held, "after a load");

    let mut frames = 0;
    while man(&sim).0 {
        assert_eq!(man(&sim).1, start, "he falls straight down");
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        frames += 1;
        assert!(frames < 300, "the fall must end");
    }
    assert_ne!(man(&sim).1, start, "he lands walking");
    for _ in 0..100 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let landed = sim.substrate.entities.get(id).unwrap();
    assert_eq!(landed.navigation.nav_com(), None);
    assert_eq!((landed.position.rx(), landed.position.ry()), step);
    assert_eq!(held_cells(&sim), held);
}

/// The player's Scatter key.
#[test]
fn a_scattered_paratrooper_lands_walking() {
    lands_walking("Americans", |sim, rules, id| {
        let order = crate::sim::command::Command::Scatter { entity_id: id };
        assert!(sim.apply_command("Americans", &order, Some(rules)));
    });
}

/// `TechnoClass::ReceiveDamage` scatters a computer player's idle man with no
/// source coordinate (`0x00702CFE..0x00702D0B`), falling or not.
#[test]
fn a_computer_paratrooper_hit_in_the_air_lands_walking() {
    lands_walking("Russians", |sim, rules, id| {
        let warhead = sim.interner.intern("SA");
        let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            1,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        sim.commit_direct_damage_receiver(rules, None, hit, &mut FrameEffects::default());
    });
}
