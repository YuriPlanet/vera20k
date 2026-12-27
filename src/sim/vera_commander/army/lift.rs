//! Release a hostile vehicle where the crash-state entry query rejects
//! landing. The engine owns gravity, bridge crossing, impact and death.
use super::*;

fn drop_at(sim: &Simulation, rules: &RuleSet, id: u64, view: &View) -> bool {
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
    let Some(cell) = terrain.and_then(|t| t.cell(x, y)) else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(held.type_ref(), rules) else {
        return false;
    };
    if cell.bridge_facts.has_structural_bridge() {
        return false;
    }
    // Crash checks the first ground object before asking about terrain.
    // Occupants can be crushed, so never aim at a friendly or a crowd.
    use crate::sim::occupancy::CellObjectMember;
    let head = sim.first_ground_cell_object((x, y));
    let mut building = None;
    if let Some(occ) = sim.occupancy().get(x, y) {
        for o in occ
            .iter_layer(MovementLayer::Ground)
            .filter(|o| o.entity_id != id)
        {
            let Some(e) = sim.entities().get(o.entity_id) else {
                return false;
            };
            if e.category() != crate::map::entities::EntityCategory::Structure
                || e.owner() == view.owner
                || sim
                    .house_alliances()
                    .is_allied(sim.interner(), view.owner, e.owner())
            {
                return false;
            }
            building = Some(o.entity_id);
        }
    }
    if let Some(b) = building {
        return head == Some(CellObjectMember::Entity(b));
    }
    if !matches!(head, Some(CellObjectMember::Terrain(_)))
        && !cell.ground_walk_blocked
        && cell
            .speed_costs
            .cost_for_speed_type(ty.speed_type)
            .is_none_or(|cost| !cost.is_zero())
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
                && sim
                    .houses()
                    .get(&e.owner())
                    .is_some_and(|h| !h.multiplay_passive())
                && !sim
                    .house_alliances()
                    .is_allied(sim.interner(), view.owner, e.owner())
        }) || !drop_at(sim, rules, id, view)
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
fn a_lift_can_end_over_unsafe_ground_or_a_building() {
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    for ground in [
        "water", "rock", "tree", "building", "cliff", "clear", "friendly", "height",
    ] {
        let mut sim = rival_arena_with_size(r, 7, 48);
        sim.intern_rule_type_ids(r);
        sim.resolve_type_handles(r);
        sim.set_input_delay_ticks(0);
        let cells = (0..48).flat_map(|y| (13..=17).map(move |x| (x, y)));
        match ground {
            "water" => flood(&mut sim, r, 48, cells),
            "rock" | "cliff" => {
                use crate::rules::terrain_rules::LandType;
                let rock = r
                    .terrain_rules
                    .semantics_for_land_type(LandType::Rock.as_index())
                    .unwrap();
                let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
                for (x, y) in cells {
                    let cell = terrain.cell_mut_for_test(x, y).unwrap();
                    cell.land_type = LandType::Rock.as_index();
                    cell.base_land_type = cell.land_type;
                    cell.speed_costs = rock.speed_costs;
                    cell.base_speed_costs = cell.speed_costs;
                    cell.ground_walk_blocked = true;
                    cell.base_ground_walk_blocked = true;
                    if ground == "cliff" && x == 13 {
                        for high in 2..13 {
                            terrain.cell_mut_for_test(high, y).unwrap().level = 4;
                        }
                    }
                }
                assert!(sim.rebuild_dynamic_navigation(r));
            }
            "tree" => {
                let trees: Vec<_> = (13..=17)
                    .map(|rx| crate::map::overlay::TerrainObject {
                        rx,
                        ry: 20,
                        name: "TREE01".into(),
                    })
                    .collect();
                assert_eq!(
                    crate::sim::terrain_spawn::construct_terrain_objects(
                        &mut sim, &trees, r, false
                    ),
                    5
                );
            }
            "height" => {
                let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
                for x in 2..13 {
                    for y in 2..46 {
                        terrain.cell_mut_for_test(x, y).unwrap().level = 4;
                    }
                }
                assert!(sim.rebuild_dynamic_navigation(r));
            }
            "building" | "friendly" => {
                sim.spawn_object(
                    "GAWEAP",
                    if ground == "building" {
                        "Russians"
                    } else {
                        "Americans"
                    },
                    14,
                    19,
                    0,
                    r,
                )
                .unwrap();
            }
            _ => {}
        }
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
        let mut lifted = false;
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
                lifted = true;
                let mut orders =
                    Orders::new(owner, sim.session().tick(), sim.session().binary_frame());
                let v = View::read(&sim, r, &profiles, owner, false, true).unwrap();
                release(&sim, r, &v, &profiles, &mut state, &mut orders);
                if orders.held(gun) {
                    let x = sim.entities().get(victim).unwrap().position.rx();
                    if ground == "building" {
                        assert!(
                            sim.occupancy()
                                .first_building_on_layer(x, 20, MovementLayer::Ground)
                                .is_some()
                        );
                    } else {
                        assert!((13..=17).contains(&x), "{ground} {x}");
                    }
                    sim.apply_house_order_groups(
                        orders.into_groups(),
                        r,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                    released = true;
                }
            }
        }
        assert!(lifted, "{ground}");
        if matches!(ground, "clear" | "friendly" | "height") {
            assert!(!released);
            continue;
        }
        assert!(released, "{ground}");
        assert!(
            !sim.entities()
                .get_with_core(victim)
                .is_some_and(|(_, c)| c.is_alive())
        );
    }
}
