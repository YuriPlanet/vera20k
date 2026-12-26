//! Choose land exits when updating the rally. Toggling an existing primary
//! clears the flag, so only send a change to another producer.
use super::*;
use crate::rules::object_type::FactoryType;

pub(super) fn select(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    rally: (u16, u16),
    producers: &[u64],
    orders: &mut Orders<'_>,
) {
    if producers.len() < 2 {
        return;
    }
    for (factory, zone) in [
        (FactoryType::InfantryType, MovementZone::Normal),
        (FactoryType::UnitType, MovementZone::Crusher),
    ] {
        let Some(reach) = reach_at(sim, zone, rally) else {
            continue;
        };
        let group = producers
            .iter()
            .filter_map(|&id| view.unit(id))
            .filter(|u| {
                profiles
                    .get(u.type_id)
                    .is_some_and(|p| p.factory == Some(factory) && !p.naval_factory)
            });
        if group.clone().nth(1).is_none() {
            continue;
        }
        let primary = |id| sim.production().is_primary_factory(id);
        let best = group
            .filter(|u| {
                sim.entities()
                    .get(u.id)
                    .is_some_and(|e| e.building_online() && !e.in_construction_bstate())
                    && reaches(sim, reach, u.cell, 4)
                    && !view.seen.iter().any(|e| {
                        profiles.get(e.type_id).is_some_and(|p| {
                            p.ground_range > 0
                                && distance_sq(u.cell, e.cell) <= (p.ground_range + 3).pow(2)
                        })
                    })
            })
            .min_by_key(|u| {
                (
                    isqrt(distance_sq(u.cell, rally)) + if primary(u.id) { 0 } else { 3 },
                    !primary(u.id),
                    u.id,
                )
            });
        if let Some(u) = best
            && !primary(u.id)
        {
            orders.push([Command::TogglePrimaryFactory { entity_id: u.id }]);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn independent_exits_for_infantry_and_tanks() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[BuildingTypes]\n0=B\n1=W\n[B]\nStrength=500\nFactory=InfantryType\n[W]\nStrength=1000\nFactory=UnitType\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 3, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let ids = [("B", 15), ("W", 19), ("B", 30), ("W", 34)]
        .map(|(ty, x)| sim.spawn_object(ty, "Russians", x, 24, 0, &rules).unwrap());
    let profiles = Profiles::new(sim.interner(), &rules);
    let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let run = |rally| {
        let mut orders = Orders::new(owner, 1, 0);
        select(&sim, &view, &profiles, rally, &ids, &mut orders);
        orders
            .into_groups()
            .into_iter()
            .flatten()
            .map(|e| e.payload)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run((40, 24)),
        vec![
            Command::TogglePrimaryFactory { entity_id: ids[2] },
            Command::TogglePrimaryFactory { entity_id: ids[3] }
        ]
    );
    assert!(run((12, 24)).is_empty());
}
