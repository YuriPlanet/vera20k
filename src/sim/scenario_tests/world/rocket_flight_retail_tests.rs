//! Production composition witnesses: a stock V3 Launcher on retail Hills
//! and a Dreadnought on retail Lost Lake force-attack a target through an
//! ordinary command and bound runtime frames. The flight's native
//! comparison is
//! `movement::rocket_movement::tests`, the missile's Mission_Move and
//! Find_Attack_Cell `world::aircraft_move::tests`, its idle mode and
//! Mission_Retreat `aircraft::idle_entry::tests` and
//! `aircraft::retreat_mission::tests`; this run claims no native
//! whole-flight or whole-match comparison.

use crate::headless_scenario::SIM_TICK_MS;
use crate::rules::terrain_rules::LandType;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::ground_pose::position_world_coord;
use std::collections::BTreeSet;

/// Flat walkable In_Bounds ground for a launcher, and the same ten cells
/// east of it, with the playfield around the whole path: between the
/// kamikaze tracker's targets (every 30 frames, dropped on every 16th by
/// `TechnoClass::AI`'s illegal-target test, the missile having no weapon)
/// a missile past the playfield's edge leaves the map (`aircraft::leave_map`).
pub(crate) fn sites(
    scenario: &crate::headless_scenario::HeadlessScenario,
) -> Vec<((u16, u16), (u16, u16))> {
    let sim = scenario.sim();
    let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
    let navigation = sim.path_grid().unwrap();
    let in_playfield = |x: u16, y: u16| {
        (i32::from(x) - 3..=i32::from(x) + 13).all(|x| {
            (i32::from(y) - 3..=i32::from(y) + 3).all(|y| {
                crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (x, y),
                    sim.playfield_bounds(),
                    Some(terrain),
                )
            })
        })
    };
    // The flight's steps need In_Bounds cells around both ends.
    let open = |x: u16, y: u16, level: u8| {
        [(-3, -3), (3, -3), (-3, 3), (3, 3)]
            .iter()
            .all(|&(dx, dy)| {
                crate::sim::world::sim_map_services::map_cell_in_bounds(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    (x as i16 + dx, y as i16 + dy),
                )
            })
            && terrain.cell(x, y).is_some_and(|cell| {
                cell.level == level
                    && cell.slope_type == 0
                    && cell.land_type != LandType::Water.as_index()
                    && !cell.bridge_facts.has_structural_bridge()
            })
            && navigation
                .cell(x, y)
                .is_some_and(|cell| cell.ground_walkable)
            && sim.test_parts().substrate.occupancy.get(x, y).is_none()
    };
    terrain
        .cells()
        .iter()
        .filter_map(|cell| {
            let (x, y) = (cell.rx, cell.ry);
            let target = (x.checked_add(10)?, y);
            (open(x, y, cell.level)
                && open(target.0, target.1, cell.level)
                && in_playfield(x, y))
            .then_some(((x, y), target))
        })
        .collect()
}

#[test]
#[ignore = "requires the configured retail install and stock Hills.mmx"]
fn retail_v3_strike_flies_its_rocket_into_the_target() {
    // Ordered at frame 0, the tracker's target is dropped before the
    // missile's first Mission_Attack visit; ordered at frame 9, it is held
    // through a state 1 visit.
    for (order_frame, held) in [(0, false), (9, true)] {
        let retail = std::env::var("RA2_DIR")
            .map(std::path::PathBuf::from)
            .expect("RA2_DIR names the retail install");
        let mut scenario = crate::headless_scenario::load(&retail, "Hills.mmx", 0x0B21_D6E5)
            .expect("load retail Hills through the production loader");
        let candidates = sites(&scenario);
        let owner = scenario
            .sim()
            .test_parts().session
            .current_house()
            .expect("launch house");
        let owner_name = scenario.sim().test_parts().interner.resolve(owner).to_owned();
        let runtime = &mut scenario.runtime;
        let rules = &runtime.resources.rules;
        let (tilt_frames, altitude) = (
            rules.missile_spawn.v3.tilt_frames,
            rules.missile_spawn.v3.altitude,
        );
        let sim = &mut runtime.simulation;
        // The first candidate whose cells admit both Unlimbos.
        let ((launcher_cell, target_cell), v3, target) = candidates
            .into_iter()
            .find_map(|(launcher, target)| {
                let tank =
                    sim.spawn_object("MTNK", &owner_name, target.0, target.1, 0, rules)?;
                match sim.spawn_object("V3", &owner_name, launcher.0, launcher.1, 0, rules) {
                    Some(v3) => Some(((launcher, target), v3, tank)),
                    None => {
                        sim.uninit(tank);
                        None
                    }
                }
            })
            .expect("Hills admits a V3 and a tank on open level ground");
        sim.resolve_type_handles(rules);
        let strength = sim.test_parts().substrate.entities.health(target).unwrap().current();
        let missile = sim
            .test_parts()
            .substrate
            .spawn_managers
            .get(v3)
            .and_then(|m| m.slots()[0].spawn())
            .expect("the V3 builds its missile");
        let mut seen_anims: BTreeSet<_> = sim.anims().map(|(&id, _)| id).collect();
        let mut anim_names = BTreeSet::new();
        let mut launched = None;
        let mut transitions = Vec::new();
        let mut highest = i32::MIN;
        let mut impact = None;
        let mut detonated = None;
        let mut last_location = None;
        let mut moves = Vec::new();
        for frame in 0..1500 {
            let commands = if frame == order_frame {
                vec![CommandEnvelope::new(
                    owner,
                    runtime.simulation.test_parts().session.tick() + 1,
                    Command::Attack {
                        attacker_id: v3,
                        target_id: target,
                    },
                )]
            } else {
                Vec::new()
            };
            runtime
                .advance_frame_for_tooling(&commands, SIM_TICK_MS)
                .expect("advance production frame");
            let sim = &runtime.simulation;
            for (&id, anim) in sim.anims() {
                if seen_anims.insert(id) {
                    anim_names.insert(sim.test_parts().interner.resolve(anim.type_id()).to_owned());
                }
            }
            // Detonate's UnInit leaves the frame's pending-delete flush.
            let Some((entity, hot)) = sim
                .test_parts()
                .substrate
                .entities
                .get_with_hot(missile)
                .filter(|(_, hot)| hot.status().is_object_alive())
            else {
                detonated = Some(frame);
                impact = last_location;
                break;
            };
            if hot.status().in_limbo() {
                continue;
            }
            launched.get_or_insert(frame);
            // The current mission and Mission_Move's or Mission_Attack's
            // state.
            let current = hot.mission().current().known();
            let state = matches!(
                current,
                Some(
                    crate::sim::mission::MissionType::Move
                        | crate::sim::mission::MissionType::Attack
                )
            )
            .then(|| crate::sim::aircraft::handler_state(hot.mission()));
            let mission = (current, state);
            let visit = (mission, entity.navigation.nav_com());
            if moves.last().is_none_or(|&(_, last)| last != visit) {
                moves.push((frame, visit));
            }
            let location = position_world_coord(&entity.position);
            highest = highest.max(location.z);
            last_location = Some(location);
            let state = entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.rocket_runtime())
                .expect("the missile flies on its Rocket locomotor")
                .mission_state_for_test();
            if transitions.last().is_none_or(|&(_, last)| last != state) {
                transitions.push((frame, state));
            }
        }
        let launched = launched.expect("the V3 launches its missile");
        let detonated = detonated.expect("the missile detonates");
        let impact = impact.expect("the missile flew");
        let health = runtime
            .simulation
            .test_parts()
            .substrate
            .entities
            .health(target)
            .map_or(0, |h| h.current());
        println!(
            "V3 at {launcher_cell:?}, MTNK at {target_cell:?}: launch frame {launched}, \
             states {transitions:?}, missions {moves:?}, highest Z {highest}, \
             detonation frame {detonated} near {impact:?}, target health {strength} -> \
             {health}, anims {anim_names:?}"
        );
        // The V3's own AI launches the missile at the tank with Move
        // queued; its Unlimbo appends it to the logic vector
        // (`0x0055BAA0`), so it commences Move later in the same pass. The
        // next frame's first Mission_Move visit's Find_Attack_Cell moves
        // the NavCom to a free cell beside the tank (Spawned, the missile
        // may share only a spawner's cell), which the flying Rocket's
        // Move_To ignores. The tracker's Attack, pushed in the launching
        // pass, commences two frames after it, restarting the mission
        // state at Mission_Attack's 0.
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionType::{Attack, Move, Retreat};
        let tank = Some(NavTargetRef::Object { id: target });
        assert_eq!(
            moves[0],
            (launched, ((Some(Move), Some(0)), tank)),
            "{moves:?}"
        );
        let (_, (mission, nav)) = moves[1];
        assert_eq!(mission, (Some(Move), Some(1)), "{moves:?}");
        let Some(NavTargetRef::Cell { rx, ry }) = nav else {
            panic!("Find_Attack_Cell picks a cell: {moves:?}");
        };
        assert!(
            (rx, ry) != target_cell
                && rx.abs_diff(target_cell.0) <= 2
                && ry.abs_diff(target_cell.1) <= 2,
            "a free cell beside the tank: {moves:?}"
        );
        assert_eq!(
            moves[2],
            (launched + 2, ((Some(Attack), Some(0)), nav)),
            "{moves:?}"
        );
        // Once TechnoClass::AI drops the target the weaponless missile cannot
        // fire at, state 10 enters idle mode, which drops the destination
        // and commences Retreat for good; Mission_Retreat's first visit
        // heads for a cell past the playfield's edge.
        let retreat = moves
            .iter()
            .position(|&(_, ((mission, _), _))| mission == Some(Retreat))
            .expect("the missile retreats");
        assert_eq!(
            moves[retreat - 1].1.0,
            (Some(Attack), Some(10)),
            "{moves:?}"
        );
        // While it holds the target, state 1's FindFireLocation finds no
        // cell for a weaponless missile (`0x004197C0`), and the NULL
        // destination clears the NavCom (`0x004D9510`): state 10 follows
        // with none, and its Rate epilogue outlasts the target.
        let attack = &moves[3..retreat];
        assert!(
            attack
                .iter()
                .all(|&(_, ((mission, state), _))| mission == Some(Attack)
                    && matches!(state, Some(1 | 10))),
            "{moves:?}"
        );
        assert_eq!(
            attack.iter().any(|&(_, ((_, state), _))| state == Some(1)),
            held,
            "{moves:?}"
        );
        for pair in attack.windows(2) {
            if pair[0].1.0.1 == Some(1) {
                assert_eq!(pair[1].1, ((Some(Attack), Some(10)), None), "{moves:?}");
            }
        }
        assert_eq!(moves[retreat].1, ((Some(Retreat), None), None), "{moves:?}");
        assert!(
            moves[retreat..]
                .iter()
                .all(|&(_, (mission, _))| mission == (Some(Retreat), None)),
            "Retreat holds: {moves:?}"
        );
        let Some((_, (_, Some(NavTargetRef::Cell { rx, ry })))) = moves.get(retreat + 1) else {
            panic!("Mission_Retreat picks an edge cell: {moves:?}");
        };
        let sim = &runtime.simulation;
        assert!(
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(*rx), i32::from(*ry)),
                sim.playfield_bounds(),
                sim.test_parts().map.resolved_terrain.as_ref(),
            ),
            "the edge cell lies past the playfield: {moves:?}"
        );
        // Move_To starts the tilt; the climb follows TiltFrames later.
        assert_eq!(transitions[0].1, 2);
        assert_eq!(transitions[1], (transitions[0].0 + tilt_frames as u64, 3));
        assert_eq!(transitions[2].1, 4);
        assert!(highest >= altitude, "the climb reaches the cruise altitude");
        let center = [
            i32::from(target_cell.0) * 256 + 128,
            i32::from(target_cell.1) * 256 + 128,
        ];
        assert!(
            (impact.x - center[0]).abs() <= 384 && (impact.y - center[1]).abs() <= 384,
            "the missile comes down on the tank"
        );
        assert!(health < strength, "the impact damages the target");
        for name in ["V3TAKOFF", "V3TRAIL"] {
            assert!(anim_names.contains(name), "{name} puffs are constructed");
        }
    }
}

/// Open water for a Dreadnought (its 5x5 neighbourhood all water, with no
/// bridge) and flat walkable In_Bounds ground `distance` cells east or
/// west of it for a target, with the playfield around both and the path
/// between them.
fn naval_sites(
    scenario: &crate::headless_scenario::HeadlessScenario,
    distance: u16,
) -> Vec<((u16, u16), (u16, u16))> {
    let sim = scenario.sim();
    let terrain = sim.test_parts().map.resolved_terrain.as_ref().unwrap();
    let navigation = sim.path_grid().unwrap();
    let in_playfield = |x: i32, y: i32| {
        crate::sim::world::sim_map_services::map_cell_in_bounds(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            (x as i16, y as i16),
        ) && crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (x, y),
            sim.playfield_bounds(),
            Some(terrain),
        )
    };
    let open_water = |x: u16, y: u16| {
        (-2..=2).all(|dx| {
            (-2..=2).all(|dy| {
                let (cx, cy) = (i32::from(x) + dx, i32::from(y) + dy);
                in_playfield(cx, cy)
                    && terrain.cell(cx as u16, cy as u16).is_some_and(|cell| {
                        cell.land_type == LandType::Water.as_index()
                            && !cell.bridge_facts.has_structural_bridge()
                    })
            })
        }) && sim.test_parts().substrate.occupancy.get(x, y).is_none()
    };
    let open_ground = |x: u16, y: u16| {
        (-3..=3).all(|d| in_playfield(i32::from(x) + d, i32::from(y) + d))
            && terrain.cell(x, y).is_some_and(|cell| {
                cell.slope_type == 0
                    && cell.land_type != LandType::Water.as_index()
                    && !cell.bridge_facts.has_structural_bridge()
            })
            && navigation
                .cell(x, y)
                .is_some_and(|cell| cell.ground_walkable)
            && sim.test_parts().substrate.occupancy.get(x, y).is_none()
    };
    terrain
        .cells()
        .iter()
        .filter(|cell| open_water(cell.rx, cell.ry))
        .flat_map(|cell| {
            let (x, y) = (cell.rx, cell.ry);
            [x.checked_add(distance), x.checked_sub(distance)]
                .into_iter()
                .flatten()
                .filter(move |&tx| {
                    let (lo, hi) = (x.min(tx), x.max(tx));
                    (lo..=hi).all(|cx| in_playfield(i32::from(cx), i32::from(y)))
                })
                .map(move |tx| ((x, y), (tx, y)))
        })
        .filter(|&(_, (tx, ty))| open_ground(tx, ty))
        .collect()
}

/// A Dreadnought on retail Lost Lake force-attacks a Soviet MCV ashore
/// through an ordinary command: each volley's two missiles leave 20
/// frames apart (the SpawnTimer), every missile comes down on the MCV,
/// and the pool rebuilds itself for a second volley (`SpawnRegenRate=`).
/// The pieces' native comparisons are the manager's
/// (`spawn_manager::oracle_tests`), the launch coordinate's
/// (`tools/projectile_oracle/ifv_fire_coord.json`), the DMisl flight's
/// (`movement::rocket_movement::tests`) and the tracker's
/// (`kamikaze::tests`); this run claims no whole-volley native comparison.
#[test]
#[ignore = "requires the configured retail install and stock Lostlake.mmx"]
fn retail_dreadnought_volleys_land_on_the_target_and_regenerate() {
    let retail = std::env::var("RA2_DIR")
        .map(std::path::PathBuf::from)
        .expect("RA2_DIR names the retail install");
    let mut scenario = crate::headless_scenario::load(&retail, "Lostlake.mmx", 0x0B21_D6E5)
        .expect("load retail Lost Lake through the production loader");
    let candidates = naval_sites(&scenario, 15);
    let owner = scenario
        .sim()
        .test_parts().session
        .current_house()
        .expect("launch house");
    let owner_name = scenario.sim().test_parts().interner.resolve(owner).to_owned();
    let runtime = &mut scenario.runtime;
    let rules = &runtime.resources.rules;
    let regen_rate = rules.object("DRED").expect("[DRED]").spawn_regen_rate as u64;
    let sim = &mut runtime.simulation;
    let ((dred_cell, target_cell), dred, target) = candidates
        .into_iter()
        .find_map(|(launcher, target)| {
            let mcv = sim.spawn_object("SMCV", &owner_name, target.0, target.1, 0, rules)?;
            match sim.spawn_object("DRED", &owner_name, launcher.0, launcher.1, 0, rules) {
                Some(dred) => Some(((launcher, target), dred, mcv)),
                None => {
                    sim.uninit(mcv);
                    None
                }
            }
        })
        .expect("Lost Lake admits a Dreadnought on open water and an MCV ashore");
    sim.resolve_type_handles(rules);
    let strength = sim.test_parts().substrate.entities.health(target).unwrap().current();
    let dred_start = position_world_coord(&sim.test_parts_mut().substrate.entities.get(dred).unwrap().position);
    // (launch frame, slot, missile), and each missile's detonation frame
    // and last location.
    let mut launches = Vec::new();
    let mut landed = std::collections::BTreeMap::new();
    let mut flying = std::collections::BTreeMap::new();
    let mut health_log = vec![(0, strength)];
    for frame in 0..2400u64 {
        let commands = if frame == 0 {
            vec![CommandEnvelope::new(
                owner,
                runtime.simulation.test_parts().session.tick() + 1,
                Command::Attack {
                    attacker_id: dred,
                    target_id: target,
                },
            )]
        } else {
            Vec::new()
        };
        runtime
            .advance_frame_for_tooling(&commands, SIM_TICK_MS)
            .expect("advance production frame");
        let sim = &runtime.simulation;
        let slots = sim
            .test_parts()
            .substrate
            .spawn_managers
            .get(dred)
            .map(|m| m.slots().to_vec())
            .unwrap_or_default();
        for (slot, missile) in slots
            .iter()
            .enumerate()
            .filter_map(|(slot, s)| Some((slot, s.spawn()?)))
        {
            let out = sim
                .test_parts()
                .substrate
                .entities
                .status(missile)
                .is_some_and(|status| !status.in_limbo());
            if out && !flying.contains_key(&missile) && !landed.contains_key(&missile) {
                launches.push((frame, slot, missile));
                flying.insert(missile, None);
            }
        }
        for (&missile, last) in flying.iter_mut() {
            match sim
                .test_parts()
                .substrate
                .entities
                .get_with_status(missile)
                .filter(|(_, status)| status.is_object_alive())
            {
                Some((e, _)) => *last = Some(position_world_coord(&e.position)),
                None => {
                    landed.insert(missile, (frame, *last));
                }
            }
        }
        flying.retain(|missile, _| !landed.contains_key(missile));
        let health = sim
            .test_parts()
            .substrate
            .entities
            .get_with_hot(target)
            .filter(|(_, hot)| hot.status().is_object_alive())
            .map_or(0, |(_, hot)| hot.health().current());
        if health_log.last().is_some_and(|&(_, last)| last != health) {
            health_log.push((frame, health));
        }
        if health == 0 || landed.len() >= 4 {
            break;
        }
    }
    let sim = &runtime.simulation;
    let dred_end = position_world_coord(&sim.test_parts().substrate.entities.get(dred).unwrap().position);
    println!(
        "DRED at {dred_cell:?}, SMCV at {target_cell:?}: launches {launches:?}, \
         landings {landed:?}, target health {health_log:?}, DRED moved {}",
        (dred_start.x, dred_start.y) != (dred_end.x, dred_end.y)
    );
    assert!(launches.len() >= 4, "two volleys launch: {launches:?}");
    for volley in launches.chunks(2).take(2) {
        assert_eq!(
            (volley[0].1, volley[1].1, volley[1].0 - volley[0].0),
            (0, 1, 20),
            "slot 0 then slot 1, 20 frames apart: {launches:?}"
        );
    }
    assert!(
        launches[2].0 - launches[1].0 >= regen_rate,
        "the second volley waits out the regeneration: {launches:?}"
    );
    let center = [
        i32::from(target_cell.0) * 256 + 128,
        i32::from(target_cell.1) * 256 + 128,
    ];
    for &(frame, location) in landed.values() {
        let location = location.expect("each missile flew");
        assert!(
            (location.x - center[0]).abs() <= 512 && (location.y - center[1]).abs() <= 512,
            "each missile comes down on the MCV at frame {frame}: {location:?}"
        );
    }
    let mut landing_frames: Vec<u64> = landed.values().map(|&(frame, _)| frame).collect();
    landing_frames.sort_unstable();
    let damage_frames: Vec<u64> = health_log[1..].iter().map(|&(frame, _)| frame).collect();
    assert_eq!(
        damage_frames, landing_frames,
        "each detonation damages the target in its own frame: {health_log:?}"
    );
    assert_eq!(
        (dred_start.x, dred_start.y),
        (dred_end.x, dred_end.y),
        "the Dreadnought fires from where it stands"
    );
}

/// An Aircraft Carrier on retail Lost Lake force-attacks a Soviet MCV
/// ashore through an ordinary command. Its three Hornets
/// (`SpawnsNumber=3`) launch, strike, come home, are taken in to reload
/// and, the order standing, launch again. The wing launches one Hornet a
/// pass and holds the early ones InFlight; the manager's status pass
/// (`0x006B796A..`) sends the wing to attack in the pass that launches
/// the last, so that one is never seen InFlight. Each bomb (`HornetBomb`,
/// `NormalBomb` ROT 1) leaves at the weapon's speed, 76 leptons a frame,
/// aimed at the MCV (`AircraftClass::Fire_At`'s ROT 1 course), where
/// TechnoClass::FireAt alone would launch it at 1. The pieces' native
/// comparisons are Fire_At's (`aircraft::fire_at::tests`), the
/// manager's (`spawn_manager::oracle_tests`) and Mission_Attack's
/// (`aircraft::attack_mission_tests`); this run claims no whole-sortie
/// native comparison.
#[test]
#[ignore = "requires the configured retail install and stock Lostlake.mmx"]
fn retail_carrier_hornets_strike_reload_and_launch_again() {
    use crate::sim::spawn_manager::SpawnSlotState;
    let retail = std::env::var("RA2_DIR")
        .map(std::path::PathBuf::from)
        .expect("RA2_DIR names the retail install");
    let mut scenario = crate::headless_scenario::load(&retail, "Lostlake.mmx", 0x0B21_D6E5)
        .expect("load retail Lost Lake through the production loader");
    let candidates = naval_sites(&scenario, 12);
    let owner = scenario.sim().test_parts().session.current_house().expect("order house");
    let owner_name = scenario.sim().test_parts().interner.resolve(owner).to_owned();
    let runtime = &mut scenario.runtime;
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    let ((carrier_cell, target_cell), carrier, target) = candidates
        .into_iter()
        .find_map(|(ship, ashore)| {
            let mcv = sim.spawn_object("SMCV", &owner_name, ashore.0, ashore.1, 0, rules)?;
            match sim.spawn_object("CARRIER", &owner_name, ship.0, ship.1, 0, rules) {
                Some(carrier) => Some(((ship, ashore), carrier, mcv)),
                None => {
                    sim.uninit(mcv);
                    None
                }
            }
        })
        .expect("Lost Lake admits a Carrier on open water and an MCV ashore");
    sim.resolve_type_handles(rules);
    let strength = sim.test_parts().substrate.entities.health(target).unwrap().current();
    // Each slot's states in order, and each bomb's Hornet and the speed
    // and heading it was first seen with.
    let mut states: Vec<Vec<SpawnSlotState>> = Vec::new();
    let mut bombs = std::collections::BTreeMap::new();
    // A docked Hornet taking off, seen InFlight or already Attacking.
    let launches = |seen: &[SpawnSlotState]| {
        use SpawnSlotState::*;
        seen.windows(2)
            .filter(|pair| pair[0] == ReadyDocked && matches!(pair[1], InFlight | Attacking))
            .count()
    };
    for frame in 0..4000u64 {
        let commands = if frame == 0 {
            vec![CommandEnvelope::new(
                owner,
                runtime.simulation.test_parts().session.tick() + 1,
                Command::Attack {
                    attacker_id: carrier,
                    target_id: target,
                },
            )]
        } else {
            Vec::new()
        };
        runtime
            .advance_frame_for_tooling(&commands, SIM_TICK_MS)
            .expect("advance production frame");
        let sim = &runtime.simulation;
        let slots = sim
            .test_parts()
            .substrate
            .spawn_managers
            .get(carrier)
            .map(|m| m.slots().to_vec())
            .unwrap_or_default();
        states.resize(slots.len(), Vec::new());
        for (seen, slot) in states.iter_mut().zip(&slots) {
            if seen.last() != Some(&slot.state()) {
                seen.push(slot.state());
            }
        }
        let hornets: BTreeSet<u64> = slots.iter().filter_map(|slot| slot.spawn()).collect();
        let goal = [
            i32::from(target_cell.0) * 256 + 128,
            i32::from(target_cell.1) * 256 + 128,
        ];
        for (&id, bomb) in sim.test_parts().projectiles.iter() {
            if hornets.contains(&bomb.source_id()) && !bombs.contains_key(&id) {
                let [x, y, z] = bomb.velocity().native().map(|v| f64::from_bits(v.bits()));
                let toward = [goal[0] - bomb.position().x, goal[1] - bomb.position().y];
                let aim = x * f64::from(toward[0]) + y * f64::from(toward[1]);
                bombs.insert(
                    id,
                    (frame, bomb.source_id(), (x * x + y * y + z * z).sqrt(), aim),
                );
            }
        }
        if states.len() == 3 && states.iter().all(|seen| launches(seen) >= 2) {
            break;
        }
    }
    let sim = &runtime.simulation;
    let health = sim
        .test_parts()
        .substrate
        .entities
        .get_with_hot(target)
        .filter(|(_, hot)| hot.status().is_object_alive())
        .map_or(0, |(_, hot)| hot.health().current());
    println!(
        "CARRIER at {carrier_cell:?}, SMCV at {target_cell:?}: slot states {states:?}, \
         bombs {bombs:?}, MCV {health}/{strength}"
    );
    use SpawnSlotState::*;
    assert_eq!(states.len(), 3, "three Hornets");
    for seen in &states {
        let flown: Vec<SpawnSlotState> = seen
            .iter()
            .copied()
            .filter(|&state| state != InFlight)
            .collect();
        let sortie = [ReadyDocked, Attacking, ComingHome, Reloading, ReadyDocked];
        assert!(
            flown.windows(sortie.len()).any(|window| window == sortie) && launches(seen) >= 2,
            "each Hornet strikes, comes home, reloads and launches again: {states:?}"
        );
    }
    assert!(
        states
            .iter()
            .filter(|seen| seen.contains(&InFlight))
            .count()
            >= 2,
        "the early launches wait InFlight for the last: {states:?}"
    );
    let hornets: BTreeSet<u64> = bombs.values().map(|&(_, hornet, _, _)| hornet).collect();
    assert_eq!(hornets.len(), 3, "each Hornet bombs: {bombs:?}");
    for &(frame, _, speed, aim) in bombs.values() {
        assert!(
            (speed - 76.0).abs() < 2.0 && aim > 0.0,
            "a bomb leaves at 76 toward the MCV (frame {frame}): {bombs:?}"
        );
    }
    assert!(health < strength, "the bombs damage the MCV");
}

/// Two enemy Flak Tracks beside a V3 Launcher on retail Hills shoot its
/// rocket down in flight, through bound runtime frames. The launcher is
/// the computer's and the Flak Tracks are the player's: a human House's
/// idle Flak Track guards, taking only what it can fire at, where a
/// computer's Area Guard would go for the launcher. The rocket is a
/// target only once the climb has put it in the
/// AircraftTracker. The killing hit plays its `Explosion=` anim, and
/// Crash keeps the rocket alive with no Health and drops it from every
/// Flak Track (`AircraftClass::ReceiveDamage @ 0x004165C0`). The next
/// frame's Process tail (`0x00662D74..0x00662FE1`) detonates it in the
/// air, short of the target. The kill does not touch the launcher: its
/// slot was freed when the rocket's KamikazeWait ran out, and it rebuilds
/// the rocket `SpawnRegenRate=` after that. The pieces' evidence stays
/// with their owners: the scan (`combat::greatest_threat`), the crash
/// (`tools/spatial_oracle/aircraft_crash.py`), the flight
/// (`movement::rocket_movement::tests`) and the manager
/// (`spawn_manager::oracle_tests`). This run claims no
/// whole-interception native comparison.
#[test]
#[ignore = "requires the configured retail install and stock Hills.mmx"]
fn retail_flak_tracks_shoot_down_a_v3_rocket_in_flight() {
    use crate::sim::spawn_manager::SpawnSlotState;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    let retail = std::env::var("RA2_DIR")
        .map(std::path::PathBuf::from)
        .expect("RA2_DIR names the retail install");
    let session = crate::headless_scenario::battle_session(
        "Hills.mmx",
        &[(LaunchCountry::Russia, AiDifficulty::Easy)],
    );
    let mut scenario =
        crate::headless_scenario::load_session(&retail, "Hills.mmx", 0x0B21_D6E5, session)
            .expect("load retail Hills with a computer opponent");
    let owner = scenario
        .sim()
        .test_parts().session
        .current_house()
        .expect("launch house");
    let owner_name = scenario.sim().test_parts().interner.resolve(owner).to_owned();
    let enemy = scenario
        .sim()
        .test_parts().houses
        .iter()
        .find(|(name, house)| **name != owner && !house.multiplay_passive())
        .map(|(name, _)| *name)
        .expect("the computer house");
    let enemy_name = scenario.sim().test_parts().interner.resolve(enemy).to_owned();
    // The computer deploys its MCV in the first frames, and its new
    // Construction Yard sends every ground Techno it owns to its base
    // (`UnitClass::Deploy` -> `HouseClass::MoveGroundForcesToBase` at
    // `0x00739926`), so the launcher arrives after it.
    let has_yard = |scenario: &crate::headless_scenario::HeadlessScenario| {
        scenario.sim().test_parts().substrate.entities.values().any(|entity| {
            entity.owner() == enemy
                && entity.category().is_structure()
        })
    };
    for _ in 0..300 {
        if has_yard(&scenario) {
            break;
        }
        scenario
            .runtime
            .advance_frame_for_tooling(&[], SIM_TICK_MS)
            .expect("advance production frame");
    }
    assert!(has_yard(&scenario), "the computer deploys its MCV");
    let candidates = sites(&scenario);
    let runtime = &mut scenario.runtime;
    let rules = &runtime.resources.rules;
    let regen_rate = rules.object("V3").expect("[V3]").spawn_regen_rate as u64;
    let explosions: BTreeSet<String> = rules
        .object("V3ROCKET")
        .expect("[V3ROCKET]")
        .explosion_anims
        .iter()
        .map(|name| name.to_ascii_uppercase())
        .collect();
    let sim = &mut runtime.simulation;
    // The first site that admits the V3, its target and both Flak Tracks,
    // which stand halfway along the path, two cells either side of it.
    let ((launcher_cell, target_cell), v3, target, flak) = candidates
        .into_iter()
        .find_map(|(launcher, target)| {
            let mut placed = Vec::new();
            let tank = sim.spawn_object("MTNK", &owner_name, target.0, target.1, 0, rules);
            placed.extend(tank);
            let v3 = sim.spawn_object("V3", &enemy_name, launcher.0, launcher.1, 0, rules);
            placed.extend(v3);
            let flak: Vec<_> = [launcher.1 - 2, launcher.1 + 2]
                .into_iter()
                .filter_map(|y| {
                    sim.spawn_object("HTK", &owner_name, launcher.0 + 5, y, 0, rules)
                })
                .collect();
            placed.extend(flak.iter().copied());
            match (tank, v3, flak.len()) {
                (Some(tank), Some(v3), 2) => Some(((launcher, target), v3, tank, flak)),
                _ => {
                    for id in placed {
                        sim.uninit(id);
                    }
                    None
                }
            }
        })
        .expect("Hills admits a V3, its target and two Flak Tracks");
    sim.resolve_type_handles(rules);
    // An Attack command from the computer House does not reach its V3
    // here, so it takes its target and Attack through their owners.
    sim.assign_target_represented(
        v3,
        Some(crate::sim::combat::TargetKind::Entity(target)),
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .expect("the V3 takes the tank as its target");
    let now = sim.test_parts_mut().session.binary_frame();
    let attack =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Attack);
    sim.substrate_mut_for_test()
        .mission_assign_exact(v3, attack, now)
        .expect("the V3 takes Attack");
    let _ = sim.substrate_mut_for_test().mission_commence_exact(v3, now);
    let strength = sim.test_parts().substrate.entities.health(target).unwrap().current();
    let target_z =
        position_world_coord(&sim.test_parts_mut().substrate.entities.get(target).unwrap().position).z;
    let missile = sim
        .test_parts()
        .substrate
        .spawn_managers
        .get(v3)
        .and_then(|m| m.slots()[0].spawn())
        .expect("the V3 builds its missile");
    let mut seen_anims: BTreeSet<_> = sim.anims().map(|(&id, _)| id).collect();
    let mut tracked = None;
    let mut freed = None;
    let mut acquired = None;
    let mut killed = None;
    let mut detonated = None;
    let mut refilled = None;
    let mut death_anims = Vec::new();
    let mut detonation_anims = Vec::new();
    let mut last_location = None;
    for frame in 0..1500u64 {
        runtime
            .advance_frame_for_tooling(&[], SIM_TICK_MS)
            .expect("advance production frame");
        let sim = &runtime.simulation;
        let new_anims: Vec<(String, crate::sim::anim_class::AnimWorldCoord)> = sim
            .anims()
            .filter(|(id, _)| !seen_anims.contains(*id))
            .map(|(_, anim)| {
                (
                    sim.test_parts().interner.resolve(anim.type_id()).to_ascii_uppercase(),
                    anim.world_coord(),
                )
            })
            .collect();
        seen_anims.extend(sim.anims().map(|(&id, _)| id));
        let slot = sim
            .test_parts()
            .substrate
            .spawn_managers
            .get(v3)
            .map(|m| m.slots()[0].clone())
            .expect("the V3's slot");
        assert_eq!(
            sim.test_parts().substrate.entities.health(target).unwrap().current(),
            strength,
            "the rocket never reaches the target"
        );
        if slot.state() == SpawnSlotState::Regenerating {
            freed.get_or_insert(frame);
        }
        if detonated.is_some() {
            if slot.state() == SpawnSlotState::ReadyDocked && slot.spawn().is_some() {
                refilled = Some(frame);
                break;
            }
            continue;
        }
        let Some((entity, hot)) = sim
            .test_parts()
            .substrate
            .entities
            .get_with_hot(missile)
            .filter(|(_, hot)| hot.status().is_object_alive())
        else {
            detonated = Some(frame);
            detonation_anims = new_anims;
            continue;
        };
        last_location = Some(position_world_coord(&entity.position));
        let targeted = flak.iter().any(|&id| {
            sim.test_parts().substrate.entities.attack_target_of(id)
                == Some(crate::sim::combat::TargetKind::Entity(missile))
        });
        if sim
            .test_parts()
            .substrate
            .entities
            .air_spatial_bucket(missile)
            .is_some()
        {
            tracked.get_or_insert(frame);
        }
        if targeted && acquired.is_none() {
            assert!(
                tracked.is_some(),
                "a Flak Track targets the rocket only once it is in the AircraftTracker"
            );
            acquired = Some(frame);
        }
        if hot.health().current() == 0 && killed.is_none() {
            killed = Some(frame);
            death_anims = new_anims;
            assert!(
                entity.crash.is_crashing(),
                "Crash keeps the dead rocket alive"
            );
            assert!(
                flak.iter().all(|&id| sim
                    .test_parts()
                    .substrate
                    .entities
                    .attack_target_of(id)
                    .is_none()),
                "Crash's Detach_All drops the rocket from every Flak Track"
            );
        }
    }
    println!(
        "V3 at {launcher_cell:?}, MTNK at {target_cell:?}, flak {flak:?}: tracked {tracked:?}, \
         slot freed {freed:?}, acquired {acquired:?}, killed {killed:?}, detonated {detonated:?} at \
         {last_location:?}, refilled {refilled:?}; death anims {death_anims:?}, \
         detonation anims {detonation_anims:?}"
    );
    let (tracked, acquired) = (
        tracked.unwrap(),
        acquired.expect("a Flak Track acquires it"),
    );
    let killed = killed.expect("the Flak Tracks shoot the rocket down");
    assert!(tracked <= acquired && acquired < killed);
    assert_eq!(
        detonated,
        Some(killed + 1),
        "the next frame's Process detonates the dead rocket"
    );
    assert!(
        death_anims
            .iter()
            .any(|(name, _)| explosions.contains(name)),
        "the killing hit plays an `Explosion=` anim: {death_anims:?}"
    );
    let location = last_location.unwrap();
    assert!(
        detonation_anims
            .iter()
            .any(|(_, coord)| (coord.x - location.x).abs() <= 256
                && (coord.y - location.y).abs() <= 256
                && coord.z > target_z + 128),
        "the rocket explodes in the air where it fell: {detonation_anims:?}"
    );
    let freed = freed.expect("the slot frees");
    assert!(freed < killed, "the slot frees before the kill");
    let refilled = refilled.expect("the slot rebuilds its rocket");
    assert!(
        (freed + regen_rate..freed + regen_rate + 20).contains(&refilled),
        "the rocket is rebuilt at the first manager pass after SpawnRegenRate"
    );
}

#[test]
#[ignore = "requires the configured retail install and stock XMP08T2"]
fn dreadnought_overshoot_after_scatter_and_move() {
    let retail = std::path::PathBuf::from(std::env::var("RA2_DIR").unwrap());
    let flight = |fix: bool, scatter: bool| {
        let mut scenario = crate::headless_scenario::load(&retail, "XMP08T2", 0x0B21_D6E5).unwrap();
        let runtime = &mut scenario.runtime;
        runtime.resources_mut().rules.general.fix_original_bugs = fix;
        let sim = &mut runtime.simulation;
        let owner = sim.test_parts().session.current_house().unwrap();
        let name = sim.test_parts().interner.resolve(owner).to_owned();
        let (x, y, tx) = if scatter { (51, 48, 60) } else { (54, 45, 39) };
        let ship = sim
            .spawn_object("DRED", &name, x, y, 0, &runtime.resources.rules)
            .unwrap();
        sim.resolve_type_handles(&runtime.resources.rules);
        let missiles: Vec<_> = sim
            .test_parts()
            .substrate
            .spawn_managers
            .get(ship)
            .unwrap()
            .slots()
            .iter()
            .map(|slot| slot.spawn().unwrap())
            .collect();
        assert_eq!(missiles.len(), 2);
        let mut tracks = [Vec::new(), Vec::new()];
        for frame in 0..if scatter { 1120 } else { 310 } {
            let command = match frame {
                0 => Some(Command::ForceAttackCell {
                    attacker_id: ship,
                    target_rx: tx,
                    target_ry: y,
                }),
                1..=10 if scatter => Some(Command::Scatter { entity_id: ship }),
                11 if scatter => Some(Command::Move {
                    entity_id: ship,
                    target_rx: tx,
                    target_ry: y,
                }),
                _ => None,
            };
            let tick = runtime.simulation.test_parts().session.tick() + 1;
            let commands: Vec<_> = command
                .into_iter()
                .map(|cmd| CommandEnvelope::new(owner, tick, cmd))
                .collect();
            runtime
                .advance_frame_for_tooling(&commands, SIM_TICK_MS)
                .unwrap();
            let parts = runtime.simulation.test_parts();
            for (&id, track) in missiles.iter().zip(&mut tracks) {
                if let Some((entity, _)) = parts
                    .substrate
                    .entities
                    .get_with_status(id)
                    .filter(|(_, status)| status.is_object_alive() && !status.in_limbo())
                {
                    track.push((frame, position_world_coord(&entity.position)));
                }
            }
        }
        tracks
    };
    let normal = flight(false, false);
    assert!(
        normal
            .iter()
            .all(|t| t.last().is_some_and(|(f, _)| *f < 300))
    );
    assert_eq!(normal, flight(true, false));
    let original = flight(false, true);
    let fixed = flight(true, true);
    for (stuck, ended) in original.iter().zip(&fixed) {
        assert_eq!(stuck.last().unwrap().0, 1119);
        assert_eq!(stuck.last().unwrap().1, stuck[stuck.len() - 21].1);
        assert!(
            ended.last().is_some_and(|(f, _)| (600..700).contains(f)),
            "missed dive should end before the boundary: {:?}",
            ended.last()
        );
        // Removing the first missile can shift the second by one tick.
        // Both paths must match through the approach and initial dive.
        for (a, b) in ended.iter().zip(stuck).take_while(|(a, _)| a.0 <= 630) {
            assert_eq!(a, b);
        }
        let last = ended.last().unwrap().1;
        assert!(stuck.windows(2).any(|pair| {
            pair[0].1 == last && pair[1].1.z == last.z && pair[1].1.x < last.x
        }));
    }
}

/// A force attack on a grounded aircraft. It leaves during the launch
/// sequence, either for a distant cell or for a second airfield.
fn departing_target(launcher: &str) {
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionType;
    let v3 = launcher == "V3";
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let (map, origin, start) = if v3 {
        ("XMP08T2.MAP", (43, 34), (53, 34))
    } else {
        ("XMP14T2.MAP", (44, 68), (59, 68))
    };
    let mut scenario = crate::headless_scenario::load(&retail, map, 0x0B21_D6E5).unwrap();
    let owner = scenario.sim().test_parts().session.current_house().unwrap();
    let name = scenario
        .sim()
        .test_parts()
        .interner
        .resolve(owner)
        .to_owned();
    let runtime = &mut scenario.runtime;
    let rules = &mut std::sync::Arc::get_mut(&mut runtime.resources)
        .unwrap()
        .rules;
    rules.general.fix_original_bugs = true;
    let sim = &mut runtime.simulation;
    let mut spawn = |kind: &str, (x, y)| sim.spawn_object(kind, &name, x, y, 0, rules).unwrap();
    let target = spawn(if v3 { "SHAD" } else { "ORCA" }, start);
    let parent = spawn(launcher, origin);
    let pads = (!v3).then(|| [spawn("GAAIRC", (61, 69)), spawn("GAAIRC", (95, 121))]);
    sim.resolve_type_handles(rules);
    let children: Vec<_> = sim
        .test_parts()
        .substrate
        .spawn_managers
        .get(parent)
        .unwrap()
        .slots()
        .iter()
        .map(|slot| slot.spawn().unwrap())
        .collect();
    let mut launched = false;
    let mut attacked = false;
    for frame in 0..900 {
        let order = match frame {
            0 | 421 if !v3 => Some(Command::clicked_mission(
                target,
                MissionType::Enter,
                TargetKind::Entity(pads.unwrap()[usize::from(frame != 0)]),
            )),
            400 => Some(Command::Attack {
                attacker_id: parent,
                target_id: target,
            }),
            425 if v3 => Some(Command::Move {
                entity_id: target,
                target_rx: 85,
                target_ry: 103,
            }),
            _ => None,
        };
        let tick = runtime.simulation.test_parts().session.tick() + 1;
        let commands = order.map(|cmd| CommandEnvelope::new(owner, tick, cmd));
        runtime
            .advance_frame_for_tooling(commands.as_slice(), SIM_TICK_MS)
            .unwrap();
        let parts = runtime.simulation.test_parts();
        let entities = &parts.substrate.entities;
        let child = children[usize::from(launcher == "DRED")];
        let (unit, hot) = entities.get_with_hot(child).unwrap();
        if hot.status().in_limbo() {
            if launched {
                assert!(attacked);
                assert!(entities.get(target).unwrap().position.ry() > start.1 + 10);
                return;
            }
            continue;
        }
        launched = true;
        if launcher == "CARRIER" {
            attacked |= hot.mission().current().known() == Some(MissionType::Attack);
            continue;
        }
        let dest = unit
            .locomotor
            .as_ref()
            .unwrap()
            .rocket_runtime()
            .unwrap()
            .destination();
        let plane = entities.get(target).unwrap();
        assert!(plane.navigation.nav_com().is_some());
        assert_eq!(
            (dest.x / 256, dest.y / 256),
            (
                i32::from(plane.position.rx()),
                i32::from(plane.position.ry())
            )
        );
        return;
    }
    panic!("{launcher} failed to launch or recall its aircraft");
}

#[test]
#[ignore = "requires retail XMP08T2"]
fn moving_spawn_targets_v3_ignores_the_jumpjets_waypoint() {
    departing_target("V3");
}

#[test]
#[ignore = "requires retail XMP14T2"]
fn moving_spawn_targets_second_missile_has_an_aim_during_transfer() {
    departing_target("DRED");
}

#[test]
#[ignore = "requires retail XMP14T2"]
fn moving_spawn_targets_hornets_return_before_the_plane_lands() {
    departing_target("CARRIER");
}
