//! The shell slide driver (menu / single-player / skirmish / score pages).
//!
//! The original slides every allow-listed shell dialog in on its first paint and
//! out when it closes — not a menu->skirmish edge transition and not a
//! whole-screen crossfade. The slide engine animates the dialog's right-panel
//! column (every tile row's SDBTNANM frame, plus the Skirmish map button and top
//! panel) on a 30 ms tick; nothing is repositioned.
//!
//! The render-agnostic data + schedule live in [`crate::ui::shell::slide`] (each
//! rendered dialog's slide column and the [`ShellFrameWave`] frame sweep). This
//! module is the one driver of both slides: before each draw it commits a
//! finished slide-out, notices a newly shown dialog, (re)starts and advances its
//! entry wave and runs the dialog's SHOW completion (its statics) when the wave
//! ends. The page renderers only read the waves. The slide-in start cue is
//! `GUIMoveInSound` (stock `MenuSlideIn`); the end cue `ShellButtonSlideSound` is
//! empty in stock rules.

use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::quit_cascade::QuitCascade;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::frontend_owners::{CampaignShellOwner, MainMenuOwner, ScorePagesOwner};
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::recent_replays::ReplayPage;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_wol::WolVisit;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::render::gpu::GpuContext;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::time::{Duration, Instant};
pub use crate::app::frontend::shell_chrome::ShellSlideKind;
pub use crate::ui::shell::slide::{ColumnDraw, PanelArt, ShellFrameWave, WaveDirection};

/// Read-only view of the frontend owners that determine which shell dialog is
/// currently showing and whether shell transitions block input.
pub struct ShellSlideContext<'a> {
    pub chrome: &'a ShellChromeOwner,
    pub main_menu: &'a MainMenuOwner,
    pub skirmish_shell_state: &'a SkirmishShellState,
    pub scores: &'a ScorePagesOwner,
    pub campaign_shell: &'a CampaignShellOwner,
    pub replays: &'a ReplayPage,
    pub updater_holds_main_menu: bool,
    pub quit_cascade: Option<&'a QuitCascade>,
    pub wol: Option<&'a WolVisit>,
    pub network_setup_protocol: Option<&'a NetworkSetupProtocol>,
    pub shell_exit_active: bool,
}

/// A new wave of `kind` in `direction`, on the right-panel tile rows of the
/// current surface (`[0x00B0FA20]`).
fn new_wave(
    gpu: &GpuContext,
    ctx: &ShellSlideContext<'_>,
    kind: ShellSlideKind,
    direction: WaveDirection,
) -> ShellFrameWave {
    // A fitted shell paints the scaled 800x600 column, so its slide must use
    // the authored 9 tile rows even when the live window is too short for
    // `right_panel_rects(window)` to reach the same count. Retail 640/800
    // keep the live window's own rows, but for Options and Mods where they are
    // too few for the column: those pages are fitted there too.
    let config = gpu.config();
    let (width, height) = (config.width as i32, config.height as i32);
    let fitted = crate::app::frontend::shell_layout::fills_window(gpu)
        || (kind == ShellSlideKind::MainMenu
            && !crate::ui::main_menu_shell::retail_column_fits(width, height))
        || (kind == ShellSlideKind::Options
            && !crate::ui::main_menu_dialogs::options::shell::retail_column_fits(width, height))
        || (matches!(
            kind,
            ShellSlideKind::Mods | ShellSlideKind::MixMods | ShellSlideKind::GetMods
        ) && !crate::ui::mods_shell::retail_column_fits(width, height));
    let (width, height) = if fitted {
        (
            crate::ui::shell::geom::SHELL_BASE_W,
            crate::ui::shell::geom::SHELL_BASE_H,
        )
    } else {
        (width, height)
    };
    let rows = crate::ui::shell::geom::right_panel_rects(width, height)
        .tile_count
        .max(1) as u32;
    let page = match kind {
        // Ares's campaign list shows Load, which the column counts
        // (`0x0060A180` counts the visible buttons).
        ShellSlideKind::Campaign => (ctx.campaign_shell.state())
            .and_then(|campaign| campaign.menu().list())
            .map(|_| &crate::ui::campaign_shell::ares_list::PAGE),
        // VERA's Direct Connect adds a third stacked button to BB's column.
        ShellSlideKind::LanLobby => Some(&crate::ui::lan_shell::PAGE),
        _ => ctx.wol.and_then(|visit| match kind {
            ShellSlideKind::WolWelcome => Some(&crate::ui::wol_shell::WOL_WELCOME_PAGE),
            ShellSlideKind::WolLogin => Some(visit.login()?.policy.page_spec()),
            ShellSlideKind::WolLobby => Some(visit.lobby()?.ui.page_spec()),
            _ => None,
        }),
    };
    let mut column = kind.column(rows, page);
    if kind == ShellSlideKind::Score && ctx.replays.result().is_some() {
        column.top_buttons += 1;
    }
    if kind == ShellSlideKind::Skirmish {
        column.top_buttons = ctx
            .skirmish_shell_state
            .visible_top_button_count(ctx.skirmish_shell_state.is_wide());
    }
    if kind == ShellSlideKind::Options
        && let Some(dialog) = ctx.main_menu.options_dialog()
        && let Some((top_buttons, button_above_back)) =
            crate::ui::main_menu_dialogs::options::shell::launcher_slide_column_for(
                dialog.category(),
                dialog.menu_plan(),
                dialog.has_installed_mods(),
            )
    {
        column.top_buttons = top_buttons;
        column.button_above_back = button_above_back;
    }
    ShellFrameWave::new(column, direction, Instant::now())
}

/// A shown family dialog's teardown slide: the buttons ramp out on the entry
/// schedule while input is blocked, then the dialog is destroyed and `then`
/// runs.
pub struct ShellExit<T> {
    wave: ShellFrameWave,
    /// The dialog whose result this is.
    kind: ShellSlideKind,
    /// The result is an agreed network start (the only one that commits while
    /// the room is covered).
    network_start: bool,
    then: T,
    /// When the last tick had been shown.
    completed_at: Option<Instant>,
}

impl<T> std::fmt::Debug for ShellExit<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellExit")
            .field("kind", &self.kind)
            .field("network_start", &self.network_start)
            .finish_non_exhaustive()
    }
}

/// After tearing down the campaign dialog, wait while the campaign voice still
/// plays, at most 3000 ms.
const CAMPAIGN_VOICE_WAIT: Duration = Duration::from_millis(3000);

/// How a request to leave a family dialog starts.
pub enum ShellExitStart<T> {
    /// The teardown slide runs; the result follows when it ends.
    Sliding,
    /// The dialog is not showing steady, so return without a slide and run
    /// the returned result at once.
    Immediate(T),
    /// The dialog is already sliding out with a result; this one is dropped.
    AlreadyLeaving,
}

/// Begin the teardown slide of dialog `kind`, which produced `then`. Only the
/// steadily shown dialog slides out: one still sliding in, or one that is not
/// the showing dialog, returns its result at once.
pub fn begin_shell_exit<R, T>(
    gpu: &GpuContext,
    shell_art: &ShellArt,
    ctx: &ShellSlideContext<'_>,
    shell_exit: &mut Option<ShellExit<T>>,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    kind: ShellSlideKind,
    network_start: bool,
    then: T,
) -> ShellExitStart<T> {
    if shell_exit.is_some() {
        return ShellExitStart::AlreadyLeaving;
    }
    if current_shell_slide_target(
        shell_art,
        ctx,
        movie_player.is_playing(),
        movies,
        shell_layout,
        session,
        session_mode,
    ) != Some(kind)
        || ctx.chrome.slide_active_shell() != Some(kind)
        || ctx.chrome.first_paint_slide().is_some()
    {
        return ShellExitStart::Immediate(then);
    }
    *shell_exit = Some(ShellExit {
        wave: new_wave(gpu, ctx, kind, WaveDirection::SlideOut),
        kind,
        network_start,
        then,
        completed_at: None,
    });
    ShellExitStart::Sliding
}

impl<T> ShellExit<T> {
    /// Advance one 30 ms tick when due; true once every tick has been shown.
    fn advance(&mut self, now: Instant, hidden_online_start: bool) -> bool {
        if hidden_online_start {
            // The background admission loop only commits an agreed network
            // start. Other dialog transitions wait for their ordinary paint.
            return self.network_start;
        }
        self.wave.advance(now);
        self.wave.is_complete()
    }
}

/// Advance the running teardown slide; returns its result once the last tick
/// has been shown. A dialog that stopped showing while it slid out (another
/// route replaced it, such as a game loaded from an overlay panel) takes its
/// result with it.
pub fn advance_shell_exit<R, T>(
    shell_art: &ShellArt,
    ctx: &ShellSlideContext<'_>,
    shell_exit: &mut Option<ShellExit<T>>,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    sfx_player: &mut Option<SfxPlayer>,
    hidden_online_start: bool,
    now: Instant,
) -> Option<T> {
    let kind = shell_exit.as_ref()?.kind;
    if current_shell_slide_target(
        shell_art,
        ctx,
        movie_player.is_playing(),
        movies,
        shell_layout,
        session,
        session_mode,
    ) != Some(kind)
    {
        *shell_exit = None;
        return None;
    }
    let exit = shell_exit.as_mut()?;
    if !exit.advance(now, hidden_online_start) {
        return None;
    }
    if kind == ShellSlideKind::Campaign {
        // The last slide-out frame stays on screen while the voice plays.
        let completed_at = *exit.completed_at.get_or_insert(now);
        if now < completed_at + CAMPAIGN_VOICE_WAIT
            && crate::app::shell_campaign::campaign_voice_playing(sfx_player)
        {
            return None;
        }
    }
    shell_exit.take().map(|exit| exit.then)
}

/// The active teardown slide's dialog id and wave, if any dialog is sliding out.
pub fn shell_exit_dialog_wave<T>(
    shell_exit: &Option<ShellExit<T>>,
) -> Option<(crate::ui::shell::descriptor::DialogResourceId, &ShellFrameWave)> {
    shell_exit
        .as_ref()
        .map(|exit| (exit.kind.dialog_id(), &exit.wave))
}

/// The active teardown slide's kind and wave, if any dialog is sliding out.
pub fn shell_exit_kind_wave<T>(
    shell_exit: &Option<ShellExit<T>>,
) -> Option<(ShellSlideKind, &ShellFrameWave)> {
    shell_exit.as_ref().map(|exit| (exit.kind, &exit.wave))
}

/// The teardown slide of `kind` while it runs.
pub fn shell_exit_wave<T>(
    shell_exit: &Option<ShellExit<T>>,
    kind: ShellSlideKind,
) -> Option<&ShellFrameWave> {
    shell_exit
        .as_ref()
        .filter(|exit| exit.kind == kind)
        .map(|exit| &exit.wave)
}

/// Shell capture only: keep the running teardown slide at its current tick.
pub fn hold_shell_exit_for_capture<T>(shell_exit: &mut Option<ShellExit<T>>) {
    if let Some(exit) = shell_exit.as_mut() {
        exit.wave.hold_for_capture();
    }
}

/// Either slide of the showing family dialog runs: the slide engine draws
/// only the button frames (no captions), the monitor shows no movie and
/// no static timer is delivered.
pub fn shell_slide_running<T>(
    chrome: &ShellChromeOwner,
    shell_exit: &Option<ShellExit<T>>,
) -> bool {
    chrome.first_paint_slide().is_some() || shell_exit.is_some()
}

/// Drive the entry slide before the frame is drawn: a newly showing dialog
/// gets new statics and starts its slide-in with its cue; a running slide-in
/// advances one 30 ms tick when due; once every tick has been shown the
/// dialog's SHOW completion runs, so this frame already paints the steady
/// dialog. Returns the dialog whose slide-in completed.
pub fn drive_shell_entry<R>(
    gpu: &GpuContext,
    shell_art: &ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &MainMenuOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    scores: &mut ScorePagesOwner,
    campaign_shell: &CampaignShellOwner,
    replays: &ReplayPage,
    updater_holds_main_menu: bool,
    quit_cascade: Option<&QuitCascade>,
    wol: Option<&WolVisit>,
    network_setup_protocol: Option<&NetworkSetupProtocol>,
    shell_exit_active: bool,
    shell_layout: &ShellLayout,
    maps: &Maps,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    session: &MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    saved_games: &SavedGamesPage,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    now: Instant,
) -> Option<ShellSlideKind> {
    let target = {
        let ctx = ShellSlideContext {
            chrome,
            main_menu,
            skirmish_shell_state,
            scores,
            campaign_shell,
            replays,
            updater_holds_main_menu,
            quit_cascade,
            wol,
            network_setup_protocol,
            shell_exit_active,
        };
        current_shell_slide_target(
            shell_art,
            &ctx,
            movie_player.is_playing(),
            movies,
            shell_layout,
            session,
            session_mode,
        )
    };
    let previous = chrome.slide_active_shell();
    if target != previous {
        chrome.set_slide_active_shell(target);
        chrome.set_first_paint_slide(None);
        if let Some(kind) = target {
            chrome.reset_monitor();
            chrome.page_title_mut().reset();
            chrome.status_line_mut().reset();
            let wave = {
                let ctx = ShellSlideContext {
                    chrome,
                    main_menu,
                    skirmish_shell_state,
                    scores,
                    campaign_shell,
                    replays,
                    updater_holds_main_menu,
                    quit_cascade,
                    wol,
                    network_setup_protocol,
                    shell_exit_active,
                };
                new_wave(gpu, &ctx, kind, WaveDirection::SlideIn)
            };
            chrome.set_first_paint_slide(Some(wave));
            play_ui_sounds(
                rules,
                process_assets.audio_catalog(),
                sfx_player,
                UiSound::GuiMoveIn.into(),
            );
        }
    }
    let kind = target?;
    let wave = chrome.first_paint_slide_mut()?;
    wave.advance(now);
    if !wave.is_complete() {
        return None;
    }
    chrome.set_first_paint_slide(None);
    play_ui_sounds(
        rules,
        process_assets.audio_catalog(),
        sfx_player,
        UiSound::ShellButtonSlide.into(),
    );
    show_completion(
        chrome,
        main_menu,
        skirmish_shell_state,
        scores,
        wol,
        maps,
        rules,
        saved_games,
        process_assets,
        strings,
        sfx_player,
        kind,
        now,
    );
    Some(kind)
}

/// The dialog's SHOW completion: its reveal statics start (or repaint, for a
/// dialog shown again). Network setup statics are shown by the caller when
/// `drive_shell_entry` returns `Some(ShellSlideKind::NetworkSetup(_))`.
fn show_completion(
    chrome: &mut ShellChromeOwner,
    main_menu: &MainMenuOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    scores: &mut ScorePagesOwner,
    wol: Option<&WolVisit>,
    maps: &Maps,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    saved_games: &SavedGamesPage,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    kind: ShellSlideKind,
    now: Instant,
) {
    use crate::app::frontend::menu_page_render::active_page_title_text;
    let heading = match kind {
        ShellSlideKind::NetworkSetup(_) => return,
        ShellSlideKind::Skirmish => {
            let (title, game_type, map_label) =
                crate::app::frontend::skirmish_shell_render::skirmish_right_panel_label_strings(
                    skirmish_shell_state,
                    maps,
                    strings,
                );
            let statics = skirmish_shell_state.statics_mut();
            return statics.show(&title, &game_type, &map_label, now);
        }
        ShellSlideKind::ChooseMap | ShellSlideKind::RandomMap => {
            let wol_policy = wol.and_then(|visit| visit.login()).map(|login| login.policy);
            let options_title = main_menu
                .options_dialog()
                .map(|dialog| dialog.shell_title_text());
            let title =
                active_page_title_text(wol_policy, options_title, saved_games, strings, kind);
            let statics = if kind == ShellSlideKind::ChooseMap {
                skirmish_shell_state
                    .choose_map_modal_mut()
                    .map(|modal| &mut modal.statics)
            } else {
                skirmish_shell_state
                    .random_map_setup_modal_mut()
                    .map(|setup| &mut setup.statics)
            };
            if let Some(statics) = statics {
                statics.show(&title, now);
            }
            return;
        }
        ShellSlideKind::CampaignScore | ShellSlideKind::CampaignEnd => {
            let frames = scores
                .campaign_score_art()
                .and_then(|art| art.scra.as_ref())
                .map_or(0, |strip| strip.frames.len());
            let sound = rules
                .filter(|_| kind == ShellSlideKind::CampaignScore)
                .and_then(|rules| rules.general.score_anim_sound())
                .map(str::to_owned);
            if let Some(page) = scores.campaign_score_page_mut() {
                page.start_presentation(frames, now);
            }
            if let Some(sound) = sound {
                crate::app::shell_main_menu::play_campaign_score_anim_sound(
                    process_assets,
                    sfx_player,
                    Some(&sound),
                );
            }
            return;
        }
        ShellSlideKind::Score => {
            if let Some(page) = scores.score_page_mut() {
                page.statics.start(now);
            }
            crate::app::frontend::score_shell_render::score_title_text(
                scores.score_page(),
                strings,
            )
        }
        ShellSlideKind::MainMenu => {
            crate::app::frontend::main_menu_shell_render::main_menu_title_text(strings).into_owned()
        }
        _ => {
            let wol_policy = wol.and_then(|visit| visit.login()).map(|login| login.policy);
            let options_title = main_menu
                .options_dialog()
                .map(|dialog| dialog.shell_title_text());
            active_page_title_text(wol_policy, options_title, saved_games, strings, kind)
        }
    };
    chrome.page_title_mut().set_text(&heading, now);
    chrome.page_title_mut().start(now);
    chrome.status_line_mut().start(now);
}

pub fn blocks_shell_input(
    ctx: &ShellSlideContext<'_>,
    exit: &crate::app::process_exit::ProcessExit,
) -> bool {
    if exit.browser_exit_pending() {
        return true;
    }
    ctx.quit_cascade.is_some()
        || ctx.chrome.first_paint_slide().is_some()
        || ctx.shell_exit_active
        || (external_waits_at_main_menu(ctx.chrome, ctx.wol, ctx.network_setup_protocol)
            && ctx.main_menu.shell_message_box().is_none())
        || update_check_holds_main_menu(ctx.chrome, ctx.updater_holds_main_menu)
}

/// VERA: the main menu's first entry waits for the startup update check
/// over the empty backdrop and taking no shell input, so a newer release is
/// offered before the menu slides in.
pub fn update_check_holds_main_menu(
    chrome: &ShellChromeOwner,
    updater_holds_main_menu: bool,
) -> bool {
    updater_holds_main_menu
        && *chrome.screen() == crate::ui::game_screen::GameScreen::MainMenu
        && chrome.shell_route() == crate::app::shell_route::ShellRoute::MainMenu
}

pub use crate::app::frontend::shell_chrome::ExternalMenuWait;

/// An external network launch is at the main menu ([`ExternalMenuWait`]).
fn external_waits_at_main_menu(
    chrome: &ShellChromeOwner,
    wol: Option<&WolVisit>,
    network_setup_protocol: Option<&NetworkSetupProtocol>,
) -> bool {
    *chrome.screen() == crate::ui::game_screen::GameScreen::MainMenu
        && (crate::app::shell_wol::spawned_visit(wol)
            || crate::app::shell_network_setup::external(network_setup_protocol))
}

pub fn external_menu_wait(
    chrome: &ShellChromeOwner,
    wol: Option<&WolVisit>,
    network_setup_protocol: Option<&NetworkSetupProtocol>,
    external_launch: &crate::app::external_launch::ExternalLaunch,
) -> Option<ExternalMenuWait> {
    external_waits_at_main_menu(chrome, wol, network_setup_protocol).then(|| {
        if external_launch.progress().match_started.is_none() {
            ExternalMenuWait::Joining
        } else {
            ExternalMenuWait::Reporting
        }
    })
}

/// Which allow-listed shell dialog is currently showing, if any. Mirrors the
/// main-menu render dispatch order (skirmish > single-player > bare menu); the
/// Utility-card / skirmish-setup paths are not native shell dialogs and do not
/// slide. Returns the score dialog on the result screen and `None` off the
/// shell screens.
pub fn current_shell_slide_target(
    shell_art: &ShellArt,
    ctx: &ShellSlideContext<'_>,
    movie_playing: bool,
    movies: &MoviesPage,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) -> Option<ShellSlideKind> {
    use crate::ui::game_screen::GameScreen;
    if matches!(ctx.chrome.screen(), GameScreen::MissionResult { .. }) {
        if crate::app::shell_main_menu::score_shell_active(shell_art, ctx.chrome, ctx.scores) {
            return Some(ShellSlideKind::Score);
        }
        if crate::app::shell_main_menu::campaign_score_shell_active(
            shell_art,
            ctx.chrome,
            ctx.scores,
        ) {
            return Some(ShellSlideKind::campaign_score(
                ctx.scores
                    .campaign_score_page()
                    .map_or_else(Default::default, |page| page.dialog),
            ));
        }
        return None;
    }
    if *ctx.chrome.screen() != GameScreen::MainMenu {
        return None;
    }
    if movie_playing || movies.credits_rolling() {
        return None;
    }
    if let Some(dialog) = ctx.main_menu.keyboard_dialog() {
        return (dialog.parent == crate::ui::shell::keyboard::KeyboardParent::Launcher)
            .then_some(ShellSlideKind::Keyboard);
    }
    if ctx
        .main_menu
        .shell_message_box()
        .is_some_and(|message_box| !message_box.keeps_page())
        || ctx.quit_cascade.is_some()
    {
        return None;
    }
    if ctx.main_menu.options_dialog().is_some() {
        return crate::app::shell_main_menu::native_launcher_options_active(
            shell_art,
            ctx.chrome,
            ctx.main_menu,
        )
        .then_some(ShellSlideKind::Options);
    }
    use crate::app::shell_route::ShellRoute;
    use crate::app::shell_wol::WolPage;
    let shell = ctx.skirmish_shell_state;
    let wol_page = ctx.wol.map(|visit| visit.page());
    Some(match ctx.chrome.shell_route() {
        ShellRoute::Skirmish => skirmish_slide_target(shell)?,
        ShellRoute::LanLobby => ShellSlideKind::LanLobby,
        ShellRoute::NetworkSetup if shell.choose_map_modal().is_some() => {
            skirmish_slide_target(shell)?
        }
        ShellRoute::NetworkSetup => ShellSlideKind::NetworkSetup(
            crate::app::shell_network_setup::dialog(ctx.wol, shell_layout, session, session_mode),
        ),
        ShellRoute::SinglePlayer => ShellSlideKind::SinglePlayer,
        ShellRoute::MoviesAndCredits => ShellSlideKind::MoviesAndCredits,
        ShellRoute::MovieList => ShellSlideKind::MovieList,
        ShellRoute::Replays => ShellSlideKind::Replays,
        ShellRoute::Mods => ShellSlideKind::Mods,
        ShellRoute::MixMods => ShellSlideKind::MixMods,
        ShellRoute::GetMods => ShellSlideKind::GetMods,
        ShellRoute::PlayProfiles => ShellSlideKind::PlayProfiles,
        ShellRoute::Campaign => ShellSlideKind::Campaign,
        ShellRoute::LoadSavedGame => ShellSlideKind::LoadSavedGame,
        ShellRoute::Wol => match wol_page? {
            WolPage::Welcome => ShellSlideKind::WolWelcome,
            WolPage::Login(_) => ShellSlideKind::WolLogin,
            WolPage::AutoLoginQuery => ShellSlideKind::WolAutoLoginQuery,
            WolPage::Locale(_) => ShellSlideKind::WolLocale,
            WolPage::MyInformation(_) => ShellSlideKind::WolMyInformation,
            WolPage::Buddy(_) => ShellSlideKind::WolBuddyList,
            WolPage::QuickMatch(_) => ShellSlideKind::WolQuickMatch,
            WolPage::AddBuddyQuery(_) => ShellSlideKind::WolAddBuddyQuery,
            _ => return None,
        },
        ShellRoute::WolLobby => match wol_page {
            Some(WolPage::Options(page)) if page.sound.is_some() => ShellSlideKind::WolSoundOptions,
            Some(WolPage::Options(_)) => ShellSlideKind::WolOptions,
            _ if !ctx
                .wol
                .and_then(|visit| visit.lobby())
                .is_some_and(|lobby| lobby.shown) =>
            {
                return None;
            }
            _ => ShellSlideKind::WolLobby,
        },
        ShellRoute::MainMenu
            if ctx.main_menu.shell_error().is_none()
                && !update_check_holds_main_menu(ctx.chrome, ctx.updater_holds_main_menu) =>
        {
            ShellSlideKind::MainMenu
        }
        ShellRoute::MainMenu => return None,
    })
}

/// The shown dialog of the Skirmish stack. `0x105` stays shown under the
/// seed browser, so closing the browser uncovers it without an entry slide.
pub fn skirmish_slide_target(
    shell: &crate::ui::skirmish_shell::SkirmishShellState,
) -> Option<ShellSlideKind> {
    use crate::ui::skirmish_shell::SkirmishShellDialog;
    Some(match shell.top_dialog()? {
        // VERA's Setups page covers `0x102` without a slide of its own.
        SkirmishShellDialog::Skirmish | SkirmishShellDialog::Setups => ShellSlideKind::Skirmish,
        SkirmishShellDialog::ChooseMap => ShellSlideKind::ChooseMap,
        SkirmishShellDialog::RandomMap | SkirmishShellDialog::SeedBrowser => {
            ShellSlideKind::RandomMap
        }
    })
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::ui::shell::descriptor::DialogResourceId;
    use std::time::Duration;

    #[test]
    fn campaign_score_owns_dialog_0x103() {
        assert_eq!(
            ShellSlideKind::CampaignScore.dialog_id(),
            DialogResourceId(0x0103)
        );
        assert!(crate::ui::shell::slide::slide_spec_for(DialogResourceId(0x0103)).is_some());
    }

    /// A launched game takes no input while it waits at the empty menu, but
    /// its player can answer a box that says why the match did not begin.
    #[test]
    fn a_launched_game_takes_input_only_for_an_open_box() {
        use crate::app::frontend::frontend_owners::{ShellMessageBox, ShellMessageBoxPurpose};
        use crate::app::shell_route::ShellRoute;
        use crate::ui::game_screen::GameScreen;
        use crate::ui::shell::modal::ShellBox;

        let chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::MainMenu);
        let launched = WolVisit::open_spawned_online();
        let blocked = |main_menu: &MainMenuOwner| {
            blocks_shell_input(
                &ShellSlideContext {
                    chrome: &chrome,
                    main_menu,
                    skirmish_shell_state: &Default::default(),
                    scores: &Default::default(),
                    campaign_shell: &Default::default(),
                    replays: &Default::default(),
                    updater_holds_main_menu: false,
                    quit_cascade: None,
                    wol: Some(&launched),
                    network_setup_protocol: None,
                    shell_exit_active: false,
                },
                &Default::default(),
            )
        };
        let mut main_menu = MainMenuOwner::default();
        assert!(blocked(&main_menu));
        main_menu.set_shell_message_box(Some(ShellMessageBox {
            shell_box: ShellBox::readable_notice("Why".into(), "OK".into()),
            purpose: ShellMessageBoxPurpose::Notice,
        }));
        assert!(!blocked(&main_menu));
    }

    #[test]
    fn the_skirmish_stack_slides_only_the_dialog_that_shows() {
        use crate::ui::skirmish_shell::{
            ChooseMapModalState, ChooseMapPrompt, ChooseMapSelection, RandomMapSetupModalState,
            SavedSeedBrowserState, SavedSeedMode, SkirmishShellState,
            compute_choose_map_modal_layout,
        };
        let mut shell = SkirmishShellState::default();
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::Skirmish)
        );
        let chooser = compute_choose_map_modal_layout(800, 600);
        *shell.choose_map_modal_slot_mut() = Some(ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            None,
            &[],
            &[],
            &chooser,
        ));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::ChooseMap)
        );
        // Create Random Map hides the chooser while `0x105` runs.
        shell.choose_map_modal_mut().unwrap().hide();
        let options = crate::map::rmg::options::RmgOptions {
            seed: 1,
            ..Default::default()
        };
        shell.set_random_map_setup_modal(Some(RandomMapSetupModalState::open(options, None, false)));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::RandomMap)
        );
        // Load, Save and Delete Map run the browser over `0x105` without
        // hiding it (`0x0059693F` -> `0x00558DD0`): no target change, so
        // closing the browser starts no entry slide.
        *shell.saved_seed_browser_slot_mut() = Some(SavedSeedBrowserState::open(
            SavedSeedMode::Load,
            Vec::new(),
            "".into(),
            "".into(),
            0,
            1,
        ));
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::RandomMap)
        );
        shell.set_saved_seed_browser(None);
        // Use Map closes `0x105`, and the hidden chooser's Use Map asks to
        // eject AI players (`0x005E6B2F`): no dialog shows, so none slides,
        // and OK closes the chooser at once.
        shell.set_random_map_setup_modal(None);
        let chooser = shell.choose_map_modal_mut().unwrap();
        chooser.message_box = Some(ChooseMapPrompt {
            selection: ChooseMapSelection {
                mode: 1.into(),
                record_index: Some(0),
            },
            kind: crate::ui::skirmish_shell::ChooseMapPromptKind::EjectAi,
        });
        assert_eq!(skirmish_slide_target(&shell), None);
        // Cancel shows the chooser again; its first paint slides it in
        // (`0x005E6B47`, `0x005E6B51`).
        assert!(shell.choose_map_modal_mut().unwrap().close_prompt());
        assert_eq!(
            skirmish_slide_target(&shell),
            Some(ShellSlideKind::ChooseMap)
        );
    }

    #[test]
    fn a_covered_room_can_commit_its_network_start_without_a_presented_slide() {
        let now = Instant::now();
        let dialog = crate::ui::multiplayer_setup::SetupDialog {
            host: false,
            flavor: crate::ui::multiplayer_setup::SetupFlavor::Wol,
            modern: true,
        };
        let mut exit = ShellExit {
            wave: ShellFrameWave::new(
                ShellSlideKind::NetworkSetup(dialog).column(9, None),
                WaveDirection::SlideOut,
                now,
            ),
            kind: ShellSlideKind::NetworkSetup(dialog),
            network_start: true,
            then: (),
            completed_at: None,
        };
        assert!(!exit.advance(now, false));
        assert!(exit.advance(now, true));
        exit.network_start = false;
        assert!(!exit.advance(now, true));
    }

    #[test]
    fn a_teardown_slide_shows_every_tick_before_its_result() {
        // Movie list 0x129 at 800x600: 9 tile rows, 9 + 9 = 18 ticks of 30 ms.
        let t0 = Instant::now();
        let mut exit = ShellExit {
            wave: ShellFrameWave::new(
                ShellSlideKind::MovieList.column(9, None),
                WaveDirection::SlideOut,
                t0,
            ),
            kind: ShellSlideKind::MovieList,
            network_start: false,
            then: (),
            completed_at: None,
        };
        for tick in 1..=17u64 {
            assert!(
                !exit.advance(t0 + Duration::from_millis(30 * tick), false),
                "tick {tick}"
            );
        }
        // Every tile row, the buttons and the empty ones, closed on the last tick.
        assert!(exit.wave.button_draws().iter().all(|draw| draw.frame == 10));
        assert!(exit.advance(t0 + Duration::from_millis(30 * 18), false));
    }

    #[test]
    fn shell_kinds_resolve_their_slide_columns() {
        let top_and_bottom = |kind: ShellSlideKind| {
            let column = kind.column(9, None);
            (column.top_buttons, column.bottom_button, column.map_button)
        };
        assert_eq!(top_and_bottom(ShellSlideKind::MainMenu), (5, true, false));
        // Replays shares the Load Saved Game page with Load, Convert and Delete.
        assert_eq!(
            top_and_bottom(ShellSlideKind::LoadSavedGame),
            (
                3 + u32::from(crate::app::recent_replays::AVAILABLE),
                true,
                false
            )
        );
        assert_eq!(
            ShellSlideKind::MainMenu.column(9, None).button_above_back,
            crate::ui::main_menu_shell::HAS_EDITION_SWITCH
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::Mods),
            (
                crate::ui::mods_shell::PAGE.stacked.len() as u32,
                true,
                false
            )
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::MixMods),
            (
                crate::ui::mix_mods_shell::PAGE.stacked.len() as u32,
                true,
                false
            )
        );
        assert_eq!(top_and_bottom(ShellSlideKind::GetMods), (1, true, false));
        assert_eq!(
            top_and_bottom(ShellSlideKind::PlayProfiles),
            (
                crate::ui::play_profiles_shell::PAGE.stacked.len() as u32,
                true,
                false
            )
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::SinglePlayer),
            (3, true, false)
        );
        assert_eq!(
            top_and_bottom(ShellSlideKind::MoviesAndCredits),
            (3, true, false)
        );
        assert_eq!(top_and_bottom(ShellSlideKind::MovieList), (1, true, false));
        // Retail `0x102` slides Start Game and Choose Map; VERA's Game Options
        // and Setups slide under them.
        assert_eq!(top_and_bottom(ShellSlideKind::Skirmish), (4, true, true));
        // Retail `0xD5` slides Keyboard and Network; VERA leaves Network out
        // and slides its six page buttons under Keyboard, then its Mods
        // button where the build has mods.
        assert_eq!(
            crate::ui::shell::slide::slide_spec_for(DialogResourceId(0x00D5))
                .unwrap()
                .top_buttons,
            2
        );
        let mods = u32::from(crate::ui::main_menu_dialogs::options::HAS_MODS);
        assert_eq!(
            top_and_bottom(ShellSlideKind::Options),
            (7 + mods, true, false)
        );
    }

    #[test]
    fn modern_wol_slides_only_animate_the_visible_button_faces() {
        let lobby = crate::ui::wol_lobby::WolLobbyState::new(false, true);
        let column = ShellSlideKind::WolLobby.column(9, Some(lobby.page_spec()));
        assert_eq!(
            (column.top_buttons, column.bottom_button, column.top_panel),
            (5, true, false)
        );
        assert_eq!(ShellSlideKind::WolWelcome.column(9, None).top_buttons, 6);
        let retail = ShellSlideKind::WolLobby.column(9, None);
        assert_eq!((retail.top_buttons, retail.top_panel), (8, true));
    }

    #[test]
    fn lan_lobby_slide_animates_three_stacked_buttons() {
        use crate::ui::shell::slide::{WaveDirection, WAVE_RAMP_STEPS};
        let column = ShellSlideKind::LanLobby.column(9, Some(&crate::ui::lan_shell::PAGE));
        assert_eq!(
            column.top_buttons,
            crate::ui::lan_shell::PAGE.stacked.len() as u32
        );
        let draws = column.button_draws((WAVE_RAMP_STEPS + 3) as u32, WaveDirection::SlideIn);
        assert_eq!(
            draws.iter().take(3).map(|draw| draw.frame).collect::<Vec<_>>(),
            vec![1, 1, 1]
        );
    }
}
