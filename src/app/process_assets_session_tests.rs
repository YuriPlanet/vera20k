//! Integration tests joining `ProcessAssets` / `MultiplayerShellRuntime`
//! (Leaf) with `MatchSession` (Match).

use crate::app::process_assets::ProcessAssets;
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

#[test]
fn official_online_tank_price_overrides_both_personal_copies_but_maps_can_change_it() {
    use crate::app::frontend::skirmish_session::{
        MultiplayerShellRuntime, skirmish_global_defaults,
    };
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::rules::{
        ini_parser::IniFile, process_owner::NativeScenarioRulesPrefix,
        room_inis::OfficialRuleset,
    };
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let official: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
    let downloaded = fixture["pack"].as_str().unwrap().as_bytes();
    let original = concat!(
        "[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=900\n",
        "[Countries]\n0=Americans\n1=French\n",
        "[Americans]\nName=First official\n[French]\nName=Second official\n",
    )
    .as_bytes();
    let inputs = [
        ("rulesmd.ini", original),
        ("artmd.ini", &b"[TESTTANK]\nVoxel=yes\n"[..]),
        ("aimd.ini", &b"[AI]\nValue=1\n"[..]),
        ("mpbattlemd.ini", &b"[General]\nMaximumCheerRate=12\n"[..]),
    ];
    let launch: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut digests = Vec::new();
    for (host, personal_price, personal_countries) in [(true, 321, 13), (false, 777, 15)] {
        let dir = audio_test_install(if host {
            "official-price-host"
        } else {
            "official-price-guest"
        });
        let mut retail = inputs;
        if !host {
            retail[0].1 = b"[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=444\n";
        }
        std::fs::write(
            dir.path().join("expandmd01.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&retail),
        )
        .unwrap();
        let personal = format!(
            "[General]\nPlayableCountries={personal_countries}\n[Countries]\n0=PersonalOnly\n[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost={personal_price}\n"
        );
        let path = dir
            .path()
            .join(if host { "rulesmd.ini" } else { "my-rules.ini" });
        std::fs::write(&path, &personal).unwrap();
        std::fs::write(dir.path().join("my-art.ini"), "[TESTTANK]\nVoxel=no\n").unwrap();
        std::fs::write(dir.path().join("my-ai.ini"), "[AI]\nValue=8\n").unwrap();
        let assets =
            AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mut assets = if host {
            assets
        } else {
            assets
                .with_ini_roots(&crate::util::ini_roots::IniRootConfig {
                    profile: crate::util::ini_roots::IniProfile::Custom,
                    rules: Some("my-rules.ini".into()),
                    art: Some("my-art.ini".into()),
                    ai: Some("my-ai.ini".into()),
                    ..Default::default()
                })
                .unwrap()
        };
        let npatch = crate::util::npatch_launch::NpatchSetting::On;
        assets.set_npatch_setting(npatch);
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false)
            .with_npatch_setting(npatch);
        let (startup_rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut shell = crate::app::shell_rules::ShellRules::new(startup_rules);
        let mut skirmish = crate::ui::skirmish_shell::SkirmishShellState::default();
        std::fs::write(
            dir.path().join("VERA.INI"),
            "[MultiPlayer]\nSide=PersonalOnly\n",
        )
        .unwrap();
        let mut multiplayer = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(dir.path()),
            None,
            shell.rules(),
            skirmish_global_defaults(&skirmish),
        );
        process.return_from_loading(assets);
        assert_eq!(process.playable_countries(), personal_countries);
        let mut setup: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(launch["launch"].clone()).unwrap();
        setup.humans[0].slot.country =
            crate::skirmish_launch::LaunchCountry::from_country_index(1);
        setup.mode.override_file = "MPBattleMD.ini".into();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(setup, host, None, false)
            .unwrap();
        assert!(session.select_lan_inis(Some(official.manifest())).is_err());
        assert!(!process.official_start_inputs_active(session.room_ini_inputs()));
        session.select_official_ruleset(official.clone()).unwrap();
        assert!(!process.sync_room_inis(session.room_ini_inputs()).unwrap());
        assert!(!process.official_start_inputs_active(session.room_ini_inputs()));
        let local = official
            .local_pack(process.manager().unwrap(), "MPBattleMD.ini")
            .unwrap();
        assert_eq!(local.is_some(), host);
        let pack = local.unwrap_or_else(|| {
            official
                .verify_download(downloaded, "MPBattleMD.ini")
                .unwrap()
        });
        let mut substituted = downloaded.to_vec();
        substituted[12] ^= 1;
        assert!(
            official
                .verify_download(&substituted, "MPBattleMD.ini")
                .is_err()
        );
        session.accept_room_inis(std::sync::Arc::new(pack)).unwrap();
        assert!(!process.official_start_inputs_active(session.room_ini_inputs()));
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        assert!(process.official_start_inputs_active(session.room_ini_inputs()));
        // Start resolves against the allocated HouseTypes before scenario loading.
        process.refresh_room_countries(true, &mut shell, &mut skirmish, &mut multiplayer);
        let mut resolved = multiplayer
            .resolve_network_assignments(session.network_setup().unwrap(), &[])
            .unwrap();
        resolved.humans[0].slot.country =
            crate::skirmish_launch::LaunchCountry::from_country_index(2);
        assert!(matches!(
            multiplayer.validate_network_countries(&resolved),
            Err(crate::app::frontend::skirmish_session::cooperative::CooperativeError::InvalidCountryIndex { index: 2, count: 2 })
        ));
        assert_eq!(
            process.multiplayer_countries().collect::<Vec<_>>(),
            [
                ("Americans", Some("First official")),
                ("French", Some("Second official"))
            ]
        );
        digests.push(
            process
                .multiplayer_match_rules_digest("MPBattleMD.ini", true)
                .unwrap(),
        );
        let price = |process: &mut ProcessAssets, map: &str| {
            let owner = process.native_rules_mut_with_tile_cache().0.unwrap();
            owner.reset_for_network_match().unwrap();
            let rules = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::from_str(map),
                )
                .unwrap();
            let rules = rules.rules();
            rules.cost_of(rules.object("TESTTANK").unwrap(), None)
        };
        assert_eq!(price(&mut process, ""), 900);
        assert_eq!(process.playable_countries(), 9);
        assert_eq!(price(&mut process, "[TESTTANK]\nCost=650\n"), 650);
        let recorded = session.record_room_inis().unwrap().unwrap();
        let saved = serde_json::to_vec(&recorded).unwrap();
        session.leave_network();
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        process.refresh_room_countries(false, &mut shell, &mut skirmish, &mut multiplayer);
        assert_eq!(
            process
                .multiplayer_countries()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            ["PersonalOnly"]
        );
        assert_eq!(price(&mut process, ""), personal_price);
        assert_eq!(process.playable_countries(), personal_countries);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), personal);
        let reopened: crate::rules::room_inis::RecordedRoomRules =
            serde_json::from_slice(&saved).unwrap();
        let mut manager = process.lease_for_loading().unwrap();
        let mut damaged = serde_json::to_value(&recorded).unwrap();
        damaged["zlib_base64"] = serde_json::Value::String("YQ==".into());
        let damaged = serde_json::from_value(damaged).unwrap();
        assert!(process.restore_replay_inis(&mut manager, &damaged).is_err());
        process
            .restore_replay_inis(&mut manager, &reopened)
            .unwrap();
        process.return_from_loading(manager);
        assert_eq!(price(&mut process, ""), 900);
        assert_eq!(process.playable_countries(), 9);
        assert_eq!(price(&mut process, "[TESTTANK]\nCost=650\n"), 650);
        process.clear_room_inis();
        assert_eq!(price(&mut process, ""), personal_price);
        assert_eq!(process.playable_countries(), personal_countries);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), personal);
        assert_eq!(
            process.manager().unwrap().ini_roots().rules(),
            if host { "rulesmd.ini" } else { "my-rules.ini" }
        );
    }
    assert_eq!(digests[0], digests[1]);
}

#[test]
fn official_online_ra2_tank_price_overrides_both_personal_copies_and_rejects_yr_client() {
    use crate::app::frontend::skirmish_session::{
        MultiplayerShellRuntime, skirmish_global_defaults,
    };
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::rules::{
        ini_parser::IniFile,
        process_owner::NativeScenarioRulesPrefix,
        room_inis::{BoundRoomInis, OfficialRuleset},
    };
    use crate::util::{
        base64::base64_encode,
        ini_roots::{IniProfile, IniRootConfig},
        sha256::sha256_hex,
    };

    let original_rules = concat!(
        "[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=900\n",
        "[Countries]\n0=Americans\n1=Russians\n",
        "[Americans]\nName=Official RA2 Allies\n[Russians]\nName=Official RA2 Soviets\n",
    )
    .as_bytes();
    let inputs = [
        ("rules.ini", original_rules),
        ("art.ini", &b"[TESTTANK]\nVoxel=yes\n"[..]),
        ("ai.ini", &b"[AI]\nValue=1\n"[..]),
        ("mpbattle.ini", &b"[MultiplayerDialogSettings]\nAlliesAllowed=yes\n"[..]),
    ];
    let mut files = Vec::new();
    let mut roots = Vec::new();
    for (name, bytes) in inputs {
        files.push(serde_json::json!({
            "name": name,
            "source_sha256": sha256_hex(bytes),
            "byte_length": bytes.len(),
        }));
        roots.push(serde_json::json!({ "file": base64_encode(bytes) }));
    }
    files.push(serde_json::Value::Null);
    roots.push(serde_json::Value::Null);
    let downloaded = format!(
        "{{\"version\":1,\"names\":[\"rules.ini\",\"art.ini\",\"ai.ini\",\"mpbattle.ini\",\"langrule.ini\"],\"roots\":{},\"includes\":{{}},\"mod_rules\":false}}",
        serde_json::to_string(&roots).unwrap()
    )
    .into_bytes();
    let official: OfficialRuleset = serde_json::from_value(serde_json::json!({
        "version": "ra2-1.006-v1",
        "source_sha256": sha256_hex(&downloaded),
        "byte_length": downloaded.len(),
        "files": files,
    }))
    .unwrap();

    let launch: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut digests = Vec::new();
    for (host, personal_price) in [(true, 321), (false, 777)] {
        let dir = audio_test_install(if host {
            "official-ra2-host"
        } else {
            "official-ra2-guest"
        });
        let mut retail = inputs;
        if !host {
            retail[0].1 = b"[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost=444\n";
        }
        let local_mix =
            crate::map::source::test_support::make_new_format_mix_bytes(&retail);
        let ra2_mix = crate::map::source::test_support::make_new_format_mix_bytes(&[(
            "local.mix",
            local_mix.as_slice(),
        )]);
        let _ = std::fs::remove_file(dir.path().join("local.mix"));
        std::fs::write(dir.path().join("ra2.mix"), ra2_mix).unwrap();
        let personal = format!(
            "[Countries]\n0=PersonalRa2\n[VehicleTypes]\n0=TESTTANK\n[TESTTANK]\nCost={personal_price}\n"
        );
        let personal_path = dir.path().join("rules.ini");
        std::fs::write(&personal_path, &personal).unwrap();
        let assets = AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL)
            .unwrap()
            .with_ini_roots(&IniRootConfig {
                profile: IniProfile::Ra2,
                ..Default::default()
            })
            .unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let (startup_rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut shell = crate::app::shell_rules::ShellRules::new(startup_rules);
        let mut skirmish = crate::ui::skirmish_shell::SkirmishShellState::default();
        let mut multiplayer = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(dir.path()),
            None,
            shell.rules(),
            skirmish_global_defaults(&skirmish),
        );
        process.return_from_loading(assets);
        assert!(process.official_online_replaces_loose_file("MPBattle.ini"));
        assert!(process.official_online_replaces_loose_file("rules.ini"));
        assert!(!process.official_online_replaces_loose_file("MPModes.ini"));
        assert!(!process.official_online_replaces_loose_file("expand01.mix"));

        let mut setup: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(launch["launch"].clone()).unwrap();
        setup.humans[0].slot.country =
            crate::skirmish_launch::LaunchCountry::from_country_index(1);
        setup.mode = crate::skirmish_launch::SkirmishLaunchMode::stock_ra2(1).unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(setup, host, None, false)
            .unwrap();
        session.select_official_ruleset(official.clone()).unwrap();
        assert!(!process.sync_room_inis(session.room_ini_inputs()).unwrap());
        let local = official
            .local_pack(process.manager().unwrap(), "MPBattle.ini")
            .unwrap();
        assert_eq!(local.is_some(), host);
        let pack = local.unwrap_or_else(|| {
            official
                .verify_download(&downloaded, "MPBattle.ini")
                .unwrap()
        });
        let mut tampered = downloaded.clone();
        tampered[12] ^= 1;
        assert!(official.verify_download(&tampered, "MPBattle.ini").is_err());

        session.accept_room_inis(std::sync::Arc::new(pack)).unwrap();
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        assert!(process.official_start_inputs_active(session.room_ini_inputs()));
        process.refresh_room_countries(true, &mut shell, &mut skirmish, &mut multiplayer);
        let resolved = multiplayer
            .resolve_network_assignments(session.network_setup().unwrap(), &[])
            .unwrap();
        multiplayer.validate_network_countries(&resolved).unwrap();
        assert_eq!(
            process.multiplayer_countries().collect::<Vec<_>>(),
            [
                ("Americans", Some("Official RA2 Allies")),
                ("Russians", Some("Official RA2 Soviets")),
            ]
        );
        digests.push(
            process
                .multiplayer_match_rules_digest("MPBattle.ini", true)
                .unwrap(),
        );
        let price = |process: &mut ProcessAssets, map: &str| {
            let owner = process.native_rules_mut_with_tile_cache().0.unwrap();
            owner.reset_for_network_match().unwrap();
            let rules = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::from_str(map),
                )
                .unwrap();
            let rules = rules.rules();
            rules.cost_of(rules.object("TESTTANK").unwrap(), None)
        };
        assert_eq!(price(&mut process, ""), 900);
        assert_eq!(price(&mut process, "[TESTTANK]\nCost=650\n"), 650);

        let recorded = session.record_room_inis().unwrap().unwrap();
        session.leave_network();
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        process.refresh_room_countries(false, &mut shell, &mut skirmish, &mut multiplayer);
        assert_eq!(price(&mut process, ""), personal_price);
        assert_eq!(std::fs::read_to_string(&personal_path).unwrap(), personal);

        let mut manager = process.lease_for_loading().unwrap();
        process
            .restore_replay_inis(&mut manager, &recorded)
            .unwrap();
        process.return_from_loading(manager);
        assert_eq!(price(&mut process, ""), 900);
        process.clear_room_inis();
        assert_eq!(price(&mut process, ""), personal_price);
        assert_eq!(process.manager().unwrap().ini_roots().rules(), "rules.ini");
    }
    assert_eq!(digests[0], digests[1]);

    // A YR client must refuse binding an official RA2 ruleset.
    let yr_dir = audio_test_install("official-ra2-yr-refusal");
    let yr_assets =
        AssetManager::with_mod(yr_dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert!(
        BoundRoomInis::bind_for_room(
            &yr_assets,
            &official.manifest(),
            &downloaded,
            "MPBattle.ini",
            true,
        )
        .is_err()
    );
}

#[test]
fn host_inis_two_installations_play_one_room_then_restore_their_own_rules() {
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::rules::{
        ini_parser::IniFile, process_owner::NativeScenarioRulesPrefix, retail_sources,
    };
    let build = |label: &str, value: i32| {
        let installation = audio_test_install(label);
        for (file, contents) in [
            (
                "rulesmd.ini",
                format!(
                    "[General]\nPlayableCountries={value}\n[AudioVisual]\nGravity={value}\n"
                ),
            ),
            ("artmd.ini", format!("[UNIT]\nFrames={value}\n")),
            ("aimd.ini", format!("[AI]\nValue={value}\n")),
            (
                "battle.ini",
                format!("[General]\nMaximumCheerRate={value}\n"),
            ),
        ] {
            std::fs::write(installation.path().join(file), contents).unwrap();
        }
        let assets =
            AssetManager::with_mod(installation.path(), None, MediaArchiveMode::STOCK_DIGITAL)
                .unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        process.initialize_sources_if_needed(&assets).unwrap();
        process.return_from_loading(assets);
        (installation, process)
    };
    let (_host_dir, mut host) = build("room-ini-host", 13);
    let (guest_dir, mut guest) = build("room-ini-guest", 27);
    assert_eq!(guest.playable_countries(), 27);
    let local = guest
        .multiplayer_match_rules_digest("battle.ini", true)
        .unwrap();
    let wanted = host
        .multiplayer_match_rules_digest("battle.ini", true)
        .unwrap();
    assert_ne!(wanted, local);
    let pack = host.host_ini_pack("battle.ini", true).unwrap();
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(fixture["launch"].clone()).unwrap();
    launch.mode.override_file = "battle.ini".into();
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(launch, false, None, false)
        .unwrap();
    session
        .select_lan_inis(Some(pack.manifest.clone()))
        .unwrap();
    assert!(!guest.sync_room_inis(session.room_ini_inputs()).unwrap());
    session.accept_room_inis(pack.clone()).unwrap();
    for process in [&mut host, &mut guest] {
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        assert_eq!(process.playable_countries(), 13);
        let assets = process.manager().unwrap();
        let ai =
            retail_sources::select_ai_ini(assets, retail_sources::AiFile::GameFolder).unwrap();
        assert_eq!(ai.section("AI").unwrap().get_for_test("Value"), Some("13"));
        let mode = retail_sources::select_mode_ini(assets, Some("battle.ini"))
            .unwrap()
            .unwrap();
        assert_eq!(
            process
                .multiplayer_match_rules_digest("battle.ini", true)
                .unwrap(),
            wanted
        );
        let owner = process.native_rules_mut_with_tile_cache().0.unwrap();
        assert_eq!(
            owner
                .fixed_art()
                .section("UNIT")
                .unwrap()
                .get_for_test("Frames"),
            Some("13")
        );
        owner.reset_for_network_match().unwrap();
        let result = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(Some(&mode)),
                &IniFile::empty(),
            )
            .unwrap();
        assert_eq!(result.rules().general.gravity, 13);
        assert_eq!(result.rules().general.maximum_cheer_rate(), 13);
    }
    let mut corrupt = pack.bytes.to_vec();
    corrupt[0] ^= 1;
    assert!(
        guest
            .install_room_inis(&pack.manifest, &corrupt, "battle.ini")
            .is_err()
    );
    let mut different = pack.manifest.clone();
    different.source_sha256 = "cd".repeat(32);
    session.select_lan_inis(Some(different)).unwrap();
    assert!(session.verified_room_inis().is_none());
    assert!(session.accept_room_inis(pack.clone()).is_err());
    assert!(!guest.sync_room_inis(session.room_ini_inputs()).unwrap());
    session
        .select_lan_inis(Some(pack.manifest.clone()))
        .unwrap();
    session.accept_room_inis(pack.clone()).unwrap();
    assert!(guest.sync_room_inis(session.room_ini_inputs()).unwrap());
    session.leave_network();
    assert!(guest.sync_room_inis(session.room_ini_inputs()).unwrap());
    assert_eq!(guest.playable_countries(), 27);
    assert_eq!(
        guest
            .multiplayer_match_rules_digest("battle.ini", true)
            .unwrap(),
        local
    );
    assert!(
        std::fs::read_to_string(guest_dir.path().join("rulesmd.ini"))
            .unwrap()
            .contains("Gravity=27")
    );
}


/// RA2 Mode's network rooms seat their computers on no team, as its
/// skirmish shell does (game.exe's lobbies have no Team lists), where
/// Yuri's Revenge's Battle puts them on Team D (`0x005D5DD0`): a
/// computer the LAN profile restores and one the host adds.
#[test]
fn ra2_mode_network_computers_start_on_no_team() {
    use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
    use crate::app::match_runtime::session::{
        MatchSession, NetworkReturnContext, NetworkRowKind,
    };
    use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
    use crate::rules::ini_parser::IniFile;
    use crate::skirmish_launch::{AiDifficulty, LaunchTeam, SkirmishLaunchOptions};
    use crate::skirmish_modes::SkirmishGameMode;

    let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
        SkirmishScenarioRecord::concrete_from_ini(
            0,
            SkirmishScenarioSource::Synthetic,
            "test.mmx",
            &IniFile::from_str("[Basic]\nGameMode=standard\n"),
        ),
    ]);
    let mode = SkirmishGameMode {
        class: crate::skirmish_modes::MpModeClass::Battle,
        id: 1,
        ui_name_key: "GUI:Battle".to_string(),
        tooltip_key: "STT:ModeBattle".to_string(),
        override_file: "MPBattleMD.ini".to_string(),
        map_filter: "standard".to_string(),
        random_maps_allowed: true,
        allies_allowed: true,
        must_ally: false,
        client_teams: Default::default(),
        wonline_tournament_allowed: true,
        wonline_clan_tournament_allowed: true,
    };
    for (ra2, team) in [(false, LaunchTeam::Team(3)), (true, LaunchTeam::None)] {
        crate::util::ra2_launch::set_override(ra2);
        let mut owner = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"[LAN]\nSlot01=4,-2,1\n");
        let (launch, _) = owner
            .new_network_setup(
                crate::app::frontend::skirmish_session::SetupProfile::Lan,
                false,
                &catalog,
                &[mode.clone()],
                SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                false,
                Default::default(),
            )
            .unwrap();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, None, false)
            .unwrap();
        session
            .set_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Easy))
            .unwrap();
        let opponents = session.network_setup().unwrap().opponents.clone();
        crate::util::ra2_launch::clear_override();
        let rows: Vec<_> = opponents
            .iter()
            .map(|ai| (ai.raw_slot_index, ai.team))
            .collect();
        assert_eq!(rows, [(1, team), (2, team)], "RA2 Mode {ra2}");
    }
}

/// Exercises the `ShellRules` (Leaf) + `SimHost` (Match) seam end-to-end:
/// on main-menu network pages the shell's rules answer while a finished world
/// is still installed on `SimHost`; elsewhere the installed world's rules
/// answer, falling back to shell rules when no world is installed.
#[test]
fn active_rules_answers_shell_rules_on_network_pages_with_installed_sim_host() {
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::shell_route::ShellRoute;
    use crate::app::shell_rules::{RulesSource, ShellRules, active_rules};
    use crate::app::GameScreen;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{runtime::SimRuntime, world::Simulation};
    use std::ptr;

    let shell = ShellRules::new(Some(
        RuleSet::from_ini(&IniFile::from_str("")).expect("empty rules"),
    ));
    let shell_rules = shell.rules().expect("shell rules");
    let answer = |route: ShellRoute, screen: GameScreen, host: &SimHost| -> *const RuleSet {
        active_rules(RulesSource::of(route, &screen), &shell, host.rules()).expect("rules answer")
    };
    let mut host = SimHost::new(vera20k_core::sim_drivers());
    host.install(Some(SimRuntime::from_simulation(Simulation::new())));
    let world_rules = host.rules().expect("installed world rules");
    assert!(!ptr::eq(world_rules, shell_rules));
    let lan_lobby = answer(ShellRoute::LanLobby, GameScreen::MainMenu, &host);
    assert!(ptr::eq(lan_lobby, shell_rules));
    let skirmish = answer(ShellRoute::Skirmish, GameScreen::MainMenu, &host);
    assert!(ptr::eq(skirmish, world_rules));
    let in_game = answer(ShellRoute::NetworkSetup, GameScreen::InGame, &host);
    assert!(ptr::eq(in_game, world_rules));
    let empty = answer(
        ShellRoute::Skirmish,
        GameScreen::MainMenu,
        &SimHost::new(vera20k_core::sim_drivers()),
    );
    assert!(ptr::eq(empty, shell_rules));
}
