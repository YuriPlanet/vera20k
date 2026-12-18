use super::*;
use crate::ui::main_menu_dialogs::options::ROWS;

fn devices() -> controls::Devices {
    controls::Devices {
        screens: vec![],
        monitors: vec![("".into(), "Auto".into())],
        outputs: vec![("".into(), "Default".into())],
        copilots: vec!["autoplay_copilot.wasm".into()],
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
            format!("[VERA]\nOriginalAI={value}\n[Audio]\nScoreVolume=0.3\n"),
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
    assert!(profile.original_ai());
    let changes = BTreeMap::from([("Score".into(), json!(60))]);
    let (after, _) = controls::edit(&profile, &changes, &devices()).unwrap();
    assert!(changes_rules(None, &after));
    assert!(!changes_rules(Some(&profile), &after));
    let imported = read(&patch_options(&profile, &after, &legacy));
    assert!(imported.original_ai());
    assert_eq!(imported.score_volume(), 0.6);

    fs::write(
        root.join("custom/VERA.INI"),
        "[Paths]\nGameDir=../previous\n",
    )
    .unwrap();
    let custom = load("SettingsDir=custom\n");
    assert_eq!(custom.paths.legacy_settings_dir(), root.join("custom"));
    assert!(!read(&profile_file::legacy_snapshot(&custom.paths).unwrap()).original_ai());
}

#[test]
fn first_launcher_edit_previews_the_same_profile_that_apply_imports() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let game = root.join("game");
    fs::create_dir(&game).unwrap();
    fs::write(game.join("RA2MD.INI"),b"[VERA]\nOriginalAI=yes\n[Paths]\nGameDir=wrong\n[Audio]\nScoreVolume=0.3\n[MultiPlayer]\nHandle=Jos\xe9\n").unwrap();
    fs::write(game.join("KeyboardMD.ini"), b"[Hotkey]\nStopObject=88\n").unwrap();
    let setup = b"[Paths]\nGameDir=game\nImportSettings=yes\n[VERA]\nInputDelayTicks=2\n";
    let path = root.join("VERA.INI");
    fs::write(&path, setup).unwrap();
    let config = GameConfig::load_in(root, &game).unwrap();
    let (original, existing) = profile_file::options_snapshot(&config.paths, true).unwrap();
    assert!(!existing);
    assert_eq!(fs::read(&path).unwrap(), setup);
    let before = read(&original);
    assert!(before.original_ai());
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
                json!({"gameSpeed":speed, "difficulty":difficulty, "offlineCheats":false, "originalAi":false})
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
fn original_ai_is_a_skirmish_rule_requiring_a_new_agreement() {
    let before = read(b"[VERA]\nOriginalAI=no\n");
    let changes = BTreeMap::from([("OriginalAi".into(), json!(true))]);
    let (after, _) = controls::edit(&before, &changes, &devices()).unwrap();
    assert!(changes_rules(Some(&before), &after));
    let saved = read(&patch_options(&before, &after, b""));
    assert_eq!(controls::match_defaults(&saved)["originalAi"], true);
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

#[test]
fn music_and_zoom_leave_other_profile_bytes_intact() {
    let bytes=b"; Hello\r\n[Audio]\r\nSoundVolume=0.735000\r\nScoreVolume=0.3\r\n[VERA]\r\nZoom=2\r\n[Other]\r\nUnknown=\xe9\r\n";
    let profile = read(bytes);
    let changes = BTreeMap::from([("Score".into(), json!(60)), ("Zoom".into(), json!("150"))]);
    let (after, _) = controls::edit(&profile, &changes, &devices()).unwrap();
    assert_eq!(patch_options(&profile,&after,bytes),
        b"; Hello\r\n[Audio]\r\nSoundVolume=0.735000\r\nScoreVolume=0.600000\r\n[VERA]\r\nZoom=150\r\n[Other]\r\nUnknown=\xe9\r\n");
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
fn copilot_and_automation_rows_are_hidden_and_ini_values_survive_edits() {
    let bytes = b"[VERA]\nAutomationAllowed=yes\nCopilot=autoplay_copilot.wasm\n";
    let before = read(bytes);
    let dev = devices();
    let (_, rows) = controls::edit(&before, &BTreeMap::new(), &dev).unwrap();
    assert!(
        rows.iter()
            .all(|row| row["id"] != "Copilot" && row["id"] != "AutomationAllowed")
    );
    for (id, value) in [
        ("Copilot", json!("autoplay_copilot.wasm")),
        ("AutomationAllowed", json!(false)),
    ] {
        assert!(
            controls::edit(&before, &BTreeMap::from([(id.into(), value)]), &dev).is_err(),
            "{id} should not be editable via desktop options while hidden"
        );
    }
    let (after, _) =
        controls::edit(&before, &BTreeMap::from([("Score".into(), json!(50))]), &dev).unwrap();
    let saved = read(&patch_options(&before, &after, bytes));
    assert!(saved.automation_allowed());
    assert_eq!(saved.copilot(), "autoplay_copilot.wasm");
}
