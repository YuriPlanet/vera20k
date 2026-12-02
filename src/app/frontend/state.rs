//! Frontend owner (F12 `FrontendState`): shell/menu/score/dialog presentation
//! and flow state outside a running match.
//!
//! Everything here is app-side and never read by the deterministic simulation.
//! Match-lifetime state lives in the match owners; process-lifetime GPU and
//! audio objects live in `RendererState` / `AppAudioRuntime`.

use crate::util::time::Instant;

use super::startup_splash;
use crate::app::shell_random_map::{RandomMapGenerationJob, RandomMapGenerationRetention};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::ui::game_screen::GameScreen;

pub(crate) struct FrontendState {
    /// Immutable process flag from Parse_Command_Line52F94B (0xA8EDDC).
    pub(crate) campaign_speed_control: bool,
    /// External offline launch: returning from the session closes the process for its client.
    pub(crate) external_launch: bool,
    pub(crate) external_launch_error: Option<String>,
    /// The external launch's `ExpectedRulesDigest` refused it: this game's
    /// rules parts, which the launch report names.
    pub(crate) external_rules_mismatch: Option<crate::app::rules_parts::RulesParts>,
    /// The external launch's or online lobby match's local result, first
    /// decided wins (docs/spawn.md); see `App::record_match_result`.
    pub(crate) match_result: Option<crate::app::cncnet::ExternalMatchResult>,
    /// The decided network match's winners still in it, for the online
    /// lobby's `finish` (docs/lobby-protocol.md).
    pub(crate) match_winners: Option<Vec<String>>,
    /// VERA: when `match_result` was decided, for the online lobby's
    /// `finish` (`ended_ago`), which the score screen holds back.
    pub(crate) match_result_at: Option<Instant>,
    /// Frames, duration and opponent departure for the launch report.
    pub(crate) external_progress: crate::app::cncnet::ExternalLaunchProgress,
    /// The game is closing and waits until this for its network goodbyes
    /// (`App::poll_network_goodbye`).
    pub(crate) network_goodbye_deadline: Option<crate::util::time::Instant>,
    /// A lost graphics device closed the game; the player hears it as the
    /// game exits (`App::close_after_graphics_loss`).
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) graphics_lost: Option<crate::app::system_dialog::GraphicsLost>,
    /// Browser launch is closing its network owners before engine exit.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) browser_exit_pending: bool,
    /// The Skirmish setup dialog's state.
    pub(crate) skirmish_shell_state: crate::ui::skirmish_shell::SkirmishShellState,
    /// Choose Map's last clicked game-type row `[0x008316FC]`: starts at -1,
    /// written only by a game-type click and never reset, so it outlives
    /// every chooser visit.
    pub(crate) choose_map_last_mode_row: Option<usize>,
    /// Process-lifetime offline shell snapshot, Scenario cursor, and
    /// Cooperative progress authority.
    pub(crate) multiplayer_shell_runtime:
        crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    pub(crate) skirmish_shell_chrome:
        Option<crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas>,
    /// The `DialogBackground.Image/.Palette` pair the shell chrome atlas was
    /// built with. A game load that resolves a different pair drops the atlas
    /// so it rebuilds with the side's three dialog slots.
    pub(crate) shell_dialog_background: Option<(String, String)>,
    pub(crate) main_menu_shell_state: crate::ui::main_menu_shell::MainMenuShellState,
    pub(crate) single_player_shell_state: crate::ui::single_player_shell::SinglePlayerShellState,
    /// Shared descriptor-driven input authority for the front-end shell dialogs
    /// (0xE2 main menu, 0x100 single player). Owns hit-test + press-must-match;
    /// its press/hover state is mirrored back into the per-shell structs above for
    /// the render path (substrate Slice 2).
    pub(crate) shell_controller: crate::ui::shell::controller::DialogController,
    /// Built at startup, dropped while a match runs and built again for the
    /// first shell screen after it (`App::ensure_main_menu_shell_chrome`).
    pub(crate) main_menu_shell_chrome:
        Option<crate::render::main_menu_shell_chrome::MainMenuShellChromeAtlas>,
    pub(crate) main_menu_movie: Option<crate::render::bink_movie::BinkMovieSurface>,
    pub(crate) main_menu_movie_identity:
        Option<crate::app::frontend::main_menu_shell_render::Ra2tsMovieSessionIdentity>,
    pub(crate) main_menu_movie_clock: super::main_menu_shell_render::MenuMovieClock,
    /// Terminal menu failure; retained for the error screen and input gate.
    pub(crate) main_menu_shell_error: Option<String>,
    /// The config and settings files the error screen names (`initialize`).
    pub(crate) startup_files: crate::app::initialize::StartupFiles,
    /// Set by each status-screen draw and taken by the frame's cursor owner:
    /// the card has no retail art, so the window's own cursor shows over it.
    pub(crate) status_screen_drawn: bool,
    /// `[VERA] WideMainMenu=` as this frame and the input up to the next one
    /// have it, which the pages that take no profile paint and hit-test
    /// with (Campaign, Load Saved Game, Keyboard, Mods, the LAN lobby).
    pub(crate) wide_menus: bool,
    /// VERA: the pictures behind a match's menus, read as the match starts
    /// and released as it retires
    /// (`skirmish_shell_render::prepare_in_game_pictures`).
    pub(crate) in_game_pictures: crate::render::movie_backdrop::PlayerPictures,
    /// Active shell first-paint controls-reveal slide (presentation only). gamemd
    /// plays this on the first paint of every shell dialog (menu / single-player /
    /// skirmish); the wave swaps each owner-draw button's SDBTNANM frame index.
    pub(crate) shell_first_paint_slide:
        Option<crate::app::frontend::shell_transition::ShellFrameWave>,
    /// Which shell dialog the first-paint slide last fired for. Drives per-frame
    /// edge detection so the slide (re)starts on entry into each shell and is
    /// cancelled on leaving all of them.
    pub(crate) shell_slide_active_shell:
        Option<crate::app::frontend::shell_transition::ShellSlideKind>,
    /// Static `0x71C` of the showing main-menu family dialog (`0xE2`, `0x100`,
    /// `0x101`, `0x129`). Reset for every new dialog instance by the shell
    /// slide driver; drawn by the family renderers and committed after
    /// present.
    pub(crate) shell_monitor: crate::ui::shell::warning_monitor::WarningMonitor,
    /// Heading static `0x694` of the showing family dialog (`0xE2`, `0x100`,
    /// `0x101`, `0x129`, …): hidden until its first-paint slide completes,
    /// then a kind-1 reveal.
    pub(crate) shell_page_title: crate::ui::shell::static_reveal::PresentedKind1Static,
    /// Status line `0x695` of the showing main-menu family dialog (`0xE2`,
    /// `0x100`, `0x101`, `0x129`): hover help, hidden until the dialog's SHOW
    /// completion, then a kind-1 reveal that restarts on every text change.
    pub(crate) shell_status_line: crate::ui::shell::static_reveal::PresentedKind1Static,
    /// The heading and the status line as widgets, which the family pages,
    /// the online pages and Options paint from
    /// ([`crate::app::frontend::menu_page_render::paint_panel_statics`]).
    pub(crate) panel_statics:
        std::cell::RefCell<crate::app::frontend::menu_page_render::PanelStatics>,
    /// The saved-game loading box `0xF0`'s widgets: it takes no input, so
    /// no other controller holds it
    /// ([`crate::app::frontend::skirmish_shell_render::render_saved_game_loading`]).
    pub(crate) loading_box: crate::ui::shell::controller::DialogController,
    /// The showing family dialog's teardown slide-out while it runs; its
    /// continuation commits the route change when the slide ends.
    pub(crate) shell_exit: Option<crate::app::frontend::shell_transition::ShellExit>,
    /// Active graceful quit cascade (music fade → trailing-voice wait → hard stop
    /// → exit). Some only between Exit-confirm OK and window close; freezes shell
    /// input while it runs.
    pub(crate) quit_cascade: Option<crate::app::frontend::quit_cascade::QuitCascade>,
    /// Retail process-start splash, held until its post-present deadline.
    pub(crate) startup_splash: Option<startup_splash::StartupSplashPresentation>,
    /// WinMain's `[Intro] Play=` bit (`[0xA8E960] & 4`), consumed at launch:
    /// the first-run intro starts once the splash hold ends (`0x0052CA65`).
    pub(crate) startup_intro_pending: bool,
    /// The two-button shell message box `0x120` over the empty backdrop:
    /// main-menu Exit Game (the app only exits on its OK, never on the first
    /// Exit click) or campaign defeat's retry prompt.
    pub(crate) shell_message_box: Option<ShellMessageBox>,
    /// Retained active-YR launcher Options `0xD5` parent snapshot.
    pub(crate) options_dialog: Option<crate::ui::main_menu_dialogs::OptionsDialogState>,
    /// The page the launcher Options dialog reopens on after its key-mapping
    /// child `0xA3` closes, so the page the player came from comes back.
    pub(crate) options_reopen_at: Option<crate::ui::main_menu_dialogs::options::Category>,
    /// Shared A3 child, reached from launcher Options or paused Game Controls.
    pub(crate) keyboard_dialog: Option<crate::ui::shell::keyboard::KeyboardState>,
    /// Movie list `0x129` instance while `ShellRoute::MovieList` is shown.
    pub(crate) movie_list: Option<crate::ui::movies_credits_shell::MovieListState>,
    /// `DAT_00825C80`: the list row last played, retained for the process
    /// (initially -1) and reapplied when `0x129` is recreated.
    pub(crate) movie_list_selection: i32,
    /// Full-screen Play_Movie session (Sneak Peeks or a movie-list entry).
    pub(crate) fullscreen_movie: Option<crate::app::frontend::fullscreen_movie::FullscreenMovie>,
    /// The "import game files" dialog on the startup-failure card: what step it
    /// is on, and therefore which buttons the card shows.
    pub(crate) asset_import: crate::ui::asset_import::AssetImport,
    /// The utility card's buttons as gui nodes: hover, press and the
    /// Enter/Escape keys run there (`status_screen::CardUi`).
    pub(crate) status_card: crate::app::frontend::status_screen::CardUi,
    /// Show_Credits session.
    pub(crate) credits_roll: Option<crate::app::frontend::credits_roll::CreditsRollSession>,
    /// Campaign selection `0x94` instance while its route shows.
    pub(crate) campaign: Option<crate::ui::campaign_shell::CampaignShellState>,
    /// Its emblem and background art (`0x0072D9A0`), loaded with the dialog
    /// and freed when it closes (`0x0072DAA0`).
    pub(crate) campaign_art: Option<crate::render::main_menu_shell_chrome::CampaignShellArt>,
    /// One Westwood Online visit (`WOL_Main` `0x0077B2A0`): welcome, login,
    /// waits, boxes and the lobby entry, from Internet until WOL is left.
    pub(crate) wol: Option<crate::app::shell_wol::WolVisit>,
    /// Retains only the departing online visit's bounded HTTP cleanup owner.
    pub(crate) online_cleanup: crate::app::shell_wol::OnlineCleanup,
    /// The login chain's process globals (nickname, password, Remember,
    /// changed byte); they outlive every WOL visit.
    pub(crate) wol_account: crate::ui::wol_login::WolAccountGlobals,
    /// The offline WOL test service's credential store, standing in for the
    /// WOLAPI one for the process.
    pub(crate) wol_test_credentials: Vec<crate::ui::wol_login::WolCredential>,
    /// Explicit native diagnostics only: WOL visits keep the retail welcome
    /// `0x10E` and full controls instead of opening at the online sign-in,
    /// and a LAN guest's BD keeps Accept (`SetupDialog::modern`).
    pub(crate) native_shell_ui: bool,
    /// A shell capture's WOL provider, which its Internet visit opens with.
    /// Outside captures it is `None` and every visit opens online.
    pub(crate) wol_capture_provider: Option<crate::app::shell_wol::WolProvider>,
    /// LAN lobby interaction/discovery; admitted participants belong to MatchSession.
    pub(crate) lan: Option<crate::app::shell_lan::LanShellRuntime>,
    pub(crate) network_setup_protocol:
        Option<crate::app::shell_network_setup::NetworkSetupProtocol>,
    /// BC/BD control interaction; values are projected from MatchSession.
    pub(crate) multiplayer_setup: Option<crate::ui::multiplayer_setup::MultiplayerSetupState>,
    /// The host's last Create Game choices, which its next VERA room takes.
    pub(crate) room_limits: crate::ui::room_limits::RoomLimits,
    /// The host's last Room name in VERA's online lobby, which its next
    /// Create Game shows; `None` until one is typed.
    pub(crate) wol_room_name: Option<String>,
    /// The host unticked Ranked game at its last Create Game in VERA's
    /// online lobby, which its next Create Game shows.
    pub(crate) wol_room_unranked: bool,
    /// The host's Watching at its last Create Game in VERA's online lobby,
    /// which its next Create Game shows and its room publishes.
    pub(crate) wol_room_watching: crate::ui::wol_lobby::RoomWatching,
    /// The WOL pages' loaded art by dialog (`shell_wol::leaf::open_art`),
    /// each freed with its page.
    pub(crate) wol_art: Vec<(
        crate::ui::shell::descriptor::DialogResourceId,
        crate::render::main_menu_shell_chrome::WolPageArt,
    )>,
    /// The buddy mirror and its queues (process globals `0xB73AA8`..).
    pub(crate) wol_buddies: crate::app::shell_wol::buddies::WolBuddies,
    /// The offline WOL test service's buddy list, standing in for the
    /// server-side one for the process.
    pub(crate) wol_test_buddies: Vec<String>,
    /// The offline WOL test service's stand-in guest of a created game.
    pub(crate) wol_test_guest: crate::app::shell_wol::WolTestGuest,
    /// The custom lobby's process globals (sorts, lobby number, filters).
    pub(crate) wol_lobby_globals: crate::app::shell_wol::lobby::WolLobbyGlobals,
    /// The live `[WOnline]` globals (`[0xB76234]`..`[0xB73AD0]`): each WOL
    /// entry copies the profile's (`0x0077DED0`); the chat filter words and
    /// WOL Options' OK change them.
    pub(crate) wol_preferences: crate::ui::wol_options::WolPreferences,
    /// Single Player's Load Saved Game `0xB7` while its route shows.
    pub(crate) load_saved_game:
        Option<crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>>,
    /// The score dialog `0x108` after a finished match, decorated from the
    /// sim-owned terminal snapshot and held until Continue's teardown. `None`
    /// for result screens with no native score analogue (a load failure, a
    /// trigger-driven campaign end), which keep the non-art fallback.
    pub(crate) score_page: Option<crate::ui::score_shell::ScorePage>,
    /// Campaign victory dialog `0x103`, separate from Skirmish score dialog `0x108`.
    pub(crate) campaign_score_page: Option<crate::ui::campaign_score_shell::CampaignScorePage>,
    /// The LAN co-op result dialog `0xBC6` between missions. Its `SCRBK`
    /// background is held in `campaign_score_art`.
    pub(crate) coop_score_page: Option<crate::ui::coop_score_shell::CoopScorePage>,
    /// `0x108`'s side art, loaded for the open page (`0x0072D730`) and
    /// released with it (`0x0072D780`).
    pub(crate) score_art: Option<crate::render::main_menu_shell_chrome::ScoreArt>,
    /// Campaign `0x103` side background, released when its page closes.
    pub(crate) campaign_score_art: Option<crate::render::main_menu_shell_chrome::CampaignScoreArt>,
    /// Number of matches finished this session — the score screen's `Game: n`.
    /// gamemd increments the same counter as it tears the scenario down.
    pub(crate) finished_game_count: u32,
    /// Which shell surface owns the MainMenu screen.
    pub(crate) shell_route: crate::app::shell_route::ShellRoute,
    /// Which screen is currently active (MainMenu, Loading, InGame).
    pub(crate) screen: GameScreen,
    /// Scenario records + their projected shell map entries (F11): one owner,
    /// projection re-derived on every mutation so indices cannot drift.
    pub(crate) scenario_catalog: crate::app::scenario_catalog::ScenarioCatalog,
    /// MPModes rows used by the native Choose Map modal.
    pub(crate) skirmish_modes: Vec<crate::skirmish_modes::SkirmishGameMode>,
    pub(crate) loading_session: Option<crate::app::loading::pump::LoadingSession>,
    /// Retained process Main cell. A successful fresh install moves its
    /// loading-advanced cursor here and binds the simulation to the same cell.
    /// Audio, Theme and RMG continue that cursor behind the shell; the setup
    /// seed before the first scenario comes from shell Scenario.
    pub(crate) frontend_main_rng: crate::sim::rng::MainRng,
    /// The process start `g_RngSeed` (`0xA8ED94`) before any match reseeds
    /// it; WOL hosts publish the resident seed (C2 draws none).
    pub(crate) startup_rng_seed: u32,
    /// UI-thread CRT state shared by storage dialogs, preserved across routes.
    /// Native tactical sparkle/network consumption is still an integration gap;
    /// do not infer exact post-game filenames from this initial state.
    pub(crate) legacy_crt_rng: crate::util::legacy_crt_rng::LegacyCrtRng,
    /// Process-lifetime monotonic identity source; zero is permanently reserved.
    pub(crate) next_match_correlation: u64,
    /// Generation running on a worker, if any. Generating a map takes long
    /// enough to freeze the window if done inline, which also means the
    /// dialog's "Working / Please Wait" never gets a frame to appear in.
    pub(crate) random_map_generation: Option<RandomMapGenerationJob>,
    /// Exact setup-generated map retained through OK until loading owns it.
    pub(crate) random_map_retention: RandomMapGenerationRetention,
    pub(crate) skirmish_preview_texture:
        Option<crate::app::frontend::skirmish_shell_render::SkirmishPreviewTexture>,
    /// VERA's enlarged map preview, while it shows.
    pub(crate) preview_zoom: Option<crate::app::frontend::preview_zoom::PreviewZoom>,
    pub(crate) loading_progress: crate::app::loading::pump::LoadingProgressState,
    /// Game data from rules.ini — needed by combat system for weapon/warhead lookups.
    /// Startup-shell rules loaded at boot for menu presentation; match paths
    /// read the runtime-bound copy via `rules()`.
    pub(crate) frontend_rules: Option<crate::rules::ruleset::RuleSet>,
    /// Shell-retained overlay registry for the random-map preview: keeps the
    /// last-loaded match registry across scenario exit, matching the pre-F07
    /// persistence of the old app field. Match paths read the runtime-bound
    /// copy via `overlay_registry()`.
    pub(crate) shell_preview_overlay_registry: Option<std::sync::Arc<OverlayTypeRegistry>>,
    /// The online map library's catalog and Choose Map's map download.
    pub(crate) map_library: crate::app::map_library::MapLibrary,
    /// The online login page's lobby counts.
    pub(crate) login_info: crate::app::shell_wol::login_info::LoginInfo,
    /// VERA's own map pictures for the setup screens' previews.
    pub(crate) map_pictures: crate::app::map_picture::MapPictures,
    /// The language files the String Keys reload last saw
    /// (`App::poll_language_files`).
    pub(crate) language_files: crate::i18n::LanguageFileWatch,
    /// The mod this run reads on top of the game folder (`app::mods`).
    pub(crate) mods: crate::app::mods::Mods,
    /// The release check, its main-menu offer and the download (desktop only).
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) updater: crate::app::updater::Updater,
}

impl FrontendState {
    /// Whether any main-menu modal dialog (exit confirm, options, keyboard)
    /// is currently open.
    pub(crate) fn main_menu_dialog_open(&self) -> bool {
        self.shell_message_box.is_some()
            || self.options_dialog.is_some()
            || self.keyboard_dialog.is_some()
    }
}

/// One open shell message box `0x120` and the caller its result returns to.
#[derive(Debug)]
pub(crate) struct ShellMessageBox {
    pub(crate) shell_box: crate::ui::shell::modal::ShellBox,
    pub(crate) purpose: ShellMessageBoxPurpose,
}

impl ShellMessageBox {
    /// VERA's Esc menu and the Mods page's boxes ask over the page that is
    /// showing, so an answer that changes nothing leaves the
    /// page as it was. gamemd's callers destroy their dialog first and ask
    /// over the empty backdrop.
    pub(crate) fn keeps_page(&self) -> bool {
        matches!(
            self.purpose,
            ShellMessageBoxPurpose::ShellMenu(_)
                | ShellMessageBoxPurpose::ModRestart(_)
                | ShellMessageBoxPurpose::ModFiles(_)
                | ShellMessageBoxPurpose::ModMade(_)
        ) || self.is_mod_import()
            || self.is_android_mods_box()
    }

    /// Android: the Mods page's own notice and delete question.
    fn is_android_mods_box(&self) -> bool {
        #[cfg(target_os = "android")]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModNotice | ShellMessageBoxPurpose::ModDelete(_)
        );
        #[cfg(not(target_os = "android"))]
        false
    }

    pub(crate) fn is_mod_import(&self) -> bool {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModImport(_) | ShellMessageBoxPurpose::ModAddChoice(_)
        );
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        false
    }

    /// The settings VERA's Esc menu shows.
    pub(crate) fn menu_settings(
        &self,
    ) -> Option<&crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }

    pub(crate) fn menu_settings_mut(
        &mut self,
    ) -> Option<&mut crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &mut self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum ShellMessageBoxPurpose {
    /// VERA's Esc menu (`app::shell_menu`): Options, Exit Game or Cancel, with
    /// a few settings from the Options page.
    ShellMenu(Box<crate::ui::main_menu_dialogs::OptionsDialogState>),
    /// Main_Game state 6: OK quits, Cancel rebuilds `0xE2`.
    ExitGame,
    /// Exit-style confirmation before restarting into the other edition.
    SwitchEdition { ra2: bool },
    /// GameExit::Defeat `0x006860E5`: Yes restarts this start, if VERA can
    /// rebuild one; No returns to the shell.
    CampaignReplay(Option<Box<crate::app::match_bootstrap::PreparedCampaignStartup>>),
    /// MapSelect's failed Init message returns to the victory continuation.
    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),
    /// The displayed choice is a projection of MatchSession's stage ballot.
    AuthoredCampaignResult(Option<usize>),
    /// The updater's offer (`0x121`): Update, Skip Version or Later, over
    /// the release's change list.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateOffer(crate::app::updater::notes::ReleaseNotes),
    /// The updater's download progress (`0xCE`); its button cancels.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateProgress,
    /// Vera Options' Check for Updates waiting for its check (`0xCE`); its
    /// button stops waiting.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateCheck,
    /// An OK notice (`0xCE`): the updater's failure or what its check found,
    /// or why a mod is not in use (`app::mods`).
    Notice,
    /// The Mods page's Use This Mod: Restart keeps this folder, or the
    /// original game, for the next start and starts the game again.
    ModRestart(Option<String>),
    /// ZIPs or extracted parts selected for Add Mod, or their import in progress.
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModImport(Box<crate::app::shell_mod_import::Dialog>),
    /// The Mods page's Add Mod while a mod is selected: a new mod, or parts
    /// for the selected one, through the same picker (`app::shell_mods`).
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModAddChoice(String),
    /// The Mods page's Export Mod: ZIP, a folder copy, or cancel.
    #[cfg(target_os = "android")]
    ModExportChoice(String),
    /// The Mods page's Check Files (`App::check_picked_mod`).
    ModFiles(ModFilesBox),
    /// The Mods page's New Mod made this folder: Open Folder shows it, Close
    /// closes. Android says so in a notice: no file manager opens its folders.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    ModMade(std::path::PathBuf),
    /// Android: what a Mods page action came to, with OK.
    #[cfg(target_os = "android")]
    ModNotice,
    /// Android: Delete Mod's question; Delete removes this folder.
    #[cfg(target_os = "android")]
    ModDelete(String),
}

/// The boxes of the Mods page's Check Files, in the order they come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModFilesBox {
    /// The mod's files are being read; the button stops the wait.
    Reading,
    /// What the check found, or what came of writing the list: OK.
    Found,
    /// The mod has no list, or differs from it: the first button writes the
    /// folder's files as the mod's list, the second closes.
    Offer,
}
