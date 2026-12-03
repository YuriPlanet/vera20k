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

/// `[MPColors] Color=` carries the client's colour index: YR's eight
/// priorities and VERA's extra lobby colours 9..30, or a `[Colors]` entry
/// when a Phobos build admits SkirmishUnlimitedColors. Priority 8 is the
/// observer's.
#[test]
fn spawn_colour_index_width_follows_the_phobos_capability() {
    assert!(SpawnRequest::parse(SKIRMISH).is_ok());
    let color = |value: u32| {
        SpawnRequest::parse(&SKIRMISH.replacen("Color=2", &format!("Color={value}"), 1))
    };
    assert!(color(9).is_ok() && color(30).is_ok());
    assert_eq!(color(8).is_ok(), crate::rules::PHOBOS_ENABLED);
    assert_eq!(color(31).is_ok(), crate::rules::PHOBOS_ENABLED);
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
    format!(
        "[Relay]\nAddress=203.0.113.5:5000\nMatchId=11111111-1111-1111-1111-111111111111\n\
         PlayerId=22222222-2222-2222-2222-222222222222\nTicket={}\nPacketKey={}\nPayloadKey={}\n\
         OrderingCertificate={}\nServiceUrl=https://match.example.com/\nToken=bearer-secret\n",
        encode(&ticket),
        encode(&[5; 32]),
        encode(&[7; 32]),
        encode(&certificate)
    )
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
