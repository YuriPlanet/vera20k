//! Explicit orders during a parachute drop. Retain engine acquisition otherwise.
use super::*;

// Retain a shot within a tier, but never let a decoy draw the battery
// away from a higher priority contact.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Strike,
    AirCombat,
    EmptyAircraft,
    Parachute,
}

fn descending(sim: &Simulation, e: &Seen) -> bool {
    e.kind == Kind::Infantry
        && sim
            .entities()
            .get(e.id)
            .is_some_and(|u| u.is_falling_down() && u.is_parachuted())
}

fn can_fire(sim: &Simulation, rules: &RuleSet, gun: &Own, target: &Seen) -> bool {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let Some(ent) = sim.entities().get(gun.id) else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(gun.type_id, rules) else {
        return false;
    };
    let Some(mission) = sim.entities().mission(gun.id) else {
        return false;
    };
    let facts = combat_weapon::attacker_facts(ent, mission, ty);
    let Some((_, Some(choice))) = combat_weapon::select_weapon_against_in_query(
        rules,
        ent,
        ty,
        &facts,
        Some(&TargetKind::Entity(target.id)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
        Some(sim.house_alliances()),
    ) else {
        return false;
    };
    let w = choice.weapon;
    let d = i64::from(distance_sq(gun.cell, target.cell)) * 256 * 256;
    !w.never_use
        && w.damage > 0
        && w.range_leptons > 0
        && d <= i64::from(w.range_leptons).pow(2)
        && d >= i64::from(w.minimum_range_leptons.max(0)).pow(2)
}

pub(super) fn direct(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    orders: &mut Orders<'_>,
) {
    if !view.contacts().any(|e| descending(sim, e)) {
        return;
    }
    let Some(terrain) = sim.resolved_terrain() else {
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    let air: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            let drop = descending(sim, e);
            if e.invulnerable || e.hp <= 0 {
                return None;
            }
            let (unit, status) = sim.entities().get_with_status(e.id)?;
            let missile = unit
                .locomotor
                .as_ref()
                .and_then(|l| l.rocket_runtime())
                .is_some_and(|r| r.is_moving_now());
            if !(drop || p.flies || missile) {
                return None;
            }
            if !crate::sim::movement::air_movement::is_high_flying_in_query(
                unit,
                status,
                &cells,
                Some((rules, sim.interner())),
            ) {
                return None;
            }
            // Empty combat aircraft can rearm. They are still worth
            // intercepting, but a live attack takes precedence.
            let priority = if drop {
                Priority::Parachute
            } else if missile {
                Priority::Strike
            } else if !(p.hits_ground() || p.hits_air()) {
                return None;
            } else if unit.ammo().is_some_and(|a| a.max() > 0 && a.current() <= 0) {
                Priority::EmptyAircraft
            } else if p.hits_ground() {
                Priority::Strike
            } else {
                Priority::AirCombat
            };
            Some((e, p, priority))
        })
        .collect();
    for gun in view
        .own
        .iter()
        .filter(|u| u.kind.building() && !u.in_team && u.hp > 0)
    {
        let Some(p) = profiles.get(gun.type_id).filter(|p| p.hits_air()) else {
            continue;
        };
        if orders.held(gun.id)
            || !sim.entities().get(gun.id).is_some_and(|entity| {
                crate::sim::power_system::is_building_powered(
                    sim.power_states().as_map(),
                    rules,
                    entity,
                    sim.interner(),
                ) && entity
                    .ammo()
                    .is_none_or(|a| a.max() <= 0 || a.current() > 0)
            })
        {
            continue;
        }
        let current = sim
            .entities()
            .attack_target_of(gun.id)
            .and_then(|a| a.object_id());
        // A missile's payload can live in the launcher rules. Never
        // interrupt a live interception just because a parachute opened.
        if current
            .and_then(|id| sim.entities().get(id))
            .and_then(|u| u.locomotor.as_ref())
            .and_then(|loc| loc.rocket_runtime())
            .is_some_and(|r| r.is_moving_now())
        {
            continue;
        }
        let mut in_drop = false;
        let best = air
            .iter()
            .filter_map(|&(e, victim, priority)| {
                let d = distance_sq(gun.cell, e.cell);
                if d > p.air_range.saturating_pow(2)
                    || p.vs_air[victim.armor] <= 0
                    || !can_fire(sim, rules, gun, e)
                {
                    return None;
                }
                in_drop |= priority == Priority::Parachute;
                Some((priority, current != Some(e.id), d, e.id))
            })
            .min();
        if in_drop
            && let Some((priority, _, _, target_id)) = best
            // A dual-purpose gun can already be repelling a ground attack.
            // Do not trade that shot for an unlanded passenger.
            && !(priority == Priority::Parachute && p.hits_ground() && current.and_then(|id|view.contact(id))
                .is_some_and(|e|!descending(sim,e) && profiles.get(e.type_id)
                    .is_some_and(|q|!q.flies && q.hits_ground()) && can_fire(sim,rules,gun,e)))
            && current != Some(target_id)
        {
            orders.push([Command::Attack {
                attacker_id: gun.id,
                target_id,
            }]);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn stationary_guns_prioritize_live_attacks_then_returning_planes_then_drops() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    for tower in ["NASAM", "NAFLAK"] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 64);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let gun = sim.spawn_object(tower, "Russians", 35, 36, 0, r).unwrap();
        let victim = sim.spawn_object("E1", "Americans", 39, 37, 0, r).unwrap();
        let owner = sim.entities().get(gun).unwrap().owner();
        let decide = |s: &Simulation| {
            let profiles = Profiles::new(s.interner(), r);
            let view = View::read(s, r, &profiles, owner, true, true).unwrap();
            let mut orders = Orders::new(owner, s.session().tick(), view.frame);
            direct(s, r, &view, &profiles, &mut orders);
            orders
                .groups()
                .iter()
                .flatten()
                .find(|o| {
                    matches!(o.payload,
                Command::Attack{attacker_id,..} if attacker_id==gun)
                })
                .cloned()
        };
        let target = |s: &Simulation| {
            decide(s).and_then(|o| match o.payload {
                Command::Attack { target_id, .. } => Some(target_id),
                _ => None,
            })
        };
        assert_eq!(target(&sim), None);
        let man = sim.entities_mut_for_test().get_mut(victim).unwrap();
        man.begin_parachute_fall(1500);
        man.set_attached_anim_flag(true);
        assert_eq!(target(&sim), None, "unpowered {tower}");
        let mut power = crate::sim::power_system::PowerState::default();
        power.set_total_output_for_test(500);
        power.set_total_drain_for_test(100);
        sim.power_states_mut_for_test().insert(owner, power);
        assert_eq!(target(&sim), Some(victim), "{tower}");
        // A launcher can carry the warhead definition for its missile.
        let mut raid = sim.clone();
        let rocket = raid
            .spawn_object("CMISL", "Americans", 38, 36, 0, r)
            .unwrap();
        let m = raid.entities_mut_for_test().get_mut(rocket).unwrap();
        m.position.put_z(1200);
        m.locomotor
            .as_mut()
            .unwrap()
            .rocket_runtime_mut()
            .unwrap()
            .set_mission_state_for_test(4);
        raid.entities_mut_for_test()
            .attack_target_mut_for_test(gun)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(victim)));
        assert_eq!(target(&raid), Some(rocket), "incoming missile at {tower}");
        let mut flight = sim.clone();
        let plane = flight
            .spawn_object("ORCA", "Americans", 38, 36, 0, r)
            .unwrap();
        flight
            .entities_mut_for_test()
            .get_mut(plane)
            .unwrap()
            .position
            .put_z(1200);
        flight
            .entities_mut_for_test()
            .attack_target_mut_for_test(gun)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(victim)));
        assert_eq!(target(&flight), Some(plane), "{tower}");
        flight
            .entities_mut_for_test()
            .get_mut(plane)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .decrease_by(99);
        assert_eq!(
            target(&flight),
            Some(plane),
            "empty plane before a drop at {tower}"
        );
        flight
            .entities_mut_for_test()
            .attack_target_mut_for_test(gun)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(plane)));
        assert_eq!(
            target(&flight),
            None,
            "keep tracking the returning plane at {tower}"
        );
        let inbound = flight
            .spawn_object("ORCA", "Americans", 41, 36, 0, r)
            .unwrap();
        flight
            .entities_mut_for_test()
            .get_mut(inbound)
            .unwrap()
            .position
            .put_z(1200);
        assert_eq!(
            target(&flight),
            Some(inbound),
            "loaded before empty at {tower}"
        );
        sim.spawn_object("GAPOWR", "Russians", 29, 29, 0, r)
            .unwrap();
        sim.set_input_delay_ticks(0);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let player = sim.interner().get("Americans");
        sim.session_mut_for_test()
            .set_current_house_for_test(player);
        crate::sim::arena_fixture::discover(&mut sim, victim);
        sim.spawn_object("GAPOWR", "Americans", 19, 15, 0, r)
            .unwrap();
        for _ in 0..4 {
            sim.advance_tick(&[], Some(r), None, None, 33);
        }
        let order = decide(&sim).expect("the drop is in range with no aircraft present");
        let initial = sim.entities().health(victim).unwrap().current();
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::HouseOrder,
            owner,
            &order.payload,
            r,
            Some(r.overlay_registry()),
            &mut crate::sim::world::FrameEffects::empty(),
        )
        .unwrap();
        let mut fired = false;
        for _ in 0..50 {
            let due = sim.take_due_commands();
            sim.advance_tick(&due, Some(r), None, None, 33);
            fired |= sim
                .projectiles()
                .iter()
                .any(|(_, p)| p.source_id() == gun && p.target().object_id() == Some(victim));
            fired |= sim
                .entities()
                .health(victim)
                .is_some_and(|hp| hp.current() < initial)
                && sim
                    .entities()
                    .get(victim)
                    .is_some_and(|u| u.is_falling_down());
            if fired {
                break;
            }
        }
        assert!(fired, "{tower} needs a real shot at the descending unit");
    }
}
