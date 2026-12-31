//! Skirmish shell state and hit testing.

mod choose_map;
mod combos;
mod hit_test;
mod launch;
mod opponent_scroll;
mod player_name;
mod random_map_extras;
mod random_map_setup;
mod random_map_tabs;
pub mod saved_seed_browser;
mod saved_setup;
mod team_menus;
mod team_starts;
mod trackbars;

pub use combos::{apply_combo_selection, combo_open};
pub use combos::{
    available_color_choices, available_start_choices, combo_dropdown_max_visible_rows,
    combo_enabled, combo_items, combo_rect, country_choices, selected_combo_item,
    selected_combo_item_index, team_choices, team_items,
};
pub use hit_test::status_help_key_for_hover_with_catalog;
pub use hit_test::{
    status_help_key_for_choose_map_hover, status_help_key_for_hover,
    status_help_key_for_random_map_setup,
};
pub use launch::{
    launch_session, pack_launch_session_without_start_validation, start_skips_side_gates,
};
pub use opponent_scroll::{opponent_scroll_geometry, opponent_scroll_rows};

pub use choose_map::{
    ChooseMapContext, ChooseMapModalState, ChooseMapPrompt, ChooseMapPromptAnswer,
    ChooseMapPromptButton, ChooseMapPromptKind, ChooseMapSelection, FAVORITES_ROW, ONLINE_MAPS_ROW,
    RANDOM_MAPS_ROW, SEARCH_MAX_CHARS, SkirmishModeSelection, ai_rows_beyond_limit_occupied,
    favorite_key,
};
pub use player_name::CountryMenuCatalog;
pub use player_name::BotChoices;
pub use player_name::{
    PLAYER_NAME_DEFAULT, PLAYER_NAME_EDIT_LIMIT_BYTES, SkirmishShellDialog, accept_selected_map,
    fit_rows_to_selected_map, initialize_rows_for_selected_map, player_name_from_profile,
    player_row_visible, repair_teams_for_selected_mode, selected_player_rows,
    skirmish_session_options,
};
pub use random_map_extras::{ExtrasAction, ExtrasOutcome, ExtrasRow, ExtrasValue};
pub use random_map_setup::{
    ADVANCED_RANGE, AcceptOutcome, CUSTOM_PRESET_SLOTS, MainRngRanged, PLAYERS_RANGE,
    RandomMapPreset, RandomMapSetupModalState, SETUP_COMBO_ROWS, SetupCombo, SetupComboItem,
    setup_combo_items,
};
pub use random_map_tabs::{RandomMapTab, TabRow};
pub use saved_seed_browser::{
    SAVED_SEED_DESCRIPTION_MAX_UNITS, SavedSeedBrowserRow, SavedSeedBrowserState,
    SavedSeedOutcome, SavedSeedPrompt, SavedSeedPromptPurpose,
};
pub use saved_setup::{SkirmishSavedSetup, SkirmishSetupComputer, SkirmishSetupSeat};
pub use team_menus::{
    MenuPick, apply_seat_action, apply_team_colors, apply_team_preset, apply_team_starts,
    balance_teams_by_strength, fill_computer_starts, team_start_seats,
};
pub use team_starts::starts_by_team;
pub use trackbars::SkirmishTrackbarBounds;

use crate::skirmish_launch::{
    AiDifficulty, HOUSE_COLOR_COUNT, LaunchCountry, LaunchStartPosition, SKIRMISH_MAX_SLOT_COUNT,
};

use self::player_name::inactive_ai_team_default;
use super::layout::{ChooseMapModalButton, SkirmishCheckboxId, SkirmishTrackbarId};
use super::statics::SkirmishStatics;
use crate::skirmish_launch::SkirmishLaunchOptions;

#[derive(Debug)]
pub struct SkirmishShellState {
    country_catalog: CountryMenuCatalog,
    /// The colours the loaded rules list for a lobby: every colour combo,
    /// claim and random draw of the shell reads this copy.
    lobby_colors: crate::rules::skirmish_colors::SkirmishColorMode,
    selected_map_idx: usize,
    selected_mode: SkirmishModeSelection,
    /// The name box's text; the page's edit types into it.
    player_name: String,
    player_country: LaunchCountry,
    player_country_random: bool,
    /// VERA: the player picked Observer in their Side list
    /// ([`SkirmishCountryChoice::Observer`]). The country above stays what it
    /// was, for when they play again; their row claims no colour, start or
    /// team, and the map seats one more computer row.
    player_observer: bool,
    player_color_index: usize,
    player_color_claimed: bool,
    player_start_position: LaunchStartPosition,
    player_team: i32,
    starting_credits: i32,
    game_speed: i32,
    unit_count: i32,
    /// Credits/Unit Count slider ranges, seeded from `[MultiplayerDialogSettings]`
    /// at lobby construction (stock-default constants until then).
    trackbar_bounds: SkirmishTrackbarBounds,
    /// Per-match option base, seeded from `[MultiplayerDialogSettings]` at lobby
    /// construction (stock defaults until then).
    launch_options_base: SkirmishLaunchOptions,
    short_game: bool,
    super_weapons: bool,
    build_off_ally: bool,
    crates: bool,
    mcv_redeploy: bool,
    /// Session options shown by VERA's Game Options box, overriding
    /// `launch_options_base` at Start.
    session: crate::skirmish_launch::SessionOptions,
    /// Player rows 1.. : the retail seven, then VERA's rows up to thirty
    /// players for maps with more starts.
    opponents: Vec<SkirmishShellOpponent>,
    /// Index in `opponents` of the first computer row the page shows.
    first_opponent: usize,
    /// Whether VERA's wide page is in use ([`Self::set_wide`]).
    wide: bool,
    /// `[VERA] SkirmishPanelMap=`: wide page places its map preview in the
    /// right panel rather than large under the player rows.
    panel_map: bool,
    selected_mode_allies_allowed: bool,
    build_off_ally_locked: bool,
    selected_mode_must_ally: bool,
    /// Whether the selected mode's class admits observers.
    selected_mode_observers_allowed: bool,
    choose_map_modal: Option<ChooseMapModalState>,
    /// The Create Random Map dialog, opened over the choose-map modal.
    random_map_setup_modal: Option<RandomMapSetupModalState>,
    /// The Load / Save / Delete browser opened over the random-map setup dialog.
    saved_seed_browser: Option<SavedSeedBrowserState>,
    /// VERA's Setups page over the Skirmish page, its rows named by setup.
    setups_browser: Option<SavedSeedBrowserState<String>>,
    /// The item last picked from Quick Team Setup or Bulk Seat Actions.
    menu_pick: Option<MenuPick>,
    validation_modal: Option<crate::ui::shell::modal::ShellBox>,
    /// VERA's Game Options box, open over the page.
    game_options: Option<super::game_options::GameOptionsBox>,
    /// The kind-1 statics; the status line holds the hover help.
    statics: SkirmishStatics,
    /// VERA: the bot modules a computer row may pick.
    bots: BotChoices,
    /// VERA: available Play Profiles shown in the Skirmish Profile switcher dropdown.
    profile_choices: Vec<SkirmishProfileChoice>,
    /// VERA: installed co-pilot modules shown in the Skirmish Co-pilot dropdown.
    copilots: Vec<String>,
    /// VERA: currently selected co-pilot file name (empty = Off).
    selected_copilot: String,
    automation_allowed: bool,
    /// Resolved menu visibility for Skirmish Setup and Skirmish Game Options.
    menu_plan: crate::util::play_profiles::MenuPlan,
}

/// One Play Profile entry presented in the Skirmish setup Profile dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishProfileChoice {
    pub id: String,
    pub label: String,
    pub description: String,
    /// Localization key for built-in/fallback descriptions so live language
    /// switches can re-translate choices without hitting disk.
    pub description_key: Option<&'static str>,
    pub active: bool,
}

impl SkirmishShellState {
    pub fn country_catalog(&self) -> &CountryMenuCatalog {
        &self.country_catalog
    }

    pub fn selected_map_idx(&self) -> usize {
        self.selected_map_idx
    }

    pub fn set_selected_map_idx(&mut self, idx: usize) {
        self.selected_map_idx = idx;
    }

    pub fn selected_mode(&self) -> SkirmishModeSelection {
        self.selected_mode
    }

    pub fn set_selected_mode(&mut self, mode: SkirmishModeSelection) {
        self.selected_mode = mode;
    }

    pub fn player_name(&self) -> &str {
        &self.player_name
    }

    pub fn player_name_mut(&mut self) -> &mut String {
        &mut self.player_name
    }

    pub fn set_player_name(&mut self, name: String) {
        self.player_name = name;
    }

    pub fn player_country(&self) -> LaunchCountry {
        self.player_country
    }

    pub fn set_player_country(&mut self, country: LaunchCountry) {
        self.player_country = country;
    }

    pub fn player_country_random(&self) -> bool {
        self.player_country_random
    }

    pub fn set_player_country_random(&mut self, random: bool) {
        self.player_country_random = random;
    }

    pub fn player_observer(&self) -> bool {
        self.player_observer
    }

    pub fn set_player_observer(&mut self, observer: bool) {
        self.player_observer = observer;
    }

    pub fn player_color_index(&self) -> usize {
        self.player_color_index
    }

    pub fn set_player_color_index(&mut self, index: usize) {
        self.player_color_index = index;
    }

    pub fn player_color_claimed(&self) -> bool {
        self.player_color_claimed
    }

    pub fn set_player_color_claimed(&mut self, claimed: bool) {
        self.player_color_claimed = claimed;
    }

    pub fn player_start_position(&self) -> LaunchStartPosition {
        self.player_start_position
    }

    pub fn set_player_start_position(&mut self, start: LaunchStartPosition) {
        self.player_start_position = start;
    }

    pub fn player_team(&self) -> i32 {
        self.player_team
    }

    pub fn set_player_team(&mut self, team: i32) {
        self.player_team = team;
    }

    pub fn starting_credits(&self) -> i32 {
        self.starting_credits
    }

    pub fn set_starting_credits(&mut self, credits: i32) {
        self.starting_credits = credits;
    }

    pub fn game_speed(&self) -> i32 {
        self.game_speed
    }

    pub fn set_game_speed(&mut self, speed: i32) {
        self.game_speed = speed;
    }

    pub fn unit_count(&self) -> i32 {
        self.unit_count
    }

    pub fn set_unit_count(&mut self, count: i32) {
        self.unit_count = count;
    }

    pub fn trackbar_bounds(&self) -> SkirmishTrackbarBounds {
        self.trackbar_bounds
    }

    pub fn set_trackbar_bounds(&mut self, bounds: SkirmishTrackbarBounds) {
        self.trackbar_bounds = bounds;
    }

    pub fn launch_options_base(&self) -> &SkirmishLaunchOptions {
        &self.launch_options_base
    }

    pub fn launch_options_base_mut(&mut self) -> &mut SkirmishLaunchOptions {
        &mut self.launch_options_base
    }

    pub fn short_game(&self) -> bool {
        self.short_game
    }

    pub fn set_short_game(&mut self, on: bool) {
        self.short_game = on;
    }

    pub fn super_weapons(&self) -> bool {
        self.super_weapons
    }

    pub fn set_super_weapons(&mut self, on: bool) {
        self.super_weapons = on;
    }

    pub fn build_off_ally(&self) -> bool {
        self.build_off_ally
    }

    pub fn set_build_off_ally(&mut self, on: bool) {
        self.build_off_ally = on;
    }

    pub fn crates(&self) -> bool {
        self.crates
    }

    pub fn set_crates(&mut self, on: bool) {
        self.crates = on;
    }

    pub fn mcv_redeploy(&self) -> bool {
        self.mcv_redeploy
    }

    pub fn set_mcv_redeploy(&mut self, on: bool) {
        self.mcv_redeploy = on;
    }

    pub fn session(&self) -> &crate::skirmish_launch::SessionOptions {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut crate::skirmish_launch::SessionOptions {
        &mut self.session
    }

    pub fn set_session(&mut self, session: crate::skirmish_launch::SessionOptions) {
        self.session = session;
    }

    pub fn opponents(&self) -> &[SkirmishShellOpponent] {
        &self.opponents
    }

    pub fn opponents_mut(&mut self) -> &mut [SkirmishShellOpponent] {
        &mut self.opponents
    }

    pub fn first_opponent(&self) -> usize {
        self.first_opponent
    }

    pub fn set_first_opponent(&mut self, first: usize) {
        self.first_opponent = first;
    }

    pub fn panel_map(&self) -> bool {
        self.panel_map
    }

    pub fn set_panel_map(&mut self, panel_map: bool) {
        self.panel_map = panel_map;
    }

    pub fn selected_mode_allies_allowed(&self) -> bool {
        self.selected_mode_allies_allowed
    }

    pub fn set_selected_mode_allies_allowed(&mut self, allowed: bool) {
        self.selected_mode_allies_allowed = allowed;
    }

    pub fn selected_mode_must_ally(&self) -> bool {
        self.selected_mode_must_ally
    }

    pub fn set_selected_mode_must_ally(&mut self, must_ally: bool) {
        self.selected_mode_must_ally = must_ally;
    }

    pub fn selected_mode_observers_allowed(&self) -> bool {
        self.selected_mode_observers_allowed
    }

    pub fn set_selected_mode_observers_allowed(&mut self, allowed: bool) {
        self.selected_mode_observers_allowed = allowed;
    }

    pub fn choose_map_modal(&self) -> Option<&ChooseMapModalState> {
        self.choose_map_modal.as_ref()
    }

    pub fn choose_map_modal_mut(&mut self) -> Option<&mut ChooseMapModalState> {
        self.choose_map_modal.as_mut()
    }

    pub fn choose_map_modal_slot_mut(&mut self) -> &mut Option<ChooseMapModalState> {
        &mut self.choose_map_modal
    }

    pub fn set_choose_map_modal(&mut self, modal: Option<ChooseMapModalState>) {
        self.choose_map_modal = modal;
    }

    pub fn random_map_setup_modal(&self) -> Option<&RandomMapSetupModalState> {
        self.random_map_setup_modal.as_ref()
    }

    pub fn random_map_setup_modal_mut(&mut self) -> Option<&mut RandomMapSetupModalState> {
        self.random_map_setup_modal.as_mut()
    }

    pub fn random_map_setup_modal_slot_mut(&mut self) -> &mut Option<RandomMapSetupModalState> {
        &mut self.random_map_setup_modal
    }

    pub fn set_random_map_setup_modal(&mut self, modal: Option<RandomMapSetupModalState>) {
        self.random_map_setup_modal = modal;
    }

    pub fn saved_seed_browser(&self) -> Option<&SavedSeedBrowserState> {
        self.saved_seed_browser.as_ref()
    }

    pub fn saved_seed_browser_mut(&mut self) -> Option<&mut SavedSeedBrowserState> {
        self.saved_seed_browser.as_mut()
    }

    pub fn saved_seed_browser_slot_mut(&mut self) -> &mut Option<SavedSeedBrowserState> {
        &mut self.saved_seed_browser
    }

    pub fn set_saved_seed_browser(&mut self, browser: Option<SavedSeedBrowserState>) {
        self.saved_seed_browser = browser;
    }

    pub fn setups_browser(&self) -> Option<&SavedSeedBrowserState<String>> {
        self.setups_browser.as_ref()
    }

    pub fn setups_browser_mut(&mut self) -> Option<&mut SavedSeedBrowserState<String>> {
        self.setups_browser.as_mut()
    }

    pub fn set_setups_browser(&mut self, browser: Option<SavedSeedBrowserState<String>>) {
        self.setups_browser = browser;
    }

    pub fn menu_pick(&self) -> Option<MenuPick> {
        self.menu_pick
    }

    pub fn set_menu_pick(&mut self, pick: Option<MenuPick>) {
        self.menu_pick = pick;
    }

    pub fn take_menu_pick(&mut self) -> Option<MenuPick> {
        self.menu_pick.take()
    }

    pub fn profile_choices(&self) -> &[SkirmishProfileChoice] {
        &self.profile_choices
    }

    pub fn set_profile_choices(&mut self, choices: Vec<SkirmishProfileChoice>) {
        self.profile_choices = choices;
    }

    pub fn active_profile_label(&self) -> Option<&str> {
        self.profile_choices
            .iter()
            .find(|choice| choice.active)
            .or_else(|| self.profile_choices.first())
            .map(|choice| choice.label.as_str())
    }

    pub fn set_copilots(&mut self, files: Vec<String>, selected: String, automation_allowed: bool) {
        self.copilots = files;
        self.selected_copilot = selected;
        self.automation_allowed = automation_allowed;
    }

    pub fn automation_allowed(&self) -> bool {
        self.automation_allowed
    }

    pub fn set_selected_copilot(&mut self, selected: String) {
        self.selected_copilot = selected;
    }

    pub fn selected_copilot(&self) -> &str {
        &self.selected_copilot
    }

    /// Discovered co-pilot files plus any saved selection whose file is currently
    /// absent from `Copilots/`, so the dropdown still shows and can clear it.
    pub fn copilot_files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = self.copilots.iter().map(String::as_str).collect();
        if !self.selected_copilot.is_empty()
            && !files
                .iter()
                .any(|file| file.eq_ignore_ascii_case(&self.selected_copilot))
        {
            files.push(self.selected_copilot.as_str());
        }
        files
    }

    /// Only while a co-pilot can play the next match: one is picked, still
    /// installed, and allowed to give orders. Options, Extensions sets it up.
    pub fn shows_copilot_menu(&self) -> bool {
        self.automation_allowed
            && self
                .copilots
                .iter()
                .any(|file| file.eq_ignore_ascii_case(&self.selected_copilot))
    }

    pub fn menu_plan(&self) -> crate::util::play_profiles::MenuPlan {
        self.menu_plan
    }

    pub fn set_menu_plan(&mut self, plan: crate::util::play_profiles::MenuPlan) {
        self.menu_plan = plan;
    }

    /// Whether the `Game Options` button appears on Skirmish Setup (`0x102`).
    pub const fn shows_game_options_button(&self) -> bool {
        self.menu_plan.shows_any_skirmish_rule()
    }

    /// Number of visible right-panel top buttons (`Start Game`, `Choose Map`,
    /// plus any visible `Game Options`, `Setups`, and wide `Switch Layout`).
    pub const fn visible_top_button_count(&self, is_wide: bool) -> u32 {
        use crate::util::play_profiles::LobbyElement;
        2 + self.shows_game_options_button() as u32
            + self.menu_plan.shows_lobby(LobbyElement::Setups) as u32
            + (is_wide && self.menu_plan.shows_lobby(LobbyElement::LayoutSwitch)) as u32
    }

    pub fn validation_modal(&self) -> Option<&crate::ui::shell::modal::ShellBox> {
        self.validation_modal.as_ref()
    }

    pub fn validation_modal_mut(&mut self) -> Option<&mut crate::ui::shell::modal::ShellBox> {
        self.validation_modal.as_mut()
    }

    pub fn set_validation_modal(&mut self, modal: Option<crate::ui::shell::modal::ShellBox>) {
        self.validation_modal = modal;
    }

    pub fn game_options(&self) -> Option<&super::game_options::GameOptionsBox> {
        self.game_options.as_ref()
    }

    pub fn game_options_mut(&mut self) -> Option<&mut super::game_options::GameOptionsBox> {
        self.game_options.as_mut()
    }

    pub fn game_options_slot_mut(
        &mut self,
    ) -> &mut Option<super::game_options::GameOptionsBox> {
        &mut self.game_options
    }

    pub fn set_game_options(&mut self, dialog: Option<super::game_options::GameOptionsBox>) {
        self.game_options = dialog;
    }

    pub fn statics(&self) -> &SkirmishStatics {
        &self.statics
    }

    pub fn statics_mut(&mut self) -> &mut SkirmishStatics {
        &mut self.statics
    }

    pub fn bots(&self) -> &BotChoices {
        &self.bots
    }

    pub fn set_bots(&mut self, bots: BotChoices) {
        self.bots = bots;
    }

    pub fn checkbox(&self, id: SkirmishCheckboxId) -> bool {
        match id {
            SkirmishCheckboxId::ShortGame0x54e => self.short_game,
            SkirmishCheckboxId::McvRepacks0x693 => self.mcv_redeploy,
            SkirmishCheckboxId::CratesAppear0x696 => self.crates,
            SkirmishCheckboxId::SuperWeapons0x69a => self.super_weapons,
            SkirmishCheckboxId::BuildOffAlly0x69d => {
                self.build_off_ally && !self.build_off_ally_locked
            }
        }
    }

    pub fn set_checkbox(&mut self, id: SkirmishCheckboxId, on: bool) {
        match id {
            SkirmishCheckboxId::ShortGame0x54e => {
                if self.short_game != on {
                    crate::skirmish_launch::click_short_game(
                        &mut self.short_game,
                        &mut self.session.bases,
                    );
                }
            }
            SkirmishCheckboxId::McvRepacks0x693 => self.mcv_redeploy = on,
            SkirmishCheckboxId::CratesAppear0x696 => self.crates = on,
            SkirmishCheckboxId::SuperWeapons0x69a => self.super_weapons = on,
            SkirmishCheckboxId::BuildOffAlly0x69d => {
                if !self.build_off_ally_locked {
                    self.build_off_ally = on;
                }
            }
        }
    }

    pub fn set_trackbar_visual(&mut self, id: SkirmishTrackbarId, visual: i32) -> bool {
        let (value, stored) = match id {
            SkirmishTrackbarId::GameSpeed0x529 => (
                crate::ui::shell::game_speed::SpeedContext::Offline.stored_speed(visual),
                &mut self.game_speed,
            ),
            SkirmishTrackbarId::Credits0x511 => (
                self.trackbar_bounds.credits_from_visual_position(visual),
                &mut self.starting_credits,
            ),
            SkirmishTrackbarId::UnitCount0x50c => (visual, &mut self.unit_count),
        };
        std::mem::replace(stored, value) != value
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerDrawButton {
    StartGame0x617,
    ChooseMap0x5aa,
    /// VERA's Game Options ([`super::game_options`]).
    GameOptions,
    /// VERA's Setups: the page that saves and loads named setups.
    Setups,
    /// VERA's Switch Layout, on the wide page alone.
    SwitchLayout,
    Back0x5c0,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishShellAction {
    None,
    StartGame,
    BackOrExit,
    ChooseMap,
    /// The app opens the box on the rules the profile keeps.
    GameOptions,
    /// The app owns the saved setups.
    Setups,
    /// The profile keeps the wide page's layout.
    SwitchLayout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishComboId {
    AiType(usize),
    Side(usize),
    Color(usize),
    Start(usize),
    Team(usize),
    /// VERA's Quick Team Setup under the rows ([`team_menus`]).
    TeamMenu,
    /// VERA's Bulk Seat Actions beside it.
    SeatMenu,
    /// VERA's Play Profile quick switcher dropdown.
    ProfileMenu,
    /// VERA's Co-pilot module selector dropdown.
    CopilotMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishCountryChoice {
    Random,
    Country(LaunchCountry),
    /// VERA: the player's own row only. The player watches two or more
    /// computer players play each other, as a network room's spectator
    /// does; gamemd's Skirmish page has no observer.
    Observer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishComboItem {
    AiType(SkirmishAiRowType),
    Country(SkirmishCountryChoice),
    ColorSentinel(i32),
    Color(usize),
    Start(LaunchStartPosition),
    Team(i32),
    /// A Quick Team Setup item, greyed with why while `refusal` is set.
    TeamTool {
        tool: crate::ui::team_tools::TeamTool,
        refusal: Option<crate::ui::team_tools::ToolRefusal>,
    },
    /// The heading over the quick teams, which picks nothing.
    TeamHeading,
    /// A Bulk Seat Actions item.
    SeatAction {
        action: crate::ui::team_tools::SeatAction,
        enabled: bool,
    },
    /// One Play Profile entry in the Skirmish Profile switcher (`index` into `profile_choices`).
    ProfileChoice(usize),
    /// Shortcut item at the end of the Skirmish Profile switcher to open Options → Profiles.
    CustomizeProfiles,
    /// Turn the local co-pilot module off.
    CopilotOff,
    CopilotAutomation(bool),
    /// One co-pilot entry in the Skirmish Co-pilot switcher (`index` into `copilot_files()`).
    CopilotChoice(usize),
}

impl SkirmishComboItem {
    /// Whether a click on this item picks it: a menu's greyed items and
    /// heading take none.
    pub fn pickable(self) -> bool {
        match self {
            Self::TeamTool { refusal, .. } => refusal.is_none(),
            Self::TeamHeading => false,
            Self::SeatAction { enabled, .. } => enabled,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishHoverTarget {
    OwnerDrawButton(OwnerDrawButton),
    PlayerName0x6a0,
    MapPreview0x468,
    StatusHelp0x695,
    Checkbox(SkirmishCheckboxId),
    Trackbar(SkirmishTrackbarId),
    ComboFace(SkirmishComboId),
    ComboItem {
        id: SkirmishComboId,
        item: SkirmishComboItem,
    },
    // Static (non-interactive) controls in dialog 0x102 that still produce
    // status help on hover. Flag pictures 0x6DA..0x6E1 share one STT key, so a
    // single variant covers all eight.
    FlagPicture,
    GameTypeLabel0x6ec,
    ScenarioLabel0x5a8,
    /// A control of the open Game Options box, which covers the page.
    GameOptions(super::game_options::GameOptionsControl),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapHoverTarget {
    ModeList0x6eb,
    ModeListRow0x6eb { mode: SkirmishModeSelection },
    MapList0x553,
    Preview0x468,
    StatusHelp0x695,
    Button(ChooseMapModalButton),
}

/// The combo whose list is open, as [`super::page::open_combo`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenComboDropdown {
    pub id: SkirmishComboId,
    pub top_index: usize,
    /// The popup's preview row; the saved choice changes only on a click.
    pub hot_row: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownScrollbarPart {
    UpArrow,
    DownArrow,
    Thumb,
    Track,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkirmishAiRowType {
    None,
    Easy,
    Normal,
    Hard,
    Vera,
    /// VERA: the bot module [`SkirmishShellState::bots`]`[n]` plays the row
    /// (RFC 0001 6j); its house has the Normal computer's difficulty.
    Bot(u8),
}

impl SkirmishAiRowType {
    /// The row's word in a room's options; no room offers bots, which
    /// read as Normal.
    pub const fn item_data(self) -> i32 {
        match self.difficulty() {
            None => -1,
            Some(difficulty) => difficulty.seat_code(),
        }
    }

    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    pub const fn difficulty(self) -> Option<AiDifficulty> {
        match self {
            Self::None => None,
            Self::Easy => Some(AiDifficulty::Easy),
            Self::Normal | Self::Bot(_) => Some(AiDifficulty::Normal),
            Self::Hard => Some(AiDifficulty::Hard),
            Self::Vera => Some(AiDifficulty::Vera),
        }
    }

    /// The list's word; a bot's is its file name
    /// (`skirmish_shell_render::text`), this the fallback.
    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::None => ("GUI:None", "None"),
            Self::Easy => ("GUI:AIEasy", "Easy"),
            Self::Normal => ("GUI:AINormal", "Normal"),
            Self::Hard => ("GUI:AIHard", "Hard"),
            Self::Vera => ("VERA:DifficultyVera", "VERA AI"),
            Self::Bot(_) => ("VERA:Bot", "Bot"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishShellOpponent {
    pub enabled: bool,
    pub row_type: SkirmishAiRowType,
    pub country: LaunchCountry,
    pub country_random: bool,
    pub color_index: usize,
    pub color_claimed: bool,
    pub start_position: LaunchStartPosition,
    pub team: i32,
    pub difficulty: AiDifficulty,
}

impl SkirmishShellOpponent {
    pub const fn is_active(&self) -> bool {
        self.row_type.is_active()
    }

    fn apply_inactive_combo_defaults(&mut self, team_default: i32) {
        self.enabled = false;
        self.country_random = true;
        self.color_claimed = false;
        self.start_position = LaunchStartPosition::Auto;
        self.team = team_default;
    }
}

/// Fresh-profile opponent rows for a clean offline skirmish (no persisted slot
/// keys). The first opponent row defaults to an active Easy AI; all other rows
/// default to None (inactive). This is the net end state of the engine's
/// dialog-init: an intermediate pass resets every AI combo to None, then a
/// second pass applies the persisted/default slot type codes — the first slot's
/// default code maps to Easy and the rest map to None. Do NOT change this to
/// all-None; the player-observable clean-profile shell shows exactly one Easy
/// opponent. When persisted slot reading is added, the per-row fallbacks must be
/// the Easy code for row 1 and the None code for rows 2-7, mapped through the
/// slot type-code table, not hardcoded all-None.
///
/// VERA: the rows go on past the retail seven to 29, for maps with up to
/// thirty starts; each opens as None, as rows 2-7 do.
fn default_opponents(first_country: LaunchCountry) -> Vec<SkirmishShellOpponent> {
    // The Battle mode's computer Team ([`inactive_ai_team_default`]).
    let team = if crate::util::ra2_launch::enabled() {
        -2
    } else {
        3
    };
    let countries = [
        first_country,
        LaunchCountry::Cuba,
        LaunchCountry::Libya,
        LaunchCountry::Iraq,
        LaunchCountry::America,
        LaunchCountry::Korea,
        LaunchCountry::Germany,
    ];

    (0..SKIRMISH_MAX_SLOT_COUNT - 1)
        .map(|idx| {
            let country = countries[idx % countries.len()];
            let row_type = if idx == 0 {
                SkirmishAiRowType::Easy
            } else {
                SkirmishAiRowType::None
            };
            let mut opponent = SkirmishShellOpponent {
                enabled: idx == 0,
                row_type,
                country,
                country_random: false,
                color_index: (idx + 1) % HOUSE_COLOR_COUNT,
                color_claimed: row_type.is_active(),
                start_position: LaunchStartPosition::Auto,
                team,
                difficulty: AiDifficulty::Easy,
            };
            if !row_type.is_active() {
                opponent.apply_inactive_combo_defaults(team);
            }
            opponent
        })
        .collect()
}

#[cfg(all(test, tests_ui))]
mod tests;
