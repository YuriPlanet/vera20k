//! The tests of `rules::retail_sources` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::assets::asset_manager::AssetManager;
use crate::map::source::test_support::TestDirectory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::directives::DirectiveOptions;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::rules::retail_sources::*;
use crate::rules::ruleset::RuleSet;
use crate::util::sha256::sha256_hex;
use std::sync::Arc;

#[test]
fn include_byte_limit_refuses_sparse_source_before_retaining_a_snapshot() {
    let directory = TestDirectory::new("include-sparse-limit");
    directory.write("root.ini", b"[#include]\n0=child.ini\n");
    let child = directory.path().join("child.ini");
    let sparse = std::fs::File::create(&child).unwrap();
    sparse.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(sparse);
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let error = select_ini_with_options(&assets, "root.ini", DirectiveOptions::default())
        .err()
        .expect("even non-strict traversal must refuse an over-budget source");
    assert!(error.contains("32 MiB expansion budget"));

    // Refusal must leave the lazy source untouched. Retrying through the
    // same manager after shrinking the physical file consumes its new bytes.
    let bytes = b"[Unit]\nValue=bounded\n";
    std::fs::write(child, bytes).unwrap();
    let selected =
        select_ini_with_options(&assets, "root.ini", DirectiveOptions::default()).unwrap();
    assert_eq!(selected.included_sources.len(), 1);
    assert_eq!(selected.included_sources[0].payload_len, bytes.len());
    assert_eq!(
        selected.included_sources[0].source_sha256,
        sha256_hex(bytes)
    );
    assert_eq!(
        selected
            .ini
            .section_or_empty("Unit")
            .read_string("Value", "", 32),
        "bounded"
    );
}

#[test]
fn uimd_expands_its_includes_in_an_ares_game() {
    let directory = TestDirectory::new("uimd-includes");
    directory.write(
        "uimd.ini",
        b"[#include]\n0=mine.ini\n[UISettings]\nOwn=root\n",
    );
    directory.write(
        "mine.ini",
        b"[AdvancedCommandBar]\nButtonList=Deploy\n[UISettings]\nCampaignList=yes\n",
    );
    let read = |assets: &AssetManager| {
        let ini = select_uimd(assets).expect("uimd.ini is present");
        (
            ini.section_or_empty("AdvancedCommandBar")
                .read_string("ButtonList", "", 64),
            ini.section_or_empty("UISettings").read_string("Own", "", 8),
        )
    };
    let ares = AssetManager::from_loose_root_with_ares_for_test(directory.path());
    assert_eq!(read(&ares), ("Deploy".into(), "root".into()));
    // A stock game leaves `[#include]` inert, as gamemd without Ares does.
    let stock = AssetManager::from_loose_root_for_test(directory.path());
    assert_eq!(read(&stock), (String::new(), "root".into()));

    let empty = TestDirectory::new("uimd-absent");
    assert!(select_uimd(&AssetManager::from_loose_root_for_test(empty.path())).is_none());
}

#[test]
fn uimd_include_reaches_the_sidebar_readers() {
    let directory = TestDirectory::new("uimd-sidebar-includes");
    directory.write("uimd.ini", b"[#include]\n0=mine.ini\n");
    directory.write(
        "mine.ini",
        b"[Sidebar]\nCenterPauseMenuBackground=yes\nSuperWeaponSidebar=yes\n",
    );

    let ares = AssetManager::from_loose_root_with_ares_for_test(directory.path());
    let ini = select_uimd(&ares).expect("uimd.ini is present");
    assert!(crate::rules::phobos_pause_menu::PauseMenuUi::from_ini(&ini).center_background);
    assert!(crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi::from_ini(&ini).enabled);

    // A stock game leaves the include inert, so the keys are not seen there.
    let stock = AssetManager::from_loose_root_for_test(directory.path());
    let ini = select_uimd(&stock).expect("uimd.ini is present");
    assert!(!crate::rules::phobos_pause_menu::PauseMenuUi::from_ini(&ini).center_background);
    assert!(!crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi::from_ini(&ini).enabled);
}

#[test]
fn selected_sources_hash_consumed_bytes_and_survive_disk_changes() {
    let directory = TestDirectory::new("rules-selection");
    let root = b"[General]\r\nBuildSpeed=.7\r\nFlightLevel=1500\r\n";
    directory.write("rulesmd.ini", root);
    directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let selected = RetailRulesSources::select(&assets).expect("selected sources");
    assert_eq!(selected.rulesmd.source.source_sha256, sha256_hex(root));
    assert_eq!(selected.rulesmd.source.payload_len, root.len());
    assert!(selected.langrule.is_none());
    directory.write("rulesmd.ini", b"[General]\nBuildSpeed=9\n");
    directory.write("artmd.ini", b"[TECH]\nFoundation=8x8\n");
    let (_, _, mut owner) = selected
        .into_startup(Arc::default(), Default::default())
        .expect("cold startup")
        .into_parts();
    let (rules, projection, art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .expect("scenario from retained startup")
        .into_parts();
    assert_eq!(
        projection
            .section("General")
            .unwrap()
            .get_for_test("BuildSpeed"),
        Some(".7")
    );
    assert_eq!(
        art.section("TECH").unwrap().get_for_test("Foundation"),
        Some("2x3")
    );
    assert_eq!(
        rules.production.build_speed.bits(),
        f64::from(0.7_f32).to_bits()
    );
    assert_eq!(
        owner
            .selected_rules_root()
            .section("General")
            .unwrap()
            .get_for_test("FlightLevel"),
        Some("1500")
    );
}

#[test]
fn optional_langrule_selection_preserves_absent_empty_and_bad_digest_sources() {
    use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

    let install = audio_test_install("langrule-mod-install");
    let directory = TestDirectory::new("optional-langrule-physical-source");
    directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
    directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");

    let open = || {
        AssetManager::with_mod(
            install.path(),
            Some(directory.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap()
    };
    let absent_assets = open();
    assert!(
        RetailRulesSources::select(&absent_assets)
            .expect("required sources")
            .langrule
            .is_none(),
        "a missing physical source has no retained parsed layer"
    );

    directory.write("langrule.ini", b"");
    let empty_assets = open();
    let empty = RetailRulesSources::select(&empty_assets)
        .expect("required sources")
        .langrule
        .expect("present empty LANGRULE remains selected");
    assert_eq!(empty.source.payload_len, 0);
    assert!(empty.ini.is_empty());

    let invalid = b"[General]\nBuildSpeed=.58\n[Digest]\n1=AAAAAAAAAAAAAAAAAAAAAAAAAAA=\n";
    directory.write("langrule.ini", invalid);
    let invalid_assets = open();
    let selected = RetailRulesSources::select(&invalid_assets)
        .expect("required sources")
        .langrule
        .expect("a rejected digest is still a present physical source");
    assert_eq!(selected.source.payload_len, invalid.len());
    assert!(selected.ini.section("Digest").is_some());
}

#[test]
fn langrule_selection_expands_ares_includes_and_keeps_physical_root_for_digest() {
    use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let install = audio_test_install("langrule-include-install");
    let directory = TestDirectory::new("langrule-ares-include");
    directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
    directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
    directory.write(
        "langrule.ini",
        b"[#include]\n0=lang-extra.ini\n[General]\nBuildSpeed=.58\n",
    );
    directory.write(
        "lang-extra.ini",
        b"[General]\nBuildSpeed=.4\n[ColorAdd]\nLANG0=7,8,9\n",
    );
    // The selected mod mounts the installation's `ares.mix`, so its game
    // reads the Ares way.
    install.write_mix("ares.mix", "ares.txt", b"ares");
    let assets = AssetManager::with_mod(
        install.path(),
        Some(directory.path()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let selected = RetailRulesSources::select(&assets)
        .expect("required sources")
        .langrule
        .expect("physical LANGRULE");

    assert_eq!(selected.included_sources.len(), 1);
    assert_eq!(
        selected
            .ini
            .section_or_empty("General")
            .read_string("BuildSpeed", "", 16),
        ".4",
        "the Ares include wins in the composed LANGRULE layer"
    );
    assert_eq!(
        selected
            .physical_ini
            .section_or_empty("General")
            .read_string("BuildSpeed", "", 16),
        ".58",
        "Digest sees the selected physical root before include expansion"
    );
    assert!(selected.physical_ini.section("#include").is_some());
}

#[test]
fn optional_mode_ini_missing_file_continues_with_an_empty_layer() {
    // Reset668BA0..668BAA processes the empty INI returned by 5D67B0.
    // ReadTypeData679A5D..679A82 must sweep fixed ART before the map
    // allocates MAP, including an animation first named by AudioVisual.
    let directory = TestDirectory::new("optional-mode-ini-missing");
    directory.write(
        "rulesmd.ini",
        b"[General]\nBuildSpeed=.7\n[AudioVisual]\nSmoke=LATE\n",
    );
    directory.write("artmd.ini", b"[LATE]\nNext=CHILD\n[CHILD]\nRate=1\n");
    directory.write("MPEmptyMD.ini", b"");
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    assert!(
        select_ini(&assets, "MPMissingMD.ini").is_err(),
        "the required-INI selector keeps a missing file fatal (rulesmd policy)"
    );
    let load = |name| {
        let selected = select_mode_ini(&assets, Some(name)).expect("select mode");
        let mut owner =
            load_startup_rules(&assets, Arc::default(), Default::default()).expect("startup");
        let (rules, ini, _, receipt) = owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(
                    selected.as_ref(),
                ),
                &IniFile::from_str("[Animations]\n0=MAP\n[General]\nFlightLevel=1500\n"),
            )
            .expect("scenario rebuild with selected mode")
            .into_parts();
        assert_eq!(
            rules.production.build_speed.bits(),
            f64::from(0.7_f32).to_bits()
        );
        assert_eq!(
            ini.section("General").unwrap().get_for_test("FlightLevel"),
            Some("1500")
        );
        let (pre, post) = receipt.into_parts();
        (rules.source_ini_hash(), pre.into_parts(), post.into_parts())
    };
    let missing = load("MPMissingMD.ini");
    let empty = load("MPEmptyMD.ini");
    assert_eq!(
        missing.2, empty.2,
        "a missing file must retain the empty Process pass"
    );
    assert_eq!(
        missing.1, empty.1,
        "the pre-reset constructor prefix stays identical"
    );
    assert_eq!(
        missing.0, empty.0,
        "selected empty sources have the same rules identity"
    );
    assert_eq!(
        load(""),
        empty,
        "an object with an empty filename still processes its INI"
    );
}

#[test]
fn no_selected_mode_object_selects_no_layer() {
    let directory = TestDirectory::new("no-mode-ini");
    directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
    directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let selected = select_mode_ini(&assets, None).expect("no selected mode");
    assert!(selected.is_none());
}

#[test]
fn optional_mode_ini_present_file_overlays_rulesmd_under_the_map() {
    let directory = TestDirectory::new("optional-mode-ini-present");
    directory.write(
        "rulesmd.ini",
        b"[General]\nBuildSpeed=.7\nFlightLevel=1500\n",
    );
    directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
    directory.write("MPBattleMD.ini", b"[General]\nFlightLevel=1200\n");
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let selected = select_mode_ini(&assets, Some("MPBattleMD.ini"))
        .expect("present optional INI selects")
        .expect("a present file yields a layer");
    assert_eq!(
        selected
            .section("General")
            .unwrap()
            .get_for_test("FlightLevel"),
        Some("1200")
    );
    let mut owner =
        load_startup_rules(&assets, Arc::default(), Default::default()).expect("startup");
    let (_, ini, _, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&selected)),
            &IniFile::from_str("[General]\nBuildSpeed=1\n"),
        )
        .expect("scenario rebuild with the mode layer")
        .into_parts();
    let general = ini.section("General").unwrap();
    assert_eq!(
        general.get_for_test("FlightLevel"),
        Some("1200"),
        "the mode layer beats rulesmd"
    );
    assert_eq!(
        general.get_for_test("BuildSpeed"),
        Some("1"),
        "the map layer beats the mode layer"
    );
}

#[test]
fn langrule_overlays_standalone_rulesmd_through_retained_owner() {
    // Migrated from the deleted app-local compose_rules_layers regression.
    let owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[General]\nBuildSpeed=.7\nFlightLevel=1500\n"),
        Some(IniFile::from_str("[General]\nBuildSpeed=.58\n")),
        IniFile::empty(),
        Arc::default(),
        Default::default(),
    )
    .expect("cold startup");
    let processed = owner
        .startup_compatibility_projection()
        .expect("startup projection");
    let ini = processed.ini();
    assert_eq!(
        ini.section("General").unwrap().get_for_test("BuildSpeed"),
        Some(".58")
    );
    assert_eq!(
        ini.section("General").unwrap().get_for_test("FlightLevel"),
        Some("1500")
    );
    let rules = RuleSet::from_processed_rules(&processed).expect("processed rules");
    assert_eq!(
        rules.production.build_speed.bits(),
        f64::from(0.58_f32).to_bits()
    );
}

/// Stock field regressions through retained startup, scenario passes and
/// fixed ART. These are retail-data checks, not fresh native goldens.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn stock_hills_battle_fields_match_retail_contracts() {
    use crate::util::fixed_math::SimFixed;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let gacnst = rules.object("GACNST").expect("retail GACNST");
    assert_eq!(gacnst.strength, 1000);
    assert_eq!(gacnst.armor, "concrete");
    assert_eq!(gacnst.adjacent, 2);
    assert_eq!(gacnst.power, 0);
    let gapowr = rules.object("GAPOWR").expect("retail GAPOWR");
    assert_eq!(gapowr.strength, 750);
    assert_eq!(gapowr.armor, "wood");
    assert_eq!(gapowr.adjacent, 2);
    assert_eq!(gapowr.power, 200);
    let amradr = rules.object("AMRADR").expect("retail AMRADR");
    assert_eq!(amradr.strength, 600);
    assert_eq!(amradr.armor, "steel");
    assert_eq!(amradr.adjacent, 2);
    assert_eq!(amradr.power, -50);
    assert!(amradr.radar);

    for id in ["GAWEAP", "NAWEAP", "GAYARD", "NAYARD", "YAWEAP", "YAYARD"] {
        assert!(
            rules
                .object(id)
                .is_some_and(|object| object.weapons_factory)
        );
    }
    for id in ["GAPILE", "GAPOWR"] {
        assert!(
            !rules
                .object(id)
                .is_some_and(|object| object.weapons_factory)
        );
    }

    assert_eq!(
        rules.object("APOC").expect("retail APOC").weight,
        SimFixed::lit("3.5")
    );
    assert_eq!(
        rules.object("MTNK").expect("retail MTNK").weight,
        SimFixed::ONE
    );
    assert_eq!(
        rules.object("DEST").expect("retail DEST").weight,
        SimFixed::lit("3")
    );
    assert_eq!(
        rules.general.direct_rocking_coefficient,
        SimFixed::lit("1.5")
    );
    assert_eq!(rules.general.fallback_coefficient, SimFixed::lit("0.1"));
    let v3wh = rules.warhead("V3WH").expect("processed retail V3WH");
    assert!(v3wh.rocker);
    assert!(!v3wh.direct_rocker);

    for id in ["GHOST", "TANY", "PTROOP"] {
        assert!(rules.object(id).is_some_and(|object| object.c4));
    }
    for id in ["CAMISC01", "CAMISC02", "CAMISC06", "AMMOCRAT"] {
        assert!(!rules.object(id).is_some_and(|object| object.can_c4));
    }
    let napowr = rules.object("NAPOWR").expect("retail NAPOWR");
    assert_eq!(napowr.strength, 750);
    assert!(napowr.can_c4);
    assert_eq!(rules.c4_delay_frames(), 26);
}

#[test]
fn shipped_inis_reads_ra2_local_mix_under_loose_override() {
    use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};
    let dir = audio_test_install("shipped-ra2-local");
    let retail_rules = b"[General]\nBuildSpeed=.7\n";
    let local_mix = crate::map::source::test_support::make_new_format_mix_bytes(&[(
        "rules.ini",
        &retail_rules[..],
    )]);
    let ra2_mix = crate::map::source::test_support::make_new_format_mix_bytes(&[(
        "local.mix",
        local_mix.as_slice(),
    )]);
    std::fs::write(dir.path().join("ra2.mix"), ra2_mix).unwrap();
    std::fs::write(dir.path().join("rules.ini"), "[General]\nBuildSpeed=9\n").unwrap();
    let assets = AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let shipped = ShippedInis::new(&assets);
    let (archive, bytes) = shipped.shipped("rules.ini").expect("ra2.mix -> local.mix");
    assert_eq!(archive, "ra2.mix");
    assert_eq!(bytes, retail_rules);
}
