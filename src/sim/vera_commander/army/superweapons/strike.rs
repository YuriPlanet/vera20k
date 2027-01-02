//! A prepared building raid has a different minimum from an ordinary armor drop.
use super::*;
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
) -> Option<i32> {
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
    let partner = || {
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
                })
            })
    };
    let allowed = |ty: &crate::rules::object_type::ObjectType| {
        let masks =
            CountryBuildMasks::for_country(rules, sim.interner().resolve(house.house_type_id()));
        candidate_allowed(ty, masks, house.side_index(), true, rules)
    };
    let (index, ty, _) = powers().find(|&(index, ty, sw)| {
        !site_failed(house, index)
            && allowed(ty)
            && !view
                .own
                .iter()
                .any(|u| Some(u.type_id) == sim.interner().get(&ty.id))
            && match sw.kind {
                SuperWeaponKind::ChronoSphere => find_chrono_warp(sim, rules, sw).is_some(),
                SuperWeaponKind::IronCurtain => partner(),
                _ => false,
            }
    })?;
    // A rich start can fund the whole chain, including the vehicles, from
    // cash. Otherwise wait for the second ore delivery point.
    let price = sim.cost_of(view.owner, ty, rules).max(1);
    if !established && money < price.saturating_mul(3).saturating_add(8000) {
        return None;
    }
    if roster.can_build(sim, rules, ty) {
        return Some(index);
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
        return (!site_failed(house, next)).then_some(next);
    }
    None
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
