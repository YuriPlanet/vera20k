use serde::Deserialize;

use super::process::now_unix_ms;

fn default_ai_handicap() -> u32 {
    1
}

fn default_game_mode() -> i32 {
    1
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkirmishSeat {
    pub name: String,
    pub is_ai: bool,
    /// `-1` means Random (resolved by the launcher before writing `spawn.ini`);
    /// `>= 0` is a concrete country index from `vera20k --probe`.
    pub side_index: i32,
    pub color_index: u32,
    pub team: i32,
    pub start: u32,
    /// `0` = Brutal, `1` = Medium, `2` = Easy.
    #[serde(default = "default_ai_handicap")]
    pub ai_difficulty: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkirmishLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    /// Absolute path to the `.map`/`.mpr`/`.yrm` file staged beside `spawn.ini` as `spawnmap.ini`.
    pub map_path: String,
    #[serde(default)]
    pub scenario: String,
    pub player_name: String,
    #[serde(default = "default_game_mode")]
    pub game_mode: i32,
    pub game_speed: u32,
    pub credits: u32,
    pub unit_count: u32,
    pub tech_level: u32,
    pub short_game: bool,
    pub superweapons: bool,
    pub mcv_repacks: bool,
    pub bases: bool,
    #[serde(default)]
    pub crates: bool,
    #[serde(default = "default_true")]
    pub bridge_destroy: bool,
    #[serde(default)]
    pub build_off_ally: bool,
    #[serde(default)]
    pub fog_of_war: bool,
    #[serde(default)]
    pub multi_engineer: bool,
    #[serde(default)]
    pub harvester_truce: bool,
    #[serde(default = "default_true")]
    pub allies_allowed: bool,
    pub mod_folder: Option<String>,
    #[serde(default)]
    pub selectable_country_indices: Vec<u32>,
    #[serde(default)]
    pub expected_version: Option<String>,
    #[serde(default)]
    pub expected_rules_digest: Option<String>,
    #[serde(default)]
    pub expected_map_digest: Option<String>,
    pub seats: Vec<SkirmishSeat>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    pub scenario: String,
    pub difficulty: u32,
    #[serde(default)]
    pub game_speed: Option<u32>,
    pub mod_folder: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawSpawnLaunchRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    pub mod_folder: Option<String>,
    pub spawn_ini: String,
    pub map_path: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomMapOptions {
    pub seed: u32,
    pub players: u32,
    /// `0..=3` Small..Very Large, `4..=7` Huge..Colossal.
    pub size: u32,
    /// `0` archipelago, `1` continent, `2` team continent, `3` inland, `4` mountainous.
    pub map_type: u32,
    /// `0` temperate, `1` snow (headless `--generate-map` currently accepts 0..=1).
    pub theater: u32,
    #[serde(default = "default_true")]
    pub fair_starts: bool,
    /// `0` morning, `1` afternoon, `2` dusk, `3` night.
    #[serde(default)]
    pub time: Option<u32>,
    /// `0` low, `1` moderate, `2` high, `3` extreme.
    #[serde(default)]
    pub resources: Option<u32>,
    #[serde(default)]
    pub water_amount: Option<u32>,
    #[serde(default)]
    pub ruggedness: Option<u32>,
    #[serde(default)]
    pub vegetation: Option<u32>,
    #[serde(default)]
    pub tiberium: Option<u32>,
    #[serde(default)]
    pub region_size: Option<u32>,
    #[serde(default)]
    pub accessibility: Option<u32>,
    #[serde(default)]
    pub tech_buildings: Option<u32>,
    #[serde(default)]
    pub derelicts: Option<u32>,
    #[serde(default)]
    pub damage: Option<u32>,
    #[serde(default)]
    pub civilians: Option<u32>,
    #[serde(default)]
    pub animals: Option<u32>,
    #[serde(default)]
    pub wild: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateMapRequest {
    pub vera_bin: String,
    pub ra2_dir: String,
    #[serde(default)]
    pub mod_folder: Option<String>,
    #[serde(default)]
    pub share_code: Option<String>,
    #[serde(default)]
    pub options: Option<RandomMapOptions>,
}

/// Simple deterministic-per-seed xorshift64 to resolve Random factions without extra dependencies.
fn pick_country_index(pool: &[u32], seed_base: u64, slot: usize) -> u32 {
    if pool.is_empty() {
        return 0;
    }
    let mut x = seed_base
        .wrapping_add((slot as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ 0xD1B5_4A32_D192_ED03;
    if x == 0 {
        x = 0x1234_5678_9ABC_DEF0;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    pool[(x as usize) % pool.len()]
}

fn resolve_country(raw: i32, pool: &[u32], seed_base: u64, slot: usize) -> u32 {
    if raw < 0 {
        pick_country_index(pool, seed_base, slot)
    } else {
        raw as u32
    }
}

/// Build a VERA20k-compatible `spawn.ini` for offline skirmish launches.
///
/// Validates seat count and team balance, resolves `Random` (`-1`) countries to concrete
/// indices, and always emits `Scenario=spawnmap.ini` and `SpecialHouseIsAlly=No`.
pub fn build_skirmish_spawn_ini(req: &SkirmishLaunchRequest) -> Result<String, String> {
    build_skirmish_spawn_ini_with_seed(req, now_unix_ms() ^ (std::process::id() as u64))
}

pub fn build_skirmish_spawn_ini_with_seed(
    req: &SkirmishLaunchRequest,
    random_seed: u64,
) -> Result<String, String> {
    let human = req
        .seats
        .iter()
        .find(|s| !s.is_ai)
        .cloned()
        .ok_or_else(|| "Skirmish requires at least one human player seat.".to_string())?;
    let ai_seats: Vec<&SkirmishSeat> = req.seats.iter().filter(|s| s.is_ai).collect();
    if ai_seats.is_empty() {
        return Err("Skirmish requires at least one AI opponent.".to_string());
    }
    if 1 + ai_seats.len() > 120 {
        return Err("Offline skirmish supports at most 120 total houses (1 human + 119 AI).".to_string());
    }

    // Check not all houses share the same team when the game mode admits teams (not FFA mode 2).
    if req.game_mode != 2 {
        let mut teams: Vec<i32> = Vec::with_capacity(1 + ai_seats.len());
        teams.push(human.team);
        for ai in &ai_seats {
            teams.push(ai.team);
        }
        if let Some(&first) = teams.first() {
            if first >= 0 && teams.iter().all(|&t| t == first) {
                return Err(
                    "All players and AI cannot be assigned to the same team.".to_string(),
                );
            }
        }
    }

    let default_pool: [u32; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    let country_pool: &[u32] = if req.selectable_country_indices.is_empty() {
        &default_pool
    } else {
        &req.selectable_country_indices
    };

    let human_side = resolve_country(human.side_index, country_pool, random_seed, 0);
    let human_name = if human.name.trim().is_empty() {
        req.player_name.trim()
    } else {
        human.name.trim()
    };
    let human_name = if human_name.is_empty() {
        "Commander"
    } else {
        human_name
    };

    let mut lines: Vec<String> = Vec::new();
    lines.push("[Settings]".to_string());
    lines.push("Scenario=spawnmap.ini".to_string());
    lines.push("SpecialHouseIsAlly=No".to_string());
    lines.push(format!("Name={human_name}"));
    lines.push(format!("Side={human_side}"));
    lines.push(format!("Color={}", human.color_index));
    lines.push(format!("GameMode={}", req.game_mode));
    lines.push(format!("GameSpeed={}", req.game_speed));
    lines.push(format!("Credits={}", req.credits));
    lines.push(format!("UnitCount={}", req.unit_count));
    lines.push(format!("TechLevel={}", req.tech_level));
    lines.push(format!("ShortGame={}", bool_ini(req.short_game)));
    lines.push(format!("Superweapons={}", bool_ini(req.superweapons)));
    lines.push(format!("MCVRedeploy={}", bool_ini(req.mcv_repacks)));
    lines.push(format!("Bases={}", bool_ini(req.bases)));
    lines.push(format!("Crates={}", bool_ini(req.crates)));
    lines.push(format!("BridgeDestroy={}", bool_ini(req.bridge_destroy)));
    lines.push(format!("BuildOffAlly={}", bool_ini(req.build_off_ally)));
    lines.push(format!("FogOfWar={}", bool_ini(req.fog_of_war)));
    lines.push(format!("MultiEngineer={}", bool_ini(req.multi_engineer)));
    lines.push(format!("HarvesterTruce={}", bool_ini(req.harvester_truce)));
    lines.push(format!("AlliesAllowed={}", bool_ini(req.allies_allowed)));
    lines.push("PlayerCount=1".to_string());
    lines.push(format!("AIPlayers={}", ai_seats.len()));
    if let Some(v) = req.expected_version.as_deref().filter(|s| !s.trim().is_empty()) {
        lines.push(format!("ExpectedVersion={}", v.trim()));
    }
    if let Some(d) = req
        .expected_rules_digest
        .as_deref()
        .filter(|s| s.trim().len() == 64)
    {
        lines.push(format!("ExpectedRulesDigest={}", d.trim()));
    }
    if let Some(d) = req
        .expected_map_digest
        .as_deref()
        .filter(|s| s.trim().len() == 64)
    {
        lines.push(format!("ExpectedMapDigest={}", d.trim()));
    }
    lines.push(String::new());

    lines.push("[HouseCountries]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        let side = resolve_country(ai.side_index, country_pool, random_seed, idx + 1);
        lines.push(format!("Multi{}={side}", idx + 2));
    }
    lines.push(String::new());

    lines.push("[HouseColors]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        lines.push(format!("Multi{}={}", idx + 2, ai.color_index));
    }
    lines.push(String::new());

    lines.push("[HouseHandicaps]".to_string());
    for (idx, ai) in ai_seats.iter().enumerate() {
        // 0 = Brutal, 1 = Medium, 2 = Easy in YR spawn.ini
        lines.push(format!("Multi{}={}", idx + 2, ai.ai_difficulty.min(2)));
    }
    lines.push(String::new());

    // Explicit spawn locations (0-indexed in spawn.ini; 1-based in UI -> subtract 1 when > 0).
    // Deduplicate AI starts: VERA20k offline `-SPAWN` rejects duplicate explicit AI waypoints,
    // whereas omitting duplicates lets Gather synthesize extra starts automatically on any map.
    let mut spawn_lines: Vec<String> = Vec::new();
    let mut used_spawns: std::collections::HashSet<u32> = std::collections::HashSet::new();
    if human.start > 0 {
        used_spawns.insert(human.start);
        spawn_lines.push(format!("Multi1={}", human.start - 1));
    }
    for (idx, ai) in ai_seats.iter().enumerate() {
        if ai.start > 0 && used_spawns.insert(ai.start) {
            spawn_lines.push(format!("Multi{}={}", idx + 2, ai.start - 1));
        }
    }
    if !spawn_lines.is_empty() {
        lines.push("[SpawnLocations]".to_string());
        lines.extend(spawn_lines);
        lines.push(String::new());
    }

    // Pre-game teams are independent of mid-game AlliesAllowed; omit only in Free-for-All (GameMode=2).
    if req.game_mode != 2 {
        let mut team_lines: Vec<String> = Vec::new();
        if human.team >= 0 {
            team_lines.push(format!("Multi1={}", human.team));
        }
        for (idx, ai) in ai_seats.iter().enumerate() {
            if ai.team >= 0 {
                team_lines.push(format!("Multi{}={}", idx + 2, ai.team));
            }
        }
        if !team_lines.is_empty() {
            lines.push("[HouseTeams]".to_string());
            lines.extend(team_lines);
            lines.push(String::new());
        }
    }

    Ok(lines.join("\n"))
}

/// Build a single-player Campaign `spawn.ini` per VERA20k's external launch contract.
pub fn build_campaign_spawn_ini(req: &CampaignLaunchRequest) -> String {
    let diff = req.difficulty.min(2);
    let mut out = format!(
        "[Settings]\nScenario={}\nIsSinglePlayer=Yes\nDifficultyModeHuman={}\nDifficultyModeComputer={}\n",
        req.scenario.trim(),
        diff,
        2u32.saturating_sub(diff)
    );
    if let Some(speed) = req.game_speed {
        out.push_str(&format!("GameSpeed={}\n", speed.min(6)));
    }
    out
}

fn bool_ini(v: bool) -> &'static str {
    if v {
        "Yes"
    } else {
        "No"
    }
}

/// Builds a `[RandomMap]` `.SED` file body for `vera20k --generate-map --sed`.
pub fn build_random_map_sed(opts: &RandomMapOptions) -> String {
    let size = opts.size.min(7);
    let players = opts.players.clamp(2, 120);
    let seed = opts.seed.min(65535);
    let map_type = opts.map_type.min(4);
    let theater = opts.theater.min(1);
    let mut lines = vec![
        "[RandomMap]".to_string(),
        format!("Width={size}"),
        format!("Height={size}"),
        format!("NumPlayers={players}"),
        format!("Seed={seed}"),
        format!("MapType={map_type}"),
        format!("Theater={theater}"),
    ];
    if let Some(t) = opts.time {
        lines.push(format!("Time={}", t.min(3)));
    }
    if let Some(res) = opts.resources {
        lines.push(format!("Resources={}", res.min(3)));
    }
    if let Some(v) = opts.water_amount {
        lines.push(format!("WaterAmount={}", v.min(100)));
    }
    if let Some(v) = opts.ruggedness {
        lines.push(format!("Ruggedness={}", v.min(100)));
    }
    if let Some(v) = opts.vegetation {
        lines.push(format!("Vegetation={}", v.min(100)));
    }
    if let Some(v) = opts.tiberium {
        lines.push(format!("Tiberium={}", v.clamp(1, 100)));
    }
    if let Some(v) = opts.region_size {
        lines.push(format!("RegionSize={}", v.min(100)));
    }
    if let Some(v) = opts.accessibility {
        lines.push(format!("Accessibility={}", v.min(100)));
    }
    lines.push(format!(
        "VeraFair={}",
        if opts.fair_starts { "yes" } else { "no" }
    ));
    if let Some(v) = opts.tech_buildings.filter(|&v| v > 0) {
        lines.push(format!("VeraTechBuildings={}", v.min(100)));
    }
    if let Some(v) = opts.derelicts.filter(|&v| v > 0) {
        lines.push(format!("VeraDerelicts={}", v.min(100)));
    }
    if let Some(v) = opts.damage.filter(|&v| v > 0) {
        lines.push(format!("VeraDamage={}", v.min(100)));
    }
    if let Some(v) = opts.civilians.filter(|&v| v > 0) {
        lines.push(format!("VeraCivilians={}", v.min(100)));
    }
    if let Some(v) = opts.animals.filter(|&v| v > 0) {
        lines.push(format!("VeraAnimals={}", v.min(100)));
    }
    if let Some(v) = opts.wild.filter(|&v| v > 0) {
        lines.push(format!("VeraWild={}", v.min(100)));
    }
    lines.push(String::new());
    lines.join("\n")
}
