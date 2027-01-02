//! UnitClass's BalloonHover arms, Approach_Target's (0x00741599) and
//! Assign_Destination's (0x00741983), replayed against the original's rows in
//! tools/spatial_oracle/balloon_hover.json.
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_approach::approach_unit_head;
use crate::sim::movement::foot_approach::balloon_hover_approach;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::track_path::balloon_hover_keeps_nav_com;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;
use serde_json::Value;

const ACTOR: u64 = 1;
const TARGET: u64 = 2;
const OTHER: u64 = 3;

fn unit(id: u64, name: &str, cell: (u16, u16), sub: (i32, i32)) -> GameEntity {
    let mut unit = GameEntity::test_default(id, name, "Americans", cell.0, cell.1);
    unit.set_category_for_test(EntityCategory::Unit);
    unit.position.set_sub_x_for_test(SimFixed::from_num(sub.0));
    unit.position.set_sub_y_for_test(SimFixed::from_num(sub.1));
    unit
}

/// The row's Target: the Target Unit or the Cell `target_cell`.
fn target(input: &Value) -> TargetKind {
    match input["target_cell"].as_array() {
        Some(cell) => TargetKind::Cell(
            cell[0].as_u64().unwrap() as u16,
            cell[1].as_u64().unwrap() as u16,
        ),
        None => TargetKind::Entity(TARGET),
    }
}

/// The oracle's Unit at (2688, 2688), its Target Unit at `target_at` or
/// (3388, 2388) and the other object at (1788, 3088); the NavCom Cell is
/// (11, 10). The oracle answers SelectWeapon with an `approach` row's slot,
/// so the Unit carries that slot's weapon in both of its slots, and VERA's
/// selection answers it whichever slot it picks (its weapons carry a
/// warhead, which VERA's selection needs and GetWeapon does not read).
fn world(input: &Value, facing: u16) -> (Simulation, RuleSet) {
    let balloon = if input["balloon"] == false {
        "no"
    } else {
        "yes"
    };
    let weapon = input["slot"]
        .as_u64()
        .and_then(
            |slot| match input["weapons"][slot as usize].as_str().unwrap() {
                "vertical" => Some("Drop"),
                "level" => Some("Level"),
                "no_projectile" => Some("Bare"),
                _ => None,
            },
        )
        .map_or(String::new(), |weapon| {
            format!("Primary={weapon}\nSecondary={weapon}\n")
        });
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=KIROV\n1=TANK\n[KIROV]\nBalloonHover={balloon}\n{weapon}[TANK]\n\
         [Drop]\nProjectile=Bomb\nWarhead=HE\n[Level]\nProjectile=Shot\nWarhead=HE\n\
         [Bare]\nWarhead=HE\n[Bomb]\nVertical=yes\n[Shot]\nROT=0\n[HE]\nCellSpread=0\n"
    )))
    .unwrap();
    let mut actor = unit(ACTOR, "KIROV", (10, 10), (128, 128));
    let target = target(input);
    actor
        .navigation
        .set_nav_com_for_test(match input["nav"].as_str().unwrap_or("none") {
            "none" => None,
            "target" => Some(NavTargetRef::from(target)),
            "other" => Some(NavTargetRef::object(OTHER)),
            _ => Some(NavTargetRef::cell(11, 10)),
        });
    let mut sim = Simulation::new();
    sim.substrate.entities.insert(actor);
    sim.substrate
        .entities
        .mission_mut_for_test(ACTOR)
        .unwrap()
        .apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(input["mission"].as_i64().unwrap_or(1) as i32),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(input["queued"].as_i64().unwrap_or(-1) as i32),
            movement_bypass_latch: 1,
            handler_state: 3,
            mission_start_frame: 7,
            ai_counter: 11,
            dispatch_timer: MissionDispatchTimer::from_raw(13, 19),
        });
    if input["target"] != false {
        sim.substrate
            .entities
            .attack_target_mut_for_test(ACTOR)
            .unwrap()
            .set_for_test(Some(target));
    }
    *sim.substrate
        .entities
        .body_facing_mut_for_test(ACTOR)
        .unwrap() = FacingClass::new(facing, 0);
    let at = input["target_at"].as_array().map_or([3388, 2388], |at| {
        [0, 1].map(|i| at[i].as_i64().unwrap() as i32)
    });
    sim.substrate.entities.insert(unit(
        TARGET,
        "TANK",
        ((at[0] / 256) as u16, (at[1] / 256) as u16),
        (at[0] % 256, at[1] % 256),
    ));
    sim.substrate
        .entities
        .insert(unit(OTHER, "TANK", (6, 12), (252, 16)));
    for id in [ACTOR, TARGET, OTHER] {
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
    }
    sim.interner = crate::sim::intern::test_interner();
    sim.session.set_binary_frame_for_test(100);
    let first = match input["nav"].as_str().unwrap_or("none") {
        "cell_target" => Some(TARGET),
        "cell_other" => Some(OTHER),
        _ => None,
    };
    if let Some(first) = first {
        sim.substrate.occupancy.add(
            11,
            10,
            first,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
    }
    (sim, rules)
}

/// Approach_Target 0x007414E0 against the `approach` rows. For a type
/// without `Crusher=` the owner and the NavCom change nothing; a type without
/// `BalloonHover=` asks nothing here; a balloon takes its Target, a Unit or a
/// Cell, only when the selected weapon's projectile is `Vertical=`.
#[test]
fn balloon_approach_arm_matches_the_original() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/balloon_hover.json",
    ))
    .unwrap();
    let rows = native["approach"].as_array().unwrap();
    assert_eq!(rows.len(), 133);
    let mut returned = 0;
    for row in rows {
        let input = &row["input"];
        // Every Foot mission calls Approach with a Target (Mission_Attack's
        // 0x004D4E66).
        if input["target"] == false {
            continue;
        }
        let (mut sim, rules) = world(input, 0);
        let answer = balloon_hover_approach(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            None,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            ACTOR,
            &rules,
        );
        assert_eq!(answer.is_some(), row["path"] == "returned", "{input}");
        if let Some(destination) = answer {
            assert_eq!(destination, NavTargetRef::from(target(input)), "{input}");
            returned += 1;
        }
        // The missions pass no-move 0: then, and only then, the Target becomes
        // the destination with 1.
        if input["flag"] == 0 {
            let assigned = row["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|call| *call == serde_json::json!(["assign_destination", true, 1]));
            let headed = approach_unit_head(
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                Some(&sim.substrate.occupancy),
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                None,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                ACTOR,
                &rules,
            );
            sim.apply_call_follow_ups_for_test(&rules);
            assert_eq!(headed, assigned, "{input}");
            if assigned {
                let actor = sim.substrate.entities.get(ACTOR).unwrap();
                assert_eq!(actor.navigation.nav_com(), answer, "{input}");
            }
        }
    }
    assert_eq!(returned, 18);
}

#[test]
#[ignore = "slow; CI runs it"]
fn balloon_null_destination_arm_matches_the_original() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/balloon_hover.json",
    ))
    .unwrap();
    let rows = native["null"].as_array().unwrap();
    assert_eq!(rows.len(), 498);
    let mut kept = 0;
    for row in rows {
        let input = &row["input"];
        let (mut sim, rules) = world(input, row["facing"].as_u64().unwrap() as u16);
        let before = sim
            .substrate
            .entities
            .get(ACTOR)
            .unwrap()
            .navigation
            .nav_com();
        // Direction_To (0x005F3DB0) on the two coordinates (vt+0x48), a
        // Cell's its centre.
        let actor = sim.substrate.entities.get(ACTOR).unwrap();
        assert_eq!(
            super::turret::facing_toward_target(
                actor,
                &target(input),
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref()
            ),
            Some(row["direction"].as_u64().unwrap() as u16),
            "{input}"
        );
        let keeps = balloon_hover_keeps_nav_com(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            ACTOR,
            &rules,
        );
        assert_eq!(keeps, row["path"] == "kept", "{input}");
        kept += usize::from(keeps);
        let (actor, hot) = sim.substrate.entities.get_with_hot(ACTOR).unwrap();
        assert_eq!(actor.navigation.nav_com(), before, "{input}");
        let mission = hot.mission();
        let timer = mission.dispatch_timer();
        let fields = [
            ("0xac", mission.current().raw() as i64),
            ("0xb4", mission.queued().raw() as i64),
            ("0xb8", i64::from(mission.movement_bypass_latch())),
            ("0xbc", i64::from(mission.handler_state())),
            ("0xc0", i64::from(mission.mission_start_frame())),
            ("0xc4", i64::from(mission.ai_counter())),
            ("0xc8", i64::from(timer.start_frame())),
            ("0xd0", i64::from(timer.delay())),
        ];
        for (offset, value) in fields {
            assert_eq!(
                row["mission"][offset].as_i64().unwrap(),
                value,
                "{offset} {input}"
            );
        }
    }
    assert_eq!(kept, 281);
}

/// Event IDLE (Stop) calls the NULL destination and Target twice for a
/// `BalloonHover=` type (`0x004C75FE..0x004C7624`). The first call keeps the
/// NavCom that leads to the Target and puts the Kirov on Attack; the second,
/// once the Target is gone, clears it. A type without BalloonHover clears it
/// on the first and keeps its mission.
#[test]
fn stop_clears_an_attacking_balloons_destination() {
    for balloon in [true, false] {
        let input = serde_json::json!({
            "balloon": balloon, "nav": "target", "mission": 5, "queued": -1,
        });
        let (mut sim, rules) = world(&input, 0);
        let actor = sim.substrate.entities.get(ACTOR).unwrap();
        let direction = super::turret::facing_toward_target(
            actor,
            &TargetKind::Entity(TARGET),
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
        )
        .unwrap();
        *sim.substrate
            .entities
            .body_facing_mut_for_test(ACTOR)
            .unwrap() = FacingClass::new(direction, 0);

        assert!(sim.apply_command(
            "Americans",
            &crate::sim::command::Command::Stop { entity_id: ACTOR },
            Some(&rules)
        ));
        let (actor, hot) = sim.substrate.entities.get_with_hot(ACTOR).unwrap();
        assert_eq!(actor.navigation.nav_com(), None, "balloon {balloon}");
        assert!(hot.attack_target().target().is_none());
        let attack = MissionId::from_known(crate::sim::mission::MissionType::Attack);
        let guard = MissionId::from_known(crate::sim::mission::MissionType::Guard);
        assert_eq!(
            hot.mission().current(),
            if balloon { attack } else { guard }
        );
    }
}

fn bombing_rules(foundation: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=KIROV\n[BuildingTypes]\n0=PLANT\n\
             [KIROV]\nStrength=2000\nArmor=medium\nSight=8\nSpeed=5\nPrimary=Drop\n\
             BalloonHover=yes\nConsideredAircraft=yes\nSpeedType=Hover\nMovementZone=Fly\n\
             JumpjetSpeed=5\nJumpjetClimb=6\nJumpJetAccel=10\nJumpJetTurnRate=2\n\
             JumpjetHeight=750\nJumpjetNoWobbles=yes\n\
             Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
             [PLANT]\nStrength=30000\nArmor=wood\n\
             [Drop]\nDamage=10\nROF=50\nRange=1.5\nCellRangefinding=yes\nOmniFire=yes\n\
             Speed=20\nProjectile=Bomb\nWarhead=HE\n\
             [Bomb]\nArm=10\nAcceleration=1\nVertical=yes\nDetonationAltitude=20000\n\
             [HE]\nCellSpread=2\nPercentAtMax=.5\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ),
        &IniFile::from_str(&format!("[PLANT]\nFoundation={foundation}\n[KIROV]\n")),
    )
    .unwrap()
}

fn attack_plant<const N: usize>(
    rules: &RuleSet,
    seed: u64,
    starts: [(u16, u16); N],
) -> (Simulation, u64, [u64; N]) {
    use crate::sim::command::{Command, CommandEnvelope};
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, seed);
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.set_input_delay_ticks(0);
    sim.session.set_binary_frame_for_test(1);
    let plant = sim
        .spawn_object("PLANT", "Russians", 16, 16, 0, rules)
        .unwrap();
    let owner = sim.interner.intern("Americans");
    let bombers = starts.map(|(x, y)| {
        let id = sim
            .spawn_object("KIROV", "Americans", x, y, 64, rules)
            .unwrap();
        let tick = sim.session.tick() + 1;
        sim.queue_command(CommandEnvelope::new(
            owner,
            tick,
            Command::Attack {
                attacker_id: id,
                target_id: plant,
            },
        ));
        id
    });

    (sim, plant, bombers)
}

/// With original pathfinding, a second Kirov heading for a 2x2 building
/// turns off to a random neighbour of the cell it came in over, before
/// the final snap onto the corner the four foundation cells share.
#[test]
fn a_second_kirov_over_a_building_turns_off_on_the_side_it_came_from() {
    use crate::sim::movement::ground_pose::position_world_coord;

    let mut rules = bombing_rules("2x2");
    rules.general.astar_corridor = false;
    const CORNER: (i32, i32) = (17 * 256, 17 * 256);
    for seed in 0..8 {
        let (mut sim, _, [first, second]) = attack_plant(&rules, seed, [(13, 14), (11, 13)]);
        let at = |sim: &Simulation, id| {
            let coord = position_world_coord(&sim.substrate.entities.get(id).unwrap().position);
            (coord.x, coord.y)
        };
        let mut turned_off = 0;
        for frame in 0..900 {
            let before = at(&sim, second);
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            // Arrival snaps the last 20 leptons, after one more ordinary step:
            // a frame that began within that step of a cell edge does not
            // tell which cell the snap was made from.
            let clear_of_edges = [before.0 - CORNER.0, before.1 - CORNER.1]
                .iter()
                .all(|off| off.abs() > 8);
            if at(&sim, second) != CORNER || !clear_of_edges {
                continue;
            }
            assert_eq!(at(&sim, first), CORNER, "the first holds the centre");
            let Some(NavTargetRef::Cell { rx, ry }) = sim
                .substrate
                .entities
                .get(second)
                .unwrap()
                .navigation
                .nav_com()
            else {
                panic!("seed {seed} frame {frame}: no neighbour cell");
            };
            let from = (before.0 / 256, before.1 / 256);
            let step = (i32::from(rx) - from.0, i32::from(ry) - from.1);
            assert!(
                step != (0, 0) && step.0.abs() <= 1 && step.1.abs() <= 1,
                "seed {seed} frame {frame}: from {from:?} to ({rx},{ry})"
            );
            turned_off += 1;
        }
        assert!(turned_off >= 1, "seed {seed}: {turned_off}");
    }
}

/// The first bomber claims the centre. The others need their own stable
/// drop points, including when only splash can reach a one-cell building.
#[test]
fn kirovs_hold_distinct_positions_and_keep_bombing_a_shared_building() {
    use crate::sim::movement::ground_pose::position_world_xy;

    for foundation in ["4x4", "5x3", "2x2", "1x1"] {
        let rules = bombing_rules(foundation);
        assert!(rules.general.astar_corridor);
        let (mut sim, plant, bombers) = attack_plant(&rules, 1, [(13, 14), (11, 13), (20, 12)]);
        let mut held = None;
        let mut drops = [const { std::collections::BTreeSet::new() }; 3];
        let mut health_before = None;
        for frame in 0..900 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            if frame < 700 {
                continue;
            }
            let entities = &sim.substrate.entities;
            health_before.get_or_insert(entities.health(plant).unwrap().current());
            let positions = bombers.map(|id| {
                assert_eq!(
                    entities.attack_target_of(id),
                    Some(TargetKind::Entity(plant))
                );
                let at = position_world_xy(&entities.get(id).unwrap().position);
                let (x, y) = ((at[0] / 256) as u16, (at[1] / 256) as u16);
                assert_eq!(
                    sim.substrate.air_slots.holder(x, y),
                    Some(id),
                    "{foundation} frame {frame}"
                );
                if foundation != "1x1" {
                    assert_eq!(
                        sim.substrate.occupancy.first_building_on_layer(
                            x,
                            y,
                            MovementLayer::Ground
                        ),
                        Some(plant)
                    );
                }
                at
            });
            assert_eq!(
                *held.get_or_insert(positions),
                positions,
                "{foundation} frame {frame}"
            );
            for (&shot, bomb) in sim.projectiles.iter() {
                if let Some(i) = bombers.iter().position(|&id| id == bomb.source_id()) {
                    drops[i].insert(shot);
                }
            }
        }
        assert!(
            drops.iter().all(|shots| shots.len() >= 2),
            "{foundation}: {drops:?}"
        );
        let health = sim.substrate.entities.health(plant).unwrap().current();
        assert!(
            health > 0 && health < health_before.unwrap(),
            "{foundation}: {health}"
        );
    }
}
