//! Offline Skirmish shell process state and close-transaction helpers.
//!
//! The UI owns raw controls, including Random sentinels. This app-layer owner
//! retains the durable `[Skirmish]` snapshot, the process-continuity Scenario
//! RNG, and Cooperative progress records across shell closes and matches.

pub mod cooperative;
mod persistence;
mod saved_setups;

use std::io;
use std::path::{Path, PathBuf};

use crate::app::scenario_catalog::ScenarioCatalog;
use crate::assets::asset_manager::AssetManager;
use crate::map::scenario_menu::MapMenuEntry;
use crate::map::skirmish_scenarios::{
    SkirmishScenarioRecord, SkirmishScenarioSource, record_matches_mode,
};
use crate::rules::ini_parser::IniFile;
use crate::sim::rng::SimRng;
use crate::skirmish_launch::{
    LaunchCountry, RandomCountryRole, ShellRandomAssignmentState, SkirmishLaunchSession,
    SkirmishLocalSlot,
};
use crate::skirmish_modes::{SkirmishGameMode, mode_by_id};
use crate::ui::skirmish_shell::{
    SkirmishAiRowType, SkirmishModeSelection, SkirmishSavedSetup, SkirmishShellState,
    SkirmishTrackbarId, player_name_from_profile,
};
use cooperative::{
    CooperativeCountryRole, CooperativeCountryRosterEntry, CooperativeError,
    CooperativeProgressRecord, CooperativeProgressState, CooperativeRegistry,
    draw_country_for_progress,
};
pub use persistence::SetupProfile;
use persistence::{
    MultiplayerSetupSnapshot, SKIRMISH_PERSISTED_SLOT_COUNT, SkirmishGlobalDefaults,
    SkirmishPersistedSlot, read_setup_snapshot,
};

use crate::app::persistence::profile_file;
const CONCRETE_ITEM_DATA: i32 = -1;
/// A MultiPlayer pick's Random item data, which My Information also stores.
pub const RANDOM_ITEM_DATA: i32 = -2;
const MULTIPLAYER_HANDLE_UNITS: usize = 0x14;
const MULTIPLAYER_HANDLE_LIMIT_BYTES: usize = 19;
const DEFAULT_MULTIPLAYER_HANDLE: &[u8] = b"[New Player]";
const DEFAULT_MULTIPLAYER_GAME_MODE: i32 = 1;

/// The handle a new install starts with.
///
/// Native starts every install at `[New Player]` (`WriteMultiPlayerSettings`
/// writes the same default back), and a LAN visit drops advertisements whose
/// name matches the local one, so two peers left at the default never see each
/// other. Android has no text input yet, so the platform appends the last three
/// hex digits of the Android ID there (`util::device_identity`); every other
/// platform keeps the stock bytes.
fn stock_handle_bytes() -> Vec<u8> {
    crate::util::device_identity::suffixed_handle(
        DEFAULT_MULTIPLAYER_HANDLE,
        crate::util::device_identity::handle_suffix().as_deref(),
        MULTIPLAYER_HANDLE_LIMIT_BYTES,
    )
}

/// VERA HTTPS account names also become persona INI section names. Keep their
/// admission shared by the HTTP response and the handle owner.
pub fn validate_online_handle(name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        crate::ui::wol_account::valid_name(name),
        "online service returned an invalid player name"
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum HandleSource {
    #[default]
    Native,
    AuthenticatedOnline,
}

/// Direct launch adapters bypass PrepareSession52E11E/123. Share its Country
/// allocation/body #1 without cached shell settings or the PortPool RNG draw.
/// Only Ares' Country loading screen reads that Country before Full_Init
/// (`loading::pump`), so this runs only when the Rules are read the Ares way;
/// any other game keeps the direct launch as it was.
pub fn prepare_external_skirmish_countries(
    assets: &mut crate::app::process_assets::ProcessAssets,
    session: &SkirmishLaunchSession,
) {
    if !assets.reads_ares_way() {
        return;
    }
    assets.read_multiplayer_country(
        &IniFile::empty(),
        i32::from(session.local_slot().country.raw_index()),
    );
    assets.refresh_multiplayer_country_bodies();
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalMultiplayerPreferences {
    handle_bytes: Vec<u8>,
    /// The bytes above have one authority. Native Handle reads cannot replace
    /// an authenticated online name while that account's visit is alive.
    handle_source: HandleSource,
    side: i32,
    side_ex: i32,
    color_index: i32,
    color_ex: i32,
    game_mode: i32,
    /// Not fields of the six-field writer `0x006990A0`; `0x00699450` owns them.
    toggles: SessionToggles,
}

/// The four per-mode Session switches `0x00699450` writes at game end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SessionToggles {
    /// Session+0x1ED9 / +0x1ED8, `[MultiPlayer] WOLTaunts` and `LANTaunts`:
    /// TauntsOn in GameMode 4 / 3 (send `0x0053639A`, receive `0x0048DA0C`,
    /// Diplomacy box 0x730).
    wol_taunts: bool,
    lan_taunts: bool,
    /// Session+0x1FC1 / +0x1FC0, `[MultiPlayer] WOLScrollText` and
    /// `LANScrollText`: Add_Message's typing reveal in GameMode 4 / 3.
    wol_scroll_text: bool,
    lan_scroll_text: bool,
}

impl Default for SessionToggles {
    fn default() -> Self {
        // The Session constructor sets all four (0x006974A3, 0x006974AA,
        // 0x006974B1, 0x006974BA).
        Self {
            wol_taunts: true,
            lan_taunts: true,
            wol_scroll_text: true,
            lan_scroll_text: true,
        }
    }
}

impl Default for LocalMultiplayerPreferences {
    fn default() -> Self {
        Self {
            handle_bytes: stock_handle_bytes(),
            handle_source: HandleSource::Native,
            side: 0,
            side_ex: 0,
            color_index: 0,
            color_ex: 0,
            game_mode: DEFAULT_MULTIPLAYER_GAME_MODE,
            toggles: SessionToggles::default(),
        }
    }
}

impl LocalMultiplayerPreferences {
    /// Apply the six fields written by `SessionClass__WriteMultiPlayerSettings`
    /// at 0x006990A0. The reader at 0x006980C0 first establishes a complete
    /// Session cache from constructor/string-table defaults, so pump/dialog
    /// exits still write all six fields when keys were absent from VERA.INI.
    fn update_ini_bytes(&self, content: &[u8], side_name: &str) -> Vec<u8> {
        // RA2MD.INI remains the native local-name preference, never the account
        // database. Online identity stays in this owner's full in-memory bytes.
        let handle = encode_multiplayer_handle(
            &self.handle_bytes[..self.handle_bytes.len().min(MULTIPLAYER_HANDLE_LIMIT_BYTES)],
        );
        let (color, color_ex) = saved_color_pick(self.color_index, self.color_ex);
        let color = color.to_string();
        let color_ex = color_ex.to_string();
        let side_ex = self.side_ex.to_string();
        let game_mode = self.game_mode.to_string();
        let updates = [
            ("Handle", handle.as_str()),
            ("Color", color.as_str()),
            ("ColorEx", color_ex.as_str()),
            ("Side", side_name),
            ("SideEx", side_ex.as_str()),
            ("GameMode", game_mode.as_str()),
        ];
        crate::util::ini_writer::set_ini_values(content, "MultiPlayer", &updates)
    }
}

/// Borrowed presentation of the active canonical Cooperative progress record.
pub struct CooperativeSetupView<'a> {
    /// `0x005C23B0`'s countries; None leaves the combos as they are.
    pub player_countries: Option<&'a [String]>,
    /// `NAME:COOPDESC%d%d`'s `(CampaignType, CurrentMap)`, while the active
    /// record is valid.
    pub description: Option<(i32, i32)>,
    /// `[0xA8EB68]`, which the slider always shows (`0x005C22F2`).
    pub difficulty: i32,
}

/// The Cooperative mode object's state with the process owners its slots
/// use: the campaign registry and the Scenario RNG.
pub struct CooperativeParts<'a> {
    pub progress: &'a mut CooperativeProgressState,
    pub registry: &'a CooperativeRegistry,
    pub rng: &'a mut SimRng,
}

/// App-owned state whose lifetime matches the front-end process, not one map.
pub struct MultiplayerShellRuntime {
    snapshot: MultiplayerSetupSnapshot,
    lan_snapshot: MultiplayerSetupSnapshot,
    wol_snapshot: MultiplayerSetupSnapshot,
    // These preferences mirror the process INI8870C0. Native6980C0 does not
    // reopen VERA.INI on a child-dialog visit; keep accepted in-memory values
    // rather than replacing them with an unsolicited disk refresh.
    local_preferences: LocalMultiplayerPreferences,
    /// Physical process INI8870C0 input. Accepted writers update this buffer
    /// before attempting disk persistence; repeated6980C0 reads never reopen disk.
    settings_ini: Vec<u8>,
    /// Observer preference AC10C8, read as an integer by 5EE190.
    lan_observer_mode: i32,
    /// The handle's bytes when the LAN lobby's name box opened on them
    /// ([`Self::open_lan_name_box`]). Not saved.
    lan_name_opened: Vec<u8>,
    /// The taunt command's process-static rate clock `[0x00825C88]`.
    taunt_clock: crate::app::types::TauntClock,
    scenario_start_header: crate::map::preview::ScenarioStartHeader,
    /// Scenario `+0x112C..+0x11DF`, the start staging a LAN `'W'` carries.
    scenario_start_staging: crate::map::preview::ScenarioStartStaging,
    scenario_rng: SimRng,
    /// Process-persistent native MapSeed options. The setup dialog edits a
    /// working copy, but closing it does not reconstruct this global record.
    random_map_options: crate::map::rmg::RmgOptions,
    /// Ares MapSeedClass_LoadFromINI's latch (Ares.dll DAT_100c2151): the
    /// first RMGMD.INI read sets the urban switch, later ones leave it. Set
    /// only when Ares.dll is loaded (the game is read the Ares way).
    urban_areas_read: bool,
    ini_path: Option<PathBuf>,
    /// VERA: the page the player last left Skirmish from, which the next
    /// visit puts back; read once at startup from `SkirmishSetups.ini`, like
    /// the profile.
    last_setup: Option<saved_setups::LastSetup>,
    /// VERA: the setups the player saved by name from the Setups page; same
    /// file, same reading.
    named_setups: Vec<saved_setups::NamedSetup>,
    cooperative_registry: CooperativeRegistry,
    cooperative_progress: CooperativeProgressState,
    cooperative_country_roster: Vec<CooperativeCountryRosterEntry>,
    /// Whether Ares.dll is loaded (the game is read the Ares way) for the
    /// launch the roster above was last built from: its rows then carry
    /// Ares' random weights and a Random country takes Ares' weighted draw.
    country_roster_ares: bool,
    /// NPatch `[General] PlayableCountries=`: the highest Country index a
    /// shell Random country may draw, from the launch the roster was built
    /// from. Absent data keeps the stock `9`.
    country_roster_playable_countries: u32,
    /// Whether the roster's launch plays NPatch, so its random-country keys
    /// also cap the Ares weighted draw.
    country_roster_npatch: bool,
    /// Process A8EB68, initialized0; independent of COOPMD AIDifficulty.
    cooperative_difficulty: i32,
    /// `[0xA8B254]`, the multiplayer scenario index (catalog order, BSS 0).
    /// Its writers are the setup dialogs' map changes (Skirmish, BC/BD,
    /// C2/C9, Use Map) and Cooperative's `+0x20`; Quick Match's
    /// SelectScenario (`0x005E7BF0`) leaves it, so Quick Co-op's `+0x20`
    /// reads whatever an earlier setup left.
    scenario_index: usize,
    gameplay_scenario_return_pending: bool,
    /// The colours the loaded rules list for a lobby, refreshed with the
    /// country catalog before each setup dialog: a random colour is drawn
    /// from them and a saved row keeps only a colour they list.
    lobby_colors: crate::rules::skirmish_colors::SkirmishColorMode,
}

impl MultiplayerShellRuntime {
    /// An unhydrated runtime for the first startup frames. Startup replaces
    /// it with [`Self::initialize`] once the splash hold is on screen.
    pub fn pending_startup(seed: u32) -> Self {
        let defaults =
            skirmish_global_defaults(&crate::ui::skirmish_shell::SkirmishShellState::default());
        let (
            snapshot,
            [lan_snapshot, wol_snapshot],
            local_preferences,
            lan_observer_mode,
            settings_ini,
        ) = load_persistence(None, defaults);
        Self {
            snapshot,
            lan_snapshot,
            wol_snapshot,
            local_preferences,
            settings_ini,
            lan_observer_mode,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng: SimRng::new(u64::from(seed)),
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path: None,
            last_setup: None,
            named_setups: Vec::new(),
            cooperative_registry: CooperativeRegistry::default(),
            cooperative_progress: CooperativeProgressState::default(),
            cooperative_country_roster: Vec::new(),
            country_roster_ares: false,
            country_roster_playable_countries: 0,
            country_roster_npatch: false,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        }
    }

    pub fn set_lobby_colors(
        &mut self,
        colors: crate::rules::skirmish_colors::SkirmishColorMode,
    ) {
        self.lobby_colors = colors;
    }

    pub fn read_multiplayer_settings(
        &mut self,
        process_assets: &mut crate::app::process_assets::ProcessAssets,
    ) {
        let ini = IniFile::from_bytes(&self.settings_ini).unwrap_or_else(|_| IniFile::from_str(""));
        let side = process_assets.read_multiplayer_country(&ini, self.local_preferences.side);
        read_local_preference_fields(&ini, &mut self.local_preferences);
        self.local_preferences.side = side;
        self.refresh_multiplayer_country_catalog(process_assets);
    }

    /// Derived HouseType ID/Name view. Refresh after either native registry
    /// allocation or the PrepareSession body pass; choices remain native indices.
    pub fn refresh_multiplayer_country_catalog(
        &mut self,
        process_assets: &crate::app::process_assets::ProcessAssets,
    ) {
        // Ares.dll's rows when it is loaded (the game is read the Ares way).
        let ares = process_assets.reads_ares_way();
        self.country_roster_ares = ares;
        self.country_roster_playable_countries = process_assets.playable_countries();
        self.country_roster_npatch = process_assets.npatch_plays();
        self.cooperative_country_roster = if ares {
            process_assets
                .country_random_rows()
                .into_iter()
                .map(
                    |(country_index, id, name, multiplay, random_weight, ai_random_weight)| {
                        CooperativeCountryRosterEntry::new_with_random(
                            id,
                            name,
                            multiplay,
                            random_weight,
                            ai_random_weight,
                        )
                        .with_country_index(country_index)
                    },
                )
                .collect()
        } else {
            process_assets
                .multiplayer_countries()
                .map(|(id, name)| CooperativeCountryRosterEntry::new(id, name))
                .collect()
        };
    }

    /// CreateHouses687FBD directly dereferences HouseTypeArray[index]. Reject
    /// an unallocated identity before that undefined native domain; allocated
    /// custom entries remain valid even when stock menu/loading art is absent.
    pub fn validate_network_countries(
        &self,
        launch: &SkirmishLaunchSession,
    ) -> Result<(), CooperativeError> {
        for country in launch
            .humans
            .iter()
            .filter(|human| !human.is_observer())
            .map(|human| human.slot.country)
            .chain(launch.opponents.iter().map(|ai| ai.country))
        {
            if usize::from(country.raw_index()) >= self.cooperative_country_roster.len() {
                return Err(CooperativeError::InvalidCountryIndex {
                    index: country.raw_index(),
                    count: self.cooperative_country_roster.len(),
                });
            }
        }
        Ok(())
    }

    pub fn clear_network_cooperative_partners(&mut self) {
        self.cooperative_progress.clear_network_partners();
    }

    fn update_local_preference_bytes(&self, existing: &[u8]) -> Vec<u8> {
        let name = cooperative::house_type_text(
            self.local_preferences.side,
            &self.cooperative_country_roster,
        );
        self.local_preferences.update_ini_bytes(existing, &name)
    }

    /// Add_Message's typing-reveal gate for a session mode
    /// (`0x005D3D8A..0x005D3DBD`): LANScrollText in LAN, WOLScrollText in
    /// WOL, on otherwise.
    pub fn scroll_text(&self, mode: crate::sim::scenario_session::ScenarioGameMode) -> bool {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => self.local_preferences.toggles.lan_scroll_text,
            ScenarioGameMode::Wol => self.local_preferences.toggles.wol_scroll_text,
            _ => true,
        }
    }

    /// TauntsOn for a session mode: `LANTaunts` in LAN, `WOLTaunts` in WOL,
    /// `None` where the Diplomacy box is hidden and taunts are never sent
    /// (`0x006580E0..0x0065810C`, `0x0053639A..0x005363C0`).
    pub fn taunts_on(
        &self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
    ) -> Option<bool> {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => Some(self.local_preferences.toggles.lan_taunts),
            ScenarioGameMode::Wol => Some(self.local_preferences.toggles.wol_taunts),
            _ => None,
        }
    }

    /// The taunt command's last two gates and its clock write
    /// (`0x0053637F..0x005363C6`): the 5 s clock, then the mode's TauntsOn;
    /// only when both pass is the clock set to `now_ms`.
    pub fn admit_taunt(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        now_ms: u64,
    ) -> bool {
        let admitted = self.taunt_clock.admits(now_ms) && self.taunts_on(mode) == Some(true);
        if admitted {
            self.taunt_clock.sent(now_ms);
        }
        admitted
    }

    /// Diplomacy box 0x730's click writes the current mode's byte
    /// (`0x006582F9` LAN, `0x00658313` WOL); it persists only at game end.
    pub fn set_taunts_on(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        on: bool,
    ) {
        use crate::sim::scenario_session::ScenarioGameMode;
        match mode {
            ScenarioGameMode::Lan => self.local_preferences.toggles.lan_taunts = on,
            ScenarioGameMode::Wol => self.local_preferences.toggles.wol_taunts = on,
            _ => {}
        }
    }

    /// `0x00699450`, called by Main_Game (`0x0048CF79`) after a scenario
    /// returns in GameMode 1..4 with replay bit 2 of `0x00A8D5F8` clear
    /// (VERA has no replay playback, so the bit is always clear):
    /// WriteBool the four toggles, then save VERA.INI.
    pub fn persist_session_toggles(&mut self) {
        self.persist_preferences(|runtime, existing| {
            let toggles = runtime.local_preferences.toggles;
            crate::util::ini_writer::set_ini_values(
                existing,
                "MultiPlayer",
                &[
                    ("WOLTaunts", persistence::yes_no(toggles.wol_taunts)),
                    ("LANTaunts", persistence::yes_no(toggles.lan_taunts)),
                    (
                        "WOLScrollText",
                        persistence::yes_no(toggles.wol_scroll_text),
                    ),
                    (
                        "LANScrollText",
                        persistence::yes_no(toggles.lan_scroll_text),
                    ),
                ],
            )
        });
    }

    /// The local player of a network game. Its name is the handle `[0xA8B380]`
    /// widened one byte to a character (`0x735120`): LAN BB names a hosted game
    /// that way (`0x005DCB0E..0x005DCB1E`) and its packets copy the handle's
    /// bytes (`0x005DC6A6`), so every player, this one too, reads the same name.
    /// Beyond ASCII it is not the text the name boxes show
    /// ([`Self::handle_text`]), which on Windows went through a code page.
    pub fn local_participant(&self) -> crate::skirmish_launch::SkirmishHumanSlot {
        let preferences = &self.local_preferences;
        crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: crate::util::native_string::widen_bytes(&preferences.handle_bytes),
            slot: picked_seat(
                (preferences.side, preferences.side_ex),
                (preferences.color_index, preferences.color_ex),
            ),
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(self.lan_observer()),
        }
    }

    /// The handle as the name boxes show it: the text a code page stored
    /// (`acp_decode`), where [`Self::local_participant`] reads its bytes.
    pub fn handle_text(&self) -> String {
        crate::util::native_string::acp_decode(&self.local_preferences.handle_bytes)
    }

    /// The handle a name box saves for `text`. gamemd's name boxes hold the
    /// handle's own bytes, one per character (`0x735120`, then `0x4B2`: BB at
    /// `0x5DE0F2..0x5DE113`, Skirmish at `0x6AE716..0x6AE729`), so a name
    /// nobody changed, or whose edits were undone, keeps them. VERA's boxes
    /// hold text: while one shows `opened_text`, the name it opened with, the
    /// handle gets back `opened`, the bytes it opened on, even ones this code
    /// page cannot spell. Other text is saved through the code page.
    fn name_box_bytes(text: &str, opened_text: &str, opened: &[u8]) -> Vec<u8> {
        let mut bytes = if text == opened_text {
            opened.to_vec()
        } else {
            crate::util::native_string::acp_encode(text)
        };
        bytes.truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
        bytes
    }

    /// The handle the skirmish name box saves for `text`; the box opened on
    /// the handle as [`Self::hydrate_shell`] put it there.
    fn handle_bytes_for(&self, text: &str) -> Vec<u8> {
        Self::name_box_bytes(
            text,
            &player_name_from_profile(&self.handle_text()),
            &self.local_preferences.handle_bytes,
        )
    }

    fn network_snapshot(&self, profile: SetupProfile) -> &MultiplayerSetupSnapshot {
        match profile {
            SetupProfile::Lan => &self.lan_snapshot,
            SetupProfile::Wol => &self.wol_snapshot,
            SetupProfile::Skirmish => unreachable!("offline Skirmish is not a network profile"),
        }
    }

    /// Restore Session+208's LAN or Session+284's WOL profile (5ED5A0 with
    /// the profile in EDX). Slot01..07 describe visible rows1..7; row0 is the
    /// new local host. 697F10 uses defaults2/2 for both. The same process
    /// profile retains VERA network rows8..29 without adding disk keys.
    pub fn new_network_setup(
        &mut self,
        profile: SetupProfile,
        prefer_computer_mode: bool,
        catalog: &crate::app::scenario_catalog::ScenarioCatalog,
        modes: &[SkirmishGameMode],
        mut options: crate::skirmish_launch::SkirmishLaunchOptions,
        bounds: crate::ui::skirmish_shell::SkirmishTrackbarBounds,
        observe: bool,
        room: crate::app::session_types::NetworkRoom,
    ) -> anyhow::Result<(
        SkirmishLaunchSession,
        [crate::app::session_types::NetworkVacancy;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
    )> {
        use crate::app::session_types::NetworkVacancy;
        use crate::skirmish_launch::{
            AiDifficulty, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        };
        let snapshot = self.network_snapshot(profile).clone();
        let mut mode = mode_by_id(modes, snapshot.game_mode)
            .or_else(|| modes.first())
            .ok_or_else(|| anyhow::anyhow!("network setup has no game mode"))?;
        // Modern online setup starts on a computer-capable mode. Select on
        // this working launch only; the retained native profile stays intact.
        if prefer_computer_mode && !mode.class.policy().lists_in_skirmish {
            mode = modes
                .iter()
                .find(|mode| mode.class == crate::skirmish_modes::MpModeClass::Battle)
                .or_else(|| {
                    modes
                        .iter()
                        .find(|mode| mode.class.policy().lists_in_skirmish)
                })
                .ok_or_else(|| {
                    anyhow::anyhow!("network setup has no computer-capable game mode")
                })?;
        }
        // 0x5ED5E7..0x5ED628: a WOL tournament or clan room refuses a mode
        // whose vtable+4 holds (Cooperative) for the default mode 5D5E10.
        let room_only = room.tournament_or_clan();
        if room_only && mode.class.policy().permits_all_allied {
            mode = modes.first().expect("checked above");
        }
        // 0x5ED69C..0x5ED6E0: a saved map IsValidMap refuses gives way to
        // the mode's default scenario (vtable+44): the first valid map
        // (5D6370), or Cooperative's campaign map (5C1CC0). When that finds
        // none, the default mode (5D5E10) and its +44 take over.
        let records = catalog.records();
        let preferred = usize::try_from(snapshot.scenario_index).unwrap_or(0);
        let valid = |mode: &SkirmishGameMode, index: usize| {
            // VERA: an Online row names no file here until Choose Map
            // downloads it, so a remembered index on one gives way too.
            records.get(index).is_some_and(|record| {
                !record.is_online()
                    && crate::map::skirmish_scenarios::is_valid_map(record, mode, room_only)
            })
        };
        let mut selected = valid(mode, preferred).then_some(preferred);
        if selected.is_none() && mode.class == crate::skirmish_modes::MpModeClass::Cooperative {
            let scenarios: Vec<&str> = records
                .iter()
                .map(|record| record.file_name.as_str())
                .collect();
            selected = self.cooperative_progress.default_scenario(
                &self.cooperative_registry,
                &mut self.scenario_rng,
                &scenarios,
            );
            if selected.is_none() {
                mode = modes.first().expect("checked above");
            }
        }
        let selected = selected
            .or_else(|| (0..records.len()).find(|index| valid(mode, *index)))
            .and_then(|index| records.get(index))
            .ok_or_else(|| anyhow::anyhow!("network game mode has no eligible map"))?;
        options.game_speed = crate::ui::shell::game_speed::SpeedContext::Offline.stored_speed(
            bounds.range(SkirmishTrackbarId::GameSpeed0x529).set_up(
                crate::ui::shell::game_speed::SpeedContext::Offline
                    .visual_position(snapshot.game_speed),
            ),
        );
        options.starting_credits = bounds.credits_value(bounds.set_up_credits(snapshot.credits));
        options.unit_count = bounds
            .range(SkirmishTrackbarId::UnitCount0x50c)
            .set_up(snapshot.unit_count);
        options.short_game = snapshot.short_game;
        options.super_weapons = snapshot.super_weapons_allowed;
        options.build_off_ally = snapshot.build_off_ally;
        options.mcv_redeploy = snapshot.mcv_repacks;
        options.crates = snapshot.crates_appear;
        if let Some(room) = snapshot.room {
            options.set_room_options(room);
        }
        if let Some(session) = snapshot.session {
            options.set_session_options(session);
        }
        let mut local = self.local_participant();
        local.set_observer(observe);
        local.slot.team = if mode.must_ally {
            LaunchTeam::Team(0)
        } else {
            LaunchTeam::None
        };
        let mut vacancies =
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT];
        let mut opponents = Vec::new();
        for (index, persisted) in snapshot.slots.iter().enumerate() {
            let row = (index + 1) as u8;
            // LAN's pointer categories are4Easy/5Normal/6Hard (5ED400 /
            // 5ED109..135), unlike offline's4+nativeDifficulty encoding.
            let difficulty = match persisted.row_type {
                4 => Some(AiDifficulty::Easy),
                5 => Some(AiDifficulty::Normal),
                6 => Some(AiDifficulty::Hard),
                8 => Some(AiDifficulty::Vera),
                _ => None,
            };
            // A fallback smaller map cannot admit an extended saved AI. This
            // read leaves the retained profile intact; map/mode admission below
            // remains owned by MatchSession::select_network_map. Native rows
            // keep their existing restore-then-capacity ordering.
            if row >= 8 && i32::from(row) >= selected.player_capacity && difficulty.is_some() {
                vacancies[usize::from(row)] = NetworkVacancy::Closed;
                continue;
            }
            if let Some(difficulty) = difficulty.filter(|_| !observe && !self.lan_observer()) {
                opponents.push(SkirmishAiSlot {
                    raw_slot_index: row,
                    country: menu_country_from_item_data(persisted.country)
                        .unwrap_or(LaunchCountry::America),
                    country_random: persisted.country == RANDOM_ITEM_DATA,
                    color_index: if self.lobby_colors.is_lobby_priority(persisted.colour) {
                        persisted.colour as u8
                    } else {
                        0
                    },
                    color_random: !self.lobby_colors.is_lobby_priority(persisted.colour),
                    start_position: LaunchStartPosition::Auto,
                    // RA2 Mode: no team, as `native_network_row_defaults` gives.
                    team: if mode.allies_allowed && !crate::util::ra2_launch::enabled() {
                        LaunchTeam::Team(3)
                    } else {
                        LaunchTeam::None
                    },
                    difficulty,
                });
            } else if persisted.row_type == 3 {
                vacancies[usize::from(row)] = NetworkVacancy::Closed;
            }
            // 5ED5A0 normalizes savedOpenObserver7 toOpen2; AI becomesOpen
            // for observer sessions. Live observer admission is a later event.
        }
        let launch = SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::from_game_mode(mode),
            Some(selected.file_name.clone()),
            vec![local],
            0,
            opponents,
            options,
        );
        Ok((launch, vacancies))
    }

    /// 5ED400 snapshots current controls into the retained LAN or WOL
    /// profile at Back/Start. It neither resolves random choices nor persists
    /// MultiPlayer.
    pub fn remember_network_setup(
        &mut self,
        profile: SetupProfile,
        launch: &SkirmishLaunchSession,
        vacancies: [Option<crate::app::session_types::NetworkVacancy>;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
        row_choices: [Option<crate::skirmish_launch::SkirmishLocalSlot>;
            crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
        catalog: &crate::app::scenario_catalog::ScenarioCatalog,
    ) {
        use crate::app::session_types::NetworkVacancy;
        use crate::skirmish_launch::AiDifficulty;
        let snapshot = match profile {
            SetupProfile::Lan => &mut self.lan_snapshot,
            SetupProfile::Wol => &mut self.wol_snapshot,
            SetupProfile::Skirmish => unreachable!("offline Skirmish is not a network profile"),
        };
        snapshot.game_mode = launch.mode.id;
        snapshot.scenario_index = catalog
            .records()
            .iter()
            .position(|record| {
                launch
                    .selected_map_file
                    .as_deref()
                    .is_some_and(|file| file.eq_ignore_ascii_case(&record.file_name))
            })
            .unwrap_or(0) as i32;
        snapshot.game_speed = launch.options.game_speed;
        snapshot.credits = launch.options.starting_credits;
        snapshot.unit_count = launch.options.unit_count;
        snapshot.short_game = launch.options.short_game;
        snapshot.super_weapons_allowed = launch.options.super_weapons;
        snapshot.build_off_ally = launch.options.build_off_ally;
        snapshot.mcv_repacks = launch.options.mcv_redeploy;
        snapshot.crates_appear = launch.options.crates;
        snapshot.room = Some(launch.options.room_options());
        snapshot.session = Some(launch.options.session_options());
        for (index, slot) in snapshot.slots.iter_mut().enumerate() {
            let row = (index + 1) as u8;
            *slot = if let Some(ai) = launch.opponents.iter().find(|ai| ai.raw_slot_index == row) {
                SkirmishPersistedSlot {
                    row_type: match ai.difficulty {
                        AiDifficulty::Easy => 4,
                        AiDifficulty::Normal => 5,
                        AiDifficulty::Hard => 6,
                        AiDifficulty::Vera => 8,
                    },
                    country: ai.country_shell_value(),
                    colour: ai.color_shell_value(),
                }
            } else if let Some(human) = launch
                .humans
                .iter()
                .find(|human| human.raw_slot_index == Some(row))
            {
                // A real participant pointer packs kind2, while the combo
                // getters still preserve that row's country/color (5ED400).
                SkirmishPersistedSlot {
                    row_type: 2,
                    country: human.slot.country_shell_value(human.is_observer()),
                    colour: human.slot.color_shell_value(),
                }
            } else {
                SkirmishPersistedSlot {
                    row_type: match vacancies[usize::from(row)] {
                        Some(NetworkVacancy::Closed) => 3,
                        Some(NetworkVacancy::OpenObserver) => 7,
                        _ => 2,
                    },
                    country: if vacancies[usize::from(row)] == Some(NetworkVacancy::OpenObserver) {
                        -3
                    } else {
                        row_choices[usize::from(row)]
                            .as_ref()
                            .map_or(RANDOM_ITEM_DATA, |choices| {
                                choices.country_shell_value(false)
                            })
                    },
                    colour: row_choices[usize::from(row)]
                        .as_ref()
                        .map_or(RANDOM_ITEM_DATA, |choices| choices.color_shell_value()),
                }
            };
        }
    }

    /// SessionClass__WriteMultiPlayerSettings 6990A0 writes every profile;
    /// only the network profile the setup edited can differ from disk.
    pub fn persist_network_setup(&mut self, profile: SetupProfile) {
        self.persist_preferences(|runtime, existing| {
            let preferences = runtime.update_local_preference_bytes(existing);
            runtime
                .network_snapshot(profile)
                .update_ini_bytes(&preferences)
        });
    }

    /// The LAN lobby's name box opens on the handle: the text it shows. The
    /// handle's bytes stay here for [`Self::set_lan_name`].
    pub fn open_lan_name_box(&mut self) -> String {
        self.lan_name_opened = self.local_preferences.handle_bytes.clone();
        self.handle_text()
    }

    /// Session handle `[0xA8B380]` from the LAN lobby's name box, which BB
    /// copies there on each change (`0x5DDE4A..0x5DDE78`).
    pub fn set_lan_name(&mut self, name: &str) {
        let opened = &self.lan_name_opened;
        let opened_text = crate::util::native_string::acp_decode(opened);
        self.local_preferences.handle_bytes = Self::name_box_bytes(name, &opened_text, opened);
        self.local_preferences.handle_source = HandleSource::Native;
    }

    /// Session handle `[0xA8B380]`: the WOL nickname after a successful login
    /// (`0x007864C0`).
    pub fn set_handle(&mut self, name: &str) {
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences.handle_bytes = crate::util::native_string::acp_encode(name);
        self.local_preferences
            .handle_bytes
            .truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
    }

    /// VERA online account identity is independent of native WOL/Handle byte
    /// limits. Keep one full name for every subsequent setup and rematch reader.
    pub fn accept_online_handle(&mut self, name: &str) -> anyhow::Result<()> {
        validate_online_handle(name)?;
        self.local_preferences.handle_bytes = name.as_bytes().to_vec();
        self.local_preferences.handle_source = HandleSource::AuthenticatedOnline;
        Ok(())
    }

    pub fn release_online_handle(&mut self) {
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences
            .handle_bytes
            .truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
    }

    /// `0x0069B760(side, 0)` and `0x0069B7E0(color, 0)`: with the draw flag
    /// clear, -2 (Random) stores item data 0 with Ex -2 and any other value
    /// is a concrete pick with Ex -1. The WOL connect applies the persona's
    /// Country and Color this way (`0x00786938`, `0x0078694B`). The draw
    /// branch (flag set) has no caller here.
    pub fn set_side_and_color(&mut self, side: i32, color: i32) {
        let preferences = &mut self.local_preferences;
        (preferences.side, preferences.side_ex) = persona_pick(side);
        (preferences.color_index, preferences.color_ex) = persona_pick(color);
    }

    pub fn lan_observer(&self) -> bool {
        self.lan_observer_mode != 0
    }

    /// BB Create/double-click compare the raw persisted integer with exactly1.
    pub fn lan_create_observer(&self) -> bool {
        self.lan_observer_mode == 1
    }

    pub fn set_lan_observer(&mut self, observer: bool) {
        self.lan_observer_mode = i32::from(observer);
    }

    /// `0x5EE190`: `[MultiPlayer] ObserverMode` from the process VERA.INI
    /// object (ReadInt, default 0), as `WOL_Main`'s settings reader ends
    /// (`0x0077DED0`). An unsaved lobby toggle reverts here.
    pub fn reload_observer_mode(&mut self) {
        let ini = IniFile::from_bytes(&self.settings_ini).unwrap_or_else(|_| IniFile::from_str(""));
        self.lan_observer_mode = ini
            .section_or_empty("MultiPlayer")
            .read_int("ObserverMode", 0);
    }

    /// `0x5EE1B0` alone: write `[MultiPlayer] ObserverMode` and save, as WOL
    /// Options' writer ends (`0x0077DFD0`).
    pub fn persist_observer_mode(&mut self) {
        self.persist_preferences(|runtime, existing| {
            crate::util::ini_writer::set_ini_values(
                existing,
                "MultiPlayer",
                &[(
                    "ObserverMode",
                    runtime.lan_observer_mode.to_string().as_str(),
                )],
            )
        });
    }

    /// BB Main Menu saves ObserverMode through 5EE1B0; this is separate from
    /// the six-field SessionClass writer and does not change Skirmish settings.
    pub fn persist_lan_preferences(&mut self) {
        self.persist_preferences(|runtime, existing| {
            let updated = runtime.update_local_preference_bytes(existing);
            crate::util::ini_writer::set_ini_values(
                &updated,
                "MultiPlayer",
                &[(
                    "ObserverMode",
                    runtime.lan_observer_mode.to_string().as_str(),
                )],
            )
        });
    }

    pub fn persist_local_preferences(&mut self) {
        self.persist_preferences(|runtime, existing| {
            runtime.update_local_preference_bytes(existing)
        });
    }

    /// BD full-options receive5E5AAB refreshes persistent Color+17C only;
    /// ColorEx and both Side fields retain their prior user selection.
    pub fn accept_network_local_color(&mut self, color_index: u8) {
        self.local_preferences.color_index = i32::from(color_index);
    }

    pub fn set_preferred_game_mode(&mut self, mode: i32) {
        self.local_preferences.game_mode = mode;
    }

    /// SessionClass6990A0's cache is shared by LAN, WOL and Skirmish.
    pub fn update_local_preferences(
        &mut self,
        player: &crate::skirmish_launch::SkirmishHumanSlot,
        mode: i32,
    ) {
        let handle_source = self.local_preferences.handle_source;
        let handle_bytes = if handle_source == HandleSource::AuthenticatedOnline {
            self.local_preferences.handle_bytes.clone()
        } else {
            // A network name is the handle widened byte by byte
            // (`local_participant`); narrowing it gives those bytes back.
            let mut bytes = crate::util::native_string::narrow_widened(&player.name);
            bytes.truncate(MULTIPLAYER_HANDLE_LIMIT_BYTES);
            bytes
        };
        self.local_preferences = LocalMultiplayerPreferences {
            toggles: self.local_preferences.toggles,
            handle_bytes,
            handle_source,
            side: if player.is_observer() {
                -3
            } else if player.slot.country_random {
                0
            } else {
                menu_country_item_data(player.slot.country)
            },
            side_ex: if !player.is_observer() && player.slot.country_random {
                RANDOM_ITEM_DATA
            } else {
                CONCRETE_ITEM_DATA
            },
            color_index: i32::from(player.slot.color_index),
            color_ex: if player.slot.color_random {
                RANDOM_ITEM_DATA
            } else {
                CONCRETE_ITEM_DATA
            },
            game_mode: mode,
        };
    }

    /// Host ProcessRandomAssignments69B8C0 consumes this process Scenario
    /// cursor. The accepted host seed reseeds gameplay later at52E619.
    /// A Random country never lands on one of VERA's room bans, `banned`.
    pub fn resolve_network_assignments(
        &mut self,
        session: &SkirmishLaunchSession,
        banned: &[LaunchCountry],
    ) -> Result<SkirmishLaunchSession, CooperativeError> {
        let progress = is_cooperative_mode(session).then(|| {
            self.cooperative_progress
                .active()
                .cloned()
                .unwrap_or_default()
        });
        let registry = &self.cooperative_registry;
        let roster = &self.cooperative_country_roster;
        let ares = self.country_roster_ares;
        let playable_countries = self.country_roster_playable_countries;
        let npatch = self.country_roster_npatch;
        let mut draw_country = |role, rng: &mut SimRng| {
            draw_shell_country(
                registry,
                progress.as_ref(),
                roster,
                ares,
                playable_countries,
                npatch,
                role,
                rng,
                banned,
            )
        };
        let mut assignments = ShellRandomAssignmentState::new(session, self.lobby_colors);
        assignments.resolve_humans(&mut self.scenario_rng, &mut draw_country)?;
        assignments.resolve_ai(&mut self.scenario_rng, &mut draw_country)?;
        let resolved = assignments.finish();
        self.validate_network_countries(&resolved)?;
        Ok(resolved)
    }

    /// Establish the front-end Scenario cursor, then construct Cooperative
    /// progress before reading the durable shell snapshot. Stock Cooperative
    /// data advances the freshly seeded cursor by ten logical `(0,2)` calls.
    pub fn initialize(
        seed: u32,
        process_assets: &mut crate::app::process_assets::ProcessAssets,
        ra2_dir: Option<&Path>,
        assets: Option<&AssetManager>,
        startup_rules: Option<&crate::rules::ruleset::RuleSet>,
        defaults: SkirmishGlobalDefaults,
    ) -> Self {
        let mut scenario_rng = SimRng::new(u64::from(seed));
        let cooperative_registry = assets
            .map(CooperativeRegistry::from_assets)
            .transpose()
            .unwrap_or_else(|err| {
                log::warn!("Could not load Cooperative campaign registry: {err}");
                None
            })
            .unwrap_or_default();
        let cooperative_progress =
            CooperativeProgressState::construct(&cooperative_registry, &mut scenario_rng)
                .unwrap_or_else(|err| {
                    log::warn!("Could not construct Cooperative progress state: {err}");
                    CooperativeProgressState::default()
                });
        let cooperative_country_roster = startup_rules
            .map(cooperative_country_roster_from_rules)
            .unwrap_or_default();
        let country_roster_ares = process_assets.reads_ares_way();
        let ini_path = ra2_dir.map(profile_file::path);
        let (
            snapshot,
            [lan_snapshot, wol_snapshot],
            local_preferences,
            lan_observer_mode,
            settings_ini,
        ) = load_persistence(ini_path.as_deref(), defaults);
        let setups_file = saved_setups_path(ini_path.as_deref())
            .and_then(|path| crate::util::file_system::read(path).ok())
            .unwrap_or_default();
        let last_setup = saved_setups::read_last_setup(&setups_file);
        let named_setups = saved_setups::read_named_setups(&setups_file);

        let mut runtime = Self {
            snapshot,
            lan_snapshot,
            wol_snapshot,
            local_preferences,
            settings_ini,
            lan_observer_mode,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng,
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path,
            last_setup,
            named_setups,
            cooperative_registry,
            cooperative_progress,
            cooperative_country_roster,
            country_roster_ares,
            country_roster_playable_countries: process_assets.playable_countries(),
            country_roster_npatch: process_assets.npatch_plays(),
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        };
        // The retained VERA.INI bytes are the process INI, so the cache has to
        // carry the whole `ReadMultiPlayer6980C0` read from the start: native
        // runs it (`52E11E`/`55FD31`) before any dialog reads `Side` back out of
        // the Session, and `Side` only resolves through `Countries6722F0`/`475540`.
        runtime.read_multiplayer_settings(process_assets);
        runtime
    }

    #[cfg(test)]
    fn snapshot(&self) -> &MultiplayerSetupSnapshot {
        &self.snapshot
    }

    /// A new `0x102`: the setup hydrate, the selected mode's Team refresh and
    /// the selected map's row hide pass, with VERA's map and last-setup fixes.
    pub fn open_skirmish_page(
        &self,
        state: &mut SkirmishShellState,
        catalog: &ScenarioCatalog,
        modes: &[SkirmishGameMode],
    ) {
        let maps = catalog.shell_maps();
        let records = catalog.records();
        self.hydrate_shell(state, maps, modes);
        // VERA: the last setup names its map by file, so a list that changed
        // since does not move the page to another map. Without it, a saved
        // index on an Online row (the list grew since it was saved) names no
        // file here: it moves to the first local map; with none, it goes past
        // the end, which Start reports as no selected map.
        let last = self
            .last_setup
            .as_ref()
            .and_then(|last| Some((local_map_index(records, &last.map)?, last)));
        if let Some((index, _)) = last {
            state.set_selected_map_idx(index);
        } else if records
            .get(state.selected_map_idx())
            .is_some_and(|record| record.is_online())
        {
            state.set_selected_map_idx(catalog.first_local_index().unwrap_or(records.len()));
        }
        align_client_map_mode(state, records, modes);
        crate::ui::skirmish_shell::repair_teams_for_selected_mode(state, modes);
        crate::ui::skirmish_shell::initialize_rows_for_selected_map(state, maps);
        // VERA: the page left on this map comes back, with the rows past
        // `[Skirmish]`'s seven and every start and team. The player's side
        // and colour come from `[MultiPlayer]`, which the network rooms
        // share. A country absent from this game's choices is repaired below.
        if let Some((_, last)) = last {
            let shown = SkirmishSavedSetup::capture(state, maps).player;
            let mut setup = last.setup.clone();
            // The last setup says whether the player watched.
            if setup.player.country != crate::ui::skirmish_shell::SkirmishCountryChoice::Observer {
                setup.player.country = shown.country;
            }
            setup.player.color = shown.color;
            // The editions seat computers differently (RA2 Mode on no team,
            // Yuri's Revenge on Team D where the mode allows alliances), so
            // a page left in the other one keeps this page's computer teams.
            if last.ra2 != crate::util::ra2_launch::enabled() {
                setup.keep_computer_teams_shown();
            }
            setup.apply(state, maps);
        }
        state.repair_country_selections();
    }

    /// VERA's Setups page: each named setup's name and when it was saved.
    pub fn named_setups(&self) -> impl Iterator<Item = (&str, u64)> {
        self.named_setups
            .iter()
            .map(|setup| (setup.name.as_str(), setup.saved))
    }

    /// Whether a setup of that name is saved, whatever its ASCII case.
    pub fn has_named_setup(&self, name: &str) -> bool {
        self.named_setups
            .iter()
            .any(|setup| saved_setups::same_name(&setup.name, name))
    }

    /// Save the page under `name` with its map and game mode, replacing a
    /// setup of the same name, and write `SkirmishSetups.ini`. A failed
    /// write keeps it for this run.
    pub fn save_named_setup(
        &mut self,
        name: &str,
        saved: u64,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
    ) {
        let Some(map) = maps.get(state.selected_map_idx()) else {
            return;
        };
        let setup = saved_setups::NamedSetup {
            name: name.trim().to_owned(),
            map: saved_setups::map_key(&map.file_name),
            mode: Some(state.selected_mode().id),
            saved,
            setup: SkirmishSavedSetup::capture(state, maps),
        };
        self.update_setups_file(|file| saved_setups::write_named_setup(file, &setup));
        self.named_setups
            .retain(|kept| !saved_setups::same_name(&kept.name, name));
        self.named_setups.push(setup);
    }

    /// Delete the named setup from the list and the file.
    pub fn delete_named_setup(&mut self, name: &str) {
        self.named_setups
            .retain(|kept| !saved_setups::same_name(&kept.name, name));
        self.update_setups_file(|file| saved_setups::remove_named_setup(file, name));
    }

    /// Put the named setup on the page: its game mode, its map, then its rows
    /// and options through the page's combo rules, as the last setup comes
    /// back on a visit. Returns the map's index, or `None` when no setup has
    /// that name or its map is not among the local maps; the page then
    /// stays as it was.
    pub fn load_named_setup(
        &self,
        name: &str,
        state: &mut SkirmishShellState,
        catalog: &ScenarioCatalog,
        modes: &[SkirmishGameMode],
    ) -> Option<usize> {
        let named = self
            .named_setups
            .iter()
            .find(|setup| saved_setups::same_name(&setup.name, name))?;
        let maps = catalog.shell_maps();
        let index =
            local_map_index(catalog.records(), &named.map).filter(|index| *index < maps.len())?;
        if let Some(mode) = named.mode.and_then(|id| mode_by_id(modes, id)) {
            state.set_selected_mode(mode.id.into());
        }
        state.set_selected_map_idx(index);
        align_client_map_mode(state, catalog.records(), modes);
        crate::ui::skirmish_shell::repair_teams_for_selected_mode(state, modes);
        crate::ui::skirmish_shell::initialize_rows_for_selected_map(state, maps);
        named.setup.apply(state, maps);
        Some(index)
    }

    /// Apply the one-time process snapshot to raw shell controls. The caller
    /// reconstructs Team defaults and map-capacity visibility afterward.
    pub fn hydrate_shell(
        &self,
        state: &mut SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {
        // VERA: the bots each computer row may pick (RFC 0001 6j).
        state.set_bots(crate::ui::skirmish_shell::BotChoices::read());
        // SkirmishDialog__OnSetup reads Session+0x18C (`[0xA8B3C4]`,
        // 0x006AEAC5), the `[Skirmish] GameMode` 0x00697F10 stores there
        // (called at 0x00698451), not `[MultiPlayer] GameMode` (Session+4).
        let selected_mode = mode_by_id(modes, self.snapshot.game_mode)
            .or_else(|| modes.first())
            .map_or(state.selected_mode(), |mode| mode.id.into());
        state.set_selected_mode(selected_mode);
        state.set_selected_map_idx(
            usize::try_from(self.snapshot.scenario_index)
                .ok()
                .filter(|index| *index < maps.len())
                .unwrap_or(0),
        );

        // `SkirmishDialog__OnSetup497` hands each saved value to its fresh
        // slider through `TBM_SETRANGE` and `TBM_SETPOS`.
        let bounds = state.trackbar_bounds();
        let speed = bounds.range(SkirmishTrackbarId::GameSpeed0x529);
        let units = bounds.range(SkirmishTrackbarId::UnitCount0x50c);
        state.set_game_speed(
            crate::ui::shell::game_speed::SpeedContext::Offline.stored_speed(
                speed.set_up(
                    crate::ui::shell::game_speed::SpeedContext::Offline
                        .visual_position(self.snapshot.game_speed),
                ),
            ),
        );
        state.set_starting_credits(bounds.set_up_credits(self.snapshot.credits));
        state.set_unit_count(units.set_up(self.snapshot.unit_count));
        state.set_short_game(self.snapshot.short_game);
        state.set_super_weapons(self.snapshot.super_weapons_allowed);
        state.set_build_off_ally(self.snapshot.build_off_ally);
        state.set_mcv_redeploy(self.snapshot.mcv_repacks);
        state.set_crates(self.snapshot.crates_appear);
        if let Some(session) = self.snapshot.session {
            let tech_level = crate::ui::skirmish_shell::game_options::admitted_tech_level(
                session.tech_level,
            )
            .unwrap_or(state.session().tech_level);
            state.set_session(crate::skirmish_launch::SessionOptions {
                tech_level,
                ..session
            });
        }

        state.set_player_name(player_name_from_profile(&self.handle_text()));
        // VERA: the page opens with the player seated; only the last setup
        // puts them back on Observer.
        state.set_player_observer(false);
        state.set_player_country(LaunchCountry::from_country_index(
            self.local_preferences.side.max(0) as u32,
        ));
        state.set_player_country_random(self.local_preferences.side_ex == RANDOM_ITEM_DATA);
        state.set_player_color_index(
            usize::try_from(self.local_preferences.color_index).unwrap_or(0),
        );
        state.set_player_color_claimed(self.local_preferences.color_ex != RANDOM_ITEM_DATA);
        // A saved extra colour these rules do not list (another mod's, say)
        // would stop Start; it comes back as Random instead. Values gamemd
        // could save keep its handling.
        if self.local_preferences.color_index
            > i32::from(crate::rules::skirmish_colors::OBSERVER_PRIORITY)
            && !state
                .lobby_colors()
                .is_lobby_priority(self.local_preferences.color_index)
        {
            state.set_player_color_index(0);
            state.set_player_color_claimed(false);
        }

        let lobby_colors = state.lobby_colors();
        for (opponent, persisted) in state.opponents_mut().iter_mut().zip(self.snapshot.slots.iter())
        {
            opponent.row_type = ai_row_type_from_persisted(persisted.row_type);
            opponent.enabled = opponent.row_type.is_active();
            if let Some(difficulty) = opponent.row_type.difficulty() {
                opponent.difficulty = difficulty;
            }

            opponent.country_random = persisted.country == RANDOM_ITEM_DATA;
            if let Some(country) = menu_country_from_item_data(persisted.country) {
                opponent.country = country;
                opponent.country_random = false;
            }

            opponent.color_claimed = lobby_colors.is_lobby_priority(persisted.colour);
            if opponent.color_claimed {
                opponent.color_index = persisted.colour as usize;
            }
        }
    }

    /// Pack every durable raw control value without resolving a launch copy.
    /// Production Start/Back uses [`Self::close_shell_transaction`] so the
    /// same fields are committed at their verified native phase boundaries.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pack_shell_snapshot(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);
        pack_snapshot_slots(&mut self.snapshot, state);
        pack_snapshot_options(&mut self.snapshot, state);
    }

    /// Run the common Start/Back state transaction in the verified order:
    /// selection fields, local country, raw Slot triples, local colour, all AI
    /// assignments, then slider/checkbox mirrors. The raw UI state is borrowed
    /// throughout and never replaced by the resolved launch copy.
    pub fn close_shell_transaction(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
        session: &SkirmishLaunchSession,
    ) -> Result<SkirmishLaunchSession, CooperativeError> {
        self.remember_last_setup(state, maps);
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);

        // Validation may already have built a borrowed-input session, but it is
        // a pure local read. Material launch state deliberately starts without
        // AI arrays so their first write occurs after the local-country draw.
        let staged_session = SkirmishLaunchSession::from_rows(
            session.mode.clone(),
            session.selected_map_file.clone(),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: session.local_player().name.clone(),
                slot: session.local_slot().clone(),
                // VERA: the page's Observer; its slot has no draw to make.
                role: session.local_player().role,
            }],
            0,
            Vec::new(),
            session.options.clone(),
        );
        // Skirmish never lists Cooperative (vtable +0x40 `0x005D6360`), so
        // no campaign record takes part here.
        let registry = &self.cooperative_registry;
        let roster = &self.cooperative_country_roster;
        let ares = self.country_roster_ares;
        let playable_countries = self.country_roster_playable_countries;
        let npatch = self.country_roster_npatch;
        let mut assignments = ShellRandomAssignmentState::new(&staged_session, self.lobby_colors);
        let mut draw_country = |role, rng: &mut SimRng| {
            draw_shell_country(
                registry,
                None,
                roster,
                ares,
                playable_countries,
                npatch,
                role,
                rng,
                &[],
            )
        };

        assignments.resolve_local_country(&mut self.scenario_rng, &mut draw_country)?;
        assignments.pack_ai_assignments(&session.opponents);
        pack_snapshot_slots(&mut self.snapshot, state);
        assignments.resolve_local_color(&mut self.scenario_rng);
        assignments.resolve_ai(&mut self.scenario_rng, &mut draw_country)?;
        pack_snapshot_options(&mut self.snapshot, state);
        let mut resolved = assignments.finish();
        // `staged_session` intentionally starts with no AI rows until
        // `pack_ai_assignments` runs after the local-country draw. Carry over
        // the input session's per-seat AI controller metadata (Wasm bot seats
        // and explicit AI profile/controller overrides) now that the resolved
        // opponent slots are in place.
        resolved
            .copy_ai_controller_metadata_from(session)
            .map_err(CooperativeError::InvalidBotSeat)?;
        self.validate_network_countries(&resolved)?;

        // Native Start/Back refreshes these cached SessionClass fields before
        // the unconditional writer at 0x006990A0. Keep the resolved concrete
        // values behind the raw -1/-2 markers so reopening the shell can show
        // Random without discarding the value selected for this launch.
        let handle_bytes = self.handle_bytes_for(state.player_name());
        let previous = &self.local_preferences;
        self.local_preferences = if state.player_observer() {
            // VERA: an observer plays no side or colour; the ones the
            // player last played with stay for when they play again.
            LocalMultiplayerPreferences {
                handle_bytes,
                handle_source: HandleSource::Native,
                game_mode: self.snapshot.game_mode,
                ..previous.clone()
            }
        } else {
            LocalMultiplayerPreferences {
                toggles: previous.toggles,
                handle_bytes,
                handle_source: HandleSource::Native,
                side: menu_country_item_data(resolved.local_slot().country),
                side_ex: if state.player_country_random() {
                    RANDOM_ITEM_DATA
                } else {
                    CONCRETE_ITEM_DATA
                },
                color_index: i32::from(resolved.local_slot().color_index),
                color_ex: if state.player_color_claimed() {
                    CONCRETE_ITEM_DATA
                } else {
                    RANDOM_ITEM_DATA
                },
                game_mode: self.snapshot.game_mode,
            }
        };
        Ok(resolved)
    }

    /// Pack the live controls into the durable record without a launch
    /// transaction. A terminal exit has no Start/Back phase, so this is the
    /// page the player leaves becoming the page the next visit shows. Random
    /// markers keep the value already cached behind them rather than drawing a
    /// replacement: no launch is happening, so no `Scenario` draw may be spent.
    pub fn pack_durable_state(
        &mut self,
        state: &SkirmishShellState,
        maps: &[MapMenuEntry],
        modes: &[SkirmishGameMode],
    ) {
        self.remember_last_setup(state, maps);
        pack_snapshot_selection(&mut self.snapshot, state, maps, modes);
        pack_snapshot_slots(&mut self.snapshot, state);
        pack_snapshot_options(&mut self.snapshot, state);
        self.local_preferences.handle_bytes = self.handle_bytes_for(state.player_name());
        self.local_preferences.handle_source = HandleSource::Native;
        self.local_preferences.game_mode = self.snapshot.game_mode;
        // VERA: Observer keeps the side and colour the player last chose;
        // the last setup remembers that they watched.
        if state.player_observer() {
            return;
        }
        if state.player_country_random() {
            self.local_preferences.side_ex = RANDOM_ITEM_DATA;
        } else {
            self.local_preferences.side = menu_country_item_data(state.player_country());
            self.local_preferences.side_ex = CONCRETE_ITEM_DATA;
        }
        if state.player_color_claimed() {
            self.local_preferences.color_index = i32::try_from(state.player_color_index())
                .unwrap_or(self.local_preferences.color_index);
            self.local_preferences.color_ex = CONCRETE_ITEM_DATA;
        } else {
            self.local_preferences.color_ex = RANDOM_ITEM_DATA;
        }
    }

    pub fn cooperative_setup_view(&self) -> CooperativeSetupView<'_> {
        CooperativeSetupView {
            player_countries: self
                .cooperative_progress
                .setup_countries(&self.cooperative_registry),
            description: self.cooperative_progress.description(),
            difficulty: self.cooperative_difficulty,
        }
    }

    pub fn cooperative_parts(&mut self) -> CooperativeParts<'_> {
        CooperativeParts {
            progress: &mut self.cooperative_progress,
            registry: &self.cooperative_registry,
            rng: &mut self.scenario_rng,
        }
    }

    /// The active record's `C0` text (`0x0049D680`): what `+0x60`
    /// publishes to every guest. None without a valid record.
    pub fn cooperative_campaign_text(&self) -> Option<String> {
        self.cooperative_progress
            .active()?
            .campaign_text(&self.cooperative_registry)
    }

    /// `0x0049E4F0`: the CoopCampMD `[Campaigns]` count, 0 without the file.
    pub fn cooperative_campaign_count(&self) -> u32 {
        self.cooperative_registry.campaigns.len() as u32
    }

    pub fn cooperative_registry(&self) -> &CooperativeRegistry {
        &self.cooperative_registry
    }

    /// A campaign's `CampaignName` string-table key, for `+0x4C`'s rows.
    pub fn cooperative_campaign_name(&self, campaign: usize) -> Option<&str> {
        self.cooperative_registry
            .campaign(campaign)
            .map(|campaign| campaign.campaign_name.as_str())
    }

    /// The campaign whose maps include `scenario`, a WOL room's listed map.
    pub fn cooperative_campaign_for_scenario(&self, scenario: &str) -> Option<usize> {
        self.cooperative_registry.campaign_for_scenario(scenario)
    }

    /// Cooperative's country check on one seat, run on a join
    /// (`0x005E1945..0x005E1973`) and by a round's repaint (`0x0046F6D0`):
    /// a country the mode does not admit (`+0x1C`) becomes its default
    /// (`+0x28`, Random when it has none).
    pub fn cooperative_admit_country(&self, slot: &mut SkirmishLocalSlot) {
        if self.cooperative_progress.admits_country(
            &self.cooperative_registry,
            &self.cooperative_country_roster,
            slot.country_shell_value(false),
        ) {
            return;
        }
        match self.cooperative_default_country() {
            Some(country) => {
                slot.country = country;
                slot.country_random = false;
            }
            None => slot.country_random = true,
        }
    }

    /// Cooperative `+0x28` as a launch country (a `HouseTypeClass` index):
    /// None is Random.
    pub fn cooperative_default_country(&self) -> Option<LaunchCountry> {
        let roster = &self.cooperative_country_roster;
        let index = (self.cooperative_progress).default_country(&self.cooperative_registry, roster);
        usize::try_from(index)
            .ok()
            .filter(|index| *index < roster.len())
            .map(|index| LaunchCountry::from_country_index(index as u32))
    }

    /// Cooperative mode+14 writes partner names before the later Start gates
    /// (5C1D80→49B760), retaining the active campaign progress record.
    pub fn bind_network_cooperative_partners(
        &mut self,
        launch: &SkirmishLaunchSession,
    ) -> bool {
        let names: Vec<_> = launch
            .humans
            .iter()
            .map(|human| human.name.as_str())
            .collect();
        self.cooperative_progress.bind_network_partners(&names)
    }

    pub fn cooperative_player_countries(&self) -> Option<Vec<LaunchCountry>> {
        let countries = self.cooperative_setup_view().player_countries?;
        Some(
            cooperative::country_indices_in_authored_order(
                countries,
                &self.cooperative_country_roster,
            )
            .into_iter()
            .map(|index| LaunchCountry::from_country_index(index as u32))
            .collect(),
        )
    }

    pub fn start_staging(&self) -> crate::map::preview::ScenarioStartStaging {
        self.scenario_start_staging
    }

    /// The accepted random map's staging (`0x0058B820`).
    pub fn stage_generated_starts(
        &mut self,
        staging: crate::map::preview::ScenarioStartStaging,
    ) {
        self.scenario_start_staging = staging;
    }

    pub fn observe_map_preview(&mut self, map: &MapMenuEntry) {
        self.scenario_start_header.apply(map.preview.start_header);
    }
    /// Cooperative mode+68 before shared random assignment; ordinary modes
    /// produce no effect. Retained preview Header and progress stay here.
    pub fn prepare_network_mode_start(
        &self,
        session: &SkirmishLaunchSession,
        map: &MapMenuEntry,
    ) -> Result<cooperative::CooperativeAiPreparation, CooperativeError> {
        if !session.mode.class.uses_cooperative_setup() {
            return Ok(Default::default());
        }
        // 0x005C30C0 reads the campaign at +0x33C.
        let campaign = self.cooperative_progress.campaign();
        cooperative::prepare_ai(
            &self.cooperative_registry,
            self.cooperative_progress.active(),
            campaign,
            self.scenario_start_header,
            map.player_capacity,
            self.cooperative_difficulty,
            &session.opponents,
        )
    }
    /// Cooperative mode+64 after current-round assignment draws all later
    /// round country/color pairs from the same process Scenario stream.
    /// Only the draws matter: C1, which carries the rounds, is not sent.
    pub fn complete_network_mode_assignments(
        &mut self,
        session: &SkirmishLaunchSession,
    ) -> Result<(), CooperativeError> {
        if !session.mode.class.uses_cooperative_setup() {
            return Ok(());
        }
        // 0x005C2710 reads the campaign at +0x33C.
        let campaign = self.cooperative_progress.campaign();
        let colors: Vec<_> = session
            .humans
            .iter()
            .map(|human| i32::from(human.slot.color_index))
            .collect();
        self.cooperative_progress
            .prepare_round_assignments(
                &self.cooperative_registry,
                campaign,
                &self.cooperative_country_roster,
                &colors,
                &mut self.scenario_rng,
            )
            .map(drop)
    }

    pub fn cooperative_difficulty(&self) -> i32 {
        self.cooperative_difficulty
    }

    /// `[0xA8B254]`.
    pub fn scenario_index(&self) -> usize {
        self.scenario_index
    }

    pub fn set_scenario_index(&mut self, index: usize) {
        self.scenario_index = index;
    }

    /// BC5DEE63/C278FA0A and received options5E4F44 retain this process integer.
    /// Cooperative5C31A5 later maps0→Easy,1→Normal,other→Hard.
    pub fn set_cooperative_difficulty(&mut self, difficulty: i32) {
        self.cooperative_difficulty = difficulty;
    }

    /// Effective saved Skirmish Game Options (`SessionOptions`), preferring
    /// `[Last Setup]` when present and otherwise falling back to `[Skirmish]`'s
    /// process snapshot.
    pub fn effective_skirmish_session(&self) -> Option<crate::skirmish_launch::SessionOptions> {
        self.last_setup
            .as_ref()
            .map(|last| last.setup.session)
            .or(self.snapshot.session)
    }

    /// Update Skirmish Game Options changed outside the Skirmish screen (for
    /// example by switching or editing a Play Profile) in both the cached
    /// process snapshot and `[Last Setup]` so opening Skirmish now or after a
    /// restart keeps the profile's rules.
    pub fn sync_skirmish_session_options(
        &mut self,
        session: crate::skirmish_launch::SessionOptions,
    ) {
        self.sync_skirmish_session_options_with_short_game(session, None);
    }

    /// Variant of [`Self::sync_skirmish_session_options`] that also applies an
    /// explicit `ShortGame` override (such as restoring prior `ShortGame` when
    /// switching back from a `Bases=false` profile).
    pub fn sync_skirmish_session_options_with_short_game(
        &mut self,
        session: crate::skirmish_launch::SessionOptions,
        short_game: Option<bool>,
    ) {
        let effective_short_game = if !session.bases {
            Some(false)
        } else {
            short_game
        };
        self.snapshot.session = Some(session);
        if let Some(short_game) = effective_short_game {
            self.snapshot.short_game = short_game;
        }
        if let Some(last) = self.last_setup.as_mut() {
            last.setup.session = session;
            if let Some(short_game) = effective_short_game {
                last.setup.short_game = short_game;
            }
            let updated = last.clone();
            self.update_setups_file(|file| saved_setups::write_last_setup(file, &updated));
        }
    }

    /// Apply only the specific Skirmish Game Option keys touched by startup
    /// Play Profile reconciliation, preserving any untouched defaults loaded
    /// from the mod's `[MultiplayerDialogSettings]` or existing `[Last Setup]`.
    pub fn apply_skirmish_session_overrides(
        &mut self,
        overrides: &crate::app::persistence::play_profiles::ReconciledSkirmishPatch,
    ) {
        if overrides.is_empty() {
            return;
        }
        let short_game = overrides.short_game_override();
        if let Some(session) = self.snapshot.session.as_mut() {
            overrides.apply_to(session);
            if let Some(short_game) = short_game {
                self.snapshot.short_game = short_game;
            }
        }
        if let Some(last) = self.last_setup.as_mut() {
            overrides.apply_to(&mut last.setup.session);
            if let Some(short_game) = short_game {
                last.setup.short_game = short_game;
            }
            let updated = last.clone();
            self.update_setups_file(|file| saved_setups::write_last_setup(file, &updated));
        }
    }

    /// Apply all snapshot keys to one in-memory buffer and perform one write.
    /// Failure is intentionally nonfatal, matching the native caller. VERA's
    /// last setup then goes to `SkirmishSetups.ini`.
    pub fn persist_snapshot(&mut self) {
        self.persist_preferences(|runtime, existing| runtime.update_persistence_bytes(existing));
        if let Some(last) = &self.last_setup {
            self.update_setups_file(|file| saved_setups::write_last_setup(file, last));
        }
    }

    /// Cooperative `+0xA0` after a won mission (`0x005C3783..0x005C381F`):
    /// the active record adds the mission (`0x0049B930`), then
    /// `0x0049C5A0` writes coopsave.ini beside the profile. `None` without
    /// an active record; else whether the save reported success (a failed
    /// file write still reports it, as natively).
    pub fn record_cooperative_win(
        &mut self,
        rows: [&cooperative::CooperativeMissionRow; 2],
        elapsed: i32,
        house: [(i32, i32); 2],
    ) -> Option<bool> {
        let record = self.cooperative_progress.active_mut()?;
        record.record_win(rows, elapsed);
        match record.coop_save(
            &self.cooperative_registry,
            &self.cooperative_country_roster,
            house,
        ) {
            cooperative::CoopSave::Failed => Some(false),
            cooperative::CoopSave::Unchanged => Some(true),
            cooperative::CoopSave::Write { section, values } => {
                self.write_coop_save(&section, &values);
                Some(true)
            }
        }
    }

    /// coopsave.ini beside the profile, where `0x0049C5A0` writes it.
    fn coop_save_path(&self) -> Option<std::path::PathBuf> {
        self.ini_path
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| dir.join(cooperative::COOP_SAVE_INI))
    }

    /// VERA: keep the page as shown for the next visit to its map.
    fn remember_last_setup(&mut self, state: &SkirmishShellState, maps: &[MapMenuEntry]) {
        if let Some(map) = maps.get(state.selected_map_idx()) {
            self.last_setup = Some(saved_setups::LastSetup {
                map: saved_setups::map_key(&map.file_name),
                ra2: crate::util::ra2_launch::enabled(),
                setup: SkirmishSavedSetup::capture(state, maps),
            });
        }
    }

    /// Rewrite `SkirmishSetups.ini` beside the profile; a failure is logged.
    fn update_setups_file(&self, update: impl FnOnce(&[u8]) -> Vec<u8>) {
        let Some(path) = saved_setups_path(self.ini_path.as_deref()) else {
            return;
        };
        let existing = crate::util::file_system::read(&path).unwrap_or_default();
        if let Err(err) = crate::util::file_system::write(&path, update(&existing)) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    /// The saved-campaign readers' file (`0x0049D120`, `0x0049D390`,
    /// `0x0049C0D0`): `None` when it cannot be read, as `ReadCCFile`
    /// failing makes each of them return false.
    pub fn cooperative_save(&self) -> Option<IniFile> {
        let bytes = crate::util::file_system::read(self.coop_save_path()?).ok()?;
        Some(IniFile::from_bytes(&bytes).unwrap_or_else(|_| IniFile::from_str("")))
    }

    /// CCINIClass reads coopsave.ini (a read failure leaves it empty),
    /// clears the section, puts the keys and saves the whole file.
    fn write_coop_save(&self, section: &str, values: &[(String, String)]) {
        let Some(path) = self.coop_save_path() else {
            return;
        };
        let existing = crate::util::file_system::read(&path).unwrap_or_default();
        let values: Vec<(&str, &str)> = values
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let updated = crate::util::ini_writer::replace_ini_section(&existing, section, &values);
        if let Err(err) = crate::util::file_system::write(&path, updated) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    /// Cooperative `+0xA8` (`0x005C42D0`): `None` without an active record
    /// (the dialog does not run), else `CurrentMap < count` (`0x005C4432`).
    pub fn cooperative_can_continue(&self) -> Option<bool> {
        Some(self.cooperative_progress.active()?.can_continue())
    }

    /// Cooperative `+0xA4` (`0x005C44E0`): after a won mission with the
    /// active record past its last stage, the campaign type and
    /// `0x0049BCE0`'s tallies and time for the campaign-end dialog `0xBC7`.
    /// `first_house_name` is the first human House's narrowed UI name.
    pub fn cooperative_campaign_end(
        &self,
        first_house_name: &[u8],
    ) -> Option<(i32, Option<([[i32; 4]; 2], i32)>)> {
        let record = self.cooperative_progress.active()?;
        (!record.can_continue()).then(|| {
            (
                record.campaign_type,
                record.campaign_end_tallies(first_house_name),
            )
        })
    }

    /// `0x0049D070` on the active record: the next stage's map token.
    pub fn cooperative_next_scenario_token(&self) -> Option<&str> {
        self.cooperative_progress.active()?.next_scenario_token()
    }

    fn persist_preferences(&mut self, update: impl Fn(&Self, &[u8]) -> Vec<u8>) {
        // WriteINI mutates process8870C0 before the fallible filesystem write.
        let process_updated = update(self, &self.settings_ini);
        self.settings_ini = process_updated;
        let Some(path) = self.ini_path.as_deref() else {
            return;
        };
        let Some(directory) = path.parent() else {
            return;
        };
        if let Err(err) = profile_file::update(directory, |existing| update(self, existing)) {
            log::warn!("Could not write {}: {err}", path.display());
        }
    }

    /// Compose the active offline writer's two relevant sections in native
    /// order, then let the owner perform one final filesystem write.
    fn update_persistence_bytes(&self, existing: &[u8]) -> Vec<u8> {
        let updated = self.update_local_preference_bytes(existing);
        self.snapshot.update_ini_bytes(&updated)
    }

    pub fn mark_gameplay_scenario_return_pending(&mut self) {
        self.gameplay_scenario_return_pending = true;
    }

    /// Clear_Scene685237 resets the retained Scenario header before fresh
    /// map parsing. Even a failed load has crossed that reset boundary.
    pub fn begin_fresh_scenario_load(&mut self) {
        self.scenario_start_header = crate::map::preview::ScenarioStartHeader::default();
    }

    pub fn observe_loaded_scenario_header(
        &mut self,
        ini: &crate::rules::ini_parser::IniFile,
    ) {
        self.scenario_start_header.read_ini(ini);
    }

    /// Return the live Scenario cursor and saved header as one shell handoff.
    pub fn capture_returned_gameplay_scenario(
        &mut self,
        gameplay_rng: SimRng,
        start_header: crate::map::preview::ScenarioStartHeader,
    ) -> bool {
        if !self.gameplay_scenario_return_pending {
            return false;
        }
        self.scenario_rng = gameplay_rng;
        self.scenario_start_header = start_header;
        self.gameplay_scenario_return_pending = false;
        true
    }

    /// Return the process MapSeed options for a setup instance. Only the first
    /// entry with the constructor sentinel spends a Scenario word; later
    /// entries reuse the stored seed and all other edited fields.
    ///
    /// gamemd provenance: setup `WM_INITDIALOG` at
    /// 0x00596BB1..0x00596BC8 calls Scenario `RandomRanged(0,0xFFFF)` only
    /// when MapSeed+0x74 is -1. The global MapSeed survives dialog teardown.
    pub fn random_map_options_for_setup(&mut self) -> crate::map::rmg::RmgOptions {
        if self.random_map_options.seed == -1 {
            self.random_map_options.seed =
                self.scenario_rng.next_range_u32_inclusive(0, 0xFFFF) as i32;
        }
        self.random_map_options.normalize();
        self.random_map_options.clone()
    }

    /// `RandomMapSetupDialog::Run @ 0x00595BC0` reads RMGMD.INI before the
    /// dialog opens; Ares' MapSeedClass_LoadFromINI (Ares.dll 1006ABF0, hook
    /// 0x5982D5) takes `[General] GenerateUrbanAreas=` into the urban switch
    /// on the process's first read only. The shell calls it only when
    /// Ares.dll is loaded (the game is read the Ares way).
    pub fn read_generate_urban_areas_once(
        &mut self,
        settings: &crate::map::rmg::RmgSettings,
    ) {
        if !self.urban_areas_read {
            self.random_map_options.urban_areas = settings.generate_urban_areas;
            self.urban_areas_read = true;
        }
    }

    /// Persist the dialog's working record back into the process MapSeed owner.
    pub fn remember_random_map_options(&mut self, options: &crate::map::rmg::RmgOptions) {
        self.random_map_options = options.clone();
        self.random_map_options.normalize();
    }

    /// Replay the generated Building constructors on the shell Scenario owner.
    /// Geometry stays MapGen-only; every trace row, including discarded
    /// objects, represents exactly one raw Techno constructor word.
    ///
    /// gamemd provenance: TechnoClass constructor 0x006F3254 calls raw
    /// Scenario `Random__Next`; CABHUT reaches it through
    /// 0x005904B0 -> 0x0043B740 and the other RMG Building owners share it.
    pub fn replay_random_map_preview_construction(
        &mut self,
        trace: &crate::map::rmg::RmgConstructionTrace,
    ) {
        for (expected_ordinal, event) in trace.events.iter().enumerate() {
            debug_assert_eq!(event.ordinal, expected_ordinal);
            let _ = self.scenario_rng.next_u32();
        }
    }

    #[cfg(test)]
    fn scenario_rng_state(&self) -> u64 {
        self.scenario_rng.state()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn scenario_rng_logical_state_for_test(
        &self,
    ) -> crate::sim::rng::SimRngLogicalState {
        self.scenario_rng.logical_state()
    }
}

fn pack_snapshot_selection(
    snapshot: &mut MultiplayerSetupSnapshot,
    state: &SkirmishShellState,
    maps: &[MapMenuEntry],
    modes: &[SkirmishGameMode],
) {
    snapshot.game_mode = state.selected_mode()
        .resolve(modes)
        .or_else(|| modes.first())
        .map(|mode| mode.id)
        .unwrap_or(0);
    snapshot.scenario_index = if state.selected_map_idx() < maps.len() {
        i32::try_from(state.selected_map_idx()).unwrap_or(0)
    } else {
        0
    };
}

fn pack_snapshot_slots(snapshot: &mut MultiplayerSetupSnapshot, state: &SkirmishShellState) {
    for (index, destination) in snapshot.slots.iter_mut().enumerate() {
        let Some(opponent) = state.opponents().get(index) else {
            *destination = SkirmishPersistedSlot {
                row_type: 1,
                country: RANDOM_ITEM_DATA,
                colour: RANDOM_ITEM_DATA,
            };
            continue;
        };
        *destination = SkirmishPersistedSlot {
            row_type: persisted_row_type(opponent.row_type),
            country: if opponent.country_random {
                RANDOM_ITEM_DATA
            } else {
                menu_country_item_data(opponent.country)
            },
            colour: if opponent.color_claimed {
                i32::try_from(opponent.color_index).unwrap_or(RANDOM_ITEM_DATA)
            } else {
                RANDOM_ITEM_DATA
            },
        };
    }
}

fn pack_snapshot_options(snapshot: &mut MultiplayerSetupSnapshot, state: &SkirmishShellState) {
    snapshot.game_speed = state.game_speed();
    snapshot.credits = state.credits();
    snapshot.unit_count = state.unit_count();
    snapshot.short_game = state.short_game();
    snapshot.super_weapons_allowed = state.super_weapons();
    snapshot.build_off_ally = state.build_off_ally();
    snapshot.mcv_repacks = state.mcv_redeploy();
    snapshot.crates_appear = state.crates();
    snapshot.session = Some(*state.session());
}

pub fn skirmish_global_defaults(state: &SkirmishShellState) -> SkirmishGlobalDefaults {
    SkirmishGlobalDefaults {
        game_mode: state.selected_mode().id,
        scenario_index: i32::try_from(state.selected_map_idx()).unwrap_or(0),
        game_speed: state.game_speed(),
        credits: state.credits(),
        unit_count: state.unit_count(),
        short_game: state.short_game(),
        super_weapons_allowed: state.super_weapons(),
        build_off_ally: state.build_off_ally(),
        mcv_repacks: state.mcv_redeploy(),
        crates_appear: state.crates(),
        session: *state.session(),
    }
}

/// One shell Random country. VERA's room bans redraw a draw that lands on a
/// `banned` country, so a room without bans draws exactly as native does;
/// Cooperative keeps its campaign's own countries. `ares`: Ares.dll is loaded
/// for the roster (the game is read the Ares way).
fn draw_shell_country(
    registry: &CooperativeRegistry,
    progress: Option<&CooperativeProgressRecord>,
    roster: &[CooperativeCountryRosterEntry],
    ares: bool,
    playable_countries: u32,
    npatch: bool,
    role: RandomCountryRole,
    rng: &mut SimRng,
    banned: &[LaunchCountry],
) -> Result<LaunchCountry, CooperativeError> {
    if progress.is_some() {
        return draw_native_shell_country(
            registry,
            progress,
            roster,
            ares,
            playable_countries,
            npatch,
            role,
            rng,
        );
    }
    // Retail bans at most two of the countries a draw reaches; a mod
    // that bans every one of them fails here instead of drawing forever.
    for _ in 0..64 {
        let country = draw_native_shell_country(
            registry,
            progress,
            roster,
            ares,
            playable_countries,
            npatch,
            role,
            rng,
        )?;
        if !banned.contains(&country) {
            return Ok(country);
        }
    }
    Err(CooperativeError::NoEligibleRandomCountries)
}

fn draw_native_shell_country(
    registry: &CooperativeRegistry,
    progress: Option<&CooperativeProgressRecord>,
    roster: &[CooperativeCountryRosterEntry],
    ares: bool,
    playable_countries: u32,
    npatch: bool,
    role: RandomCountryRole,
    rng: &mut SimRng,
) -> Result<LaunchCountry, CooperativeError> {
    if let Some(progress) = progress {
        // Cooperative stages author their own player/enemy country lists, so
        // they draw over the full roster; PlayableCountries caps the general
        // random skirmish draw, not an authored campaign list.
        let cooperative_role = match role {
            RandomCountryRole::Human => CooperativeCountryRole::Player,
            RandomCountryRole::Ai { .. } => CooperativeCountryRole::Enemy,
        };
        draw_country_for_progress(registry, progress, cooperative_role, roster, rng)
            .map(|index| LaunchCountry::from_country_index(index as u32))
    } else if ares {
        // Ares 3.0 HouseTypeExt::PickRandomCountry, when Ares.dll is loaded
        // (the game is read the Ares way): 1001DD30 (hook 0x0069B670) for AI
        // rows, 1001DD50 (hook 0x0069B774) for humans.
        let ai = matches!(role, RandomCountryRole::Ai { .. });
        let weight = |entry: &CooperativeCountryRosterEntry| {
            if ai {
                entry.ai_random_weight
            } else {
                entry.random_weight
            }
        };
        let eligible = |entry: &CooperativeCountryRosterEntry| {
            entry.multiplay
                && weight(entry) > 0
                && (!npatch
                    || entry
                        .country_index
                        .is_some_and(|country_index| country_index <= playable_countries))
        };
        let total: u64 = roster
            .iter()
            .filter(|entry| eligible(entry))
            .map(|entry| u64::try_from(weight(entry)).unwrap_or(0))
            .sum();
        if total == 0 {
            return Err(CooperativeError::NoEligibleRandomCountries);
        }
        let draw = u64::from(
            rng.next_range_u32_inclusive(0, u32::try_from(total - 1).unwrap_or(u32::MAX)),
        );
        let mut cumulative = 0u64;
        for (index, entry) in roster.iter().enumerate() {
            if !eligible(entry) {
                continue;
            }
            cumulative += u64::try_from(weight(entry)).unwrap_or(0);
            if draw < cumulative {
                let country_index = entry
                    .country_index
                    .unwrap_or(u32::try_from(index).unwrap_or(u32::MAX));
                return Ok(LaunchCountry::from_country_index(country_index));
            }
        }
        Err(CooperativeError::NoEligibleRandomCountries)
    } else {
        // NPatch widens the draw to `PlayableCountries`; its default 9 keeps
        // the stock draw, including RA2's 0..=8 upper bound. A mod that
        // reaches past Yuri keeps its own limit.
        if !npatch || playable_countries == u32::from(LaunchCountry::Yuri.raw_index()) {
            return Ok(LaunchCountry::draw_stock(rng));
        }
        let limit = if roster.is_empty() {
            playable_countries
        } else {
            playable_countries.min(u32::try_from(roster.len() - 1).unwrap_or(u32::MAX))
        }
        .min(u32::from(u16::MAX));
        Ok(LaunchCountry::from_country_index(
            rng.next_range_u32_inclusive(0, limit),
        ))
    }
}

fn load_persistence(
    path: Option<&Path>,
    defaults: SkirmishGlobalDefaults,
) -> (
    MultiplayerSetupSnapshot,
    [MultiplayerSetupSnapshot; 2],
    LocalMultiplayerPreferences,
    i32,
    Vec<u8>,
) {
    let fallback = || {
        (
            MultiplayerSetupSnapshot::from_global_defaults(defaults, SetupProfile::Skirmish),
            [SetupProfile::Lan, SetupProfile::Wol]
                .map(|profile| MultiplayerSetupSnapshot::from_global_defaults(defaults, profile)),
            LocalMultiplayerPreferences::default(),
            0,
            Vec::new(),
        )
    };
    let Some(path) = path else {
        return fallback();
    };
    match crate::util::file_system::read(path) {
        Ok(bytes) => {
            let snapshot = read_setup_snapshot(&bytes, defaults, SetupProfile::Skirmish)
                .unwrap_or_else(|err| {
                    log::warn!(
                        "Could not parse Skirmish settings from {}: {err}",
                        path.display()
                    );
                    MultiplayerSetupSnapshot::from_global_defaults(defaults, SetupProfile::Skirmish)
                });
            // 5EE190: process INI / MultiPlayer / ObserverMode, ReadInt default0.
            let observer = IniFile::from_bytes(&bytes).ok().map_or(0, |ini| {
                ini.section_or_empty("MultiPlayer")
                    .read_int("ObserverMode", 0)
            });
            let network = [SetupProfile::Lan, SetupProfile::Wol].map(|profile| {
                read_setup_snapshot(&bytes, defaults, profile).unwrap_or_else(|_| {
                    MultiplayerSetupSnapshot::from_global_defaults(defaults, profile)
                })
            });
            (
                snapshot,
                network,
                LocalMultiplayerPreferences::default(),
                observer,
                bytes,
            )
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => fallback(),
        Err(err) => {
            log::warn!(
                "Could not read Skirmish settings from {}: {err}",
                path.display()
            );
            fallback()
        }
    }
}

fn read_local_preference_fields(ini: &IniFile, preferences: &mut LocalMultiplayerPreferences) {
    let Some(section) = ini.section("MultiPlayer") else {
        return;
    };

    // `SessionClass` reader at 0x006980C0: `ReadCommaHexUTF16(0x14)` over the
    // `TXT_NONAME` default. The visible units become handle bytes by their low
    // byte, and a handle that ends up empty keeps the current one.
    let default_handle: Vec<u16> = preferences
        .handle_bytes
        .iter()
        .map(|byte| u16::from(*byte))
        .collect();
    let handle_bytes: Vec<u8> = section
        .read_comma_hex_utf16("Handle", &default_handle, MULTIPLAYER_HANDLE_UNITS)
        .into_iter()
        .map(|unit| unit as u8)
        .take_while(|byte| *byte != 0)
        .take(MULTIPLAYER_HANDLE_LIMIT_BYTES)
        .collect();
    if preferences.handle_source == HandleSource::Native && !handle_bytes.is_empty() {
        preferences.handle_bytes = handle_bytes;
    }
    // An install that stored the stock default keeps it unique per device, so an
    // upgrade reaches the same name the fresh-install path starts with.
    if preferences.handle_bytes == DEFAULT_MULTIPLAYER_HANDLE {
        preferences.handle_bytes = stock_handle_bytes();
    }
    //6982E2 supplies the retained raw field as ReadInt default;6982FD stores
    //it without a display-range clamp. Projection never rewrites this cache.
    preferences.color_index = section.read_int("Color", preferences.color_index);
    preferences.side_ex = section.read_int("SideEx", preferences.side_ex);
    preferences.color_ex = section.read_int("ColorEx", preferences.color_ex);
    (preferences.color_index, preferences.color_ex) =
        loaded_color_pick(preferences.color_index, preferences.color_ex);
    preferences.game_mode = section.read_int("GameMode", DEFAULT_MULTIPLAYER_GAME_MODE);
    // 0x00698366..0x006983E4: ReadBool 0x005295F0 over the held values,
    // WOL first, taunts then scroll text. WriteMultiPlayerSettings does not
    // write them back.
    let toggles = &mut preferences.toggles;
    toggles.wol_taunts = section.read_bool("WOLTaunts", toggles.wol_taunts);
    toggles.lan_taunts = section.read_bool("LANTaunts", toggles.lan_taunts);
    toggles.wol_scroll_text = section.read_bool("WOLScrollText", toggles.wol_scroll_text);
    toggles.lan_scroll_text = section.read_bool("LANScrollText", toggles.lan_scroll_text);
}

fn encode_multiplayer_handle(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(3));
    for byte in bytes {
        encoded.push_str(&format!("{byte:x},"));
    }
    encoded
}

fn is_cooperative_mode(session: &SkirmishLaunchSession) -> bool {
    session.mode.class == crate::skirmish_modes::MpModeClass::Cooperative
}

fn ai_row_type_from_persisted(value: i32) -> SkirmishAiRowType {
    match value {
        4 => SkirmishAiRowType::Hard,
        5 => SkirmishAiRowType::Normal,
        6 => SkirmishAiRowType::Easy,
        8 => SkirmishAiRowType::Vera,
        _ => SkirmishAiRowType::None,
    }
}

/// Code 8 extends the original rows past LAN observer code 7. A bot is kept as
/// the Normal computer whose difficulty it plays (RFC 0001 6j).
fn persisted_row_type(value: SkirmishAiRowType) -> i32 {
    match value {
        SkirmishAiRowType::None => 1,
        SkirmishAiRowType::Hard => 4,
        SkirmishAiRowType::Normal | SkirmishAiRowType::Bot(_) => 5,
        SkirmishAiRowType::Easy => 6,
        SkirmishAiRowType::Vera => 8,
    }
}

/// VERA: the local map a saved setup names by [`saved_setups::map_key`]. An
/// Online row names no file here.
fn local_map_index(records: &[SkirmishScenarioRecord], map: &str) -> Option<usize> {
    records
        .iter()
        .position(|record| !record.is_online() && saved_setups::map_key(&record.file_name) == map)
}

/// A catalog can change the modes of a saved map, and a stock setup can be
/// restored with the mod's first map. Keep the map and choose a playable mode.
fn align_client_map_mode(
    state: &mut SkirmishShellState,
    records: &[SkirmishScenarioRecord],
    modes: &[SkirmishGameMode],
) {
    let Some(record) = records
        .get(state.selected_map_idx())
        .filter(|record| record.source == SkirmishScenarioSource::ClientCatalog)
    else {
        return;
    };
    let supports = |mode: &SkirmishGameMode| record_matches_mode(record, mode);
    if !state.selected_mode().resolve(modes).is_some_and(supports)
        && let Some(index) = modes.iter().position(supports)
        && let Some(selection) = SkirmishModeSelection::for_skirmish_row(index, modes)
    {
        state.set_selected_mode(selection);
    }
}

/// `SkirmishSetups.ini` beside the profile, like coopsave.ini.
fn saved_setups_path(ini_path: Option<&Path>) -> Option<PathBuf> {
    Some(ini_path?.parent()?.join(saved_setups::FILE_NAME))
}

/// `0x0069B760(value, 0)` / `0x0069B7E0(value, 0)`'s item data and Ex
/// ([`MultiplayerShellRuntime::set_side_and_color`]).
fn persona_pick(value: i32) -> (i32, i32) {
    if value == RANDOM_ITEM_DATA {
        (0, RANDOM_ITEM_DATA)
    } else {
        (value, CONCRETE_ITEM_DATA)
    }
}

/// `[MultiPlayer] Color=` and `ColorEx=` as VERA.INI holds a colour pick.
///
/// A game from before VERA's extra lobby colours reads `Color` as one of
/// gamemd's eight and cannot start a Skirmish with any other, and reads
/// `ColorEx` only as "Random or not". So an extra colour is saved in
/// `ColorEx`, beside the first of the eight: that game plays the first colour
/// and its own next save drops the extra one. A Random pick saves none of it.
fn saved_color_pick(color: i32, color_ex: i32) -> (i32, i32) {
    if !is_extra_color(color) {
        (color, color_ex)
    } else if color_ex == RANDOM_ITEM_DATA {
        (0, RANDOM_ITEM_DATA)
    } else {
        (0, color)
    }
}

/// [`saved_color_pick`] read back: an extra colour in `ColorEx` is the pick.
fn loaded_color_pick(color: i32, color_ex: i32) -> (i32, i32) {
    if is_extra_color(color_ex) {
        (color_ex, CONCRETE_ITEM_DATA)
    } else {
        (color, color_ex)
    }
}

/// Whether `color` can be one of VERA's extra lobby colours (9..=30).
fn is_extra_color(color: i32) -> bool {
    use crate::rules::skirmish_colors::{FIRST_EXTRA_PRIORITY, MAX_EXTRA_COLORS};
    let first = i32::from(FIRST_EXTRA_PRIORITY);
    (first..first + MAX_EXTRA_COLORS as i32).contains(&color)
}

/// A node's seat from its side and colour picks (item data, Ex).
fn picked_seat(
    (side, side_ex): (i32, i32),
    (color, color_ex): (i32, i32),
) -> crate::skirmish_launch::SkirmishLocalSlot {
    crate::skirmish_launch::SkirmishLocalSlot {
        country: LaunchCountry::from_country_index(side.max(0) as u32),
        country_random: side_ex == RANDOM_ITEM_DATA,
        color_index: u8::try_from(color).unwrap_or(0),
        color_random: color_ex == RANDOM_ITEM_DATA,
        start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
        team: crate::skirmish_launch::LaunchTeam::None,
    }
}

/// The seat a persona's Country and Color item data (My Information's rows,
/// -2 Random) give any player, as [`MultiplayerShellRuntime::set_side_and_color`]
/// then `local_participant` give this one.
pub fn persona_seat(country: i32, color: i32) -> crate::skirmish_launch::SkirmishLocalSlot {
    picked_seat(persona_pick(country), persona_pick(color))
}

/// A seat's side and colour as My Information's item data (-2 Random):
/// [`persona_seat`]'s inverse.
pub fn seat_items(slot: &crate::skirmish_launch::SkirmishLocalSlot) -> (i32, i32) {
    (slot.country_shell_value(false), slot.color_shell_value())
}

fn menu_country_from_item_data(value: i32) -> Option<LaunchCountry> {
    u16::try_from(value)
        .ok()
        .map(|index| LaunchCountry::from_country_index(u32::from(index)))
}

fn menu_country_item_data(country: LaunchCountry) -> i32 {
    i32::from(country.raw_index())
}

fn cooperative_country_roster_from_rules(
    rules: &crate::rules::ruleset::RuleSet,
) -> Vec<CooperativeCountryRosterEntry> {
    rules
        .cooperative_country_candidates()
        .enumerate()
        .map(|(index, (id, name))| {
            CooperativeCountryRosterEntry::new_with_random(
                id,
                name,
                rules.country_multiplay(id),
                rules.country_random_weight(id),
                rules.country_ai_random_weight(id),
            )
            .with_country_index(u32::try_from(index).unwrap_or(u32::MAX))
        })
        .collect()
}

/// Controlled ten-country roster used by existing native corpus cases;
/// production consumes the complete processed Rules registry above.
#[cfg(any(test, feature = "test-support"))]
fn controlled_ten_country_roster() -> Vec<CooperativeCountryRosterEntry> {
    [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, id)| {
        CooperativeCountryRosterEntry::new_with_random(id, None, true, 1, 1)
            .with_country_index(u32::try_from(index).unwrap_or(u32::MAX))
    })
    .collect()
}

#[cfg(any(test, feature = "test-support"))]
impl MultiplayerShellRuntime {
    pub fn new_for_test_with_lan_ini(lan_ini: &[u8]) -> Self {
        let defaults = skirmish_global_defaults(&SkirmishShellState::default());
        let mut runtime = Self {
            snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults,
                SetupProfile::Skirmish,
            ),
            lan_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults,
                SetupProfile::Lan,
            ),
            wol_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults,
                SetupProfile::Wol,
            ),
            local_preferences: LocalMultiplayerPreferences::default(),
            settings_ini: Vec::new(),
            lan_observer_mode: 0,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng: SimRng::new(1),
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path: None,
            last_setup: None,
            named_setups: Vec::new(),
            cooperative_registry: CooperativeRegistry::default(),
            cooperative_progress: CooperativeProgressState::default(),
            cooperative_country_roster: controlled_ten_country_roster(),
            country_roster_ares: false,
            country_roster_playable_countries: 9,
            country_roster_npatch: false,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        };
        runtime.lan_snapshot = read_setup_snapshot(lan_ini, defaults, SetupProfile::Lan).unwrap();
        runtime
    }
}

const _: [(); SKIRMISH_PERSISTED_SLOT_COUNT] = [(); crate::skirmish_launch::SKIRMISH_AI_SLOT_COUNT];

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::map::preview::PreviewSection;
    use crate::skirmish_launch::{
        AiDifficulty, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLocalSlot,
    };

    fn map_named(file_name: &str) -> MapMenuEntry {
        MapMenuEntry {
            file_name: file_name.to_string(),
            display_name: "Test".to_string(),
            author: None,
            preview: PreviewSection::default(),
            multiplayer_start_waypoints: Vec::new(),
            player_capacity: 8,
            preview_source_bounds: None,
        }
    }

    fn map() -> MapMenuEntry {
        map_named("test.mmx")
    }

    fn mode() -> SkirmishGameMode {
        SkirmishGameMode {
            class: crate::skirmish_modes::MpModeClass::Battle,
            id: 1,
            ui_name_key: "GUI:Battle".to_string(),
            tooltip_key: "STT:ModeBattle".to_string(),
            override_file: "MPBattleMD.ini".to_string(),
            map_filter: "standard".to_string(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
            client_teams: Default::default(),
            wonline_tournament_allowed: true,
            wonline_clan_tournament_allowed: true,
        }
    }

    fn cooperative_mode() -> SkirmishGameMode {
        SkirmishGameMode {
            class: crate::skirmish_modes::MpModeClass::Cooperative,
            override_file: "MPCoopMD.ini".to_string(),
            ..mode()
        }
    }

    fn read_local_multiplayer_preferences(bytes: &[u8]) -> LocalMultiplayerPreferences {
        let countries = controlled_ten_country_roster()
            .iter()
            .enumerate()
            .map(|(index, country)| format!("{index}={}\n", country.id))
            .collect::<String>();
        let mut owner =
            crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
                IniFile::from_str(&format!("[Countries]\n{countries}")),
                None,
                IniFile::empty(),
                std::sync::Arc::new(crate::rules::sound_ini::SoundRegistry::from_ini(
                    &IniFile::empty(),
                )),
                Default::default(),
            )
            .unwrap();
        let ini = IniFile::from_bytes(bytes).unwrap();
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(&ini, &mut preferences);
        preferences.side = owner.read_multiplayer_country(&ini, preferences.side);
        preferences
    }

    fn runtime(snapshot: MultiplayerSetupSnapshot, seed: u32) -> MultiplayerShellRuntime {
        MultiplayerShellRuntime {
            snapshot,
            lan_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Lan,
            ),
            wol_snapshot: MultiplayerSetupSnapshot::from_global_defaults(
                defaults(),
                SetupProfile::Wol,
            ),
            local_preferences: LocalMultiplayerPreferences::default(),
            settings_ini: Vec::new(),
            lan_observer_mode: 0,
            lan_name_opened: Vec::new(),
            taunt_clock: Default::default(),
            scenario_rng: SimRng::new(u64::from(seed)),
            random_map_options: crate::map::rmg::RmgOptions::default(),
            urban_areas_read: false,
            ini_path: None,
            last_setup: None,
            named_setups: Vec::new(),
            cooperative_registry: CooperativeRegistry::default(),
            cooperative_progress: CooperativeProgressState::default(),
            cooperative_country_roster: controlled_ten_country_roster(),
            country_roster_ares: false,
            country_roster_playable_countries: 9,
            country_roster_npatch: false,
            cooperative_difficulty: 0,
            scenario_index: 0,
            scenario_start_header: crate::map::preview::ScenarioStartHeader::default(),
            scenario_start_staging: Default::default(),
            gameplay_scenario_return_pending: false,
            lobby_colors: Default::default(),
        }
    }

    fn defaults() -> SkirmishGlobalDefaults {
        skirmish_global_defaults(&SkirmishShellState::default())
    }

    /// A process Rules holder with no sources installed: `Side` then keeps the
    /// held value, the way it does before startup rules are available.
    fn empty_process_assets() -> crate::app::process_assets::ProcessAssets {
        crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        )
    }

    #[test]
    fn wol_room_restore_refuses_cooperative_and_unofficial_maps() {
        use crate::app::session_types::NetworkRoom;
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        // 5ED5A0's room tests: 0x5ED5E7..0x5ED628 and 0x5ED69C..0x5ED6E0.
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let concrete = |file_name: &str, official: bool| {
            let mut record = SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                file_name,
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            );
            record.official = official;
            record
        };
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            concrete("official.mmx", true),
            concrete("custom.mmx", false),
        ]);
        let modes = [
            mode(),
            SkirmishGameMode {
                id: 2,
                ..cooperative_mode()
            },
        ];
        owner.wol_snapshot.game_mode = 2;
        owner.wol_snapshot.scenario_index = 1;
        let mut restore = |room| {
            owner
                .new_network_setup(
                    SetupProfile::Wol,
                    false,
                    &catalog,
                    &modes,
                    SkirmishLaunchOptions::default(),
                    crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                    false,
                    room,
                )
                .unwrap()
                .0
        };
        let open = restore(NetworkRoom::default());
        assert_eq!(open.mode.id, 2);
        assert_eq!(open.selected_map_file.as_deref(), Some("custom.mmx"));
        let clan = restore(NetworkRoom {
            tournament: false,
            clan: true,
        });
        assert_eq!(clan.mode.id, 1);
        assert_eq!(clan.selected_map_file.as_deref(), Some("official.mmx"));
    }

    #[test]
    fn lan_setup_uses_separate_profile_native_ai_codes_and_resets_start_team() {
        use crate::app::session_types::NetworkVacancy;
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        owner.lan_snapshot = read_setup_snapshot(
            b"[LAN]\nSlot01=4,-2,1\nSlot02=3,8,7\nSlot03=7,-2,-2\n",
            defaults(),
            SetupProfile::Lan,
        )
        .unwrap();
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "test.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let modes = [mode()];
        let (launch, vacancies) = owner
            .new_network_setup(
                SetupProfile::Lan,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                false,
                Default::default(),
            )
            .unwrap();
        assert_eq!(launch.opponents.len(), 1);
        assert_eq!(launch.opponents[0].raw_slot_index, 1);
        assert_eq!(
            launch.opponents[0].difficulty,
            crate::skirmish_launch::AiDifficulty::Easy
        );
        assert!(launch.opponents[0].country_random);
        assert_eq!(
            launch.opponents[0].start_position,
            crate::skirmish_launch::LaunchStartPosition::Auto
        );
        assert_eq!(vacancies[2], NetworkVacancy::Closed);
        assert_eq!(vacancies[3], NetworkVacancy::Open);
        let offline_before = owner.snapshot.clone();
        let wol_before = owner.wol_snapshot.clone();
        owner.remember_network_setup(
            SetupProfile::Lan,
            &launch,
            std::array::from_fn(|row| Some(vacancies[row])),
            std::array::from_fn(|_| None),
            &catalog,
        );
        assert_eq!(owner.lan_snapshot.slots[0].row_type, 4);
        assert_eq!(owner.snapshot, offline_before);
        // C2/C9 keep their own Session+284 WonlinePref profile.
        assert_eq!(owner.wol_snapshot, wol_before);
        let (wol, wol_vacancies) = owner
            .new_network_setup(
                SetupProfile::Wol,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                false,
                Default::default(),
            )
            .unwrap();
        assert!(wol.opponents.is_empty());
        assert_eq!(
            wol_vacancies,
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT]
        );
        owner.set_lan_observer(true);
        let (observer, _) = owner
            .new_network_setup(
                SetupProfile::Lan,
                false,
                &catalog,
                &modes,
                crate::skirmish_launch::SkirmishLaunchOptions::default(),
                crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                true,
                Default::default(),
            )
            .unwrap();
        assert!(observer.local_player().is_observer());
        assert!(observer.opponents.is_empty());
    }

    /// `[Last Setup]` keeps its computers' teams only in the edition that
    /// left it: Yuri's Revenge's Team D does not follow a computer into RA2
    /// Mode, whose lobbies seat computers on no team, nor RA2 Mode's no team
    /// into Yuri's Revenge; the page's default stands instead.
    #[test]
    fn a_last_setup_from_the_other_edition_keeps_the_pages_computer_teams() {
        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
        let catalog =
            ScenarioCatalog::from_records(vec![SkirmishScenarioRecord::from_map_menu_entry(
                0,
                &map(),
            )]);
        let team_shown = |left_in_ra2: bool, ra2: bool, saved_team: i32| {
            crate::util::ra2_launch::set_override(ra2);
            let mut runtime = runtime(
                MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
                3,
            );
            let mut shell = SkirmishShellState::default();
            runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);
            let mut setup = SkirmishSavedSetup::capture(&shell, &[map()]);
            setup.computers[0].seat.team = saved_team;
            runtime.last_setup = Some(saved_setups::LastSetup {
                map: saved_setups::map_key(&map().file_name),
                ra2: left_in_ra2,
                setup,
            });
            let mut shell = SkirmishShellState::default();
            runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);
            let team = SkirmishSavedSetup::capture(&shell, &[map()]).computers[0]
                .seat
                .team;
            crate::util::ra2_launch::clear_override();
            team
        };
        // Team B is neither edition's default: the same edition keeps it.
        assert_eq!(team_shown(false, false, 1), 1);
        assert_eq!(team_shown(true, true, 1), 1);
        assert_eq!(team_shown(false, true, 3), -2, "Team D left in YR");
        assert_eq!(team_shown(true, false, -2), 3, "no team left in RA2 Mode");
    }

    #[test]
    fn authenticated_online_name_survives_setup_save_reload_and_rematch() {
        use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
        let mut owner = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            1,
        );
        let name = "ABCDEFGHIJKLMNOPQRSTUVWX";
        owner.accept_online_handle(name).unwrap();
        let catalog = crate::app::scenario_catalog::ScenarioCatalog::from_records(vec![
            SkirmishScenarioRecord::concrete_from_ini(
                0,
                SkirmishScenarioSource::Synthetic,
                "test.mmx",
                &IniFile::from_str("[Basic]\nGameMode=standard\n"),
            ),
        ]);
        let new_setup = |owner: &mut MultiplayerShellRuntime| {
            owner
                .new_network_setup(
                    SetupProfile::Wol,
                    false,
                    &catalog,
                    &[mode()],
                    SkirmishLaunchOptions::default(),
                    crate::ui::skirmish_shell::SkirmishTrackbarBounds::default(),
                    false,
                    Default::default(),
                )
                .unwrap()
                .0
        };
        let first = new_setup(&mut owner);
        assert_eq!(first.local_player().name, name);
        let mut stale = first.local_player().clone();
        stale.name = "stale local preference".into();
        owner.update_local_preferences(&stale, first.mode.id);
        owner.persist_network_setup(SetupProfile::Wol);
        owner.read_multiplayer_settings(&mut empty_process_assets());
        assert_eq!(new_setup(&mut owner).local_player().name, name);
        assert!(owner.accept_online_handle("invalid name").is_err());
        assert_eq!(owner.local_participant().name, name);
        owner.release_online_handle();
        assert_eq!(owner.local_participant().name, &name[..19]);
    }

    fn random_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::from_game_mode(&mode()),
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: true,
                    color_index: 0,
                    color_random: true,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![SkirmishAiSlot {
                raw_slot_index: 1,
                country: LaunchCountry::Russia,
                country_random: true,
                color_index: 1,
                color_random: true,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
                difficulty: AiDifficulty::Easy,
            }],
            SkirmishLaunchOptions::default(),
        )
    }

    #[test]
    fn saved_slider_values_reach_the_sliders_through_the_native_setup() {
        // `SkirmishDialog__OnSetup497` sets each fresh slider's range, then
        // its saved value; `TBM_SETPOS` ignores a value outside the range
        // (executed in `tools/storage_oracle/launcher_trackbar.py`).
        let Some(rules) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let bounds =
            crate::ui::skirmish_shell::SkirmishTrackbarBounds::from_multiplayer_dialog_settings(
                &rules,
            );
        for ((credits, units, speed), expected) in [
            ((7549, 4, 2), (7549, 7500, 4, 2)),
            ((30000, 4, 8), (30000, 30000, 4, 8)),
            ((100000, 4, 0), (100000, 100000, 4, 0)),
            ((20000, 15, 9), (10000, 10000, 0, 6)),
            ((4999, -1, -1), (10000, 10000, 0, 6)),
        ] {
            let mut snapshot =
                MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
            snapshot.credits = credits;
            snapshot.unit_count = units;
            snapshot.game_speed = speed;
            let mut runtime = runtime(snapshot, 7);
            let mut shell = SkirmishShellState::default();
            shell.set_trackbar_bounds(bounds);
            runtime.hydrate_shell(&mut shell, &[map()], &[mode()]);
            assert_eq!(
                (
                    shell.starting_credits(),
                    shell.credits(),
                    shell.unit_count(),
                    shell.game_speed()
                ),
                expected,
                "saved {credits} {units} {speed}"
            );
            // The game starts with, and the settings keep, what the slider
            // reads back (`0x006AD742..0x006AD79E`).
            runtime.pack_shell_snapshot(&shell, &[map()], &[mode()]);
            assert_eq!(runtime.snapshot().credits, expected.1);
        }
    }

    #[test]
    fn scroll_text_keys_default_on_and_keep_the_held_value() {
        use crate::sim::scenario_session::ScenarioGameMode;
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(&IniFile::from_str("[MultiPlayer]\n"), &mut preferences);
        assert!(preferences.toggles.lan_scroll_text && preferences.toggles.wol_scroll_text);
        read_local_preference_fields(
            &IniFile::from_str("[MultiPlayer]\nLANScrollText=no\nWOLScrollText=junk\n"),
            &mut preferences,
        );
        assert!(!preferences.toggles.lan_scroll_text);
        assert!(
            preferences.toggles.wol_scroll_text,
            "an unparsed value keeps the held one"
        );
        let runtime = MultiplayerShellRuntime {
            local_preferences: preferences,
            ..MultiplayerShellRuntime::initialize(
                7,
                &mut empty_process_assets(),
                None,
                None,
                None,
                defaults(),
            )
        };
        assert!(!runtime.scroll_text(ScenarioGameMode::Lan));
        assert!(runtime.scroll_text(ScenarioGameMode::Wol));
        assert!(runtime.scroll_text(ScenarioGameMode::Skirmish));
    }

    #[test]
    fn taunts_keys_read_wol_first_and_the_game_end_write_saves_all_four() {
        use crate::sim::scenario_session::ScenarioGameMode;
        let mut preferences = LocalMultiplayerPreferences::default();
        read_local_preference_fields(
            &IniFile::from_str(
                "[MultiPlayer]
LANTaunts=no
WOLTaunts=junk
",
            ),
            &mut preferences,
        );
        assert!(!preferences.toggles.lan_taunts);
        assert!(preferences.toggles.wol_taunts, "constructor default held");
        let mut runtime = MultiplayerShellRuntime {
            local_preferences: preferences,
            ..MultiplayerShellRuntime::initialize(
                7,
                &mut empty_process_assets(),
                None,
                None,
                None,
                defaults(),
            )
        };
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Lan), Some(false));
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Wol), Some(true));
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Skirmish), None);
        // A refused TauntsOn leaves the clock unwritten (0x005363C6 runs
        // after the switch): the next LAN taunt is admitted at once.
        assert!(!runtime.admit_taunt(ScenarioGameMode::Lan, 1_000));
        assert!(!runtime.admit_taunt(ScenarioGameMode::Skirmish, 1_000));
        assert!(runtime.admit_taunt(ScenarioGameMode::Wol, 1_000));
        assert!(!runtime.admit_taunt(ScenarioGameMode::Wol, 6_000));
        runtime.set_taunts_on(ScenarioGameMode::Lan, true);
        assert!(runtime.admit_taunt(ScenarioGameMode::Lan, 6_001));
        runtime.set_taunts_on(ScenarioGameMode::Lan, false);
        runtime.set_taunts_on(ScenarioGameMode::Wol, false);
        runtime.set_taunts_on(ScenarioGameMode::Skirmish, true);
        assert_eq!(runtime.taunts_on(ScenarioGameMode::Lan), Some(false));
        runtime.persist_session_toggles();
        let written = IniFile::from_bytes(&runtime.settings_ini).expect("written ini");
        let section = written.section("MultiPlayer").expect("section");
        assert_eq!(
            ["WOLTaunts", "LANTaunts", "WOLScrollText", "LANScrollText"]
                .map(|key| section.get_for_test(key).unwrap_or_default()),
            ["no", "no", "yes", "yes"]
        );
    }

    #[test]
    fn repeated_settings_reads_use_retained_ini_and_canonical_country_allocation() {
        use crate::map::source::test_support::TestDirectory;
        let directory = TestDirectory::new("multiplayer-retained-country");
        directory.write(
            "rulesmd.ini",
            b"[Countries]\n0=Americans\n[Americans]\nSide=Allied\n[Sides]\nAllied=Americans\n",
        );
        directory.write("artmd.ini", b"[Fixture]\n");
        directory.write(
            profile_file::FILENAME,
            b"[MultiPlayer]\nSide=ABCDEFGHIJKLMNOPQRSTUVWXY\nColor=99\n",
        );
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let mut process = crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        let (rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut runtime = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(directory.path()),
            Some(&assets),
            rules.as_ref(),
            defaults(),
        );
        // Construction already ran the complete `ReadMultiPlayer6980C0` read, so
        // this unresolvable token is allocated once before the first visit.
        assert_eq!(
            runtime.local_preferences.side, 1,
            "initialize resolves Side through the same reader"
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(runtime.local_preferences.side, 2);
        assert_eq!(runtime.local_participant().slot.country.raw_index(), 2);
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(
            runtime.local_preferences.side, 3,
            "475540 rereads the original long token; constructor IDs truncate at24bytes"
        );
        directory.write(
            profile_file::FILENAME,
            b"[MultiPlayer]\nSide=Americans\nColor=0\n",
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(runtime.local_preferences.side, 4);
        assert_eq!(runtime.local_preferences.color_index, 99);
        // Simulate a persistence failure after WriteINI changed process8870C0.
        runtime.ini_path = Some(directory.path().to_owned());
        runtime.persist_local_preferences();
        let retained = IniFile::from_bytes(&runtime.settings_ini).unwrap();
        assert_eq!(
            retained
                .section_or_empty("MultiPlayer")
                .read_name("Side", 128),
            Some("ABCDEFGHIJKLMNOPQRSTUVWX")
        );
        assert_eq!(
            retained
                .section_or_empty("MultiPlayer")
                .read_int("Color", 0),
            99
        );
        runtime.read_multiplayer_settings(&mut process);
        assert_eq!(
            runtime.local_preferences.side, 1,
            "serialized canonical ID resolves the first allocated match"
        );
    }

    #[test]
    fn persistent_raw_side_and_color_are_not_rewritten_by_typed_projection() {
        let preferences = read_local_multiplayer_preferences(
            b"[MultiPlayer]\nSide=<random>\nSideEx=-1\nColor=-19\nColorEx=42\n",
        );
        assert_eq!(preferences.side, -2);
        assert_eq!(preferences.color_index, -19);
        let bytes = preferences.update_ini_bytes(b"", "<random>");
        let ini = IniFile::from_bytes(&bytes).unwrap();
        let section = ini.section_or_empty("MultiPlayer");
        assert_eq!(section.read_int("Color", 0), -19);
        assert_eq!(section.read_int("ColorEx", 0), 42);
        let mut runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            7,
        );
        runtime.local_preferences = preferences;
        let mut observer = runtime.local_participant();
        assert_eq!(runtime.local_preferences.color_index, -19);
        observer.set_observer(true);
        runtime.update_local_preferences(&observer, 1);
        assert_eq!(runtime.local_preferences.side, -3);
        assert_eq!(runtime.local_preferences.side_ex, -1);
        let bytes = runtime.local_preferences.update_ini_bytes(b"", "<random>");
        assert_eq!(
            IniFile::from_bytes(&bytes)
                .unwrap()
                .section_or_empty("MultiPlayer")
                .read_name("Side", 128),
            Some("<random>")
        );
    }

    #[test]
    fn gsi_03_10_multiplayer_preferences_concrete_close_round_trips_minus_one() {
        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x5678,
        );
        let mut shell = SkirmishShellState::default();
        shell.set_player_country(LaunchCountry::Yuri);
        shell.set_player_country_random(false);
        shell.set_player_color_index(7);
        shell.set_player_color_claimed(true);
        let mut session = random_session();
        session.local_slot_mut().country = LaunchCountry::Yuri;
        session.local_slot_mut().country_random = false;
        session.local_slot_mut().color_index = 7;
        session.local_slot_mut().color_random = false;

        let resolved = active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("concrete close");
        assert_eq!(resolved.local_slot().country, LaunchCountry::Yuri);
        assert_eq!(resolved.local_slot().color_index, 7);
        assert_eq!(active_runtime.local_preferences.side_ex, CONCRETE_ITEM_DATA);
        assert_eq!(
            active_runtime.local_preferences.color_ex,
            CONCRETE_ITEM_DATA
        );

        let bytes = active_runtime.update_persistence_bytes(&[]);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Side=YuriCountry"));
        assert!(text.contains("SideEx=-1"));
        assert!(text.contains("Color=7"));
        assert!(text.contains("ColorEx=-1"));

        let mut reopened = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            9,
        );
        reopened.local_preferences = read_local_multiplayer_preferences(&bytes);
        let mut reopened_shell = SkirmishShellState::default();
        reopened.hydrate_shell(&mut reopened_shell, &[map()], &[mode()]);
        assert_eq!(reopened_shell.player_country(), LaunchCountry::Yuri);
        assert!(!reopened_shell.player_country_random());
        assert_eq!(reopened_shell.player_color_index(), 7);
        assert!(reopened_shell.player_color_claimed());
    }

    #[test]
    fn an_extra_colour_is_saved_where_an_older_game_still_starts() {
        let mut preferences = LocalMultiplayerPreferences {
            color_index: 12,
            color_ex: CONCRETE_ITEM_DATA,
            ..Default::default()
        };
        // The older game needs Color within gamemd's eight; it reads ColorEx
        // only as "not Random".
        let text = String::from_utf8(preferences.update_ini_bytes(b"", "Americans")).unwrap();
        assert!(
            text.contains("Color=0") && text.contains("ColorEx=12"),
            "{text}"
        );
        let read = read_local_multiplayer_preferences(text.as_bytes());
        assert_eq!((read.color_index, read.color_ex), (12, CONCRETE_ITEM_DATA));

        // Random with an extra colour last shown: none of it reaches the file.
        preferences.color_ex = RANDOM_ITEM_DATA;
        let text = String::from_utf8(preferences.update_ini_bytes(b"", "Americans")).unwrap();
        assert!(
            text.contains("Color=0") && text.contains("ColorEx=-2"),
            "{text}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn gsi_03_10_multiplayer_preferences_non_identity_acp_byte_round_trips() {
        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x89ab,
        );
        let mut shell = SkirmishShellState::default();
        shell.set_player_name(player_name_from_profile("\u{20ac}"));

        active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &random_session())
            .expect("close with ACP-only handle");
        assert_eq!(active_runtime.local_preferences.handle_bytes, vec![0x80]);

        let bytes = active_runtime.update_persistence_bytes(&[]);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Handle=80,"));

        let mut reopened = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            9,
        );
        reopened.local_preferences = read_local_multiplayer_preferences(&bytes);
        assert_eq!(reopened.local_preferences.handle_bytes, vec![0x80]);

        let mut reopened_shell = SkirmishShellState::default();
        reopened.hydrate_shell(&mut reopened_shell, &[map()], &[mode()]);
        assert_eq!(reopened_shell.player_name(), "\u{20ac}");
    }

    #[test]
    fn start_and_back_use_identical_shell_resolution_transcripts() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let mut start_runtime = runtime(snapshot.clone(), 0x1234);
        let mut back_runtime = runtime(snapshot, 0x1234);
        let session = random_session();
        let shell = SkirmishShellState::default();

        let start_copy = start_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("Start shell resolution");
        let back_copy = back_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("Back shell resolution");

        assert_eq!(start_copy, back_copy);
        assert_eq!(start_runtime.snapshot(), back_runtime.snapshot());
        assert_eq!(
            start_runtime.scenario_rng_state(),
            back_runtime.scenario_rng_state()
        );
    }

    #[test]
    fn failed_start_validation_leaves_runtime_snapshot_and_rng_untouched() {
        let snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        let runtime = runtime(snapshot.clone(), 0x5678);
        let rng_before = runtime.scenario_rng_state();
        let mut shell = SkirmishShellState::default();
        shell.set_selected_mode(mode().id.into());
        for opponent in shell.opponents_mut() {
            opponent.row_type = SkirmishAiRowType::None;
            opponent.enabled = false;
        }

        let result = crate::ui::skirmish_shell::launch_session(&shell, &[map()], &[mode()], false);

        assert_eq!(
            result,
            Err(crate::skirmish_launch::LaunchValidationError::NoEnabledOpponent)
        );
        assert_eq!(runtime.snapshot(), &snapshot);
        assert_eq!(runtime.scenario_rng_state(), rng_before);
    }

    #[test]
    fn opening_skirmish_replaces_unavailable_saved_countries_with_random() {
        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Base\n1=Hidden\n2=Custom\n\
             [Base]\nMultiplay=yes\nUIName=NAME:Base\n\
             [Hidden]\nMultiplay=no\nUIName=NAME:Hidden\n\
             [Custom]\nMultiplay=yes\nUIName=NAME:Custom\n",
        ))
        .unwrap();
        let mut snapshot =
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish);
        snapshot.slots[0].country = 1;
        snapshot.slots[1].country = 2;
        let mut runtime = runtime(snapshot, 3);
        runtime.local_preferences.side = 3;
        runtime.local_preferences.side_ex = CONCRETE_ITEM_DATA;
        let catalog =
            ScenarioCatalog::from_records(vec![SkirmishScenarioRecord::from_map_menu_entry(
                0,
                &map(),
            )]);
        let mut shell = SkirmishShellState::default();
        shell.refresh_country_catalog(&rules);

        runtime.open_skirmish_page(&mut shell, &catalog, &[mode()]);

        assert!(
            shell.player_country_random(),
            "a removed mod country is Random"
        );
        assert!(
            shell.opponents()[0].country_random,
            "a hidden country is Random"
        );
        assert!(!shell.opponents()[1].country_random);
        assert_eq!(shell.opponents()[1].country.raw_index(), 2);
        assert_eq!(
            runtime.local_preferences.side, 3,
            "projection keeps the raw cache"
        );
    }

    #[test]
    fn playable_countries_caps_the_native_random_draw() {
        use crate::skirmish_launch::RandomCountryRole;
        let registry = CooperativeRegistry::default();
        let mut rng = SimRng::new(1);
        let country = draw_native_shell_country(
            &registry,
            None,
            &[],
            false,
            3,
            true,
            RandomCountryRole::Human,
            &mut rng,
        )
        .unwrap();
        assert!(country.raw_index() <= 3);
    }

    #[test]
    fn a_stock_random_draw_keeps_ra2s_upper_bound() {
        use crate::skirmish_launch::RandomCountryRole;
        let registry = CooperativeRegistry::default();
        let mut rng = SimRng::new(5);
        crate::util::ra2_launch::set_override(true);
        let country = draw_native_shell_country(
            &registry,
            None,
            &[],
            false,
            9,
            false,
            RandomCountryRole::Human,
            &mut rng,
        );
        crate::util::ra2_launch::clear_override();
        assert!(country.unwrap().raw_index() <= 8);
    }

    #[test]
    fn playable_countries_caps_the_ares_weighted_random_draw() {
        use crate::skirmish_launch::RandomCountryRole;
        let registry = CooperativeRegistry::default();
        let roster = controlled_ten_country_roster();
        let mut rng = SimRng::new(1);
        let country = draw_native_shell_country(
            &registry,
            None,
            &roster,
            true,
            2,
            true,
            RandomCountryRole::Human,
            &mut rng,
        )
        .unwrap();
        assert!(country.raw_index() <= 2);
    }

    #[test]
    fn playable_countries_uses_the_country_sequence_not_the_roster_position() {
        use crate::skirmish_launch::RandomCountryRole;
        let registry = CooperativeRegistry::default();
        let roster = vec![
            CooperativeCountryRosterEntry::new_with_random("Americans", None, true, 1, 1)
                .with_country_index(8),
            CooperativeCountryRosterEntry::new_with_random("YuriCountry", None, true, 1, 1)
                .with_country_index(9),
        ];
        let mut rng = SimRng::new(1);
        assert!(matches!(
            draw_native_shell_country(
                &registry,
                None,
                &roster,
                true,
                7,
                true,
                RandomCountryRole::Human,
                &mut rng,
            ),
            Err(CooperativeError::NoEligibleRandomCountries)
        ));
    }

    #[test]
    fn ares_random_country_uses_multiplay_weights_and_ai_weights() {
        use crate::skirmish_launch::RandomCountryRole;
        let roster = vec![
            CooperativeCountryRosterEntry::new_with_random("Zero", None, true, 0, 0),
            CooperativeCountryRosterEntry::new_with_random("Human", None, true, 1, 0),
            CooperativeCountryRosterEntry::new_with_random("Ai", None, true, 0, 1),
            CooperativeCountryRosterEntry::new_with_random("NonMultiplay", None, false, 10, 10),
        ];
        let registry = CooperativeRegistry::default();
        let mut rng = SimRng::new(1);
        assert_eq!(
            draw_shell_country(
                &registry,
                None,
                &roster,
                true,
                9,
                false,
                RandomCountryRole::Human,
                &mut rng,
                &[]
            )
            .unwrap()
            .raw_index(),
            1
        );
        let mut rng = SimRng::new(1);
        assert_eq!(
            draw_shell_country(
                &registry,
                None,
                &roster,
                true,
                9,
                false,
                RandomCountryRole::Ai { index: 0 },
                &mut rng,
                &[]
            )
            .unwrap()
            .raw_index(),
            2
        );
        let none = vec![CooperativeCountryRosterEntry::new_with_random(
            "Zero", None, true, 0, 0,
        )];
        let mut rng = SimRng::new(1);
        assert!(matches!(
            draw_shell_country(
                &registry,
                None,
                &none,
                true,
                9,
                false,
                RandomCountryRole::Human,
                &mut rng,
                &[]
            ),
            Err(CooperativeError::NoEligibleRandomCountries)
        ));
    }

    #[test]
    fn play_profile_session_sync_updates_snapshot_and_last_setup_before_skirmish_opens() {
        let dir = std::env::temp_dir().join(format!(
            "vera-profile-skirmish-sync-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
        let catalog =
            ScenarioCatalog::from_records(vec![SkirmishScenarioRecord::from_map_menu_entry(
                0,
                &map(),
            )]);
        let mut rt = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            3,
        );
        rt.ini_path = Some(dir.join("VERA.INI"));
        let mut shell = SkirmishShellState::default();
        rt.open_skirmish_page(&mut shell, &catalog, &[mode()]);

        // Record an initial `[Last Setup]` with stock defaults (ExtraUpgradeCrates=false).
        let setup = SkirmishSavedSetup::capture(&shell, &[map()]);
        rt.last_setup = Some(saved_setups::LastSetup {
            map: saved_setups::map_key(&map().file_name),
            ra2: crate::util::ra2_launch::enabled(),
            setup,
        });

        // Switch Play Profile from Options -> Skirmish Sandbox values.
        let sandbox_session = crate::skirmish_launch::SessionOptions {
            tech_level: 10,
            extra_upgrade_crates: true,
            upgrade_crate_limit: 64,
            bases: true,
            fog_of_war: false,
            multi_engineer: false,
            harvester_truce: false,
            no_harvester_auto_attack: true,
        };
        rt.sync_skirmish_session_options(sandbox_session);
        assert_eq!(rt.effective_skirmish_session(), Some(sandbox_session));

        // Opening Skirmish hydrates the profile's rules instead of reverting to prior Last Setup.
        let mut reopened = SkirmishShellState::default();
        rt.open_skirmish_page(&mut reopened, &catalog, &[mode()]);
        assert_eq!(*reopened.session(), sandbox_session);

        // Persisted `SkirmishSetups.ini` also reflects the updated session across restarts.
        let setups_bytes = std::fs::read(dir.join("SkirmishSetups.ini")).unwrap();
        let disk_last = saved_setups::read_last_setup(&setups_bytes).unwrap();
        assert_eq!(disk_last.setup.session, sandbox_session);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_shell_transaction_preserves_bot_seats_and_ai_slot_overrides() {
        use crate::skirmish_launch::{BotSeat, LaunchHumanRole};

        let mut active_runtime = runtime(
            MultiplayerSetupSnapshot::from_global_defaults(defaults(), SetupProfile::Skirmish),
            0x6369,
        );
        let mut shell = SkirmishShellState::default();
        shell.set_player_observer(true);

        // Matches the reported setup: Observer + Bot on row 1 (random country/colour)
        // + VERA AI on row 2, plus a non-contiguous bot on row 4.
        let mut session = SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::from_game_mode(&mode()),
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Observer".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: false,
                    color_index: crate::rules::skirmish_colors::OBSERVER_PRIORITY,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                },
                role: LaunchHumanRole::from_observer(true),
            }],
            0,
            vec![
                SkirmishAiSlot {
                    raw_slot_index: 1,
                    country: LaunchCountry::Russia,
                    country_random: true,
                    color_index: 1,
                    color_random: true,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Normal,
                },
                SkirmishAiSlot {
                    raw_slot_index: 2,
                    country: LaunchCountry::America,
                    country_random: false,
                    color_index: 2,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Vera,
                },
                SkirmishAiSlot {
                    raw_slot_index: 4,
                    country: LaunchCountry::Yuri,
                    country_random: false,
                    color_index: 4,
                    color_random: false,
                    start_position: LaunchStartPosition::Auto,
                    team: LaunchTeam::None,
                    difficulty: AiDifficulty::Normal,
                },
            ],
            SkirmishLaunchOptions::default(),
        );
        let bot1 = BotSeat {
            raw_slot_index: 1,
            file: "ai-bot.wasm".to_string(),
            sha256: "efbcc78ddbf4c8e2c29553cffca6a11dcc1f945cb102b9c45ca885044be95dec".to_string(),
            policy: Default::default(),
        };
        let bot4 = BotSeat {
            raw_slot_index: 4,
            file: "second-bot.wasm".to_string(),
            sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
            policy: Default::default(),
        };
        session
            .set_bot_seats(vec![bot4.clone(), bot1.clone()])
            .expect("valid bot seats");
        session.mod_ai_slots = vec![2];
        session.original_ai_slots = vec![2];
        session.legacy_commander_slots = vec![2];
        session.previous_vera_slots = vec![2];

        let resolved = active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect("close_shell_transaction with bots");

        assert!(!resolved.opponents[0].country_random);
        assert!(!resolved.opponents[0].color_random);
        assert_eq!(resolved.bot_seats(), &[bot1.clone(), bot4.clone()]);
        assert_eq!(
            resolved.bot_houses(),
            vec![
                (&bot1, "Computer1".to_string()),
                (&bot4, "Computer3".to_string()),
            ]
        );
        assert_eq!(resolved.mod_ai_slots, vec![2]);
        assert_eq!(resolved.original_ai_slots, vec![2]);
        assert_eq!(resolved.legacy_commander_slots, vec![2]);
        assert_eq!(resolved.previous_vera_slots, vec![2]);

        // Mutating `mod_ai_slots` to conflict with an existing bot seat must
        // fail closed instead of silently dropping bot seats.
        session.mod_ai_slots.push(1);
        let err = active_runtime
            .close_shell_transaction(&shell, &[map()], &[mode()], &session)
            .expect_err("conflicting bot and mod AI seat must fail closed");
        assert!(matches!(err, CooperativeError::InvalidBotSeat(_)));
    }
}
