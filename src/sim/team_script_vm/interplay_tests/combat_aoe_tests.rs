//! Team-script tests moved from `sim/combat/combat_aoe/tests.rs`.

use crate::sim::team_script_vm::passes::TeamRosterVm;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::house_state::HouseState;
use crate::sim::intern::test_interner;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellListInsertion, OccupancyGrid};
use crate::sim::rng::SimRng;

#[test]
fn gsi_04_07_damage_nonfatal_infantry_scatter_precedes_fear() {
    #[derive(Debug)]
    struct Outcome {
        health: i32,
        fear: u16,
        destination: Option<(u16, u16)>,
        queued_mission: MissionId,
        rng_changed: bool,
        rng_indices: serde_json::Value,
        setter: serde_json::Value,
    }

    #[derive(Default)]
    struct ScatterFixture {
        doing: i32,
        animation: Option<crate::sim::animation::SequenceKind>,
        first_bridge: bool,
        all_bridges: bool,
        head: Option<crate::sim::components::DriveCoord>,
        outside: bool,
        entry_case: Option<serde_json::Value>,
    }

    fn run(
        mission: MissionType,
        attacker_present: bool,
        health: i32,
        fraidycat: bool,
        human_control: Option<bool>,
        team: bool,
        nav: bool,
    ) -> Outcome {
        run_fixture(
            mission,
            attacker_present,
            health,
            fraidycat,
            human_control,
            team,
            nav,
            ScatterFixture {
                doing: -1,
                ..Default::default()
            },
        )
    }

    fn run_fixture(
        mission: MissionType,
        attacker_present: bool,
        health: i32,
        fraidycat: bool,
        human_control: Option<bool>,
        team: bool,
        nav: bool,
        fixture: ScatterFixture,
    ) -> Outcome {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixture=1\n[InfantryTypes]\n0=E1\n\
             [VehicleTypes]\n0=ATTACKER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Warheads]\n0=WH\n\
             [IQ]\nScatter=99\n\
             [CombatDamage]\nPlayerScatter=no\nMaxDamage=10000\n\
             [Guard]\nScatter=yes\n[Enter]\nScatter=yes\n\
             [Attack]\nScatter=no\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nFraidycat={fraidycat}\n\
             Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
             MovementZone=Infantry\nSpeedType=Foot\n\
             [ATTACKER]\nStrength=100\nArmor=none\nOpenTopped=yes\n\
             [WH]\nCellSpread=0\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ));
        let mut rules = RuleSet::from_ini(&ini).expect("damage-scatter fixture");
        rules.general.blockage_path_delay_ticks = 22;
        let mut interner = test_interner();
        let attacker_house = interner.intern("AttackerHouse");
        let victim_house = interner.intern("VictimHouse");
        let attacker_type = interner.intern("ATTACKER");
        let victim_type = interner.intern("E1");
        let warhead_ref = interner.intern("WH");

        let mut entities = EntityStore::new();
        let mut attacker = GameEntity::test_default(1, "ATTACKER", "AttackerHouse", 3, 5);
        attacker.set_owner_for_test(attacker_house);
        attacker.set_type_ref_for_test(attacker_type);
        entities.insert(attacker);

        let mut victim = GameEntity::test_default(2, "E1", "VictimHouse", 5, 5);
        let mut staged_role: Option<crate::sim::passenger::PassengerRole> = None;
        victim.set_owner_for_test(victim_house);
        victim.set_type_ref_for_test(victim_type);
        victim.set_category_for_test(EntityCategory::Infantry);
        victim.mission_leaf = crate::sim::mission::leaf::MissionLeafState::for_entity_category(
            EntityCategory::Infantry,
        );
        victim
            .mission_leaf
            .set_infantry_doing_verified(fixture.doing)
            .unwrap();
        victim.set_sub_cell_for_test(Some(2));
        let mut victim_status = crate::sim::entity_store::HotStatus::default();
        victim_status.set_on_bridge_for_test(
            fixture
                .entry_case
                .as_ref()
                .and_then(|case| case["on_bridge"].as_bool())
                .unwrap_or(false),
        );
        victim.install_infantry_for_test(Some(crate::sim::infantry::InfantryRuntime::new()));
        if nav {
            victim
                .navigation
                .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(8, 8)));
        }
        victim.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::from_object_type(
                rules.object("E1").expect("E1 type"),
                0,
            ),
        );
        if let Some(head) = fixture.head {
            victim
                .locomotor
                .as_mut()
                .unwrap()
                .set_step_head_for_test(Some(head));
        }
        let snap_live_setter_facing = fixture
            .entry_case
            .as_ref()
            .is_some_and(|c| c["live_setter"] == true);
        if let Some(case) = fixture
            .entry_case
            .as_ref()
            .filter(|c| c["live_setter"] == true)
        {
            use crate::sim::components::{DriveCoord, FootPathQueue};
            use crate::sim::timer::CdTimer;
            victim
                .infantry_mut_for_test()
                .unwrap()
                .set_cell_entry_blocked_for_test(true);
            victim
                .navigation
                .set_nav_com_aux_for_test(Some(crate::sim::components::NavTargetRef::cell(1, 1)));
            victim
                .navigation
                .set_path_replay_for_test(FootPathQueue::for_test(
                    vec![2, 3, 4, 5],
                    0,
                    Some((9, 8)),
                ));
            let path = victim.navigation.path_runtime_mut_for_test();
            path.set_movement_timer_for_test(CdTimer::started(50, 5));
            path.set_blocked_timer_for_test(CdTimer::started(40, 6));
            path.set_path_blocked_for_test(true);
            path.set_retries_left_for_test(7);
            let loco = victim.locomotor.as_mut().unwrap();
            loco.set_powered_for_test(case["power_off"] != true);
            if let Some(head) = case["head"].as_array() {
                loco.set_step_head_for_test(Some(DriveCoord {
                    x: head[0].as_i64().unwrap() as i32 - 1280,
                    y: head[1].as_i64().unwrap() as i32 - 1280,
                    z: head[2].as_i64().unwrap() as i32,
                }));
            }
            if case["moving"] == true {
                loco.set_walk_destination_for_test(Some(DriveCoord {
                    x: 6528,
                    y: 1408,
                    z: 0,
                }));
            }
            victim
                .lift_mut()
                .set_swap_active_for_test(case["swap_active"] == true);
            if case["bunker"] == true {
                victim.bunker.set_bunker_link_for_test(
                    crate::sim::docking::bunker_link::BunkerLink::Installed(1),
                );
            }
            // BeingWarpedOut (`+0x270`) through a Temporal chain's
            // head, WarpingIn (`+0x271`) through the teleport's warp-in.
            if case["warp_out"] == true {
                victim.set_temporal_for_test(
                    &mut victim_status,
                    crate::sim::temporal::TemporalState::warped_by_for_test(99),
                );
            }
            if case["warp_in"] == true {
                use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
                victim.install_teleport_state_for_test(Some(TeleportState::for_test(
                    TeleportPhase::ChronoDelay,
                    8,
                    8,
                    3,
                )));
            }
            if case["open_transport"] == true {
                staged_role = Some(crate::sim::passenger::PassengerRole::inside_for_test(1, true));
            }
        }
        let victim_id = victim.stable_id();
        if let Some(role) = staged_role {
            entities.insert_with_passenger_role_for_test(victim, role);
        } else {
            entities.insert(victim);
        }
        entities.set_animation_for_test(
            victim_id,
            fixture.animation.map(crate::sim::animation::Animation::new),
        );
        *entities.status_mut_for_test(victim_id).unwrap() = victim_status;
        entities
            .health_mut_for_test(victim_id)
            .unwrap()
            .set_for_test(health);
        entities
            .mission_mut_for_test(victim_id)
            .unwrap()
            .apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(mission),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(0),
            });
        if snap_live_setter_facing {
            entities
                .body_facing_mut_for_test(victim_id)
                .unwrap()
                .snap(0x4000, 0);
        }

        let mut occupancy = OccupancyGrid::new();
        occupancy.add(
            5,
            5,
            2,
            MovementLayer::Ground,
            Some(2),
            CellListInsertion::PrependNonBuilding,
        );
        let cells = (0..10)
            .flat_map(|ry| {
                (0..10).map(move |rx| {
                    let mut cell = test_terrain_cell(rx, ry);
                    cell.speed_costs.foot = Some(crate::util::native_x87::NativeF32Bits::ONE);
                    cell
                })
            })
            .collect();
        let mut terrain = ResolvedTerrainGrid::from_cells(10, 10, cells);
        if fixture.first_bridge {
            terrain
                .cell_mut_for_test(6, 4)
                .unwrap()
                .bridge_facts
                .raw_flags = 0x100;
        }
        if fixture.all_bridges {
            for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                terrain
                    .cell_mut_for_test((5 + dx) as u16, (5 + dy) as u16)
                    .unwrap()
                    .bridge_facts
                    .raw_flags = 0x100;
            }
        }
        let mut raw = crate::sim::occupancy::RawCellOccupationGrid::new_for_test();
        if let Some(case) = fixture.entry_case.as_ref() {
            // Translate the native witness from (10,10) to this damage
            // receiver fixture's (5,5); source heading and neighbours agree.
            let xy = |v: &serde_json::Value| {
                (
                    (v[0].as_u64().unwrap() - 5) as u16,
                    (v[1].as_u64().unwrap() - 5) as u16,
                )
            };
            for cell in case["cells"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                let out = terrain.cell_mut_for_test(x, y).unwrap();
                out.level = cell[2].as_i64().unwrap() as u8;
                out.bridge_facts.raw_flags = cell[3].as_u64().unwrap() as u32;
            }
            for cell in case["slopes"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                terrain.cell_mut_for_test(x, y).unwrap().slope_type =
                    cell[2].as_u64().unwrap() as u8;
            }
            for cell in case["blocked_terrain"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                terrain.cell_mut_for_test(x, y).unwrap().speed_costs.foot =
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            }
            for cell in case["raw"].as_array().into_iter().flatten() {
                let (x, y) = xy(cell);
                raw.mark_ground(x, y, cell[2].as_u64().unwrap() as u8);
                raw.mark_deck(x, y, cell[3].as_u64().unwrap() as u8);
            }
        }
        let mut event = EntityDamageEvent::area(
            2,
            10,
            0,
            if attacker_present {
                1
            } else {
                crate::sim::combat::RAD_NO_ATTACKER
            },
            attacker_present.then_some(attacker_house),
            warhead_ref,
        );
        if fixture
            .entry_case
            .as_ref()
            .is_some_and(|c| c["warp_out"] == true || c["bunker"] == true)
        {
            // Ordinary damage is immune before Scatter in these states.
            // Explicit ignore-defenses input reaches the same production
            // receiver continuation so the native setter refusal is tested.
            event.set_ignore_defenses_for_test(true);
        }
        let mut world = crate::sim::world::Simulation::new();
        crate::sim::team_script_vm::attach(&mut world);
        *world.entities_mut_for_test() = entities;
        *world.occupancy_mut() = occupancy;
        *world.raw_cell_occupation_mut_for_test() = raw;
        *world.interner_mut_for_test() = interner;
        *world.resolved_terrain_mut_for_test() = Some(terrain);
        world.set_playfield_bounds_for_test(Some(
            crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(
                16, -16, -16, 64, 64,
            ),
        ));
        if fixture.outside {
            world.set_playfield_bounds_for_test(Some(
                crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(16, 0, 0, 1, 1),
            ));
        }
        world.session_mut_for_test().set_binary_frame_for_test(100);
        *world.main_rng_mut_for_test() = SimRng::new(7);
        *world.scenario_rng_mut_for_test() = SimRng::new(1);
        // Some(false) models campaign PlayerControl without IsHuman.
        world.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false),
        );
        let mut house = HouseState::new(victim_house, 0, None, human_control == Some(true), 0, 10);
        house.set_player_control_for_test(human_control.is_some());
        world.houses_mut_for_test().register(house);
        if team {
            let script = world.interner_mut_for_test().intern("ScatterFixture");
            world
                .team_script_vm_mut()
                .vm_mut()
                .create_team(victim_house, script, vec![2], 0);
        }
        let before_rng = world.scenario_rng().state();
        let mut receiver = crate::sim::combat::world_receiver::ReceiverRun::default();
        crate::sim::combat::world_receiver::commit_entities(
            &mut world,
            &mut receiver,
            std::slice::from_ref(&event),
            None,
            &rules,
            None,
            &mut Vec::new(),
        );
        let (victim, victim_hot) = world
            .entities()
            .get_with_hot(2)
            .expect("victim remains represented");
        Outcome {
            health: victim_hot.health().current(),
            fear: victim
                .infantry_for_test()
                .as_ref()
                .expect("Infantry runtime")
                .fear_level(),
            destination: victim
                .locomotor
                .as_ref()
                .and_then(|l| l.walk_destination_cell()),
            queued_mission: victim_hot.mission().queued(),
            rng_changed: world.scenario_rng().state() != before_rng,
            rng_indices: {
                let state = world.scenario_rng().logical_state();
                serde_json::json!([state.index_a, state.index_b])
            },
            setter: {
                let loco = victim.locomotor.as_ref().unwrap();
                let path = victim.navigation.path_runtime();
                let coord = |value: Option<crate::sim::components::DriveCoord>| {
                    value.map_or([0, 0, 0], |v| [v.x + 1280, v.y + 1280, v.z])
                };
                let nav = victim.navigation.nav_com().and_then(|target| match target {
                    crate::sim::components::NavTargetRef::Cell { rx, ry } => Some([rx + 5, ry + 5]),
                    _ => None,
                });
                serde_json::json!({
                    "nav": nav, "aux": if victim.navigation.nav_com_aux_for_test().is_none() { 0 } else { 123 },
                    "destination": coord(loco.walk_destination()), "head": coord(loco.step_head()),
                    "queue": victim.navigation.path_replay().directions().iter().map(|&v| if v == 255 { -1 } else { i32::from(v) }).collect::<Vec<_>>(),
                    "reference": victim.navigation.path_replay().reference_cell(),
                    "queued_mission": victim_hot.mission().queued().raw(),
                    "facing": u32::from(
                        world
                            .entities()
                            .body_facing(victim.stable_id())
                            .unwrap()
                            .destination()
                    ) * 65537,
                    "moving": u8::from(loco.walk_is_moving().unwrap()), "powered": u8::from(loco.is_powered()),
                    "blocked": u8::from(path.path_blocked()),
                    "movement_timer": [path.movement_timer().start_frame(), path.movement_timer().duration()],
                    "blocked_timer": [path.blocked_timer().start_frame(), path.blocked_timer().duration()],
                    "retries": path.retries_left(),
                    "entry_blocked": u8::from(victim.infantry_for_test().as_ref().unwrap().cell_entry_blocked()),
                })
            },
        }
    }

    // A human's Fraidycat in a Team: TechnoClass::ReceiveDamage's own
    // scatter tail refuses him (no PlayerScatter= or SCATTER,
    // `0x00702C8A..0x00702CBC`) and the Team report returns at once for an
    // unarmed head, so the source Scatter these witnesses execute is the
    // receiver's only one. The Team admits it (`0x0051D200`); a computer's
    // man would take the tail's null Scatter first.
    let run_scene = |fixture| {
        run_fixture(
            MissionType::Guard,
            true,
            125,
            true,
            Some(true),
            true,
            false,
            fixture,
        )
    };
    let fixture = || ScatterFixture {
        doing: -1,
        ..Default::default()
    };
    // These witnesses execute original Scatter51D0D0 and Infantry51BF90
    // together. Exercise the production damage receiver, including HP,
    // queue/destination writes and fear, with the same entry prestates.
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_scatter_entry.json",
    ))
    .unwrap();
    assert_eq!(corpus.as_array().unwrap().len(), 14);
    for row in corpus.as_array().unwrap() {
        let output = run_scene(ScatterFixture {
            entry_case: Some(row["input"].clone()),
            ..fixture()
        });
        let expected = row["destination"].as_array().map(|xy| {
            (
                (xy[0].as_u64().unwrap() - 5) as u16,
                (xy[1].as_u64().unwrap() - 5) as u16,
            )
        });
        assert_eq!(output.destination, expected, "{}", row["input"]);
        assert_eq!(
            output.rng_indices, row["random_indices"],
            "{}",
            row["input"]
        );
        assert_eq!(output.health, 115);
        assert_eq!(output.fear, 300);
        assert_eq!(
            output.queued_mission,
            expected.map_or(MissionId::NONE, |_| {
                MissionId::from_known(MissionType::Move)
            })
        );
    }
    let destinations: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/infantry_scatter_destination.json",
    ))
    .unwrap();
    assert_eq!(destinations.as_array().unwrap().len(), 18);
    for row in destinations.as_array().unwrap() {
        let mission = if row["input"]["mission"] == 7 {
            MissionType::Enter
        } else {
            MissionType::Guard
        };
        let output = run_fixture(
            mission,
            true,
            125,
            true,
            Some(true),
            true,
            false,
            ScatterFixture {
                entry_case: Some(row["input"].clone()),
                ..fixture()
            },
        );
        assert_eq!(output.setter, row["setter"], "{}", row["input"]);
        assert_eq!(
            output.rng_indices, row["random_indices"],
            "{}",
            row["input"]
        );
        assert_eq!((output.health, output.fear), (115, 300));
    }
    let displayed_death = run_scene(ScatterFixture {
        animation: Some(crate::sim::animation::SequenceKind::Die1),
        ..fixture()
    });
    assert_eq!(
        displayed_death.destination,
        Some((6, 4)),
        "display does not own Doing"
    );
    let refused_doing = run_scene(ScatterFixture {
        doing: 7,
        animation: Some(crate::sim::animation::SequenceKind::Stand),
        ..fixture()
    });
    assert_eq!(refused_doing.destination, None);
    assert!(!refused_doing.rng_changed);
    let later_preferred = run_scene(ScatterFixture {
        first_bridge: true,
        ..fixture()
    });
    assert_eq!(later_preferred.destination, Some((6, 5)));
    let fallback = run_scene(ScatterFixture {
        all_bridges: true,
        ..fixture()
    });
    assert_eq!(fallback.destination, Some((6, 4)));
    let from_head = run_scene(ScatterFixture {
        head: Some(crate::sim::components::DriveCoord {
            x: 7 * 256 + 128,
            y: 7 * 256 + 128,
            z: 0,
        }),
        ..fixture()
    });
    assert_eq!(
        from_head.destination,
        Some((8, 6)),
        "scan follows Foot head; heading follows physical source"
    );
    let outside = run_scene(ScatterFixture {
        outside: true,
        ..fixture()
    });
    assert_eq!(outside.destination, None);
    assert!(
        outside.rng_changed,
        "selection failure keeps the preceding native draw"
    );

    // Seed 1 yields RandomRanged(0,4)==1. With the attacker due west,
    // native base direction is E (2), so start=NE (1) and the first open
    // cell is (6,4). The Move/NavCom write is already visible when fear is
    // subsequently latched to 300 for Fraidycat (native518C7B).
    let guard = run(MissionType::Guard, true, 125, true, Some(true), true, false);
    assert_eq!(guard.health, 115);
    assert_eq!(guard.destination, Some((6, 4)));
    assert_eq!(
        guard.queued_mission,
        MissionId::from_known(MissionType::Move)
    );
    assert_eq!(guard.fear, 300);
    assert!(guard.rng_changed);

    // A human's man hit without a source takes neither Scatter; the
    // computer's tail Scatter is the production receiver test's.
    let null_attacker = run(
        MissionType::Guard,
        false,
        125,
        true,
        Some(true),
        false,
        false,
    );
    assert_eq!(null_attacker.destination, None);
    assert!(!null_attacker.rng_changed);

    let fatal = run(MissionType::Guard, true, 10, true, None, false, false);
    assert_eq!(fatal.health, 0);
    assert_eq!(fatal.destination, None);

    let attack_mission = run(MissionType::Attack, true, 125, true, None, false, false);
    assert_eq!(attack_mission.destination, None);
    assert!(!attack_mission.rng_changed);

    // Unforced damage must not make an ordinary combat infantryman flee,
    // even if an AI owns it or its human owner has a Team and NavCom.
    for control in [None, Some(true), Some(false)] {
        let soldier = run(MissionType::Guard, true, 125, false, control, true, true);
        assert_eq!(soldier.health, 115);
        assert_eq!(soldier.destination, None);
        assert!(!soldier.rng_changed, "{soldier:?}");
    }
    for control in [Some(true), Some(false)] {
        let moving_civilian = run(MissionType::Guard, true, 125, true, control, false, true);
        assert_eq!(moving_civilian.destination, None);
        assert!(
            !moving_civilian.rng_changed,
            "NavCom cannot substitute for Team"
        );
        let team_civilian = run(MissionType::Guard, true, 125, true, control, true, false);
        assert_eq!(team_civilian.destination, Some((6, 4)));
        assert!(team_civilian.rng_changed);
    }
}

fn test_terrain_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}
