//! Release a hostile vehicle where the crash-state entry query rejects
//! landing. The engine owns gravity, bridge crossing, impact and death.
use super::*;

fn drop_at(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
    let Some((held, status)) = sim.entities().get_with_status(id) else {
        return false;
    };
    let terrain = sim.resolved_terrain();
    if held.category() != crate::map::entities::EntityCategory::Unit
        || crate::sim::movement::air_movement::current_fly_height(held, status.on_bridge(), terrain)
            <= 0
    {
        return false;
    }
    let (x, y) = (held.position.rx(), held.position.ry());
    if terrain
        .and_then(|t| t.cell(x, y))
        .is_none_or(|c| c.bridge_facts.has_structural_bridge())
    {
        return false;
    }
    sim.entry_reads(rules)
        .mover_can_enter(
            id,
            (x as i16, y as i16),
            InfantryEntryArgs::REPAIR,
            EntryQueryMode::CheckLocomotor,
        )
        .is_ok_and(|answer| answer != 0)
}

pub(super) fn release(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    for u in view.army().filter(|u| u.kind == Kind::Vehicle && !u.docked) {
        if orders.held(u.id) {
            continue;
        }
        let Some(id) = sim.entities().get(u.id).and_then(|e| e.lift().target()) else {
            continue;
        };
        if !sim.entities().get(id).is_some_and(|e| {
            e.lift().source() == Some(u.id)
                && e.owner() != view.owner
                && !sim
                    .house_alliances()
                    .is_allied(sim.interner(), view.owner, e.owner())
        }) || !drop_at(sim, rules, id)
        {
            continue;
        }
        if rules.releases_lift_without_beam() {
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        } else {
            // Stock Stop can leave the victim aloft. A real destination
            // releases the lift on both rule paths.
            let Some(reach) = reach_of(sim, profiles, u) else {
                continue;
            };
            let Some(at) = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                .into_iter()
                .find_map(|(dx, dy)| {
                    let c = (
                        u.cell.0.checked_add_signed(dx)?,
                        u.cell.1.checked_add_signed(dy)?,
                    );
                    (reaches(sim, reach, c, 0)
                        && !orders.blocks_ground_cell(c, false)
                        && !view.own.iter().any(|v| v.cell == c))
                    .then_some(c)
                })
            else {
                continue;
            };
            orders.move_to_exact(state, u, at);
        }
        orders.hold(u.id);
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_held_ground_vehicle_is_released_above_water() {
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = rival_arena_with_size(r, 7, 48);
    flood(
        &mut sim,
        r,
        48,
        (0..48).flat_map(|y| (13..=17).map(move |x| (x, y))),
    );
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    sim.set_input_delay_ticks(0);
    let gun = sim.spawn_object("TELE", "Americans", 11, 20, 0, r).unwrap();
    let victim = sim.spawn_object("MTNK", "Russians", 19, 20, 0, r).unwrap();
    let owner = sim.interner().get("Americans").unwrap();
    let profiles = Profiles::new(sim.interner(), r);
    let mut state = ArmyState::default();
    sim.queue_command(crate::sim::command::CommandEnvelope::new(
        owner,
        sim.session().tick() + 1,
        Command::Attack {
            attacker_id: gun,
            target_id: victim,
        },
    ));
    let mut released = false;
    for frame in 0..420 {
        let cmds = sim.take_due_commands();
        sim.advance_tick(&cmds, Some(r), None, None, 33);
        if !sim
            .entities()
            .get_with_core(victim)
            .is_some_and(|(_, c)| c.is_alive())
        {
            break;
        }
        if frame % 30 == 0
            && !released
            && sim.entities().get(gun).unwrap().lift().target() == Some(victim)
        {
            let mut orders = Orders::new(owner, sim.session().tick(), sim.session().binary_frame());
            let v = View::read(&sim, r, &profiles, owner, false, true).unwrap();
            release(&sim, r, &v, &profiles, &mut state, &mut orders);
            if orders.held(gun) {
                assert!((13..=17).contains(&sim.entities().get(victim).unwrap().position.rx()));
                sim.apply_house_order_groups(
                    orders.into_groups(),
                    r,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                released = true;
            }
        }
    }
    assert!(released);
    assert!(
        !sim.entities()
            .get_with_core(victim)
            .is_some_and(|(_, c)| c.is_alive())
    );
}
