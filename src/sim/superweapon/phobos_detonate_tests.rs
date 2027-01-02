//! Phobos `SWTypeExt::ApplyDetonation` payload selection
//! (`src/Ext/SWType/FireSuperWeapon.cpp:267-303`): a `Detonate.Weapon` name
//! that resolves to null falls through to `Detonate.Warhead`.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::world::intern_rule_type_ids;

const BASE: &str = "\
[BuildingTypes]
0=TARGET
[SuperWeaponTypes]
0=Strike
[Strike]
Type=PsychicReveal
RechargeTime=1
IsPowered=no
[TARGET]
Strength=300
Armor=wood
";
const ART: &str = "[TARGET]\nFoundation=1x1\n";
const VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

fn rules_with(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(BASE);
    ini.merge(&IniFile::from_str(extra));
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(ART)).expect("rules")
}

fn target_health_after_strike(rules: &RuleSet) -> i32 {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 17);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let metadata = rules.phobos_super_weapon_metadata("Strike").unwrap();
    assert!(metadata.detonate.weapon.is_some() || metadata.detonate.warhead.is_some());
    let target = sim
        .spawn_object_at_height("TARGET", "Americans", 10, 10, 0, 0, rules)
        .expect("target spawns");
    let owner = sim.interner.get("Russians").unwrap();
    let sw_id = sim.interner.get("Strike").unwrap();
    let sw = rules.super_weapon("Strike").unwrap().clone();
    super::phobos_launch::fire_super_weapon_ext(
        &mut sim,
        rules,
        owner,
        sw_id,
        &sw,
        (10, 10),
        None,
        &mut Default::default(),
        super::fire::LaunchRoute::Engine,
        0,
    );
    sim.entities().health(target).unwrap().current()
}

#[test]
fn unknown_detonate_weapon_falls_back_to_detonate_warhead() {
    for full in ["yes", "no"] {
        let rules = rules_with(&format!(
            "[Strike]\nDetonate.Weapon=NO_SUCH_WEAPON\nDetonate.Warhead=FALLBACK_WH\n\
             Detonate.Damage=40\nDetonate.Warhead.Full={full}\n\
             [Warheads]\n0=FALLBACK_WH\n[FALLBACK_WH]\nCellSpread=1\nPercentAtMax=1\n{VERSES}"
        ));
        assert!(rules.phobos());
        assert!(rules.warhead("FALLBACK_WH").is_some());
        assert_eq!(
            target_health_after_strike(&rules),
            260,
            "Detonate.Warhead.Full={full} still fires through the null weapon fallback"
        );
    }
}

#[test]
fn valid_detonate_weapon_wins_and_null_weapon_without_warhead_does_nothing() {
    let valid_weapon = rules_with(&format!(
        "[Strike]\nDetonate.Weapon=VALID_W\nDetonate.Warhead=FALLBACK_WH\n\
         [TARGET]\nPrimary=VALID_W\n\
         [VALID_W]\nDamage=40\nRange=5\nWarhead=WEAPON_WH\n\
         [Warheads]\n0=WEAPON_WH\n1=FALLBACK_WH\n\
         [WEAPON_WH]\nCellSpread=1\nPercentAtMax=1\n{VERSES}\
         [FALLBACK_WH]\nCellSpread=1\nPercentAtMax=1\n{VERSES}"
    ));
    assert!(valid_weapon.weapon("VALID_W").is_some());
    assert!(valid_weapon.warhead("WEAPON_WH").is_some());
    assert_eq!(
        target_health_after_strike(&valid_weapon),
        260,
        "a resolved weapon uses its own damage instead of the warhead fallback"
    );

    let no_warhead = rules_with("[Strike]\nDetonate.Weapon=NO_SUCH_WEAPON\n");
    assert_eq!(
        target_health_after_strike(&no_warhead),
        300,
        "a null weapon without Detonate.Warhead leaves the target untouched"
    );
}
