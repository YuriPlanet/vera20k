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

const MAX_REACH: i32 = 32;
/// Allow the unit time to turn and fire. This is a short prediction
/// window for sharing targets, independent of the commander's think rate.
const VOLLEY_FRAMES: i64 = 45;

/// A short damage estimate used only to divide orders for this think.
/// Do not count projected crush damage as ranged fire, or mind control
/// as damage to a building.
pub(super) fn damage_in_reach(
    sim: &Simulation,
    unit: &Own,
    profile: &Profile,
    enemy: &Seen,
    target: &Profile,
    distance: i32,
) -> i64 {
    let range = if target.flies {
        profile.range
    } else {
        profile.ground_range
    }
    .min(MAX_REACH);
    if range < 1
        || enemy.invulnerable
        || enemy.hp <= 0
        || distance > range * range
        || (!unit.airborne
            && !target.flies
            && deck_between(
                sim,
                (unit.cell, unit.on_bridge),
                (enemy.cell, enemy.on_bridge),
            ))
    {
        return 0;
    }
    let rate = profile.rate_vs(target);
    let ranged = if !target.flies && (target.kind.building() || target.immune_psionics) {
        rate.min(i64::from(profile.vs_plain[target.armor]))
    } else if !target.flies {
        rate.min(i64::from(profile.vs_ground[target.armor]))
    } else {
        rate
    };
    let ranged = if unit.deployed && (profile.deploys || profile.simple_deployer) && !target.flies {
        ranged.min(i64::from(profile.deployed_vs[target.armor]))
    } else {
        ranged
    };
    if ranged > 0 {
        (ranged * VOLLEY_FRAMES / 1000).max(1)
    } else {
        0
    }
}

fn available<'a>(profiles: &'a Profiles, orders: &Orders<'_>, unit: &Own) -> Option<&'a Profile> {
    if unit.docked || unit.deploy_transitioning || orders.held(unit.id) {
        return None;
    }
    let p = fighting_profile(profiles, unit)?;
    (!p.parasite && !p.repairs() && !p.open_topped && !p.c4).then_some(p)
}

/// Reserve a few attackers for a valuable building before assigning the
/// rest to fight its defenders. An exposed factory can be finished in
/// passing without changing the route or the main objective.
#[allow(
    clippy::too_many_arguments,
    reason = "the assault's contacts and orders"
)]
pub(super) fn press(
    sim: &Simulation,
    visible: &[Seen],
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    odds: i64,
    contested: bool,
) -> Option<((u16, u16), usize)> {
    let ready: Vec<_> = group
        .iter()
        .filter_map(|&unit| Some((unit, available(profiles, orders, unit)?)))
        .collect();
    let limit = if contested {
        ready.len().div_ceil(3).min(ready.len().saturating_sub(1))
    } else {
        ready.len().div_ceil(2)
    };
    if limit == 0 {
        return None;
    }

    // Armed defenses share the damage accounting in engage.
    let plan = visible
        .iter()
        .filter(|site| site.kind == Kind::Building && orders.needs_fire(site))
        .filter_map(|site| {
            let target = profiles.get(site.type_id)?;
            let primary = Some(site.id) == state.target;
            let economic = target.refinery || target.factory.is_some();
            let hp = orders.remaining_hp(site);
            if hp <= 0 { return None; }
            let wounded = hp * 3 <= i64::from(target.hp);
            if target.mobile_refinery || !(primary || wounded && economic) {
                return None;
            }
            if !wounded && (odds < 115 || !(economic || target.power > 0)) {
                return None;
            }
            let mut firing: Vec<_> = ready
                .iter()
                .filter_map(|&(unit, p)| {
                    let d = distance_sq(unit.cell, site.cell);
                    let damage = damage_in_reach(sim, unit, p, site, target, d);
                    (damage > 0).then_some((unit, damage))
                })
                .collect();
            firing.sort_by_key(|&(unit, damage)| {
                (
                    std::cmp::Reverse(damage.min(hp)),
                    !aimed_at(state, unit, site),
                    unit.id,
                )
            });
            let mut remaining = hp;
            let mut finishers = Vec::new();
            for (unit, damage) in firing.into_iter().take(limit) {
                finishers.push(unit);
                remaining -= damage;
                if remaining <= 0 {
                    break;
                }
            }
            // Only divert fire for an immediate knockout. The main attack can
            // work on a tougher site while its screen has the upper hand.
            let finish = remaining <= 0;
            if finishers.is_empty()
                || (!finish && (!primary || (contested && (odds < 115 || ready.len() < 3))))
            {
                return None;
            }
            let priority = if primary { 120 } else { 100 };
            let value = i64::from(target.cost.max(100)) * priority / finishers.len() as i64;
            Some((
                (finish, value, std::cmp::Reverse(site.id)),
                site,
                finishers,
                hp - remaining,
            ))
        })
        .max_by_key(|(score, ..)| *score);
    let (_, site, finishers, damage) = plan?;
    orders.attack(state, &finishers, site);
    orders.assign_damage(site, damage);
    for unit in &finishers {
        orders.hold(unit.id);
    }
    Some((site.cell, finishers.len()))
}

fn aimed_at(state: &ArmyState, unit: &Own, enemy: &Seen) -> bool {
    state
        .orders
        .get(&unit.id)
        .is_some_and(|last| last.kind == ATTACK && last.target == enemy.id)
}

/// In the final approach, a passing scout should not pull every unit off
/// a factory. Only contacts that can hurt the wave need a general response.
pub(super) fn threatens(enemy: &Seen, force: &Force, profiles: &Profiles) -> bool {
    if enemy.invulnerable || enemy.hp <= 0 {
        return false;
    }
    if !enemy.cargo.is_empty() {
        return true;
    }
    profiles.get(enemy.type_id).is_some_and(|other| {
        !other.airport_bound
            && force.parts().any(|(part, _, _)| {
                profiles
                    .part(part)
                    .is_some_and(|own| other.rate_vs(own) > 0)
            })
    })
}

/// Keep an existing aim through a close call. A dangerous new contact
/// can still take priority. Estimate the damage it could do to this unit
/// in 100 frames, with diminishing returns against fragile units.
fn target_value(
    shooter: &Profile,
    target: &Profile,
    hp_left: i64,
    damage: i64,
    aimed: bool,
) -> i128 {
    let incoming = target.rate_vs(shooter).max(0);
    let urgency = 100 + 300 * incoming / (incoming + 10 * i64::from(shooter.hp.max(1)));
    let continuity = if aimed { 120 } else { 100 };
    i128::from(target.cost.max(100))
        * i128::from(damage.min(hp_left))
        * i128::from(urgency)
        * continuity
        / i128::from(hp_left)
}

/// Assign fire only to visible contacts already in reach. Filter the list
/// once per group so a large map's distant contacts cost no work per unit.
pub(super) fn engage<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
    contacts: impl Iterator<Item = &'a Seen>,
) {
    let Some(first) = units.first() else { return };
    let center = first.cell;
    let radius = units
        .iter()
        .map(|u| distance_sq(center, u.cell))
        .max()
        .unwrap_or(0);
    // Allow for rounding down the distance and for the largest range considered.
    let reach_sq = (isqrt(radius) + 1 + MAX_REACH).saturating_pow(2);
    let targets: Vec<_> = contacts
        .filter(|enemy| {
            !enemy.invulnerable && enemy.hp > 0 && distance_sq(center, enemy.cell) <= reach_sq
        })
        .filter_map(|enemy| {
            let other = profiles.get(enemy.type_id)?;
            (!other.airport_bound).then_some((enemy, other))
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    // Leave most of the column moving when an exposed miner passes.
    let mut miner_slots = units.len().div_ceil(3);
    for &unit in units {
        if unit.deployed || !matches!(unit.kind, Kind::Vehicle | Kind::Infantry) {
            continue;
        }
        let Some(p) = available(profiles, orders, unit) else {
            continue;
        };
        if p.range < 2 || p.deploys {
            continue;
        }
        let selected = targets
            .iter()
            .filter_map(|&(enemy, other)| {
                if enemy.kind == Kind::Harvester && miner_slots == 0 {
                    return None;
                }
                let d = distance_sq(enemy.cell, unit.cell);
                let damage = damage_in_reach(sim, unit, p, enemy, other, d);
                if damage == 0 || (enemy.kind == Kind::Defense && other.rate_vs(p) <= 0) {
                    return None;
                }
                let hp = orders.remaining_hp(enemy);
                if hp <= 0 {
                    return None;
                }
                let score = target_value(p, other, hp, damage, aimed_at(state, unit, enemy));
                Some((
                    (volley_priority(hp, damage, i64::from(enemy.hp)), score,
                        std::cmp::Reverse(d), std::cmp::Reverse(enemy.id)),
                    enemy,
                    damage,
                ))
            })
            .max_by_key(|(score, _, _)| *score);
        if let Some((_, enemy, damage)) = selected {
            if enemy.kind == Kind::Harvester {
                miner_slots -= 1;
            }
            if enemy.kind == Kind::Infantry && intercept::finishing_miner(sim, view, profiles, state, unit, p) {
                orders.hold(unit.id);
                continue;
            }
            if intercept::run_over(sim, rules, view, profiles, unit, p, enemy) {
                orders.crush_move(state, unit, enemy.cell);
                if state.orders.get(&unit.id).is_some_and(|o| o.kind == CRUSH_MOVE && o.target == cell_key(enemy.cell)) {
                    orders.assign_damage(enemy, i64::from(enemy.hp));
                    orders.hold(unit.id);
                    continue;
                }
            }
            orders.assign_damage(enemy, damage);
            orders.attack(state, &[unit], enemy);
            orders.hold(unit.id);
        }
    }
}


// Keep comparable shooters on an unfinished target. A one-shot kill
// still wins when it can remove another weapon immediately.
fn volley_priority(remaining: i64, damage: i64, hp: i64) -> (bool, bool) {
    (damage >= remaining, remaining < hp)
}

#[test]
fn nine_equal_shots_finish_three_targets() {
    let mut hp = [300; 9];
    for shooter in 0..9 {
        let i = (0..9).filter(|&i| hp[i] > 0).max_by_key(|&i| {
            (volley_priority(hp[i],100,300), i == shooter)
        }).unwrap();
        hp[i] -= 100;
    }
    assert_eq!(hp.iter().filter(|&&n| n == 0).count(), 3);
    assert_eq!(hp.iter().filter(|&&n| n == 300).count(), 6);
}
