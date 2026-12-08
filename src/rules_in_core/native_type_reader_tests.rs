//! Per-pass Type reads the ordered Rules processor alone owns: the TechnoType
//! weapon block, ParticleSystemType HoldsWhat, the 25-byte Image that names a
//! Type's fixed ART section, the references that name another Type, from a
//! Type's rules or fixed ART section or from a RulesClass section, and
//! WeaponType Range.

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::*;
use crate::rules::ruleset::RuleSet;

/// ReadGeneral66F362..66F3F8 retains the BuildingType list at Rules+850.
#[test]
fn repair_bay_list_retains_resolved_identities_across_layers() {
    let base = IniFile::from_str(
        "[BuildingTypes]\n0=GADEPT\n1=NADEPT\n[General]\nRepairBay=gadept,none,nadept,gadept\n",
    );
    let mut layers = RulesLayerStack::new(base.clone());
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nRepairBay=\n"),
    );
    let retained = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(retained.repair_bay_types, ["GADEPT", "NADEPT", "GADEPT"]);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nRepairBay=nadept\n"),
    );
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .repair_bay_types,
        ["NADEPT"]
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nRepairBay=<none>\n"),
    );
    assert!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .repair_bay_types
            .is_empty()
    );
    assert!(
        RuleSet::from_ini(&IniFile::from_str("[General]\n"))
            .unwrap()
            .repair_bay_types
            .is_empty()
    );
}

#[test]
fn retail_repair_bay_list_uses_the_stock_depots() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert_eq!(
        retail.rules.repair_bay_types,
        ["GADEPT", "NADEPT", "CAOUTP"]
    );
}

/// AnimType ReadINI reads `SpawnsParticle=` from the Anim's ART section with
/// no default (`0x00428716`), skips an empty read and hands any other name to
/// the same ParticleType factory (`0x00428730` -> `0x00645430`): `none`
/// allocates a ParticleType named `none`; `<none>` allocates nothing.
#[test]
fn spawns_particle_allocates_through_the_particle_factory() {
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=NAMED\n1=NULLED\n2=EMPTY\n",
    ))
    .process_with_fixed_art(&IniFile::from_str(
        "[NAMED]\nSpawnsParticle=none\n[NULLED]\nSpawnsParticle=<none>\n\
         [EMPTY]\nSpawnsParticle=\n",
    ))
    .unwrap();
    let particles = processed
        .ini()
        .section("Particles")
        .expect("SpawnsParticle=none allocates a ParticleType");
    assert_eq!(particles.registry_ids(), ["none"]);
}

#[test]
fn particle_object_image_uses_the_retail_type_name_default() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let id = retail
        .rules
        .p_type_id_by_name("SmallRailgunPart")
        .expect("stock Battle registers SmallRailgunPart");
    assert_eq!(
        retail.rules.particle_type(id).image,
        "SmallRailgunPart",
        "ObjectType constructor supplies the particle ID when Image is absent"
    );
    let system_id = retail
        .rules
        .ps_type_id_by_name("FireStreamSys")
        .expect("stock Battle registers FireStreamSys");
    assert_eq!(
        retail.rules.particle_system_type(system_id).image,
        "TWLT036",
        "the inherited ObjectType reader retains explicit Image"
    );
}

#[test]
fn particle_object_image_uses_its_type_name_on_reached_layers() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Particles]\n0=RetainedParticle\n1=DefaultParticle\n\
         [ParticleSystems]\n0=RetainedSystem\n1=DefaultSystem\n\
         [RetainedParticle]\nBehavesLike=Gas\nImage=EARLY\n\
         [DefaultParticle]\nBehavesLike=Gas\n\
         [RetainedSystem]\nHoldsWhat=RetainedParticle\nImage=EARLY\n\
         [DefaultSystem]\nHoldsWhat=RetainedParticle\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str(
            "[RetainedParticle]\nImage=none\n\
             [DefaultParticle]\nFixtureOnly=1\n\
             [RetainedSystem]\nHoldsWhat=RetainedParticle\nImage=MIDDLE\n",
        ),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[RetainedParticle]\nFixtureOnly=2\n\
             [DefaultParticle]\nFixtureOnly=2\n\
             [RetainedSystem]\nHoldsWhat=RetainedParticle\nImage=\n",
        ),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("layered particle rules");
    let particle_id = rules
        .p_type_id_by_name("RetainedParticle")
        .expect("root-registered particle");
    assert_eq!(
        rules.particle_type(particle_id).image,
        "none",
        "Image=none is retained as literal ObjectType text and a later missing key keeps it"
    );
    let default_id = rules
        .p_type_id_by_name("DefaultParticle")
        .expect("root-registered particle");
    assert_eq!(
        rules.particle_type(default_id).image,
        "DefaultParticle",
        "later missing Image keys retain the constructor's type-name buffer"
    );
    let system_id = rules
        .ps_type_id_by_name("RetainedSystem")
        .expect("root-registered particle system");
    assert_eq!(
        rules.particle_system_type(system_id).image,
        "MIDDLE",
        "a present Image overrides and a later empty ReadString retains it"
    );
    let default_system_id = rules
        .ps_type_id_by_name("DefaultSystem")
        .expect("root-registered particle system");
    assert_eq!(
        rules.particle_system_type(default_system_id).image,
        "DefaultSystem",
        "a registered system with no Image keeps the ObjectType constructor default"
    );
}

/// WarheadType ReadINI's `DebrisTypes=` (`0x0075DAF5`) keeps only the tokens
/// VoxelAnimType's FindOrAllocate (`0x0074B960`) answers, which drops `none`
/// and `<none>` (`0x0075DB43`). The typed read kept them as names.
#[test]
fn warhead_debris_types_read_none_as_null() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VoxelAnims]\n0=TIRE\n[Warheads]\n0=WH\n[WH]\nDebrisTypes=none,TIRE,<none>\n",
    ))
    .unwrap();

    assert_eq!(rules.warhead("WH").unwrap().debris_types, ["TIRE"]);
}

/// ParticleType `Warhead=` (`0x00645043..0x00645067`) and the RulesClass
/// pointers of [`RulesTypeReferences`] go through factories that answer null
/// for `none` and `<none>`. VERA's typed reads kept those names, so a `none`
/// named a warhead or particle system nothing defines.
#[test]
fn rules_type_references_read_none_as_null() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[Particles]\n0=GAS\n[GAS]\nWarhead=none\n\
         [CombatDamage]\nIvanWarhead=none\nDefaultSparkSystem=<none>\nC4Warhead=none\n\
         CrushWarhead=<none>\nIonCannonWarhead=none\n\
         [Radiation]\nRadSiteWarhead=none\n\
         [SpecialWeapons]\nMutateWarhead=none\nMutateExplosionWarhead=<none>\n",
    ))
    .unwrap();

    let gas = rules.p_type_id_by_name("GAS").unwrap();
    assert_eq!(rules.particle_type(gas).warhead, None);
    assert_eq!(rules.combat_damage.ivan_warhead, None);
    assert_eq!(rules.combat_damage.default_spark_system, None);
    let bridge = &rules.bridge_warheads;
    assert_eq!(
        [&bridge.c4_name, &bridge.crush_name, &bridge.ion_cannon_name],
        ["", "", ""]
    );
    assert_eq!(rules.radiation.site_warhead, "");
    assert_eq!(
        [
            &rules.general.mutate_warhead,
            &rules.general.mutate_explosion_warhead
        ],
        ["", ""]
    );
}

/// The RulesClass constructor leaves `C4Warhead=`, `CrushWarhead=`,
/// `IonCannonWarhead=` and `RadSiteWarhead=` null (`0x00666B52`, `0x00666B58`,
/// `0x00666BD5`, `0x00667801`), and a reader keeps the field on an empty read
/// (RadSite: `0x0066D0EA` reloads it, `0x0066D127` stores it back). VERA's
/// typed reads invented `Super`, `Crush`, `IonCannonWH` and `RadSite`.
#[test]
fn rules_class_type_pointers_start_null() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nMaxDamage=500\nCrushWarhead=\n[Radiation]\nRadDurationMultiple=1\n",
    ))
    .unwrap();

    let bridge = &rules.bridge_warheads;
    assert_eq!(
        [&bridge.c4_name, &bridge.crush_name, &bridge.ion_cannon_name],
        ["", "", ""]
    );
    assert_eq!(rules.radiation.site_warhead, "");
}

/// The rocket types (`[General] <prefix>Type=`, AircraftType's factory
/// through `0x0067BD30`) and the six `[CombatDamage]` rocket warheads
/// (`0x0075E3B0`) answer null for `none` and `<none>`; an empty read keeps
/// the earlier pass's. VERA's second read kept `none` as a name.
#[test]
fn rocket_references_read_none_as_null() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nV3RocketType=V3ROCKET\nDMislType=DMISL\n\
         [CombatDamage]\nV3Warhead=V3WH\nDMislWarhead=DMISLWH\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[General]\nV3RocketType=none\nDMislType=\n\
             [CombatDamage]\nV3Warhead=<none>\nDMislEliteWarhead=none\n",
        ),
    );
    let missiles = layers.process().unwrap().missile_spawn().clone();

    assert_eq!(missiles.v3.type_name, "");
    assert_eq!(missiles.dmisl.type_name, "DMISL");
    assert_eq!(missiles.family_of("none"), None);
    assert_eq!([&missiles.v3.warhead, &missiles.v3.elite_warhead], ["", ""]);
    assert_eq!(
        [&missiles.dmisl.warhead, &missiles.dmisl.elite_warhead],
        ["DMISLWH", ""]
    );
}

/// ReadCombatDamage66C2A1..66C2CF retains the `FlameDamage=` Warhead at
/// Rules+F84 (retail authors `FlameDamage=Fire`), beside FlameDamage2 at +F88;
/// the crate Napalm arm reads the former (`0x00482803`, `0x00482827`). An
/// omitted key keeps the constructor null, and `none` keeps it null too.
#[test]
fn combat_damage_flame_warhead_pointer_publishes() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nFlameDamage=Fire\nFlameDamage2=Fire2\n[Warheads]\n0=Fire\n1=Fire2\n",
    ))
    .unwrap();
    assert_eq!(
        rules
            .combat_damage
            .flame_damage()
            .map(str::to_ascii_uppercase)
            .as_deref(),
        Some("FIRE")
    );
    assert_eq!(
        rules
            .combat_damage
            .flame_damage2()
            .map(str::to_ascii_uppercase)
            .as_deref(),
        Some("FIRE2")
    );

    let absent = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nFlameDamage2=Fire2\n[Warheads]\n0=Fire2\n",
    ))
    .unwrap();
    assert_eq!(absent.combat_damage.flame_damage(), None);

    let none = RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nFlameDamage=none\n[Warheads]\n0=Fire\n",
    ))
    .unwrap();
    assert_eq!(none.combat_damage.flame_damage(), None);
}

/// Each list entry is the Type its factory found or allocated: a token names
/// the registered Type, whatever its case, and a token longer than 24 bytes
/// names the Type of its first 24 (`AbstractType` `0x00410800`). VERA's typed
/// reads kept the authored token.
#[test]
fn type_lists_name_the_type_the_factory_found() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let long = "LONGBUILDINGNAMEOVER24BYTESX";
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=GACNST\n1={long}\n[GACNST]\nFoundation=1x1\n\
         [{long}]\nFoundation=1x1\n\
         [General]\nShipyard=gacnst\n[AI]\nBuildConst=gacnst\nBuildPower={long}\n"
        )))
        .unwrap();

        assert_eq!(rules.shipyard_types, ["GACNST"]);
        assert_eq!(rules.build_const_types(), ["GACNST"]);
        // Ares's Find-only Buf_AI read (1005B830, hook 0x672B0E) compares the
        // whole token with the stored 24-byte ID, so the long name finds none.
        let long_type: &[&str] = if ares_way { &[] } else { &[&long[..24]] };
        assert_eq!(rules.build_power_types, long_type);
    }
}
