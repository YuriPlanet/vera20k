//! Direct stationary fire during drops and when aircraft compete for a shot.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Missile,
    Aircraft,
    Parachute,
    Enduring,
}

// A shot that can finish a plane beats spreading damage. At comparable
// health, prefer a loaded plane by at most a tenth of one volley.
fn effort(hp: i32, damage: i64, empty: bool) -> (i64, i64) {
    let hp = i64::from(hp);
    (
        (hp - 1) / damage,
        hp * 100 / damage + if empty { 10 } else { 0 },
    )
}

fn descending(sim: &Simulation, e: &Seen) -> bool {
    e.kind == Kind::Infantry
        && sim
            .entities()
            .get(e.id)
            .is_some_and(|u| u.is_falling_down() && u.is_parachuted())
}

use super::exchange::volley;

pub(super) fn direct(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    orders: &mut Orders<'_>,
) {
    if !view
        .own
        .iter()
        .any(|u| u.kind.building() && profiles.get(u.type_id).is_some_and(|p| p.hits_air()))
    {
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
            let priority = if drop {
                Priority::Parachute
            } else if missile {
                Priority::Missile
            } else if p.hits_ground() || p.hits_air() {
                Priority::Aircraft
            } else {
                return None;
            };
            let empty = unit.ammo().is_some_and(|a| a.max() > 0 && a.current() <= 0);
            Some((e, p, priority, empty))
        })
        .collect();
    if air.len() < 2 && !air.iter().any(|(_, _, p, _)| *p == Priority::Parachute) {
        return;
    }
    let mut arcs = Vec::new();
    let mut combined = std::collections::BTreeMap::<u64, i64>::new();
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
        let mut list = Vec::new();
        for &(e, victim, priority, empty) in &air {
            let d = distance_sq(gun.cell, e.cell);
            if d > p.air_range.saturating_pow(2) || p.vs_air[victim.armor] <= 0 {
                continue;
            }
            let Some(damage) = volley(sim, rules, gun, e, victim.armor) else {
                continue;
            };
            let total = combined.entry(e.id).or_default();
            *total = total.saturating_add(damage);
            list.push((e, victim, priority, empty, d, damage));
        }
        if !list.is_empty() {
            arcs.push((gun, p, current, list));
        }
    }
    // A single aircraft still belongs to engine acquisition. During a
    // drop, compare a sustained threat with what the entire battery can kill.
    for (gun, p, current, list) in arcs {
        let in_drop = list.iter().any(|t| t.2 == Priority::Parachute);
        if !in_drop && list.iter().filter(|t| t.2 == Priority::Aircraft).count() < 2 {
            continue;
        }
        let best = list
            .into_iter()
            .filter_map(|(e, victim, priority, empty, d, damage)| {
                let hp = orders.budget.left(e);
                if hp <= 0 {
                    return None;
                }
                let priority = if priority == Priority::Aircraft
                    && !victim.airport_bound
                    && in_drop
                    && hp > combined[&e.id].saturating_mul(2)
                    && d > 4
                {
                    Priority::Enduring
                } else {
                    priority
                };
                Some((
                    priority,
                    effort(hp as i32, damage, empty),
                    current != Some(e.id),
                    d,
                    e.id,
                    damage,
                ))
            })
            .min();
        let Some((priority, _, _, _, target_id, damage)) = best else {
            continue;
        };
        // A dual-purpose gun can already be repelling a ground attack.
        if priority != Priority::Missile
            && p.hits_ground()
            && current.and_then(|id| view.contact(id)).is_some_and(|e| {
                !descending(sim, e)
                    && profiles.get(e.type_id).is_some_and(|q| {
                        !q.flies && q.hits_ground() && volley(sim, rules, gun, e, q.armor).is_some()
                    })
            })
        {
            continue;
        }
        orders.budget.reserve(gun.id, target_id, damage);
        if current == Some(target_id) {
            continue;
        }
        orders.push([Command::Attack {
            attacker_id: gun.id,
            target_id,
        }]);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn stationary_guns_finish_aircraft_before_drops_and_break_ties_by_payload() {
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
        let mut siege = sim.clone();
        let heavy = siege
            .spawn_object("ZEP", "Americans", 41, 36, 0, r)
            .unwrap();
        siege
            .entities_mut_for_test()
            .get_mut(heavy)
            .unwrap()
            .position
            .put_z(1200);
        assert_eq!(
            target(&siege),
            Some(victim),
            "clear the drop before a durable flier at {tower}"
        );
        siege
            .entities_mut_for_test()
            .health_mut(heavy)
            .unwrap()
            .set_for_test(1);
        assert_eq!(
            target(&siege),
            Some(heavy),
            "finish a crippled flier at {tower}"
        );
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
        flight
            .entities_mut_for_test()
            .health_mut(plane)
            .unwrap()
            .set_for_test(1);
        flight
            .entities_mut_for_test()
            .attack_target_mut_for_test(gun)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(inbound)));
        assert_eq!(
            target(&flight),
            Some(plane),
            "finish the empty plane at {tower}"
        );
        flight
            .entities_mut_for_test()
            .health_mut(victim)
            .unwrap()
            .set_for_test(0);
        assert_eq!(
            target(&flight),
            Some(plane),
            "same choice without a drop at {tower}"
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

#[test]
fn a_payload_only_breaks_close_calls_within_one_volley_count() {
    assert!(effort(60, 60, true) < effort(61, 60, false));
    assert!(effort(125, 100, true) < effort(195, 100, false));
    assert!(effort(85, 100, false) < effort(80, 100, true));
    assert!(effort(95, 100, true) < effort(60, 30, false));
}
