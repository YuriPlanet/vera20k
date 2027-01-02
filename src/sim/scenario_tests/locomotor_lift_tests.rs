//! Rust regressions for the Magnetron's lift through the production frame on
//! retail rules (the local `ini/`; skipped without it), and for the state it
//! keeps. They check VERA's composition of the native bodies cited in
//! `locomotor_lift`, `jumpjet_flight` and `world::crash`; no native execution
//! backs them.

use crate::sim::locomotor_lift::LocomotorShotTarget;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::{FrameEffects, Simulation};

fn retail_rules() -> Option<RuleSet> {
    Some(crate::rules::retail_ini_fixture::retail_battle_rules()?.rules)
}

/// The flat arena: `Americans` (human) field the Magnetron, `Russians`
/// (computer) the tanks.
fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x1269);
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, rules);
    sim.resolve_type_handles(rules);
    let grid = path_grid_snapshot(&sim.test_parts().map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object(kind, owner, rx, ry, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn entity(sim: &Simulation, id: u64) -> &GameEntity {
    sim.test_parts().substrate.entities.get(id).expect("live object")
}

fn order(sim: &mut Simulation, house: &str, command: Command) {
    let owner = sim.test_parts_mut().interner.get(house).unwrap();
    let tick = sim.test_parts_mut().session.tick();
    sim.queue_command(CommandEnvelope::new(owner, tick + 1, command));
}

/// Runs the production frame until `done` holds, for at most `frames`
/// frames; answers whether it held.
fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    frames: u32,
    mut done: impl FnMut(&Simulation) -> bool,
) -> bool {
    for _ in 0..frames {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
        if done(sim) {
            return true;
        }
    }
    false
}

/// Runs until the held tank is well up.
fn climb(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid, tank: u64) {
    assert!(
        run_until(sim, rules, grid, 200, |sim| {
            crate::sim::movement::air_movement::current_fly_height(
                entity(sim, tank),
                sim.test_parts().substrate.entities.on_bridge(tank),
                sim.test_parts().map.resolved_terrain.as_ref(),
            ) > 200
        }),
        "the tank climbs"
    );
}

/// Orders the Magnetron away: its own non-null destination lets go
/// (`0x004D9509`).
fn move_away(sim: &mut Simulation, magnetron: u64) {
    order(
        sim,
        "Americans",
        Command::Move {
            entity_id: magnetron,
            target_rx: 4,
            target_ry: 16,
        },
    );
}

/// Lethal damage through the production receiver, as a weapon deals it.
fn kill(sim: &mut Simulation, rules: &RuleSet, victim: u64, attacker: u64) {
    let health = sim.entities().health(victim).unwrap().current();
    let warhead = sim.test_parts_mut().interner.intern(&rules.bridge_warheads.crush_name);
    sim.commit_noncombat_aoe_receivers(
        rules,
        None,
        &[crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                victim,
                health,
                0,
                attacker,
                None,
                warhead,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
        )],
        &mut FrameEffects::default(),
    );
}

/// A Magnetron ordered to attack a tank lifts it: no damage, a Jumpjet over
/// its Drive and both links (Imbue `0x00710000`).
fn lift(rules: &RuleSet) -> (Simulation, PathGrid, u64, u64) {
    let (mut sim, grid) = arena(rules);
    let magnetron = spawn(&mut sim, rules, "TELE", "Americans", 10, 16);
    let tank = spawn(&mut sim, rules, "MTNK", "Russians", 16, 16);
    let health = sim.entities().health(tank).unwrap().current();
    order(
        &mut sim,
        "Americans",
        Command::Attack {
            attacker_id: magnetron,
            target_id: tank,
        },
    );
    assert!(
        run_until(&mut sim, rules, &grid, 120, |sim| {
            entity(sim, tank).lift().swap_active()
        }),
        "the beam lifts the tank"
    );
    let held = entity(&sim, tank);
    assert_eq!(held.lift().source(), Some(magnetron));
    assert_eq!(entity(&sim, magnetron).lift().target(), Some(tank));
    assert_eq!(sim.entities().health(tank).unwrap().current(), health, "the beam deals no damage");
    let locomotor = held.locomotor.as_ref().unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Jumpjet);
    assert!(locomotor.piggyback().is_some(), "the Drive is suspended");
    (sim, grid, magnetron, tank)
}

fn pull_sensor_ship_across_cell(
    runtime: &mut crate::sim::runtime::SimRuntime,
    magnetron: u64,
    ship: u64,
) -> (u16, u16) {
    let held = entity(&runtime.simulation, ship);
    let origin = (held.position.rx(), held.position.ry());
    let attack = CommandEnvelope::new(
        entity(&runtime.simulation, magnetron).owner(),
        runtime.simulation.test_parts().session.tick() + 1,
        Command::Attack {
            attacker_id: magnetron,
            target_id: ship,
        },
    );
    for frame in 0..400 {
        runtime
            .advance_frame_for_tooling(
                if frame == 0 {
                    std::slice::from_ref(&attack)
                } else {
                    &[]
                },
                crate::headless_scenario::SIM_TICK_MS,
            )
            .expect("ordinary Magnetron/Destroyer frame");
        let sim = &runtime.simulation;
        let held = entity(sim, ship);
        let at = (held.position.rx(), held.position.ry());
        if held.lift().source() == Some(magnetron)
            && at != origin
            && crate::sim::movement::air_movement::is_high_flying(
                held,
                sim.test_parts().substrate.entities.status(ship).unwrap_or_default(),
                sim.test_parts().map.resolved_terrain.as_ref(),
                Some((&runtime.resources.rules, &sim.test_parts().interner)),
            )
        {
            let active = held.locomotor.as_ref().unwrap();
            assert_eq!(active.active_kind(), LocomotorKind::Jumpjet);
            assert_eq!(
                active.piggyback().as_ref().unwrap().active_kind(),
                LocomotorKind::Ship
            );
            return at;
        }
    }
    panic!(
        "the real beam must lift and pull the ship: {:?}",
        (
            entity(&runtime.simulation, ship).position,
            *entity(&runtime.simulation, ship).lift()
        )
    );
}

/// Fatal Techno702112 -> CaptureFreeAll472140 -> FreeUnit471FF0 restores
/// a previously captured ship while airborne; Foot4DBED0 uses its current cell.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_controller_death_restores_a_lifted_ships_current_sensor_circle() {
    let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut scene = crate::headless_scenario::load(&retail, "XMP03T4.MAP", 0x1269)
        .expect("physical AnyTown Battle scenario");
    let captor = scene.add_human_house("Controller", crate::skirmish_launch::LaunchCountry::Yuri);
    let enemy = scene.add_human_house("Magnetron", crate::skirmish_launch::LaunchCountry::Yuri);
    let player = scene.sim().test_parts().session.current_house().unwrap();
    let runtime = &mut scene.runtime;
    let captor_name = runtime.simulation.test_parts().interner.resolve(captor).to_owned();
    let enemy_name = runtime.simulation.test_parts().interner.resolve(enemy).to_owned();
    let player_name = runtime.simulation.test_parts().interner.resolve(player).to_owned();
    let controller = spawn(
        &mut runtime.simulation,
        &runtime.resources.rules,
        "YURI",
        &captor_name,
        87,
        50,
    );
    // Pull along the real water strip90,54 ->89,54;88,54 has a bridge.
    let ship = spawn(
        &mut runtime.simulation,
        &runtime.resources.rules,
        "DEST",
        &player_name,
        90,
        54,
    );
    // Both added houses need a real BaseUnit under normal ShortGame rules.
    spawn_retail_lift_participant(runtime, "PCV", captor, (87, 50), 12, 16);
    spawn_retail_lift_participant(runtime, "PCV", enemy, (87, 50), 18, 24);
    let capture = CommandEnvelope::new(
        captor,
        runtime.simulation.test_parts().session.tick() + 1,
        Command::Attack {
            attacker_id: controller,
            target_id: ship,
        },
    );
    let mut captured = false;
    for frame in 0..300 {
        runtime
            .advance_frame_for_tooling(
                if frame == 0 {
                    std::slice::from_ref(&capture)
                } else {
                    &[]
                },
                crate::headless_scenario::SIM_TICK_MS,
            )
            .expect("ordinary Yuri capture frame");
        if entity(&runtime.simulation, ship).owner() == captor {
            captured = true;
            break;
        }
    }
    assert!(captured, "the ground ship is captured through MindControl");
    // Foot ChangeOwner4DBF81 re-adds for the captor at the current cell.
    let origin = {
        let captured = entity(&runtime.simulation, ship);
        (captured.position.rx(), captured.position.ry())
    };
    assert!(
        runtime
            .simulation
            .test_parts().fog
            .has_sensor_for_house(captor, origin.0, origin.1)
    );
    let magnetron = spawn(
        &mut runtime.simulation,
        &runtime.resources.rules,
        "TELE",
        &enemy_name,
        81,
        54,
    );
    let at = pull_sensor_ship_across_cell(runtime, magnetron, ship);
    let held = entity(&runtime.simulation, ship);
    assert_eq!(held.owner(), captor);
    assert_eq!(
        runtime
            .simulation
            .test_parts().map
            .resolved_terrain
            .as_ref()
            .unwrap()
            .cell(at.0, at.1)
            .unwrap()
            .land_type,
        crate::rules::terrain_rules::LandType::Water as u8,
        "the nested NULL setter needs an admissible water stop"
    );
    let radius = u16::from(
        runtime
            .resources
            .rules
            .object("DEST")
            .unwrap()
            .sensors_sight,
    );
    let current_circle: Vec<_> = runtime
        .simulation
        .test_parts().fog
        .sensor_circle_cells(at, radius)
        .collect();
    let old_only = runtime
        .simulation
        .test_parts().fog
        .sensor_circle_cells(origin, radius)
        .find(|cell| !current_circle.contains(cell))
        .unwrap();
    // No direct owner/lift writes: lethal damage frees the real capture node.
    kill(
        &mut runtime.simulation,
        &runtime.resources.rules,
        controller,
        magnetron,
    );
    let sim = &runtime.simulation;
    let freed = entity(sim, ship);
    assert!(sim.test_parts().substrate.entities.is_object_alive(ship));
    assert_eq!(freed.owner(), player);
    assert_eq!((freed.position.rx(), freed.position.ry()), at);
    assert_eq!(
        freed.navigation.neighbor_state().cell(),
        (origin.0 as i16, origin.1 as i16),
        "high-flight owner change preserves the distinct PerCell source"
    );
    assert!(sim.test_parts().fog.has_sensor_for_house(captor, old_only.0, old_only.1));
    assert!(!sim.test_parts().fog.has_sensor_for_house(captor, origin.0, origin.1));
    assert!(
        sim.test_parts().fog.has_sensor_for_house(player, at.0, at.1),
        "restoration adds around the current cell after the owner flip"
    );
    assert!(!sim.test_parts().fog.has_sensor_for_house(player, old_only.0, old_only.1));
    assert!(
        freed.lift().source().is_none(),
        "the nested native NULL setter releases the hold"
    );
    let old_circle: Vec<_> = sim.test_parts().fog.sensor_circle_cells(origin, radius).collect();
    let mut landed = false;
    for _ in 0..400 {
        runtime
            .advance_frame_for_tooling(&[], crate::headless_scenario::SIM_TICK_MS)
            .expect("released Destroyer descent and real touchdown");
        let sim = &runtime.simulation;
        let ship = entity(sim, ship);
        if !ship.lift().swap_active()
            && ship.locomotor.as_ref().unwrap().active_kind() == LocomotorKind::Ship
        {
            // Touchdown's PerCell adds at the landing cell.
            let center = (ship.position.rx(), ship.position.ry());
            assert_eq!(
                ship.navigation.neighbor_state().cell(),
                (center.0 as i16, center.1 as i16)
            );
            let witness = sim
                .test_parts().fog
                .sensor_circle_cells(center, radius)
                .find(|cell| current_circle.contains(cell) && !old_circle.contains(cell))
                .expect("landing and restoration overlap beyond the old radius");
            let index =
                usize::from(witness.1) * usize::from(sim.test_parts().fog.width()) + usize::from(witness.0);
            assert_eq!(
                sim.test_parts().fog.sensors_by_house()[&player][index],
                2,
                "real touchdown removes at +55C=A, retaining the earlier B-only add"
            );
            assert!(sim.test_parts().fog.has_sensor_for_house(captor, old_only.0, old_only.1));
            landed = true;
            break;
        }
    }
    assert!(
        landed,
        "the real landing callback restores Ship after owner restoration"
    );
}

fn npatch_target_switch_releases_the_held_tank_without_a_beam_with(npatch: bool, fix: bool) {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let (mut sim, grid, magnetron, tank) = lift(&rules);
    let other = spawn(&mut sim, &rules, "MTNK", "Russians", 12, 16);
    assert_eq!(entity(&sim, magnetron).lift().target(), Some(tank));
    let wave = sim
        .active_wave_id(magnetron)
        .expect("the lifting shot keeps its wave");
    sim.test_parts_mut().waves
        .get_mut(wave)
        .expect("registered wave")
        .set_target_ref_for_test(Some(crate::sim::combat::TargetKind::Entity(other)));

    assert!(
        run_until(&mut sim, &rules, &grid, 60, |sim| {
            entity(sim, tank).lift().source().is_none()
        }),
        "the tank is released when the wave stops tracking it"
    );
    let released = entity(&sim, tank);
    assert_eq!(released.lift().source(), None);
}

#[test]
fn npatch_target_switch_releases_the_held_tank_without_a_beam() {
    npatch_target_switch_releases_the_held_tank_without_a_beam_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_target_switch_releases_the_held_tank_without_a_beam() {
    npatch_target_switch_releases_the_held_tank_without_a_beam_with(false, true);
}

/// NPATCH's Stop release (issue #2962, NPExt item 74) under Fix Original
/// Gameplay Bugs without NPatch: Stop on a Magnetron holding a tank lets the
/// tank go at once. Off, the IDLE event clears only radio, destination and
/// target (`0x004C75F8`), and the tank is still held after the Stop.
#[test]
fn fix_original_bugs_stop_releases_the_held_tank() {
    let Some(base) = retail_rules() else {
        return;
    };
    for fix in [false, true] {
        let mut rules = base.clone();
        rules.general.fix_original_bugs = fix;
        let (mut sim, grid, magnetron, tank) = lift(&rules);
        climb(&mut sim, &rules, &grid, tank);
        order(
            &mut sim,
            "Americans",
            Command::Stop {
                entity_id: magnetron,
            },
        );
        run_until(&mut sim, &rules, &grid, 2, |_| false);
        assert_eq!(
            entity(&sim, tank).lift().source().is_none(),
            fix,
            "fix {fix}: released by the Stop"
        );
    }
}

/// Held all the way, the tank reaches the cell beside the Magnetron that the
/// Jumpjet's `Move_To` found free (`0x0054B275..0x0054B2D9`; the Magnetron's
/// own cell is taken), is let go there by State 3's arrival (`0x0054C1CB`)
/// and lands on that clear cell unharmed.
#[test]
fn retail_magnetron_pulls_a_tank_beside_itself_and_lets_go() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid, magnetron, tank) = lift(&rules);
    let health = sim.entities().health(tank).unwrap().current();
    let americans = sim.test_parts().interner.get("Americans").unwrap();

    assert!(
        run_until(&mut sim, &rules, &grid, 600, |sim| {
            entity(sim, tank).seldom.drop_credit_for_test().being_manipulated()
        }),
        "the tank arrives and is let go"
    );
    let dropped = entity(&sim, tank);
    assert!(dropped.crash.is_crashing());
    assert_eq!(dropped.seldom.drop_credit_for_test().manipulated_by(), Some(magnetron));
    assert_eq!(
        dropped.seldom.drop_credit_for_test().warped_by_house(),
        Some(americans)
    );
    assert_eq!(dropped.lift().source(), None);
    let holder = entity(&sim, magnetron);
    assert_eq!(holder.lift().target(), None);
    assert!(
        sim.entities().attack_target_of(magnetron).is_none(),
        "the release clears its target"
    );
    let offset = (
        i32::from(dropped.position.rx()) - i32::from(holder.position.rx()),
        i32::from(dropped.position.ry()) - i32::from(holder.position.ry()),
    );
    assert_eq!(
        offset.0.abs().max(offset.1.abs()),
        1,
        "beside the Magnetron: {offset:?}"
    );

    assert!(
        run_until(&mut sim, &rules, &grid, 400, |sim| {
            !entity(sim, tank).lift().swap_active()
        }),
        "the tank lands and its lift ends"
    );
    assert_eq!(sim.entities().health(tank).unwrap().current(), health);
}

/// Choose a real admitted map cell in the requested distance band. Placement
/// supplies only the initial scene; subsequent orders, docking and lift state
/// are produced by the normal runtime.
fn spawn_retail_lift_participant(
    runtime: &mut crate::sim::runtime::SimRuntime,
    kind: &str,
    owner: crate::sim::intern::InternedId,
    around: (u16, u16),
    minimum: i32,
    maximum: i32,
) -> u64 {
    let distance = |(x, y): (u16, u16)| {
        (i32::from(x) - i32::from(around.0)).pow(2) + (i32::from(y) - i32::from(around.1)).pow(2)
    };
    let mut cells: Vec<_> = runtime
        .simulation
        .test_parts().map
        .resolved_terrain
        .iter()
        .flat_map(|terrain| terrain.iter().map(|cell| (cell.rx, cell.ry)))
        .filter(|&cell| (minimum * minimum..=maximum * maximum).contains(&distance(cell)))
        .collect();
    cells.sort_by_key(|&cell| (distance(cell), cell));
    let owner = runtime.simulation.test_parts().interner.resolve(owner).to_owned();
    for (rx, ry) in cells {
        if let Some(id) =
            runtime
                .simulation
                .spawn_object(kind, &owner, rx, ry, 0, &runtime.resources.rules)
        {
            return id;
        }
    }
    panic!("no admitted retail cell for {kind} near {around:?}");
}

/// Let go over another object, the tank is centred on that cell and falls
/// onto it: a Unit below crashes it (`0x0054CC47`), and its falling damage
/// (`0x00746209`) destroys it and hurts the Unit below. Its death counts
/// twice for the Magnetron's house: once where a bullet kills it, once where
/// the falling damage books the drop's credit (`+0x428`, `0x007462F4`);
/// Record_The_Kill (`0x00702D40`) has no first-credit guard.
#[test]
fn retail_tank_let_go_over_a_unit_crashes_onto_it() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid, magnetron, tank) = lift(&rules);
    let below = spawn(&mut sim, &rules, "AMCV", "Americans", 13, 16);
    let below_health = sim.entities().health(below).unwrap().current();
    let americans = sim.test_parts().interner.get("Americans").unwrap();
    let kills = sim.test_parts().houses[&americans].stats().units_killed();

    assert!(
        run_until(&mut sim, &rules, &grid, 600, |sim| {
            let held = entity(sim, tank);
            (held.position.rx(), held.position.ry()) == (13, 16)
        }),
        "the tank is pulled over the Unit"
    );
    assert!(rules.combat_damage.current_strength_damage);
    assert_eq!(rules.combat_damage.falling_damage_multiplier, 1.0);
    let falling_damage = sim.entities().health(tank).unwrap().current();
    let death_weapon = rules
        .weapon(rules.combat_damage.death_weapon.as_deref().unwrap())
        .unwrap();
    assert!(
        !death_weapon.bright,
        "the drop overrides the stock weapon's dark default"
    );
    sim.clear_lifecycle_test_events_for_test();
    move_away(&mut sim, magnetron);
    let mut impact_lights = None;
    for _ in 0..400 {
        let commands = sim.take_due_commands();
        let frame = sim
            .advance_app_frame(
                &commands,
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("admitted drop frame");
        if !sim.test_parts().substrate.entities.contains(tank) {
            impact_lights = Some(frame.combat_lights);
            break;
        }
    }
    let impact_lights = impact_lights.expect("the tank crashes onto the Unit");
    assert!(
        sim.entities().health(below).unwrap().current() < below_health,
        "the fall hurts the Unit below"
    );
    assert_eq!(
        sim.test_parts().houses[&americans].stats().units_killed(),
        kills + 2,
        "the bullet and the drop's credit each book the kill"
    );
    // Unit746275/74631F pass Bright1 independently of the installed weapon
    // (which remains null). Detonate469BD6..469C41 emits forced lights at
    // the existing Inviso-scattered impact coordinates, in Crush/C4 order.
    let falling_lights: Vec<_> = impact_lights
        .iter()
        .filter_map(|light| match light {
            crate::sim::combat::CombatLightRequest::Impact {
                target_id,
                damage,
                warhead_ref,
                coord,
                force_create,
                flags,
            } if [
                rules.bridge_warheads.crush_name.as_str(),
                rules.bridge_warheads.c4_name.as_str(),
            ]
            .contains(&sim.test_parts().interner.resolve(*warhead_ref)) =>
            {
                Some((
                    *target_id,
                    *damage,
                    sim.test_parts().interner.resolve(*warhead_ref),
                    *coord,
                    *force_create,
                    *flags,
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        falling_lights.len(),
        2,
        "both direct falling bullets force a combat flash"
    );
    // State5_Crash54CAFE..54CBC2 retains the last downward step before
    // testing GetHeight<=0; this scene crosses the floor at Z=-1. The
    // first Unit7462B5 impact subtracts GetHeight (so Z=0), whereas the
    // second74631A uses retained GetCoords. Inviso49F420 scatters only XY.
    for (light, (warhead, impact_z)) in falling_lights.iter().zip([
        (rules.bridge_warheads.crush_name.as_str(), 0),
        (rules.bridge_warheads.c4_name.as_str(), -1),
    ]) {
        assert_eq!(light.0, None);
        assert_eq!(light.1, falling_damage);
        assert_eq!(light.2, warhead);
        assert!((light.3.x - (13 * 256 + 128)).abs() <= 32);
        assert!((light.3.y - (16 * 256 + 128)).abs() <= 32);
        assert_eq!(light.3.z, impact_z);
        assert!(light.4);
        assert_eq!(light.5, 0, "stock Crush/Super disable no light channels");
    }
    assert_drop_bullet_lifetimes(&sim, &rules, tank, magnetron, falling_damage);
    assert!(sim.test_parts().radiation.is_empty());
}

fn assert_drop_bullet_lifetimes(
    sim: &Simulation,
    rules: &RuleSet,
    tank: u64,
    source: u64,
    damage: i32,
) {
    use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
    use crate::sim::world::LifecycleTestEvent;
    let events = sim.lifecycle_test_events_for_test();
    let births: Vec<_> = events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            if let LifecycleTestEvent::UnfiredProjectileConstructed {
                stable_id,
                native_id,
                source_id,
                target,
                payload,
                position,
                in_logic,
                in_display,
            } = event
            {
                if *target == ProjectileTarget::Entity(tank) {
                    return Some((
                        index,
                        *stable_id,
                        *native_id,
                        *source_id,
                        *payload,
                        *position,
                        *in_logic,
                        *in_display,
                    ));
                }
            }
            None
        })
        .collect();
    assert_eq!(
        births.len(),
        2,
        "each falling damage call constructs its own Bullet"
    );
    for (birth, warhead) in births.iter().zip([
        &rules.bridge_warheads.crush_name,
        &rules.bridge_warheads.c4_name,
    ]) {
        assert_eq!(birth.3, source);
        assert_eq!(birth.4.base_damage, damage);
        assert_eq!(sim.test_parts().interner.resolve(birth.4.warhead), warhead);
        assert_eq!(
            sim.test_parts().interner.resolve(birth.4.projectile_type().unwrap()),
            "Invisible"
        );
        assert!(birth.4.bright());
        assert_eq!(birth.4.installed_weapon(), None);
        assert_eq!(birth.5, ProjectileCoord::new(0, 0, 0));
        assert!(
            !birth.6 && !birth.7,
            "constructor does not Fire or enter Logic/Display"
        );
        assert_ne!(birth.1, tank);
        assert!(sim.test_parts().projectiles.get(birth.1).is_none());
        assert!(!sim.test_parts().substrate.logic.as_slice().contains(&birth.1));
        let destroyed = events
            .iter()
            .position(|event| {
                matches!(event,
            LifecycleTestEvent::FinalizedCommon { stable_id } if *stable_id == birth.1)
            })
            .unwrap();
        assert!(birth.0 < destroyed);
        if birth.1 == births[0].1 {
            assert!(
                destroyed < births[1].0,
                "first scalar destruction precedes second constructor"
            );
        }
    }
    assert!(
        births[0].2 < births[1].2,
        "native IDs are spent in actual construction order"
    );
    assert!(events.iter().any(|event| matches!(event,
        LifecycleTestEvent::ProjectilePointerExpiredVisited { expired_id, projectile_id, source_id, target, .. }
        if *expired_id == tank && *projectile_id == births[0].1
            && *source_id == if source == tank { crate::sim::combat::RAD_NO_ATTACKER } else { source }
            && target.object_id() != Some(tank)
    )), "the still-represented first Bullet receives its target's fatal expiry");
}

/// A tree alone takes crush damage. Once infantry leads the list, the drop
/// clears the whole list before checking the landing cell.
#[test]
fn retail_magnetron_drop_clears_a_tree_only_when_infantry_leads() {
    use crate::map::overlay::TerrainObject;
    use crate::sim::occupancy::CellObjectMember;
    use crate::sim::terrain_spawn::construct_terrain_objects;

    let Some(rules) = retail_rules() else {
        return;
    };
    for walker in [false, true] {
        // Both sides issue player orders, including the drive after landing.
        let (mut sim, _) = arena(&rules);
        let russians = sim.test_parts().interner.get("Russians").unwrap();
        let house = sim.test_parts_mut().houses.get_mut(&russians).unwrap();
        house.set_is_human_for_test(true);
        house.set_player_control_for_test(true);
        house.set_current_iq_for_test(0);
        let object = TerrainObject {
            rx: 13,
            ry: 16,
            name: "TREE01".into(),
        };
        assert_eq!(
            construct_terrain_objects(&mut sim, &[object], &rules, false),
            1
        );
        let grid = sim.path_grid_snapshot().unwrap();
        let tree = sim.terrain_objects().id_at((13, 16)).unwrap();
        assert_eq!(sim.raw_cell_occupation().ground_bits(13, 16), 0x10);

        let magnetron = spawn(&mut sim, &rules, "TELE", "Americans", 10, 16);
        let tank = spawn(&mut sim, &rules, "MTNK", "Russians", 16, 16);
        let health = sim.entities().health(tank).unwrap().current();
        let engineer = walker.then(|| {
            let id = spawn(&mut sim, &rules, "ENGINEER", "Russians", 13, 14);
            order(
                &mut sim,
                "Russians",
                Command::Move {
                    entity_id: id,
                    target_rx: 13,
                    target_ry: 16,
                },
            );
            id
        });
        order(
            &mut sim,
            "Americans",
            Command::Attack {
                attacker_id: magnetron,
                target_id: tank,
            },
        );
        assert!(run_until(&mut sim, &rules, &grid, 600, |sim| {
            let held = entity(sim, tank);
            held.lift().source() == Some(magnetron)
                && (held.position.rx(), held.position.ry()) == (13, 16)
        }));
        let mut head = sim.first_ground_cell_object((13, 16));
        if let Some(id) = engineer {
            assert_eq!(
                head,
                Some(CellObjectMember::Entity(id)),
                "Engineer at {:?}",
                entity(&sim, id).position
            );
            head = sim.next_cell_object(CellObjectMember::Entity(id));
        }
        assert_eq!(head, Some(CellObjectMember::Terrain(tree)));
        let americans = sim.test_parts().interner.get("Americans").unwrap();
        let kills = sim.test_parts().houses[&americans].stats().units_killed();
        move_away(&mut sim, magnetron);
        run_until(&mut sim, &rules, &grid, 110, |_| false);

        let Some(id) = engineer else {
            assert!(!sim.entities().contains(tank));
            assert_eq!(sim.terrain_objects().id_at((13, 16)), Some(tree));
            assert_eq!(sim.terrain_objects().get(tree).unwrap().health(), 200);
            assert_eq!(sim.raw_cell_occupation().ground_bits(13, 16) & 0x1f, 0x10);
            continue;
        };
        assert!(!sim.entities().contains(id));
        assert_eq!(sim.terrain_objects().id_at((13, 16)), None);
        assert!(sim.terrain_objects().get(tree).is_none());
        assert_eq!(sim.raw_cell_occupation().ground_bits(13, 16) & 0x1f, 0);
        assert_eq!(
            sim.resolved_terrain()
                .unwrap()
                .cell(13, 16)
                .unwrap()
                .terrain_object_occupation,
            None
        );
        assert_eq!(
            sim.test_parts().houses[&americans].stats().units_killed(),
            kills + 1,
            "only the Engineer counts"
        );
        assert_eq!(sim.entities().health(tank).unwrap().current(), health);
        let drive = entity(&sim, tank).locomotor.as_ref().unwrap();
        assert_eq!(drive.active_kind(), LocomotorKind::Drive);
        assert!(drive.piggyback().is_none());
        order(
            &mut sim,
            "Russians",
            Command::Move {
                entity_id: tank,
                target_rx: 16,
                target_ry: 16,
            },
        );
        assert!(
            run_until(&mut sim, &rules, &grid, 180, |sim| {
                let pos = &entity(sim, tank).position;
                (pos.rx(), pos.ry()) == (16, 16)
            }),
            "the tank can drive out of the cleared cell"
        );
    }
}

/// Let go mid-flight, by a move order (the firer's own destination,
/// `0x004D9509`) or by the Magnetron's death (the receiver's UnInit, whose
/// Foot body lets go, `0x004DE5F0`), the tank is centred on its cell, falls,
/// lands on the clear ground and, once down, gets its Drive back unharmed
/// (Jumpjet END `0x0054DA50`).
#[test]
fn retail_tank_let_go_over_clear_ground_lands_and_drives_again() {
    let Some(rules) = retail_rules() else {
        return;
    };
    for death in [false, true] {
        let (mut sim, grid, magnetron, tank) = lift(&rules);
        let health = sim.entities().health(tank).unwrap().current();
        climb(&mut sim, &rules, &grid, tank);
        if death {
            kill(&mut sim, &rules, magnetron, tank);
            assert!(!sim.test_parts().substrate.entities.is_object_alive(magnetron));
        } else {
            move_away(&mut sim, magnetron);
            assert!(
                run_until(&mut sim, &rules, &grid, 5, |sim| {
                    entity(sim, magnetron).lift().target().is_none()
                }),
                "the move order lets the tank go"
            );
        }
        let dropped = entity(&sim, tank);
        assert!(
            dropped.seldom.drop_credit_for_test().being_manipulated(),
            "death {death}"
        );
        assert_eq!(dropped.lift().source(), None, "death {death}");
        assert_eq!(
            dropped.seldom.drop_credit_for_test().manipulated_by(),
            (!death).then_some(magnetron),
            "an expiring Magnetron leaves no credit (death {death})"
        );

        assert!(
            run_until(&mut sim, &rules, &grid, 400, |sim| {
                !entity(sim, tank).lift().swap_active()
            }),
            "the tank lands and its lift ends (death {death})"
        );
        let landed = entity(&sim, tank);
        assert_eq!(sim.entities().health(tank).unwrap().current(), health, "death {death}");
        assert!(!landed.crash.is_crashing() && !landed.seldom.drop_credit_for_test().being_manipulated());
        assert!(!landed.lift().may_end());
        assert_eq!(landed.seldom.drop_credit_for_test().manipulated_by(), None);
        assert_eq!(landed.seldom.drop_credit_for_test().warped_by_house(), None);
        let locomotor = landed.locomotor.as_ref().unwrap();
        assert_eq!(locomotor.active_kind(), LocomotorKind::Drive);
        assert!(locomotor.piggyback().is_none());
        let location = crate::sim::movement::ground_pose::position_world_coord(&landed.position);
        assert_eq!(
            (location.x & 0xFF, location.y & 0xFF),
            (0x80, 0x80),
            "centred on its cell before the fall (death {death})"
        );
    }
}

/// A tank killed while held or after it is let go is UnInit at once: Unit's
/// receiver keeps only a `Crashable=` type its Crash latched, or a sinking
/// hull (`0x00738457..0x007384A5`), so the drop's crash latch keeps nothing.
/// A held tank's death lets the Magnetron's link go (pointer expiry,
/// `0x00707B70`).
#[test]
fn retail_tank_killed_in_the_air_is_uninit_at_once() {
    let Some(rules) = retail_rules() else {
        return;
    };
    for dropped in [false, true] {
        let (mut sim, grid, magnetron, tank) = lift(&rules);
        climb(&mut sim, &rules, &grid, tank);
        if dropped {
            move_away(&mut sim, magnetron);
            assert!(
                run_until(&mut sim, &rules, &grid, 5, |sim| {
                    entity(sim, tank).seldom.drop_credit_for_test().being_manipulated()
                }),
                "the move order lets the tank go"
            );
        }
        kill(&mut sim, &rules, tank, magnetron);
        assert!(
            !sim.test_parts().substrate.entities.is_object_alive(tank),
            "dropped {dropped}"
        );
        assert_eq!(
            entity(&sim, magnetron).lift().target(),
            None,
            "dropped {dropped}"
        );
    }
}

fn npatch_lift_uses_the_victims_speed_not_its_jumpjet_speed_with(npatch: bool, fix: bool) {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    let normal_speed = rules.object("MTNK").unwrap().speed;
    assert_eq!(
        rules
            .object("MTNK")
            .unwrap()
            .jumpjet_params
            .speed
            .to_num::<i32>(),
        14
    );
    assert_ne!(normal_speed, 14, "MTNK's Speed and the Jumpjet seed differ");
    rules.set_npatch_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let (mut sim, _) = arena(&rules);
    let magnetron = spawn(&mut sim, &rules, "TELE", "Americans", 10, 16);
    let tank = spawn(&mut sim, &rules, "MTNK", "Russians", 16, 16);
    sim.locomotor_detonation(
        magnetron,
        LocomotorShotTarget::Object(tank),
        5000,
        LocomotorKind::Jumpjet,
        &crate::rules::jumpjet_params::JumpjetOverride::default(),
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    let held = entity(&sim, tank);
    assert!(held.lift().swap_active());
    assert_eq!(
        held.locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .params()
            .speed(),
        normal_speed
    );
}

#[test]
fn npatch_lift_uses_the_victims_speed_not_its_jumpjet_speed() {
    npatch_lift_uses_the_victims_speed_not_its_jumpjet_speed_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_lift_uses_the_victims_speed_not_its_jumpjet_speed() {
    npatch_lift_uses_the_victims_speed_not_its_jumpjet_speed_with(false, true);
}

/// The arm's admission (`0x004694CB..0x00469700`): the shot must exceed the
/// target's `Size=` (`FCOMP`, equal refuses); only a Unit is lifted; a shot
/// at another tank first lets the held one go (`0x004695FD`), on the ground
/// a release that lets its lift end. A computer house's lifted tank queues
/// Hunt (`0x007103D5`).
#[test]
fn retail_locomotor_arm_admission() {
    let Some(rules) = retail_rules() else {
        return;
    };
    assert_eq!(rules.object("MTNK").unwrap().size, 3.0);
    for (strength, lifted) in [(3, false), (4, true)] {
        let (mut sim, _) = arena(&rules);
        let magnetron = spawn(&mut sim, &rules, "TELE", "Americans", 10, 16);
        let tank = spawn(&mut sim, &rules, "MTNK", "Russians", 16, 16);
        sim.locomotor_detonation(
            magnetron,
            LocomotorShotTarget::Object(tank),
            strength,
            LocomotorKind::Jumpjet,
            &crate::rules::jumpjet_params::JumpjetOverride::default(),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(entity(&sim, tank).lift().swap_active(), lifted);
        assert_eq!(
            entity(&sim, magnetron).lift().target(),
            lifted.then_some(tank)
        );
        if lifted {
            assert_eq!(
                sim.entities().mission(tank).unwrap().queued(),
                MissionId::from_known(MissionType::Hunt)
            );
        }
    }

    let (mut sim, _) = arena(&rules);
    let magnetron = spawn(&mut sim, &rules, "TELE", "Americans", 10, 16);
    let gi = spawn(&mut sim, &rules, "E1", "Russians", 16, 16);
    let first = spawn(&mut sim, &rules, "MTNK", "Russians", 16, 18);
    let second = spawn(&mut sim, &rules, "MTNK", "Russians", 16, 20);
    let shoot = |sim: &mut Simulation, target| {
        sim.locomotor_detonation(
            magnetron,
            target,
            5000,
            LocomotorKind::Jumpjet,
            &crate::rules::jumpjet_params::JumpjetOverride::default(),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
    };
    shoot(&mut sim, LocomotorShotTarget::Object(gi));
    shoot(&mut sim, LocomotorShotTarget::Cell);
    assert!(!entity(&sim, gi).lift().swap_active());
    assert_eq!(entity(&sim, magnetron).lift().target(), None);

    shoot(&mut sim, LocomotorShotTarget::Object(first));
    assert_eq!(entity(&sim, magnetron).lift().target(), Some(first));
    shoot(&mut sim, LocomotorShotTarget::Object(first));
    assert_eq!(entity(&sim, first).lift().source(), Some(magnetron));

    shoot(&mut sim, LocomotorShotTarget::Object(second));
    assert_eq!(entity(&sim, magnetron).lift().target(), Some(second));
    assert_eq!(entity(&sim, second).lift().source(), Some(magnetron));
    let released = entity(&sim, first);
    assert_eq!(released.lift().source(), None);
    assert!(
        released.lift().may_end(),
        "a grounded release lets the lift end"
    );
    assert!(!released.crash.is_crashing() && !released.seldom.drop_credit_for_test().being_manipulated());
}

/// The actual detonation arm reads the fractional MTNK Size through the
/// retail Battle layers and the current Type getter before applying FCOMP.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_magnetron_admission_reads_fractional_type_size() {
    let patch = crate::rules::ini_parser::IniFile::from_str("[MTNK]\nSize=1.5\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    ) else {
        return;
    };
    let rules = &retail.rules;
    assert_eq!(rules.object("MTNK").unwrap().size, 1.5);

    let (mut sim, _) = arena(rules);
    let magnetron = spawn(&mut sim, rules, "TELE", "Americans", 10, 16);
    let tank = spawn(&mut sim, rules, "MTNK", "Russians", 16, 16);
    for (strength, lifted) in [(1, false), (2, true)] {
        sim.locomotor_detonation(
            magnetron,
            LocomotorShotTarget::Object(tank),
            strength,
            LocomotorKind::Jumpjet,
            &crate::rules::jumpjet_params::JumpjetOverride::default(),
            rules,
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(
            entity(&sim, tank).lift().swap_active(),
            lifted,
            "strength {strength}"
        );
    }
}

/// The links and the drop's credit are saved, and each one moves the world
/// hash.
#[test]
fn lift_links_and_drop_credit_are_saved_and_hashed() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=7\n",
    ))
    .unwrap();
    // Without a map: the arena's map state does not come back through
    // `GameSnapshot::load` alone.
    let mut sim = Simulation::with_seed(0x1269);
    for (name, human) in [("Russians", false), ("Americans", true)] {
        let id = sim.test_parts_mut().interner.intern(name);
        sim.test_parts_mut().houses
            .register(crate::sim::house_state::HouseState::new(
                id, 0, None, human, 0, 10,
            ));
    }
    let magnetron = sim
        .spawn_object_at_height("TANK", "Americans", 10, 16, 0, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object_at_height("TANK", "Russians", 16, 16, 0, 0, &rules)
        .unwrap();
    let house = sim.test_parts_mut().interner.get("Americans").unwrap();
    // A load restarts the Scenario stream from Seed0; put the source there too.
    *sim.test_parts_mut().scenario_rng = crate::sim::rng::SimRng::new(0);
    type Write = fn(&mut GameEntity, u64, crate::sim::intern::InternedId);
    let writes: [(u64, Write); 6] = [
        (magnetron, |entity, other, _| {
            entity.lift_mut().set_target_for_test(Some(other))
        }),
        (tank, |entity, other, _| {
            entity.lift_mut().set_source_for_test(Some(other))
        }),
        (tank, |entity, _, _| entity.lift_mut().set_may_end_for_test(true)),
        (tank, |entity, _, _| {
            entity
                .seldom
                .drop_credit_mut_for_test()
                .set_being_manipulated_for_test(true)
        }),
        (tank, |entity, other, _| {
            entity
                .seldom
                .drop_credit_mut_for_test()
                .set_manipulated_by_for_test(Some(other))
        }),
        (tank, |entity, _, house| {
            entity
                .seldom
                .drop_credit_mut_for_test()
                .set_warped_by_house_for_test(Some(house))
        }),
    ];
    for (id, write) in writes {
        let before = sim.state_hash();
        let other = if id == tank { magnetron } else { tank };
        write(sim.test_parts_mut().substrate.entities.get_mut(id).unwrap(), other, house);
        assert_ne!(sim.state_hash(), before);
    }
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "magnetron_lift", 0);
    let mut loaded = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    loaded.restore_after_snapshot_load().unwrap();
    assert_eq!(loaded.state_hash(), sim.state_hash());
    let held = entity(&loaded, tank);
    assert_eq!(held.lift().source(), Some(magnetron));
    assert!(held.lift().may_end() && held.seldom.drop_credit_for_test().being_manipulated());
    assert_eq!(held.seldom.drop_credit_for_test().manipulated_by(), Some(magnetron));
    assert_eq!(held.seldom.drop_credit_for_test().warped_by_house(), Some(house));
    assert_eq!(entity(&loaded, magnetron).lift().target(), Some(tank));
}

/// Phobos warhead `Jumpjet*` overrides apply while the Magnetron's new
/// Jumpjet locomotor links; absent keys inherit the target type's block.
#[test]
fn warhead_jumpjet_overrides_apply_to_the_installed_locomotor() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nSpeed=7\nSize=1\n\
         JumpjetSpeed=30\nJumpjetClimb=5\nJumpjetCrash=5\nJumpjetHeight=500\n\
         JumpjetAccel=2\nJumpjetWobbles=0.15\nJumpjetDeviation=40\n\
         [Warheads]\n0=LIFT\n1=PLAIN\n\
         [LIFT]\nIsLocomotor=yes\nLocomotor={92612C46-F71F-11D1-AC9F-006008055BB5}\n\
         JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\nJumpjetCrash=11\n\
         JumpjetHeight=100\nJumpjetAccel=3.5\nJumpjetWobbles=.5\n\
         JumpjetNoWobbles=yes\nJumpjetDeviation=77\n\
         [PLAIN]\nIsLocomotor=yes\nLocomotor=Jumpjet\n",
    ))
    .unwrap();
    let lift = |warhead_name: &str| {
        let (mut sim, _) = arena(&rules);
        let magnetron = spawn(&mut sim, &rules, "TANK", "Americans", 10, 16);
        let tank = spawn(&mut sim, &rules, "TANK", "Russians", 16, 16);
        let warhead = rules.warhead(warhead_name).unwrap();
        sim.locomotor_detonation(
            magnetron,
            LocomotorShotTarget::Object(tank),
            5000,
            LocomotorKind::Jumpjet,
            &warhead.jumpjet_override,
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        let params = entity(&sim, tank)
            .locomotor
            .as_ref()
            .unwrap()
            .jumpjet_runtime()
            .unwrap()
            .params();
        params
    };

    let overridden = lift("LIFT");
    assert_eq!(overridden.turn_rate(), 9);
    assert_eq!(overridden.speed(), 33);
    assert_eq!(f32::from_bits(overridden.climb_bits()), 7.5);
    assert_eq!(f32::from_bits(overridden.crash_bits()), 11.0);
    assert_eq!(
        overridden.height(),
        208,
        "JumpjetHeight below the cell height floors at 208 leptons"
    );
    assert_eq!(f32::from_bits(overridden.accel_bits()), 3.5);
    assert_eq!(f32::from_bits(overridden.wobbles_bits()), 0.5);
    assert_eq!(overridden.deviation(), 77);
    assert!(overridden.no_wobbles());

    let inherited = lift("PLAIN");
    assert_eq!(inherited.turn_rate(), 4);
    assert_eq!(inherited.speed(), 30);
    assert_eq!(inherited.height(), 500);
    assert_eq!(inherited.deviation(), 40);
    assert!(!inherited.no_wobbles());
}

/// Phobos `0x737E2A` (`UnitClass_ReceiveDamage_Sinkable_BridgeOrHeight`):
/// a ship killed while a Magnetron holds it above water explodes under
/// `Fix Original Gameplay Bugs` (and Phobos); stock still sinks.
#[test]
fn a_lifted_ship_killed_in_air_sinks_in_stock_and_explodes_when_fixed() {
    for (phobos, fixed) in [(false, false), (false, true), (true, false)] {
        let Some(mut rules) = retail_rules() else {
            return;
        };
        rules.general.fix_original_bugs = fixed;
        rules.set_phobos_for_test(phobos);
        let raises = phobos || fixed;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x1269);
        crate::sim::arena_fixture::flood(
            &mut sim,
            &rules,
            32,
            (18..32).flat_map(|x| (0..32).map(move |y| (x, y))),
        );
        sim.set_input_delay_ticks(0);
        intern_rule_type_ids(&mut sim.test_parts_mut().interner, &rules);
        sim.resolve_type_handles(&rules);
        let grid = path_grid_snapshot(&sim.test_parts().map.path_grid)
            .map(|grid| (*grid).clone())
            .unwrap();
        let magnetron = spawn(&mut sim, &rules, "TELE", "Americans", 14, 16);
        // Weight 4: above ShipSinkingWeight under both the stock `>=` gate
        // and Phobos's strict `>` default.
        let ship = spawn(&mut sim, &rules, "DRED", "Russians", 23, 16);
        order(
            &mut sim,
            "Americans",
            Command::Attack {
                attacker_id: magnetron,
                target_id: ship,
            },
        );
        let height = |sim: &Simulation| {
            crate::sim::movement::air_movement::current_fly_height(
                entity(sim, ship),
                sim.test_parts().substrate.entities.on_bridge(ship),
                sim.test_parts().map.resolved_terrain.as_ref(),
            )
        };
        assert!(
            run_until(&mut sim, &rules, &grid, 200, |sim| {
                entity(sim, ship).lift().swap_active() && height(sim) > 200
            }),
            "phobos {phobos} fixed {fixed}: the ship climbs"
        );
        kill(&mut sim, &rules, ship, magnetron);
        let sinking = sim
            .test_parts()
            .substrate
            .entities
            .get(ship)
            .is_some_and(|ship| ship.sinking().is_active());
        let alive = sim.test_parts().substrate.entities.is_object_alive(ship);
        if raises {
            assert!(
                !sinking,
                "phobos {phobos} fixed {fixed}: an airborne ship does not sink"
            );
            assert!(
                !alive,
                "phobos {phobos} fixed {fixed}: the airborne ship dies without a retained hull"
            );
        } else {
            assert!(
                sinking,
                "phobos {phobos} fixed {fixed}: stock keeps the sinking hull"
            );
            assert!(
                alive,
                "phobos {phobos} fixed {fixed}: the hull stays alive at Health 1"
            );
            assert_eq!(
                sim.entities().health(ship).map(|health| health.current()),
                Some(1)
            );
        }
    }
}
