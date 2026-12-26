//! Coordinate stock launches through ordinary player commands. Allies
//! advertise readiness. Each commander scores targets from its own survey.
use super::*;
use crate::sim::commander_bridge::strike_partners;
type Cell = (u16, u16);
type OptionScore = (i64, Cell);

fn partner_timing(
    sim: &Simulation,
    rules: &RuleSet,
    allies: &[InternedId],
    kind: SuperWeaponKind,
) -> (bool, bool, bool) {
    let frame = sim.session().binary_frame() as i32;
    let (mut ready, mut soon, mut fired) = (false, false, false);
    for &owner in allies {
        let Some(list) = sim.super_weapons().get(&owner) else {
            continue;
        };
        for name in &rules.super_weapon_order {
            if !rules
                .super_weapon(name)
                .is_some_and(|s| s.kind == kind && !s.use_charge_drain)
            {
                continue;
            }
            let Some(sw) = sim.interner().get(name).and_then(|id| list.get(&id)) else {
                continue;
            };
            if !sw.is_active() || sw.is_suspended() {
                continue;
            }
            ready |= sw.is_ready();
            soon |= !sw.is_ready() && (1..=120).contains(&sw.charge_remaining(frame));
            fired |= !sw.is_ready()
                && sw.charge_start_tick() > 0
                && (0..=150).contains(&frame.saturating_sub(sw.charge_start_tick()));
        }
    }
    (ready, soon, fired)
}

fn split_target(earlier: usize, paired_with_missile: bool) -> bool {
    (earlier + usize::from(paired_with_missile)) % 2 == 1
}

fn select(mut candidates: Vec<OptionScore>, split: bool) -> Option<Cell> {
    candidates.sort_by_key(|&(v, c)| (std::cmp::Reverse(v), c));
    let &(value, best) = candidates.first()?;
    if split
        && let Some(&(_, other)) = candidates
            .iter()
            .find(|&&(v, c)| distance_sq(c, best) > 14 * 14 && v * 10 >= value * 7)
    {
        return Some(other);
    }
    Some(best)
}

pub(super) fn bombard(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    state: &ArmyState,
    orders: &mut Orders<'_>,
) {
    use SuperWeaponKind::{LightningStorm, MultiMissile};
    let ready = [MultiMissile, LightningStorm]
        .map(|kind| find_ready_super(sim, rules, view.owner, kind).map(|(id, _)| id));
    if ready == [None, None] {
        return;
    }
    let partners = strike_partners(sim, rules, view.owner);
    if partners.is_empty() {
        return;
    }
    let front = partners
        .iter()
        .copied()
        .chain([view.owner])
        .find_map(|id| {
            let plan = sim
                .houses()
                .get(&id)?
                .vera_commander()?
                .team
                .plan
                .as_ref()?;
            matches!(
                plan.posture,
                crate::sim::commander_state::TeamPosture::Stage
                    | crate::sim::commander_state::TeamPosture::Assault
            )
            .then_some(plan.focus_cell)
            .flatten()
        })
        .or_else(|| (state.mode == Mode::Advance).then_some(state.target_cell));
    let sites: Vec<_> = view
        .contacts()
        .filter(|e| e.kind.building() && !e.invulnerable)
        .filter_map(|e| {
            let ty = sim.interner().object_type(e.type_id, rules)?;
            if ty.wall || ty.cost <= 0 {
                return None;
            }
            let economy =
                ty.refinery || ty.ore_purifier || ty.factory_plant || ty.construction_yard;
            let breach =
                ty.is_base_defense && front.is_some_and(|f| distance_sq(f, e.cell) <= 16 * 16);
            Some((
                e.cell,
                i64::from(ty.cost)
                    + if breach {
                        4000
                    } else if economy {
                        1500
                    } else {
                        0
                    },
            ))
        })
        .collect();
    let candidates: Vec<_> = sites
        .iter()
        .filter(|&&(c, _)| {
            !view.own.iter().any(|u| distance_sq(c, u.cell) <= 10 * 10)
                && !view
                    .allies
                    .iter()
                    .any(|u| distance_sq(c, u.cell) <= 10 * 10)
        })
        .map(|&(c, _)| {
            (
                sites
                    .iter()
                    .filter(|&&(p, _)| distance_sq(c, p) <= 5 * 5)
                    .map(|&(_, v)| v)
                    .sum(),
                c,
            )
        })
        .collect();
    for (i, id) in ready.into_iter().enumerate() {
        let Some(id) = id else { continue };
        let (charged, soon, fired) = partner_timing(
            sim,
            rules,
            &partners,
            if i == 0 { LightningStorm } else { MultiMissile },
        );
        if soon && !charged && !fired && front.is_none() {
            continue;
        }
        // Nuclear missiles take the first aim point. Among simultaneous
        // weapons of one kind, break ties by canonical house order.
        let earlier = sim
            .houses()
            .order()
            .iter()
            .take_while(|&&h| h != view.owner)
            .copied()
            .filter(|h| partners.contains(h))
            .filter(|&h| {
                let (ready, _, fired) = partner_timing(
                    sim,
                    rules,
                    &[h],
                    if i == 0 { MultiMissile } else { LightningStorm },
                );
                ready || fired
            })
            .count();
        if let Some(cell) = select(
            candidates.clone(),
            split_target(earlier, i == 1 && (charged || fired || ready[0].is_some())),
        ) {
            orders.launch_super_weapon(id, cell);
        }
    }
}

pub(super) fn shield_arrivals(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    orders: &mut Orders<'_>,
    curtain: InternedId,
) -> bool {
    let partners = strike_partners(sim, rules, view.owner);
    let (_, soon, _) = partner_timing(sim, rules, &partners, SuperWeaponKind::ChronoSphere);
    let Some((_, landing)) = partners
        .iter()
        .filter_map(|id| {
            sim.houses()
                .get(id)?
                .vera_commander()?
                .team
                .report?
                .drop_request
        })
        .filter(|&(f, _)| view.frame.saturating_sub(f) <= 180)
        .max()
    else {
        return soon;
    };
    let armor: Vec<_> = view
        .allies
        .iter()
        .filter(|u| {
            u.category == EntityCategory::Unit
                && profiles
                    .get(u.type_id)
                    .is_some_and(|p| p.kind == Kind::Vehicle && !p.organic && !p.flies)
        })
        .collect();
    let mut choices = Vec::new();
    for c in std::iter::once(landing).chain(
        armor
            .iter()
            .map(|u| u.cell)
            .filter(|&c| distance_sq(c, landing) <= 4),
    ) {
        let inside = |p: Cell| c.0.abs_diff(p.0) <= 1 && c.1.abs_diff(p.1) <= 1;
        if friendly_infantry_in_3x3(view, profiles, c)
            || view.contacts().any(|e| {
                if e.kind.building() {
                    building_overlaps_3x3(sim, rules, e.cell, e.type_id, c)
                } else {
                    inside(e.cell)
                }
            })
            || !view
                .contacts()
                .any(|e| e.kind.building() && distance_sq(c, e.cell) <= 11 * 11)
        {
            continue;
        }
        let count = armor.iter().filter(|a| inside(a.cell)).count();
        if count >= 3 {
            choices.push((count as i64, c));
        }
    }
    if let Some(c) = select(choices, false) {
        orders.launch_super_weapon(curtain, c);
    }
    true
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn allied_strikes_split_only_for_a_comparable_separate_cluster() {
    let choices = vec![(100, (30, 30)), (98, (32, 30)), (70, (60, 30))];
    assert_eq!(
        select(choices.clone(), split_target(0, false)),
        Some((30, 30))
    );
    assert_eq!(
        select(choices.clone(), split_target(1, false)),
        Some((60, 30))
    );
    assert_eq!(
        select(choices.clone(), split_target(0, true)),
        Some((60, 30))
    );
    assert_eq!(select(choices, true), Some((60, 30)));
    assert_eq!(
        select(vec![(100, (30, 30)), (69, (60, 30))], true),
        Some((30, 30))
    );
}
