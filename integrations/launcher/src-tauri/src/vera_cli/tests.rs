use super::*;
use super::config_toml::BUNDLE_CONFIG_BAK;
use super::process::{is_unsupported_probe_lang_error, validate_probe_lang};
use crate::config::EngineSettings;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};


fn sample_skirmish_req() -> SkirmishLaunchRequest {
    SkirmishLaunchRequest {
        vera_bin: "vera20k".into(),
        ra2_dir: "/ra2".into(),
        map_path: "/maps/test.map".into(),
        scenario: "test.map".into(),
        player_name: "Halvor".into(),
        game_mode: 1,
        game_speed: 0,
        offline_cheats: None,
        credits: 10000,
        unit_count: 10,
        tech_level: 10,
        short_game: true,
        superweapons: false,
        mcv_repacks: true,
        bases: true,
        crates: false,
        bridge_destroy: true,
        build_off_ally: false,
        fog_of_war: false,
        multi_engineer: false,
        harvester_truce: false,
        allies_allowed: true,
        mod_folder: None,
        selectable_country_indices: vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        expected_version: None,
        expected_rules_digest: None,
        expected_map_digest: None,
        seats: vec![
            SkirmishSeat {
                name: "Halvor".into(),
                is_ai: false,
                side_index: 0,
                color_index: 2,
                team: 0,
                start: 1,
                ai_difficulty: 1,
            },
            SkirmishSeat {
                name: "VERA AI #1".into(),
                is_ai: true,
                side_index: 5,
                color_index: 1,
                team: 1,
                start: 5,
                ai_difficulty: 0,
            },
        ],
    }
}

#[test]
fn toml_emits_paths_header_and_escapes_windows_backslashes() {
    let toml = build_config_toml(r"C:\Games\Command & Conquer Red Alert II", Some("mo336"));
    assert!(toml.starts_with("[paths]\n"));
    assert!(toml.contains(r#"ra2_dir = "C:\\Games\\Command & Conquer Red Alert II""#));
    assert!(toml.contains(r#"mod = "mo336""#));
}

#[test]
fn vera_seat_writes_the_launcher_extension_without_clamping_to_easy() {
    let mut req = sample_skirmish_req();
    req.seats[1].ai_difficulty = 3;
    let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
    assert!(ini.contains("[HouseHandicaps]\nMulti2=3"));
    req.seats[1].ai_difficulty = 4;
    assert!(build_skirmish_spawn_ini_with_seed(&req, 42).is_err());
}

#[test]
fn skirmish_spawn_ini_emits_required_flags_teams_and_spawns() {
    let req = sample_skirmish_req();
    let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
    assert!(ini.contains("Scenario=spawnmap.ini"));
    assert!(ini.contains("SpecialHouseIsAlly=No"));
    assert!(ini.contains("GameMode=1"));
    assert!(ini.contains("AIPlayers=1"));
    assert!(ini.contains("ShortGame=Yes"));
    assert!(ini.contains("Superweapons=No"));
    assert!(ini.contains("[HouseHandicaps]\nMulti2=0"));
    assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=4"));
    assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1"));
}

#[test]
fn skirmish_spawn_ini_keeps_house_teams_when_midgame_allies_off_and_omits_in_ffa() {
    let mut req = sample_skirmish_req();
    req.allies_allowed = false;
    let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
    assert!(ini.contains("AlliesAllowed=No"));
    assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1"));

    let mut ffa = sample_skirmish_req();
    ffa.game_mode = 2;
    ffa.allies_allowed = true;
    let ffa_ini = build_skirmish_spawn_ini_with_seed(&ffa, 42).unwrap();
    assert!(ffa_ini.contains("GameMode=2"));
    assert!(!ffa_ini.contains("[HouseTeams]"));
}

#[test]
fn skirmish_spawn_ini_resolves_random_countries() {
    let mut req = sample_skirmish_req();
    req.seats[0].side_index = -1;
    req.seats[1].side_index = -1;
    req.selectable_country_indices = vec![3, 7, 9];
    let ini = build_skirmish_spawn_ini_with_seed(&req, 999).unwrap();
    assert!(!ini.contains("Side=-1"));
    assert!(!ini.contains("Multi2=-1"));
    let side_line = ini.lines().find(|l| l.starts_with("Side=")).unwrap();
    let val: u32 = side_line.strip_prefix("Side=").unwrap().parse().unwrap();
    assert!(req.selectable_country_indices.contains(&val));
}

#[test]
fn skirmish_spawn_ini_rejects_all_allied_teams() {
    let mut req = sample_skirmish_req();
    req.seats[0].team = 0;
    req.seats[1].team = 0;
    let err = build_skirmish_spawn_ini_with_seed(&req, 1).unwrap_err();
    assert!(err.contains("same team"));
}

#[test]
fn campaign_spawn_ini_marks_single_player() {
    let ini = build_campaign_spawn_ini(&CampaignLaunchRequest {
        vera_bin: "vera20k".into(),
        ra2_dir: "/ra2".into(),
        scenario: "ALL01UMD.MAP".into(),
        difficulty: 1,
        game_speed: Some(4),
        offline_cheats: Some(true),
        mod_folder: None,
    });
    assert!(ini.contains("Scenario=ALL01UMD.MAP"));
    assert!(ini.contains("IsSinglePlayer=Yes"));
    assert!(ini.contains("DifficultyModeHuman=1"));
    assert!(ini.contains("DifficultyModeComputer=1"));
    assert!(ini.contains("GameSpeed=4"));
    assert!(ini.contains("OfflineCheats=Yes"));
}

#[test]
fn random_map_sed_formats_valid_section() {
    let sed = build_random_map_sed(&RandomMapOptions {
        seed: 4242,
        players: 4,
        size: 2,
        map_type: 1,
        theater: 1,
        fair_starts: true,
        ..Default::default()
    });
    assert!(sed.starts_with("[RandomMap]\n"));
    assert!(sed.contains("Width=2\nHeight=2\n"));
    assert!(sed.contains("NumPlayers=4\n"));
    assert!(sed.contains("Seed=4242\n"));
    assert!(sed.contains("VeraFair=yes\n"));
    assert!(!sed.contains("VeraTechBuildings="));

    let full = build_random_map_sed(&RandomMapOptions {
        seed: 9999,
        players: 30,
        size: 7,
        map_type: 3,
        theater: 0,
        fair_starts: true,
        time: Some(2),
        resources: Some(3),
        water_amount: Some(15),
        ruggedness: Some(30),
        vegetation: Some(40),
        tiberium: Some(75),
        region_size: Some(60),
        accessibility: Some(90),
        tech_buildings: Some(50),
        derelicts: Some(25),
        damage: Some(35),
        civilians: Some(10),
        animals: Some(20),
        wild: Some(45),
    });
    assert!(full.contains("Width=7\nHeight=7\nNumPlayers=30\n"));
    assert!(full.contains("Time=2\nResources=3\n"));
    assert!(full.contains("WaterAmount=15\nRuggedness=30\nVegetation=40\nTiberium=75\nRegionSize=60\nAccessibility=90\n"));
    assert!(full.contains("VeraTechBuildings=50\nVeraDerelicts=25\nVeraDamage=35\nVeraCivilians=10\nVeraAnimals=20\nVeraWild=45\n"));
}

#[test]
fn parse_json_line_extracts_last_json_object() {
    let sample = "some log line\n{\"version\":\"0.4.6:abc\",\"generate_map\":true}\n";
    let v = parse_json_line(sample).unwrap();
    assert_eq!(v["version"], "0.4.6:abc");
    assert_eq!(v["generate_map"], true);
}

#[test]
fn detects_window_ready_lines_in_engine_log() {
    assert!(log_indicates_window_ready(
        "[2026-12-05T11:48:42Z INFO vera20k::app::handler] Initialization complete\n"
    ));
    assert!(log_indicates_window_ready(
        "External launch: match on screen at frame 1\n"
    ));
    assert!(!log_indicates_window_ready(
        "[2026-12-05T11:48:39Z INFO vera20k::app::initialize] Loading archives\n"
    ));
}

#[test]
fn patch_config_toml_preserves_other_sections_and_comments() {
    let orig = "# User settings\n[graphics]\nfullscreen = true\n\n[paths]\n# old path\nra2_dir = \"/old/ra2\"\nmod = \"mo336\"\n\n[gameplay]\nscroll_rate = 5\n";
    let patched = patch_config_toml_ra2_dir(orig, r"C:\Games\RA2");
    assert!(patched.contains("# User settings"));
    assert!(patched.contains("[graphics]\nfullscreen = true"));
    assert!(patched.contains(r#"ra2_dir = "C:\\Games\\RA2""#));
    assert!(patched.contains("mod = \"mo336\""));
    assert!(patched.contains("[gameplay]\nscroll_rate = 5"));
    assert!(!patched.contains("/old/ra2"));

    let no_paths = "[graphics]\nvsync = false\n";
    let appended = patch_config_toml_ra2_dir(no_paths, "/new/ra2");
    assert!(appended.contains("[graphics]\nvsync = false"));
    assert!(appended.contains("[paths]\nra2_dir = \"/new/ra2\""));
}

#[test]
fn build_and_patch_config_toml_with_settings_preserve_ini_and_avoid_duplicates() {
    let settings = EngineSettings {
        extra_animations: false,
        translucent_fog: true,
        high_terrain_building_lift: true,
        pause_on_focus_loss: true,
        input_delay_ticks: 9,
    };
    let built = build_config_toml_with_settings("/games/ra2", Some("mo336"), Some("Halvor"), &settings);
    assert!(built.contains("[paths]\nra2_dir = \"/games/ra2\"\nmod = \"mo336\""));
    assert!(built.contains("extra_animations = false"));
    assert!(built.contains("translucent_fog = true"));
    assert!(built.contains("high_terrain_building_lift = true"));
    assert!(built.contains("input_delay_ticks = 9"));
    assert!(built.contains("pause_on_focus_loss = true"));
    assert!(built.contains("[profile]\nname = \"Halvor\""));

    let existing = "# Keep comment\n[ini]\nprofile = \"custom\"\nrules = \"my.ini\"\n\n[graphics]\nextra_animations = true\n\n[paths]\nra2_dir = \"/old\"\n";
    let patched = patch_config_toml_with_settings(existing, "/new/ra2", Some("Commander"), &settings);
    assert!(patched.contains("# Keep comment"));
    assert!(patched.contains("[ini]\nprofile = \"custom\"\nrules = \"my.ini\""));
    assert!(patched.contains("ra2_dir = \"/new/ra2\""));
    assert!(!patched.contains("ra2_dir = \"/old\""));
    assert_eq!(patched.matches("extra_animations =").count(), 1);
    assert!(patched.contains("extra_animations = false"));
    assert!(patched.contains("translucent_fog = true"));
    assert!(patched.contains("high_terrain_building_lift = true"));
    assert!(patched.contains("[gameplay]\ninput_delay_ticks = 9\npause_on_focus_loss = true"));
    assert!(patched.contains("[profile]\nname = \"Commander\""));
}

#[test]
fn running_engine_atomic_reservation_and_stop_cancellation() {
    let engine = RunningEngine::default();
    assert!(engine.current().is_none());
    assert!(!engine.busy());

    // First reservation succeeds; concurrent reservation fails atomically.
    engine.try_reserve("Skirmish A").unwrap();
    let err = engine.try_reserve("Skirmish B").unwrap_err();
    assert!(err.contains("Skirmish A"));
    // A game still starting is busy, though not yet running.
    assert!(engine.current().is_none());
    assert!(engine.busy());

    // Cancelling reservation frees the slot.
    engine.cancel_reservation();
    assert!(!engine.busy());
    engine.try_reserve("Skirmish B").unwrap();

    let state = EngineRunningState {
        pid: 4242,
        mode: "skirmish".into(),
        label: "Skirmish B".into(),
        run_dir: "/tmp/run".into(),
        started_epoch_ms: 1234,
    };
    engine.activate(state.clone());
    assert_eq!(engine.current().unwrap().pid, 4242);
    assert!(engine.busy());
    assert!(engine.try_reserve("Skirmish C").is_err());

    // Marking stop returns PID and release_and_take_stopped reports true.
    assert_eq!(engine.mark_stop_requested(), Some(4242));
    assert!(engine.release_and_take_stopped(4242));
    assert!(engine.current().is_none());
    assert!(!engine.busy());
    engine.try_reserve("Skirmish C").unwrap();
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl std::ops::Deref for TempDirGuard {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl AsRef<Path> for TempDirGuard {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

fn make_temp_dir(name: &str) -> TempDirGuard {
    let dir = std::env::temp_dir().join(format!(
        "vera20k_launcher_test_{}_{}",
        std::process::id(),
        name
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDirGuard(dir)
}

#[test]
fn recover_orphaned_bundle_config_restores_backup_and_cleans_staged_files() {
    let dir = make_temp_dir("recover_bundle_cfg");
    let orig = "# Original\n[graphics]\nfullscreen = true\n\n[paths]\nra2_dir = \"/orig/ra2\"\n";
    let modified = "[paths]\nra2_dir = \"/temp/ra2\"\n";
    fs::write(dir.join("config.toml"), modified).unwrap();
    fs::write(dir.join(BUNDLE_CONFIG_BAK), orig).unwrap();
    fs::write(dir.join("spawn.ini"), "[Settings]\nScenario=spawnmap.ini\n").unwrap();
    fs::write(dir.join("spawnmap.ini"), "[Basic]\nName=Test\n").unwrap();

    recover_orphaned_bundle_config_in_dir(&dir);

    assert_eq!(fs::read_to_string(dir.join("config.toml")).unwrap(), orig);
    assert!(!dir.join(BUNDLE_CONFIG_BAK).exists());
    assert!(!dir.join("spawn.ini").exists());
    assert!(!dir.join("spawnmap.ini").exists());

    // Calling again with no backup leaves config.toml untouched.
    let updated = "# Newer\n[paths]\nra2_dir = \"/newer/ra2\"\n";
    fs::write(dir.join("config.toml"), updated).unwrap();
    recover_orphaned_bundle_config_in_dir(&dir);
    assert_eq!(fs::read_to_string(dir.join("config.toml")).unwrap(), updated);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prune_old_runs_keeps_matching_prefix_and_leaves_other_dirs_untouched() {
    let root = make_temp_dir("prune_runs");
    for i in 0..7 {
        fs::create_dir_all(root.join(format!("spawn-{i}"))).unwrap();
        std::thread::sleep(Duration::from_millis(15));
    }
    for i in 0..2 {
        fs::create_dir_all(root.join(format!("replay-{i}"))).unwrap();
        std::thread::sleep(Duration::from_millis(15));
    }
    fs::create_dir_all(root.join("custom-dir")).unwrap();

    prune_old_runs(&root, "spawn-", 5);

    // Oldest two (spawn-0, spawn-1) must be removed; newest five (spawn-2..=6) must survive.
    assert!(!root.join("spawn-0").exists());
    assert!(!root.join("spawn-1").exists());
    for i in 2..7 {
        assert!(root.join(format!("spawn-{i}")).is_dir());
    }
    assert!(root.join("replay-0").is_dir());
    assert!(root.join("replay-1").is_dir());
    assert!(root.join("custom-dir").is_dir());

    prune_old_runs(&root, "replay-", 1);
    assert!(!root.join("replay-0").exists());
    assert!(root.join("replay-1").is_dir());
    assert!(root.join("custom-dir").is_dir());
}

#[test]
fn handoff_log_snapshot_ignores_stale_unchanged_log() {
    let now = SystemTime::now();
    let threshold = now.checked_sub(Duration::from_millis(200)).unwrap();
    let older = threshold.checked_sub(Duration::from_secs(2)).unwrap();

    // Identical (mtime, len) even when mtime >= threshold must NOT trigger (rapid relaunch).
    assert!(!is_fresh_log_update(
        Some((now, 100)),
        Some((now, 100)),
        threshold
    ));
    // Updated length with fresh mtime MUST trigger.
    assert!(is_fresh_log_update(
        Some((now, 100)),
        Some((now, 180)),
        threshold
    ));
    // Changed size but stale mtime < threshold must NOT trigger.
    assert!(!is_fresh_log_update(
        Some((older, 100)),
        Some((older, 180)),
        threshold
    ));
    // No prior log, new fresh log MUST trigger.
    assert!(is_fresh_log_update(None, Some((now, 128)), threshold));
    // Missing current log must NOT trigger.
    assert!(!is_fresh_log_update(Some((now, 100)), None, threshold));

    let dir = make_temp_dir("log_snapshot");
    assert!(snapshot_engine_log(&dir).is_none());
    fs::create_dir_all(dir.join("logs")).unwrap();
    fs::write(dir.join("logs").join("ra2.log"), "hello world").unwrap();
    let snap = snapshot_engine_log(&dir).unwrap();
    assert_eq!(snap.1, 11);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn skirmish_spawn_ini_preserves_country_indices_and_expected_digests() {
    let mut req = sample_skirmish_req();
    req.seats = vec![
        SkirmishSeat {
            name: "Halvor".into(),
            is_ai: false,
            side_index: 5, // Libya
            color_index: 0,
            team: 0,
            start: 1,
            ai_difficulty: 1,
        },
        SkirmishSeat {
            name: "AI_Iraq".into(),
            is_ai: true,
            side_index: 6, // Iraq
            color_index: 1,
            team: 1,
            start: 2,
            ai_difficulty: 0,
        },
        SkirmishSeat {
            name: "AI_Cuba".into(),
            is_ai: true,
            side_index: 7, // Cuba
            color_index: 2,
            team: 1,
            start: 3,
            ai_difficulty: 1,
        },
        SkirmishSeat {
            name: "AI_Russia".into(),
            is_ai: true,
            side_index: 8, // Russia
            color_index: 3,
            team: 1,
            start: 4,
            ai_difficulty: 2,
        },
        SkirmishSeat {
            name: "AI_Yuri".into(),
            is_ai: true,
            side_index: 9, // Yuri
            color_index: 4,
            team: 1,
            start: 5,
            ai_difficulty: 0,
        },
    ];
    let valid_sha = "a".repeat(64);
    let valid_map_sha = "b".repeat(64);
    req.expected_version = Some("0.4.6:abc1234".into());
    req.expected_rules_digest = Some(valid_sha.clone());
    req.expected_map_digest = Some(valid_map_sha.clone());

    let ini = build_skirmish_spawn_ini_with_seed(&req, 7).unwrap();
    assert!(ini.contains("SpecialHouseIsAlly=No"));
    assert!(ini.contains("Side=5\n"));
    assert!(ini.contains("Multi2=6\n"));
    assert!(ini.contains("Multi3=7\n"));
    assert!(ini.contains("Multi4=8\n"));
    assert!(ini.contains("Multi5=9\n"));
    assert!(ini.contains("ExpectedVersion=0.4.6:abc1234\n"));
    assert!(ini.contains(&format!("ExpectedRulesDigest={valid_sha}\n")));
    assert!(ini.contains(&format!("ExpectedMapDigest={valid_map_sha}\n")));

    // Short/invalid digests must be omitted.
    req.expected_rules_digest = Some("tooshort".into());
    req.expected_map_digest = Some("not64".into());
    let ini2 = build_skirmish_spawn_ini_with_seed(&req, 7).unwrap();
    assert!(!ini2.contains("ExpectedRulesDigest="));
    assert!(!ini2.contains("ExpectedMapDigest="));
}

#[cfg(unix)]
#[test]
fn query_version_uses_probe_version_and_never_falls_back() {
    use std::os::unix::fs::PermissionsExt;

    let dir = make_temp_dir("query_version_no_fallback");
    let log_file = dir.join("invocations.log");
    let fail_script = dir.join("fake_fail_vera.sh");
    fs::write(
        &fail_script,
        format!("#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n", log_file.display()),
    )
    .unwrap();
    fs::set_permissions(&fail_script, fs::Permissions::from_mode(0o755)).unwrap();

    let err = query_version(fail_script.to_str().unwrap()).unwrap_err();
    assert!(err.contains("--probe --version"));
    let logged = fs::read_to_string(&log_file).unwrap();
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines, vec!["--probe --version"]);

    let ok_script = dir.join("fake_ok_vera.sh");
    fs::write(
        &ok_script,
        "#!/bin/sh\necho '{\"version\":\"0.4.6:abc1234\"}'\n",
    )
    .unwrap();
    fs::set_permissions(&ok_script, fs::Permissions::from_mode(0o755)).unwrap();

    let val = query_version(ok_script.to_str().unwrap()).unwrap();
    assert_eq!(val.version, "0.4.6:abc1234");

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn run_probe_passes_no_mod_or_mod_and_paths() {
    use std::os::unix::fs::PermissionsExt;

    let dir = make_temp_dir("run_probe_args");
    let script = dir.join("fake_probe.sh");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '{\"args\":\"%s\"}\\n' \"$*\"\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let v1 = run_probe(
        script.to_str().unwrap(),
        Some("/fake/ra2"),
        None,
        Some("/fake/a.map"),
    )
    .unwrap();
    let args1 = v1.extra["args"].as_str().unwrap();
    assert!(args1.contains("--probe"));
    assert!(args1.contains("--ra2-dir /fake/ra2"));
    assert!(args1.contains("--no-mod"));
    assert!(args1.contains("--map /fake/a.map"));

    let v2 = run_probe(
        script.to_str().unwrap(),
        Some("/fake/ra2"),
        Some("mo336"),
        None,
    )
    .unwrap();
    let args2 = v2.extra["args"].as_str().unwrap();
    assert!(args2.contains("--mod mo336"));
    assert!(!args2.contains("--no-mod"));

    let v3 = run_probe_with_lang(
        script.to_str().unwrap(),
        Some("/fake/ra2"),
        None,
        None,
        Some("zh-CN"),
    )
    .unwrap();
    let args3 = v3.extra["args"].as_str().unwrap();
    assert!(args3.contains("--lang zh-CN"));

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn run_probe_with_lang_retries_without_lang_on_older_engine() {
    use std::os::unix::fs::PermissionsExt;

    let dir = make_temp_dir("run_probe_lang_fallback");
    let script = dir.join("old_probe.sh");
    fs::write(
        &script,
        "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = \"--lang\" ]; then\n    echo 'Error: unexpected probe argument \"--lang\"; usage: vera20k --probe' >&2\n    exit 1\n  fi\ndone\nprintf '{\"ok\":true,\"args\":\"%s\"}\\n' \"$*\"\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let v = run_probe_with_lang(
        script.to_str().unwrap(),
        Some("/fake/ra2"),
        None,
        None,
        Some("zh-CN"),
    )
    .unwrap();
    assert_eq!(v.extra["ok"], true);
    let args = v.extra["args"].as_str().unwrap();
    assert!(args.contains("--probe"));
    assert!(!args.contains("--lang"));

    // Non-`--lang` failures must fail directly without running a second subprocess.
    let count_file = dir.join("fail_count.txt");
    let fail_script = dir.join("fail_probe.sh");
    fs::write(
        &fail_script,
        format!(
            "#!/bin/sh\necho x >> \"{}\"\necho 'Error: RA2 directory not found' >&2\nexit 1\n",
            count_file.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fail_script, fs::Permissions::from_mode(0o755)).unwrap();
    let err = run_probe_with_lang(
        fail_script.to_str().unwrap(),
        Some("/missing/ra2"),
        None,
        None,
        Some("zh-CN"),
    )
    .unwrap_err();
    assert!(err.contains("RA2 directory not found"), "{err}");
    let lines = fs::read_to_string(&count_file).unwrap();
    assert_eq!(lines.lines().count(), 1);

    // Flag-like or malformed language tags are rejected before spawning.
    for bad in ["--version", "-ra2", "--mod", "--ares", "zh CN", "en;id"] {
        let err = run_probe_with_lang(
            script.to_str().unwrap(),
            Some("/fake/ra2"),
            None,
            None,
            Some(bad),
        )
        .unwrap_err();
        assert!(err.contains("Invalid language tag"), "{bad}: {err}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validate_probe_lang_and_unsupported_error_detection() {
    assert_eq!(validate_probe_lang(None), Ok(None));
    assert_eq!(validate_probe_lang(Some("")), Ok(None));
    assert_eq!(validate_probe_lang(Some("   ")), Ok(None));
    assert_eq!(validate_probe_lang(Some(" zh-CN ")), Ok(Some("zh-CN")));
    assert_eq!(validate_probe_lang(Some("pt_BR")), Ok(Some("pt_BR")));
    let len_32 = "a".repeat(32);
    let len_33 = "a".repeat(33);
    assert_eq!(validate_probe_lang(Some(&len_32)), Ok(Some(len_32.as_str())));
    assert!(validate_probe_lang(Some(&len_33)).is_err());
    for bad in ["--version", "-ra2", "--mod", "--ares", "1en", "zh CN", "en;id"] {
        assert!(validate_probe_lang(Some(bad)).is_err(), "{bad}");
    }
    assert!(is_unsupported_probe_lang_error(
        "Error: unexpected probe argument \"--lang\"; usage: vera20k --probe"
    ));
    assert!(!is_unsupported_probe_lang_error(
        "Error: RA2 directory not found"
    ));
    assert!(!is_unsupported_probe_lang_error(
        "Error: unexpected probe argument \"--room\""
    ));
}

#[test]
fn patch_config_toml_handles_inline_section_comments_and_control_chars() {
    let existing = "\
[paths] # user paths
ra2_dir = \"/old/ra2\"

[graphics] # user graphics comment
translucent_fog = false

[ini] # custom overrides
foo = \"bar\"
";
    let settings = EngineSettings {
        extra_animations: true,
        translucent_fog: true,
        high_terrain_building_lift: false,
        pause_on_focus_loss: true,
        input_delay_ticks: 10,
    };
    let patched =
        patch_config_toml_with_settings(existing, "/new/ra2", Some("Cmdr\nTest"), &settings);
    assert_eq!(patched.matches("[graphics]").count(), 1);
    assert!(patched.contains("translucent_fog = true"));
    assert!(patched.contains("[ini] # custom overrides"));
    assert!(patched.contains("foo = \"bar\""));
    assert!(patched.contains("name = \"Cmdr\\nTest\""));
}

#[test]
fn skirmish_spawn_ini_allows_up_to_120_houses_and_deduplicates_ai_spawns() {
    let mut seats = vec![SkirmishSeat {
        name: "Halvor".to_string(),
        is_ai: false,
        side_index: 0,
        color_index: 2,
        team: 0,
        start: 1,
        ai_difficulty: 1,
    }];
    for i in 0..19 {
        seats.push(SkirmishSeat {
            name: format!("AI {i}"),
            is_ai: true,
            side_index: 1,
            color_index: (i % 30) as u32,
            team: if i < 9 { 0 } else { 1 },
            // Duplicate explicit start 1 (collides with human) and 2 (collides between AIs)
            start: if i < 2 { 1 } else if i < 4 { 2 } else { 0 },
            ai_difficulty: 1,
        });
    }
    let req = SkirmishLaunchRequest {
        vera_bin: "/bin/vera20k".to_string(),
        ra2_dir: "/ra2".to_string(),
        map_path: "/maps/small4p.map".to_string(),
        scenario: "small4p.map".to_string(),
        player_name: "Halvor".to_string(),
        game_mode: 1,
        game_speed: 8,
        offline_cheats: None,
        credits: 100000,
        unit_count: 10,
        tech_level: 10,
        short_game: true,
        superweapons: false,
        mcv_repacks: true,
        bases: true,
        crates: false,
        bridge_destroy: true,
        build_off_ally: false,
        fog_of_war: false,
        multi_engineer: false,
        harvester_truce: false,
        allies_allowed: true,
        mod_folder: None,
        selectable_country_indices: vec![0, 1],
        expected_version: None,
        expected_rules_digest: None,
        expected_map_digest: None,
        seats,
    };
    let ini = build_skirmish_spawn_ini_with_seed(&req, 42).unwrap();
    assert!(ini.contains("AIPlayers=19"));
    assert!(ini.contains("GameSpeed=8"));
    assert!(ini.contains("Credits=100000"));
    assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti4=1\n"));
    let spawn_sec = ini
        .split("[SpawnLocations]")
        .nth(1)
        .unwrap()
        .split("\n\n")
        .next()
        .unwrap();
    assert!(!spawn_sec.contains("Multi2="));
    assert!(!spawn_sec.contains("Multi5="));

    // >120 seats is cleanly rejected
    let mut too_many = req.clone();
    while too_many.seats.len() <= 120 {
        too_many.seats.push(too_many.seats[1].clone());
    }
    assert!(build_skirmish_spawn_ini_with_seed(&too_many, 42).is_err());
}

#[test]
fn patch_config_toml_preserves_inline_value_comments_and_headers() {
    let existing = "\
# Top comment
[paths] # paths header
ra2_dir = \"/old/ra2\" # user path note
mod = \"mo336\" # active mod

[graphics] # graphics header
extra_animations = true # keep flag comment
";
    let settings = EngineSettings {
        extra_animations: false,
        translucent_fog: true,
        high_terrain_building_lift: false,
        pause_on_focus_loss: true,
        input_delay_ticks: 6,
    };
    let patched = patch_config_toml_with_settings(existing, "/new/ra2", Some("Halvor"), &settings);
    assert!(patched.parse::<toml_edit::DocumentMut>().is_ok());
    assert!(patched.contains("[paths] # paths header"));
    assert!(patched.contains("ra2_dir = \"/new/ra2\" # user path note"));
    assert!(patched.contains("mod = \"mo336\" # active mod"));
    assert!(patched.contains("[graphics] # graphics header"));
    assert!(patched.contains("extra_animations = false # keep flag comment"));
}

#[test]
fn patch_config_toml_replaces_multiline_string_cleanly() {
    let existing = "\
[paths]
ra2_dir = \"\"\"
/old/multiline/path
\"\"\"
mod = \"yr\"
";
    let patched = patch_config_toml_ra2_dir(existing, "/clean/ra2");
    let doc = patched
        .parse::<toml_edit::DocumentMut>()
        .expect("patched TOML must remain valid");
    assert_eq!(doc["paths"]["ra2_dir"].as_str(), Some("/clean/ra2"));
    assert_eq!(doc["paths"]["mod"].as_str(), Some("yr"));
    assert!(!patched.contains("/old/multiline/path"));
}

#[test]
fn patch_config_toml_preserves_inline_tables_and_comments() {
    let existing = "\
[paths]
ra2_dir = \"/old\"

[ini]
# inline table preserved intact
overrides = { a = 1, b = \"x\" }
";
    let settings = EngineSettings::default();
    let patched = patch_config_toml_with_settings(existing, "/new", None, &settings);
    assert!(patched.parse::<toml_edit::DocumentMut>().is_ok());
    assert!(patched.contains("# inline table preserved intact"));
    assert!(patched.contains("overrides = { a = 1, b = \"x\" }"));
}

#[test]
fn patch_config_toml_recovers_gracefully_from_corrupt_toml() {
    let corrupt = "[paths\nra2_dir = \"unterminated\n= ???";
    let patched_dir = patch_config_toml_ra2_dir(corrupt, "/fallback/ra2");
    let doc_dir = patched_dir
        .parse::<toml_edit::DocumentMut>()
        .expect("fallback ra2_dir patch must produce valid TOML");
    assert_eq!(doc_dir["paths"]["ra2_dir"].as_str(), Some("/fallback/ra2"));

    let settings = EngineSettings {
        extra_animations: false,
        translucent_fog: true,
        high_terrain_building_lift: true,
        pause_on_focus_loss: false,
        input_delay_ticks: 8,
    };
    let patched_full =
        patch_config_toml_with_settings(corrupt, "/fallback/ra2", Some("Commander"), &settings);
    let doc_full = patched_full
        .parse::<toml_edit::DocumentMut>()
        .expect("fallback full patch must produce valid TOML");
    assert_eq!(doc_full["paths"]["ra2_dir"].as_str(), Some("/fallback/ra2"));
    assert_eq!(doc_full["gameplay"]["input_delay_ticks"].as_integer(), Some(8));
    assert_eq!(doc_full["profile"]["name"].as_str(), Some("Commander"));
}

#[test]
fn patch_config_toml_is_idempotent_when_settings_match() {
    let settings = EngineSettings {
        extra_animations: true,
        translucent_fog: false,
        high_terrain_building_lift: true,
        pause_on_focus_loss: true,
        input_delay_ticks: 7,
    };
    let existing = "\
# Custom comment
[paths]
ra2_dir = '/games/ra2' # literal string kept untouched

[graphics]
extra_animations = true
translucent_fog = false
high_terrain_building_lift = true

[gameplay]
input_delay_ticks = 7
pause_on_focus_loss = true

[profile]
name = \"Halvor\"
";
    let patched = patch_config_toml_with_settings(existing, "/games/ra2", Some("Halvor"), &settings);
    assert_eq!(patched, existing);
}

#[test]
fn typed_ipc_reports_roundtrip_wire_schema_and_preserve_extra_fields() {
    let ver_json = serde_json::json!({
        "version": "0.4.9:deadbeef",
        "build_identity": {
            "package_version": "0.4.9",
            "network_build": "deadbeef",
            "phobos": true,
            "npatch": false,
            "verax": true,
            "target": "aarch64-apple-darwin",
            "commit": "abc123"
        },
        "future_field": "kept"
    });
    let ver: VeraVersionReport = serde_json::from_value(ver_json).unwrap();
    assert_eq!(ver.version, "0.4.9:deadbeef");
    assert_eq!(ver.build_identity.as_ref().unwrap().package_version, "0.4.9");
    let ver_back = serde_json::to_value(&ver).unwrap();
    assert_eq!(ver_back["future_field"], "kept");

    let probe_json = serde_json::json!({
        "version": "0.4.9:deadbeef",
        "build_identity": {
            "package_version": "0.4.9",
            "network_build": "deadbeef",
            "phobos": false,
            "npatch": false,
            "verax": false,
            "target": "aarch64-apple-darwin",
            "commit": null
        },
        "rules_digest": "a".repeat(64),
        "rules_parts": {
            "v": 2,
            "digest": "a".repeat(64),
            "files": [],
            "settings": {},
            "mod_check": null
        },
        "map": null,
        "max_start_waypoints": null,
        "game_modes": [
            { "id": 1, "rules_digest": "b".repeat(64), "offline_rules_digest": "e".repeat(64) },
            { "id": 2, "rules_digest": "f".repeat(64) }
        ],
        "countries": [{ "index": 0, "name": "Americans", "label": "America", "side": null, "selectable": true }],
        "quick_match_maps": [{ "file": "XMP29U2.MAP", "name": "Heck Freezes Over" }],
        "replay_version": 7,
        "generate_map": true,
        "max_offline_houses": 120,
        "shared_starts": true,
        "room": {
            "rules_digest": "c".repeat(64),
            "official_rules_version": "2026.12.1",
            "official_rules_digest": "d".repeat(64)
        },
        "mod": null
    });
    let probe: ProbeReport = serde_json::from_value(probe_json).unwrap();
    assert_eq!(probe.max_offline_houses, Some(120));
    assert_eq!(probe.countries.as_ref().unwrap()[0].side, None);
    assert_eq!(probe.quick_match_maps.as_ref().unwrap()[0].file, "XMP29U2.MAP");
    assert_eq!(probe.room.as_ref().unwrap().official_rules_version, "2026.12.1");
    let probe_back = serde_json::to_value(&probe).unwrap();
    assert_eq!(probe_back["replay_version"], 7);
    assert_eq!(probe_back["game_modes"][0]["offline_rules_digest"], "e".repeat(64));
    assert!(probe_back["game_modes"][1].get("offline_rules_digest").is_none());
    assert!(probe_back["rules_parts"].as_object().unwrap().contains_key("mod_check"));
    assert!(probe_back["rules_parts"]["mod_check"].is_null());

    let mut gen: GeneratedMapResult = serde_json::from_value(serde_json::json!({
        "code": "VR1-ABC",
        "sha256": "e".repeat(64),
        "byte_length": 4096,
        "seed": 42,
        "players": 4
    }))
    .unwrap();
    gen.output_path = "/tmp/random_42.map".to_string();
    gen.filename = "random_42.map".to_string();
    let gen_out = serde_json::to_value(&gen).unwrap();
    assert_eq!(gen_out["byte_length"], 4096);
    assert_eq!(gen_out["outputPath"], "/tmp/random_42.map");
    assert_eq!(gen_out["filename"], "random_42.map");
}
