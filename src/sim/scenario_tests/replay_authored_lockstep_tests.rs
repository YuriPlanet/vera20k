use crate::headless_scenario::{HeadlessScenario, battle_session, load_with_launch_and_ini};
use crate::map::source::test_support::TestDirectory;
use crate::sim::anim_class::present_effect_anims;
use crate::sim::campaign_carry_over::restore_campaign_carry_over;
use crate::sim::campaign_carry_over::save_campaign_carry_over;
use crate::sim::command::{CommandEnvelope, CommandRecord};
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::replay::*;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::sim::world::Simulation;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::trigger_runtime::global_variables;
use crate::sim::world::batch_target_scans;
use std::path::Path;
use crate::sim::world::control_scope_for_source;
use crate::sim::world::install_network_timing;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_trigger_variable_for_test;
use crate::sim::world::{FrameEffects, TickLane, TickResult};
use crate::skirmish_launch::{
    AiDifficulty, LaunchCountry, LaunchStartPosition, SkirmishLaunchMode, SkirmishLaunchSession,
};
use crate::util::ini_writer::set_ini_values;
use std::num::{NonZeroU8, NonZeroU64};

const TICK_MS: u32 = 22;
const SEED: u32 = 19;
const BATTLE_MAP: &str = "XMP03T4.MAP";

#[test]
fn map_houses_blueprint_round_trips_difficulty_without_recording_local_source() {
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::sim::scenario_bootstrap::AuthoredCampaignStart;
    use crate::sim::scenario_session::{LocalViewIdentity, ScenarioDescriptor, ScenarioSession};

    let directory = TestDirectory::new("campaign-blueprint");
    directory.write(
        "campaign.ini",
        b"[Stage Opening]\nMap=OPEN.MAP\n[Roles Opening]\nLead=Americans\nWing=Americans\n[Grants Opening]\nWing.Russians=UnitsOnly",
    );
    let manifest = CampaignManifest::load(&directory.path().join("campaign.ini")).unwrap();
    let launch =
        AuthoredCampaignStart::from_stage(&manifest.stages[0], 0, 2, Default::default()).unwrap();
    let mut session = ScenarioSession::from_descriptor(&ScenarioDescriptor::default());
    session.install_admission(ScenarioGameMode::Wol, None, launch.rule_policy());
    session.install_shared_house_sources(vec![0, 0], Some(1));
    session
        .initialize_campaign_startup(
            launch.difficulty(),
            launch.mission_counter(),
            None,
            0,
            crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
            None,
        )
        .unwrap();
    let blueprint = MatchStartBlueprint::capture(
        ReplayLaunchInput::MapHouses(&launch),
        &session,
        Default::default(),
    )
    .unwrap();
    let encoded = serde_json::to_value(&blueprint).unwrap();
    assert_eq!(encoded["kind"], "campaign");
    assert_eq!(encoded["map_houses"]["difficulty"], 2);
    let decoded: MatchStartBlueprint = serde_json::from_value(encoded).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.map_houses(), Some(&launch));
    assert_eq!(
        decoded.admitted().local_view_identity(),
        &LocalViewIdentity::default()
    );
}

// Unoptimized, this body's frames hold about 2.1 MiB of whole copies of the
// rules, the snapshot and the simulation, more than libtest's 2 MiB thread.
#[test]
#[ignore = "slow; real campaign maps, player-save restoration and independent replay construction"]
fn map_house_campaign_manifest_loads_carry_and_replays_each_frame() {
    crate::test_fixture::on_game_stack(map_house_campaign_loads_carry_and_replays_each_frame);
}

fn map_house_campaign_loads_carry_and_replays_each_frame() {
    use crate::headless_scenario::{check_campaign_stage, load_campaign_stage};
    use crate::map::campaign_manifest::{CampaignManifest, ManifestError};
    use crate::sim::control_authority::ControlScope;
    use crate::sim::scenario_bootstrap::{AuthoredCampaignLaunch, AuthoredCampaignStart};
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    use crate::sim::world::SnapshotProcessState;

    let (retail, assets) =
        crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("authored-map-house-campaign");
    let map_name = "ALL01UMD.MAP";
    let map = assets.resolve_ref(map_name).unwrap().bytes;
    let map = set_ini_values(
        map,
        "Basic",
        &[("CarryOverMoney", "100%"), ("CarryOverCap", "-1")],
    );
    directory.write(map_name, &map);
    let map_path = directory.path().join(map_name);
    let map_path = map_path.to_str().unwrap();
    let map_digest = crate::util::sha256::sha256_hex(&map);
    let manifest = format!(
        r#"
[Stage Opening]
Map={map_name}
MapSha256={map_digest}
[Roles Opening]
Lead=Americans
Wing=Americans
[Grants Opening]
Lead.Russians=FullControl
Wing.Russians=UnitsOnly
Lead.YuriCountry=UnitsOnly
[Rules Opening]
AllowsManualAlliances=Yes
[CarryOver Opening]
House.Americans=Credits,Difficulty
House.Russians=Credits,Difficulty
[Routes Opening]
Win=Finale
[Stage Finale]
Map={map_name}
[Roles Finale]
Lead=Americans
Wing=Americans
[Grants Finale]
Lead.Russians=FullControl
Wing.Russians=UnitsOnly
Lead.YuriCountry=UnitsOnly
[Rules Finale]
AllowsManualAlliances=Yes
"#
    );
    directory.write("campaign.ini", manifest.as_bytes());
    let manifest_path = directory.path().join("campaign.ini");
    let invalid_manifest = manifest.replace("House.Russians=Credits", "House.Missing=Credits");
    let invalid_path = directory.path().join("invalid.ini");
    directory.write("invalid.ini", invalid_manifest.as_bytes());
    let error = check_campaign_stage(&retail, &invalid_path, "Opening", 3)
        .unwrap_err()
        .downcast::<ManifestError>()
        .unwrap();
    assert_eq!(error.file, invalid_path);
    assert_eq!(error.section, "CarryOver Opening");
    assert_eq!(error.key, "House.Missing");
    assert_eq!(
        error.line,
        invalid_manifest
            .lines()
            .position(|line| line.starts_with("House.Missing="))
            .unwrap()
            + 1
    );
    assert!(!error.hint.is_empty());
    // A repeated `[Houses]` name is legal in gamemd and loads as its own House
    // at the next array index (`HouseClass::Read_INI @ 0x005009B0`); the roster
    // and fresh-campaign regression tests cover its index, ally bits and
    // first-match name lookup.

    let manifest = CampaignManifest::load(&manifest_path).unwrap();
    let report = check_campaign_stage(&retail, &manifest_path, "opening", 3).unwrap();
    assert_eq!(report.checked_frames, 3);
    assert_eq!(report.map_sha256, map_digest);
    assert_eq!(report.manifest_sha256, manifest.digest);

    let stage = manifest.stage("Opening").unwrap();
    let opening = AuthoredCampaignStart::from_stage(stage, 0, 1, Default::default()).unwrap();
    fn client(start: &AuthoredCampaignStart) -> AuthoredCampaignLaunch<'_> {
        AuthoredCampaignLaunch {
            start,
            mode: ScenarioGameMode::Wol,
            local_source: Some(1),
        }
    }
    let mut previous =
        load_campaign_stage(&retail, map_path, SEED, client(&opening), None, None, None).unwrap();
    let american = previous.sim().interner().get("Americans").unwrap();
    let soviet = previous.sim().interner().get("Russians").unwrap();
    let yuri = previous.sim().interner().get("YuriCountry").unwrap();
    let mut balances = Vec::new();
    for (id, credit) in [(american, 123), (soviet, 456)] {
        let economy = previous
            .runtime
            .simulation
            .test_parts_mut().houses
            .get_mut(&id)
            .unwrap()
            .economy_mut();
        let before = economy.available_money();
        economy.add_credits(credit);
        balances.push((id, before + economy.available_money()));
    }
    let carry = previous
        .sim()
        .save_stage_carry_over(&stage.carry_over)
        .unwrap();
    assert!(!carry.is_empty());
    let finale = stage.routes["win"];
    assert_eq!(manifest.stages[finale].id, "Finale");
    let launch =
        AuthoredCampaignStart::from_stage(&manifest.stages[finale], finale, 2, carry).unwrap();
    let scene = load_campaign_stage(
        &retail,
        map_path,
        SEED,
        client(&launch),
        None,
        Some(4),
        None,
    )
    .unwrap();
    let sim = scene.sim();
    assert!(
        sim.session().uses_campaign_world() && sim.session().execution_topology().is_lockstep()
    );
    assert!(sim.session().rule_policy().allows_manual_alliances());
    assert_eq!(
        sim.session().local_view_identity().shared_house_source,
        Some(1)
    );
    let primary = sim.houses().index_of(american).unwrap();
    assert_eq!(
        sim.session()
            .network_sources(sim.houses().len())
            .collect::<Vec<_>>(),
        [(0, primary), (1, primary)]
    );
    assert_eq!(
        control_scope_for_source(&sim.test_parts().session, &sim.test_parts().houses, 0, soviet),
        ControlScope::FullControl
    );
    assert_eq!(
        control_scope_for_source(&sim.test_parts().session, &sim.test_parts().houses, 1, soviet),
        ControlScope::UnitsOnly
    );
    assert_eq!(
        control_scope_for_source(&sim.test_parts().session, &sim.test_parts().houses, 0, yuri),
        ControlScope::UnitsOnly
    );
    assert_eq!(
        control_scope_for_source(&sim.test_parts().session, &sim.test_parts().houses, 1, yuri),
        ControlScope::None
    );
    for (id, credits) in balances {
        assert_eq!(sim.houses()[&id].economy().available_money(), credits);
    }
    let terrain_template = sim.resolved_terrain().unwrap().clone();

    let mut recording = AuthoredReplay::record_loaded(
        scene,
        ReplayLaunchInput::MapHouses(&launch),
        Default::default(),
    );
    recording.frame(&[]);
    let boundary = recording.scene.sim().session().tick();
    recording.service(ScenarioServiceInput::Pause);
    assert!(recording.scene.sim().session().scenario_paused());
    recording.service(ScenarioServiceInput::Resume);
    assert_eq!(recording.scene.sim().session().tick(), boundary);
    for _ in 1..8 {
        recording.frame(&[]);
    }
    recording.log.finish(recording.scene.sim());
    let scene = recording.scene;
    let mut encoded = Vec::new();
    recording.log.write_json(&mut encoded).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    let blueprint = &json["startup"]["blueprint"];
    assert_eq!(blueprint["kind"], "campaign");
    assert_eq!(blueprint["map_houses"]["roles"][1]["name"], "Wing");
    for field in ["endpoints", "socket", "token", "nonce", "queue"] {
        assert!(blueprint.get(field).is_none());
    }
    let replay = ReplayLog::decode_json(&encoded).unwrap();
    let verified = crate::headless_scenario::verify_replay(&retail, &replay, Some(map_path)).unwrap();
    assert_eq!(verified.checked_hashes, 8);
    assert_eq!(verified.final_state_hash, scene.sim().state_hash());

    let sim = scene.sim();
    assert!(
        sim.entities().values().any(|entity| sim
            .entities()
            .move_sound(entity.stable_id())
            .is_some_and(|s| s.countdown() != 0)),
        "snapshot exercises live Foot move-sound state"
    );
    let rules = &scene.runtime.resources.rules;
    let rules_hash = rules.simulation_config_hash();
    let map_hash = scene.map.ini.content_hash();
    let bytes = GameSnapshot::save_validated(sim, map_hash, rules_hash, "lockstep stage", 0);
    let snap = GameSnapshot::load_validated(&bytes, map_hash, rules_hash, map_name).unwrap();
    let land = terrain_template
        .capture_user_saved_template(sim.resolved_terrain().unwrap())
        .unwrap()
        .user_load_land_values()
        .unwrap();
    let (restored, _) = snap
        .restore_player_world(
            SnapshotProcessState::Live(sim),
            rules,
            terrain_template,
            sim.terrain_speed_config().clone(),
            PlayerSaveCells::Saved {
                land,
                prepare_assets: &mut |_, _, _| Ok(()),
            },
        )
        .unwrap();
    // Finish the load as the game does: the save doesn't carry the turn streams.
    let restored = crate::sim::snapshot::player_restore::commit_restored_simulation(
        restored,
        crate::map::resolved_terrain::SharedCellDummy::fresh(),
        &crate::sim::rng::MainRng::new(0),
    );
    assert_eq!(
        restored.state_hash(),
        sim.state_hash(),
        "changed hash owners: {:?}",
        sim.state_hash_owners()
            .into_iter()
            .zip(restored.state_hash_owners())
            .filter(|(live, loaded)| live != loaded)
            .collect::<Vec<_>>(),
    );
}

struct AuthoredReplay {
    scene: HeadlessScenario,
    log: ReplayLog,
    network: ReplayNetworkBoundary,
}

impl AuthoredReplay {
    fn begin(
        root: &Path,
        map_path: &str,
        mut descriptor: MatchLaunchDescriptor,
        mode: ScenarioGameMode,
        options: ReplayStartOptions,
    ) -> Self {
        let launch = descriptor.session().clone();
        descriptor.set_personal_rules(options.personal_rules.clone());
        let scene = load_with_launch_and_ini(
            root,
            map_path,
            SEED,
            descriptor,
            &Default::default(),
            mode,
            None,
            None,
        )
        .unwrap();
        Self::record_loaded(scene, ReplayLaunchInput::Slots(&launch), options)
    }

    fn record_loaded(
        mut scene: HeadlessScenario,
        launch: ReplayLaunchInput<'_>,
        mut options: ReplayStartOptions,
    ) -> Self {
        let sim = &mut scene.runtime.simulation;
        batch_path_searches(&mut sim.test_parts_mut().path_batch);
        batch_target_scans(&mut sim.test_parts_mut().scan_batch);
        present_effect_anims(&mut sim.test_parts_mut().effect_anims);
        sim.separate_turn_streams(true);
        sim.sleep_idle_objects_in_match();
        if let Some(record) = &options.campaign_carry_over {
            { let __tp = sim.test_parts_mut(); restore_campaign_carry_over(
                &*__tp.interner,
                __tp.session,
                __tp.scenario_rng,
                __tp.houses,
                __tp.trigger_runtime,
                record,
                &scene.runtime.resources.rules,
            ) };
        }
        sim.hash_state_every(NonZeroU64::MIN);
        let lockstep = sim.session().execution_topology().is_lockstep();
        if lockstep {
            let sources: Vec<_> = sim
                .session()
                .network_sources(sim.houses().len())
                .filter_map(|(source, house)| {
                    let owner = sim.houses().order()[house];
                    sim.houses()[&owner].is_human().then_some(source)
                })
                .collect();
            install_network_timing(&mut sim.test_parts_mut().session, 10);
            sim.network_command_queues()
                .install_timing(0, NonZeroU8::MIN, sources);
        }
        options.every_frame_network = lockstep;
        let startup = ReplayStartup::capture(
            &scene.runtime,
            launch,
            &scene.source,
            scene.map.ini.content_hash(),
            TICK_MS,
            options,
        )
        .unwrap();
        let mut log = ReplayLog::new(ReplayHeader {
            version: REPLAY_VERSION,
            tick_hz: 45,
            seed: u64::from(SEED),
            map_name: scene.sim().session().map_name().to_owned(),
            rules_hash: scene.runtime.resources.rules.simulation_config_hash(),
            pixel_conversion_bounds: scene.sim().session().pixel_conversion_bounds(),
        });
        log.startup = Some(Box::new(startup));
        Self {
            scene,
            log,
            network: ReplayNetworkBoundary {
                every_frame_network: lockstep,
                checksum: Default::default(),
            },
        }
    }

    fn frame(&mut self, commands: &[CommandEnvelope]) -> TickResult {
        let mut output = self
            .scene
            .runtime
            .advance_frame(
                commands,
                TICK_MS,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_network_commands(&mut self.network),
            )
            .unwrap();
        let admitted = output.take_admitted_commands();
        assert!(!output.network_waiting && !output.outcome_waiting);
        assert!(output.tick.state_hash.is_some());
        self.log
            .record_tick(output.tick.tick, admitted, output.tick.state_hash);
        output.tick
    }

    fn service(&mut self, service: ScenarioServiceInput) {
        self.log
            .apply_scenario_service(&mut self.scene.runtime.simulation, service);
    }

    fn roundtrip(&mut self) -> ReplayLog {
        self.log.finish(self.scene.sim());
        let mut bytes = Vec::new();
        self.log.write_json(&mut bytes).unwrap();
        let json = std::str::from_utf8(&bytes).unwrap();
        for forbidden in [
            "LobbyOnly",
            "\"queue\"",
            "\"host_rules\"",
            "\"selected_map_file\"",
        ] {
            assert!(
                !json.contains(forbidden),
                "unexpected replay field {forbidden}"
            );
        }
        ReplayLog::decode_json(&bytes).unwrap()
    }

    fn verify(&self, root: &Path, map_path: &str, replay: &ReplayLog) {
        let verified = crate::headless_scenario::verify_replay(root, replay, Some(map_path)).unwrap();
        assert_eq!(verified.checked_hashes, self.log.ticks.len());
        assert_eq!(verified.final_tick, self.scene.sim().session().tick());
        assert_eq!(verified.final_state_hash, self.scene.sim().state_hash());
        assert_eq!(
            verified.terminal_score_snapshot.as_ref(),
            self.scene.sim().terminal_score_snapshot(),
        );
    }
}

#[test]
#[ignore = "retail YR match recorded and reconstructed offline against two installations"]
fn room_replay_restores_official_prices_and_historical_replays_keep_local_sources() {
    crate::test_fixture::on_game_stack(|| {
        use crate::rules::room_inis::{OfficialRuleset, RecordedRoomRules};
        use crate::util::{base64::base64_encode, sha256::sha256_hex};
        let (retail, assets) =
            crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
        let archive = crate::rules::retail_sources::ShippedInis::new(&assets);
        let names = [
            "rulesmd.ini",
            "artmd.ini",
            "aimd.ini",
            "mpbattlemd.ini",
            "langrule.ini",
        ];
        let mut files = Vec::new();
        let mut roots = Vec::new();
        for name in names {
            if name == "langrule.ini" {
                files.push(serde_json::Value::Null);
                roots.push(serde_json::Value::Null);
            } else {
                let (_, bytes) = archive.shipped(name).unwrap();
                files.push(serde_json::json!({"name":name,"source_sha256":sha256_hex(bytes),"byte_length":bytes.len()}));
                roots.push(serde_json::json!({"file":base64_encode(bytes)}));
            }
        }
        let bytes = serde_json::to_vec(&serde_json::json!({"version":1,"names":names,"roots":roots,"includes":{},"mod_rules":false})).unwrap();
        let official: OfficialRuleset = serde_json::from_value(serde_json::json!({"version":"replay-test","source_sha256":sha256_hex(&bytes),"byte_length":bytes.len(),"files":files})).unwrap();
        let pack = official.verify_download(&bytes, "MPBattleMD.ini").unwrap();
        let directory = TestDirectory::new("official-replay-match");
        let map_name = "PriceTest.MAP";
        directory.write(map_name, assets.resolve_ref("XMP03T4.MAP").unwrap().bytes);
        let map_path = directory.path().join(map_name);
        let map = map_path.to_str().unwrap();
        let descriptor = MatchLaunchDescriptor::from_resolved(battle_session(
            map_name,
            &[(LaunchCountry::Russia, AiDifficulty::Normal)],
        ))
        .unwrap();
        let mut recording = AuthoredReplay::begin(
            &retail,
            map,
            descriptor,
            ScenarioGameMode::Wol,
            ReplayStartOptions::default(),
        );
        recording.frame(&[]);
        let historical = recording.roundtrip();
        assert!(historical.standalone_startup().unwrap().room_inis.is_none());
        recording.verify(&retail, map, &historical);
        recording.log.startup.as_mut().unwrap().room_inis =
            Some(RecordedRoomRules::capture(&pack, "MPBattleMD.ini", Some(&official)).unwrap());
        let recorded = recording.roundtrip();

        let personal = TestDirectory::new("official-replay-personal");
        for entry in std::fs::read_dir(&retail).unwrap().flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mix"))
                && path.is_file()
            {
                let target = personal.path().join(entry.file_name());
                std::fs::hard_link(&path, &target)
                    .or_else(|_| std::fs::copy(&path, &target).map(|_| ()))
                    .unwrap();
            }
        }
        let mut edited = archive.shipped("rulesmd.ini").unwrap().1.to_vec();
        let section = edited.windows(6).position(|w| w == b"[HTNK]").unwrap();
        let at = edited[section..]
            .windows(8)
            .position(|w| w == b"Cost=900")
            .unwrap();
        edited[section + at + 5] = b'4';
        personal.write("rulesmd.ini", &edited);
        assert!(crate::headless_scenario::verify_replay(personal.path(), &historical, Some(map)).is_err());
        recording.verify(personal.path(), map, &recorded);
        assert_eq!(
            std::fs::read(personal.path().join("rulesmd.ini")).unwrap(),
            edited
        );
    });
}

fn add_partner(launch: &mut SkirmishLaunchSession) {
    let mut partner = launch.humans[0].clone();
    partner.name = "Wing".into();
    partner.raw_slot_index = Some(1);
    partner.slot.color_index = 1;
    launch.humans.push(partner);
    for opponent in &mut launch.opponents {
        opponent.raw_slot_index += 1;
        opponent.color_index += 1;
    }
}

/// Add a one-shot elapsed-time map trigger through the ordinary authored
/// reader, with its own Tag. No replay-only command writes the world state.
fn add_action(map: &[u8], trigger: &str, tag: &str, seconds: u8, action: &str) -> Vec<u8> {
    let definition = format!("Neutral,<none>,{trigger},0,1,1,1,0");
    let event = format!("1,13,0,{seconds}");
    let tag_value = format!("0,{trigger},{trigger}");
    let map = set_ini_values(map, "Triggers", &[(trigger, &definition)]);
    let map = set_ini_values(&map, "Events", &[(trigger, &event)]);
    let map = set_ini_values(&map, "Actions", &[(trigger, action)]);
    set_ini_values(&map, "Tags", &[(tag, &tag_value)])
}

#[test]
#[ignore = "requires retail archives for map infantry and house objectives"]
fn missing_infantry_cell_does_not_block_destroyed_house_objectives() {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("infantry-objectives");
    let map = b"[Basic]\nNewINIFormat=4\nMultiplayerOnly=1\nMaxPlayers=2\n\
        [Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,4,28,22\n\
        [Waypoints]\n0=24022\n1=28042\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
        [VariableNames]\n0=NoArmy,0\n1=NoObjects,0\n2=Started,0\n\
        [Triggers]\nT0=Neutral,<none>,Army,0,1,1,1,0\nT1=Neutral,<none>,Objects,0,1,1,1,0\nT2=Neutral,<none>,Start,0,1,1,1,0\n\
        [Tags]\nA0=0,Army,T0\nA1=0,Objects,T1\nA2=0,Start,T2\n\
        [Events]\nT0=1,9,0,12\nT1=1,11,0,12\nT2=1,8,0,12\n\
        [Actions]\nT0=1,56,0,0,0,0,0,0,A\nT1=1,56,0,1,0,0,0,0,A\nT2=1,56,0,2,0,0,0,0,A\n";
    // The packed lookup for (529,15) reaches the real (17,16) cell, so
    // admission succeeds. Only Guard checks the actual position on its turn.
    for (x, y, mission, initial, remaining) in [
        (16, 16, "Guard", 0, 0),
        (17, 16, "Guard", 1, 1),
        (529, 15, "Guard", 1, 0),
        (529, 15, "Area Guard", 1, 1),
    ] {
        let name = format!("Objective{x}{remaining}.map");
        let soldier = format!("Neutral,E1,256,{x},{y},1,{mission},0,None,0,-1,0,0,1");
        directory.write(&name, &set_ini_values(map, "Infantry", &[("0", &soldier)]));
        let path = directory.path().join(&name);
        let file = path.to_str().unwrap();
        let mut session = battle_session(&name, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
        session.options.unit_count = 0;
        session.options.bases = true;
        let mut recording = AuthoredReplay::begin(
            &root,
            file,
            MatchLaunchDescriptor::from_resolved(session).unwrap(),
            ScenarioGameMode::Skirmish,
            Default::default(),
        );
        assert_eq!(recording.scene.map.entities.len(), 1);
        let sim = recording.scene.sim();
        let neutral = sim.interner().get("Neutral").unwrap();
        assert_eq!(
            sim.houses()[&neutral].tracking().active_for_test().1,
            initial
        );
        recording.frame(&[]);
        let sim = recording.scene.sim();
        assert_eq!(
            sim.houses()[&neutral].tracking().active_for_test().1,
            remaining
        );
        assert_eq!(sim.houses()[&neutral].stats().units_lost(), 0);
        let flags = [0, 1, 2].map(|i| sim.trigger_runtime().local_variable_is_set(i));
        assert_eq!(flags, [remaining == 0, remaining == 0, true]);
        let log = recording.roundtrip();
        recording.verify(&root, file, &log);
    }
}

#[test]
#[ignore = "requires retail archives for authored map marks and replay startup"]
fn replay_keeps_the_original_map_mark_placement_and_id_sequence() {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("map-marks");
    let name = "marks.map";
    directory.write(
        name,
        b"[Basic]\nNewINIFormat=4\nMultiplayerOnly=1\nMaxPlayers=2\n\
        [Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,4,28,22\n\
        [Waypoints]\n0=24022\n1=28042\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
        [Smudge]\n0=CRATER11,30,30,0\n1=BURNT01,30,30\n2=CRATER01,31,31,1\n3=MISSING,31,31,0\n",
    );
    let path = directory.path().join(name);
    let file = path.to_str().unwrap();
    let session = battle_session(name, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    let mut recording = AuthoredReplay::begin(
        &root,
        file,
        MatchLaunchDescriptor::from_resolved(session).unwrap(),
        ScenarioGameMode::Skirmish,
        Default::default(),
    );
    let initial_cursor = recording.scene.sim().native_identity_cursor().unwrap();
    let marks = |scene: &HeadlessScenario| {
        let grid = scene.sim().smudge_grid().unwrap();
        [(30, 30), (31, 30), (30, 31), (31, 31)].map(|(x, y)| {
            let mark = grid.cell(x, y);
            (mark.type_id, mark.frame_offset)
        })
    };
    let types = &recording.scene.runtime.resources.rules.smudge_types;
    let crater = Some(types.find_by_name("CRATER11").unwrap());
    let burn = Some(types.find_by_name("BURNT01").unwrap());
    assert_eq!(recording.scene.map.smudges.len(), 3);
    assert_eq!(
        marks(&recording.scene),
        [(burn, 0), (crater, 1), (crater, 2), (crater, 3)]
    );
    for _ in 0..3 {
        recording.frame(&[]);
    }
    let log = recording.roundtrip();
    recording.verify(&root, file, &log);

    let mut json = serde_json::to_value(log).unwrap();
    assert_eq!(
        json["startup"]
            .as_object_mut()
            .unwrap()
            .remove("direct_map_smudges"),
        Some(true.into())
    );
    let prior = ReplayLog::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    let old = crate::headless_scenario::load_replay_start(
        &root,
        file,
        prior.standalone_startup().unwrap(),
    )
    .unwrap();
    assert_eq!(old.sim().native_identity_cursor(), Some(initial_cursor));
    assert_eq!(
        marks(&old),
        [(crater, 0), (crater, 1), (crater, 2), (crater, 3)]
    );
}

#[test]
#[ignore = "requires retail archives for recording and replaying a Battle start"]
fn older_recordings_rebuild_base_ids_before_support_units() {
    let (root, _) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let mut launch = battle_session(BATTLE_MAP, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    launch.options.bases = true;
    launch.options.unit_count = 6;
    let descriptor = MatchLaunchDescriptor::from_resolved(launch)
        .unwrap()
        .with_legacy_base_order_for_replay();
    let mut recording = AuthoredReplay::begin(
        &root,
        BATTLE_MAP,
        descriptor,
        ScenarioGameMode::Skirmish,
        Default::default(),
    );
    let sim = recording.scene.sim();
    let houses = &sim.houses().order()[..2];
    let owners: Vec<_> = sim
        .entities()
        .values_sorted()
        .map(|e| e.owner())
        .filter(|owner| houses.contains(owner))
        .take(3)
        .collect();
    assert_eq!(owners, [houses[0], houses[1], houses[0]]);
    for _ in 0..3 {
        recording.frame(&[]);
    }
    let mut json = serde_json::to_value(recording.roundtrip()).unwrap();
    let startup = json["startup"].as_object_mut().unwrap();
    assert_eq!(
        startup.remove("per_house_starting_armies"),
        Some(true.into())
    );
    let prior = ReplayLog::decode_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    recording.verify(&root, BATTLE_MAP, &prior);
}

#[test]
#[ignore = "slow; retail Skirmish diagnostic replay with an authored cutscene and terminal score"]
fn authored_stock_skirmish_replays_an_in_place_cutscene_and_terminal_score() {
    let (root, assets) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("authored-skirmish-replay");
    let map = assets.resolve_ref(BATTLE_MAP).unwrap().bytes;
    // Chrono Screen (127) begins in Logic. Main_Tick services its paused
    // midpoint without advancing a frame. Announce Win (67) ends later.
    let map = add_action(map, "7F800000", "7F810000", 0, "1,127,0,1,0,0,0,0,Z");
    let map = add_action(&map, "7F800001", "7F810001", 4, "1,67,0,0,0,0,0,0,Z");
    directory.write(BATTLE_MAP, &map);
    let map_path = directory.path().join(BATTLE_MAP);
    let map_path = map_path.to_str().unwrap();
    let launch = battle_session(BATTLE_MAP, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    let descriptor = MatchLaunchDescriptor::from_resolved(launch).unwrap();
    let mut recording = AuthoredReplay::begin(
        &root,
        map_path,
        descriptor,
        ScenarioGameMode::Skirmish,
        Default::default(),
    );
    assert!(recording.scene.sim().session().has_stock_rule_policy());
    for _ in 0..64 {
        recording.frame(&[]);
        if recording.scene.sim().session().scenario_paused() {
            break;
        }
    }
    assert!(recording.scene.sim().session().scenario_paused());
    let held_tick = recording.scene.sim().session().tick();
    for _ in 0..8 {
        recording.service(ScenarioServiceInput::StepChronoScreen);
        if !recording.scene.sim().session().scenario_paused() {
            break;
        }
    }
    let session = recording.scene.sim().session();
    assert!(!session.scenario_paused());
    assert_eq!(session.tick(), held_tick);
    assert!(!session.chrono_screen().active());

    for _ in 0..64 {
        if recording.frame(&[]).terminal_score_finalized {
            break;
        }
    }
    let sim = recording.scene.sim();
    assert_eq!(
        sim.session().outcome_request(),
        Some(HouseOutcomeKind::Victory)
    );
    assert!(!sim.terminal_score_snapshot().unwrap().rows.is_empty());
    let mut decoded = recording.roundtrip();
    assert!(matches!(
        decoded.standalone_startup().unwrap().blueprint().launch(),
        ReplayLaunch::Skirmish(_)
    ));
    recording.verify(&root, map_path, &decoded);
    // Alter only the reported score. The original endpoint and every
    // checkpoint still match, so the score must be compared independently.
    decoded.ending_terminal_score_mut_for_test().unwrap().rows[0].score ^= 1;
    let error = crate::headless_scenario::verify_replay(&root, &decoded, Some(map_path)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("terminal score snapshot differs")
    );
}

#[test]
#[ignore = "requires the retail co-op stage for independent lockstep playback"]
fn lan_continuation_replays_its_inherited_locals_from_a_cold_start() {
    crate::test_fixture::on_game_stack(|| {
        const MAP: &str = "C1A01MD.MAP";
        let (root, assets) =
            crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
        let directory = TestDirectory::new("lan-continuation-replay");
        let map = set_ini_values(
            assets.resolve_ref(MAP).unwrap().bytes,
            "VariableNames",
            &[("97", "Inherited"), ("98", "Cleared,0"), ("99", "Set,1")],
        );
        directory.write(MAP, &map);
        let path = directory.path().join(MAP);
        let file = path.to_str().unwrap();
        let mut launch = battle_session(
            MAP,
            &[
                (LaunchCountry::Russia, AiDifficulty::Normal),
                (LaunchCountry::Libya, AiDifficulty::Normal),
            ],
        );
        add_partner(&mut launch);
        launch.mode = SkirmishLaunchMode::stock(3).unwrap();
        let locals = crate::sim::trigger_runtime::RetainedLocalVariables::try_from(vec![97, 98])
            .unwrap();
        let descriptor = MatchLaunchDescriptor::from_resolved(launch)
            .unwrap()
            .with_continuation_locals(Some(locals.clone()));
        let mut recording = AuthoredReplay::begin(
            &root,
            file,
            descriptor,
            ScenarioGameMode::Lan,
            ReplayStartOptions {
                campaign_carry_over: Some(crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED),
                continuation_locals: Some(locals),
                ..Default::default()
            },
        );
        let flags = recording.scene.sim().trigger_runtime();
        assert!(flags.local_variable_is_set(97));
        assert!(!flags.local_variable_is_set(98));
        assert!(flags.local_variable_is_set(99));
        for _ in 0..4 {
            recording.frame(&[]);
        }
        let decoded = recording.roundtrip();
        recording.verify(&root, file, &decoded);
    });
}

#[test]
#[ignore = "slow; retail Cooperative stage startup and independent lockstep verification"]
fn authored_stock_cooperative_restores_stage_and_keeps_the_native_no_score_outcome() {
    // CoopCampMD.ini Allied stage 1, also the stock WOL Quick Co-op stage.
    const MAP: &str = "C1A01MD.MAP";
    let (root, assets) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("authored-cooperative-replay");
    let map = assets.resolve_ref(MAP).unwrap().bytes;
    let map = add_action(map, "7F800001", "7F810001", 1, "1,67,0,0,0,0,0,0,Z");
    directory.write(MAP, &map);
    let map_path = directory.path().join(MAP);
    let map_path = map_path.to_str().unwrap();
    let mut launch = battle_session(
        MAP,
        &[
            (LaunchCountry::Russia, AiDifficulty::Normal),
            (LaunchCountry::Libya, AiDifficulty::Normal),
        ],
    );
    add_partner(&mut launch);
    launch.mode = SkirmishLaunchMode::stock(3).unwrap();
    let descriptor = MatchLaunchDescriptor::from_resolved(launch)
        .unwrap()
        .with_quick_coop_starts();
    let mut previous = Simulation::new();
    { let __tp = previous.test_parts_mut(); set_trigger_variable_for_test(
        &*__tp.session,
        __tp.scenario_rng,
        __tp.trigger_runtime,
        true,
        3,
        true,
    ) };
    let mut recording = AuthoredReplay::begin(
        &root,
        map_path,
        descriptor,
        ScenarioGameMode::Wol,
        ReplayStartOptions {
            quick_coop_starts: true,
            campaign_carry_over: Some(save_campaign_carry_over(
                &previous.test_parts().session,
                &previous.test_parts().houses,
                &previous.test_parts().trigger_runtime,
            )),
            ..Default::default()
        },
    );
    let sim = recording.scene.sim();
    assert!(global_variables(&sim.test_parts().trigger_runtime)[3]);
    assert!(sim.session().has_stock_rule_policy());
    assert!(sim.session().rule_policy().skips_network_score_dialog());
    assert_eq!(
        sim.session()
            .network_sources(sim.houses().len())
            .take(2)
            .collect::<Vec<_>>(),
        [(0, 0), (1, 1)],
    );
    for _ in 0..64 {
        assert!(!recording.frame(&[]).terminal_score_finalized);
        if recording.scene.sim().session().outcome_request().is_some() {
            break;
        }
    }
    let sim = recording.scene.sim();
    assert_eq!(
        sim.session().outcome_request(),
        Some(HouseOutcomeKind::Victory)
    );
    assert!(sim.terminal_score_snapshot().is_none());
    let decoded = recording.roundtrip();
    assert!(matches!(
        decoded.standalone_startup().unwrap().blueprint().launch(),
        ReplayLaunch::Cooperative(_)
    ));
    recording.verify(&root, map_path, &decoded);
}

#[test]
#[ignore = "slow; authored retail lockstep replay with shared source authority"]
fn authored_lockstep_replay_preserves_custom_rules_and_source_grants() {
    use crate::rules::rule_policy::BootstrapRuleProfile;
    use crate::sim::combat::TargetKind;
    use crate::sim::command::{ArchiveRecord, MegaMissionTarget};
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};

    let (root, assets) = crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
    let directory = TestDirectory::new("authored-custom-replay");
    let map = assets.resolve_ref(BATTLE_MAP).unwrap().bytes;
    let map = set_ini_values(
        map,
        "SpecialFlags",
        &[
            ("Inert", "yes"),
            ("HarvesterImmune", "yes"),
            ("TiberiumGrows", "no"),
            ("TiberiumSpreads", "no"),
        ],
    );
    let map = add_action(&map, "7F800002", "7F810002", 1, "1,67,0,0,0,0,0,0,Z");
    directory.write(BATTLE_MAP, &map);
    let map_path = directory.path().join(BATTLE_MAP);
    let map_path = map_path.to_str().unwrap();
    let rival = (LaunchCountry::Russia, AiDifficulty::Normal);
    let mut launch = battle_session(BATTLE_MAP, &[rival, rival]);
    launch.humans[0].slot.start_position = LaunchStartPosition::Position(0);
    add_partner(&mut launch);
    launch.options.queue.push("LobbyOnly".into());

    let mode = ScenarioGameMode::Lan;
    let policy = mode
        .stock_rule_policy(Some(launch.mode.class))
        .with_bootstrap(BootstrapRuleProfile::Campaign)
        .with_uses_room_options(false)
        .with_starting_house_role_alliances(true);
    let grant = |source, house, level| ControlGrant {
        source,
        house,
        level,
    };
    let grants = [
        grant(0, 1, ControlGrantLevel::FullControl),
        grant(0, 2, ControlGrantLevel::UnitsOnly),
        grant(1, 1, ControlGrantLevel::UnitsOnly),
    ];
    let descriptor = MatchLaunchDescriptor::from_resolved(launch)
        .unwrap()
        .with_rule_policy(policy)
        .with_control_grants(grants.to_vec());
    let mut personal_rules = crate::rules::personal_rules::PersonalRules::default();
    personal_rules.set_terrain_deformation(true);
    let mut recording = AuthoredReplay::begin(
        &root,
        map_path,
        descriptor,
        mode,
        ReplayStartOptions {
            personal_rules,
            ..Default::default()
        },
    );
    assert!(
        recording
            .scene
            .runtime
            .resources
            .rules
            .combat_damage
            .terrain_deformation
    );
    let sim = recording.scene.sim();
    assert!(sim.session().no_damage());
    assert!(sim.session().harvester_immune());
    assert!(!sim.session().tiberium_grows_flag());
    assert!(!sim.session().tiberium_spreads_flag());
    assert_eq!(sim.session().rule_policy(), policy);
    assert_eq!(
        sim.session()
            .network_sources(sim.houses().len())
            .collect::<Vec<_>>(),
        [(0, 0), (1, 0)],
    );
    let actor = |index| {
        let owner = sim.houses().order()[index];
        sim.entities()
            .values_sorted()
            .find(|entity| entity.owner() == owner && entity.locomotor.is_some())
            .unwrap()
            .stable_id()
    };
    let (first, second) = (actor(1), actor(2));

    // A Radar-style scenario hold changes the next lockstep checkpoint
    // without advancing the world. Resume at the following boundary.
    recording.service(ScenarioServiceInput::Pause);
    recording.frame(&[]);
    assert!(recording.scene.sim().session().scenario_paused());
    recording.service(ScenarioServiceInput::Resume);
    assert!(!recording.scene.sim().session().scenario_paused());
    let mut commands = Vec::new();
    for (source, actor, x) in [
        (0, first, 40),
        (1, first, 41),
        (0, second, 42),
        (1, second, 43),
    ] {
        let mut record = CommandRecord::encode(0, 0, 1, &[]).unwrap();
        ArchiveRecord {
            house_id: source,
            frame: 1,
            entity_id: i32::try_from(actor).unwrap(),
            target: MegaMissionTarget::Cell { x, y: 40 },
        }
        .write_into(&mut record)
        .unwrap();
        commands.push(CommandEnvelope::synchronized(
            record,
            recording.scene.sim().session().tick(),
        ));
    }
    recording.frame(&commands);
    for (actor, x) in [(first, 41), (second, 42)] {
        assert_eq!(
            recording
                .scene
                .sim()
                .entities()
                .get(actor)
                .unwrap()
                .archive_target(),
            Some(TargetKind::Cell(x, 40)),
        );
    }
    for _ in 0..64 {
        if recording.frame(&[]).terminal_score_finalized {
            break;
        }
    }
    let sim = recording.scene.sim();
    assert_eq!(
        sim.session().outcome_request(),
        Some(HouseOutcomeKind::Victory)
    );
    assert!(!sim.terminal_score_snapshot().unwrap().rows.is_empty());
    // A last service changes the final shared hash without a new frame.
    let last_checkpoint = recording.log.ticks.last().unwrap().state_hash;
    recording.service(ScenarioServiceInput::Pause);
    assert_ne!(last_checkpoint, Some(recording.scene.sim().state_hash()));
    let decoded = recording.roundtrip();
    let startup = decoded.standalone_startup().unwrap();
    assert!(matches!(
        startup.blueprint().launch(),
        ReplayLaunch::Campaign(_)
    ));
    assert_eq!(startup.rule_policy(), policy);
    assert_eq!(startup.control_grants(), &grants);
    recording.verify(&root, map_path, &decoded);
}
