//! Value the effect of an infiltration, in the order used by the game.
use super::*;
use crate::rules::object_type::{FactoryType, ObjectType};

fn cash(balance: i32, rules: &RuleSet) -> Option<i64> {
    use crate::sim::spy_infiltration::stolen_money;
    (balance > 4000 && stolen_money(balance, rules.general.spy_money_steal_percent) > 0)
        .then_some(360)
}
fn radar(human: bool, satellite: bool) -> Option<i64> {
    (human && !satellite).then_some(180)
}

/// A mobile gunner can raid a base immediately. A delayed charge alone
/// is less useful than a cash raid. Do not assume the lab owner's country.
fn lab(sim: &Simulation, rules: &RuleSet, owner: InternedId, ty: &ObjectType) -> Option<i64> {
    let side = ty.ai_base_planning_side;
    if sim.houses().get(&owner)?.has_lab_technology(side) {
        return None;
    }
    crate::sim::commander_bridge::lab_products(sim, rules, owner, side)
        .filter_map(|unit| {
            let gun = rules.weapon(unit.primary()?)?;
            let wh = rules.weapon_warhead(gun)?;
            if gun.never_use || gun.range_leptons <= 0 || gun.suicide {
                return None;
            }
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
        return lab(sim, rules, owner, ty).is_some_and(|value| value >= 340);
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

pub(crate) fn score(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    victim: InternedId,
    ty: &ObjectType,
    attacking: bool,
    distance: i32,
) -> Option<i64> {
    let us = sim.houses().get(&owner)?;
    let them = sim.houses().get(&victim)?;
    let weight = if ty.radar {
        radar(sim.owner_is_human(victim), them.spy_sat_active())?
    } else if ty.power > 0 {
        if attacking { 500 } else { 280 }
    } else if rules.is_build_tech(&ty.id) {
        lab(sim, rules, owner, ty)?
    } else if ty
        .super_weapon
        .as_deref()
        .is_some_and(|w| rules.super_weapon(w).is_some())
    {
        300
    } else if ty.storage > 0 {
        let balance = crate::sim::credit_income::available_money(sim.houses(), victim);
        cash(balance, rules)?
    } else {
        match ty.factory_type() {
            Some(FactoryType::UnitType) if !us.veteran_units() => 400,
            Some(FactoryType::InfantryType) if !us.veteran_infantry() => 320,
            _ => return None,
        }
    };
    // Compare only feasible targets. Training applies to a whole army.
    // Within its tier a nearby barracks can beat a distant war factory.
    let tier = match weight {
        400 | 320 => 6,
        440 => 5,
        340 => 4,
        500 => 3,
        360 => 2,
        280 | 300 | 200 => 1,
        _ => 0,
    };
    Some(tier * 10000 + weight * 100 / (30 + i64::from(distance)))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn spy_cash_threshold_and_radar_immunity() {
    use crate::sim::arena_fixture::clear_ground_ini;
    let rules = RuleSet::from_ini(&clear_ground_ini("[General]\nSpyMoneyStealPercent=50%\n")).unwrap();
    assert_eq!(cash(4000, &rules), None);
    assert_eq!(cash(4001, &rules), Some(360));
    assert_eq!(radar(true, false), Some(180));
    assert_eq!(radar(true, true), None);
    assert_eq!(radar(false, false), None);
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
        score(s, &rules, ai, human, rules.object(name).unwrap(), false, 20)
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
    assert!(rank(&sim, "RAD").is_some());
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
        let reward = score(&sim, &rules, ai, enemy, store, false, 20);
        assert_eq!(reward.is_some(), worthwhile, "theft rate {rate}");
    }
}
