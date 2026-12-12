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
fn profile_changes_between_read_and_replace_survive() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(
        root.join("config.toml"),
        "[paths]\nra2_dir='retail'\nsettings_dir='profile'\n",
    )
    .unwrap();
    let config = GameConfig::load_from(root, &root.join("vera20k")).unwrap();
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
