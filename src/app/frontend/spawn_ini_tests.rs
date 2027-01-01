use super::*;

// Field layout and zero-based house/start values follow the client's
// GameLobbyBase.WriteSpawnIni and AllianceHolder.WriteAlliances. These exercise
// the adapter into production launch types, not a second parser/model.
const SKIRMISH: &str = "\
[Settings]
Name=玩家 zzh
Scenario=spawnmap.ini
PlayerCount=1
Side=0
Color=2
AIPlayers=2
Seed=-2147483648
GameSpeed=1
SpecialHouseIsAlly=No
Credits=5000
Superweapons=No
AlliesAllowed=Yes
[HouseHandicaps]
Multi2=0
Multi3=2
[HouseCountries]
Multi2=8
Multi3=9
[HouseColors]
Multi2=1
Multi3=5
[SpawnLocations]
Multi1=3
Multi2=0
[Multi1_Alliances]
HouseAllyOne=1
[Multi2_Alliances]
HouseAllyOne=0
";

#[test]
fn offline_launch_resolves_nested_windows_map_paths_before_mode_admission() {
    use crate::map::source::test_support::TestDirectory;

    let directory = TestDirectory::new("spawn-nested");
    let map = directory.path().join("Maps/Standard/delta.map");
    std::fs::create_dir_all(map.parent().unwrap()).unwrap();
    std::fs::write(&map, b"[Basic]\nName=Delta\n").unwrap();
    let text = SKIRMISH.replace("spawnmap.ini", r"Maps\Standard\delta.map");
    directory.write("spawn.ini", text.as_bytes());
    let request = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    let SpawnGame::Skirmish(session) = request.admit_loaded_modes(&[]).unwrap().game else {
        panic!("expected skirmish")
    };
    assert_eq!(session.selected_map_file.as_deref().map(Path::new), Some(map.as_path()));
}

#[test]
fn vera_seat_from_launcher_preserves_brutal_and_rejects_unknown_codes() {
    let text = SKIRMISH.replace("Multi3=2", "Multi3=3");
    let SpawnGame::Skirmish(session) = SpawnRequest::parse(&text).unwrap().game else {
        panic!("expected skirmish")
    };
    assert_eq!(session.opponents[0].difficulty, AiDifficulty::Hard);
    assert_eq!(session.opponents[1].difficulty, AiDifficulty::Vera);
    assert_eq!(session.opponents[1].difficulty.as_i32(), 0);
    assert!(SpawnRequest::parse(&SKIRMISH.replace("Multi3=2", "Multi3=4")).is_err());
}

#[test]
fn offline_cheats_are_explicit_and_optional() {
    assert_eq!(SpawnRequest::parse(SKIRMISH).unwrap().offline_cheats, None);
    for (flag, value) in [("Yes", true), ("No", false)] {
        let text = SKIRMISH.replace("GameSpeed=1", &format!("OfflineCheats={flag}"));
        assert_eq!(SpawnRequest::parse(&text).unwrap().offline_cheats, Some(value));
    }
}

#[test]
fn client_skirmish_preserves_roster_options_and_native_indices() {
    let request = SpawnRequest::parse(SKIRMISH).unwrap();
    assert_eq!(request.seed, Some(0x8000_0000));
    assert_eq!(request.game_speed, 1);
    let SpawnGame::Skirmish(session) = request.game else {
        panic!("expected skirmish")
    };
    assert_eq!(session.humans[session.local_player_index].name, "玩家 zzh");
    assert_eq!(session.selected_map_file.as_deref(), Some("spawnmap.ini"));
    assert_eq!(session.local_slot().country, LaunchCountry::America);
    assert_eq!(session.local_slot().color_index, 2);
    assert_eq!(
        session.local_slot().start_position,
        LaunchStartPosition::Position(3)
    );
    assert_eq!(session.opponents[0].country, LaunchCountry::Russia);
    assert_eq!(session.opponents[0].difficulty, AiDifficulty::Hard);
    assert_eq!(
        session.opponents[0].start_position,
        LaunchStartPosition::Position(0)
    );
    assert_eq!(session.opponents[1].country, LaunchCountry::Yuri);
    assert_eq!(session.opponents[1].difficulty, AiDifficulty::Easy);
    assert_eq!(
        session.opponents[1].start_position,
        LaunchStartPosition::Auto
    );
    assert_eq!(session.local_slot().team, session.opponents[0].team);
    assert_eq!(session.local_slot().team, LaunchTeam::Team(0));
    assert_eq!(session.opponents[1].team, LaunchTeam::None);
    assert_eq!(session.required_start_count(), 3);
    assert_eq!(session.pre_fill_house_roster().created_house_count(), 5);
    assert!(session.house_roster_is_consistent());
    assert_eq!(session.options.starting_credits, 5000);
    assert!(!session.options.super_weapons);
    assert!(session.options.ally_change_allowed);
    // These defaults intentionally differ from VERA's lobby defaults.
    assert_eq!(session.options.unit_count, 0);
    assert_eq!(session.options.default_ai_difficulty, 1);
    assert!(!session.options.short_game);
    assert!(!session.options.crates);
    assert!(!session.options.build_off_ally);
}

#[test]
fn client_campaign_uses_human_difficulty_and_not_catalog_index() {
    let request = SpawnRequest::parse("\u{feff}[Settings]\nIsSinglePlayer=Yes\nScenario=ALL03MD.MAP\nCampaignID=-1\nSide=0\nRa2Mode=False\nGameSpeed=2\nDifficultyModeHuman=2\nDifficultyModeComputer=0\n").unwrap();
    assert_eq!(request.seed, None);
    assert_eq!(request.game_speed, 2);
    let SpawnGame::Campaign(campaign) = request.game else {
        panic!("expected campaign")
    };
    assert_eq!(campaign.scenario, "ALL03MD.MAP");
    assert_eq!(campaign.campaign_id, -1);
    assert_eq!(campaign.side, 0);
    assert_eq!(campaign.difficulty, 2);
    assert!(!campaign.build_off_ally);
    assert!(
        SpawnRequest::parse(
            "[Settings]\nIsSinglePlayer=Yes\nDifficultyModeHuman=1\nDifficultyModeComputer=0"
        )
        .is_err(),
        "PlayerAlwaysOnNormal must not silently change computer difficulty"
    );
}

/// A single-player launch whose one human watches, as the Skirmish page's
/// Observer: two AI or more play each other, and the spectator takes the
/// observer's colour and no start. One AI alone is no match to watch.
#[test]
fn a_lone_spectator_watches_two_ai_offline() {
    let watching = SKIRMISH
        .replace("[SpawnLocations]\nMulti1=3\n", "[SpawnLocations]\n")
        .replace(
            "[Multi1_Alliances]\nHouseAllyOne=1\n[Multi2_Alliances]\nHouseAllyOne=0\n",
            "",
        )
        + "[IsSpectator]\nMulti1=yes\n";
    let request = SpawnRequest::parse(&watching).unwrap();
    let SpawnGame::Skirmish(session) = request.game else {
        panic!("expected an offline skirmish")
    };
    assert!(session.local_player().is_observer());
    assert_eq!(
        session.local_slot().color_index,
        crate::rules::skirmish_colors::OBSERVER_PRIORITY
    );
    assert_eq!(
        session.local_slot().start_position,
        LaunchStartPosition::Auto
    );
    assert_eq!(session.opponents.len(), 2);
    let lone_ai = watching
        .replace("AIPlayers=2", "AIPlayers=1")
        .replace("Multi3=2\n", "")
        .replace("Multi3=9\n", "")
        .replace("Multi3=5\n", "");
    let error = SpawnRequest::parse(&lone_ai).unwrap_err().to_string();
    assert!(error.contains("at least two AI players"), "{error}");
}

/// A plain VERA `Color=` carries a lobby priority: YR's eight
/// priorities and VERA's extra lobby colours 9..30. Priority 8 is the
/// observer's.
#[test]
fn spawn_colour_index_admits_lobby_colours_and_rejects_observer() {
    assert!(SpawnRequest::parse(SKIRMISH).is_ok());
    let color = |value: u32| {
        SpawnRequest::parse(&SKIRMISH.replacen("Color=2", &format!("Color={value}"), 1))
    };
    assert!(color(9).is_ok() && color(30).is_ok());
    assert!(color(8).is_err());
    assert!(color(31).is_err());
}

/// One participant's multiplayer file (docs/en/spawn.md): every human `P{s}`
/// has SourceIndex `s`; this file is written by source `local`, so its
/// `[OtherK]` lists the remaining sources in ascending order.
fn network_spawn(count: usize, local: usize, extra: &str) -> String {
    let color = |source: usize| if count <= 8 { source } else { source % 8 };
    let mut text = format!(
        "[Settings]\nName=P{local}\nSide={}\nColor={}\nPlayerCount={count}\nSourceIndex={local}\n\
         Seed=77\nSpecialHouseIsAlly=No\nPort=1300\n",
        local % 10,
        color(local)
    );
    for (other, source) in (0..count).filter(|&source| source != local).enumerate() {
        text.push_str(&format!(
            "[Other{}]\nName=P{source}\nSide={}\nColor={}\nSourceIndex={source}\nIp=10.0.0.{}\n",
            other + 1,
            source % 10,
            color(source),
            source + 1
        ));
        if source != 1 {
            text.push_str(&format!("Port={}\n", 1234 + source));
        }
    }
    text + extra
}

fn parse_network(text: &str) -> NetworkSpawn {
    match SpawnRequest::parse(text).unwrap().game {
        SpawnGame::Network(network) => *network,
        other => panic!("expected a network spawn, got {other:?}"),
    }
}

fn relay_section(source: u8, sources_mask: u32) -> String {
    relay_section_at(source, sources_mask, 45)
}

/// A `[Relay]` section whose ordering certificate runs `tick_hz`.
fn relay_section_at(source: u8, sources_mask: u32, tick_hz: u16) -> String {
    use crate::net::udp::{OrderingCertificate, RelayTicket, test_support::SecretKey};
    use base64::Engine;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let key = SecretKey::new([9; 32]);
    let ticket = RelayTicket {
        room: [0x11; 16],
        player: [0x22; 16],
        source,
        generation: 1,
        expires: 300,
        nonce: [3; 16],
    }
    .sign(&key)
    .unwrap();
    let certificate = OrderingCertificate {
        room: [0x11; 16],
        sources_mask,
        tick_hz,
        expires: 86400,
        pacing: Default::default(),
        ordered_alone: false,
    }
    .sign(&key)
    .unwrap();
    let section = format!(
        "[Relay]\nAddress=203.0.113.5:5000\nMatchId=11111111-1111-1111-1111-111111111111\n\
         PlayerId=22222222-2222-2222-2222-222222222222\nTicket={}\nPacketKey={}\nPayloadKey={}\n\
         OrderingCertificate={}\nServiceUrl=https://match.example.com/\n",
        encode(&ticket),
        encode(&[5; 32]),
        encode(&[7; 32]),
        encode(&certificate)
    );
    // The parser requires a nonempty player marker. Use a synthetic one
    // derived from the same player index as the rest of this fixture.
    String::from_utf8(crate::util::ini_writer::set_ini_values(
        section.as_bytes(),
        "Relay",
        &[("Token", &format!("fixture-player-{source}"))],
    ))
    .unwrap()
}

#[test]
fn relay_spawn_admission_timeout_defaults_to_a_minute_and_honors_overrides() {
    let text = network_spawn(2, 1, &relay_section(1, 0b11));
    for (extra, seconds) in [
        ("", 60),
        ("AdmissionTimeout=30", 30),
        ("AdmissionTimeout=180", 180),
    ] {
        let game = parse_network(&format!("{text}\n{extra}\n"));
        let SpawnTransport::Relay(relay) = game.transport else {
            panic!("relay transport")
        };
        assert_eq!(relay.admission_timeout.as_secs(), seconds);
    }
    for invalid in [29, 181] {
        assert!(SpawnRequest::parse(&format!("{text}\nAdmissionTimeout={invalid}\n")).is_err());
    }
}

#[test]
fn spawn_ini_accepts_ipv6_direct_peer_and_relay_addresses() {
    let direct = network_spawn(2, 0, "").replace("Ip=10.0.0.2", "Ip=2001:db8::2");
    let network = parse_network(&direct);
    let SpawnTransport::Direct(spawn) = network.transport else {
        panic!("direct transport")
    };
    assert_eq!(spawn.local_port, 1300);
    assert_eq!(
        spawn.peers,
        vec![None, Some("[2001:db8::2]:1234".parse().unwrap())]
    );
    let invalid = network_spawn(2, 0, "").replace("Ip=10.0.0.2", "Ip=224.0.0.1");
    assert!(SpawnRequest::parse(&invalid).is_err());

    let mapped = network_spawn(2, 0, "").replace("Ip=10.0.0.2", "Ip=::ffff:10.0.0.2");
    let network = parse_network(&mapped);
    let SpawnTransport::Direct(spawn) = network.transport else {
        panic!("direct transport")
    };
    assert_eq!(
        spawn.peers,
        vec![
            None,
            Some(SocketAddr::from((Ipv4Addr::new(10, 0, 0, 2), 1234)))
        ]
    );

    let scoped = network_spawn(2, 0, "").replace("Ip=10.0.0.2", "Ip=fe80::1%3");
    let network = parse_network(&scoped);
    let SpawnTransport::Direct(spawn) = network.transport else {
        panic!("direct transport")
    };
    assert_eq!(
        spawn.peers,
        vec![
            None,
            Some(SocketAddr::V6(std::net::SocketAddrV6::new(
                "fe80::1".parse().unwrap(),
                1234,
                0,
                3
            )))
        ]
    );

    for invalid in [
        "::",
        "ff02::1",
        "fe80::1",
        "fe80::1%0",
        "::ffff:255.255.255.255",
        "::ffff:255.255.255.255%3",
        "::ffff:224.0.0.1%3",
        "2001:db8::2%3",
    ] {
        let text = network_spawn(2, 0, "").replace("Ip=10.0.0.2", &format!("Ip={invalid}"));
        assert!(
            SpawnRequest::parse(&text).is_err(),
            "{invalid} must not be a direct peer"
        );
    }

    let relay = network_spawn(2, 0, &relay_section(0, 0b11))
        .replace("Address=203.0.113.5:5000", "Address=[2001:db8::5]:5000");
    let network = parse_network(&relay);
    let SpawnTransport::Relay(spawn) = network.transport else {
        panic!("relay transport")
    };
    assert_eq!(spawn.address, "[2001:db8::5]:5000".parse().unwrap());
    for invalid in ["[fe80::1]:5000", "[::1]:0", "[::ffff:224.0.0.1]:5000"] {
        let text = relay.replace("[2001:db8::5]:5000", invalid);
        assert!(SpawnRequest::parse(&text).is_err(), "{invalid}");
    }
}

#[test]
fn one_human_with_ai_uses_the_certified_relay_transport() {
    let text = network_spawn(1, 0, &relay_section(0, 1)).replacen(
        "[Settings]\n",
        "[Settings]\nAIPlayers=1\n",
        1,
    );
    let text = format!(
        "{text}\n[HouseHandicaps]\nMulti2=2\n[HouseCountries]\nMulti2=1\n[HouseColors]\nMulti2=1\n"
    );
    let request = SpawnRequest::parse(&text).unwrap();
    let SpawnGame::Network(network) = request.game else {
        panic!("one human plus AI must keep the relay service lifecycle")
    };
    assert_eq!(network.session.humans.len(), 1);
    assert_eq!(network.session.opponents.len(), 1);
    assert!(matches!(network.transport, SpawnTransport::Relay(_)));
}

/// docs/en/spawn.md "Shared starts": two humans on one start control one
/// House. With no AI, Cooperative's partners still make the two playing
/// participants a launch needs, as a VERA room's Start Game counts them;
/// in Battle the one House alone is refused.
#[test]
fn cooperative_partners_on_one_start_count_as_two_players() {
    let battle = network_spawn(
        2,
        0,
        &format!(
            "{}[SpawnLocations]\nMulti1=0\nMulti2=0\n",
            relay_section(0, 0b11)
        ),
    );
    let cooperative = battle.replacen("[Settings]\n", "[Settings]\nGameMode=3\n", 1);
    let session = parse_network(&cooperative).session;
    let leaders: Vec<_> = session
        .humans_with_house_leaders()
        .map(|(.., leader)| leader)
        .collect();
    assert_eq!(leaders, [0, 0]);
    let refused = SpawnRequest::parse(&battle).unwrap_err();
    assert!(format!("{refused:#}").contains("at least two playing participants"));
}

#[test]
fn network_ai_houses_follow_every_human() {
    let session = parse_network(
        &network_spawn(
            3,
            1,
            "[HouseHandicaps]\nMulti4=1\nMulti6=0\n[HouseCountries]\nMulti4=3\nMulti6=4\n\
         [HouseColors]\nMulti4=6\nMulti6=7\n[SpawnLocations]\nMulti6=20\n",
        )
        .replacen("[Settings]\n", "[Settings]\nAIPlayers=2\n", 1),
    )
    .session;
    let rows: Vec<_> = session
        .opponents
        .iter()
        .map(|ai| ai.raw_slot_index)
        .collect();
    assert_eq!(rows, [3, 5]);
    assert_eq!(session.opponents[0].difficulty, AiDifficulty::Normal);
    assert_eq!(
        session.opponents[1].start_position,
        LaunchStartPosition::Position(20)
    );
    assert_eq!(session.required_start_count(), 5);
    assert!(session.house_roster_is_consistent());
    // A human's house is never an AI slot.
    let human_ai = network_spawn(3, 1, "[HouseHandicaps]\nMulti3=1\n").replacen(
        "[Settings]\n",
        "[Settings]\nAIPlayers=1\n",
        1,
    );
    assert!(SpawnRequest::parse(&human_ai).is_err());
}

#[test]
fn single_player_spawn_keeps_its_offline_admission() {
    let SpawnGame::Skirmish(session) = SpawnRequest::parse(SKIRMISH).unwrap().game else {
        panic!("single-player skirmish")
    };
    assert_eq!(session.humans.len(), 1);
    assert_eq!(session.humans[0].raw_slot_index, Some(0));
    let rows: Vec<_> = session
        .opponents
        .iter()
        .map(|ai| ai.raw_slot_index)
        .collect();
    assert_eq!(rows, [1, 2]);
    for append in [relay_section(0, 1), "[Other12]\nName=Remote\n".into()] {
        assert!(SpawnRequest::parse(&format!("{SKIRMISH}\n{append}")).is_err());
    }
    // A start past the eight retail waypoints is admitted.
    let far = SKIRMISH.replacen("Multi2=0\n[Multi1", "Multi2=8\n[Multi1", 1);
    assert!(SpawnRequest::parse(&far).is_ok());
}

#[test]
fn a_resume_names_the_agreed_timing_of_every_player() {
    let text = network_spawn(2, 1, &relay_section(1, 0b11));
    let relay = |text: &str| {
        let SpawnGame::Network(network) = SpawnRequest::parse(text)?.game else {
            panic!("network spawn")
        };
        let SpawnTransport::Relay(relay) = network.transport else {
            panic!("relay transport")
        };
        Ok::<_, anyhow::Error>(relay)
    };
    assert_eq!(relay(&text).unwrap().resume, None);
    let resumed = text.replacen(
        "[Relay]\n",
        "[Relay]\nResumePings=12,30\nResumeCursor=2\n",
        1,
    );
    assert_eq!(
        relay(&resumed).unwrap().resume,
        Some(RelayResume {
            pings: vec![12, 30],
            cursor: 2
        })
    );
    let short = text.replacen("[Relay]\n", "[Relay]\nResumePings=12\nResumeCursor=2\n", 1);
    assert!(relay(&short).is_err());
}

/// docs/en/spawn.md "Online rooms": a new launch reads its launcher's
/// session events after the launcher's own reading ended.
#[test]
fn a_launch_reads_the_session_events_after_the_launchers_cursor() {
    let text = network_spawn(2, 1, &relay_section(1, 0b11));
    let relay = |text: &str| {
        let SpawnGame::Network(network) = SpawnRequest::parse(text)?.game else {
            panic!("network spawn")
        };
        let SpawnTransport::Relay(relay) = network.transport else {
            panic!("relay transport")
        };
        Ok::<_, anyhow::Error>(relay)
    };
    assert_eq!(relay(&text).unwrap().cursor, 0);
    assert!(!relay(&text).unwrap().back_to_room);
    let read_on = text.replacen("[Relay]\n", "[Relay]\nCursor=4096\nBackToRoom=Yes\n", 1);
    let parsed_read_on = relay(&read_on).unwrap();
    assert_eq!(parsed_read_on.cursor, 4096);
    assert!(parsed_read_on.back_to_room);
    let explicit_no = text.replacen("[Relay]\n", "[Relay]\nBackToRoom=No\n", 1);
    assert!(!relay(&explicit_no).unwrap().back_to_room);
    let resumed_back = text.replacen(
        "[Relay]\n",
        "[Relay]\nResumePings=12,30\nResumeCursor=2\nBackToRoom=Yes\n",
        1,
    );
    let parsed_resumed_back = relay(&resumed_back).unwrap();
    assert!(parsed_resumed_back.back_to_room);
    assert_eq!(
        parsed_resumed_back.resume,
        Some(RelayResume {
            pings: vec![12, 30],
            cursor: 2,
        })
    );
    let watch_ticket = {
        use crate::net::udp::{RelayWatchTicket, test_support::SecretKey};
        use base64::Engine;
        let ticket = RelayWatchTicket {
            room: [0x11; 16],
            watcher: [0x22; 16],
            expires: 300,
            nonce: [4; 16],
            delay_seconds: 0,
        }
        .sign(&SecretKey::new([9; 32]))
        .unwrap();
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(ticket)
    };
    let watch_text = text
        .lines()
        .map(|line| {
            if line.starts_with("Ticket=") {
                format!("Ticket={watch_ticket}")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert!(relay(&watch_text).unwrap().watch);
    let watch_back = watch_text.replacen("[Relay]\n", "[Relay]\nBackToRoom=Yes\n", 1);
    assert!(
        relay(&watch_back)
            .unwrap_err()
            .to_string()
            .contains("BackToRoom cannot go with a watch ticket")
    );
    let watch_keeps = watch_text.replacen("[Relay]\n", "[Relay]\nLeaveKeepsPlace=No\n", 1);
    assert!(
        relay(&watch_keeps)
            .unwrap_err()
            .to_string()
            .contains("LeaveKeepsPlace cannot go with a watch ticket")
    );
    for bad in [
        "Cursor=-1\n",
        "Cursor=x\n",
        "BackToRoom=maybe\n",
        // A returning process reads from its own cursor.
        "Cursor=5\nResumePings=12,30\nResumeCursor=2\n",
    ] {
        let text = text.replacen("[Relay]\n", &format!("[Relay]\n{bad}"), 1);
        assert!(relay(&text).is_err(), "{bad}");
    }
}

/// docs/en/spawn.md "Coming back": a launcher that lets a player who quits
/// back into the match says so, and offers a watcher no such thing.
#[test]
fn a_launch_knows_whether_a_player_who_quits_can_come_back() {
    let relay = |text: &str| {
        let SpawnGame::Network(network) = SpawnRequest::parse(text)?.game else {
            panic!("network spawn")
        };
        let SpawnTransport::Relay(relay) = network.transport else {
            panic!("relay transport")
        };
        Ok::<_, anyhow::Error>(relay)
    };
    let text = network_spawn(2, 1, &relay_section(1, 0b11));
    let with = |key: &str| text.replacen("[Relay]\n", &format!("[Relay]\n{key}\n"), 1);
    assert!(!relay(&text).unwrap().leave_keeps_place);
    for (line, keeps) in [("LeaveKeepsPlace=Yes", true), ("LeaveKeepsPlace=No", false)] {
        let relay = relay(&with(line)).unwrap();
        assert_eq!(relay.leave_keeps_place, keeps, "{line}");
    }
    assert!(relay(&with("LeaveKeepsPlace=maybe")).is_err());
}

/// docs/en/spawn.md "Online rooms": `[Relay] Room` names the room's options
/// beside the launch file, and the launch plays them whole, the rules
/// spawn.ini has no keys for among them, under the room's map name.
#[test]
fn a_room_file_puts_the_rooms_rules_in_the_launch() {
    use crate::map::source::test_support::TestDirectory;
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let example: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch = example["launch"].clone();
    // The room seats spawn.ini's two people, beside the example's computer
    // player.
    let person = |name: &str, row: u8, color: u8| {
        let mut human = example["launch"]["humans"][0].clone();
        human["name"] = name.into();
        human["raw_slot_index"] = row.into();
        human["slot"]["color_index"] = color.into();
        human["slot"]["start_position"] = "Auto".into();
        human
    };
    launch["humans"] = serde_json::json!([person("P0", 0, 0), person("P1", 1, 2)]);
    launch["opponents"][0]["raw_slot_index"] = 2.into();
    launch["selected_map_file"] = "Room Map.map".into();
    launch["options"]["host_rules"] = serde_json::json!({"terrain_deformation": true});
    launch["options"]["no_harvester_auto_attack"] = true.into();
    launch["options"]["bans"] =
        serde_json::json!({"yuri": true, "france": false, "spy": false, "stolen_tech": true});
    let room = serde_json::json!({
        "official_ruleset": fixture["pin"],
        "revision": 3,
        "options": {"launch": launch},
    });
    let directory = TestDirectory::new("spawn-room");
    directory.write("room.json", room.to_string().as_bytes());
    directory.write("spawnmap.ini", b"[Basic]\nName=Test\n");
    let text = network_spawn(2, 1, &relay_section(1, 0b11)).replacen(
        "[Relay]\n",
        "[Relay]\nRoom=room.json\n",
        1,
    );
    directory.write("spawn.ini", text.as_bytes());
    let request = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    request.check_room_read().unwrap();
    let SpawnGame::Network(network) = request.game else {
        panic!("network spawn")
    };
    assert!(network.plays_room());
    let options = network.session.options.clone();
    assert!(options.host_rules.terrain_deformation);
    assert!(options.no_harvester_auto_attack);
    assert!(options.bans.yuri && options.bans.stolen_tech);
    // Over spawn.ini's own defaults (no AIDifficulty, Credits or ShortGame).
    assert_eq!(options.default_ai_difficulty, 0);
    assert_eq!(options.starting_credits, 5000);
    assert!(options.short_game);
    // The launch's own map file, under the room's name.
    assert!(
        network
            .session
            .selected_map_file
            .as_deref()
            .is_some_and(|file| file.ends_with("spawnmap.ini"))
    );
    let SpawnTransport::Relay(relay) = network.transport else {
        panic!("relay transport")
    };
    let room = relay.room.expect("the room was read");
    assert_eq!(room.map_name(), Some("Room Map.map"));
    assert_eq!(room.official_ruleset.version, "test-yr-1");
    assert_eq!(options, room.launch.options);

    // Its text alone cannot play the room.
    assert!(
        SpawnRequest::parse(&text)
            .unwrap()
            .check_room_read()
            .is_err()
    );
    // Only a file beside the launch file, and one that is there.
    for bad in ["../room.json", "rooms/room.json", "missing.json"] {
        let text = text.replacen("Room=room.json", &format!("Room={bad}"), 1);
        directory.write("bad-spawn.ini", text.as_bytes());
        assert!(
            SpawnRequest::read(&directory.path().join("bad-spawn.ini")).is_err(),
            "{bad}"
        );
    }
}

/// A room's bot seats play (RFC 0001 6j), as its seats do: a launcher's
/// spawn.ini may leave `[HouseBots]` out, or name the room's bots on its
/// computer players in order, which it numbers after its people where the
/// room's host seated the computer player first. Other bots are refused.
#[test]
fn a_room_file_seats_the_rooms_bots() {
    use crate::map::source::test_support::TestDirectory;
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let example: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch = example["launch"].clone();
    let person = |name: &str, row: u8, color: u8| {
        let mut human = example["launch"]["humans"][0].clone();
        human["name"] = name.into();
        human["raw_slot_index"] = row.into();
        human["slot"]["color_index"] = color.into();
        human["slot"]["start_position"] = "Auto".into();
        human
    };
    launch["humans"] = serde_json::json!([person("P0", 0, 0), person("P1", 2, 2)]);
    launch["opponents"][0]["raw_slot_index"] = 1.into();
    launch["selected_map_file"] = "Room Map.map".into();
    let digest = "ab".repeat(32);
    launch["bot_seats"] =
        serde_json::json!([{"raw_slot_index": 1, "file": "alpha.wasm", "sha256": digest}]);
    let room = serde_json::json!({
        "official_ruleset": fixture["pin"],
        "revision": 3,
        "options": {"launch": launch},
    });
    let directory = TestDirectory::new("spawn-room-bots");
    directory.write("room.json", room.to_string().as_bytes());
    directory.write("spawnmap.ini", b"[Basic]\nName=Test\n");
    let base = network_spawn(2, 1, &relay_section(1, 0b11))
        .replacen("[Settings]\n", "[Settings]\nAIPlayers=1\n", 1)
        .replacen("[Relay]\n", "[Relay]\nRoom=room.json\n", 1);
    let read = |extra: &str| {
        directory.write("spawn.ini", (base.clone() + extra).as_bytes());
        SpawnRequest::read(&directory.path().join("spawn.ini"))
    };
    let bots = |request: SpawnRequest| match request.game {
        SpawnGame::Network(network) => network.session.bot_seats().to_vec(),
        _ => panic!("network spawn"),
    };
    let room_bots = [BotSeat {
        raw_slot_index: 1,
        file: "alpha.wasm".into(),
        sha256: digest.clone(),
        policy: Default::default(),
    }];
    // spawn.ini's computer player, after its two people.
    let computer =
        "[HouseHandicaps]\nMulti3=1\n[HouseCountries]\nMulti3=0\n[HouseColors]\nMulti3=4\n";
    assert_eq!(bots(read(computer).unwrap()), room_bots);
    let same =
        format!("{computer}[HouseBots]\nMulti3=alpha.wasm\n[HouseBotDigests]\nMulti3={digest}\n");
    assert_eq!(bots(read(&same).unwrap()), room_bots);
    let other = same.replace(&digest, &"cd".repeat(32));
    let error = format!("{:#}", read(&other).unwrap_err());
    assert!(
        error.contains("Room seats the bots Computer1 alpha.wasm"),
        "{error}"
    );
}

/// A launcher writes the room's people in SourceIndex order and its
/// computer players after them, as `spawn.ini` can (docs/en/spawn.md).
/// The room's host seated them otherwise: a computer player on row 1
/// before Guest joined on row 2, and Watcher past the map's four starts
/// with the observer's colour. The game plays the room's seats, which
/// every in-game player's start check and Houses follow.
#[test]
fn a_room_file_seats_the_rooms_people() {
    use crate::map::source::test_support::TestDirectory;
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let example: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch = example["launch"].clone();
    let player = |name: &str, row: u8, color: u8, country: u8, observer: bool| {
        let role = if observer {
            serde_json::json!("Observer")
        } else {
            serde_json::json!({"Player": {"group": 0}})
        };
        serde_json::json!({
            "name": name, "raw_slot_index": row, "role": role,
            "slot": {"color_index": color, "color_random": false, "country": country,
                     "country_random": false, "start_position": "Auto", "team": "None"},
        })
    };
    launch["humans"] = serde_json::json!([
        player("Host", 0, 2, 0, false),
        player("Guest", 2, 5, 5, false),
        player("Watcher", 4, 8, 0, true),
    ]);
    launch["opponents"][0]["raw_slot_index"] = 1.into();
    let room =
        serde_json::json!({"official_ruleset": fixture["pin"], "options": {"launch": launch}});
    let directory = TestDirectory::new("spawn-room-seats");
    directory.write("room.json", room.to_string().as_bytes());
    directory.write("spawnmap.ini", b"[Basic]\nName=Test\n");
    let text = format!(
        "[Settings]\nName=Guest\nSide=5\nColor=5\nSourceIndex=1\nPlayerCount=3\nSeed=77\n\
         SpecialHouseIsAlly=No\nAIPlayers=1\n\
         [Other1]\nName=Host\nSide=0\nColor=2\nSourceIndex=0\n\
         [Other2]\nName=Watcher\nSide=0\nColor=8\nSourceIndex=2\n\
         [IsSpectator]\nMulti3=yes\n\
         [HouseHandicaps]\nMulti4=2\n[HouseCountries]\nMulti4=0\n[HouseColors]\nMulti4=1\n\
         [SpawnLocations]\nMulti4=2\n\
         {}Room=room.json\n",
        relay_section(1, 0b111)
    );
    directory.write("spawn.ini", text.as_bytes());
    let request = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    let SpawnGame::Network(network) = request.game else {
        panic!("network spawn")
    };
    let session = network.session;
    let SpawnTransport::Relay(relay) = network.transport else {
        panic!("relay transport")
    };
    let room = relay.room.expect("the room was read");
    assert_eq!(session.humans, room.launch.humans);
    assert_eq!(session.opponents, room.launch.opponents);
    assert_eq!(session.local_player_index, 1);
    let rows: Vec<_> = session
        .humans
        .iter()
        .map(|human| human.raw_slot_index)
        .collect();
    assert_eq!(rows, [Some(0), Some(2), Some(4)]);
    assert_eq!(session.opponents[0].raw_slot_index, 1);
    assert_eq!(session.humans[2].slot.color_index, 8);
    // Houses in the room's colour order, the host's first and the
    // spectator's after the players'.
    let roster = session.pre_fill_house_roster();
    let order: Vec<_> = roster
        .human_nodes()
        .iter()
        .map(|node| node.priority)
        .collect();
    assert_eq!(order, [2, 5, 8]);
}

#[test]
fn a_classic_ra2_room_file_sets_ra2_edition_and_stock_ra2_mode() {
    use crate::map::source::test_support::TestDirectory;
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let example: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut pin = fixture["pin"].clone();
    pin["version"] = "ra2-1.006-v1".into();
    pin["files"][0]["name"] = "rules.ini".into();
    pin["files"][1]["name"] = "art.ini".into();
    pin["files"][2]["name"] = "ai.ini".into();
    pin["files"][3]["name"] = "mpbattle.ini".into();

    let mut launch = example["launch"].clone();
    let person = |name: &str, row: u8, color: u8| {
        let mut human = example["launch"]["humans"][0].clone();
        human["name"] = name.into();
        human["raw_slot_index"] = row.into();
        human["slot"]["color_index"] = color.into();
        human["slot"]["start_position"] = "Auto".into();
        human
    };
    launch["humans"] = serde_json::json!([person("P0", 0, 0), person("P1", 1, 2)]);
    launch["opponents"][0]["raw_slot_index"] = 2.into();
    launch["mode"]["override_file"] = "MPBattle.ini".into();
    let room = serde_json::json!({
        "official_ruleset": pin,
        "revision": 1,
        "options": {"launch": launch},
    });
    let directory = TestDirectory::new("spawn-room-ra2");
    directory.write("room.json", room.to_string().as_bytes());
    directory.write("spawnmap.ini", b"[Basic]\nName=Test\n");
    let text = network_spawn(2, 1, &relay_section(1, 0b11)).replacen(
        "[Relay]\n",
        "[Relay]\nRoom=room.json\n",
        1,
    );
    directory.write("spawn.ini", text.as_bytes());

    let request = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    assert_eq!(request.room_ra2_mode(), Some(true));
    let SpawnGame::Network(network) = request.game else {
        panic!("network spawn")
    };
    assert_eq!(network.session.mode.override_file, "MPBattle.ini");

    // Classic RA2 FreeForAll (GameMode=2, MPFreeForAll.ini) allows alliances/teams.
    let mut ffa_pin = fixture["pin"].clone();
    ffa_pin["version"] = "ra2-1.006-v1".into();
    ffa_pin["files"][0]["name"] = "rules.ini".into();
    ffa_pin["files"][1]["name"] = "art.ini".into();
    ffa_pin["files"][2]["name"] = "ai.ini".into();
    ffa_pin["files"][3]["name"] = "mpfreeforall.ini".into();
    let mut ffa_launch = launch.clone();
    ffa_launch["mode"]["id"] = 2.into();
    ffa_launch["mode"]["class"] = "FreeForAll".into();
    ffa_launch["mode"]["override_file"] = "MPFreeForAll.ini".into();
    ffa_launch["mode"]["allies_allowed"] = true.into();
    let ffa_room = serde_json::json!({
        "official_ruleset": ffa_pin,
        "revision": 2,
        "options": {"launch": ffa_launch},
    });
    directory.write("room-ffa.json", ffa_room.to_string().as_bytes());
    let ffa_text = format!(
        "{}[HouseTeams]\nMulti1=0\nMulti2=1\n",
        network_spawn(2, 1, &relay_section(1, 0b11))
            .replacen("[Settings]\n", "[Settings]\nGameMode=2\n", 1)
            .replacen("[Relay]\n", "[Relay]\nRoom=room-ffa.json\n", 1)
    );
    directory.write("spawn-ffa.ini", ffa_text.as_bytes());
    let ffa_request = SpawnRequest::read(&directory.path().join("spawn-ffa.ini")).unwrap();
    assert_eq!(ffa_request.room_ra2_mode(), Some(true));
    let SpawnGame::Network(ffa_net) = ffa_request.game else {
        panic!("network spawn")
    };
    assert_eq!(ffa_net.session.mode.override_file, "MPFreeForAll.ini");
}

#[test]
fn a_room_file_allows_bare_retail_map_name_without_staged_file() {
    use crate::map::source::test_support::TestDirectory;
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tests/fixtures/lobby/official_ruleset.json",
    ))
    .unwrap();
    let example: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch = example["launch"].clone();
    let person = |name: &str, row: u8, color: u8| {
        let mut human = example["launch"]["humans"][0].clone();
        human["name"] = name.into();
        human["raw_slot_index"] = row.into();
        human["slot"]["color_index"] = color.into();
        human["slot"]["start_position"] = "Auto".into();
        human
    };
    launch["humans"] = serde_json::json!([person("P0", 0, 0), person("P1", 1, 2)]);
    launch["opponents"][0]["raw_slot_index"] = 2.into();
    launch["selected_map_file"] = "HECK.MAP".into();
    let room = serde_json::json!({
        "official_ruleset": fixture["pin"],
        "revision": 1,
        "options": {"launch": launch},
    });
    let directory = TestDirectory::new("spawn-room-retail-map");
    directory.write("room.json", room.to_string().as_bytes());
    // Intentionally do NOT stage HECK.MAP beside spawn.ini.
    let text = network_spawn(2, 1, &relay_section(1, 0b11))
        .replacen("[Settings]\n", "[Settings]\nScenario=HECK.MAP\n", 1)
        .replacen("[Relay]\n", "[Relay]\nRoom=room.json\n", 1);
    directory.write("spawn.ini", text.as_bytes());

    let request = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    assert_eq!(request.room_ra2_mode(), Some(false));
    let SpawnGame::Network(network) = request.game else {
        panic!("network spawn")
    };
    assert_eq!(
        network.session.selected_map_file.as_deref(),
        Some("HECK.MAP")
    );

    // A missing staged spawnmap.ini or an unrelated map name is still refused.
    for bad in ["spawnmap.ini", "OTHER.MAP"] {
        let bad_text = text.replacen("Scenario=HECK.MAP\n", &format!("Scenario={bad}\n"), 1);
        directory.write("bad.ini", bad_text.as_bytes());
        let err = SpawnRequest::read(&directory.path().join("bad.ini"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("client map not found"), "{bad}: {err}");
    }
}

/// `[HouseBots]` seats a bot module on a computer player, with its digest
/// from `[HouseBotDigests]` (RFC 0001 6j); the launch carries both, so every
/// network peer's launch names the same bytes. A human's seat, or a bot
/// without its digest, is refused.
#[test]
fn house_bots_seat_a_bot_with_its_digest() {
    let digest = "AB".repeat(32);
    let bots = format!("[HouseBots]\nMulti3=alpha.wasm\n[HouseBotDigests]\nMulti3={digest}\n");
    let request = SpawnRequest::parse(&(SKIRMISH.to_owned() + &bots)).unwrap();
    let SpawnGame::Skirmish(session) = request.game else {
        panic!("expected skirmish")
    };
    assert_eq!(
        session.bot_seats(),
        [BotSeat {
            raw_slot_index: 2,
            file: "alpha.wasm".into(),
            sha256: "ab".repeat(32),
            policy: Default::default(),
        }]
    );
    let json = serde_json::to_value(&*session).unwrap();
    assert_eq!(json["bot_seats"][0]["file"], "alpha.wasm");
    assert_eq!(
        serde_json::from_value::<SkirmishLaunchSession>(json).unwrap(),
        *session
    );
    let SpawnGame::Skirmish(plain) = SpawnRequest::parse(SKIRMISH).unwrap().game else {
        panic!("expected skirmish")
    };
    assert!(
        serde_json::to_value(&*plain)
            .unwrap()
            .get("bot_seats")
            .is_none()
    );

    let human = bots.replace("Multi3", "Multi1");
    assert!(SpawnRequest::parse(&(SKIRMISH.to_owned() + &human)).is_err());
    let no_digest = "[HouseBots]\nMulti3=alpha.wasm\n";
    assert!(SpawnRequest::parse(&(SKIRMISH.to_owned() + no_digest)).is_err());
    // A key in another case is refused, not read as no bot.
    let lower = bots.replace("Multi3", "multi3");
    assert!(SpawnRequest::parse(&(SKIRMISH.to_owned() + &lower)).is_err());
}

/// docs/en/spawn.md "Start probe": a preview reads the launch and its map as
/// the launch does, without the relay grant a lobby renders it before it
/// grants one, and never as a room.
#[test]
fn a_preview_reads_the_launch_without_its_transport() {
    use crate::map::source::test_support::TestDirectory;
    let directory = TestDirectory::new("spawn-preview");
    directory.write("spawnmap.ini", b"[Basic]\nName=Test\n");
    directory.write(
        "spawn.ini",
        network_spawn(2, 1, &relay_section(1, 0b11)).as_bytes(),
    );
    // The start probe runs before the lobby grants any transport data.
    let placeholder = "[Relay]\nAddress=unassigned\n";
    directory.write("preview.ini", network_spawn(2, 1, placeholder).as_bytes());
    assert!(SpawnRequest::read(&directory.path().join("preview.ini")).is_err());
    let read = SpawnRequest::read(&directory.path().join("spawn.ini")).unwrap();
    let preview = SpawnRequest::read_preview(&directory.path().join("preview.ini")).unwrap();
    preview.check_room_read().unwrap();
    let (SpawnGame::Network(read), SpawnGame::Network(preview)) = (read.game, preview.game) else {
        panic!("network launches")
    };
    assert!(matches!(preview.transport, SpawnTransport::Preview));
    assert_eq!(
        preview.session.selected_map_file,
        read.session.selected_map_file
    );
    assert_eq!(
        preview.session.local_player_index,
        read.session.local_player_index
    );
    assert_eq!(preview.session.humans.len(), read.session.humans.len());
    assert_eq!(preview.session.mode.id, read.session.mode.id);

    let room = placeholder.replacen("[Relay]\n", "[Relay]\nRoom=room.json\n", 1);
    directory.write("room-preview.ini", network_spawn(2, 1, &room).as_bytes());
    let refused =
        SpawnRequest::read_preview(&directory.path().join("room-preview.ini")).unwrap_err();
    assert!(format!("{refused:#}").contains("cannot play [Relay] Room"));
}

/// H19: the room-owned bot seat is the launch input; its selected host
/// policy survives JSON transport while Compatibility keeps the old shape.
#[test]
fn bot_seat_policy_roundtrips_through_launch_json() {
    use crate::skirmish_launch::{BotSeatPolicy, SkirmishLaunchSession};

    let digest = "AB".repeat(32);
    let bots =
        format!("[HouseBots]\nMulti3=alpha.wasm\n[HouseBotDigests]\nMulti3={digest}\n");
    let request = SpawnRequest::parse(&(SKIRMISH.to_owned() + &bots)).unwrap();
    let SpawnGame::Skirmish(session) = request.game else {
        panic!("expected skirmish");
    };
    assert_eq!(
        session.bot_seats()[0].policy,
        BotSeatPolicy::Compatibility,
        "an old launch without a policy stays Compatibility"
    );
    let mut json = serde_json::to_value(&*session).unwrap();
    assert!(
        json["bot_seats"][0].get("policy").is_none(),
        "Compatibility keeps the historical launch JSON shape"
    );
    json["bot_seats"][0]["policy"] = serde_json::json!("StandardPlayer");
    let standard: SkirmishLaunchSession =
        serde_json::from_value(json).expect("StandardPlayer launch JSON decodes");
    assert_eq!(standard.bot_seats()[0].policy, BotSeatPolicy::StandardPlayer);
    let roundtrip = serde_json::to_value(&standard).expect("StandardPlayer launch re-encodes");
    assert_eq!(
        roundtrip["bot_seats"][0]["policy"],
        serde_json::json!("StandardPlayer"),
        "StandardPlayer is explicit in the transport"
    );
    assert_eq!(
        serde_json::from_value::<SkirmishLaunchSession>(roundtrip).unwrap(),
        standard,
        "a second decode preserves the selected policy and launch"
    );
}

#[test]
fn client_spawn_keeps_contiguous_player_colors_across_mode_admission() {
    use crate::map::source::test_support::TestDirectory;

    let dir = TestDirectory::new("spawn-player-colors");
    let resources = dir.path().join("Resources");
    std::fs::create_dir_all(&resources).unwrap();
    std::fs::write(resources.join("ClientDefinitions.ini"), "[Settings]\n").unwrap();
    let colors = (0..13)
        .map(|i| format!("Shade{i}=10,20,30,{i}\n"))
        .collect::<String>();
    let options = resources.join("GameOptions.ini");
    std::fs::write(&options, format!("[MPColors]\n{colors}")).unwrap();
    dir.write("spawnmap.ini", b"[Basic]\nName=Delta\n");
    let path = dir.path().join("spawn.ini");
    let export = SKIRMISH
        .replace(
            "SpecialHouseIsAlly=No",
            "UIGameMode=Battle\nUIMapName=Delta",
        )
        .replace("Color=2", "Color=8")
        .replace("Multi2=1\nMulti3=5", "Multi2=9\nMulti3=12");
    std::fs::write(&path, &export).unwrap();
    let request = SpawnRequest::read(&path).unwrap();
    for request in [
        request,
        SpawnRequest::read_preview(&path)
            .unwrap()
            .admit_loaded_modes(&[])
            .unwrap(),
    ] {
        let SpawnGame::Skirmish(session) = request.game else {
            panic!("expected skirmish")
        };
        assert_eq!(session.local_slot().color_index, 9);
        assert_eq!(session.opponents[0].color_index, 10);
        assert_eq!(session.opponents[1].color_index, 13);
    }
    // A real observer still owns priority eight.
    let watching = export
        .replace("[SpawnLocations]\nMulti1=3\n", "[SpawnLocations]\n")
        .replace(
            "[Multi1_Alliances]\nHouseAllyOne=1\n[Multi2_Alliances]\nHouseAllyOne=0\n",
            "",
        )
        + "[IsSpectator]\nMulti1=yes\n";
    std::fs::write(&path, watching).unwrap();
    let SpawnGame::Skirmish(session) = SpawnRequest::read(&path).unwrap().game else {
        panic!("expected skirmish")
    };
    assert!(session.local_player().is_observer());
    assert_eq!(session.local_slot().color_index, OBSERVER_PRIORITY);
    assert_eq!(session.opponents[0].color_index, 10);
    for invalid in ["9", "13", "-1"] {
        std::fs::write(
            &path,
            export.replace("Color=8", &format!("Color={invalid}")),
        )
        .unwrap();
        assert!(SpawnRequest::read(&path).is_err());
    }
    // The same directory can host a VERA launcher using native priorities.
    std::fs::write(&path, SKIRMISH.replace("Color=2", "Color=9")).unwrap();
    let SpawnGame::Skirmish(session) = SpawnRequest::read(&path).unwrap().game else {
        panic!("expected skirmish")
    };
    assert_eq!(session.local_slot().color_index, 9);
    std::fs::write(&path, &export).unwrap();
    std::fs::write(
        &options,
        format!("[MPColors]\n{}", colors.replace(",8\n", ",9\n")),
    )
    .unwrap();
    assert!(SpawnRequest::read(&path).is_err());
}

#[test]
fn offline_special_house_default_keeps_network_admission_unchanged() {
    for value in ["", "SpecialHouseIsAlly=Yes"] {
        let offline = SKIRMISH.replace("SpecialHouseIsAlly=No", value);
        assert!(SpawnRequest::parse(&offline).is_ok());
        let online = network_spawn(2, 0, "").replace("SpecialHouseIsAlly=No", value);
        assert!(
            SpawnRequest::parse(&online)
                .unwrap_err()
                .to_string()
                .contains("SpecialHouseIsAlly")
        );
    }
    assert!(
        SpawnRequest::parse(&SKIRMISH.replace("SpecialHouseIsAlly=No", "SpecialHouseIsAlly=?"))
            .is_err()
    );
}
