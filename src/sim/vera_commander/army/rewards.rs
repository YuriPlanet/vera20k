//! Value the effect of an infiltration, in the order used by the game.
use super::*;
use crate::rules::object_type::{FactoryType, ObjectType};

fn cash(balance: i32, rules: &RuleSet) -> Option<i64> {
    use crate::sim::spy_infiltration::stolen_money;
    (balance > 4000 && stolen_money(balance, rules.general.spy_money_steal_percent) > 0)
        .then_some(360)
}
/// Prefer an immediately useful raider among the available lab rewards.
fn lab(sim: &Simulation, rules: &RuleSet, owner: InternedId, ty: &ObjectType) -> Option<i64> {
    let side = ty.ai_base_planning_side;
    crate::sim::commander_bridge::lab_products(sim, rules, owner, side)
        .filter_map(|unit| {
            let gun = super::super::model::raid_weapon(unit, rules)?;
            let wh = rules.weapon_warhead(gun)?;
            let p = Profile::of(unit, rules);
            if !p.hits_ground() || !p.hits_land || p.only_submerged {
                return None;
            }
            Some(if wh.ivan_bomb {
                200
            } else if p.teleport_move && p.speed > 0 && gun.damage > 0 && !wh.mind_control && !wh.temporal {
                440
            } else {
                340
            })
        })
        .max()
}

/// After the first training raid, check again halfway through the
/// recruitment cycle while another permanent reward is still available.
pub(crate) fn follow_up(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> bool {
    let Some(us) = sim.houses().get(&owner) else { return false };
    if !(us.veteran_infantry() || us.veteran_units())
        || ty.radar || ty.power > 0 || (rules.ares_form() && ty.infiltration_rules().custom)
    {
        return false;
    }
    if rules.is_build_tech(&ty.id) {
        return lab(sim, rules, owner, ty).is_some();
    }
    if ty.storage > 0 || ty.super_weapon.as_deref().is_some_and(|w| rules.super_weapon(w).is_some()) {
        return false;
    }
    match ty.factory_type() {
        Some(FactoryType::UnitType) => !us.veteran_units(),
        Some(FactoryType::InfantryType) => !us.veteran_infantry(),
        _ => false,
    }
}

const TIER: i64 = 10_000;

/// Keep a safe approach when another site offers the same reward.
pub(super) fn prefer(score: i64, id: u64, old: i64, other: u64, goal: Option<u64>) -> bool {
    (score / TIER, goal == Some(id), score, std::cmp::Reverse(id))
        > (old / TIER, goal == Some(other), old, std::cmp::Reverse(other))
}

pub(crate) fn score(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    victim: InternedId,
    ty: &ObjectType,
    distance: i32,
) -> Option<i64> {
    let us = sim.houses().get(&owner)?;
    sim.houses().get(&victim)?;
    // A custom effect replaces the stock branch, even on a factory.
    let effect = ty.infiltration_rules();
    let (tier, weight) = if rules.ares_form() && effect.custom {
        let vehicles = effect.vehicle_veterancy
            || effect.unit_veterancy && ty.factory_type() == Some(FactoryType::UnitType);
        let infantry = effect.infantry_veterancy
            || effect.unit_veterancy && ty.factory_type() == Some(FactoryType::InfantryType);
        if vehicles && !us.veteran_units() {
            (6, 400)
        } else if infantry && !us.veteran_infantry() {
            (5, 320)
        } else {
            let balance = crate::sim::credit_income::available_money(sim.houses(), victim);
            let percentage = effect.stolen_money_percentage;
            let pays = if f32::from_bits(percentage.bits()) > 0.0 {
                crate::sim::spy_infiltration::stolen_money(balance, percentage) > 0
            } else {
                effect.stolen_money_amount > 0
            };
            if balance <= 4000 || !pays { return None; }
            (1, 360)
        }
    } else if ty.radar || ty.power > 0 {
        return None;
    } else if rules.is_build_tech(&ty.id) {
        let benefit = lab(sim, rules, owner, ty)?;
        (match benefit { 440 => 4, 340 => 3, _ => 2 }, benefit)
    } else if ty
        .super_weapon
        .as_deref()
        .is_some_and(|w| rules.super_weapon(w).is_some())
    {
        return None;
    } else if ty.storage > 0 {
        let balance = crate::sim::credit_income::available_money(sim.houses(), victim);
        (1, cash(balance, rules)?)
    } else {
        match ty.factory_type() {
            Some(FactoryType::UnitType) if !us.veteran_units() => (6, 400),
            Some(FactoryType::InfantryType) if !us.veteran_infantry() => (5, 320),
            _ => return None,
        }
    };
    // Distance only breaks ties within a reward tier. Each training
    // upgrade applies to every future recruit in that production class.
    Some(tier * TIER + weight * 100 / (30 + i64::from(distance)))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spy_cash_threshold() {
    use crate::sim::arena_fixture::clear_ground_ini;
    let rules = RuleSet::from_ini(&clear_ground_ini("[General]\nSpyMoneyStealPercent=50%\n")).unwrap();
    assert_eq!(cash(4000, &rules), None);
    assert_eq!(cash(4001, &rules), Some(360));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spy_skips_earned_rewards_before_raiding_cash() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::credit_income::{add_credits, available_money};
    let rules=RuleSet::from_ini(&clear_ground_ini("[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=REF\n1=WAR\n2=BAR\n3=RAD\n[REF]\nStorage=2000\n[WAR]\nFactory=UnitType\n[BAR]\nFactory=InfantryType\n[RAD]\nRadar=yes\n")).unwrap();
    let mut sim = rival_arena_with_size(&rules, 5, 40);
    let ai = sim.interner().get("Russians").unwrap();
    let human = sim.interner().get("Americans").unwrap();
    let rank = |s: &Simulation, name: &str| {
        score(s, &rules, ai, human, rules.object(name).unwrap(), 20)
    };
    let balance = available_money(sim.houses(), human);
    add_credits(sim.houses_mut_for_test(), human, 4000-balance);
    assert_eq!(rank(&sim, "REF"), None);
    add_credits(sim.houses_mut_for_test(), human, 1);
    assert!(rank(&sim, "WAR") > rank(&sim, "BAR") && rank(&sim, "BAR") > rank(&sim, "REF"));
    assert!(rank(&sim, "REF") > rank(&sim, "RAD"));
    let retry = |s: &Simulation, name: &str| follow_up(s, &rules, ai, rules.object(name).unwrap());
    assert!(!retry(&sim, "WAR"));
    sim.houses_mut_for_test().get_mut(&ai).unwrap().grant_veteran_infantry();
    assert!(retry(&sim, "WAR"));
    assert!(!retry(&sim, "BAR") && !retry(&sim, "REF"));
    sim.houses_mut_for_test().get_mut(&ai).unwrap().grant_veteran_units();
    assert!(!retry(&sim, "WAR"));
    assert!(rank(&sim, "WAR").is_none() && rank(&sim, "BAR").is_none());
    assert!(rank(&sim, "RAD").is_none());
    sim.houses_mut_for_test()
        .get_mut(&human)
        .unwrap()
        .set_spy_sat_active_for_test(true);
    assert!(rank(&sim, "RAD").is_none());
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spy_ignores_storage_when_the_payout_rounds_to_zero() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::credit_income::{add_credits, available_money};

    for (rate, worthwhile) in [("0%", false), ("0.01%", false), ("0.1%", true)] {
        let rules = RuleSet::from_ini(&clear_ground_ini(&format!(
            "[General]\nSpyMoneyStealPercent={rate}\n[BuildingTypes]\n0=STORE\n\
             [STORE]\nStorage=2000\nSpyable=yes\nStrength=500\n"
        )))
        .unwrap();
        let mut sim = rival_arena(&rules, 8);
        let ai = sim.interner().get("Russians").unwrap();
        let enemy = sim.interner().get("Americans").unwrap();
        let balance = available_money(sim.houses(), enemy);
        add_credits(sim.houses_mut_for_test(), enemy, 4001 - balance);
        let store = rules.object("STORE").unwrap();
        let reward = score(&sim, &rules, ai, enemy, store, 20);
        assert_eq!(reward.is_some(), worthwhile, "theft rate {rate}");
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spy_ranks_factory_capabilities_before_distance() {
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[BuildingTypes]
0=WORKS
1=ANNEX
2=SCHOOL
3=WAR
4=GRID
         [WORKS]
Factory=UnitType
[ANNEX]
Factory=UnitType
         [SCHOOL]
Factory=InfantryType
[WAR]
Factory=AircraftType
[GRID]
Power=200
",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 8);
    let us = sim.interner().get("Russians").unwrap();
    let them = sim.interner().get("Americans").unwrap();
    let rank = |s: &Simulation, id: &str, distance| {
        score(s, &rules, us, them, rules.object(id).unwrap(), distance)
    };
    assert!(rank(&sim, "WORKS", 100).unwrap() > rank(&sim, "SCHOOL", 1).unwrap());
    assert!(rank(&sim, "ANNEX", 90).unwrap() > rank(&sim, "WORKS", 100).unwrap());
    let school = rank(&sim, "SCHOOL", 90).unwrap();
    assert_eq!(rank(&sim, "GRID", 1), None);
    assert!(prefer(school + TIER, 2, school, 1, Some(1)));
    assert!(!prefer(school + 1, 2, school, 1, Some(1)));
    assert!(prefer(school + 1, 2, school, 1, None));
    assert_eq!(rank(&sim, "WAR", 1), None);
    sim.houses_mut_for_test().get_mut(&us).unwrap().grant_veteran_units();
    assert_eq!(rank(&sim, "ANNEX", 1), None);
    assert!(rank(&sim, "SCHOOL", 90).is_some());
}
