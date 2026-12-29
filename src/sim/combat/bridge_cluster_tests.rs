//! Joined ordinary Bullet -> Apply_area_damage -> bridge -> cluster coverage.
//! Native vectors execute 468D80/4690B0/489280 and the original Scenario RNG;
//! only bridge driver results and rendering calls are supplied at the boundary.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::components::DriveCoord;
use crate::sim::projectile::ProjectileDetonationReason;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn corpus() -> Vec<Value> {
    serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/bridge_cluster_order.json",
    ))
    .unwrap()
}

fn rules(input: &Value) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=SHOOTER\n\
         [SHOOTER]\nStrength=100\nPrimary=SHOT\n\
         [SHOT]\nDamage={}\nProjectile=SHELL\nWarhead=WH\n\
         [SHELL]\nArcing=yes\nCluster={}\n\
         [WH]\nCellSpread=0\nWall={}\nMaxDebris=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        input["damage"].as_i64().unwrap(),
        input["cluster"].as_i64().unwrap(),
        if input["wall"].as_bool().unwrap() {
            "yes"
        } else {
            "no"
        },
    )))
    .unwrap()
}

fn world(rules: &RuleSet, input: &Value) -> Simulation {
    let cells = (0..64)
        .flat_map(|y| {
            (0..64).map(move |x| {
                let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
                cell.level = input["level"].as_i64().unwrap() as u8;
                cell.final_tile_index = -1;
                cell
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(64, 64, cells);
    let anchor = terrain.native_cell_identity((9, 20));
    // The oracle supplies false at the bridge driver boundary. Use the live
    // driver's no-transition state here, without a test hook or bridge mutation.
    // The wooden fallback has no anchor span and likewise returns no change.
    // This fixture compares admission/continuation, not valid bridge topology.
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(64, 64);
    let anchor_overlay = overlays.cell_mut_for_test(9, 20);
    anchor_overlay.overlay_id = Some(input["anchor_overlay"].as_u64().unwrap() as u16);
    anchor_overlay.overlay_data = 255;
    for y in 17..24 {
        for x in 7..14 {
            if (x, y) == (10, 20) || (input["bridge_patch"].as_bool().unwrap() && (x, y) != (9, 20))
            {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32;
                cell.bridge_facts.native_anchor = Some(anchor);
            }
        }
    }
    let bridges = BridgeRuntimeState::from_resolved_terrain(
        &terrain,
        input["destroyable"].as_bool().unwrap(),
        input["strength"].as_i64().unwrap() as i32,
    );
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.install_resolved_terrain_for_new_map(terrain);
    sim.map.bridge_state = Some(bridges);
    sim.map.overlay_grid = Some(overlays);
    sim.session
        .set_no_damage_for_test(input["no_damage"].as_bool().unwrap());
    sim
}

fn detonation(sim: &mut Simulation, input: &Value) -> ProjectileDetonation {
    ProjectileDetonation {
        projectile_id: 1,
        source_id: RAD_NO_ATTACKER,
        target: ProjectileTarget::Cell { rx: 10, ry: 20 },
        impact: ProjectileCoord::new(2688, 5248, input["impact_z"].as_i64().unwrap() as i32),
        payload: ProjectilePayload::new(
            input["damage"].as_i64().unwrap() as i32,
            sim.interner.intern("WH"),
            Some(sim.interner.intern("SHELL")),
            false,
        )
        .with_installed_weapon(Some(sim.interner.intern("SHOT"))),
        reason: ProjectileDetonationReason::ReachedTarget,
    }
}

#[test]
fn ordinary_bridge_continuation_precedes_cluster_rng_like_native() {
    for row in corpus() {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let rules = rules(input);
        let mut sim = world(&rules, input);
        let mut shot = detonation(&mut sim, input);
        // This production seam starts at the resolved detonation coordinate.
        // Cell impact-ladder vectors separately cover the preceding 468D80 arm.
        if let Some(first) = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["kind"] == "detonate")
        {
            let coord = first["coord"].as_array().unwrap();
            shot.impact = ProjectileCoord::new(
                coord[0].as_i64().unwrap() as i32,
                coord[1].as_i64().unwrap() as i32,
                coord[2].as_i64().unwrap() as i32,
            );
        }
        let mut run = world_receiver::ReceiverRun::default();
        let commit = world_receiver::commit_projectiles(&mut sim, &mut run, &[shot], &rules, None);
        run.finish();
        assert!(!commit.effects.bridge_state_changed, "{name}");
        assert!(commit.effects.explosion_effects.is_empty(), "{name}");
        let dirty: Vec<_> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "driver_false")
            .map(|event| {
                (
                    event["coord"][0].as_u64().unwrap() as u16,
                    event["coord"][1].as_u64().unwrap() as u16,
                )
            })
            .collect();
        assert_eq!(sim.dirty_cells.tactical_for_test(), dirty, "{name}");
        let rng = sim.scenario_rng.logical_view();
        assert_eq!(
            serde_json::json!([rng.index_a, rng.index_b]),
            row["rng_indices"],
            "{name}"
        );
        let next: Vec<_> = (0..4).map(|_| sim.scenario_rng.next_u32()).collect();
        assert_eq!(serde_json::json!(next), row["next_rng"], "{name}");
    }
}

#[test]
fn nested_death_bridge_continuation_finishes_before_parent_area_returns() {
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/bridge_nested_draws.json",
    ))
    .unwrap();
    let mut input = corpus()
        .into_iter()
        .find(|row| row["input"]["name"] == "s1_strength_65536")
        .unwrap()["input"]
        .clone();
    input["seed"] = native["seed"].clone();
    let draws = native["draws"].as_array().unwrap();
    assert!(draws[0].as_i64().unwrap() < 29_000);
    assert!(draws[1].as_i64().unwrap() >= 29_000);

    // Control-flow evidence: 489280 dispatches each receiver synchronously;
    // 70266D -> 70D690 -> 4690B0 recursively enters the death weapon's area.
    // The inner bridge tail must finish before the parent's 489E87 tail.
    // This is a Rust nested-receiver regression using original scalar RNG
    // goldens, not an executable comparison of the full native death chain.
    for (outer_damage, expected_dirty) in [(29_000, vec![]), (31_000, vec![(10, 20)])] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=OUTER\n1=INNER\n\
             [OUTER]\nStrength=100\nArmor=heavy\nExplodes=yes\nDeathWeapon=OuterBlast\n\
             [INNER]\nStrength=100\nArmor=heavy\nExplodes=yes\nDeathWeapon=InnerBlast\n\
             [OuterBlast]\nDamage={outer_damage}\nWarhead=WH\n\
             [InnerBlast]\nDamage=-1\nWarhead=WH\n\
             [WH]\nCellSpread=0\nWall=yes\nMaxDebris=0\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .unwrap();
        let mut sim = world(&rules, &input);
        let mut units = Vec::new();
        for name in ["OUTER", "INNER"] {
            let id = sim
                .construct_object_limbo_at_height(
                    name,
                    "Americans",
                    10,
                    20,
                    0,
                    6,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            // Both objects are in the deck list at the identical coordinate,
            // so OUTER's zero-spread death blast includes only the live INNER.
            {
                let (actor, status) = sim
                    .substrate
                    .entities
                    .get_mut_with_status_for_test(id)
                    .unwrap();
                actor.position.put_location(DriveCoord {
                    x: 2688,
                    y: 5248,
                    z: 624,
                });
                actor.position.set_z_for_test(6);
                status.set_on_bridge_for_test(true);
            }
            sim.reveal_entity_with_rules(id, &rules);
            assert!(sim.substrate.entities.status(id).unwrap().cell_marked());
            units.push(id);
        }
        sim.scenario_rng = SimRng::new(native["seed"].as_u64().unwrap());
        sim.dirty_cells.clear_tactical_for_test();
        let warhead = sim.interner.intern("WH");
        let hit = EntityDamageEvent::area(units[0], 100, 0, RAD_NO_ATTACKER, None, warhead);
        let mut run = world_receiver::ReceiverRun::default();
        let effects = world_receiver::commit_area(
            &mut sim,
            &mut run,
            &[combat_aoe::AreaDamageReceiver::Entity(hit)],
            &rules,
            None,
            &mut Vec::new(),
        );
        assert_eq!(run.handled_deaths, units, "both recursive receivers ran");
        run.finish();
        assert!(!effects.bridge_state_changed);
        // INNER's signed -1 packet still draws first and cannot pass. OUTER
        // then compares the second native result:29000 fails,31000 succeeds.
        assert_eq!(
            sim.dirty_cells.tactical_for_test(),
            expected_dirty,
            "{outer_damage}"
        );
        let rng = sim.scenario_rng.logical_view();
        assert_eq!(
            serde_json::json!([rng.index_a, rng.index_b]),
            native["rng_indices"],
            "{outer_damage}"
        );
        let next: Vec<_> = (0..4).map(|_| sim.scenario_rng.next_u32()).collect();
        assert_eq!(
            serde_json::json!(next),
            native["next_rng"],
            "{outer_damage}"
        );
    }
}

/// One bomb against a tank on a high bridge and a tank below it. The original
/// hurts and rocks one of them; Phobos reaches both.
#[test]
fn a_wide_blast_hurts_and_rocks_tanks_on_and_under_a_bridge_with_phobos() {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS as DECK;

    let input = serde_json::json!({
        "anchor_overlay": 24, "bridge_patch": true, "damage": 100, "destroyable": false,
        "flags": BRIDGE_FLAG_STRUCTURAL, "impact_z": 0, "level": 0, "no_damage": false,
        "seed": 1, "strength": 1500,
    });
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=SHOT\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [SHOT]\nDamage=100\nProjectile=SHELL\nWarhead=WH\n[SHELL]\nArcing=yes\n\
         [WH]\nCellSpread=3\nPercentAtMax=.5\nRocker=yes\nMaxDebris=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    rules.supply_loaded_voxel_for_test("TANK");
    for (phobos, impact_z, hurt) in [
        (false, 0, [true, false]),
        (false, DECK, [false, true]),
        (true, 0, [true, true]),
        (true, DECK, [true, true]),
    ] {
        rules.set_phobos_for_test(phobos);
        let mut sim = world(&rules, &input);
        let mut shot = detonation(&mut sim, &input);
        shot.impact.z = impact_z;
        // Neither stands on the impact itself, where a blast rocks nothing.
        let [below, above] = [(10, 21, 0), (11, 20, DECK)].map(|(x, y, z)| {
            let id = sim
                .spawn_object("TANK", "Americans", x, y, 0, &rules)
                .expect("tank");
            sim.remove_entity_occupancy(id);
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(id)
                .unwrap();
            let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            status.set_on_bridge_for_test(z != 0);
            entity.position.set_z_for_test((z / 104) as u8);
            entity.position.put_location(DriveCoord { z, ..at });
            assert!(sim.mark_entity_put(id, crate::sim::world::UninitContext::new(&rules)));
            id
        });

        let mut run = world_receiver::ReceiverRun::default();
        world_receiver::commit_projectiles(&mut sim, &mut run, &[shot], &rules, None);
        run.finish();
        let entities = &sim.substrate.entities;
        let health = |id| entities.get_with_core(id).unwrap().1.health().current();
        let harmed = [below, above].map(|id| health(id) < 300);
        let rocked = [below, above].map(|id| entities.rocking(id).is_some());
        assert_eq!(harmed, hurt, "damage, phobos={phobos} z={impact_z}");
        assert_eq!(rocked, hurt, "rocking, phobos={phobos} z={impact_z}");
    }
}

/// A shell bursts at a Rocketeer that is leaving the ground. It is airborne
/// and still in its cell's list, so the original hurts it twice. Phobos
/// (`0x489710`) hurts it once, but not the older one that a recording's client
/// ships. A burst on the ground looks at the cell alone.
#[test]
fn a_blast_hurts_a_rocketeer_taking_off_once_with_phobos() {
    use crate::rules::cncnet_client::CncnetClient::{self, V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=ROCK\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [ROCK]\nStrength=300\nArmor=none\nSpeed=9\nMovementZone=Fly\nSpeedType=Hover\n\
         JumpJet=yes\nJumpjetSpeed=30\nJumpjetClimb=20\nJumpjetAccel=10\nJumpjetTurnRate=10\n\
         JumpjetHeight=500\nJumpjetNoWobbles=yes\nPrimary=SHOT\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n\
         [SHOT]\nDamage=100\nProjectile=SHELL\nWarhead=WH\n[SHELL]\nArcing=yes\n\
         [WH]\nCellSpread=1\nPercentAtMax=1\nMaxDebris=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let cases: [(bool, Option<CncnetClient>, i32, i32); 7] = [
        (false, None, 120, 200),
        (true, None, 120, 100),
        (true, Some(V9_5_3), 120, 200),
        (true, Some(V9_5_4), 120, 200),
        (false, None, 0, 100),
        (true, None, 0, 100),
        (true, Some(V9_5_4), 0, 100),
    ];
    for (phobos, client, impact_z, lost) in cases {
        rules.set_phobos_for_test(phobos);
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("ROCK", "Americans", 10, 20, 0, &rules)
            .unwrap();
        sim.queue_command(crate::sim::command::CommandEnvelope::new(
            sim.interner.get("Americans").unwrap(),
            sim.session.tick(),
            crate::sim::command::Command::Move {
                entity_id: id,
                target_rx: 16,
                target_ry: 20,
            },
        ));
        for _ in 0..8 {
            let due = sim.take_due_commands();
            sim.advance_tick(&due, Some(&rules), None, None, 67);
        }
        let at = {
            let rocketeer = sim.substrate.entities.get(id).unwrap();
            crate::sim::movement::ground_pose::position_world_coord(&rocketeer.position)
        };
        assert_eq!(at.z, 120, "it is leaving the ground");
        let shot = ProjectileDetonation {
            projectile_id: 1,
            source_id: RAD_NO_ATTACKER,
            target: ProjectileTarget::Cell { rx: 10, ry: 20 },
            impact: ProjectileCoord::new(at.x, at.y, impact_z),
            payload: ProjectilePayload::new(
                100,
                sim.interner.intern("WH"),
                Some(sim.interner.intern("SHELL")),
                false,
            )
            .with_installed_weapon(Some(sim.interner.intern("SHOT"))),
            reason: ProjectileDetonationReason::ReachedTarget,
        };
        let mut run = world_receiver::ReceiverRun::default();
        world_receiver::commit_projectiles(&mut sim, &mut run, &[shot], &rules, None);
        run.finish();
        let (_, core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert_eq!(
            300 - core.health().current(),
            lost,
            "phobos={phobos} {client:?} z={impact_z}"
        );
    }
}
