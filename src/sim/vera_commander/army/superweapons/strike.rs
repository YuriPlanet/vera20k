//! A prepared building raid has a different minimum from an ordinary armor drop.
use super::*;
mod opening;
pub(in crate::sim::vera_commander) use opening::{optional_orders, payload_cost};
use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
use crate::sim::commander_bridge::{PlayerBuildRoster, strike_partners};
use crate::sim::vera_commander::{
    is_offensive_superweapon_building, is_tactical_superweapon_building, site_failed,
};

pub(in crate::sim::vera_commander) const MIN_GUNS: usize = 4;

pub(super) fn ready(total: usize, guns: usize) -> bool {
    total >= 6 || guns >= MIN_GUNS
}

pub(super) fn guns(view: &View, profiles: &Profiles, ids: &[u64]) -> usize {
    ids.iter()
        .filter_map(|&id| profiles.get(view.unit(id)?.type_id))
        .filter(|p| p.chrono_striker)
        .count()
}

// Allow for the launcher, its power supply and a first wave of vehicles.
fn funded(cash: i32, price: i32, missing: i32) -> bool {
    cash >= price
        .max(1)
        .saturating_mul(3)
        .saturating_add(5000)
        .saturating_add(missing)
}

// The instance records its first ready frame even when the initial
// charge was spent on an enemy. Later cycles must not block expansion.
pub(in crate::sim::vera_commander) fn first_charge(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    !sim.super_weapons().get(&owner).is_some_and(|powers| {
        powers.iter().any(|(id, sw)| {
            sw.ready_tick() >= 0
                && rules
                    .super_weapon(sim.interner().resolve(*id))
                    .is_some_and(|ty| ty.kind == SuperWeaponKind::ChronoSphere)
        })
    })
}

// Buy the first launcher after the core economy. A partner need not have
// finished its lab yet. Only its roster and access to team orders matter here.
pub(in crate::sim::vera_commander) fn launcher(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    roster: &PlayerBuildRoster<'_>,
    money: i32,
    established: bool,
) -> Option<(i32, i32, i32)> {
    let house = sim.houses().get(&view.owner)?;
    let powers = || {
        profiles
            .tactical_sw_plan_indices()
            .iter()
            .filter_map(|&index| {
                let ty = rules.building_type_at(index)?;
                let sw = rules.super_weapon(ty.super_weapon.as_deref()?)?;
                (!sw.use_charge_drain && (!rules.ares_form() || sw.money_amount == 0))
                    .then_some((index, ty, sw))
            })
    };
    let partner = |race: bool| {
        strike_partners(sim, rules, view.owner)
            .into_iter()
            .any(|id| {
                let Some(ally) = sim.houses().get(&id) else {
                    return false;
                };
                let country = sim.interner().resolve(ally.house_type_id());
                let masks = CountryBuildMasks::for_country(rules, country);
                powers().any(|(_, ty, sw)| {
                    sw.kind == SuperWeaponKind::ChronoSphere
                        && find_chrono_warp(sim, rules, sw).is_some()
                        && candidate_allowed(ty, masks, ally.side_index(), true, rules)
                        && (!race || opening::committed(sim, id, ty)
                            || opening::race(sim, rules, profiles, id,
                            &PlayerBuildRoster::of(sim, rules, id), ty, true, false).is_some())
                })
            })
    };
    let allowed = |ty: &crate::rules::object_type::ObjectType| {
        let masks =
            CountryBuildMasks::for_country(rules, sim.interner().resolve(house.house_type_id()));
        candidate_allowed(ty, masks, house.side_index(), true, rules)
    };
    let (index, ty, sw) = powers().find(|&(index, ty, sw)| {
        !site_failed(house, index)
            && allowed(ty)
            && !view
                .own
                .iter()
                .any(|u| Some(u.type_id) == sim.interner().get(&ty.id))
            && match sw.kind {
                SuperWeaponKind::ChronoSphere => find_chrono_warp(sim, rules, sw).is_some(),
                SuperWeaponKind::IronCurtain => partner(!established),
                _ => false,
            }
    })?;
    let mut reserve = 0;
    if !established {
        let launch = sim.cost_of(view.owner, ty, rules).max(1);
        if !roster.prerequisites_can_unlock(sim, rules, ty) {
            return None;
        }
        let payload = if sw.kind == SuperWeaponKind::ChronoSphere {
            let paired = strike_partners(sim, rules, view.owner).into_iter().any(|id| {
                let ally = PlayerBuildRoster::of(sim, rules, id);
                powers().any(|(_, t, s)| s.kind == SuperWeaponKind::IronCurtain
                    && (opening::committed(sim, id, t) || ally.permitted_in_match(sim, rules, t)))
            });
            opening::race(sim, rules, profiles, view.owner, roster, ty, paired, true)?
                .saturating_mul(MIN_GUNS as i32)
        } else { 0 };
        // Subtract completed prerequisites from the remaining bill. Buying
        // the radar or lab should not itself end a funded opening.
        let missing = [&rules.build_radar_types, &rules.build_tech_types]
            .into_iter()
            .filter(|list| {
                !view.own.iter().any(|u| {
                    list.iter()
                        .any(|name| sim.interner().get(name) == Some(u.type_id))
                })
            })
            .filter_map(|list| {
                list.iter()
                    .filter_map(|name| rules.object(name))
                    .find(|ty| allowed(ty))
            })
            .map(|ty| sim.cost_of(view.owner, ty, rules).max(0))
            .fold(0i32, i32::saturating_add);
        // Recheck remaining expenses, not the cost of tech already paid
        // for. A moderate start can finish the launcher and four guns
        // without having to pay for a second refinery mid-build.
        reserve = launch.saturating_mul(2).saturating_add(missing).saturating_add(payload);
        if money < reserve { return None; }
    }
    if roster.can_build(sim, rules, ty) {
        return Some((index, index, reserve));
    }
    for list in [&rules.build_radar_types, &rules.build_tech_types] {
        if view.own.iter().any(|u| {
            list.iter()
                .any(|name| sim.interner().get(name) == Some(u.type_id))
        }) {
            continue;
        }
        let next =
            crate::sim::vera_commander::wanted_from_roster(sim, rules, view, Some(roster), list)?;
        return (!site_failed(house, next)).then_some((next, index, reserve));
    }
    None
}

// Keep the minimum on a tight budget. On the first cycle, a house that
// can pay for a whole formation and retain a reserve can finish its guns
// before buying optional expansion vehicles. Never delay a ready cast.
pub(in crate::sim::vera_commander) fn preparing_first_raid(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    plan: crate::sim::commander_state::WarpPlan,
    money: i32,
) -> bool {
    let owner = view.owner;
    if plan.eta <= 0 || plan.net <= 0 || !first_charge(sim, rules, owner) {
        return false;
    }
    let here = |u: &Own| {
        !u.docked
            && !u.deployed
            && distance_sq(u.cell, view.base_center) <= 32 * 32
            && profiles.get(u.type_id).is_some_and(|p| p.chrono_striker)
    };
    let available = view.army().filter(|u| here(u)).take(9).count();
    if available < MIN_GUNS {
        return true;
    }
    if available >= 9 || money < 5000 {
        return false;
    }
    let Some(gun) = plan.striker else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(gun, rules) else {
        return false;
    };
    let price = sim.cost_of(owner, ty, rules).max(1);
    let paid = paid_toward_guns(sim, owner, gun, price, 9 - available, |id| {
        view.unit(id).is_some_and(here)
    });
    can_fill(available, money, price, paid)
}

// An order spends its credits over many ticks. Credit the paid part up
// to handoff, then count the vehicle exactly once.
pub(in crate::sim::vera_commander) fn paid_toward_guns(
    sim: &Simulation,
    owner: InternedId,
    gun: InternedId,
    price: i32,
    missing: usize,
    here: impl Fn(u64) -> bool,
) -> i32 {
    if missing == 0 {
        return 0;
    }
    let payments = sim.production()
        .factories()
        .holders_insertion_ordered()
        .filter(|(_, f)| {
            f.owner() == owner
                && f.object()
                    .is_some_and(|o| o.type_id == gun && !o.entity_id.is_some_and(&here))
        })
        .map(|(_, f)| price.saturating_sub(f.balance()).clamp(0, price))
        .collect();
    credit_orders(payments, missing)
}

// Payments belong to individual vehicles. Two half-paid orders cannot
// replace one finished tank when the formation has a single vacancy.
fn credit_orders(mut payments: Vec<i32>, missing: usize) -> i32 {
    payments.sort_unstable_by(|a, b| b.cmp(a));
    payments.into_iter().take(missing).fold(0i32, i32::saturating_add)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn parallel_orders_only_count_toward_unfilled_cells() {
    assert_eq!(credit_orders(vec![600, 600], 1), 600);
    assert_eq!(credit_orders(vec![100, 900, 500], 2), 1400);
    assert_eq!(credit_orders(vec![900], 0), 0);
    assert_eq!(credit_orders(vec![700], 4), 700);
}

fn can_fill(available: usize, money: i32, gun: i32, paid: i32) -> bool {
    let bill = i64::from(gun) * 9usize.saturating_sub(available) as i64;
    i64::from(money) + i64::from(paid) >= bill + 5000
}

// A short brownout only pays off if the first plant restores full speed
// and a second can cover the launcher before it starts charging.
fn brief_deficit(output: i32, load: i32, plant: i32, launcher: i32) -> bool {
    let (out, drain, add) = (i64::from(output), i64::from(load), i64::from(plant));
    out > 0
        && out < drain
        && out * 5 >= drain * 4
        && out + add >= drain
        && out + add * 2 + i64::from(launcher) >= drain
}

pub(in crate::sim::vera_commander) fn lab_first(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    race: bool,
    money: i32,
    lab: &crate::rules::object_type::ObjectType,
    launcher: i32,
    plant: i32,
) -> Option<InternedId> {
    use crate::sim::production::{ProductionCategory, category_for_object};
    let owner = view.owner;
    let weapon = rules.building_type_at(launcher)?;
    let plant = rules.building_type_at(plant)?;
    if !rules.is_build_tech(&lab.id)
        || rules.super_weapon(weapon.super_weapon.as_deref()?)?.kind
            != SuperWeaponKind::ChronoSphere
        || rules.general.building_production_queue
        || rules.general.disable_parallel_ai_queues
        || category_for_object(weapon) != ProductionCategory::Defense
        || category_for_object(lab) != ProductionCategory::Building
        || category_for_object(plant) != ProductionCategory::Building
        || !race && !funded(
            money,
            sim.cost_of(owner, weapon, rules),
            sim.cost_of(owner, lab, rules)
                .saturating_add(sim.cost_of(owner, plant, rules).saturating_mul(2)),
        )
        || sim.cost_of(owner, plant, rules).saturating_mul(3) > sim.cost_of(owner, weapon, rules)
    {
        return None;
    }
    let grid = sim.power_states().get(&owner)?;
    let (out, drain) = grid.effective_totals();
    if out < drain
        || !brief_deficit(
            out,
            drain.saturating_sub(lab.power),
            plant.power,
            weapon.power,
        )
        || view.own.iter().any(|u| {
            u.kind.building()
                && sim
                    .interner()
                    .object_type(u.type_id, rules)
                    .is_some_and(|ty| {
                        ty.powered && (ty.is_base_defense || ty.super_weapon.is_some())
                    })
        })
    {
        return None;
    }
    let fs = sim.production().factories();
    for tab in [ProductionCategory::Building, ProductionCategory::Defense] {
        if fs
            .view(owner, tab)
            .is_some_and(|f| f.object.is_some() || !f.queue.is_empty())
        {
            return None;
        }
    }
    sim.interner().get(&lab.id)
}

// Count the pending launcher's demand even before it appears on the grid.
pub(in crate::sim::vera_commander) fn needs_plant(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(f) = sim
        .production()
        .factories()
        .view(owner, crate::sim::production::ProductionCategory::Defense)
    else {
        return false;
    };
    let Some(obj) = f
        .object
        .filter(|o| o.commander_order && !f.suspended && !f.on_hold)
    else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(obj.type_id, rules) else {
        return false;
    };
    is_tactical_superweapon_building(rules, ty)
        && sim.power_states().get(&owner).is_some_and(|g| {
            let (out, drain) = g.effective_totals();
            // Ask for the next plant while the current one is still
            // restoring power. Otherwise the chooser can insert a refinery
            // before the commander sees the new grid totals.
            out.saturating_add(ty.power) < drain
                && !g.has_drained_power_source()
                && g.blackout_remaining(sim.session().binary_frame()) == 0
        })
}

/// A player can start the launcher on the defenses tab while the
/// structures tab builds the last power plant. Only use a real, running
/// house queue. A mod can put both buildings on the same tab.
pub(in crate::sim::vera_commander) fn overlap(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    ty: &crate::rules::object_type::ObjectType,
    race: bool,
    money: i32,
) -> Option<InternedId> {
    use crate::sim::production::{ProductionCategory, category_for_object};
    if category_for_object(ty) != ProductionCategory::Defense
        || !is_tactical_superweapon_building(rules, ty)
        || rules.general.building_production_queue
        || rules.general.disable_parallel_ai_queues
        || !race && !funded(money, sim.cost_of(view.owner, ty, rules), 0)
    {
        return None;
    }
    let fs = sim.production().factories();
    let construction = fs.view(view.owner, ProductionCategory::Building)?;
    if construction.on_hold
        || construction.suspended
        || fs
            .view(view.owner, ProductionCategory::Defense)
            .is_some_and(|f| f.object.is_some() || !f.queue.is_empty())
    {
        return None;
    }
    let plant = sim
        .interner()
        .object_type(construction.object?.type_id, rules)?;
    let grid = sim.power_states().get(&view.owner)?;
    let (supply, demand) = grid.effective_totals();
    (plant.power > 0
        && ((supply >= demand
            && supply.saturating_add(plant.power).saturating_add(ty.power) >= demand)
            || (rules.super_weapon(ty.super_weapon.as_deref()?)?.kind
                == SuperWeaponKind::ChronoSphere
                && brief_deficit(supply, demand, plant.power, ty.power))))
    .then(|| sim.interner().get(&ty.id))
    .flatten()
}

pub(in crate::sim::vera_commander::army) fn importance(
    sim: &Simulation,
    rules: &RuleSet,
    id: InternedId,
    p: &Profile,
) -> u8 {
    let power = sim.interner().object_type(id, rules).is_some_and(|ty| {
        is_tactical_superweapon_building(rules, ty) || is_offensive_superweapon_building(rules, ty)
    });
    if power || p.construction_yard {
        3
    } else if p.is_tech_building || p.is_weapons_factory {
        2
    } else if p.factory.is_some() || p.discounts_production || p.boosts_ore {
        1
    } else {
        0
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_small_drop_needs_four_siege_guns() {
    for size in [4, 5] {
        assert!(!ready(size, 0));
        assert!(!ready(size, 3));
        assert!(ready(size, 4));
    }
    assert!(!ready(3, 3));
    assert!(ready(6, 0));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_funded_opening_covers_only_outstanding_prerequisites() {
    for cash in [5000, 10000] {
        assert!(!funded(cash, 2500, 3000));
    }
    assert!(funded(100000, 2500, 3000));
    assert!(funded(15500, 2500, 3000));
    assert!(funded(14500, 2500, 2000));
    assert!(funded(12500, 2500, 0));
    assert!(!funded(12500, 2500, 2000));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_short_lab_deficit_must_clear_before_charging() {
    assert!(brief_deficit(200, 235, 200, -200));
    assert!(!brief_deficit(150, 235, 200, -200));
    assert!(!brief_deficit(200, 235, 100, -200));
    assert!(!brief_deficit(200, 235, 20, 0));
    assert!(!brief_deficit(400, 235, 200, -200));
    assert!(!brief_deficit(0, 0, 200, -200));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_funded_squad_can_fill_every_cell_with_a_gun() {
    assert!(!can_fill(0, 10000, 1200, 0));
    for built in 0..9 {
        for paid in [0, 600, 1200] {
            let money = 15800 - built as i32 * 1200 - paid;
            assert!(can_fill(built, money, 1200, paid));
            assert!(!can_fill(built, money - 1, 1200, paid));
        }
    }
    assert!(!can_fill(0, 100000, i32::MAX, 0));
}
