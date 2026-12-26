//! Intercept the launcher as well as its incoming payload.
use super::*;

pub(crate) fn same_sea(sim: &Simulation, from: (u16, u16), to: (u16, u16)) -> bool {
    reachable_near(sim, MovementZone::Water, from, to, 0).is_some()
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_nearby_boomer_across_a_strip_of_land_is_unreachable() {
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP26S6.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = rival_arena_with_size(rules, 7, 64);
    flood(
        &mut sim,
        rules,
        64,
        (0..64).flat_map(|y| (0..64).filter(|&x| x != 32 && x != 33).map(move |x| (x, y))),
    );
    assert!(same_sea(&sim, (31, 24), (27, 24)));
    assert!(!same_sea(&sim, (31, 24), (34, 24)));
}

pub(crate) fn threatens(e: &Seen, view: &View, profiles: &Profiles) -> bool {
    if e.invulnerable || !matches!(e.kind, Kind::Naval | Kind::Vehicle) {
        return false;
    }
    let Some(p) = profiles.get(e.type_id) else {
        return false;
    };
    if p.flies || p.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE {
        return false;
    }
    let reach = p.ground_range.min(64) + 5;
    view.own.iter().any(|u| {
        (u.kind.building() || u.kind == Kind::Harvester)
            && distance_sq(u.cell, e.cell) <= reach * reach
            && profiles
                .get(u.type_id)
                .is_some_and(|asset| p.rate_vs(asset) > 0)
    })
}

pub(super) fn respond(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    fleet: &mut Vec<&Own>,
) {
    if fleet.is_empty() {
        return;
    }
    let screens: Vec<_> = view.own.iter().filter_map(|unit| {
        if unit.kind != Kind::Naval {
            return None;
        }
        let profile = profiles.get(unit.type_id)?;
        profile.hits_air().then_some((unit.cell, profile))
    }).collect();
    let mut targets = Vec::new();
    for e in view
        .contacts()
        .filter(|e| !e.invulnerable && matches!(e.kind, Kind::Naval | Kind::Vehicle))
    {
        let Some(p) = profiles.get(e.type_id) else {
            continue;
        };
        let siege = threatens(e, view, profiles);
        if !siege
            && !(p.hits_ships
                && screens.iter().any(|&(cell, aa)| {
                    distance_sq(cell, e.cell) <= (p.ground_range.clamp(1, 64) + 2).pow(2)
                        && p.rate_vs(aa) > 0
                }))
        {
            continue;
        }
        targets.push((!siege, e.hp, e.id, e, p));
    }
    targets.sort_by_key(|t| (t.0, t.1, t.2));
    for (_, _, _, e, p) in targets {
        let mut ships: Vec<_> = fleet
            .iter()
            .copied()
            .filter(|s| {
                !orders.held(s.id)
                    && !s.docked
                    && distance_sq(s.cell, e.cell) <= if p.underwater { 64 * 64 } else { 32 * 32 }
                    && (!p.underwater || same_sea(sim, s.cell, e.cell))
                    && profiles.get(s.type_id).is_some_and(|gun| {
                        let r = gun.ground_range.clamp(1, 32);
                        gun.rate_vs(p) > 0
                            && (distance_sq(s.cell, e.cell) <= r * r
                                || strikes::firing_water(s.cell, e.cell, r, |at| {
                                    same_sea(sim, s.cell, at)
                                }).is_some())
                    })
            })
            .collect();
        ships.sort_by_key(|s| (distance_sq(s.cell, e.cell), s.id));
        ships.truncate(3);
        if ships.is_empty() {
            continue;
        }
        orders.attack(state, &ships, e);
        fleet.retain(|s| !ships.iter().any(|u| u.id == s.id));
    }
}
