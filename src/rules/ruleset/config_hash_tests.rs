use super::super::{IniFile, RuleSet};

#[test]
fn phobos_off_ares_scatter_digest_keeps_old_bullet_type_ext_source() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let rules_for = |phobos: bool, map: Option<&str>| {
        let general = if phobos {
            "[General]\nPhobos=yes\n"
        } else {
            ""
        };
        let base = IniFile::from_str(&format!(
            "{general}[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
             [GUN]\nProjectile=SHOT\nRange=4\n\
             [SHOT]\nBallisticScatter.Min=1\nBallisticScatter.Max=2\n"
        ));
        let mut layers = RulesLayerStack::new(base).with_ares_mix(true);
        if let Some(map) = map {
            layers.push(RulesLayerKind::Scenario, IniFile::from_str(map));
        }
        RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
    };
    let cell = crate::util::lepton::LEPTONS_PER_CELL_I32;
    let authored = rules_for(false, None);
    let mut cleared = rules_for(
        false,
        Some("[SHOT]\nBallisticScatter.Min=<default>\nBallisticScatter.Max=none\n"),
    );
    assert_ne!(
        authored.source_ini_hash(),
        cleared.source_ini_hash(),
        "the map layer changes the source stack"
    );
    cleared.source_ini_hash = authored.source_ini_hash;
    assert!(authored.ares());
    assert!(!authored.phobos());
    assert!(!cleared.phobos());
    let authored_shot = authored.projectile("SHOT").unwrap();
    let cleared_shot = cleared.projectile("SHOT").unwrap();
    assert_eq!(authored_shot.phobos_ballistic_scatter_min, Some(cell));
    assert_eq!(authored_shot.phobos_ballistic_scatter_max, Some(2 * cell));
    assert_eq!(cleared_shot.phobos_ballistic_scatter_min, None);
    assert_eq!(cleared_shot.phobos_ballistic_scatter_max, None);
    assert_eq!(
        cleared_shot.bullet_type_ext.ballistic_scatter_min,
        Some(cell)
    );
    assert_eq!(
        cleared_shot.bullet_type_ext.ballistic_scatter_max,
        Some(2 * cell)
    );
    assert_eq!(
        authored.simulation_config_hash(),
        cleared.simulation_config_hash(),
        "Phobos-off Ares rules keep the old BulletTypeExt hash source"
    );

    let on_authored = rules_for(true, None);
    let mut on_cleared = rules_for(
        true,
        Some("[SHOT]\nBallisticScatter.Min=<default>\nBallisticScatter.Max=none\n"),
    );
    on_cleared.source_ini_hash = on_authored.source_ini_hash;
    assert!(on_authored.phobos());
    assert!(on_cleared.phobos());
    assert_eq!(
        on_cleared
            .projectile("SHOT")
            .unwrap()
            .bullet_type_ext
            .ballistic_scatter_min,
        Some(cell)
    );
    assert_eq!(
        on_cleared
            .projectile("SHOT")
            .unwrap()
            .phobos_ballistic_scatter_min,
        None
    );
    assert_ne!(
        on_authored.simulation_config_hash(),
        on_cleared.simulation_config_hash(),
        "Phobos-on rules hash the Phobos hook's own scatter fields"
    );
}

#[test]
fn kratos_anim_damage_fields_join_the_current_digest() {
    use crate::rules::art_data::ArtRegistry;

    let build = |props: &str| {
        let rules_ini = IniFile::from_str("[General]\nKratos=yes\n[Animations]\n0=KRAT\n");
        let art_ini = IniFile::from_str(&format!("[KRAT]\nRate=450\nLoopCount=-1\n{props}"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("KRAT", 8);
        rules.install_art_fixture(art);
        rules
    };
    let two = build("Damage=10\nDamage.Delay=2\n");
    let three = build("Damage=10\nDamage.Delay=3\n");
    assert!(two.kratos());
    assert_ne!(
        two.simulation_config_hash(),
        three.simulation_config_hash(),
        "Damage.Delay changes the current simulation digest"
    );
}

/// The digest of the rules `ini` holds with the text's own hash left out, so
/// only what the digest's parts fold tells two rule sets apart.
fn folded_digest(ini: &str) -> u64 {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(ini)).unwrap();
    rules.source_ini_hash = 0;
    rules.simulation_config_hash()
}

const VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

#[test]
fn a_phobos_game_folds_its_parts_even_with_stock_values() {
    for corridor in [true, false] {
        let general =
            |phobos: bool| format!("[General]\nPhobos={phobos}\nAStarCorridor={corridor}\n");
        assert!(
            RuleSet::from_ini(&IniFile::from_str(&general(true)))
                .unwrap()
                .phobos()
        );
        assert_ne!(
            folded_digest(&general(true)),
            folded_digest(&general(false))
        );
    }
}

#[test]
fn phobos_warhead_debris_settings_join_the_digest() {
    let ini = |general: &str, keys: &str| {
        format!(
            "[General]\nPhobos=yes\n{general}[Warheads]\n0=W\n[W]\n{keys}{VERSES}\
             [Animations]\n0=A\n"
        )
    };
    let with = ini(
        "Debris.Conventional=yes\n",
        "DebrisAnims=A\nDebris.Conventional=yes\nDebrisTypes.Limit=no\nDebrisMinimums=1,2\n",
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&with)).unwrap();
    assert!(rules.phobos());
    assert_eq!(
        rules.warhead("W").unwrap().debris_anims(),
        Some(["A".to_owned()].as_slice())
    );
    assert_ne!(folded_digest(&with), folded_digest(&ini("", "")));
}

#[test]
fn phobos_rocker_amplitude_joins_the_digest() {
    let ini = |keys: &str| {
        format!("[General]\nPhobos=yes\n[Warheads]\n0=W\n[W]\nRocker=yes\n{keys}{VERSES}")
    };
    let with = ini("Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=200\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&with)).unwrap();
    assert!(rules.phobos());
    let warhead = rules.warhead("W").unwrap();
    assert_eq!(warhead.rocker_amplitude_multiplier(), 1.5);
    assert_eq!(warhead.rocker_amplitude_override(), Some(200));
    assert_ne!(folded_digest(&with), folded_digest(&ini("")));
}

#[test]
fn phobos_warhead_jumpjet_overrides_join_the_digest() {
    let ini = |keys: &str| {
        format!(
            "[General]\nPhobos=yes\n[CombatDamage]\nParasite.DisableParticleSystem=yes\n\
             [Warheads]\n0=LIFT\n[LIFT]\nIsLocomotor=yes\nLocomotor=Jumpjet\n{keys}"
        )
    };
    let with = ini("JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
         JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
         JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&with)).unwrap();
    assert!(rules.phobos());
    assert!(rules.combat_damage.parasite_disable_particle_system);
    assert_ne!(folded_digest(&with), folded_digest(&ini("")));
}

#[test]
fn phobos_temporal_and_psychedelic_settings_join_the_digest() {
    let ini = |globals: &str, keys: &str| {
        format!(
            "[General]\nPhobos=yes\n[CombatDamage]\n{globals}\
             [Warheads]\n0=W\n[W]\nPsychedelic=yes\n{keys}Damage.Deployed=2.5\n{VERSES}"
        )
    };
    let with = ini(
        "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=add\n",
        "Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=max\n",
    );
    assert!(
        RuleSet::from_ini(&IniFile::from_str(&with))
            .unwrap()
            .phobos()
    );
    assert_ne!(folded_digest(&with), folded_digest(&ini("", "")));
}

#[test]
fn phobos_parasite_settings_join_the_digest() {
    for kratos in ["", "Kratos=yes\n"] {
        let ini = |globals: &str, keys: &str| {
            format!(
                "[General]\nPhobos=yes\n{kratos}\
                 [CombatDamage]\nDefaultSparkSystem=SPARKS\n{globals}\
                 [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
                 [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
                 [Warheads]\n0=W\n[W]\nParasite=yes\n{keys}{VERSES}"
            )
        };
        let with = ini(
            "Parasite.DisableParticleSystem=yes\n[AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n",
            "Parasite.ParticleSystem=CUSTOM\nParasite.DisableParticleSystem=no\n\
             Parasite.CullingTarget=units\nParasite.GrappleAnim=WH_G\n",
        );
        let rules = RuleSet::from_ini(&IniFile::from_str(&with)).unwrap();
        assert!(rules.phobos());
        assert_eq!(rules.kratos(), !kratos.is_empty());
        let warhead = rules.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), Some("CUSTOM"));
        assert_eq!(warhead.parasite_disable_particle_system(), Some(false));
        assert_eq!(
            warhead.parasite_culling_target().bits(),
            crate::rules::phobos_crit::AffectedTarget::UNIT.bits()
        );
        assert_eq!(warhead.parasite_grapple_anim(), Some(Some("WH_G")));
        assert_ne!(
            folded_digest(&with),
            folded_digest(&ini("", "")),
            "{kratos}"
        );
    }
}

/// `AffectsNeutral=no` enters its own digest block, which separates the value.
#[test]
fn affects_neutral_joins_the_digest() {
    let ini = |affects: &str| {
        format!(
            "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\n\
             AffectsNeutral={affects}\n{VERSES}"
        )
    };
    assert_ne!(folded_digest(&ini("no")), folded_digest(&ini("yes")));
}

#[test]
fn kratos_mobile_base_normal_joins_the_digest() {
    let build = |extra: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n{extra}"
        ));
        RuleSet::from_ini(&ini).unwrap()
    };
    let mut plain = build("");
    assert!(plain.kratos());
    let unit = build("BaseNormal=yes\n");
    plain.source_ini_hash = unit.source_ini_hash;
    assert_ne!(
        unit.simulation_config_hash(),
        plain.simulation_config_hash(),
        "a type's BaseNormal reaches the digest"
    );

    let mut with_global = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nKratos=yes\n[CombatDamage]\nAllowUnitAsBaseNormal=yes\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nBaseNormal=yes\n",
    ))
    .unwrap();
    with_global.source_ini_hash = unit.source_ini_hash;
    assert_ne!(
        with_global.simulation_config_hash(),
        unit.simulation_config_hash(),
        "AllowUnitAsBaseNormal changes the digest of the same game"
    );

    let mut disabled = build("BaseNormal=no\n");
    disabled.source_ini_hash = unit.source_ini_hash;
    assert_ne!(
        disabled.simulation_config_hash(),
        unit.simulation_config_hash(),
        "a type's BaseNormal reaches the digest"
    );
    assert_eq!(
        disabled.simulation_config_hash(),
        plain.simulation_config_hash(),
        "a Kratos game without mobile base nodes folds no base-normal part"
    );
}

#[test]
fn phobos_extra_shadow_only_art_key_keeps_simulation_config_hash() {
    let rules_for = |extra_shadow: bool| {
        let art_text = format!(
            "[FIRE]\nStart=0\nRate=1\nScorch=yes\nExtraShadow={}\n",
            if extra_shadow { "yes" } else { "no" }
        );
        let art_ini = IniFile::from_str(&art_text);
        let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
            &IniFile::from_str("[General]\nPhobos=yes\n[Animations]\n0=FIRE\n"),
            &art_ini,
            &[],
        )
        .unwrap();
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("FIRE", 2);
        rules.install_art_fixture(art);
        rules
    };
    let yes = rules_for(true);
    let no = rules_for(false);
    assert!(yes.simulation_config_hash() != 0);
    assert_eq!(
        yes.simulation_config_hash(),
        no.simulation_config_hash(),
        "ExtraShadow changes only presentation and stays out of the simulation digest"
    );
}

#[test]
fn phobos_anim_appearance_keys_stay_out_of_the_simulation_config_hash() {
    let hash = |art_extra: &str, audio: &str| {
        let art_ini = IniFile::from_str(&format!("[FIRE]\nStart=0\nRate=1\nEnd=10\n{art_extra}"));
        let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
            &IniFile::from_str(&format!(
                "[General]\nPhobos=yes\n\
                 [Colors]\nGold=40,200,255\nBlue=10,200,255\n\
                 [AudioVisual]\n{audio}\
                 [Animations]\n0=FIRE\n"
            )),
            &art_ini,
            &[],
        )
        .unwrap();
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("FIRE", 11);
        rules.install_art_fixture(art);
        rules.simulation_config_hash()
    };
    let base = hash("", "");
    assert_ne!(base, 0);
    assert_eq!(
        base,
        hash(
            "AltPalette.ApplyLighting=yes\nAltPalette.UseInvokerFallback=yes\n\
             TheaterPalette=yes\nTiled.Interval=24\nTiled.AlignToCenter=yes\n\
             Translucency.Cloaked=75\nTranslucency.Interpolation=linear\n\
             Translucency.Keyframe0.Percentage=0\nTranslucency.Keyframe0.Value=25\n\
             Translucency.Keyframe1.Percentage=1\nTranslucency.Keyframe1.Value=75\n",
            "",
        ),
        "Phobos animation appearance ART keys are presentation-only"
    );
    // [AudioVisual] lives in rules INI text, which every existing rules-side
    // key already folds through source_ini_hash; it therefore reaches the
    // multiplayer digest without a dedicated rules part or tag.
    assert_ne!(
        base,
        hash(
            "",
            "AnimRemapDefaultColorScheme=Blue\nAnimRemapUseInvokerFallback=yes\n",
        ),
        "rules-side appearance keys change the digest through source_ini_hash"
    );
}

#[test]
fn phobos_anim_damage_and_attach_fields_enter_the_config_hash() {
    let hash = |art: &str, global: &str| {
        let rules = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n{global}[Animations]\n0=KRAT\n"
        ));
        let art = IniFile::from_str(&format!("[KRAT]\nRate=450\n{art}"));
        let mut processed = RuleSet::from_ini_with_fixed_art_for_test(&rules, &art).unwrap();
        processed.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        processed.simulation_config_hash()
    };
    let base = hash("", "");
    assert_eq!(base, hash("AttachedAnimPosition=default\n", ""));
    assert_eq!(
        base,
        hash(
            "Damage.DealtByInvoker=<default>\nDamage.ApplyFirepowerMult=<default>\n",
            ""
        )
    );
    assert_ne!(base, hash("", "AnimDamage.DealtByInvoker=yes\n"));
    assert_ne!(base, hash("", "AnimDamage.ApplyFirepowerMult=yes\n"));
    for art in [
        "AttachedAnimPosition=center\n",
        "AttachedAnimPosition=ground\n",
        "Layer.UseObjectLayer=yes\n",
        "Layer.UseObjectLayer=no\n",
        "Damage.Delay=3\n",
        "Damage.DealtByInvoker=yes\n",
        "Damage.ApplyOncePerLoop=yes\n",
        "Damage.ApplyFirepowerMult=yes\n",
        "Weapon=WZAP\n",
    ] {
        assert_ne!(base, hash(art, ""), "{art}");
    }
}

#[test]
fn phobos_initial_strength_fields_join_the_digest_only_when_non_stock() {
    let infantry = |extra: &str| {
        format!("[General]\nPhobos=yes\n[InfantryTypes]\n0=INF\n[INF]\nStrength=100\n{extra}")
    };
    let base = folded_digest(&infantry(""));
    assert_eq!(
        base,
        folded_digest(&infantry("InitialStrength=100\n")),
        "an authored value equal to Strength leaves the stock digest"
    );
    assert_ne!(
        base,
        folded_digest(&infantry("InitialStrength=35\n")),
        "a different starting health changes the simulation digest"
    );

    let building = |extra: &str| {
        format!(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=VAT\n\
             [VAT]\nStrength=500\nCloning=yes\n{extra}"
        )
    };
    let base = folded_digest(&building(""));
    assert_eq!(
        base,
        folded_digest(&building("InitialStrength.Cloning=1\n")),
        "an authored single 1.0 leaves the stock digest"
    );
    assert_ne!(
        base,
        folded_digest(&building("InitialStrength.Cloning=0.5\n"))
    );
    assert_ne!(
        base,
        folded_digest(&building("InitialStrength.Cloning=0.5, 0.75\n"))
    );

    let non_cloning = |extra: &str| {
        format!(
            "[General]\nPhobos=yes\n[BuildingTypes]\n0=VAT\n\
             [VAT]\nStrength=500\nCloning=no\n{extra}"
        )
    };
    assert_eq!(
        folded_digest(&non_cloning("")),
        folded_digest(&non_cloning("InitialStrength.Cloning=0.5\n")),
        "a Cloning=no building never applies the percentage"
    );
}

#[test]
fn kratos_attach_effect_standalone_fields_enter_the_config_hash() {
    let hash = |warhead_extra: &str, object_extra: &str, weapon_extra: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n\
             [VehicleTypes]\n0=TANK\n\
             [TANK]\nStrength=300\nPrimary=GUN\n{object_extra}\
             [WeaponTypes]\n0=GUN\n\
             [GUN]\nDamage=10\nRange=5\nROF=20\nWarhead=HE\n{weapon_extra}\
             [Warheads]\n0=HE\n\
             [HE]\nVerses=100%\n{warhead_extra}"
        ));
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.source_ini_hash = 0;
        rules.simulation_config_hash()
    };
    let base = hash("", "", "");
    assert_ne!(
        base,
        hash("IgnoreStandShareDamage=yes\n", "", ""),
        "a warhead key that affects Stand damage sharing enters the digest"
    );
    assert_ne!(
        base,
        hash("", "StandTrainCabinLength=1024\n", ""),
        "a type key that affects train Stand spacing enters the digest"
    );
    assert_ne!(
        base,
        hash("", "", "AttachFire.CheckRange=yes\n"),
        "a weapon AttachFire key enters the digest"
    );
}
