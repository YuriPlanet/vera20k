//! Phobos `Explodes.KillPassengers` and `Explodes.DuringBuildup`
//! (`TechnoClass_ReceiveDamage_Explodes`, hook `0x702603`).

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules_with(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn rules_with_general(general: &str, techno: &str, building: &str) -> RuleSet {
    rules_with(&format!(
        "[General]\n{general}\
         [VehicleTypes]\n0=TANK\n\
         [BuildingTypes]\n0=BUILD\n\
         [TANK]\nStrength=200\n{techno}\n\
         [BUILD]\nStrength=1000\n{building}\n"
    ))
}

#[test]
fn the_explodes_keys_default_to_true_without_phobos() {
    let rules = rules_with_general("", "", "");
    assert!(!rules.phobos());
    assert!(
        rules
            .object("TANK")
            .unwrap()
            .explodes_kill_passengers(&rules)
    );
    assert!(
        rules
            .object("BUILD")
            .unwrap()
            .explodes_during_buildup(&rules)
    );

    let off = rules_with_general(
        "Phobos=no\nExplodes.KillPassengers=no\nExplodes.DuringBuildup=no\n",
        "Explodes.KillPassengers=no\n",
        "Explodes.DuringBuildup=no\n",
    );
    assert!(!off.phobos(), "[General] Phobos=no wins over the keys");
    assert!(
        off.object("TANK").unwrap().explodes_kill_passengers(&off),
        "a game with Phobos off kills the passengers"
    );
    assert!(
        off.object("BUILD").unwrap().explodes_during_buildup(&off),
        "a game with Phobos off explodes during buildup"
    );
}

#[test]
fn a_type_overrides_the_global_explodes_values() {
    let rules = rules_with_general(
        "Explodes.KillPassengers=no\nExplodes.DuringBuildup=no\n",
        "Explodes.KillPassengers=yes\n",
        "Explodes.DuringBuildup=yes\n",
    );
    assert!(rules.phobos(), "the keys select Phobos");
    assert!(
        rules
            .object("TANK")
            .unwrap()
            .explodes_kill_passengers(&rules),
        "a TechnoType's yes overrides the global no"
    );
    assert!(
        rules
            .object("BUILD")
            .unwrap()
            .explodes_during_buildup(&rules),
        "a BuildingType's yes overrides the global no"
    );

    let global = rules_with_general(
        "Explodes.KillPassengers=no\nExplodes.DuringBuildup=no\n",
        "",
        "",
    );
    assert!(
        !global
            .object("TANK")
            .unwrap()
            .explodes_kill_passengers(&global)
    );
    assert!(
        !global
            .object("BUILD")
            .unwrap()
            .explodes_during_buildup(&global)
    );

    let own = rules_with_general(
        "Explodes.KillPassengers=yes\nExplodes.DuringBuildup=yes\n",
        "Explodes.KillPassengers=no\n",
        "Explodes.DuringBuildup=no\n",
    );
    assert!(!own.object("TANK").unwrap().explodes_kill_passengers(&own));
    assert!(!own.object("BUILD").unwrap().explodes_during_buildup(&own));
}

#[test]
fn a_type_key_alone_selects_phobos() {
    let techno = rules_with_general("", "Explodes.KillPassengers=no\n", "");
    assert!(
        techno.phobos(),
        "TechnoTypeExplodes.KillPassengers is Phobos' own key"
    );
    assert!(
        !techno
            .object("TANK")
            .unwrap()
            .explodes_kill_passengers(&techno)
    );

    let building = rules_with_general("", "", "Explodes.DuringBuildup=no\n");
    assert!(
        building.phobos(),
        "BuildingTypeExplodes.DuringBuildup is Phobos' own key"
    );
    assert!(
        !building
            .object("BUILD")
            .unwrap()
            .explodes_during_buildup(&building)
    );

    let vehicle = rules_with_general("", "Explodes.DuringBuildup=no\n", "");
    assert!(
        !vehicle.phobos(),
        "a BuildingType key on a VehicleType is not read"
    );
}

#[test]
fn the_explodes_values_enter_the_multiplayer_rules_hash() {
    let base = rules_with_general("Phobos=yes\n", "", "");
    assert!(base.phobos());
    let before = base.simulation_config_hash();

    let mut global = base.clone();
    global.general.explodes_kill_passengers = false;
    assert_ne!(
        before,
        global.simulation_config_hash(),
        "the global value is part of the digest"
    );

    let mut own = base.clone();
    let tank = own
        .object_list
        .iter_mut()
        .find(|object| object.id.eq_ignore_ascii_case("TANK"))
        .unwrap();
    tank.phobos_explodes_kill_passengers = Some(false);
    assert_ne!(
        before,
        own.simulation_config_hash(),
        "a type's value is part of the digest"
    );
}
