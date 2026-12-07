//! External campaign admission and ordinary startup against native prefix outputs.
//! Synthetic inputs contain no mod data; full map/gameplay parity is not claimed.

use super::*;
use crate::app::match_bootstrap::{MatchSeedClock, MatchSeedSource};
use crate::rules::campaigns::CampaignRegistry;

#[derive(Default)]
struct CountingClock(usize);

impl MatchSeedClock for CountingClock {
    fn low_u32(&mut self) -> u32 {
        self.0 += 1;
        137
    }
    fn source(&self) -> MatchSeedSource {
        MatchSeedSource::Controlled
    }
    fn seed_authority_certifying(&self) -> bool {
        false
    }
}

fn catalog(ini: &str) -> CampaignRegistry {
    let owner = crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::empty(),
        None,
        IniFile::from_str("[Movies]\n0=END0\n1=END1\n"),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let mut catalog = CampaignRegistry::default();
    catalog.apply_ini(&IniFile::from_str(ini), owner.movies());
    catalog
}

fn request(scenario: &str, side: u8, campaign_id: i32) -> SpawnRequest {
    SpawnRequest::parse(&format!(
        "[Settings]\nIsSinglePlayer=Yes\nScenario={scenario}\nSide={side}\nCampaignID={campaign_id}\nGameSpeed=2\nDifficultyModeHuman=2\nDifficultyModeComputer=0\n"
    )).unwrap()
}

const CUSTOM_CATALOG: &str = "\
[Battles]
0=FIRST
1=SECOND
[FIRST]
CD=2
Scenario=FIRST.MAP
FinalMovie=END0
[SECOND]
CD=1
Scenario=SECOND.MAP
FinalMovie=END1
";

#[test]
fn cncnet_campaign_spawn_explicit_scenario_keeps_first_record_and_physical_identity() {
    use crate::map::source::test_support::TestDirectory;
    let catalog = catalog(CUSTOM_CATALOG);
    let client = TestDirectory::new("cncnet-explicit-campaign");
    for scenario in ["other.Map", "second.Map"] {
        client.write(scenario, b"synthetic path identity fixture");
        for side in [0, 1, 2, 3, 255] {
            client.write("spawn.ini", format!(
                "[Settings]\nIsSinglePlayer=Yes\nScenario={scenario}\nSide={side}\nCampaignID=1\nGameSpeed=2\nDifficultyModeHuman=2\nDifficultyModeComputer=0\n"
            ).as_bytes());
            let request = SpawnRequest::read(&client.path().join("spawn.ini")).unwrap();
            // Only a game read the Ares way reads a campaign Side above 1.
            assert_eq!(request.check_country_limits(false).is_ok(), side <= 1);
            request.check_country_limits(true).unwrap();
            let SpawnGame::Campaign(campaign) = request.game else {
                panic!("campaign request");
            };
            let mut clock = CountingClock::default();
            let startup = campaign
                .prepare_startup(&catalog, request.game_speed, &mut clock)
                .unwrap();
            assert_eq!(
                startup.campaign_index(),
                0,
                "Side/CampaignID/Scenario never select a record"
            );
            assert_eq!(startup.campaign(), catalog.get(0).unwrap());
            assert_eq!(startup.campaign().cd(), 2);
            assert_eq!(startup.campaign().final_movie(), 0);
            assert_eq!(startup.scenario(), scenario.to_ascii_uppercase());
            assert_eq!(
                startup.selected_map_file(),
                client.path().join(scenario).to_str().unwrap()
            );
            assert_eq!(startup.difficulty(), 2);
            assert_eq!(clock.0, 1);
            let restarted = startup.restart(1, 2, &mut clock);
            assert_eq!(restarted.campaign(), startup.campaign());
            assert_eq!(restarted.campaign_index(), 0);
            assert_eq!(restarted.scenario(), startup.scenario());
            assert_eq!(restarted.selected_map_file(), startup.selected_map_file());
            assert!(!restarted.plays_action_movie());
            let next = restarted
                .next_mission(
                    "NEXT.Map".into(),
                    2,
                    1,
                    2,
                    crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                    &mut clock,
                )
                .unwrap();
            assert_eq!(next.campaign_index(), 0);
            assert_eq!(next.campaign(), startup.campaign());
            assert_eq!(next.scenario(), "NEXT.MAP");
            assert_eq!(clock.0, 3);
        }
    }
}

use crate::assets::asset_manager::AssetManager;
use crate::map::source::{map_source_identity, test_support::TestDirectory};

fn client_missions(
    package: &TestDirectory,
    external: &TestDirectory,
) -> (CampaignRegistry, AssetManager) {
    use crate::assets::client_install::ClientInstall;
    use crate::assets::mod_definition::ResourceConfig;
    use crate::util::mod_package::ModFolder;
    for folder in ["Resources", "INI", "Missions"] {
        std::fs::create_dir(package.path().join(folder)).unwrap();
    }
    std::fs::create_dir(external.path().join("Missions")).unwrap();
    package.write(
        "Resources/ClientDefinitions.ini",
        b"[Settings]\nBattleFSFileName=Episodes.ini",
    );
    package.write("INI/Episodes.ini", b"[Battles]\n0=LOCKED\n1=TWO\n2=FLAT\n[LOCKED]\nScenario=Closed.map\nEnabled=no\n[TWO]\nScenario=missions\\open.map\n[FLAT]\nScenario=Flat.map");
    package.write("Flat.map", b"[Basic]\nName=package");
    external.write("Flat.map", b"[Basic]\nName=other");
    package.write("Missions/Open.map", b"authored mission bytes");
    external.write("Missions/Open.map", b"another map in the launch folder");
    let client = ClientInstall::read(package.path()).unwrap().unwrap();
    let catalog = CampaignRegistry::from_client(
        client.campaigns.as_ref().unwrap(),
        &crate::rules::movies::MovieRegistry::default(),
    );
    let resources = ResourceConfig {
        client_install: Some(std::sync::Arc::new(client)),
        mod_folder: Some(ModFolder::loose(package.path().into())),
        ..Default::default()
    };
    let assets =
        AssetManager::from_loose_root_for_test(external.path()).with_mod_sources(&resources);
    (catalog, assets)
}

#[test]
fn client_campaign_spawn_uses_its_admitted_mission_and_nested_map() {
    let package = TestDirectory::new("client-campaign-package");
    let external = TestDirectory::new("client-campaign-spawn");
    let (catalog, assets) = client_missions(&package, &external);
    let mission_bytes = b"authored mission bytes";
    let mut clock = CountingClock::default();
    let spawn = |scenario: &str| {
        let SpawnGame::Campaign(mut campaign) = request(scenario, 0, -1).game else {
            panic!("expected campaign");
        };
        campaign.scenario_directory = Some(external.path().into());
        campaign
    };
    let startup = spawn(r"MISSIONS\OPEN.MAP")
        .prepare_startup(&catalog, 2, &mut clock)
        .unwrap();
    assert_eq!(startup.campaign().id(), "TWO");
    assert_eq!(startup.scenario(), "MISSIONS/OPEN.MAP");
    let name = startup.selected_map_file();
    let map = map_source_identity(external.path(), name, &assets).unwrap();
    let digest = crate::util::sha256::sha256_hex(mission_bytes);
    assert_eq!(
        map.physical_identity(),
        Some((mission_bytes.len(), digest.as_str()))
    );
    std::fs::remove_file(package.path().join("Missions/Open.map")).unwrap();
    assert!(map_source_identity(external.path(), name, &assets).is_err());
    assert!(
        spawn("Closed.map")
            .prepare_startup(&catalog, 2, &mut clock)
            .is_err()
    );
    assert!(
        spawn("Elsewhere/Other.map")
            .prepare_startup(&catalog, 2, &mut clock)
            .is_err()
    );
    // A corrupt or removed loose flat mission cannot fall through to its
    // other copy. A corrupt MIX header forces a map parser error.
    package.write("Flat.map", b"\0\0\0\0\0\0\0\0");
    assert!(
        crate::map::source::load_map_by_name_or_path_with_assets(
            external.path(),
            "Flat.map",
            &assets
        )
        .is_err()
    );
    std::fs::remove_file(package.path().join("Flat.map")).unwrap();
    assert!(map_source_identity(external.path(), "Flat.map", &assets).is_err());

    // Record zero is only metadata for an explicit external scenario.
    external.write("spawnmap.ini", b"generated by a launcher");
    external.write("Missions/Extra.map", b"external mission");
    for (requested, actual) in [
        ("spawnmap.ini", "spawnmap.ini"),
        (r"MISSIONS\EXTRA.MAP", "Missions/Extra.map"),
    ] {
        let copied = spawn(requested)
            .prepare_startup(&catalog, 2, &mut clock)
            .unwrap();
        assert_eq!(copied.campaign_index(), 0);
        assert_eq!(
            Path::new(copied.selected_map_file()),
            external.path().join(actual)
        );
    }
    #[cfg(unix)]
    {
        package.write("Missions/Outside.map", b"present outside the launch root");
        std::os::unix::fs::symlink(
            package.path().join("Missions"),
            external.path().join("Escape"),
        )
        .unwrap();
        assert!(
            spawn("Escape/Outside.map")
                .prepare_startup(&catalog, 2, &mut clock)
                .is_err()
        );
    }
    assert_eq!(clock.0, 3);
}

#[test]
fn restored_external_source_survives_a_disabled_record_and_a_same_named_package_mission() {
    use crate::app::match_bootstrap::PreparedCampaignStartup;
    use crate::map::source::LoadedMapSource;
    use crate::sim::{
        campaign_carry_over::CampaignCarryOver, scenario_session::ScenarioDescriptor,
        world::Simulation,
    };
    let package = TestDirectory::new("restored-mission-package");
    let external = TestDirectory::new("restored-mission-external");
    let (catalog, assets) = client_missions(&package, &external);
    let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
        map_name: "FLAT.MAP".into(),
        ..Default::default()
    });
    sim.session_mut_for_test()
        .initialize_campaign_for_test(0, 3, CampaignCarryOver::CLEARED);
    let restore = |source: &LoadedMapSource| {
        PreparedCampaignStartup::from_saved_scenario(
            &catalog,
            &sim,
            source,
            None,
            Some(external.path()),
            Some(&assets),
        )
    };
    let file = external.path().join("Flat.map");
    let source = map_source_identity(external.path(), file.to_str().unwrap(), &assets).unwrap();
    let restored = restore(&source).unwrap();
    assert_eq!(Path::new(restored.selected_map_file()), file);
    assert_eq!(restored.scenario_directory(), Some(external.path()));

    let mut moved = map_source_identity(external.path(), "Flat.map", &assets).unwrap();
    let LoadedMapSource::Loose { path, .. } = &mut moved else {
        panic!("package file")
    };
    *path = package.path().join("moved/Flat.map");
    assert_eq!(restore(&moved).unwrap().selected_map_file(), "Flat.map");
    package.write("Flat.map", b"changed");
    assert!(restore(&moved).is_none());
}

#[test]
fn cncnet_campaign_spawn_native_start_prefix_keeps_filename_index_and_cd_independent() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/campaign_start_prefix.json",
    ))
    .unwrap();
    let catalog = catalog(CUSTOM_CATALOG);
    for row in native["rows"].as_array().unwrap() {
        let mut clock = CountingClock::default();
        let startup = crate::app::match_bootstrap::prepare_campaign_startup_at_index(
            &catalog,
            row["campaign_index"].as_u64().unwrap() as usize,
            1,
            row["filename"].as_str(),
            None,
            &mut clock,
        )
        .unwrap();
        assert_eq!(
            startup.scenario(),
            row["logical_scenario"].as_str().unwrap()
        );
        assert_eq!(
            startup.campaign_index() as u64,
            row["stored_campaign_index"].as_u64().unwrap()
        );
        assert_eq!(
            i64::from(startup.campaign().cd()),
            row["selected_media_cd"].as_i64().unwrap()
        );
        assert_eq!(
            startup.campaign().id(),
            row["selected_record"]["id"].as_str().unwrap()
        );
        assert_eq!(
            i64::from(startup.campaign().final_movie()),
            row["selected_record"]["final_movie"].as_i64().unwrap()
        );
        assert_eq!(clock.0, 1);
    }
}

#[test]
fn cncnet_campaign_spawn_keeps_ordinary_named_menu_selection() {
    let catalog = catalog(CUSTOM_CATALOG);
    let mut clock = CountingClock::default();
    let startup = crate::app::match_bootstrap::prepare_campaign_startup(
        &catalog, "SECOND", 1, None, None, &mut clock,
    )
    .unwrap();
    assert_eq!(startup.campaign_index(), 1);
    assert_eq!(startup.campaign(), catalog.get(1).unwrap());
    assert_eq!(startup.scenario(), "SECOND.MAP");
    assert_eq!(clock.0, 1);
}

#[test]
fn cncnet_campaign_spawn_empty_catalog_fails_before_seed() {
    let catalog = CampaignRegistry::default();
    for side in [0, 1, 2, 3] {
        let parsed = SpawnRequest::parse(&format!(
            "[Settings]\nIsSinglePlayer=Yes\nScenario=UNKNOWN.MAP\nSide={side}\nCampaignID=1\n"
        ));
        let parsed = parsed.unwrap();
        // Only a game read the Ares way reads a campaign Side above 1.
        assert_eq!(parsed.check_country_limits(false).is_ok(), side <= 1);
        parsed.check_country_limits(true).unwrap();
        let SpawnGame::Campaign(campaign) = parsed.game else {
            panic!("campaign request");
        };
        let mut clock = CountingClock::default();
        assert!(campaign.prepare_startup(&catalog, 2, &mut clock).is_err());
        assert_eq!(clock.0, 0);
    }
    for side in [-1, 256] {
        assert!(
            SpawnRequest::parse(&format!("[Settings]\nIsSinglePlayer=Yes\nSide={side}\n")).is_err()
        );
    }
}

#[test]
fn cncnet_campaign_spawn_unlisted_body_does_not_repair_the_native_catalog() {
    let catalog = catalog(
        "[Battles]\n0=FIRST\n1=BROKEN\n[FIRST]\nCD=2\nScenario=FIRST.MAP\n[TYPO]\nScenario=OTHER.MAP\n",
    );
    assert_eq!(catalog.get(1).unwrap().scenario(), "");
    let SpawnGame::Campaign(campaign) = request("OTHER.MAP", 0, 1).game else {
        panic!("campaign request");
    };
    let mut clock = CountingClock::default();
    let startup = campaign.prepare_startup(&catalog, 2, &mut clock).unwrap();
    assert_eq!(startup.campaign_index(), 0);
    assert_eq!(startup.campaign().id(), "FIRST");
    assert_eq!(startup.scenario(), "OTHER.MAP");
    assert_eq!(catalog.get(1).unwrap().scenario(), "");
    assert_eq!(clock.0, 1);
}
