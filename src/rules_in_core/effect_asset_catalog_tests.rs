//! The tests of `rules::effect_asset_catalog` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::assets::asset_manager::AssetManager;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::rules::art_data::ArtRegistry;
use crate::rules::effect_asset_catalog::*;
use crate::rules::ini_parser::IniFile;

#[test]
fn saved_overlay_suffix_runs_only_after_generic_shape_misses() {
    let Some((_, retail)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let bytes = retail.get_ref("SEAL.SHP").unwrap();
    let root = TestRoot::new();
    for name in ["GTFALL.SHP", "GAPRIM.SHP", "GTPRIM.SHP"] {
        std::fs::write(root.path().join(name), bytes).unwrap();
    }
    let assets = AssetManager::from_loose_root_for_test(root.path());
    let mut processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
        "[OverlayTypes]\n0=FALL\n1=PRIM\n[FALL]\nImage=GAFALL\n[PRIM]\nImage=GAPRIM\n",
    ))
    .process()
    .unwrap();
    let registry = OverlayTypeRegistry::from_processed_rules(&processed);
    assert!(load_overlay_shape(&assets, &registry, "FALL", "TEM", "TEMPERATE").is_none());
    // OverlayLoad5FEB45 tries generic GAFALL/GGFALL first;5FEBEC
    // appends one theater-letter attempt only while Shape is null.
    processed.restore_object_image_loads("TEMPERATE").unwrap();
    let registry = OverlayTypeRegistry::from_processed_rules(&processed);
    assert_eq!(
        load_overlay_shape(&assets, &registry, "FALL", "TEM", "TEMPERATE")
            .unwrap()
            .0,
        "GTFALL.SHP"
    );
    assert_eq!(
        load_overlay_shape(&assets, &registry, "PRIM", "TEM", "TEMPERATE")
            .unwrap()
            .0,
        "GAPRIM.SHP",
        "a resident generic primary wins over the available suffix"
    );
}

#[test]
fn available_count_preserves_existing_shadow_and_scheduler_semantics() {
    assert_eq!(available_effect_anim_frame_count(21, false, false), 21);
    assert_eq!(available_effect_anim_frame_count(20, false, true), 10);
    assert_eq!(available_effect_anim_frame_count(21, false, true), 10);
    assert_eq!(available_effect_anim_frame_count(20, true, true), 20);
    assert_eq!(available_effect_anim_frame_count(1, false, true), 1);
    assert_eq!(available_effect_anim_frame_count(0, false, true), 0);
}

#[test]
fn catalog_keys_are_canonical_and_hash_independent_of_insertion_order() {
    let mut first = EffectAssetCatalog::default();
    first.set_for_test(" wake1 ", 21, 10);
    first.set_for_test("warPout", 16, 16);

    let mut second = EffectAssetCatalog::default();
    second.set_for_test("WARPOUT", 16, 16);
    second.set_for_test("WAKE1", 21, 10);

    assert_eq!(first, second);
    assert_eq!(first.raw_frame_count("Wake1"), Some(21));
    assert_eq!(first.effect_frame_count(" wake1 "), Some(10));
    assert_eq!(catalog_hash(&first), catalog_hash(&second));
    assert_eq!(
        first.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        vec!["WAKE1", "WARPOUT"]
    );
}

#[test]
fn loose_binding_covers_unspawned_particle_and_omits_malformed_optional_assets() {
    let root = TestRoot::new();
    std::fs::write(root.path().join("FX.SHP"), shp_with_undecodable_pixels(6))
        .expect("write header-valid effect SHP");
    std::fs::write(root.path().join("BROKEN.SHP"), shp_with_truncated_table(4))
        .expect("write malformed effect SHP");
    let assets = AssetManager::from_loose_root_for_test(root.path());

    let ini = IniFile::from_str(
        "[Particles]\n\
         0=Cloud\n\
         1=Torn\n\
         2=Absent\n\
         [Cloud]\n\
         Image=FX\n\
         [Torn]\n\
         Image=BROKEN\n\
         [Absent]\n\
         Image=MISSING\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("effect catalog rules");
    let art = ArtRegistry::from_ini(&IniFile::from_str("[FX]\nShadow=yes\n"));
    rules.install_art_data(art);

    let catalog = EffectAssetCatalog::bind(&rules, &assets, "TEM", "TEMPERATE");

    assert_eq!(catalog.raw_frame_count("FX"), Some(6));
    assert_eq!(catalog.effect_frame_count("FX"), Some(3));
    assert_eq!(catalog.raw_frame_count("BROKEN"), None);
}

/// The NPSE `[General] VehicleParachute=` canopy is bound through the same
/// anim asset root the stock `Parachute=` uses, so a mod's own canopy
/// carries physical frame bounds before `AnimClass::effective_bounds`
/// reads them.
#[test]
fn vehicle_parachute_canopy_binds_through_the_production_load() {
    let root = TestRoot::new();
    std::fs::write(
        root.path().join("VEHCHUTE.SHP"),
        shp_with_undecodable_pixels(6),
    )
    .expect("write canopy SHP");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    let art = IniFile::from_str("[PARACH]\nLoopCount=-1\n[VEHCHUTE]\nLoopCount=-1\n");
    // `[Animations]` slot 1 also feeds the fifth infantry death anim, so
    // the canopy takes slot 0 and the stock canopy slot 1 to keep this
    // fixture from rooting the wrong name there.
    let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=VEHCHUTE\n1=PARACH\n\
         [General]\nParachute=PARACH\nVehicleParachute=vehchute\n",
    ))
    .process_with_fixed_art(&art)
    .expect("production retained Rules read");
    let mut rules = RuleSet::from_processed_rules(&processed).expect("project the processed rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));

    assert!(
        rules.npatch(),
        "the fixture's VehicleParachute key turns NPatch on"
    );
    assert_eq!(
        rules.general.vehicle_parachute.as_deref(),
        Some("VEHCHUTE"),
        "the extension reader publishes the pointer"
    );
    let roots = anim_class_roots(&rules);
    assert!(
        roots.iter().any(|root| root == "VEHCHUTE"),
        "the canopy's art root follows the extension pointer"
    );
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    assert_eq!(
        rules
            .art()
            .anim_runtime_config("VEHCHUTE")
            .and_then(|config| config.raw_shp_frame_count),
        Some(6),
        "the bound canopy carries the SHP's physical frame bounds"
    );
    assert!(rules.art().scheduler_anim_types().contains("VEHCHUTE"));
}

/// Phobos AttachEffect animations are constructed from `Animation=`,
/// `CumulativeAnimations=` and `ArmorMultiplier.HitAnim=`. An ART `Image=`
/// alias needs the same physical frame bounds as any other animation
/// root (#6798), including when only an AttachEffect names it.
#[test]
fn phobos_attach_effect_animations_bind_through_their_image_alias() {
    let root = TestRoot::new();
    std::fs::write(
        root.path().join("MININUKE.SHP"),
        shp_with_undecodable_pixels(6),
    )
    .expect("write aliased AttachEffect animation SHP");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    let art = IniFile::from_str(
        "[MININUKE]\nNormalized=yes\n\
         [defenseaewp2an]\nImage=MININUKE\n\
         [CUMUL]\nImage=MININUKE\n[HITA]\nImage=MININUKE\n[HITB]\nImage=MININUKE\n",
    );
    // Reserve the second animation for the unrelated electrocution fallback.
    let source = "[BuildingTypes]\n0=GAPILE\n\
         [GAPILE]\nStrength=500\nFactory=InfantryType\nAttachEffect.AttachTypes=defenseae0\n\
         [Animations]\n0=FILLER\n1=ELECTRO\n629=defenseaewp2an\n630=CUMUL\n631=HITA\n632=HITB\n\
         [AttachEffectTypes]\n3=defenseae0\n\
         [defenseae0]\nDuration=1000\nAnimation=defenseaewp2an\n\
         CumulativeAnimations=CUMUL\nArmorMultiplier.HitAnim=HITA,HITB\n";
    let names = ["DEFENSEAEWP2AN", "CUMUL", "HITA", "HITB"];
    let off_ini = IniFile::from_str(&format!("[General]\nPhobos=no\n{source}"));
    let mut off = RuleSet::from_ini_with_fixed_art_for_test(&off_ini, &art).unwrap();
    off.install_art_data(ArtRegistry::from_ini(&art));
    assert!(!off.phobos());
    let off_roots = tolerant_anim_class_roots(&off);
    for name in names {
        assert!(
            !off_roots.iter().any(|root| root == name),
            "{name} bound while Phobos is disabled"
        );
    }

    let ini = IniFile::from_str(source);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
        .expect("production retained Rules/ART reads");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert!(rules.phobos());

    let roots = tolerant_anim_class_roots(&rules);
    for name in names {
        assert!(
            roots.iter().any(|root| root == name),
            "{name} missing from {roots:?}"
        );
    }
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    for name in names {
        let config = rules
            .art()
            .anim_runtime_config(name)
            .unwrap_or_else(|| panic!("{name} config"));
        assert_eq!(config.raw_shp_frame_count, Some(6), "{name} bound frames");
        assert_eq!(config.end, 6, "{name} resolved End");
    }
}

/// A root whose SHP is missing stays a real null-image Anim, and a bound root's
/// `Next=` chain is bound with it. Retail art names building animations
/// (`[CAARAY] ActiveAnim=CAARAY_A`) whose sprites never shipped.
#[test]
fn tolerant_binder_keeps_imageless_roots_and_follows_next_chains() {
    let root = TestRoot::new();
    std::fs::write(
        root.path().join("ALPHA.SHP"),
        shp_with_undecodable_pixels(6),
    )
    .expect("write root SHP");
    std::fs::write(root.path().join("BETA.SHP"), shp_with_undecodable_pixels(4))
        .expect("write chained SHP");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    let art = IniFile::from_str("[ALPHA]\nNext=BETA\n[BETA]\nRate=450\n[ABSENT]\nRate=450\n");
    // The ordered Rules processor reads ALPHA's `Next=` with its ART body.
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=ALPHA\n1=BETA\n2=ABSENT\n"),
        &art,
    )
    .expect("anim rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));

    let skipped = rules.bind_anim_class_assets(
        &["ABSENT".to_string(), "ALPHA".to_string()],
        &assets,
        "TEM",
        "TEMPERATE",
    );

    assert_eq!(skipped, 0, "AnimRead427D00 succeeds with a null image");
    let bound = rules.art().scheduler_anim_types();
    assert!(bound.contains("ALPHA"));
    assert!(bound.contains("BETA"), "Next= chain is bound with its root");
    assert!(bound.contains("ABSENT"));
    let absent = rules.art().anim_runtime_config("ABSENT").unwrap();
    assert_eq!(
        (absent.raw_shp_frame_count, absent.end, absent.loop_end),
        (Some(0), 0, 0)
    );
    assert_eq!(rules.art().anim_runtime_config("BETA").unwrap().end, 4);
}

#[test]
fn ares_emp_sparkle_roots_bind_physical_bounds_before_anim_construction() {
    use crate::sim::{
        anim_class::AnimWorldCoord, components::AnimClassSpawnDescriptor, world::Simulation,
    };
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let native = crate::test_fixture::json("tools/rules_oracle/ares_emp.json");
        for row in native["registered_animation_readers"].as_array().unwrap() {
            let mut source = String::from("[Warheads]\n0=EMP\n[Animations]\n");
            for (index, name) in row["fixture"]["registered"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
            {
                source.push_str(&format!("{index}={}\n", name.as_str().unwrap()));
            }
            source.push_str(&format!(
                "[EMP]\nEMP.Sparkles={}\n",
                row["fixture"]["raw"].as_str().unwrap()
            ));
            let rules = RuleSet::from_ini(&IniFile::from_str(&source)).unwrap();
            let expected = if ares_way {
                row["result"]["reference"].as_str()
            } else {
                None
            };
            assert_eq!(
                rules
                    .warhead("EMP")
                    .unwrap()
                    .ares_rules()
                    .and_then(|emp| emp.sparkles()),
                expected,
                "{row}"
            );
        }
        let root = TestRoot::new();
        let names = ["WH_SPARK", "TYPE_SPARK", "GLOBAL_SPARK", "AE_VISUAL"];
        for name in names {
            std::fs::write(
                root.path().join(format!("{name}.SHP")),
                shp_with_undecodable_pixels(6),
            )
            .expect("write header-valid synthetic sparkle SHP");
        }
        let assets = AssetManager::from_loose_root_for_test(root.path());
        // GeneralRules retains the original InfDeath5 animation at registry
        // index1 even without Ares. Reserve that slot so this fixture isolates
        // EMP roots rather than also binding TYPE_SPARK through electrocution.
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=CONTROL\n[Warheads]\n0=EMP\n[Animations]\n0=WH_SPARK\n1=ELECTRO\n2=TYPE_SPARK\n3=GLOBAL_SPARK\n4=AE_VISUAL\n[General]\nEMPulseSparkles=GLOBAL_SPARK\n[CONTROL]\nStrength=100\nEMP.Sparkles=TYPE_SPARK\n[EMP]\nEMP.Duration=2\nEMP.Sparkles=WH_SPARK\nAttachEffect.Duration=5\nAttachEffect.Animation=ae_visual\n",
        );
        let art = IniFile::from_str(
            "[WH_SPARK]\nLoopCount=-1\n[TYPE_SPARK]\nLoopCount=-1\n[GLOBAL_SPARK]\nLoopCount=-1\n[AE_VISUAL]\nLoopCount=-1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
            .expect("production retained Rules/ART reads");
        rules.install_art_data(ArtRegistry::from_ini(&art));
        // The diagnostic's ART-name check alone cannot admit construction:
        // all configs exist here but still lack physical SHP frame bounds.
        for name in names {
            assert_eq!(
                rules
                    .art()
                    .anim_runtime_config(name)
                    .unwrap()
                    .raw_shp_frame_count,
                None
            );
        }
        let roots = anim_class_roots(&rules);
        for name in names {
            assert_eq!(roots.iter().any(|root| root == name), ares_way, "{name}");
        }
        // Same tolerant binder used by the app loader; no test-only frame
        // setter. Missing unrelated default roots remain tolerant.
        rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
        let mut sim = Simulation::with_seed(17);
        for name in names {
            let expected = ares_way.then_some(6);
            assert_eq!(
                rules
                    .art()
                    .anim_runtime_config(name)
                    .unwrap()
                    .raw_shp_frame_count,
                expected,
                "{name}"
            );
            assert_eq!(rules.art().scheduler_anim_types().contains(name), ares_way);
            let type_name = sim.intern(name);
            let world = AnimWorldCoord {
                x: 128,
                y: 128,
                z: 0,
            };
            let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
            let spawned = sim.spawn_anim_at_world(
                &rules,
                AnimClassSpawnDescriptor {
                    draw_flags: 0x600,
                    ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
                },
                world,
            );
            assert_eq!(spawned.is_ok(), ares_way, "{name}: {spawned:?}");
        }
    }
}

fn catalog_hash(catalog: &EffectAssetCatalog) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    catalog.hash(&mut hasher);
    hasher.finish()
}

fn shp_with_undecodable_pixels(frame_count: u16) -> Vec<u8> {
    let mut data = vec![0_u8; 8 + usize::from(frame_count) * 24];
    data[6..8].copy_from_slice(&frame_count.to_le_bytes());
    // A nonempty first frame with data_offset=0 makes full pixel decoding
    // fail, proving this binder intentionally requires only header metadata.
    data[12..14].copy_from_slice(&1_u16.to_le_bytes());
    data[14..16].copy_from_slice(&1_u16.to_le_bytes());
    data
}

fn shp_with_truncated_table(frame_count: u16) -> Vec<u8> {
    let mut data = vec![0_u8; 8];
    data[6..8].copy_from_slice(&frame_count.to_le_bytes());
    data
}

static NEXT_TEST_ROOT: AtomicU64 = AtomicU64::new(0);

struct TestRoot(PathBuf);

impl TestRoot {
    fn new() -> Self {
        let serial = NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "vera20k-effect-catalog-{}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("create unique effect catalog test root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
