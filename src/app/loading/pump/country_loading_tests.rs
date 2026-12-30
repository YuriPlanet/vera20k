//! Ares loading boundaries through retained process Rules and the actual
//! external admission, palette decoder, prepared-map and retirement owners.
//! These focused regressions do not certify whole-frame native parity.

use super::*;
use crate::app::process_assets::ProcessAssets;
use crate::map::source::test_support::TestDirectory;

const ROOT: &[u8] = b"[Countries]\n0=PARENT\n1=CHILD\n[Colors]\nFirst=17,128,240\n[PARENT]\nFile.LoadScreen=parent.shp\nFile.LoadScreenPAL=parent.pal\nLoadScreenText.Name=Name:Parent\nLoadScreenText.Color=First\n[CHILD]\nParentCountry=PARENT\nFile.LoadScreen=child.shp\nFile.LoadScreenPAL=child.pal\nLoadScreenText.Name=Name:Child\nLoadScreenText.Color=First\n";

fn fixture() -> (TestDirectory, ProcessAssets, LoadingSession) {
    let dir = TestDirectory::new("ares-country-loading-boundaries");
    dir.write("rulesmd.ini", ROOT);
    dir.write("artmd.ini", b"[Movies]\n");
    dir.write("parent.pal", &[12; 768]);
    dir.write("child.pal", &[20; 768]);
    // An Ares game: its Rules are read the Ares way.
    let manager = AssetManager::from_loose_root_with_ares_for_test(dir.path());
    let mut assets = ProcessAssets::new(
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        false,
    );
    assets.initialize_sources_if_needed(&manager).unwrap();
    assets.return_from_loading(manager);
    let request = crate::app::frontend::spawn_ini::SpawnRequest::parse(
        "[Settings]\nScenario=fixture.map\nSide=1\nColor=0\nSpecialHouseIsAlly=No\nAIPlayers=1\nSeed=77\n[HouseHandicaps]\nMulti2=1\n[HouseCountries]\nMulti2=0\n[HouseColors]\nMulti2=1\n[SpawnLocations]\nMulti1=0\nMulti2=1\n",
    ).unwrap();
    let crate::app::frontend::spawn_ini::SpawnGame::Skirmish(launch) = request.game else {
        panic!("Battle");
    };
    assert!(
        assets
            .native_rules()
            .unwrap()
            .country_loading(launch.local_slot().country.index())
            .is_none()
    );
    crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
        &mut assets,
        &launch,
    );
    assert_eq!(request.seed, Some(77));
    let mut session = LoadingSession::from_request(LoadingRequest::unverified_legacy_skirmish(
        *launch,
        tests::unverified_seed(77),
    ));
    session.job.ra2_dir = Some(dir.path().to_owned());
    session.job.asset_manager = assets.lease_for_loading();
    (dir, assets, session)
}

fn prepare_map(session: &mut LoadingSession) {
    let mut map = crate::map::rmg::emit::empty_map_file(&Default::default(), 32, 32);
    map.basic.new_ini_format = Some(4);
    for (index, rx, ry) in [(0, 20, 24), (1, 42, 46)] {
        map.waypoints
            .insert(index, crate::map::waypoints::Waypoint { index, rx, ry });
    }
    let initial = MapLoadInitial::from_test_map_source(
        map,
        crate::map::source::LoadedMapSource::Loose {
            cache_lease: Default::default(),
            path: "fixture.map".into(),
            payload_len: 0,
            source_sha256: crate::util::sha256::sha256_hex(b"synthetic authored map"),
        },
    );
    let stage = std::mem::replace(
        &mut session.stage,
        LoadingStage::Selected(Box::new(LoadingRequest::generic_map_load("unused"))),
    );
    let LoadingStage::Selected(request) = stage else {
        panic!("selected");
    };
    session.stage = LoadingStage::Prepared(request.prepare_initial(initial).unwrap());
}

fn bind(session: &mut LoadingSession, assets: &ProcessAssets) -> anyhow::Result<()> {
    let startup = session.stage.startup();
    bind_early_country_loading(
        session.native.as_mut().unwrap(),
        startup,
        assets.native_rules().unwrap(),
        session.job.asset_manager.as_ref().unwrap(),
    )
}

#[test]
fn network_replays_skip_outgoing_country_prefix_rules() {
    use crate::app::match_runtime::session::SessionMode;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Skirmish] {
        let (dir, mut assets, previous) = fixture();
        let launch = previous.stage.startup().launch_session().unwrap().clone();
        previous.retire(&mut assets);
        let mut request =
            LoadingRequest::unverified_legacy_skirmish(launch.clone(), tests::unverified_seed(77));
        request.startup = LoadingStartup::Replay {
            launch: Box::new(
                crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch)
                    .unwrap(),
            ),
            local_map: "test.map".into(),
            saved_loads: 0,
            game_mode: mode,
            native_id_prefix: Some(0),
            smudge_placement: Default::default(),
            seed: crate::app::match_bootstrap::MatchSeed {
                value: 77,
                source: crate::app::match_bootstrap::MatchSeedSource::SavedScenario,
                seed_authority_certifying: false,
            },
        };
        let mut session = LoadingSession::from_request(request);
        session.job.ra2_dir = Some(dir.path().to_owned());
        session.job.asset_manager = assets.lease_for_loading();
        bind(&mut session, &assets).unwrap();
        if mode.is_network() {
            // The production initial map loader resets recorded network Rules
            // after the early Country bind and before the optional late prefix.
            assets
                .native_rules_mut_with_tile_cache()
                .0
                .unwrap()
                .reset_for_network_match()
                .unwrap();
        }
        prepare_map(&mut session);
        let LoadingStage::Prepared(prepared) = &mut session.stage else {
            panic!("prepared");
        };
        let mut outgoing = crate::sim::world::Simulation::with_seed(77);
        outgoing.publish_scenario_started();
        prepare_country_loading_prefix(
            &mut assets,
            Some(&mut outgoing),
            prepared,
            session.native.as_mut().unwrap(),
        )
        .unwrap();
        assert_eq!(outgoing.session().started(), mode.is_network(), "{mode:?}");
        assert_eq!(
            prepared.rules_prefix.is_none(),
            mode.is_network(),
            "{mode:?}"
        );
        assert_eq!(
            session
                .native
                .as_ref()
                .unwrap()
                .early_country_loading
                .is_none(),
            mode.is_network(),
            "{mode:?}"
        );
        session.retire(&mut assets);
    }
}
