use super::*;
use crate::ui::main_menu_dialogs::options::ROWS;

fn devices() -> controls::Devices {
    controls::Devices {
        screens: vec![],
        monitors: vec![("".into(), "Auto".into())],
        outputs: vec![("".into(), "Default".into())],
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
        GameConfig::load_from(root, &root.join("vera20k"))
            .unwrap()
            .with_retail_directory(selected.clone())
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
