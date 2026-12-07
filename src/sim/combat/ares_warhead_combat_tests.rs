//! Ares 3.0 WarheadTypeExt damage modifiers through the production receiver,
//! area collector and death arm. The rules reader has its own tests in
//! `rules::ares_warhead`.

use super::combat_aoe::{self};
use crate::rules::ruleset::RuleSet;

/// A Strength-1000 vehicle and a warhead `HIT` with `verses` everywhere and
/// `extra` keys.
fn rules_with(verses: &str, extra: &str) -> RuleSet {
    let verses = [verses; 11].join(",");
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n\
         [AudioVisual]\nConditionYellow=0.5\nConditionRed=0.25\n\
         [VehicleTypes]\n0=TARGET\n[InfantryTypes]\n0=TROOP\n\
         [TARGET]\nStrength=1000\nArmor=light\n\
         [TROOP]\nStrength=100\nArmor=none\n\
         [Warheads]\n0=HIT\n\
         [HIT]\nVerses={verses}\n{extra}"
    )))
    .expect("warhead fixture rules")
}

fn rules(extra: &str) -> RuleSet {
    rules_with("100%", extra)
}

/// DamageArea_NullDamage (10053940): only an AllowZeroDamage warhead enters
/// Apply_area_damage with zero damage; an inert scenario never does.
#[test]
fn zero_damage_enters_the_area_only_when_allowed() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let plain = rules("");
    let allowed = rules("AllowZeroDamage=yes\n");
    let wh = |rules: &RuleSet| rules.warhead("HIT").unwrap().clone();
    assert!(!combat_aoe::area_damage_enters(0, &wh(&plain), false, true));
    assert!(combat_aoe::area_damage_enters(
        0,
        &wh(&allowed),
        false,
        true
    ));
    assert!(!combat_aoe::area_damage_enters(
        0,
        &wh(&allowed),
        true,
        true
    ));
    assert!(combat_aoe::area_damage_enters(5, &wh(&plain), false, true));
}
