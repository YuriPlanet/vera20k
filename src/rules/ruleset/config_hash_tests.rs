use super::super::{IniFile, RuleSet};

#[test]
fn a_save_from_the_previous_pathfinder_still_loads() {
    let ini = IniFile::from_str("[General]\n");
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert!(rules.general.astar_corridor);
    for tag in [b"astar-corridor-v20", b"astar-corridor-v19"] {
        let saved = rules.config_hash_with_pathfinder(Some(tag));
        assert_ne!(saved, rules.simulation_config_hash());
        assert!(rules.matches_previous_pathfinder_save(&ini, saved));
        assert!(rules.matches_previous_simulation_save(&ini, saved));
        assert!(!rules.matches_previous_pathfinder_save(&ini, saved ^ 1));
    }
    // With the corridor off no version is hashed, so there is no
    // previous digest to upgrade from.
    let off = IniFile::from_str("[General]\nAStarCorridor=no\n");
    let original = RuleSet::from_ini(&off).unwrap();
    let unused = original.config_hash_with_pathfinder(Some(b"astar-corridor-v19"));
    assert!(!original.matches_previous_pathfinder_save(&off, unused));
}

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
fn kratos_anim_damage_fields_join_the_current_digest_with_a_save_fallback() {
    use crate::rules::art_data::ArtRegistry;

    let build = |general: &str, props: &str| {
        let rules_ini =
            IniFile::from_str(&format!("[General]\n{general}[Animations]\n0=KRAT\n"));
        let art_ini = IniFile::from_str(&format!("[KRAT]\nRate=450\nLoopCount=-1\n{props}"));
        let mut rules =
            RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("KRAT", 8);
        rules.install_art_fixture(art);
        rules
    };
    let two = build("Kratos=yes\n", "Damage=10\nDamage.Delay=2\n");
    let three = build("Kratos=yes\n", "Damage=10\nDamage.Delay=3\n");
    assert!(two.kratos());
    assert_ne!(
        two.config_hash_with_pathfinder(None),
        three.config_hash_with_pathfinder(None),
        "Damage.Delay changes the current simulation digest"
    );
    let phobos = build("Kratos=yes\nPhobos=yes\n", "Damage=10\nDamage.Delay=2\n");
    assert!(phobos.phobos());
    for (general, rules) in [
        ("Kratos=yes\n", &two),
        ("Kratos=yes\nPhobos=yes\n", &phobos),
    ] {
        let path: Option<&[u8]> = rules
            .general
            .astar_corridor
            .then_some(b"astar-corridor-v20");
        // The digest written before the Kratos fields joined it:
        // voxel-debris and Phobos flak-scatter fields already present,
        // the warhead-debris and Kratos AnimType/global fields absent.
        let old = rules
            .config_hash_for_save(path, true, true, false, false, false, false, false, false);
        assert_ne!(old, rules.simulation_config_hash());
        assert!(
            rules.matches_previous_simulation_save(
                &IniFile::from_str(&format!("[General]\n{general}")),
                old
            ),
            "{general}"
        );
        // The upstream digest with the warhead-debris fields present
        // before the Kratos fields joined it.
        let before_kratos = rules
            .config_hash_for_save(path, true, true, true, false, false, false, false, false);
        assert!(
            rules.matches_previous_simulation_save(
                &IniFile::from_str(&format!("[General]\n{general}")),
                before_kratos
            ),
            "{general}"
        );
    }
}

#[test]
fn pre_debris_phobos_saves_match_only_the_full_previous_digest() {
    for corridor in [true, false] {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\nAStarCorridor={corridor}\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.phobos());
        assert_eq!(rules.general.astar_corridor, corridor);
        let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
        let old = rules
            .config_hash_for_save(path, false, false, false, false, false, false, false, false);
        assert_ne!(old, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, old));
        assert!(!rules.matches_previous_simulation_save(&ini, old ^ 1));
        let before_flak = rules
            .config_hash_for_save(path, true, false, false, false, false, false, false, false);
        assert_ne!(before_flak, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, before_flak));
        let previous = rules.config_hash_for_save(
            Some(b"astar-corridor-v19"),
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(
            rules.matches_previous_simulation_save(&ini, previous),
            corridor
        );
    }
}

#[test]
fn pre_warhead_debris_saves_match_before_the_warhead_debris_digest() {
    for corridor in [true, false] {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\nAStarCorridor={corridor}\nDebris.Conventional=yes\n\
             [Warheads]\n0=W\n[W]\nDebrisAnims=A\nDebris.Conventional=yes\n\
             DebrisTypes.Limit=no\nDebrisMinimums=1,2\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Animations]\n0=A\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.phobos());
        assert_eq!(
            rules.warhead("W").unwrap().debris_anims(),
            Some(["A".to_owned()].as_slice())
        );
        let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
        let before = rules
            .config_hash_for_save(path, true, true, false, false, false, false, false, false);
        assert_ne!(before, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, before));
        assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
        let before_old_path = rules.config_hash_for_save(
            Some(b"astar-corridor-v19"),
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(
            rules.matches_previous_simulation_save(&ini, before_old_path),
            corridor
        );
    }
}

#[test]
fn pre_rocker_amplitude_saves_match_before_the_rocker_amplitude_digest() {
    for corridor in [true, false] {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
             [Warheads]\n0=W\n[W]\nRocker=yes\n\
             Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=200\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.phobos());
        let warhead = rules.warhead("W").unwrap();
        assert_eq!(warhead.rocker_amplitude_multiplier(), 1.5);
        assert_eq!(warhead.rocker_amplitude_override(), Some(200));
        let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
        let before = rules
            .config_hash_for_save(path, true, true, true, false, false, false, false, false);
        assert_ne!(before, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, before));
        assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
        let before_old_path = rules.config_hash_for_save(
            Some(b"astar-corridor-v19"),
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(
            rules.matches_previous_simulation_save(&ini, before_old_path),
            corridor
        );
    }
}

#[test]
fn pre_warhead_jumpjet_override_saves_match_before_the_jumpjet_digest() {
    for corridor in [true, false] {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
             [CombatDamage]\nParasite.DisableParticleSystem=yes\n\
             [Warheads]\n0=LIFT\n[LIFT]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
             JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.phobos());
        assert!(rules.combat_damage.parasite_disable_particle_system);
        let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
        let before_parent =
            rules.config_hash_for_save(path, true, true, true, true, true, true, false, false);
        let before_parasite =
            rules.config_hash_for_save(path, true, true, true, true, true, false, false, false);
        assert_ne!(before_parent, rules.simulation_config_hash());
        assert_ne!(before_parasite, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, before_parent));
        assert!(rules.matches_previous_simulation_save(&ini, before_parasite));
        assert!(!rules.matches_previous_simulation_save(&ini, before_parent ^ 1));
        assert!(!rules.matches_previous_simulation_save(&ini, before_parasite ^ 1));
    }
}

#[test]
fn pre_temporal_psychedelic_saves_match_before_the_temporal_digest() {
    for corridor in [true, false] {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
             [CombatDamage]\nTemporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
             Psychedelic.StackingMode=add\n\
             [Warheads]\n0=W\n[W]\nPsychedelic=yes\nTemporal.ApplyVersus=no\n\
             Temporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=max\n\
             Damage.Deployed=2.5\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.phobos());
        let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
        let before =
            rules.config_hash_for_save(path, true, true, true, true, true, true, true, false);
        assert_ne!(before, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, before));
        assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
    }
}

#[test]
fn pre_parasite_settings_saves_match_before_the_parasite_digest() {
    for corridor in [true, false] {
        for kratos in ["", "Kratos=yes\n"] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\n{kratos}AStarCorridor={corridor}\n\
                 [CombatDamage]\nDefaultSparkSystem=SPARKS\n\
                 Parasite.DisableParticleSystem=yes\n\
                 [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
                 [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
                 [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
                 [Warheads]\n0=W\n[W]\nParasite=yes\nParasite.ParticleSystem=CUSTOM\n\
                 Parasite.DisableParticleSystem=no\nParasite.CullingTarget=units\n\
                 Parasite.GrappleAnim=WH_G\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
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
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let before = rules
                .config_hash_for_save(path, true, true, true, true, true, false, false, false);
            assert_ne!(before, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before));
            assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
            let before_old_path = rules.config_hash_for_save(
                Some(b"astar-corridor-v19"),
                false,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            );
            assert_eq!(
                rules.matches_previous_simulation_save(&ini, before_old_path),
                corridor
            );
        }
    }
}

/// `AffectsNeutral=no` enters its own digest block; a save written before
/// that block still matches, and the new digest separates the value.
#[test]
fn affects_neutral_digest_keeps_previous_saves_matching() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\nAffectsNeutral=no\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.source_ini_hash = 0;
    let without = IniFile::from_str(
        "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\nAffectsNeutral=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut default_rules = RuleSet::from_ini(&without).unwrap();
    default_rules.source_ini_hash = 0;
    assert_ne!(
        rules.simulation_config_hash(),
        default_rules.simulation_config_hash()
    );

    let previous = rules.config_hash_for_save_with_affects_neutral(
        None, true, true, true, true, true, false, false, false, false,
    );
    assert_ne!(previous, rules.simulation_config_hash());
    assert!(rules.matches_previous_simulation_save(&ini, previous));
    assert!(!rules.matches_previous_simulation_save(&ini, previous ^ 1));
}

#[test]
fn kratos_mobile_base_normal_joins_digest_and_keeps_old_save_valid() {
    let build = |extra: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n{extra}"
        ));
        (RuleSet::from_ini(&ini).unwrap(), ini)
    };
    let (plain, _) = build("");
    assert!(plain.kratos());
    let path: Option<&[u8]> = plain
        .general
        .astar_corridor
        .then_some(b"astar-corridor-v20");
    assert_eq!(
        plain.config_hash_with_pathfinder(path),
        plain.config_hash_for_save_with_kratos_base_normal(
            path, true, true, true, true, true, false,
        ),
        "a Kratos game without mobile base nodes keeps its previous digest"
    );

    let (unit, unit_ini) = build("BaseNormal=yes\n");
    let old = unit.config_hash_for_save_with_kratos_base_normal(
        path, true, true, true, true, true, false,
    );
    assert_ne!(unit.config_hash_with_pathfinder(path), old);
    assert_ne!(unit.simulation_config_hash(), old);
    assert!(unit.matches_previous_simulation_save(&unit_ini, old));

    let with_global = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nKratos=yes\n[CombatDamage]\nAllowUnitAsBaseNormal=yes\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nBaseNormal=yes\n",
    ))
    .unwrap();
    let mut with_global = with_global;
    with_global.source_ini_hash = unit.source_ini_hash;
    assert_ne!(
        with_global.simulation_config_hash(),
        unit.simulation_config_hash(),
        "AllowUnitAsBaseNormal changes the digest of the same game"
    );

    let (mut disabled, _) = build("BaseNormal=no\n");
    disabled.source_ini_hash = unit.source_ini_hash;
    assert_ne!(
        disabled.simulation_config_hash(),
        unit.simulation_config_hash(),
        "a type's BaseNormal reaches the digest"
    );

    let phobos_ini = IniFile::from_str(
        "[General]\nKratos=yes\nPhobos=yes\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nBaseNormal=yes\n",
    );
    let phobos_kratos = RuleSet::from_ini(&phobos_ini).unwrap();
    let old_all_on = phobos_kratos.config_hash_for_save_with_kratos_base_normal(
        path, true, true, true, true, true, false,
    );
    assert_ne!(phobos_kratos.config_hash_with_pathfinder(path), old_all_on);
    assert_ne!(phobos_kratos.simulation_config_hash(), old_all_on);
    assert!(
        phobos_kratos.matches_previous_simulation_save(&phobos_ini, old_all_on),
        "a Phobos+Kratos save from before mobile base nodes stays loadable"
    );

    let corridor_ini = IniFile::from_str(
        "[General]\nKratos=yes\nAStarCorridor=yes\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nBaseNormal=yes\n",
    );
    let corridor = RuleSet::from_ini(&corridor_ini).unwrap();
    assert!(corridor.general.astar_corridor);
    let old_pathfinder = corridor.config_hash_for_save_with_kratos_base_normal(
        Some(b"astar-corridor-v19"),
        false,
        false,
        false,
        false,
        false,
        false,
    );
    assert!(
        corridor.matches_previous_simulation_save(&corridor_ini, old_pathfinder),
        "the pre-base-normal pathfinder fallback still matches"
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
