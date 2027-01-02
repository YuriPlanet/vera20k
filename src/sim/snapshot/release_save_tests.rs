//! Restore files from the released stock desktop writers through the engine
//! save repository, layout migration, resource binding and world checks
//! without compiling `app` or `net`.

use crate::assets::asset_manager::AssetManager;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::map::source::test_support::TestDirectory;
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::rules::asset_binding::{bind_rules_art_metadata, bind_rules_asset_closure};
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::sim::drivers::SimDrivers;
use crate::sim::rng::MainRng;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::snapshot::frozen_saves;
use crate::sim::snapshot::player_restore::{
    PlayerSavePrepareError, PreparedPlayerSave, StagedPlayerSave, commit_restored_simulation,
};
use crate::sim::snapshot::repository::SaveRepository;
use crate::sim::snapshot::scenario_resources::SavedScenarioResourcesRef;
use crate::sim::snapshot::{GameSnapshot, SnapshotError};
use crate::sim::world::Simulation;

// One libtest case per release so a broken old reader does not hide failures
// for later releases. A save the freeze command wrote is named for its layout
// and needs no row: `each_layout_named_save_resumes_and_saves_again`.
macro_rules! released_saves {
    ($( $case:ident: $tag:literal, $layout:literal, $mode:ident; )+) => {
        const RELEASES: &[&str] = &[$($tag),+];
        $(
            #[test]
            fn $case() {
                crate::test_fixture::on_game_stack(|| {
                    resume_and_save_again($tag, $layout, ScenarioGameMode::$mode)
                });
            }
        )+
    };
}

released_saves! {
    v0_3_8: "v0.3.8", 0xFD30_A463, Skirmish;
    v0_3_9: "v0.3.9", 0xFD30_A463, Campaign;
    v0_4_0: "v0.4.0", 0x9BB2_0D64, Skirmish;
    main_eb05f451e: "main-eb05f451e", 0xFD54_FFFF, Skirmish;
    main_41f140f93: "main-41f140f93", 0xCB54_5137, Skirmish;
    main_6d6caa108: "main-6d6caa108", 0xCADF_6067, Skirmish;
    main_ffe8b25af: "main-ffe8b25af", 0xD6C7_5D57, Skirmish;
    main_93ab2ce86: "main-93ab2ce86", 0xAFC7_F643, Skirmish;
    main_06789b62b: "main-06789b62b", 0x82C3_2EA4, Skirmish;
    main_8d55b4a73: "main-8d55b4a73", 0xF612_7DC1, Skirmish;
    main_8852f7a76: "main-8852f7a76", 0x9441_E8D8, Skirmish;
    main_bc55c35e7: "main-bc55c35e7", 0x9F1B_D701, Skirmish;
    main_30e9a0f38: "main-30e9a0f38", 0xF215_BF3A, Skirmish;
    main_a33fcac81: "main-a33fcac81", 0xE18E_A373, Skirmish;
    main_d17e45e42: "main-d17e45e42", 0x919A_B3CD, Skirmish;
    main_2e39b88dd: "main-2e39b88dd", 0xB65C_0664, Skirmish;
    main_2e67ebaa8: "main-2e67ebaa8", 0xE527_9FB2, Skirmish;
    main_fb29ff473: "main-fb29ff473", 0xBA51_A42C, Skirmish;
    main_b268ba798: "main-b268ba798", 0xC66C_E753, Skirmish;
    main_0b918d053: "main-0b918d053", 0x9909_B4E7, Skirmish;
    main_c3609b58a: "main-c3609b58a", 0xD5A9_6CCA, Skirmish;
    main_a17a144ca: "main-a17a144ca", 0xC0BB_86C8, Skirmish;
    npatch_1ec2905bba: "npatch-1ec2905bba", 0xC347_5E7D, Skirmish;
    v0_4_3: "v0.4.3", 0xC347_5E7D, Skirmish;
    main_91a672bbb: "main-91a672bbb", 0x990D_EC1E, Skirmish;
    main_3d1927ff9: "main-3d1927ff9", 0xD9EF_86C1, Skirmish;
    sparse_349f00aba: "sparse-349f00aba", 0xE033_4F41, Skirmish;
    main_384dc4046: "main-384dc4046", 0xB3B9_9F82, Skirmish;
    storms_272bc4f52: "storms-272bc4f52", 0xD745_1610, Skirmish;
    vera_ai_96902ab33: "vera-ai-96902ab33", 0xE1C5_4EBA, Skirmish;
    vera_commander_7c6657113: "vera-commander-7c6657113", 0xCB17_F74B, Skirmish;
    ra2_drop_640d23603: "ra2-drop-640d23603", 0xDD5A_65C7, Skirmish;
    ra2_drop_164fa3ba3: "ra2-drop-164fa3ba3", 0xBB2B_A4EA, Skirmish;
    main_a37147b3f: "main-a37147b3f", 0xC6F9_1C13, Skirmish;
    current_npatch_side: "current-npatch-side", 0xE1B2_6E8B, Skirmish;
    brutal_queues_e54fc3786: "brutal-queues-e54fc3786", 0xCBE3_C4AD, Skirmish;
    brutal_queues_a4464d4c8: "brutal-queues-a4464d4c8", 0x9528_E5DF, Skirmish;
    ra2_ai_7f10b24a6: "ra2-ai-7f10b24a6", 0xB7E1_5F39, Skirmish;
    derelicts_d544daedb: "derelicts-d544daedb", 0xDF56_0DF7, Skirmish;
    main_manager_stores: "main-manager-stores", 0xA98C_3390, Skirmish;
    derelict_manager_stores: "derelict-manager-stores", 0xE4D8_B70C, Skirmish;
    ra2_ai_4a3b3ab31: "ra2-ai-4a3b3ab31", 0xAF52_7369, Skirmish;
    main_4ffbf189b5: "main-4ffbf189b5", 0xFA6F_5E61, Skirmish;
    main_a91ae1cbb3: "main-a91ae1cbb3", 0x9F61_3D16, Skirmish;
    main_9b32d6cbd2: "main-9b32d6cbd2", 0x914E_4CE9, Skirmish;
    main_f5624a8ba: "main-f5624a8ba", 0x84A0_D500, Skirmish;
    main_2fa56e65b: "main-2fa56e65b", 0xE22F_31C7, Skirmish;
    main_ccccbcf1d: "main-ccccbcf1d", 0xECEB_F24E, Skirmish;
    main_26715e34e: "main-26715e34e", 0xCC5E_136F, Skirmish;
    main_5c39b4800: "main-5c39b4800", 0xB868_EF26, Skirmish;
    main_sidebar_collapse: "main-sidebar-collapse", 0xE0D6_64DC, Skirmish;
    bot_seats_05756bb86: "bot-seats-05756bb86", 0xDFF2_CD6E, Skirmish;
    phobos_shields_c6e403ccd: "phobos-shields-c6e403ccd", 0xDCC4_2271, Skirmish;
    phobos_ore_spawners_0e5acfe8e: "phobos-ore-spawners-0e5acfe8e", 0xCD11_912E, Skirmish;
    phobos_pip_scale_b6e9c163d: "phobos-pip-scale-b6e9c163d", 0xB79B_9874, Skirmish;
    main_2eb13ccd5f: "main-2eb13ccd5f", 0xF14A_5A5B, Skirmish;
    phobos_jumpjet_climb: "phobos-jumpjet-climb", 0xF7DB_4561, Skirmish;
    per_factory_5b310138a: "per-factory-5b310138a", 0xD0D3_C2A0, Skirmish;
    phobos_falling_damage_868d0ea91: "phobos-falling-damage-868d0ea91", 0xF101_8E42, Skirmish;
    phobos_ore_gathering_b60ed8ef4: "phobos-ore-gathering-b60ed8ef4", 0x9991_E97E, Skirmish;
    phobos_alternate_flh_ports_5cf991de3: "phobos-alternate-flh-ports-5cf991de3", 0xCFD7_1875, Skirmish;
    phobos_crate_improvements_b4bac9ef9: "phobos-crate-improvements-b4bac9ef9", 0xA0BB_A6FD, Skirmish;
    phobos_heal_base_no_scatter: "phobos-heal-base-no-scatter", 0xE73C_0D54, Skirmish;
    phobos_alternate_flh_and_heal_base: "phobos-alternate-flh-and-heal-base", 0x84E5_8A65, Skirmish;
    phobos_airburst_splits: "phobos-airburst-splits", 0xFD8B_B179, Skirmish;
    phobos_missing_cameo: "phobos-missing-cameo", 0xF238_D1CA, Skirmish;
    phobos_veinhole_weeds: "phobos-veinhole-weeds", 0xEF6A_D7E4, Skirmish;
    phobos_team_considered_as: "phobos-team-considered-as", 0xE803_4946, Skirmish;
    phobos_timer_blink_color: "phobos-timer-blink-color", 0xC63F_75CC, Skirmish;
    v0_4_9_units: "v0.4.9-units", 0xC63F_75CC, Skirmish;
    phobos_keep_target_on_move: "phobos-keep-target-on-move", 0xEE93_CC71, Skirmish;
    phobos_prone_speed_land_only: "phobos-prone-speed-land-only", 0xEF9A_0D92, Skirmish;
    phobos_destroy_anim: "phobos-destroy-anim", 0xA024_1FB6, Skirmish;
    phobos_prone_speed_and_keep_target: "phobos-prone-speed-and-keep-target", 0xA77B_E06C, Skirmish;
    phobos_deploy_direction: "phobos-deploy-direction", 0x834E_7BFD, Skirmish;
    astar_corridor: "astar-corridor", 0xCC11_C32D, Skirmish;
    move_together: "move-together", 0xBDCF_5E7F, Skirmish;
    adaptive_commander: "adaptive-commander", 0xA4AA_8C96, Skirmish;
    ai_building_queue: "ai-building-queue", 0x9B31_5227, Skirmish;
    classified_cameos: "classified-cameos", 0xDAF7_AA05, Skirmish;
    phobos_grinder_extras: "phobos-grinder-extras", 0xDB84_1A32, Skirmish;
    phobos_terrain_animation: "phobos-terrain-animation", 0xC3DE_F3C1, Skirmish;
    phobos_chrono_teleport: "phobos-chrono-teleport", 0xCC17_05D7, Skirmish;
    module_plan_orders: "module-plan-orders", 0xDFF4_DA15, Skirmish;
    phobos_terrain_objects: "phobos-terrain-objects", 0xA82C_EA1A, Skirmish;
phobos_factory_restrictions: "phobos-factory-restrictions", 0x954F_3458, Skirmish;
    wide_overlay_ids: "wide-overlay-ids", 0x8552_7908, Skirmish;
module_attach_routines: "module-attach-routines", 0xA335_AD26, Skirmish;
    phobos_terrain_radar_color: "phobos-terrain-radar-color", 0x83E4_6828, Skirmish;
    vera_team_command: "vera-team-command", 0xE3FE_9F4A, Skirmish;
    phobos_drop_pod: "phobos-drop-pod", 0xA9AA_2420, Skirmish;
    phobos_weapon_firing: "phobos-weapon-firing", 0xE1DC_533C, Skirmish;
    phobos_firing_anim: "phobos-firing-anim", 0xF102_E7F2, Skirmish;
    phobos_warhead_anim: "phobos-warhead-anim", 0xF090_57D6, Skirmish;
    kratos_anim_damage: "kratos-anim-damage", 0xF6CB_DF0F, Skirmish;
    phobos_parasite: "phobos-parasite-grapple", 0xEABF_04B5, Skirmish;
    phobos_jumpjet: "phobos-jumpjet-overrides", 0xEE1D_A9BB, Skirmish;
    phobos_mind_control_threat_delay: "phobos-mind-control-threat-delay", 0x9D4F_5675, Skirmish;
    phobos_anim_weapon_attach: "phobos-anim-weapon-attach", 0xAD35_9A08, Skirmish;
    phobos_anim_crater_detached_report:
        "phobos-anim-crater-detached-report", 0xE42D_2EFF, Skirmish;
    phobos_anim_weapon_attach_and_crater_detached:
        "phobos-anim-weapon-attach-and-crater-detached", 0xB77B_FB4D, Skirmish;
    phobos_shield_transfer_state: "phobos-shield-transfer-state", 0xECAC_4C4A, Skirmish;
    kratos_aircraft_pitch: "kratos-aircraft-pitch", 0xE752_322A, Skirmish;
}

const TUNNEL_FIXTURE: &str = "v0.3.9-tunnel";
const ALPHA_FIXTURE: &str = "v0.4.0-alpha";
const SEQUENCE_FIXTURE: &str = "v0.4.0-sequence";
const IMAGE_FIXTURE: &str = "main-eb05f451e-images";

#[test]
fn every_frozen_save_has_a_load_case() {
    use std::collections::BTreeSet;
    let frozen: BTreeSet<_> = frozen_saves::names().into_iter().collect();
    let layout_named = frozen
        .iter()
        .filter(|name| layout_named(name).is_some())
        .cloned();
    let cases: BTreeSet<_> = RELEASES
        .iter()
        .copied()
        .chain([
            "m2-epoch3-skirmish",
            "m2-epoch3-corridor",
            TUNNEL_FIXTURE,
            ALPHA_FIXTURE,
            SEQUENCE_FIXTURE,
            IMAGE_FIXTURE,
        ])
        .map(str::to_owned)
        .chain(layout_named)
        .collect();
    assert_eq!(
        cases, frozen,
        "every frozen player save needs a load and resume test"
    );
}

fn fixture(release: &str) -> Vec<u8> {
    frozen_saves::stored(release)
}

/// The layout a frozen save's name spells, when it is named for one as the
/// freeze command names it: `9ABC1234`.
fn layout_named(name: &str) -> Option<u32> {
    let spelled = name.len() == 8
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte));
    spelled.then(|| u32::from_str_radix(name, 16).unwrap())
}

/// The command `freeze_the_current_layout` runs as. The runner then reports
/// the files it wrote as a source change.
const FREEZE_COMMAND: &str = "python -m tools.cargo_run -- test --locked -p vera20k-sim-snapshot \
     --lib -- sim::snapshot::release_save_tests::freeze_the_current_layout --exact --ignored \
     --nocapture";

#[test]
fn current_writer_has_a_frozen_player_save() {
    let current = crate::sim::snapshot::migration::CURRENT;
    let (_, frozen) = frozen_saves::of_layout(current).unwrap_or_else(|| {
        panic!(
            "no frozen player save holds {current:#010X}, the layout this build writes. Write it \
             from the checkout root with `{FREEZE_COMMAND}` and commit the new save with its \
             line in SHA256SUMS."
        )
    });
    let header = GameSnapshot::read_header(&frozen)
        .expect("the current writer must admit its frozen player-save header");
    // A stock snapshot-layout build has no test-support. With its output set,
    // a cfg-only change to the actual player's wire layout fails this row.
    if let Ok(stock) = std::env::var("VERA20K_STOCK_WRITER_LAYOUT") {
        assert_eq!(
            header.layout,
            stock.parse::<u32>().unwrap(),
            "stock writer layout"
        );
    }
}

/// Each save the freeze command wrote resumes and saves again as a released
/// one does. One that fails does not hide the others.
#[test]
fn each_layout_named_save_resumes_and_saves_again() {
    let failed: Vec<String> = frozen_saves::names()
        .into_iter()
        .filter(|name| {
            let Some(layout) = layout_named(name) else {
                return false;
            };
            let case = name.clone();
            std::panic::catch_unwind(move || {
                crate::test_fixture::on_game_stack(move || {
                    resume_and_save_again(&case, layout, ScenarioGameMode::Skirmish);
                });
            })
            .is_err()
        })
        .collect();
    assert!(failed.is_empty(), "these frozen saves failed: {failed:?}");
}

/// The bridge and takeover writers both used tag 55. Decode it with the
/// source layout and rewrite it in place, even inside a list of commands.
#[test]
fn deck_moves_and_player_takeover_keep_their_own_saved_tags() {
    use crate::sim::command::{Command, HouseController};
    use crate::sim::snapshot::migration::previous_layout;
    use crate::util::save_codec;

    let deck = Command::MoveToDeck {
        entity_id: 17,
        target_rx: 32,
        target_ry: 31,
        level: 12,
    };
    let takeover = Command::HandOver {
        house_index: 2,
        controller: HouseController::Computer { level: 1 },
    };
    let presence = Command::Presence {
        here: true,
        reached: 105,
    };
    let main = previous_layout(0xFC30_B5E1).unwrap();
    let current = save_codec::serialize(&deck).unwrap();
    assert_eq!(&current[..4], &57u32.to_le_bytes());
    for (tag, order) in [(55u32, takeover), (56, presence)] {
        let bytes = save_codec::serialize(&order).unwrap();
        assert_eq!(&bytes[..4], &tag.to_le_bytes());
        let (read, rest) =
            save_codec::deserialize_previous::<Command>(&bytes, main, &mut Vec::new()).unwrap();
        assert!(rest.is_empty());
        assert_eq!(read, order);
    }
    assert!(save_codec::deserialize_previous::<Command>(&current, main, &mut Vec::new()).is_err());
    for layout in [0xB09A_885D, 0xCB16_8B2F] {
        let old = previous_layout(layout).unwrap();
        let orders = vec![Command::Cheer, deck.clone(), Command::Cheer];
        let mut bytes = save_codec::serialize_previous(&orders, &old).unwrap();
        // A vector length, then the four-byte first command.
        assert_eq!(&bytes[12..16], &55u32.to_le_bytes());
        let mut edits = Vec::new();
        let (read, rest) = save_codec::deserialize_previous_with_removals::<Vec<Command>>(
            &bytes,
            old,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut edits,
        )
        .unwrap();
        assert!(rest.is_empty());
        assert_eq!(read, orders);
        assert_eq!(edits.len(), 1);
        for edit in edits {
            bytes[edit.offset..edit.offset + edit.span].copy_from_slice(&edit.replacement);
        }
        assert_eq!(bytes, save_codec::serialize(&orders).unwrap());
        for tag in [56u32, 57] {
            bytes[12..16].copy_from_slice(&tag.to_le_bytes());
            assert!(
                save_codec::deserialize_previous::<Vec<Command>>(&bytes, old, &mut Vec::new())
                    .is_err()
            );
        }
    }
}

/// The branches froze the same skirmish. Check both the complete wire
/// descriptions and the converted world, including the two early writers.
#[test]
fn crossing_bridge_and_main_saves_converge() {
    use crate::sim::snapshot::migration::{CURRENT, migrate_named, previous_layout};
    use crate::util::save_codec;
    crate::test_fixture::on_game_stack(|| {
        let name = "8D35983E";
        let frozen = frozen_saves::decoded(name);
        let expected = if GameSnapshot::read_preamble(&frozen).unwrap().layout == CURRENT {
            // A version bump alone need not change the layout. As with a
            // conversion, use the current build label on the frozen world.
            let (mut header, world) = GameSnapshot::read_stored_header(&frozen).unwrap();
            header.build_version = crate::util::version::GAME_VERSION.to_owned();
            let mut expected = save_codec::serialize(&header).unwrap();
            expected.extend_from_slice(world);
            expected
        } else {
            migrate_named(frozen, name).unwrap()
        };
        for layout in [0xA1E9_AC75, 0xB09A_885D, 0xCB16_8B2F, 0xFC30_B5E1] {
            let previous = previous_layout(layout).unwrap();
            let description =
                save_codec::layout::describe_previous::<GameSnapshot>(&previous).unwrap();
            assert_eq!(super::layout_id(&description), layout);
            let source = frozen_saves::decoded(&format!("{layout:08X}"));
            let converted = migrate_named(source, name).unwrap();
            assert!(converted == expected, "conversion from {layout:08X}");
        }
    });
}

#[test]
fn an_older_layout_save_loads_directly_without_manual_conversion() {
    crate::test_fixture::on_game_stack(|| {
        let name = "8FD1415D";
        let original = frozen_saves::decoded(name);
        let header = GameSnapshot::read_metadata(&original).unwrap();
        assert!(!header.is_compatible(), "{name} is an older layout");
        assert!(
            SaveRepository::can_load_older(&header),
            "{name} must be loadable without Convert"
        );
        let directory = TestDirectory::new("direct-older-layout-load");
        let mut assets = theater_assets(&directory);
        let owner = fixture_owner();
        let main = MainRng::new(1);
        let mut prepared = assets
            .prepare_saved_load(|assets| {
                StagedPlayerSave::load_for_player(&original, SimDrivers::NONE)?.prepare_world(
                    None,
                    &main,
                    &owner,
                    &TileVariantSelectorCache::default(),
                    assets,
                )
            })
            .unwrap_or_else(|error| panic!("loading {name} directly: {error}"));
        prepared.simulation.run_commanders_idle_for_test();
        assert_eq!(prepared.simulation.session().map_name(), "compat.map");
        assert_eq!(
            GameSnapshot::read_metadata(&original).unwrap().layout,
            header.layout,
            "the in-memory upgrade leaves the source bytes untouched"
        );
    });
}

/// Writes the frozen save of the layout this build writes when no frozen save
/// holds it: the frozen save of the newest layout in the save history,
/// converted to this one and named for it, with its line in `SHA256SUMS`.
/// Run it with [`FREEZE_COMMAND`] from the checkout root.
#[test]
#[ignore = "writes a local frozen save; tools/save_compatibility/fixtures/README.md"]
fn freeze_the_current_layout() {
    crate::test_fixture::on_game_stack(|| {
        use std::io::Write;

        let current = crate::sim::snapshot::migration::CURRENT;
        if let Some((name, _)) = frozen_saves::of_layout(current) {
            println!("{name}.sav already holds {current:#010X}");
            return;
        }
        let (source, _) = frozen_saves::newest().expect("a frozen save of an older layout");
        let name = format!("{current:08X}");
        let frozen =
            crate::sim::snapshot::migration::migrate_named(frozen_saves::decoded(&source), &name)
                .unwrap_or_else(|error| panic!("converting {source}.sav: {error}"));
        GameSnapshot::read_header(&frozen).expect("this build admits the save it converted");
        let folder = crate::test_fixture::checkout_root().join(frozen_saves::FOLDER);
        std::fs::File::create_new(folder.join(format!("{name}.sav")))
            .and_then(|mut file| file.write_all(&frozen))
            .unwrap();
        let sums = folder.join("SHA256SUMS");
        let listed = std::fs::read_to_string(&sums).unwrap();
        let separator = if listed.is_empty() || listed.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let line = format!(
            "{separator}{}  {name}.sav\n",
            crate::util::sha256::sha256_hex(&frozen)
        );
        std::fs::OpenOptions::new()
            .append(true)
            .open(&sums)
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .unwrap();
        println!("wrote {name}.sav, {source}.sav converted to {current:#010X}");
    });
}

/// A loose, redistributable temperate theater with one clear ground tile.
fn theater_assets(directory: &TestDirectory) -> AssetManager {
    directory.write(
        "COMPATGLOW.SHP",
        crate::test_fixture::bytes("tools/save_compatibility/writer/COMPATGLOW.SHP"),
    );
    directory.write(
        "temperatmd.ini",
        b"[TileSet0000]\nFileName=clear\nTilesInSet=1\n",
    );
    for palette in ["isotem.pal", "unittem.pal", "temperat.pal"] {
        directory.write(palette, &[0; 768]);
    }
    // One 8 x 4 TMP diamond, image block at byte 20, zero height and clear land.
    let mut tile = Vec::new();
    for word in [1u32, 1, 8, 4, 20] {
        tile.extend_from_slice(&word.to_le_bytes());
    }
    tile.resize(20 + 52 + 16, 0);
    directory.write("clear01.tem", &tile);
    AssetManager::from_loose_root_for_test(directory.path())
}

fn prepare(
    repository: &SaveRepository,
    path: &std::path::Path,
    assets: &mut AssetManager,
    owner: &NativeRulesProcessOwner,
    main: &MainRng,
) -> PreparedPlayerSave {
    let bytes = repository.read(path).unwrap();
    let mut prepared = assets
        .prepare_saved_load(|assets| {
            StagedPlayerSave::load(&bytes, SimDrivers::NONE)?.prepare_world(
                None,
                main,
                owner,
                &TileVariantSelectorCache::default(),
                assets,
            )
        })
        .unwrap_or_else(|error| panic!("restoring {}: {error}", path.display()));
    // `vera20k-sim-snapshot` sits below `vera20k-sim-commander` and exercises
    // driverless restore (`SimDrivers::NONE`), so commanders run idle here.
    prepared.simulation.run_commanders_idle_for_test();
    prepared
}

fn fixture_owner() -> NativeRulesProcessOwner {
    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=4\n"),
        None,
        IniFile::from_str(""),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}

fn exercise(
    name: &str,
    layout: u32,
    advance: impl FnOnce(&mut SimRuntime),
    verify: impl Fn(&Simulation),
) {
    let original = fixture(name);
    let header = GameSnapshot::read_metadata(&original).unwrap();
    assert_eq!(
        (header.envelope_version, header.layout),
        (2, layout),
        "{name}"
    );
    let directory = TestDirectory::new(name);
    let mut assets = theater_assets(&directory);
    let repository = SaveRepository::at(directory.path().join("saves"));
    let source = repository.write_named("old.sav", &original).unwrap();
    resume_player_file(
        &repository,
        &source,
        &mut assets,
        &mut fixture_owner(),
        &MainRng::new(1),
        advance,
        verify,
    );
}

#[test]
fn offline_profile_checks_the_saved_digest_before_rebuilding_terrain() {
    use crate::rules::personal_rules::{MatchCheatProfile, PersonalRules};
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::sim::snapshot::migration::migrate_named;
    use crate::sim::snapshot::player_restore::rules_after_loads;

    crate::test_fixture::on_game_stack(|| {
        let directory = TestDirectory::new("profile-terrain");
        let mut assets = theater_assets(&directory);
        let original = migrate_named(fixture("v0.4.0"), "fixture").unwrap();
        let mut snapshot = GameSnapshot::load_with_resources(&original).unwrap();
        let view = snapshot.take_local_view().unwrap();
        let donor = snapshot.take_scenario_resources().unwrap();
        let sim = snapshot.into_simulation_for_test();
        let player = sim.session().current_house().unwrap();
        let seat = sim
            .houses()
            .order()
            .iter()
            .position(|&id| id == player)
            .unwrap();
        let profile = MatchCheatProfile::approve(
            seat.try_into().unwrap(),
            sim.interner().resolve(player).to_owned(),
            2,
            0,
            1,
        )
        .unwrap();
        let mut owner = fixture_owner();
        owner.use_personal_rules(PersonalRules::default().with_match_cheat(profile.clone()));
        let (mut fresh, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        // A type first discovered in the map gets its occupation list on load.
        owner
            .find_or_allocate_map_terrain_type("MAPTREE", &mut fresh)
            .unwrap()
            .unwrap();
        let rules = rules_after_loads(&owner, &fresh, 0, &assets, "TEMPERATE").unwrap();
        assert!(
            !rules
                .terrain_object_type_case_insensitive("MAPTREE")
                .unwrap()
                .has_occupy_list()
        );
        let hash = rules.simulation_config_hash();
        let resources = SimResources::new(rules);
        let saved = SavedScenarioResourcesRef::capture(
            &resources,
            owner.saved_scenario_rules().unwrap(),
            owner.fixed_art().content_hash(),
            donor.terrain().clone(),
            donor.map().clone(),
        );
        let bytes = GameSnapshot::save_validated_with_presentation(
            &sim,
            donor.map().map_hash(),
            hash,
            "With map terrain",
            123,
            &[],
            &[],
            None,
            None,
            Some(&view),
            Some(&saved),
        )
        .unwrap();
        let mut load = |bytes: &[u8]| {
            assets.prepare_saved_load(|assets| {
                StagedPlayerSave::load(bytes, SimDrivers::NONE)?.prepare_world(
                    None,
                    &MainRng::new(1),
                    &owner,
                    &TileVariantSelectorCache::default(),
                    assets,
                )
            })
        };
        let mut old = GameSnapshot::load_with_resources(&bytes).unwrap();
        let convert = |snapshot: &GameSnapshot| {
            let previous = snapshot
                .serialize_previous_for_test(0xA26B_8549, &[])
                .unwrap()
                .unwrap();
            migrate_named(previous, "Converted terrain").unwrap()
        };
        for input in [bytes, convert(&old)] {
            let loaded = load(&input).expect("an approved profile survives terrain binding");
            let rules = &loaded.resources.rules;
            assert_eq!(rules.match_cheat(), Some(&profile));
            assert!(
                rules
                    .terrain_object_type_case_insensitive("MAPTREE")
                    .unwrap()
                    .has_occupy_list()
            );
            assert_ne!(rules.simulation_config_hash(), hash);
        }
        old.rules_hash ^= 1;
        assert!(matches!(
            load(&convert(&old)),
            Err(PlayerSavePrepareError::Snapshot(SnapshotError::RulesMismatch { found, .. }))
                if found == old.rules_hash
        ));
    });
}

#[test]
fn old_and_new_silo_saves_load_and_match_fresh_replay_rules() {
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;
    use crate::sim::snapshot::player_restore::rules_after_loads;

    crate::test_fixture::on_game_stack(|| {
        let directory = TestDirectory::new("silo-launch-save");
        let mut assets = theater_assets(&directory);
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(
                "[General]\nNukeTakeOff=COMPATGLOW\n[Animations]\n0=FIRST\n1=ELECTRO\n2=COMPATGLOW\n\
                 [VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=4\n",
            ),
            None,
            IniFile::from_str("[COMPATGLOW]\n"),
            Default::default(),
            Default::default(),
        )
        .unwrap();
        owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap();
        let processed = owner.saved_scenario_rules().unwrap();
        let original =
            crate::sim::snapshot::migration::migrate_named(fixture("v0.4.0"), "fixture").unwrap();
        let mut snapshot = GameSnapshot::load_with_resources(&original).unwrap();
        let view = snapshot.take_local_view().unwrap();
        let donor = snapshot.take_scenario_resources().unwrap();
        let sim = snapshot.into_simulation_for_test();
        let mut older = None;
        for bound in [false, true] {
            let mut rules = owner.project_saved_scenario_rules(processed).unwrap();
            bind_rules_art_metadata(&mut rules, owner.fixed_art(), &assets, "tem", "TEMPERATE");
            // The previous writer knew the launch animation's name but
            // never requested it when binding the scenario's artwork.
            let name = rules.general.nuke_take_off.clone();
            assert_eq!(name, "COMPATGLOW");
            if !bound {
                rules.general.nuke_take_off.clear();
            }
            bind_rules_asset_closure(
                &mut rules,
                &[],
                &[],
                &assets,
                "tem",
                "TEMPERATE",
                TerrainAssetLoadPhase::Fresh,
            )
            .unwrap();
            rules.general.nuke_take_off = name;
            assert_eq!(
                rules.art().scheduler_anim_types().contains("COMPATGLOW"),
                bound
            );
            let hash = rules.simulation_config_hash();
            // Verify the incoming digest before the load updates image
            // history. The resumed world must then agree with replay.
            let incoming = rules_after_loads(&owner, &rules, 0, &assets, "TEMPERATE").unwrap();
            assert_eq!(incoming.simulation_config_hash(), hash);
            // Playback starts from the fresh scenario, even when the
            // recording began by resuming a save from an older build.
            let playback = bound.then(|| {
                rules_after_loads(&owner, &rules, 1, &assets, "TEMPERATE")
                    .unwrap()
                    .simulation_config_hash()
            });
            let resources = SimResources::new(rules);
            let saved = SavedScenarioResourcesRef::capture(
                &resources,
                processed,
                owner.fixed_art().content_hash(),
                donor.terrain().clone(),
                donor.map().clone(),
            );
            let mut load = |digest| {
                let bytes = GameSnapshot::save_validated_with_presentation(
                    &sim,
                    donor.map().map_hash(),
                    digest,
                    "Silo launch",
                    123,
                    &[],
                    &[],
                    None,
                    None,
                    Some(&view),
                    Some(&saved),
                )
                .unwrap();
                assets.prepare_saved_load(|assets| {
                    StagedPlayerSave::load(&bytes, SimDrivers::NONE)?.prepare_world(
                        None,
                        &MainRng::new(1),
                        &owner,
                        &TileVariantSelectorCache::default(),
                        assets,
                    )
                })
            };
            let loaded = load(hash).unwrap();
            let restored = &loaded.resources.rules;
            assert!(restored.art().scheduler_anim_types().contains("COMPATGLOW"));
            let resumed = restored.simulation_config_hash();
            if let Some((old, resumed_old)) = older {
                let expected = playback.unwrap();
                assert_eq!(resumed_old, expected);
                assert_eq!(resumed, expected);
                assert_ne!(hash, old);
                // An ordinary single-player load keeps the retained processed
                // rules even when the recorded digest differs.
                let loaded_old = load(old).expect("ordinary load accepts a different digest");
                assert_eq!(loaded_old.resources.rules.simulation_config_hash(), resumed);
                assert!(
                    loaded_old
                        .resources
                        .rules
                        .art()
                        .scheduler_anim_types()
                        .contains("COMPATGLOW")
                );
            }
            older = Some((hash, resumed));
        }
    });
}

#[test]
fn ra2_save_with_unbound_impact_hash_restores_the_current_animation() {
    crate::test_fixture::on_game_stack(|| {
        // The pre-fix RA2 writer used the same empty construction receipt as YR.
        crate::util::ra2_launch::set_override(false);
        let directory = TestDirectory::new("ra2-constructor-save");
        directory.write(
            "temperat.ini",
            b"[TileSet0000]\nFileName=clear\nTilesInSet=1\n",
        );
        let mut assets = theater_assets(&directory);
        let initial = IniFile::from_str(
            "[VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=4\n[Animations]\n0=COMPATGLOW\n",
        );
        let art = IniFile::from_str("[COMPATGLOW]\n; no native ART keys\n");
        let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
            initial,
            None,
            art,
            Default::default(),
            Default::default(),
        )
        .unwrap();
        owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap();
        crate::util::ra2_launch::set_override(true);
        let mut rules = owner
            .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
            .unwrap();
        assert!(rules.ra2());
        bind_rules_art_metadata(&mut rules, owner.fixed_art(), &assets, "tem", "TEMPERATE");
        bind_rules_asset_closure(
            &mut rules,
            &["COMPATGLOW".into()],
            &[],
            &assets,
            "tem",
            "TEMPERATE",
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Saved,
        )
        .unwrap();
        assert_eq!(
            rules.art().anim_runtime_config("COMPATGLOW").unwrap().end,
            0
        );
        let old_hash = rules.simulation_config_hash();

        // Borrow the authored map, world and UI state from a frozen player save.
        // Save the RA2 rules and their old digest in this writer's current layout.
        let original =
            crate::sim::snapshot::migration::migrate_named(fixture("v0.4.0"), "fixture").unwrap();
        let mut snapshot = GameSnapshot::load_with_resources(&original).unwrap();
        let player_view = snapshot.take_local_view().unwrap();
        let donor = snapshot.take_scenario_resources().unwrap();
        let sim = snapshot.into_simulation_for_test();
        let resources = SimResources::new(rules);
        let saved = SavedScenarioResourcesRef::capture(
            &resources,
            owner.saved_scenario_rules().unwrap(),
            owner.fixed_art().content_hash(),
            donor.terrain().clone(),
            donor.map().clone(),
        );
        let mut load = |hash| {
            let bytes = GameSnapshot::save_validated_with_presentation(
                &sim,
                donor.map().map_hash(),
                hash,
                "RA2 impact",
                123,
                &[],
                &[],
                None,
                None,
                Some(&player_view),
                Some(&saved),
            )
            .unwrap();
            assets.prepare_saved_load(|assets| {
                StagedPlayerSave::load(&bytes, SimDrivers::NONE)?.prepare_world(
                    None,
                    &MainRng::new(1),
                    &owner,
                    &TileVariantSelectorCache::default(),
                    assets,
                )
            })
        };
        let loaded = load(old_hash).unwrap();
        let current = &loaded.resources.rules;
        assert_eq!(
            current.art().anim_runtime_config("COMPATGLOW").unwrap().end,
            1
        );
        assert_ne!(old_hash, current.simulation_config_hash());
        let loaded_with_other_digest = load(old_hash ^ 1).expect(
            "an ordinary single-player save loads its retained rules even when the current rules digest differs",
        );
        assert_eq!(
            loaded_with_other_digest
                .resources
                .rules
                .art()
                .anim_runtime_config("COMPATGLOW")
                .unwrap()
                .end,
            1
        );
        crate::util::ra2_launch::clear_override();
    });
}

fn resume_and_save_again(release: &str, layout: u32, mode: ScenarioGameMode) {
    let check_world = |sim: &Simulation| {
        assert!(sim.alpha_shape_slots_for_test().is_empty(), "{release}");
        assert_eq!(sim.session().map_name(), "compat.map", "{release}");
        assert_eq!(sim.session().game_mode(), mode, "{release}");
        let player = sim.session().current_house().expect("fixture has a player");
        assert_eq!(sim.interner().resolve(player), "Americans", "{release}");
        if release.starts_with("brutal-queues-") {
            use crate::sim::production::{PRODUCTION_STEPS, ProductionCategory};

            let owner = sim.interner().get("AIHouse").unwrap();
            let factory = sim
                .production()
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .unwrap();
            let product = factory.object.unwrap();
            assert_eq!(sim.interner().resolve(product.type_id), "APC");
            assert!(
                sim.entities()
                    .status(product.entity_id.unwrap())
                    .unwrap()
                    .in_limbo()
            );
            assert!((1..PRODUCTION_STEPS).contains(&factory.progress));
            assert!((1..900).contains(&sim.houses()[&owner].economy().spent_credits()));
        }
        if release.starts_with("bot-seats-") {
            // A save from before bot seats played the player's economy keeps
            // the computer's for any bot house, and is still a stock session.
            let policy = sim.session().rule_policy();
            assert!(!policy.bot_seat_player_economy(), "{release}");
            assert!(sim.session().has_stock_rule_policy(), "{release}");
        }
        if release == "main-a17a144ca" {
            let (tank_id, tank) = sim
                .entities()
                .iter_sorted()
                .find(|(_, entity)| sim.interner().resolve(entity.type_ref()) == "APC")
                .unwrap();
            let head = tank.temporal().chain_head().expect("the saved erase head");
            let firer = sim.entities().get(head).expect("the saved shooter");
            let status = sim.entities().status(tank_id).unwrap();
            assert!(!status.is_warped_out() && !tank.ai_frozen(status));
            assert_eq!(firer.temporal().warp_target(), Some(tank_id));
            assert_eq!(
                firer.temporal().warp_remaining(),
                Some(if sim.session().tick() == 91 {
                    1000
                } else {
                    992
                })
            );
        }
        if release == "v0.4.9-units" {
            let find = |name| {
                sim.entities()
                    .iter_sorted()
                    .find(|(_, entity)| sim.interner().resolve(entity.type_ref()) == name)
                    .unwrap_or_else(|| panic!("the saved {name}"))
            };
            let owner = |name| sim.interner().resolve(find(name).1.owner());
            // The controller still holds the vehicle it took.
            let (controller, mind) = find("MIND");
            let (victim, held) = find("APC");
            let manager = mind.capture_manager().expect("the saved capture manager");
            assert!(manager.victims_for_test().eq([victim]));
            assert_eq!(held.seldom.mind_control.controller(), Some(controller));
            assert_eq!((owner("APC"), owner("RIG")), ("Americans", "Russians"));
            // The tank keeps its cloak and its Attack order.
            let (tank_id, tank) = find("TANK");
            assert!(sim.entities().cloak(tank_id).is_some());
            assert_eq!(
                sim.entities().attack_target_of(tank_id),
                Some(crate::sim::combat::TargetKind::Entity(find("RIG").0))
            );
        }
    };
    exercise(
        release,
        layout,
        |runtime| {
            check_world(&runtime.simulation);
            assert_eq!(runtime.resources.rules.object("APC").unwrap().image, "APC");
            assert!(!runtime.resources.rules.kratos(), "{release}");
            assert_eq!(runtime.simulation.session().tick(), 91, "{release}");
            assert_eq!(
                runtime.simulation.session().game_options().game_speed,
                1,
                "{release}"
            );
            let commands = runtime.simulation.take_due_commands();
            runtime.advance_frame_for_tooling(&commands, 67).unwrap();
            assert_eq!(
                runtime.simulation.session().game_options().game_speed,
                4,
                "{release}"
            );
        },
        |sim| {
            check_world(sim);
            assert_eq!(sim.session().tick(), 92, "{release}");
            assert_eq!(sim.session().game_options().game_speed, 4, "{release}");
        },
    );
}

#[test]
fn released_animation_sequence_rules_resume_and_save_with_the_current_hash() {
    crate::test_fixture::on_game_stack(|| {
        resume_changed_digest(SEQUENCE_FIXTURE, 0x9BB2_0D64, |rules| {
            assert!(rules.animation_sequence("POST").is_some());
        });
    });
}

#[test]
fn historical_anim_and_overlay_image_rules_resume_and_save_with_the_current_hash() {
    crate::test_fixture::on_game_stack(|| {
        resume_changed_digest(IMAGE_FIXTURE, 0xFD54_FFFF, |rules| {
            assert_eq!(rules.anim_type_name_by_index(0), Some("COMPATGLOW"));
            assert_eq!(rules.overlay_registry().name(0), Some("POST"));
        });
    });
}

fn resume_changed_digest(name: &str, layout: u32, check: impl Fn(&crate::rules::ruleset::RuleSet)) {
    let saved_hash = GameSnapshot::read_metadata(&fixture(name))
        .unwrap()
        .rules_hash;
    exercise(
        name,
        layout,
        |runtime| {
            let rules = &runtime.resources.rules;
            check(rules);
            assert_ne!(saved_hash, rules.simulation_config_hash());
            let commands = runtime.simulation.take_due_commands();
            assert_eq!(commands.len(), 1);
            runtime.advance_frame_for_tooling(&commands, 67).unwrap();
        },
        |sim| {
            assert_eq!(sim.session().tick(), 92);
            assert_eq!(sim.session().game_options().game_speed, 4);
        },
    );
}

// Both historical APC fixtures are Short Games with no base. Keep their house
// out of the defeat pass while running the ticks that exercise its saved units.
fn keep_fixture_apcs_alive(sim: &mut Simulation) {
    assert!(sim.session().game_options().short_game);
    let player = sim.session().current_house().expect("saved APC house");
    let house = sim.houses_mut_for_test().get_mut(&player).unwrap();
    assert_eq!(house.tracking().buildings(), 0);
    house.make_multiplay_passive();
}

#[test]
fn released_alpha_shapes_retain_their_owners_and_purge_only_the_expired_glow() {
    crate::test_fixture::on_game_stack(|| {
        let remaining = |sim: &Simulation| {
            assert_eq!(
                sim.alpha_shape_slots_for_test(),
                [(2, [-31, 44], "COMPATGLOW", false, false)]
            );
        };
        exercise(
            ALPHA_FIXTURE,
            0x9BB2_0D64,
            |runtime| {
                assert_eq!(
                    runtime.simulation.alpha_shape_slots_for_test(),
                    [
                        (1, [29, 44], "COMPATGLOW", true, false),
                        (2, [-31, 44], "COMPATGLOW", false, false),
                    ]
                );
                keep_fixture_apcs_alive(&mut runtime.simulation);
                let commands = runtime.simulation.take_due_commands();
                runtime.advance_frame_for_tooling(&commands, 67).unwrap();
                remaining(&runtime.simulation);
            },
            remaining,
        );
    });
}

#[test]
fn released_transit_reaches_one_exit_and_saves_again() {
    crate::test_fixture::on_game_stack(check_released_transit);
}

fn check_released_transit() {
    let check_exit = |sim: &Simulation| {
        let unit = sim.entities().get(1).expect("saved APC");
        assert!(sim.entities().active_tube(1).is_none());
        assert_eq!((unit.position.rx(), unit.position.ry()), (2, 0));
        let exit = sim.occupancy().get(2, 0).expect("APC occupies the exit");
        assert_eq!(
            exit.iter().filter(|object| object.entity_id == 1).count(),
            1,
            "the exit must contain exactly one membership for the APC"
        );
        assert!(!sim.occupancy().contains_entity(0, 0, 1));
    };
    exercise(
        TUNNEL_FIXTURE,
        0xFD30_A463,
        |runtime| {
            assert!(runtime.simulation.entities().active_tube(1).is_some());
            keep_fixture_apcs_alive(&mut runtime.simulation);
            for _ in 0..400 {
                let commands = runtime.simulation.take_due_commands();
                runtime.advance_frame_for_tooling(&commands, 67).unwrap();
                if runtime.simulation.entities().active_tube(1).is_none() {
                    check_exit(&runtime.simulation);
                    return;
                }
            }
            panic!("saved APC never emerged from the tunnel");
        },
        check_exit,
    );
}

fn resume_player_file(
    repository: &SaveRepository,
    source: &std::path::Path,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
    main: &MainRng,
    advance: impl FnOnce(&mut SimRuntime),
    verify: impl Fn(&Simulation),
) {
    let original = repository.read(source).unwrap();
    let header = GameSnapshot::read_metadata(&original).unwrap();
    let path = if header.is_compatible() {
        source.to_owned()
    } else {
        assert!(
            SaveRepository::can_migrate(&header),
            "{} is unavailable in the load menu",
            source.display()
        );
        let name = " 战役 / 续玩? ";
        let path = repository.migrate_to_slot(source, name, None).unwrap();
        assert_eq!(path.parent(), Some(repository.directory()));
        let filename = path.file_name().unwrap().to_str().unwrap();
        let timestamp = filename
            .strip_prefix(&format!("save_战役 _ 续玩__tick{}_", header.tick))
            .and_then(|name| name.strip_suffix(".bin"))
            .expect("ordinary new save filename");
        assert!(timestamp.parse::<u64>().is_ok());
        assert!(
            repository.read(source).unwrap() == original,
            "source changed during conversion"
        );
        let mut backups = std::fs::read_dir(repository.directory().join("backups")).unwrap();
        let backup = backups.next().unwrap().unwrap().path();
        assert!(backups.next().is_none());
        assert!(
            repository.read(&backup).unwrap() == original,
            "backup differs from source"
        );
        let converted = repository.read(&path).unwrap();
        let converted_header = GameSnapshot::read_header(&converted).unwrap();
        assert_eq!(converted_header.description, name);
        if matches!(
            header.layout,
            0xFD30_A463
                | 0x9BB2_0D64
                | 0xFD54_FFFF
                | 0xCADF_6067
                | 0xD6C7_5D57
                | 0xAFC7_F643
                | 0x82C3_2EA4
                | 0xF612_7DC1
                | 0xE033_4F41
        ) {
            // Both newly saved flags default to false in historical worlds,
            // as the ice timer, cracks, sinking flag, pending dent, limpets and
            // debris sounds read as none. The AutoDeath and PassengerDeletion
            // clocks convert unstarted, so their start frame, -1, inserts 0xFF
            // bytes. The stock `MissingCameo` name is the only non-zero string
            // fill.
            // Every original body byte survives in order, including any
            // animation-listener flag already present in the eb05f451e layout.
            // The manager-store writer drops the six entity caches and appends
            // its table block; those bytes are peeled off before the body
            // comparison so every other historical byte is still audited.
            let original_body = GameSnapshot::read_stored_header(&original).unwrap().1;
            let converted_body =
                &converted[crate::util::save_codec::serialize(&converted_header)
                    .unwrap()
                    .len()..];
            let store_block = GameSnapshot::manager_store_block_len(&converted).unwrap();
            let converted_body = &converted_body[..converted_body.len() - store_block];
            let removed =
                GameSnapshot::removed_manager_cache_spans(&original, header.layout).unwrap();
            let header_len = original.len() - original_body.len();
            let mut surviving = Vec::with_capacity(original_body.len());
            let mut cursor = 0;
            for (start, width) in removed {
                let start = start - header_len;
                surviving.extend_from_slice(&original_body[cursor..start]);
                cursor = start + width;
            }
            surviving.extend_from_slice(&original_body[cursor..]);
            let unstarted: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];
            let vehicle_cap_fifty: &[u8] = &[50, 0, 0, 0];
            let credits_threshold_1500: &[u8] = &[0xDC, 0x05, 0, 0];
            let timer_blink_color_five: &[u8] = &[5, 0, 0, 0];
            let missing_cameo_stock: &[u8] = b"\x0a\x00\x00\x00\x00\x00\x00\x00XXICON.SHP";
            // Two deployment keys default to yes: reverse-on-undeploy and the
            // unit drawer, each a one-byte bincode bool.
            let deploy_anim_yes: &[u8] = &[1];
            // The Phobos parasite read state defaults to `CullingTarget=infantry`.
            let parasite_default: &[u8] = &[0, 0, 8, 0];
            // The Phobos Jumpjet override read state defaults to nine `None`s.
            let jumpjet_default: &[u8] = &[0; 9];
            // The Phobos ForceWeapon selection defaults: thirteen unset (-1)
            // weapon IDs, unset options, and NoAmmoWeapon=-1 with
            // NoAmmoWeapons.IgnoreNeverUse=true.
            let phobos_weapon_selection_default = crate::util::save_codec::serialize(
                &crate::rules::object_type::PhobosWeaponSelection::default(),
            )
            .unwrap();
            // No target yet for the Phobos Gattling rate-down reset (`LastTargetID`).
            let rate_down_no_target: &[u8] = &[0xFF; 4];
            // The Kratos AttachEffect fields default to an empty per-entity
            // state and an empty rules catalog (`Some(catalog)`).
            let ae_state_default = crate::sim::snapshot::migration::KRATOS_AE_STATE_DEFAULT;
            let ae_catalog_default = crate::sim::snapshot::migration::KRATOS_AE_CATALOG_DEFAULT;
            let superweapon_metadata_default =
                crate::sim::snapshot::migration::PHOBOS_SUPER_WEAPON_METADATA_DEFAULT;
            // Each new field reads as zeros, except the audited non-zero
            // constructor fills: an unstarted clock, a Phobos `[CrateRules]`
            // default (`UnitCrateVehicleCap=50`, `FreeMCV.CreditsThreshold=1500`),
            // the stock `MissingCameo=XXICON.SHP` name, the third `[Colors]`
            // entry `TimerBlinkColorScheme=5`, the Phobos rate-down
            // `LastTargetID=0xFFFFFFFF` sentinel, the Kratos AttachEffect
            // defaults (`KratosAeState::default`, `Some(KratosAeCatalog::default)`),
            // or the Phobos superweapon metadata constructor defaults.
            let mut expected = std::collections::BTreeMap::new();
            for (_, fill) in GameSnapshot::inserted_field_fills(&original, header.layout).unwrap() {
                assert!(
                    fill == unstarted
                        || fill == vehicle_cap_fifty
                        || fill == credits_threshold_1500
                        || fill == timer_blink_color_five
                        || fill == missing_cameo_stock
                        || fill == deploy_anim_yes
                        || fill == parasite_default
                        || fill == jumpjet_default
                        || fill == phobos_weapon_selection_default.as_slice()
                        || fill == rate_down_no_target
                        || fill == ae_state_default
                        || fill == ae_catalog_default
                        || fill == superweapon_metadata_default
                        || fill.iter().all(|&byte| byte == 0),
                    "conversion inserted unaudited fill {fill:02X?}"
                );
                for &byte in fill {
                    if byte != 0 {
                        *expected.entry(byte).or_insert(0usize) += 1;
                    }
                }
            }
            let mut source = surviving.iter().copied().peekable();
            for byte in converted_body {
                if source.next_if_eq(byte).is_none() {
                    if *byte == 0 {
                        continue;
                    }
                    let count = expected.get_mut(byte).filter(|count| **count > 0);
                    assert!(
                        count.is_some(),
                        "conversion changed the historical world: inserted {byte:#04X}"
                    );
                    *count.unwrap() -= 1;
                }
            }
            assert!(source.next().is_none(), "conversion truncated the world");
            assert!(
                expected.values().all(|&count| count == 0),
                "conversion did not insert every audited fill"
            );
        }
        assert!(
            repository
                .browser_entries()
                .iter()
                .any(|(row, _)| { row.path == path && row.header.description == name })
        );
        path
    };
    let mut loaded = prepare(repository, &path, assets, owner, main);
    let dummy = SharedCellDummy::fresh();
    let selector = loaded.tile_cache.selector();
    let mut simulation = commit_restored_simulation(loaded.simulation, dummy.clone(), main);
    simulation.bind_tile_variant_selector(selector.clone());
    let template = loaded.resources.terrain_template.as_mut().unwrap();
    template.bind_shared_cell_dummy(dummy);
    template.bind_tile_variant_selector(selector);
    let mut runtime = SimRuntime {
        simulation,
        resources: loaded.resources.into(),
    };
    advance(&mut runtime);
    let sim = &runtime.simulation;
    let terrain = runtime
        .resources
        .terrain_template
        .as_ref()
        .unwrap()
        .capture_user_saved_template(sim.resolved_terrain().unwrap())
        .unwrap();
    let resources = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        &loaded.processed_rules,
        owner.fixed_art().content_hash(),
        terrain,
        loaded.map,
    );
    let bytes = GameSnapshot::save_validated_with_presentation(
        sim,
        header.map_hash,
        runtime.resources.rules.simulation_config_hash(),
        "resumed",
        123,
        &loaded.sinking_waterlines,
        &loaded.anim_intensities,
        loaded.saved_sidebar_order.as_ref(),
        loaded.tactical_view.as_ref(),
        Some(&loaded.local_view),
        Some(&resources),
    )
    .unwrap();
    assert!(GameSnapshot::read_header(&bytes).unwrap().is_compatible());
    let path = repository.write_named("resumed.sav", &bytes).unwrap();
    owner.install_saved_scenario_rules(loaded.processed_rules);
    verify(&prepare(repository, &path, assets, owner, main).simulation);
}

#[path = "release_save_tests/early_columns_tests.rs"]
mod early_columns_tests;

#[path = "release_save_tests/rules_digest_tests.rs"]
mod rules_digest_tests;
