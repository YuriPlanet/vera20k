//! Production-only Skirmish capture route. No shell state or renderer is cloned.

use super::*;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::maps::Maps;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::skirmish_launch::LaunchCountry;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentedShell {
    Other,
    MainMenu,
    SinglePlayer,
    MoviesAndCredits,
    MovieList,
    Replays,
    Mods,
    FullscreenMovie,
    CreditsRoll,
    Skirmish,
    Campaign,
    LoadSavedGame,
    Options,
    LanLobby,
    NetworkSetup,
    WolWelcome,
    WolLogin,
    WolLobby,
    WolOptions,
    WolSoundOptions,
    WolAutoLoginQuery,
    WolLocale,
    WolMyInformation,
    WolBuddyList,
    WolQuickMatch,
    WolAddBuddyQuery,
    Score,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    MainMenu,
    SinglePlayer,
    Skirmish,
    /// Back pressed: the teardown slide runs toward the held tick.
    SlideOut,
    /// Choose Map pressed: `0x102` slides out and `0x6B` slides in.
    Chooser,
    /// Cancel pressed on `0x6B`: it slides out and `0x102` slides in again.
    ChooserReturn,
    /// Create Random Map pressed: `0x6B` slides out and `0x105` runs.
    RandomMap,
    /// Cancel pressed on `0x105`: it slides out and `0x6B` slides in again.
    RandomMapCancel,
    /// The hidden chooser's eject box after `0x105`'s Use Map was answered.
    RandomMapEject,
    /// Start Game pressed: `0x102` slides out and the scenario loads.
    Starting,
    /// The game's Leave was confirmed: the abort exit runs and the shell
    /// resumes.
    Quitting,
    /// In the game: the MCV deploys, then the Construction Yard is sold.
    Defeating,
    /// The score page `0x108` is up after the defeat.
    Scoring,
    /// Tab opened Diplomacy `0x73` over the running game.
    Diplomacy,
    /// Escape opened the in-game menu; the route reaches its dialog there.
    InGameMenu,
    /// Continue was pressed on the settled score page.
    Continuing,
    WatchingReplay,
    ReplayHistory,
    WatchingHistoryReplay,
    ReplayHistoryVerified,
}

/// What a Start Game checkpoint captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadingTarget {
    /// The black frame that replaces the closed shell.
    Blank,
    /// The loading screen's first frame; the map load then runs to the end.
    FirstFrame,
    /// The game runs [`QUIT_AFTER_FRAMES`] frames, then Leave through the
    /// in-game abort; the new `0x102` settled after its entry slide.
    AfterQuit,
    /// A real defeat: the local MCV deploys and its Construction Yard is sold
    /// through the production commands; the score page settled.
    DefeatScore,
    /// The same, then Continue: the new `0x102` settled.
    DefeatContinue,
    /// Watch the completed match, then return to the local history.
    DefeatReplay,
    /// The game runs [`QUIT_AFTER_FRAMES`] frames, then Tab opens the
    /// Diplomacy dialog `0x73` through the production key path; it settled.
    Diplomacy,
    /// The same, then a click opens VERA's list of who plays the player's own
    /// base.
    DiplomacyList,
    /// The game runs [`QUIT_AFTER_FRAMES`] frames, then Escape opens the
    /// offline in-game menu B5 and the route opens one of its dialogs; it
    /// settled with the pointer at rest.
    InGameMenu(InGameMenuTarget),
}

/// Which of the offline in-game menu's dialogs a skirmish checkpoint captures.
/// Each opens through the ordinary key and pointer path, never by setting the
/// menu state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InGameMenuTarget {
    /// Escape opens the match actions with no settings attached.
    Menu,
    /// Show the Cheat Panel checkbox in Game Controls in the requested state.
    CheatMenu(bool),
    Controls,
    Display,
    Gameplay,
    General,
    Interface,
    Mouse,
    Sound,
    Keyboard,
    /// B5's Abort: the abort confirmation B6.
    AbortConfirm,
}

impl InGameMenuTarget {
    /// The menu state the captured dialog shows.
    fn state(self) -> crate::ui::pause_menu::InGameMenuState {
        use crate::ui::pause_menu::InGameMenuState;
        match self {
            Self::Menu => InGameMenuState::Menu,
            Self::CheatMenu(_)
            | Self::Controls
            | Self::Display
            | Self::Gameplay
            | Self::General
            | Self::Interface
            | Self::Mouse => InGameMenuState::GameControls,
            Self::Sound => InGameMenuState::Sound,
            Self::Keyboard => InGameMenuState::Keyboard,
            Self::AbortConfirm => InGameMenuState::AbortConfirm,
        }
    }
}

/// Presented frames an in-game menu dialog shows before its capture.
const IN_GAME_MENU_SETTLE_FRAMES: u32 = 2;

/// In-game frames before the quit route presses Leave.
const QUIT_AFTER_FRAMES: u32 = 30;

/// Start Game's centre at 800x600 (the retail helper's `sk-hover-start.png`).
const START_GAME_POINT: (i32, i32) = (720, 262);

/// What a Choose Map checkpoint captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChooserTarget {
    /// `0x6B` settled after its entry slide.
    Steady,
    /// `0x6B`'s entry slide held at a tick.
    Entry(u32),
    /// Cancel on `0x6B`, then `0x102` settled after its new entry slide.
    Return,
    /// Use Map on the list's first map while AI rows would not fit it: the
    /// eject box over the empty backdrop.
    Eject,
    /// Create Random Map, then the random-map dialog `0x105`.
    RandomMap(RandomMapTarget),
}

/// What a random-map dialog checkpoint captures. The route hovers Create
/// Random Map before pressing it, as the retail helper's click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RandomMapTarget {
    /// `0x105` settled after its entry slide.
    Steady,
    /// `0x105`'s entry slide held at a tick.
    Entry(u32),
    /// `0x105` settled with the pointer resting here.
    Hover((i32, i32)),
    /// Cancel: `0x105` slides out and `0x6B`'s entry slide is held at a tick.
    CancelEntry(u32),
    /// Cancel: `0x6B` settled again.
    CancelSteady,
    /// Use Map: the map generates, `0x105` slides out, the chooser's Use Map
    /// selects it and `0x102` settles with the random map.
    UseMap,
    /// Generate Map, then Save Map opens the seed browser over `0x105`; its
    /// Back uncovers `0x105`, which must not slide in again.
    SeedBrowserReturn,
    /// The same route's seed browser, still open.
    SeedBrowser,
    /// VERA's tab `.0` (from 0, strip order) pressed, `0x105` settled with
    /// the pointer at rest.
    Tab(usize),
    /// Terrain Type's list open, `0x105` settled with the pointer below the
    /// list on Map Size's face. The list holds the mouse, so the status line
    /// keeps Terrain Type's help.
    ListOpen,
    /// AI row 2 takes Easy on `0x102` and Players 2 on `0x105`, then Generate
    /// Map and Use Map: `0x105` slides out and the hidden chooser's Use Map
    /// asks to eject AI players while no dialog shows or slides. Cancel slides
    /// the chooser in and it settles; OK closes it without a slide and `0x102`
    /// settles with the random map.
    Eject(crate::ui::skirmish_shell::ChooseMapPromptButton),
    /// The same route's eject box, presented over no dialog.
    EjectBox,
}

/// Create Random Map on `0x6B` and Cancel on `0x105` at 800x600.
pub(super) const CREATE_RANDOM_MAP_POINT: (i32, i32) = (720, 262);
const RANDOM_MAP_CANCEL_POINT: (i32, i32) = (720, 556);
pub(super) const RANDOM_MAP_USE_MAP_POINT: (i32, i32) = (720, 220);
pub(super) const RANDOM_MAP_GENERATE_POINT: (i32, i32) = (432, 430);
/// Terrain Type's arrow, and Map Size's face below its open list, at 800x600
/// (the retail helper's `ej-list-open.png` click and `ej-list-off.png` point).
const RANDOM_MAP_TERRAIN_ARROW_POINT: (i32, i32) = (484, 79);
const RANDOM_MAP_MAP_SIZE_FACE_POINT: (i32, i32) = (350, 196);

#[derive(Default)]
pub(super) struct SkirmishCapture {
    phase: Phase,
    route: Vec<Value>,
    selected_scene: Option<Value>,
    last_presented: Option<PresentedShell>,
    /// Capture Back's teardown slide held at this tick instead of the steady
    /// dialog.
    slide_out_tick: Option<u32>,
    /// Capture the entry slide held at this tick instead of the steady dialog.
    entry_tick: Option<u32>,
    entry_seen: bool,
    entry_held: bool,
    chooser: Option<ChooserTarget>,
    /// The steady chooser got the production mouse move at the resting
    /// pointer, as the retail helper's pointer rests over the map list.
    pointer_rested: bool,
    /// Once `0x102` settles, rest the pointer here through the production
    /// mouse move.
    hover: Option<(i32, i32)>,
    hovered: bool,
    /// The player's side in a Start Game route ([`pin_match_setup`]).
    side: i32,
    country: Option<LaunchCountry>,
    /// The window of a capture larger than 800x600, whose pointer rests at
    /// its centre ([`Self::in_window`]).
    window: Option<(u32, u32)>,
    /// Once `0x102` settles, open VERA's Game Options through its button.
    game_options: bool,
    game_options_opened: bool,
    /// With `game_options`: press VERA's Setups instead.
    setups: bool,
    /// With `game_options`: press VERA's Switch Layout instead.
    switch_layout: bool,
    /// Put a question over the open saved-file browser.
    browser_box: bool,
    /// The random-map routes rest the pointer on Create Random Map until the
    /// chooser's help has typed in before pressing it: the retail helper's
    /// click rests 100 ms before its press and 90 ms more before its release,
    /// and `rmg-cancel.png` shows that help whole.
    create_random_map_hovered: bool,
    /// The random-map Use Map or seed-browser route has pressed Generate Map.
    generate_pressed: bool,
    /// The seed-browser route has pressed Save Map.
    save_pressed: bool,
    /// The eject route has set AI row 2, then Players 2, and has seen its
    /// box with no dialog behind it.
    second_ai_added: bool,
    players_set: bool,
    eject_seen: bool,
    /// The dialog the eject box's answer shows got the production mouse move
    /// at the resting pointer once its slide had run.
    answer_rested: bool,
    loading: Option<LoadingTarget>,
    in_game_frames: u32,
    /// Frames Diplomacy has presented.
    diplomacy_frames: u32,
    /// The in-game menu routes' Escape (and B6's Abort) input owner.
    menu_input: Option<super::movies::abort_return::AbortReturnInput>,
    /// The menu presented and the route opened its dialog.
    menu_opened: bool,
    /// Frames that dialog has presented since.
    menu_frames: u32,
    deploy_sent: bool,
    sell_sent: bool,
}

#[derive(Clone, Copy)]
struct CaptureGuard {
    main_menu_screen: bool,
    surface: (u32, u32),
    failed: bool,
    developer_shortcut: bool,
    software_cursor: bool,
    cursor: (f32, f32),
    expected_cursor: (f32, f32),
    interaction_active: bool,
}

impl CaptureGuard {
    fn validate(self) -> Result<()> {
        ensure!(self.main_menu_screen, "skirmish capture left the shell");
        ensure!(
            self.surface == (EXPECTED_WIDTH, EXPECTED_HEIGHT),
            "skirmish capture surface changed"
        );
        ensure!(
            !self.failed && !self.developer_shortcut,
            "skirmish capture encountered fallback or a developer shortcut"
        );
        ensure!(self.software_cursor, "software cursor unavailable");
        ensure!(self.cursor == self.expected_cursor, "capture cursor moved");
        ensure!(
            !self.interaction_active,
            "skirmish capture encountered modal, editing or interaction state"
        );
        Ok(())
    }
}

fn guard(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &ShellFrontendView<'_>,
    dialogs: &crate::ui::shell::controller::DialogController,
    match_state: &ShellMatchView<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    chooser: Option<ChooserTarget>,
    loading: bool,
    expected_cursor: (f32, f32),
    keyboard_open: bool,
    window: Option<(u32, u32)>,
) -> Result<()> {
    let shell = frontend.skirmish_shell_state;
    // `main_menu_dialog_open` also counts the shared Keyboard dialog A3,
    // which the in-game Keyboard route opens on purpose; its other two
    // dialogs still count there.
    let main_menu_dialog = if keyboard_open {
        frontend.main_menu.shell_message_box().is_some()
            || frontend.main_menu.options_dialog().is_some()
    } else {
        frontend.main_menu_dialog_open()
    };
    CaptureGuard {
        main_menu_screen: *frontend.chrome.screen() == GameScreen::MainMenu
            || (loading
                && matches!(
                    frontend.chrome.screen(),
                    GameScreen::Loading | GameScreen::InGame | GameScreen::MissionResult { .. }
                )),
        // A larger window's own size stands for the reference surface.
        // A zoomed match's frame is smaller than its window.
        surface: Some(match window {
            Some(_) => (renderer.gpu.config().width, renderer.gpu.config().height),
            None => (
                renderer.render_width(frontend.chrome.screen()),
                renderer.render_height(frontend.chrome.screen()),
            ),
        })
        .filter(|&surface| window != Some(surface))
        .unwrap_or((EXPECTED_WIDTH, EXPECTED_HEIGHT)),
        failed: frontend.main_menu.shell_error().is_some(),
        developer_shortcut: false,
        software_cursor: match_state.software_cursor_active(
            platform,
            renderer,
            shell_art,
            frontend,
            rules,
            settings,
        ),
        // The game moves the pointer; the quit route puts it back at rest
        // when the shell returns (and its readiness requires that).
        cursor: if loading && *frontend.chrome.screen() != GameScreen::Loading {
            window.map_or(
                (EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32),
                |_| expected_cursor,
            )
        } else {
            (match_state.input.cursor_x(), match_state.input.cursor_y())
        },
        expected_cursor,
        interaction_active: main_menu_dialog
            || frontend.quit_cascade.is_some()
            || (shell.choose_map_modal().is_some() && chooser.is_none())
            || (shell.random_map_setup_modal().is_some()
                && !matches!(chooser, Some(ChooserTarget::RandomMap(_))))
            || (!matches!(
                chooser,
                Some(
                    ChooserTarget::Eject
                        | ChooserTarget::RandomMap(
                            RandomMapTarget::Eject(_) | RandomMapTarget::EjectBox
                        )
                )
            ) && shell
                .choose_map_modal()
                .as_ref()
                .is_some_and(|modal| modal.message_box.is_some()))
            || shell.validation_modal().is_some()
            || (shell.saved_seed_browser().is_some()
                && !matches!(
                    chooser,
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::SeedBrowserReturn | RandomMapTarget::SeedBrowser
                    ))
                ))
            || (frontend.skirmish_aux.random_map_generation().is_some()
                && !matches!(
                    chooser,
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::UseMap
                            | RandomMapTarget::SeedBrowserReturn
                            | RandomMapTarget::SeedBrowser
                            | RandomMapTarget::Eject(_)
                            | RandomMapTarget::EjectBox
                    ))
                ))
            || (dialogs.top_id() == Some(crate::ui::skirmish_shell::page::DIALOG)
                && (dialogs.gui().popup().is_some() || dialogs.gui().pressed().is_some()))
            || dialogs.focused_control(crate::ui::skirmish_shell::page::DIALOG) == Some(0x6A0),
    }
    .validate()
}

/// The match a Start Game route launches: the player America, or Russia or
/// Yuri where the capture asks for their `side`, or its `country`, in colour 0
/// at start 0, and Easy opponents as Russia with their own colours and no
/// teams. A profile's Random country, colour or start would
/// otherwise draw anew each run and change the loading screen and every
/// in-game dialog that lists the players. The map, name and game options
/// stay the profile's; the manifest's selection records them.
fn pin_match_setup(
    skirmish_shell_state: &mut SkirmishShellState,
    side: i32,
    country: Option<LaunchCountry>,
    opponents: usize,
) {
    use crate::skirmish_launch::{AiDifficulty, LaunchStartPosition};
    use crate::ui::skirmish_shell::SkirmishAiRowType;
    let shell = skirmish_shell_state;
    shell.set_player_country(country.unwrap_or(match side {
        0 => LaunchCountry::America,
        1 => LaunchCountry::Russia,
        _ => LaunchCountry::Yuri,
    }));
    shell.set_player_country_random(false);
    shell.set_player_color_index(0);
    shell.set_player_color_claimed(true);
    shell.set_player_start_position(LaunchStartPosition::Position(0));
    shell.set_player_team(-2);
    for (index, row) in shell.opponents_mut().iter_mut().enumerate() {
        if index < opponents {
            row.enabled = true;
            row.row_type = SkirmishAiRowType::Easy;
            row.difficulty = AiDifficulty::Easy;
            row.country = LaunchCountry::Russia;
            row.country_random = false;
            row.color_index = index + 1;
            row.color_claimed = true;
            row.start_position = if index == 0 {
                LaunchStartPosition::Position(1)
            } else {
                LaunchStartPosition::Auto
            };
            row.team = -2;
        } else {
            // An inactive row, as a fresh profile's rows 2.. are.
            row.enabled = false;
            row.row_type = SkirmishAiRowType::None;
            row.country_random = true;
            row.color_claimed = false;
            row.start_position = LaunchStartPosition::Auto;
        }
    }
}

fn selected_scene(
    shell_art: &ShellArt,
    frontend: &ShellFrontendView<'_>,
    maps: &Maps,
) -> Result<Value> {
    let shell = frontend.skirmish_shell_state;
    let map = maps
        .catalog()
        .shell_maps()
        .get(shell.selected_map_idx())
        .context("skirmish capture has no selected map")?;
    let preview = shell_art
        .map_preview()
        .context("selected map preview is unavailable for this capture checkpoint")?;
    ensure!(
        preview.map() == shell.selected_map_idx() && !preview.is_generated(),
        "capture preview belongs to another selection"
    );
    Ok(json!({
        "map_file": map.file_name, "map_label": map.display_name,
        "map_capacity": map.player_capacity, "mode_id": shell.selected_mode().id,
        "preview": { "width": preview.size().0, "height": preview.size().1 },
        "parsed_map_sha256": crate::util::sha256::sha256_hex(format!("{map:?}").as_bytes()),
        "parsed_map_hash_encoding": "Rust Debug representation; diagnostic identity only",
        "player": {
            "name": shell.player_name(), "country": format!("{:?}", shell.player_country()),
            "country_random": shell.player_country_random(), "color": shell.player_color_index(),
            "color_claimed": shell.player_color_claimed(),
            "start": format!("{:?}", shell.player_start_position()), "team": shell.player_team()
        },
        "opponents": shell.opponents().iter().enumerate().map(|(index, row)| json!({
            "visible": crate::ui::skirmish_shell::player_row_visible(shell, maps.catalog().shell_maps(), index + 1),
            "enabled": row.enabled, "type": format!("{:?}", row.row_type),
            "country": format!("{:?}", row.country), "country_random": row.country_random,
            "color": row.color_index, "color_claimed": row.color_claimed,
            "start": format!("{:?}", row.start_position), "team": row.team
        })).collect::<Vec<_>>(),
        "options": {
            "credits": shell.starting_credits(), "speed": shell.game_speed(), "units": shell.unit_count(),
            "short_game": shell.short_game(), "super_weapons": shell.super_weapons(),
            "build_off_ally": shell.build_off_ally(), "crates": shell.crates(),
            "mcv_redeploy": shell.mcv_redeploy()
        }
    }))
}

/// The tick of `kind`'s entry slide, while it runs.
fn entry_wave_tick(frontend: &ShellFrontendView<'_>, kind: ShellSlideKind) -> Option<u32> {
    if frontend.chrome.slide_active_shell() != Some(kind) {
        return None;
    }
    frontend
        .chrome.first_paint_slide()
        .map(|wave| wave.tick())
}

impl SkirmishCapture {
    /// Start Game routes play `side`, or the country at index `country`.
    pub(super) fn on_side(&mut self, side: i32, country: Option<u16>) {
        self.side = side;
        self.country =
            country.and_then(|index| LaunchCountry::ALL.get(usize::from(index)).copied());
    }

    /// Capture a `width`x`height` window; 800x600 is the reference surface.
    pub(super) fn in_window(&mut self, width: u32, height: u32) {
        let window = (width, height);
        self.window = (window != (EXPECTED_WIDTH, EXPECTED_HEIGHT)).then_some(window);
    }

    pub(super) fn slide_out(tick: u32) -> Self {
        Self {
            slide_out_tick: Some(tick),
            ..Self::default()
        }
    }

    pub(super) fn entry(tick: u32) -> Self {
        Self {
            entry_tick: Some(tick),
            ..Self::default()
        }
    }

    pub(super) fn chooser(target: ChooserTarget) -> Self {
        Self {
            chooser: Some(target),
            ..Self::default()
        }
    }

    pub(super) fn loading(target: LoadingTarget) -> Self {
        Self {
            loading: Some(target),
            ..Self::default()
        }
    }

    pub(super) fn hover(point: (i32, i32)) -> Self {
        Self {
            hover: Some(point),
            ..Self::default()
        }
    }

    pub(super) fn game_options() -> Self {
        Self {
            game_options: true,
            ..Self::default()
        }
    }

    pub(super) fn setups() -> Self {
        Self {
            game_options: true,
            setups: true,
            ..Self::default()
        }
    }

    pub(super) fn with_browser_box(self) -> Self {
        Self {
            browser_box: true,
            ..self
        }
    }

    pub(super) fn switch_layout() -> Self {
        Self {
            game_options: true,
            switch_layout: true,
            ..Self::default()
        }
    }

    pub(super) fn random_map(target: RandomMapTarget) -> Self {
        Self::chooser(ChooserTarget::RandomMap(target))
    }

    /// Where the pointer rests: on the hovered control once the route has
    /// moved it there, else at the capture's rest point.
    fn rest_point(&self) -> (i32, i32) {
        let hover = match self.chooser {
            Some(ChooserTarget::RandomMap(RandomMapTarget::Hover(point))) => Some(point),
            Some(ChooserTarget::RandomMap(RandomMapTarget::ListOpen)) => {
                Some(RANDOM_MAP_MAP_SIZE_FACE_POINT)
            }
            _ => self.hover,
        };
        let neutral = self
            .window
            .map_or((EXPECTED_CURSOR_X, EXPECTED_CURSOR_Y), |(w, h)| (w / 2, h / 2));
        hover
            .filter(|_| self.hovered)
            .unwrap_or((neutral.0 as i32, neutral.1 as i32))
    }

    /// Where the route presses Create Random Map: the 800x600 point, or the
    /// button's middle in a larger window.
    fn create_random_map_point(
        &self,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &ShellFrontendView<'_>,
    ) -> (i32, i32) {
        if self.window.is_none() {
            return CREATE_RANDOM_MAP_POINT;
        }
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            frontend.skirmish_shell_state,
        );
        let button = layout.rect(0x583);
        (button.x + button.w / 2, button.y + button.h / 2)
    }

    fn set_pointer(input: &mut MatchInputState, point: (i32, i32)) {
        input.set_cursor_position(point.0 as f32, point.1 as f32);
    }

    fn guard(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Result<()> {
        let rest = self.rest_point();
        guard(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            match_state,
            rules,
            settings,
            self.chooser,
            matches!(
                self.phase,
                Phase::Starting
                    | Phase::Quitting
                    | Phase::Defeating
                    | Phase::Scoring
                    | Phase::Continuing
                    | Phase::WatchingReplay
                    | Phase::WatchingHistoryReplay
                    | Phase::Diplomacy
                    | Phase::InGameMenu
            ),
            (rest.0 as f32, rest.1 as f32),
            self.keyboard_open(match_state.menus),
            self.window,
        )
    }

    /// The Keyboard route's A3 is up over the running game: the one shell
    /// dialog the guard admits, only on that route and only while the
    /// in-game menu state is A3's.
    fn keyboard_open(&self, menus: &crate::app::input::menus_state::MatchMenusState) -> bool {
        self.loading == Some(LoadingTarget::InGameMenu(InGameMenuTarget::Keyboard))
            && self.phase == Phase::InGameMenu
            && menus.in_game_menu() == crate::ui::pause_menu::InGameMenuState::Keyboard
    }

    /// Track press above the map list's thumb (scrolls to the top), a press
    /// on the first row, then Use Map; the pointer returns to rest.
    fn press_use_map_on_first_map(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        let layout = {
            let owners = host.owners();
            crate::app::frontend::shell_layout::choose_map_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.chrome.shell_route(),
                owners.frontend.skirmish_shell_state,
            )
        };
        // The track press is 800x600's, grown with the page.
        let grown = |offset: i32| (offset as f32 * layout.scale.factor()).round() as i32;
        let map_list = |host: &dyn ShellCaptureHost| {
            host.owners()
                .frontend
                .skirmish_shell_state
                .choose_map_modal()
                .as_ref()
                .map(|modal| modal.map_geometry(&layout))
                .context("chooser closed")
        };
        let bar = map_list(host)?
            .scrollbar
            .context("the map list needs a scrollbar")?;
        click_chooser(host, (bar.x + grown(10), bar.y + grown(24)));
        let row = map_list(host)?.row(0);
        click_chooser(host, (row.x + 4, row.y + 4));
        let button = layout.rect(0x6C5);
        click_chooser(host, (button.x + button.w / 2, button.y + button.h / 2));
        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
        ensure!(
            host.owners()
                .frontend
                .skirmish_shell_state
                .choose_map_modal()
                .as_ref()
                .is_some_and(|modal| modal.message_box.is_some()),
            "Use Map on the first map did not ask to eject AI players"
        );
        self.route.push(json!({"dialog": 0x6b, "frame": frame,
            "action": "Use Map on the first map", "row": row.y}));
        Ok(())
    }

    fn defeat_route(&self) -> bool {
        matches!(
            self.loading,
            Some(
                LoadingTarget::DefeatScore
                    | LoadingTarget::DefeatContinue
                    | LoadingTarget::DefeatReplay
            )
        )
    }

    /// Once the replay has reached its final frame, reach every player with
    /// the sidebar arrows and check that the wheel also moves the roster.
    fn check_replay_scroll(host: &mut dyn ShellCaptureHost) -> Result<usize> {
        use crate::app::input::chrome_input::{self, ChromeRoute};
        use crate::app::presentation::sidebar_render::current_sidebar_view;
        use winit::event::MouseButton;
        let (last, sidebar_frame, arrows) = {
            let owners = host.owners_mut();
            let view = current_sidebar_view(owners.match_state.match_presentation)
                .context("replay sidebar for scroll test")?;
            let last = view.max_scroll_rows;
            if last == 0 {
                return Ok(0);
            }
            let sidebar_frame = crate::app::presentation::sidebar_surface::sidebar_frame(
                owners.platform,
                owners.settings,
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.match_state.match_presentation.sidebar_layout_spec(),
            );
            let arrows = [
                (true, view.scroll_down_button.rect),
                (false, view.scroll_up_button.rect),
            ];
            let (x, y, width, height) = sidebar_frame.tactical_rect();
            owners
                .match_state
                .input
                .set_cursor_position((x + width / 2) as f32, (y + height / 2) as f32);
            (last, sidebar_frame, arrows)
        };
        entry::watching_mouse(host, MouseButton::Right, true);
        ensure!(
            host.owners().match_state.input.tactical_mouse().is_captured(),
            "right pan did not start"
        );
        for (down, rect) in arrows {
            let rect = sidebar_frame.rect_to_frame(rect);
            host.owners_mut()
                .match_state
                .input
                .set_cursor_position(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            for step in 1..=last {
                // Release the pan button while the first scroll arrow is
                // held. The chrome consumes it and the camera must let go.
                let release = if down && step == 1 {
                    MouseButton::Right
                } else {
                    MouseButton::Left
                };
                for (button, pressed) in [(MouseButton::Left, true), (release, false)] {
                    ensure!(
                        entry::chrome_mouse_button(host, button, pressed) == ChromeRoute::Consumed,
                        "replay sidebar did not handle the scroll arrow"
                    );
                }
                if release == MouseButton::Right {
                    let owners = host.owners_mut();
                    let mouse = owners.match_state.input.tactical_mouse_mut();
                    ensure!(
                        !mouse.is_captured() && !mouse.right_held(),
                        "replay camera kept a released pan"
                    );
                    mouse.record_viewer_button(MouseButton::Left, false);
                }
                let view = current_sidebar_view(host.owners().match_state.match_presentation)
                    .context("replay sidebar after scrolling")?;
                let expected = if down { step } else { last - step };
                ensure!(
                    view.scroll_rows == expected,
                    "replay scroll arrow skipped a player row"
                );
            }
        }
        // The pointer is over the sidebar, where a vertical wheel event
        // moves one player even when its delta spans several lines.
        let mut owners = host.owners_mut();
        let zoom = owners.match_state.input.zoom_target();
        for (lines, expected) in [(-3.0, 1), (0.0, 1), (1.0, 0)] {
            let frontend_view = owners
                .frontend
                .presentation_view(owners.match_state.session_mode());
            chrome_input::scroll_sidebar(
                owners.platform,
                owners.renderer,
                owners.diag,
                frontend_view,
                &mut owners.match_state.presentation_mut(),
                owners.shell_rules,
                owners.process_assets,
                owners.strings,
                owners.audio,
                owners.settings,
                chrome_input::SidebarScroll::ObserverWheel {
                    ui_lines: lines,
                    zoom_lines: lines,
                },
            );
            let view = current_sidebar_view(owners.match_state.match_presentation)
                .context("replay sidebar after using the wheel")?;
            ensure!(
                view.scroll_rows == expected,
                "replay wheel skipped a player row"
            );
            ensure!(
                owners.match_state.input.zoom_target() == zoom,
                "replay sidebar wheel zoomed the camera"
            );
        }
        Ok(last)
    }

    /// The local player's first entity (stable order) whose rules type
    /// matches.
    fn local_entity(
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        wanted: impl Fn(&crate::rules::object_type::ObjectType) -> bool,
    ) -> Option<u64> {
        let owner =
            crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)?;
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        let rules = rules?;
        sim.entities()
            .values_sorted()
            .filter(|entity| sim.interner().resolve(entity.owner()) == owner)
            .find(|entity| {
                sim.interner()
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(&wanted)
            })
            .map(|entity| entity.stable_id())
    }

    /// Deploy the MCV, then sell the Construction Yard it becomes: with Short
    /// Game on the house has no base left and loses. The score page follows
    /// through the production exit cascade.
    fn lose_the_game(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendMut<'_>,
        match_state: &mut ShellMatchMut<'_>,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        _strings: &Strings,
        sounds: &mut UiSounds,
        settings: &RetailOptionsProfile,
        frame: u32,
    ) -> Result<()> {
        if matches!(frontend.chrome.screen(), GameScreen::MissionResult { .. }) {
            ensure!(
                crate::app::shell_main_menu::score_shell_active(
                    shell_art,
                    frontend.chrome,
                    frontend.scores,
                ),
                "the defeat reached a result screen without the score page"
            );
            let page = frontend.scores.score_page().context("score page missing")?;
            let rows: Vec<Value> = page
                .model
                .rows
                .iter()
                .map(|row| {
                    json!({"name": row.name, "rgb": row.rgb, "kills": row.kills,
                        "losses": row.losses, "built": row.built, "score": row.score})
                })
                .collect();
            self.route.push(
                json!({"dialog": 0x108, "frame": frame, "action": "score page",
                "title_key": page.model.title_key, "game": page.model.game_number,
                "seconds": page.model.elapsed_seconds, "side": page.model.side, "rows": rows}),
            );
            self.phase = Phase::Scoring;
            return Ok(());
        }
        let owner =
            crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)
                .context("no local owner in the game")?;
        if !self.deploy_sent {
            let mcv = Self::local_entity(
                &match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                |object| object.deploys_into.is_some(),
            )
            .context("the local player has no MCV")?;
            match_state.schedule_command(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                sounds,
                settings,
                &owner,
                crate::sim::command::Command::DeployMcv { entity_id: mcv },
            );
            self.route.push(json!({"screen": "in game", "frame": frame,
                "action": "deploy MCV", "entity": mcv}));
            self.deploy_sent = true;
        } else if !self.sell_sent
            && let Some(yard) = Self::local_entity(
                &match_state.as_view(),
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                |object| object.construction_yard,
            )
        {
            match_state.schedule_command(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                sounds,
                settings,
                &owner,
                crate::sim::command::Command::SellBuilding { entity_id: yard },
            );
            self.route.push(json!({"screen": "in game", "frame": frame,
                "action": "sell Construction Yard", "entity": yard}));
            self.sell_sent = true;
        }
        Ok(())
    }

    /// The score page shows with no slide and every reveal finished.
    fn score_settled(frontend: &ShellFrontendView<'_>) -> bool {
        frontend.chrome.first_paint_slide().is_none()
            && frontend.shell_exit.is_none()
            && frontend.chrome.page_title().is_terminal()
            && frontend.chrome.status_line().is_terminal()
            && frontend
                .scores
                .score_page()
                .is_some_and(|page| page.statics.is_terminal())
    }

    /// The route's time budget: the quit and defeat routes load and play a
    /// game.
    pub(super) fn timeout(&self) -> std::time::Duration {
        if matches!(
            self.loading,
            Some(
                LoadingTarget::AfterQuit
                    | LoadingTarget::DefeatScore
                    | LoadingTarget::DefeatContinue
                    | LoadingTarget::DefeatReplay
                    | LoadingTarget::Diplomacy
                    | LoadingTarget::DiplomacyList
                    | LoadingTarget::InGameMenu(_)
            )
        ) {
            std::time::Duration::from_secs(180)
        } else {
            std::time::Duration::from_secs(60)
        }
    }

    /// `0x6B` shows with no slide and its heading and status line revealed.
    fn chooser_settled(frontend: &ShellFrontendView<'_>) -> bool {
        frontend.skirmish_shell_state.choose_map_modal().is_some()
            && frontend.chrome.first_paint_slide().is_none()
            && frontend.shell_exit.is_none()
            && frontend.chrome.slide_active_shell() == Some(ShellSlideKind::ChooseMap)
            && frontend
                .skirmish_shell_state
                .choose_map_modal()
                .as_ref()
                .is_some_and(|modal| modal.statics.is_terminal())
    }

    /// `0x105` shows with no slide and its heading and status line revealed.
    fn random_map_settled(frontend: &ShellFrontendView<'_>) -> bool {
        frontend.chrome.first_paint_slide().is_none()
            && frontend.shell_exit.is_none()
            && frontend.chrome.slide_active_shell() == Some(ShellSlideKind::RandomMap)
            && frontend
                .skirmish_shell_state
                .random_map_setup_modal()
                .as_ref()
                .is_some_and(|setup| setup.statics.is_terminal())
    }

    /// The missing-name warning's box as a two-button question, the larger
    /// of the browsers' boxes, over the one that is open. It answers nothing
    /// and no file is written.
    fn show_browser_box(host: &mut dyn ShellCaptureHost) {
        use crate::ui::skirmish_shell::{SavedSeedPrompt, SavedSeedPromptPurpose as Purpose};
        fn question<I>() -> SavedSeedPrompt<I> {
            SavedSeedPrompt {
                purpose: Purpose::EmptyDescription,
                body: "You must enter a description!".into(),
                affirmative: "Yes".into(),
                negative: Some("No".into()),
            }
        }
        {
            let owners = host.owners_mut();
            if let Some(browser) = owners.frontend.skirmish_shell_state.saved_seed_browser_mut() {
                browser.show_prompt(question());
            } else if let Some(browser) = owners.frontend.skirmish_shell_state.setups_browser_mut() {
                browser.show_prompt(question());
            }
        }
        // The browser's input puts the box's buttons in place.
        entry::handle_skirmish_shell_mouse_move(host);
    }

    /// Press and release on the open random-map dialog at the current pointer,
    /// playing its UI sounds and applying any leave effect.
    fn press_random_map_setup(host: &mut dyn ShellCaptureHost) {
        let leave = {
            let owners = host.owners_mut();
            let mut sounds = UiSounds::default();
            crate::app::shell_random_map::handle_random_map_setup_mouse_down(
                &owners.platform.window,
                owners.renderer,
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.dialogs,
                owners.match_state.input,
                &mut sounds,
            );
            let leave = crate::app::shell_random_map::handle_random_map_setup_mouse_up(
                owners.platform,
                owners.config,
                owners.renderer,
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.frontend.scores.coop_score_page_mut(),
                owners.dialogs,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                owners.match_state.sim_runtime,
                owners.process_assets,
                owners.strings,
                owners.random,
                &mut sounds,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                owners.process_assets.audio_catalog(),
                &mut owners.audio.sfx_player,
                sounds,
            );
            leave
        };
        if let Some(leave) = leave {
            entry::apply_random_map_leave(host, leave);
        }
    }

    /// Generate Map, Save Map once the map exists, then the browser's Back
    /// (`0x686`); from then on `0x105` shows without an entry slide.
    fn seed_browser_step(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        let browsing = host
            .owners()
            .frontend
            .skirmish_shell_state
            .saved_seed_browser()
            .is_some();
        if browsing
            && self.chooser == Some(ChooserTarget::RandomMap(RandomMapTarget::SeedBrowser))
        {
            if self.browser_box && !self.pointer_rested {
                Self::show_browser_box(host);
            }
            self.pointer_rested = true;
            return Ok(());
        }
        if self.pointer_rested {
            ensure!(!browsing, "the seed browser stayed open after Back");
            ensure!(
                host.owners().frontend.chrome.first_paint_slide().is_none(),
                "closing the seed browser replayed 0x105's entry slide"
            );
            return Ok(());
        }
        let centre =
            |rect: crate::ui::skirmish_shell::RectPx| (rect.x + rect.w / 2, rect.y + rect.h / 2);
        // The covered `0x105` paints nothing, so its statics wait.
        if browsing {
            let owners = host.owners_mut();
            let back = crate::app::frontend::shell_layout::saved_seed_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.chrome.shell_route(),
                owners.frontend.skirmish_shell_state,
                crate::ui::skirmish_shell::SavedSeedMode::Save,
            )
            .back;
            Self::set_pointer(owners.match_state.input, centre(back));
            let mut sounds = UiSounds::default();
            crate::app::shell_saved_seeds::saved_seed_browser_pointer(
                owners.config.game_config(),
                owners.renderer,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                owners.match_state.sim_runtime,
                owners.process_assets,
                owners.strings,
                owners.random,
                &mut sounds,
                Some(true),
            );
            crate::app::shell_saved_seeds::saved_seed_browser_pointer(
                owners.config.game_config(),
                owners.renderer,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                owners.match_state.sim_runtime,
                owners.process_assets,
                owners.strings,
                owners.random,
                &mut sounds,
                Some(false),
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                owners.process_assets.audio_catalog(),
                &mut owners.audio.sfx_player,
                sounds,
            );
            Self::set_pointer(owners.match_state.input, self.rest_point());
            self.pointer_rested = true;
            self.route
                .push(json!({"dialog": 0x2b4, "frame": frame, "action": "Back"}));
            return Ok(());
        }
        let press = {
            let owners = host.owners();
            if !Self::random_map_settled(&owners.frontend) {
                return Ok(());
            }
            let generated = owners
                .frontend
                .skirmish_shell_state
                .random_map_setup_modal()
                .as_ref()
                .is_some_and(|setup| setup.generated && !setup.generating);
            let setup = crate::app::frontend::shell_layout::random_map_setup_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.chrome.shell_route(),
                owners.frontend.skirmish_shell_state,
            );
            if !self.generate_pressed {
                self.generate_pressed = true;
                let point = match self.window {
                    Some(_) => centre(setup.rect(0x620)),
                    None => RANDOM_MAP_GENERATE_POINT,
                };
                Some((point, "GenerateMap"))
            } else if generated && !self.save_pressed {
                self.save_pressed = true;
                Some((centre(setup.rect(0x6C3)), "SaveMap"))
            } else {
                None
            }
        };
        if let Some((point, action)) = press {
            Self::set_pointer(host.owners_mut().match_state.input, point);
            entry::handle_skirmish_shell_mouse_move(host);
            Self::press_random_map_setup(host);
            Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
            self.route
                .push(json!({"dialog": 0x105, "frame": frame, "action": action}));
            if action == "SaveMap" {
                ensure!(
                    host.owners()
                        .frontend
                        .skirmish_shell_state
                        .saved_seed_browser()
                        .is_some(),
                    "Save Map did not open the seed browser"
                );
            }
        }
        Ok(())
    }

    /// Hold `kind`'s entry slide once it reaches `target`.
    /// Generate Map, then Use Map once the map exists (Use Map starts
    /// disabled, as retail's `rmg-steady.png`). With `min_players` the
    /// route first presses the Players track's left end, as the retail
    /// helper does until the value reaches its minimum, 2 (`ej-players.png`).
    fn use_map_step(&mut self, host: &mut dyn ShellCaptureHost, frame: u32, min_players: bool) {
        let press = {
            let owners = host.owners();
            let generated = owners
                .frontend
                .skirmish_shell_state
                .random_map_setup_modal()
                .as_ref()
                .is_some_and(|setup| setup.generated && !setup.generating);
            if min_players && !self.players_set {
                self.players_set = true;
                let track = crate::ui::skirmish_shell::compute_random_map_setup_layout(
                    owners.renderer.render_width(owners.frontend.chrome.screen()),
                    owners
                        .renderer
                        .render_height(owners.frontend.chrome.screen()),
                )
                .control_rects[5];
                Some(((track.x + 3, track.y + track.h / 2), "Players 2"))
            } else if !self.generate_pressed {
                self.generate_pressed = true;
                Some((RANDOM_MAP_GENERATE_POINT, "GenerateMap"))
            } else if generated && !self.pointer_rested {
                self.pointer_rested = true;
                Some((RANDOM_MAP_USE_MAP_POINT, "UseMap"))
            } else {
                None
            }
        };
        if let Some((point, action)) = press {
            Self::set_pointer(host.owners_mut().match_state.input, point);
            entry::handle_skirmish_shell_mouse_move(host);
            Self::press_random_map_setup(host);
            Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
            self.route
                .push(json!({"dialog": 0x105, "frame": frame, "action": action}));
        }
    }

    /// AI row 2 takes Easy through its type combo's production presses: the
    /// arrow opens the list and its second row picks Easy (retail
    /// `ej-ai-open.png`, `ej-ai-easy.png`).
    fn add_second_ai(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        use crate::ui::skirmish_shell::{SkirmishAiRowType, SkirmishComboId, SkirmishComboItem};
        let id = SkirmishComboId::AiType(1);
        {
            let owners = host.owners_mut();
            let layout = crate::app::frontend::shell_layout::skirmish_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.skirmish_shell_state,
                owners.maps,
            );
            let face = crate::ui::skirmish_shell::combo_rect(
                &layout,
                owners.frontend.skirmish_shell_state,
                id,
            )
            .context("AI row 2 has no type combo")?;
            Self::set_pointer(
                owners.match_state.input,
                (
                    face.x + face.w - crate::ui::skirmish_shell::COMBO_ARROW_RESERVE_W / 2,
                    face.y + crate::ui::skirmish_shell::COMBO_FACE_H / 2,
                ),
            );
        }
        entry::handle_skirmish_shell_mouse_down(host);
        entry::handle_skirmish_shell_mouse_up(host);
        {
            let owners = host.owners_mut();
            let maps = owners.maps.catalog().shell_maps();
            let gui = owners.dialogs.gui();
            let list = gui
                .popup()
                .and_then(|node| gui.combo_drop_down(node))
                .map(|list| list.popup.content())
                .context("AI row 2's type list did not open")?;
            let row = crate::ui::skirmish_shell::combo_items(
                owners.frontend.skirmish_shell_state,
                maps,
                id,
            )
            .iter()
            .position(|item| *item == SkirmishComboItem::AiType(SkirmishAiRowType::Easy))
            .context("the AI type list has no Easy row")? as i32;
            let row_h = crate::ui::skirmish_shell::COMBO_DROPDOWN_ROW_H;
            Self::set_pointer(
                owners.match_state.input,
                (list.x + list.w / 2, list.y + row * row_h + row_h / 2),
            );
        }
        entry::handle_skirmish_shell_mouse_down(host);
        entry::handle_skirmish_shell_mouse_up(host);
        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
        {
            let owners = host.owners();
            ensure!(
                owners
                    .frontend
                    .skirmish_shell_state
                    .opponents()
                    .get(1)
                    .is_some_and(|row| row.row_type == SkirmishAiRowType::Easy),
                "AI row 2 did not take Easy"
            );
            self.selected_scene = Some(selected_scene(
                owners.shell_art,
                &owners.frontend,
                owners.maps,
            )?);
        }
        self.second_ai_added = true;
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": "AI row 2 Easy"}));
        Ok(())
    }

    /// The defeat routes need Short Game (`0x54E`), which the profile may
    /// have saved off: only then does selling the last building, with no
    /// `BaseUnit=` left, defeat the house (`HouseClass::Update`
    /// `0x004F8EBD..0x004F8F77`); otherwise the starting units keep it alive.
    /// The route checks the box through the production click.
    /// VERA's Game Options through the production press and release; the
    /// pointer then rests again.
    fn open_game_options(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        let (id, action) = match (self.setups, self.switch_layout) {
            (true, _) => (0x7102, "Setups"),
            (_, true) => (0x7107, "Switch Layout"),
            _ => (0x7101, "Game Options"),
        };
        let panel_map = {
            let owners = host.owners_mut();
            owners
                .settings
                .set_active_profile_id(crate::util::play_profiles::ADVANCED_PROFILE_ID);
            crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                owners
                    .config
                    .game_config()
                    .map(|cfg| cfg.paths.settings_dir()),
                owners.config.active_mod_profile(),
                owners.frontend.skirmish_shell_state,
                owners.settings,
            );
            let panel_map = owners.frontend.skirmish_shell_state.panel_map();
            let button = crate::app::frontend::shell_layout::skirmish_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.skirmish_shell_state,
                owners.maps,
            )
            .statics
            .get(id)
            .with_context(|| format!("0x102 has no {action}"))?;
            Self::set_pointer(
                owners.match_state.input,
                (button.x + button.w / 2, button.y + button.h / 2),
            );
            panel_map
        };
        entry::handle_skirmish_shell_mouse_down(host);
        entry::handle_skirmish_shell_mouse_up(host);
        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
        {
            let owners = host.owners();
            let shell = owners.frontend.skirmish_shell_state;
            let opened = match (self.setups, self.switch_layout) {
                (true, _) => shell.setups_browser().is_some(),
                (_, true) => shell.panel_map() != panel_map,
                _ => shell.game_options().is_some(),
            };
            ensure!(opened, "{action} did not change the page");
        }
        if self.browser_box {
            Self::show_browser_box(host);
        }
        self.game_options_opened = true;
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": action}));
        Ok(())
    }

    fn check_short_game(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        {
            let owners = host.owners_mut();
            let layout = crate::app::frontend::shell_layout::skirmish_layout(
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.frontend.skirmish_shell_state,
                owners.maps,
            );
            let rect = (layout.statics.get(0x54E)).context("0x102 has no Short Game box")?;
            let icon = crate::ui::skirmish_shell::checkbox_icon_rect(rect, layout.scale);
            Self::set_pointer(
                owners.match_state.input,
                (icon.x + icon.w / 2, icon.y + icon.h / 2),
            );
        }
        entry::handle_skirmish_shell_mouse_down(host);
        entry::handle_skirmish_shell_mouse_up(host);
        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
        {
            let owners = host.owners();
            ensure!(
                owners.frontend.skirmish_shell_state.short_game(),
                "the Short Game box did not take the click"
            );
            self.selected_scene = Some(selected_scene(
                owners.shell_art,
                &owners.frontend,
                owners.maps,
            )?);
        }
        self.route
            .push(json!({"dialog": 0x102, "frame": frame, "action": "check Short Game"}));
        Ok(())
    }

    /// Players 2, Generate Map and Use Map; once `0x105` has slid out, the
    /// hidden chooser's eject box asks while no dialog shows or slides, and
    /// the route answers it a presented frame later (`None` leaves it up).
    fn eject_step(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        answer: Option<crate::ui::skirmish_shell::ChooseMapPromptButton>,
        frame: u32,
    ) -> Result<()> {
        // Until Use Map is pressed (`pointer_rested`) and `0x105` has gone.
        let waiting_setup = !self.pointer_rested
            || host
                .owners()
                .frontend
                .skirmish_shell_state
                .random_map_setup_modal()
                .is_some();
        if waiting_setup {
            if Self::random_map_settled(&host.owners().frontend) {
                self.use_map_step(host, frame, true);
                if let Some(setup) = host
                    .owners()
                    .frontend
                    .skirmish_shell_state
                    .random_map_setup_modal()
                    .as_ref()
                {
                    ensure!(setup.options.num_players == 2, "Players did not reach 2");
                }
            }
            return Ok(());
        }
        {
            let owners = host.owners();
            let shell = owners.frontend.skirmish_shell_state;
            ensure!(
                shell
                    .choose_map_modal()
                    .as_ref()
                    .is_some_and(|modal| modal.message_box.is_some()),
                "Use Map on the two-player random map did not ask to eject AI players"
            );
            ensure!(
                shell.top_dialog().is_none()
                    && owners.frontend.chrome.first_paint_slide().is_none()
                    && owners.frontend.shell_exit.is_none(),
                "a dialog shows or slides behind the eject box"
            );
        }
        if !self.eject_seen {
            self.eject_seen = true;
            self.route.push(json!({"dialog": 0x6b, "frame": frame,
                "action": "eject box over no dialog"}));
            return Ok(());
        }
        let Some(answer) = answer else {
            return Ok(());
        };
        {
            let owners = host.owners_mut();
            let prompt = owners
                .frontend
                .skirmish_shell_state
                .choose_map_modal()
                .and_then(|modal| modal.message_box)
                .context("the eject prompt closed before it could be answered")?;
            let layout = crate::app::frontend::shell_layout::shell_box_parts_at(
                owners
                    .renderer
                    .window_chrome_size(owners.frontend.chrome.screen()),
                &prompt.shell_box(String::new(), String::new(), String::new()),
            );
            let button = match answer {
                crate::ui::skirmish_shell::ChooseMapPromptButton::Ok => layout.button(0),
                crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel => layout.button(1),
            };
            Self::set_pointer(
                owners.match_state.input,
                (button.x + button.w / 2, button.y + button.h / 2),
            );
        }
        entry::handle_choose_map_prompt_mouse_down(host);
        entry::handle_choose_map_prompt_mouse_up(host);
        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
        {
            let owners = host.owners();
            let shell = owners.frontend.skirmish_shell_state;
            match answer {
                crate::ui::skirmish_shell::ChooseMapPromptButton::Ok => ensure!(
                    shell.choose_map_modal().is_none() && owners.frontend.shell_exit.is_none(),
                    "OK on the eject box slid the hidden chooser out"
                ),
                crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel => ensure!(
                    shell.top_dialog()
                        == Some(crate::ui::skirmish_shell::SkirmishShellDialog::ChooseMap),
                    "Cancel on the eject box did not show the chooser"
                ),
            }
        }
        self.route.push(json!({"dialog": 0x6b, "frame": frame,
            "action": format!("eject box {answer:?}")}));
        self.phase = Phase::RandomMapEject;
        Ok(())
    }

    fn hold_entry(
        &mut self,
        frontend: &mut ShellFrontendMut<'_>,
        kind: ShellSlideKind,
        target: u32,
        dialog: u16,
        frame: u32,
    ) -> Result<()> {
        match entry_wave_tick(&frontend.as_view(), kind) {
            Some(tick) => {
                self.entry_seen = true;
                ensure!(
                    tick <= target,
                    "{dialog:#x} entry slide passed tick {target}"
                );
                if tick == target && !self.entry_held {
                    if let Some(wave) = frontend.chrome.first_paint_slide_mut() {
                        wave.hold_for_capture();
                    }
                    self.entry_held = true;
                    self.route.push(json!({"dialog": dialog, "frame": frame,
                        "action": "hold entry slide", "tick": tick}));
                }
            }
            None => ensure!(
                !self.entry_seen || frontend.chrome.slide_active_shell() != Some(kind),
                "{dialog:#x} entry slide ended before capture"
            ),
        }
        Ok(())
    }

    /// Called only after an ordinary production frame has been presented. Route
    /// actions run here, never between frame acquisition and shell dispatch.
    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if matches!(self.phase, Phase::Quitting | Phase::Continuing) {
            let owners = host.owners_mut();
            if *owners.frontend.chrome.screen() == GameScreen::MainMenu {
                // Back in the shell the pointer rests at the centre again.
                owners
                    .match_state
                    .input
                    .set_cursor_position(EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32);
            }
        }
        {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            self.guard(
                owners.platform,
                owners.renderer,
                owners.shell_art,
                &owners.frontend,
                owners.dialogs,
                &owners.match_state,
                rules,
                owners.settings,
            )?;
        }
        self.last_presented = Some(rendered);
        match (self.phase, rendered) {
            (Phase::MainMenu, PresentedShell::MainMenu) => {
                let ready = {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    steady_main_menu_capture_ready(
                        MainMenuCaptureSnapshot::from_state(
                            owners.platform,
                            owners.renderer,
                            owners.shell_art,
                            &owners.frontend,
                            &owners.match_state,
                            rules,
                            owners.settings,
                        )
                        .scaled_as_reference(),
                    )?
                };
                if ready {
                    self.route
                        .push(json!({"dialog": 0xe2, "frame": frame, "action": "SinglePlayer"}));
                    entry::handle_main_menu_shell_action(
                        host,
                        crate::ui::main_menu_shell::MainMenuShellAction::SinglePlayer,
                    );
                    self.phase = Phase::SinglePlayer;
                }
            }
            (Phase::SinglePlayer, PresentedShell::SinglePlayer) => {
                let settled = {
                    let owners = host.owners();
                    ensure!(
                        owners.frontend.chrome.shell_route() == ShellRoute::SinglePlayer,
                        "Single Player route changed"
                    );
                    ensure!(
                        owners
                            .frontend
                            .main_menu
                            .movie_identity()
                            .is_some_and(
                                |identity| identity.owner() == Ra2tsDialogOwner::SinglePlayer0x100
                            ),
                        "Single Player movie identity unavailable"
                    );
                    owners.frontend.chrome.first_paint_slide().is_none()
                        && owners.frontend.chrome.slide_active_shell()
                            == Some(ShellSlideKind::SinglePlayer)
                };
                if settled {
                    self.route
                        .push(json!({"dialog": 0x100, "frame": frame, "action": "Skirmish"}));
                    entry::handle_single_player_shell_action(
                        host,
                        crate::ui::single_player_shell::SinglePlayerShellAction::Skirmish,
                    );
                    self.phase = Phase::Skirmish;
                }
            }
            // The first-paint slide frames present through the generic slide
            // renderer, so they arrive as `Other`.
            (Phase::Skirmish, PresentedShell::Other | PresentedShell::Skirmish)
                if self.entry_tick.is_some() =>
            {
                let target = self.entry_tick.context("entry phase without a tick")?;
                let owners = host.owners_mut();
                match entry_wave_tick(&owners.frontend.as_view(), ShellSlideKind::Skirmish) {
                    Some(tick) => {
                        self.entry_seen = true;
                        ensure!(tick <= target, "entry slide passed tick {target}");
                        if tick == target && !self.entry_held {
                            if let Some(wave) = owners.frontend.chrome.first_paint_slide_mut() {
                                wave.hold_for_capture();
                            }
                            self.entry_held = true;
                            self.route.push(json!({"dialog": 0x102, "frame": frame,
                                "action": "hold entry slide", "tick": tick}));
                        }
                    }
                    None => ensure!(
                        !self.entry_seen,
                        "Skirmish entry slide ended before capture"
                    ),
                }
            }
            (Phase::Skirmish, PresentedShell::Skirmish) => {
                let settled = {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    self.settled(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        owners.dialogs,
                        &owners.match_state,
                        rules,
                        owners.settings,
                    )?
                };
                if settled && self.selected_scene.is_none() {
                    let owners = host.owners();
                    self.selected_scene = Some(selected_scene(
                        owners.shell_art,
                        &owners.frontend,
                        owners.maps,
                    )?);
                } else if let Some(point) = self
                    .hover
                    .filter(|_| self.selected_scene.is_some() && !self.hovered)
                {
                    host.owners_mut()
                        .match_state
                        .input
                        .set_cursor_position(point.0 as f32, point.1 as f32);
                    entry::handle_skirmish_shell_mouse_move(host);
                    self.hovered = true;
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "pointer rests", "point": [point.0, point.1]}));
                } else if self.game_options
                    && self.selected_scene.is_some()
                    && !self.game_options_opened
                {
                    self.open_game_options(host, frame)?;
                } else if self.selected_scene.is_some() && self.slide_out_tick.is_some() {
                    entry::handle_skirmish_back(host);
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Skirmish Back did not start its teardown slide"
                    );
                    self.route
                        .push(json!({"dialog": 0x102, "frame": frame, "action": "Back"}));
                    self.phase = Phase::SlideOut;
                } else if self.selected_scene.is_some()
                    && self.defeat_route()
                    && !host.owners().frontend.skirmish_shell_state.short_game()
                {
                    self.check_short_game(host, frame)?;
                } else if self.selected_scene.is_some() && self.loading.is_some() {
                    {
                        let owners = host.owners_mut();
                        let opponents = if self.loading == Some(LoadingTarget::DefeatReplay) {
                            let map = &owners.maps.catalog().shell_maps()
                                [owners.frontend.skirmish_shell_state.selected_map_idx()];
                            map.player_capacity.clamp(2, 8) as usize - 1
                        } else {
                            1
                        };
                        pin_match_setup(
                            owners.frontend.skirmish_shell_state,
                            self.side,
                            self.country,
                            opponents,
                        );
                        self.selected_scene = Some(selected_scene(
                            owners.shell_art,
                            &owners.frontend.as_view(),
                            owners.maps,
                        )?);
                        self.route.push(json!({"dialog": 0x102, "frame": frame,
                            "action": "pin match setup", "selection": self.selected_scene}));
                        // The pointer moves onto Start Game (`0x617`), whose help
                        // reaches the status line as it would before a click,
                        // then the production action runs and the pointer rests
                        // again.
                        owners
                            .match_state
                            .input
                            .set_cursor_position(START_GAME_POINT.0 as f32, START_GAME_POINT.1 as f32);
                    }
                    entry::handle_skirmish_shell_mouse_move(host);
                    let session = {
                        let owners = host.owners_mut();
                        crate::app::shell_skirmish::start_game_from_shell(
                            &owners.platform.window,
                            owners.frontend.skirmish_shell_state,
                            owners.frontend.multiplayer_shell_runtime,
                            owners.dialogs,
                            owners.maps,
                            owners.shell_rules,
                            owners.strings,
                            owners.settings,
                        )
                    };
                    if let Some(session) = session {
                        entry::apply_skirmish_leave(
                            host,
                            crate::app::shell_skirmish::SkirmishLeave::Start(session),
                        );
                    }
                    Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Start Game did not start 0x102's teardown slide"
                    );
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "StartGame", "hover": [START_GAME_POINT.0, START_GAME_POINT.1]}));
                    self.phase = Phase::Starting;
                } else if self.selected_scene.is_some()
                    && matches!(
                        self.chooser,
                        Some(ChooserTarget::RandomMap(
                            RandomMapTarget::Eject(_) | RandomMapTarget::EjectBox
                        ))
                    )
                    && !self.second_ai_added
                {
                    self.add_second_ai(host, frame)?;
                } else if self.selected_scene.is_some() && self.chooser.is_some() {
                    entry::apply_skirmish_leave(
                        host,
                        crate::app::shell_skirmish::SkirmishLeave::ChooseMap,
                    );
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Choose Map did not start 0x102's teardown slide"
                    );
                    self.route
                        .push(json!({"dialog": 0x102, "frame": frame, "action": "ChooseMap"}));
                    self.phase = Phase::Chooser;
                }
            }
            (Phase::Chooser, PresentedShell::Other | PresentedShell::Skirmish) => {
                match self.chooser {
                    Some(ChooserTarget::Entry(target)) => {
                        let owners = host.owners_mut();
                        match entry_wave_tick(&owners.frontend.as_view(), ShellSlideKind::ChooseMap)
                        {
                            Some(tick) => {
                                self.entry_seen = true;
                                ensure!(tick <= target, "0x6B entry slide passed tick {target}");
                                if tick == target && !self.entry_held {
                                    if let Some(wave) =
                                        owners.frontend.chrome.first_paint_slide_mut()
                                    {
                                        wave.hold_for_capture();
                                    }
                                    self.entry_held = true;
                                    self.route.push(json!({"dialog": 0x6b, "frame": frame,
                                        "action": "hold entry slide", "tick": tick}));
                                }
                            }
                            None => ensure!(
                                !self.entry_seen
                                    || owners.frontend.chrome.slide_active_shell()
                                        != Some(ShellSlideKind::ChooseMap),
                                "0x6B entry slide ended before capture"
                            ),
                        }
                    }
                    Some(ChooserTarget::Steady)
                        if !self.pointer_rested && {
                            let owners = host.owners();
                            owners.frontend.chrome.first_paint_slide().is_none()
                                && owners.frontend.chrome.slide_active_shell()
                                    == Some(ShellSlideKind::ChooseMap)
                        } =>
                    {
                        entry::handle_skirmish_shell_mouse_move(host);
                        self.pointer_rested = true;
                        let owners = host.owners();
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "pointer rests", "point": [
                                owners.match_state.input.cursor_x(),
                                owners.match_state.input.cursor_y()]}));
                    }
                    Some(ChooserTarget::Eject)
                        if !self.pointer_rested && Self::chooser_settled(&host.owners().frontend) =>
                    {
                        self.press_use_map_on_first_map(host, frame)?;
                        self.pointer_rested = true;
                    }
                    Some(ChooserTarget::RandomMap(_))
                        if !self.create_random_map_hovered
                            && Self::chooser_settled(&host.owners().frontend) =>
                    {
                        {
                            let owners = host.owners_mut();
                            let frontend = owners.frontend.as_view();
                            let point = self.create_random_map_point(owners.renderer, &frontend);
                            Self::set_pointer(owners.match_state.input, point);
                        }
                        entry::handle_skirmish_shell_mouse_move(host);
                        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                        self.create_random_map_hovered = true;
                    }
                    Some(ChooserTarget::RandomMap(_))
                        if Self::chooser_settled(&host.owners().frontend) =>
                    {
                        // Through the chooser's production press and release.
                        let point = {
                            let owners = host.owners();
                            self.create_random_map_point(owners.renderer, &owners.frontend)
                        };
                        click_chooser(host, point);
                        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "Create Random Map did not start 0x6B's teardown slide"
                        );
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "CreateRandomMap", "hover": [point.0, point.1]}));
                        self.phase = Phase::RandomMap;
                    }
                    Some(ChooserTarget::Return)
                        if Self::chooser_settled(&host.owners().frontend) =>
                    {
                        entry::apply_choose_map_leave(
                            host,
                            crate::app::shell_skirmish::ChooseMapLeave::Cancel,
                        );
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "Cancel did not start 0x6B's teardown slide"
                        );
                        self.route
                            .push(json!({"dialog": 0x6b, "frame": frame, "action": "Cancel"}));
                        self.phase = Phase::ChooserReturn;
                    }
                    _ => {}
                }
            }
            (Phase::RandomMap, PresentedShell::Other | PresentedShell::Skirmish) => {
                let Some(ChooserTarget::RandomMap(target)) = self.chooser else {
                    bail!("the random-map phase runs only for random-map targets");
                };
                match target {
                    RandomMapTarget::Entry(target) => {
                        let mut owners = host.owners_mut();
                        self.hold_entry(
                            &mut owners.frontend,
                            ShellSlideKind::RandomMap,
                            target,
                            0x105,
                            frame,
                        )?;
                    }
                    RandomMapTarget::Hover(point)
                        if !self.hovered && Self::random_map_settled(&host.owners().frontend) =>
                    {
                        Self::set_pointer(host.owners_mut().match_state.input, point);
                        entry::handle_skirmish_shell_mouse_move(host);
                        self.hovered = true;
                        self.route.push(json!({"dialog": 0x105, "frame": frame,
                            "action": "pointer rests", "point": [point.0, point.1]}));
                    }
                    RandomMapTarget::Tab(tab)
                        if !self.hovered && Self::random_map_settled(&host.owners().frontend) =>
                    {
                        // Use the same scaled or wide layout as the pointer handler.
                        let owners = host.owners();
                        let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
                            owners.renderer,
                            owners.frontend.chrome.screen(),
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.skirmish_shell_state,
                        );
                        let rect = layout.rect(
                            RandomMapSetupLayout::TABS
                                .get(tab)
                                .copied()
                                .ok_or_else(|| anyhow::anyhow!("no tab {tab}"))?,
                        );
                        let point = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        Self::set_pointer(host.owners_mut().match_state.input, point);
                        entry::handle_skirmish_shell_mouse_move(host);
                        Self::press_random_map_setup(host);
                        ensure!(
                            host.owners()
                                .frontend
                                .skirmish_shell_state
                                .random_map_setup_modal()
                                .is_some_and(|modal| modal.tab.index() == tab),
                            "Generate Map did not select tab {tab}"
                        );
                        let rest = self.rest_point();
                        Self::set_pointer(host.owners_mut().match_state.input, rest);
                        entry::handle_skirmish_shell_mouse_move(host);
                        self.hovered = true;
                        self.route.push(json!({"dialog": 0x105, "frame": frame,
                            "action": "press tab", "tab": tab, "point": [point.0, point.1]}));
                    }
                    RandomMapTarget::ListOpen
                        if !self.hovered && Self::random_map_settled(&host.owners().frontend) =>
                    {
                        // Open the list through the dialog's production
                        // handlers, then rest the pointer below it.
                        Self::set_pointer(
                            host.owners_mut().match_state.input,
                            RANDOM_MAP_TERRAIN_ARROW_POINT,
                        );
                        entry::handle_skirmish_shell_mouse_move(host);
                        Self::press_random_map_setup(host);
                        {
                            let owners = host.owners();
                            ensure!(
                                owners
                                    .frontend
                                    .skirmish_shell_state
                                    .random_map_setup_modal()
                                    .as_ref()
                                    .is_some_and(|setup| {
                                        crate::ui::skirmish_shell::random_map_page::view(
                                            owners.dialogs,
                                            setup,
                                        )
                                        .0
                                        .is_some()
                                    }),
                                "Terrain Type's list did not open"
                            );
                        }
                        Self::set_pointer(
                            host.owners_mut().match_state.input,
                            RANDOM_MAP_MAP_SIZE_FACE_POINT,
                        );
                        entry::handle_skirmish_shell_mouse_move(host);
                        self.hovered = true;
                        self.route.push(json!({"dialog": 0x105, "frame": frame,
                            "action": "open Terrain Type, pointer rests", "point": [
                                RANDOM_MAP_MAP_SIZE_FACE_POINT.0,
                                RANDOM_MAP_MAP_SIZE_FACE_POINT.1]}));
                    }
                    RandomMapTarget::CancelEntry(_) | RandomMapTarget::CancelSteady
                        if Self::random_map_settled(&host.owners().frontend) =>
                    {
                        // Cancel through the dialog's production handlers.
                        Self::set_pointer(
                            host.owners_mut().match_state.input,
                            RANDOM_MAP_CANCEL_POINT,
                        );
                        entry::handle_skirmish_shell_mouse_move(host);
                        Self::press_random_map_setup(host);
                        Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                        ensure!(
                            host.owners().frontend.shell_exit.is_some(),
                            "Cancel did not start 0x105's teardown slide"
                        );
                        self.route
                            .push(json!({"dialog": 0x105, "frame": frame, "action": "Cancel"}));
                        self.phase = Phase::RandomMapCancel;
                    }
                    RandomMapTarget::UseMap if Self::random_map_settled(&host.owners().frontend) => {
                        self.use_map_step(host, frame, false);
                    }
                    RandomMapTarget::SeedBrowserReturn | RandomMapTarget::SeedBrowser => {
                        self.seed_browser_step(host, frame)?
                    }
                    RandomMapTarget::Eject(answer) => {
                        self.eject_step(host, Some(answer), frame)?
                    }
                    RandomMapTarget::EjectBox => self.eject_step(host, None, frame)?,
                    _ => {}
                }
            }
            (Phase::RandomMapCancel, PresentedShell::Other | PresentedShell::Skirmish) => {
                match self.chooser {
                    Some(ChooserTarget::RandomMap(RandomMapTarget::CancelEntry(target)))
                        if host.owners().frontend.shell_exit.is_none() =>
                    {
                        let mut owners = host.owners_mut();
                        self.hold_entry(
                            &mut owners.frontend,
                            ShellSlideKind::ChooseMap,
                            target,
                            0x6b,
                            frame,
                        )?;
                    }
                    // The retail helper's pointer goes back to rest after its
                    // click; the queued move reaches the chooser once its
                    // slide has run (`rmg-cancel-b.png`).
                    Some(ChooserTarget::RandomMap(RandomMapTarget::CancelSteady))
                        if !self.pointer_rested && {
                            let owners = host.owners();
                            owners.frontend.shell_exit.is_none()
                                && owners.frontend.chrome.first_paint_slide().is_none()
                                && owners.frontend.chrome.slide_active_shell()
                                    == Some(ShellSlideKind::ChooseMap)
                        } =>
                    {
                        entry::handle_skirmish_shell_mouse_move(host);
                        self.pointer_rested = true;
                        let owners = host.owners();
                        self.route.push(json!({"dialog": 0x6b, "frame": frame,
                            "action": "pointer rests", "point": [
                                owners.match_state.input.cursor_x(),
                                owners.match_state.input.cursor_y()]}));
                    }
                    _ => {}
                }
            }
            (Phase::RandomMapEject, PresentedShell::Other | PresentedShell::Skirmish) => {
                let Some(ChooserTarget::RandomMap(RandomMapTarget::Eject(answer))) = self.chooser
                else {
                    bail!("the eject phase runs only for eject targets");
                };
                // Cancel shows the chooser, whose first paint slides it in
                // (`0x005E6B47`); OK shows `0x102` again.
                let kind = match answer {
                    crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel => {
                        ShellSlideKind::ChooseMap
                    }
                    crate::ui::skirmish_shell::ChooseMapPromptButton::Ok => {
                        ShellSlideKind::Skirmish
                    }
                };
                let rest_now = {
                    let owners = host.owners();
                    ensure!(
                        owners
                            .frontend
                            .shell_exit
                            .wave(ShellSlideKind::ChooseMap)
                            .is_none(),
                        "the chooser slid out after the eject box"
                    );
                    if entry_wave_tick(&owners.frontend, kind).is_some() {
                        self.entry_seen = true;
                    }
                    // The retail helper's pointer goes back to rest after its
                    // click; the queued move reaches the dialog once its slide has
                    // run.
                    self.entry_seen
                        && !self.answer_rested
                        && owners.frontend.chrome.first_paint_slide().is_none()
                        && owners.frontend.chrome.slide_active_shell() == Some(kind)
                };
                if rest_now {
                    entry::handle_skirmish_shell_mouse_move(host);
                    self.answer_rested = true;
                    let dialog = if kind == ShellSlideKind::ChooseMap {
                        0x6b
                    } else {
                        0x102
                    };
                    let owners = host.owners();
                    self.route.push(json!({"dialog": dialog, "frame": frame,
                        "action": "pointer rests", "point": [
                            owners.match_state.input.cursor_x(),
                            owners.match_state.input.cursor_y()]}));
                }
            }
            (Phase::Starting, _)
                if self.loading == Some(LoadingTarget::AfterQuit)
                    && *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    // The abort box's Leave through the production action
                    // (queues the EXIT event, `0x004F192C`).
                    entry::activate_abort(host, crate::ui::shell::abort::AbortButton::Leave);
                    self.route.push(json!({"screen": "in game", "frame": frame,
                        "action": "Leave", "in_game_frames": self.in_game_frames}));
                    self.phase = Phase::Quitting;
                }
            }
            (Phase::Starting, _)
                if matches!(
                    self.loading,
                    Some(LoadingTarget::Diplomacy | LoadingTarget::DiplomacyList)
                ) && *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    press_diplomacy_tab(host)?;
                    self.route.push(json!({"screen": "in game", "frame": frame,
                        "action": "Tab", "dialog": 0x73, "in_game_frames": self.in_game_frames}));
                    // Rest on row 1's name, right of its text, so the status
                    // line shows that static's help.
                    let (point, list) = {
                        let owners = host.owners_mut();
                        let shell =
                            crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
                                owners.platform,
                                owners.renderer,
                                owners.frontend.chrome.screen(),
                                owners.match_state.sim_runtime,
                                owners.match_state.match_presentation,
                                owners.match_state.menus,
                                crate::app::shell_rules::active_rules(
                                    crate::app::shell_rules::RulesSource::of(
                                        owners.frontend.chrome.shell_route(),
                                        owners.frontend.chrome.screen(),
                                    ),
                                    owners.shell_rules,
                                    owners.match_state.sim_runtime.rules(),
                                ),
                                owners.settings,
                            )
                            .context("Diplomacy has no loaded geometry")?;
                        let page = crate::ui::shell::diplomacy::diplomacy_layout(
                            shell.width,
                            shell.height,
                            shell.layout,
                            shell.button_size,
                        );
                        let name = page.names[1];
                        let point = (name.x + name.w - 8, name.y + name.h / 2);
                        Self::set_pointer(owners.match_state.input, point);
                        (point, page.played_by[1])
                    };
                    entry::handle_cursor_moved_in_game(host);
                    ensure!(
                        crate::app::input::dialog_page::hovered(
                            host.owners().match_state.match_presentation.dialog_ui()
                        ) == Some(crate::ui::shell::diplomacy::DiplomacyControl::Name(1).id()),
                        "the pointer missed row 1's name"
                    );
                    self.route
                        .push(json!({"frame": frame, "action": "pointer rests",
                        "dialog": 0x73, "point": [point.0, point.1]}));
                    if self.loading == Some(LoadingTarget::DiplomacyList) {
                        let point = super::movies::click_in_game(host, list);
                        self.route
                            .push(json!({"frame": frame, "action": "click on the list",
                            "dialog": 0x73, "point": point}));
                    }
                    self.phase = Phase::Diplomacy;
                }
            }
            (Phase::Diplomacy, _) => {
                let owners = host.owners();
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                ensure!(
                    owners.match_state.menus.in_game_menu()
                        == crate::ui::pause_menu::InGameMenuState::Diplomacy
                        && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                            owners.platform,
                            owners.renderer,
                            owners.shell_art,
                            owners.frontend.chrome.screen(),
                            owners.match_state.sim_runtime,
                            owners.match_state.match_presentation,
                            owners.match_state.menus,
                            rules,
                            owners.settings,
                        ),
                    "Diplomacy did not present with its required loaded artwork"
                );
                self.diplomacy_frames += 1;
            }
            (Phase::Starting, _)
                if matches!(self.loading, Some(LoadingTarget::InGameMenu(_)))
                    && *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    let Some(LoadingTarget::InGameMenu(target)) = self.loading else {
                        bail!("the in-game menu route runs only for menu targets");
                    };
                    // Ordinary Escape queues Options and the frame loop's
                    // next tick opens B5 (the shell-started match has no
                    // exact-step owner); for B6 the same owner then presses
                    // and releases Abort and stops once B6 presents.
                    use super::movies::abort_return::{AbortGoal, AbortReturnInput};
                    self.menu_input = Some(AbortReturnInput::begin(
                        host,
                        &mut self.route,
                        frame,
                        if target == InGameMenuTarget::AbortConfirm {
                            AbortGoal::Choose(None)
                        } else {
                            AbortGoal::Menu
                        },
                        false,
                    )?);
                    self.phase = Phase::InGameMenu;
                }
            }
            (Phase::InGameMenu, _) => self.in_game_menu_step(host, frame)?,
            (Phase::Starting, _)
                if self.defeat_route()
                    && *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                self.in_game_frames += 1;
                if self.in_game_frames == QUIT_AFTER_FRAMES {
                    self.phase = Phase::Defeating;
                }
            }
            (Phase::Defeating, _) => {
                let mut owners = host.owners_mut();
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                );
                let lost = self.lose_the_game(
                    owners.platform,
                    owners.renderer,
                    owners.diag,
                    owners.shell_art,
                    &owners.frontend,
                    &mut owners.match_state,
                    rules_source,
                    owners.shell_rules,
                    owners.strings,
                    &mut sounds,
                    owners.settings,
                    frame,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    ),
                    owners.process_assets.audio_catalog(),
                    &mut owners.audio.sfx_player,
                    sounds,
                );
                lost?
            }
            (Phase::Scoring | Phase::Quitting, PresentedShell::Score)
                if Self::score_settled(&host.owners().frontend) =>
            {
                if matches!(
                    self.loading,
                    Some(LoadingTarget::DefeatContinue | LoadingTarget::AfterQuit)
                ) {
                    // Continue through the page's production handlers.
                    host.owners_mut()
                        .match_state
                        .input
                        .set_cursor_position(720.0, 556.0);
                    entry::handle_score_shell_mouse(host, None);
                    entry::handle_score_shell_mouse(host, Some(true));
                    entry::handle_score_shell_mouse(host, Some(false));
                    host.owners_mut()
                        .match_state
                        .input
                        .set_cursor_position(EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32);
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Continue did not start the 0x108 teardown slide"
                    );
                    self.route
                        .push(json!({"dialog": 0x108, "frame": frame, "action": "Continue"}));
                    self.phase = Phase::Continuing;
                } else if self.loading == Some(LoadingTarget::DefeatReplay) {
                    use crate::ui::score_shell::WATCH_REPLAY;
                    {
                        let owners = host.owners_mut();
                        ensure!(
                            owners.frontend.replays.result().is_some(),
                            "score has no replay"
                        );
                        let layout = crate::app::frontend::shell_layout::score_layout(
                            &owners.renderer.gpu,
                            owners.shell_layout.wide(),
                        );
                        let button = layout
                            .page
                            .button_rect(WATCH_REPLAY)
                            .context("Watch Replay button")?;
                        Self::set_pointer(
                            owners.match_state.input,
                            (button.x + button.w / 2, button.y + button.h / 2),
                        );
                    }
                    for down in [None, Some(true), Some(false)] {
                        entry::handle_score_shell_mouse(host, down);
                    }
                    Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Watch Replay did not leave the score page"
                    );
                    self.route
                        .push(json!({"frame": frame, "action": "Watch Replay", "dialog": 0x108}));
                    self.phase = Phase::WatchingReplay;
                }
            }
            (Phase::WatchingReplay | Phase::WatchingHistoryReplay, _)
                if *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                let verified = {
                    let owners = host.owners();
                    if let Some(view) = owners
                        .match_state
                        .match_presentation
                        .sidebar()
                        .projection()
                        .view()
                        && view.observer.is_some()
                    {
                        ensure!(
                            view.items.is_empty() && view.added_grids.is_empty(),
                            "production icons share the replay observer sidebar"
                        );
                    }
                    let diagnostics = owners.match_state.match_diagnostics;
                    if let Some(error) = diagnostics.playback_failure() {
                        bail!("score replay playback failed: {error}");
                    }
                    let runtime = owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("replay world")?;
                    if let Some(verification) = diagnostics.playback_verification(runtime)? {
                        ensure!(verification.ticks > 0, "the scored match replayed no ticks");
                        ensure!(
                            runtime.simulation.session().replay_observer()
                                && !runtime.simulation.session().watcher()
                                && owners.match_state.control.sandbox_full_visibility()
                                && owners.match_state.match_presentation.radar().has_radar(),
                            "replay did not show the full-map observer view and minimap"
                        );
                        let observer = owners
                            .match_state
                            .match_presentation
                            .sidebar()
                            .projection()
                            .view()
                            .and_then(|view| view.observer.as_ref())
                            .context("replay observer sidebar")?;
                        ensure!(observer.len() >= 2, "replay observer sidebar omitted a player");
                        let mode = runtime.simulation.session().game_mode();
                        let visible_houses = observer.len();
                        Some((verification, mode, visible_houses))
                    } else {
                        None
                    }
                };
                if let Some((verification, mode, visible_houses)) = verified {
                    let scrolled = Self::check_replay_scroll(host)?;
                    self.route.push(json!({
                        "frame": frame,
                        "action": "verified replay",
                        "ticks": verification.ticks,
                        "checked_hashes": verification.checked_hashes,
                        "mode": format!("{mode:?}"),
                        "observer_houses": visible_houses,
                        "observer_scroll_rows": scrolled,
                    }));
                    entry::return_to_replays(host);
                    Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                    {
                        let owners = host.owners();
                        ensure!(
                            !owners.match_state.control.sandbox_full_visibility(),
                            "observer visibility leaked after replay playback"
                        );
                        ensure!(
                            !owners.frontend.replays.entries().is_empty(),
                            "replayed match missing from history"
                        );
                    }
                    self.phase = if self.phase == Phase::WatchingReplay {
                        Phase::ReplayHistory
                    } else {
                        Phase::ReplayHistoryVerified
                    };
                }
            }
            (Phase::ReplayHistory, PresentedShell::Replays)
                if host.owners().frontend.chrome.first_paint_slide().is_none() =>
            {
                let point = {
                    let owners = host.owners_mut();
                    let layout = crate::app::frontend::shell_layout::replays_layout(
                        &owners.renderer.gpu,
                        owners.shell_layout.wide(),
                    );
                    let button = layout
                        .page
                        .button_rect(crate::ui::replays_shell::WATCH)
                        .context("history Watch Replay button")?;
                    let gui = owners.dialogs.gui();
                    let root = owners
                        .dialogs
                        .root_in(crate::ui::replays_shell::DIALOG)
                        .context("history dialog")?;
                    let watch = gui
                        .find_id(root, i32::from(crate::ui::replays_shell::WATCH))
                        .context("history Watch Replay control")?;
                    ensure!(
                        gui.tree().screen_rect(watch).is_ok_and(|rect| rect == button),
                        "Watch Replay is missing its painted rect"
                    );
                    let point = (button.x + button.w / 2, button.y + button.h / 2);
                    Self::set_pointer(owners.match_state.input, point);
                    point
                };
                for down in [None, Some(true), Some(false)] {
                    entry::handle_replays_mouse(host, down);
                }
                Self::set_pointer(host.owners_mut().match_state.input, self.rest_point());
                ensure!(
                    host.owners().frontend.shell_exit.is_some(),
                    "Watch Replay at {point:?} did not leave the history page"
                );
                self.route.push(
                    json!({"frame": frame, "action": "Watch Replay from history", "point": point}),
                );
                self.phase = Phase::WatchingHistoryReplay;
            }
            (Phase::SlideOut, PresentedShell::Skirmish) => {
                let target = self
                    .slide_out_tick
                    .context("slide-out phase without a tick")?;
                let tick = host
                    .owners()
                    .frontend
                    .shell_exit
                    .wave(ShellSlideKind::Skirmish)
                    .context("Skirmish teardown ended before capture")?
                    .tick();
                ensure!(tick <= target, "teardown slide passed tick {target}");
                if tick == target {
                    entry::hold_shell_exit_for_capture(host);
                    self.route.push(json!({"dialog": 0x102, "frame": frame,
                        "action": "hold teardown slide", "tick": tick}));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Once B5 (or B6) has presented, open the target's dialog through its
    /// button, then rest the pointer at the neutral point through an ordinary
    /// move so no control keeps the hover; later frames count the settled
    /// dialog.
    fn in_game_menu_step(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        use crate::ui::main_menu_dialogs::options::{Category, LauncherButton};
        use crate::ui::shell::pause_menu::PauseMenuButton;
        let Some(LoadingTarget::InGameMenu(target)) = self.loading else {
            bail!("the in-game menu phase runs only for menu targets");
        };
        if self.menu_opened {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            ensure!(
                owners.match_state.menus.in_game_menu() == target.state()
                    && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        owners.frontend.chrome.screen(),
                        owners.match_state.sim_runtime,
                        owners.match_state.match_presentation,
                        owners.match_state.menus,
                        rules,
                        owners.settings,
                    ),
                "{target:?} did not present with its required loaded artwork"
            );
            self.menu_frames += 1;
            return Ok(());
        }
        if !self
            .menu_input
            .as_mut()
            .context("in-game menu input owner")?
            .after_present(host, &mut self.route, frame)?
        {
            return Ok(());
        }
        use super::movies::abort_return::{click_setting, current_pause_layout};
        use InGameMenuTarget as Target;
        if target != Target::AbortConfirm {
            let layout = current_pause_layout(host).context("missing pause menu layout")?;
            ensure!(
                host.owners().match_state.menus.options_page().is_none()
                    && layout.page_column().is_empty()
                    && layout.button(PauseMenuButton::CheatMenu).is_none()
                    && layout.button(PauseMenuButton::ViewerGifts).is_none()
                    && layout.internet.is_none(),
                "settings visible on the opening pause menu"
            );
            if target != Target::Menu {
                host.owners_mut()
                    .settings
                    .set_active_profile_id(crate::util::play_profiles::ADVANCED_PROFILE_ID);
                let rect = layout
                    .button(PauseMenuButton::GameControls)
                    .context("missing Game Controls")?;
                let point = super::movies::click_in_game(host, rect);
                self.route
                    .push(json!({"frame": frame, "action": "Game Controls", "point": point}));
            }
            if let Target::CheatMenu(want_open) = target {
                let layout = current_pause_layout(host).context("missing Game Controls")?;
                let rect = layout
                    .button(PauseMenuButton::CheatMenu)
                    .context("missing Cheat Panel")?;
                for open in [true, false] {
                    let point = super::movies::click_in_game(host, rect);
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == target.state()
                            && owners.match_state.menus.pause_cheat_menu() == Some(open)
                            && owners.match_state.cheat_panel.is_open() == open,
                        "Cheat Panel did not toggle in Game Controls"
                    );
                    self.route.push(json!({
                        "frame": frame, "action": "Cheat Panel", "point": point, "open": open
                    }));
                    if open == want_open {
                        break;
                    }
                }
            }
        }
        let link = match target {
            Target::Display => Some(("Display", LauncherButton::Category(Category::Display))),
            Target::Gameplay => Some(("Gameplay", LauncherButton::Category(Category::Gameplay))),
            Target::General => Some(("General", LauncherButton::Category(Category::General))),
            Target::Interface => Some(("Interface", LauncherButton::Category(Category::Interface))),
            Target::Mouse => Some(("Mouse", LauncherButton::Category(Category::Controls))),
            Target::Keyboard => Some(("Keyboard", LauncherButton::InGameKeyboard)),
            Target::Sound => Some(("Sound", LauncherButton::InGameSound)),
            _ => None,
        };
        if let Some((action, button)) = link {
            let point = click_setting(host, button)?;
            self.route
                .push(json!({"frame": frame, "action": action, "point": point}));
        }
        let expected = match target {
            Target::Controls | Target::CheatMenu(_) => Some(Category::GameControls),
            Target::Display => Some(Category::Display),
            Target::Gameplay => Some(Category::Gameplay),
            Target::General => Some(Category::General),
            Target::Interface => Some(Category::Interface),
            Target::Mouse => Some(Category::Controls),
            _ => None,
        };
        ensure!(
            host.owners()
                .match_state
                .menus
                .options_page()
                .map(|page| page.dialog.category())
                == expected,
            "unexpected settings page after navigating to {target:?}"
        );
        if let Some(category) = expected {
            let layout = current_pause_layout(host).context("missing settings layout")?;
            let menus = host.owners().match_state.menus;
            let controls = category == Category::GameControls;
            ensure!(
                layout.button(PauseMenuButton::CheatMenu).is_some()
                    == (controls && menus.pause_cheat_menu().is_some())
                    && layout.button(PauseMenuButton::ViewerGifts).is_some()
                        == (controls && menus.pause_menu_viewer_gifts()),
                "unexpected panel visibility on {target:?}"
            );
        }
        ensure!(
            host.owners().match_state.menus.in_game_menu() == target.state(),
            "{target:?} did not open through its button (Sound needs launcher audio)"
        );
        {
            let owners = host.owners_mut();
            super::movies::MoviesCapture::restore_neutral_pointer(
                &owners.renderer.gpu,
                owners.match_state.input,
            );
        }
        entry::handle_cursor_moved_in_game(host);
        {
            let owners = host.owners();
            self.route.push(json!({"frame": frame, "action": "pointer rests",
                "point": [owners.match_state.input.cursor_x(), owners.match_state.input.cursor_y()]}));
        }
        self.menu_opened = true;
        Ok(())
    }

    fn settled(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Result<bool> {
        self.guard(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            match_state,
            rules,
            settings,
        )?;
        ensure!(
            frontend.chrome.shell_route() == ShellRoute::Skirmish,
            "skirmish capture did not reach the Skirmish shell"
        );
        ensure!(
            shell_art.skirmish_chrome().is_some(),
            "skirmish chrome unavailable"
        );
        ensure!(
            frontend.main_menu.movie().is_none(),
            "prior shell movie survived skirmish entry"
        );
        Ok(frontend.chrome.first_paint_slide().is_none()
            && frontend.chrome.slide_active_shell() == Some(ShellSlideKind::Skirmish)
            && frontend.skirmish_shell_state.statics().is_terminal())
    }

    pub(super) fn ready(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
        loading: &ShellLoadingView<'_>,
        maps: &Maps,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Result<bool> {
        self.guard(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            match_state,
            rules,
            settings,
        )?;
        if let Some(target) = self.entry_tick {
            return Ok(self.entry_held
                && entry_wave_tick(frontend, ShellSlideKind::Skirmish) == Some(target));
        }
        match self.chooser {
            Some(ChooserTarget::Steady) => {
                return Ok(self.phase == Phase::Chooser
                    && self.pointer_rested
                    && Self::chooser_settled(frontend));
            }
            Some(ChooserTarget::Eject) => {
                return Ok(self.phase == Phase::Chooser
                    && self.pointer_rested
                    && frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .as_ref()
                        .is_some_and(|modal| modal.message_box.is_some()));
            }
            Some(ChooserTarget::Entry(target)) => {
                return Ok(self.phase == Phase::Chooser
                    && self.entry_held
                    && entry_wave_tick(frontend, ShellSlideKind::ChooseMap) == Some(target));
            }
            Some(ChooserTarget::RandomMap(target)) => {
                return Ok(match target {
                    RandomMapTarget::Steady => {
                        self.phase == Phase::RandomMap && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::Entry(tick) => {
                        self.phase == Phase::RandomMap
                            && self.entry_held
                            && entry_wave_tick(frontend, ShellSlideKind::RandomMap) == Some(tick)
                    }
                    RandomMapTarget::Hover(_)
                    | RandomMapTarget::ListOpen
                    | RandomMapTarget::Tab(_) => {
                        self.phase == Phase::RandomMap
                            && self.hovered
                            && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::CancelEntry(tick) => {
                        self.phase == Phase::RandomMapCancel
                            && self.entry_held
                            && entry_wave_tick(frontend, ShellSlideKind::ChooseMap) == Some(tick)
                    }
                    RandomMapTarget::UseMap => {
                        self.pointer_rested
                            && frontend.skirmish_aux.random_map_generation().is_none()
                            && frontend.skirmish_shell_state.choose_map_modal().is_none()
                            && self.last_presented == Some(PresentedShell::Skirmish)
                            && self.settled(
                                platform,
                                renderer,
                                shell_art,
                                frontend,
                                dialogs,
                                match_state,
                                rules,
                                settings,
                            )?
                    }
                    RandomMapTarget::SeedBrowser => {
                        self.phase == Phase::RandomMap
                            && self.pointer_rested
                            && frontend.skirmish_shell_state.saved_seed_browser().is_some()
                    }
                    RandomMapTarget::SeedBrowserReturn => {
                        self.phase == Phase::RandomMap
                            && self.pointer_rested
                            && frontend.skirmish_shell_state.saved_seed_browser().is_none()
                            && Self::random_map_settled(frontend)
                    }
                    RandomMapTarget::CancelSteady => {
                        self.phase == Phase::RandomMapCancel
                            && self.pointer_rested
                            && frontend
                                .skirmish_shell_state
                                .random_map_setup_modal()
                                .is_none()
                            && Self::chooser_settled(frontend)
                    }
                    RandomMapTarget::Eject(
                        crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel,
                    ) => {
                        self.phase == Phase::RandomMapEject
                            && self.answer_rested
                            && Self::chooser_settled(frontend)
                    }
                    RandomMapTarget::EjectBox => self.phase == Phase::RandomMap && self.eject_seen,
                    RandomMapTarget::Eject(
                        crate::ui::skirmish_shell::ChooseMapPromptButton::Ok,
                    ) => {
                        self.phase == Phase::RandomMapEject
                            && self.answer_rested
                            && frontend.skirmish_shell_state.choose_map_modal().is_none()
                            && self.last_presented == Some(PresentedShell::Skirmish)
                            && self.settled(
                                platform,
                                renderer,
                                shell_art,
                                frontend,
                                dialogs,
                                match_state,
                                rules,
                                settings,
                            )?
                    }
                });
            }
            Some(ChooserTarget::Return) => {
                return Ok(self.phase == Phase::ChooserReturn
                    && frontend.skirmish_shell_state.choose_map_modal().is_none()
                    && self.last_presented == Some(PresentedShell::Skirmish)
                    && self.settled(
                        platform,
                        renderer,
                        shell_art,
                        frontend,
                        dialogs,
                        match_state,
                        rules,
                        settings,
                    )?);
            }
            None => {}
        }
        if self.loading == Some(LoadingTarget::DefeatScore) {
            return Ok(self.phase == Phase::Scoring
                && self.last_presented == Some(PresentedShell::Score)
                && crate::app::shell_main_menu::score_shell_active(
                    shell_art,
                    frontend.chrome,
                    frontend.scores,
                )
                && Self::score_settled(frontend));
        }
        if self.loading == Some(LoadingTarget::DefeatContinue) {
            return Ok(self.phase == Phase::Continuing
                && *frontend.chrome.screen() == GameScreen::MainMenu
                && self.last_presented == Some(PresentedShell::Skirmish)
                && self.settled(
                    platform,
                    renderer,
                    shell_art,
                    frontend,
                    dialogs,
                    match_state,
                    rules,
                    settings,
                )?);
        }
        if self.loading == Some(LoadingTarget::DefeatReplay) {
            return Ok(self.phase == Phase::ReplayHistoryVerified
                && self.last_presented == Some(PresentedShell::Replays)
                && frontend.chrome.first_paint_slide().is_none()
                && frontend.chrome.page_title().is_terminal());
        }
        if matches!(
            self.loading,
            Some(LoadingTarget::Diplomacy | LoadingTarget::DiplomacyList)
        ) {
            return Ok(self.phase == Phase::Diplomacy && self.diplomacy_frames >= 2);
        }
        if let Some(LoadingTarget::InGameMenu(target)) = self.loading {
            // A3's heading types in once it is up.
            let revealed = target != InGameMenuTarget::Keyboard
                || frontend
                    .main_menu.keyboard_dialog()
                    .is_some_and(|dialog| dialog.title.is_terminal());
            return Ok(self.phase == Phase::InGameMenu
                && self.menu_opened
                && self.menu_frames >= IN_GAME_MENU_SETTLE_FRAMES
                && revealed);
        }
        if self.loading == Some(LoadingTarget::AfterQuit) {
            return Ok(matches!(self.phase, Phase::Quitting | Phase::Continuing)
                && *frontend.chrome.screen() == GameScreen::MainMenu
                && (match_state.input.cursor_x(), match_state.input.cursor_y())
                    == (EXPECTED_CURSOR_X as f32, EXPECTED_CURSOR_Y as f32)
                && self.last_presented == Some(PresentedShell::Skirmish)
                && self.settled(
                    platform,
                    renderer,
                    shell_art,
                    frontend,
                    dialogs,
                    match_state,
                    rules,
                    settings,
                )?);
        }
        if let Some(target) = self.loading {
            let next = match target {
                LoadingTarget::Blank => CaptureLoadingFrame::Blank,
                LoadingTarget::FirstFrame
                | LoadingTarget::AfterQuit
                | LoadingTarget::DefeatScore
                | LoadingTarget::DefeatContinue
                | LoadingTarget::DefeatReplay
                | LoadingTarget::Diplomacy
                | LoadingTarget::DiplomacyList
                | LoadingTarget::InGameMenu(_) => CaptureLoadingFrame::First,
            };
            return Ok(self.phase == Phase::Starting
                && *frontend.chrome.screen() == GameScreen::Loading
                && loading.next_native_frame() == Some(next));
        }
        if let Some(target) = self.slide_out_tick {
            return Ok(self.phase == Phase::SlideOut
                && self.last_presented == Some(PresentedShell::Skirmish)
                && frontend
                    .shell_exit
                    .wave(ShellSlideKind::Skirmish)
                    .map(|wave| wave.tick())
                    == Some(target));
        }
        if self.phase != Phase::Skirmish
            || self.last_presented != Some(PresentedShell::Skirmish)
            || self.selected_scene.is_none()
            || self.hover.is_some() != self.hovered
            || self.game_options != self.game_options_opened
        {
            return Ok(false);
        }
        if !self.settled(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            match_state,
            rules,
            settings,
        )? {
            return Ok(false);
        }
        ensure!(
            self.selected_scene.as_ref() == Some(&selected_scene(shell_art, frontend, maps)?),
            "selected skirmish state changed during capture"
        );
        Ok(true)
    }

    pub(super) fn manifest(
        &self,
        request: &ShellCaptureRequest,
        format: wgpu::TextureFormat,
        pixels: &[u8],
        frame: u32,
    ) -> Value {
        let mut manifest = json!({
            "schema_version": "vera20k.skirmish-shell-capture.v1", "checkpoint": request.checkpoint.as_str(),
            "parity_certification": "NONE", "presenter_domain": "final-swapchain-after-rgb565",
            "surface": {"width": request.width, "height": request.height, "format": format!("{format:?}"),
                "pixel_layout": "BGRA8", "row_order": "top-left", "row_stride": request.width * 4},
            "cursor": {"x": request.cursor_x, "y": request.cursor_y, "policy": "software-composited"},
            "route": self.route,
            "dialog_resource_id": match (self.chooser, self.loading) {
                (
                    Some(
                        ChooserTarget::Steady
                        | ChooserTarget::Entry(_)
                        | ChooserTarget::Eject
                        | ChooserTarget::RandomMap(
                            RandomMapTarget::CancelEntry(_)
                            | RandomMapTarget::CancelSteady
                            | RandomMapTarget::Eject(
                                crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel,
                            )
                            | RandomMapTarget::EjectBox,
                        ),
                    ),
                    _,
                ) => Some(0x6b),
                (
                    Some(ChooserTarget::RandomMap(
                        RandomMapTarget::UseMap
                        | RandomMapTarget::Eject(crate::ui::skirmish_shell::ChooseMapPromptButton::Ok),
                    )),
                    _,
                ) => Some(0x102),
                (Some(ChooserTarget::RandomMap(_)), _) => Some(0x105),
                (_, Some(_)) => None,
                _ => Some(0x102),
            },
            "capture_frame": frame,
            "selection": self.selected_scene, "reveals_completed": self.entry_tick.is_none(),
            "ordinary_skirmish_frame": true,
            "input_enrollment": "UNENROLLED; asset/profile bytes require enrollment before native comparison",
            "frame": {"path": FRAME_FILE_NAME, "byte_length": pixels.len(),
                "sha256": crate::util::sha256::sha256_hex(pixels)}
        });
        // Only loading checkpoints carry the key; the validator
        // (`tools/shell_certification/skirmish.py`) pins the others' key set.
        if let Some(target) = self.loading {
            manifest["loading_frame"] = json!(format!("{target:?}"));
        }
        manifest
    }
}

#[cfg(all(test, tests_app_shell_capture))]
mod tests {
    use super::*;

    #[test]
    fn capture_guard_rejects_each_invalid_boundary() {
        let valid = CaptureGuard {
            main_menu_screen: true,
            surface: (800, 600),
            failed: false,
            developer_shortcut: false,
            software_cursor: true,
            cursor: (400.0, 300.0),
            expected_cursor: (400.0, 300.0),
            interaction_active: false,
        };
        assert!(valid.validate().is_ok());
        for invalid in [
            CaptureGuard {
                main_menu_screen: false,
                ..valid
            },
            CaptureGuard {
                surface: (640, 480),
                ..valid
            },
            CaptureGuard {
                failed: true,
                ..valid
            },
            CaptureGuard {
                developer_shortcut: true,
                ..valid
            },
            CaptureGuard {
                software_cursor: false,
                ..valid
            },
            CaptureGuard {
                cursor: (401.0, 300.0),
                ..valid
            },
            CaptureGuard {
                cursor: (400.0, f32::NAN),
                ..valid
            },
            CaptureGuard {
                interaction_active: true,
                ..valid
            },
        ] {
            assert!(invalid.validate().is_err());
        }
    }
}

/// Press a visible destination in the left column through normal input.
pub(super) fn click_browse_row(host: &mut dyn ShellCaptureHost, id: i32) -> Result<()> {
    let rect = {
        let owners = host.owners();
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.frontend.chrome.shell_route(),
            owners.frontend.skirmish_shell_state,
        );
        let modal = owners
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .context("picker")?;
        let geometry = modal.mode_geometry(&layout);
        let row = modal
            .mode_rows()
            .iter()
            .skip(modal.mode_top_index)
            .take(geometry.visible_rows)
            .position(|mode| mode.id == id)
            .context("missing visible browser row")?;
        geometry.row(row)
    };
    click_chooser(host, (rect.x + rect.w / 2, rect.y + rect.h / 2));
    Ok(())
}

/// A press and release at `point` through the chooser's production
/// handlers; each step they return is applied at the call, as the routing
/// applies it.
pub(super) fn click_chooser(host: &mut dyn ShellCaptureHost, point: (i32, i32)) {
    let down_leave = {
        let owners = host.owners_mut();
        owners
            .match_state
            .input
            .set_cursor_position(point.0 as f32, point.1 as f32);
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            owners.frontend.network_setup_protocol.as_ref(),
        );
        let mut sounds = UiSounds::default();
        let (_, leave) = crate::app::shell_skirmish::handle_choose_map_modal_mouse_down(
            owners.platform,
            owners.config,
            owners.renderer,
            owners.shell_art,
            owners.frontend.chrome,
            owners.frontend.skirmish_shell_state,
            owners.frontend.skirmish_aux,
            owners.frontend.multiplayer_shell_runtime,
            owners.dialogs,
            owners.maps,
            owners.match_state.input,
            owners.match_state.session,
            setup_open,
            owners.strings,
            &mut sounds,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            ),
            owners.process_assets.audio_catalog(),
            &mut owners.audio.sfx_player,
            sounds,
        );
        leave
    };
    if let Some(leave) = down_leave {
        entry::apply_choose_map_leave(host, leave);
    }
    let up_leave = {
        let owners = host.owners_mut();
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            owners.frontend.network_setup_protocol.as_ref(),
        );
        let mut sounds = UiSounds::default();
        let leave = crate::app::shell_skirmish::handle_choose_map_modal_mouse_up(
            owners.platform,
            owners.config,
            owners.renderer,
            owners.frontend.chrome,
            owners.frontend.skirmish_shell_state,
            owners.frontend.skirmish_aux,
            owners.frontend.multiplayer_shell_runtime,
            owners.dialogs,
            owners.maps,
            owners.match_state.input,
            owners.match_state.session,
            setup_open,
            owners.strings,
            &mut sounds,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            ),
            owners.process_assets.audio_catalog(),
            &mut owners.audio.sfx_player,
            sounds,
        );
        leave
    };
    if let Some(leave) = up_leave {
        entry::apply_choose_map_leave(host, leave);
    }
}

/// Tab through the ordinary key edge: the binding lookup falls back to
/// Request_Diplomacy_Menu (0x0055E08A), which must open 0x73.
pub(super) fn press_diplomacy_tab(host: &mut dyn ShellCaptureHost) -> Result<()> {
    let tab = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab);
    for edge in [
        winit::event::ElementState::Pressed,
        winit::event::ElementState::Released,
    ] {
        let paused_at_event = host.owners().match_state.paused();
        entry::in_game_key_edge(
            host,
            winit::keyboard::KeyCode::Tab,
            &tab,
            &tab,
            winit::keyboard::KeyLocation::Standard,
            edge,
            false,
            None,
            paused_at_event,
        );
    }
    ensure!(
        host.owners().match_state.menus.in_game_menu()
            == crate::ui::pause_menu::InGameMenuState::Diplomacy,
        "Tab did not open the Diplomacy dialog"
    );
    Ok(())
}
