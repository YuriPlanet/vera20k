use std::fmt::Display;

/// Canonical `Yes`/`No` boolean value for VERA20k `spawn.ini` settings.
pub fn bool_yes_no(value: bool) -> &'static str {
    if value {
        "Yes"
    } else {
        "No"
    }
}

/// Shared line-oriented builder for VERA20k `spawn.ini` files across Skirmish,
/// Campaign, Watch Live, and Online Relay launches.
#[derive(Debug, Default)]
pub struct SpawnIniBuilder {
    lines: Vec<String>,
}

impl SpawnIniBuilder {
    pub fn new() -> Self {
        Self { lines: Vec::new() }
    }

    pub fn section(&mut self, name: &str) {
        self.lines.push(format!("[{name}]"));
    }

    pub fn kv(&mut self, key: &str, value: impl Display) {
        self.lines.push(format!("{key}={value}"));
    }

    pub fn kv_bool(&mut self, key: &str, value: bool) {
        self.kv(key, bool_yes_no(value));
    }

    pub fn kv_opt_nonempty(&mut self, key: &str, value: Option<&str>) {
        if let Some(trimmed) = value.map(str::trim).filter(|s| !s.is_empty()) {
            self.kv(key, trimmed);
        }
    }

    pub fn kv_opt_digest64(&mut self, key: &str, value: Option<&str>) {
        if let Some(trimmed) = value.map(str::trim).filter(|s| s.len() == 64) {
            self.kv(key, trimmed);
        }
    }

    pub fn end_section(&mut self) {
        self.lines.push(String::new());
    }

    pub fn write_kv_section<V: Display>(&mut self, name: &str, rows: &[(String, V)]) {
        if rows.is_empty() {
            return;
        }
        self.section(name);
        for (key, value) in rows {
            self.kv(key, value);
        }
        self.end_section();
    }

    pub fn finish(self) -> String {
        self.lines.join("\n")
    }
}

/// Core gameplay option flags shared by offline Skirmish and Online/Watch `[Settings]`.
#[derive(Debug, Clone)]
pub struct SpawnMatchOptions {
    pub game_mode: i32,
    pub game_speed: i64,
    pub credits: u64,
    pub unit_count: u64,
    pub tech_level: u64,
    pub short_game: bool,
    pub superweapons: bool,
    pub mcv_redeploy: bool,
    pub bases: bool,
    pub crates: bool,
    pub bridge_destroy: bool,
    pub build_off_ally: bool,
    pub fog_of_war: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,
    pub allies_allowed: bool,
    pub upgrade_crate_limit: Option<u64>,
    pub extra_upgrade_crates: bool,
}

impl SpawnMatchOptions {
    pub fn write_to(&self, ini: &mut SpawnIniBuilder) {
        ini.kv("GameMode", self.game_mode);
        ini.kv("GameSpeed", self.game_speed);
        ini.kv("Credits", self.credits);
        ini.kv("UnitCount", self.unit_count);
        ini.kv("TechLevel", self.tech_level);
        ini.kv_bool("ShortGame", self.short_game);
        ini.kv_bool("Superweapons", self.superweapons);
        ini.kv_bool("MCVRedeploy", self.mcv_redeploy);
        ini.kv_bool("Bases", self.bases);
        ini.kv_bool("Crates", self.crates);
        ini.kv_bool("BridgeDestroy", self.bridge_destroy);
        ini.kv_bool("BuildOffAlly", self.build_off_ally);
        ini.kv_bool("FogOfWar", self.fog_of_war);
        ini.kv_bool("MultiEngineer", self.multi_engineer);
        ini.kv_bool("HarvesterTruce", self.harvester_truce);
        ini.kv_bool("AlliesAllowed", self.allies_allowed);
        if let Some(limit) = self.upgrade_crate_limit.filter(|&v| (2..=1024).contains(&v)) {
            ini.kv("UpgradeCrateLimit", limit);
        }
        if self.extra_upgrade_crates {
            ini.kv("ExtraUpgradeCrates", "Yes");
        }
    }
}

/// Expected version & digest agreement fields in `[Settings]`.
#[derive(Debug, Clone, Default)]
pub struct SpawnAgreement<'a> {
    pub expected_version: Option<&'a str>,
    pub expected_rules_digest: Option<&'a str>,
    pub expected_map_digest: Option<&'a str>,
}

impl SpawnAgreement<'_> {
    pub fn write_to(&self, ini: &mut SpawnIniBuilder) {
        ini.kv_opt_nonempty("ExpectedVersion", self.expected_version);
        ini.kv_opt_digest64("ExpectedRulesDigest", self.expected_rules_digest);
        ini.kv_opt_digest64("ExpectedMapDigest", self.expected_map_digest);
    }
}

/// One AI house row (`MultiK`) emitted across `[HouseCountries]`, `[HouseColors]`, `[HouseHandicaps]`.
#[derive(Debug, Clone)]
pub struct SpawnAiHouse {
    pub house_key: String,
    pub country: u64,
    pub color: u64,
    pub handicap: i64,
}

pub fn write_ai_houses(ini: &mut SpawnIniBuilder, ais: &[SpawnAiHouse], handicaps_first: bool) {
    if ais.is_empty() {
        return;
    }
    let handicaps: Vec<(String, i64)> = ais
        .iter()
        .map(|ai| (ai.house_key.clone(), ai.handicap))
        .collect();
    let countries: Vec<(String, u64)> = ais
        .iter()
        .map(|ai| (ai.house_key.clone(), ai.country))
        .collect();
    let colors: Vec<(String, u64)> = ais
        .iter()
        .map(|ai| (ai.house_key.clone(), ai.color))
        .collect();

    if handicaps_first {
        ini.write_kv_section("HouseHandicaps", &handicaps);
        ini.write_kv_section("HouseCountries", &countries);
        ini.write_kv_section("HouseColors", &colors);
    } else {
        ini.write_kv_section("HouseCountries", &countries);
        ini.write_kv_section("HouseColors", &colors);
        ini.write_kv_section("HouseHandicaps", &handicaps);
    }
}

/// One remote human seat written as `[Other1]..[OtherK]`.
#[derive(Debug, Clone)]
pub struct SpawnOtherPlayer<'a> {
    pub name: &'a str,
    pub side: u64,
    pub color: u64,
    pub source_index: u64,
}

pub fn write_other_players(ini: &mut SpawnIniBuilder, others: &[SpawnOtherPlayer<'_>]) {
    for (idx, other) in others.iter().enumerate() {
        ini.section(&format!("Other{}", idx + 1));
        ini.kv("Name", other.name);
        ini.kv("Side", other.side);
        ini.kv("Color", other.color);
        ini.kv("SourceIndex", other.source_index);
        ini.end_section();
    }
}

/// `[Relay]` section fields for Online & Watch Live launches.
#[derive(Debug, Clone)]
pub struct SpawnRelaySection<'a> {
    pub address: &'a str,
    pub match_id: &'a str,
    pub player_id: &'a str,
    pub ticket: &'a str,
    pub packet_key: &'a str,
    pub payload_key: &'a str,
    pub ordering_certificate: &'a str,
    pub service_url: &'a str,
    pub token: &'a str,
    pub admission_timeout: u32,
    pub federation: Option<&'a str>,
    pub room_file: Option<&'a str>,
    pub back_to_room: bool,
    /// The computer plays the base of a player who quits, and this launcher
    /// offers them the way back.
    pub leave_keeps_place: bool,
    pub cursor: Option<u64>,
    pub resume_pings: Option<&'a [u32]>,
    pub resume_cursor: Option<u64>,
}

pub fn write_relay_section(ini: &mut SpawnIniBuilder, relay: &SpawnRelaySection<'_>) {
    ini.section("Relay");
    ini.kv("Address", relay.address);
    ini.kv("MatchId", relay.match_id);
    ini.kv("PlayerId", relay.player_id);
    ini.kv("Ticket", relay.ticket);
    ini.kv("PacketKey", relay.packet_key);
    ini.kv("PayloadKey", relay.payload_key);
    ini.kv("OrderingCertificate", relay.ordering_certificate);
    ini.kv("ServiceUrl", relay.service_url);
    ini.kv("Token", relay.token);
    ini.kv("AdmissionTimeout", relay.admission_timeout);
    if let Some(fed) = relay.federation.filter(|s| !s.is_empty()) {
        ini.kv("Federation", fed);
    }
    if let Some(room_file) = relay.room_file {
        ini.kv("Room", room_file);
    }
    if relay.back_to_room {
        ini.kv("BackToRoom", "Yes");
    }
    if relay.leave_keeps_place {
        ini.kv("LeaveKeepsPlace", "Yes");
    }
    if let Some(cursor) = relay.cursor {
        ini.kv("Cursor", cursor);
    }
    if let (Some(pings), Some(resume_cursor)) = (relay.resume_pings, relay.resume_cursor) {
        let csv = pings
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        ini.kv("ResumePings", csv);
        ini.kv("ResumeCursor", resume_cursor);
    }
    ini.end_section();
}

/// Build a single-player Campaign `spawn.ini` per VERA20k's external launch contract.
pub fn write_campaign_spawn_ini(
    scenario: &str,
    difficulty: u32,
    game_speed: Option<u32>,
    offline_cheats: Option<bool>,
) -> String {
    let diff = difficulty.min(2);
    let mut ini = SpawnIniBuilder::new();
    ini.section("Settings");
    ini.kv("Scenario", scenario.trim());
    ini.kv_bool("IsSinglePlayer", true);
    ini.kv("DifficultyModeHuman", diff);
    ini.kv("DifficultyModeComputer", 2u32.saturating_sub(diff));
    if let Some(speed) = game_speed {
        ini.kv("GameSpeed", if speed == 8 { 8 } else { speed.min(6) });
    }
    if let Some(enabled) = offline_cheats {
        ini.kv_bool("OfflineCheats", enabled);
    }
    ini.end_section();
    ini.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_formats_booleans_digests_and_omits_empty_sections() {
        let mut ini = SpawnIniBuilder::new();
        ini.section("Settings");
        ini.kv_bool("ShortGame", true);
        ini.kv_bool("FogOfWar", false);
        ini.kv_opt_nonempty("ExpectedVersion", Some(" 0.4.9:abc "));
        ini.kv_opt_nonempty("IgnoredBlank", Some("   "));
        let digest = "a".repeat(64);
        ini.kv_opt_digest64("ExpectedRulesDigest", Some(&digest));
        ini.kv_opt_digest64("ExpectedMapDigest", Some("short"));
        ini.end_section();
        let empty: Vec<(String, i64)> = Vec::new();
        ini.write_kv_section("HouseTeams", &empty);

        let text = ini.finish();
        assert!(text.contains("ShortGame=Yes\nFogOfWar=No\n"));
        assert!(text.contains("ExpectedVersion=0.4.9:abc\n"));
        assert!(!text.contains("IgnoredBlank"));
        assert!(text.contains(&format!("ExpectedRulesDigest={digest}\n")));
        assert!(!text.contains("ExpectedMapDigest"));
        assert!(!text.contains("[HouseTeams]"));
    }

    #[test]
    fn match_options_clamps_upgrade_crate_limit_and_writes_flags_canonically() {
        let opts = SpawnMatchOptions {
            game_mode: 1,
            game_speed: 6,
            credits: 10000,
            unit_count: 5,
            tech_level: 10,
            short_game: true,
            superweapons: false,
            mcv_redeploy: true,
            bases: true,
            crates: true,
            bridge_destroy: true,
            build_off_ally: false,
            fog_of_war: false,
            multi_engineer: true,
            harvester_truce: false,
            allies_allowed: true,
            upgrade_crate_limit: Some(12),
            extra_upgrade_crates: true,
        };
        let mut ini = SpawnIniBuilder::new();
        ini.section("Settings");
        opts.write_to(&mut ini);
        let text = ini.finish();
        assert!(text.contains("UpgradeCrateLimit=12"));
        assert!(text.contains("ExtraUpgradeCrates=Yes"));
        assert!(text.contains("MultiEngineer=Yes"));
        assert!(text.contains("BuildOffAlly=No"));

        let out_of_range = SpawnMatchOptions {
            upgrade_crate_limit: Some(1),
            extra_upgrade_crates: false,
            ..opts
        };
        let mut ini2 = SpawnIniBuilder::new();
        out_of_range.write_to(&mut ini2);
        let text2 = ini2.finish();
        assert!(!text2.contains("UpgradeCrateLimit="));
        assert!(!text2.contains("ExtraUpgradeCrates="));
    }

    #[test]
    fn campaign_spawn_ini_clamps_difficulty_and_speed() {
        let ini = write_campaign_spawn_ini(" all01t.map ", 9, Some(10), None);
        assert_eq!(
            ini,
            "[Settings]\nScenario=all01t.map\nIsSinglePlayer=Yes\nDifficultyModeHuman=2\nDifficultyModeComputer=0\nGameSpeed=6\n"
        );
    }

    #[test]
    fn campaign_speed_preserves_every_selectable_code() {
        for speed in [0, 1, 2, 3, 4, 5, 6, 8] {
            let ini = write_campaign_spawn_ini("a.map", 1, Some(speed), Some(false));
            assert!(ini.contains("OfflineCheats=No"));
            assert!(ini.lines().any(|line| line == format!("GameSpeed={speed}")));
        }
        assert!(!write_campaign_spawn_ini("a.map", 1, None, None).contains("GameSpeed="));
    }
}
