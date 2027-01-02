use super::*;
use super::auth::{
    build_account_identifier_body, build_delete_account_body, build_reset_password_body,
    build_signin_headers,
};
use super::maps::{build_online_map_preview_url, find_installed_catalog_map_path};
use super::rooms::{
    create_room_payload, join_room_payload, launch_room_json, map_digest_entry,
    normalize_room_password, probed_max_start_waypoints, probed_room_agreement,
    resolve_probed_map_digest, room_probe_error, should_stop_watch_renewal, watch_match_payload,
    GAME_WITHOUT_ROOMS, MAP_WITHOUT_DIGEST,
};
use super::spawn_ini::{is_bare_logical_map_name, official_scenario_override};
use super::ws::{
    find_watch_started_payload, record_watch_started_events, update_session_from_events, AckWatch,
};
use crate::vera_cli::{ProbeMapInfo, ProbeReport, ProbeRoomAgreement};
use reqwest::header::USER_AGENT;
use std::path::PathBuf;


#[test]
fn normalizes_lobby_url_and_builds_ws_url() {
    assert_eq!(
        normalize_lobby_url(Some(" https://lobby.vera20k.org/ ")),
        "https://lobby.vera20k.org"
    );
    assert_eq!(
        build_events_ws_url("https://lobby.vera20k.org/", 42).unwrap(),
        "wss://lobby.vera20k.org/v1/events/stream?after=42"
    );
    assert_eq!(
        build_events_ws_url("http://127.0.0.1:8787", 0).unwrap(),
        "ws://127.0.0.1:8787/v1/events/stream?after=0"
    );
}

/// The game reads `ex_info` as comma tokens through `atol`, the first
/// its version; a room it reads as another version cannot be joined.
#[test]
fn a_room_advertises_the_games_ex_info_version() {
    let fields: Vec<&str> = ROOM_EX_INFO.split(',').collect();
    assert_eq!(fields.len(), 6);
    assert_eq!(fields[0], "25");
    assert!(
        ROOM_EX_INFO.len() <= 40,
        "the game cuts ex_info at 40 bytes"
    );
}

#[test]
fn quick_match_create_sets_game_quick_match_flag_so_in_game_wol_guests_admit_it() {
    let custom = create_room_payload("My Custom Room", 4, "", true, 0, false);
    assert_eq!(custom["channel"]["tournament"], 0);
    assert_eq!(custom["channel"]["game_flags"], 0);
    assert_eq!(custom["channel"]["ex_info"], ROOM_EX_INFO);
    assert!(custom.get("ranked").is_none());

    let unranked = create_room_payload("Fun Room", 4, "pw", false, 0, false);
    assert_eq!(unranked["ranked"], false);
    assert_eq!(unranked["channel"]["game_flags"], 0);

    // Custom tournament rooms keep game_flags=0 so WOL lobby browsers list and admit them.
    let custom_tourney = create_room_payload("Tourney Room", 2, "", true, 1, false);
    assert_eq!(custom_tourney["channel"]["tournament"], 1);
    assert_eq!(custom_tourney["channel"]["game_flags"], 0);

    let qm = create_room_payload("Host's_game", 2, "", true, 1, true);
    assert_eq!(qm["channel"]["tournament"], 1);
    assert_eq!(qm["channel"]["game_flags"], GAME_QUICK_MATCH_FLAG);
    assert_eq!(qm["channel"]["game_flags"], 0x800);
    assert_eq!(qm["channel"]["ex_info"], ROOM_EX_INFO);
    assert!(qm.get("ranked").is_none());
}

#[test]
fn room_password_normalization_matches_engine_across_create_join_and_watch() {
    assert_eq!(normalize_room_password(""), "");
    assert_eq!(normalize_room_password("secret"), "secret");
    assert_eq!(normalize_room_password("my secret pass"), "my_secret_pass");
    assert_eq!(normalize_room_password("my_secret_pass"), "my_secret_pass");
    assert_eq!(normalize_room_password("   "), "___");

    let created = create_room_payload("Locked Room", 4, "my pass", true, 0, false);
    assert_eq!(created["key"], "my_pass");

    let joined = join_room_payload("Locked Room", "my pass");
    assert_eq!(joined["channel"], "Locked Room");
    assert_eq!(joined["key"], "my_pass");

    let watched = watch_match_payload("match-1", Some("my pass"));
    assert_eq!(watched["match_id"], "match-1");
    assert_eq!(watched["key"], "my_pass");

    let watched_spaces = watch_match_payload("match-1", Some("  "));
    assert_eq!(watched_spaces["key"], "__");

    let watched_empty = watch_match_payload("match-1", Some(""));
    assert_eq!(watched_empty["match_id"], "match-1");
    assert!(watched_empty.get("key").is_none());

    let watched_none = watch_match_payload("match-1", None);
    assert_eq!(watched_none["match_id"], "match-1");
    assert!(watched_none.get("key").is_none());
}

#[test]
fn a_room_map_digest_is_the_maps_digest_entry_as_the_game_reads_it() {
    let digest = |text: &str| map_digest_entry(text.as_bytes());
    let map = "[Basic]\r\nName=Dustbowl\r\n\r\n[Digest]\r\n1=yDjtobloP1upAYgA7EqWXX1yiVE=\r\n";
    assert_eq!(digest(map), "yDjtobloP1upAYgA7EqWXX1yiVE=");
    // A comment and padding drop, an empty value is no entry, and another section's `1=` is
    // not it.
    assert_eq!(
        digest("[Other]\n1=no\n[Digest]\n1=\n 1 =  abc ; note\n"),
        "abc"
    );
    // The game's trim can keep a trailing space: "  1 " reads "1 ", which is not `1`.
    assert_eq!(digest("[Digest]\n  1 =padded\n1=plain\n"), "plain");
    // The game keeps at most 31 characters of the value, and a line ends at a NUL.
    let long = "x".repeat(40);
    assert_eq!(digest(&format!("[Digest]\n1={long}\n")), "x".repeat(31));
    assert_eq!(digest("[Digest]\n1=ab\0cd\n"), "ab");
    // Each byte is one character: a Latin-1 value reads as the game reads it.
    assert_eq!(
        map_digest_entry(b"[Digest]\n1=\xe9t\xe9\n"),
        "\u{e9}t\u{e9}"
    );
    // The game drops a last line without its LF.
    assert_eq!(digest("[Digest]\n1=abc"), MAP_WITHOUT_DIGEST);
    assert_eq!(digest("[Digest]\n1=abc\n[Basic]"), "abc");
    // The section name is matched exactly, and a map without the entry reads the game's text.
    assert_eq!(digest("[digest]\n1=abc\n"), MAP_WITHOUT_DIGEST);
    assert_eq!(digest("[Digest]\n2=abc\n"), MAP_WITHOUT_DIGEST);
    assert_eq!(digest(""), MAP_WITHOUT_DIGEST);
}

#[test]
fn resolve_probed_map_digest_prefers_probe_digest_for_retail_mix_and_loose_maps() {
    // Retail MIX map: no loose file on disk (file_digest is empty), probe supplies exact `[Digest]`.
    let mix_map: ProbeMapInfo = serde_json::from_value(json!({
        "file": "XMP03T4.MAP",
        "byte_length": 156269,
        "digest": "oq62Q/p53TRlELkqP5Vwc/W87kk=",
        "source_sha256": "a".repeat(64),
        "effective_digest": "b".repeat(64)
    }))
    .unwrap();
    assert_eq!(
        resolve_probed_map_digest(Some(&mix_map), String::new()),
        "oq62Q/p53TRlELkqP5Vwc/W87kk="
    );
    // Loose map with duplicate/edge-case `[Digest]`: engine probe takes precedence over scan.
    assert_eq!(
        resolve_probed_map_digest(Some(&mix_map), "fallback-digest".to_string()),
        "oq62Q/p53TRlELkqP5Vwc/W87kk="
    );
    // Older engine binary without `map.digest`: falls back cleanly to loose-file scan.
    let legacy_probe: ProbeMapInfo = serde_json::from_value(json!({
        "file": "custom.map",
        "byte_length": 1234,
        "source_sha256": "a".repeat(64),
        "effective_digest": "b".repeat(64)
    }))
    .unwrap();
    assert_eq!(
        resolve_probed_map_digest(Some(&legacy_probe), "fallback-digest".to_string()),
        "fallback-digest"
    );
    assert_eq!(
        resolve_probed_map_digest(None, "fallback-digest".to_string()),
        "fallback-digest"
    );
}

#[test]
fn a_room_probe_on_a_game_without_rooms_says_to_update_it() {
    let refused =
        "vera20k --probe failed: Error: unexpected probe argument \"--room\"; usage: …";
    assert_eq!(room_probe_error(refused), GAME_WITHOUT_ROOMS);
    let other = "vera20k --probe failed: official ruleset download failed";
    assert_eq!(room_probe_error(other), other);
}

#[test]
fn validates_catalog_filenames_safely() {
    assert!(is_safe_catalog_filename("2_Arctic_Circle.yrm"));
    assert!(is_safe_catalog_filename("Heck.MAP"));
    assert!(!is_safe_catalog_filename("../evil.map"));
    assert!(!is_safe_catalog_filename(".hidden.map"));
    assert!(!is_safe_catalog_filename("script.exe"));
}

#[test]
fn extracts_protocol_error_messages_cleanly() {
    let msg = extract_api_error(
        reqwest::StatusCode::CONFLICT,
        r#"{"error":{"code":"name_unavailable","message":"That name is already in use."}}"#,
    );
    assert_eq!(msg, "That name is already in use. (name_unavailable)");
}

#[test]
fn builds_watch_spawn_ini_from_watch_started_payload() {
    let payload = json!({
        "match_id": "11111111-2222-3333-4444-555555555555",
        "seed": 9999,
        "version": "0.4.6:abc",
        "rules_digest": "a".repeat(64),
        "users": [
            { "name": "Alpha", "source_index": 0 },
            { "name": "Bravo", "source_index": 1 }
        ],
        "options": {
            "launch": {
                "humans": [
                    { "country": 0, "color_index": 2 },
                    { "country": 8, "color_index": 1 }
                ],
                "opponents": [],
                "options": { "game_mode": 1, "game_speed": 0, "credits": 10000 }
            }
        },
        "relay": {
            "address": "203.0.113.5:5000",
            "ticket": "watch_ticket_val",
            "packet_key": "pkt_key",
            "payload_key": "pay_key",
            "ordering_certificate": "cert_val"
        }
    });
    let ini = build_watch_spawn_ini(
        &payload,
        "99999999-aaaa-bbbb-cccc-dddddddddddd",
        "https://lobby.vera20k.org",
        "bearer_tok",
    )
    .unwrap();
    assert!(ini.contains("Scenario=spawnmap.ini"));
    assert!(ini.contains("SpecialHouseIsAlly=No"));
    assert!(ini.contains("PlayerCount=2"));
    assert!(ini.contains("[Other1]\nName=Bravo"));
    assert!(ini.contains("[Relay]\nAddress=203.0.113.5:5000"));
    assert!(ini.contains("ServiceUrl=https://lobby.vera20k.org"));
}

#[test]
fn formats_quick_match_matchbot_request_correctly() {
    assert_eq!(
        format_quick_match_request(-2, -2),
        "Match COU=-2, COL=-2, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
    );
    assert_eq!(
        format_quick_match_request(0, 2),
        "Match COU=0, COL=2, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
    );
}

#[test]
fn builds_player_relay_spawn_ini_with_teams_spawns_spectators_ai_and_federation() {
    let game_started = json!({
        "match_id": "22222222-3333-4444-5555-666666666666",
        "seed": 12345,
        "version": "0.4.6:deadbeef",
        "rules_digest": "b".repeat(64),
        "users": [
            { "player_id": "pid-host", "name": "HostPlayer", "source_index": 0 },
            { "player_id": "pid-me", "name": "Halvor", "source_index": 1 },
            { "player_id": "pid-spec", "name": "ObserverKai", "source_index": 2 }
        ],
        "relay": {
            "address": "198.51.100.9:5000",
            "ticket": "player_ticket_v2",
            "packet_key": "pkt_key_2",
            "payload_key": "pay_key_2",
            "source_index": 1,
            "ordering_certificate": "cert_v2",
            "federation": "VO1F_test_roster"
        }
    });
    let host_options = json!({
        "launch": {
            "mode": { "id": 1 },
            "humans": [
                {
                    "name": "HostPlayer",
                    "role": { "Player": { "group": 0 } },
                    "slot": { "country": 0, "color_index": 0, "start_position": { "Position": 1 }, "team": { "Team": 0 } }
                },
                {
                    "name": "Halvor",
                    "role": { "Player": { "group": 0 } },
                    "slot": { "country": 8, "color_index": 2, "start_position": { "Position": 2 }, "team": { "Team": 1 } }
                },
                {
                    "name": "ObserverKai",
                    "role": "Observer",
                    "slot": { "country": 0, "color_index": 8, "start_position": "Auto", "team": "None" }
                }
            ],
            "opponents": [
                { "country": 9, "color_index": 3, "difficulty": "Hard", "start_position": "Auto", "team": { "Team": 1 } }
            ],
            "options": {
                "game_speed": 0,
                "starting_credits": 10000,
                "unit_count": 10,
                "tech_level": 10,
                "short_game": true,
                "super_weapons": false,
                "mcv_redeploy": true,
                "bases": true
            }
        },
        "map_metadata": {
            "display_name": "Heck Freezes Over",
            "source_sha256": "c".repeat(64)
        }
    });
    let ini = build_player_relay_spawn_ini(
        &game_started,
        &host_options,
        "pid-me",
        "Halvor",
        "https://lobby.vera20k.org",
        "tok_secret",
    )
    .unwrap();
    assert!(ini.contains("Name=Halvor\nSide=8\nColor=2\nSourceIndex=1\nPlayerCount=3"));
    assert!(ini.contains("AIPlayers=1"));
    assert!(ini.contains("[Other1]\nName=HostPlayer\nSide=0\nColor=0\nSourceIndex=0"));
    assert!(ini.contains("[Other2]\nName=ObserverKai\nSide=0\nColor=8\nSourceIndex=2"));
    assert!(ini.contains("[IsSpectator]\nMulti3=yes"));
    assert!(ini.contains("[HouseHandicaps]\nMulti4=0"));
    let mut adaptive = host_options.clone();
    adaptive["launch"]["opponents"][0]["difficulty"] = serde_json::json!("Vera");
    let vera_ini = build_player_relay_spawn_ini(
        &game_started,
        &adaptive,
        "pid-me",
        "Halvor",
        "https://lobby.example.org",
        "test",
    )
    .unwrap();
    assert!(vera_ini.contains("[HouseHandicaps]\nMulti4=3"));
    assert!(ini.contains("[SpawnLocations]\nMulti1=2\nMulti2=1\nMulti3=-2\nMulti4=-2"));
    assert!(ini.contains("[HouseTeams]\nMulti1=1\nMulti2=0\nMulti4=1"));
    assert!(ini.contains("Federation=VO1F_test_roster"));
    assert!(ini.contains("AdmissionTimeout=60"));
}

#[test]
fn player_relay_spawn_ini_allows_human_shared_starts_while_deduping_ai_starts() {
    let game_started = json!({
        "match_id": "m-shared",
        "seed": 77,
        "users": [
            { "player_id": "p1", "name": "Host", "source_index": 0 },
            { "player_id": "p2", "name": "CoopMate", "source_index": 1 }
        ],
        "relay": {
            "address": "198.51.100.9:5000",
            "ticket": "t",
            "packet_key": "pk",
            "payload_key": "pl",
            "source_index": 0,
            "ordering_certificate": "c"
        }
    });
    let host_options = json!({
        "launch": {
            "mode": { "id": 1 },
            "humans": [
                { "name": "Host", "role": { "Player": { "group": 0 } }, "slot": { "country": 0, "color_index": 0, "start_position": { "Position": 0 }, "team": { "Team": 0 } } },
                { "name": "CoopMate", "role": { "Player": { "group": 0 } }, "slot": { "country": 1, "color_index": 1, "start_position": { "Position": 0 }, "team": { "Team": 0 } } }
            ],
            "opponents": [
                { "country": 2, "color_index": 2, "difficulty": "Normal", "start_position": { "Position": 0 }, "team": { "Team": 1 } },
                { "country": 3, "color_index": 3, "difficulty": "Hard", "start_position": { "Position": 1 }, "team": { "Team": 1 } }
            ],
            "options": { "game_speed": 8, "starting_credits": 100000 }
        }
    });
    let ini = build_player_relay_spawn_ini(
        &game_started,
        &host_options,
        "p1",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
    )
    .unwrap();
    // Both humans keep Position 0 (shared House); colliding AI falls back to -2 Auto while non-colliding AI keeps Position 1.
    assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=0\nMulti3=-2\nMulti4=1\n"));
    assert!(ini.contains("GameSpeed=8"));
    assert!(ini.contains("Credits=100000"));
}

#[test]
fn parse_match_resume_response_validates_match_id_and_advances_cursor() {
    let resp = json!({
        "match_id": "m-42",
        "cursor": 150,
        "extra_top": "kept",
        "relay": {
            "address": "198.51.100.9:5000",
            "ticket": "new-ticket",
            "federation": null,
            "extra_relay": 7
        }
    });
    let (resume, ev) = parse_match_resume_response(&resp, "m-42", 120).unwrap();
    assert_eq!(resume.match_id, "m-42");
    assert_eq!(resume.cursor, 150);
    assert_eq!(resume.relay.address.as_deref(), Some("198.51.100.9:5000"));
    assert_eq!(resume.relay.ticket.as_deref(), Some("new-ticket"));
    assert_eq!(resume.relay.federation, None);
    let resume_back = serde_json::to_value(&resume).unwrap();
    assert_eq!(resume_back["extra_top"], "kept");
    assert_eq!(resume_back["relay"]["extra_relay"], 7);
    assert_eq!(ev["kind"], "relay_renewed");
    assert_eq!(ev["payload"]["match_id"], "m-42");
    assert_eq!(ev["payload"]["relay"]["ticket"], "new-ticket");

    // Rejects mismatched match_id or regressed cursor
    assert!(parse_match_resume_response(&resp, "m-other", 120).is_err());
    assert!(parse_match_resume_response(&resp, "m-42", 200).is_err());
}

#[test]
fn builds_watch_spawn_ini_with_nested_protocol_v4_slots_teams_ai_spectators_and_no_federation() {
    let watch_started = json!({
        "match_id": "33333333-4444-5555-6666-777777777777",
        "seed": 7777,
        "version": "0.4.7:cafe",
        "rules_digest": "d".repeat(64),
        // Deliberately out-of-order users to confirm ascending source_index sorting
        "users": [
            { "name": "SpecOne", "source_index": 2 },
            { "name": "Bravo", "source_index": 1 },
            { "name": "Alpha", "source_index": 0 }
        ],
        "options": {
            "launch": {
                "mode": { "id": 1, "class": "Battle" },
                "humans": [
                    {
                        "name": "Alpha",
                        "role": { "Player": { "group": 0 } },
                        "slot": { "country": 4, "color_index": 11, "start_position": { "Position": 0 }, "team": { "Team": 0 } }
                    },
                    {
                        "name": "Bravo",
                        "role": { "Player": { "group": 0 } },
                        "slot": { "country": 9, "color_index": 15, "start_position": { "Position": 3 }, "team": { "Team": 1 } }
                    },
                    {
                        "name": "SpecOne",
                        "role": "Observer",
                        // Deliberately malformed start/team on observer to confirm guard strips both
                        "slot": { "country": 0, "color_index": 8, "start_position": { "Position": 2 }, "team": { "Team": 0 } }
                    }
                ],
                "opponents": [
                    { "country": 2, "color_index": 5, "difficulty": "Easy", "start_position": "Auto", "team": { "Team": 1 } }
                ],
                "options": {
                    "game_speed": 1,
                    "starting_credits": 25000,
                    "unit_count": 5,
                    "tech_level": 10,
                    "short_game": false,
                    "super_weapons": true,
                    "mcv_redeploy": false,
                    "bases": true,
                    "crates": true,
                    "bridges_destroyable": false,
                    "build_off_ally": false,
                    "fog_of_war": true,
                    "multi_engineer": true,
                    "harvester_truce": true,
                    "ally_change_allowed": false
                }
            },
            "map_metadata": {
                "display_name": "Bay of Pigs",
                "source_sha256": "e".repeat(64)
            }
        },
        "relay": {
            "address": "203.0.113.8:5000",
            "ticket": "v3_watch_ticket",
            "packet_key": "wpkt",
            "payload_key": "wpay",
            "ordering_certificate": "wcert",
            "federation": "MUST_NOT_APPEAR"
        }
    });
    let ini = build_watch_spawn_ini(
        &watch_started,
        "watcher-uuid-1",
        "https://lobby.vera20k.org",
        "watch_tok",
    )
    .unwrap();
    assert!(ini.contains("Name=Alpha\nSide=4\nColor=11\nSourceIndex=0\nPlayerCount=3"));
    assert!(ini.contains("GameMode=1\nGameSpeed=1\nCredits=25000\nUnitCount=5"));
    assert!(ini.contains("ShortGame=No\nSuperweapons=Yes\nMCVRedeploy=No"));
    assert!(ini.contains("Crates=Yes\nBridgeDestroy=No\nBuildOffAlly=No\nFogOfWar=Yes\nMultiEngineer=Yes\nHarvesterTruce=Yes\nAlliesAllowed=No"));
    assert!(ini.contains("AIPlayers=1"));
    assert!(ini.contains(&format!("ExpectedMapDigest={}", "e".repeat(64))));
    assert!(ini.contains("[Other1]\nName=Bravo\nSide=9\nColor=15\nSourceIndex=1"));
    assert!(ini.contains("[Other2]\nName=SpecOne\nSide=0\nColor=8\nSourceIndex=2"));
    assert!(ini.contains("[IsSpectator]\nMulti3=yes"));
    assert!(ini.contains("[HouseHandicaps]\nMulti4=2"));
    assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=3\nMulti3=-2\nMulti4=-2"));
    assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1\nMulti4=1"));
    assert!(!ini.contains("Multi3=0\n"));
    assert!(ini.contains("PlayerId=watcher-uuid-1"));
    assert!(!ini.contains("Federation="));
    assert!(!ini.contains("ResumePings="));

    // Official retail map fallback uses selected_map_file when staged_map_path is absent
    let official_ini = build_watch_spawn_ini_with_scenario(
        &watch_started,
        "watcher-uuid-1",
        "https://lobby.vera20k.org",
        "watch_tok",
        Some("BAYOPIGS.MAP"),
        RelayRoomKeys::default(),
    )
    .unwrap();
    assert!(official_ini.contains("Scenario=BAYOPIGS.MAP"));
}

#[test]
fn player_relay_spawn_ini_emits_resume_pings_and_cursor_and_rejects_mismatched_ping_count() {
    let gs = json!({
        "match_id": "44444444-5555-6666-7777-888888888888",
        "seed": 42,
        "version": "0.4.7:abc",
        "rules_digest": "f".repeat(64),
        "users": [
            { "player_id": "p0", "name": "Host", "source_index": 0 },
            { "player_id": "p1", "name": "Guest", "source_index": 1 }
        ],
        "relay": {
            "address": "198.51.100.1:5000",
            "ticket": "t",
            "packet_key": "pk",
            "payload_key": "pl",
            "source_index": 0,
            "ordering_certificate": "oc"
        }
    });
    let opts = json!({
        "launch": {
            "mode": { "id": 1 },
            "humans": [
                { "name": "Host", "slot": { "country": 0, "color_index": 0 } },
                { "name": "Guest", "slot": { "country": 1, "color_index": 1 } }
            ],
            "opponents": [],
            "options": { "game_speed": 0, "starting_credits": 10000 }
        }
    });
    let resume = RelayResumeConfig {
        pings: vec![18, 42],
        cursor: 99,
    };
    let ini = build_player_relay_spawn_ini_with_resume(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        Some(&resume),
        RelayRoomKeys::default(),
    )
    .unwrap();
    assert!(ini.contains("ResumePings=18,42\nResumeCursor=99"));

    let bad_resume = RelayResumeConfig {
        pings: vec![18],
        cursor: 99,
    };
    assert!(build_player_relay_spawn_ini_with_resume(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        Some(&bad_resume),
        RelayRoomKeys::default(),
    )
    .is_err());
}

#[test]
fn encodes_vera_changes_header_strictly_and_normalizes_signin_version_headers() {
    let encoded = encode_vera_changes_header(r#"{"mod":"Mental Omega","phobos":true}"#).unwrap();
    assert!(encoded.starts_with("%7B"));
    assert!(encoded.ends_with("%7D"));
    assert!(encoded.contains("Mental%20Omega"));
    assert_eq!(encode_vera_changes_header("%7B%7D").as_deref(), Some("%7B%7D"));
    assert!(encode_vera_changes_header("foo").is_none());
    assert!(encode_vera_changes_header("%ZZ").is_none());
    assert!(encode_vera_changes_header("[1,2,3]").is_none());
    assert!(encode_vera_changes_header(&format!(r#"{{"a":"{}"}}"#, "x".repeat(9000))).is_none());

    let hdrs = build_signin_headers(&SignInRequest {
        lobby_url: None,
        mode: "guest".to_string(),
        nickname: Some("Halvor".to_string()),
        password: None,
        remember: false,
        vera_version: Some("0.4.6:deadbeef1234".to_string()),
        vera_build: Some("0.4.6:deadbeef1234".to_string()),
        ui_lang: Some("en".to_string()),
        vera_changes: Some("{}".to_string()),
    });
    assert_eq!(hdrs.get("vera-version").unwrap(), "0.4.6");
    assert_eq!(hdrs.get("vera-platform").unwrap(), std::env::consts::OS);
    assert_eq!(hdrs.get(USER_AGENT).unwrap(), "VERA20k/0.4.6 multiplayer-client");
    assert_eq!(hdrs.get("vera-build").unwrap(), "0.4.6:deadbeef1234");
    assert_eq!(hdrs.get("vera-changes").unwrap(), "%7B%7D");
    assert_eq!(hdrs.get("vera-all-games").unwrap(), "1");
    assert_eq!(hdrs.get("vera-password-watch").unwrap(), "1");
}

#[test]
fn signin_names_no_game_version_it_does_not_know() {
    let hdrs = build_signin_headers(&SignInRequest {
        lobby_url: None,
        mode: "guest".to_string(),
        nickname: Some("Halvor".to_string()),
        password: None,
        remember: false,
        vera_version: None,
        vera_build: None,
        ui_lang: None,
        vera_changes: None,
    });
    assert!(hdrs.get("vera-version").is_none());
    assert_eq!(hdrs.get(USER_AGENT).unwrap(), "VERA20k-desktop-launcher");
    assert_eq!(hdrs.get("vera-all-games").unwrap(), "1");
    assert_eq!(hdrs.get("vera-password-watch").unwrap(), "1");
}

#[test]
fn watch_renewal_stops_only_on_terminal_auth_and_kick_errors() {
    for err in [
        "unknown_match: No matching active game.",
        "unauthorized",
        "watch_kicked: The host kicked you from watching this game.",
        "watch_banned: The host banned you from watching their games.",
        "HTTP 401 Unauthorized",
        "HTTP 403 Forbidden",
    ] {
        assert!(should_stop_watch_renewal(err), "expected stop on: {err}");
    }
    for err in [
        "HTTP 502 Bad Gateway",
        "HTTP 503 Service Unavailable",
        "connection reset by peer",
        "request timed out",
    ] {
        assert!(!should_stop_watch_renewal(err), "expected retry on: {err}");
    }
}

fn two_player_match(seed: u64) -> (Value, Value) {
    let game_started = json!({
        "match_id": "44444444-5555-6666-7777-888888888888",
        "seed": seed,
        "version": "0.4.7:abc",
        "rules_digest": "f".repeat(64),
        "users": [
            { "player_id": "p0", "name": "Host", "source_index": 0 },
            { "player_id": "p1", "name": "Guest", "source_index": 1 }
        ],
        "relay": {
            "address": "198.51.100.1:5000",
            "ticket": "t",
            "packet_key": "pk",
            "payload_key": "pl",
            "source_index": 0,
            "ordering_certificate": "oc"
        }
    });
    let host_options = json!({
        "launch": {
            "mode": { "id": 1 },
            "humans": [
                { "name": "Host", "slot": { "country": 0, "color_index": 0 } },
                { "name": "Guest", "slot": { "country": 1, "color_index": 1 } }
            ],
            "opponents": [],
            "options": { "game_speed": 0, "starting_credits": 10000 }
        }
    });
    (game_started, host_options)
}

/// The computer plays the base of a player who quits a match with Computer Takeover, so their
/// game may leave them the way back. Every other launch stays as it was.
#[test]
fn only_a_match_with_computer_takeover_keeps_the_place_of_a_player_who_quits() {
    let (gs, off) = two_player_match(42);
    let mut on = off.clone();
    on["launch"]["options"]["computer_takeover"] = json!(true);
    let room = || RelayRoomKeys {
        room: true,
        cursor: Some(4096),
        back_to_room: true,
    };
    for (opts, keys) in [
        (&off, "BackToRoom=Yes\nCursor=4096\n"),
        (&on, "BackToRoom=Yes\nLeaveKeepsPlace=Yes\nCursor=4096\n"),
    ] {
        let ini = build_player_relay_spawn_ini_with_resume(
            &gs,
            opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            None,
            room(),
        )
        .unwrap();
        assert!(ini.contains(keys), "{ini}");
    }
    let watch = build_watch_spawn_ini_with_scenario(
        &json!({
            "match_id": gs["match_id"],
            "seed": gs["seed"],
            "version": gs["version"],
            "rules_digest": gs["rules_digest"],
            "relay": gs["relay"],
            "users": gs["users"],
            "options": on,
        }),
        "watcher-1",
        "https://lobby.vera20k.org",
        "tok",
        None,
        room(),
    )
    .unwrap();
    assert!(!watch.contains("LeaveKeepsPlace="));
}

#[test]
fn relay_spawn_ini_names_the_room_file_and_where_the_launcher_stopped_reading() {
    let (gs, opts) = two_player_match(42);
    let room = RelayRoomKeys {
        room: true,
        cursor: Some(4096),
        back_to_room: false,
    };
    let ini = build_player_relay_spawn_ini_with_resume(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        None,
        room,
    )
    .unwrap();
    assert!(ini.contains("AdmissionTimeout=60\nRoom=room.json\nCursor=4096\n"));

    // A returning game reads after its ResumeCursor, which Cursor cannot go with.
    let resume = RelayResumeConfig {
        pings: vec![18, 42],
        cursor: 99,
    };
    let resumed = build_player_relay_spawn_ini_with_resume(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        Some(&resume),
        room,
    )
    .unwrap();
    assert!(resumed.contains("Room=room.json\nResumePings=18,42\nResumeCursor=99\n"));
    assert!(!resumed.contains("\nCursor="));

    let plain = build_player_relay_spawn_ini(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
    )
    .unwrap();
    assert!(!plain.contains("Room=") && !plain.contains("Cursor="));
}

#[test]
fn relay_spawn_ini_writes_the_lobbys_unsigned_seed_as_spawn_inis_signed_one() {
    for (seed, written) in [
        (42, "Seed=42\n"),
        (4_294_967_295, "Seed=-1\n"),
        (2_147_483_648, "Seed=-2147483648\n"),
    ] {
        let (gs, opts) = two_player_match(seed);
        let ini = build_player_relay_spawn_ini(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
        )
        .unwrap();
        assert!(ini.contains(written), "seed {seed}");
    }
}

#[test]
fn room_file_holds_the_rooms_official_ruleset_and_options() {
    let ruleset = json!({
        "version": "2026.12.1",
        "source_sha256": "a".repeat(64),
        "byte_length": 5,
        "files": []
    });
    let options = json!({
        "launch": { "mode": { "id": 1 } },
        "map_metadata": { "display_name": "Heck Freezes Over" }
    });
    let parse = |text: String| serde_json::from_str::<Value>(&text).unwrap();
    let expected = json!({ "official_ruleset": ruleset, "options": options });

    // An `options` event's payload, revision and all.
    let event = json!({ "revision": 3, "official_ruleset": ruleset, "options": options });
    assert_eq!(parse(room_file_json(&event).unwrap()), expected);
    assert!(room_file_json(&json!({ "options": options })).is_err());
    assert!(room_file_json(&json!({ "official_ruleset": ruleset, "options": {} })).is_err());

    // A launch plays the options its match froze, or the room's last ones when the
    // payload has none; a lobby that pins no ruleset gets no room file.
    let other = json!({ "launch": { "mode": { "id": 2 } } });
    let started = json!({ "official_ruleset": ruleset, "options": options });
    assert_eq!(parse(launch_room_json(&started, &other, 0, false).unwrap()), expected);
    let bare = json!({ "official_ruleset": ruleset });
    assert_eq!(
        parse(launch_room_json(&bare, &other, 0, false).unwrap())["options"],
        other
    );
    assert_eq!(
        launch_room_json(&json!({ "options": options }), &other, 0, false),
        None
    );

    // Quick Match / tournament and watch_started terms are preserved so spawned clients
    // hash the same `wol_tournament` and `quick_coop` state as in-game WOL players.
    let qm_started = parse(launch_room_json(&bare, &options, 1, false).unwrap());
    assert_eq!(qm_started["tournament"], 1);
    assert!(qm_started.get("quick_coop").is_none());

    let watch_qm = json!({
        "official_ruleset": ruleset,
        "options": options,
        "tournament": 1,
        "quick_coop": false
    });
    let watch_qm_doc = parse(launch_room_json(&watch_qm, &Value::Null, 0, false).unwrap());
    assert_eq!(watch_qm_doc["tournament"], 1);
    assert!(watch_qm_doc.get("quick_coop").is_none());

    let watch_coop = json!({
        "official_ruleset": ruleset,
        "options": options,
        "tournament": 0,
        "quick_coop": true
    });
    let watch_coop_doc = parse(launch_room_json(&watch_coop, &Value::Null, 0, false).unwrap());
    assert!(watch_coop_doc.get("tournament").is_none());
    assert_eq!(watch_coop_doc["quick_coop"], true);
}

#[test]
fn update_session_from_events_tracks_room_tournament_across_join_visit_and_leave() {
    let mut sess = ActiveSession {
        lobby_url: "https://lobby.vera20k.org".to_string(),
        player_id: "p1".to_string(),
        nickname: "Host".to_string(),
        token: "tok".to_string(),
        account: false,
        features: vec![],
        motd: None,
        cursor: 0,
        stream_mode: "ws".to_string(),
        active_match_id: None,
        room_tournament: 0,
        room_quick_coop: false,
        watch_started: HashMap::new(),
        requests: Default::default(),
    };

    // Joining a Quick Match room captures tournament=1.
    update_session_from_events(
        &mut sess,
        &[json!({
            "kind": "created",
            "payload": {
                "channel": { "kind": 41, "name": "Host's_game", "tournament": 1, "game_flags": 0x800 }
            }
        })],
    );
    assert_eq!(sess.room_tournament, 1);
    assert!(!sess.room_quick_coop);

    // Visiting Lob_41_2 (visit=true) must not clear the active room's tournament flag.
    update_session_from_events(
        &mut sess,
        &[json!({
            "kind": "joined",
            "payload": {
                "visit": true,
                "channel": { "kind": 0, "name": "Lob_41_2", "tournament": 0, "game_flags": 0 }
            }
        })],
    );
    assert_eq!(sess.room_tournament, 1);
    assert!(!sess.room_quick_coop);

    // Quick Co-op rooms use GAME_QUICK_MATCH (0x800) with tournament=0.
    update_session_from_events(
        &mut sess,
        &[json!({
            "kind": "joined",
            "payload": {
                "channel": { "kind": 41, "name": "CoopHost's_game", "tournament": 0, "game_flags": 0x800 }
            }
        })],
    );
    assert_eq!(sess.room_tournament, 0);
    assert!(sess.room_quick_coop);

    // Returning to a chat channel (visit absent) clears room_tournament and room_quick_coop.
    update_session_from_events(
        &mut sess,
        &[json!({
            "kind": "joined",
            "payload": {
                "channel": { "kind": 0, "name": "Lob_41_2", "tournament": 0, "game_flags": 0 }
            }
        })],
    );
    assert_eq!(sess.room_tournament, 0);
    assert!(!sess.room_quick_coop);

    // A start the lobby takes back leaves no match to resume.
    update_session_from_events(
        &mut sess,
        &[json!({ "kind": "game_started", "payload": { "match_id": "m1" } })],
    );
    assert_eq!(sess.active_match_id.as_deref(), Some("m1"));
    update_session_from_events(
        &mut sess,
        &[json!({ "kind": "start_rejected", "payload": { "message": "Players changed." } })],
    );
    assert_eq!(sess.active_match_id, None);
}

#[test]
fn an_unanswered_ack_marks_the_lobby_connection_dead() {
    let start = Instant::now();
    let mut ack = AckWatch::default();
    assert_eq!(ack.due, None, "silence before the first ACK proves nothing");

    ack.sent(start);
    let due = ack.due.expect("a sent ACK expects an answer");
    ack.sent(start + Duration::from_secs(15));
    assert_eq!(ack.due, Some(due), "the next ACK does not buy more time");

    ack.heard();
    assert_eq!(ack.due, None);
    ack.sent(start + Duration::from_secs(30));
    assert!(ack.due > Some(due));
}

#[test]
fn retries_only_commands_the_lobby_did_not_refuse() {
    use reqwest::StatusCode;
    for status in [StatusCode::TOO_MANY_REQUESTS, StatusCode::BAD_GATEWAY, StatusCode::SERVICE_UNAVAILABLE] {
        assert!(temporary_status(status), "{status}");
    }
    for status in [StatusCode::UNAUTHORIZED, StatusCode::CONFLICT, StatusCode::GONE, StatusCode::PAYLOAD_TOO_LARGE] {
        assert!(!temporary_status(status), "{status}");
    }
}

#[test]
fn reads_the_probes_room_agreement_and_start_count() {
    let probe: ProbeReport = serde_json::from_value(json!({
        "version": "0.4.7:abc",
        "max_start_waypoints": 6,
        "map": { "source_sha256": "b".repeat(64) },
        "room": {
            "rules_digest": "c".repeat(64),
            "official_rules_version": "2026.12.1",
            "official_rules_digest": "d".repeat(64)
        }
    }))
    .unwrap();
    assert_eq!(probed_max_start_waypoints(&probe), 6);
    let nested_map_probe: ProbeReport =
        serde_json::from_value(json!({ "map": { "max_start_waypoints": 4 } })).unwrap();
    assert_eq!(probed_max_start_waypoints(&nested_map_probe), 4);
    let empty_map_probe: ProbeReport = serde_json::from_value(json!({ "map": {} })).unwrap();
    assert_eq!(probed_max_start_waypoints(&empty_map_probe), 8);
    assert_eq!(
        probed_room_agreement(probe.room.as_ref().unwrap()),
        Some(("c".repeat(64), "2026.12.1".to_string(), "d".repeat(64)))
    );
    let incomplete: ProbeRoomAgreement =
        serde_json::from_value(json!({ "rules_digest": "c" })).unwrap();
    assert_eq!(probed_room_agreement(&incomplete), None);
}

#[test]
fn catalog_preview_url_and_installed_path_matching() {
    let sha = "26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac";
    assert_eq!(
        build_online_map_preview_url("https://lobby.vera20k.org/", sha).as_deref(),
        Some("https://lobby.vera20k.org/v1/library/previews/26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac.png")
    );
    assert_eq!(build_online_map_preview_url("https://lobby.vera20k.org", "not-a-sha"), None);
    assert_eq!(build_online_map_preview_url("ftp://evil.example", sha), None);

    let mut files = HashMap::new();
    files.insert(
        "ww5_alpaca.map".to_string(),
        (331_000u64, PathBuf::from("/Maps/WW5_Alpaca.map")),
    );
    files.insert(
        "collision.map".to_string(),
        (500_000u64, PathBuf::from("/Maps/collision.map")),
    );
    files.insert(
        "collision-26b8a373.map".to_string(),
        (500_000u64, PathBuf::from("/Maps/collision-26b8a373.map")),
    );
    files.insert(
        "other_size.yrm".to_string(),
        (999u64, PathBuf::from("/Maps/other_size.yrm")),
    );

    // Matches `.yrm` catalog filename to saved `.map` by exact byte length
    assert_eq!(
        find_installed_catalog_map_path(&files, "WW5_Alpaca.yrm", sha, 331_000),
        Some(PathBuf::from("/Maps/WW5_Alpaca.map"))
    );
    // Prioritizes collision-disambiguated `-<sha8>.map` ahead of same-size `<stem>.map`
    assert_eq!(
        find_installed_catalog_map_path(&files, "collision.yrm", sha, 500_000),
        Some(PathBuf::from("/Maps/collision-26b8a373.map"))
    );
    // Non-ASCII multi-byte `sha256` never panics on UTF-8 boundary slicing
    assert_eq!(
        find_installed_catalog_map_path(&files, "WW5_Alpaca.yrm", "中中中中", 331_000),
        Some(PathBuf::from("/Maps/WW5_Alpaca.map"))
    );
    // `byte_length == 0` matches by filename without enforcing size
    assert_eq!(
        find_installed_catalog_map_path(&files, "other_size.yrm", sha, 0),
        Some(PathBuf::from("/Maps/other_size.yrm"))
    );
    // Rejects mismatched file size (no cross-file size collision false positive)
    assert_eq!(
        find_installed_catalog_map_path(&files, "other_size.yrm", sha, 331_000),
        None
    );

    // Verify camelCase serialization of new OnlineCatalogMap fields
    let serialized = serde_json::to_value(OnlineCatalogMap {
        dimensions: Some([200, 150]),
        author: None,
        sha256: sha.to_string(),
        name: "Collision".to_string(),
        file_name: "collision.yrm".to_string(),
        players: 8,
        byte_length: 500_000,
        categories: vec!["large".to_string()],
        installed: true,
        installed_path: Some("/Maps/collision-26b8a373.map".to_string()),
        preview_url: build_online_map_preview_url("https://lobby.vera20k.org", sha),
    })
    .unwrap();
    assert_eq!(serialized["dimensions"], json!([200, 150]));
    assert_eq!(
        serialized["installedPath"],
        json!("/Maps/collision-26b8a373.map")
    );
    assert_eq!(
        serialized["previewUrl"],
        json!(format!("https://lobby.vera20k.org/v1/library/previews/{sha}.png"))
    );
}

#[test]
fn account_recovery_and_delete_bodies_support_username_email_and_code() {
    assert_eq!(
        build_account_identifier_body(" Halvor ").unwrap(),
        json!({ "name": "Halvor" })
    );
    assert_eq!(
        build_account_identifier_body("halvor@example.com").unwrap(),
        json!({ "email": "halvor@example.com" })
    );
    assert!(build_account_identifier_body("   ").is_err());

    assert_eq!(
        build_reset_password_body("halvor@example.com", " 123456 ", "NewPass123").unwrap(),
        json!({ "email": "halvor@example.com", "code": "123456", "password": "NewPass123" })
    );
    assert_eq!(
        build_reset_password_body("Halvor", "654321", " NewPass 123 ").unwrap(),
        json!({ "name": "Halvor", "code": "654321", "password": " NewPass 123 " })
    );
    assert!(build_reset_password_body("Halvor", "", "NewPass123").is_err());
    assert!(build_reset_password_body("Halvor", "654321", "").is_err());

    assert_eq!(
        build_delete_account_body("halvor@example.com", Some(" secret "), None).unwrap(),
        json!({ "email": "halvor@example.com", "password": " secret " })
    );
    assert_eq!(
        build_delete_account_body("Halvor", Some(""), Some(" 998877 ")).unwrap(),
        json!({ "name": "Halvor", "code": "998877" })
    );
    assert_eq!(
        build_delete_account_body("halvor@example.com", None, Some("998877")).unwrap(),
        json!({ "email": "halvor@example.com", "code": "998877" })
    );
    assert!(build_delete_account_body("Halvor", Some("p"), Some("123456")).is_err());
    assert!(build_delete_account_body("Halvor", None, Some("   ")).is_err());
    assert!(build_delete_account_body("Halvor", None, None).is_err());
}

#[test]
fn official_retail_map_scenario_and_crate_options_write_to_relay_spawn_ini() {
    assert!(is_bare_logical_map_name("HECK.MAP"));
    assert!(is_bare_logical_map_name("BAYOFPG.MAP"));
    assert!(is_bare_logical_map_name("BayOPigs.mmx"));
    for bad in [
        "",
        " ",
        "../HECK.MAP",
        "dir/HECK.MAP",
        "dir\\HECK.MAP",
        "\\\\attacker\\share\\HECK.MAP",
        "C:HECK.MAP",
        "..",
        ".",
        "spawnmap.ini",
        "SPAWNMAP.INI",
        "CON",
        "nul.map",
        "COM1",
        "LPT9.map",
        "bad\x07name.map",
    ] {
        assert!(!is_bare_logical_map_name(bad), "expected false for {bad:?}");
    }

    let (gs, mut opts) = two_player_match(77);
    opts["map_metadata"] = json!({ "official": true, "display_name": "Heck Freezes Over" });
    opts["launch"]["selected_map_file"] = json!("HECK.MAP");
    opts["launch"]["options"]["upgrade_crate_limit"] = json!(16);
    opts["launch"]["options"]["extra_upgrade_crates"] = json!(true);

    assert_eq!(official_scenario_override(&opts, &None), Some("HECK.MAP"));
    assert_eq!(
        official_scenario_override(&opts, &Some("/tmp/HECK.MAP".to_string())),
        None
    );

    let mut unofficial = opts.clone();
    unofficial["map_metadata"]["official"] = json!(false);
    assert_eq!(official_scenario_override(&unofficial, &None), None);

    let ini = build_player_relay_spawn_ini_with_resume_and_scenario(
        &gs,
        &opts,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        None,
        official_scenario_override(&opts, &None),
        RelayRoomKeys {
            room: true,
            cursor: Some(12),
            back_to_room: true,
        },
    )
    .unwrap();
    assert!(ini.contains("Scenario=HECK.MAP\n"));
    assert!(ini.contains("UpgradeCrateLimit=16\n"));
    assert!(ini.contains("ExtraUpgradeCrates=Yes\n"));
    assert!(ini.contains("Room=room.json\nBackToRoom=Yes\nCursor=12\n"));

    let watch_ini = build_watch_spawn_ini_with_scenario(
        &json!({
            "match_id": gs["match_id"],
            "seed": gs["seed"],
            "version": gs["version"],
            "rules_digest": gs["rules_digest"],
            "relay": gs["relay"],
            "users": gs["users"],
            "options": opts,
        }),
        "watcher-1",
        "https://lobby.vera20k.org",
        "tok",
        official_scenario_override(&opts, &None),
        RelayRoomKeys {
            room: true,
            cursor: Some(12),
            back_to_room: true,
        },
    )
    .unwrap();
    assert!(watch_ini.contains("Scenario=HECK.MAP\n"));
    assert!(!watch_ini.contains("BackToRoom="));

    // Watch event extraction matches the requested match_id and records delayed batches cleanly.
    let pending_only = vec![json!({
        "sequence": 10,
        "kind": "member_joined",
        "payload": { "member": { "name": "Other" } }
    })];
    assert!(find_watch_started_payload(&pending_only, "m-target").is_none());
    let delayed_batch = vec![
        json!({
            "sequence": 11,
            "kind": "watch_started",
            "payload": { "match_id": "m-other", "seed": 1 }
        }),
        json!({
            "sequence": 12,
            "kind": "watch_started",
            "payload": { "match_id": "m-target", "seed": 2 }
        }),
        json!({
            "sequence": 13,
            "kind": "watch_started",
            "payload": { "match_id": "m-target", "seed": 3 }
        }),
    ];
    assert_eq!(
        find_watch_started_payload(&delayed_batch, "m-target")
            .and_then(|v| v.get("seed").and_then(|s| s.as_i64())),
        Some(3),
        "newest watch_started for match_id wins when multiple exist in one batch"
    );
    let mut recorded = HashMap::new();
    record_watch_started_events(&mut recorded, &delayed_batch);
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded.remove("m-target").and_then(|v| v.get("seed").and_then(|s| s.as_i64())),
        Some(3)
    );

    // Watch launch guard rejects busy engines and concurrent double-clicks before touching lobby.
    let running = RunningEngine::default();
    let in_flight = Arc::new(AtomicBool::new(false));
    {
        let _guard = try_begin_watch_launch(&running, &in_flight).unwrap();
        assert!(try_begin_watch_launch(&running, &in_flight).is_err());
    }
    assert!(try_begin_watch_launch(&running, &in_flight).is_ok());
    running.try_reserve("Watch: Live").unwrap();
    assert!(try_begin_watch_launch(&running, &in_flight).is_err());
    running.cancel_reservation();
    assert!(try_begin_watch_launch(&running, &in_flight).is_ok());

    // Resumed matches emit BackToRoom=Yes only when back_to_room is true (custom rooms, not QM).
    let resume = RelayResumeConfig {
        pings: vec![24, 38],
        cursor: 90,
    };
    let resumed_custom = build_player_relay_spawn_ini_with_resume_and_scenario(
        &gs,
        &opts,
        "pid-host",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        Some(&resume),
        None,
        RelayRoomKeys {
            room: true,
            cursor: Some(12),
            back_to_room: true,
        },
    )
    .unwrap();
    assert!(resumed_custom.contains("BackToRoom=Yes\n"));
    assert!(resumed_custom.contains("ResumePings=24,38\nResumeCursor=90\n"));
    assert!(!resumed_custom.contains("Cursor=12\n"));
    let resumed_qm = build_player_relay_spawn_ini_with_resume_and_scenario(
        &gs,
        &opts,
        "pid-host",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        Some(&resume),
        None,
        RelayRoomKeys {
            room: true,
            cursor: Some(12),
            back_to_room: false,
        },
    )
    .unwrap();
    assert!(!resumed_qm.contains("BackToRoom="));

    let (gs2, opts2) = two_player_match(88);
    let default_ini = build_player_relay_spawn_ini_with_resume(
        &gs2,
        &opts2,
        "p0",
        "Host",
        "https://lobby.vera20k.org",
        "tok",
        None,
        RelayRoomKeys::default(),
    )
    .unwrap();
    assert!(default_ini.contains("Scenario=spawnmap.ini\n"));
    assert!(!default_ini.contains("UpgradeCrateLimit="));
    assert!(!default_ini.contains("ExtraUpgradeCrates="));
}
