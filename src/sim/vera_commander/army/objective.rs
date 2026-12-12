//! Pick a purpose for the next assault from what the commander has scouted.
//! An objective changes the relative value of close choices. It never lets
//! an inaccessible building or an unsupported attack pass the normal checks.

use super::*;
use crate::rules::object_type::FactoryType;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Objective {
    Income,
    Production,
    Power,
    Breakthrough,
}

impl Objective {
    pub(super) fn for_site(profile: &Profile, unpowers: i64) -> Self {
        if profile.power > 0 && unpowers > 0 {
            Self::Power
        } else if profile.refinery && !profile.mobile_refinery {
            Self::Income
        } else if matches!(
            profile.factory,
            Some(FactoryType::UnitType | FactoryType::AircraftType)
        ) {
            Self::Production
        } else {
            Self::Breakthrough
        }
    }

    /// The field commander's existing synchronized leaning lasts for the
    /// entire gathering phase. Against a powered defense use the opportunity
    /// to shut it down irrespective of the preferred kind of attack.
    pub(super) fn priority(self, lean: u32, approach: Approach, defenders: i64) -> i64 {
        // Fresh openings favor income and production. As defenders arrive
        // the extra incentive falls away, leaving the ordinary target score.
        let opening = 100_000 / (2000 + defenders.max(0));
        match self {
            Self::Power if approach == Approach::Siege => 200,
            Self::Income if approach == Approach::Raid => 130 + opening,
            Self::Production | Self::Income if approach == Approach::Counter => 120 + opening,
            Self::Power => 160,
            Self::Income if lean_pick(lean, 5, 3) == 0 => 145,
            Self::Production if lean_pick(lean, 5, 3) == 1 => 145,
            _ => 100,
        }
    }
}

/// A wave at its objective should finish an exposed economic building
/// instead of chasing every new defender. Only commit units already able
/// to fire, leaving the rest to fight on the approach.
pub(super) fn press(
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    odds: i64,
    log: &mut Vec<String>,
) {
    let Some(site) = state.target.and_then(|id| view.contact(id)) else {
        return;
    };
    let Some(target) = profiles.get(site.type_id) else {
        return;
    };
    if site.invulnerable || !target.kind.building() || target.mobile_refinery {
        return;
    }
    let wounded = i64::from(site.hp) * 3 <= i64::from(target.hp);
    if !wounded
        && (odds < 115 || !(target.refinery || target.factory.is_some() || target.power > 0))
    {
        return;
    }
    let mut firing: Vec<_> = group
        .iter()
        .copied()
        .filter(|unit| {
            !orders.held(unit.id)
                && profiles.get(unit.type_id).is_some_and(|p| {
                    let reach = p.ground_range.min(32);
                    reach >= 1
                        && distance_sq(unit.cell, site.cell) <= reach * reach
                        && p.rate_vs(target) > 0
                })
        })
        .collect();
    firing.sort_by_key(|u| {
        let aimed = state
            .orders
            .get(&u.id)
            .is_some_and(|last| last.kind == ATTACK && last.target == site.id);
        (
            !aimed,
            std::cmp::Reverse(profiles.get(u.type_id).map_or(0, |p| p.rate_vs(target))),
            u.id,
        )
    });
    let count = if wounded {
        group.len().div_ceil(2)
    } else {
        group.len().div_ceil(3)
    };
    firing.truncate(count);
    if firing.is_empty() {
        return;
    }
    let before = orders.groups.len();
    orders.attack(state, &firing, site);
    if orders.groups.len() != before {
        log.push(format!(
            "objective: {} in range press {:?} ({} hp)",
            firing.len(),
            site.cell,
            site.hp
        ));
    }
    for unit in firing {
        orders.hold(unit.id);
    }
}

/// Concentrate a volley on threats already in reach. Account for the
/// damage the rest of the group has committed, so that a damaged scout
/// doesn't occupy every vehicle. Never chase a withdrawing target.
pub(super) fn engage(
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    visible: &[Seen],
) {
    let mut assigned = BTreeMap::<u64, i64>::new();
    for &unit in units {
        if unit.docked || unit.deployed || orders.held(unit.id) || unit.kind != Kind::Vehicle {
            continue;
        }
        let Some(p) = fighting_profile(profiles, unit) else {
            continue;
        };
        if p.parasite || p.repairs() || p.open_topped || p.range < 2 {
            continue;
        }
        let selected = visible
            .iter()
            .filter(|enemy| enemy.kind.fights() && !enemy.invulnerable)
            .filter_map(|enemy| {
                let d = distance_sq(enemy.cell, unit.cell);
                let other = profiles.get(enemy.type_id)?;
                let reach = if other.flies { p.range } else { p.ground_range }.min(14);
                if reach < 1 || d > reach * reach || other.airport_bound {
                    return None;
                }
                let hp = i64::from(enemy.hp);
                let rate = p.rate_vs(other);
                if rate <= 0 || hp <= assigned.get(&enemy.id).copied().unwrap_or(0) {
                    return None;
                }
                let aimed = state
                    .orders
                    .get(&unit.id)
                    .is_some_and(|last| last.kind == ATTACK && last.target == enemy.id);
                let damage = (rate * 45 / 1000).max(1);
                let worth = i64::from(other.cost.max(100));
                let score = worth * damage.min(hp) / hp.max(1);
                let threat = if other.rate_vs(p) > 0 { 2 } else { 1 };
                Some(((aimed, score * threat, std::cmp::Reverse(d)), enemy, damage))
            })
            .max_by_key(|(score, enemy, _)| (*score, std::cmp::Reverse(enemy.id)));
        if let Some((_, enemy, damage)) = selected {
            *assigned.entry(enemy.id).or_default() += damage;
            orders.attack(state, &[unit], enemy);
            orders.hold(unit.id);
        }
    }
}
