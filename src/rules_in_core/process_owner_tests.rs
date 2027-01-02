//! The tests of `rules::process_owner` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::assets::asset_manager::AssetManager;
use crate::map::source::test_support::TestDirectory;
use crate::rules::error::RulesError;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::native_processing::RulesProcessContext;
use crate::rules::process_owner::*;
use crate::rules::retail_sources::RetailRulesSources;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use std::sync::Arc;

#[test]
#[ignore = "slow; CI runs it"]
fn class_light_history_survives_preview_failure_cancel_and_saved_rules() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let retail = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let mut root = retail.sources.selected_rules_root.clone();
    // An explicit mod root without AudioVisual makes retained history
    // observable; the actual retail root replaces all three with .2.
    root.remove_section("AudioVisual");
    let lights = |rules: &RuleSet| {
        [
            rules.general.extra_unit_light,
            rules.general.extra_infantry_light,
            rules.general.extra_aircraft_light,
        ]
    };
    let mut hashes = Vec::new();
    for (first, expected_unit) in [("1.25", 1000), ("2.25", 2000)] {
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            root.clone(),
            None,
            retail.sources.fixed_art.clone(),
            retail.sources.fixed_sounds.clone(),
            retail.sources.fixed_eva.clone(),
        )
        .unwrap();
        owner
            .load_scenario(
                NativeScenarioRulesPrefix::Campaign(None),
                &IniFile::from_str(&format!(
                    "[AudioVisual]\nExtraUnitLight={first}\nExtraInfantryLight=-1.25\nExtraAircraftLight=.5\n",
                )),
            )
            .unwrap();
        let expected = [expected_unit, -1000, 0];
        owner
            .prepare_random_map_preview(
                Some(&IniFile::from_str("[AudioVisual]\nBerserkColor=6\n")),
                "TEMPERATE",
                true,
            )
            .unwrap();
        let preview =
            RuleSet::from_processed_rules(owner.prepared_random_map_rules().unwrap()).unwrap();
        assert_eq!(lights(&preview), expected);
        owner
            .prepare_random_map_preview(
                Some(&IniFile::from_str("[AudioVisual]\nExtraUnitLight=9\n")),
                "TEMPERATE",
                false,
            )
            .unwrap();
        let prospective = owner
            .random_map_preview_projection(None, "TEMPERATE")
            .unwrap();
        assert_eq!(
            lights(&RuleSet::from_processed_rules(&prospective).unwrap()),
            expected
        );
        // Process668F56 reads AudioVisual before Tiberium668F65. A
        // later failure keeps the already reached light write.
        let failed =
            IniFile::from_str("[Tiberiums]\n-1=Riparius\n[AudioVisual]\nExtraInfantryLight=9\n");
        assert!(
            owner
                .prepare_random_map_preview(Some(&failed), "TEMPERATE", true)
                .is_err()
        );
        let expected = [expected_unit, 9000, 0];
        let loaded = owner
            .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
            .unwrap();
        assert_eq!(
            lights(&loaded.rules),
            expected,
            "cancel/next reset keeps scalars"
        );
        let bytes =
            crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        owner.install_saved_scenario_rules(crate::util::save_codec::deserialize(&bytes).unwrap());
        let restored = owner
            .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
            .unwrap();
        assert_eq!(lights(&restored), expected);
        assert_eq!(
            restored.simulation_config_hash(),
            loaded.rules.simulation_config_hash()
        );
        hashes.push((
            restored.source_ini_hash(),
            restored.simulation_config_hash(),
        ));
    }
    assert_eq!(hashes[0].0, hashes[1].0, "identical final sources");
    assert_ne!(
        hashes[0].1, hashes[1].1,
        "retained light enters the effective hash"
    );
}

#[test]
fn object_crush_sound_history_survives_save_but_not_type_reset() {
    let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=First\n1=Second\n2=none\n3=<none>\n",
    )));
    let later = IniFile::from_str(
        "[InfantryTypes]\n1=SAME\n[SAME]\nCrushSound=Unknown\n[E1]\nCrushSound=<none>\n",
    );
    let cue = |rules: &RuleSet| {
        let overlays = rules.overlay_registry();
        overlays
            .flags(overlays.id_for_name("SAME").unwrap())
            .unwrap()
            .crush_sound
            .clone()
    };
    let mut hashes = Vec::new();
    for first in ["First", "Second"] {
        let root = IniFile::from_str(&format!(
            "[OverlayTypes]\n0=SAME\n1=EMPTY\n[InfantryTypes]\n0=E1\n\
             [SAME]\nCrushSound={first}\n[EMPTY]\nCrushSound=none\n[E1]\nCrushSound={first}\n",
        ));
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            root,
            None,
            IniFile::empty(),
            Arc::clone(&sounds),
            Arc::default(),
        )
        .unwrap();
        let loaded = owner
            .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &later)
            .unwrap();
        assert_eq!(cue(&loaded.rules).as_deref(), Some(first));
        assert_eq!(
            loaded.rules.object("SAME").unwrap().crush_sound,
            None,
            "the newly allocated Infantry must not inherit the Overlay's history"
        );
        assert_eq!(
            loaded.rules.object("E1").unwrap().crush_sound.as_deref(),
            Some("<none>")
        );
        let overlays = loaded.rules.overlay_registry();
        assert_eq!(
            overlays
                .flags(overlays.id_for_name("EMPTY").unwrap())
                .unwrap()
                .crush_sound
                .as_deref(),
            Some("none")
        );
        let bytes =
            crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
        let restored = crate::util::save_codec::deserialize(&bytes).unwrap();
        owner.install_saved_scenario_rules(restored);
        let saved = owner
            .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
            .unwrap();
        assert_eq!(cue(&saved).as_deref(), Some(first));
        assert_eq!(
            saved.simulation_config_hash(),
            loaded.rules.simulation_config_hash()
        );

        // Continue identical physical input from two different live
        // histories. The source hash covers this incoming pass; only
        // the effective configuration hash can distinguish the Voc IDs.
        let state = owner.registry.take().unwrap().into_registry_state();
        let reread = RulesLayerStack::new(later.clone())
            .process_with_fixed_art_and_registry_state_recovering(
                &owner.sources.fixed_art,
                state,
                RulesProcessContext::Ordinary,
                &owner.sources.fixed_eva,
                &sounds,
            )
            .unwrap();
        let rules = RuleSet::from_processed_rules(&reread).unwrap();
        hashes.push((rules.source_ini_hash(), rules.simulation_config_hash()));
        owner.install_saved_scenario_rules(reread);

        owner
            .load_scenario(
                NativeScenarioRulesPrefix::Campaign(None),
                &IniFile::from_str("[SAME]\nCrushSound=none\n"),
            )
            .unwrap();
        let preview = owner
            .random_map_preview_projection(None, "TEMPERATE")
            .unwrap();
        assert_eq!(
            cue(&RuleSet::from_processed_rules(&preview).unwrap()).as_deref(),
            Some(first)
        );
        let reset = owner
            .load_scenario(NativeScenarioRulesPrefix::RandomMap(None), &later)
            .unwrap();
        assert_eq!(cue(&reset.rules).as_deref(), Some(first));
    }
    assert_eq!(
        hashes[0].0, hashes[1].0,
        "same final text, different retained Voc IDs"
    );
    assert_ne!(hashes[0].1, hashes[1].1);
}

#[test]
#[ignore = "slow; CI runs it"]
fn heal_crate_binding_survives_unknown_layers_preview_and_saved_rules() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut retail = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let stock = retail
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap();
    assert!(
        stock
            .rules
            .crate_rules
            .heal_crate_sound
            .as_deref()
            .is_some_and(|sound| sound.eq_ignore_ascii_case("HealCrate"))
    );
    let rejected = retail
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(None),
            &IniFile::from_str("[CrateRules]\nHealCrateSound=Unknown\n"),
        )
        .unwrap();
    assert!(
        rejected
            .rules
            .crate_rules
            .heal_crate_sound
            .as_deref()
            .is_some_and(|sound| sound.eq_ignore_ascii_case("HealCrate")),
        "an unknown later name must retain the valid retail binding"
    );

    // Preserve the real catalog and all other retail Rules/ART. The
    // authored root's failed lookup must keep the process's prior Voc.
    let mut root = retail.sources.selected_rules_root.clone();
    root.merge(&IniFile::from_str("[CrateRules]\nHealCrateSound=Unknown\n"));
    let make_owner = || {
        NativeRulesProcessOwner::from_cold_start_sources(
            root.clone(),
            None,
            retail.sources.fixed_art.clone(),
            retail.sources.fixed_sounds.clone(),
            retail.sources.fixed_eva.clone(),
        )
        .unwrap()
    };
    let mut owner = make_owner();
    let never_bound = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap();
    assert_eq!(never_bound.rules.crate_rules.heal_crate_sound, None);
    let initial = owner
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(None),
            &IniFile::from_str("[CrateRules]\nHealCrateSound=HealCrate\n"),
        )
        .unwrap();
    assert_eq!(
        initial.rules.crate_rules.heal_crate_sound.as_deref(),
        Some("HealCrate")
    );
    let mode = IniFile::from_str("[CrateRules]\nHealCrateSound=CrateMoney\n");
    owner
        .prepare_random_map_preview(Some(&mode), "TEMPERATE", true)
        .unwrap();
    let changed = IniFile::from_str("[CrateRules]\nHealCrateSound=HealCrate\n");
    owner
        .prepare_random_map_preview(Some(&changed), "TEMPERATE", false)
        .unwrap();
    assert_eq!(
        owner
            .prepared_random_map_rules()
            .unwrap()
            .crate_rules()
            .heal_crate_sound
            .as_deref(),
        Some("CrateMoney")
    );
    let prospective = owner
        .random_map_preview_projection(None, "TEMPERATE")
        .unwrap();
    assert_eq!(
        prospective.crate_rules().heal_crate_sound.as_deref(),
        Some("CrateMoney")
    );
    // Cancel followed by Full_Init retains the same scalar; the next
    // root pass still cannot resolve Unknown and must not erase it.
    let loaded = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap();
    assert_eq!(
        loaded.rules.crate_rules.heal_crate_sound.as_deref(),
        Some("CrateMoney")
    );
    let hash = loaded.rules.simulation_config_hash();
    let bytes = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    owner.install_saved_scenario_rules(crate::util::save_codec::deserialize(&bytes).unwrap());
    let restored = owner
        .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
        .unwrap();
    assert_eq!(
        restored.crate_rules.heal_crate_sound.as_deref(),
        Some("CrateMoney")
    );
    assert_eq!(restored.simulation_config_hash(), hash);
    let mut other = make_owner();
    other
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &changed)
        .unwrap();
    let other = other
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap();
    assert_ne!(
        other.rules.simulation_config_hash(),
        hash,
        "effective bindings enter the existing hash"
    );
}

#[test]
fn mind_control_sounds_retain_fixed_bindings_through_reset_and_save() {
    let bad = IniFile::from_str(
        "[AudioVisual]\nYuriMindControlSound=Unknown\nMindClearedSound=Unknown\n\
         MasterMindOverloadDeathSound=Unknown\n",
    );
    let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=Capture\n1=Release\n2=Overload\n3=none\n4=<none>\n",
    )));
    let new_owner = || {
        NativeRulesProcessOwner::from_cold_start_sources(
            bad.clone(),
            None,
            IniFile::empty(),
            Arc::clone(&sounds),
            Arc::default(),
        )
        .unwrap()
    };
    let cues = |rules: &RuleSet| {
        [
            rules.mind_control.mind_control_sound.clone(),
            rules.mind_control.mind_cleared_sound.clone(),
            rules.mind_control.overload_sound.clone(),
        ]
    };
    let mut owner = new_owner();
    let first = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &bad)
        .unwrap();
    // Yuri's uninitialized native field gets deterministic silence until
    // a successful binding; the other two native fields start at-1.
    assert_eq!(cues(&first.rules), [None, None, None]);
    let early = IniFile::from_str(
        "[AudioVisual]\nYuriMindControlSound=capture\nMindClearedSound=release\n\
         MasterMindOverloadDeathSound=overload\n",
    );
    let loaded = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(Some(&early)), &bad)
        .unwrap();
    let expected = [
        Some("Capture".into()),
        Some("Release".into()),
        Some("Overload".into()),
    ];
    assert_eq!(cues(&loaded.rules), expected);
    let fresh = new_owner()
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &bad)
        .unwrap();
    assert_eq!(
        loaded.rules.source_ini_hash(),
        fresh.rules.source_ini_hash()
    );
    assert_ne!(
        loaded.rules.simulation_config_hash(),
        fresh.rules.simulation_config_hash()
    );
    let bytes = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    owner.install_saved_scenario_rules(crate::util::save_codec::deserialize(&bytes).unwrap());
    let restored = owner
        .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
        .unwrap();
    assert_eq!(cues(&restored), expected);
    let none = IniFile::from_str(
        "[AudioVisual]\nYuriMindControlSound=none\nMindClearedSound=<none>\n\
         MasterMindOverloadDeathSound=\n",
    );
    let loaded = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &none)
        .unwrap();
    assert_eq!(
        cues(&loaded.rules),
        [
            Some("none".into()),
            Some("<none>".into()),
            Some("Overload".into())
        ]
    );
}

#[test]
fn ra2_building_drop_survives_type_reset_and_saved_rules() {
    use crate::util::{ra2_launch, save_codec};

    ra2_launch::set_override(true);
    let invalid = IniFile::from_str("[AudioVisual]\nBuildingDrop=Unknown\n");
    let cue = IniFile::from_str("[AudioVisual]\nBuildingDrop=LocalDrop\n");
    let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=LocalDrop\n",
    )));
    let owner = || {
        NativeRulesProcessOwner::from_cold_start_sources(
            invalid.clone(),
            None,
            IniFile::empty(),
            Arc::clone(&sounds),
            Arc::default(),
        )
        .unwrap()
    };
    let mut game = owner();
    let load = |game: &mut NativeRulesProcessOwner, early: Option<&IniFile>, map: &IniFile| {
        game.load_scenario(NativeScenarioRulesPrefix::Campaign(early), map)
            .unwrap()
            .rules
            .general
            .building_drop
    };
    assert_eq!(
        load(&mut game, Some(&cue), &invalid).as_deref(),
        Some("LocalDrop")
    );
    let bytes = save_codec::serialize(game.saved_scenario_rules().unwrap()).unwrap();
    game = owner();
    game.install_saved_scenario_rules(save_codec::deserialize(&bytes).unwrap());
    assert_eq!(
        load(&mut game, None, &invalid).as_deref(),
        Some("LocalDrop")
    );

    // The previous writer kept the ordinary map INI but had no retained
    // BuildingDrop field. Convert those actual bytes, then retire the
    // restored scenario into another one whose only reads are invalid.
    assert_eq!(load(&mut game, None, &cue).as_deref(), Some("LocalDrop"));
    let previous = save_codec::PreviousLayout {
        absent_fields: &[("GlobalSoundReferences", &["building_drop"])],
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: &[],
        removed_fields: &[],
        widened_fields: &[],
        absent_variants: &[],
        shifted_variants: &[],
    };
    let old =
        save_codec::serialize_previous(game.saved_scenario_rules().unwrap(), &previous).unwrap();
    let (converted, rest): (ProcessedRulesLayers, _) =
        save_codec::deserialize_previous(&old, previous, &mut Vec::new()).unwrap();
    assert!(rest.is_empty());
    game = owner();
    let restored = game.project_saved_scenario_rules(&converted).unwrap();
    assert_eq!(restored.general.building_drop.as_deref(), Some("LocalDrop"));
    game.install_saved_scenario_rules(converted);
    assert_eq!(
        load(&mut game, None, &invalid).as_deref(),
        Some("LocalDrop")
    );
    ra2_launch::clear_override();
}

#[test]
fn global_sound_bindings_survive_invalid_layers_reset_and_save() {
    let root = IniFile::from_str(
        "[AudioVisual]\nBombTickingSound=Unknown\nBombAttachSound=Unknown\n\
         PsychicRevealActivateSound=Unknown\nGUIBuildSound=Unknown\nGUITabSound=Unknown\nBuildingSlam=Unknown\n",
    );
    let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=Tick\n1=Attach\n2=Reveal\n3=none\n4=<none>\n",
    )));
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root.clone(),
        None,
        IniFile::empty(),
        Arc::clone(&sounds),
        Arc::default(),
    )
    .unwrap();
    let early = IniFile::from_str(
        "[AudioVisual]\nBombTickingSound=tIcK\nBombAttachSound=Attach\n\
         PsychicRevealActivateSound=Reveal\nGUIBuildSound=tIcK\nGUITabSound=Attach\nBuildingSlam=Reveal\n",
    );
    let cues = |rules: &RuleSet| {
        [
            rules.general.bomb_ticking_sound.clone(),
            rules.general.bomb_attach_sound.clone(),
            rules.general.psychic_reveal_activate_sound.clone(),
            rules.general.gui_build_sound.clone(),
            rules.general.gui_tab_sound.clone(),
            rules.general.building_slam.clone(),
        ]
    };
    let expected = [
        Some("Tick".into()),
        Some("Attach".into()),
        Some("Reveal".into()),
        Some("Tick".into()),
        Some("Attach".into()),
        Some("Reveal".into()),
    ];
    // Campaign's named INI precedes TypeReset; the root and map then
    // name unknown cues. All cues must keep the pre-reset fixed IDs.
    let loaded = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(Some(&early)), &root)
        .unwrap();
    assert_eq!(cues(&loaded.rules), expected);
    let bytes = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    let restored = crate::util::save_codec::deserialize(&bytes).unwrap();
    owner.install_saved_scenario_rules(restored);
    let restored_rules = owner
        .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
        .unwrap();
    assert_eq!(cues(&restored_rules), expected);

    let later = IniFile::from_str(
        "[AudioVisual]\nBombTickingSound=\nBombAttachSound=none\nGUIBuildSound=none\nGUITabSound=<none>\n",
    );
    let loaded = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &later)
        .unwrap();
    assert_eq!(
        cues(&loaded.rules),
        [
            Some("Tick".into()),
            Some("none".into()),
            Some("Reveal".into()),
            Some("none".into()),
            Some("<none>".into()),
            Some("Reveal".into())
        ]
    );
    let mut fresh = NativeRulesProcessOwner::from_cold_start_sources(
        root.clone(),
        None,
        IniFile::empty(),
        Arc::clone(&sounds),
        Arc::default(),
    )
    .unwrap();
    let fresh = fresh
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &later)
        .unwrap();
    assert_eq!(
        cues(&fresh.rules),
        [
            None,
            Some("none".into()),
            None,
            Some("none".into()),
            Some("<none>".into()),
            None
        ]
    );
    assert_eq!(
        loaded.rules.source_ini_hash(),
        fresh.rules.source_ini_hash()
    );
    assert_ne!(
        loaded.rules.simulation_config_hash(),
        fresh.rules.simulation_config_hash()
    );

    // Equalize the original three cues to isolate the new UI bindings in
    // the effective hash. Only BuildingSlam differs after this same input.
    let only_bombs = IniFile::from_str(
        "[AudioVisual]\nBombTickingSound=Tick\nBombAttachSound=Attach\nPsychicRevealActivateSound=Reveal\n",
    );
    let mut ui_fresh = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        sounds,
        Arc::default(),
    )
    .unwrap();
    let ui_fresh = ui_fresh
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(Some(&only_bombs)),
            &later,
        )
        .unwrap();
    assert_eq!(cues(&loaded.rules)[..5], cues(&ui_fresh.rules)[..5]);
    assert_eq!(
        loaded.rules.source_ini_hash(),
        ui_fresh.rules.source_ini_hash()
    );
    assert_ne!(
        loaded.rules.simulation_config_hash(),
        ui_fresh.rules.simulation_config_hash()
    );
}

#[test]
fn tmcj4f_runs_after_team_ai_read_and_does_not_retroactively_bind_a_member() {
    let rulesmd = IniFile::from_str("[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nTechLevel=1\n");
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        rulesmd,
        None,
        IniFile::empty(),
        Arc::default(),
        Arc::default(),
    )
    .unwrap();
    let ai_ini = IniFile::from_str(
        "[TeamTypes]\n0=TEAM\n[TEAM]\nScript=SCRIPT\nTaskForce=TF\n\
         [ScriptTypes]\n0=SCRIPT\n[SCRIPT]\n0=0,0\n\
         [TaskForces]\n0=TF\n[TF]\n0=1,TMCJONLY\n",
    );
    let tmcj4f =
        IniFile::from_str("[InfantryTypes]\n0=TMCJONLY\n[TMCJONLY]\nStrength=100\nTechLevel=1\n");
    let (loaded, ai_diagnostics) = owner
        .load_scenario_with_post_map(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
            &tmcj4f,
            |rules_at_ai_read| {
                let registry = crate::rules::team_ai_ini::TeamAiIniRegistry::from_sources(
                    &IniFile::empty(),
                    &ai_ini,
                    RulePolicy::stock_multiplayer(),
                );
                let mut interner = crate::sim::intern::StringInterner::default();
                crate::sim::team_script_vm::TeamScriptVm::from_ini_registry(
                    &registry,
                    &mut interner,
                    &rules_at_ai_read,
                )
                .1
            },
        )
        .unwrap();

    assert!(loaded.rules.infantry_ids.iter().any(|id| id == "TMCJONLY"));
    assert!(ai_diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        crate::sim::teams::TeamAiInstallDiagnostic::UnknownTaskForceMember {
            member_type,
            ..
        } if member_type == "TMCJONLY"
    )));
}

#[test]
fn langrule_without_a_digest_fails_startup() {
    fn load(with_langrule: bool) -> Result<RuleSet, String> {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let install = audio_test_install("langrule-digest-install");
        let directory = TestDirectory::new(if with_langrule {
            "langrule-missing-digest"
        } else {
            "langrule-absent"
        });
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.8\n");
        directory.write("artmd.ini", b"");
        if with_langrule {
            directory.write("langrule.ini", b"[General]\nBuildSpeed=.7\n");
        }
        let assets = AssetManager::with_mod(
            install.path(),
            Some(directory.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let mut owner = RetailRulesSources::select(&assets)
            .unwrap()
            .into_owner(Arc::default(), Arc::default())?;
        let mode = IniFile::from_str("[General]\nBuildSpeed=.5\n");
        Ok(owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
                &IniFile::from_str("[General]\nTreeStrength=321\n"),
            )
            .unwrap()
            .rules)
    }

    assert!(
        load(true)
            .unwrap_err()
            .ends_with(&RulesError::LangRuleDigestRejected.to_string())
    );
    let absent = load(false).unwrap();
    assert_eq!(
        absent.production.build_speed,
        crate::util::native_x87::NativeF64Bits::from_bits(f64::from(0.5_f32).to_bits()),
        "an absent LANGRULE is not a Digest failure",
    );
    assert_eq!(absent.general.tree_strength, 321, "map Rules still run");
}

#[test]
fn selected_langrule_digest_gates_cold_start_and_startup_projection() {
    use crate::rules::retail_ini_fixture::DIGESTED_LANGRULE_CONTROL as VALID_LANGRULE;

    fn startup_color_add(langrule: &str) -> Result<[u8; 3], String> {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let install = audio_test_install("langrule-color-install");
        let directory = TestDirectory::new("startup-langrule-digest");
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.8\n");
        directory.write("artmd.ini", b"");
        directory.write("langrule.ini", langrule.as_bytes());
        let assets = AssetManager::with_mod(
            install.path(),
            Some(directory.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let owner = RetailRulesSources::select(&assets)
            .unwrap()
            .into_owner(Arc::default(), Arc::default())?;
        let projection = owner.startup_compatibility_projection().unwrap();
        Ok(RuleSet::from_processed_rules(&projection)
            .unwrap()
            .color_add
            .entries()[0]
            .rgb)
    }

    assert_eq!(startup_color_add(VALID_LANGRULE).unwrap(), [7, 8, 9]);
    let invalid_langrule = VALID_LANGRULE.replacen(
        "1=5Z9CTq3TQS20/wfWQHiRlHIBMME=",
        "1=AZ9CTq3TQS20/wfWQHiRlHIBMME=",
        1,
    );
    assert!(
        startup_color_add(&invalid_langrule)
            .unwrap_err()
            .ends_with(&RulesError::LangRuleDigestRejected.to_string())
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn sparky_on_fire_preserves_factory_slots_through_reread_save_and_reset() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let retail = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap()
        .into_parts()
        .0;
    assert!(retail.warheads_iter().all(|warhead| !warhead.sparky));
    assert!(retail.general.on_fire.is_empty());

    // Continue the same live Rules object through actual Process passes.
    let reread = |owner: &mut NativeRulesProcessOwner, input: &str| {
        let state = owner.registry.take().unwrap().into_registry_state();
        let processed = RulesLayerStack::new(IniFile::from_str(input))
            .process_with_fixed_art_and_registry_state_recovering(
                &owner.sources.fixed_art,
                state,
                RulesProcessContext::Ordinary,
                &owner.sources.fixed_eva,
                &owner.sources.fixed_sounds,
            )
            .unwrap();
        let rules = owner.project_saved_scenario_rules(&processed).unwrap();
        owner.install_saved_scenario_rules(processed);
        rules
    };
    let first = reread(
        &mut owner,
        "[Fire]\nSparky=yes\n[AudioVisual]\nOnFire=ONFIRE_FIRST\n",
    );
    assert!(first.warhead("Fire").unwrap().sparky);
    assert_eq!(first.general.on_fire, ["ONFIRE_FIRST"]);

    // Repeated >24-byte names allocate distinct slots. Comma tokens keep
    // leading spaces, so ` none` is a type while exact `none` is null.
    let replaced = reread(
        &mut owner,
        "[Fire]\nSparky=invalid\n[AudioVisual]\n\
         OnFire=ABCDEFGHIJKLMNOPQRSTUVWXA,ABCDEFGHIJKLMNOPQRSTUVWXA, none,none,ONFIRE_FIRST,ONFIRE_FIRST\n",
    );
    assert!(replaced.warhead("Fire").unwrap().sparky);
    let names = &replaced.general.on_fire;
    assert_eq!(names.len(), 5);
    assert_eq!(names[0], "ABCDEFGHIJKLMNOPQRSTUVWX");
    assert_ne!(
        names[0], names[1],
        "equal stored IDs keep distinct pointers"
    );
    assert_eq!(&names[2..], [" none", "ONFIRE_FIRST", "ONFIRE_FIRST"]);
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&replaced);
    for name in names {
        assert!(roots.contains(&name.to_ascii_uppercase()));
    }
    let retained = reread(&mut owner, "[Fire]\nSparky=\n[AudioVisual]\nOnFire=\n");
    assert!(retained.warhead("Fire").unwrap().sparky);
    assert_eq!(retained.general.on_fire, *names);
    // The same pass first sweeps the late AV-allocated Anim bodies;
    // retaining this list does not retain the complete prior Rules hash.

    let bytes = crate::util::save_codec::serialize(owner.saved_scenario_rules().unwrap()).unwrap();
    let cleared = reread(&mut owner, "[AudioVisual]\nOnFire=none,<none>\n");
    assert!(cleared.general.on_fire.is_empty());
    assert_ne!(
        cleared.simulation_config_hash(),
        retained.simulation_config_hash()
    );
    let no_sparks = reread(&mut owner, "[Fire]\nSparky=no\n");
    assert!(!no_sparks.warhead("Fire").unwrap().sparky);
    assert_ne!(
        no_sparks.simulation_config_hash(),
        cleared.simulation_config_hash()
    );

    owner.install_saved_scenario_rules(crate::util::save_codec::deserialize(&bytes).unwrap());
    let restored = owner
        .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
        .unwrap();
    assert!(restored.warhead("Fire").unwrap().sparky);
    assert_eq!(restored.general.on_fire, *names);
    assert_eq!(
        restored.simulation_config_hash(),
        retained.simulation_config_hash()
    );
    let reset = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .unwrap()
        .into_parts()
        .0;
    assert!(!reset.warhead("Fire").unwrap().sparky);
    assert!(reset.general.on_fire.is_empty());
}
