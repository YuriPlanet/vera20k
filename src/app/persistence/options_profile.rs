//! Process-owned retail Options/Video/Audio profile transaction.
//!
//! This module translates the active-YR `OptionsClass` profile boundary into
//! one ordinary Rust value. It owns exact defaults, typed `VERA.INI` loading,
//! separate game-pair resolution and frontend selection, native-shaped formatting, and the one-read /
//! one-write preservation-safe commit. Runtime consumers remain in their
//! existing app, presentation, and audio owners.

use std::io;
use std::path::Path;

use crate::app::cheat_panel::streamer::Mode as ViewerGiftsMode;
use crate::app::frontend::startup_options::{RetailStartupOptions, ScreenSize};
use crate::app::state::CapturePresentation;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::ui::chat_translation::ChatTranslation;
use crate::ui::main_menu_dialogs::options::{
    ChatBoxTopLeft, ColorVisionMode, DisplayTarget, HealthBarMode, LauncherCheckboxId,
    LeftSupportPowerLayout, LeftSupportPowerScale, SidebarColumns, SidebarSize, Zoom,
};
#[cfg(target_os = "android")]
use crate::ui::main_menu_dialogs::options::{DEFAULT_PLACEMENT_OFFSET, PLACEMENT_OFFSET_LIMIT};
use crate::ui::main_menu_shell::MainMenuTypedCode;
use crate::ui::movies_credits_shell::{MovieCatalog, MovieEntry, MovieProgress};
use crate::ui::wol_options::WolPreferences;
use crate::util::ares_launch::AresSetting;
use crate::util::ini_writer::set_ini_values;
use crate::util::kratos_launch::KratosSetting;
use crate::util::npatch_launch::NpatchSetting;

use super::options::audio::AudioVolume;
use super::profile_file;

/// How far `TeammateCursorNameX=` and `Y=` may move the name, in pixels.
const TEAMMATE_CURSOR_NAME_LIMIT: i32 = 200;

/// How many builds one Shift-click queues when `[VERA] ShiftQueueCount=` is
/// absent, and the inclusive bounds a configured value is clamped to.
///
/// Both bounds exist because `read_int` answers 0 for a present-but-nonnumeric
/// value: zero would make the click silently queue nothing, and an unbounded
/// upper end would let one press flood the strip. The maximum is the stock
/// `[General] MaximumQueuedObjects=` (29) plus the active build, so one press
/// can at most fill an otherwise empty strip; the factory's own check still
/// refuses anything beyond its real cap.
pub const DEFAULT_SHIFT_QUEUE_COUNT: u32 = 5;
pub const SHIFT_QUEUE_COUNT_RANGE: std::ops::RangeInclusive<u32> = 1..=30;

const OPTIONS_SECTION: &str = "Options";
const VIDEO_SECTION: &str = "Video";
const AUDIO_SECTION: &str = "Audio";
const WONLINE_SECTION: &str = "WOnline";
const NETWORK_SECTION: &str = "Network";
/// VERA's own display preferences. gamemd never reads this section.
const VERA_SECTION: &str = "VERA";
const VERA_OPTION_COUNT: usize = 102
    + 3 * cfg!(target_os = "android") as usize
    + cfg!(any(target_os = "windows", target_os = "macos", target_os = "linux")) as usize
    + cfg!(target_os = "horizon") as usize;

/// `[VERA] GraphicsAPI=`: the type lives with the Options window's list.
pub use crate::ui::main_menu_dialogs::options::GraphicsApi;
/// Destination units `OptionsClass__ReadFromINI` passes for NetID (`push 0xC8`).
const NET_ID_UNITS: usize = 0xC8;
/// Destination units `[VERA] Display=`'s ReadString copies into. A VERA key, so
/// the capacity is ours: a device name is at most `\\.\DISPLAY` plus a few
/// digits, and 64 leaves room for a backend that names screens differently.
const DISPLAY_CAPACITY: usize = 64;

/// Destination units `[VERA] AudioOutput=`'s ReadString copies into. A VERA key:
/// cpal prints a device as `host:id`, a WASAPI endpoint as
/// `wasapi:{0.0.0.00000000}.{guid}` (62 bytes); 256 leaves room for longer ids.
const AUDIO_OUTPUT_CAPACITY: usize = 256;
const SCREEN_SIZE_UNSET: i32 = -1;
const DEFAULT_SCREEN_WIDTH: i32 = 800;
const DEFAULT_SCREEN_HEIGHT: i32 = 600;
pub const RETAIL_SHELL_SIZE: ScreenSize = ScreenSize {
    width: 800,
    height: 600,
};
/// The size VERA opens the player's window at in place of gamemd's 800x600
/// shell, in logical units. A VERA difference: 800x600 is small on today's
/// screens. Only the window is larger; the shell's 800x600 art scales to fit
/// it (`ShellScale`) and a match takes the window's size, as at any size the
/// player drags it to.
pub const VERA_LAUNCH_WINDOW_SIZE: ScreenSize = ScreenSize {
    width: 1024,
    height: 768,
};

/// The size the player's window opens at, and the Esc menu's Set Window Size
/// button and Full Screen going off return to, for gamemd's startup shell
/// size: [`VERA_LAUNCH_WINDOW_SIZE`] for the 800x600 shell, while the 640x480
/// one a player asks for with `AllowModeToggle` stays.
pub fn player_launch_window_size(startup_shell_screen: ScreenSize) -> ScreenSize {
    if startup_shell_screen == RETAIL_SHELL_SIZE {
        VERA_LAUNCH_WINDOW_SIZE
    } else {
        startup_shell_screen
    }
}

/// The process-lifetime subset of active-YR `OptionsClass` owned by
/// `VERA.INI` `[Options]`, `[Video]`, and `[Audio]`.
///
/// Signed integer and raw volume fields deliberately retain values that are
/// unsafe or outside a current UI control's range. Consumers clamp only at
/// their platform boundary; the profile can therefore round-trip what retail
/// loaded without silently becoming a second settings authority.
#[derive(Debug, Clone, PartialEq)]
pub struct RetailOptionsProfile {
    // A spawned session may have a host-selected speed or a mission-specific
    // difficulty. Keep them available to pause/restart without changing the
    // two [Options] defaults written by formatted_sections.
    launch_speed: Option<i32>,
    launch_difficulty: Option<i32>,
    launch_cheats: Option<bool>,
    // [Options]
    game_speed: i32,
    difficulty: i32,
    camp_difficulty: i32,
    scroll_method: i32,
    scroll_rate: i32,
    auto_scroll: bool,
    detail_level: i32,
    sidebar_cameo_text: bool,
    unit_action_lines: bool,
    show_hidden: bool,
    tooltips: bool,

    // [Video]
    screen_width: i32,
    screen_height: i32,
    stretch_movies: bool,
    /// Read and retained, but deliberately omitted by the native writer. The
    /// main-menu code HIRES toggles it.
    allow_hi_res_modes: bool,
    /// Native stores this outside the contiguous Options object. The main-menu
    /// code TOGGLE toggles it; it is never serialized.
    allow_mode_toggle: bool,
    /// Read and retained, but deliberately omitted by the native writer.
    allow_vram_sidebar: bool,

    // [Audio]
    sound_volume: f32,
    voice_volume: f32,
    score_volume: f32,
    is_score_repeat: bool,
    is_score_shuffle: bool,
    sound_latency: u16,
    in_game_music: bool,

    // Indexed by MovieCatalog. YR keeps [Network] NetID (OptionsClass__ReadFromINI
    // 0x005FABA6, WriteToINI 0x005FAF9E). The two games have separate native
    // profiles, so VERA.INI keeps the RA2 campaign in [VERA] RA2MovieProgress.
    movie_progress: [MovieProgress; 2],

    // OptionsClass +0x4A/+0x54/+0x58; ReadFromINI 5FAC88..5FACDE.
    network_socket: u16,
    network_card: i32,
    network_destination: String,

    // [WOnline]'s nine WOL preferences, outside OptionsClass: the same
    // profile object (RA2MD.INI in native) `WOL_Main`'s reader `0x0077DED0` reads at every WOL
    // entry and WOL Options' writer `0x0077DFD0` writes.
    wol_preferences: crate::ui::wol_options::WolPreferences,

    // [VERA]: VERA's display preferences, not part of OptionsClass.
    /// Whether the window opens full screen. While the game runs the window
    /// itself owns this; `App::follow_window_full_screen` copies its state
    /// back every event-loop pass, so each write saves what the player sees.
    full_screen: bool,
    /// The Options page's battle zoom.
    zoom: crate::ui::main_menu_dialogs::options::Zoom,
    /// Whether battles keep gamemd's 4:3 screen shape, with bars on a window
    /// of any other shape, instead of filling the window.
    original_shape: bool,
    /// The Options page's battle sidebar size.
    sidebar: crate::ui::main_menu_dialogs::options::SidebarSize,
    /// `[VERA] SidebarColumns=`: the cameo columns the sidebar lays inside its
    /// own width, 2 to 5. Presentation only.
    sidebar_columns: crate::ui::main_menu_dialogs::options::SidebarColumns,
    /// `[VERA] YROriginalStyle=`: whether the startup splash, the menu movie,
    /// the offline Skirmish background and the LAN/WOL lobby backgrounds use
    /// Yuri's Revenge's art. Off by default, so new profiles show Red Alert
    /// 2's. Only those surfaces read it; see
    /// [`LauncherCheckboxId::YrOriginalStyle`](crate::ui::main_menu_dialogs::options::LauncherCheckboxId::YrOriginalStyle).
    yr_original_style: bool,
    /// `[VERA] MixEditionPlaylists=`: whether the music plays both editions'
    /// songs, Red Alert 2's and Yuri's Revenge's, in either edition. Off by
    /// default, so each edition plays only its own, as the original games do
    /// (`ThemeRuntime::set_edition_songs_only`).
    mix_edition_playlists: bool,
    /// `[VERA] DistanceSound=`: whether distance and the camera's height shape
    /// the battle's sound ([`crate::audio::sfx::SpatialListener`]). On by
    /// default; off, the battle has the original's sound.
    distance_sound: bool,
    /// `[VERA] SkipIntro=`: start straight at the main menu, without the logo
    /// movie, the splash and the first-run intro that `Init_Game` plays before
    /// it. Off by default, so new profiles start like gamemd. A profile from
    /// before the rename keeps its `SkipStartupLogo=` choice.
    skip_intro: bool,
    /// `[VERA] ShowStringKeys=`: the Developer page's String Keys box. On, it
    /// arms Ctrl+Alt+K, which switches every label between its text and its
    /// own string-table key. Off by default; a start with it on shows the
    /// texts until the hotkey asks for keys.
    show_string_keys: bool,
    /// `[VERA] MouseWheelZoom=`: let the mouse wheel zoom the battle's
    /// camera, continuously (`app::input::camera::wheel_zoom`). Off by
    /// default; this is a local camera preference.
    mouse_wheel_zoom: bool,
    /// `[VERA] WheelZoomStep=`: per-notch wheel zoom percentage (`1..=20`,
    /// default `4`). Personal camera feel preference; live in-match.
    wheel_zoom_step: u8,
    /// `[VERA] WheelZoomSmoothness=`: wheel zoom spring smoothness (`0..=10`,
    /// `0` = instant, default `6`). Personal camera feel preference; live in-match.
    wheel_zoom_smoothness: u8,
    /// `[VERA] ScrollWheelQueue=`: let the mouse wheel increment or decrement
    /// a mobile unit's production queue when hovering its cameo
    /// (`app::input::dispatch::sidebar_cameo_wheel`). On by default; turning it
    /// off restores gamemd's strip-only mouse wheel scrolling.
    scroll_wheel_queue: bool,
    /// `[VERA] TouchControls=`: Android's battles play with the touch
    /// overlay (`app::mobile_hud`) in place of the sidebar and the command
    /// bar. Read as each battle begins (`touch_hud::set_enabled`), so a change
    /// applies from the next battle. On by default; no other build attaches
    /// that overlay, so elsewhere it does nothing.
    touch_controls: bool,
    touch_camera_stick: bool,
    pinch_zoom: bool,
    #[cfg(target_os = "android")]
    classic_touch: bool,
    #[cfg(target_os = "android")]
    placement_offset: [i32; 2],
    /// `[VERA] RightClickOrders=`: left selects, right issues context orders,
    /// and a double-click on an object selects its type on screen (the T key's
    /// screen pass, done without the key). VERA-only input preference; off by
    /// default.
    right_click_orders: bool,
    /// `[VERA] LockCursorInMatch=` (`LOCK_CURSOR_KEY`): keep the pointer inside
    /// the game window during a match. Off unless the player turns it on, so a
    /// new install leaves the pointer free; the program that started the game
    /// may set it (`lock_cursor_override`).
    lock_cursor: bool,
    /// `[VERA] VeraIcon=`: the window, taskbar and Dock show VERA's artwork
    /// instead of Red Alert 2's red star. Off by default on the desktop, where
    /// the installed program's own icon stays the red star either way. On
    /// Android it picks the launcher icon and is on by default, matching the
    /// manifest's enabled alias: the VERA emblem on a radar (`docs/en/android.md`).
    vera_icon: bool,
    /// Desktop only. Share the activity with a running Discord client.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    discord_presence: bool,
    /// `[VERA] GraphicsAPI=`: see [`GraphicsApi`]. `auto` by default.
    graphics_api: GraphicsApi,
    /// `[VERA] HdRadar=` draws enlarged radar terrain on a finer grid
    /// independent of the stock artwork filter. Off by default.
    hd_radar: bool,
    /// `[VERA] SmoothOnlineMenus=`: VERA's online client draws its enlarged
    /// art through the smooth shader (`BatchRenderer::draw_chrome`). Off by
    /// default; presentation only.
    smooth_online_menus: bool,
    /// `[VERA] WideMainMenu=`: the main menu, Single Player, Movies & Credits, the offline
    /// Skirmish page and Options fill a window wide enough for each (their
    /// `wide` layouts).
    /// Named for the first of them. Off by default; presentation only.
    wide_main_menu: bool,
    campaign_wide_layout: bool,
    campaign_faction_colors: bool,
    campaign_wait_for_input: bool,
    group_credits_digits: bool,
    /// `[VERA] SkirmishPanelMap=`: the wide Skirmish page has its map preview
    /// in the right panel, not large under the player rows. Its Switch Layout
    /// button sets it. Off by default; presentation only.
    skirmish_panel_map: bool,
    /// `[VERA] VSync=`: the window presents in step with the display
    /// (`GpuContext::set_vsync`). On by default; untick it for lower input
    /// latency, with tearing. Presentation only.
    vsync: bool,
    /// `[VERA] RenderInterpolation=`: draw moving units between logic frames.
    render_interpolation: bool,
    /// `[VERA] HighRefreshRateInBattle=`: allow battlefield draws at the monitor's refresh rate.
    high_refresh_rate_in_battle: bool,
    /// `[VERA] HdMapPreviews=`: the setup screens' map preview shows VERA's
    /// own drawing of the whole map (`app::map_picture`) in place of
    /// the map's `[PreviewPack]` picture. On by default; presentation only.
    hd_map_previews: bool,
    /// `[VERA] HouseColorStrength=`: how strongly VERA boosts the `[Colors]`
    /// team-color bands, 1 (gamemd's own ramps) through 10. Presentation only:
    /// it never reaches simulation state, and a battle reads it when its
    /// colours are built. Clamped by `STRENGTH_MIN..=STRENGTH_MAX`.
    house_color_strength: u8,
    /// `[VERA] ShiftQueue=`: whether a Shift-click on a mobile strip queues
    /// [`Self::shift_queue_count`] builds: the Options page's Shift-Click
    /// Batch Queue. Off by default, so Shift + left click queues one copy as
    /// in gamemd, whose left-click ignores Shift (`0x006AAD66` reads the
    /// modifier for the right button only).
    shift_queue: bool,
    /// `[VERA] ShiftQueueCount=`: how many builds one Shift-click queues on a
    /// mobile strip while [`Self::shift_queue`] is on. VERA's own convenience;
    /// gamemd never reads this section. Clamped by [`SHIFT_QUEUE_COUNT_RANGE`].
    shift_queue_count: u32,
    /// `[VERA] AutoRepair=`: the Options page's Auto Repair box. On, the
    /// player's own game sends the ordinary Repair order for each of their
    /// damaged buildings (`app::input::auto_repair`, `docs/en/auto-repair.md`).
    /// A local input preference: nothing in the rules or on the network
    /// changes. Off by default, so buildings wait for the wrench as in gamemd.
    auto_repair: bool,
    /// `[VERA] MinimapBeacons=`: the Options page's Minimap Beacons box. On,
    /// a left click on the radar in Place Beacon mode, with nothing selected,
    /// places the beacon at that cell (`app::input::radar`,
    /// `docs/en/minimap-beacons.md`); gamemd's radar answers that click with no
    /// action and only recentres the view. A local input preference: the
    /// beacon travels as the ordinary beacon record. Off by default.
    minimap_beacons: bool,
    /// `[VERA] TeammateCursors=`: the Options page's Teammate Cursors box. On,
    /// an online or LAN match shows where the players sharing the local
    /// House (shared starts) point and what they select, and sends them the
    /// local pointer and selection
    /// (`app::match_runtime::teammate_cursors`,
    /// `docs/en/teammate-cursors.md`). Client presentation only: no sim, state
    /// hash or replay reads it. On by default.
    teammate_cursors: bool,
    /// `[VERA] TeammateCursorNameX=` and `TeammateCursorNameY=`: where a
    /// teammate cursor's name box starts, in pixels right of and below the
    /// pointed-at pixel at normal zoom, each within ±[`TEAMMATE_CURSOR_NAME_LIMIT`].
    /// `VERA.INI` only.
    teammate_cursor_name: [i32; 2],
    /// `[VERA] TerrainDeformation=`: the skirmish Game Options' Terrain Deformation
    /// box. Explosions dent open ground as in Tiberian Sun and a nuke leaves a
    /// crater (`docs/en/terrain-deformation.md`). Unlike the presentation boxes it
    /// changes the rules each new game reads, so online peers must agree on it
    /// ([`crate::rules::personal_rules::PersonalRules::set_terrain_deformation`]).
    /// Off by default.
    terrain_deformation: bool,
    /// `[VERA] CheatRpc=`: start the local JSON-RPC endpoint automatically when
    /// an offline cheat match begins.
    cheat_rpc: bool,
    /// `[VERA] SkirmishCheats=` enables the command line in offline skirmish.
    skirmish_cheats: bool,
    /// Automatically open Viewer Gifts at the start of an offline skirmish.
    viewer_gifts: bool,
    /// Last explicit mode choice. Independent of opening the window or going live.
    viewer_gifts_mode: Option<ViewerGiftsMode>,
    /// `[VERA] SuperweaponLimit=`: the skirmish Game Options' Superweapon Limit.
    /// Each superweapon may be built that many times and each building
    /// charges its own shot (`docs/en/superweapon-limit.md`). Like Terrain
    /// Deformation it changes the rules each new game reads
    /// ([`crate::rules::personal_rules::PersonalRules::set_superweapon_limit`]).
    /// 0, off, by default; read as
    /// [`crate::rules::personal_rules::admitted_superweapon_limit`] admits it.
    superweapon_limit: u8,
    /// Optional Skirmish production queue size, including the active item.
    production_queue_limit: i32,
    /// `[VERA] CrateMaximum=`, `CrateMinimum=` and `CrateRegen=`: the skirmish
    /// Game Options' crate count and regeneration overrides. 0 keeps the
    /// scenario's own `[CrateRules]` value
    /// ([`crate::rules::personal_rules::PersonalRules::set_crate_maximum`] and
    /// its siblings).
    crate_maximum: i32,
    crate_minimum: i32,
    crate_regen_minutes: i32,
    /// `[VERA] TiberiumValuePercent=` and `TiberiumGrowthPercent=`: scaling of
    /// every `[Tiberiums]` variety's value and growth/spread timers. 100 keeps
    /// the scenario's own rules; 0 growth stops both growth and spread.
    tiberium_value_percent: u16,
    tiberium_growth_percent: u16,
    /// `[VERA] SuperweaponLimits=`: the Game Options' Superweapons page, the
    /// most of each superweapon one house may hold and 0 to keep that
    /// superweapon out of the game. `Name=Value` pairs, read by
    /// [`crate::rules::personal_rules::parse_superweapon_limits`].
    superweapon_limits: std::collections::BTreeMap<String, u8>,
    /// `[VERA] FixOriginalBugs=`: the skirmish Game Options' Fix Original
    /// Gameplay Bugs box. The original engine's gameplay bugs and rules data
    /// slips that VERA has fixes for play fixed
    /// (`docs/en/original-bug-fixes.md`). Like Terrain Deformation it changes
    /// the rules each new game reads
    /// ([`crate::rules::personal_rules::PersonalRules::set_fix_original_bugs`]).
    /// Off by default.
    fix_original_bugs: bool,
    /// `[VERA] UnitRebalance=`: the skirmish and multiplayer Game Options'
    /// Unit Rebalance box (`PersonalRules::set_unit_rebalance`). Off by
    /// default.
    unit_rebalance: bool,
    /// `[VERA] DropshipLoadout=`: the skirmish Game Options' Dropships box
    /// (`PersonalRules::set_dropship_loadout`). Off by default.
    dropship_loadout: bool,
    /// [VERA] RetailPathfinding remembers the skirmish choice only.
    retail_pathfinding: bool,
    /// `[VERA] WasmBudget=`: the Wasm mod module's operations per frame in
    /// place of the mod's own (RFC 0001 15.4); 0, the mod's, by default.
    wasm_budget: u32,
    /// `[VERA] AutomationAllowed=`: allow Wasm client modules (including a
    /// player co-pilot) to send automated orders without a direct player
    /// input event (RFC 0001 6i). Off by default; online rooms set this per
    /// room rather than per client.
    automation_allowed: bool,
    /// `[VERA] Copilot=`: file name of the player-installed co-pilot module
    /// in `<settings_dir>/Copilots/` (`ui.wasm`, RFC 0001 6i / 10). Empty
    /// (off) by default; local preference only, never enters rules digest.
    copilot: String,
    /// `[VERA] AutosaveMinutes=`: an offline match is saved every this many
    /// minutes of play (`persistence::autosave`), 0 never. 0 by default;
    /// read clamped to 0..=60.
    autosave_minutes: u8,
    /// `[VERA] SaveCompression=`: compress the body of newly written saves
    /// (`sim::snapshot::storage`), keeping their header clear for the Load page.
    /// Off by default, so existing saves stay byte-for-byte as gamemd wrote
    /// them; older and plain saves are still read either way.
    save_compression: bool,
    /// `[VERA] SoloSkirmish=`: Start accepts a skirmish that has fewer than two
    /// sides for an undisturbed test match — either no AI row enabled, or every
    /// enabled AI on the local player's own explicit team. Off by default, so
    /// retail's "at least two players" and "more than one team" gates stay.
    solo_skirmish: bool,
    /// `[VERA] MovieSubtitleOutline=`: draw a one-movie-pixel dark stroke under
    /// movie subtitles, so dark cue colours and pale text over bright frames
    /// stay legible. Off by default: retail draws subtitles in one flat colour
    /// and this option changes that look (`docs/en/movie-subtitles.md`).
    movie_subtitle_outline: bool,
    /// `[VERA] CommanderFeedback=`: draw the computer opponents' skirmish
    /// talking-head clips and their subtitles. On by default so a stock
    /// profile shows them; it is a presentation switch only — the house keeps
    /// its personality and its trigger weights either way, and the simulation
    /// never reads it.
    commander_feedback: bool,
    /// `[VERA] CustomEndGameBanner=`: the match's own verdict, shown where the
    /// match is decided — the country's `VictoryArt=`/`DefeatArt=` picture
    /// drawn over the tactical view where the retail `GRFXTXT` banner sits,
    /// and its `VictoryMusic=`/`DefeatMusic=` theme started with it. Off by
    /// default like every VERA extra, so the retail banner shows and the battle
    /// theme runs on until VERA.INI or a mod's Play Profile turns it on; no menu
    /// shows it. Presentation only: the simulation never reads it, and the score
    /// page has its own switch below.
    custom_end_game_banner: bool,
    /// `[VERA] CustomEndGameScore=`: the score page's own picture and theme —
    /// `VictoryArt=`/`DefeatArt=` as its background instead of the side's, and
    /// `VictoryMusic=`/`DefeatMusic=` as its theme instead of the side's
    /// `WinTheme`/`LoseTheme`. Separate from the verdict switch so a player can
    /// keep one and drop the other. Presentation only.
    custom_end_game_score: bool,
    /// `[VERA] CustomEndGameMovie=`: let a destroyed computer commander's
    /// losing clip finish before the card and the score page. The simulation
    /// still publishes the result on its own frame; only the exit waits. Off
    /// restores gamemd's immediate handoff, which cuts the clip. Presentation
    /// only, and skirmish only: the clip layer's own `CommanderFeedback=`
    /// switch still decides whether clips exist at all.
    custom_end_game_movie: bool,
    /// `[VERA] HealthBars=`: which objects draw the health strip besides
    /// gamemd's selected/hovered pair, as a
    /// [`HealthBarMode`](crate::ui::main_menu_dialogs::options::HealthBarMode)
    /// value. Defaults to the native rule. Client presentation only: the
    /// simulation never reads it, and the profile writer round-trips the value.
    health_bars: crate::ui::main_menu_dialogs::options::HealthBarMode,
    /// `[VERA] Ares=Auto|On|Off`: the Ares extension setting
    /// (`util::ares_launch::AresSetting`). Read at start, like the mod: a
    /// change applies from the next start. Auto keeps the game's data in
    /// charge; an unknown value reads as Auto.
    ares: crate::util::ares_launch::AresSetting,
    /// `[VERA] Kratos=Auto|On|Off`: the Kratos extension setting
    /// (`util::kratos_launch::KratosSetting`). Read at start, like the mod: a
    /// change applies from the next start. Auto keeps the game's data in
    /// charge; an unknown value reads as Auto.
    kratos: crate::util::kratos_launch::KratosSetting,
    /// `[VERA] NPatch=Auto|On|Off`: the NPatch extension setting
    /// (`util::npatch_launch::NpatchSetting`). Read at start, like the other
    /// extension settings: a change applies from the next start. Auto keeps
    /// the game's data in charge, including `[General] NPatch=`; an unknown
    /// value reads as Auto.
    npatch: crate::util::npatch_launch::NpatchSetting,
    /// `[VERA] Phobos=Auto|On|Off`: the Phobos extension setting
    /// (`util::phobos_launch::PhobosSetting`). Read at start, like the other
    /// extension settings: a change applies from the next start. Auto keeps
    /// the game's data in charge, including `[General] Phobos=`; an unknown
    /// value reads as Auto.
    phobos: crate::util::phobos_launch::PhobosSetting,
    /// `[VERA] RA2Mode=`: the player's saved edition (docs/en/ra2-mode.md).
    /// On, the game plays original Red Alert 2 from the installation's
    /// non-md files (`util::ra2_launch`). Read at start, like the Ares
    /// setting: a change applies from the next start. Off by default.
    ra2_mode: bool,
    /// `[VERA] DiagnosticLogs=`: on Horizon (Switch), enables verbose SD-card
    /// info logging and periodic in-match diagnostic scans. Off by default.
    diagnostic_logs: bool,
    /// `[VERA] ColorVisionMode=`: the whole-viewport colour-vision filter, as
    /// a [`ColorVisionMode`](crate::ui::main_menu_dialogs::options::ColorVisionMode)
    /// value. `Off` keeps the retail image. Client presentation only: the
    /// final frame pass reads it live, and the simulation never sees it.
    color_vision: crate::ui::main_menu_dialogs::options::ColorVisionMode,
    /// `[VERA] HdArtWithPack=`: HD art (`render::hd_switch`), the art of the
    /// running mod's HD art pack over the world, on by default; the Options
    /// list and the HD art key (Page Up) set it. Client presentation only: the
    /// frame reads it live, and the simulation never sees it.
    hd_art_on: bool,
    // [VERA] Font, used only by client presentation.
    font: crate::ui::main_menu_dialogs::options::ClientFont,
    /// `[VERA] TranslateChat=` and `TranslateMatches=`: the language other
    /// players' online chat is translated into (off by default) and whether
    /// a match's chat is too (on by default). Only the online lobby's Options
    /// page changes them, and writes them alone
    /// ([`Self::commit_chat_translation`]).
    chat_translation: crate::ui::chat_translation::ChatTranslation,
    /// `[VERA] Language=`: the tag of the interface language the player chose
    /// ([`crate::i18n`]); `None`, the default, follows the system's languages.
    /// Only the Language list changes it; Options' accept writes it out.
    language: Option<String>,
    /// `[VERA] SkipUpdate=`: the release the player chose to skip when the
    /// updater offered it; empty, the default, offers every newer release.
    /// Only the updater changes it ([`Self::commit_skipped_update`]).
    skipped_update: String,
    /// `[VERA] OnlineName=`: the name of the last successful online sign-in,
    /// as a guest or an account; empty, the default, until one succeeds.
    /// A successful sign-in sets it and deleting that account clears it.
    online_name: String,
    /// `[VERA] OnlineLocale=`: the country (`WOL:Locale%02d`) the player chose
    /// on their player card, which every online sign-in sends; 0, the
    /// default, sends none. Only that card changes it
    /// ([`Self::commit_online_locale`]).
    online_locale: i32,
    /// `[VERA] Display=`: the screen the game opens on, by the window system's
    /// own name (`\\.\DISPLAY1`). Absent or empty means the system's choice,
    /// which is how every earlier build behaved. A name no longer attached
    /// stays here and opens on the system's choice, like [`Self::zoom`]'s
    /// unknown steps.
    display: crate::ui::main_menu_dialogs::options::DisplayTarget,
    /// `[VERA] AudioOutput=`: the output device the player picked in Options,
    /// as cpal names it; empty follows the system default. A device unplugged
    /// now stays here and plays on the default until it is back
    /// (`audio::output_health`).
    audio_output: String,
    /// `[VERA] DetailedEvaText=`: VERA-only accessibility text. When on, the
    /// app posts a line naming the unit or building behind EVA lines whose
    /// voice never names it. Client presentation only: no sim, audio, state
    /// hash or network protocol reads it. Off by default.
    detailed_eva_text: bool,
    /// `[VERA] EvaNotificationCompensation=`: accessibility audio throttle
    /// level (`0` = Off, `1` = Low, `2` = Medium, `3` = High). Client
    /// presentation only: gates only EVA audio feedback while radar pings and
    /// text notifications remain intact. Off by default.
    eva_notification_compensation: u8,
    /// `[VERA] ConvenienceHelp=`: VERA's umbrella switch for the quick status
    /// rows drawn as extra world tags — building repair and ammo reload today,
    /// more convenience lines later. Client presentation only: no sim, audio,
    /// state hash or network protocol reads it. Off by default.
    convenience_help: bool,
    /// `[VERA] BuildingProductionQueue=`: a BuildingType PRODUCE queues
    /// behind a running or completed building instead of being dropped or
    /// abandoning the held product. The next building starts only after the
    /// held one is placed. A rule switch (`rules::personal_rules`): offline
    /// scenarios read it as `[General] BuildingProductionQueue=yes`; network
    /// rooms play without it. Off by default, so gamemd play is unchanged.
    building_production_queue: bool,
    /// `[VERA] CompactSuperTimers=`: the battlefield's super weapon timer
    /// list shows at most six lines, the player's own first, with an arrow
    /// that opens and scrolls the rest
    /// (`app::presentation::super_timers::TimerDock`). Off by default, so the
    /// list stacks every line as gamemd does (`TacticalClass::Draw`
    /// `0x006D4941..0x006D4B25`). Client presentation only.
    compact_super_timers: bool,
    /// `[VERA] GroupedSuperTimers=`: the timer list shows one line per
    /// team and super weapon type, with how many are ready and the nearest
    /// countdown, in place of one line per Super
    /// (`app::presentation::super_timer_groups`). Takes precedence over
    /// `CompactSuperTimers`. Off by default, so the list stacks every line
    /// as gamemd does. Client presentation only.
    grouped_super_timers: bool,
    /// `[VERA] SuperweaponBuildingTimers=`: every building that provides one
    /// of the player's super weapons draws its countdown above itself
    /// (`app::presentation::ui_overlays`). A scenario starts from this value
    /// and the match's hotkey command flips it, writing the choice back here;
    /// the Options page keeps no box for it. Off by default, so the
    /// battlefield shows only gamemd's labels. Client presentation only.
    superweapon_building_timers: bool,
    /// `[VERA] ExperimentalMaster=`: the switch over the Experimental page's
    /// experimental gameplay and UI features. Off by default; while off every
    /// feature under it is off and the page keeps their boxes as they were.
    experimental_master: bool,
    /// `[VERA] SidebarSixTabs=`: the sidebar splits its Vehicles tab into
    /// Vehicles, Aircraft and Naval tabs (`render::sidebar_chrome_six_tabs`),
    /// while `experimental_master` holds. Off by default. Client presentation
    /// only: each player picks their own, outside the game's sync.
    sidebar_six_tabs: bool,
    /// `[VERA] PerFactoryQueues=`: every factory building has its own
    /// production queue (`sim::production::per_factory`), while
    /// `experimental_master` holds. Off by default. A rule switch
    /// (`rules::personal_rules`): offline scenarios read it as `[General]
    /// PerFactoryQueues=yes`; network rooms and a launcher's network matches
    /// play without it.
    per_factory_queues: bool,
    /// `[VERA] TouchHudCompactDrawers=`: in 6-tab mode on Android, keep the
    /// non-production Touch HUD drawers (Orders, Teams, Units, Powers) on the
    /// 4-tab width rules instead of stretching them to 6-tab width. On by
    /// default while `effective_six_tabs()` holds.
    touch_hud_compact_drawers: bool,
    /// `[VERA] LeftSupportPowerBar=`: moves support powers and superweapons
    /// to an unlimited multi-column C&C 3-style left sidebar (1 slot per
    /// provider building), while `experimental_master` holds. Off by default.
    /// Client presentation only: outside the game's simulation and sync.
    left_support_power_bar: bool,
    /// `[VERA] LeftSupportPowerLayout=`: `split` (default) or `flow` column
    /// arrangement for the experimental left support powers sidebar.
    left_support_power_layout: LeftSupportPowerLayout,
    /// `[VERA] LeftSupportPowerScale=`: `75` (default) or `100` percent cameo
    /// scale for the experimental left support powers sidebar.
    left_support_power_scale: LeftSupportPowerScale,
    /// `[VERA] LeftSupportPowerNumbers=`: show `#1..#N` silo index badges on
    /// multi-silo slots in the experimental left support powers sidebar.
    /// Default off.
    left_support_power_numbers: bool,
    /// `[VERA] ChatBox=`: a tabbed chat box at the bottom left during
    /// matches, while `experimental_master` holds. Off by default. Client
    /// presentation only.
    chat_box: bool,
    /// `[VERA] ChatBoxTopLeft=`: `system` (default), `classic` or `hidden`,
    /// what the original top-left message area shows while the chat box is on.
    chat_box_top_left: ChatBoxTopLeft,
    /// `[VERA] BuildPerimeter=`: draw the build area perimeter when placing a
    /// building. Client presentation only.
    build_perimeter: bool,
    /// `[VERA] PlacementPreview=`: draw a translucent preview of the selected
    /// building when placing buildings. Client presentation only; default off.
    placement_preview: bool,
    /// `[VERA] UpgradeSymbols=`: symbols of a unit's upgrade crate levels
    /// under it and a pop-up when it gains one. Client presentation only.
    /// Default on.
    upgrade_symbols: bool,
    /// Keep the previous selection for compatibility. Loading it does not enable profiles.
    active_profile: String,
    play_profiles_enabled: bool,
}

/// The two process-start products obtained from one physical `VERA.INI`
/// snapshot.
///
/// Native resolves the game preference after an early Video read, separately
/// selects the frontend window, then rereads the complete profile later.
/// Keeping both products explicit prevents game settings from sizing the shell.
#[derive(Debug, Clone, PartialEq)]
pub struct RetailOptionsLoad {
    pub retained_profile: RetailOptionsProfile,
    pub startup_shell_screen: ScreenSize,
}

impl Default for RetailOptionsProfile {
    fn default() -> Self {
        // Retail provenance: Options profile defaults —
        // `OptionsClass__SetDefaults` @ `0x005FA350`.
        Self {
            launch_speed: None,
            launch_difficulty: None,
            launch_cheats: None,
            game_speed: 3,
            difficulty: 1,
            // Native relies on the static object's zero initialization for
            // this one persisted field rather than storing it in the body.
            camp_difficulty: 0,
            scroll_method: 0,
            scroll_rate: 3,
            auto_scroll: true,
            detail_level: 2,
            sidebar_cameo_text: true,
            unit_action_lines: true,
            show_hidden: false,
            tooltips: true,
            screen_width: SCREEN_SIZE_UNSET,
            screen_height: SCREEN_SIZE_UNSET,
            stretch_movies: false,
            allow_hi_res_modes: false,
            allow_mode_toggle: false,
            allow_vram_sidebar: false,
            sound_volume: 0.7,
            voice_volume: 0.7,
            score_volume: 0.4,
            is_score_repeat: false,
            is_score_shuffle: false,
            sound_latency: 9,
            in_game_music: true,
            movie_progress: [MovieProgress::default(); 2],
            network_socket: u16::MAX,
            network_card: 0,
            network_destination: String::new(),
            wol_preferences: Default::default(),
            full_screen: false,
            zoom: crate::ui::main_menu_dialogs::options::Zoom::Auto,
            original_shape: false,
            sidebar: crate::ui::main_menu_dialogs::options::SidebarSize::Normal,
            sidebar_columns: crate::ui::main_menu_dialogs::options::SidebarColumns::Two,
            yr_original_style: false,
            mix_edition_playlists: false,
            distance_sound: true,
            skip_intro: false,
            show_string_keys: false,
            mouse_wheel_zoom: false,
            wheel_zoom_step: crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_STEP_DEFAULT,
            wheel_zoom_smoothness:
                crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_SMOOTHNESS_DEFAULT,
            scroll_wheel_queue: false,
            touch_controls: true,
            touch_camera_stick: true,
            pinch_zoom: true,
            #[cfg(target_os = "android")]
            classic_touch: false,
            #[cfg(target_os = "android")]
            placement_offset: DEFAULT_PLACEMENT_OFFSET,
            right_click_orders: false,
            lock_cursor: false,
            vera_icon: cfg!(target_os = "android"),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            discord_presence: true,
            graphics_api: GraphicsApi::Auto,
            hd_radar: false,
            smooth_online_menus: false,
            wide_main_menu: false,
            campaign_wide_layout: false,
            campaign_faction_colors: false,
            campaign_wait_for_input: false,
            group_credits_digits: false,
            skirmish_panel_map: false,
            vsync: true,
            render_interpolation: true,
            high_refresh_rate_in_battle: false,
            hd_map_previews: true,
            house_color_strength: crate::rules::house_colors::STRENGTH_RETAIL,
            shift_queue: false,
            auto_repair: false,
            ra2_mode: false,
            diagnostic_logs: false,
            minimap_beacons: false,
            teammate_cursors: true,
            teammate_cursor_name: [23, 17],
            shift_queue_count: DEFAULT_SHIFT_QUEUE_COUNT,
            terrain_deformation: false,
            fix_original_bugs: false,
            unit_rebalance: false,
            dropship_loadout: false,
            retail_pathfinding: false,
            cheat_rpc: false,
            skirmish_cheats: false,
            viewer_gifts: false,
            viewer_gifts_mode: None,
            superweapon_limit: 0,
            production_queue_limit: 0,
            crate_maximum: 0,
            crate_minimum: 0,
            crate_regen_minutes: 0,
            tiberium_value_percent: 100,
            tiberium_growth_percent: 100,
        superweapon_limits: std::collections::BTreeMap::new(),
            wasm_budget: 0,
            automation_allowed: false,
            copilot: String::new(),
            autosave_minutes: 0,
            save_compression: false,
            solo_skirmish: false,
            movie_subtitle_outline: false,
            commander_feedback: true,
            custom_end_game_banner: false,
            custom_end_game_score: false,
            custom_end_game_movie: false,
            health_bars: crate::ui::main_menu_dialogs::options::HealthBarMode::Vanilla,
            ares: crate::util::ares_launch::AresSetting::Auto,
            kratos: crate::util::kratos_launch::KratosSetting::Auto,
            npatch: crate::util::npatch_launch::NpatchSetting::Auto,
            phobos: crate::util::phobos_launch::PhobosSetting::Auto,
            color_vision: crate::ui::main_menu_dialogs::options::ColorVisionMode::Off,
            hd_art_on: true,
            font: Default::default(),
            chat_translation: Default::default(),
            language: None,
            skipped_update: String::new(),
            online_name: String::new(),
            online_locale: 0,
            display: crate::ui::main_menu_dialogs::options::DisplayTarget::Auto,
            audio_output: String::new(),
            detailed_eva_text: false,
            eva_notification_compensation:
                crate::ui::main_menu_dialogs::options::EVA_NOTIFICATION_COMPENSATION_DEFAULT,
            convenience_help: false,
            building_production_queue: false,
            compact_super_timers: false,
            grouped_super_timers: false,
            superweapon_building_timers: false,
            experimental_master: false,
            sidebar_six_tabs: false,
            per_factory_queues: false,
            touch_hud_compact_drawers: true,
            left_support_power_bar: false,
            left_support_power_layout: LeftSupportPowerLayout::default(),
            left_support_power_scale: LeftSupportPowerScale::default(),
            left_support_power_numbers: false,
            chat_box: false,
            chat_box_top_left: ChatBoxTopLeft::default(),
            build_perimeter: true,
            placement_preview: false,
            upgrade_symbols: true,
            active_profile: String::new(),
            play_profiles_enabled: false,
        }
    }
}

/// Fully formatted owned sections, in native write order.
///
/// The read-only Video `Allow*` values are intentionally absent. Keeping the
/// groups explicit makes it impossible for the filesystem transaction to
/// accidentally emit a partially modeled settings snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedProfileSections {
    pub options: [(&'static str, String); 11],
    pub video: [(&'static str, String); 3],
    pub audio: [(&'static str, String); 7],
    pub network: [(&'static str, String); 4],
    /// VERA's own section, written after the native ones.
    /// Android also stores the gesture choice and the two targeting offsets.
    /// Desktop also stores whether to share activity on Discord.
    /// Horizon also stores whether verbose SD diagnostic logs are enabled.
    pub vera: [(&'static str, String); VERA_OPTION_COUNT],
}

impl RetailOptionsLoad {
    /// Replay startup with no profile snapshot.
    ///
    /// This is used when configuration is unavailable and by sealed capture
    /// after passing exact constructor defaults instead of operator argv.
    pub fn without_settings(startup: &RetailStartupOptions) -> Self {
        Self::from_ini_snapshot(startup, None)
    }

    /// Read and parse one physical `VERA.INI` snapshot, then replay native's
    /// early Video-only read and later complete profile read over it.
    ///
    /// Missing/unreadable/malformed input is non-fatal and follows the same
    /// no-snapshot path. Capture callers intentionally use
    /// [`Self::without_settings`] so user profile state cannot contaminate sealed
    /// capture output.
    pub fn from_settings(ra2_dir: &Path, startup: &RetailStartupOptions) -> Self {
        Self::from_settings_with(ra2_dir, startup, |path| {
            crate::util::file_system::read(path)
        })
    }

    /// Injectable form of [`Self::from_settings`] used to prove that both
    /// semantic reads share one physical filesystem read.
    fn from_settings_with<Read>(ra2_dir: &Path, startup: &RetailStartupOptions, read: Read) -> Self
    where
        Read: FnOnce(&Path) -> io::Result<Vec<u8>>,
    {
        let path = profile_file::path(ra2_dir);
        let bytes = match read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Self::without_settings(startup);
            }
            Err(error) => {
                log::warn!(
                    "Could not read {} for retail options: {error}",
                    path.display()
                );
                return Self::without_settings(startup);
            }
        };
        let ini = match IniFile::from_bytes(&bytes) {
            Ok(ini) => ini,
            Err(error) => {
                log::warn!(
                    "Could not parse {} for retail options: {error}",
                    path.display()
                );
                return Self::without_settings(startup);
            }
        };
        Self::from_ini_snapshot(startup, Some(&ini))
    }

    pub fn from_ini_snapshot(startup: &RetailStartupOptions, ini: Option<&IniFile>) -> Self {
        let mut retained_profile = RetailOptionsProfile::from_startup(startup);

        // Retail provenance: WinMain's pre-window Video-only read and paired
        // fallback — `WinMain` @ `0x006BB9A0`, branch
        // `0x006BD94A..0x006BD9B5`.
        if let Some(ini) = ini {
            retained_profile.apply_startup_video_ini(ini);
        }
        retained_profile.resolve_screen_size();
        // WinMain 006BD9B5 selects the independent shell pair A8EB8C/90
        // (defaults 800x600 at 005FA3D0), not the configured game pair.
        // Explicit AllowModeToggle takes the separate 640x480 startup branch.
        let allow_mode_toggle = ini
            .and_then(|ini| ini.section(VIDEO_SECTION))
            .is_some_and(|video| video.read_bool("AllowModeToggle", false));
        let startup_shell_screen = if allow_mode_toggle {
            ScreenSize {
                width: 640,
                height: 480,
            }
        } else {
            RETAIL_SHELL_SIZE
        };

        // Retail provenance: the complete `OptionsClass__ReadFromINI` @
        // `0x005FA620`, called by `Init_Game` at `0x0052C630`. Reusing the
        // parsed immutable snapshot preserves the ordering without introducing
        // a second filesystem authority.
        if let Some(ini) = ini {
            retained_profile.apply_ini(ini);
        }

        Self {
            retained_profile,
            startup_shell_screen,
        }
    }

    /// Apply the launcher's Lock Cursor override (`?lock-cursor=on|off` in the
    /// browser, `VERA20K_LOCK_CURSOR=on|off` on desktop) for a non-capture
    /// player launch. Returns true when it changed the retained profile so the
    /// caller can persist it.
    pub fn apply_lock_cursor_override(&mut self) -> bool {
        let Some(on) = lock_cursor_override() else {
            return false;
        };
        let changed = self.retained_profile.lock_cursor != on;
        self.retained_profile.lock_cursor = on;
        changed
    }
}

impl RetailOptionsProfile {
    pub fn unlocked_movies(&self, catalog: MovieCatalog) -> Vec<MovieEntry> {
        catalog.entries(self.movie_progress[catalog as usize])
    }

    pub fn note_movie_played(&mut self, catalog: MovieCatalog, stem: &str) {
        catalog.note_played(&mut self.movie_progress[catalog as usize], stem);
    }

    /// The YR Original Style box as this start plays it. RA2 Mode paints the
    /// shell with RA2 art: the YR style (GLSMD.PAL / GLSLMD.SHP, the
    /// Cooperative setup art, the YR menu movie) lives in md archives RA2
    /// Mode does not mount, so honouring `YROriginalStyle=yes` would leave the
    /// splash, menu and lobby without their art. The saved choice is kept for
    /// a start without RA2 Mode.
    pub fn plays_yr_original_style(&self) -> bool {
        self.yr_original_style && !crate::util::ra2_launch::enabled()
    }

    /// Whether the music mixes both editions' songs (`[VERA]
    /// MixEditionPlaylists=`); off, each edition plays only its own.
    pub fn mixes_edition_playlists(&self) -> bool {
        self.mix_edition_playlists
    }

    /// Whether distance and the camera's height shape the battle's sound
    /// (`[VERA] DistanceSound=`); off, it is the original's. Captures, among
    /// them replay videos, keep the original's, which retail comparisons check.
    pub fn plays_distance_sound(&self, capture: Option<&CapturePresentation>) -> bool {
        capture.is_none() && self.distance_sound
    }

    /// `OptionsClass::Set_Score_Volume` at `0x005FA4A0` stores an upper-only
    /// clamped f32. Reuse the INI reader's normalization so live setters retain
    /// negative and unordered inputs instead of copying the output clamp.
    fn set_score_volume(&mut self, value: f64) {
        self.score_volume = upper_only_volume(value);
    }

    /// Seed native constructor defaults with the screen fields already chosen
    /// by the command-line switch pass.
    ///
    /// A later INI read uses these values as its per-key defaults, so a present
    /// profile key overrides the switch while a missing key leaves it intact.
    pub fn from_startup(startup: &RetailStartupOptions) -> Self {
        Self {
            screen_width: startup.screen_width,
            screen_height: startup.screen_height,
            ..Default::default()
        }
    }

    /// Apply only the two Video fields read before window creation.
    fn apply_startup_video_ini(&mut self, ini: &IniFile) {
        if let Some(video) = ini.section(VIDEO_SECTION) {
            self.screen_width = video.read_int("ScreenWidth", self.screen_width);
            self.screen_height = video.read_int("ScreenHeight", self.screen_height);
        }
    }

    /// Apply all modeled fields through the shared native typed-reader service.
    /// Missing sections/keys preserve the current field value.
    pub fn apply_ini(&mut self, ini: &IniFile) {
        // Retail provenance: complete typed profile load and field transforms —
        // `OptionsClass__ReadFromINI` @ `0x005FA620`.
        if let Some(options) = ini.section(OPTIONS_SECTION) {
            self.game_speed = options.read_int("GameSpeed", self.game_speed);
            self.difficulty = options.read_int("Difficulty", self.difficulty).clamp(0, 4);
            self.camp_difficulty = options
                .read_int("CampDifficulty", self.camp_difficulty)
                .clamp(0, 2);
            self.scroll_method = options.read_int("ScrollMethod", self.scroll_method);
            self.scroll_rate = options.read_int("ScrollRate", self.scroll_rate);
            self.auto_scroll = options.read_bool("AutoScroll", self.auto_scroll);
            self.detail_level = options
                .read_int("DetailLevel", self.detail_level)
                .clamp(0, 2);
            self.sidebar_cameo_text =
                options.read_bool("SidebarCameoText", self.sidebar_cameo_text);
            self.unit_action_lines = options.read_bool("UnitActionLines", self.unit_action_lines);
            self.show_hidden = options.read_bool("ShowHidden", self.show_hidden);
            self.tooltips = options.read_bool("ToolTips", self.tooltips);
        }

        if let Some(video) = ini.section(VIDEO_SECTION) {
            self.screen_width = video.read_int("ScreenWidth", self.screen_width);
            self.screen_height = video.read_int("ScreenHeight", self.screen_height);
            // Native additionally ANDs StretchMovies with a legacy capability
            // byte. No equivalent consumer/capability probe exists yet, so the
            // requested value is retained under the design's bounded residual.
            self.stretch_movies = video.read_bool("StretchMovies", self.stretch_movies);
            self.allow_hi_res_modes = video.read_bool("AllowHiResModes", self.allow_hi_res_modes);
            self.allow_mode_toggle = video.read_bool("AllowModeToggle", self.allow_mode_toggle);
            self.allow_vram_sidebar = video.read_bool("AllowVRAMSidebar", self.allow_vram_sidebar);
        }

        if let Some(audio) = ini.section(AUDIO_SECTION) {
            self.sound_volume =
                upper_only_volume(audio.read_double("SoundVolume", f64::from(self.sound_volume)));
            self.voice_volume =
                upper_only_volume(audio.read_double("VoiceVolume", f64::from(self.voice_volume)));
            self.set_score_volume(audio.read_double("ScoreVolume", f64::from(self.score_volume)));
            self.is_score_repeat = audio.read_bool("IsScoreRepeat", self.is_score_repeat);
            self.is_score_shuffle = audio.read_bool("IsScoreShuffle", self.is_score_shuffle);
            self.in_game_music = audio.read_bool("InGameMusic", self.in_game_music);
            // Native performs an ordinary signed ReadInt and stores the low
            // sixteen bits into the profile object after its intervening
            // Network NetID decode. Network semantics stay outside this slice.
            self.sound_latency =
                audio.read_int("SoundLatency", i32::from(self.sound_latency)) as u16;
        }

        let network = ini.section_or_empty(NETWORK_SECTION);
        let yr = decode_net_id(network, "NetID", MovieCatalog::YurisRevenge);
        let vera = ini.section_or_empty(VERA_SECTION);
        // Older VERA profiles shared NetID across both editions. Seed both
        // lists from that progress until their first separate write.
        let ra2 = if vera.is_present("RA2MovieProgress") {
            decode_net_id(vera, "RA2MovieProgress", MovieCatalog::RedAlert2)
        } else {
            decode_net_id(network, "NetID", MovieCatalog::RedAlert2)
        };
        self.movie_progress = [yr, ra2];
        self.network_socket = network.read_int("Socket", i32::from(self.network_socket)) as u16;
        self.network_card = network.read_int("NetCard", self.network_card);
        self.network_destination = network.read_string("DestNet", "", 0x40);
        self.wol_preferences = read_wol_preferences(ini.section_or_empty(WONLINE_SECTION));

        if let Some(vera) = ini.section(VERA_SECTION) {
            self.full_screen = vera.read_bool("FullScreen", self.full_screen);
            self.zoom = crate::ui::main_menu_dialogs::options::Zoom::from_ini_value(
                vera.read_int("Zoom", self.zoom.ini_value()),
            );
            self.original_shape = vera.read_bool("OriginalShape", self.original_shape);
            self.sidebar = crate::ui::main_menu_dialogs::options::SidebarSize::from_ini_value(
                vera.read_int("Sidebar", self.sidebar.ini_value()),
            );
            self.sidebar_columns =
                crate::ui::main_menu_dialogs::options::SidebarColumns::from_ini_value(
                    vera.read_int("SidebarColumns", self.sidebar_columns.ini_value()),
                );
            self.yr_original_style = vera.read_bool("YROriginalStyle", self.yr_original_style);
            self.mix_edition_playlists =
                vera.read_bool("MixEditionPlaylists", self.mix_edition_playlists);
            self.distance_sound = vera.read_bool("DistanceSound", self.distance_sound);
            // `SkipStartupLogo=` named this switch while it skipped only the
            // logo; the writer drops it.
            let legacy_skip = vera.read_bool("SkipStartupLogo", self.skip_intro);
            self.skip_intro = vera.read_bool("SkipIntro", legacy_skip);
            self.show_string_keys = vera.read_bool("ShowStringKeys", self.show_string_keys);
            self.mouse_wheel_zoom = vera.read_bool("MouseWheelZoom", self.mouse_wheel_zoom);
            self.wheel_zoom_step = crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_step(
                vera.read_int("WheelZoomStep", i32::from(self.wheel_zoom_step)),
            );
            self.wheel_zoom_smoothness =
                crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_smoothness(
                    vera.read_int(
                        "WheelZoomSmoothness",
                        i32::from(self.wheel_zoom_smoothness),
                    ),
                );
            self.scroll_wheel_queue = vera.read_bool("ScrollWheelQueue", self.scroll_wheel_queue);
            self.touch_controls = vera.read_bool("TouchControls", self.touch_controls);
            self.touch_camera_stick = vera.read_bool("TouchCameraStick", self.touch_camera_stick);
            self.pinch_zoom = vera.read_bool("PinchZoom", self.pinch_zoom);
            #[cfg(target_os = "android")]
            {
                self.classic_touch = vera.read_bool("ClassicTouch", self.classic_touch);
                self.choose_placement_offset([
                    vera.read_int("PlacementOffsetX", self.placement_offset[0]),
                    vera.read_int("PlacementOffsetY", self.placement_offset[1]),
                ]);
            }
            self.right_click_orders = vera.read_bool("RightClickOrders", self.right_click_orders);
            // A `LockCursor=yes` from before the lock held only during a match
            // was the player's choice; its `no` was what every save wrote.
            if vera.read_bool("LockCursor", false) {
                self.lock_cursor = true;
            }
            self.lock_cursor = vera.read_bool(LOCK_CURSOR_KEY, self.lock_cursor);
            self.vera_icon = vera.read_bool("VeraIcon", self.vera_icon);
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            {
                self.discord_presence = vera.read_bool("DiscordPresence", self.discord_presence);
            }
            if let Some(value) = vera.read_name("GraphicsAPI", 32) {
                self.graphics_api = GraphicsApi::from_ini_value(value);
            }
            self.hd_radar = vera.read_bool("HdRadar", self.hd_radar);
            self.smooth_online_menus =
                vera.read_bool("SmoothOnlineMenus", self.smooth_online_menus);
            self.wide_main_menu = vera.read_bool("WideMainMenu", self.wide_main_menu);
            self.campaign_wide_layout =
                vera.read_bool("CampaignWideLayout", self.campaign_wide_layout);
            self.campaign_faction_colors =
                vera.read_bool("CampaignFactionColors", self.campaign_faction_colors);
            self.campaign_wait_for_input =
                vera.read_bool("CampaignWaitForInput", self.campaign_wait_for_input);
            self.group_credits_digits =
                vera.read_bool("GroupCreditsDigits", self.group_credits_digits);
            self.skirmish_panel_map = vera.read_bool("SkirmishPanelMap", self.skirmish_panel_map);
            self.vsync = vera.read_bool("VSync", self.vsync);
            self.render_interpolation =
                vera.read_bool("RenderInterpolation", self.render_interpolation);
            self.high_refresh_rate_in_battle =
                vera.read_bool("HighRefreshRateInBattle", self.high_refresh_rate_in_battle);
            self.hd_map_previews = vera.read_bool("HdMapPreviews", self.hd_map_previews);
            // A non-numeric value answers 0, which the clamp lifts to the
            // retail strength rather than to a negative boost.
            self.house_color_strength = crate::rules::house_colors::clamped_strength(
                vera.read_int("HouseColorStrength", i32::from(self.house_color_strength)),
            );
            self.shift_queue = vera.read_bool("ShiftQueue", self.shift_queue);
            // Absent keeps the current value; present-but-nonnumeric answers 0,
            // which the range lifts to 1 rather than a click that queues nothing.
            self.shift_queue_count = clamp_shift_queue_count(
                vera.read_int("ShiftQueueCount", self.shift_queue_count as i32),
            );
            self.terrain_deformation =
                vera.read_bool("TerrainDeformation", self.terrain_deformation);
            self.skirmish_cheats = vera.read_bool("SkirmishCheats", self.skirmish_cheats);
            self.viewer_gifts = vera.read_bool("ViewerGifts", self.viewer_gifts);
            if let Some(name) = vera.read_name("ViewerGiftsMode", 32) {
                self.viewer_gifts_mode = ViewerGiftsMode::ALL
                    .into_iter()
                    .find(|mode| mode.settings_name().eq_ignore_ascii_case(name));
            }
            self.cheat_rpc = vera.read_bool("CheatRpc", self.cheat_rpc);
            self.superweapon_limit = crate::rules::personal_rules::admitted_superweapon_limit(
                vera.read_int("SuperweaponLimit", i32::from(self.superweapon_limit)),
            );
            self.superweapon_limits = crate::rules::personal_rules::parse_superweapon_limits(
                &vera.read_string("SuperweaponLimits", "", 512),
            );
            self.fix_original_bugs = vera.read_bool("FixOriginalBugs", self.fix_original_bugs);
            self.unit_rebalance = vera.read_bool("UnitRebalance", self.unit_rebalance);
            self.dropship_loadout = vera.read_bool("DropshipLoadout", self.dropship_loadout);
            self.set_production_queue_limit(
                vera.read_int("ProductionQueueLimit", self.production_queue_limit),
            );
            self.crate_maximum = crate::rules::personal_rules::admitted_crate_count(
                vera.read_int("CrateMaximum", self.crate_maximum),
            );
            self.crate_minimum = crate::rules::personal_rules::admitted_crate_count(
                vera.read_int("CrateMinimum", self.crate_minimum),
            );
            self.crate_regen_minutes = crate::rules::personal_rules::admitted_crate_regen_minutes(
                vera.read_int("CrateRegen", self.crate_regen_minutes),
            );
            self.tiberium_value_percent = crate::rules::personal_rules::admitted_tiberium_percent(
                vera.read_int("TiberiumValuePercent", i32::from(self.tiberium_value_percent)),
            );
            self.tiberium_growth_percent = crate::rules::personal_rules::admitted_tiberium_percent(
                vera.read_int("TiberiumGrowthPercent", i32::from(self.tiberium_growth_percent)),
            );
            self.retail_pathfinding = vera.read_bool("RetailPathfinding", self.retail_pathfinding);
            self.wasm_budget =
                u32::try_from(vera.read_int("WasmBudget", self.wasm_budget as i32)).unwrap_or(0);
            self.automation_allowed =
                vera.read_bool("AutomationAllowed", self.automation_allowed);
            if let Some(raw_copilot) = vera.raw_value("Copilot") {
                self.choose_copilot(raw_copilot.to_owned());
            }
            self.auto_repair = vera.read_bool("AutoRepair", self.auto_repair);
            self.ra2_mode = vera.read_bool("RA2Mode", self.ra2_mode);
            self.diagnostic_logs = vera.read_bool("DiagnosticLogs", self.diagnostic_logs);
            self.minimap_beacons = vera.read_bool("MinimapBeacons", self.minimap_beacons);
            self.teammate_cursors = vera.read_bool("TeammateCursors", self.teammate_cursors);
            for (value, key) in self
                .teammate_cursor_name
                .iter_mut()
                .zip(["TeammateCursorNameX", "TeammateCursorNameY"])
            {
                *value = vera
                    .read_int(key, *value)
                    .clamp(-TEAMMATE_CURSOR_NAME_LIMIT, TEAMMATE_CURSOR_NAME_LIMIT);
            }
            self.autosave_minutes = vera
                .read_int("AutosaveMinutes", i32::from(self.autosave_minutes))
                .clamp(0, 60) as u8;
            self.save_compression = vera.read_bool("SaveCompression", self.save_compression);
            self.solo_skirmish = vera.read_bool("SoloSkirmish", self.solo_skirmish);
            self.movie_subtitle_outline =
                vera.read_bool("MovieSubtitleOutline", self.movie_subtitle_outline);
            self.commander_feedback = vera.read_bool("CommanderFeedback", self.commander_feedback);
            self.custom_end_game_banner =
                vera.read_bool("CustomEndGameBanner", self.custom_end_game_banner);
            self.custom_end_game_score =
                vera.read_bool("CustomEndGameScore", self.custom_end_game_score);
            self.custom_end_game_movie =
                vera.read_bool("CustomEndGameMovie", self.custom_end_game_movie);
            self.detailed_eva_text = vera.read_bool("DetailedEvaText", self.detailed_eva_text);
            self.eva_notification_compensation =
                crate::ui::main_menu_dialogs::options::clamp_eva_notification_compensation(
                    vera.read_int(
                        "EvaNotificationCompensation",
                        i32::from(self.eva_notification_compensation),
                    ),
                );
            self.convenience_help = vera.read_bool("ConvenienceHelp", self.convenience_help);
            self.building_production_queue =
                vera.read_bool("BuildingProductionQueue", self.building_production_queue);
            self.compact_super_timers =
                vera.read_bool("CompactSuperTimers", self.compact_super_timers);
            self.grouped_super_timers =
                vera.read_bool("GroupedSuperTimers", self.grouped_super_timers);
            self.superweapon_building_timers = vera.read_bool(
                "SuperweaponBuildingTimers",
                self.superweapon_building_timers,
            );
            self.experimental_master =
                vera.read_bool("ExperimentalMaster", self.experimental_master);
            self.sidebar_six_tabs = vera.read_bool("SidebarSixTabs", self.sidebar_six_tabs);
            self.per_factory_queues = vera.read_bool("PerFactoryQueues", self.per_factory_queues);
            self.touch_hud_compact_drawers =
                vera.read_bool("TouchHudCompactDrawers", self.touch_hud_compact_drawers);
            self.left_support_power_bar =
                vera.read_bool("LeftSupportPowerBar", self.left_support_power_bar);
            if let Some(layout) = vera.read_name("LeftSupportPowerLayout", 24) {
                self.left_support_power_layout = LeftSupportPowerLayout::from_ini_value(layout);
            }
            self.left_support_power_scale = LeftSupportPowerScale::from_ini_value(vera.read_int(
                "LeftSupportPowerScale",
                self.left_support_power_scale.ini_value(),
            ));
            self.left_support_power_numbers =
                vera.read_bool("LeftSupportPowerNumbers", self.left_support_power_numbers);
            self.chat_box = vera.read_bool("ChatBox", self.chat_box);
            if let Some(choice) = vera.read_name("ChatBoxTopLeft", 24) {
                self.chat_box_top_left = ChatBoxTopLeft::from_ini_value(choice);
            }
            // The retired Always value and unknown values read as off.
            self.build_perimeter =
                vera.read_int("BuildPerimeter", i32::from(self.build_perimeter)) == 1;
            self.placement_preview = vera.read_bool("PlacementPreview", self.placement_preview);
            self.upgrade_symbols = vera.read_bool("UpgradeSymbols", self.upgrade_symbols);
            let active_profile = vera.read_string("ActiveProfile", &self.active_profile, 64);
            self.set_active_profile_id(&active_profile);
            // Migrate the old Full preference only for the unassigned/default profile.
            // A named profile, including a mod or legacy preset, always takes precedence.
            if self.active_profile.is_empty()
                && vera
                    .read_name("MenuLevel", 16)
                    .is_some_and(|level| level.eq_ignore_ascii_case("full"))
            {
                self.set_active_profile_id(crate::util::play_profiles::ADVANCED_PROFILE_ID);
            }
            // Absent keeps the current value; a value this build does not know
            // reads as the native rule instead of hiding the original strip.
            self.health_bars = crate::ui::main_menu_dialogs::options::HealthBarMode::from_ini_value(
                vera.read_int("HealthBars", self.health_bars.ini_value()),
            );
            // Absent keeps the current value; an unknown one reads as Auto.
            self.ares = crate::util::ares_launch::AresSetting::from_ini_text(&vera.read_string(
                "Ares",
                self.ares.ini_value(),
                16,
            ));
            // Absent keeps the current value; an unknown one reads as Auto.
            self.kratos = crate::util::kratos_launch::KratosSetting::from_ini_text(
                &vera.read_string("Kratos", self.kratos.ini_value(), 16),
            );
            // Absent keeps the current value; an unknown one reads as Auto.
            self.npatch = crate::util::npatch_launch::NpatchSetting::from_ini_text(
                &vera.read_string("NPatch", self.npatch.ini_value(), 16),
            );
            // Absent keeps the current value; an unknown one reads as Auto.
            self.phobos = crate::util::phobos_launch::PhobosSetting::from_ini_text(
                &vera.read_string("Phobos", self.phobos.ini_value(), 16),
            );
            // Absent keeps the current value; a value this build does not know
            // reads as Off instead of enabling a filter with no matrix.
            self.color_vision =
                crate::ui::main_menu_dialogs::options::ColorVisionMode::from_ini_value(
                    vera.read_int("ColorVisionMode", self.color_vision.ini_value()),
                );
            // Absent keeps the current value.
            self.hd_art_on = vera.read_bool(HD_ART_KEY, self.hd_art_on);
            if let Some(font) = vera.read_name("Font", 24) {
                self.font = crate::ui::main_menu_dialogs::options::ClientFont::from_ini_value(font);
            }
            // `off`, or a tag this build does not offer, is off.
            if let Some(value) = vera.read_name("TranslateChat", 16) {
                self.chat_translation.language =
                    crate::ui::chat_translation::ChatLanguage::from_tag(value);
            }
            self.chat_translation.in_matches =
                vera.read_bool("TranslateMatches", self.chat_translation.in_matches);
            // Empty, as a profile that never picked one writes it, follows
            // the system again.
            if let Some(value) = vera.read_name("Language", 16) {
                self.language = Some(value).filter(|tag| !tag.is_empty()).map(str::to_owned);
            }
            if let Some(value) = vera.read_name("SkipUpdate", 16) {
                self.skipped_update = value.to_owned();
            }
            if let Some(value) =
                vera.read_name("OnlineName", crate::ui::wol_account::NAME_LIMIT + 1)
            {
                self.online_name = value.to_owned();
            }
            let locale = vera.read_int("OnlineLocale", self.online_locale);
            if (0..crate::ui::wol_persona::LOCALE_COUNT).contains(&locale) {
                self.online_locale = locale;
            }
            if let Some(value) = vera.read_name("Display", DISPLAY_CAPACITY) {
                self.display =
                    crate::ui::main_menu_dialogs::options::DisplayTarget::from_ini_value(value);
            }
            if let Some(value) = vera.read_name("AudioOutput", AUDIO_OUTPUT_CAPACITY) {
                self.audio_output = value.to_owned();
            }
        }
    }

    /// Mutate the early-read live pair through startup fallback.
    ///
    /// If either field is still the exact `-1` sentinel, retail replaces both
    /// as one pair. The later full read may then reapply a present single key
    /// over this fallback for retained profile state. Explicit non-sentinel
    /// zero/negative values are retained. VERA sizes no window from the pair:
    /// it only round-trips to VERA.INI.
    fn resolve_screen_size(&mut self) {
        // Retail provenance: pre-window screen-pair fallback — `WinMain` @
        // `0x006BB9A0`, branch `0x006BD94A..0x006BD9B5`.
        if self.screen_width == SCREEN_SIZE_UNSET || self.screen_height == SCREEN_SIZE_UNSET {
            self.screen_width = DEFAULT_SCREEN_WIDTH;
            self.screen_height = DEFAULT_SCREEN_HEIGHT;
        }
    }

    /// Format the complete owned snapshot in `WriteToINI` field order.
    pub fn formatted_sections(&self) -> FormattedProfileSections {
        // Retail provenance: Options/Video/Audio write set, order, and lexical
        // forms — `OptionsClass__WriteToINI` @ `0x005FAD10`, helpers
        // `0x005275C0`, `0x00529560`, and `0x005285B0`.
        FormattedProfileSections {
            options: [
                ("GameSpeed", self.game_speed.to_string()),
                ("Difficulty", self.difficulty.to_string()),
                ("CampDifficulty", self.camp_difficulty.to_string()),
                ("ScrollMethod", self.scroll_method.to_string()),
                ("ScrollRate", self.scroll_rate.to_string()),
                ("AutoScroll", format_bool(self.auto_scroll).to_string()),
                ("DetailLevel", self.detail_level.to_string()),
                (
                    "SidebarCameoText",
                    format_bool(self.sidebar_cameo_text).to_string(),
                ),
                (
                    "UnitActionLines",
                    format_bool(self.unit_action_lines).to_string(),
                ),
                ("ShowHidden", format_bool(self.show_hidden).to_string()),
                ("ToolTips", format_bool(self.tooltips).to_string()),
            ],
            video: [
                ("ScreenWidth", self.screen_width.to_string()),
                ("ScreenHeight", self.screen_height.to_string()),
                (
                    "StretchMovies",
                    format_bool(self.stretch_movies).to_string(),
                ),
            ],
            audio: [
                ("SoundVolume", format!("{:.6}", self.sound_volume)),
                ("VoiceVolume", format!("{:.6}", self.voice_volume)),
                ("ScoreVolume", format!("{:.6}", self.score_volume)),
                (
                    "IsScoreRepeat",
                    format_bool(self.is_score_repeat).to_string(),
                ),
                (
                    "IsScoreShuffle",
                    format_bool(self.is_score_shuffle).to_string(),
                ),
                ("SoundLatency", self.sound_latency.to_string()),
                ("InGameMusic", format_bool(self.in_game_music).to_string()),
            ],
            network: [
                ("Socket", self.network_socket.to_string()),
                ("NetCard", self.network_card.to_string()),
                ("DestNet", self.network_destination.clone()),
                (
                    "NetID",
                    encode_net_id(self.movie_progress[MovieCatalog::YurisRevenge as usize]),
                ),
            ],
            vera: [
                ("FullScreen", format_bool(self.full_screen).to_string()),
                ("Zoom", self.zoom.ini_value().to_string()),
                (
                    "OriginalShape",
                    format_bool(self.original_shape).to_string(),
                ),
                ("Sidebar", self.sidebar.ini_value().to_string()),
                (
                    "SidebarColumns",
                    self.sidebar_columns.ini_value().to_string(),
                ),
                (
                    "YROriginalStyle",
                    format_bool(self.yr_original_style).to_string(),
                ),
                (
                    "MixEditionPlaylists",
                    format_bool(self.mix_edition_playlists).to_string(),
                ),
                (
                    "DistanceSound",
                    format_bool(self.distance_sound).to_string(),
                ),
                ("SkipIntro", format_bool(self.skip_intro).to_string()),
                ("ShiftQueue", format_bool(self.shift_queue).to_string()),
                ("ShiftQueueCount", self.shift_queue_count.to_string()),
                ("SoloSkirmish", format_bool(self.solo_skirmish).to_string()),
                (
                    "MovieSubtitleOutline",
                    format_bool(self.movie_subtitle_outline).to_string(),
                ),
                ("AutosaveMinutes", self.autosave_minutes.to_string()),
                (
                    "SaveCompression",
                    format_bool(self.save_compression).to_string(),
                ),
                (
                    "CommanderFeedback",
                    format_bool(self.commander_feedback).to_string(),
                ),
                (
                    "CustomEndGameBanner",
                    format_bool(self.custom_end_game_banner).to_string(),
                ),
                (
                    "CustomEndGameScore",
                    format_bool(self.custom_end_game_score).to_string(),
                ),
                (
                    "CustomEndGameMovie",
                    format_bool(self.custom_end_game_movie).to_string(),
                ),
                (
                    "MouseWheelZoom",
                    format_bool(self.mouse_wheel_zoom).to_string(),
                ),
                ("WheelZoomStep", self.wheel_zoom_step.to_string()),
                (
                    "WheelZoomSmoothness",
                    self.wheel_zoom_smoothness.to_string(),
                ),
                (
                    "ScrollWheelQueue",
                    format_bool(self.scroll_wheel_queue).to_string(),
                ),
                (
                    "TouchControls",
                    format_bool(self.touch_controls).to_string(),
                ),
                #[cfg(target_os = "android")]
                ("ClassicTouch", format_bool(self.classic_touch).to_string()),
                #[cfg(target_os = "android")]
                ("PlacementOffsetX", self.placement_offset[0].to_string()),
                #[cfg(target_os = "android")]
                ("PlacementOffsetY", self.placement_offset[1].to_string()),
                (
                    "TouchCameraStick",
                    format_bool(self.touch_camera_stick).to_string(),
                ),
                ("PinchZoom", format_bool(self.pinch_zoom).to_string()),
                (
                    "RightClickOrders",
                    format_bool(self.right_click_orders).to_string(),
                ),
                ("HouseColorStrength", self.house_color_strength.to_string()),
                ("Display", self.display.ini_value().to_owned()),
                ("AudioOutput", self.audio_output.clone()),
                (LOCK_CURSOR_KEY, format_bool(self.lock_cursor).to_string()),
                ("VeraIcon", format_bool(self.vera_icon).to_string()),
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                (
                    "DiscordPresence",
                    format_bool(self.discord_presence).to_string(),
                ),
                ("GraphicsAPI", self.graphics_api.ini_value().to_owned()),
                ("HealthBars", self.health_bars.ini_value().to_string()),
                ("Ares", self.ares.ini_value().to_string()),
                ("Kratos", self.kratos.ini_value().to_string()),
                ("NPatch", self.npatch.ini_value().to_string()),
                ("Phobos", self.phobos.ini_value().to_string()),
                ("HdRadar", format_bool(self.hd_radar).to_string()),
                (
                    "SmoothOnlineMenus",
                    format_bool(self.smooth_online_menus).to_string(),
                ),
                ("WideMainMenu", format_bool(self.wide_main_menu).to_string()),
                (
                    "CampaignWideLayout",
                    format_bool(self.campaign_wide_layout).to_string(),
                ),
                (
                    "CampaignFactionColors",
                    format_bool(self.campaign_faction_colors).to_string(),
                ),
                (
                    "CampaignWaitForInput",
                    format_bool(self.campaign_wait_for_input).to_string(),
                ),
                (
                    "GroupCreditsDigits",
                    format_bool(self.group_credits_digits).to_string(),
                ),
                (
                    "SkirmishPanelMap",
                    format_bool(self.skirmish_panel_map).to_string(),
                ),
                ("VSync", format_bool(self.vsync).to_string()),
                (
                    "RenderInterpolation",
                    format_bool(self.render_interpolation).to_string(),
                ),
                (
                    "HighRefreshRateInBattle",
                    format_bool(self.high_refresh_rate_in_battle).to_string(),
                ),
                (
                    "HdMapPreviews",
                    format_bool(self.hd_map_previews).to_string(),
                ),
                ("Language", self.language.clone().unwrap_or_default()),
                (
                    "DetailedEvaText",
                    format_bool(self.detailed_eva_text).to_string(),
                ),
                (
                    "EvaNotificationCompensation",
                    self.eva_notification_compensation.to_string(),
                ),
                (
                    "ConvenienceHelp",
                    format_bool(self.convenience_help).to_string(),
                ),
                (
                    "BuildingProductionQueue",
                    format_bool(self.building_production_queue).to_string(),
                ),
                (
                    "CompactSuperTimers",
                    format_bool(self.compact_super_timers).to_string(),
                ),
                (
                    "GroupedSuperTimers",
                    format_bool(self.grouped_super_timers).to_string(),
                ),
                (
                    "SuperweaponBuildingTimers",
                    format_bool(self.superweapon_building_timers).to_string(),
                ),
                (
                    "ExperimentalMaster",
                    format_bool(self.experimental_master).to_string(),
                ),
                (
                    "SidebarSixTabs",
                    format_bool(self.sidebar_six_tabs).to_string(),
                ),
                (
                    "PerFactoryQueues",
                    format_bool(self.per_factory_queues).to_string(),
                ),
                (
                    "TouchHudCompactDrawers",
                    format_bool(self.touch_hud_compact_drawers).to_string(),
                ),
                (
                    "LeftSupportPowerBar",
                    format_bool(self.left_support_power_bar).to_string(),
                ),
                (
                    "LeftSupportPowerLayout",
                    self.left_support_power_layout.ini_value().to_owned(),
                ),
                (
                    "LeftSupportPowerScale",
                    self.left_support_power_scale.ini_value().to_string(),
                ),
                (
                    "LeftSupportPowerNumbers",
                    format_bool(self.left_support_power_numbers).to_string(),
                ),
                ("ChatBox", format_bool(self.chat_box).to_string()),
                (
                    "ChatBoxTopLeft",
                    self.chat_box_top_left.ini_value().to_owned(),
                ),
                (
                    "BuildPerimeter",
                    i32::from(self.build_perimeter).to_string(),
                ),
                (
                    "PlacementPreview",
                    format_bool(self.placement_preview).to_string(),
                ),
                (
                    "UpgradeSymbols",
                    format_bool(self.upgrade_symbols).to_string(),
                ),
                (
                    "TerrainDeformation",
                    format_bool(self.terrain_deformation).to_string(),
                ),
                ("SuperweaponLimit", self.superweapon_limit.to_string()),
                (
                    "ProductionQueueLimit",
                    self.production_queue_limit.to_string(),
                ),
                ("CrateMaximum", self.crate_maximum.to_string()),
                ("CrateMinimum", self.crate_minimum.to_string()),
                ("CrateRegen", self.crate_regen_minutes.to_string()),
                (
                    "TiberiumValuePercent",
                    self.tiberium_value_percent.to_string(),
                ),
                (
                    "TiberiumGrowthPercent",
                    self.tiberium_growth_percent.to_string(),
                ),
                (
                    "SuperweaponLimits",
                    crate::rules::personal_rules::format_superweapon_limits(
                        &self.superweapon_limits,
                    ),
                ),
                (
                    "FixOriginalBugs",
                    format_bool(self.fix_original_bugs).to_string(),
                ),
                (
                    "UnitRebalance",
                    format_bool(self.unit_rebalance).to_string(),
                ),
                (
                    "DropshipLoadout",
                    format_bool(self.dropship_loadout).to_string(),
                ),
                (
                    "RetailPathfinding",
                    format_bool(self.retail_pathfinding).to_string(),
                ),
                ("WasmBudget", self.wasm_budget.to_string()),
                (
                    "AutomationAllowed",
                    format_bool(self.automation_allowed).to_string(),
                ),
                ("Copilot", self.copilot.clone()),
                (
                    "SkirmishCheats",
                    format_bool(self.skirmish_cheats).to_string(),
                ),
                ("ViewerGifts", format_bool(self.viewer_gifts).to_string()),
                ("CheatRpc", format_bool(self.cheat_rpc).to_string()),
                ("AutoRepair", format_bool(self.auto_repair).to_string()),
                ("RA2Mode", format_bool(self.ra2_mode).to_string()),
                #[cfg(target_os = "horizon")]
                (
                    "DiagnosticLogs",
                    format_bool(self.diagnostic_logs).to_string(),
                ),
                (
                    "RA2MovieProgress",
                    encode_net_id(self.movie_progress[MovieCatalog::RedAlert2 as usize]),
                ),
                (
                    "MinimapBeacons",
                    format_bool(self.minimap_beacons).to_string(),
                ),
                (
                    "TeammateCursors",
                    format_bool(self.teammate_cursors).to_string(),
                ),
                (
                    "TeammateCursorNameX",
                    self.teammate_cursor_name[0].to_string(),
                ),
                (
                    "TeammateCursorNameY",
                    self.teammate_cursor_name[1].to_string(),
                ),
                (
                    "ShowStringKeys",
                    format_bool(self.show_string_keys).to_string(),
                ),
                ("ColorVisionMode", self.color_vision.ini_value().to_string()),
                (HD_ART_KEY, format_bool(self.hd_art_on).to_string()),
                ("Font", self.font.ini_value().to_owned()),
                ("ActiveProfile", self.active_profile.clone()),
            ],
        }
    }

    /// Transform one raw profile snapshot without performing filesystem I/O.
    pub fn transform_settings(&self, input: &[u8]) -> Vec<u8> {
        let formatted = self.formatted_sections();
        let output = crate::util::config::settle_mod_order(input);
        let output = apply_formatted_section(&output, OPTIONS_SECTION, &formatted.options);
        let output = apply_formatted_section(&output, VIDEO_SECTION, &formatted.video);
        let output = apply_formatted_section(&output, AUDIO_SECTION, &formatted.audio);
        // DestNet is the native byte string returned by NewEdit/ReadString.
        // Re-encoding it as UTF-8 would alter high-byte suffixes accepted by %x.
        let network: Vec<_> = formatted
            .network
            .iter()
            .map(|(key, value)| {
                (
                    *key,
                    value
                        .encode_utf16()
                        .map(|unit| unit as u8)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let network: Vec<_> = network
            .iter()
            .map(|(key, bytes)| (*key, bytes.as_slice()))
            .collect();
        let output =
            crate::util::ini_writer::set_ini_byte_values(&output, NETWORK_SECTION, &network);
        let output = apply_formatted_section(&output, VERA_SECTION, &formatted.vera);
        // Remove settings retired by earlier builds and the former sidebar
        // switch. Enlarged bars now smooth automatically during play.
        crate::util::ini_writer::remove_ini_keys(
            &output,
            VERA_SECTION,
            &[
                "HdArt",
                "MenuLevel",
                "RA2Look",
                "SmoothLighting",
                "SmoothSidebar",
                "SoundDefaultsApplied",
                "SkipStartupLogo",
                "WindowX",
                "WindowY",
                "WindowWidth",
                "WindowHeight",
                "WindowMaximized",
                "WolTestService",
            ],
        )
    }

    /// Commit the complete modeled profile with one read and one write.
    ///
    /// `NotFound` is the only read failure that permits creating a new file.
    /// Refusing to replace other unreadable inputs prevents a partial snapshot
    /// from destroying profile bytes owned by other systems.
    pub fn commit_settings(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_settings(input))
    }

    /// WOL Options' writer `0x0077DFD0`: the nine `[WOnline]` keys in the
    /// reader's order, `WriteInt` decimal then `WriteBool` yes/no, and then
    /// `INIClass::Save`. Every other section and key is left as it is.
    pub fn commit_wol_preferences(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_wol_preferences(input))
    }

    /// The online lobby Options page's writer for `[VERA] TranslateChat=` and
    /// `TranslateMatches=` alone.
    pub fn commit_chat_translation(&self, ra2_dir: &Path) -> io::Result<()> {
        profile_file::update(ra2_dir, |input| self.transform_chat_translation(input))
    }

    /// The updater's Skip This Version writer: `[VERA] SkipUpdate=` alone.
    pub fn commit_skipped_update(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_skipped_update(input))
    }

    fn transform_skipped_update(&self, input: &[u8]) -> Vec<u8> {
        set_ini_values(
            input,
            VERA_SECTION,
            &[("SkipUpdate", self.skipped_update.as_str())],
        )
    }

    /// The online sign-in's writer: `[VERA] OnlineName=` alone.
    pub fn commit_online_name(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_online_name(input))
    }

    fn transform_online_name(&self, input: &[u8]) -> Vec<u8> {
        set_ini_values(
            input,
            VERA_SECTION,
            &[("OnlineName", self.online_name.as_str())],
        )
    }

    /// The player card's writer: `[VERA] OnlineLocale=` alone.
    pub fn commit_online_locale(&self, settings_dir: &Path) -> io::Result<()> {
        profile_file::update(settings_dir, |input| self.transform_online_locale(input))
    }

    fn transform_online_locale(&self, input: &[u8]) -> Vec<u8> {
        let locale = self.online_locale.to_string();
        set_ini_values(input, VERA_SECTION, &[("OnlineLocale", locale.as_str())])
    }

    fn transform_chat_translation(&self, input: &[u8]) -> Vec<u8> {
        let chat = self.chat_translation;
        let language = chat
            .language
            .map_or("off", crate::ui::chat_translation::ChatLanguage::tag);
        let output = set_ini_values(
            input,
            VERA_SECTION,
            &[
                ("TranslateChat", language),
                ("TranslateMatches", format_bool(chat.in_matches)),
            ],
        );
        // Earlier builds' Chat Translation page wrote these; nothing reads
        // them. It wrote TranslateMatches too, with the same meaning.
        crate::util::ini_writer::remove_ini_keys(
            &output,
            VERA_SECTION,
            &[
                "TranslateLobby",
                "TranslateRooms",
                "TranslatePrivate",
                "TranslateShowSource",
                "TranslateSameAlphabet",
                "TranslateKnown",
            ],
        )
    }

    fn transform_wol_preferences(&self, input: &[u8]) -> Vec<u8> {
        let p = &self.wol_preferences;
        apply_formatted_section(
            input,
            WONLINE_SECTION,
            &[
                ("AllowPage", p.allow_page.to_string()),
                ("AllowFind", p.allow_find.to_string()),
                ("LangFilter", p.lang_filter.to_string()),
                ("LobMusic", p.lobby_music.to_string()),
                ("ShowAll", p.show_all.to_string()),
                ("DisplayAsian", p.display_asian.to_string()),
                ("DisplayLatin", p.display_latin.to_string()),
                ("DisplayBuddies", format_bool(p.display_buddies).to_owned()),
                ("DisplayClan", format_bool(p.display_clan).to_owned()),
            ],
        )
    }

    /// Injectable form of [`Self::commit_settings`] used to verify the physical
    /// one-read/one-write transaction without touching a user's profile.
    #[cfg(any(test, feature = "test-support"))]
    pub fn commit_settings_with<Read, Write>(
        &self,
        ra2_dir: &Path,
        read: Read,
        write: Write,
    ) -> io::Result<()>
    where
        Read: FnOnce(&Path) -> io::Result<Vec<u8>>,
        Write: FnOnce(&Path, &[u8]) -> io::Result<()>,
    {
        profile_file::update_with(ra2_dir, read, write, |input| self.transform_settings(input))
    }
}

/// What the profile answers. Each value's meaning is on its field; the
/// profile changes only through the operations below it.
impl RetailOptionsProfile {
    // [Options]
    pub fn game_speed(&self) -> i32 {
        self.launch_speed.unwrap_or(self.game_speed)
    }
    pub fn difficulty(&self) -> i32 {
        self.launch_difficulty.unwrap_or(self.difficulty)
    }
    pub fn scroll_rate(&self) -> i32 {
        self.scroll_rate
    }
    pub fn detail_level(&self) -> i32 {
        self.detail_level
    }
    pub fn unit_action_lines(&self) -> bool {
        self.unit_action_lines
    }
    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }
    pub fn tooltips(&self) -> bool {
        self.tooltips
    }

    // [Video]
    /// `ScreenWidth` and `ScreenHeight`, the game's screen size.
    pub fn screen_size(&self) -> (i32, i32) {
        (self.screen_width, self.screen_height)
    }

    // [Audio]
    pub fn sound_volume(&self) -> f32 {
        self.sound_volume
    }
    pub fn voice_volume(&self) -> f32 {
        self.voice_volume
    }
    pub fn score_volume(&self) -> f32 {
        self.score_volume
    }
    pub fn is_score_repeat(&self) -> bool {
        self.is_score_repeat
    }
    pub fn is_score_shuffle(&self) -> bool {
        self.is_score_shuffle
    }
    pub fn in_game_music(&self) -> bool {
        self.in_game_music
    }

    // [WOnline]
    pub fn wol_preferences(&self) -> WolPreferences {
        self.wol_preferences
    }

    // [VERA]
    pub fn full_screen(&self) -> bool {
        self.full_screen
    }
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }
    pub fn original_shape(&self) -> bool {
        self.original_shape
    }
    pub fn sidebar(&self) -> SidebarSize {
        self.sidebar
    }
    pub fn sidebar_columns(&self) -> SidebarColumns {
        self.sidebar_columns
    }
    pub fn skip_intro(&self) -> bool {
        self.skip_intro
    }
    pub fn show_string_keys(&self) -> bool {
        self.show_string_keys
    }
    pub fn mouse_wheel_zoom(&self) -> bool {
        self.mouse_wheel_zoom
    }
    pub fn wheel_zoom_step(&self) -> u8 {
        self.wheel_zoom_step
    }
    pub fn wheel_zoom_smoothness(&self) -> u8 {
        self.wheel_zoom_smoothness
    }
    pub fn scroll_wheel_queue(&self) -> bool {
        self.scroll_wheel_queue
    }
    #[cfg(target_os = "android")]
    pub fn touch_controls(&self) -> bool {
        self.touch_controls
    }
    #[cfg(target_os = "android")]
    pub fn touch_camera_stick(&self) -> bool {
        self.touch_camera_stick
    }
    /// One-finger battlefield pan when the camera stick is off (no separate option;
    /// keeps the Android Options pages from overflowing).
    #[cfg(target_os = "android")]
    pub fn touch_one_finger_pan(&self) -> bool {
        !self.touch_camera_stick
    }
    pub fn pinch_zoom(&self) -> bool {
        self.pinch_zoom
    }
    #[cfg(target_os = "android")]
    pub fn classic_touch(&self) -> bool {
        self.classic_touch
    }
    #[cfg(target_os = "android")]
    pub fn placement_offset(&self) -> [i32; 2] {
        self.placement_offset
    }
    #[cfg(target_os = "android")]
    pub fn choose_placement_offset(&mut self, offset: [i32; 2]) {
        self.placement_offset =
            offset.map(|n| n.clamp(-PLACEMENT_OFFSET_LIMIT, PLACEMENT_OFFSET_LIMIT));
    }
    pub fn right_click_orders(&self) -> bool {
        self.right_click_orders
    }
    pub fn lock_cursor(&self) -> bool {
        self.lock_cursor
    }
    pub fn vera_icon(&self) -> bool {
        self.vera_icon
    }
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub fn discord_presence(&self) -> bool {
        self.discord_presence
    }
    pub fn graphics_api(&self) -> GraphicsApi {
        self.graphics_api
    }

    /// Use the widescreen campaign page when the display and artwork fit.
    pub fn campaign_wide_layout(&self) -> bool {
        self.campaign_wide_layout
    }

    /// Use fixed side colors for campaign objectives, messages and credits.
    pub fn campaign_faction_colors(&self) -> bool {
        self.campaign_faction_colors
    }

    /// Wait for a key or click on the completed offline campaign page.
    pub fn campaign_wait_for_input(&self) -> bool {
        self.campaign_wait_for_input
    }

    /// Optional grouping for the player's sidebar money counter.
    pub fn group_credits_digits(&self) -> bool {
        self.group_credits_digits
    }

    pub fn wide_main_menu(&self) -> bool {
        self.wide_main_menu
    }
    pub fn skirmish_panel_map(&self) -> bool {
        self.skirmish_panel_map
    }
    pub fn vsync(&self) -> bool {
        self.vsync
    }
    pub fn render_interpolation(&self) -> bool {
        self.render_interpolation
    }
    pub fn high_refresh_rate_in_battle(&self) -> bool {
        self.high_refresh_rate_in_battle
    }
    pub fn house_color_strength(&self) -> u8 {
        self.house_color_strength
    }
    pub fn shift_queue(&self) -> bool {
        self.shift_queue
    }
    pub fn shift_queue_count(&self) -> u32 {
        self.shift_queue_count
    }
    pub fn auto_repair(&self) -> bool {
        self.auto_repair
    }
    pub fn minimap_beacons(&self) -> bool {
        self.minimap_beacons
    }

    pub fn teammate_cursors(&self) -> bool {
        self.teammate_cursors
    }

    pub fn teammate_cursor_name(&self) -> [i32; 2] {
        self.teammate_cursor_name
    }

    /// The player's own rules for startup and an offline skirmish probe.
    pub fn personal_rules(&self) -> crate::rules::personal_rules::PersonalRules {
        let mut rules = crate::rules::personal_rules::PersonalRules::default();
        rules.set_terrain_deformation(self.terrain_deformation());
        rules.set_superweapon_limit(i32::from(self.superweapon_limit()));
        for (name, limit) in self.superweapon_limits() {
            rules.set_superweapon_limit_for(name, i32::from(*limit));
        }
        rules.set_fix_original_bugs(self.fix_original_bugs());
        rules.set_unit_rebalance(self.unit_rebalance());
        rules.set_dropship_loadout(self.dropship_loadout());
        rules.set_production_queue_limit(self.production_queue_limit());
        rules.set_crate_maximum(self.crate_maximum());
        rules.set_crate_minimum(self.crate_minimum());
        rules.set_crate_regen_minutes(self.crate_regen_minutes());
        rules.set_tiberium_value_percent(self.tiberium_value_percent());
        rules.set_tiberium_growth_percent(self.tiberium_growth_percent());
        rules.set_retail_pathfinding(self.retail_pathfinding());
        rules.set_building_production_queue(self.building_production_queue());
        rules.set_per_factory_queues(self.effective_per_factory_queues());
        rules.set_wasm_budget(self.wasm_budget());
        rules.set_automation_allowed(self.automation_allowed());
        rules
    }

    pub fn terrain_deformation(&self) -> bool {
        self.terrain_deformation
    }
    pub fn skirmish_cheats(&self) -> bool {
        self.launch_cheats.unwrap_or(self.skirmish_cheats)
    }
    pub fn viewer_gifts_option(&self) -> Option<bool> {
        crate::app::cheat_panel::streamer::SUPPORTED.then_some(self.viewer_gifts)
    }
    pub fn viewer_gifts(&self) -> bool {
        self.viewer_gifts_option() == Some(true)
    }
    pub fn set_viewer_gifts(&mut self, enabled: bool) {
        self.viewer_gifts = enabled;
    }

    pub fn viewer_gifts_mode(&self) -> Option<ViewerGiftsMode> {
        self.viewer_gifts_mode
    }

    /// Write just the dashboard choice, even when opening it for one match.
    pub fn remember_viewer_gifts_mode(
        &mut self,
        dir: &Path,
        mode: ViewerGiftsMode,
    ) -> io::Result<()> {
        if self.viewer_gifts_mode != Some(mode) {
            profile_file::update(dir, |bytes| {
                set_ini_values(
                    bytes,
                    VERA_SECTION,
                    &[("ViewerGiftsMode", mode.settings_name())],
                )
            })?;
            self.viewer_gifts_mode = Some(mode);
        }
        Ok(())
    }

    pub fn cheat_rpc_default(&self) -> bool {
        self.skirmish_cheats() && self.cheat_rpc
    }
    pub fn superweapon_limit(&self) -> u8 {
        self.superweapon_limit
    }
    /// The Game Options' Superweapons page, keyed by the name `SuperWeapon=`
    /// writes.
    pub fn superweapon_limits(&self) -> &std::collections::BTreeMap<String, u8> {
        &self.superweapon_limits
    }

    pub fn set_superweapon_limits(
        &mut self,
        limits: std::collections::BTreeMap<String, u8>,
    ) {
        self.superweapon_limits = limits;
    }
    pub fn fix_original_bugs(&self) -> bool {
        self.fix_original_bugs
    }

    pub fn production_queue_limit(&self) -> i32 {
        self.production_queue_limit
    }

    pub fn set_production_queue_limit(&mut self, total: i32) {
        self.production_queue_limit =
            crate::util::play_profiles::admitted_production_queue_limit(total);
    }

    pub fn crate_maximum(&self) -> i32 {
        self.crate_maximum
    }
    pub fn crate_minimum(&self) -> i32 {
        self.crate_minimum
    }
    pub fn crate_regen_minutes(&self) -> i32 {
        self.crate_regen_minutes
    }
    pub fn tiberium_value_percent(&self) -> u16 {
        self.tiberium_value_percent
    }
    pub fn tiberium_growth_percent(&self) -> u16 {
        self.tiberium_growth_percent
    }

    pub fn set_crate_maximum(&mut self, value: i32) {
        self.crate_maximum = crate::rules::personal_rules::admitted_crate_count(value);
    }
    pub fn set_crate_minimum(&mut self, value: i32) {
        self.crate_minimum = crate::rules::personal_rules::admitted_crate_count(value);
    }
    pub fn set_crate_regen_minutes(&mut self, minutes: i32) {
        self.crate_regen_minutes =
            crate::rules::personal_rules::admitted_crate_regen_minutes(minutes);
    }
    pub fn set_tiberium_value_percent(&mut self, percent: u16) {
        self.tiberium_value_percent =
            crate::rules::personal_rules::admitted_tiberium_percent(i32::from(percent));
    }
    pub fn set_tiberium_growth_percent(&mut self, percent: u16) {
        self.tiberium_growth_percent =
            crate::rules::personal_rules::admitted_tiberium_percent(i32::from(percent));
    }
    /// Set all five crate and Tiberium overrides together, as one Game Options
    /// commit. 0 for a crate value keeps the scenario's own rules; 100 for a
    /// percentage keeps the scenario's own rules.
    pub fn set_crate_and_tiberium_settings(
        &mut self,
        crate_maximum: i32,
        crate_minimum: i32,
        crate_regen_minutes: i32,
        tiberium_value_percent: u16,
        tiberium_growth_percent: u16,
    ) {
        self.set_crate_maximum(crate_maximum);
        self.set_crate_minimum(crate_minimum);
        self.set_crate_regen_minutes(crate_regen_minutes);
        self.set_tiberium_value_percent(tiberium_value_percent);
        self.set_tiberium_growth_percent(tiberium_growth_percent);
    }

    pub fn unit_rebalance(&self) -> bool {
        self.unit_rebalance
    }
    pub fn set_unit_rebalance(&mut self, on: bool) {
        self.unit_rebalance = on;
    }

    pub fn dropship_loadout(&self) -> bool {
        self.dropship_loadout
    }
    pub fn set_dropship_loadout(&mut self, on: bool) {
        self.dropship_loadout = on;
    }

    pub fn retail_pathfinding(&self) -> bool {
        self.retail_pathfinding
    }
    pub fn wasm_budget(&self) -> u32 {
        self.wasm_budget
    }
    pub fn automation_allowed(&self) -> bool {
        self.automation_allowed
    }
    pub fn set_automation_allowed(&mut self, on: bool) {
        self.automation_allowed = on;
    }
    pub fn copilot(&self) -> &str {
        &self.copilot
    }
    /// Sets the selected player co-pilot `.wasm` file name in `Copilots/`.
    /// Empty or invalid file names clear the selection to Off.
    pub fn choose_copilot(&mut self, file: String) {
        let trimmed = file.trim();
        if !trimmed.is_empty() && crate::skirmish_launch::valid_bot_file_name(trimmed) {
            self.copilot = trimmed.to_owned();
        } else {
            self.copilot.clear();
        }
    }
    pub fn autosave_minutes(&self) -> u8 {
        self.autosave_minutes
    }
    pub fn save_compression(&self) -> bool {
        self.save_compression
    }
    pub fn solo_skirmish(&self) -> bool {
        self.solo_skirmish
    }
    pub fn movie_subtitle_outline(&self) -> bool {
        self.movie_subtitle_outline
    }
    pub fn commander_feedback(&self) -> bool {
        self.commander_feedback
    }
    pub fn custom_end_game_banner(&self) -> bool {
        self.custom_end_game_banner
    }
    pub fn custom_end_game_score(&self) -> bool {
        self.custom_end_game_score
    }
    pub fn custom_end_game_movie(&self) -> bool {
        self.custom_end_game_movie
    }
    pub fn health_bars(&self) -> HealthBarMode {
        self.health_bars
    }
    pub fn ares(&self) -> AresSetting {
        self.ares
    }
    pub fn kratos(&self) -> KratosSetting {
        self.kratos
    }
    pub fn npatch(&self) -> NpatchSetting {
        self.npatch
    }
    pub fn phobos(&self) -> crate::util::phobos_launch::PhobosSetting {
        self.phobos
    }
    pub fn ra2_mode(&self) -> bool {
        self.ra2_mode
    }

    #[cfg(target_os = "horizon")]
    pub fn diagnostic_logs(&self) -> bool {
        self.diagnostic_logs
    }
    pub fn color_vision(&self) -> ColorVisionMode {
        self.color_vision
    }
    pub fn font(&self) -> crate::ui::main_menu_dialogs::options::ClientFont {
        self.font
    }

    pub fn choose_font(&mut self, font: crate::ui::main_menu_dialogs::options::ClientFont) {
        self.font = font;
    }

    pub fn hd_art_on(&self) -> bool {
        self.hd_art_on
    }
    pub fn chat_translation(&self) -> ChatTranslation {
        self.chat_translation
    }
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }
    pub fn skipped_update(&self) -> &str {
        &self.skipped_update
    }
    pub fn online_name(&self) -> &str {
        &self.online_name
    }
    pub fn online_locale(&self) -> i32 {
        self.online_locale
    }
    pub fn display(&self) -> &DisplayTarget {
        &self.display
    }
    pub fn audio_output(&self) -> &str {
        &self.audio_output
    }
    pub fn detailed_eva_text(&self) -> bool {
        self.detailed_eva_text
    }
    pub fn eva_notification_compensation(&self) -> u8 {
        self.eva_notification_compensation
    }
    /// Whether detailed EVA text is active: either explicitly enabled or
    /// auto-enabled while EVA Notification Compensation throttles audio.
    pub fn effective_detailed_eva_text(&self) -> bool {
        self.detailed_eva_text || self.eva_notification_compensation > 0
    }
    pub fn convenience_help(&self) -> bool {
        self.convenience_help
    }
    pub fn building_production_queue(&self) -> bool {
        self.building_production_queue
    }
    pub fn compact_super_timers(&self) -> bool {
        self.compact_super_timers
    }
    pub fn grouped_super_timers(&self) -> bool {
        self.grouped_super_timers
    }
    pub fn superweapon_building_timers(&self) -> bool {
        self.superweapon_building_timers
    }
    /// Whether the six-tab sidebar draws: its box under the experimental
    /// master switch.
    pub fn effective_six_tabs(&self) -> bool {
        self.experimental_master && self.sidebar_six_tabs
    }
    /// Whether the next offline scenario plays per-factory queues: their box
    /// under the experimental master switch.
    pub fn effective_per_factory_queues(&self) -> bool {
        self.experimental_master && self.per_factory_queues
    }
    /// Whether non-production Touch HUD drawers keep 4-tab width while 6-tab
    /// mode is active.
    pub fn effective_compact_non_build_drawers(&self) -> bool {
        self.effective_six_tabs() && self.touch_hud_compact_drawers
    }

    /// Whether the experimental Left Support Powers sidebar draws: its box
    /// under the experimental master switch.
    pub fn effective_left_sw_bar(&self) -> bool {
        self.experimental_master && self.left_support_power_bar
    }

    pub fn left_support_power_layout(&self) -> LeftSupportPowerLayout {
        self.left_support_power_layout
    }

    pub fn left_support_power_scale(&self) -> LeftSupportPowerScale {
        self.left_support_power_scale
    }

    pub fn left_support_power_numbers(&self) -> bool {
        self.left_support_power_numbers
    }

    /// Whether the experimental chat box draws: its box under the
    /// experimental master switch.
    pub fn effective_chat_box(&self) -> bool {
        self.experimental_master && self.chat_box
    }

    pub fn chat_box_top_left(&self) -> ChatBoxTopLeft {
        self.chat_box_top_left
    }

    pub fn build_perimeter(&self) -> bool {
        self.build_perimeter
    }

    /// Whether the experimental build area perimeter draws while its master
    /// switch and its own tick are both on.
    pub fn effective_build_perimeter(&self) -> bool {
        self.experimental_master && self.build_perimeter
    }

    pub fn placement_preview(&self) -> bool {
        self.placement_preview
    }

    /// Whether the experimental building placement preview draws while its
    /// master switch and its own tick are both on.
    pub fn effective_placement_preview(&self) -> bool {
        self.experimental_master && self.placement_preview
    }

    /// `[VERA] UpgradeSymbols=`: upgrade crate symbols under units.
    pub fn upgrade_symbols(&self) -> bool {
        self.upgrade_symbols
    }

    /// Update `[VERA] UpgradeSymbols=`.
    pub fn set_upgrade_symbols(&mut self, on: bool) {
        self.upgrade_symbols = on;
    }

    /// Session-only opt-in for explicit profile captures. Never read from player settings.
    pub fn enable_play_profiles(&mut self) {
        self.play_profiles_enabled = true;
    }

    pub fn play_profiles_enabled(&self) -> bool {
        self.play_profiles_enabled
    }

    /// Currently active Play Profile id (`"default"` when unset).
    pub fn active_profile_id(&self) -> &str {
        if self.active_profile.is_empty() {
            crate::util::play_profiles::DEFAULT_PROFILE_ID
        } else {
            self.active_profile.as_str()
        }
    }

    /// Record the active Play Profile id (empty or `"default"` clears the key).
    pub fn set_active_profile_id(&mut self, id: &str) {
        let trimmed = id.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case(crate::util::play_profiles::DEFAULT_PROFILE_ID)
        {
            self.active_profile.clear();
        } else {
            self.active_profile = crate::util::play_profiles::canonical_profile_id(trimmed);
        }
    }

    /// Update the extra skirmish rule toggles exposed in Skirmish Game Options.
    pub fn set_skirmish_rule_switches(&mut self, building_production_queue: bool, auto_repair: bool) {
        self.building_production_queue = building_production_queue;
        self.auto_repair = auto_repair;
    }

    /// Whether an Options page box shows ticked from the profile: false for
    /// Full Screen and the FPS readout, which it does not store.
    pub fn box_ticked(&self, id: LauncherCheckboxId) -> bool {
        self.stored_box(id).is_some_and(|on| *on)
    }

    /// This frame's matrix for the shared frame-output filter
    /// (`[VERA] ColorVisionMode=`), or `None` for `Off`. Presentation only;
    /// the simulation never reads it, and the frame reads it live. Startup
    /// publishes it before an `AppState` exists: `render/` only ever sees a
    /// plain matrix.
    pub fn color_vision_matrix(&self) -> Option<crate::render::color_vision::Mat3> {
        use crate::render::color_vision as cv;
        use crate::ui::main_menu_dialogs::options::ColorVisionMode as Mode;
        match self.color_vision {
            Mode::Off => None,
            Mode::Generic | Mode::Deuteranopia => Some(cv::CORRECT_DEUTERANOPIA),
            Mode::Protanopia => Some(cv::CORRECT_PROTANOPIA),
            Mode::Tritanopia => Some(cv::CORRECT_TRITANOPIA),
        }
    }

    /// Whether VERA's HD radar draws (`[VERA] HdRadar=`); a capture takes its
    /// profile's choice (`CaptureRun::choices`).
    pub fn draws_hd_radar(&self, capture: Option<&CapturePresentation>) -> bool {
        capture.map_or(self.hd_radar, |capture| capture.hd_radar)
    }

    /// The Sidebar size the match frame uses; a capture takes its own,
    /// Normal unless its profile says.
    pub fn sidebar_size(&self, capture: Option<&CapturePresentation>) -> SidebarSize {
        capture.map_or(self.sidebar, |capture| capture.sidebar)
    }

    /// Whether the setup screens show VERA's own map pictures
    /// (`[VERA] HdMapPreviews=`, `app::map_picture`). Captures keep the map's
    /// `[PreviewPack]` picture, which retail comparisons check, and the
    /// browser build cannot start the hidden run that draws one.
    pub fn shows_hd_map_previews(&self, capture: Option<&CapturePresentation>) -> bool {
        crate::ui::main_menu_dialogs::options::HAS_HD_MAP_PREVIEWS
            && capture.is_none()
            && self.hd_map_previews
    }

    /// Whether VERA's online client draws its enlarged art smoothed
    /// (`[VERA] SmoothOnlineMenus=`). The native-UI diagnostics, the only
    /// sessions without that client, keep their art's own pixels.
    pub fn draws_smooth_online_menus(&self, native_shell_ui: bool) -> bool {
        self.smooth_online_menus && !native_shell_ui
    }
}

/// The profile value behind an Options page box, borrowed with `$borrow`
/// (`&` or `&mut`). Full Screen and the FPS readout are the window's and the
/// renderer's live state, which no profile stores.
macro_rules! stored_box {
    ($profile:expr, $id:expr, $($borrow:tt)+) => {{
        use LauncherCheckboxId as C;
        Some(match $id {
            C::FullScreen | C::PerformanceStats => return None,
            C::Tooltips => $($borrow)+ $profile.tooltips,
            C::TargetLines => $($borrow)+ $profile.unit_action_lines,
            C::ShowHidden => $($borrow)+ $profile.show_hidden,
            C::OriginalShape => $($borrow)+ $profile.original_shape,
            C::YrOriginalStyle => $($borrow)+ $profile.yr_original_style,
            C::MixEditionPlaylists => $($borrow)+ $profile.mix_edition_playlists,
            C::DistanceSound => $($borrow)+ $profile.distance_sound,
            C::ShiftQueue => $($borrow)+ $profile.shift_queue,
            C::AutoRepair => $($borrow)+ $profile.auto_repair,
            #[cfg(target_os = "android")]
            C::Ra2Mode => $($borrow)+ $profile.ra2_mode,
            #[cfg(target_os = "horizon")]
            C::DiagnosticLogs => $($borrow)+ $profile.diagnostic_logs,
            C::MouseWheelZoom => $($borrow)+ $profile.mouse_wheel_zoom,
            C::ScrollWheelQueue => $($borrow)+ $profile.scroll_wheel_queue,
            #[cfg(target_os = "android")]
            C::TouchControls => $($borrow)+ $profile.touch_controls,
            #[cfg(target_os = "android")]
            C::TouchCameraStick => $($borrow)+ $profile.touch_camera_stick,
            #[cfg(target_os = "android")]
            C::PinchZoom => $($borrow)+ $profile.pinch_zoom,
            #[cfg(target_os = "android")]
            C::ClassicTouch => $($borrow)+ $profile.classic_touch,
            C::RightClickOrders => $($borrow)+ $profile.right_click_orders,
            C::MinimapBeacons => $($borrow)+ $profile.minimap_beacons,
            C::TeammateCursors => $($borrow)+ $profile.teammate_cursors,
            C::LockCursor => $($borrow)+ $profile.lock_cursor,
            C::VeraIcon => $($borrow)+ $profile.vera_icon,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            C::DiscordPresence => $($borrow)+ $profile.discord_presence,
            C::HdRadar => $($borrow)+ $profile.hd_radar,
            C::SmoothOnlineMenus => $($borrow)+ $profile.smooth_online_menus,
            C::WideMainMenu => $($borrow)+ $profile.wide_main_menu,
            C::VSync => $($borrow)+ $profile.vsync,
            C::RenderInterpolation => $($borrow)+ $profile.render_interpolation,
            C::HighRefreshRateInBattle => $($borrow)+ $profile.high_refresh_rate_in_battle,
            C::HdMapPreviews => $($borrow)+ $profile.hd_map_previews,
            C::SkipIntro => $($borrow)+ $profile.skip_intro,
            C::ShowStringKeys => $($borrow)+ $profile.show_string_keys,
            C::CustomEndGameBanner => $($borrow)+ $profile.custom_end_game_banner,
            C::CustomEndGameScore => $($borrow)+ $profile.custom_end_game_score,
            C::CustomEndGameMovie => $($borrow)+ $profile.custom_end_game_movie,
            C::CommanderFeedback => $($borrow)+ $profile.commander_feedback,
            C::DetailedEvaText => $($borrow)+ $profile.detailed_eva_text,
            C::ConvenienceHelp => $($borrow)+ $profile.convenience_help,
            C::BuildingProductionQueue => $($borrow)+ $profile.building_production_queue,
            C::AutomationAllowed => $($borrow)+ $profile.automation_allowed,
            C::CompactSuperTimers => $($borrow)+ $profile.compact_super_timers,
            C::GroupedSuperTimers => $($borrow)+ $profile.grouped_super_timers,
            #[cfg(target_os = "android")]
            C::TouchHudCompactDrawers => $($borrow)+ $profile.touch_hud_compact_drawers,
            C::ExperimentalMaster => $($borrow)+ $profile.experimental_master,
            C::SidebarSixTabs => $($borrow)+ $profile.sidebar_six_tabs,
            C::PerFactoryQueues => $($borrow)+ $profile.per_factory_queues,
            C::LeftSupportPowerBar => $($borrow)+ $profile.left_support_power_bar,
            C::LeftSupportPowerNumbers => $($borrow)+ $profile.left_support_power_numbers,
            C::BuildPerimeter => $($borrow)+ $profile.build_perimeter,
            C::ChatBox => $($borrow)+ $profile.chat_box,
            C::PlacementPreview => $($borrow)+ $profile.placement_preview,
            C::AllowCheats => $($borrow)+ $profile.skirmish_cheats,
        })
    }};
}

/// How the profile changes, named for what the player or the game does. The
/// caller that changes it saves it where it did before.
impl RetailOptionsProfile {
    fn stored_box(&self, id: LauncherCheckboxId) -> Option<&bool> {
        stored_box!(self, id, &)
    }

    fn stored_box_mut(&mut self, id: LauncherCheckboxId) -> Option<&mut bool> {
        stored_box!(self, id, &mut)
    }

    /// An Options page box ticked or unticked, which the profile keeps at
    /// once; Full Screen and the FPS readout keep nothing here.
    pub fn tick_box(&mut self, id: LauncherCheckboxId, on: bool) {
        if let Some(stored) = self.stored_box_mut(id) {
            *stored = on;
        }
    }

    /// The Options page's Zoom list.
    pub fn choose_zoom(&mut self, zoom: Zoom) {
        self.zoom = zoom;
    }

    /// The Options page's Sidebar list.
    pub fn choose_sidebar(&mut self, sidebar: SidebarSize) {
        self.sidebar = sidebar;
    }

    /// The Options page's Sidebar Columns list.
    pub fn choose_sidebar_columns(&mut self, columns: SidebarColumns) {
        self.sidebar_columns = columns;
    }

    /// The Options page's Health Bars list.
    pub fn choose_health_bars(&mut self, mode: HealthBarMode) {
        self.health_bars = mode;
    }

    /// The Options page's Ares list, read at the next start.
    pub fn choose_ares(&mut self, setting: AresSetting) {
        self.ares = setting;
    }

    /// The Options page's Kratos list, read at the next start.
    pub fn choose_kratos(&mut self, setting: KratosSetting) {
        self.kratos = setting;
    }

    /// The Options page's NPatch list, read at the next start.
    pub fn choose_npatch(&mut self, setting: NpatchSetting) {
        self.npatch = setting;
    }

    /// The Options page's Phobos list, read at the next start.
    pub fn choose_phobos(&mut self, setting: crate::util::phobos_launch::PhobosSetting) {
        self.phobos = setting;
    }

    /// The Options page's Graphics API list, read at the next start.
    pub fn choose_graphics_api(&mut self, api: GraphicsApi) {
        self.graphics_api = api;
    }

    /// The Options page's Colour Vision list.
    pub fn choose_color_vision(&mut self, mode: ColorVisionMode) {
        self.color_vision = mode;
    }

    /// HD art on or off: the Options page's HD Look list and the HD art key.
    pub fn show_hd_art(&mut self, on: bool) {
        self.hd_art_on = on;
    }

    /// The Options page's Display list.
    pub fn choose_display(&mut self, display: DisplayTarget) {
        self.display = display;
    }

    /// The Options page's Audio Output list, by cpal's name for the device.
    pub fn choose_audio_output(&mut self, id: String) {
        self.audio_output = id;
    }

    /// The Options page's House Color Strength slider.
    pub fn choose_house_color_strength(&mut self, strength: u8) {
        self.house_color_strength = strength;
    }

    /// The Options page's Wheel Zoom Step slider (`1..=20%`).
    pub fn choose_wheel_zoom_step(&mut self, step: u8) {
        self.wheel_zoom_step =
            crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_step(i32::from(step));
    }

    /// The Options page's Wheel Zoom Smoothness slider (`0..=10`).
    pub fn choose_wheel_zoom_smoothness(&mut self, smoothness: u8) {
        self.wheel_zoom_smoothness =
            crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_smoothness(i32::from(
                smoothness,
            ));
    }

    /// The Options page's EVA Notification Compensation slider (`0..=3`).
    pub fn choose_eva_notification_compensation(&mut self, level: u8) {
        self.eva_notification_compensation =
            crate::ui::main_menu_dialogs::options::clamp_eva_notification_compensation(i32::from(
                level,
            ));
    }

    /// The Experimental page's Left Support Powers layout mode.
    pub fn choose_left_support_power_layout(&mut self, layout: LeftSupportPowerLayout) {
        self.left_support_power_layout = layout;
    }

    /// The Experimental page's Left Support Powers cameo scale.
    pub fn choose_left_support_power_scale(&mut self, scale: LeftSupportPowerScale) {
        self.left_support_power_scale = scale;
    }

    /// The Experimental page's top-left message area choice for the chat box.
    pub fn choose_chat_box_top_left(&mut self, choice: ChatBoxTopLeft) {
        self.chat_box_top_left = choice;
    }

    /// The Options page's Language list, once the language is in use.
    pub fn choose_language(&mut self, tag: String) {
        self.language = Some(tag);
    }

    /// The accepted Detail of `OptionsClass__ApplyFromLauncherDialog`
    /// `0x0055FAA0`. Answers whether it changed: the lighting resamples
    /// only then.
    pub fn choose_detail_level(&mut self, detail: i32) -> bool {
        let changed = self.detail_level != detail;
        self.detail_level = detail;
        changed
    }

    /// External launch choices only apply to this game's session.
    pub fn use_launch_speed(&mut self, speed: i32) {
        self.launch_speed = Some(speed);
    }

    pub fn use_launch_difficulty(&mut self, difficulty: i32) {
        self.launch_difficulty = Some(difficulty);
    }

    pub fn use_launch_cheats(&mut self, enabled: Option<bool>) {
        self.launch_cheats = enabled;
    }

    /// Explicit edits in the game's own controls still update the preference.
    pub fn choose_difficulty(&mut self, difficulty: i32) {
        self.launch_difficulty = None;
        self.difficulty = difficulty;
    }

    /// The Options page's accepted Scroll Rate.
    pub fn choose_scroll_rate(&mut self, rate: i32) {
        self.scroll_rate = rate;
    }

    /// The game speed explicitly chosen in Game Options.
    pub fn choose_game_speed(&mut self, speed: i32) {
        self.launch_speed = None;
        self.game_speed = speed;
    }

    /// One channel's volume through its setter, `0x005FA4A0` (Score, with
    /// [`Self::set_score_volume`]'s upper-only clamp), `0x005FA510` (Sound) or
    /// `0x005FA590` (Voice). Answers the value stored, which the channel's
    /// output then takes.
    pub fn store_volume(&mut self, channel: AudioVolume, volume: f32) -> f32 {
        match channel {
            AudioVolume::Score => {
                self.set_score_volume(f64::from(volume));
                self.score_volume
            }
            AudioVolume::Sound => {
                self.sound_volume = volume;
                volume
            }
            AudioVolume::Voice => {
                self.voice_volume = volume;
                volume
            }
        }
    }

    /// The Sound page's Play (on) and Stop (off).
    pub fn choose_in_game_music(&mut self, on: bool) {
        self.in_game_music = on;
    }

    /// The Sound page's Shuffle (`shuffle`) or Repeat box: the two exclude
    /// each other (`0x006B6300`). Answers `(repeat, shuffle)`, which the theme
    /// player takes.
    pub fn toggle_score_option(&mut self, shuffle: bool) -> (bool, bool) {
        if shuffle {
            self.is_score_shuffle = !self.is_score_shuffle;
            if self.is_score_shuffle {
                self.is_score_repeat = false;
            }
        } else {
            self.is_score_repeat = !self.is_score_repeat;
            if self.is_score_repeat {
                self.is_score_shuffle = false;
            }
        }
        (self.is_score_repeat, self.is_score_shuffle)
    }

    /// A match's hotkey shows or hides the super weapon building timers; the
    /// next scenario starts from the choice.
    pub fn show_superweapon_building_timers(&mut self, on: bool) {
        self.superweapon_building_timers = on;
    }

    /// A match's hotkey shows or hides the convenience help rows, the same
    /// switch as the Options page's box.
    pub fn show_convenience_help(&mut self, on: bool) {
        self.convenience_help = on;
    }

    /// A main-menu typed code (`0x00531EB9..0x00531EC8`): `HIRES` and `TOGGLE`
    /// toggle the `[Video]` bytes behind them, which the native writer never
    /// saves; the other codes' flags are the typed-code buffer's own. VERA's
    /// Options page has no resolution list to read AllowHiResModes
    /// (`0x0056017A..0x005601FA`), and AllowModeToggle is read only at
    /// startup, so neither code changes anything else this session.
    pub fn toggle_typed_code(&mut self, code: MainMenuTypedCode) {
        let flag = match code {
            MainMenuTypedCode::HiRes => &mut self.allow_hi_res_modes,
            MainMenuTypedCode::Toggle => &mut self.allow_mode_toggle,
            MainMenuTypedCode::Pengo | MainMenuTypedCode::TheTeam => return,
        };
        *flag = !*flag;
    }

    /// `Main__PrepareSession` before a LAN or WOL session clears `HIRES`'s
    /// byte; `TOGGLE`'s row keeps its own.
    pub fn prepare_network_session(&mut self) {
        self.allow_hi_res_modes = false;
    }

    /// The main menu's edition switch (docs/en/ra2-mode.md), read at the next
    /// start. The profile with the new edition is written to `settings_dir`
    /// first and keeps it only once the file holds it, so a failed write
    /// leaves the edition this run saved before.
    pub fn save_edition(
        &mut self,
        ra2_mode: bool,
        settings_dir: Option<&Path>,
    ) -> io::Result<()> {
        let saved = std::mem::replace(&mut self.ra2_mode, ra2_mode);
        let written = settings_dir
            .ok_or_else(|| io::Error::other("no game configuration"))
            .and_then(|dir| self.commit_settings(dir));
        if written.is_err() {
            self.ra2_mode = saved;
        }
        written
    }

    /// VERA's Switch Layout on the wide Skirmish page: its map preview moves
    /// between the right panel and large under the player rows.
    pub fn switch_skirmish_layout(&mut self) {
        self.skirmish_panel_map = !self.skirmish_panel_map;
    }

    /// The skirmish Game Options box's OK: the rules the next game reads.
    pub fn keep_skirmish_rules(
        &mut self,
        superweapon_limit: u8,
        terrain_deformation: bool,
        fix_original_bugs: bool,
        retail_pathfinding: bool,
        skirmish_cheats: bool,
    ) {
        self.superweapon_limit = superweapon_limit;
        self.terrain_deformation = terrain_deformation;
        self.fix_original_bugs = fix_original_bugs;
        self.retail_pathfinding = retail_pathfinding;
        self.skirmish_cheats = skirmish_cheats;
    }

    /// WOL Options' OK: the nine `[WOnline]` preferences and the page's chat
    /// translation. Answers whether the translation changed, which decides
    /// its own write.
    pub fn accept_wol_options(
        &mut self,
        preferences: WolPreferences,
        translation: ChatTranslation,
    ) -> bool {
        self.wol_preferences = preferences;
        let changed = self.chat_translation != translation;
        self.chat_translation = translation;
        changed
    }

    /// WOL Options' Lobby Music box.
    pub fn choose_lobby_music(&mut self, lobby_music: i32) {
        self.wol_preferences.lobby_music = lobby_music;
    }

    /// The online lobby Options page's translation list. Answers whether the
    /// pick changed the translation.
    pub fn choose_chat_translation(&mut self, translation: ChatTranslation) -> bool {
        let changed = self.chat_translation != translation;
        self.chat_translation = translation;
        changed
    }

    /// The name of a successful online sign-in, or none once that account is
    /// deleted. Answers whether it changed.
    pub fn remember_online_name(&mut self, name: &str) -> bool {
        if self.online_name == name {
            return false;
        }
        self.online_name = name.to_owned();
        true
    }

    /// The player card's country. Answers whether it changed.
    pub fn choose_online_locale(&mut self, locale: i32) -> bool {
        let changed = self.online_locale != locale;
        self.online_locale = locale;
        changed
    }

    /// The `WOL:ResolutionLimited*` box's Yes: the channel's limited screen
    /// size.
    pub fn accept_resolution_limit(&mut self, width: i32, height: i32) {
        self.screen_width = width;
        self.screen_height = height;
    }

    /// The updater's Skip This Version.
    pub fn skip_update(&mut self, version: String) {
        self.skipped_update = version;
    }

    /// The window's own full-screen state, which the profile follows every
    /// event-loop pass. Answers whether it changed.
    pub fn follow_full_screen(&mut self, full_screen: bool) -> bool {
        let changed = self.full_screen != full_screen;
        self.full_screen = full_screen;
        changed
    }

    /// A shell capture's request: its wide menus and the wide Skirmish page's
    /// map placement.
    pub fn apply_capture_layout(&mut self, wide_main_menu: bool, skirmish_panel_map: bool) {
        self.wide_main_menu = wide_main_menu;
        self.skirmish_panel_map = skirmish_panel_map;
    }

    /// The movies capture's diagnostic override: every movie of `catalog`
    /// unlocked.
    pub fn unlock_every_movie(&mut self, catalog: MovieCatalog) {
        self.movie_progress[catalog as usize] = catalog.full_progress();
    }
}

#[cfg(any(test, feature = "test-support"))]
impl RetailOptionsProfile {
    /// Test hook: the profile a `VERA.INI` holding `text` loads, through the
    /// production reader.
    pub fn from_ini_text(text: &str) -> Self {
        let ini = IniFile::from_bytes(text.as_bytes()).expect("test VERA.INI parses");
        let mut profile = Self::default();
        profile.apply_ini(&ini);
        profile
    }

    /// Test hook: a profile whose three volumes hold `volume` as stored, past
    /// the clamps of the reader and of [`Self::store_volume`], for the edges
    /// of the controls' own projections.
    pub fn with_raw_volumes(volume: f32) -> Self {
        Self {
            score_volume: volume,
            sound_volume: volume,
            voice_volume: volume,
            ..Self::default()
        }
    }
}

/// `0x0077DED0`: ReadInt `0x5276D0` for seven keys and ReadBool `0x5295F0`
/// for two, each with a constant default (not the retained value), no clamps.
fn read_wol_preferences(
    wonline: &crate::rules::ini_parser::IniSection,
) -> crate::ui::wol_options::WolPreferences {
    crate::ui::wol_options::WolPreferences {
        allow_page: wonline.read_int("AllowPage", 1),
        allow_find: wonline.read_int("AllowFind", 1),
        lang_filter: wonline.read_int("LangFilter", 1),
        lobby_music: wonline.read_int("LobMusic", 1),
        show_all: wonline.read_int("ShowAll", 1),
        display_asian: wonline.read_int("DisplayAsian", 1),
        display_latin: wonline.read_int("DisplayLatin", 1),
        display_buddies: wonline.read_bool("DisplayBuddies", false),
        display_clan: wonline.read_bool("DisplayClan", false),
    }
}

fn upper_only_volume(value: f64) -> f32 {
    // An explicit branch matters for NaN: native's ordered comparison is
    // false, so NaN passes through instead of `min` selecting the other input.
    if value >= 1.0 { 1.0 } else { value as f32 }
}

/// The Lock Cursor box's key, `[VERA] LockCursorInMatch=`: the lock holds only
/// during a match. It replaced `LockCursor=`, which every options save wrote
/// as `no` whether or not the player chose, so only its `yes` still counts.
const LOCK_CURSOR_KEY: &str = "LockCursorInMatch";

/// The HD art switch's key, `[VERA] HdArtWithPack=`. It replaced `HdArt=`,
/// which started off and which every options save wrote as `no` whether or not
/// the player chose, so nothing reads that one any more.
const HD_ART_KEY: &str = "HdArtWithPack";

/// The Lock Cursor box as the program that started the game sets it, over
/// what the profile held, and saved from then on like the player's own choice
/// (a launcher holding the pointer for its players): the page's
/// `?lock-cursor=on|off` in the browser (`web::set_lock_cursor_override`),
/// `VERA20K_LOCK_CURSOR=on|off` elsewhere. `None` leaves the profile's.
fn lock_cursor_override() -> Option<bool> {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    return crate::web::host::lock_cursor_override();
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    match std::env::var("VERA20K_LOCK_CURSOR")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "on" | "1" | "yes" | "true" => Some(true),
        "off" | "0" | "no" | "false" => Some(false),
        _ => None,
    }
}

fn format_bool(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// Lift a configured `[VERA] ShiftQueueCount=` into the range a click can use.
///
/// `read_int` answers 0 for a present-but-nonnumeric value and a hand-edited
/// file can hold any `i32`, so both ends are clamped: below the minimum a
/// click would queue nothing, above the maximum one press could flood the
/// strip past what the factory would ever accept from one click.
fn clamp_shift_queue_count(value: i32) -> u32 {
    value.clamp(
        *SHIFT_QUEUE_COUNT_RANGE.start() as i32,
        *SHIFT_QUEUE_COUNT_RANGE.end() as i32,
    ) as u32
}

fn apply_formatted_section<const N: usize>(
    input: &[u8],
    section: &str,
    values: &[(&'static str, String); N],
) -> Vec<u8> {
    let borrowed: Vec<(&str, &str)> = values
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect();
    set_ini_values(input, section, &borrowed)
}

/// The NetID obfuscation: every UTF-16 unit is bitwise-NOT'd, and a unit
/// that becomes zero is stored as `0xFFFF` so the string keeps its length
/// (`0x005FABD2..0x005FABEC`, `0x005FAFC6..0x005FAFE0`).
fn flip_net_id_units(units: &[u16]) -> Vec<u16> {
    units
        .iter()
        .map(|unit| match !unit {
            0 => 0xFFFF,
            flipped => flipped,
        })
        .collect()
}

/// Decode `[Network] NetID` into movie progress. Both fields start at -1, the
/// first two `wcstok(L" ")` tokens are read with `wcstol` minus one, and a
/// value beyond the edition's last row falls back to -1 (gamemd 0x005FAC36,
/// RA2 game.exe 0x005D90D3).
fn decode_net_id(section: &IniSection, key: &str, catalog: MovieCatalog) -> MovieProgress {
    let units = section.read_comma_hex_utf16(key, &[], NET_ID_UNITS);
    let text = flip_net_id_units(&units);
    let mut tokens = text
        .split(|unit| *unit == u16::from(b' '))
        .filter(|token| !token.is_empty());
    let mut progress = MovieProgress::default();
    if let Some(token) = tokens.next() {
        progress.soviet = crate::util::native_string::crt_wcstol(token, 10).wrapping_sub(1);
        if let Some(token) = tokens.next() {
            progress.allied = crate::util::native_string::crt_wcstol(token, 10).wrapping_sub(1);
        }
    }
    let last = catalog.full_progress();
    let clamp = |value, last| {
        if (-1..=last).contains(&value) {
            value
        } else {
            -1
        }
    };
    progress.soviet = clamp(progress.soviet, last.soviet);
    progress.allied = clamp(progress.allied, last.allied);
    progress
}

/// Encode movie progress the way `WriteToINI` does: `swprintf(L"%d %d",
/// soviet + 1, allied + 1)`, flipped, then written as comma hex.
fn encode_net_id(progress: MovieProgress) -> String {
    let text = format!(
        "{} {}",
        progress.soviet.wrapping_add(1),
        progress.allied.wrapping_add(1)
    );
    let units: Vec<u16> = text.encode_utf16().collect();
    crate::rules::ini_value::encode_comma_hex_utf16(&flip_net_id_units(&units))
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[test]
    fn client_font_round_trips_and_defaults_to_classic() {
        let startup = RetailStartupOptions::default();
        for (input, expected) in [
            (&b""[..], "Font=Classic"),
            (&b"[VERA]\nFont=invalid\n"[..], "Font=Classic"),
            (&b"[VERA]\nFont=NotoSansCJK\n"[..], "Font=NotoSansCJK"),
        ] {
            let initial = load_snapshot(&startup, input).retained_profile;
            let written = initial.transform_settings(input);
            assert!(String::from_utf8_lossy(&written).contains(expected));
            let restored = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(initial.font(), restored.font());
        }
    }

    #[test]
    fn crate_and_tiberium_settings_round_trip_in_vera_ini() {
        let startup = RetailStartupOptions::default();
        let defaults = load_snapshot(&startup, b"").retained_profile;
        assert_eq!(
            (
                defaults.crate_maximum(),
                defaults.crate_minimum(),
                defaults.crate_regen_minutes(),
                defaults.tiberium_value_percent(),
                defaults.tiberium_growth_percent(),
            ),
            (0, 0, 0, 100, 100)
        );

        let mut chosen = RetailOptionsProfile::default();
        chosen.set_crate_and_tiberium_settings(64, 4, 5, 200, 0);
        let written = chosen.transform_settings(b"");
        let text = String::from_utf8_lossy(&written);
        for expected in [
            "CrateMaximum=64",
            "CrateMinimum=4",
            "CrateRegen=5",
            "TiberiumValuePercent=200",
            "TiberiumGrowthPercent=0",
        ] {
            assert!(text.contains(expected), "missing {expected} in {text}");
        }
        let restored = load_snapshot(&startup, &written).retained_profile;
        assert_eq!(
            (
                restored.crate_maximum(),
                restored.crate_minimum(),
                restored.crate_regen_minutes(),
                restored.tiberium_value_percent(),
                restored.tiberium_growth_percent(),
            ),
            (64, 4, 5, 200, 0)
        );

        // Hand-edited VERA.INI values are clamped to the admitted ranges.
        let clamped = load_snapshot(
            &startup,
            b"[VERA]\nCrateMaximum=999\nCrateMinimum=-4\nCrateRegen=99\n\
              TiberiumValuePercent=999\nTiberiumGrowthPercent=-2\n",
        )
        .retained_profile;
        assert_eq!(
            (
                clamped.crate_maximum(),
                clamped.crate_minimum(),
                clamped.crate_regen_minutes(),
                clamped.tiberium_value_percent(),
                clamped.tiberium_growth_percent(),
            ),
            (255, 0, 15, 300, 0)
        );
    }

    #[test]
    fn network_settings_read_native_defaults_and_narrow_socket_only() {
        let defaults = load_snapshot(&RetailStartupOptions::default(), b"").retained_profile;
        assert_eq!((defaults.network_socket, defaults.network_card), (65535, 0));
        assert!(defaults.network_destination.is_empty());
        let loaded = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nSocket=65536\nNetCard=-2\nDestNet=  aa.bb.cc.dd  \n",
        )
        .retained_profile;
        assert_eq!((loaded.network_socket, loaded.network_card), (0, -2));
        assert_eq!(loaded.network_destination, "aa.bb.cc.dd");
    }

    #[test]
    fn destination_round_trips_native_bytes_without_utf8_encoding() {
        let loaded = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Network]\nDestNet=1\xe9.2.3.4\n",
        )
        .retained_profile;
        let output = loaded.transform_settings(b"[Network]\nDestNet=old\n");
        let reloaded = load_snapshot(&RetailStartupOptions::default(), &output).retained_profile;
        assert_eq!(loaded.network_destination, "1é.2.3.4");
        assert_eq!(reloaded.network_destination, loaded.network_destination);
    }

    fn load_snapshot(startup: &RetailStartupOptions, bytes: &[u8]) -> RetailOptionsLoad {
        RetailOptionsLoad::from_settings_with(Path::new("C:/retail"), startup, |_| {
            Ok(bytes.to_vec())
        })
    }

    /// Executed Options5FA4A0 controls retain the input/store f32 bits,
    /// including upper clamp, signed zero, negative and nonfinite values.
    #[test]
    fn score_volume_store_matches_native_options_setter() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/sound_theme_metadata.json",
        ))
        .unwrap();
        let cases = corpus["score_volume_cases"].as_array().unwrap();
        assert_eq!(cases.len(), 16);
        for case in cases {
            let input = f32::from_bits(case["input_f32_bits"].as_u64().unwrap() as u32);
            let mut profile = RetailOptionsProfile::default();
            profile.set_score_volume(f64::from(input));
            assert_eq!(
                profile.score_volume.to_bits(),
                case["stored_f32_bits"].as_u64().unwrap() as u32,
                "{case}"
            );
        }
    }

    #[test]
    fn first_start_preserves_imported_audio_and_keeps_saved_choices() {
        let audio = |p: &RetailOptionsProfile| {
            (
                p.sound_volume,
                p.voice_volume,
                p.score_volume,
                p.is_score_repeat,
                p.is_score_shuffle,
                p.sound_latency,
                p.in_game_music,
            )
        };
        let startup = RetailStartupOptions::default();
        // A profile the original game or an older VERA20k wrote.
        let old = b"[Options]\nGameSpeed=5\n[Audio]\nSoundVolume=0.5\nVoiceVolume=0.6\n\
ScoreVolume=0.3\nIsScoreShuffle=yes\nSoundLatency=4\nInGameMusic=no\n[VERA]\nZoom=150\n";
        let first = load_snapshot(&startup, old).retained_profile;
        assert_eq!(first.sound_volume, 0.5);
        assert_eq!(first.voice_volume, 0.6);
        assert_eq!(first.score_volume, 0.3);
        assert!(first.is_score_shuffle);
        assert!(!first.in_game_music);
        assert_eq!(first.game_speed, 5);

        // Any save records it, so the player's choices survive restarts.
        let chosen = RetailOptionsProfile {
            sound_volume: 0.25,
            ..first
        };
        let saved = chosen.transform_settings(old);
        let second = load_snapshot(&startup, &saved).retained_profile;
        assert_eq!(audio(&second), audio(&chosen));
    }

    #[test]
    fn width_only_snapshot_uses_fallback_window_then_rereads_retained_width() {
        let reads = Cell::new(0);
        let load = RetailOptionsLoad::from_settings_with(
            Path::new("C:/retail"),
            &RetailStartupOptions::default(),
            |path| {
                reads.set(reads.get() + 1);
                assert_eq!(path, Path::new("C:/retail").join(profile_file::FILENAME));
                Ok(b"[Options]\nGameSpeed=5\n[Video]\nScreenWidth=640\n".to_vec())
            },
        );

        assert_eq!(reads.get(), 1, "both semantic reads share one snapshot");
        assert_eq!(
            load.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                load.retained_profile.screen_width,
                load.retained_profile.screen_height,
            ),
            (640, 600)
        );
        assert_eq!(
            load.retained_profile.game_speed, 5,
            "the later pass still loads non-Video profile fields"
        );
    }

    #[test]
    fn no_snapshot_paths_preserve_complete_argv_and_fallback_partial_argv() {
        let complete = RetailStartupOptions {
            screen_width: 1024,
            screen_height: 768,
            ..RetailStartupOptions::default()
        };
        let missing =
            RetailOptionsLoad::from_settings_with(Path::new("C:/retail"), &complete, |_| {
                Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
            });
        assert_eq!(
            missing.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                missing.retained_profile.screen_width,
                missing.retained_profile.screen_height,
            ),
            (1024, 768)
        );

        let partial = RetailStartupOptions {
            screen_width: 1280,
            screen_height: SCREEN_SIZE_UNSET,
            ..RetailStartupOptions::default()
        };
        let partial = RetailOptionsLoad::without_settings(&partial);
        assert_eq!(
            partial.startup_shell_screen,
            ScreenSize {
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            (
                partial.retained_profile.screen_width,
                partial.retained_profile.screen_height,
            ),
            (800, 600)
        );
    }

    #[test]
    fn vera_display_preferences_round_trip_in_their_own_section() {
        use crate::ui::main_menu_dialogs::options::{SidebarColumns, SidebarSize, Zoom};
        let defaults = load_snapshot(
            &RetailStartupOptions::default(),
            b"[Video]\nScreenWidth=800\n",
        );
        assert!(!defaults.retained_profile.full_screen);
        assert_eq!(defaults.retained_profile.zoom, Zoom::Auto);
        assert!(!defaults.retained_profile.original_shape);
        assert_eq!(defaults.retained_profile.sidebar, SidebarSize::Normal);
        // The sidebar keeps gamemd's two columns until the list says otherwise.
        assert_eq!(
            defaults.retained_profile.sidebar_columns,
            SidebarColumns::Two
        );
        assert!(!defaults.retained_profile.yr_original_style);
        // Shift + left click queues one copy, as in gamemd, until it is ticked.
        assert!(!defaults.retained_profile.shift_queue);
        // The retail minimum-player gate stays until SoloSkirmish= is enabled.
        assert!(!defaults.retained_profile.solo_skirmish);
        assert_eq!(
            defaults.retained_profile.shift_queue_count,
            DEFAULT_SHIFT_QUEUE_COUNT
        );

        let load = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nFullScreen=yes\nZoom=2\nOriginalShape=yes\nSidebar=150\nShiftQueue=yes\nShiftQueueCount=8\nSoloSkirmish=yes\n",
        );
        assert!(load.retained_profile.full_screen);
        // The first release saved the whole factor.
        assert_eq!(load.retained_profile.zoom, Zoom::Percent(200));
        assert!(load.retained_profile.original_shape);
        assert_eq!(load.retained_profile.sidebar, SidebarSize::Large);
        assert!(!load.retained_profile.yr_original_style);
        assert!(!load.retained_profile.mix_edition_playlists);
        // Distance shapes the sound until the player turns it off, and never
        // in a capture.
        let capture = CapturePresentation::default();
        assert!(load.retained_profile.plays_distance_sound(None));
        assert!(!load.retained_profile.plays_distance_sound(Some(&capture)));
        assert!(!load.retained_profile.skip_intro);
        assert!(load.retained_profile.shift_queue);
        assert!(load.retained_profile.solo_skirmish);
        assert_eq!(load.retained_profile.shift_queue_count, 8);
        // A value this build doesn't know reads as Auto.
        let unknown = load_snapshot(&RetailStartupOptions::default(), b"[VERA]\nZoom=9\n");
        assert_eq!(unknown.retained_profile.zoom, Zoom::Auto);
        // Nor does an unknown column count leave the original layout.
        let unknown_columns = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nSidebarColumns=9\n",
        );
        assert_eq!(
            unknown_columns.retained_profile.sidebar_columns,
            SidebarColumns::Two
        );

        let profile = RetailOptionsProfile {
            full_screen: true,
            zoom: Zoom::Percent(150),
            original_shape: true,
            sidebar: SidebarSize::ExtraLarge,
            sidebar_columns: SidebarColumns::Four,
            yr_original_style: true,
            skip_intro: true,
            show_string_keys: true,
            mix_edition_playlists: true,
            distance_sound: false,
            shift_queue: true,
            shift_queue_count: 7,
            solo_skirmish: true,
            ..RetailOptionsProfile::default()
        };
        let output =
            String::from_utf8(profile.transform_settings(b"[Video]\r\nScreenWidth=800\r\n"))
                .unwrap();
        assert!(
            output.contains(
                "[VERA]\r\nFullScreen=yes\r\nZoom=150\r\nOriginalShape=yes\r\nSidebar=200\r\nSidebarColumns=4\r\nYROriginalStyle=yes\r\nMixEditionPlaylists=yes\r\nDistanceSound=no\r\nSkipIntro=yes\r\nShiftQueue=yes\r\nShiftQueueCount=7\r\nSoloSkirmish=yes\r\n"
            ),
            "{output}"
        );
        let reread = load_snapshot(&RetailStartupOptions::default(), output.as_bytes());
        assert!(reread.retained_profile.full_screen);
        assert_eq!(reread.retained_profile.zoom, Zoom::Percent(150));
        assert!(reread.retained_profile.original_shape);
        assert_eq!(reread.retained_profile.sidebar, SidebarSize::ExtraLarge);
        assert_eq!(
            reread.retained_profile.sidebar_columns,
            SidebarColumns::Four
        );
        assert!(reread.retained_profile.yr_original_style);
        assert!(reread.retained_profile.mix_edition_playlists);
        assert!(!reread.retained_profile.plays_distance_sound(None));
        assert!(reread.retained_profile.skip_intro);
        assert!(reread.retained_profile.show_string_keys);
        assert!(reread.retained_profile.shift_queue);
        assert!(reread.retained_profile.solo_skirmish);
        assert_eq!(reread.retained_profile.shift_queue_count, 7);

        // A profile saved while the switch was `SkipStartupLogo=` keeps its
        // choice, and the next write renames the key.
        let legacy = b"[VERA]\nSkipStartupLogo=yes\n";
        let load = load_snapshot(&RetailStartupOptions::default(), legacy);
        assert!(load.retained_profile.skip_intro);
        let written = String::from_utf8(load.retained_profile.transform_settings(legacy)).unwrap();
        assert!(
            written.contains("SkipIntro=yes") && !written.contains("SkipStartupLogo"),
            "{written}"
        );
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn viewer_gifts_local_setting_keeps_cheat_rpc_off() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(
            &startup,
            b"[VERA]\nCheatRpc=yes\nDiscordPresence=no\nTeammateCursors=no\n",
        )
        .retained_profile;
        assert!(!profile.viewer_gifts());
        profile.set_viewer_gifts(true);
        let saved = profile.transform_settings(b"");
        let loaded = load_snapshot(&startup, &saved).retained_profile;
        assert!(loaded.viewer_gifts());
        assert!(!loaded.discord_presence() && !loaded.teammate_cursors());
        assert!(!loaded.skirmish_cheats() && !loaded.cheat_rpc_default());
    }

    #[test]
    fn cheat_rpc_requires_opt_in_and_preserves_other_profile_settings() {
        let startup = RetailStartupOptions::default();
        for input in ["", "SkirmishCheats=yes", "CheatRpc=yes"] {
            let settings = format!("[VERA]\n{input}\n");
            assert!(!load_snapshot(&startup, settings.as_bytes()).retained_profile.cheat_rpc_default());
        }
        let settings = b"[VERA]\nSkirmishCheats=yes\nCheatRpc=yes\nPlacementPreview=yes\nDistanceSound=no\n";
        let profile = load_snapshot(&startup, settings).retained_profile;
        assert!(profile.cheat_rpc_default());
        let saved = profile.transform_settings(b"");
        let loaded = load_snapshot(&startup, &saved).retained_profile;
        assert!(loaded.cheat_rpc_default());
        assert!(loaded.placement_preview());
        assert!(!loaded.plays_distance_sound(None));
    }

    #[test]
    fn credits_digit_grouping_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(!load_snapshot(&startup, b"").retained_profile.group_credits_digits());
        let profile = load_snapshot(&startup, b"[VERA]\nGroupCreditsDigits=yes\n").retained_profile;
        assert!(profile.group_credits_digits());
        let saved = profile.transform_settings(b"");
        assert!(load_snapshot(&startup, &saved).retained_profile.group_credits_digits());
    }

    /// The save that turns the experimental features off is the one that
    /// must keep a mix from when they decided whether it was played.
    #[test]
    fn a_save_keeps_a_mix_of_the_old_experimental_option() {
        let old = b"[Paths]\nMod=Solo\n[VERA]\nExperimentalMaster=yes\nMultiModMode=yes\n\
                    [MultiMod]\n0=A\n1=B\n";
        let mut profile = load_snapshot(&RetailStartupOptions::default(), old).retained_profile;
        profile.tick_box(LauncherCheckboxId::ExperimentalMaster, false);
        let ini = IniFile::from_bytes(&profile.transform_settings(old)).unwrap();
        let value = |section: &str, key: &str| {
            let section = ini.section(section).unwrap();
            section.get_for_test(key).map(str::to_owned)
        };
        assert_eq!(value("Paths", "Mod").as_deref(), Some("A"));
        assert_eq!(value("MultiMod", "1").as_deref(), Some("B"));
        assert_eq!(value("VERA", "ExperimentalMaster").as_deref(), Some("no"));
        assert_eq!(value("VERA", "MultiModMode"), None);
    }

    /// Window centring and sidebar filtering are automatic. Drop both
    /// sets of obsolete keys on the next save.
    #[test]
    fn saved_window_keys_retire() {
        let startup = RetailStartupOptions::default();
        let output = RetailOptionsProfile::default().transform_settings(
            b"[VERA]\nWindowX=5\nWindowY=6\nWindowWidth=1280\nWindowHeight=720\n\
              WindowMaximized=yes\nSmoothSidebar=no\n",
        );
        let ini = IniFile::from_bytes(&output).unwrap();
        let vera = ini.section(VERA_SECTION).unwrap();
        assert!(!vera.keys().any(|key| key.starts_with("Window")));
        assert!(
            !vera
                .keys()
                .any(|key| key.eq_ignore_ascii_case("SmoothSidebar"))
        );
        let unset = load_snapshot(&startup, &output).retained_profile;
        assert!(!unset.lock_cursor && !unset.vera_icon);
        assert!(!unset.hd_radar && unset.hd_map_previews);
        assert!(!unset.smooth_online_menus && !unset.wide_main_menu);
        assert!(!unset.skirmish_panel_map);
        assert_eq!(unset.graphics_api, GraphicsApi::Auto);
        let changed = RetailOptionsProfile {
            lock_cursor: true,
            vera_icon: true,
            graphics_api: GraphicsApi::DirectX12,
            hd_radar: true,
            smooth_online_menus: true,
            wide_main_menu: true,
            skirmish_panel_map: true,
            hd_map_previews: false,
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"");
        let changed = load_snapshot(&startup, &changed).retained_profile;
        assert!(changed.lock_cursor && changed.vera_icon);
        assert!(changed.hd_radar && !changed.hd_map_previews);
        assert!(changed.smooth_online_menus && changed.wide_main_menu);
        assert!(changed.skirmish_panel_map);
        assert_eq!(changed.graphics_api, GraphicsApi::DirectX12);
        // A hand-typed key reads in any case and spelling the player may use;
        // nonsense means auto.
        let typed = load_snapshot(&startup, b"[VERA]\nGraphicsAPI=DirectX12\n").retained_profile;
        assert_eq!(typed.graphics_api, GraphicsApi::DirectX12);
        assert_eq!(typed.graphics_api.backend(), Some(wgpu::Backend::Dx12));
        let typed = load_snapshot(&startup, b"[VERA]\nGraphicsAPI= Vulkan \n").retained_profile;
        assert_eq!(typed.graphics_api.backend(), Some(wgpu::Backend::Vulkan));
        let typed = load_snapshot(&startup, b"[VERA]\nGraphicsAPI=unknown\n").retained_profile;
        assert_eq!(typed.graphics_api, GraphicsApi::Auto);
    }

    /// Every save wrote `LockCursor=no`, chosen or not, so only its `yes` is
    /// a choice; `LockCursorInMatch=` replaces it and is what a save writes.
    #[test]
    fn lock_cursor_in_match_replaces_the_old_key() {
        let startup = RetailStartupOptions::default();
        let read = |ini: &[u8]| load_snapshot(&startup, ini).retained_profile.lock_cursor;
        assert!(!read(b"[VERA]\nLockCursor=no\n"));
        assert!(read(b"[VERA]\nLockCursor=yes\n"));
        assert!(!read(b"[VERA]\nLockCursor=yes\nLockCursorInMatch=no\n"));
        let profile = RetailOptionsProfile {
            lock_cursor: true,
            ..RetailOptionsProfile::default()
        };
        assert!(read(
            &profile.transform_settings(b"[VERA]\nLockCursor=no\n")
        ));
    }

    #[test]
    fn opengl_in_vera_ini_selects_gl_and_survives_a_settings_save() {
        let startup = RetailStartupOptions::default();
        let input = b"[VERA]\nGraphicsAPI=OpenGL\n";
        let profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.graphics_api.backend(), Some(wgpu::Backend::Gl));
        let saved = profile.transform_settings(b"");
        let reloaded = load_snapshot(&startup, &saved).retained_profile;
        assert_eq!(reloaded.graphics_api.backend(), Some(wgpu::Backend::Gl));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn discord_presence_defaults_on_and_persists_the_players_choice() {
        let startup = RetailStartupOptions::default();
        let id = LauncherCheckboxId::DiscordPresence;
        let mut bytes = b"[VERA]\nVeraIcon=yes\nUnknown=keep\n".to_vec();
        let mut profile = load_snapshot(&startup, &bytes).retained_profile;
        assert!(profile.discord_presence() && profile.box_ticked(id));
        for on in [false, true] {
            profile.tick_box(id, on);
            assert_eq!(profile.discord_presence(), on);
            bytes = profile.transform_settings(&bytes);
            let saved = String::from_utf8_lossy(&bytes);
            assert!(saved.contains(if on { "DiscordPresence=yes" } else { "DiscordPresence=no" }));
            assert!(saved.contains("Unknown=keep"));
            profile = load_snapshot(&startup, &bytes).retained_profile;
            assert_eq!(profile.box_ticked(id), on);
            assert_eq!(profile.discord_presence(), on);
            assert!(profile.vera_icon());
        }
    }

    #[test]
    fn vsync_starts_on_and_an_unticked_box_round_trips() {
        let startup = RetailStartupOptions::default();
        let unset = load_snapshot(&startup, b"[VERA]\n").retained_profile;
        assert!(unset.vsync);
        let off = RetailOptionsProfile {
            vsync: false,
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"");
        let ini = IniFile::from_bytes(&off).unwrap();
        assert!(!ini.section(VERA_SECTION).unwrap().read_bool("VSync", true));
        assert!(!load_snapshot(&startup, &off).retained_profile.vsync);
    }

    #[test]
    fn high_refresh_rate_in_battle_round_trips_independently_of_vsync() {
        let startup = RetailStartupOptions::default();
        let saved = b"[VERA]\nVSync=no\n";
        let mut profile = load_snapshot(&startup, saved).retained_profile;
        assert!(!profile.high_refresh_rate_in_battle);

        profile.high_refresh_rate_in_battle = true;
        let enabled = profile.transform_settings(saved);
        let mut profile = load_snapshot(&startup, &enabled).retained_profile;
        assert!(profile.high_refresh_rate_in_battle);
        assert!(!profile.vsync);

        profile.high_refresh_rate_in_battle = false;
        let disabled = profile.transform_settings(&enabled);
        let vera = IniFile::from_bytes(&disabled).unwrap();
        assert!(
            !vera
                .section(VERA_SECTION)
                .unwrap()
                .read_bool("HighRefreshRateInBattle", true)
        );
    }

    #[test]
    fn display_preference_round_trips_through_the_vera_section() {
        use crate::ui::main_menu_dialogs::options::DisplayTarget;
        let startup = RetailStartupOptions::default();
        // Absent and empty both mean Auto: the system chooses, as every
        // earlier build did.
        for input in [
            b"".as_slice(),
            b"[VERA]\n".as_slice(),
            b"[VERA]\nDisplay=\n".as_slice(),
        ] {
            assert_eq!(
                load_snapshot(&startup, input).retained_profile.display,
                DisplayTarget::Auto
            );
        }
        // A named screen survives a restart even when it is unplugged now; the
        // window layer falls back at use, never at read.
        let named = load_snapshot(&startup, b"[VERA]\nDisplay=\\\\.\\DISPLAY2\n");
        assert_eq!(
            named.retained_profile.display,
            DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned())
        );
        // The writer emits the key in the VERA block, and a re-read agrees.
        let profile = RetailOptionsProfile {
            display: DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned()),
            ..RetailOptionsProfile::default()
        };
        let output = profile.transform_settings(b"[Video]\r\nScreenWidth=800\r\n");
        assert!(
            String::from_utf8_lossy(&output).contains("Display=\\\\.\\DISPLAY1\r\n"),
            "{}",
            String::from_utf8_lossy(&output)
        );
        assert_eq!(
            load_snapshot(&startup, &output).retained_profile.display,
            DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned())
        );
        // Auto writes an empty value, which reads back as Auto.
        let auto = RetailOptionsProfile::default()
            .transform_settings(b"[VERA]\nDisplay=\\\\.\\DISPLAY1\n");
        assert_eq!(
            load_snapshot(&startup, &auto).retained_profile.display,
            DisplayTarget::Auto
        );
        // The picked audio output comes back by its id; blank follows the
        // system default.
        let id = "wasapi:{0.0.0.00000000}.{714675b0-811f-40ca-88b2-19e4cfed530b}";
        let picked = RetailOptionsProfile {
            audio_output: id.to_owned(),
            ..RetailOptionsProfile::default()
        }
        .transform_settings(b"[Video]\r\nScreenWidth=800\r\n");
        assert_eq!(
            load_snapshot(&startup, &picked)
                .retained_profile
                .audio_output,
            id
        );
        assert_eq!(
            load_snapshot(&startup, &auto).retained_profile.audio_output,
            ""
        );
    }

    #[test]
    fn skipped_update_round_trips_and_survives_the_quit_writer() {
        let startup = RetailStartupOptions::default();
        let input = b"[VERA]\nTranslateChat=off\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.skipped_update, "");
        profile.skipped_update = "0.2.4".to_owned();
        let written = profile.transform_skipped_update(input);
        assert!(String::from_utf8_lossy(&written).contains("TranslateChat=off"));
        // Quit writes the profile loaded at startup, which predates the skip.
        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit)
                .retained_profile
                .skipped_update,
            "0.2.4"
        );
    }

    #[test]
    fn online_name_round_trips_and_survives_the_quit_writer() {
        let startup = RetailStartupOptions::default();
        let input = b"[VERA]\nTranslateChat=off\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.online_name, "");
        profile.online_name = "Boris_2".to_owned();
        let written = profile.transform_online_name(input);
        assert!(String::from_utf8_lossy(&written).contains("TranslateChat=off"));
        // Quit writes the profile loaded at startup, which predates the sign-in.
        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit).retained_profile.online_name,
            "Boris_2"
        );
    }

    #[test]
    fn online_locale_round_trips_survives_the_quit_writer_and_drops_unknown_ones() {
        let startup = RetailStartupOptions::default();
        let input = b"[VERA]\nOnlineName=Boris_2\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.online_locale, 0);
        profile.online_locale = 15;
        let written = profile.transform_online_locale(input);
        assert!(String::from_utf8_lossy(&written).contains("OnlineName=Boris_2"));
        let quit = load_snapshot(&startup, input)
            .retained_profile
            .transform_settings(&written);
        assert_eq!(
            load_snapshot(&startup, &quit)
                .retained_profile
                .online_locale,
            15
        );
        // WOL:Locale37 is the last the retail CSF names.
        for (value, kept) in [("37", 37), ("38", 0), ("-1", 0)] {
            let input = format!("[VERA]\nOnlineLocale={value}\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.online_locale, kept, "{value}");
        }
    }

    /// Android's Touch Controls box: on until `VERA.INI` says otherwise, and
    /// written back when turned off.
    #[test]
    fn touch_controls_default_on_and_round_trip() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"[VERA]\n").retained_profile;
        assert!(profile.touch_controls);
        profile.touch_controls = false;
        let written = profile.transform_settings(b"[VERA]\n");
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .touch_controls
        );
    }

    #[test]
    fn touch_camera_preferences_are_independent_of_sidebar_and_wheel() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"[VERA]\nTouchControls=no\nMouseWheelZoom=no\n")
            .retained_profile;
        assert!(profile.touch_camera_stick && profile.pinch_zoom());
        profile.touch_camera_stick = false;
        profile.mouse_wheel_zoom = true;
        for pinch in [true, false] {
            profile.pinch_zoom = pinch;
            let written = profile.transform_settings(b"[VERA]\n");
            let saved = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(saved.pinch_zoom(), pinch);
            assert!(!saved.touch_camera_stick && !saved.touch_controls && saved.mouse_wheel_zoom());
        }
    }

    #[test]
    fn mouse_wheel_zoom_preference_round_trips_in_the_existing_vera_section() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .mouse_wheel_zoom
        );
        let input = b"[VERA]\nMouseWheelZoom=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.mouse_wheel_zoom);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .mouse_wheel_zoom
        );
        profile.mouse_wheel_zoom = false;
        let written = profile.transform_settings(&written);
        let reloaded = load_snapshot(&startup, &written).retained_profile;
        assert!(!reloaded.mouse_wheel_zoom);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn wheel_zoom_tuning_preferences_default_clamp_and_round_trip() {
        use crate::ui::main_menu_dialogs::options::{
            WHEEL_ZOOM_SMOOTHNESS_DEFAULT, WHEEL_ZOOM_SMOOTHNESS_MAX, WHEEL_ZOOM_SMOOTHNESS_MIN,
            WHEEL_ZOOM_STEP_DEFAULT, WHEEL_ZOOM_STEP_MAX, WHEEL_ZOOM_STEP_MIN,
        };
        let startup = RetailStartupOptions::default();
        let default_profile = load_snapshot(&startup, b"").retained_profile;
        assert_eq!(default_profile.wheel_zoom_step(), WHEEL_ZOOM_STEP_DEFAULT);
        assert_eq!(
            default_profile.wheel_zoom_smoothness(),
            WHEEL_ZOOM_SMOOTHNESS_DEFAULT
        );

        let clamped_low = load_snapshot(
            &startup,
            b"[VERA]\nWheelZoomStep=-5\nWheelZoomSmoothness=-3\n",
        )
        .retained_profile;
        assert_eq!(clamped_low.wheel_zoom_step(), WHEEL_ZOOM_STEP_MIN);
        assert_eq!(
            clamped_low.wheel_zoom_smoothness(),
            WHEEL_ZOOM_SMOOTHNESS_MIN
        );

        let clamped_high = load_snapshot(
            &startup,
            b"[VERA]\nWheelZoomStep=99\nWheelZoomSmoothness=42\n",
        )
        .retained_profile;
        assert_eq!(clamped_high.wheel_zoom_step(), WHEEL_ZOOM_STEP_MAX);
        assert_eq!(
            clamped_high.wheel_zoom_smoothness(),
            WHEEL_ZOOM_SMOOTHNESS_MAX
        );

        let input = b"[VERA]\nWheelZoomStep=7\nWheelZoomSmoothness=0\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert_eq!(profile.wheel_zoom_step(), 7);
        assert_eq!(profile.wheel_zoom_smoothness(), 0);
        let written = profile.transform_settings(input);
        let reloaded = load_snapshot(&startup, &written).retained_profile;
        assert_eq!(reloaded.wheel_zoom_step(), 7);
        assert_eq!(reloaded.wheel_zoom_smoothness(), 0);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
        profile.choose_wheel_zoom_step(12);
        profile.choose_wheel_zoom_smoothness(9);
        let written = profile.transform_settings(&written);
        let reloaded = load_snapshot(&startup, &written).retained_profile;
        assert_eq!(reloaded.wheel_zoom_step(), 12);
        assert_eq!(reloaded.wheel_zoom_smoothness(), 9);
    }

    #[test]
    fn scroll_wheel_queue_preference_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .scroll_wheel_queue
        );
        let input = b"[VERA]\nScrollWheelQueue=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.scroll_wheel_queue);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .scroll_wheel_queue
        );
        profile.scroll_wheel_queue = false;
        let written = profile.transform_settings(&written);
        let reloaded = load_snapshot(&startup, &written).retained_profile;
        assert!(!reloaded.scroll_wheel_queue);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn right_click_orders_preference_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .right_click_orders
        );
        let input = b"[VERA]\nRightClickOrders=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.right_click_orders);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .right_click_orders
        );
        profile.right_click_orders = false;
        let written = profile.transform_settings(&written);
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .right_click_orders
        );
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn teammate_cursor_name_position_loads_clamped_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let load = |ini: &[u8]| load_snapshot(&startup, ini).retained_profile;
        assert_eq!(load(b"").teammate_cursor_name(), [23, 17]);
        let moved = load(b"[VERA]\nTeammateCursorNameX=-40\nTeammateCursorNameY=9999\n");
        assert_eq!(moved.teammate_cursor_name(), [-40, 200]);
        let written = moved.transform_settings(b"");
        assert_eq!(load(&written).teammate_cursor_name(), [-40, 200]);
    }

    #[test]
    fn teammate_cursors_preference_defaults_on_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"").retained_profile;
        assert!(profile.teammate_cursors());
        profile.teammate_cursors = false;
        let written = profile.transform_settings(b"");
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .teammate_cursors()
        );
    }

    #[test]
    fn minimap_beacons_preference_defaults_off_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let mut profile = load_snapshot(&startup, b"").retained_profile;
        assert!(!profile.minimap_beacons);
        profile.minimap_beacons = true;
        let written = profile.transform_settings(b"[VERA]\nUnowned=keep\n");
        assert!(String::from_utf8_lossy(&written).contains("MinimapBeacons=yes"));
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .minimap_beacons
        );
    }

    /// `[VERA] CommanderFeedback=` is the talking-head switch. It defaults to
    /// on and lives in the existing profile transaction, so a player can turn
    /// the layer off without touching the personality data.
    #[test]
    fn commander_feedback_switch_defaults_on_and_round_trips() {
        let startup = RetailStartupOptions::default();
        assert!(
            load_snapshot(&startup, b"")
                .retained_profile
                .commander_feedback,
            "a stock profile shows the clips"
        );
        for (value, expected) in [("no", false), ("yes", true)] {
            let input = format!("[VERA]\nCommanderFeedback={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.commander_feedback, expected);
            let written = profile.transform_settings(input.as_bytes());
            assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
            assert_eq!(
                load_snapshot(&startup, &written)
                    .retained_profile
                    .commander_feedback,
                expected
            );
        }
    }

    /// `[VERA] HealthBars=` is the client health-strip policy: zero is the
    /// native rule and the default, and a value this build does not know reads
    /// as it, so a hand-edited INI never hides the original strip.
    #[test]
    fn health_bar_modes_read_and_round_trip() {
        use crate::ui::main_menu_dialogs::options::HealthBarMode;

        let startup = RetailStartupOptions::default();
        assert_eq!(
            load_snapshot(&startup, b"").retained_profile.health_bars,
            HealthBarMode::Vanilla
        );
        for (value, expected) in [
            (0, HealthBarMode::Vanilla),
            (1, HealthBarMode::Always),
            (2, HealthBarMode::AlwaysExceptFull),
            (7, HealthBarMode::Vanilla),
        ] {
            let input = format!("[VERA]\nHealthBars={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.health_bars, expected, "HealthBars={value}");
            let written = String::from_utf8(profile.transform_settings(input.as_bytes())).unwrap();
            assert!(written.contains("Unowned=keep"), "{written}");
            assert_eq!(
                load_snapshot(&startup, written.as_bytes())
                    .retained_profile
                    .health_bars,
                expected,
                "HealthBars={value} survives the profile writer"
            );
        }
    }

    /// `[VERA] ColorVisionMode=` is the whole-viewport filter: zero is the
    /// retail image and the default, and a value this build does not know
    /// reads as Off, so a hand-edited INI never enables an unknown matrix.
    #[test]
    fn color_vision_modes_read_and_round_trip() {
        use crate::ui::main_menu_dialogs::options::ColorVisionMode;

        let startup = RetailStartupOptions::default();
        assert_eq!(
            load_snapshot(&startup, b"").retained_profile.color_vision,
            ColorVisionMode::Off
        );
        for (value, expected) in [
            (0, ColorVisionMode::Off),
            (1, ColorVisionMode::Generic),
            (2, ColorVisionMode::Deuteranopia),
            (3, ColorVisionMode::Protanopia),
            (4, ColorVisionMode::Tritanopia),
            (7, ColorVisionMode::Off),
            (-1, ColorVisionMode::Off),
        ] {
            let input = format!("[VERA]\nColorVisionMode={value}\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.color_vision, expected, "ColorVisionMode={value}");
            let written = String::from_utf8(profile.transform_settings(input.as_bytes())).unwrap();
            assert!(written.contains("Unowned=keep"), "{written}");
            assert_eq!(
                load_snapshot(&startup, written.as_bytes())
                    .retained_profile
                    .color_vision,
                expected,
                "ColorVisionMode={value} survives the profile writer"
            );
        }
    }

    /// HD art starts on, so that a pack shows as soon as its mod runs, and a
    /// player's Off survives the profile writer. Every save wrote `HdArt=no`,
    /// chosen or not, so that key no longer counts and leaves the file.
    #[test]
    fn hd_art_starts_on_and_only_a_players_off_is_kept() {
        let startup = RetailStartupOptions::default();
        let load = |ini: &[u8]| load_snapshot(&startup, ini).retained_profile;
        let saved = |profile: &RetailOptionsProfile, over: &[u8]| {
            String::from_utf8(profile.transform_settings(over)).unwrap()
        };
        assert!(load(b"").hd_art_on());
        let old = b"[VERA]\nHdArt=no\nUnowned=keep\n";
        let mut profile = load(old);
        assert!(profile.hd_art_on());
        let written = saved(&profile, old);
        assert!(written.contains("Unowned=keep"), "{written}");
        assert!(written.contains("HdArtWithPack=yes"), "{written}");
        assert!(!written.contains("HdArt="), "{written}");

        profile.show_hd_art(false);
        let written = saved(&profile, written.as_bytes());
        assert!(written.contains("HdArtWithPack=no"), "{written}");
        assert!(!load(written.as_bytes()).hd_art_on());
    }

    /// The three `CustomEndGame*=` switches start off and are independent:
    /// turning one on never touches the other two, so a player can take the
    /// score page's picture without the battlefield verdict, or both without
    /// waiting for the closing movie.
    #[test]
    fn the_custom_end_game_switches_round_trip_independently() {
        let startup = RetailStartupOptions::default();
        let stock = load_snapshot(&startup, b"").retained_profile;
        assert!(!stock.custom_end_game_banner, "verdict defaults off");
        assert!(!stock.custom_end_game_score, "score page defaults off");
        assert!(!stock.custom_end_game_movie, "movie defaults off");
        for key in [
            "CustomEndGameBanner",
            "CustomEndGameScore",
            "CustomEndGameMovie",
        ] {
            let input = format!("[VERA]\n{key}=yes\nUnowned=keep\n");
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            let (banner, score, movie) = (
                profile.custom_end_game_banner,
                profile.custom_end_game_score,
                profile.custom_end_game_movie,
            );
            let on = match key {
                "CustomEndGameBanner" => banner,
                "CustomEndGameScore" => score,
                _ => movie,
            };
            assert!(on, "{key}=yes switched its own key on");
            assert_eq!(
                (banner, score, movie),
                (
                    key == "CustomEndGameBanner",
                    key == "CustomEndGameScore",
                    key == "CustomEndGameMovie"
                ),
                "{key}=yes left the other two alone"
            );
            let written = profile.transform_settings(input.as_bytes());
            let text = String::from_utf8_lossy(&written).into_owned();
            assert!(text.contains("Unowned=keep"));
            assert!(
                text.contains(&format!("{key}=yes")),
                "{key} is written back"
            );
            let reloaded = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(
                (
                    reloaded.custom_end_game_banner,
                    reloaded.custom_end_game_score,
                    reloaded.custom_end_game_movie
                ),
                (banner, score, movie),
                "{key} survives a write and reread"
            );
        }
    }

    #[test]
    fn original_yr_style_and_saved_tank_smoothing_round_trip_independently() {
        let startup = RetailStartupOptions::default();
        assert!(
            load_snapshot(&startup, b"")
                .retained_profile
                .render_interpolation
        );
        for style in [false, true] {
            let input = format!(
                "[VERA]\nYROriginalStyle={}\nRenderInterpolation={}\nRA2Look=yes\nSmoothLighting=no\nWolTestService=yes\nUnowned=keep\n",
                format_bool(style),
                format_bool(!style),
            );
            let profile = load_snapshot(&startup, input.as_bytes()).retained_profile;
            assert_eq!(profile.yr_original_style, style);
            let written = profile.transform_settings(input.as_bytes());
            let text = String::from_utf8_lossy(&written);
            assert!(!text.contains("RA2Look="));
            assert!(!text.contains("SmoothLighting="));
            assert_eq!(profile.render_interpolation, !style);
            assert!(!text.contains("WolTestService="), "{text}");
            assert!(text.contains("Unowned=keep"));
            let reloaded = load_snapshot(&startup, &written).retained_profile;
            assert_eq!(reloaded.yr_original_style, style);
            assert_eq!(reloaded.render_interpolation, !style);
        }
    }

    /// RA2 Mode comes from its own key and is saved under it, and saving
    /// keeps the player's YR Original Style choice, which RA2 Mode only sets
    /// aside while it plays (`plays_yr_original_style`).
    #[test]
    fn ra2_mode_round_trips_and_keeps_the_yr_original_style_choice() {
        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nRA2Mode=yes\nYROriginalStyle=yes\n",
        )
        .retained_profile;
        assert!(on.ra2_mode);
        let output = String::from_utf8(on.transform_settings(b"[VERA]\n")).unwrap();
        assert!(output.contains("RA2Mode=yes"), "{output}");
        assert!(output.contains("YROriginalStyle=yes"), "{output}");
    }

    /// The dark subtitle stroke is opt-in: a stock profile leaves retail's
    /// flat-colour subtitles alone, and a player's choice survives a save.
    #[test]
    fn movie_subtitle_outline_defaults_off_and_round_trips() {
        let default = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nFullScreen=yes\n",
        )
        .retained_profile;
        assert!(!default.movie_subtitle_outline);

        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nMovieSubtitleOutline=yes\n",
        )
        .retained_profile;
        assert!(on.movie_subtitle_outline);
        let output = String::from_utf8(on.transform_settings(b"[VERA]\n")).unwrap();
        assert!(
            output.contains("MovieSubtitleOutline=yes"),
            "the option must be saved under its own key: {output}"
        );
    }

    #[test]
    fn save_compression_defaults_off_and_round_trips_from_the_profile() {
        let off = load_snapshot(&RetailStartupOptions::default(), b"[VERA]\n").retained_profile;
        assert!(!off.save_compression);
        let explicit_off = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nSaveCompression=no\n",
        )
        .retained_profile;
        assert!(!explicit_off.save_compression);
        let on = load_snapshot(
            &RetailStartupOptions::default(),
            b"[VERA]\nSaveCompression=yes\n",
        )
        .retained_profile;
        assert!(on.save_compression);
        let output = String::from_utf8(on.transform_settings(b"[VERA]\n")).unwrap();
        assert!(output.contains("SaveCompression=yes"), "{output}");
    }

    #[test]
    fn unreadable_existing_profile_aborts_without_a_write() {
        let writes = Cell::new(0);
        let result = RetailOptionsProfile::default().commit_settings_with(
            Path::new("C:/retail"),
            |_| Err(io::Error::new(io::ErrorKind::PermissionDenied, "locked")),
            |_, _| {
                writes.set(writes.get() + 1);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(writes.get(), 0);
    }

    #[test]
    fn missing_profile_is_created_as_one_complete_snapshot() {
        let writes = Cell::new(0);
        let written = RefCell::new(Vec::new());
        RetailOptionsProfile::default()
            .commit_settings_with(
                Path::new("C:/retail"),
                |_| Err(io::Error::new(io::ErrorKind::NotFound, "missing")),
                |_, bytes| {
                    writes.set(writes.get() + 1);
                    written.replace(bytes.to_vec());
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(writes.get(), 1);
        let output = String::from_utf8(written.into_inner()).unwrap();
        assert!(output.starts_with("[Options]\r\nGameSpeed=3\r\n"));
        assert!(output.contains("[Video]\r\nScreenWidth=-1\r\n"));
        assert!(output.contains("[Audio]\r\nSoundVolume=0.700000\r\n"));
    }

    #[test]
    fn net_id_encodes_like_write_to_ini_and_round_trips() {
        assert_eq!(encode_net_id(MovieProgress::default()), "ffcf,ffdf,ffcf,");
        for soviet in -1..8 {
            for allied in -1..8 {
                let value = MovieProgress { soviet, allied };
                let mut network = IniSection::new(NETWORK_SECTION.to_string());
                network.set("NetID", &encode_net_id(value));
                assert_eq!(
                    decode_net_id(&network, "NetID", MovieCatalog::YurisRevenge),
                    value
                );
            }
        }
    }

    /// The accessibility switch is off by default and survives the VERA.INI
    /// transaction in both directions, exactly like the other VERA-only boxes.
    #[test]
    fn detailed_eva_text_defaults_off_and_round_trips_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        assert!(
            !load_snapshot(&startup, b"")
                .retained_profile
                .detailed_eva_text
        );
        let input = b"[VERA]\nDetailedEvaText=yes\nUnowned=keep\n";
        let mut profile = load_snapshot(&startup, input).retained_profile;
        assert!(profile.detailed_eva_text);
        let written = profile.transform_settings(input);
        assert!(
            load_snapshot(&startup, &written)
                .retained_profile
                .detailed_eva_text
        );
        profile.detailed_eva_text = false;
        let written = profile.transform_settings(&written);
        assert!(
            !load_snapshot(&startup, &written)
                .retained_profile
                .detailed_eva_text
        );
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn eva_notification_compensation_defaults_off_clamps_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;

        let default_profile = read(b"");
        assert_eq!(default_profile.eva_notification_compensation(), 0);
        assert!(!default_profile.effective_detailed_eva_text());

        let input = b"[VERA]\nEvaNotificationCompensation=2\nUnowned=keep\n";
        let mut profile = read(input);
        assert_eq!(profile.eva_notification_compensation(), 2);
        assert!(!profile.detailed_eva_text());
        assert!(profile.effective_detailed_eva_text());

        let written = profile.transform_settings(input);
        let reloaded = read(&written);
        assert_eq!(reloaded.eva_notification_compensation(), 2);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));

        assert_eq!(
            read(b"[VERA]\nEvaNotificationCompensation=-5\n").eva_notification_compensation(),
            0
        );
        assert_eq!(
            read(b"[VERA]\nEvaNotificationCompensation=99\n").eva_notification_compensation(),
            3
        );

        profile.choose_eva_notification_compensation(99);
        assert_eq!(profile.eva_notification_compensation(), 3);
        profile.choose_eva_notification_compensation(0);
        assert_eq!(profile.eva_notification_compensation(), 0);
        assert!(!profile.effective_detailed_eva_text());
    }

    /// The build queue is a player option, off by default, with no ruleset
    /// presence: it round-trips through VERA.INI like the other VERA boxes.
    #[test]
    fn convenience_help_defaults_off_and_round_trips_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").convenience_help);
        let mut profile = read(b"[VERA]\nConvenienceHelp=yes\nUnowned=keep\n");
        assert!(profile.convenience_help);
        let written = profile.transform_settings(b"[VERA]\nConvenienceHelp=yes\nUnowned=keep\n");
        assert!(read(&written).convenience_help);
        profile.convenience_help = false;
        let written = profile.transform_settings(&written);
        assert!(!read(&written).convenience_help);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn building_production_queue_defaults_off_and_round_trips_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").building_production_queue);
        let mut profile = read(b"[VERA]\nBuildingProductionQueue=yes\nUnowned=keep\n");
        assert!(profile.building_production_queue);
        let written =
            profile.transform_settings(b"[VERA]\nBuildingProductionQueue=yes\nUnowned=keep\n");
        assert!(read(&written).building_production_queue);
        profile.building_production_queue = false;
        let written = profile.transform_settings(&written);
        assert!(!read(&written).building_production_queue);
        assert!(String::from_utf8_lossy(&written).contains("Unowned=keep"));
    }

    #[test]
    fn compact_super_timers_defaults_off_and_round_trips_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").compact_super_timers);
        let mut profile = read(b"[VERA]\nCompactSuperTimers=yes\n");
        assert!(profile.compact_super_timers);
        profile.compact_super_timers = false;
        let written = profile.transform_settings(b"[VERA]\nCompactSuperTimers=yes\n");
        assert!(!read(&written).compact_super_timers);
    }

    #[test]
    fn superweapon_building_timers_defaults_off_and_round_trips_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").superweapon_building_timers);
        let mut profile = read(b"[VERA]\nSuperweaponBuildingTimers=yes\n");
        assert!(profile.superweapon_building_timers);
        profile.superweapon_building_timers = false;
        let written = profile.transform_settings(b"[VERA]\nSuperweaponBuildingTimers=yes\n");
        assert!(!read(&written).superweapon_building_timers);
    }

    #[test]
    fn skirmish_checkboxes_default_off_and_round_trip_through_the_vera_section() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        let defaults = read(b"");
        assert!(!defaults.terrain_deformation && !defaults.skirmish_cheats);
        assert!(!defaults.fix_original_bugs);
        assert!(!defaults.unit_rebalance);
        assert!(!defaults.dropship_loadout);
        assert!(!defaults.retail_pathfinding);
        let mut profile = read(
            b"[VERA]\nTerrainDeformation=yes\nFixOriginalBugs=yes\nUnitRebalance=yes\nDropshipLoadout=yes\nRetailPathfinding=yes\n",
        );
        assert!(profile.personal_rules().retail_pathfinding());
        assert!(profile.personal_rules().unit_rebalance());
        assert!(profile.personal_rules().dropship_loadout());
        assert!(profile.terrain_deformation && profile.fix_original_bugs && profile.unit_rebalance);
        assert!(!profile.skirmish_cheats);
        profile.skirmish_cheats = true;
        let written = profile.transform_settings(b"");
        let enabled = read(&written);
        assert!(enabled.terrain_deformation && enabled.skirmish_cheats);
        assert!(enabled.fix_original_bugs);
        assert!(enabled.unit_rebalance);
        assert!(enabled.dropship_loadout);
        assert!(enabled.retail_pathfinding);
        profile.terrain_deformation = false;
        profile.fix_original_bugs = false;
        profile.unit_rebalance = false;
        profile.dropship_loadout = false;
        profile.retail_pathfinding = false;
        profile.skirmish_cheats = false;
        let disabled = read(&profile.transform_settings(&written));
        assert!(!disabled.terrain_deformation && !disabled.skirmish_cheats);
        assert!(!disabled.fix_original_bugs);
        assert!(!disabled.unit_rebalance);
        assert!(!disabled.dropship_loadout);
        assert!(!disabled.retail_pathfinding);
    }

    #[test]
    fn six_tabs_need_the_master_switch_and_both_keys_round_trip() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").effective_six_tabs(), "both default off");
        let mut profile = read(b"[VERA]\nExperimentalMaster=no\nSidebarSixTabs=yes\n");
        assert!(profile.sidebar_six_tabs, "the box keeps its tick");
        assert!(!profile.effective_six_tabs(), "the master switch is off");
        profile.experimental_master = true;
        let reloaded = read(&profile.transform_settings(b""));
        assert!(reloaded.experimental_master && reloaded.effective_six_tabs());
        assert!(reloaded.touch_hud_compact_drawers);
        assert!(reloaded.effective_compact_non_build_drawers());
        let mut compact_off = reloaded;
        compact_off.touch_hud_compact_drawers = false;
        assert!(!compact_off.effective_compact_non_build_drawers());
        let reloaded_off = read(&compact_off.transform_settings(b""));
        assert!(!reloaded_off.touch_hud_compact_drawers);
        assert!(!reloaded_off.effective_compact_non_build_drawers());
    }

    #[test]
    fn production_queue_limit_is_optional_and_round_trips_as_a_total() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert_eq!(read(b"").personal_rules().production_queue_limit(), None);
        for (value, total) in [
            ("50", 50),
            ("1000", 1000),
            ("bad", 0),
            ("-1", 0),
            ("1001", 0),
        ] {
            let mut profile = read(format!("[VERA]\nProductionQueueLimit={value}\n").as_bytes());
            assert_eq!(profile.production_queue_limit(), total);
            let saved = read(&profile.transform_settings(b""));
            assert_eq!(saved.production_queue_limit(), total);
            assert_eq!(
                saved.personal_rules().production_queue_limit(),
                (total > 0).then_some(total)
            );
            assert!(!saved.building_production_queue());
            profile.set_production_queue_limit(0);
            assert_eq!(
                read(&profile.transform_settings(b"")).production_queue_limit(),
                0
            );
        }
    }

    #[test]
    fn per_factory_queues_need_the_master_switch_and_round_trip() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(
            !read(b"").effective_per_factory_queues(),
            "both default off"
        );
        let mut profile = read(b"[VERA]\nExperimentalMaster=no\nPerFactoryQueues=yes\n");
        assert!(profile.per_factory_queues, "the box keeps its tick");
        assert!(
            !profile.effective_per_factory_queues(),
            "the master switch is off"
        );
        profile.experimental_master = true;
        let reloaded = read(&profile.transform_settings(b""));
        assert!(reloaded.experimental_master && reloaded.effective_per_factory_queues());
        assert!(
            !reloaded.effective_six_tabs(),
            "each box keeps its own tick"
        );
    }

    #[test]
    fn left_support_power_bar_needs_master_switch_and_round_trips_all_three_keys() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        let defaults = read(b"");
        assert!(!defaults.effective_left_sw_bar());
        assert_eq!(
            defaults.left_support_power_layout(),
            LeftSupportPowerLayout::Split
        );
        assert_eq!(
            defaults.left_support_power_scale(),
            LeftSupportPowerScale::Compact75
        );
        assert!(!defaults.left_support_power_numbers());
        let mut profile = read(
            b"[VERA]\nExperimentalMaster=no\nLeftSupportPowerBar=yes\n\
              LeftSupportPowerLayout=flow\nLeftSupportPowerScale=100\n\
              LeftSupportPowerNumbers=yes\n",
        );
        assert!(profile.left_support_power_bar, "the box keeps its tick");
        assert!(profile.left_support_power_numbers());
        assert!(!profile.effective_left_sw_bar(), "the master switch is off");
        assert_eq!(
            profile.left_support_power_layout(),
            LeftSupportPowerLayout::Flow
        );
        assert_eq!(
            profile.left_support_power_scale(),
            LeftSupportPowerScale::Full100
        );
        profile.experimental_master = true;
        let reloaded = read(&profile.transform_settings(b""));
        assert!(reloaded.effective_left_sw_bar());
        assert!(reloaded.left_support_power_numbers());
        assert_eq!(
            reloaded.left_support_power_layout(),
            LeftSupportPowerLayout::Flow
        );
        assert_eq!(
            reloaded.left_support_power_scale(),
            LeftSupportPowerScale::Full100
        );
    }

    #[test]
    fn chat_box_needs_master_switch_and_round_trips_both_keys() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        let defaults = read(b"");
        assert!(!defaults.chat_box, "default off");
        assert!(!defaults.effective_chat_box());
        assert_eq!(defaults.chat_box_top_left(), ChatBoxTopLeft::SystemOnly);
        assert_eq!(
            read(b"[VERA]\nChatBoxTopLeft=bogus\n").chat_box_top_left(),
            ChatBoxTopLeft::SystemOnly,
            "unknown values read as system only"
        );
        let mut profile =
            read(b"[VERA]\nExperimentalMaster=no\nChatBox=yes\nChatBoxTopLeft=hidden\n");
        assert!(profile.chat_box, "the box keeps its tick");
        assert!(!profile.effective_chat_box(), "the master switch is off");
        assert_eq!(profile.chat_box_top_left(), ChatBoxTopLeft::Hidden);
        profile.tick_box(LauncherCheckboxId::ExperimentalMaster, true);
        assert!(profile.effective_chat_box());
        let reloaded = read(&profile.transform_settings(b""));
        assert!(reloaded.effective_chat_box());
        assert_eq!(reloaded.chat_box_top_left(), ChatBoxTopLeft::Hidden);
        let mut classic = reloaded;
        classic.choose_chat_box_top_left(ChatBoxTopLeft::Classic);
        classic.tick_box(LauncherCheckboxId::ChatBox, false);
        let reloaded = read(&classic.transform_settings(b""));
        assert!(!reloaded.effective_chat_box());
        assert_eq!(reloaded.chat_box_top_left(), ChatBoxTopLeft::Classic);
    }

    #[test]
    fn build_perimeter_requires_experimental_master() {
        let mut profile = RetailOptionsProfile::default();
        assert!(profile.build_perimeter());
        assert!(!profile.effective_build_perimeter());
        profile.tick_box(LauncherCheckboxId::ExperimentalMaster, true);
        assert!(profile.effective_build_perimeter());
        profile.tick_box(LauncherCheckboxId::BuildPerimeter, false);
        assert!(!profile.effective_build_perimeter());
    }

    #[test]
    fn build_perimeter_tick_round_trips() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(read(b"").build_perimeter());
        for on in [false, true] {
            let mut profile = read(b"");
            profile.tick_box(LauncherCheckboxId::BuildPerimeter, on);
            let reloaded = read(&profile.transform_settings(b""));
            assert_eq!(reloaded.build_perimeter(), on);
        }
        // The retired Always value and unknown values read as off.
        for (value, on) in [(0, false), (1, true), (2, false), (99, false)] {
            assert_eq!(
                read(format!("[VERA]\nBuildPerimeter={value}\n").as_bytes()).build_perimeter(),
                on
            );
        }
    }

    #[test]
    fn upgrade_symbols_default_on_and_round_trip() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(read(b"").upgrade_symbols());
        assert!(!read(b"[VERA]\nUpgradeSymbols=no\n").upgrade_symbols());
        let profile = read(b"[VERA]\nUpgradeSymbols=no\n");
        assert!(!read(&profile.transform_settings(b"")).upgrade_symbols());
    }

    #[test]
    fn active_profile_defaults_to_default_and_round_trips() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert_eq!(read(b"").active_profile_id(), "default");
        let mut profile = read(b"[VERA]\nActiveProfile=classic-yr\n");
        assert_eq!(profile.active_profile_id(), "classic-yr");
        assert_eq!(
            read(&profile.transform_settings(b"")).active_profile_id(),
            "classic-yr"
        );
        profile.set_active_profile_id("Default");
        assert_eq!(profile.active_profile_id(), "default");
        assert_eq!(
            read(&profile.transform_settings(b"")).active_profile_id(),
            "default"
        );
    }

    #[test]
    fn legacy_full_migrates_once_without_replacing_named_profiles() {
        use crate::util::play_profiles::{ADVANCED_PROFILE_ID, DEFAULT_PROFILE_ID};

        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        for old in [
            b"".as_slice(),
            b"[VERA]\nMenuLevel=Simple\n",
            b"[VERA]\nMenuLevel=???\n",
        ] {
            assert_eq!(read(old).active_profile_id(), DEFAULT_PROFILE_ID);
        }
        let old = b"[VERA]\nActiveProfile=\nMenuLevel=fULL\n";
        let mut profile = read(old);
        assert_eq!(profile.active_profile_id(), ADVANCED_PROFILE_ID);
        let saved = profile.transform_settings(old);
        assert!(!String::from_utf8_lossy(&saved).contains("MenuLevel"));
        assert_eq!(read(&saved).active_profile_id(), ADVANCED_PROFILE_ID);
        profile.set_active_profile_id(DEFAULT_PROFILE_ID);
        assert_eq!(
            read(&profile.transform_settings(old)).active_profile_id(),
            DEFAULT_PROFILE_ID
        );
        for id in [
            "advanced",
            "classic-yr",
            "skirmish-sandbox",
            "mod-default",
            "my-profile",
        ] {
            let ini = format!("[VERA]\nMenuLevel=Full\nActiveProfile={id}\n");
            let profile = read(ini.as_bytes());
            assert_eq!(profile.active_profile_id(), id);
            assert_eq!(
                read(&profile.transform_settings(ini.as_bytes())).active_profile_id(),
                id
            );
        }
    }

    #[test]
    fn automation_allowed_and_copilot_default_off_and_round_trip() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;

        let defaults = read(b"");
        assert!(!defaults.automation_allowed());
        assert!(!defaults.personal_rules().automation_allowed());
        assert!(defaults.copilot().is_empty());

        let mut profile = read(b"[VERA]\nAutomationAllowed=yes\nCopilot=autoplay_copilot.wasm\n");
        assert!(profile.automation_allowed());
        assert!(profile.personal_rules().automation_allowed());
        assert_eq!(profile.copilot(), "autoplay_copilot.wasm");

        let reloaded = read(&profile.transform_settings(b""));
        assert!(reloaded.automation_allowed());
        assert_eq!(reloaded.copilot(), "autoplay_copilot.wasm");

        // Invalid or path-traversal co-pilot names are ignored and clear to Off.
        for bad in ["../evil.wasm", "sub/bot.wasm", "not_wasm.txt", ""] {
            profile.choose_copilot(bad.to_owned());
            assert!(profile.copilot().is_empty(), "{bad:?}");
        }
        let bad_ini = read(b"[VERA]\nCopilot=../escape.wasm\n");
        assert!(bad_ini.copilot().is_empty());
    }

    #[test]
    fn placement_preview_defaults_off_and_requires_experimental_master() {
        let mut profile = RetailOptionsProfile::default();
        assert!(!profile.placement_preview());
        assert!(!profile.effective_placement_preview());
        profile.tick_box(LauncherCheckboxId::PlacementPreview, true);
        assert!(profile.placement_preview());
        assert!(!profile.effective_placement_preview());
        profile.tick_box(LauncherCheckboxId::ExperimentalMaster, true);
        assert!(profile.effective_placement_preview());
        profile.tick_box(LauncherCheckboxId::PlacementPreview, false);
        assert!(!profile.effective_placement_preview());
    }

    #[test]
    fn placement_preview_tick_round_trips() {
        let startup = RetailStartupOptions::default();
        let read = |bytes: &[u8]| load_snapshot(&startup, bytes).retained_profile;
        assert!(!read(b"").placement_preview());
        for on in [false, true] {
            let mut profile = read(b"");
            profile.tick_box(LauncherCheckboxId::PlacementPreview, on);
            let reloaded = read(&profile.transform_settings(b""));
            assert_eq!(reloaded.placement_preview(), on);
        }
    }
}
