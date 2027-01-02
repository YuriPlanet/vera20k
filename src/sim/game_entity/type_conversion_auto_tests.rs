//! Phobos `Convert.Health*` and `Ammo.AutoConvert*` through the production
//! Foot AI tail (`Ext/Foot/Body.cpp:888-927`).

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::world::Simulation;

fn rules(type_ammo: &str, keys: &str) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPhobos=yes\n\
         [VehicleTypes]\n0=CONV\n1=NEXT\n\
         [CONV]\nStrength=100\nSpeed=4\n{type_ammo}{keys}\
         [NEXT]\nStrength=100\nSpeed=4\n"
    )))
    .expect("convert rules")
}

/// One AI visit of a `CONV` with fixture health or ammo: whether it became
/// `NEXT`.
fn converted_after_one_visit(
    type_ammo: &str,
    keys: &str,
    health: Option<i32>,
    ammo: Option<i32>,
) -> bool {
    let rules = rules(type_ammo, keys);
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("CONV", "Americans", 10, 10, 0, &rules)
        .expect("CONV spawns");
    if let Some(health) = health {
        sim.substrate
            .entities
            .health_mut(id)
            .expect("health column")
            .set_for_test(health);
    }
    if let Some(ammo) = ammo {
        if sim.entities().get(id).unwrap().ammo().is_none() {
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .install_ammo_for_test(Some(TechnoAmmo::new(8)));
        }
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(ammo);
    }
    sim.object_ai_stage(Some(&rules));
    sim.interner
        .resolve(sim.entities().get(id).unwrap().type_ref())
        == "NEXT"
}

/// `Ext/Foot/Body.cpp:909-927`: the band is `hp > AbovePercent` (or `>=`
/// when the ratio is not positive) and `hp <= BelowPercent`; both negative
/// bounds disable the arm.
#[test]
fn converts_inside_the_health_band() {
    let keys = "Convert.Health=NEXT\nConvert.Health.AbovePercent=25%\n\
                Convert.Health.BelowPercent=75%\n";
    assert!(converted_after_one_visit("", keys, Some(60), None));
    assert!(
        converted_after_one_visit("", keys, Some(75), None),
        "the upper bound is inclusive"
    );
    assert!(!converted_after_one_visit("", keys, Some(90), None));
    assert!(
        !converted_after_one_visit("", keys, Some(25), None),
        "the lower bound is exclusive"
    );
    assert!(!converted_after_one_visit("", keys, Some(10), None));
}

/// `Ext/TechnoType/Body.cpp:1197` only warns about a reversed pair and does
/// not swap it, so the reversed band never converts; an absent target or two
/// negative bounds leave the object alone.
#[test]
fn disabled_and_reversed_health_bands() {
    assert!(
        !converted_after_one_visit("", "", Some(60), None),
        "no key, no conversion"
    );
    assert!(
        !converted_after_one_visit("", "Convert.Health=NEXT\n", Some(60), None),
        "both bounds negative disables the arm"
    );
    assert!(
        !converted_after_one_visit(
            "",
            "Convert.Health=NEXT\nConvert.Health.AbovePercent=90%\n\
             Convert.Health.BelowPercent=10%\n",
            Some(60),
            None
        ),
        "a reversed pair is not swapped and never converts"
    );
}

/// `Ext/Foot/Body.cpp:888-909`: the band is `ammo >= min` and `ammo <= max`,
/// a negative bound is unbounded, and both negative disables the arm.
#[test]
fn converts_inside_the_ammo_band() {
    let keys = "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=2\n\
                Ammo.AutoConvertMaximumAmount=4\n";
    assert!(converted_after_one_visit("Ammo=8\n", keys, None, Some(2)));
    assert!(converted_after_one_visit("Ammo=8\n", keys, None, Some(4)));
    assert!(!converted_after_one_visit("Ammo=8\n", keys, None, Some(1)));
    assert!(!converted_after_one_visit("Ammo=8\n", keys, None, Some(5)));
    let min_only = "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=3\n";
    assert!(converted_after_one_visit(
        "Ammo=8\n",
        min_only,
        None,
        Some(7)
    ));
    assert!(!converted_after_one_visit(
        "Ammo=8\n",
        min_only,
        None,
        Some(2)
    ));
    let max_only = "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMaximumAmount=2\n";
    assert!(converted_after_one_visit(
        "Ammo=8\n",
        max_only,
        None,
        Some(1)
    ));
    assert!(!converted_after_one_visit(
        "Ammo=8\n",
        max_only,
        None,
        Some(3)
    ));
    assert!(!converted_after_one_visit(
        "Ammo=8\n",
        "Ammo.AutoConvertType=NEXT\n",
        None,
        Some(4)
    ));
}

/// A type without `Ammo=` (capacity zero), a missing target and a reversed
/// pair never convert.
#[test]
fn disabled_ammo_conversion_arms() {
    let keys = "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=2\n\
                Ammo.AutoConvertMaximumAmount=4\n";
    assert!(
        !converted_after_one_visit("", keys, None, Some(3)),
        "no type Ammo="
    );
    assert!(!converted_after_one_visit(
        "Ammo=8\n",
        "Ammo.AutoConvertMinimumAmount=2\nAmmo.AutoConvertMaximumAmount=4\n",
        None,
        Some(3)
    ));
    assert!(!converted_after_one_visit(
        "Ammo=8\n",
        "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=5\n\
         Ammo.AutoConvertMaximumAmount=2\n",
        None,
        Some(3)
    ));
    assert!(
        !converted_after_one_visit(
            "Ammo=8\n",
            "Ammo.AutoConvertType=NOSUCH\nAmmo.AutoConvertMinimumAmount=1\n",
            None,
            Some(4)
        ),
        "an unresolved target never converts"
    );
    assert!(
        !converted_after_one_visit(
            "Ammo=8\n",
            "Ammo.AutoConvertType=NEXT\nAmmo.AutoConvertMinimumAmount=abc\n",
            None,
            Some(0)
        ),
        "a failed bound read keeps the -1 default, leaving no band"
    );
}

/// Phobos `TechnoExt::ConvertToType` refuses a conversion to the current
/// type before any side effects; the shared conversion owner rejects it too.
#[test]
fn same_type_conversion_is_rejected() {
    let rules = rules("", "");
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("CONV", "Americans", 10, 10, 0, &rules)
        .expect("CONV spawns");
    let target = crate::rules::superweapon_type::DeliveryType {
        category: crate::rules::object_type::ObjectCategory::Vehicle,
        id: "CONV".to_owned(),
    };
    let mut effects = crate::sim::world::FrameEffects::default();
    assert!(!sim.convert_techno_type(id, &target, &rules, &mut effects));
    assert_eq!(
        sim.interner
            .resolve(sim.entities().get(id).unwrap().type_ref()),
        "CONV"
    );
}
