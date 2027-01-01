use super::*;
use crate::ui::main_menu_dialogs::options::ROWS;

fn devices() -> controls::Devices {
    controls::Devices {
        screens: vec![],
        monitors: vec![("".into(), "Auto".into())],
        outputs: vec![("".into(), "Default".into())],
        copilots: vec!["autoplay_copilot.wasm".into()],
        other_automation: false,
        max_zoom: crate::ui::main_menu_dialogs::options::Zoom::choices(1920, 1080),
    }
}

fn read(bytes: &[u8]) -> RetailOptionsProfile {
    let ini = IniFile::from_bytes(bytes).unwrap();
    RetailOptionsLoad::from_ini_snapshot(&RetailStartupOptions::default(), Some(&ini))
        .retained_profile
}

#[test]
fn first_volume_save_imports_selected_installation_and_refreshes_rules() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let selected = root.join("selected");
    for (name, value) in [("previous", "no"), ("selected", "yes"), ("custom", "no")] {
        let directory = root.join(name);
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join("RA2MD.INI"),
            format!("[VERA]\nBuildingProductionQueue={value}\n[Audio]\nScoreVolume=0.3\n"),
        )
        .unwrap();
    }
    let load = |profile: &str| {
        fs::write(
            root.join("VERA.INI"),
            format!("[Paths]\nGameDir=previous\n{profile}"),
        )
        .unwrap();
        GameConfig::load_from_with_game(root, &root.join("vera20k"), Some(selected.clone()))
            .unwrap()
    };
    let config = load("");
    let legacy = profile_file::legacy_snapshot(&config.paths).unwrap();
    let profile = read(&legacy);
    assert!(profile.building_production_queue());
    let changes = BTreeMap::from([("Score".into(), json!(60))]);
    let (after, _) = controls::edit(&profile, &changes, &devices()).unwrap();
    assert!(changes_rules(None, &after));
    assert!(!changes_rules(Some(&profile), &after));
    let imported = read(&patch_options(&profile, &after, &legacy));
    assert!(imported.building_production_queue());
    assert_eq!(imported.score_volume(), 0.6);

    fs::write(
        root.join("custom/VERA.INI"),
        "[Paths]\nGameDir=../previous\n",
    )
    .unwrap();
    let custom = load("SettingsDir=custom\n");
    assert_eq!(custom.paths.legacy_settings_dir(), root.join("custom"));
    assert!(!read(&profile_file::legacy_snapshot(&custom.paths).unwrap()).building_production_queue());
}

#[test]
fn first_launcher_edit_previews_the_same_profile_that_apply_imports() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let game = root.join("game");
    fs::create_dir(&game).unwrap();
    fs::write(game.join("RA2MD.INI"),b"[VERA]\nBuildingProductionQueue=yes\n[Paths]\nGameDir=wrong\n[Audio]\nScoreVolume=0.3\n[MultiPlayer]\nHandle=Jos\xe9\n").unwrap();
    fs::write(game.join("KeyboardMD.ini"), b"[Hotkey]\nStopObject=88\n").unwrap();
    let setup = b"[Paths]\nGameDir=game\nImportSettings=yes\n[VERA]\nInputDelayTicks=2\n";
    let path = root.join("VERA.INI");
    fs::write(&path, setup).unwrap();
    let config = GameConfig::load_in(root, &game).unwrap();
    let (original, existing) = profile_file::options_snapshot(&config.paths, true).unwrap();
    assert!(!existing);
    assert_eq!(fs::read(&path).unwrap(), setup);
    let before = read(&original);
    assert!(before.building_production_queue());
    assert_eq!(before.score_volume(), 0.3);
    let changes = BTreeMap::from([("Score".into(), json!(60))]);
    let (after, _) = controls::edit(&before, &changes, &devices()).unwrap();
    let output = patch_options(&before, &after, &original);
    write_profile(&config, &original, &output).unwrap();
    assert_eq!(
        profile_file::options_snapshot(&config.paths, true).unwrap(),
        (output.clone(), true)
    );
    assert!(output.windows(13).any(|s| s == b"StopObject=88"));
    assert!(output.windows(11).any(|s| s == b"Handle=Jos\xe9"));
    let reloaded = GameConfig::load_in(root, &game).unwrap();
    assert_eq!(reloaded.paths.ra2_dir, game);
    assert_eq!(reloaded.gameplay.input_delay_ticks, 2);
    assert_eq!(read(&output).score_volume(), 0.6);
}

#[test]
fn match_defaults_keep_the_campaign_preference_and_use_launch_codes() {
    let dev = devices();
    for (position, speed) in [6, 5, 4, 3, 2, 1, 8, 0].into_iter().enumerate() {
        for difficulty in 0..=2 {
            let changes = BTreeMap::from([
                ("GameSpeed".into(), json!(position)),
                ("Difficulty".into(), json!(difficulty)),
            ]);
            let before = read(b"");
            let (after, _) = controls::edit(&before, &changes, &dev).unwrap();
            let saved = read(&patch_options(&before, &after, b""));
            assert_eq!(
                controls::match_defaults(&saved),
                json!({"gameSpeed":speed, "difficulty":difficulty, "offlineCheats":false})
            );
        }
    }
}

#[test]
fn difficulty_is_a_campaign_default_and_is_absent_from_settings_rows() {
    let before = read(b"[Options]\nDifficulty=2\n");
    let dev = devices();
    let changes = BTreeMap::from([("Score".into(), json!(40))]);
    let (after, rows) = controls::edit(&before, &changes, &dev).unwrap();
    assert!(rows.iter().all(|row| row["id"] != "Difficulty"));
    assert_eq!(controls::match_defaults(&after)["difficulty"], 2);
    for value in [json!(-1), json!(3), json!(1.5), json!(true)] {
        let changes = BTreeMap::from([("Difficulty".into(), value)]);
        assert!(controls::edit(&before, &changes, &dev).is_err());
    }
}

#[test]
fn retired_original_ai_setting_cannot_override_the_selected_opponent() {
    let before = read(b"[VERA]\nOriginalAI=yes\n");
    let defaults = controls::match_defaults(&before);
    assert!(defaults.get("originalAi").is_none());
    assert!(!changes_rules(Some(&before), &read(b"")));
    let changes = BTreeMap::from([("OriginalAi".into(), json!(true))]);
    assert!(controls::edit(&before, &changes, &devices()).is_err());
}

#[test]
fn spawned_match_values_survive_restart_but_never_replace_preferences() {
    let mut profile = read(b"[Options]\nGameSpeed=8\nDifficulty=2\n");
    profile.use_launch_speed(0);
    profile.use_launch_difficulty(0);
    profile.use_launch_cheats(Some(true));
    assert!(profile.skirmish_cheats());
    assert_eq!((profile.game_speed(), profile.difficulty()), (0, 0));
    profile.choose_scroll_rate(5);
    let saved = read(&profile.transform_settings(b""));
    assert!(!saved.skirmish_cheats());
    assert_eq!(
        (saved.game_speed(), saved.difficulty(), saved.scroll_rate()),
        (8, 2, 5)
    );
    profile.choose_game_speed(1);
    profile.choose_difficulty(1);
    let saved = read(&profile.transform_settings(b""));
    assert_eq!((profile.game_speed(), profile.difficulty()), (1, 1));
    assert_eq!((saved.game_speed(), saved.difficulty()), (1, 1));
}

#[test]
fn defaults_query_rejects_profile_writes() {
    let mut req = Request {
        version: 1,
        defaults_only: true,
        ..Default::default()
    };
    assert!(req.validate().is_ok());
    req.revision = Some("old".into());
    req.changes.insert("GameSpeed".into(), json!(2));
    assert!(req.validate().is_err());
}

#[test]
fn game_lock_ends_with_the_session() {
    let directory = tempfile::tempdir().unwrap();
    let lock = hold_game_profile(directory.path()).unwrap();
    let writer = lock_file(directory.path()).unwrap();
    assert!(writer.try_lock().is_err());
    drop(lock);
    writer.try_lock().unwrap();
}

#[test]
fn startup_keys_are_reserved_only_without_modifiers() {
    for key in [27, 32, 46] {
        assert!(keyboard::validate_key(key).is_err());
        assert!(keyboard::validate_key(key | 512).is_ok());
    }
    assert!(keyboard::validate_key(0).is_ok());
}

#[test]
fn profile_changes_between_read_and_replace_survive() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let config = GameConfig::load_in(&root.join("profile"), &root.join("retail")).unwrap();
    let dir = config.paths.settings_dir();
    fs::create_dir_all(dir).unwrap();
    let path = dir.join("vera.ini");
    let original = b"[VERA]\nZoom=100\n";
    let latest = b"[VERA]\nZoom=150\n";
    fs::write(&path, latest).unwrap();
    let error = write_profile(&config, original, b"").unwrap_err();
    assert_eq!(error.to_string(), "PROFILE_CHANGED");
    assert_eq!(fs::read(&path).unwrap(), latest);
    write_profile(&config, latest, original).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn desktop_table_covers_every_supported_row() {
    let profile = read(b"");
    let dev = devices();
    let (_, rows) = controls::edit(&profile, &BTreeMap::new(), &dev).unwrap();
    for row in ROWS {
        assert_eq!(
            rows.iter().filter(|r| r["id"] == row.id).count(),
            usize::from(row.setting.available()),
            "{}",
            row.id
        );
    }
    for row in rows {
        let id = row["id"].as_str().unwrap();
        assert!(!row["label"].as_str().unwrap().is_empty(), "{id}");
        let other = match row["kind"].as_str().unwrap() {
            "toggle" => json!(!row["value"].as_bool().unwrap()),
            "range" => {
                if row["value"] == row["min"] {
                    row["max"].clone()
                } else {
                    row["min"].clone()
                }
            }
            "select" if row["disabled"] != true => {
                let Some(choice) = row["choices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["value"] != row["value"])
                else {
                    continue;
                };
                choice["value"].clone()
            }
            "live" | "select" => continue,
            _ => panic!("Missing editor for {id}"),
        };
        let (after, _) = controls::edit(
            &profile,
            &BTreeMap::from([(id.into(), other.clone())]),
            &dev,
        )
        .unwrap();
        let reloaded = read(&patch_options(&profile, &after, b""));
        let (_, reported) = controls::edit(&reloaded, &BTreeMap::new(), &dev).unwrap();
        assert_eq!(
            reported.iter().find(|r| r["id"] == id).unwrap()["value"],
            other,
            "{id}"
        );
    }
}

/// HD art starts on, but the launcher's row is Off and fixed without a pack,
/// as in the game's own list. Another test may have a pack just now, so this
/// goes by what the row says.
#[test]
fn hd_art_reads_on_only_with_a_pack() {
    let profile = read(b"");
    assert!(profile.hd_art_on());
    let (_, rows) = controls::edit(&profile, &BTreeMap::new(), &devices()).unwrap();
    let row = rows.iter().find(|row| row["id"] == "HdLook").unwrap();
    let pack = row["disabled"] == false;
    assert_eq!(row["value"], pack.to_string());
}

#[test]
fn music_and_zoom_leave_other_profile_bytes_intact() {
    let bytes=b"; Hello\r\n[Audio]\r\nSoundVolume=0.735000\r\nScoreVolume=0.3\r\n[VERA]\r\nZoom=2\r\n[Other]\r\nUnknown=\xe9\r\n";
    let profile = read(bytes);
    let changes = BTreeMap::from([("Score".into(), json!(60)), ("Zoom".into(), json!("150"))]);
    let (after, _) = controls::edit(&profile, &changes, &devices()).unwrap();
    assert_eq!(patch_options(&profile,&after,bytes),
        b"; Hello\r\n[Audio]\r\nSoundVolume=0.735000\r\nScoreVolume=0.600000\r\n[VERA]\r\nZoom=150\r\n[Other]\r\nUnknown=\xe9\r\n");
}

/// The launcher's switch for the experimental features once decided whether
/// a saved mix was played, so changing it must not change the mods.
#[test]
fn the_experimental_switch_changes_no_saved_mods() {
    use crate::ui::main_menu_dialogs::options::LauncherCheckboxId::ExperimentalMaster;
    for (was_on, saved) in [
        (true, "[Paths]\nMod=A\n[MultiMod]\nFollowsMod=yes\n0=A\n1=B\n"),
        (false, "[Paths]\nMod=Solo\n"),
    ] {
        let master = if was_on { "yes" } else { "no" };
        let old = format!(
            "[Paths]\nMod=Solo\n[VERA]\nExperimentalMaster={master}\nMultiModMode=yes\n\
             [MultiMod]\n0=A\n1=B\n"
        );
        let before = read(old.as_bytes());
        assert_eq!(patch_options(&before, &before, old.as_bytes()), old.as_bytes());
        let mut after = before.clone();
        after.tick_box(ExperimentalMaster, !was_on);
        let output = patch_options(&before, &after, old.as_bytes());
        assert_eq!(read(&output).box_ticked(ExperimentalMaster), !was_on);
        // The next save, with the switch as it is now, finds nothing to settle.
        assert_eq!(crate::util::config::settle_mod_order(&output), output);
        let text = String::from_utf8(output).unwrap().replace("\r\n", "\n");
        for line in saved.lines() {
            assert!(text.lines().any(|kept| kept == line), "{line} in {text}");
        }
        assert_eq!(text.contains("[MultiMod]"), was_on, "{text}");
        assert!(!text.contains("MultiModMode"), "{text}");
    }
}

#[test]
fn unexpected_keys_bad_ranges_and_runtime_actions_are_rejected() {
    for (id, value) in [
        ("Account", json!("")),
        ("Score", json!(43)),
        ("VSync", json!(1)),
        ("Zoom", json!("175")),
        ("WheelZoomStep", json!(0)),
        ("WheelZoomStep", json!(21)),
        ("WheelZoomSmoothness", json!(-1)),
        ("WheelZoomSmoothness", json!(11)),
        ("PerformanceStats", json!(true)),
        ("Display", json!("a\nb")),
    ] {
        assert!(
            controls::edit(
                &read(b""),
                &BTreeMap::from([(id.into(), value)]),
                &devices()
            )
            .is_err(),
            "{id}"
        );
    }
}

#[test]
fn copilot_options_only_offer_installed_files_and_relevant_permission() {
    let mut dev = devices();
    let bytes = b"[VERA]\nCopilot=Removed.wasm\n";
    let stale = read(bytes);
    let options = |profile: &RetailOptionsProfile, devices: &controls::Devices| {
        let (_, rows) = controls::edit(profile, &BTreeMap::new(), devices).unwrap();
        rows.into_iter()
            .filter(|row| row["id"] == "Copilot" || row["id"] == "AutomationAllowed")
            .collect::<Vec<_>>()
    };
    let rows = options(&stale, &dev);
    let picker = rows.iter().find(|row| row["id"] == "Copilot").unwrap();
    assert_eq!(picker["value"], "");
    assert_eq!(picker["missingSelection"], true);
    assert_eq!(picker["choices"].as_array().unwrap().len(), 2);
    let missing = BTreeMap::from([("Copilot".to_owned(), json!("Removed.wasm"))]);
    assert!(controls::edit(&stale, &missing, &dev).is_err());
    let off = BTreeMap::from([("Copilot".to_owned(), json!(""))]);
    let (cleared, rows) = controls::edit(&stale, &off, &dev).unwrap();
    let picker = rows.iter().find(|row| row["id"] == "Copilot").unwrap();
    assert_eq!(picker["value"], "");
    assert!(picker.get("missingSelection").is_none());
    assert!(read(&patch_options(&stale, &cleared, bytes)).copilot().is_empty());

    dev.copilots.clear();
    assert!(options(&stale, &dev).is_empty());
    let grant = BTreeMap::from([("AutomationAllowed".to_owned(), json!(true))]);
    assert!(controls::edit(&stale, &grant, &dev).is_err());
    let granted = read(b"[VERA]\nAutomationAllowed=yes\n");
    let rows = options(&granted, &dev);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "AutomationAllowed");
    let revoke = BTreeMap::from([("AutomationAllowed".to_owned(), json!(false))]);
    let (revoked, rows) = controls::edit(&granted, &revoke, &dev).unwrap();
    assert!(!revoked.automation_allowed());
    assert!(rows.iter().all(|row| row["id"] != "AutomationAllowed"));
    dev.other_automation = true;
    let (_, rows) = controls::edit(&granted, &revoke, &dev).unwrap();
    let permission = rows.iter().find(|row| row["id"] == "AutomationAllowed").unwrap();
    assert_eq!(permission["value"], false);
    assert!(controls::edit(&stale, &grant, &dev).unwrap().0.automation_allowed());
}

#[test]
fn copilot_and_automation_rows_edit_apart_and_survive_other_edits() {
    let bytes = b"[VERA]\nAutomationAllowed=yes\nCopilot=autoplay_copilot.wasm\n";
    let before = read(bytes);
    let dev = devices();
    let save = |id: &str, value| {
        let edits = BTreeMap::from([(id.to_owned(), value)]);
        let (after, _) = controls::edit(&before, &edits, &dev).unwrap();
        read(&patch_options(&before, &after, bytes))
    };
    let kept = save("Score", json!(50));
    assert!(kept.automation_allowed());
    assert_eq!(kept.copilot(), "autoplay_copilot.wasm");
    let revoked = save("AutomationAllowed", json!(false));
    assert!(!revoked.automation_allowed());
    assert_eq!(revoked.copilot(), "autoplay_copilot.wasm");
    let off = save("Copilot", json!(""));
    assert!(off.automation_allowed());
    assert!(off.copilot().is_empty());
    let missing = BTreeMap::from([("Copilot".to_owned(), json!("missing.wasm"))]);
    assert!(controls::edit(&before, &missing, &dev).is_err());
}

#[test]
fn ini_only_rows_are_hidden_and_ini_values_survive_edits() {
    let bytes = b"[VERA]\nCommanderFeedback=no\nCustomEndGameBanner=yes\nCustomEndGameScore=yes\nCustomEndGameMovie=yes\n";
    let before = read(bytes);
    let dev = devices();
    let (_, rows) = controls::edit(&before, &BTreeMap::new(), &dev).unwrap();
    for id in [
        "CommanderFeedback",
        "CustomEndGameBanner",
        "CustomEndGameScore",
        "CustomEndGameMovie",
    ] {
        assert!(rows.iter().all(|row| row["id"] != id), "{id}");
    }
    let changes = BTreeMap::from([("Score".into(), json!(50))]);
    let (after, _) = controls::edit(&before, &changes, &dev).unwrap();
    let saved = read(&patch_options(&before, &after, bytes));
    assert!(!saved.commander_feedback());
    assert!(saved.custom_end_game_banner());
    assert!(saved.custom_end_game_score());
    assert!(saved.custom_end_game_movie());
}

#[test]
fn rejected_profile_changed_write_leaves_play_profiles_and_baseline_untouched() {
    use crate::app::persistence::play_profiles::prepare_external_options_edits_for_active_profile;
    use crate::util::play_profiles::{
        CLASSIC_YR_PROFILE_ID, PlayProfile, ProfileBaseline, SettingValue, list_profiles,
        load_baseline, load_exact_profile, save_baseline, save_profile,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let config = GameConfig::load_in(&root.join("profile"), &root.join("retail")).unwrap();
    let dir = config.paths.settings_dir();
    fs::create_dir_all(dir).unwrap();
    let path = profile_file::path(dir);

    // Case 1: Forking a read-only preset (`classic-yr`) must not create a new
    // custom profile or mutate `_baseline.json` when VERA.INI changed externally.
    let original = b"[VERA]\nActiveProfile=classic-yr\nHealthBars=0\n";
    let latest = b"[VERA]\nActiveProfile=classic-yr\nHealthBars=0\nZoom=150\n";
    fs::write(&path, latest).unwrap();
    let initial_baseline = ProfileBaseline {
        vanilla_profile: Some(CLASSIC_YR_PROFILE_ID.into()),
        ..Default::default()
    };
    save_baseline(dir, &initial_baseline).unwrap();

    let before = read(original);
    let mut after = before.clone();
    after.choose_health_bars(crate::ui::main_menu_dialogs::options::HealthBarMode::Always);
    let sync_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before, &after).unwrap();
    let forked_id = sync_plan.forked_active_profile_id().unwrap().to_owned();
    let output = patch_options(&before, &after, original);

    let err = write_profile_with_sync(&config, original, &output, Some(sync_plan)).unwrap_err();
    assert_eq!(err.to_string(), "PROFILE_CHANGED");
    assert_eq!(fs::read(&path).unwrap(), latest);
    assert_eq!(load_baseline(dir), initial_baseline);
    assert!(load_exact_profile(dir, &forked_id).is_none());
    assert_eq!(list_profiles(dir).len(), 2);

    // Case 2: Updating a writable custom profile must not mutate its file on PROFILE_CHANGED.
    let mut custom = PlayProfile::default_profile().duplicate_as("Mine", "mine".into());
    custom.set_setting("HealthBars", SettingValue::Choice("Original".into()));
    save_profile(dir, &custom).unwrap();
    let custom_original = b"[VERA]\nActiveProfile=mine\nHealthBars=0\n";
    let custom_latest = b"[VERA]\nActiveProfile=mine\nHealthBars=0\nZoom=200\n";
    fs::write(&path, custom_latest).unwrap();

    let before_custom = read(custom_original);
    let mut after_custom = before_custom.clone();
    after_custom.choose_health_bars(crate::ui::main_menu_dialogs::options::HealthBarMode::Always);
    let custom_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before_custom, &after_custom)
            .unwrap();
    let custom_output = patch_options(&before_custom, &after_custom, custom_original);
    let err = write_profile_with_sync(&config, custom_original, &custom_output, Some(custom_plan))
        .unwrap_err();
    assert_eq!(err.to_string(), "PROFILE_CHANGED");
    assert_eq!(
        load_exact_profile(dir, "mine")
            .unwrap()
            .settings
            .get("HealthBars"),
        Some(&SettingValue::Choice("Original".into()))
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = root.join("outside-vera.ini");
        fs::write(&outside, custom_original).unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&outside, &path).unwrap();
        let symlink_plan =
            prepare_external_options_edits_for_active_profile(dir, None, &before_custom, &after_custom)
                .unwrap();
        assert!(
            write_profile_with_sync(&config, custom_original, &custom_output, Some(symlink_plan))
                .is_err()
        );
        assert_eq!(fs::read(&outside).unwrap(), custom_original);
        assert_eq!(
            load_exact_profile(dir, "mine")
                .unwrap()
                .settings
                .get("HealthBars"),
            Some(&SettingValue::Choice("Original".into()))
        );
    }
}

#[test]
fn profile_sync_failure_still_saves_vera_ini_without_dangling_active_profile() {
    use crate::app::persistence::play_profiles::prepare_external_options_edits_for_active_profile;
    use crate::ui::main_menu_dialogs::options::HealthBarMode;
    use crate::util::play_profiles::{
        CLASSIC_YR_PROFILE_ID, PlayProfile, SettingValue, load_exact_profile, profile_file_path,
        profiles_dir, save_profile,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let config = GameConfig::load_in(&root.join("profile"), &root.join("retail")).unwrap();
    let dir = config.paths.settings_dir();
    fs::create_dir_all(dir).unwrap();
    let path = profile_file::path(dir);

    // Case 1: Preset fork fails because `PlayProfiles` is blocked by a regular file ->
    // VERA.INI still persists the user's normal edits and preserves the original
    // `ActiveProfile=classic-yr` (never writing a dangling forked id).
    let original = b"[VERA]\nActiveProfile=classic-yr\nHealthBars=0\n";
    fs::write(&path, original).unwrap();
    let before = read(original);
    let mut after = before.clone();
    after.choose_health_bars(HealthBarMode::Always);
    let sync_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before, &after).unwrap();
    let stale_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before, &after).unwrap();
    let forked_id = sync_plan.forked_active_profile_id().unwrap().to_owned();
    let output = patch_options(&before, &after, original);

    let blocking_profiles = profiles_dir(dir);
    fs::write(&blocking_profiles, b"not a directory").unwrap();

    let saved = write_profile_with_sync(&config, original, &output, Some(sync_plan)).unwrap();
    assert_eq!(saved, output);
    assert_eq!(fs::read(&path).unwrap(), saved);
    let reloaded = read(&saved);
    assert_eq!(reloaded.health_bars(), HealthBarMode::Always);
    assert_eq!(reloaded.active_profile_id(), CLASSIC_YR_PROFILE_ID);
    assert_ne!(reloaded.active_profile_id(), forked_id);

    // Case 2: `PROFILE_CHANGED` still fails cleanly even when `PlayProfiles` is blocked.
    let err = write_profile_with_sync(&config, original, &output, Some(stale_plan)).unwrap_err();
    assert_eq!(err.to_string(), "PROFILE_CHANGED");

    // Case 3: Once `PlayProfiles` is writable, the preset fork succeeds and updates
    // both the forked profile file and `ActiveProfile` in the returned/persisted bytes.
    fs::remove_file(&blocking_profiles).unwrap();
    fs::write(&path, original).unwrap();
    let ok_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before, &after).unwrap();
    let ok_saved = write_profile_with_sync(&config, original, &output, Some(ok_plan)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), ok_saved);
    let ok_reloaded = read(&ok_saved);
    assert_eq!(ok_reloaded.health_bars(), HealthBarMode::Always);
    assert_eq!(ok_reloaded.active_profile_id(), forked_id);
    assert_eq!(
        load_exact_profile(dir, &forked_id)
            .unwrap()
            .settings
            .get("HealthBars"),
        Some(&SettingValue::Choice("AllUnits".into()))
    );

    // Case 4: Custom writable profile sync failure (canonical path blocked by a directory)
    // still persists VERA.INI with the original `ActiveProfile` intact.
    let mut custom = PlayProfile::default_profile().duplicate_as("Mine", "mine".into());
    custom.set_setting("HealthBars", SettingValue::Choice("Original".into()));
    save_profile(dir, &custom).unwrap();
    let custom_original = b"[VERA]\nActiveProfile=mine\nHealthBars=0\n";
    fs::write(&path, custom_original).unwrap();
    let before_custom = read(custom_original);
    let mut after_custom = before_custom.clone();
    after_custom.choose_health_bars(HealthBarMode::Always);
    let custom_plan =
        prepare_external_options_edits_for_active_profile(dir, None, &before_custom, &after_custom)
            .unwrap();
    let custom_output = patch_options(&before_custom, &after_custom, custom_original);

    let custom_path = profile_file_path(dir, "mine");
    fs::remove_file(&custom_path).unwrap();
    fs::create_dir(&custom_path).unwrap();

    let custom_saved =
        write_profile_with_sync(&config, custom_original, &custom_output, Some(custom_plan))
            .unwrap();
    assert_eq!(custom_saved, custom_output);
    assert_eq!(fs::read(&path).unwrap(), custom_saved);
    let custom_reloaded = read(&custom_saved);
    assert_eq!(custom_reloaded.health_bars(), HealthBarMode::Always);
    assert_eq!(custom_reloaded.active_profile_id(), "mine");
}
