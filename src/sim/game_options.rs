//! Per-match game settings — the lobby options card.
//!
//! Parsed from `[MultiplayerDialogSettings]` in rulesmd.ini. Most fields are set
//! once at game start; the offline in-game Options dialog may change game speed
//! through a synchronized simulation command. Included in the deterministic
//! state hash for lockstep correctness.

use crate::rules::ini_parser::IniFile;

const NORMALIZED_DELAY_SHORT: [[u16; 8]; 4] = [
    [2, 2, 1, 1, 1, 1, 1, 1],
    [3, 3, 3, 2, 2, 2, 1, 1],
    [5, 4, 4, 3, 3, 2, 2, 1],
    [7, 6, 5, 4, 4, 4, 3, 2],
];

/// Highest stored value emitted by the retail in-game speed trackbar.
pub const IN_GAME_OPTIONS_MAX_SPEED: u8 = 6;

/// VERA's 90-tick preset. Keep 0..=7 available for their original meanings in
/// rules, saves and replays; 7 is still the native SpeedNormalize table column.
pub const GAME_SPEED_90_TPS: u8 = 8;

pub const fn is_selectable_game_speed(speed: u8) -> bool {
    speed <= IN_GAME_OPTIONS_MAX_SPEED || speed == GAME_SPEED_90_TPS
}

/// Whether a match can run at stored `speed`: SpeedNormalize
/// ([`GameOptions::speed_normalize`]) has a table column for it (0..=7), or it
/// is VERA's 90-tick preset. The menus offer fewer
/// ([`is_selectable_game_speed`]).
pub const fn is_stored_game_speed(speed: i32) -> bool {
    matches!(speed, 0..=7) || speed == GAME_SPEED_90_TPS as i32
}

/// Bound a raw setting for the dialog and wall-clock consumers, preserving
/// VERA's extra preset as well as every existing selectable stored value.
pub const fn clamp_game_speed(speed: i32) -> u8 {
    if speed == GAME_SPEED_90_TPS as i32 {
        GAME_SPEED_90_TPS
    } else if speed < 0 {
        0
    } else if speed > IN_GAME_OPTIONS_MAX_SPEED as i32 {
        IN_GAME_OPTIONS_MAX_SPEED
    } else {
        speed as u8
    }
}

/// Per-match game settings from the lobby / `[MultiplayerDialogSettings]`.
///
/// Set once at game start except for the synchronized offline game-speed
/// transition admitted by [`GameOptions::apply_in_game_speed`].
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct GameOptions {
    // --- Runtime-checked by gameplay systems ---
    /// Defeat when all buildings lost (vs all objects lost). Rules+0x14B6.
    pub short_game: bool,
    /// Construction yards / base building enabled. Rules+0x14AF.
    pub bases: bool,
    /// Bridges can be destroyed. Rules+0x14AC.
    pub bridges_destroyable: bool,
    /// The Super Weapons option, Session `0x00A8B263` (Rules+0x14B9 until the
    /// setup dialog sets it, `0x0052D1FB`). Off, it withholds the
    /// `DisableableFromShell=` Supers, and CanBuild the buildings whose
    /// `SuperWeapon=` is one unless `[AI] BuildTech=` lists them (retail's
    /// three Battle Labs, which then grant nothing). RESIDUAL (kept by the
    /// maintainer, 2026-11-15): only Init_Game's rules read (`0x0052D201`) and
    /// the multiplayer and skirmish dialogs write the byte, so in gamemd a
    /// campaign started after a skirmish with it off still refuses them
    /// (CanBuild `0x004F7A9A`); VERA builds options per match, on in campaign.
    pub super_weapons: bool,
    /// Build adjacent to allied buildings. Rules+0x14BA.
    pub build_off_ally: bool,
    /// Random crate spawning. Rules+0x14B1.
    pub crates: bool,
    /// MCV can repack into vehicle. Rules+0x14B8.
    pub mcv_redeploy: bool,
    /// TS-legacy semi-transparent fog. Default false in YR. Rules+0x14B7.
    pub fog_of_war: bool,
    /// Unexplored cells are black. Rules+0x14AE.
    pub shroud: bool,
    /// Ore/gems regenerate on the map. Rules+0x14B0.
    pub tiberium_grows: bool,
    /// The MultiEngineer option, Session `0x00A8B26C` (Rules+0x14B4 until a
    /// setup dialog sets it, `0x0052D1DD`; the skirmish dialog clears it,
    /// `0x006AD8A4`). With it an Engineer damages a hostile building above
    /// `ConditionRed=` instead of capturing it (`0x00519DA9`).
    pub multi_engineer: bool,
    /// Harvesters immune to enemy fire. Rules+0x14B3.
    pub harvester_truce: bool,
    /// VERA's No Harvester Auto-Attack, an option gamemd never had
    /// (`docs/en/no-harvester-auto-attack.md`): no automatic target pick takes a
    /// harvester, yet harvesters still take damage. The match reads it through
    /// [`ScenarioSession::no_harvester_auto_attack`](crate::sim::scenario_session::ScenarioSession::no_harvester_auto_attack).
    #[serde(default)]
    pub no_harvester_auto_attack: bool,
    /// VERA's Upgrade Crate Limit, an option gamemd never had: how often one
    /// object may take the same upgrade crate (Armor, Firepower, Speed), each
    /// adding the first one's bonus. 0 plays gamemd's own, once. The match
    /// reads it through
    /// [`ScenarioSession::upgrade_crate_limit`](crate::sim::scenario_session::ScenarioSession::upgrade_crate_limit).
    #[serde(default)]
    pub upgrade_crate_limit: u16,
    /// VERA's Extra Upgrade Crates, an option gamemd never had: Range, Rate
    /// of Fire, HP and Healing upgrade crates take the crate slots retail
    /// weights 0 (Explosion, Napalm, Gas, Tiberium), at Firepower's weight.
    /// Read through
    /// [`ScenarioSession::extra_upgrade_crates`](crate::sim::scenario_session::ScenarioSession::extra_upgrade_crates).
    #[serde(default)]
    pub extra_upgrade_crates: bool,
    /// VERA's Promotion Upgrades, an option gamemd never had: past elite, an
    /// object's kills keep counting, and each further promotion grants a
    /// random upgrade crate's bonus. The value is the factor in percent each
    /// promotion's points take over the one before (one of
    /// [`PROMOTION_UPGRADE_FACTORS`]); 0 is off. Read through
    /// [`ScenarioSession::promotion_upgrades`](crate::sim::scenario_session::ScenarioSession::promotion_upgrades).
    #[serde(default)]
    pub promotion_upgrades: u16,
    /// Alliances can be changed mid-game. Rules+0x14BB (YR addition). VERA's
    /// room sets it per match with its In-game Allying checkbox.
    pub ally_change_allowed: bool,
    /// VERA's room bans; none outside its game rooms.
    #[serde(default)]
    pub bans: RoomBans,

    // --- Used at init (Create_Houses, spawn units) ---
    /// Default starting credits per player. Rules+0x1484.
    pub starting_credits: i32,
    /// Number of starting units to spawn. Rules+0x1494.
    pub unit_count: i32,
    /// Maximum tech level for this match. Rules+0x149C.
    pub tech_level: i32,
    /// Stored game-speed index. Retail uses 0 through 7; VERA adds 8 (90 ticks/s).
    pub game_speed: i32,
    /// Rules-owned default AI difficulty in the native HouseClass convention:
    /// 0=Hard, 1=Normal, 2=Easy. Offline lobby rows copy their own selected
    /// value into each HouseState. Rules+0x14A4.
    pub ai_difficulty: i32,
    /// Number of AI opponents. Rules+0x14A8.
    pub ai_players: i32,
}

/// The most a match lets one object take the same upgrade crate
/// ([`GameOptions::upgrade_crate_limit`]).
pub const UPGRADE_CRATE_LIMIT_MAX: u16 = 1024;

/// An Upgrade Crate Limit as a match plays it: 0 and 1 are gamemd's own
/// (0), larger ones stop at [`UPGRADE_CRATE_LIMIT_MAX`].
pub const fn admitted_upgrade_crate_limit(limit: i64) -> u16 {
    if limit <= 1 {
        0
    } else if limit >= UPGRADE_CRATE_LIMIT_MAX as i64 {
        UPGRADE_CRATE_LIMIT_MAX
    } else {
        limit as u16
    }
}

/// Promotion Upgrades' choices: off, then the factor in percent each
/// promotion past elite takes over the one before (1x, 1.25x ... 5x).
pub const PROMOTION_UPGRADE_FACTORS: [u16; 8] = [0, 100, 125, 150, 200, 300, 400, 500];

/// A Promotion Upgrades factor as a match plays it: the largest choice at or
/// below `value`, so 0 and anything below 100 are off and anything above
/// 500 is 5x.
pub fn admitted_promotion_upgrades(value: i64) -> u16 {
    PROMOTION_UPGRADE_FACTORS
        .into_iter()
        .rev()
        .find(|factor| i64::from(*factor) <= value)
        .unwrap_or(0)
}

impl Default for GameOptions {
    /// Defaults from `[MultiplayerDialogSettings]` in rulesmd.ini (YR).
    fn default() -> Self {
        Self {
            short_game: true,
            bases: true,
            bridges_destroyable: true,
            super_weapons: true,
            build_off_ally: true,
            crates: true,
            mcv_redeploy: true,
            fog_of_war: false,
            shroud: true,
            tiberium_grows: true,
            multi_engineer: false,
            harvester_truce: false,
            no_harvester_auto_attack: false,
            upgrade_crate_limit: 0,
            extra_upgrade_crates: false,
            promotion_upgrades: 0,
            ally_change_allowed: true,
            bans: RoomBans::default(),
            starting_credits: 10000,
            unit_count: 10,
            tech_level: 10,
            game_speed: 1,
            ai_difficulty: 0,
            ai_players: 0,
        }
    }
}

/// VERA's game-room bans: its own room options, which gamemd's dialogs never
/// had. The host ticks them in the room's Game Options, and every player's
/// match reads the same copy.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct RoomBans {
    /// No Yuri: no player gets a country of the third `[Sides]` entry
    /// (retail's `ThirdSide`, Yuri's only country), chosen or Random.
    pub yuri: bool,
    /// No France: no player gets the `French` country, chosen or Random.
    pub france: bool,
    /// No Spy: nobody builds an `Agent=yes` type (retail's Spy).
    pub spy: bool,
    /// No Stolen Tech: nobody builds a `RequiresStolen*Tech=yes` type
    /// (retail's Chrono Commando, Chrono Ivan and Psi Commando), even after
    /// a spy steals the tech.
    pub stolen_tech: bool,
}

impl RoomBans {
    /// The third `[Sides]` entry, the side `RequiresStolenThirdTech=` names.
    const THIRD_SIDE: crate::rules::ruleset::SideIdx = crate::rules::ruleset::SideIdx(2);

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether no player may build `obj`.
    pub fn bans_type(&self, obj: &crate::rules::object_type::ObjectType) -> bool {
        (self.spy && obj.agent)
            || (self.stolen_tech
                && (obj.requires_stolen_allied_tech
                    || obj.requires_stolen_soviet_tech
                    || obj.requires_stolen_third_tech))
    }

    /// Whether no player may play `country`, a `[Countries]` index.
    pub fn bans_country(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        country: crate::rules::ruleset::CountryIdx,
    ) -> bool {
        let Some(id) = rules.country_name(country) else {
            return false;
        };
        (self.yuri && rules.country_side_index(id) == Some(Self::THIRD_SIDE))
            || (self.france && id.eq_ignore_ascii_case("French"))
    }
}

impl GameOptions {
    /// Full_Init686BA2 clears FogOfWar before Read_SpecialFlags6B8E69..6B8E89
    /// reads the map key. A multiplayer launch installs its option instead
    /// (0x00686BE3..0x00686C0E).
    pub(super) fn install_campaign_startup(
        &mut self,
        launch_options: Option<&Self>,
        authored_fog_of_war: Option<bool>,
    ) {
        if let Some(launch_options) = launch_options {
            *self = launch_options.clone();
        } else {
            // Main_Tick55D767..55D796 uses two 16-ms buckets for a campaign,
            // and SessionClass::Resume 69BAE7 stores speed2 as each campaign
            // mission starts, with -SPEEDCONTROL too. VERA's Restart and next
            // mission bring the speed played at instead (app::match_bootstrap).
            self.game_speed = 2;
        }
        self.fog_of_war = authored_fog_of_war.unwrap_or(false);
    }

    /// Apply one offline in-game Options speed transition.
    ///
    /// `OptionsClass::ApplyFromInGameDialog @ 0x004E1DE0` maps the 0..=6
    /// trackbar to `stored = 6 - slider_position`. Native offline modes 0/5
    /// store that value before the next `Main_Tick`; active network modes use
    /// EventClass opcode 0x0D at the tail instead. VERA currently implements
    /// only the offline ingress timing and rejects values the dialog cannot
    /// emit rather than fabricating a clamp. VERA additionally admits its
    /// 90-tick preset through this same command owner.
    pub(crate) fn apply_in_game_speed(&mut self, speed: u8) -> bool {
        if !is_selectable_game_speed(speed) {
            return false;
        }
        self.game_speed = i32::from(speed);
        true
    }

    /// Scale a normalized animation delay through the currently stored speed.
    pub fn normalized_anim_delay(&self, delay: u16) -> u16 {
        self.speed_normalize(i32::from(delay)) as u16
    }

    /// `GameOptionsClass::SpeedNormalize @ 0x005FB2E0` (receiver `0xA8EB60`,
    /// `[this]` = the stored speed index): `0 -> 0`; `1..=4` index the 4x8
    /// table at `0x00832CEC` (`[value*8 + speed]`); otherwise
    /// `(value << 3) / (speed + 1)` (`0x005FB2FC..0x005FB301`, signed IDIV).
    ///
    /// For native presets the pacer admits one sim tick per `stored_speed * 16 ms` bucket
    /// (`app::match_runtime::frame_pacer`), the same clock native's
    /// `FrameTimer` runs on, so dividing a frame count by `speed + 1` here
    /// reproduces native wall-clock cadence at every stored index.
    pub fn speed_normalize(&self, value: i32) -> i32 {
        if value == 0 {
            return 0;
        }
        // VERA's extra wall-clock preset keeps the fastest capped preset's
        // deterministic animation delays; only frame admission speeds up.
        let stored_speed = if self.game_speed == i32::from(GAME_SPEED_90_TPS) {
            1
        } else {
            self.game_speed
        };
        let speed = usize::try_from(stored_speed)
            .ok()
            .filter(|speed| *speed < 8)
            .expect("stored game speed must be in 0..=7");
        if (1..5).contains(&value) {
            return i32::from(NORMALIZED_DELAY_SHORT[(value - 1) as usize][speed]);
        }
        value.wrapping_shl(3) / (speed as i32 + 1)
    }

    /// Override the per-match defaults from a merged rules INI's
    /// `[MultiplayerDialogSettings]` section.
    ///
    /// This section is read once into the rules data that both the skirmish
    /// setup dialog and the launched match draw from. Each key is optional: a
    /// missing key (or a missing section) keeps the corresponding
    /// [`GameOptions::default`] value, so the stock INI — whose values equal the
    /// defaults — parses to an unchanged result, and only a mod that edits a key
    /// shifts behaviour.
    ///
    /// `GameSpeed` is stored as parsed (0 = fastest); the setup trackbar inverts
    /// it only for display. The setup dialog exposes superweapons and
    /// build-off-ally as checkboxes even though the stock section omits both
    /// keys, so they fall back to the enabled defaults until a mod sets
    /// `SuperWeaponsAllowed` / `BuildOffAlly`.
    ///
    /// Three keys this section also carries are intentionally not mapped here:
    /// `ShadowGrow` and `CaptureTheFlag` drive systems this engine does not
    /// model, and the per-mode allies setting is sourced from the selected game
    /// mode rather than this global default. `AIDifficulty` / `AIPlayers` are
    /// parsed for a faithful round-trip. A skirmish launch replaces `AIPlayers`
    /// from the configured slots, while each AI row's selected difficulty is
    /// copied to its own `HouseState` and this rules-owned difficulty remains
    /// the global/default mirror.
    pub fn from_multiplayer_dialog_settings(ini: &IniFile) -> Self {
        let mut options = Self::default();
        // `0x00671EF7`-`0x0067220E`: ReadInt/ReadBool over each current value.
        let section = ini.section_or_empty("MultiplayerDialogSettings");

        options.starting_credits = section.read_int("Money", options.starting_credits);
        options.unit_count = section.read_int("UnitCount", options.unit_count);
        options.tech_level = section.read_int("TechLevel", options.tech_level);
        options.game_speed = section.read_int("GameSpeed", options.game_speed);
        options.ai_difficulty = section.read_int("AIDifficulty", options.ai_difficulty);
        options.ai_players = section.read_int("AIPlayers", options.ai_players);

        options.bridges_destroyable =
            section.read_bool("BridgeDestruction", options.bridges_destroyable);
        options.shroud = section.read_bool("Shroud", options.shroud);
        options.bases = section.read_bool("Bases", options.bases);
        options.tiberium_grows = section.read_bool("TiberiumGrows", options.tiberium_grows);
        options.crates = section.read_bool("Crates", options.crates);
        options.harvester_truce = section.read_bool("HarvesterTruce", options.harvester_truce);
        options.multi_engineer = section.read_bool("MultiEngineer", options.multi_engineer);
        options.ally_change_allowed =
            section.read_bool("AllyChangeAllowed", options.ally_change_allowed);
        options.short_game = section.read_bool("ShortGame", options.short_game);
        options.super_weapons = section.read_bool("SuperWeaponsAllowed", options.super_weapons);
        options.build_off_ally = section.read_bool("BuildOffAlly", options.build_off_ally);
        options.fog_of_war = section.read_bool("FogOfWar", options.fog_of_war);
        options.mcv_redeploy = section.read_bool("MCVRedeploys", options.mcv_redeploy);

        options
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::{GameOptions, RoomBans};
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn retail_room_bans_take_only_yuri_and_france() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let banned = |bans: RoomBans| {
            ["YuriCountry", "French", "Americans", "Russians"]
                .map(|id| bans.bans_country(&rules, rules.trigger_house_type_index(id).unwrap()))
        };
        let yuri = RoomBans {
            yuri: true,
            ..RoomBans::default()
        };
        let france = RoomBans {
            france: true,
            ..RoomBans::default()
        };
        assert_eq!(banned(RoomBans::default()), [false; 4]);
        assert_eq!(banned(yuri), [true, false, false, false]);
        assert_eq!(banned(france), [false, true, false, false]);
    }

    #[test]
    fn in_game_speed_transition_accepts_six_and_rejects_seven_without_clamping() {
        let mut options = GameOptions::default();
        assert!(options.apply_in_game_speed(6));
        assert_eq!(options.game_speed, 6);
        assert!(!options.apply_in_game_speed(7));
        assert_eq!(options.game_speed, 6);
    }

    #[test]
    fn extra_speed_keeps_capped_fast_animation_delays() {
        let fastest_capped = GameOptions::default();
        let mut options = fastest_capped.clone();
        assert!(options.apply_in_game_speed(super::GAME_SPEED_90_TPS));
        assert_eq!(options.game_speed, 8);
        assert_eq!(
            options.normalized_anim_delay(4),
            fastest_capped.normalized_anim_delay(4)
        );
        assert_eq!(
            options.speed_normalize(8),
            fastest_capped.speed_normalize(8)
        );
        assert!(!options.apply_in_game_speed(9));
    }

    #[test]
    fn stock_multiplayer_dialog_settings_match_hardcoded_defaults() {
        // The merged stock section equals every default, so the parse is a
        // no-op on the stock INI — the change is invisible in stock skirmishes
        // and only a mod that edits a key diverges.
        let ini = IniFile::from_str(
            "[MultiplayerDialogSettings]\n\
             Money=10000\nUnitCount=10\nTechLevel=10\nGameSpeed=1\n\
             AIDifficulty=0\nAIPlayers=0\n\
             BridgeDestruction=yes\nShroud=yes\nBases=yes\nTiberiumGrows=yes\n\
             Crates=yes\nHarvesterTruce=no\nMultiEngineer=no\nAllyChangeAllowed=yes\n\
             ShortGame=yes\nFogOfWar=no\nMCVRedeploys=yes\n",
        );
        let parsed = GameOptions::from_multiplayer_dialog_settings(&ini);
        let default = GameOptions::default();
        assert_eq!(parsed.starting_credits, default.starting_credits);
        assert_eq!(parsed.unit_count, default.unit_count);
        assert_eq!(parsed.tech_level, default.tech_level);
        assert_eq!(parsed.game_speed, default.game_speed);
        assert_eq!(parsed.bridges_destroyable, default.bridges_destroyable);
        assert_eq!(parsed.shroud, default.shroud);
        assert_eq!(parsed.bases, default.bases);
        assert_eq!(parsed.tiberium_grows, default.tiberium_grows);
        assert_eq!(parsed.crates, default.crates);
        assert_eq!(parsed.harvester_truce, default.harvester_truce);
        assert_eq!(parsed.multi_engineer, default.multi_engineer);
        assert_eq!(parsed.ally_change_allowed, default.ally_change_allowed);
        assert_eq!(parsed.short_game, default.short_game);
        assert_eq!(parsed.fog_of_war, default.fog_of_war);
        assert_eq!(parsed.mcv_redeploy, default.mcv_redeploy);
        // The stock section omits both these keys, so they keep the enabled
        // defaults rather than reading as false.
        assert_eq!(parsed.super_weapons, default.super_weapons);
        assert_eq!(parsed.build_off_ally, default.build_off_ally);
    }

    #[test]
    fn modded_numeric_and_bool_keys_override_defaults() {
        let ini = IniFile::from_str(
            "[MultiplayerDialogSettings]\n\
             Money=7400\nUnitCount=4\nTechLevel=3\nGameSpeed=4\n\
             Bases=no\nCrates=no\nShortGame=no\nMCVRedeploys=no\n\
             TiberiumGrows=no\nFogOfWar=yes\n",
        );
        let parsed = GameOptions::from_multiplayer_dialog_settings(&ini);
        assert_eq!(parsed.starting_credits, 7400);
        assert_eq!(parsed.unit_count, 4);
        assert_eq!(parsed.tech_level, 3);
        // GameSpeed is stored as parsed; the display inversion is not baked in.
        assert_eq!(parsed.game_speed, 4);
        assert!(!parsed.bases);
        assert!(!parsed.crates);
        assert!(!parsed.short_game);
        assert!(!parsed.mcv_redeploy);
        assert!(!parsed.tiberium_grows);
        assert!(parsed.fog_of_war);
    }

    #[test]
    fn super_weapons_uses_allowed_suffix_key() {
        // The superweapons checkbox is backed by `SuperWeaponsAllowed`, not the
        // bare `SuperWeapons` key — the latter must be ignored.
        let wrong = IniFile::from_str("[MultiplayerDialogSettings]\nSuperWeapons=no\n");
        assert!(
            GameOptions::from_multiplayer_dialog_settings(&wrong).super_weapons,
            "the bare SuperWeapons key must not disable superweapons"
        );
        let right = IniFile::from_str("[MultiplayerDialogSettings]\nSuperWeaponsAllowed=no\n");
        assert!(!GameOptions::from_multiplayer_dialog_settings(&right).super_weapons);
    }

    #[test]
    fn normalized_animation_rates_match_original_execution() {
        // Original5FB2E0 executes independently for all56 supplied controls;
        // neither the table nor the formula is duplicated in this expectation.
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fv_cell_attack/speed_normalize.json",
        ))
        .unwrap();
        let rows = native["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 56);
        for row in rows {
            let options = GameOptions {
                game_speed: row["stored_speed"].as_i64().unwrap() as i32,
                ..GameOptions::default()
            };
            assert_eq!(
                options.normalized_anim_delay(row["input_delay"].as_u64().unwrap() as u16),
                row["returned_eax"].as_u64().unwrap() as u16,
                "{row}"
            );
        }
    }
}
