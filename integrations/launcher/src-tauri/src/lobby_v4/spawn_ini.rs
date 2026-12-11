use crate::vera_cli::ROOM_FILE;
use serde_json::Value;

use super::{RelayResumeConfig, RelayRoomKeys};

fn bool_yes_no(v: bool) -> &'static str {
    if v {
        "Yes"
    } else {
        "No"
    }
}

/// Builds a `spawn.ini` for watching a live Cloudflare relay match from a `watch_started` payload.
///
/// Per `docs/en/spawn.md` ("Watching"), the watcher's `spawn.ini` matches source 0's exact
/// `[Settings]`, `[OtherK]`, `[IsSpectator]`, AI rows, `[SpawnLocations]`, and `[HouseTeams]`,
/// differing only in `[Relay]` (`PlayerId` is the watcher's UUID, `Ticket` is the v3 watch
/// ticket, and `Federation`/`Resume*` are omitted).
#[cfg(test)]
pub fn build_watch_spawn_ini(
    watch_payload: &Value,
    watcher_player_id: &str,
    service_url: &str,
    token: &str,
) -> Result<String, String> {
    build_watch_spawn_ini_with_scenario(
        watch_payload,
        watcher_player_id,
        service_url,
        token,
        None,
        RelayRoomKeys::default(),
    )
}

pub fn build_watch_spawn_ini_with_scenario(
    watch_payload: &Value,
    watcher_player_id: &str,
    service_url: &str,
    token: &str,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    let host_options = watch_payload
        .get("options")
        .ok_or("watch_started missing options")?;
    if host_options.get("launch").is_none() {
        return Err("watch_started missing options.launch".to_string());
    }
    build_relay_spawn_ini_inner(
        watch_payload,
        host_options,
        watcher_player_id,
        None,
        service_url,
        token,
        true,
        None,
        scenario_override,
        room,
    )
}

fn parse_start_pos(val: Option<&Value>) -> i64 {
    let Some(v) = val else { return -2 };
    if let Some(n) = v.as_i64() {
        return n;
    }
    if let Some(obj) = v.as_object() {
        if let Some(pos) = obj.get("Position").and_then(|x| x.as_i64()) {
            return pos;
        }
    }
    -2
}

fn parse_team_idx(val: Option<&Value>) -> Option<i64> {
    let v = val?;
    if let Some(n) = v.as_i64() {
        return (n >= 0).then_some(n);
    }
    if let Some(obj) = v.as_object() {
        if let Some(t) = obj.get("Team").and_then(|x| x.as_i64()) {
            return (t >= 0).then_some(t);
        }
    }
    None
}

fn parse_ai_difficulty(val: Option<&Value>) -> i64 {
    match val.and_then(|v| v.as_str()) {
        Some("Hard") | Some("Brutal") => 0,
        Some("Medium") | Some("Normal") => 1,
        Some("Easy") => 2,
        _ => val.and_then(|v| v.as_i64()).unwrap_or(1),
    }
}

#[cfg(test)]
pub fn build_player_relay_spawn_ini(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
) -> Result<String, String> {
    build_player_relay_spawn_ini_with_resume(
        game_started,
        host_options,
        local_player_id,
        local_nickname,
        service_url,
        token,
        None,
        RelayRoomKeys::default(),
    )
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "CONIN$" | "CONOUT$" | "PRN" | "AUX" | "NUL"
    ) {
        return true;
    }
    let bytes = upper.as_bytes();
    bytes.len() == 4
        && (bytes.starts_with(b"COM") || bytes.starts_with(b"LPT"))
        && bytes[3].is_ascii_digit()
}

pub(super) fn is_bare_logical_map_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed == name
        && !trimmed.chars().any(|c| c.is_control())
        && !trimmed.contains(['/', '\\', ':'])
        && trimmed != "."
        && trimmed != ".."
        && !trimmed.eq_ignore_ascii_case("spawnmap.ini")
        && !is_windows_reserved_device_name(trimmed)
}

pub(super) fn official_scenario_override<'a>(
    host_options: &'a Value,
    staged_map_path: &Option<String>,
) -> Option<&'a str> {
    if staged_map_path.is_some() {
        return None;
    }
    let is_official_map = host_options
        .get("map_metadata")
        .and_then(|m| m.get("official"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !is_official_map {
        return None;
    }
    host_options
        .get("launch")
        .and_then(|l| l.get("selected_map_file"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_bare_logical_map_name(s))
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn build_player_relay_spawn_ini_with_resume(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
    resume: Option<&RelayResumeConfig>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    build_player_relay_spawn_ini_with_resume_and_scenario(
        game_started,
        host_options,
        local_player_id,
        local_nickname,
        service_url,
        token,
        resume,
        None,
        room,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_player_relay_spawn_ini_with_resume_and_scenario(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
    resume: Option<&RelayResumeConfig>,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    build_relay_spawn_ini_inner(
        game_started,
        host_options,
        local_player_id,
        Some(local_nickname),
        service_url,
        token,
        false,
        resume,
        scenario_override,
        room,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_relay_spawn_ini_inner(
    event_payload: &Value,
    host_options: &Value,
    relay_player_id: &str,
    local_nickname: Option<&str>,
    service_url: &str,
    token: &str,
    is_watch: bool,
    resume: Option<&RelayResumeConfig>,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    let kind_label = if is_watch { "watch_started" } else { "game_started" };
    let match_id = event_payload
        .get("match_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{kind_label} missing match_id"))?;
    // The lobby draws an unsigned 32-bit seed, while spawn.ini's `Seed` is a signed 32-bit
    // integer: written as one, the game reads back the same bits. Above 2^31-1 it refuses
    // the launch.
    let seed = event_payload
        .get("seed")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32 as i32;
    let version = event_payload
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let rules_digest = event_payload
        .get("rules_digest")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let relay = event_payload
        .get("relay")
        .ok_or_else(|| format!("{kind_label} missing relay grant"))?;
    let address = relay
        .get("address")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing address")?;
    let ticket = relay
        .get("ticket")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing ticket")?;
    let packet_key = relay
        .get("packet_key")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing packet_key")?;
    let payload_key = relay
        .get("payload_key")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing payload_key")?;
    let cert = relay
        .get("ordering_certificate")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing ordering_certificate")?;
    let federation = if is_watch {
        None
    } else {
        relay.get("federation").and_then(|v| v.as_str())
    };

    let users = event_payload
        .get("users")
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("{kind_label} missing users"))?;
    if users.is_empty() {
        return Err(format!("{kind_label} has no users"));
    }

    let launch = host_options.get("launch").unwrap_or(host_options);
    let opts = launch.get("options").unwrap_or(launch);
    let mode_id = launch
        .get("mode")
        .and_then(|m| m.get("id"))
        .and_then(|v| v.as_i64())
        .or_else(|| opts.get("game_mode").and_then(|v| v.as_i64()))
        .unwrap_or(1);
    let humans = launch
        .get("humans")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let opponents = launch
        .get("opponents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let expected_map_digest = host_options
        .get("map_metadata")
        .and_then(|m| m.get("source_sha256"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // Map human slot metadata by canonical name (case-insensitive), falling back to index.
    let find_human = |name: &str, idx: usize| -> Option<&Value> {
        humans
            .iter()
            .find(|h| {
                h.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
            .or_else(|| humans.get(idx))
    };

    // Sort users by ascending source_index
    let mut sorted_users: Vec<(u64, String, Option<String>)> = users
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let src = u
                .get("source_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(i as u64);
            let name = u
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Player")
                .to_string();
            let pid = u.get("player_id").and_then(|v| v.as_str()).map(String::from);
            (src, name, pid)
        })
        .collect();
    sorted_users.sort_by_key(|(src, _, _)| *src);

    let local_pos = if is_watch {
        // Watchers always stand in source 0's seat (docs/en/spawn.md).
        0
    } else {
        let local_source_from_grant = relay.get("source_index").and_then(|v| v.as_u64());
        sorted_users
            .iter()
            .position(|(src, name, pid)| {
                local_source_from_grant == Some(*src)
                    || pid.as_deref() == Some(relay_player_id)
                    || local_nickname.is_some_and(|n| name.eq_ignore_ascii_case(n))
            })
            .unwrap_or(0)
    };

    let (local_src, ref local_name, _) = sorted_users[local_pos];
    let local_h = find_human(local_name, local_pos);
    let extract_slot = |h: Option<&Value>, fallback_color: u64| -> (u64, u64, bool, i64, Option<i64>) {
        let slot = h.and_then(|x| x.get("slot")).or(h);
        let side = slot
            .and_then(|s| s.get("country").or_else(|| s.get("side")))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let color = slot
            .and_then(|s| s.get("color_index").or_else(|| s.get("color")))
            .and_then(|v| v.as_u64())
            .unwrap_or(fallback_color);
        let is_observer = h
            .and_then(|x| x.get("role"))
            .map(|r| r.as_str() == Some("Observer"))
            .unwrap_or(false);
        // Spectators must never carry a start location or team (`cncnet_spawn.rs:691,780`).
        let start = if is_observer {
            -2
        } else {
            parse_start_pos(slot.and_then(|s| s.get("start_position")))
        };
        let team = if is_observer {
            None
        } else {
            parse_team_idx(slot.and_then(|s| s.get("team")))
        };
        (side, color, is_observer, start, team)
    };

    let (my_side, my_color, my_obs, my_start, my_team) = extract_slot(local_h, local_src % 8);
    let scenario_name = scenario_override
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(['\r', '\n']))
        .unwrap_or("spawnmap.ini");

    let mut lines: Vec<String> = Vec::new();
    lines.push("[Settings]".to_string());
    lines.push(format!("Scenario={scenario_name}"));
    lines.push("SpecialHouseIsAlly=No".to_string());
    lines.push(format!("Name={local_name}"));
    lines.push(format!("Side={my_side}"));
    lines.push(format!("Color={my_color}"));
    lines.push(format!("SourceIndex={local_src}"));
    lines.push(format!("PlayerCount={}", sorted_users.len()));
    lines.push(format!("Seed={seed}"));
    lines.push(format!("GameMode={mode_id}"));
    lines.push(format!(
        "GameSpeed={}",
        opts.get("game_speed").and_then(|v| v.as_i64()).unwrap_or(0)
    ));
    lines.push(format!(
        "Credits={}",
        opts.get("starting_credits")
            .or_else(|| opts.get("credits"))
            .and_then(|v| v.as_u64())
            .unwrap_or(10000)
    ));
    lines.push(format!(
        "UnitCount={}",
        opts.get("unit_count").and_then(|v| v.as_u64()).unwrap_or(10)
    ));
    lines.push(format!(
        "TechLevel={}",
        opts.get("tech_level").and_then(|v| v.as_u64()).unwrap_or(10)
    ));
    lines.push(format!(
        "ShortGame={}",
        bool_yes_no(opts.get("short_game").and_then(|v| v.as_bool()).unwrap_or(true))
    ));
    lines.push(format!(
        "Superweapons={}",
        bool_yes_no(
            opts.get("super_weapons")
                .or_else(|| opts.get("superweapons"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "MCVRedeploy={}",
        bool_yes_no(
            opts.get("mcv_redeploy")
                .or_else(|| opts.get("mcv_repacks"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "Bases={}",
        bool_yes_no(opts.get("bases").and_then(|v| v.as_bool()).unwrap_or(true))
    ));
    lines.push(format!(
        "Crates={}",
        bool_yes_no(opts.get("crates").and_then(|v| v.as_bool()).unwrap_or(false))
    ));
    lines.push(format!(
        "BridgeDestroy={}",
        bool_yes_no(
            opts.get("bridges_destroyable")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "BuildOffAlly={}",
        bool_yes_no(
            opts.get("build_off_ally")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "FogOfWar={}",
        bool_yes_no(opts.get("fog_of_war").and_then(|v| v.as_bool()).unwrap_or(false))
    ));
    lines.push(format!(
        "MultiEngineer={}",
        bool_yes_no(
            opts.get("multi_engineer")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "HarvesterTruce={}",
        bool_yes_no(
            opts.get("harvester_truce")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "AlliesAllowed={}",
        bool_yes_no(
            opts.get("ally_change_allowed")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    if let Some(limit) = opts
        .get("upgrade_crate_limit")
        .and_then(|v| v.as_u64())
        .filter(|&v| (2..=1024).contains(&v))
    {
        lines.push(format!("UpgradeCrateLimit={limit}"));
    }
    if opts
        .get("extra_upgrade_crates")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        lines.push("ExtraUpgradeCrates=Yes".to_string());
    }
    if !opponents.is_empty() {
        lines.push(format!("AIPlayers={}", opponents.len()));
    }
    if !version.is_empty() {
        lines.push(format!("ExpectedVersion={version}"));
    }
    if rules_digest.len() == 64 {
        lines.push(format!("ExpectedRulesDigest={rules_digest}"));
    }
    if expected_map_digest.len() == 64 {
        lines.push(format!("ExpectedMapDigest={expected_map_digest}"));
    }
    lines.push(String::new());

    // House numbering in spawn.ini: local is Multi1, then [Other1..K] = Multi2..Multi{K+1}
    let mut spectators: Vec<String> = Vec::new();
    let mut spawns: Vec<(String, i64)> = Vec::new();
    let mut teams: Vec<(String, i64)> = Vec::new();

    if my_obs {
        spectators.push("Multi1=yes".to_string());
    }
    spawns.push(("Multi1".to_string(), my_start));
    if let Some(t) = my_team {
        teams.push(("Multi1".to_string(), t));
    }

    let mut other_idx = 0usize;
    for (idx, (src, name, _)) in sorted_users.iter().enumerate() {
        if idx == local_pos {
            continue;
        }
        other_idx += 1;
        let house_key = format!("Multi{}", other_idx + 1);
        let h = find_human(name, idx);
        let (side, color, is_obs, start, team) = extract_slot(h, *src % 8);

        lines.push(format!("[Other{other_idx}]"));
        lines.push(format!("Name={name}"));
        lines.push(format!("Side={side}"));
        lines.push(format!("Color={color}"));
        lines.push(format!("SourceIndex={src}"));
        lines.push(String::new());

        if is_obs {
            spectators.push(format!("{house_key}=yes"));
        }
        spawns.push((house_key.clone(), start));
        if let Some(t) = team {
            teams.push((house_key, t));
        }
    }

    if !spectators.is_empty() {
        lines.push("[IsSpectator]".to_string());
        lines.extend(spectators);
        lines.push(String::new());
    }

    // AI houses follow humans: Multi{PlayerCount+1}..
    // Humans may share an explicit start position (`#1+` co-control), whereas AIs in `spawn.ini`
    // must not collide with any claimed explicit start (fallback to `-2` Auto).
    let mut claimed_explicit_spawns: std::collections::HashSet<i64> = spawns
        .iter()
        .filter_map(|(_, pos)| (*pos >= 0).then_some(*pos))
        .collect();
    if !opponents.is_empty() {
        let mut handicaps = Vec::new();
        let mut countries = Vec::new();
        let mut colors = Vec::new();
        for (i, ai) in opponents.iter().enumerate() {
            let house_key = format!("Multi{}", sorted_users.len() + i + 1);
            let diff = parse_ai_difficulty(ai.get("difficulty"));
            let side = ai.get("country").and_then(|v| v.as_u64()).unwrap_or(0);
            let color = ai
                .get("color_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(((sorted_users.len() + i) % 8) as u64);
            let raw_start = parse_start_pos(ai.get("start_position"));
            let start = if raw_start >= 0 && claimed_explicit_spawns.insert(raw_start) {
                raw_start
            } else {
                -2
            };
            let team = parse_team_idx(ai.get("team"));
            handicaps.push(format!("{house_key}={diff}"));
            countries.push(format!("{house_key}={side}"));
            colors.push(format!("{house_key}={color}"));
            spawns.push((house_key.clone(), start));
            if let Some(t) = team {
                teams.push((house_key, t));
            }
        }
        lines.push("[HouseHandicaps]".to_string());
        lines.extend(handicaps);
        lines.push(String::new());
        lines.push("[HouseCountries]".to_string());
        lines.extend(countries);
        lines.push(String::new());
        lines.push("[HouseColors]".to_string());
        lines.extend(colors);
        lines.push(String::new());
    }

    if spawns.iter().any(|(_, pos)| *pos >= 0) {
        lines.push("[SpawnLocations]".to_string());
        for (k, pos) in spawns {
            lines.push(format!("{k}={pos}"));
        }
        lines.push(String::new());
    }

    if !teams.is_empty() {
        lines.push("[HouseTeams]".to_string());
        for (k, t) in teams {
            lines.push(format!("{k}={t}"));
        }
        lines.push(String::new());
    }

    lines.push("[Relay]".to_string());
    lines.push(format!("Address={address}"));
    lines.push(format!("MatchId={match_id}"));
    lines.push(format!("PlayerId={relay_player_id}"));
    lines.push(format!("Ticket={ticket}"));
    lines.push(format!("PacketKey={packet_key}"));
    lines.push(format!("PayloadKey={payload_key}"));
    lines.push(format!("OrderingCertificate={cert}"));
    lines.push(format!("ServiceUrl={service_url}"));
    lines.push(format!("Token={token}"));
    lines.push("AdmissionTimeout=60".to_string());
    if let Some(fed) = federation.filter(|s| !s.is_empty()) {
        lines.push(format!("Federation={fed}"));
    }
    if room.room {
        lines.push(format!("Room={ROOM_FILE}"));
    }
    if !is_watch && room.back_to_room {
        lines.push("BackToRoom=Yes".to_string());
    }
    if let Some(cursor) = room.cursor.filter(|_| resume.is_none()) {
        lines.push(format!("Cursor={cursor}"));
    }
    if !is_watch {
        if let Some(res) = resume {
            if res.pings.len() != sorted_users.len() {
                return Err(format!(
                    "Cannot resume match: ResumePings count ({}) does not match PlayerCount ({}).",
                    res.pings.len(),
                    sorted_users.len()
                ));
            }
            let csv = res
                .pings
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(",");
            lines.push(format!("ResumePings={csv}"));
            lines.push(format!("ResumeCursor={}", res.cursor));
        }
    }
    lines.push(String::new());

    Ok(lines.join("\n"))
}
