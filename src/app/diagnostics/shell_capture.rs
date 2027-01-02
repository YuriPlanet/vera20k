//! Explicit one-shot capture mode for exact shell certification.
//!
//! The capture session is app-level diagnostic state. It never enters the
//! deterministic simulation, never synthesizes OS input, and never rebuilds a
//! shell in a second renderer. It waits for the production main-menu dispatcher
//! to reach one ordinary steady frame, then records the final swapchain bytes.

use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::shell_route::ShellRoute;
use crate::util::time::{Duration, Instant};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use self::host::{
    CaptureLoadingFrame, LeaveShellThen, ShellCaptureHost, ShellFrontendMut, ShellFrontendView,
    ShellLoadingView, ShellMatchMut, ShellMatchView, ShellMoviePlayerView, entry,
};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::main_menu_shell_render::Ra2tsDialogOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition::ShellFrameWave;
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::audio::sfx::SfxPlayer;
use crate::net::live_commands::LiveCommandSession;
use crate::render::frame_readback::PendingTextureReadback;
use crate::render::gpu::GpuContext;
use crate::skirmish_modes::SkirmishGameMode;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_dialogs::options::Category;
use crate::ui::main_menu_shell::MainMenuMovieBase;
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::{RandomMapSetupLayout, SkirmishShellState};
use crate::util::config::GameConfig;

pub mod host;
mod movies;
mod score;
mod skirmish;
pub use skirmish::PresentedShell;

pub const CAPTURE_FLAG: &str = "--shell-capture";
const CHECKPOINT_MAIN_MENU_0XE2_STEADY: &str = "main-menu-0xe2-steady";
const CHECKPOINT_MAIN_MENU_0XE2_ENTRY_SEQUENCE: &str = "main-menu-0xe2-entry-sequence";
const CHECKPOINT_SKIRMISH_0X102_STEADY: &str = "skirmish-0x102-steady";
/// VERA's Game Options box, opened over the settled `0x102` by its button.
const CHECKPOINT_SKIRMISH_0X102_GAME_OPTIONS: &str = "skirmish-0x102-game-options";
const CHECKPOINT_SKIRMISH_0X102_SETUPS: &str = "skirmish-0x102-setups";
const CHECKPOINT_SKIRMISH_0X102_SETUPS_BOX: &str = "skirmish-0x102-setups-box";
const CHECKPOINT_SKIRMISH_0X102_SWITCH_LAYOUT: &str = "skirmish-0x102-switch-layout";
const CHECKPOINT_MOVIES_0X101_STEADY: &str = "movies-0x101-steady";
const CHECKPOINT_MAIN_MENU_0XE2_EXIT_CONFIRM: &str = "main-menu-0xe2-exit-confirm";
const CHECKPOINT_MOVIE_LIST_0X129_STEADY: &str = "movie-list-0x129-steady";
const CHECKPOINT_MOVIE_LIST_0X129_SELECTED: &str = "movie-list-0x129-selected";
const CHECKPOINT_MOVIE_LIST_0X129_FULL: &str = "movie-list-0x129-full";
const CHECKPOINT_MOVIE_LIST_0X129_FULL_DOWN2: &str = "movie-list-0x129-full-down2";
const CHECKPOINT_MOVIE_LIST_0X129_BACK_FIRST_FRAME: &str = "movie-list-0x129-back-first-frame";
/// Options' Keyboard page, settled, and with its category list open. Neither
/// presses a button, so no binding is written.
const CHECKPOINT_KEYBOARD_0XA3_STEADY: &str = "keyboard-0xa3-steady";
const CHECKPOINT_KEYBOARD_0XA3_LIST: &str = "keyboard-0xa3-list";
const CHECKPOINT_PROFILES: &str = "play-profiles-steady";
const CHECKPOINT_PROFILE_PICKER: &str = "play-profiles-picker";
/// VERA's Mods page (`ui::mods_shell`), settled, with what the run plays
/// selected. `--mod <folder>` before `--shell-capture` gives the run a mod.
const CHECKPOINT_MODS_STEADY: &str = "mods-steady";
/// The same after a press on a row the run does not play and on Play:
/// the restart question over the page.
const CHECKPOINT_MODS_RESTART_QUESTION: &str = "mods-restart-question";
/// Mix Mods, opened from there, with two mods added.
const CHECKPOINT_MIX_MODS: &str = "mix-mods";
/// Then Create Mix: the box that asks for its name.
const CHECKPOINT_MIX_MODS_NAME: &str = "mix-mods-name";
/// Then OK there: the Mods page with the new mix picked. It saves the mix, so
/// run it from a settings folder of its own.
const CHECKPOINT_MIX_MODS_MADE: &str = "mix-mods-made";
/// The same after a press on that row and on Delete: the question.
const CHECKPOINT_MODS_DELETE_QUESTION: &str = "mods-delete-question";
/// Then a press on the button that agrees, which deletes the mod: run it from
/// a settings folder of its own.
const CHECKPOINT_MODS_DELETED: &str = "mods-deleted";
/// Delete for a mod the run plays: what the desktop says instead. Needs a
/// run with a mod.
const CHECKPOINT_MODS_DELETE_IN_USE: &str = "mods-delete-in-use";
/// The same after a press on No mod's row and on Add Mod: its box, with
/// nothing chosen to add.
const CHECKPOINT_MODS_ADD_MOD: &str = "mods-add-mod";
/// Then a press on Make Your Own: what the box says of the new mod.
const CHECKPOINT_MODS_NEW_MOD: &str = "mods-new-mod";
const CHECKPOINT_CAMPAIGN_0X94_STEADY: &str = "campaign-0x94-steady";
const CHECKPOINT_CAMPAIGN_0X94_SLIDER_LEFT: &str = "campaign-0x94-slider-left";
const CHECKPOINT_CAMPAIGN_0X94_SLIDER_RIGHT: &str = "campaign-0x94-slider-right";
/// The difficulty slider pressed at its left end and held with the pointer
/// over Back: the slider keeps the mouse, so the status line keeps its help
/// and Back stays unlit.
const CHECKPOINT_CAMPAIGN_0X94_SLIDER_HELD: &str = "campaign-0x94-slider-held";
const CHECKPOINT_CAMPAIGN_0X94_ENTRY_PREFIX: &str = "campaign-0x94-entry-tick-";
const CHECKPOINT_CAMPAIGN_ALL1_LOADING_FIRST: &str = "campaign-all1-loading-first-frame";
const CHECKPOINT_CAMPAIGN_SOV1_LOADING_FIRST: &str = "campaign-sov1-loading-first-frame";
const CHECKPOINT_CAMPAIGN_ALL1_FIRST_LIVE: &str = "campaign-all1-first-live-frame";
/// `campaign-trigger-trace-<MAP>-tick-<N>[-push-<X>-<Y>]`: a retail mission
/// run to tick N, recording every trigger Spring. Without `-push` there is no
/// player input; with it the player's armed units attack-move toward Cell X,Y.
const CHECKPOINT_CAMPAIGN_TRIGGER_TRACE_PREFIX: &str = "campaign-trigger-trace-";
const CHECKPOINT_CAMPAIGN_SOV1_FIRST_LIVE: &str = "campaign-sov1-first-live-frame";
const CHECKPOINT_CAMPAIGN_ALL1_ABORT_RETURN: &str = "campaign-all1-abort-return";
const CHECKPOINT_CAMPAIGN_SOV1_ABORT_RETURN: &str = "campaign-sov1-abort-return";
const CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART_SHOWN: &str = "campaign-all1-abort-restart-shown";
const CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART: &str = "campaign-all1-abort-restart";
const CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_PROMPT: &str = "campaign-all1-defeat-replay-prompt";
const CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_YES: &str = "campaign-all1-defeat-replay-yes";
const CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_NO: &str = "campaign-all1-defeat-replay-no";
const CHECKPOINT_CAMPAIGN_ALL1_SAVED_VICTORY: &str = "campaign-all1-saved-victory";
const CHECKPOINT_CAMPAIGN_ALL1_SAVED_RESTART: &str = "campaign-all1-saved-restart";
const CHECKPOINT_CAMPAIGN_ALL1_MENU_REPLAY: &str = "campaign-all1-menu-replay";
const CHECKPOINT_CAMPAIGN_ALL1_CONTROLS: &str = "campaign-all1-controls";
const CHECKPOINT_CAMPAIGN_ALL1_RESTATE: &str = "campaign-all1-restate";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_LOCKED: &str = "campaign-sov1-opening-locked";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_PAN: &str = "campaign-sov1-opening-pan";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_FLASH: &str = "campaign-sov1-opening-flash";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_ARROWS: &str = "campaign-sov1-opening-arrows";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_UNLOCKED: &str = "campaign-sov1-opening-unlocked";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_RESTORE_UNLOCKED: &str =
    "campaign-sov1-opening-restore-unlocked";
const CHECKPOINT_CAMPAIGN_ALL1_OPENING_LOAD_UNLOCKED: &str = "campaign-all1-opening-load-unlocked";
const CHECKPOINT_CAMPAIGN_ALL1_OPENING_TICK_PREFIX: &str = "campaign-all1-opening-tick-";
const CHECKPOINT_CAMPAIGN_SOV1_OPENING_TICK_PREFIX: &str = "campaign-sov1-opening-tick-";
const CHECKPOINT_CAMPAIGN_BACK_RETURN: &str = "campaign-back-return";
const CHECKPOINT_LOAD_SAVED_GAME_0XB7_STEADY: &str = "load-saved-game-0xb7-steady";
const CHECKPOINT_LOAD_SAVED_GAME_0XB7_BOX: &str = "load-saved-game-0xb7-box";
const CHECKPOINT_LOAD_SAVED_GAME_0XB7_ENTRY_PREFIX: &str = "load-saved-game-0xb7-entry-tick-";
const CHECKPOINT_OPTIONS_0XD5_STEADY: &str = "options-0xd5-steady";
/// A page's column button pressed on the settled `0xD5`: that page showing.
const OPTIONS_SETTINGS_CHECKPOINTS: [(&str, Category); 10] = [
    ("options-0xd5-settings-main", Category::LauncherMain),
    ("options-0xd5-settings-enhancements", Category::Enhancements),
    ("options-0xd5-settings-experimental", Category::Experimental),
    ("options-0xd5-settings-extensions", Category::Extensions),
    ("options-0xd5-settings-display", Category::Display),
    ("options-0xd5-settings-gameplay", Category::Gameplay),
    ("options-0xd5-settings-interface", Category::Interface),
    ("options-0xd5-settings-audio", Category::Audio),
    ("options-0xd5-settings-controls", Category::Controls),
    ("options-0xd5-settings-general", Category::General),
];
const CHECKPOINT_MAIN_MENU_0XE2_NETWORK_BOUNCE: &str = "main-menu-0xe2-network-bounce";
const CHECKPOINT_WOL_0X10E_STEADY: &str = "wol-0x10e-steady";
const CHECKPOINT_WOL_0X10E_ENTRY_PREFIX: &str = "wol-0x10e-entry-tick-";
const CHECKPOINT_WOL_0X10E_HOVER_QUICK_MATCH: &str = "wol-0x10e-hover-quick-match";
const CHECKPOINT_WOL_0X10E_API_MISSING: &str = "wol-0x10e-api-missing";
const CHECKPOINT_WOL_0X10E_BACK: &str = "wol-0x10e-back";
/// Quick Match's centre at 800x600.
const WOL_QUICK_MATCH_POINT: (i32, i32) = (720, 220);
const CHECKPOINT_OPTIONS_0XD5_ENTRY_PREFIX: &str = "options-0xd5-entry-tick-";
/// `options-0xd5-hover-<control>`: the pointer rests on a control (like the
/// retail helper's hover capture) so the status line shows its help. Each
/// entry names the page its control is on; the points are at 800x600.
const OPTIONS_0XD5_HOVER_CHECKPOINTS: [(&str, Category, (i32, i32)); 3] = [
    ("options-0xd5-hover-scroll", Category::Controls, (224, 97)),
    (
        "options-0xd5-hover-tooltips",
        Category::Interface,
        (160, 226),
    ),
    ("options-0xd5-hover-music", Category::Audio, (200, 141)),
];
/// `skirmish-0x102-hover-<control>`: once `0x102` settles the pointer rests
/// on a control, as in the retail stills `sk-hover-start.png` and
/// `sk-hover-short.png`.
const SKIRMISH_0X102_HOVER_CHECKPOINTS: [(&str, (i32, i32)); 2] = [
    ("skirmish-0x102-hover-start", (720, 262)),
    ("skirmish-0x102-hover-short-game", (110, 294)),
];
/// Slider press points of the retail comparison stills.
const CAMPAIGN_SLIDER_LEFT_POINT: (i32, i32) = (190, 275);
const CAMPAIGN_SLIDER_RIGHT_POINT: (i32, i32) = (440, 275);
/// Back's centre at 800x600.
const CAMPAIGN_BACK_POINT: (i32, i32) = (722, 556);
const CHECKPOINT_CREDITS_ROLL_FRAME_PREFIX: &str = "credits-roll-frame-";
const CHECKPOINT_SNEAK_PEEK_FRAME_PREFIX: &str = "sneak-peek-frame-";
const CHECKPOINT_MAIN_MENU_0XE2_SLIDE_OUT_PREFIX: &str = "main-menu-0xe2-slide-out-tick-";
const CHECKPOINT_MOVIE_LIST_0X129_SLIDE_OUT_PREFIX: &str = "movie-list-0x129-slide-out-tick-";
const CHECKPOINT_SKIRMISH_0X102_BACK_SLIDE_OUT_PREFIX: &str = "skirmish-0x102-back-slide-out-tick-";
const CHECKPOINT_SKIRMISH_0X102_ENTRY_PREFIX: &str = "skirmish-0x102-entry-tick-";
const CHECKPOINT_SKIRMISH_0X6B_STEADY: &str = "skirmish-0x6b-steady";
const CHECKPOINT_SKIRMISH_0X6B_ENTRY_PREFIX: &str = "skirmish-0x6b-entry-tick-";
const CHECKPOINT_SKIRMISH_0X105_STEADY: &str = "skirmish-0x105-steady";
const CHECKPOINT_SKIRMISH_0X105_ENTRY_PREFIX: &str = "skirmish-0x105-entry-tick-";
/// Cancel on `0x105`, then `0x6B`'s entry slide held at one tick.
const CHECKPOINT_SKIRMISH_0X105_CANCEL_PREFIX: &str = "skirmish-0x105-cancel-tick-";
const CHECKPOINT_SKIRMISH_0X105_CANCEL_STEADY: &str = "skirmish-0x105-cancel-steady";
const CHECKPOINT_SKIRMISH_0X105_USE_MAP: &str = "skirmish-0x105-use-map";
const CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_BOX: &str = "skirmish-0x105-seed-browser-box";
const CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER: &str = "skirmish-0x105-seed-browser";
const CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_RETURN: &str = "skirmish-0x105-seed-browser-return";
/// Terrain Type's list open with the pointer below it on Map Size's face; the
/// status line keeps Terrain Type's help (`ej-list-off.png`).
const CHECKPOINT_SKIRMISH_0X105_LIST_OPEN: &str = "skirmish-0x105-list-open";
/// The selected tab stays identifiable in the capture manifest.
const SKIRMISH_0X105_TAB_CHECKPOINTS: [&str; RandomMapSetupLayout::TABS.len()] = [
    "skirmish-0x105-tab-0",
    "skirmish-0x105-tab-1",
    "skirmish-0x105-tab-2",
    "skirmish-0x105-tab-3",
    "skirmish-0x105-tab-4",
    "skirmish-0x105-tab-5",
];
/// Use Map with an AI row the random map cannot hold, then the eject box's
/// Cancel (`0x6B` settled again) or OK (`0x102` settled with the map).
const CHECKPOINT_SKIRMISH_0X105_EJECT_CANCEL: &str = "skirmish-0x105-eject-cancel";
const CHECKPOINT_SKIRMISH_0X105_EJECT_OK: &str = "skirmish-0x105-eject-ok";
/// The same route's eject box over no dialog (`ej-box.png`).
const CHECKPOINT_SKIRMISH_0X105_EJECT_BOX: &str = "skirmish-0x105-eject-box";
/// `skirmish-0x105-hover-<control>`: `0x105` settled with the pointer
/// resting on a control, as in `rmg-hover-load.png` and
/// `rmg-hover-surprise.png`.
const SKIRMISH_0X105_HOVER_CHECKPOINTS: [(&str, (i32, i32)); 2] = [
    ("skirmish-0x105-hover-load", (720, 262)),
    ("skirmish-0x105-hover-surprise", (170, 430)),
];
const CHECKPOINT_SKIRMISH_0X102_CHOOSE_MAP_RETURN: &str = "skirmish-0x102-choose-map-return";
const CHECKPOINT_SKIRMISH_START_BLANK: &str = "skirmish-start-blank";
const CHECKPOINT_SKIRMISH_LOADING_FIRST_FRAME: &str = "skirmish-loading-first-frame";
const CHECKPOINT_SKIRMISH_0X6B_EJECT_BOX: &str = "skirmish-0x6b-eject-box";
const CHECKPOINT_SKIRMISH_AFTER_QUIT: &str = "skirmish-after-quit";
const CHECKPOINT_SKIRMISH_DEFEAT_SCORE: &str = "skirmish-defeat-score";
const CHECKPOINT_SKIRMISH_DEFEAT_CONTINUE: &str = "skirmish-defeat-continue";
const CHECKPOINT_SKIRMISH_DEFEAT_REPLAY: &str = "skirmish-defeat-replay";
const CHECKPOINT_SKIRMISH_DIPLOMACY: &str = "skirmish-diplomacy";
const CHECKPOINT_SKIRMISH_DIPLOMACY_LIST: &str = "skirmish-diplomacy-list";
/// Skirmish dialogs reached through the running game's keys and buttons.
const SKIRMISH_IN_GAME_MENU_CHECKPOINTS: [(&str, skirmish::InGameMenuTarget); 12] = [
    ("skirmish-pause-menu", skirmish::InGameMenuTarget::Menu),
    ("skirmish-pause-cheats-on", skirmish::InGameMenuTarget::CheatMenu(true)),
    ("skirmish-pause-cheats-off", skirmish::InGameMenuTarget::CheatMenu(false)),
    (
        "skirmish-pause-controls",
        skirmish::InGameMenuTarget::Controls,
    ),
    // Keep the existing capture name for the Display page.
    (
        "skirmish-pause-options",
        skirmish::InGameMenuTarget::Display,
    ),
    (
        "skirmish-pause-gameplay",
        skirmish::InGameMenuTarget::Gameplay,
    ),
    (
        "skirmish-pause-general",
        skirmish::InGameMenuTarget::General,
    ),
    (
        "skirmish-pause-interface",
        skirmish::InGameMenuTarget::Interface,
    ),
    ("skirmish-pause-mouse", skirmish::InGameMenuTarget::Mouse),
    ("skirmish-pause-sound", skirmish::InGameMenuTarget::Sound),
    (
        "skirmish-pause-keyboard",
        skirmish::InGameMenuTarget::Keyboard,
    ),
    (
        "skirmish-abort-confirm",
        skirmish::InGameMenuTarget::AbortConfirm,
    ),
];
const CHECKPOINT_SCORE_0X108_STEADY: &str = "score-0x108-steady";
const CHECKPOINT_CAMPAIGN_SCORE_0X103_STEADY: &str = "campaign-score-0x103-steady";
const CHECKPOINT_CAMPAIGN_END_0XBC7_STEADY: &str = "campaign-end-0xbc7-steady";
const CHECKPOINT_CAMPAIGN_SCORE_0X103_ANIMATION_SEQUENCE: &str =
    "campaign-score-0x103-animation-sequence";
const CHECKPOINT_SCORE_0X108_ENTRY_PREFIX: &str = "score-0x108-entry-tick-";
const CHECKPOINT_SCORE_0X108_HOVER_CONTINUE: &str = "score-0x108-hover-continue";
const CHECKPOINT_SCORE_0X108_LEAVE_CONTINUE: &str = "score-0x108-leave-continue";
const CHECKPOINT_SCORE_0X108_SLIDE_OUT_PREFIX: &str = "score-0x108-slide-out-tick-";
const EXPECTED_WIDTH: u32 = 800;
const EXPECTED_HEIGHT: u32 = 600;
const EXPECTED_CURSOR_X: u32 = 400;
const EXPECTED_CURSOR_Y: u32 = 300;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(15);
const CAPTURE_FRAME_INTERVAL: Duration = Duration::from_millis(8);
const MAX_CAPTURE_FRAMES: u32 = 10_000;
const CAPTURE_SCHEMA: &str = "vera20k.shell-capture.v2";
const ENTRY_SEQUENCE_SCHEMA: &str = "vera20k.shell-entry-sequence-capture.v1";
const FRAME_FILE_NAME: &str = "frame.bgra";
const ENTRY_SEQUENCE_FRAMES_FILE_NAME: &str = "frames.bgra";
const MANIFEST_FILE_NAME: &str = "capture.json";
const FRAME_BYTE_LENGTH: u64 = EXPECTED_WIDTH as u64 * EXPECTED_HEIGHT as u64 * 4;
/// Ticks of the `0xE2` entry slide at 800x600: 9 tile rows + 9 (`0x006071E0`).
const ENTRY_SEQUENCE_FRAMES: u8 = 18;
const ENTRY_SEQUENCE_TERMINAL_TICK: u8 = ENTRY_SEQUENCE_FRAMES - 1;
const ENTRY_SEQUENCE_BYTE_LENGTH: u64 = FRAME_BYTE_LENGTH * ENTRY_SEQUENCE_FRAMES as u64;

#[derive(Debug)]
pub enum AppLaunchMode {
    Interactive,
    ShellCapture(Box<ShellCaptureRequest>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellCaptureCheckpoint {
    MainMenu0xE2Steady,
    MainMenu0xE2EntrySequence,
    Skirmish0x102Steady,
    /// VERA's Game Options box over `0x102`.
    Skirmish0x102GameOptions,
    /// VERA's Setups page, opened through its button.
    Skirmish0x102Setups,
    /// The wide page (`--wide-main-menu`) after VERA's Switch Layout.
    Skirmish0x102SwitchLayout,
    /// VERA's Setups under its missing-name box, which saves nothing.
    Skirmish0x102SetupsBox,
    MoviesPage0x101Steady,
    /// Exit Game on `0xE2`: after the teardown slide, the confirmation over
    /// the empty shell backdrop (state 6).
    MainMenu0xE2ExitConfirm,
    MovieList0x129Steady,
    MovieList0x129Selected,
    /// All 17 movies unlocked (a scrollbar is shown), optionally after two
    /// down-arrow presses.
    MovieList0x129Full,
    MovieList0x129FullDown2,
    /// Back on the movie list: the first frame after its teardown slide,
    /// which must already be the recreated `0x101`'s entry slide at tick 0.
    MovieList0x129BackFirstFrame,
    /// Main Menu -> Options -> Keyboard: `0xA3` settled.
    Keyboard0xA3Steady,
    /// Then its category list open.
    Keyboard0xA3List,
    /// The profile editor with the profile picker closed or open.
    PlayProfiles {
        picker: bool,
    },
    /// Main Menu -> Options -> Mods: VERA's Mods page settled.
    ModsSteady,
    /// The Mods page's restart question, after a row and Play.
    ModsRestartQuestion,
    /// Mix Mods with two mods added, the name asked for, and the mix made.
    MixMods,
    MixModsName,
    MixModsMade,
    /// Delete's question, its refusal for a mod in use, and its notice.
    ModsDeleteQuestion,
    ModsDeleteInUse,
    ModsDeleted,
    /// Add Mod's box over the Mods page.
    ModsAddMod,
    /// The new mod's box, after Add Mod and Make Your Own.
    ModsNewMod,
    /// Main Menu -> Options -> Mods -> Get Mods.
    GetMods(movies::GetModsTarget),
    /// Single Player -> New Campaign: campaign selection `0x94` settled.
    Campaign0x94Steady,
    /// The same after a press on the difficulty slider's left or right end.
    Campaign0x94SliderLeft,
    Campaign0x94SliderRight,
    /// A press on the slider held with the pointer over Back.
    Campaign0x94SliderHeld,
    /// Its entry slide held at one tick (`campaign-0x94-entry-tick-<N>`).
    Campaign0x94Entry(u32),
    /// Real emblem press/release through the menu route, then the first
    /// native loading frame. Intro/Brief is skipped by ordinary Escape release.
    CampaignLoadingFirst(crate::ui::campaign_shell::CampaignSide),
    /// The same route's first rendered InGame frame, with simulation frozen
    /// at tick zero. Authored opening triggers (#1308) are not certified.
    CampaignFirstLive(crate::ui::campaign_shell::CampaignSide),
    CampaignCatalogFirstLive(usize),
    CampaignInitialSaved(crate::ui::campaign_shell::CampaignSide),
    CampaignExplicitFirstLive(&'static str),
    /// First installed campaign, then physical Escape/B5 Abort/B6 Leave and
    /// ordinary queued EXIT/audio teardown, read back on the settled main menu.
    CampaignAbortReturn(crate::ui::campaign_shell::CampaignSide),
    /// First installed ALL01, then B6 with Restart, B6 Restart into the
    /// restarted mission, or a forced loss to its `TXT_TO_REPLAY` box (and Yes).
    CampaignRestart(movies::RestartTarget),
    /// An authored campaign opening (SOV01, or ALL01 for the in-lock load),
    /// through the normal loader and exact production sim/app steps. These
    /// receipts are integration observations.
    CampaignOpening(movies::OpeningTarget),
    /// Ordinary Back from campaign selection to the recreated Single Player.
    CampaignBackReturn,
    /// Single Player -> Load Saved Game: `0xB7` settled. Needs a readable
    /// save in the saves directory.
    LoadSavedGame0xB7Steady,
    /// The same page under a message box, which loads nothing.
    LoadSavedGame0xB7Box,
    /// Load a skirmish save after an aborted match and check both sidebar dialogs.
    LoadSavedGameSidebarButtons,
    /// Its entry slide held at one tick
    /// (`load-saved-game-0xb7-entry-tick-<N>`).
    LoadSavedGame0xB7Entry(u32),
    /// Main Menu -> Options: `0xD5` settled.
    Options0xD5Steady,
    /// Then a page's column button: that page showing.
    OptionsSettings(Category),
    Lan(movies::LanTarget),
    Wol(movies::WolTarget),
    /// Network on `0xE2`: after its teardown slide and a new `0xE2`'s entry
    /// slide, the settled main menu.
    MainMenu0xE2NetworkBounce,
    /// Main Menu -> Internet: `0x10E` settled.
    Wol0x10ESteady,
    /// Its entry slide held at one tick (`wol-0x10e-entry-tick-<N>`).
    Wol0x10EEntry(u32),
    /// Settled with the pointer on Quick Match.
    Wol0x10EHoverQuickMatch,
    /// My Information pressed: the `TXT_APIMISSING` box `0xD0`.
    Wol0x10EApiMissing,
    /// Main Menu pressed: the new `0xE2` settled.
    Wol0x10EBack,
    /// Its entry slide held at one tick (`options-0xd5-entry-tick-<N>`).
    Options0xD5Entry(u32),
    /// Settled with the pointer resting on a control
    /// (`OPTIONS_0XD5_HOVER_CHECKPOINTS` index).
    Options0xD5Hover(usize),
    /// Show_Credits pinned at one roll frame (`credits-roll-frame-<N>`).
    CreditsRollFrame(u64),
    /// Sneak Peeks Play_Movie pinned at one video frame (`sneak-peek-frame-<N>`).
    SneakPeekFrame(usize),
    /// Exit Game on `0xE2`, its teardown slide held at one tick
    /// (`main-menu-0xe2-slide-out-tick-<N>`).
    MainMenu0xE2SlideOut(u32),
    /// Back on the movie list, its teardown slide held at one tick
    /// (`movie-list-0x129-slide-out-tick-<N>`).
    MovieList0x129SlideOut(u32),
    /// Back on Skirmish, its teardown slide held at one tick
    /// (`skirmish-0x102-back-slide-out-tick-<N>`).
    Skirmish0x102BackSlideOut(u32),
    /// Skirmish opened from Single Player, its entry slide held at one tick
    /// (`skirmish-0x102-entry-tick-<N>`).
    Skirmish0x102Entry(u32),
    /// Skirmish settled with the pointer resting on a control
    /// (`SKIRMISH_0X102_HOVER_CHECKPOINTS` index).
    Skirmish0x102Hover(usize),
    /// Choose Map's Create Random Map: `0x105` settled.
    Skirmish0x105Steady,
    /// `0x105`'s entry slide held at one tick.
    Skirmish0x105Entry(u32),
    /// `0x105` settled with the pointer resting on a control
    /// (`SKIRMISH_0X105_HOVER_CHECKPOINTS` index).
    Skirmish0x105Hover(usize),
    /// Cancel on `0x105`: `0x6B`'s entry slide held at one tick.
    Skirmish0x105CancelEntry(u32),
    /// Cancel on `0x105`: `0x6B` settled again.
    Skirmish0x105CancelSteady,
    /// Use Map on `0x105`: the map generates and `0x102` settles with it.
    Skirmish0x105UseMap,
    /// Save Map on `0x105` opens the seed browser over it; the browser's
    /// Back uncovers `0x105`, which settles without an entry slide.
    Skirmish0x105SeedBrowserReturn,
    /// The same route's seed browser, still open.
    Skirmish0x105SeedBrowser,
    /// The same browser under its missing-name box, which saves nothing.
    Skirmish0x105SeedBrowserBox,
    /// Terrain Type's list open on `0x105`, the pointer resting on a row.
    Skirmish0x105ListOpen,
    /// VERA's tab (from 0) pressed, `0x105` settled.
    Skirmish0x105Tab(usize),
    /// Use Map on `0x105` asks to eject AI players; the answer's dialog
    /// settles (`CHECKPOINT_SKIRMISH_0X105_EJECT_*`).
    Skirmish0x105Eject(crate::ui::skirmish_shell::ChooseMapPromptButton),
    /// The same route's eject box, unanswered.
    Skirmish0x105EjectBox,
    /// Choose Map `0x6B` settled after Skirmish's Choose Map.
    Skirmish0x6BSteady,
    /// Choose Map `0x6B`'s entry slide held at one tick
    /// (`skirmish-0x6b-entry-tick-<N>`).
    Skirmish0x6BEntry(u32),
    /// Cancel on `0x6B`, then `0x102` settled after its new entry slide.
    Skirmish0x102ChooseMapReturn,
    /// Start Game on `0x102`: the black frame before the loading screen.
    SkirmishStartBlank,
    /// Start Game on `0x102`: the loading screen's first frame. The map load
    /// then runs to the end before the process exits.
    SkirmishLoadingFirstFrame,
    /// Use Map on `0x6B`'s first map with AI rows that do not fit: the eject
    /// box over the empty backdrop.
    Skirmish0x6BEjectBox,
    /// Start Game, a short game, Leave through the in-game abort: the new
    /// `0x102` the shell resumes on, settled.
    SkirmishAfterQuit,
    /// Start Game, deploy the MCV and sell the Construction Yard (Short
    /// Game): the score page after the real defeat, settled.
    SkirmishDefeatScore,
    /// The same, then Continue: the new `0x102`, settled.
    SkirmishDefeatContinue,
    SkirmishDefeatReplay,
    SkirmishDiplomacy,
    /// The same, with its list of who plays the player's own base open.
    SkirmishDiplomacyList,
    /// An in-game menu dialog over a running skirmish
    /// ([`SKIRMISH_IN_GAME_MENU_CHECKPOINTS`]).
    SkirmishInGameMenu(skirmish::InGameMenuTarget),
    /// The score dialog `0x108` with the retail comparison game's values,
    /// settled.
    Score0x108Steady,
    /// Its entry slide held at one tick (`score-0x108-entry-tick-<N>`).
    Score0x108Entry(u32),
    /// Settled with the pointer on Continue.
    Score0x108HoverContinue,
    /// The pointer moved from Continue onto the bare art.
    Score0x108LeaveContinue,
    /// Continue pressed, its teardown slide held at one tick
    /// (`score-0x108-slide-out-tick-<N>`).
    Score0x108SlideOut(u32),
    /// Synthetic, settled rendering of the production campaign victory page
    /// `0x103`; fixture strings do not establish native parity.
    CampaignScore0x103Steady,
    /// Synthetic, settled rendering of the co-op campaign end `0xBC7`.
    CampaignEnd0xBC7Steady,
    /// Synthetic production-renderer sequence sampling visible `0x103` art
    /// frames, then exercising Continue close/reopen lifecycle. This is not
    /// native execution or parity evidence.
    CampaignScore0x103AnimationSequence,
}

impl ShellCaptureCheckpoint {
    fn parse(value: &str) -> Result<Self> {
        if let Some(row) = value.strip_prefix("campaign-client-row-") {
            return Ok(Self::CampaignCatalogFirstLive(
                row.parse()
                    .context("campaign client row is a zero-based index")?,
            ));
        }
        if let Some((_, target)) = movies::GET_MODS_CHECKPOINTS
            .iter()
            .find(|(name, _)| *name == value)
        {
            return Ok(Self::GetMods(*target));
        }
        if let Some((_, target)) = movies::LAN_CHECKPOINTS
            .iter()
            .find(|(name, _)| *name == value)
        {
            return Ok(Self::Lan(*target));
        }
        if let Some((_, target)) = movies::WOL_CHECKPOINTS
            .iter()
            .find(|(name, _)| *name == value)
        {
            return Ok(Self::Wol(*target));
        }
        if let Some(tick) = value.strip_prefix(CHECKPOINT_CAMPAIGN_ALL1_OPENING_TICK_PREFIX) {
            let tick: u64 = tick
                .parse()
                .context("campaign opening tick is not an integer")?;
            ensure!(
                (1..=2500).contains(&tick),
                "campaign opening tick must be 1..=2500"
            );
            return Ok(Self::CampaignOpening(movies::OpeningTarget::AlliedTick(
                tick,
            )));
        }
        if let Some(tick) = value.strip_prefix(CHECKPOINT_CAMPAIGN_SOV1_OPENING_TICK_PREFIX) {
            let tick: u64 = tick
                .parse()
                .context("campaign encounter tick is not an integer")?;
            ensure!(
                (1..=10000).contains(&tick),
                "campaign encounter tick must be 1..=10000"
            );
            return Ok(Self::CampaignOpening(movies::OpeningTarget::SovietTick(
                tick,
            )));
        }
        if let Some(tick) = value.strip_prefix("campaign-sov1-navy-tick-") {
            let tick: u64 = tick
                .parse()
                .context("campaign encounter tick is not an integer")?;
            ensure!(
                (1100..=10000).contains(&tick),
                "campaign encounter tick must be 1100..=10000"
            );
            return Ok(Self::CampaignOpening(movies::OpeningTarget::SovietNavy(
                tick,
            )));
        }
        if let Some(tick) = value.strip_prefix("campaign-sov07-groups-tick-") {
            let tick: u64 = tick
                .parse()
                .context("campaign group tick is not an integer")?;
            ensure!(
                (301..=10000).contains(&tick),
                "campaign group tick must be 301..=10000"
            );
            return Ok(Self::CampaignOpening(movies::OpeningTarget::SovietGroups(
                tick,
            )));
        }
        if let Some(rest) = value.strip_prefix(CHECKPOINT_CAMPAIGN_TRIGGER_TRACE_PREFIX) {
            let (map, tick) = rest
                .split_once("-tick-")
                .context("trigger trace checkpoint is <MAP>-tick-<N>")?;
            let scenario = *movies::RETAIL_CAMPAIGN_MAPS
                .iter()
                .find(|name| name.strip_suffix(".MAP").unwrap().eq_ignore_ascii_case(map))
                .with_context(|| format!("{map:?} is not a retail campaign map"))?;
            let (tick, push) = match tick.split_once("-push-") {
                Some((tick, cell)) => {
                    let (x, y) = cell
                        .split_once('-')
                        .context("trigger trace push is -push-<X>-<Y>")?;
                    let x: u16 = x.parse().context("trigger trace push X")?;
                    let y: u16 = y.parse().context("trigger trace push Y")?;
                    (tick, Some((x, y)))
                }
                None => (tick, None),
            };
            let tick: u64 = tick
                .parse()
                .context("trigger trace tick is not an integer")?;
            ensure!(
                (1..=30000).contains(&tick),
                "trigger trace tick must be 1..=30000"
            );
            return Ok(Self::CampaignOpening(movies::OpeningTarget::TriggerTrace {
                scenario,
                tick,
                push,
            }));
        }
        if let Some(tick) = value.strip_prefix("campaign-sov02-fortresses-tick-") {
            let tick: u64 = tick
                .parse()
                .context("campaign fortress tick is not an integer")?;
            ensure!(
                (301..=10000).contains(&tick),
                "campaign fortress tick must be 301..=10000"
            );
            return Ok(Self::CampaignOpening(
                movies::OpeningTarget::SovietFortresses(tick),
            ));
        }
        if let Some(frame) = value.strip_prefix(CHECKPOINT_CREDITS_ROLL_FRAME_PREFIX) {
            let frame: u64 = frame
                .parse()
                .with_context(|| format!("credits roll frame is not an integer: {frame:?}"))?;
            ensure!(frame > 0, "credits roll frames start at 1");
            return Ok(Self::CreditsRollFrame(frame));
        }
        if let Some(frame) = value.strip_prefix(CHECKPOINT_SNEAK_PEEK_FRAME_PREFIX) {
            let frame: usize = frame
                .parse()
                .with_context(|| format!("movie frame is not an integer: {frame:?}"))?;
            return Ok(Self::SneakPeekFrame(frame));
        }
        for (prefix, kind, checkpoint) in [
            (
                CHECKPOINT_MAIN_MENU_0XE2_SLIDE_OUT_PREFIX,
                ShellSlideKind::MainMenu,
                Self::MainMenu0xE2SlideOut as fn(u32) -> Self,
            ),
            (
                CHECKPOINT_MOVIE_LIST_0X129_SLIDE_OUT_PREFIX,
                ShellSlideKind::MovieList,
                Self::MovieList0x129SlideOut,
            ),
            (
                CHECKPOINT_SKIRMISH_0X102_BACK_SLIDE_OUT_PREFIX,
                ShellSlideKind::Skirmish,
                Self::Skirmish0x102BackSlideOut,
            ),
            (
                CHECKPOINT_SKIRMISH_0X102_ENTRY_PREFIX,
                ShellSlideKind::Skirmish,
                Self::Skirmish0x102Entry,
            ),
            (
                CHECKPOINT_SKIRMISH_0X105_ENTRY_PREFIX,
                ShellSlideKind::RandomMap,
                Self::Skirmish0x105Entry,
            ),
            (
                CHECKPOINT_SKIRMISH_0X105_CANCEL_PREFIX,
                ShellSlideKind::ChooseMap,
                Self::Skirmish0x105CancelEntry,
            ),
            (
                CHECKPOINT_SKIRMISH_0X6B_ENTRY_PREFIX,
                ShellSlideKind::ChooseMap,
                Self::Skirmish0x6BEntry,
            ),
            (
                CHECKPOINT_CAMPAIGN_0X94_ENTRY_PREFIX,
                ShellSlideKind::Campaign,
                Self::Campaign0x94Entry,
            ),
            (
                CHECKPOINT_LOAD_SAVED_GAME_0XB7_ENTRY_PREFIX,
                ShellSlideKind::LoadSavedGame,
                Self::LoadSavedGame0xB7Entry,
            ),
            (
                CHECKPOINT_OPTIONS_0XD5_ENTRY_PREFIX,
                ShellSlideKind::Options,
                Self::Options0xD5Entry,
            ),
            (
                CHECKPOINT_WOL_0X10E_ENTRY_PREFIX,
                ShellSlideKind::WolWelcome,
                Self::Wol0x10EEntry,
            ),
            (
                CHECKPOINT_SCORE_0X108_ENTRY_PREFIX,
                ShellSlideKind::Score,
                Self::Score0x108Entry,
            ),
            (
                CHECKPOINT_SCORE_0X108_SLIDE_OUT_PREFIX,
                ShellSlideKind::Score,
                Self::Score0x108SlideOut,
            ),
        ] {
            let Some(tick) = value.strip_prefix(prefix) else {
                continue;
            };
            let tick: u32 = tick
                .parse()
                .with_context(|| format!("slide tick is not an integer: {tick:?}"))?;
            // The slide shows ticks 0 up to its loop bound, exclusive: the
            // panel's tile rows + 9 at the capture's 800x600.
            let rows = crate::ui::shell::geom::right_panel_rects(
                EXPECTED_WIDTH as i32,
                EXPECTED_HEIGHT as i32,
            )
            .tile_count as u32;
            let last = kind.column(rows, None).total_ticks() - 1;
            ensure!(tick <= last, "{value}: the slide shows ticks 0..={last}");
            return Ok(checkpoint(tick));
        }
        match value {
            CHECKPOINT_MAIN_MENU_0XE2_STEADY => Ok(Self::MainMenu0xE2Steady),
            CHECKPOINT_MAIN_MENU_0XE2_ENTRY_SEQUENCE => Ok(Self::MainMenu0xE2EntrySequence),
            CHECKPOINT_SKIRMISH_0X102_STEADY => Ok(Self::Skirmish0x102Steady),
            CHECKPOINT_SKIRMISH_0X102_GAME_OPTIONS => Ok(Self::Skirmish0x102GameOptions),
            CHECKPOINT_SKIRMISH_0X102_SETUPS => Ok(Self::Skirmish0x102Setups),
            CHECKPOINT_SKIRMISH_0X102_SWITCH_LAYOUT => Ok(Self::Skirmish0x102SwitchLayout),
            CHECKPOINT_SKIRMISH_0X102_SETUPS_BOX => Ok(Self::Skirmish0x102SetupsBox),
            CHECKPOINT_SKIRMISH_0X6B_STEADY => Ok(Self::Skirmish0x6BSteady),
            CHECKPOINT_SKIRMISH_0X105_STEADY => Ok(Self::Skirmish0x105Steady),
            CHECKPOINT_SKIRMISH_0X105_CANCEL_STEADY => Ok(Self::Skirmish0x105CancelSteady),
            CHECKPOINT_SKIRMISH_0X105_USE_MAP => Ok(Self::Skirmish0x105UseMap),
            CHECKPOINT_SKIRMISH_0X105_LIST_OPEN => Ok(Self::Skirmish0x105ListOpen),
            CHECKPOINT_SKIRMISH_0X105_EJECT_BOX => Ok(Self::Skirmish0x105EjectBox),
            CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER => Ok(Self::Skirmish0x105SeedBrowser),
            CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_BOX => Ok(Self::Skirmish0x105SeedBrowserBox),
            CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_RETURN => {
                Ok(Self::Skirmish0x105SeedBrowserReturn)
            }
            CHECKPOINT_SKIRMISH_0X105_EJECT_CANCEL => Ok(Self::Skirmish0x105Eject(
                crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel,
            )),
            CHECKPOINT_SKIRMISH_0X105_EJECT_OK => Ok(Self::Skirmish0x105Eject(
                crate::ui::skirmish_shell::ChooseMapPromptButton::Ok,
            )),
            CHECKPOINT_SKIRMISH_0X102_CHOOSE_MAP_RETURN => Ok(Self::Skirmish0x102ChooseMapReturn),
            CHECKPOINT_SKIRMISH_START_BLANK => Ok(Self::SkirmishStartBlank),
            CHECKPOINT_SKIRMISH_LOADING_FIRST_FRAME => Ok(Self::SkirmishLoadingFirstFrame),
            CHECKPOINT_SKIRMISH_0X6B_EJECT_BOX => Ok(Self::Skirmish0x6BEjectBox),
            CHECKPOINT_SKIRMISH_AFTER_QUIT => Ok(Self::SkirmishAfterQuit),
            CHECKPOINT_SKIRMISH_DEFEAT_SCORE => Ok(Self::SkirmishDefeatScore),
            CHECKPOINT_SKIRMISH_DEFEAT_CONTINUE => Ok(Self::SkirmishDefeatContinue),
            CHECKPOINT_SKIRMISH_DEFEAT_REPLAY => Ok(Self::SkirmishDefeatReplay),
            CHECKPOINT_SKIRMISH_DIPLOMACY => Ok(Self::SkirmishDiplomacy),
            CHECKPOINT_SKIRMISH_DIPLOMACY_LIST => Ok(Self::SkirmishDiplomacyList),
            CHECKPOINT_SCORE_0X108_STEADY => Ok(Self::Score0x108Steady),
            CHECKPOINT_CAMPAIGN_SCORE_0X103_STEADY => Ok(Self::CampaignScore0x103Steady),
            CHECKPOINT_CAMPAIGN_END_0XBC7_STEADY => Ok(Self::CampaignEnd0xBC7Steady),
            CHECKPOINT_CAMPAIGN_SCORE_0X103_ANIMATION_SEQUENCE => {
                Ok(Self::CampaignScore0x103AnimationSequence)
            }
            CHECKPOINT_SCORE_0X108_HOVER_CONTINUE => Ok(Self::Score0x108HoverContinue),
            CHECKPOINT_SCORE_0X108_LEAVE_CONTINUE => Ok(Self::Score0x108LeaveContinue),
            CHECKPOINT_MOVIES_0X101_STEADY => Ok(Self::MoviesPage0x101Steady),
            CHECKPOINT_MAIN_MENU_0XE2_EXIT_CONFIRM => Ok(Self::MainMenu0xE2ExitConfirm),
            CHECKPOINT_MOVIE_LIST_0X129_STEADY => Ok(Self::MovieList0x129Steady),
            CHECKPOINT_MOVIE_LIST_0X129_SELECTED => Ok(Self::MovieList0x129Selected),
            CHECKPOINT_MOVIE_LIST_0X129_FULL => Ok(Self::MovieList0x129Full),
            CHECKPOINT_MOVIE_LIST_0X129_FULL_DOWN2 => Ok(Self::MovieList0x129FullDown2),
            CHECKPOINT_MOVIE_LIST_0X129_BACK_FIRST_FRAME => Ok(Self::MovieList0x129BackFirstFrame),
            CHECKPOINT_KEYBOARD_0XA3_STEADY => Ok(Self::Keyboard0xA3Steady),
            CHECKPOINT_KEYBOARD_0XA3_LIST => Ok(Self::Keyboard0xA3List),
            CHECKPOINT_PROFILES => Ok(Self::PlayProfiles { picker: false }),
            CHECKPOINT_PROFILE_PICKER => Ok(Self::PlayProfiles { picker: true }),
            CHECKPOINT_MODS_STEADY => Ok(Self::ModsSteady),
            CHECKPOINT_MODS_RESTART_QUESTION => Ok(Self::ModsRestartQuestion),
            CHECKPOINT_MIX_MODS => Ok(Self::MixMods),
            CHECKPOINT_MIX_MODS_NAME => Ok(Self::MixModsName),
            CHECKPOINT_MIX_MODS_MADE => Ok(Self::MixModsMade),
            CHECKPOINT_MODS_DELETE_QUESTION => Ok(Self::ModsDeleteQuestion),
            CHECKPOINT_MODS_DELETE_IN_USE => Ok(Self::ModsDeleteInUse),
            CHECKPOINT_MODS_DELETED => Ok(Self::ModsDeleted),
            CHECKPOINT_MODS_ADD_MOD => Ok(Self::ModsAddMod),
            CHECKPOINT_MODS_NEW_MOD => Ok(Self::ModsNewMod),
            CHECKPOINT_CAMPAIGN_0X94_STEADY => Ok(Self::Campaign0x94Steady),
            CHECKPOINT_CAMPAIGN_0X94_SLIDER_LEFT => Ok(Self::Campaign0x94SliderLeft),
            CHECKPOINT_CAMPAIGN_0X94_SLIDER_RIGHT => Ok(Self::Campaign0x94SliderRight),
            CHECKPOINT_CAMPAIGN_0X94_SLIDER_HELD => Ok(Self::Campaign0x94SliderHeld),
            CHECKPOINT_CAMPAIGN_ALL1_LOADING_FIRST => Ok(Self::CampaignLoadingFirst(
                crate::ui::campaign_shell::CampaignSide::Allied,
            )),
            CHECKPOINT_CAMPAIGN_SOV1_LOADING_FIRST => Ok(Self::CampaignLoadingFirst(
                crate::ui::campaign_shell::CampaignSide::Soviet,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_FIRST_LIVE => Ok(Self::CampaignFirstLive(
                crate::ui::campaign_shell::CampaignSide::Allied,
            )),
            CHECKPOINT_CAMPAIGN_SOV1_FIRST_LIVE => Ok(Self::CampaignFirstLive(
                crate::ui::campaign_shell::CampaignSide::Soviet,
            )),
            "campaign-sov02-objective-expiry" => Ok(Self::CampaignRestart(
                movies::RestartTarget::ObjectiveExpiry,
            )),
            "campaign-all1-defeat-replay-enter" => Ok(Self::CampaignRestart(
                movies::RestartTarget::DefeatReturnedEnter,
            )),
            "campaign-all1-defeat-replay-numpad-enter" => Ok(Self::CampaignRestart(
                movies::RestartTarget::DefeatReturnedNumpadEnter,
            )),
            "campaign-all1-defeat-replay-escape" => Ok(Self::CampaignRestart(
                movies::RestartTarget::DefeatReturnedEscape,
            )),
            "campaign-all1-defeat-replay-repeated-enter" => Ok(Self::CampaignRestart(
                movies::RestartTarget::DefeatReturnedRepeatedEnter,
            )),
            "campaign-sov05-first-live-frame" => {
                Ok(Self::CampaignExplicitFirstLive("SOV05UMD.MAP"))
            }
            "campaign-sov07-first-live-frame" => {
                Ok(Self::CampaignExplicitFirstLive("SOV07TMD.MAP"))
            }
            "campaign-all02-first-live-frame" => {
                Ok(Self::CampaignExplicitFirstLive("ALL02UMD.MAP"))
            }
            "campaign-all1-initial-save" => Ok(Self::CampaignInitialSaved(
                crate::ui::campaign_shell::CampaignSide::Allied,
            )),
            "campaign-sov1-initial-save" => Ok(Self::CampaignInitialSaved(
                crate::ui::campaign_shell::CampaignSide::Soviet,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RETURN => Ok(Self::CampaignAbortReturn(
                crate::ui::campaign_shell::CampaignSide::Allied,
            )),
            CHECKPOINT_CAMPAIGN_SOV1_ABORT_RETURN => Ok(Self::CampaignAbortReturn(
                crate::ui::campaign_shell::CampaignSide::Soviet,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART_SHOWN => {
                Ok(Self::CampaignRestart(movies::RestartTarget::AbortShown))
            }
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART => {
                Ok(Self::CampaignRestart(movies::RestartTarget::AbortRestarted))
            }
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_PROMPT => {
                Ok(Self::CampaignRestart(movies::RestartTarget::DefeatPrompt))
            }
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_NO => {
                Ok(Self::CampaignRestart(movies::RestartTarget::DefeatReturned))
            }
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_YES => {
                Ok(Self::CampaignRestart(movies::RestartTarget::DefeatReplayed))
            }
            CHECKPOINT_CAMPAIGN_ALL1_SAVED_VICTORY => {
                Ok(Self::CampaignRestart(movies::RestartTarget::SavedVictory))
            }
            "campaign-sov6-alternate-home-victory" => Ok(Self::CampaignRestart(
                movies::RestartTarget::AlternateHomeVictory,
            )),
            "campaign-sov1-inherited-timer-victory" => Ok(Self::CampaignRestart(
                movies::RestartTarget::InheritedTimerVictory,
            )),
            "campaign-mapselect-failure-prompt" => Ok(Self::CampaignRestart(
                movies::RestartTarget::MapSelectFailurePrompt,
            )),
            "campaign-mapselect-failure-replayed" => Ok(Self::CampaignRestart(
                movies::RestartTarget::MapSelectFailureReplayed,
            )),
            "campaign-mapselect-failure-escape" => Ok(Self::CampaignRestart(
                movies::RestartTarget::MapSelectFailureEscape,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_SAVED_RESTART => Ok(Self::CampaignRestart(
                movies::RestartTarget::SavedAbortRestarted,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_MENU_REPLAY => Ok(Self::CampaignRestart(
                movies::RestartTarget::MenuDefeatReplayed,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_CONTROLS => {
                Ok(Self::CampaignRestart(movies::RestartTarget::GameControls))
            }
            CHECKPOINT_CAMPAIGN_ALL1_RESTATE => {
                Ok(Self::CampaignRestart(movies::RestartTarget::Restate))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_LOCKED => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::Locked))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_PAN => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::CameraPan))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_FLASH => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::Flash))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_ARROWS => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::Arrows))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_UNLOCKED => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::Unlocked))
            }
            "campaign-sov1-opening-realtime-unlocked" => Ok(Self::CampaignOpening(
                movies::OpeningTarget::RealtimeUnlocked,
            )),
            "campaign-sov1-opening-timer-running" => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::TimerRunning))
            }
            "campaign-sov1-opening-timer-expired" => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::TimerExpired))
            }
            "campaign-sov2-radar-alert" => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::RadarAlert))
            }
            "campaign-sov2-radar-restored" => {
                Ok(Self::CampaignOpening(movies::OpeningTarget::RadarRestored))
            }
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_RESTORE_UNLOCKED => Ok(Self::CampaignOpening(
                movies::OpeningTarget::RestoreUnlocked,
            )),
            CHECKPOINT_CAMPAIGN_ALL1_OPENING_LOAD_UNLOCKED => Ok(Self::CampaignOpening(
                movies::OpeningTarget::LoadUnlockedWhileLocked,
            )),
            CHECKPOINT_CAMPAIGN_BACK_RETURN => Ok(Self::CampaignBackReturn),
            CHECKPOINT_LOAD_SAVED_GAME_0XB7_STEADY => Ok(Self::LoadSavedGame0xB7Steady),
            CHECKPOINT_LOAD_SAVED_GAME_0XB7_BOX => Ok(Self::LoadSavedGame0xB7Box),
            "load-saved-game-sidebar-buttons" => Ok(Self::LoadSavedGameSidebarButtons),
            CHECKPOINT_OPTIONS_0XD5_STEADY => Ok(Self::Options0xD5Steady),
            CHECKPOINT_MAIN_MENU_0XE2_NETWORK_BOUNCE => Ok(Self::MainMenu0xE2NetworkBounce),
            CHECKPOINT_WOL_0X10E_STEADY => Ok(Self::Wol0x10ESteady),
            CHECKPOINT_WOL_0X10E_HOVER_QUICK_MATCH => Ok(Self::Wol0x10EHoverQuickMatch),
            CHECKPOINT_WOL_0X10E_API_MISSING => Ok(Self::Wol0x10EApiMissing),
            CHECKPOINT_WOL_0X10E_BACK => Ok(Self::Wol0x10EBack),
            _ => {
                if let Some((_, category)) = OPTIONS_SETTINGS_CHECKPOINTS
                    .iter()
                    .find(|(name, _)| *name == value)
                {
                    return Ok(Self::OptionsSettings(*category));
                }
                if let Some(index) = OPTIONS_0XD5_HOVER_CHECKPOINTS
                    .iter()
                    .position(|(name, ..)| *name == value)
                {
                    return Ok(Self::Options0xD5Hover(index));
                }
                if let Some(index) = SKIRMISH_0X102_HOVER_CHECKPOINTS
                    .iter()
                    .position(|(name, _)| *name == value)
                {
                    return Ok(Self::Skirmish0x102Hover(index));
                }
                if let Some(index) = SKIRMISH_0X105_HOVER_CHECKPOINTS
                    .iter()
                    .position(|(name, _)| *name == value)
                {
                    return Ok(Self::Skirmish0x105Hover(index));
                }
                if let Some(tab) = SKIRMISH_0X105_TAB_CHECKPOINTS
                    .iter()
                    .position(|&name| name == value)
                {
                    return Ok(Self::Skirmish0x105Tab(tab));
                }
                if let Some((_, target)) = SKIRMISH_IN_GAME_MENU_CHECKPOINTS
                    .iter()
                    .find(|(name, _)| *name == value)
                {
                    return Ok(Self::SkirmishInGameMenu(*target));
                }
                bail!("unsupported shell-capture checkpoint {value:?}")
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MainMenu0xE2Steady => CHECKPOINT_MAIN_MENU_0XE2_STEADY,
            Self::MainMenu0xE2EntrySequence => CHECKPOINT_MAIN_MENU_0XE2_ENTRY_SEQUENCE,
            Self::Skirmish0x102Steady => CHECKPOINT_SKIRMISH_0X102_STEADY,
            Self::Skirmish0x102GameOptions => CHECKPOINT_SKIRMISH_0X102_GAME_OPTIONS,
            Self::Skirmish0x102Setups => CHECKPOINT_SKIRMISH_0X102_SETUPS,
            Self::Skirmish0x102SwitchLayout => CHECKPOINT_SKIRMISH_0X102_SWITCH_LAYOUT,
            Self::Skirmish0x102SetupsBox => CHECKPOINT_SKIRMISH_0X102_SETUPS_BOX,
            Self::MoviesPage0x101Steady => CHECKPOINT_MOVIES_0X101_STEADY,
            Self::MainMenu0xE2ExitConfirm => CHECKPOINT_MAIN_MENU_0XE2_EXIT_CONFIRM,
            Self::MovieList0x129Steady => CHECKPOINT_MOVIE_LIST_0X129_STEADY,
            Self::MovieList0x129Selected => CHECKPOINT_MOVIE_LIST_0X129_SELECTED,
            Self::MovieList0x129Full => CHECKPOINT_MOVIE_LIST_0X129_FULL,
            Self::MovieList0x129FullDown2 => CHECKPOINT_MOVIE_LIST_0X129_FULL_DOWN2,
            Self::MovieList0x129BackFirstFrame => CHECKPOINT_MOVIE_LIST_0X129_BACK_FIRST_FRAME,
            Self::Keyboard0xA3Steady => CHECKPOINT_KEYBOARD_0XA3_STEADY,
            Self::Keyboard0xA3List => CHECKPOINT_KEYBOARD_0XA3_LIST,
            Self::PlayProfiles { picker: false } => CHECKPOINT_PROFILES,
            Self::PlayProfiles { picker: true } => CHECKPOINT_PROFILE_PICKER,
            Self::ModsSteady => CHECKPOINT_MODS_STEADY,
            Self::ModsRestartQuestion => CHECKPOINT_MODS_RESTART_QUESTION,
            Self::MixMods => CHECKPOINT_MIX_MODS,
            Self::MixModsName => CHECKPOINT_MIX_MODS_NAME,
            Self::MixModsMade => CHECKPOINT_MIX_MODS_MADE,
            Self::ModsDeleteQuestion => CHECKPOINT_MODS_DELETE_QUESTION,
            Self::ModsDeleteInUse => CHECKPOINT_MODS_DELETE_IN_USE,
            Self::ModsDeleted => CHECKPOINT_MODS_DELETED,
            Self::ModsAddMod => CHECKPOINT_MODS_ADD_MOD,
            Self::ModsNewMod => CHECKPOINT_MODS_NEW_MOD,
            Self::Campaign0x94Steady => CHECKPOINT_CAMPAIGN_0X94_STEADY,
            Self::CampaignCatalogFirstLive(_) => "campaign-client-row",
            Self::Campaign0x94SliderLeft => CHECKPOINT_CAMPAIGN_0X94_SLIDER_LEFT,
            Self::Campaign0x94SliderRight => CHECKPOINT_CAMPAIGN_0X94_SLIDER_RIGHT,
            Self::Campaign0x94SliderHeld => CHECKPOINT_CAMPAIGN_0X94_SLIDER_HELD,
            Self::Campaign0x94Entry(_) => "campaign-0x94-entry",
            Self::CampaignLoadingFirst(crate::ui::campaign_shell::CampaignSide::Allied) => {
                CHECKPOINT_CAMPAIGN_ALL1_LOADING_FIRST
            }
            Self::CampaignLoadingFirst(crate::ui::campaign_shell::CampaignSide::Soviet) => {
                CHECKPOINT_CAMPAIGN_SOV1_LOADING_FIRST
            }
            Self::CampaignLoadingFirst(crate::ui::campaign_shell::CampaignSide::BootCamp) => {
                "campaign-bootcamp-loading-first"
            }
            Self::CampaignFirstLive(crate::ui::campaign_shell::CampaignSide::Allied) => {
                CHECKPOINT_CAMPAIGN_ALL1_FIRST_LIVE
            }
            Self::CampaignFirstLive(crate::ui::campaign_shell::CampaignSide::Soviet) => {
                CHECKPOINT_CAMPAIGN_SOV1_FIRST_LIVE
            }
            Self::CampaignFirstLive(crate::ui::campaign_shell::CampaignSide::BootCamp) => {
                "campaign-bootcamp-first-live"
            }
            Self::CampaignExplicitFirstLive("SOV05UMD.MAP") => "campaign-sov05-first-live-frame",
            Self::CampaignExplicitFirstLive("ALL02UMD.MAP") => "campaign-all02-first-live-frame",
            Self::CampaignExplicitFirstLive(_) => "campaign-sov07-first-live-frame",
            Self::CampaignInitialSaved(crate::ui::campaign_shell::CampaignSide::Allied) => {
                "campaign-all1-initial-save"
            }
            Self::CampaignInitialSaved(crate::ui::campaign_shell::CampaignSide::Soviet) => {
                "campaign-sov1-initial-save"
            }
            Self::CampaignInitialSaved(crate::ui::campaign_shell::CampaignSide::BootCamp) => {
                "campaign-bootcamp-initial-save"
            }
            Self::CampaignAbortReturn(crate::ui::campaign_shell::CampaignSide::Allied) => {
                CHECKPOINT_CAMPAIGN_ALL1_ABORT_RETURN
            }
            Self::CampaignAbortReturn(crate::ui::campaign_shell::CampaignSide::Soviet) => {
                CHECKPOINT_CAMPAIGN_SOV1_ABORT_RETURN
            }
            Self::CampaignAbortReturn(crate::ui::campaign_shell::CampaignSide::BootCamp) => {
                "campaign-bootcamp-abort-return"
            }
            Self::CampaignRestart(movies::RestartTarget::AbortShown) => {
                CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART_SHOWN
            }
            Self::CampaignRestart(movies::RestartTarget::AbortRestarted) => {
                CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART
            }
            Self::CampaignRestart(movies::RestartTarget::ObjectiveExpiry) => {
                "campaign-sov02-objective-expiry"
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatPrompt) => {
                CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_PROMPT
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReturned) => {
                CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_NO
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReturnedEnter) => {
                "campaign-all1-defeat-replay-enter"
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReturnedNumpadEnter) => {
                "campaign-all1-defeat-replay-numpad-enter"
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReturnedEscape) => {
                "campaign-all1-defeat-replay-escape"
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReturnedRepeatedEnter) => {
                "campaign-all1-defeat-replay-repeated-enter"
            }
            Self::CampaignRestart(movies::RestartTarget::DefeatReplayed) => {
                CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_YES
            }
            Self::CampaignRestart(movies::RestartTarget::SavedVictory) => {
                CHECKPOINT_CAMPAIGN_ALL1_SAVED_VICTORY
            }
            Self::CampaignRestart(movies::RestartTarget::AlternateHomeVictory) => {
                "campaign-sov6-alternate-home-victory"
            }
            Self::CampaignRestart(movies::RestartTarget::InheritedTimerVictory) => {
                "campaign-sov1-inherited-timer-victory"
            }
            Self::CampaignRestart(movies::RestartTarget::MapSelectFailurePrompt) => {
                "campaign-mapselect-failure-prompt"
            }
            Self::CampaignRestart(movies::RestartTarget::MapSelectFailureReplayed) => {
                "campaign-mapselect-failure-replayed"
            }
            Self::CampaignRestart(movies::RestartTarget::MapSelectFailureEscape) => {
                "campaign-mapselect-failure-escape"
            }
            Self::CampaignRestart(movies::RestartTarget::SavedAbortRestarted) => {
                CHECKPOINT_CAMPAIGN_ALL1_SAVED_RESTART
            }
            Self::CampaignRestart(movies::RestartTarget::MenuDefeatReplayed) => {
                CHECKPOINT_CAMPAIGN_ALL1_MENU_REPLAY
            }
            Self::CampaignRestart(movies::RestartTarget::GameControls) => {
                CHECKPOINT_CAMPAIGN_ALL1_CONTROLS
            }
            Self::CampaignRestart(movies::RestartTarget::Restate) => {
                CHECKPOINT_CAMPAIGN_ALL1_RESTATE
            }
            Self::CampaignOpening(movies::OpeningTarget::Locked) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_LOCKED
            }
            Self::CampaignOpening(movies::OpeningTarget::CameraPan) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_PAN
            }
            Self::CampaignOpening(movies::OpeningTarget::Flash) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_FLASH
            }
            Self::CampaignOpening(movies::OpeningTarget::Arrows) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_ARROWS
            }
            Self::CampaignOpening(movies::OpeningTarget::Unlocked) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_UNLOCKED
            }
            Self::CampaignOpening(movies::OpeningTarget::RealtimeUnlocked) => {
                "campaign-sov1-opening-realtime-unlocked"
            }
            Self::CampaignOpening(movies::OpeningTarget::RestoreUnlocked) => {
                CHECKPOINT_CAMPAIGN_SOV1_OPENING_RESTORE_UNLOCKED
            }
            Self::CampaignOpening(movies::OpeningTarget::LoadUnlockedWhileLocked) => {
                CHECKPOINT_CAMPAIGN_ALL1_OPENING_LOAD_UNLOCKED
            }
            Self::CampaignOpening(movies::OpeningTarget::AlliedTick(_)) => {
                "campaign-all1-opening-tick"
            }
            Self::CampaignOpening(movies::OpeningTarget::SovietTick(_)) => {
                "campaign-sov1-opening-tick"
            }
            Self::CampaignOpening(movies::OpeningTarget::SovietNavy(_)) => {
                "campaign-sov1-navy-tick"
            }
            Self::CampaignOpening(movies::OpeningTarget::SovietGroups(_)) => {
                "campaign-sov07-groups-tick"
            }
            Self::CampaignOpening(movies::OpeningTarget::SovietFortresses(_)) => {
                "campaign-sov02-fortresses-tick"
            }
            Self::CampaignOpening(movies::OpeningTarget::TriggerTrace { .. }) => {
                "campaign-trigger-trace"
            }
            Self::CampaignOpening(movies::OpeningTarget::TimerRunning) => {
                "campaign-sov1-opening-timer-running"
            }
            Self::CampaignOpening(movies::OpeningTarget::TimerExpired) => {
                "campaign-sov1-opening-timer-expired"
            }
            Self::CampaignOpening(movies::OpeningTarget::RadarAlert) => "campaign-sov2-radar-alert",
            Self::CampaignOpening(movies::OpeningTarget::RadarRestored) => {
                "campaign-sov2-radar-restored"
            }
            Self::CampaignBackReturn => CHECKPOINT_CAMPAIGN_BACK_RETURN,
            Self::LoadSavedGame0xB7Steady => CHECKPOINT_LOAD_SAVED_GAME_0XB7_STEADY,
            Self::LoadSavedGame0xB7Box => CHECKPOINT_LOAD_SAVED_GAME_0XB7_BOX,
            Self::LoadSavedGameSidebarButtons => "load-saved-game-sidebar-buttons",
            Self::LoadSavedGame0xB7Entry(_) => "load-saved-game-0xb7-entry",
            Self::Options0xD5Steady => CHECKPOINT_OPTIONS_0XD5_STEADY,
            Self::OptionsSettings(category) => {
                OPTIONS_SETTINGS_CHECKPOINTS
                    .iter()
                    .find(|(_, candidate)| *candidate == category)
                    .expect("every Category has an options checkpoint")
                    .0
            }
            Self::GetMods(target) => {
                movies::GET_MODS_CHECKPOINTS
                    .iter()
                    .find(|(_, candidate)| *candidate == target)
                    .expect("Get Mods checkpoint")
                    .0
            }
            Self::Lan(target) => {
                movies::LAN_CHECKPOINTS
                    .iter()
                    .find(|(_, candidate)| *candidate == target)
                    .expect("LAN checkpoint")
                    .0
            }
            Self::Wol(target) => {
                movies::WOL_CHECKPOINTS
                    .iter()
                    .find(|(_, candidate)| *candidate == target)
                    .expect("WOL checkpoint")
                    .0
            }
            Self::MainMenu0xE2NetworkBounce => CHECKPOINT_MAIN_MENU_0XE2_NETWORK_BOUNCE,
            Self::Wol0x10ESteady => CHECKPOINT_WOL_0X10E_STEADY,
            Self::Wol0x10EEntry(_) => "wol-0x10e-entry",
            Self::Wol0x10EHoverQuickMatch => CHECKPOINT_WOL_0X10E_HOVER_QUICK_MATCH,
            Self::Wol0x10EApiMissing => CHECKPOINT_WOL_0X10E_API_MISSING,
            Self::Wol0x10EBack => CHECKPOINT_WOL_0X10E_BACK,
            Self::Options0xD5Entry(_) => "options-0xd5-entry",
            Self::Options0xD5Hover(index) => OPTIONS_0XD5_HOVER_CHECKPOINTS[index].0,
            Self::CreditsRollFrame(_) => "credits-roll-frame",
            Self::SneakPeekFrame(_) => "sneak-peek-frame",
            Self::MainMenu0xE2SlideOut(_) => "main-menu-0xe2-slide-out",
            Self::MovieList0x129SlideOut(_) => "movie-list-0x129-slide-out",
            Self::Skirmish0x102BackSlideOut(_) => "skirmish-0x102-back-slide-out",
            Self::Skirmish0x102Entry(_) => "skirmish-0x102-entry",
            Self::Skirmish0x102Hover(index) => SKIRMISH_0X102_HOVER_CHECKPOINTS[index].0,
            Self::Skirmish0x105Steady => CHECKPOINT_SKIRMISH_0X105_STEADY,
            Self::Skirmish0x105Entry(_) => "skirmish-0x105-entry",
            Self::Skirmish0x105Hover(index) => SKIRMISH_0X105_HOVER_CHECKPOINTS[index].0,
            Self::Skirmish0x105CancelEntry(_) => "skirmish-0x105-cancel",
            Self::Skirmish0x105CancelSteady => CHECKPOINT_SKIRMISH_0X105_CANCEL_STEADY,
            Self::Skirmish0x105UseMap => CHECKPOINT_SKIRMISH_0X105_USE_MAP,
            Self::Skirmish0x105SeedBrowser => CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER,
            Self::Skirmish0x105SeedBrowserBox => CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_BOX,
            Self::Skirmish0x105SeedBrowserReturn => CHECKPOINT_SKIRMISH_0X105_SEED_BROWSER_RETURN,
            Self::Skirmish0x105ListOpen => CHECKPOINT_SKIRMISH_0X105_LIST_OPEN,
            Self::Skirmish0x105Tab(tab) => SKIRMISH_0X105_TAB_CHECKPOINTS[tab],
            Self::Skirmish0x105EjectBox => CHECKPOINT_SKIRMISH_0X105_EJECT_BOX,
            Self::Skirmish0x105Eject(crate::ui::skirmish_shell::ChooseMapPromptButton::Cancel) => {
                CHECKPOINT_SKIRMISH_0X105_EJECT_CANCEL
            }
            Self::Skirmish0x105Eject(crate::ui::skirmish_shell::ChooseMapPromptButton::Ok) => {
                CHECKPOINT_SKIRMISH_0X105_EJECT_OK
            }
            Self::Skirmish0x6BSteady => CHECKPOINT_SKIRMISH_0X6B_STEADY,
            Self::Skirmish0x6BEntry(_) => "skirmish-0x6b-entry",
            Self::Skirmish0x102ChooseMapReturn => CHECKPOINT_SKIRMISH_0X102_CHOOSE_MAP_RETURN,
            Self::SkirmishStartBlank => CHECKPOINT_SKIRMISH_START_BLANK,
            Self::SkirmishLoadingFirstFrame => CHECKPOINT_SKIRMISH_LOADING_FIRST_FRAME,
            Self::Skirmish0x6BEjectBox => CHECKPOINT_SKIRMISH_0X6B_EJECT_BOX,
            Self::SkirmishAfterQuit => CHECKPOINT_SKIRMISH_AFTER_QUIT,
            Self::SkirmishDefeatScore => CHECKPOINT_SKIRMISH_DEFEAT_SCORE,
            Self::SkirmishDefeatContinue => CHECKPOINT_SKIRMISH_DEFEAT_CONTINUE,
            Self::SkirmishDefeatReplay => CHECKPOINT_SKIRMISH_DEFEAT_REPLAY,
            Self::SkirmishDiplomacy => CHECKPOINT_SKIRMISH_DIPLOMACY,
            Self::SkirmishDiplomacyList => CHECKPOINT_SKIRMISH_DIPLOMACY_LIST,
            Self::SkirmishInGameMenu(target) => SKIRMISH_IN_GAME_MENU_CHECKPOINTS
                .into_iter()
                .find(|(_, listed)| *listed == target)
                .map(|(name, _)| name)
                .expect("every in-game menu target has a checkpoint name"),
            Self::Score0x108Steady => CHECKPOINT_SCORE_0X108_STEADY,
            Self::CampaignScore0x103Steady => CHECKPOINT_CAMPAIGN_SCORE_0X103_STEADY,
            Self::CampaignEnd0xBC7Steady => CHECKPOINT_CAMPAIGN_END_0XBC7_STEADY,
            Self::CampaignScore0x103AnimationSequence => {
                CHECKPOINT_CAMPAIGN_SCORE_0X103_ANIMATION_SEQUENCE
            }
            Self::Score0x108Entry(_) => "score-0x108-entry",
            Self::Score0x108HoverContinue => CHECKPOINT_SCORE_0X108_HOVER_CONTINUE,
            Self::Score0x108LeaveContinue => CHECKPOINT_SCORE_0X108_LEAVE_CONTINUE,
            Self::Score0x108SlideOut(_) => "score-0x108-slide-out",
        }
    }

    fn movies_target(self) -> Option<movies::MoviesTarget> {
        Some(match self {
            Self::MoviesPage0x101Steady => movies::MoviesTarget::Page0x101,
            Self::MainMenu0xE2ExitConfirm => movies::MoviesTarget::ExitConfirm,
            Self::MovieList0x129Steady => movies::MoviesTarget::List0x129,
            Self::MovieList0x129Selected => movies::MoviesTarget::List0x129Selected,
            Self::MovieList0x129Full => movies::MoviesTarget::FullList { down_presses: 0 },
            Self::MovieList0x129FullDown2 => movies::MoviesTarget::FullList { down_presses: 2 },
            Self::MovieList0x129BackFirstFrame => movies::MoviesTarget::ListBackFirstFrame,
            Self::Keyboard0xA3Steady => movies::MoviesTarget::Keyboard0xA3 { list: false },
            Self::Keyboard0xA3List => movies::MoviesTarget::Keyboard0xA3 { list: true },
            Self::PlayProfiles { picker } => movies::MoviesTarget::PlayProfiles { picker },
            Self::ModsSteady => movies::MoviesTarget::Mods {
                press: movies::ModsPress::Nothing,
            },
            Self::ModsRestartQuestion => movies::MoviesTarget::Mods {
                press: movies::ModsPress::Use,
            },
            Self::MixMods => movies::MoviesTarget::Mods {
                press: movies::ModsPress::Mix,
            },
            Self::MixModsName => movies::MoviesTarget::Mods {
                press: movies::ModsPress::MixName,
            },
            Self::MixModsMade => movies::MoviesTarget::Mods {
                press: movies::ModsPress::MixMade,
            },
            Self::ModsDeleteQuestion => movies::MoviesTarget::Mods {
                press: movies::ModsPress::Delete,
            },
            Self::ModsDeleteInUse => movies::MoviesTarget::Mods {
                press: movies::ModsPress::DeleteInUse,
            },
            Self::ModsDeleted => movies::MoviesTarget::Mods {
                press: movies::ModsPress::DeleteAgreed,
            },
            Self::ModsAddMod => movies::MoviesTarget::Mods {
                press: movies::ModsPress::Add,
            },
            Self::ModsNewMod => movies::MoviesTarget::Mods {
                press: movies::ModsPress::MakeOwn,
            },
            Self::Campaign0x94Steady => movies::MoviesTarget::Campaign0x94 {
                press: None,
                hold_over: None,
                entry_tick: None,
            },
            Self::Campaign0x94SliderLeft => movies::MoviesTarget::Campaign0x94 {
                press: Some(CAMPAIGN_SLIDER_LEFT_POINT),
                hold_over: None,
                entry_tick: None,
            },
            Self::Campaign0x94SliderRight => movies::MoviesTarget::Campaign0x94 {
                press: Some(CAMPAIGN_SLIDER_RIGHT_POINT),
                hold_over: None,
                entry_tick: None,
            },
            Self::Campaign0x94SliderHeld => movies::MoviesTarget::Campaign0x94 {
                press: Some(CAMPAIGN_SLIDER_LEFT_POINT),
                hold_over: Some(CAMPAIGN_BACK_POINT),
                entry_tick: None,
            },
            Self::Campaign0x94Entry(tick) => movies::MoviesTarget::Campaign0x94 {
                press: None,
                hold_over: None,
                entry_tick: Some(tick),
            },
            Self::CampaignLoadingFirst(side) => movies::MoviesTarget::CampaignStart {
                side,
                target: movies::CampaignStartTarget::LoadingFirst,
            },
            Self::CampaignCatalogFirstLive(row) => movies::MoviesTarget::CatalogFirstLive(row),
            Self::CampaignFirstLive(side) => movies::MoviesTarget::CampaignStart {
                side,
                target: movies::CampaignStartTarget::FirstLive,
            },
            Self::CampaignInitialSaved(side) => movies::MoviesTarget::CampaignStart {
                side,
                target: movies::CampaignStartTarget::InitialSaved,
            },
            Self::CampaignExplicitFirstLive(scenario) => movies::MoviesTarget::CampaignStart {
                side: if scenario.starts_with("ALL") {
                    crate::ui::campaign_shell::CampaignSide::Allied
                } else {
                    crate::ui::campaign_shell::CampaignSide::Soviet
                },
                target: movies::CampaignStartTarget::ExplicitFirstLive(scenario),
            },
            Self::CampaignAbortReturn(side) => movies::MoviesTarget::CampaignStart {
                side,
                target: movies::CampaignStartTarget::AbortReturn,
            },
            Self::CampaignRestart(
                target @ (movies::RestartTarget::ObjectiveExpiry
                | movies::RestartTarget::AlternateHomeVictory
                | movies::RestartTarget::InheritedTimerVictory),
            ) => movies::MoviesTarget::CampaignStart {
                side: crate::ui::campaign_shell::CampaignSide::Soviet,
                target: movies::CampaignStartTarget::Restart(target),
            },
            Self::CampaignRestart(target) => movies::MoviesTarget::CampaignStart {
                side: crate::ui::campaign_shell::CampaignSide::Allied,
                target: movies::CampaignStartTarget::Restart(target),
            },
            Self::CampaignOpening(target) => movies::MoviesTarget::CampaignStart {
                side: target.side(),
                target: movies::CampaignStartTarget::Opening(target),
            },
            Self::CampaignBackReturn => movies::MoviesTarget::CampaignBack,
            Self::LoadSavedGame0xB7Steady => movies::MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None,
                check_sidebar: false,
                browser_box: false,
            },
            Self::LoadSavedGame0xB7Box => movies::MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None,
                check_sidebar: false,
                browser_box: true,
            },
            Self::LoadSavedGame0xB7Entry(tick) => movies::MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: Some(tick),
                check_sidebar: false,
                browser_box: false,
            },
            Self::LoadSavedGameSidebarButtons => movies::MoviesTarget::LoadSavedGame0xB7 {
                entry_tick: None,
                check_sidebar: true,
                browser_box: false,
            },
            Self::MainMenu0xE2NetworkBounce => movies::MoviesTarget::NetworkBounce,
            Self::Wol0x10ESteady => movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                entry_tick: None,
                hover: None,
                press: movies::WolPress::None,
            },
            Self::Wol0x10EEntry(tick) => movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                entry_tick: Some(tick),
                hover: None,
                press: movies::WolPress::None,
            },
            Self::Wol0x10EHoverQuickMatch => movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                entry_tick: None,
                hover: Some(WOL_QUICK_MATCH_POINT),
                press: movies::WolPress::None,
            },
            Self::Wol0x10EApiMissing => movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                entry_tick: None,
                hover: None,
                press: movies::WolPress::MyInformation,
            },
            Self::Wol0x10EBack => movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                entry_tick: None,
                hover: None,
                press: movies::WolPress::MainMenu,
            },
            Self::GetMods(target) => movies::MoviesTarget::GetMods(target),
            Self::Lan(target) => movies::MoviesTarget::Lan(target),
            Self::Wol(target) => movies::MoviesTarget::Wol(target),
            Self::Options0xD5Steady => movies::MoviesTarget::Options0xD5 {
                entry_tick: None,
                hover: None,
                category: Category::LauncherMain,
            },
            Self::OptionsSettings(category) => movies::MoviesTarget::Options0xD5 {
                entry_tick: None,
                hover: None,
                category,
            },
            Self::Options0xD5Entry(tick) => movies::MoviesTarget::Options0xD5 {
                entry_tick: Some(tick),
                hover: None,
                category: Category::LauncherMain,
            },
            Self::Options0xD5Hover(index) => {
                let (_, category, point) = OPTIONS_0XD5_HOVER_CHECKPOINTS[index];
                movies::MoviesTarget::Options0xD5 {
                    entry_tick: None,
                    hover: Some(point),
                    category,
                }
            }
            Self::CreditsRollFrame(frame) => movies::MoviesTarget::Credits { frame },
            Self::SneakPeekFrame(frame) => movies::MoviesTarget::SneakPeek { frame },
            Self::MainMenu0xE2SlideOut(tick) => movies::MoviesTarget::SlideOut {
                kind: ShellSlideKind::MainMenu,
                tick,
            },
            Self::MovieList0x129SlideOut(tick) => movies::MoviesTarget::SlideOut {
                kind: ShellSlideKind::MovieList,
                tick,
            },
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ShellCaptureRequest {
    checkpoint: ShellCaptureCheckpoint,
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    output_dir: PathBuf,
    /// Diagnostic wall-time override; production session timers keep their owners.
    timeout: Option<Duration>,
    live_lan: Option<LiveLanConfig>,
    live_online: Option<LiveOnlineConfig>,
    /// `--language <tag>`: VERA's interface language, such as `zh-CN` or the
    /// pseudo-language `qps-ploc`; English otherwise, whatever the system's.
    language: Option<String>,
    /// `--wide-main-menu`: `[VERA] WideMainMenu=yes`, which a capture cannot
    /// read from VERA.INI. Off otherwise.
    wide_main_menu: bool,
    /// Capture the full menus without reading or changing the player's active profile.
    advanced_profile: bool,
    /// `--skirmish-panel-map`: `[VERA] SkirmishPanelMap=yes`, likewise.
    skirmish_panel_map: bool,
    /// `--player-country`: the player's in a Start Game route, by its index,
    /// instead of the side's.
    player_country: Option<u16>,
    /// `--score-side` (also the player's in a skirmish's in-game menu),
    /// `--score-rows`, `--score-hold-tick` and `--score-emblem`.
    score_fixture: score::ScoreFixture,
}

/// Nonsecret username and match inputs for an ordinary online UI run.
#[derive(Debug, Clone)]
pub(crate) struct LiveOnlineConfig {
    pub account: String,
    pub host: String,
    pub map: Option<String>,
    /// Real human/service sources; AI rows never become relay participants.
    pub players: usize,
    pub ai: Option<crate::skirmish_launch::AiDifficulty>,
    pub mode_id: Option<i32>,
    /// Authored waypoint index, independent of arrival-order source/raw row.
    pub start: Option<u8>,
    pub frames: u32,
    pub simple_input: bool,
    pub latency: bool,
    pub mass_input: bool,
    /// Each round queues through the lobby's Quick Match; the matchbot sets
    /// the match up and the configured host must be its host.
    pub quick_match: bool,
    pub profile_check: bool,
    /// One controlled opponent for the results and replay history check.
    pub replay_opponent: Option<String>,
    /// Nonsecret real-command/checksum prefix, written before the peer is killed.
    pub failure_prefix_output: Option<PathBuf>,
}

/// Only socket routing differs between these diagnostic modes. Production
/// broadcast delegates all defaults to the ordinary LAN service owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveLanTransport {
    ProductionBroadcast,
    Explicit {
        bind: std::net::SocketAddr,
        peer: std::net::SocketAddr,
    },
}

impl LiveLanTransport {
    pub(crate) fn explicit_endpoints(
        self,
    ) -> Option<(std::net::SocketAddr, std::net::SocketAddr)> {
        match self {
            Self::ProductionBroadcast => None,
            Self::Explicit { bind, peer } => Some((bind, peer)),
        }
    }
}

/// Physical LAN capture inputs do not replace gameplay/session identity and
/// are unavailable to captures that inject their service transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LiveLanConfig {
    pub transport: LiveLanTransport,
    /// Host-only logical catalog name; RandMap.Sed drives the normal generator.
    pub map: Option<String>,
    /// Diagnostic only: repeat one accepted seed across fresh/rematch worlds.
    /// Also fixes roster choices and omits the unrelated spectator exercise.
    pub isolation_seed: Option<u32>,
    /// Host-only history fixture for round one; round two uses `map`.
    pub prior_map: Option<String>,
    pub profile_check: bool,
    /// Written before `lan-fault-proxy` damages a checksum; contains no secrets.
    pub failure_prefix_output: Option<PathBuf>,
}

impl ShellCaptureRequest {
    /// Only explicit native diagnostics retain the original WOL surface and
    /// BD's Accept; the live LAN and online runs play as players do.
    pub(crate) fn native_shell_ui(&self) -> bool {
        match self.checkpoint.movies_target() {
            Some(movies::MoviesTarget::Wol(target)) => {
                !target.online_login()
                    && !matches!(
                        target,
                        movies::WolTarget::ModernLobby
                            | movies::WolTarget::ModernLobbySummary { .. }
                            | movies::WolTarget::ModernCreate
                            | movies::WolTarget::ModernPlayerCard
                            | movies::WolTarget::ModernChangeCountry
                            | movies::WolTarget::ModernRoomOptions
                            | movies::WolTarget::LobbyVisit
                            | movies::WolTarget::ModernCampaigns(_)
                            | movies::WolTarget::ModernTeams
                            | movies::WolTarget::ModernSpectators
                            | movies::WolTarget::ModernOptions
                            | movies::WolTarget::ModernOptionsTranslation
                            | movies::WolTarget::ModernOptionsTranslationList
                    )
            }
            Some(movies::MoviesTarget::WolWelcome {
                provider: crate::app::shell_wol::WolProvider::Unavailable,
                ..
            }) => true,
            Some(movies::MoviesTarget::Lan(target)) => {
                !target.live() && !target.modern()
            }
            _ => false,
        }
    }

    /// The provider this capture's WOL visit opens with (`prepare_state`);
    /// none opens it online.
    pub(crate) fn wol_welcome_provider(&self) -> Option<crate::app::shell_wol::WolProvider> {
        match self.checkpoint.movies_target() {
            Some(movies::MoviesTarget::WolWelcome { provider, .. }) => Some(provider),
            Some(movies::MoviesTarget::Wol(target)) => Some(target.welcome_provider()),
            _ => None,
        }
    }

    pub fn checkpoint(&self) -> ShellCaptureCheckpoint {
        self.checkpoint
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn cursor_x(&self) -> u32 {
        self.cursor_x
    }

    pub fn cursor_y(&self) -> u32 {
        self.cursor_y
    }

    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    /// Capture must start from the ordinary main menu. Existing developer
    /// shortcuts would silently bypass the checkpoint, so reject them.
    pub fn validate_runtime_environment(&self) -> Result<()> {
        ensure!(
            std::env::var_os("RA2_QUICKPLAY").is_none(),
            "RA2_QUICKPLAY must be unset for shell capture"
        );
        ensure!(
            !truthy_env("RA2_DEV_SKIRMISH_SHELL"),
            "RA2_DEV_SKIRMISH_SHELL must be unset or false for shell capture"
        );
        Ok(())
    }
}

/// Parse the normal/capture launch boundary without changing ordinary no-arg
/// startup. Capture mode is deliberately strict so a misspelled automation
/// command cannot open an interactive window.
pub fn parse_launch_args<I>(args: I) -> Result<AppLaunchMode>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(AppLaunchMode::Interactive);
    };
    ensure!(
        first == CAPTURE_FLAG,
        "unknown argument {:?}; ordinary VERA20k launch takes no arguments",
        first
    );

    let checkpoint_raw = next_utf8(&mut args, "checkpoint after --shell-capture")?;
    let checkpoint = ShellCaptureCheckpoint::parse(&checkpoint_raw)?;
    let mut width = None;
    let mut height = None;
    let mut cursor_x = None;
    let mut cursor_y = None;
    let mut output_dir = None;
    let mut timeout = None;
    let mut lan_production_broadcast = false;
    let mut lan_bind = None;
    let mut lan_peer = None;
    let mut lan_map = None;
    let mut lan_isolation_seed = None;
    let mut lan_prior_map = None;
    let mut online_account = None;
    let mut online_host = None;
    let mut online_map = None;
    let mut online_players = None;
    let mut online_ai = None;
    let mut online_mode_id = None;
    let mut online_start = None;
    let mut online_frames = None;
    let mut online_replay_opponent = None;
    let mut online_simple = false;
    let mut online_quick_match = false;
    let mut online_latency = false;
    let mut online_mass = false;
    let mut profile_check = false;
    let mut language = None;
    let mut wide_main_menu = false;
    let mut advanced_profile = false;
    let mut skirmish_panel_map = false;
    let mut player_country = None;
    let (mut score_side, mut score_rows) = (None, None);
    let (mut score_hold_tick, mut score_emblem) = (None, None);

    while let Some(flag) = args.next() {
        let flag = flag
            .into_string()
            .map_err(|_| anyhow::anyhow!("shell-capture option name is not valid UTF-8"))?;
        match flag.as_str() {
            "--width" => set_once(
                &mut width,
                parse_u32(next_utf8(&mut args, "value after --width")?, "--width")?,
                "--width",
            )?,
            "--height" => set_once(
                &mut height,
                parse_u32(next_utf8(&mut args, "value after --height")?, "--height")?,
                "--height",
            )?,
            "--cursor-x" => set_once(
                &mut cursor_x,
                parse_u32(
                    next_utf8(&mut args, "value after --cursor-x")?,
                    "--cursor-x",
                )?,
                "--cursor-x",
            )?,
            "--cursor-y" => set_once(
                &mut cursor_y,
                parse_u32(
                    next_utf8(&mut args, "value after --cursor-y")?,
                    "--cursor-y",
                )?,
                "--cursor-y",
            )?,
            "--output" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing value after --output"))?;
                set_once(&mut output_dir, PathBuf::from(value), "--output")?;
            }
            "--shell-capture-timeout-seconds" => {
                let seconds = parse_u32(
                    next_utf8(&mut args, "value after --shell-capture-timeout-seconds")?,
                    "--shell-capture-timeout-seconds",
                )?;
                ensure!(
                    seconds > 0,
                    "--shell-capture-timeout-seconds must be greater than zero"
                );
                set_once(
                    &mut timeout,
                    Duration::from_secs(u64::from(seconds)),
                    "--shell-capture-timeout-seconds",
                )?;
            }
            "--lan-production-broadcast" => {
                ensure!(
                    !lan_production_broadcast,
                    "duplicate --lan-production-broadcast"
                );
                lan_production_broadcast = true;
            }
            "--lan-bind" => set_once(
                &mut lan_bind,
                next_utf8(&mut args, "value after --lan-bind")?
                    .parse::<std::net::SocketAddr>()
                    .context("--lan-bind requires an IP address and port")?,
                "--lan-bind",
            )?,
            "--lan-peer" => set_once(
                &mut lan_peer,
                next_utf8(&mut args, "value after --lan-peer")?
                    .parse::<std::net::SocketAddr>()
                    .context("--lan-peer requires an IP address and port")?,
                "--lan-peer",
            )?,
            "--lan-map" => set_once(
                &mut lan_map,
                next_utf8(&mut args, "value after --lan-map")?,
                "--lan-map",
            )?,
            "--lan-isolation-seed" => set_once(
                &mut lan_isolation_seed,
                parse_u32(
                    next_utf8(&mut args, "value after --lan-isolation-seed")?,
                    "--lan-isolation-seed",
                )?,
                "--lan-isolation-seed",
            )?,
            "--lan-prior-map" => set_once(
                &mut lan_prior_map,
                next_utf8(&mut args, "value after --lan-prior-map")?,
                "--lan-prior-map",
            )?,
            "--online-account" => set_once(
                &mut online_account,
                next_utf8(&mut args, "value after --online-account")?,
                "--online-account",
            )?,
            "--online-host" => set_once(
                &mut online_host,
                next_utf8(&mut args, "value after --online-host")?,
                "--online-host",
            )?,
            "--online-map" => set_once(
                &mut online_map,
                next_utf8(&mut args, "value after --online-map")?,
                "--online-map",
            )?,
            "--online-players" => set_once(
                &mut online_players,
                parse_u32(
                    next_utf8(&mut args, "value after --online-players")?,
                    "--online-players",
                )?,
                "--online-players",
            )?,
            "--online-ai" => {
                use crate::skirmish_launch::AiDifficulty;
                let difficulty = match next_utf8(&mut args, "value after --online-ai")?.as_str() {
                    "easy" => AiDifficulty::Easy,
                    "normal" => AiDifficulty::Normal,
                    "hard" => AiDifficulty::Hard,
                    "vera" => AiDifficulty::Vera,
                    _ => bail!("--online-ai requires easy, normal, hard or vera"),
                };
                set_once(&mut online_ai, difficulty, "--online-ai")?;
            }
            "--online-mode-id" => set_once(
                &mut online_mode_id,
                i32::try_from(parse_u32(
                    next_utf8(&mut args, "value after --online-mode-id")?,
                    "--online-mode-id",
                )?)
                .context("--online-mode-id must fit a nonnegative i32")?,
                "--online-mode-id",
            )?,
            "--online-start" => set_once(
                &mut online_start,
                parse_u32(
                    next_utf8(&mut args, "value after --online-start")?,
                    "--online-start",
                )?,
                "--online-start",
            )?,
            "--online-frames" => set_once(
                &mut online_frames,
                parse_u32(
                    next_utf8(&mut args, "value after --online-frames")?,
                    "--online-frames",
                )?,
                "--online-frames",
            )?,
            "--online-replay-check" => set_once(
                &mut online_replay_opponent,
                next_utf8(&mut args, "opponent after --online-replay-check")?,
                "--online-replay-check",
            )?,
            "--online-mass-input" => {
                ensure!(!online_mass, "duplicate --online-mass-input");
                online_mass = true;
            }
            "--network-profile-check" => {
                ensure!(!profile_check, "duplicate --network-profile-check");
                profile_check = true;
            }
            "--language" => set_once(
                &mut language,
                next_utf8(&mut args, "value after --language")?,
                "--language",
            )?,
            "--advanced-profile" => {
                ensure!(!advanced_profile, "duplicate --advanced-profile");
                advanced_profile = true;
            }
            "--wide-main-menu" => {
                ensure!(!wide_main_menu, "duplicate --wide-main-menu");
                wide_main_menu = true;
            }
            "--skirmish-panel-map" => {
                ensure!(!skirmish_panel_map, "duplicate --skirmish-panel-map");
                skirmish_panel_map = true;
            }
            "--player-country" => {
                let value = next_utf8(&mut args, "value after --player-country")?;
                let country = parse_u32(value, "--player-country")?;
                ensure!(country < 10, "--player-country takes 0 to 9");
                set_once(&mut player_country, country as u16, "--player-country")?;
            }
            "--score-side" | "--score-rows" | "--score-hold-tick" | "--score-emblem" => {
                let value = parse_u32(next_utf8(&mut args, "value after a score option")?, &flag)?;
                let slot = match flag.as_str() {
                    "--score-side" => &mut score_side,
                    "--score-rows" => &mut score_rows,
                    "--score-hold-tick" => &mut score_hold_tick,
                    _ => &mut score_emblem,
                };
                set_once(slot, value, &flag)?;
            }
            "--online-latency" => {
                ensure!(!online_latency, "duplicate --online-latency");
                online_latency = true;
            }
            "--online-simple-input" => {
                ensure!(!online_simple, "duplicate --online-simple-input");
                online_simple = true;
            }
            "--online-quick-match" => {
                ensure!(!online_quick_match, "duplicate --online-quick-match");
                online_quick_match = true;
            }
            // Startup has read it (`util::ra2_launch::configure`).
            "-ra2" => {}
            _ => bail!("unknown shell-capture option {flag:?}"),
        }
    }

    let width = width.context("missing required --width")?;
    let height = height.context("missing required --height")?;
    let cursor_x = cursor_x.context("missing required --cursor-x")?;
    let cursor_y = cursor_y.context("missing required --cursor-y")?;
    let output_dir = output_dir.context("missing required --output")?;

    // The settled main menu also captures in any larger window, to compare
    // its scaled drawing, with the pointer resting at the window's centre.
    // VERA's room, Create Game form, and WOL options also follow the window scale,
    // and so do Single Player (as the campaign page's Back returns to it),
    // Campaign, Load Saved Game, Keyboard, Mods, the LAN lobby, VERA's LAN
    // host room with its map pages,
    // Movies & Credits with its movie list, Options' pages and the offline
    // Skirmish page with its two VERA dialogs, Choose Map and Create Random
    // Map, the score pages, and a skirmish's loading screen and in-game menu
    // dialogs.
    let scaled = (matches!(
        checkpoint,
        ShellCaptureCheckpoint::MainMenu0xE2Steady
            | ShellCaptureCheckpoint::Skirmish0x102Steady
            | ShellCaptureCheckpoint::Skirmish0x102GameOptions
            | ShellCaptureCheckpoint::Skirmish0x102Setups
            | ShellCaptureCheckpoint::Skirmish0x102SwitchLayout
            | ShellCaptureCheckpoint::Skirmish0x102SetupsBox
            | ShellCaptureCheckpoint::Skirmish0x102Entry(_)
            | ShellCaptureCheckpoint::Skirmish0x102ChooseMapReturn
            | ShellCaptureCheckpoint::Skirmish0x6BSteady
            | ShellCaptureCheckpoint::Skirmish0x6BEntry(_)
            | ShellCaptureCheckpoint::Skirmish0x6BEjectBox
            | ShellCaptureCheckpoint::Skirmish0x105Steady
            | ShellCaptureCheckpoint::Skirmish0x105Entry(_)
            | ShellCaptureCheckpoint::Skirmish0x105Tab(_)
            | ShellCaptureCheckpoint::Skirmish0x105SeedBrowser
            | ShellCaptureCheckpoint::Skirmish0x105SeedBrowserBox
            | ShellCaptureCheckpoint::Skirmish0x105SeedBrowserReturn
            | ShellCaptureCheckpoint::Score0x108Steady
            | ShellCaptureCheckpoint::Score0x108Entry(_)
            | ShellCaptureCheckpoint::Score0x108HoverContinue
            | ShellCaptureCheckpoint::Score0x108SlideOut(_)
            | ShellCaptureCheckpoint::CampaignScore0x103Steady
            | ShellCaptureCheckpoint::CampaignEnd0xBC7Steady
            | ShellCaptureCheckpoint::SkirmishDiplomacy
            | ShellCaptureCheckpoint::SkirmishDiplomacyList
            | ShellCaptureCheckpoint::SkirmishInGameMenu(_)
            | ShellCaptureCheckpoint::SkirmishLoadingFirstFrame
    )
        || matches!(
            checkpoint.movies_target(),
            Some(
                movies::MoviesTarget::Options0xD5 { hover: None, .. }
                    | movies::MoviesTarget::CampaignBack
                    | movies::MoviesTarget::Campaign0x94 {
                        hold_over: None,
                        ..
                    }
                    | movies::MoviesTarget::LoadSavedGame0xB7 {
                        check_sidebar: false,
                        ..
                    }
                    | movies::MoviesTarget::Keyboard0xA3 { .. }
                    | movies::MoviesTarget::PlayProfiles { .. }
                    | movies::MoviesTarget::Mods { .. }
                    | movies::MoviesTarget::GetMods(_)
                    | movies::MoviesTarget::Lan(
                        movies::LanTarget::Lobby
                            | movies::LanTarget::Chat
                            | movies::LanTarget::JoinDenied
                            | movies::LanTarget::ModernCreate
                            | movies::LanTarget::ModernHost
                            | movies::LanTarget::ModernChooseMap
                            | movies::LanTarget::ModernRandomMap
                            | movies::LanTarget::ModernSeedBrowser
                            | movies::LanTarget::CoopResult
                            | movies::LanTarget::CoopHostGo
                            | movies::LanTarget::HostObserverGo,
                    )
                    | movies::MoviesTarget::Page0x101
                    | movies::MoviesTarget::List0x129
                    | movies::MoviesTarget::List0x129Selected
                    | movies::MoviesTarget::FullList { .. }
            )
        )
        || matches!(
            checkpoint.movies_target(),
            Some(movies::MoviesTarget::Wol(
                movies::WolTarget::ModernCreate
                    | movies::WolTarget::ModernLoginPage
                    | movies::WolTarget::ModernLogin
                    | movies::WolTarget::ModernCreateAccount
                    | movies::WolTarget::ModernMessage
                    | movies::WolTarget::ModernLobby
                    | movies::WolTarget::ModernPlayerCard
                    | movies::WolTarget::ModernChangeCountry
                    | movies::WolTarget::ModernQuickMatch
                    | movies::WolTarget::ModernCampaigns(_)
                    | movies::WolTarget::ModernTeams
                    | movies::WolTarget::ModernLobbySummary { .. }
                    | movies::WolTarget::ModernOptions
                    | movies::WolTarget::ModernOptionsTranslation
                    | movies::WolTarget::ModernOptionsTranslationList
            ))
        ))
        && (width, height) != (EXPECTED_WIDTH, EXPECTED_HEIGHT)
        && width >= 640
        && height >= 480;
    ensure!(
        (width == EXPECTED_WIDTH && height == EXPECTED_HEIGHT)
            || (online_latency && width == 640 && height == 480)
            || scaled,
        "checkpoint {} requires exactly {EXPECTED_WIDTH}x{EXPECTED_HEIGHT} (other supported dimensions depend on the checkpoint), got {width}x{height}",
        checkpoint.as_str()
    );
    let neutral = if scaled {
        (width / 2, height / 2)
    } else {
        (EXPECTED_CURSOR_X, EXPECTED_CURSOR_Y)
    };
    ensure!(
        (cursor_x, cursor_y) == neutral,
        "checkpoint {} requires neutral cursor ({},{}), got ({cursor_x},{cursor_y})",
        checkpoint.as_str(),
        neutral.0,
        neutral.1
    );
    validate_new_output_dir(&output_dir)?;
    let online = matches!(checkpoint, ShellCaptureCheckpoint::Lan(target) if target.online());
    let online_failure =
        matches!(checkpoint, ShellCaptureCheckpoint::Lan(target) if target.online_failure());
    let live = matches!(checkpoint, ShellCaptureCheckpoint::Lan(target) if target.live() && !target.online());
    if lan_production_broadcast {
        ensure!(
            matches!(
                checkpoint,
                ShellCaptureCheckpoint::Lan(
                    movies::LanTarget::LiveHost | movies::LanTarget::LiveGuest
                )
            ),
            "--lan-production-broadcast requires a normal LAN live host or guest checkpoint"
        );
        ensure!(
            lan_bind.is_none() && lan_peer.is_none(),
            "--lan-production-broadcast cannot override sockets"
        );
    }
    if profile_check {
        ensure!(
            matches!(
                checkpoint,
                ShellCaptureCheckpoint::Lan(
                    movies::LanTarget::OnlineHost | movies::LanTarget::LiveHost
                )
            ),
            "profile check requires a normal host checkpoint"
        );
        ensure!(
            if online {
                online_map.as_deref()
            } else {
                lan_map.as_deref()
            }
            .is_some_and(|file| !crate::map::rmg::is_seed_selection(file)),
            "profile check requires an authored30-capable catalog map"
        );
    }
    let live_online = if online {
        let account = online_account.context("online capture requires --online-account")?;
        ensure!(
            !matches!(checkpoint, ShellCaptureCheckpoint::Lan(target) if target.online_guest())
                || online_host.is_some(),
            "online guest capture requires --online-host"
        );
        let watch = matches!(
            checkpoint,
            ShellCaptureCheckpoint::Lan(movies::LanTarget::OnlineWatch)
        );
        ensure!(
            !watch
                || (online_host.is_some()
                    && online_map.is_none()
                    && online_players.is_none()
                    && online_ai.is_none()
                    && online_mode_id.is_none()
                    && online_start.is_none()
                    && online_frames.is_none()
                    && !online_simple
                    && !online_latency
                    && !online_mass
                    && !online_quick_match),
            "online watch capture requires --online-host and no other online option; the host's match sets everything else"
        );
        let host = online_host.unwrap_or_else(|| account.clone());
        ensure!(
            !watch || !account.eq_ignore_ascii_case(&host),
            "the online watcher must be a third account, not the host"
        );
        for name in [&account, &host] {
            ensure!(
                crate::ui::wol_account::valid_name(name),
                "online account names must contain 1-24 letters, digits, underscores or hyphens"
            );
        }
        // The host's room is "<host>'s_game", cut at the room name edit's 24
        // units (`popups::ROOM_NAME_LIMIT`), and guests look for the whole name.
        ensure!(
            host.len() + "'s_game".len() <= 24,
            "the online host name must leave room for 's_game in a 24-character room name"
        );
        ensure!(
            online_start.is_none_or(
                |start| start < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT as u32
            ),
            "online start index must be between0 and29"
        );
        let players = online_players.unwrap_or(2) as usize;
        ensure!(
            (1..=crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT).contains(&players)
                && (players >= 2 || online_ai.is_some()),
            "online players must be between2 and30, or one host with explicit --online-ai"
        );
        ensure!(
            !online_failure
                || (players == 2
                    && !online_mass
                    && online_frames.is_none_or(|frames| frames == 300)),
            "online failure capture requires two players, simple input and exactly300 prefix frames"
        );
        ensure!(
            !matches!(checkpoint, ShellCaptureCheckpoint::Lan(target) if target.live_cooperative())
                || (players == 2
                    && online_map.is_none()
                    && online_start.is_none()
                    && online_ai.is_none()
                    && online_mode_id.is_none()
                    && !online_mass
                    && !online_latency
                    && !profile_check),
            "online co-op capture requires two players and no map, start, AI, mode or other diagnostic option; the campaign picks its maps"
        );
        ensure!(
            !online_latency
                || (players == 2
                    && !online_failure
                    && !online_mass
                    && online_ai.is_none()
                    && !profile_check),
            "--online-latency requires a normal online pair without another diagnostic mode"
        );
        let frames = online_frames.unwrap_or(if online_latency {
            6000
        } else if online_failure {
            300
        } else if online_ai.is_some() {
            600
        } else if online_mass {
            1200
        } else if online_simple {
            300
        } else {
            7200
        });
        ensure!(
            (300..=1_000_000).contains(&frames),
            "online frame observation must cover300 to1000000 frames"
        );
        if online_ai.is_some() || online_mode_id.is_some() {
            ensure!(
                matches!(
                    checkpoint,
                    ShellCaptureCheckpoint::Lan(movies::LanTarget::OnlineHost)
                ) && account == host
                    && players == 1
                    && online_ai.is_some()
                    && frames >= 600
                    && !online_mass
                    && !profile_check,
                "AI/mode capture requires one online host, explicit AI, at least600 frames and no separate profile/mass case"
            );
        }
        ensure!(
            players <= 2 || online_simple || online_mass,
            "more than two players requires --online-simple-input or --online-mass-input"
        );
        ensure!(
            !online_quick_match
                || (players == 2
                    && online_ai.is_none()
                    && online_mode_id.is_none()
                    && online_map.is_none()
                    && online_start.is_none()
                    && !online_failure
                    && !online_latency
                    && !online_mass
                    && !profile_check),
            "--online-quick-match requires a normal online pair; the matchbot sets the match up"
        );
        ensure!(
            !online_map
                .as_deref()
                .is_some_and(|file| file.eq_ignore_ascii_case("RandMap.Sed"))
                || players <= 8,
            "random maps support two to eight players"
        );
        if let Some(opponent) = &online_replay_opponent {
            let host_capture = matches!(
                checkpoint,
                ShellCaptureCheckpoint::Lan(movies::LanTarget::OnlineHost)
            );
            let guest_capture = matches!(
                checkpoint,
                ShellCaptureCheckpoint::Lan(movies::LanTarget::OnlineGuest)
            );
            ensure!(
                players == 2
                    && !online_quick_match
                    && !online_latency
                    && !profile_check
                    && ((host_capture
                        && online_map
                            .as_deref()
                            .is_some_and(|map| { !crate::map::rmg::is_seed_selection(map) }))
                        || (guest_capture && opponent.eq_ignore_ascii_case(&host))),
                "--online-replay-check requires a normal two-player host with an authored --online-map, or a guest with the configured host as opponent"
            );
            ensure!(
                crate::ui::wol_account::valid_name(opponent)
                    && !opponent.eq_ignore_ascii_case(&account),
                "--online-replay-check requires a distinct valid guest name"
            );
        }
        Some(LiveOnlineConfig {
            account,
            host,
            map: online_map,
            players,
            ai: online_ai,
            mode_id: online_mode_id,
            start: online_start.map(|start| start as u8),
            frames,
            simple_input: online_simple
                || online_latency
                || online_mass
                || online_failure
                || online_ai.is_some(),
            latency: online_latency,
            mass_input: online_mass,
            failure_prefix_output: if online_failure {
                let mut path = output_dir.as_os_str().to_owned();
                path.push(".prefix.json");
                let path = PathBuf::from(path);
                ensure!(!path.exists(), "failure prefix output already exists");
                Some(path)
            } else {
                None
            },
            profile_check,
            quick_match: online_quick_match,
            replay_opponent: online_replay_opponent,
        })
    } else {
        ensure!(
            online_account.is_none()
                && online_host.is_none()
                && online_map.is_none()
                && online_players.is_none()
                && online_ai.is_none()
                && online_mode_id.is_none()
                && online_start.is_none()
                && online_frames.is_none()
                && online_replay_opponent.is_none()
                && !online_simple
                && !online_latency
                && !online_mass
                && !online_quick_match,
            "online options require an online live checkpoint"
        );
        None
    };
    let live_lan = if live {
        let transport = if lan_production_broadcast {
            LiveLanTransport::ProductionBroadcast
        } else {
            let bind = lan_bind.context("live LAN capture requires --lan-bind")?;
            let peer = lan_peer.context("live LAN capture requires --lan-peer")?;
            ensure!(
                (1..=u16::MAX - 2).contains(&bind.port()),
                "--lan-bind needs a nonzero port with room for alternate port+2"
            );
            ensure!(
                !matches!(bind.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast())
                    && !bind.ip().is_multicast(),
                "--lan-bind is not a unicast bind address"
            );
            ensure!(
                peer.port() != 0
                    && !peer.ip().is_unspecified()
                    && !matches!(peer.ip(), std::net::IpAddr::V4(ip) if ip.is_broadcast())
                    && !peer.ip().is_multicast(),
                "--lan-peer needs a unicast endpoint"
            );
            ensure!(
                bind.ip().is_unspecified() || bind.is_ipv4() == peer.is_ipv4(),
                "--lan-peer must use the address family of the explicit bind"
            );
            ensure!(
                peer != bind && !(peer.ip() == bind.ip() && peer.port() == bind.port() + 2),
                "LAN peer overlaps a local socket"
            );
            LiveLanTransport::Explicit { bind, peer }
        };
        if let Some(file) = lan_map.as_deref() {
            ensure!(
                matches!(
                    checkpoint,
                    ShellCaptureCheckpoint::Lan(movies::LanTarget::LiveHost)
                ),
                "--lan-map requires the normal full-round LAN host checkpoint"
            );
            crate::map::source::validate_network_map_name(file)?;
        }
        ensure!(
            lan_isolation_seed.is_none()
                || matches!(
                    checkpoint,
                    ShellCaptureCheckpoint::Lan(
                        movies::LanTarget::LiveHost | movies::LanTarget::LiveGuest
                    )
                ),
            "--lan-isolation-seed requires a normal live LAN host or guest"
        );
        if let Some(file) = lan_prior_map.as_deref() {
            ensure!(
                lan_isolation_seed.is_some()
                    && matches!(
                        checkpoint,
                        ShellCaptureCheckpoint::Lan(movies::LanTarget::LiveHost)
                    ),
                "--lan-prior-map requires a live LAN host with --lan-isolation-seed"
            );
            crate::map::source::validate_network_map_name(file)?;
        }
        let failure_prefix_output = if matches!(
            checkpoint,
            ShellCaptureCheckpoint::Lan(target) if target.desync_failure()
        ) {
            let mut path = output_dir.as_os_str().to_owned();
            path.push(".prefix.json");
            let path = PathBuf::from(path);
            ensure!(!path.exists(), "failure prefix output already exists");
            Some(path)
        } else {
            None
        };
        Some(LiveLanConfig {
            transport,
            map: lan_map,
            isolation_seed: lan_isolation_seed,
            prior_map: lan_prior_map,
            profile_check,
            failure_prefix_output,
        })
    } else {
        ensure!(
            !lan_production_broadcast
                && lan_bind.is_none()
                && lan_peer.is_none()
                && lan_map.is_none()
                && lan_isolation_seed.is_none()
                && lan_prior_map.is_none(),
            "LAN socket options require a live LAN checkpoint"
        );
        None
    };

    Ok(AppLaunchMode::ShellCapture(Box::new(ShellCaptureRequest {
        checkpoint,
        width,
        height,
        cursor_x,
        cursor_y,
        output_dir,
        timeout,
        live_lan,
        live_online,
        language,
        wide_main_menu,
        advanced_profile,
        skirmish_panel_map,
        player_country,
        score_fixture: score::ScoreFixture {
            side: score_side.unwrap_or(0) as i32,
            rows: score_rows.map(|rows| rows as usize),
            hold_tick: score_hold_tick,
            emblem_frame: score_emblem.map(|frame| frame as usize),
        },
    })))
}

fn next_utf8<I>(args: &mut I, what: &str) -> Result<String>
where
    I: Iterator<Item = OsString>,
{
    args.next()
        .ok_or_else(|| anyhow::anyhow!("missing {what}"))?
        .into_string()
        .map_err(|_| anyhow::anyhow!("{what} is not valid UTF-8"))
}

fn parse_u32(value: String, flag: &str) -> Result<u32> {
    value
        .parse()
        .with_context(|| format!("{flag} requires an unsigned integer, got {value:?}"))
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<()> {
    ensure!(slot.is_none(), "duplicate shell-capture option {flag}");
    *slot = Some(value);
    Ok(())
}

fn validate_new_output_dir(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "--output must be an absolute path");
    ensure!(
        !path.exists(),
        "--output already exists; capture bundles are immutable: {}",
        path.display()
    );
    let parent = path
        .parent()
        .context("--output must have a parent directory")?;
    ensure!(
        parent.is_dir(),
        "--output parent does not exist or is not a directory: {}",
        parent.display()
    );
    Ok(())
}

fn truthy_env(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|value| {
        let value = value.trim();
        !value.is_empty()
            && value != "0"
            && !value.eq_ignore_ascii_case("false")
            && !value.eq_ignore_ascii_case("off")
            && !value.eq_ignore_ascii_case("no")
    })
}

#[derive(Debug, Clone, Copy)]
struct MainMenuCaptureSnapshot {
    width: u32,
    height: u32,
    main_menu_screen: bool,
    shell_failed: bool,
    single_player_active: bool,
    skirmish_active: bool,
    modal_open: bool,
    quit_active: bool,
    first_paint_slide_active: bool,
    active_slide_is_main_menu: bool,
    title_terminal_persistent: bool,
    movie_loaded: bool,
    movie_owner_is_main_menu: bool,
    movie_base_is_large: bool,
    movie_base_matches_layout: bool,
    chrome_loaded: bool,
    software_cursor_active: bool,
    cursor_x: f32,
    cursor_y: f32,
}

impl MainMenuCaptureSnapshot {
    /// A capture in a scaled window (the main menu's, or VERA's room's on
    /// its way there): its own window and centred pointer stand for the
    /// reference surface and neutral point.
    fn scaled_as_reference(mut self) -> Self {
        let window = (self.width, self.height);
        if window != (EXPECTED_WIDTH, EXPECTED_HEIGHT)
            && (self.cursor_x, self.cursor_y) == ((window.0 / 2) as f32, (window.1 / 2) as f32)
        {
            self.width = EXPECTED_WIDTH;
            self.height = EXPECTED_HEIGHT;
            self.cursor_x = EXPECTED_CURSOR_X as f32;
            self.cursor_y = EXPECTED_CURSOR_Y as f32;
        }
        self
    }

    fn from_state(
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Self {
        let movie_identity = frontend.main_menu.movie_identity();
        Self {
            width: renderer.gpu.config().width,
            height: renderer.gpu.config().height,
            main_menu_screen: *frontend.chrome.screen() == GameScreen::MainMenu,
            shell_failed: frontend.main_menu.shell_error().is_some(),
            single_player_active: frontend.chrome.shell_route() == ShellRoute::SinglePlayer,
            skirmish_active: frontend.chrome.shell_route() == ShellRoute::Skirmish,
            modal_open: frontend.main_menu_dialog_open(),
            quit_active: frontend.quit_cascade.is_some(),
            first_paint_slide_active: frontend.chrome.first_paint_slide().is_some(),
            active_slide_is_main_menu: frontend.chrome.slide_active_shell()
                == Some(ShellSlideKind::MainMenu),
            title_terminal_persistent: frontend.chrome.page_title().is_terminal(),
            movie_loaded: frontend.main_menu.movie().is_some(),
            movie_owner_is_main_menu: movie_identity
                .is_some_and(|identity| identity.owner() == Ra2tsDialogOwner::MainMenu0xE2),
            movie_base_is_large: movie_identity
                .is_some_and(|identity| identity.base() == MainMenuMovieBase::Ra2tsL),
            movie_base_matches_layout: movie_identity.is_some_and(|identity| {
                identity.base()
                    == crate::app::frontend::shell_layout::main_menu_layout(
                        &renderer.gpu,
                        settings.wide_main_menu(),
                    )
                    .movie_base
            }),
            chrome_loaded: shell_art.main_menu_chrome().is_some(),
            software_cursor_active: match_state.software_cursor_active(
                platform,
                renderer,
                shell_art,
                frontend,
                rules,
                settings,
            ),
            cursor_x: match_state.input.cursor_x(),
            cursor_y: match_state.input.cursor_y(),
        }
    }
}

fn steady_main_menu_capture_ready(snapshot: MainMenuCaptureSnapshot) -> Result<bool> {
    steady_main_menu_capture_ready_for(snapshot, false)
}

/// Live latency runs may use the normal 640x480 shell. Other captures retain
/// their fixed reference surface and large movie. The outer live capture also
/// checks that its actual surface equals the requested dimensions each frame.
fn steady_main_menu_capture_ready_for(
    snapshot: MainMenuCaptureSnapshot,
    latency: bool,
) -> Result<bool> {
    main_menu_capture_ready(snapshot, latency, false)
}

// The launcher-catalog interaction capture may enter with the normal window
// cursor. Retail reference captures always require the game's composited cursor.
fn main_menu_capture_ready(
    snapshot: MainMenuCaptureSnapshot,
    latency: bool,
    window_cursor_visible: bool,
) -> Result<bool> {
    ensure!(
        (snapshot.width == EXPECTED_WIDTH && snapshot.height == EXPECTED_HEIGHT)
            || (latency && (snapshot.width, snapshot.height) == (640, 480)),
        "capture surface is outside its allowed dimensions: {}x{}",
        snapshot.width,
        snapshot.height
    );
    ensure!(
        snapshot.main_menu_screen,
        "capture left the main-menu screen before the checkpoint"
    );
    ensure!(!snapshot.shell_failed, "native main-menu shell fell back");
    ensure!(
        !snapshot.single_player_active && !snapshot.skirmish_active,
        "capture is not on bare dialog 0xE2"
    );
    ensure!(
        !snapshot.modal_open && !snapshot.quit_active,
        "capture cannot run with a modal or quit cascade active"
    );
    ensure!(
        snapshot.cursor_x == EXPECTED_CURSOR_X as f32
            && snapshot.cursor_y == EXPECTED_CURSOR_Y as f32,
        "capture cursor moved from the sealed neutral point"
    );

    if snapshot.first_paint_slide_active {
        return Ok(false);
    }

    ensure!(
        snapshot.active_slide_is_main_menu,
        "main-menu first-paint lifecycle did not settle on dialog 0xE2"
    );
    ensure!(
        snapshot.movie_loaded
            && snapshot.movie_owner_is_main_menu
            && if latency {
                snapshot.movie_base_matches_layout
            } else {
                snapshot.movie_base_is_large
            },
        "main-menu movie session identity is not ready"
    );
    ensure!(
        snapshot.chrome_loaded,
        "main-menu shell chrome is unavailable"
    );
    ensure!(
        snapshot.software_cursor_active || window_cursor_visible,
        "retail software cursor is unavailable"
    );
    if !snapshot.title_terminal_persistent {
        return Ok(false);
    }
    Ok(true)
}

/// The entry tick one retained readback shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntrySequenceFrameIdentity {
    tick: u8,
}

struct PendingSequenceReadback {
    identity: EntrySequenceFrameIdentity,
    readback: PendingTextureReadback,
    submission: Option<wgpu::SubmissionIndex>,
}

#[derive(Default)]
struct EntrySequenceState {
    expected_next_tick: u8,
    pending: Vec<PendingSequenceReadback>,
    completion_observed: bool,
}

impl EntrySequenceState {
    fn validate_next(&self, identity: EntrySequenceFrameIdentity) -> Result<()> {
        ensure!(
            self.pending.len() < usize::from(ENTRY_SEQUENCE_FRAMES),
            "entry sequence attempted a frame past tick {ENTRY_SEQUENCE_TERMINAL_TICK}"
        );
        ensure!(
            identity.tick == self.expected_next_tick,
            "entry sequence tick gap/duplicate: expected {}, got {}",
            self.expected_next_tick,
            identity.tick
        );
        ensure!(
            identity.tick <= ENTRY_SEQUENCE_TERMINAL_TICK,
            "entry sequence tick {} exceeds terminal tick",
            identity.tick
        );
        Ok(())
    }

    fn record(
        &mut self,
        identity: EntrySequenceFrameIdentity,
        readback: PendingTextureReadback,
        submission: Option<wgpu::SubmissionIndex>,
    ) -> Result<()> {
        self.validate_next(identity)?;
        self.expected_next_tick = self.expected_next_tick.saturating_add(1);
        self.pending.push(PendingSequenceReadback {
            identity,
            readback,
            submission,
        });
        Ok(())
    }
}

pub struct ShellCaptureSession {
    request: ShellCaptureRequest,
    started_at: Option<Instant>,
    frames_seen: u32,
    readback_started: bool,
    entry_sequence: Option<EntrySequenceState>,
    skirmish: Option<skirmish::SkirmishCapture>,
    movies: Option<movies::MoviesCapture>,
    score: Option<score::ScoreCapture>,
    campaign_score: Option<score::CampaignScoreCapture>,
    outcome: Option<std::result::Result<(), String>>,
}

impl ShellCaptureSession {
    pub fn new(request: ShellCaptureRequest) -> Self {
        let entry_sequence = (request.checkpoint
            == ShellCaptureCheckpoint::MainMenu0xE2EntrySequence)
            .then(EntrySequenceState::default);
        let mut skirmish = match request.checkpoint {
            ShellCaptureCheckpoint::Skirmish0x102Steady => {
                Some(skirmish::SkirmishCapture::default())
            }
            ShellCaptureCheckpoint::Skirmish0x102GameOptions => {
                Some(skirmish::SkirmishCapture::game_options())
            }
            ShellCaptureCheckpoint::Skirmish0x102SetupsBox => {
                Some(skirmish::SkirmishCapture::setups().with_browser_box())
            }
            ShellCaptureCheckpoint::Skirmish0x102SwitchLayout => {
                Some(skirmish::SkirmishCapture::switch_layout())
            }
            ShellCaptureCheckpoint::Skirmish0x102Setups => {
                Some(skirmish::SkirmishCapture::setups())
            }
            ShellCaptureCheckpoint::Skirmish0x102BackSlideOut(tick) => {
                Some(skirmish::SkirmishCapture::slide_out(tick))
            }
            ShellCaptureCheckpoint::Skirmish0x6BSteady => Some(skirmish::SkirmishCapture::chooser(
                skirmish::ChooserTarget::Steady,
            )),
            ShellCaptureCheckpoint::Skirmish0x6BEntry(tick) => Some(
                skirmish::SkirmishCapture::chooser(skirmish::ChooserTarget::Entry(tick)),
            ),
            ShellCaptureCheckpoint::Skirmish0x102ChooseMapReturn => Some(
                skirmish::SkirmishCapture::chooser(skirmish::ChooserTarget::Return),
            ),
            ShellCaptureCheckpoint::SkirmishStartBlank => Some(skirmish::SkirmishCapture::loading(
                skirmish::LoadingTarget::Blank,
            )),
            ShellCaptureCheckpoint::SkirmishLoadingFirstFrame => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::FirstFrame),
            ),
            ShellCaptureCheckpoint::Skirmish0x6BEjectBox => Some(
                skirmish::SkirmishCapture::chooser(skirmish::ChooserTarget::Eject),
            ),
            ShellCaptureCheckpoint::SkirmishAfterQuit => Some(skirmish::SkirmishCapture::loading(
                skirmish::LoadingTarget::AfterQuit,
            )),
            ShellCaptureCheckpoint::SkirmishDefeatScore => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::DefeatScore),
            ),
            ShellCaptureCheckpoint::SkirmishDefeatContinue => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::DefeatContinue),
            ),
            ShellCaptureCheckpoint::SkirmishDefeatReplay => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::DefeatReplay),
            ),
            ShellCaptureCheckpoint::SkirmishDiplomacy => Some(skirmish::SkirmishCapture::loading(
                skirmish::LoadingTarget::Diplomacy,
            )),
            ShellCaptureCheckpoint::SkirmishDiplomacyList => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::DiplomacyList),
            ),
            ShellCaptureCheckpoint::SkirmishInGameMenu(target) => Some(
                skirmish::SkirmishCapture::loading(skirmish::LoadingTarget::InGameMenu(target)),
            ),
            ShellCaptureCheckpoint::Skirmish0x102Entry(tick) => {
                Some(skirmish::SkirmishCapture::entry(tick))
            }
            ShellCaptureCheckpoint::Skirmish0x102Hover(index) => Some(
                skirmish::SkirmishCapture::hover(SKIRMISH_0X102_HOVER_CHECKPOINTS[index].1),
            ),
            ShellCaptureCheckpoint::Skirmish0x105Steady => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::Steady),
            ),
            ShellCaptureCheckpoint::Skirmish0x105Entry(tick) => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::Entry(tick)),
            ),
            ShellCaptureCheckpoint::Skirmish0x105Hover(index) => {
                Some(skirmish::SkirmishCapture::random_map(
                    skirmish::RandomMapTarget::Hover(SKIRMISH_0X105_HOVER_CHECKPOINTS[index].1),
                ))
            }
            ShellCaptureCheckpoint::Skirmish0x105CancelEntry(tick) => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::CancelEntry(tick)),
            ),
            ShellCaptureCheckpoint::Skirmish0x105CancelSteady => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::CancelSteady),
            ),
            ShellCaptureCheckpoint::Skirmish0x105UseMap => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::UseMap),
            ),
            ShellCaptureCheckpoint::Skirmish0x105SeedBrowserBox => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::SeedBrowser)
                    .with_browser_box(),
            ),
            ShellCaptureCheckpoint::Skirmish0x105SeedBrowser => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::SeedBrowser),
            ),
            ShellCaptureCheckpoint::Skirmish0x105SeedBrowserReturn => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::SeedBrowserReturn),
            ),
            ShellCaptureCheckpoint::Skirmish0x105ListOpen => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::ListOpen),
            ),
            ShellCaptureCheckpoint::Skirmish0x105Tab(tab) => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::Tab(tab)),
            ),
            ShellCaptureCheckpoint::Skirmish0x105EjectBox => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::EjectBox),
            ),
            ShellCaptureCheckpoint::Skirmish0x105Eject(answer) => Some(
                skirmish::SkirmishCapture::random_map(skirmish::RandomMapTarget::Eject(answer)),
            ),
            _ => None,
        };
        if let Some(skirmish) = skirmish.as_mut() {
            skirmish.in_window(request.width, request.height);
            skirmish.on_side(request.score_fixture.side, request.player_country);
        }
        let movies = request.checkpoint.movies_target().map(|target| {
            movies::MoviesCapture::new(
                target,
                request.output_dir(),
                request.live_lan.clone(),
                request.live_online.clone(),
            )
        });
        let score = match request.checkpoint {
            ShellCaptureCheckpoint::Score0x108Steady => Some(score::ScoreTarget::Steady),
            ShellCaptureCheckpoint::Score0x108Entry(tick) => Some(score::ScoreTarget::Entry(tick)),
            ShellCaptureCheckpoint::Score0x108HoverContinue => {
                Some(score::ScoreTarget::HoverContinue)
            }
            ShellCaptureCheckpoint::Score0x108LeaveContinue => {
                Some(score::ScoreTarget::LeaveContinue)
            }
            ShellCaptureCheckpoint::Score0x108SlideOut(tick) => {
                Some(score::ScoreTarget::SlideOut(tick))
            }
            _ => None,
        }
        .map(|target| score::ScoreCapture::new(target, request.score_fixture));
        let campaign_score = match request.checkpoint {
            ShellCaptureCheckpoint::CampaignScore0x103Steady => Some(
                score::CampaignScoreCapture::new(false, request.score_fixture),
            ),
            ShellCaptureCheckpoint::CampaignEnd0xBC7Steady => Some(
                score::CampaignScoreCapture::new(true, request.score_fixture),
            ),
            ShellCaptureCheckpoint::CampaignScore0x103AnimationSequence => {
                Some(score::CampaignScoreCapture::animation_sequence())
            }
            _ => None,
        };
        Self {
            request,
            started_at: None,
            frames_seen: 0,
            readback_started: false,
            entry_sequence,
            skirmish,
            movies,
            score,
            campaign_score,
            outcome: None,
        }
    }

    pub fn request(&self) -> &ShellCaptureRequest {
        &self.request
    }

    pub fn is_entry_sequence(&self) -> bool {
        self.entry_sequence.is_some()
    }

    /// A capture frame completes the command only when this state is terminal.
    /// Ordinary stills become terminal after their first readback; the campaign
    /// animation sequence retains the event loop between its three samples.
    pub fn is_terminal(&self) -> bool {
        self.outcome.is_some()
    }

    /// First-live observes tick zero; opening captures drive exact steps through
    /// the same production runtime. Abort-return releases this ownership after
    /// its first draw so the ordinary modal/EXIT owners govern remaining frames.
    pub fn owns_simulation_steps(&self, screen: &GameScreen, sim_runtime: &SimHost) -> bool {
        self.movies
            .as_ref()
            .is_some_and(|capture| capture.owns_simulation_steps(screen, sim_runtime))
    }

    /// The live LAN and online battle observers check every committed frame,
    /// so the runtime runs one frame per render for them.
    pub fn observes_every_frame(&self) -> bool {
        self.movies
            .as_ref()
            .is_some_and(|capture| capture.observes_every_frame())
    }

    pub fn prepare_state(&mut self, host: &mut dyn ShellCaptureHost) {
        {
            let owners = host.owners_mut();
            if self.request.advanced_profile
                || matches!(
                    self.request.checkpoint,
                    ShellCaptureCheckpoint::PlayProfiles { .. }
                )
            {
                owners.settings.enable_play_profiles();
            }
            if self.request.advanced_profile {
                owners
                    .settings
                    .set_active_profile_id(crate::util::play_profiles::ADVANCED_PROFILE_ID);
            }
            if matches!(
                self.request.checkpoint,
                ShellCaptureCheckpoint::SkirmishInGameMenu(skirmish::InGameMenuTarget::CheatMenu(_))
            ) {
                owners.settings.use_launch_cheats(Some(true));
            }
            owners.settings.apply_capture_layout(
                self.request.wide_main_menu,
                self.request.skirmish_panel_map,
            );
            owners
                .match_state
                .input
                .set_cursor_position(self.request.cursor_x as f32, self.request.cursor_y as f32);
            owners
                .shell_layout
                .use_native_controls(self.request.native_shell_ui());
        }
        entry::set_wol_capture_provider(host, self.request.wol_welcome_provider());
        // As the Language list applies a pick; a language no file provides
        // fails the capture instead of drawing English under its name.
        let language = self
            .request
            .language
            .clone()
            .unwrap_or_else(|| crate::i18n::DEFAULT_LANGUAGE.to_owned());
        if !entry::use_language(host, &language) {
            self.fail(format!(
                "--language {language}: no language file provides it"
            ));
        }
        self.started_at = Some(Instant::now());
    }

    fn timeout(&self) -> Duration {
        if let Some(timeout) = self.request.timeout {
            return timeout;
        }
        if let Some(capture) = &self.skirmish {
            capture.timeout()
        } else if let Some(capture) = &self.movies {
            capture.timeout()
        } else if self.score.is_some() || self.campaign_score.is_some() {
            Duration::from_secs(60)
        } else {
            CAPTURE_TIMEOUT
        }
    }

    fn max_capture_frames(&self) -> u32 {
        if self.request.live_lan.is_none() && self.request.live_online.is_none() {
            // Campaign movies/menu frames precede the requested simulation tick.
            // Keep that presentation overhead separate from the bounded play run.
            return match self.request.checkpoint {
                ShellCaptureCheckpoint::CampaignOpening(
                    movies::OpeningTarget::SovietTick(tick)
                    | movies::OpeningTarget::SovietNavy(tick)
                    | movies::OpeningTarget::SovietFortresses(tick)
                    | movies::OpeningTarget::TriggerTrace { tick, .. },
                ) => MAX_CAPTURE_FRAMES + tick as u32,
                _ => MAX_CAPTURE_FRAMES,
            };
        }
        // Live matches keep production pacing and wait on real peers. Their
        // multi-round wall-time budget, not a still-frame limit, bounds the
        // nominal 8 ms capture loop. Retain the still-frame allowance for UI
        // and event-driven wakes; the wall deadline remains independently enforced.
        let frames = self
            .timeout()
            .as_nanos()
            .div_ceil(CAPTURE_FRAME_INTERVAL.as_nanos());
        u32::try_from(frames)
            .unwrap_or(u32::MAX)
            .saturating_add(MAX_CAPTURE_FRAMES)
    }

    fn is_online_latency(&self) -> bool {
        self.request
            .live_online
            .as_ref()
            .is_some_and(|config| config.latency)
    }

    fn check_capture_budget(&self, elapsed: Duration) -> Result<()> {
        // Latency uses the ordinary immediate redraw cadence: render count
        // no longer estimates wall time. Its existing wall deadline remains
        // mandatory even if a fast GPU produces many more than 125 draws/sec.
        let max_frames = self.max_capture_frames();
        ensure!(
            self.is_online_latency() || self.frames_seen <= max_frames,
            "shell capture exceeded {max_frames} frames"
        );
        ensure!(
            elapsed <= self.timeout(),
            "shell capture timed out after {} seconds",
            self.timeout().as_secs()
        );
        Ok(())
    }

    fn steady_ready(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        loading: &ShellLoadingView<'_>,
        maps: &Maps,
        movie_player: ShellMoviePlayerView,
        movies: &MoviesPage,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        persistence: &PersistenceState,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
    ) -> Result<bool> {
        if let Some(capture) = &self.movies {
            return capture.ready(
                platform,
                renderer,
                shell_art,
                frontend,
                loading,
                movie_player,
                movies,
                shell_layout,
                match_state,
                rules,
                process_assets,
                strings,
                persistence,
                settings,
                saved_games,
            );
        }
        if let Some(capture) = &self.score {
            return capture.ready(shell_art, frontend);
        }
        if let Some(capture) = &self.campaign_score {
            return capture.ready(shell_art, frontend, dialogs);
        }
        match &self.skirmish {
            Some(capture) => capture.ready(
                platform,
                renderer,
                shell_art,
                frontend,
                dialogs,
                loading,
                maps,
                match_state,
                rules,
                settings,
            ),
            None => {
                let mut snapshot = MainMenuCaptureSnapshot::from_state(
                    platform,
                    renderer,
                    shell_art,
                    frontend,
                    match_state,
                    rules,
                    settings,
                );
                let window = (self.request.width, self.request.height);
                if (snapshot.width, snapshot.height) == window {
                    snapshot = snapshot.scaled_as_reference();
                }
                steady_main_menu_capture_ready(snapshot)
            }
        }
    }

    pub fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
    ) -> Result<()> {
        if self.is_online_latency() {
            let (width, height) = {
                let owners = host.owners();
                let config = owners.renderer.gpu.config();
                (config.width, config.height)
            };
            ensure!(
                (width, height) == (self.request.width, self.request.height),
                "latency capture surface changed from the requested dimensions"
            );
        }
        if let Some(capture) = &mut self.skirmish {
            capture.after_present(host, rendered, self.frames_seen)?;
        }
        if let Some(capture) = &mut self.movies {
            capture.after_present(host, rendered, self.frames_seen)?;
        }
        if let Some(capture) = &mut self.score {
            capture.after_present(host, rendered, self.frames_seen)?;
        }
        if let Some(capture) = &mut self.campaign_score {
            capture.after_present(host, rendered, self.frames_seen)?;
        }
        Ok(())
    }

    pub fn should_capture_current_frame(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        loading: &ShellLoadingView<'_>,
        maps: &Maps,
        movie_player: ShellMoviePlayerView,
        movies: &MoviesPage,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        persistence: &PersistenceState,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
    ) -> Result<bool> {
        ensure!(
            self.outcome.is_none(),
            "shell capture attempted after its outcome was recorded"
        );
        let started_at = self
            .started_at
            .context("shell capture was not initialized")?;
        self.frames_seen = self.frames_seen.saturating_add(1);
        self.check_capture_budget(started_at.elapsed())?;

        if self.is_entry_sequence() {
            return Ok(false);
        }
        // The campaign page's stills are selected after its render
        // ([`Self::should_capture_after_render`]).
        if self.campaign_score.is_some() {
            return Ok(false);
        }

        ensure!(
            !self.readback_started,
            "shell capture attempted more than one readback"
        );
        let ready = self.steady_ready(
            platform,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            loading,
            maps,
            movie_player,
            movies,
            match_state,
            rules,
            process_assets,
            strings,
            persistence,
            settings,
            saved_games,
        )?;
        if ready {
            self.readback_started = true;
        }
        Ok(ready)
    }

    /// The campaign page's stills (the animation samples and the steady
    /// still) are selected after the production renderer has polled and drawn
    /// its page-local SCRA frame, so the index checked matches the final
    /// swapchain bytes submitted for readback.
    pub fn should_capture_after_render(
        &mut self,
        gpu: &GpuContext,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        rendered: PresentedShell,
    ) -> Result<bool> {
        let Some(capture) = self.campaign_score.as_mut() else {
            return Ok(false);
        };
        ensure!(
            !self.readback_started,
            "campaign score capture requested overlapping readbacks"
        );
        let should_capture = if capture.is_animation_sequence() {
            capture.should_capture_animation_frame(
                gpu,
                shell_art,
                frontend,
                shell_layout,
                rendered,
                self.frames_seen,
            )?
        } else {
            capture.should_capture_steady_frame(shell_art, frontend, dialogs)?
        };
        self.readback_started = should_capture;
        Ok(should_capture)
    }

    /// The entry tick this frame shows when it is the next one to retain; a
    /// frame drawn again within the same 30 ms tick is not retained twice.
    pub fn observe_entry_sequence_after_render(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
    ) -> Result<Option<EntrySequenceFrameIdentity>> {
        let Some(sequence) = self.entry_sequence.as_ref() else {
            return Ok(None);
        };
        ensure!(
            self.outcome.is_none(),
            "entry sequence already has an outcome"
        );
        let started_at = self
            .started_at
            .context("shell capture was not initialized")?;
        ensure!(
            started_at.elapsed() <= self.timeout(),
            "shell capture timed out after {} seconds",
            self.timeout().as_secs()
        );

        let snapshot = MainMenuCaptureSnapshot::from_state(
            platform,
            renderer,
            shell_art,
            frontend,
            match_state,
            rules,
            settings,
        );
        ensure!(
            snapshot.width == EXPECTED_WIDTH && snapshot.height == EXPECTED_HEIGHT,
            "entry sequence surface changed from 800x600"
        );
        ensure!(
            snapshot.main_menu_screen,
            "entry sequence left the main menu"
        );
        ensure!(!snapshot.shell_failed, "native main-menu shell fell back");
        ensure!(
            !snapshot.single_player_active && !snapshot.skirmish_active,
            "entry sequence is not on bare dialog 0xE2"
        );
        ensure!(
            !snapshot.modal_open && !snapshot.quit_active,
            "entry sequence cannot run with a modal or quit cascade"
        );
        ensure!(
            snapshot.cursor_x == EXPECTED_CURSOR_X as f32
                && snapshot.cursor_y == EXPECTED_CURSOR_Y as f32,
            "entry sequence cursor moved from the sealed neutral point"
        );
        ensure!(
            snapshot.first_paint_slide_active && snapshot.active_slide_is_main_menu,
            "entry sequence lost the active 0xE2 wave"
        );
        ensure!(
            snapshot.movie_loaded
                && snapshot.movie_owner_is_main_menu
                && snapshot.movie_base_is_large
                && snapshot.chrome_loaded
                && snapshot.software_cursor_active,
            "entry sequence production shell identity is incomplete"
        );
        let tick = frontend
            .chrome.first_paint_slide()
            .context("entry sequence rendered without its wave")?
            .tick();
        let identity = EntrySequenceFrameIdentity {
            tick: u8::try_from(tick).context("entry tick fits a u8")?,
        };
        if identity.tick.checked_add(1) == Some(sequence.expected_next_tick) {
            return Ok(None);
        }
        sequence.validate_next(identity)?;
        Ok(Some(identity))
    }

    pub fn record_entry_sequence_submission(
        &mut self,
        identity: EntrySequenceFrameIdentity,
        readback: PendingTextureReadback,
        submission: Option<wgpu::SubmissionIndex>,
    ) -> Result<()> {
        self.entry_sequence
            .as_mut()
            .context("entry-sequence submission used for steady capture")?
            .record(identity, readback, submission)
    }

    pub fn readback_timeout(&self) -> Result<Duration> {
        let started_at = self
            .started_at
            .context("shell capture was not initialized")?;
        let remaining = self
            .timeout()
            .checked_sub(started_at.elapsed())
            .context("shell capture timeout expired before GPU readback")?;
        ensure!(
            !remaining.is_zero(),
            "shell capture timeout expired before GPU readback"
        );
        Ok(remaining)
    }

    pub fn is_finished(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn next_wake_deadline(&self) -> Instant {
        self.next_wake_deadline_at(Instant::now())
    }

    fn next_wake_deadline_at(&self, now: Instant) -> Instant {
        if self.is_online_latency() {
            now
        } else {
            now + CAPTURE_FRAME_INTERVAL
        }
    }

    pub fn complete(
        &mut self,
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &ShellArt,
        frontend: &ShellFrontendView<'_>,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        loading: &ShellLoadingView<'_>,
        maps: &Maps,
        movies: &MoviesPage,
        movie_player: ShellMoviePlayerView,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        sfx_player: &Option<SfxPlayer>,
        persistence: &PersistenceState,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        surface_format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<()> {
        if self
            .campaign_score
            .as_ref()
            .is_some_and(score::CampaignScoreCapture::is_animation_sequence)
        {
            ensure!(
                self.readback_started,
                "campaign sequence completed without an outstanding readback"
            );
            let expected_len = usize::try_from(
                u64::from(self.request.width) * u64::from(self.request.height) * u64::from(4_u8),
            )
            .context("campaign sequence byte length does not fit usize")?;
            ensure!(
                pixels.len() == expected_len,
                "campaign sequence BGRA8 frame length mismatch: expected {expected_len}, got {}",
                pixels.len()
            );

            let final_bundle = {
                let capture = self
                    .campaign_score
                    .as_mut()
                    .expect("animation sequence has a campaign capture");
                capture.record_animation_sample(
                    shell_art,
                    frontend,
                    self.request.width,
                    self.request.height,
                    pixels,
                )?;
                if capture.animation_sequence_complete() {
                    let sample_byte_length = capture
                        .animation_sample_byte_length(self.request.width, self.request.height);
                    Some((
                        capture.animation_payload(),
                        capture.animation_manifest(
                            &self.request,
                            surface_format,
                            sample_byte_length,
                        ),
                        capture.animation_png_frames(self.request.width, self.request.height)?,
                    ))
                } else {
                    None
                }
            };
            self.readback_started = false;
            if let Some((payload, manifest, png_frames)) = final_bundle {
                let mut manifest_bytes = serde_json::to_vec_pretty(&manifest)
                    .context("serialize campaign animation capture manifest")?;
                manifest_bytes.push(b'\n');
                fs::create_dir(self.request.output_dir()).with_context(|| {
                    format!(
                        "create immutable campaign animation capture directory {}",
                        self.request.output_dir().display()
                    )
                })?;
                write_new_file(&self.request.output_dir().join("frames.bgra"), &payload)?;
                for (name, png) in png_frames {
                    write_new_file(&self.request.output_dir().join(name), &png)?;
                }
                write_new_file(
                    &self.request.output_dir().join(MANIFEST_FILE_NAME),
                    &manifest_bytes,
                )?;
                self.outcome = Some(Ok(()));
            }
            return Ok(());
        }

        ensure!(
            self.readback_started,
            "capture completed before readback started"
        );
        ensure!(
            self.outcome.is_none(),
            "capture outcome was already recorded"
        );

        let expected_len = usize::try_from(
            u64::from(self.request.width) * u64::from(self.request.height) * u64::from(4_u8),
        )
        .context("capture byte length does not fit usize")?;
        ensure!(
            pixels.len() == expected_len,
            "tight BGRA8 frame length mismatch: expected {expected_len}, got {}",
            pixels.len()
        );
        ensure!(
            self.steady_ready(
                platform,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                loading,
                maps,
                movie_player,
                movies,
                match_state,
                rules,
                process_assets,
                strings,
                persistence,
                settings,
                saved_games,
            )?,
            "capture state changed before bundle write"
        );

        let mut manifest_bytes = match (
            &self.skirmish,
            &self.movies,
            &self.score,
            &self.campaign_score,
        ) {
            (Some(capture), _, _, _) => serde_json::to_vec_pretty(&capture.manifest(
                &self.request,
                surface_format,
                pixels,
                self.frames_seen,
            )),
            (None, Some(capture), _, _) => serde_json::to_vec_pretty(&capture.manifest(
                &self.request,
                surface_format,
                pixels,
                self.frames_seen,
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                loading,
                movie_player,
                dialogs,
                match_state,
                rules,
                process_assets,
                strings,
                sfx_player,
                persistence,
                settings,
            )?),
            (None, None, Some(capture), _) => serde_json::to_vec_pretty(&capture.manifest(
                &self.request,
                surface_format,
                pixels,
                self.frames_seen,
            )),
            (None, None, None, Some(capture)) => serde_json::to_vec_pretty(&capture.manifest(
                &self.request,
                surface_format,
                pixels,
                self.frames_seen,
            )),
            (None, None, None, None) => serde_json::to_vec_pretty(&capture_manifest(
                &self.request,
                surface_format,
                pixels.len() as u64,
            )),
        }
        .context("serialize shell-capture manifest")?;
        manifest_bytes.push(b'\n');
        fs::create_dir(self.request.output_dir()).with_context(|| {
            format!(
                "create immutable shell-capture directory {}",
                self.request.output_dir().display()
            )
        })?;
        let frame_path = self.request.output_dir().join(FRAME_FILE_NAME);
        write_new_file(&frame_path, pixels)?;
        let manifest_path = self.request.output_dir().join(MANIFEST_FILE_NAME);
        write_new_file(&manifest_path, &manifest_bytes)?;

        // The bundle keeps every partial observation, but an incomplete
        // measurement must not exit as a successful capture.
        self.outcome = Some(
            match self
                .movies
                .as_ref()
                .and_then(movies::MoviesCapture::measurement_failure)
            {
                Some(failure) => Err(failure),
                None => Ok(()),
            },
        );
        Ok(())
    }

    pub fn complete_entry_sequence_after_wave(
        &mut self,
        gpu: &GpuContext,
        shell_first_paint_slide: Option<&ShellFrameWave>,
    ) -> Result<()> {
        ensure!(
            self.request.checkpoint == ShellCaptureCheckpoint::MainMenu0xE2EntrySequence,
            "entry-sequence completion used for steady capture"
        );
        ensure!(
            self.outcome.is_none(),
            "capture outcome was already recorded"
        );
        ensure!(
            shell_first_paint_slide.is_none(),
            "entry sequence completion ran before the wave cleared"
        );
        let started_at = self
            .started_at
            .context("shell capture was not initialized")?;
        let sequence = self
            .entry_sequence
            .as_mut()
            .context("entry-sequence state is unavailable")?;
        ensure!(
            sequence.expected_next_tick == ENTRY_SEQUENCE_FRAMES,
            "entry sequence completed with {} accepted ticks",
            sequence.expected_next_tick
        );
        ensure!(
            sequence.pending.len() == usize::from(ENTRY_SEQUENCE_FRAMES),
            "entry sequence completed with {} retained readbacks",
            sequence.pending.len()
        );
        sequence.completion_observed = true;
        let pending = std::mem::take(&mut sequence.pending);

        let mut payload = Vec::with_capacity(
            usize::try_from(ENTRY_SEQUENCE_BYTE_LENGTH)
                .context("entry-sequence payload length does not fit usize")?,
        );
        for (expected_tick, item) in pending.into_iter().enumerate() {
            ensure!(
                item.identity
                    == (EntrySequenceFrameIdentity {
                        tick: expected_tick as u8,
                    }),
                "entry-sequence retained readback identity changed"
            );
            let remaining = self
                .timeout()
                .checked_sub(started_at.elapsed())
                .context("entry sequence timeout expired during deferred readback")?;
            ensure!(
                !remaining.is_zero(),
                "entry sequence timeout expired during deferred readback"
            );
            let pixels = item
                .readback
                .finish(gpu.device(), item.submission, remaining)?;
            ensure!(
                pixels.len() as u64 == FRAME_BYTE_LENGTH,
                "entry-sequence tick {expected_tick} length mismatch: expected \
                 {FRAME_BYTE_LENGTH}, got {}",
                pixels.len()
            );
            payload.extend_from_slice(&pixels);
        }
        ensure!(
            payload.len() as u64 == ENTRY_SEQUENCE_BYTE_LENGTH,
            "entry-sequence payload length mismatch: expected {ENTRY_SEQUENCE_BYTE_LENGTH}, got {}",
            payload.len()
        );

        fs::create_dir(self.request.output_dir()).with_context(|| {
            format!(
                "create immutable entry-sequence directory {}",
                self.request.output_dir().display()
            )
        })?;
        write_new_file(
            &self
                .request
                .output_dir()
                .join(ENTRY_SEQUENCE_FRAMES_FILE_NAME),
            &payload,
        )?;
        let manifest = entry_sequence_manifest(&self.request, gpu.config().format);
        let mut manifest_bytes =
            serde_json::to_vec_pretty(&manifest).context("serialize entry-sequence manifest")?;
        manifest_bytes.push(b'\n');
        write_new_file(
            &self.request.output_dir().join(MANIFEST_FILE_NAME),
            &manifest_bytes,
        )?;
        self.outcome = Some(Ok(()));
        Ok(())
    }

    pub fn fail(&mut self, error: impl std::fmt::Display) {
        if self.outcome.is_none() {
            self.outcome = Some(Err(error.to_string()));
        }
    }

    pub fn take_outcome(&mut self) -> Result<()> {
        match self.outcome.take() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => bail!("{error}"),
            None => bail!("shell capture event loop exited without a completed bundle"),
        }
    }
}

fn capture_manifest<'a>(
    request: &'a ShellCaptureRequest,
    surface_format: wgpu::TextureFormat,
    byte_length: u64,
) -> CaptureManifest<'a> {
    CaptureManifest {
        schema_version: CAPTURE_SCHEMA,
        checkpoint: request.checkpoint.as_str(),
        surface: SurfaceManifest {
            width: request.width,
            height: request.height,
            format: format!("{surface_format:?}"),
            pixel_layout: "BGRA8",
            row_order: "top-left",
            bytes_per_pixel: 4,
            row_stride: request.width * 4,
        },
        cursor: CursorManifest {
            x: request.cursor_x,
            y: request.cursor_y,
            policy: "software-composited",
        },
        shell: ShellManifest {
            screen: "main-menu",
            dialog_resource_id: 0x00E2,
            movie_owner: "main-menu-0xe2",
            movie_base: "ra2ts-l",
            main_menu_shell_failed: false,
            single_player_active: false,
            skirmish_active: false,
            modal_open: false,
            quit_active: false,
            first_paint_slide_active: false,
            title_terminal_persistent: true,
        },
        frame: FrameManifest {
            path: FRAME_FILE_NAME,
            byte_length,
        },
    }
}

fn entry_sequence_manifest(
    request: &ShellCaptureRequest,
    surface_format: wgpu::TextureFormat,
) -> EntrySequenceManifest {
    let frames = (0..ENTRY_SEQUENCE_FRAMES)
        .map(|tick| EntrySequenceFrameManifest {
            tick,
            byte_offset: u64::from(tick) * FRAME_BYTE_LENGTH,
            byte_length: FRAME_BYTE_LENGTH,
        })
        .collect();
    EntrySequenceManifest {
        schema_version: ENTRY_SEQUENCE_SCHEMA,
        checkpoint: request.checkpoint.as_str(),
        surface: SurfaceManifest {
            width: request.width,
            height: request.height,
            format: format!("{surface_format:?}"),
            pixel_layout: "BGRA8",
            row_order: "top-left",
            bytes_per_pixel: 4,
            row_stride: request.width * 4,
        },
        cursor: CursorManifest {
            x: request.cursor_x,
            y: request.cursor_y,
            policy: "software-composited",
        },
        shell: EntrySequenceShellManifest {
            screen: "main-menu",
            dialog_resource_id: 0x00E2,
            movie_owner: "main-menu-0xe2",
            movie_base: "ra2ts-l",
            title_hidden_during_frames: true,
        },
        presenter_domain: "final-swapchain-after-rgb565",
        // One 0xE2 instance per capture.
        generation: 1,
        completion_observed: true,
        payload: EntrySequencePayloadManifest {
            path: ENTRY_SEQUENCE_FRAMES_FILE_NAME,
            byte_length: ENTRY_SEQUENCE_BYTE_LENGTH,
        },
        frames,
    }
}

fn write_new_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("create new capture artifact {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("write capture artifact {}", path.display()))?;
    file.flush()
        .with_context(|| format!("flush capture artifact {}", path.display()))?;
    Ok(())
}

#[derive(Serialize)]
struct CaptureManifest<'a> {
    schema_version: &'a str,
    checkpoint: &'a str,
    surface: SurfaceManifest,
    cursor: CursorManifest,
    shell: ShellManifest,
    frame: FrameManifest<'a>,
}

#[derive(Serialize)]
struct SurfaceManifest {
    width: u32,
    height: u32,
    format: String,
    pixel_layout: &'static str,
    row_order: &'static str,
    bytes_per_pixel: u32,
    row_stride: u32,
}

#[derive(Serialize)]
struct CursorManifest {
    x: u32,
    y: u32,
    policy: &'static str,
}

#[derive(Serialize)]
struct ShellManifest {
    screen: &'static str,
    dialog_resource_id: u32,
    movie_owner: &'static str,
    movie_base: &'static str,
    main_menu_shell_failed: bool,
    single_player_active: bool,
    skirmish_active: bool,
    modal_open: bool,
    quit_active: bool,
    first_paint_slide_active: bool,
    title_terminal_persistent: bool,
}

#[derive(Serialize)]
struct FrameManifest<'a> {
    path: &'a str,
    byte_length: u64,
}

#[derive(Serialize)]
struct EntrySequenceManifest {
    schema_version: &'static str,
    checkpoint: &'static str,
    surface: SurfaceManifest,
    cursor: CursorManifest,
    shell: EntrySequenceShellManifest,
    presenter_domain: &'static str,
    generation: u64,
    completion_observed: bool,
    payload: EntrySequencePayloadManifest,
    frames: Vec<EntrySequenceFrameManifest>,
}

#[derive(Serialize)]
struct EntrySequenceShellManifest {
    screen: &'static str,
    dialog_resource_id: u32,
    movie_owner: &'static str,
    movie_base: &'static str,
    title_hidden_during_frames: bool,
}

#[derive(Serialize)]
struct EntrySequencePayloadManifest {
    path: &'static str,
    byte_length: u64,
}

#[derive(Serialize)]
struct EntrySequenceFrameManifest {
    tick: u8,
    byte_offset: u64,
    byte_length: u64,
}

#[cfg(all(test, tests_app_shell_capture))]
mod tests;
