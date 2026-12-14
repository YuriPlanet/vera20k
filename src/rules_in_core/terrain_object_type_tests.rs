//! The tests of `rules::terrain_object_type` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_object_type::*;

#[test]
fn parse_tibtre_section_defaults() {
    let ini = IniFile::from_str(
        "[TIBTRE01]\nSpawnsTiberium=yes\nIsAnimated=yes\n\
         AnimationRate=3\nAnimationProbability=.003\n",
    );
    let section = ini.section("TIBTRE01").expect("section");
    let t = TerrainObjectType::from_ini_section("TIBTRE01", section);
    assert_eq!(t.name, "TIBTRE01");
    assert!(t.spawns_tiberium);
    assert!(t.is_animated);
    assert_eq!(t.animation_rate, 3);
    assert_eq!(t.animation_probability.bits(), 0x3b44_9ba6);
    assert_eq!(t.armor, "wood");
    assert_eq!(
        t.strength,
        crate::rules::ruleset::GeneralRules::default().tree_strength
    );
    assert!(!t.immune);
    assert!(!t.legal_target);
    assert!(!t.is_flammable);
    assert!(t.insignificant);
    assert!(t.radar_invisible);
    assert!(!t.water_bound);
    assert!(!t.is_veinhole);
    assert_eq!(t.temperate_occupation_bits, 7);
    assert_eq!(t.snow_occupation_bits, 7);
    assert_eq!(t.foundation, "1x1");
}

#[test]
fn spawns_tiberium_extension_defaults_and_phobos_reads() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;

    let stock = IniFile::from_str("[TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium=yes\n");
    let stock_rules =
        RuleSet::from_rules_layers(&RulesLayerStack::new(stock)).expect("stock terrain rules");
    let stock_tree = stock_rules
        .terrain_object_type_case_insensitive("TIBTRE01")
        .expect("stock terrain type");
    assert!(!stock_rules.phobos());
    assert_eq!(
        stock_tree.spawns_tiberium_ext,
        PhobosSpawnsTiberium::ctor(),
        "the extension is always present with Phobos' constructor defaults"
    );

    let custom = IniFile::from_str(
        "[Tiberiums]\n0=Riparius\n1=Cruentus\n\
         [Riparius]\nValue=25\n[Cruentus]\nValue=50\n\
         [TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium=yes\n\
         SpawnsTiberium.Type=1\nSpawnsTiberium.Range=-5\n\
         SpawnsTiberium.GrowthStage=4,8\nSpawnsTiberium.CellsPerAnim=2,2\n",
    );
    let custom_rules =
        RuleSet::from_rules_layers(&RulesLayerStack::new(custom)).expect("custom spawner rules");
    assert!(
        custom_rules.phobos(),
        "a SpawnsTiberium.* key is a Phobos read and opens the switch"
    );
    let ext = &custom_rules
        .terrain_object_type_case_insensitive("TIBTRE01")
        .expect("custom terrain type")
        .spawns_tiberium_ext;
    assert_eq!(ext.tiberium_type, 1);
    assert_eq!(ext.range, -5);
    assert_eq!((ext.growth_stage.low, ext.growth_stage.high), (4, 8));
    assert_eq!((ext.cells_per_anim.low, ext.cells_per_anim.high), (2, 2));

    let particle = IniFile::from_str(
        "[TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium=yes\n\
         SpawnsTiberium.Particle=UnknownParticle\n",
    );
    let particle_rules =
        RuleSet::from_rules_layers(&RulesLayerStack::new(particle)).expect("particle rules");
    assert!(
        particle_rules.phobos(),
        "the particle key alone is a Phobos read"
    );
    let ext = &particle_rules
        .terrain_object_type_case_insensitive("TIBTRE01")
        .expect("particle terrain type")
        .spawns_tiberium_ext;
    assert_eq!(
        ext.particle, None,
        "an unknown particle retains the constructor's None"
    );
}

#[test]
fn terrain_animation_and_destroy_extensions_read_from_phobos_keys() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::sound_ini::SoundRegistry;

    let source = IniFile::from_str(
        "[Animations]\n0=DUST\n\
         [TerrainTypes]\n0=TREE_ANIM\n\
         [TREE_ANIM]\nIsAnimated=yes\nAnimationRate=3\nAnimationProbability=.5\n\
         AnimationLength=17\nHasDamagedFrames=yes\nDestroyAnim=DUST,MISSING\n\
         DestroySound=TERRDIE\n",
    );
    let sounds = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=TERRDIE\n[TERRDIE]\nSounds=\n",
    ));
    let processed = RulesLayerStack::new(source)
        .process_with_fixed_art_and_sounds(&IniFile::empty(), &sounds)
        .expect("Phobos terrain rules");
    let rules = RuleSet::from_processed_rules(&processed).expect("Phobos terrain ruleset");
    assert!(
        rules.phobos(),
        "AnimationLength is a Phobos read and opens the per-game switch"
    );
    let ext = &rules
        .terrain_object_type_case_insensitive("TREE_ANIM")
        .expect("animated terrain type")
        .phobos_terrain_ext;
    assert_eq!(ext.animation_length, Some(17));
    assert!(ext.has_damaged_frames);
    assert_eq!(
        ext.destroy_anim,
        vec!["DUST".to_string()],
        "the list resolves only registered AnimTypes"
    );
    assert_eq!(
        ext.destroy_sound.as_deref(),
        Some("TERRDIE"),
        "DestroySound resolves through the live Voc registry"
    );

    let stock = IniFile::from_str(
        "[Animations]\n0=DUST\n\
         [TerrainTypes]\n0=TREE_ANIM\n\
         [TREE_ANIM]\nIsAnimated=yes\n",
    );
    let stock_rules = RuleSet::from_rules_layers(&RulesLayerStack::new(stock))
        .expect("stock animated terrain rules");
    assert!(!stock_rules.phobos());
    assert_eq!(
        stock_rules
            .terrain_object_type_case_insensitive("TREE_ANIM")
            .expect("stock animated terrain type")
            .phobos_terrain_ext,
        PhobosTerrainExt::ctor(),
        "absent keys keep the extension's constructor defaults"
    );
}

#[test]
fn minimap_color_is_a_nullable_phobos_terrain_key() {
    use crate::rules::ruleset::RuleSet;

    let rules = |body: &str| {
        let source = IniFile::from_str(&format!(
            "[General]\n[TerrainTypes]\n0=TREE01\n[TREE01]\n{body}\n"
        ));
        RuleSet::from_ini(&source).expect("terrain ruleset")
    };
    let color = |rules: &RuleSet| {
        rules
            .terrain_object_type_case_insensitive("TREE01")
            .expect("terrain type")
            .minimap_color
    };

    let painted = rules("MinimapColor=12,34,56");
    assert!(painted.phobos(), "MinimapColor is a Phobos read");
    assert_eq!(color(&painted), Some([12, 34, 56]));
    // An absent key keeps the stock terrain-object radar color.
    assert_eq!(color(&rules("Strength=100")), None);
}

#[test]
fn spawns_tiberium_retained_process_state_changes_compatibility_hash() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;
    let continued = |phobos: bool, cells| {
        let earlier = RulesLayerStack::new(IniFile::from_str(&format!(
            "[TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium.CellsPerAnim={cells}\n",
        )))
        .process()
        .unwrap();
        let (_, trace) = earlier.into_ini_and_native_type_construction_trace();
        let registry = trace.into_registry_state_discarding_events();
        let current = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\n{}\n[TerrainTypes]\n0=TIBTRE01\n[TIBTRE01]\nSpawnsTiberium=yes\n",
            if phobos { "Phobos=yes" } else { "" },
        )));
        let next = current
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        RuleSet::from_processed_rules(&next).unwrap()
    };
    let stock_first = continued(false, 1);
    let stock_second = continued(false, 2);
    assert_eq!(
        stock_first.source_ini_hash(),
        stock_second.source_ini_hash()
    );
    assert_eq!(
        stock_first.simulation_config_hash(),
        stock_second.simulation_config_hash(),
        "retained extension values stay out of the hash while Phobos is off"
    );

    let phobos_first = continued(true, 1);
    let phobos_second = continued(true, 2);
    assert_eq!(
        phobos_first.source_ini_hash(),
        phobos_second.source_ini_hash()
    );
    assert_ne!(
        phobos_first.simulation_config_hash(),
        phobos_second.simulation_config_hash(),
        "with Phobos on the retained cells per anim changes the hash"
    );
}

#[test]
fn parse_tibtre_lifecycle_fields_and_tree_strength_fallback() {
    let ini = IniFile::from_str(
        "[TIBTRE03]\nSpawnsTiberium=yes\nIsAnimated=yes\nImmune=yes\n\
         Armor=None\nIsVeinhole=true\nTemperateOccupationBits=4\nSnowOccupationBits=7\n",
    );
    let section = ini.section("TIBTRE03").expect("section");
    let t = TerrainObjectType::from_ini_section_with_tree_strength("TIBTRE03", section, 375);

    assert_eq!(t.strength, 375);
    assert_eq!(t.armor, "none");
    assert!(t.immune);
    assert!(t.is_veinhole);
    assert!(t.legal_target);
    assert_eq!(t.temperate_occupation_bits, 4);
    assert_eq!(t.snow_occupation_bits, 7);
}

#[test]
fn bridge_tree_strength_reader_matches_original_constructor_and_fallback() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/terrain_strength.json",
    ))
    .unwrap();
    for row in corpus["cases"].as_array().unwrap() {
        // This test supplies a present Terrain section, so ObjectType's
        // absent-section refusal is native characterization only.
        if row["read_success"] == false {
            continue;
        }
        let raw = row["raw"].as_str();
        let strength = raw
            .map(|raw| format!("Strength={raw}\n"))
            .unwrap_or_default();
        let ini = IniFile::from_str(&format!(
            "[General]\nTreeStrength={}\n[TerrainTypes]\n0=TREE01\n[TREE01]\nFixture=1\n{strength}",
            row["tree_strength"].as_i64().unwrap()
        ));
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
        let terrain = rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap();
        assert_eq!(
            i64::from(terrain.strength),
            row["strength"].as_i64().unwrap(),
            "{row}"
        );
    }

    let Some(retail) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let rules =
        crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rulesmd.ini");
    let general = retail
        .section("General")
        .unwrap()
        .read_int("TreeStrength", 0);
    let raw = retail.section("TREE01").unwrap().get_for_test("Strength");
    let row = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["read_success"] == true
                && row["tree_strength"] == general
                && row["raw"].as_str() == raw
        })
        .expect("the native corpus must include the actual retail TREE01 inputs");
    assert_eq!(
        i64::from(
            rules
                .terrain_object_type_case_insensitive("TREE01")
                .unwrap()
                .strength
        ),
        row["strength"].as_i64().unwrap()
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retained_tree_strength_survives_saved_rules_and_damaged_snapshot_continuation() {
    use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
    use crate::sim::combat::world_receiver::apply_area_damage;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::{FrameEffects, Simulation};
    use crate::util::save_codec;

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_scenario_assets().unwrap();
    let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let continued = |strength: i32| {
        let mut layers = RulesLayerStack::new((*battle.authored_rules).clone());
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str(&format!("[TREE01]\nStrength={strength}\n")),
        );
        let first = layers.process_with_fixed_art(&battle.fixed_art).unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        RulesLayerStack::new(IniFile::from_str(
            "[General]\nTreeStrength=375\n[TREE01]\nStrength=$invalid\n",
        ))
        .process_with_fixed_art_and_registry_state(
            &battle.fixed_art,
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
    };
    let processed = continued(200);
    let rules = owner.project_saved_scenario_rules(&processed).unwrap();
    let other_history = owner.project_saved_scenario_rules(&continued(375)).unwrap();
    assert_eq!(rules.source_ini_hash(), other_history.source_ini_hash());
    assert_ne!(
        rules.simulation_config_hash(),
        other_history.simulation_config_hash(),
        "the effective Terrain Strength must identify equal current source text"
    );

    // TerrainTypeLoad71E1D0 restores the retained field; it never repeats
    // ReadINI71DEC8's TreeStrength substitution during saved projection.
    let bytes = save_codec::serialize(&processed).unwrap();
    let saved: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let restored_rules = owner.project_saved_scenario_rules(&saved).unwrap();
    owner.install_saved_scenario_rules(saved);
    assert_eq!(restored_rules.general.tree_strength, 375);
    assert_eq!(
        restored_rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap()
            .strength,
        200
    );
    assert_eq!(
        rules.simulation_config_hash(),
        restored_rules.simulation_config_hash()
    );

    let template = crate::map::resolved_terrain::test_retail_clear_grid(8, 8);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_map_width_for_test(8);
    sim.session_mut_for_test().set_map_height_for_test(8);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.install_resolved_terrain_for_new_map(template.clone());
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(8, 8));
    crate::sim::terrain_spawn::construct_terrain_objects(
        &mut sim,
        &[crate::map::overlay::TerrainObject {
            rx: 3,
            ry: 4,
            name: "TREE01".to_owned(),
        }],
        &rules,
        false,
    );
    let id = sim.terrain_objects().id_at((3, 4)).unwrap();
    let impact = sim.terrain_objects().get(id).unwrap().world_coord();
    let hit = |sim: &mut Simulation, rules: &crate::rules::ruleset::RuleSet| {
        let weapon = rules.weapon("105mm").unwrap();
        let warhead = rules.warhead(weapon.warhead.as_deref().unwrap()).unwrap();
        let warhead_ref = sim.interner_mut_for_test().intern(&warhead.id);
        apply_area_damage(
            sim,
            rules,
            Some(rules.overlay_registry()),
            impact,
            weapon.damage,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
            &mut FrameEffects::default(),
        );
    };
    hit(&mut sim, &rules);
    let health = sim.terrain_objects().get(id).unwrap().health();
    assert!(health > 0 && health < 200, "stock AP must damage the tree");
    let bytes = GameSnapshot::save_validated(
        &sim,
        1,
        rules.simulation_config_hash(),
        "retained Terrain Strength",
        0,
    );
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    restored.rebuild_caches_after_load(template, Default::default(), &restored_rules);
    restored
        .restore_map_authority_after_snapshot_load(
            &restored_rules,
            restored_rules.overlay_registry(),
            None,
        )
        .unwrap();
    restored.intern_rule_type_ids(&restored_rules);
    restored.resolve_type_handles(&restored_rules);
    let tree = restored.terrain_objects().get(id).unwrap();
    assert_eq!((tree.health(), tree.max_health()), (health, 200));
    hit(&mut sim, &rules);
    hit(&mut restored, &restored_rules);
    assert_eq!(
        sim.terrain_objects().get(id).unwrap().health(),
        restored.terrain_objects().get(id).unwrap().health()
    );
    assert!(restored.terrain_objects().get(id).unwrap().health() < health);
}

#[test]
fn terrain_flammability_retains_stock_battle_tree01_value() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let tree = battle
        .rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("stock Battle rules register TREE01");

    assert!(!tree.is_flammable);
}

#[test]
#[ignore = "slow; CI runs it"]
fn terrain_flammability_retains_native_bool_across_rule_passes() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut layers = RulesLayerStack::new((*battle.authored_rules).clone());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[TREE01]\nIsFlammable=yes\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TREE01]\nIsFlammable=invalid\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TREE01]\nSpawnsTiberium=yes\n"),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("production layered rules parse");
    let tree = rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("retail root registers TREE01");

    assert!(tree.is_flammable);
}

#[test]
#[ignore = "slow; CI runs it"]
fn occupation_reads_retain_signed_values_across_rule_passes() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut layers = RulesLayerStack::new((*battle.authored_rules).clone());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[TREE01]\nTemperateOccupationBits=8\nSnowOccupationBits=-1\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[TREE01]\nTemperateOccupationBits=$invalid\nSnowOccupationBits=$invalid\n",
        ),
    );
    let rules = RuleSet::from_rules_layers(&layers).unwrap();
    let tree = rules
        .terrain_object_type_case_insensitive("TREE01")
        .unwrap();
    // TerrainTypeReadINI71E079..71E0A0 stores each ReadInt over its
    // current dword, without clamping. ReadInt527856..527874 leaves
    // that current value when a later hexadecimal scan fails.
    assert_eq!(tree.raw_occupation_bits(false), 8);
    assert_eq!(tree.raw_occupation_bits(true), -1);
}
