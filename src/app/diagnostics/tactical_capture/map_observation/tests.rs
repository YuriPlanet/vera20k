use super::*;

#[test]
fn audio_frames_and_immediate_restore_charge_actors_and_both_rng_cursors() {
    let audio = json!({"main_rng_cursor": [0, 103], "scenario_rng_cursor": [0, 103],
        "actors": [{"stable_id": 7, "body_counter": 1, "active": true, "countdown": 2,
            "gattling_stage": 1, "gattling_value": 201}]});
    assert_eq!(sound_state_sample_count(&audio), 3);
    let mut historical = audio.clone();
    let row = historical["actors"][0].as_object_mut().unwrap();
    row.remove("gattling_stage");
    row.remove("gattling_value");
    assert_eq!(sound_state_sample_count(&historical), 3);
    let mut retained_requests = audio.clone();
    retained_requests["coordinate_requests"] = json!([{}, {}]);
    assert_eq!(sound_state_sample_count(&retained_requests), 5);
    for available in [2, 3] {
        let mut frames = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let frame = frames.observe_frame(
            MapFrameObservation {
                completed_steps: 0,
                simulation_tick: 0,
                binary_frame: 0,
                total_simulation_ms: 0,
                actors: vec![],
                houses: vec![],
                missing_actor_ids: vec![],
                terrain: vec![],
                effects: None,
                input: None,
                lasers: None,
                electric_bolts: None,
                radiation_beams: None,
                bombs: None,
                crates: None,
                audio_state: Some(audio.clone()),
            },
            BTreeSet::new(),
        );
        let mut restored = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let segment = restored.observe_load_segment(MapLoadSegment {
            after_step: 6,
            gesture_ordinal: 1,
            before: MapClock {
                simulation_tick: 6,
                binary_frame: 6,
                total_simulation_ms: 132,
            },
            after: MapClock {
                simulation_tick: 4,
                binary_frame: 4,
                total_simulation_ms: 88,
            },
            restored_audio_state: Some(audio.clone()),
        });
        assert_eq!(frame.is_ok(), available == 3);
        assert_eq!(segment.is_ok(), available == 3);
        let accepted = usize::from(available == 3);
        assert_eq!(frames.frames.len(), accepted);
        assert_eq!(restored.load_segments.len(), accepted);
        assert_eq!(
            frames.sample_count,
            MAX_OBSERVATION_SAMPLES - available + accepted * 3
        );
        assert_eq!(restored.sample_count, frames.sample_count);
    }
}

fn example() -> MapCaptureProfile {
    serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.example.json",
    ))
    .unwrap()
}

#[test]
fn dropship_profile_round_trips_only_when_present() {
    let mut ordinary = serde_json::to_value(example()).unwrap();
    assert!(ordinary.get("dropship_loadout").is_none());
    ordinary["schema_version"] = json!(PROFILE_V2);
    ordinary["dropship_loadout"] = json!({"picks": ["E1", "E1", "GGI"]});
    let profile: MapCaptureProfile = serde_json::from_value(ordinary).unwrap();
    profile.validate().unwrap();
    assert_eq!(
        profile.dropship_loadout.as_ref().unwrap().picks,
        ["E1", "E1", "GGI"]
    );
    assert_eq!(
        serde_json::to_value(&profile).unwrap()["dropship_loadout"],
        json!({"picks": ["E1", "E1", "GGI"]})
    );
    let mut invalid = serde_json::to_value(profile).unwrap();
    invalid["dropship_loadout"] = json!({"picks": [], "extra": true});
    assert!(serde_json::from_value::<MapCaptureProfile>(invalid).is_err());
}

#[test]
fn ordinary_capture_admission_uses_canonical_color_and_source_roster() {
    let mut profile = example();
    profile.launch.use_live_house_rows();
    profile.launch.local_slot_mut().color_index = 6;
    profile.validate().unwrap();
    let baseline = profile;
    let mut profile = baseline.clone();
    profile.launch.humans[0].raw_slot_index = Some(2);
    assert!(profile.validate().is_err());
    let mut profile = baseline.clone();
    profile.launch.humans[0].role = crate::skirmish_launch::LaunchHumanRole::Observer;
    assert!(profile.validate().is_err());
    let mut profile = baseline.clone();
    profile.launch.opponents[0].raw_slot_index = 3;
    assert!(profile.validate().is_err());
    let mut profile = baseline;
    let mut remote = profile.launch.humans[0].clone();
    remote.raw_slot_index = Some(2);
    profile.launch.humans.push(remote);
    assert!(profile.validate().is_err());
}

#[test]
fn bomb_and_fire_snapshots_read_retained_owners_without_advancing_state() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{timer::CdTimer, world::Simulation};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIvanTimedDelay=450\n[InfantryTypes]\n0=IVAN\n\
         [VehicleTypes]\n0=HTNK\n[IVAN]\nStrength=125\n[HTNK]\nStrength=400\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let planter = sim
        .spawn_object_at_height("IVAN", "Player", 10, 10, 0, 0, &rules)
        .unwrap();
    let carrier = sim
        .spawn_object_at_height("HTNK", "Computer1", 11, 10, 0, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(17);
    sim.bomb_attach_for_test(planter, Some(carrier), &rules);
    sim.entities_mut_for_test()
        .last_fire_frame_mut_for_test(planter)
        .unwrap()
        .set_for_test(16);
    sim.entities_mut_for_test()
        .body_frame_counter_mut_for_test(planter)
        .unwrap()
        .set_for_test(u32::MAX);
    sim.entities_mut_for_test()
        .rearm_timer_mut_for_test(planter)
        .unwrap()
        .set_for_test(CdTimer::from_raw(16, 50));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = sim.bomb_observation(MAX_OBSERVATION_SAMPLES + 1);
    assert_eq!(snapshot.carriers, vec![carrier]);
    assert_eq!(snapshot.records.len(), 1);
    assert_eq!(snapshot.records[0].carrier_id, carrier);
    assert_eq!(snapshot.records[0].planter_id, Some(planter));
    assert_eq!(snapshot.records[0].planter_house, "Player");
    assert_eq!(snapshot.records[0].start_frame, 17);
    assert_eq!(snapshot.records[0].end_frame, 467);
    assert_eq!(bomb_sample_count(&snapshot), 3);
    assert_eq!(
        fire_observation(sim.entities(), sim.entities().get(planter).unwrap(), 17),
        json!({"last_fire_frame": 16, "body_counter": u32::MAX, "stage_value": 0,
            "rearm": {"start_frame": 16, "duration": 50, "remaining": 49}})
    );
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
    sim.bomb_defuse_for_test(carrier);
    let retired = sim.bomb_observation(MAX_OBSERVATION_SAMPLES + 1);
    assert!(retired.carriers.is_empty());
    assert!(retired.records.is_empty());
}

#[test]
fn bomb_observation_names_a_repeated_planter_by_its_stored_name() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIvanTimedDelay=450\n[InfantryTypes]\n0=IVAN\n\
         [VehicleTypes]\n0=HTNK\n[IVAN]\nStrength=125\n[HTNK]\nStrength=400\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let first = sim.intern("GDI");
    let duplicate = sim.intern("\0HOUSE:1:GDI");
    sim.houses_mut_for_test()
        .register(HouseState::new(first, 0, None, false, 1000, 10));
    let mut second = HouseState::new(duplicate, 0, None, true, 1000, 10);
    second.initialize_scenario_name("GDI");
    sim.houses_mut_for_test().register(second);
    let planter = sim
        .spawn_object_at_height("IVAN", duplicate, 10, 10, 0, 0, &rules)
        .unwrap();
    let carrier = sim
        .spawn_object_at_height("HTNK", "GDI", 11, 10, 0, 0, &rules)
        .unwrap();
    sim.bomb_attach_for_test(planter, Some(carrier), &rules);
    let snapshot = sim.bomb_observation(MAX_OBSERVATION_SAMPLES + 1);
    assert_eq!(snapshot.records.len(), 1);
    assert_eq!(snapshot.records[0].planter_house, "GDI");
    let encoded = serde_json::to_string(&snapshot).unwrap();
    assert!(!encoded.contains("HOUSE:") && !encoded.contains("\\u0000"));
}

#[test]
fn stored_owner_selectors_watch_repeated_scenario_houses() {
    let mut profile = example();
    profile.observe_owners = Some(vec!["GDI".to_owned()]);
    assert!(profile.observes_owner("\0HOUSE:1:GDI", "GDI"));
    assert!(profile.observes_owner("GDI", "GDI"));
    assert!(!profile.observes_owner("\0HOUSE:2:Nod", "Nod"));
    let observation = MapObservation::default();
    assert!(observation.observes_actor(&profile, 1, "\0HOUSE:1:GDI", "GDI", "HTNK"));
    assert!(!observation.observes_actor(&profile, 1, "\0HOUSE:2:Nod", "Nod", "HTNK"));

    let mut exact = example();
    exact.observe_owners = Some(vec!["\0HOUSE:1:GDI".to_owned()]);
    assert!(exact.observes_owner("\0HOUSE:1:GDI", "GDI"));
    assert!(!exact.observes_owner("GDI", "GDI"));
    assert!(!exact.observes_owner("\0HOUSE:2:GDI", "GDI"));
}

#[test]
fn record_map_frame_records_repeated_house_rows_actors_sound_and_house_index() {
    use crate::app::diagnostics::tactical_capture::request::TacticalCaptureRequest;
    use crate::app::diagnostics::tactical_capture::session::{
        TacticalCaptureSession, TacticalMatchView,
    };
    use crate::app::input::state::MatchInputState;
    use crate::app::match_audio::MatchAudioState;
    use crate::app::match_diagnostics::MatchDiagnosticsState;
    use crate::app::match_runtime::session::{MatchSession, SessionMode};
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::match_runtime::startup::MatchStartup;
    use crate::app::presentation::state::{MatchPresentationInit, MatchPresentationState};
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::SimRuntime;
    use crate::sim::world::Simulation;
    use std::ffi::OsString;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HTNK\n[HTNK]\nStrength=400\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let first = sim.intern("GDI");
    let duplicate = sim.intern("\0HOUSE:1:GDI");
    sim.houses_mut_for_test()
        .register(HouseState::new(first, 0, None, true, 1000, 10));
    let mut second = HouseState::new(duplicate, 0, None, true, 1000, 10);
    second.initialize_scenario_name("GDI");
    sim.houses_mut_for_test().register(second);
    let first_unit = sim
        .spawn_object_at_height("HTNK", first, 10, 10, 0, 0, &rules)
        .unwrap();
    let duplicate_unit = sim
        .spawn_object_at_height("HTNK", duplicate, 11, 10, 0, 0, &rules)
        .unwrap();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(duplicate));

    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(SimRuntime::from_simulation(sim)));

    let mut profile: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let object = profile.as_object_mut().unwrap();
    for key in [
        "commands",
        "gestures",
        "cursor_position",
        "observe_tooltips",
        "observe_sidebar_steps",
        "observe_diplomacy",
    ] {
        object.remove(key);
    }
    object.insert("observe_owners".to_owned(), json!(["GDI"]));
    object.insert("observe_types".to_owned(), json!(["HTNK"]));
    object.insert("ticks".to_owned(), json!(1));
    let directory = crate::test_fixture::TestDirectory::new("map-observation-repeated-house");
    directory.write("profile.json", profile.to_string().as_bytes());
    directory.write(
        "contract.json",
        crate::test_fixture::text("src/app/diagnostics/tactical_capture/contract.v2.json")
            .as_bytes(),
    );
    // The capture validator rejects symlink ancestors, including macOS's /var.
    let root = directory.path();
    #[cfg(unix)]
    let root = root.canonicalize().expect("resolve test directory");
    let request = TacticalCaptureRequest::parse_args(vec![
        OsString::from("--tactical-capture"),
        OsString::from("map-observe-v1"),
        OsString::from("--profile"),
        root.join("profile.json").into_os_string(),
        OsString::from("--contract"),
        root.join("contract.json").into_os_string(),
        OsString::from("--output"),
        root.join("out").into_os_string(),
    ])
    .unwrap();
    let mut capture = TacticalCaptureSession::new(request);

    let startup = MatchStartup::default();
    let session = MatchSession::default();
    let input = MatchInputState::new(Default::default());
    let messages = Default::default();
    let match_presentation = MatchPresentationState::new(MatchPresentationInit {
        high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
        sidebar_layout_spec: Default::default(),
        tooltips: Default::default(),
        in_game_options: Default::default(),
        target_lines: Default::default(),
        digital_display_enabled: false,
        show_placement_preview: false,
        #[cfg(feature = "phobos")]
        show_flash_on_selecting: false,
        show_power_plant_enhancer_range: false,
        show_weeds_counter: false,
        type_select_use_ifv_mode: false,
        hide_laser_trail_effects: false,
        priority_deploy_filtering: false,
        superweapon_sidebar_required_significance: 0,
        software_cursor: None,
        ra2_shell_cursor: None,
    });
    let match_audio = MatchAudioState::default();
    let match_diagnostics = MatchDiagnosticsState::default();
    let menus = Default::default();
    let cheat_panel = Default::default();
    let view = TacticalMatchView {
        startup: &startup,
        session: &session,
        session_mode: SessionMode::Campaign,
        sim_runtime: &host,
        input: &input,
        messages: &messages,
        match_presentation: &match_presentation,
        match_audio: &match_audio,
        match_diagnostics: &match_diagnostics,
        menus: &menus,
        live_network: None,
        ui_modules: None,
        cheat_panel: &cheat_panel,
        map_source: None,
        paused: false,
        configured_input_delay_ticks: 0,
        presentation_flags: Default::default(),
    };
    capture.record_map_frame(&view, Some(&rules), None).unwrap();

    let frame = serde_json::to_value(&capture.map_state().unwrap().frames[0]).unwrap();
    let houses = frame["houses"].as_array().unwrap();
    assert_eq!(houses.len(), 2);
    assert_eq!(houses[0]["owner"], "GDI");
    assert_eq!(houses[0]["house_index"], 0);
    assert_eq!(houses[1]["owner"], "GDI");
    assert_eq!(houses[1]["house_index"], 1);
    let actors = frame["actors"].as_array().unwrap();
    assert_eq!(actors.len(), 2);
    assert!(actors.iter().all(|row| row["owner"] == "GDI"));
    let mut ids: Vec<u64> = actors
        .iter()
        .map(|row| row["stable_id"].as_u64().unwrap())
        .collect();
    ids.sort_unstable();
    let mut expected = vec![first_unit, duplicate_unit];
    expected.sort_unstable();
    assert_eq!(ids, expected);
    let sound_actors = frame["audio_state"]["actors"].as_array().unwrap();
    assert_eq!(sound_actors.len(), 2);
    let encoded = frame.to_string();
    assert!(!encoded.contains("HOUSE:") && !encoded.contains("\\u0000"));
}

#[test]
fn building_placement_projection_uses_stored_name_for_repeated_issuer() {
    use crate::sim::house_state::HouseState;
    use crate::sim::houses::Houses;

    let mut input = crate::app::input::state::MatchInputState::new(
        crate::app::input::hotkeys::HotkeyBindings::default(),
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    let first = interner.intern("GDI");
    let duplicate = interner.intern("\0HOUSE:1:GDI");
    let mut houses = Houses::default();
    houses.register(HouseState::new(first, 0, None, true, 1000, 10));
    let mut second = HouseState::new(duplicate, 0, None, true, 1000, 10);
    second.initialize_scenario_name("GDI");
    houses.register(second);
    assert!(input.begin_building_placement("GAPOWR", 20, duplicate));
    let observed = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    let value = serde_json::to_value(observed).unwrap();
    assert_eq!(value["current"]["issuer"], "GDI");
    assert_eq!(interner.resolve(duplicate), "\0HOUSE:1:GDI");
}

#[test]
fn radiation_observer_preserves_composite_progress_geometry_hash_and_rng() {
    use crate::app::presentation::radiation_beams::RadiationBeams;
    use crate::render::surface_line::{SurfaceDraw, SurfaceLineBlend, SurfaceLineViewport};
    use crate::sim::{
        combat::radiation_beam::RadiationBeamBirth, projectile::ProjectileCoord, world::Simulation,
    };
    use crate::util::native_x87::NativeF64Bits;

    let sim = Simulation::new();
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let main = crate::sim::rng::MainRng::new(1).draws();
    let mut beams = RadiationBeams::default();
    beams.create(
        RadiationBeamBirth {
            frame: 7,
            from: ProjectileCoord::new(256, 256, 0),
            to: ProjectileCoord::new(768, 256, 0),
            z_adjust: -32,
            color: [0, 255, 0],
            house: None,
            house_color: crate::sim::combat::radiation_beam::BeamHouseColor::None,
            duration: 15,
            amplitude: NativeF64Bits::from_bits(40.0_f64.to_bits()),
            eruption: false,
        },
        |_, _| [0; 3],
    );
    let initial =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert_eq!(initial["live"][0]["progress"], 0);
    assert!(initial["live"][0]["length_bits"].is_null());
    let viewport = SurfaceLineViewport {
        camera: [0, 0],
        clip: [0, 0, 2048, 2048],
        z_origin_y: 0,
        zoom: 1.0,
    };
    // Actual presentation composites advance this owner without any Logic
    // tick. Numeric/native goldens belong to the renderer's own tests.
    for _ in 0..14 {
        beams.composite(60, viewport, &main, |_| true);
    }
    let draws = beams.draws().to_vec();
    assert!(!draws.is_empty());
    let retained = serde_json::to_value(beams.observation()).unwrap();
    let snapshot =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert_eq!(snapshot["live"][0]["progress"], 14);
    assert_eq!(snapshot["composites"][0]["progress_after"], 14);
    let SurfaceDraw::Line(line) = draws[0] else {
        panic!("expected actual beam line")
    };
    let SurfaceLineBlend::Replace(word) = line.blend else {
        panic!("expected packed beam color")
    };
    assert_eq!(
        snapshot["segments"][0],
        json!({
        "from": line.from, "to": line.to, "z_adjust": line.z_adjust, "rgb565": word})
    );
    assert_eq!(
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap(),
        snapshot
    );
    assert_eq!(serde_json::to_value(beams.observation()).unwrap(), retained);
    assert_eq!(beams.draws(), draws.as_slice());
    beams.composite(60, viewport, &main, |_| true);
    let expired =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert!(expired["live"].as_array().unwrap().is_empty());
    assert_eq!(expired["composites"][0]["progress_before"], 14);
    assert_eq!(expired["composites"][0]["progress_after"], 15);
    assert_eq!(expired["composites"][0]["expired"], true);
    assert!(!expired["segments"].as_array().unwrap().is_empty());
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn cloak_runtime_snapshot_reads_timers_and_membership_without_advancing_state() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;
    use crate::sim::cloak_disguise::CloakTickFacts;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_water_arena(&retail.rules, 0xC10A_0028, 64);
    let sub = sim
        .spawn_object("SUB", "Americans", 24, 24, 64, &retail.rules)
        .unwrap();
    // Exercise a running owner timer without modelling the world admission
    // predicate here. World gameplay tests cover that independent input.
    let mut rng = sim.scenario_rng_mut_for_test().clone();
    sim.entities_mut_for_test()
        .update_cloak(sub, |cloak| {
            cloak.tick(
                CloakTickFacts::new(17, true, true, false, true, 5, 18, 9, false, true, false),
                &mut rng,
            );
        })
        .unwrap();
    *sim.scenario_rng_mut_for_test() = rng;
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let (_, actor_status) = sim.entities().get_with_status(sub).unwrap();
    let cloak = sim.entities().cloak(sub).unwrap();
    let retained = *cloak;
    assert!(actor_status.in_playfield());
    assert_eq!(
        cloak_runtime_observation(cloak, actor_status.in_playfield(), 18),
        json!({"in_playfield": true, "step_delta_i32": 1, "step_speed_i32": 5,
            "step_timer": {"start_frame": 17, "duration": 5, "remaining": 4},
            "recloak_delay": {"start_frame": 0, "duration": 0, "remaining": 0}})
    );
    assert_eq!(*cloak, retained);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn temporal_snapshots_read_public_owners_without_advancing_state() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;
    use crate::sim::{temporal::TemporalState, world::Simulation};

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut sim = Simulation::new();
    let fv = sim
        .spawn_object_at_height("FV", "Player", 10, 10, 0, 0, &retail.rules)
        .unwrap();
    let cleg = sim
        .spawn_object_at_height("CLEG", "Player", 10, 9, 0, 0, &retail.rules)
        .unwrap();
    let other = sim
        .spawn_object_at_height("E1", "Player", 9, 10, 0, 0, &retail.rules)
        .unwrap();
    let victim = sim
        .spawn_object_at_height("HTNK", "Computer1", 11, 10, 0, 0, &retail.rules)
        .unwrap();
    // A diagnostic fixture exercises independent cargo order and the
    // existing target-head fixture, without modelling gunner callbacks.
    let cargo = sim
        .entity_mut_for_test(fv)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap();
    cargo.board_forced_chain(&[(cleg, 1.0)]);
    cargo.board_forced_chain(&[(other, 1.0)]);
    let (victim_entity, victim_status) = sim
        .entities_mut_for_test()
        .get_mut_with_status_for_test(victim)
        .unwrap();
    victim_entity.set_temporal_for_test(victim_status, TemporalState::warped_by_for_test(cleg));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = temporal_observation(sim.entities().get(fv).unwrap());
    assert_eq!(
        snapshot,
        json!({"has_link": false, "warp_target": null, "chain_head": null,
            "inside_transport": null,
            "cargo": {"count": 2, "passengers": [other, cleg]}})
    );
    assert_eq!(temporal_sample_count(&snapshot), 3);
    assert_eq!(temporal_sample_count(&Value::Null), 0);
    assert_eq!(
        temporal_observation(sim.entities().get(cleg).unwrap()),
        json!({"has_link": true, "warp_target": null, "chain_head": null,
            "inside_transport": null, "cargo": null})
    );
    let target = temporal_observation(sim.entities().get(victim).unwrap());
    assert_eq!(target["has_link"], false);
    assert_eq!(target["chain_head"], cleg);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
fn spawn_snapshots_preserve_current_type_and_ordered_pool_without_advancing_state() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{
        combat::{Health, TargetKind},
        game_entity::GameEntity,
        spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState},
        timer::CdTimer,
        world::Simulation,
    };

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CARRIER\n[CARRIER]\nStrength=800\nSpawnsNumber=3\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("Player");
    let carrier_type = sim.intern("CARRIER");
    let hornet_type = sim.intern("HORNET");
    let (entity, _hot) = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        0,
        0,
        owner,
        Health::new(800),
        carrier_type,
        crate::map::entities::EntityCategory::Unit,
        0,
        5,
        true,
    );
    assert_eq!(
        spawn_observation(&sim, &entity, &rules).unwrap(),
        Value::Null
    );
    assert_eq!(spawn_sample_count(&Value::Null), 0);
    let states = [
        SpawnSlotState::ReadyDocked,
        SpawnSlotState::Reloading,
        SpawnSlotState::InFlight,
        SpawnSlotState::KamikazeWait,
        SpawnSlotState::Attacking,
        SpawnSlotState::ComingHome,
        SpawnSlotState::Regenerating,
    ];
    // Supplied consumer priors: type capacity and retained node count are
    // deliberately different, and handles preserve the vector's order.
    let slots = states
        .iter()
        .enumerate()
        .map(|(index, &state)| {
            SpawnSlot::for_test(
                (state != SpawnSlotState::Regenerating).then_some(100 - index as u64),
                state,
                CdTimer::from_raw(-1, index as i32),
                state == SpawnSlotState::KamikazeWait,
            )
        })
        .collect();
    let mut manager = SpawnManagerState::for_test(hornet_type, slots);
    manager.set_rates_for_test(600, 150);
    manager.set_update_timer_for_test(CdTimer::from_raw(i32::MIN, 10));
    manager.set_target(Some(TargetKind::Entity(42)));
    sim.install_spawn_manager_for_test(entity.stable_id(), manager.clone());
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = spawn_observation(&sim, &entity, &rules).unwrap();
    assert_eq!(snapshot["type_spawns_number"], 3);
    assert_eq!(snapshot["spawn_type"], "HORNET");
    assert_eq!(snapshot["mode"], "Idle");
    assert_eq!(snapshot["count_docked"], 2);
    assert_eq!(snapshot["count_alive"], 6);
    assert_eq!(snapshot["regen_rate"], 600);
    assert_eq!(snapshot["reload_rate"], 150);
    assert_eq!(snapshot["current_target"], Value::Null);
    assert_eq!(snapshot["queued_target"], json!({"Entity": 42}));
    assert_eq!(
        snapshot["update_timer"],
        json!({"start_frame": i32::MIN, "duration": 10})
    );
    assert_eq!(
        snapshot["spawn_timer"],
        json!({"start_frame": -1, "duration": 0})
    );
    assert_eq!(snapshot["slots"][0]["child"], 100);
    assert_eq!(snapshot["slots"][1]["child"], 99);
    assert_eq!(snapshot["slots"][6]["child"], Value::Null);
    for (index, state) in states.into_iter().enumerate() {
        assert_eq!(snapshot["slots"][index]["state"], json!(state));
        assert_eq!(
            snapshot["slots"][index]["timer"],
            json!({"start_frame": -1, "duration": index})
        );
        assert_eq!(snapshot["slots"][index]["is_missile"], index == 3);
    }
    assert_eq!(spawn_sample_count(&snapshot), 8);
    assert_eq!(sim.spawn_manager(entity.stable_id()), Some(&manager));
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
fn spawn_snapshots_charge_manager_and_slots_and_commit_only_within_budget() {
    for available in [4, 5] {
        let mut map = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let result = map.observe_frame(
            MapFrameObservation {
                completed_steps: 0,
                simulation_tick: 0,
                binary_frame: 0,
                total_simulation_ms: 0,
                actors: vec![json!({"spawns": {"slots": [{}, {}, {}]}})],
                houses: vec![],
                missing_actor_ids: vec![],
                terrain: vec![],
                effects: None,
                lasers: None,
                electric_bolts: None,
                radiation_beams: None,
                bombs: None,
                crates: None,
                input: None,
                audio_state: None,
            },
            BTreeSet::new(),
        );
        assert_eq!(result.is_ok(), available == 5);
        assert_eq!(map.frames.len(), usize::from(available == 5));
        assert_eq!(
            map.sample_count,
            if available == 5 {
                MAX_OBSERVATION_SAMPLES
            } else {
                MAX_OBSERVATION_SAMPLES - available
            }
        );
    }
}

#[test]
fn wave_snapshot_reads_owner_and_geometry_without_advancing_state() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{projectile::ProjectileCoord, wave::Wave, world::Simulation};
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    let first = ProjectileCoord {
        x: 1024,
        y: 1280,
        z: 0,
    };
    let second = ProjectileCoord {
        x: 2048,
        y: 1280,
        z: 0,
    };
    let wave = Wave::new(0, first, second);
    sim.waves_mut_for_test().spawn(41, wave);
    let mut profile = example();
    profile.schema_version = PROFILE_V2.to_owned();
    profile.observe_waves = Some(true);
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = MapEffectObservation::capture(&sim, &rules, &profile).unwrap();
    assert_eq!(snapshot.sample_count(), 2);
    let rows = snapshot.waves.as_ref().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["stable_id"], 41);
    assert_eq!(rows[0]["in_logic_vector"], false);
    assert_eq!(rows[0]["source_leptons"], json!([1024, 1280, 0]));
    assert_eq!(rows[0]["lifetime"], Wave::DEFAULT_LIFETIME);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
    assert!(sim.register_live_object(41));
    let scheduled = sim.state_hash();
    let snapshot = MapEffectObservation::capture(&sim, &rules, &profile).unwrap();
    assert_eq!(snapshot.waves.unwrap()[0]["in_logic_vector"], true);
    assert_eq!(sim.state_hash(), scheduled);
    assert_eq!(sim.rng_state(), rng);
    profile.observe_waves = None;
    let absent = MapEffectObservation::capture(&sim, &rules, &profile).unwrap();
    assert!(serde_json::to_value(absent).unwrap().get("waves").is_none());
}

#[test]
fn effect_snapshot_reads_filtered_live_owner_without_advancing_state() {
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{
        anim_class::AnimWorldCoord, components::AnimClassSpawnDescriptor, world::Simulation,
    };
    use crate::util::fixed_math::SimFixed;

    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut art =
        ArtRegistry::from_ini(&IniFile::from_str("[TRAIL]\nRate=450\n[OTHER]\nRate=300\n"));
    art.bind_anim_frame_count_for_test("TRAIL", 15);
    art.bind_anim_frame_count_for_test("OTHER", 8);
    rules.replace_art_registry_for_test(art);
    let mut sim = Simulation::new();
    let at = AnimWorldCoord {
        x: 913,
        y: 1237,
        z: -17,
    };
    let mut selected = 0;
    for name in ["TRAIL", "OTHER"] {
        let kind = sim.intern(name);
        let mut descriptor =
            AnimClassSpawnDescriptor::new(kind, 0, 0, SimFixed::ZERO, SimFixed::ZERO, 0);
        descriptor.delay = 1;
        let id = sim.spawn_anim_at_world(&rules, descriptor, at).unwrap();
        if name == "TRAIL" {
            selected = id;
        }
    }
    let mut profile = example();
    profile.schema_version = PROFILE_V2.to_owned();
    profile.observe_projectiles = Some(true);
    profile.observe_anim_types = Some(vec!["trail".into()]);
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = MapEffectObservation::capture(&sim, &rules, &profile).unwrap();
    assert_eq!(snapshot.sample_count(), 2);
    let rows = snapshot.animations.as_ref().unwrap();
    assert!(snapshot.projectiles.as_ref().unwrap().is_empty());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["stable_id"], selected);
    assert_eq!(rows[0]["stored_leptons"], json!([at.x, at.y, at.z]));
    assert_eq!(rows[0]["physical_leptons"], json!([at.x, at.y, at.z]));
    assert_eq!(rows[0]["owner_entity"], Value::Null);
    let live = sim.anims().find(|(id, _)| **id == selected).unwrap().1;
    assert_eq!(
        rows[0]["runtime"],
        serde_json::to_value(live.runtime()).unwrap()
    );
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);

    let mut observation = MapObservation {
        sample_count: MAX_OBSERVATION_SAMPLES - 1,
        ..Default::default()
    };
    assert!(
        observation
            .observe_frame(
                MapFrameObservation {
                    completed_steps: 0,
                    simulation_tick: 0,
                    binary_frame: 0,
                    total_simulation_ms: 0,
                    actors: vec![],
                    houses: vec![],
                    missing_actor_ids: vec![],
                    terrain: vec![],
                    effects: Some(snapshot),
                    input: None,
                    lasers: None,
                    electric_bolts: None,
                    radiation_beams: None,
                    bombs: None,
                    crates: None,
                    audio_state: None,
                },
                BTreeSet::new()
            )
            .is_err()
    );
    assert_eq!(observation.sample_count, MAX_OBSERVATION_SAMPLES - 1);
    assert!(observation.frames.is_empty());
}

#[test]
fn building_placement_projection_reads_actual_issuer_and_independent_saved_target() {
    // Observer serialization inputs only; these are not native placement
    // goldens or a replacement for a production loader witness.
    let mut input = crate::app::input::state::MatchInputState::new(
        crate::app::input::hotkeys::HotkeyBindings::default(),
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    let houses = crate::sim::houses::Houses::default();
    interner.intern("UnrelatedFirstEntry");
    let issuer = interner.intern("ActualIssuer");
    let empty = json!({
        "current": null, "saved_retry": null,
        "current_preview_present": false, "saved_preview_present": false
    });
    let observed = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    assert_eq!(observed.sample_count(), 1);
    assert_eq!(serde_json::to_value(observed).unwrap(), empty);

    assert!(input.begin_building_placement("GAPOWR", 20, issuer));
    input.submit_building_placement(
        None,
        Some(crate::sim::production::ProductionCategory::Building),
    );
    assert!(input.begin_building_placement("GAPILL", 40, issuer));
    let observed = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    assert_eq!(observed.sample_count(), 3);
    let expected = json!({
        "current": {"type_id": "GAPILL", "product_id": 40, "issuer": "ActualIssuer"},
        "saved_retry": {"type_id": "GAPOWR", "product_id": 20, "issuer": "ActualIssuer"},
        "current_preview_present": false, "saved_preview_present": false
    });
    assert_eq!(serde_json::to_value(observed).unwrap(), expected);
    assert_eq!(
        serde_json::to_value(MapBuildingPlacementObservation::capture(
            &input, &interner, &houses
        ))
        .unwrap(),
        expected,
        "observing does not consume the saved retry"
    );

    input.set_building_placement_preview(Some(crate::sim::production::BuildingPlacementPreview {
        rx: 106,
        ry: 34,
        width: 1,
        height: 1,
        valid: false,
        in_build_area: true,
        foundation_visible: true,
        reason: Some(crate::sim::production::BuildingPlacementError::BlockedTerrain),
        cells: vec![crate::sim::production::BuildingPlacementCell {
            coord: (106, 34),
            valid: false,
            level: -128,
            slope: 1,
        }],
        wall_autofill_cells: vec![],
    }));
    let observed = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    assert_eq!(
        observed.sample_count(),
        5,
        "preview and cell consume bounded observation samples"
    );
    let value = serde_json::to_value(observed).unwrap();
    assert_eq!(
        value["current_preview"]["cells"],
        json!([{ "coord": [106,34], "valid": false, "level": -128, "slope": 1 }])
    );
    assert_eq!(value["current_preview"]["in_build_area"], true);
    assert_eq!(value["current_preview"]["foundation_visible"], true);
    assert!(
        input.building_placement_preview().is_some(),
        "observation retains the actual preview"
    );
    input.clear_building_placement_preview();

    input.building_placement_pointer_expired(40);
    let orphan = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    assert_eq!(orphan.current.as_ref().unwrap().product_id, None);
    assert_eq!(orphan.current.as_ref().unwrap().type_id, "GAPILL");
    assert_eq!(orphan.saved_retry.as_ref().unwrap().product_id, Some(20));

    input.reset_targeting_for_new_world();
    let reset = MapBuildingPlacementObservation::capture(&input, &interner, &houses);
    assert_eq!(reset.sample_count(), 1);
    assert_eq!(serde_json::to_value(reset).unwrap(), empty);
}

#[test]
fn selection_scope_projection_and_hud_rows_serialize_and_charge_samples() {
    let mut scope = crate::app::types::TypeSelectInputState::default();
    let navigation =
        crate::app::input::dispatch::selection_navigation::CategoryNavigation::default();
    assert_eq!(
        serde_json::to_value(MapSelectionScopeObservation::capture(&scope, &navigation)).unwrap(),
        json!({"mode": "ordinary", "across_map": false, "last_outcome_key": null,
            "retained_navigation": [], "health_category": -1, "veterancy_category": -1})
    );
    scope.finish_tap(crate::app::types::TypeSelectOutcome::Map, true);
    let mut observed_scope = MapSelectionScopeObservation::capture(&scope, &navigation);
    // The sample limit counts every retained entry, including duplicates
    // that native733160 erases one at a time.
    observed_scope.retained_navigation = vec![7, 9, 7];
    let input = MapInputObservation {
        selected_ids: vec![7, 9],
        selection_pending: true,
        target_line_remaining: 0,
        target_line_active: false,
        planning_active: false,
        planning_paths: Vec::new(),
        local_input: Some(MapLocalInputObservation {
            camera_top_left: [0.0, 0.0],
            camera_zoom: 1.0,
            follow_target: None,
            repair_mode: false,
            sell_mode: false,
            targeting: None,
            building_placement: None,
            main_rng_cursor: [0, 103],
            selection_voice_enabled: true,
            selection_voice_requests: vec![MapSelectionVoiceRequest {
                speaker_id: 7,
                sound_id: "SelectVoice".into(),
            }],
            selection_scope: observed_scope,
            hud_messages: vec![
                "Units selected across SCREEN.".into(),
                "Units selected across MAP.".into(),
            ],
        }),
    };
    assert_eq!(
        input.sample_count(),
        9,
        "two selections, one voice, one scope, three retained entries and two HUD rows"
    );
    let observed = serde_json::to_value(&input).unwrap();
    assert!(observed["local_input"].get("building_placement").is_none());
    assert_eq!(
        observed["local_input"]["selection_scope"],
        json!({"mode": "type", "across_map": true, "last_outcome_key": "MSG:SelAcrossMap",
            "retained_navigation": [7, 9, 7], "health_category": -1, "veterancy_category": -1})
    );
    assert_eq!(
        observed["local_input"]["hud_messages"],
        json!([
            "Units selected across SCREEN.",
            "Units selected across MAP."
        ])
    );
    assert_eq!(
        scope.selection_scope_view(),
        ("type", true, Some("MSG:SelAcrossMap")),
        "read-only observation preserves the shared owner"
    );
}

#[test]
fn effect_step_whitelist_preserves_selected_boundaries_and_rejects_bad_schedules() {
    let mut profile = example();
    profile.schema_version = PROFILE_V2.to_owned();
    profile.ticks = 3;
    profile.observe_electric_bolts = Some(true);
    profile.validate().unwrap();
    assert!((0..=3).all(|step| profile.observes_electric_step(step)));
    profile.observe_electric_bolt_steps = Some(vec![0, 2]);
    profile.validate().unwrap();
    assert!(profile.observes_electric_step(0));
    assert!(!profile.observes_electric_step(1));
    assert!(profile.observes_electric_step(2));
    assert!(!profile.observes_electric_step(3));
    for steps in [vec![], vec![0, 0], vec![2, 1], vec![4]] {
        profile.observe_electric_bolt_steps = Some(steps);
        assert!(profile.validate().is_err());
    }
    profile.observe_electric_bolt_steps = Some(vec![0]);
    profile.observe_electric_bolts = Some(false);
    assert!(profile.validate().is_err());
    profile.observe_electric_bolts = None;
    assert!(profile.validate().is_err());
}

#[test]
fn sidebar_target_resolution_reads_current_visible_slots_and_rejects_absent_controls() {
    let mut view = MapSidebarObservation {
        active_tab: "building",
        scroll_rows: 0,
        max_scroll_rows: 0,
        tabs: vec![MapSidebarTab {
            tab: "building",
            rect: [660.0, 170.0, 30.0, 20.0],
            active: true,
            disabled: false,
        }],
        items: vec![MapSidebarItem {
            slot: 3,
            type_id: "GAPOWR".to_owned(),
            super_weapon_section: None,
            display_name: "Grizzly Battle Tank".into(),
            rect: [720.0, 220.0, 60.0, 48.0],
            cost: Some(800),
            queue_category: "Building".to_owned(),
            enabled: false,
            progress: 0.0,
            queued_count: 0,
            is_building_this_type: false,
            is_ready: false,
            is_on_hold: false,
            is_armed: false,
            is_superweapon: false,
        }],
        scroll_up: MapSidebarControl {
            rect: [660.0, 570.0, 20.0, 20.0],
            disabled: true,
        },
        scroll_down: MapSidebarControl {
            rect: [690.0, 570.0, 20.0, 20.0],
            disabled: true,
        },
        mode_buttons: [
            MapSidebarToggle {
                rect: [660.0, 158.0, 20.0, 20.0],
                disabled: false,
                active: false,
            },
            MapSidebarToggle {
                rect: [700.0, 158.0, 20.0, 20.0],
                disabled: false,
                active: false,
            },
        ],
    };
    let target = MapSidebarTarget::Cameo {
        type_id: "GAPOWR".to_owned(),
    };
    // Build-limit grey is still a live cameo; its current visible slot is authoritative.
    assert_eq!(view.resolve(&target, [800, 600]).unwrap(), ([750, 244], 3));
    view.items[0].slot = 1;
    view.items[0].rect[1] = 180.0;
    assert_eq!(view.resolve(&target, [800, 600]).unwrap(), ([750, 204], 1));
    view.items[0].type_id = "GAPILE".to_owned();
    assert!(view.resolve(&target, [800, 600]).is_err());
    assert!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [800, 600])
            .is_err()
    );
    view.scroll_down.disabled = false;
    assert_eq!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [800, 600])
            .unwrap()
            .0,
        [700, 580]
    );
    assert!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [640, 480])
            .is_err()
    );
    assert_eq!(
        view.resolve(&MapSidebarTarget::Repair {}, [800, 600])
            .unwrap()
            .0,
        [670, 168]
    );
    assert_eq!(
        view.resolve(&MapSidebarTarget::Sell {}, [800, 600])
            .unwrap()
            .0,
        [710, 168]
    );
    view.mode_buttons[1].disabled = true;
    assert!(
        view.resolve(&MapSidebarTarget::Sell {}, [800, 600])
            .is_err()
    );
}

#[test]
fn actor_retask_snapshot_preserves_tagged_suspended_references() {
    use crate::sim::{combat::TargetKind, components::NavTargetRef, game_entity::GameEntity};
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
    entity
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Cell(7, 8)));
    entity
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::object(42)));
    assert_eq!(
        retask_observation(&entity),
        json!({
            "suspended_target":{"Cell":[7,8]}, "suspended_nav":{"Object":{"id":42}}
        })
    );
    entity
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(43)));
    entity
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::cell(9, 10)));
    assert_eq!(
        retask_observation(&entity),
        json!({
            "suspended_target":{"Entity":43}, "suspended_nav":{"Cell":{"rx":9,"ry":10}}
        })
    );
    entity.seldom.suspended_attack_target.set_for_test(None);
    entity.navigation.set_suspended_nav_com_for_test(None);
    assert_eq!(
        retask_observation(&entity),
        json!({"suspended_target":null,"suspended_nav":null})
    );
}
