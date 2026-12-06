//! Redraw scheduling for a visible window.
//!
//! Offline, a picture that did not change was still drawn on every display
//! refresh: the in-game menu pages over a frozen match, and the battlefield
//! between game frames, kept the GPU busy (issue #3605). After a present
//! whose picture can stand, `about_to_wait` probes instead of redrawing: the
//! probe runs the ordinary pass (match service, audio and presentation
//! timers) and stops short of drawing while the picture's inputs are
//! unchanged, so every drawn frame still follows exactly one service. Window
//! events draw at once.
//!
//! A picture that does change is limited as well (issue #4032): a draw on
//! every refresh is more than a weak GPU can carry. Each present leaves
//! [`DrawLimits`] for the draws after it, and explicit `request_redraw` calls
//! follow them too, because most shell pages ask for the next draw from the
//! end of each one. Pointer motion alone waits longer: the window system
//! draws the cursor (`input::hardware_cursor`), so a move only changes what
//! the pointer hovers, which gamemd also shows once per game frame. While a
//! draw waits the loop keeps probing, so the match service holds its cadence.
//! A probing loop also wakes when the match's next frame comes due
//! ([`RedrawGate::probe_wake`]): each frame then ticks and draws on time, not
//! up to a service interval late. Horizon has no hardware cursor plane, so
//! pointer motion can present the completed battlefield plus a fresh cursor
//! without moving the next battlefield deadline. If motion changes the scene,
//! the full draw follows that deadline.
//!
//! The battlefield stands only while nothing on it moves by itself. Effects
//! that step inside the tactical composite or read its clock (electric
//! bolts, trails, radiation beams, laser jitter, airstrike flares,
//! mind-control links, psychic lines, planning dashes, superweapon range
//! pulses, flying credits) move once per Main_Tick
//! ([`crate::app::presentation::tactical_composite`]), so the picture keys on
//! the tick count. Owners stepped once per pass or once per draw after a
//! wall-clock interval (zoom easing, radar housing and movies, the power bar,
//! the chrono screen, message typing) keep drawing until they settle; the
//! cursor animation and superweapon timer blinks draw again once their
//! deadline passes.
//!
//! A network match composites on every draw, as ThrottleFrame renders while
//! it waits, so its battlefield stands between frames only while the last
//! composite held none of those effects or lines
//! ([`crate::app::presentation::tactical_composite::TacticalComposite::animated`])
//! and no recovery line, which reads the wall clock, shows.

use super::frame_pacer::{FRAME_BUCKET, SERVICE_WAKE};
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::ScreenPage;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::util::time::{Duration, Instant};

/// Default interval between draws of a changing battlefield, about 62 per second.
const PICTURE_INTERVAL: Duration = FRAME_BUCKET;

/// With high refresh enabled, a changing battlefield can use each monitor
/// refresh. The default also allows this while scrolling with VSync. Recent
/// draw work excludes the wait for the screen and must fit in half a refresh
/// to leave time for the match. Ask the window for its rate only when needed.
fn screen_picture_interval(
    profile: &RetailOptionsProfile,
    scrolling: bool,
    draw_work: Duration,
    monitor_rate: impl FnOnce() -> Option<u32>,
) -> Duration {
    // The Switch has no monitor rate to ask: 60 Hz with high refresh on, 30
    // otherwise, so a paused or idle battlefield redraws rarely.
    if cfg!(target_os = "horizon") {
        let fps = if profile.high_refresh_rate_in_battle() {
            60
        } else {
            30
        };
        return Duration::from_nanos(1_000_000_000 / fps);
    }
    if !profile.high_refresh_rate_in_battle() && !(profile.vsync() && scrolling) {
        return PICTURE_INTERVAL;
    }
    let Some(millihertz) = monitor_rate().filter(|rate| (30_000..=1_000_000).contains(rate)) else {
        return PICTURE_INTERVAL;
    };
    let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz));
    if draw_work > refresh / 2 {
        // FIFO already limits slow displays. A software-paced fallback must
        // also stay within the monitor's refresh rate.
        return if profile.vsync() {
            PICTURE_INTERVAL
        } else {
            PICTURE_INTERVAL.max(refresh)
        };
    }
    // FIFO waits for the screen. Admit the draw slightly early to avoid
    // missing a refresh. Without VSync the software deadline sets the pace.
    if profile.vsync() {
        refresh - refresh / 16
    } else {
        refresh
    }
}

/// The same on a menu or lobby page, about 33 draws a second. The pages' own
/// timers step every 30 ms (`ui::shell::slide::WAVE_TICK_MS`,
/// `ui::shell::static_reveal::KIND1_TIMER_INTERVAL`), so every step still gets
/// its draw.
const MENU_INTERVAL: Duration = Duration::from_millis(30);

/// The wall clock a pass's picture is judged by. It is read once, before the
/// probe check and the draw: a deadline that passes during the draw then
/// costs one extra draw instead of leaving a stale picture.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PictureClock {
    pub(crate) at: Instant,
    wall_ms: u64,
}

impl PictureClock {
    pub(crate) fn now() -> Self {
        Self {
            at: Instant::now(),
            wall_ms: super::frame_pacer::wall_clock_ms(),
        }
    }
}

/// The picture the current pass would draw, when it can stay on screen.
///
/// An offline in-game menu page covers the whole window and changes only on
/// input, a page switch, a world change, a tooltip, the Save page's blinking
/// caret or the screen shake (`shake_px`, the offset this pass draws). The
/// offline battlefield also changes with the camera, the sidebar view, the
/// message rows, the published detail frame rate, the talk bubble, each
/// published atlas growth and the client modules' nodes, and stands only
/// while none of its self-moving owners runs (module docs). The shown
/// performance panel changes it once a second, when it has new figures.
/// A shell page outside the match is judged by [`shell_still_frame`]: one
/// whose own clock owners have stopped stands, the rest keep drawing.
/// `None` keeps drawing within the limits: captures, modals, a page that is
/// still moving, a replay's terminal picture, a network match's moving
/// composite, recovery line or in-game menu, exits and loads, a held mouse
/// button (gadgets repeat on it) and a shake still decaying.
pub(crate) fn still_frame<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    persistence: &PersistenceState,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    capture: bool,
    shake_px: Option<[i32; 2]>,
    clock: PictureClock,
    cursor_draw: bool,
) -> Option<StillFrame> {
    let (modal, page) = crate::app::input::precedence::presented(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        rules,
        settings,
        saved_games,
    );
    // A shell page has no match behind it: its own clock owners decide.
    if frontend.screen != GameScreen::InGame {
        return shell_still_frame(
            platform,
            renderer,
            shell_art,
            frontend,
            match_state,
            persistence,
            saved_games,
            capture,
            modal.is_some(),
            page,
            clock,
        );
    }
    let presentation = &match_state.match_presentation;
    let input = &match_state.input;
    let simulation = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation);
    let still = !capture
        && modal.is_none()
        && frontend.screen == GameScreen::InGame
        && !network_picture_moves(match_state, simulation, clock)
        // A running replay samples the same picture inputs as local play.
        // When it ends or fails, draw the verdict and any requested capture.
        && (!match_state.match_diagnostics.is_replay_playback()
            || match_state.match_diagnostics.playback_can_advance())
        && !match_state
            .match_diagnostics
            .actor_presentation_observer_active()
        && persistence.pending_load.is_none()
        && frontend.quit_cascade.is_none()
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
        && !crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
        && !input.tactical_mouse.left_held()
        && !input.tactical_mouse.right_held()
        && !simulation.is_some_and(|sim| {
            presentation
                .screen_shake
                .decays_at(sim.session().binary_frame())
        });
    if !still {
        return None;
    }
    let revision = simulation.map(|sim| sim.revision());
    let tooltip = presentation
        .tooltips
        .active()
        .map(|tip| (tip.id, tip.x, tip.y));
    let panel_due = renderer.performance_overlay.readings_due(clock.at);
    let fonts = crate::render::text_engine::fetched_fonts();
    match page {
        ScreenPage::InGameShell(menu) if match_state.live_network.is_none() => {
            Some(StillFrame::Menu {
                menu,
                revision,
                shake_px,
                tooltip,
                caret: matches!(menu, InGameMenuState::SavedGame(_))
                    && presentation
                        .saved_game_browser
                        .as_ref()
                        .is_some_and(|browser| browser.caret_visible()),
                panel_due,
                fonts,
            })
        }
        ScreenPage::Battlefield => {
            let detail = presentation.detail.borrow();
            let moving = match_state.paused()
                || !crate::app::input::camera::zoom_settled(&match_state.input)
                || presentation
                    .radar_anim
                    .as_ref()
                    .is_some_and(|radar| radar.housing_moving())
                || crate::app::radar_movie::has_pending(&match_state.match_presentation)
                || presentation.chrono_screen.active()
                || presentation.power_bar_anim.in_motion()
                || presentation.message_list.revealing()
                || detail.threshold_wraps()
                // Ares' FPS counter line shows each new sample's average.
                || (presentation.ares_fps_counter
                    && rules.is_some_and(crate::rules::ruleset::RuleSet::ares))
                || (!cursor_draw
                    && crate::app::state::use_software_cursor(platform, renderer, shell_art, frontend, match_state, rules, settings)
                    && input.software_cursor_step_due())
                || crate::app::presentation::super_timers::blink_due(diag, match_state);
            (!moving).then(|| StillFrame::Battlefield {
                revision,
                composite: presentation.tactical_composite.ticks(),
                camera: [input.camera_x, input.camera_y, input.zoom_level].map(f32::to_bits),
                shake_px,
                tooltip,
                sidebar_view: presentation.sidebar_projection.view_revision(),
                messages: presentation.message_list.messages().len(),
                detail_fps: detail.frame_rate(),
                talk_bubble: presentation.talk_bubble.shown(clock.wall_ms),
                atlas_growths: presentation.atlas_growth.published(),
                modules: match_state.ui_modules.as_ref().map(|ui| {
                    crate::app::ui_modules::paint::layers_key(presentation.dialog_ui.gui(), ui)
                }),
                panel_due,
                fonts,
            })
        }
        _ => None,
    }
}

/// The picture of a shell page outside a match, when it can stay on screen
/// (issue #4032).
///
/// Only the Load Saved Game page `0xB7` is converted: its template has no
/// `0x71C` WARNING monitor and no movie static (`load_saved_game_render.rs`
/// module docs), so once its entry slide and its kind-1 reveals end nothing
/// on it repaints without input. Every other shell page still animates the
/// monitor SHP (91 frames, one per frame-count ms) or the main menu's movie,
/// and keeps drawing within the limits.
fn shell_still_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    saved_games: &SavedGamesPage,
    capture: bool,
    modal: bool,
    page: ScreenPage,
    clock: PictureClock,
) -> Option<StillFrame> {
    if capture || modal || page != ScreenPage::LoadSavedGame {
        return None;
    }
    let browser = saved_games.browser()?;
    // The page paints only once both family atlases are there. Until then
    // the route shows a fallback that the next ready pass replaces.
    if shell_art.main_menu_chrome().is_none() || shell_art.skirmish_chrome().is_none() {
        return None;
    }
    let sliding = frontend.shell_exit.is_some()
        || frontend
            .shell_first_paint_slide
            .as_ref()
            .is_some_and(|wave| !wave.is_complete());
    if sliding
        // Heading and status line repaint on their own timers until the
        // reveal ends; a static that never started cannot repaint.
        || !frontend.shell_page_title.is_settled()
        || !frontend.shell_status_line.is_settled()
        // The browser's prompt box runs its own statics, and a software
        // cursor moves without input.
        || browser.prompt.is_some()
        || !platform.hardware_cursor.on_cursor_plane()
        || persistence.pending_load.is_some()
        || frontend.quit_cascade.is_some()
        || match_state.input.tactical_mouse.left_held()
        || match_state.input.tactical_mouse.right_held()
    {
        return None;
    }
    Some(StillFrame::Shell {
        page,
        list: (browser.top(), browser.entries.len(), browser.selected()),
        rows_revision: saved_games.rows_revision(),
        caret: browser.caret_visible(),
        tooltip: match_state
            .match_presentation
            .tooltips
            .active()
            .map(|tip| (tip.id, tip.x, tip.y)),
        panel_due: renderer.performance_overlay.readings_due(clock.at),
        fonts: crate::render::text_engine::fetched_fonts(),
    })
}

/// How soon the draws after a present may follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrawLimits {
    /// The shortest time from this draw to the next one of a changed picture.
    picture: Duration,
    /// How long pointer motion alone may wait for a draw. `None` while the
    /// frame itself holds the cursor, so motion changes the picture.
    pointer: Option<Duration>,
}

/// The limits the picture just presented sets. `status_step` says it showed a
/// new step of a status-line reveal.
pub(crate) fn draw_limits<R>(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    shell_art: &ShellArt,
    frontend: &crate::app::frontend::state::FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    status_step: bool,
) -> DrawLimits {
    let (_, page) = crate::app::input::precedence::presented(
        platform,
        renderer,
        shell_art,
        frontend,
        movie_player,
        movies,
        match_state,
        rules,
        settings,
        saved_games,
    );
    let picture_interval = if page == ScreenPage::Battlefield && !platform.capture.running() {
        screen_picture_interval(
            settings,
            crate::app::input::camera::scrolling(&match_state.input),
            platform.frame_pacer.draw_work(),
            || platform.window.current_monitor()?.refresh_rate_millihertz(),
        )
    } else {
        PICTURE_INTERVAL
    };
    page_limits(
        page,
        status_step,
        platform.hardware_cursor.on_cursor_plane(),
        super::network_match::game_frame_ms(platform, match_state),
        picture_interval,
        cfg!(target_os = "horizon").then_some(PICTURE_INTERVAL),
    )
}

fn page_limits(
    page: ScreenPage,
    status_step: bool,
    os_cursor: bool,
    game_frame_ms: Option<f32>,
    picture_interval: Duration,
    software_pointer_interval: Option<Duration>,
) -> DrawLimits {
    let picture = match page {
        // Each pass runs one slice of the load.
        ScreenPage::Loading => Duration::ZERO,
        // A status line reveals one step per paint on a 15 ms timer.
        _ if is_menu(page) => {
            if status_step {
                PICTURE_INTERVAL
            } else {
                MENU_INTERVAL
            }
        }
        _ => picture_interval,
    };
    let pointer = os_cursor.then(|| match page {
        // A game frame's own draw shows what the pointer hovers. The extra
        // bucket lets it come first, so a pointer draw just before it does
        // not push it back by the picture limit.
        ScreenPage::Battlefield => {
            game_frame_ms.map_or(FRAME_BUCKET, |ms| Duration::from_millis(ms as u64)) + FRAME_BUCKET
        }
        _ => MENU_INTERVAL,
    });
    // Horizon composites the cursor into the frame. Let motion request
    // display-rate draws even on 30 Hz pages, without drawing on every poll.
    let pointer = pointer.or(software_pointer_interval);
    DrawLimits { picture, pointer }
}

fn is_menu(page: ScreenPage) -> bool {
    match page {
        ScreenPage::LanLobby
        | ScreenPage::NetworkSetup
        | ScreenPage::LauncherOptions
        | ScreenPage::InGameShell(_)
        | ScreenPage::Skirmish
        | ScreenPage::SinglePlayer
        | ScreenPage::MoviesAndCredits
        | ScreenPage::MovieList
        | ScreenPage::Replays
        | ScreenPage::Mods
        | ScreenPage::Campaign
        | ScreenPage::LoadSavedGame
        | ScreenPage::Wol
        | ScreenPage::MainMenu
        | ScreenPage::CoopScore
        | ScreenPage::CampaignScore
        | ScreenPage::Score => true,
        ScreenPage::Battlefield
        | ScreenPage::FullscreenMovie
        | ScreenPage::CreditsRoll
        | ScreenPage::Loading
        | ScreenPage::InGameCard
        | ScreenPage::ResultCard => false,
    }
}

/// A network match's picture moves without a new frame while its last
/// composite would move again or the recovery line shows.
fn network_picture_moves(
    match_state: &crate::app::match_runtime::state::MatchState,
    simulation: Option<&crate::sim::world::Simulation>,
    clock: PictureClock,
) -> bool {
    let Some(live) = match_state.live_network.as_ref() else {
        return false;
    };
    match_state.match_presentation.tactical_composite.animated()
        || simulation.is_some_and(|sim| {
            live.recovery_status(clock.wall_ms as u32, sim.session().binary_frame())
                .is_some()
        })
}

/// The inputs a still picture is drawn from: two passes with equal values
/// draw the same pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StillFrame {
    /// An offline in-game menu page.
    Menu {
        menu: InGameMenuState,
        /// The world's [`crate::sim::world::Simulation::revision`].
        revision: Option<u64>,
        /// The screen shake offset drawn, in screen pixels.
        shake_px: Option<[i32; 2]>,
        /// The shown tooltip's region and anchor.
        tooltip: Option<(u32, i32, i32)>,
        /// Whether the Save page draws its name caret.
        caret: bool,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        /// Fonts the browser build fetched, which text may now draw with
        /// ([`crate::render::text_engine::fetched_fonts`]).
        fonts: usize,
    },
    /// A shell page outside the match whose own clock owners have stopped.
    Shell {
        page: ScreenPage,
        /// The browser's top row, row count and selected row.
        list: (usize, usize, Option<usize>),
        /// Changes when the browser's rows are replaced or one leaves.
        rows_revision: u64,
        /// Whether the browser's edit draws its caret.
        caret: bool,
        /// The shown tooltip's region and anchor.
        tooltip: Option<(u32, i32, i32)>,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        fonts: usize,
    },
    /// The battlefield with its sidebar and HUD.
    Battlefield {
        revision: Option<u64>,
        /// The Main_Ticks counted: each owes a tactical composite.
        composite: u64,
        /// Camera x and y, in world pixels, and the zoom, as bits.
        camera: [u32; 3],
        shake_px: Option<[i32; 2]>,
        tooltip: Option<(u32, i32, i32)>,
        /// The sidebar view's revision.
        sidebar_view: u64,
        /// The message rows shown; each new or expired row changes it.
        messages: usize,
        /// The published detail frame rate (lasers, beams, particles).
        detail_fps: u32,
        /// Whether the talk bubble shows.
        talk_bubble: bool,
        /// Atlas growths published; each draws sprites the last picture
        /// lacked.
        atlas_growths: u64,
        /// The client modules' and the map's layers while the match has
        /// them (`ui_modules::paint::layers_key`): a node a module
        /// made, removed, moved or rewrote changes it, and so does the
        /// layout their drawing gives them, which the picture judged after
        /// the draw already holds, and a button the pointer came over,
        /// left, held down or let go.
        modules: Option<((usize, u64), u64, u64, u64)>,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        fonts: usize,
    },
}

/// State that a pointer move can change outside the software cursor layer.
#[cfg(target_os = "horizon")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointerScene {
    window: [u32; 2],
    zoom: Option<crate::ui::main_menu_dialogs::options::ZoomGeometry>,
    hover: Option<crate::app::input::entity_pick::HoverObject>,
    chrome_hover: Option<vera20k_gui::NodeId>,
}

#[cfg(target_os = "horizon")]
impl PointerScene {
    pub(crate) fn read(
        state: &crate::app::AppState,
        hover: Option<crate::app::input::entity_pick::HoverObject>,
    ) -> Option<Self> {
        let renderer = &state.renderer;
        let screen = &state.frontend.screen;
        let input = &state.match_state.input;
        let presentation = &state.match_state.match_presentation;
        use crate::app::input::{camera, layout_edit};
        if !state.match_state.sim_runtime.is_installed()
            || state.match_state.sim_runtime.is_lent()
            || state.platform.window_events_held()
            || presentation.in_game_menu.is_open()
            || layout_edit::active(presentation)
            || input.formation_line.drawing()
            || input.selection_state.is_band_box_active()
            || input.armed_building_type().is_some()
            || input.armed_super_weapon_type().is_some()
            || !camera::camera_input_idle(renderer, screen, input)
            || state.platform.window.horizon_camera_pan().velocity != (0.0, 0.0)
            || !camera::cursor_over_battlefield(
                &state.platform,
                renderer,
                screen,
                &state.match_state,
                &state.settings,
            )
        {
            return None;
        }
        let gui = presentation.dialog_ui.gui();
        let chrome_hover = presentation
            .in_game_chrome
            .nodes(gui)
            .and_then(|nodes| gui.hovered_in(nodes.layer));
        Some(Self {
            window: [renderer.gpu.config().width, renderer.gpu.config().height],
            zoom: renderer.upscale_pass.as_ref().map(|up| up.geometry()),
            hover,
            chrome_hover,
        })
    }
}

/// What `about_to_wait` should run next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextPass {
    /// Draw and present.
    Draw,
    /// Service the match; draw in the same pass only if the picture changed
    /// and the limits let it.
    Probe,
}

/// What a probe does about the picture it would draw, after its service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeVerdict {
    Draw,
    /// Only a visible unit's position or facing changed between ticks. Show
    /// it with the same tactical effects the previous picture showed.
    DrawMotion,
    /// The presented picture is still right.
    Stands,
    /// The picture's inputs did not change, but the pointer moved: what it
    /// hovers shows when its limit passes.
    PointerWaits,
    /// A draw is owed and the picture limit holds it.
    DrawWaits,
}

#[derive(Debug, Clone, Copy)]
struct LastDraw {
    /// Start of the most recent full or pointer-only draw, for the cursor limit.
    started: Instant,
    limits: DrawLimits,
    /// The earliest the next draw of a changed picture may start. Under the
    /// same picture limit draws keep a grid of that limit: a draw that
    /// started late does not push the next one back, which would hold a
    /// match that redraws every limit below its rate (a 16 ms limit drawing
    /// about 50 times a second instead of 62). The next one may come early by
    /// at most half the limit, so draws are never closer than that and their
    /// rate never passes the limit's.
    picture_due: Instant,
}

/// When the draw after one that started at `started` under `limits` may
/// start, following `previous`'s grid ([`LastDraw::picture_due`]).
fn next_picture_due(previous: Option<LastDraw>, started: Instant, limits: DrawLimits) -> Instant {
    let fresh = started + limits.picture;
    match previous {
        Some(previous)
            if previous.limits.picture == limits.picture && !limits.picture.is_zero() =>
        {
            (previous.picture_due + limits.picture).clamp(started + limits.picture / 2, fresh)
        }
        _ => fresh,
    }
}

#[derive(Debug, Default)]
pub(crate) struct RedrawGate {
    /// A window event other than pointer motion arrived since the last
    /// present.
    input_since_present: bool,
    /// The pointer moved since the last present.
    pointer_since_present: bool,
    /// A `request_redraw` waited for the limits since the last present.
    redraw_held: bool,
    /// The last presented picture, when it may stay on screen.
    presented: Option<StillFrame>,
    /// A motion draw found that the battlefield itself needs redrawing.
    pointer_waits_for_picture: bool,
    #[cfg(target_os = "horizon")]
    pointer_scene: Option<PointerScene>,
    last_draw: Option<LastDraw>,
    /// No probe runs before this: pointer events can wake the loop far more
    /// often than the match needs its service.
    next_probe: Option<Instant>,
    audit: Option<GateAudit>,
}

/// The gate's consistency check, on with `VERA20K_REDRAW_GATE_AUDIT=1`:
/// every present is read back, and each pass the gate would skip is drawn
/// anyway and must match the picture on screen pixel for pixel. A mismatch
/// and a running count go to the log.
#[derive(Debug, Default)]
struct GateAudit {
    /// The last present's BGRA8 pixels.
    pixels: Vec<u8>,
    /// Skipped passes drawn for the check, and how many of them differed.
    checked: u64,
    differed: u64,
}

impl RedrawGate {
    /// The gate, with its audit when `VERA20K_REDRAW_GATE_AUDIT=1`.
    pub(crate) fn from_environment() -> Self {
        let audit = std::env::var("VERA20K_REDRAW_GATE_AUDIT").is_ok_and(|value| value == "1");
        Self {
            audit: audit.then(GateAudit::default),
            ..Self::default()
        }
    }

    /// Whether skipped passes are drawn and every present read back.
    pub(crate) fn auditing(&self) -> bool {
        self.audit.is_some()
    }

    /// Check a present's pixels. `skipped` marks a pass the gate would have
    /// skipped: its picture must equal the last present's.
    pub(crate) fn audit_presented(&mut self, pixels: Vec<u8>, skipped: bool) {
        let Some(audit) = self.audit.as_mut() else {
            return;
        };
        if skipped {
            audit.checked += 1;
            if pixels != audit.pixels {
                audit.differed += 1;
                let changed = pixels
                    .chunks_exact(4)
                    .zip(audit.pixels.chunks_exact(4))
                    .filter(|(now, before)| now != before)
                    .count();
                log::warn!(
                    "redraw gate audit: a skipped pass drew {changed} changed pixels over {:?}",
                    self.presented
                );
            }
            if audit.checked.is_power_of_two() || audit.checked % 4096 == 0 {
                log::info!(
                    "redraw gate audit: {} skipped passes drawn, {} differed",
                    audit.checked,
                    audit.differed
                );
            }
        }
        audit.pixels = pixels;
    }

    /// Any window event may change the next picture, and draws at once.
    pub(crate) fn note_input(&mut self) {
        self.input_since_present = true;
    }

    /// The pointer moved: the next picture may change, within its limit.
    pub(crate) fn note_pointer_motion(&mut self) {
        self.pointer_since_present = true;
    }

    /// Record a present whose draw began at `started`. `still` is `None` while
    /// the picture may change without input, which keeps it drawing within
    /// `limits`.
    pub(crate) fn record_presented(
        &mut self,
        still: Option<StillFrame>,
        started: Instant,
        limits: DrawLimits,
    ) {
        self.input_since_present = false;
        self.pointer_since_present = false;
        self.pointer_waits_for_picture = false;
        self.redraw_held = false;
        self.presented = still;
        let picture_due = next_picture_due(self.last_draw, started, limits);
        self.last_draw = Some(LastDraw {
            started,
            limits,
            picture_due,
        });
    }

    /// Input draws at once, and so does pointer motion past its limit.
    fn input_draw_due(&self, now: Instant) -> bool {
        self.input_since_present
            || (self.pointer_draw_due(now)
                && (!self.pointer_waits_for_picture || !self.inside_picture_limit(now)))
    }

    fn pointer_draw_due(&self, now: Instant) -> bool {
        self.pointer_since_present
            && self.last_draw.is_none_or(|last| {
                last.limits
                    .pointer
                    .is_none_or(|limit| now >= last.started + limit)
            })
    }

    #[cfg(any(target_os = "horizon", all(test, tests_app_match)))]
    pub(crate) fn motion_draw_due(&self, now: Instant) -> bool {
        !self.input_since_present && self.input_draw_due(now)
    }

    #[cfg(all(target_os = "horizon", feature = "horizon-frame-profile"))]
    pub(crate) fn pointer_moved(&self) -> bool {
        self.pointer_since_present
    }

    /// Reuse only a battlefield composed by the last full draw, with the
    /// same world, view and hover-dependent surfaces.
    #[cfg(target_os = "horizon")]
    pub(crate) fn can_reuse_picture(&self, current: Option<StillFrame>) -> bool {
        !self.auditing()
            && !self.redraw_held
            && !self.pointer_waits_for_picture
            && matches!(current, Some(StillFrame::Battlefield { .. }))
            && current == self.presented
            && self.pointer_scene.is_some()
    }

    #[cfg(target_os = "horizon")]
    pub(crate) fn set_pointer_scene(&mut self, scene: Option<PointerScene>) {
        self.pointer_scene = scene;
    }

    #[cfg(target_os = "horizon")]
    pub(crate) fn pointer_scene_matches(&self, scene: PointerScene) -> bool {
        self.pointer_scene == Some(scene)
    }

    /// If motion requires updating the scene, keep to the battlefield
    /// deadline. A click, key or other input can still draw immediately.
    #[cfg(any(target_os = "horizon", all(test, tests_app_match)))]
    pub(crate) fn hold_failed_pointer_draw(&mut self, now: Instant) -> bool {
        let hold = self.inside_picture_limit(now);
        self.pointer_waits_for_picture = hold;
        hold
    }

    /// A cursor present consumes pointer motion and starts its next interval.
    /// The battlefield retains its own deadline and last composed picture.
    #[cfg(any(target_os = "horizon", all(test, tests_app_match)))]
    pub(crate) fn record_pointer_presented(&mut self, started: Instant) {
        self.pointer_since_present = false;
        if let Some(last) = self.last_draw.as_mut() {
            last.started = started;
        }
    }

    pub(crate) fn inside_picture_limit(&self, now: Instant) -> bool {
        self.last_draw.is_some_and(|last| now < last.picture_due)
    }

    pub(crate) fn picture_interval(&self) -> Duration {
        self.last_draw
            .map_or(PICTURE_INTERVAL, |draw| draw.limits.picture)
    }

    pub(crate) fn next_pass(&self, now: Instant) -> NextPass {
        if self.input_draw_due(now) {
            NextPass::Draw
        } else if self.inside_picture_limit(now) || (self.presented.is_some() && !self.redraw_held)
        {
            NextPass::Probe
        } else {
            NextPass::Draw
        }
    }

    /// A redraw was asked for. Returns whether it must wait for the limits;
    /// the wait is remembered, so the picture draws once they pass.
    pub(crate) fn hold_requested_draw(&mut self, now: Instant) -> bool {
        let hold = !self.input_draw_due(now) && self.inside_picture_limit(now);
        self.redraw_held |= hold;
        hold
    }

    /// After a probe's service: what happens to `current`, the picture it
    /// would draw.
    pub(crate) fn probe_verdict(
        &self,
        current: Option<StillFrame>,
        now: Instant,
        unit_moved: bool,
    ) -> ProbeVerdict {
        if self.input_draw_due(now) {
            return ProbeVerdict::Draw;
        }
        let stands = !self.redraw_held && current.is_some() && current == self.presented;
        match (stands, self.pointer_since_present) {
            (true, _) if unit_moved && self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (true, _) if unit_moved => ProbeVerdict::DrawMotion,
            (true, false) => ProbeVerdict::Stands,
            (true, true) => ProbeVerdict::PointerWaits,
            (false, _) if self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (false, _) => ProbeVerdict::Draw,
        }
    }

    /// Whether a probe may run now.
    pub(crate) fn probe_due(&self, now: Instant) -> bool {
        self.next_probe.is_none_or(|at| now >= at)
    }

    /// When a probing loop should wake: for its next service, or sooner when
    /// a limit passes. A service wake already past starts the next one.
    /// `frame_due` is when the match's next frame comes due, if its timer
    /// says (`LocalFramePacer::until_next_frame`): the service moves up to
    /// it, so the frame ticks and draws on time instead of up to a
    /// [`SERVICE_WAKE`] late. One already due moves nothing: the pass that
    /// just ran did not admit it, and waking for it again would spin.
    pub(crate) fn probe_wake(&mut self, now: Instant, frame_due: Option<Instant>) -> Instant {
        let mut service = match self.next_probe {
            Some(at) if at > now => at,
            _ => *self.next_probe.insert(now + SERVICE_WAKE),
        };
        if let Some(due) = frame_due.filter(|due| *due > now && *due < service) {
            service = *self.next_probe.insert(due);
        }
        let Some(last) = self.last_draw else {
            return service;
        };
        let pointer = last
            .limits
            .pointer
            .filter(|_| self.pointer_since_present)
            .map(|limit| last.started + limit);
        [Some(last.picture_due), pointer]
            .into_iter()
            .flatten()
            .filter(|at| *at > now)
            .fold(service, Instant::min)
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::LauncherCheckboxId;

    const LIMITS: DrawLimits = DrawLimits {
        picture: Duration::from_millis(16),
        pointer: Some(Duration::from_millis(64)),
    };

    fn menu(revision: u64, caret: bool, shake: [i32; 2]) -> StillFrame {
        StillFrame::Menu {
            menu: InGameMenuState::Menu,
            revision: Some(revision),
            shake_px: Some(shake),
            tooltip: None,
            caret,
            panel_due: false,
            fonts: 0,
        }
    }

    fn shell(list: (usize, usize, Option<usize>), caret: bool) -> StillFrame {
        StillFrame::Shell {
            page: ScreenPage::LoadSavedGame,
            list,
            rows_revision: 0,
            caret,
            tooltip: None,
            panel_due: false,
            fonts: 0,
        }
    }

    fn battlefield(revision: u64, camera_x: f32, sidebar_view: u64, bubble: bool) -> StillFrame {
        StillFrame::Battlefield {
            revision: Some(revision),
            composite: revision,
            camera: [camera_x, 240.0, 1.0].map(f32::to_bits),
            shake_px: Some([0, 0]),
            tooltip: None,
            sidebar_view,
            messages: 2,
            detail_fps: 15,
            talk_bubble: bubble,
            atlas_growths: 0,
            modules: None,
            panel_due: false,
            fonts: 0,
        }
    }

    #[test]
    fn a_still_menu_is_probed_until_input_arrives() {
        let t = Instant::now();
        let shown = menu(120, false, [0, 0]);
        let mut gate = RedrawGate::default();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(t), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Stands
        );
        gate.note_input();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn a_still_shell_page_stands_and_a_scrolled_list_draws() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let shown = shell((0, 3, Some(0)), false);
        let mut replaced = shown;
        if let StillFrame::Shell { rows_revision, .. } = &mut replaced {
            *rows_revision = 1;
        }
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, false),
            ProbeVerdict::Stands
        );
        for changed in [
            shell((1, 3, Some(0)), false),
            shell((0, 4, Some(0)), false),
            shell((0, 3, Some(1)), false),
            shell((0, 3, Some(0)), true),
            replaced,
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
    }

    #[test]
    fn a_world_change_caret_blink_or_shake_step_draws() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(menu(120, false, [0, 0])), t, LIMITS);
        for changed in [
            menu(121, false, [0, 0]),
            menu(120, true, [0, 0]),
            menu(120, false, [-1, 0]),
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        assert_eq!(
            gate.probe_verdict(None, after_limit, false),
            ProbeVerdict::Draw
        );
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    /// A standing battlefield is probed; a world change, a scroll, a new
    /// sidebar view, a talk bubble running out or new performance figures
    /// draws, and a draw that showed motion (recorded as `None`) keeps
    /// drawing.
    #[test]
    fn a_still_battlefield_draws_on_world_camera_view_or_bubble_changes() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let shown = battlefield(120, 480.0, 7, true);
        let mut new_figures = shown;
        if let StillFrame::Battlefield { panel_due, .. } = &mut new_figures {
            *panel_due = true;
        }
        // A client module's node changed the match GUI.
        let mut module_nodes = shown;
        if let StillFrame::Battlefield { modules, .. } = &mut module_nodes {
            *modules = Some(((1, 1), 0, 0, 0));
        }
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, false),
            ProbeVerdict::Stands
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), t, true),
            ProbeVerdict::DrawWaits
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, true),
            ProbeVerdict::DrawMotion
        );
        for changed in [
            battlefield(121, 480.0, 7, true),
            battlefield(120, 481.0, 7, true),
            battlefield(120, 480.0, 8, true),
            battlefield(120, 480.0, 7, false),
            menu(120, false, [0, 0]),
            new_figures,
            module_nodes,
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    #[test]
    fn switch_cursor_motion_can_draw_before_the_next_menu_frame() {
        let start = Instant::now();
        let limits = page_limits(
            ScreenPage::MainMenu,
            false,
            false,
            None,
            PICTURE_INTERVAL,
            Some(PICTURE_INTERVAL),
        );
        let mut gate = RedrawGate::default();
        gate.record_presented(None, start, limits);
        gate.note_pointer_motion();

        assert_eq!(
            gate.next_pass(start + Duration::from_millis(4)),
            NextPass::Probe
        );
        assert_eq!(gate.next_pass(start + PICTURE_INTERVAL), NextPass::Draw);
        gate.record_presented(None, start, limits);
        assert_eq!(gate.next_pass(start + PICTURE_INTERVAL), NextPass::Probe);
    }

    #[test]
    fn cursor_present_keeps_the_battlefield_deadline() {
        let start = Instant::now();
        let limits = DrawLimits {
            picture: Duration::from_millis(33),
            pointer: Some(Duration::from_millis(16)),
        };
        let shown = battlefield(120, 480.0, 7, true);
        let changed = battlefield(121, 480.0, 8, true);
        let cursor_at = start + Duration::from_millis(20);
        let picture_at = start + limits.picture;
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), start, limits);
        gate.note_pointer_motion();
        assert!(gate.motion_draw_due(cursor_at));
        gate.record_pointer_presented(cursor_at);
        assert_eq!(
            gate.probe_verdict(Some(shown), cursor_at, false),
            ProbeVerdict::Stands
        );
        gate.note_pointer_motion();
        assert!(!gate.motion_draw_due(picture_at));
        assert_eq!(
            gate.probe_verdict(Some(changed), picture_at, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn pointer_only_fallback_keeps_the_picture_limit_and_a_click_bypasses_it() {
        let start = Instant::now();
        let limits = DrawLimits {
            picture: Duration::from_millis(33),
            pointer: Some(Duration::from_millis(16)),
        };
        let cursor_at = start + Duration::from_millis(20);
        let mut gate = RedrawGate::default();
        gate.record_presented(None, start, limits);
        gate.note_pointer_motion();
        assert!(gate.motion_draw_due(cursor_at));
        assert!(gate.hold_failed_pointer_draw(cursor_at));
        assert_eq!(gate.next_pass(cursor_at), NextPass::Probe);
        assert_eq!(gate.next_pass(start + limits.picture), NextPass::Draw);
        gate.note_input();
        assert_eq!(gate.next_pass(cursor_at), NextPass::Draw);
    }

    #[test]
    fn pointer_motion_waits_for_its_limit_unless_the_frame_holds_the_cursor() {
        let t = Instant::now();
        let shown = battlefield(120, 480.0, 7, true);
        let early = t + Duration::from_millis(20);
        let pointer_limit = t + LIMITS.pointer.unwrap();
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(early), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), early, false),
            ProbeVerdict::PointerWaits
        );
        let wake = gate.probe_wake(early, None);
        assert_eq!(wake, early + SERVICE_WAKE);
        assert!(!gate.probe_due(early + Duration::from_millis(1)));
        assert!(gate.probe_due(wake));
        // The last wake before the limit lands on it.
        assert_eq!(
            gate.probe_wake(pointer_limit - Duration::from_millis(4), None),
            pointer_limit
        );
        assert_eq!(gate.next_pass(pointer_limit), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), pointer_limit, false),
            ProbeVerdict::Draw
        );

        gate.note_input();
        assert_eq!(gate.next_pass(early), NextPass::Draw);

        let cursor_in_frame = DrawLimits {
            pointer: None,
            ..LIMITS
        };
        gate.record_presented(Some(shown), t, cursor_in_frame);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn menus_battles_and_loads_have_their_own_limits() {
        let limits = |page, status_step, os_cursor| {
            page_limits(
                page,
                status_step,
                os_cursor,
                Some(48.0),
                PICTURE_INTERVAL,
                None,
            )
        };
        assert_eq!(
            limits(ScreenPage::MainMenu, false, true),
            DrawLimits {
                picture: MENU_INTERVAL,
                pointer: Some(MENU_INTERVAL),
            }
        );
        // A status line's 15 ms steps keep their pace.
        assert_eq!(
            limits(ScreenPage::Skirmish, true, true).picture,
            PICTURE_INTERVAL
        );
        assert_eq!(
            limits(ScreenPage::Battlefield, false, true),
            DrawLimits {
                picture: PICTURE_INTERVAL,
                pointer: Some(Duration::from_millis(64)),
            }
        );
        assert_eq!(
            limits(ScreenPage::Loading, false, true).picture,
            Duration::ZERO
        );
        assert_eq!(limits(ScreenPage::Battlefield, false, false).pointer, None);
        assert_eq!(
            page_limits(
                ScreenPage::Battlefield,
                false,
                true,
                None,
                PICTURE_INTERVAL,
                None
            )
            .pointer,
            Some(FRAME_BUCKET * 2),
            "unlimited speed has no game frame to wait for"
        );
    }

    #[test]
    fn a_still_battlefield_keeps_the_plain_limit_by_default() {
        let profile = RetailOptionsProfile::default();
        let screen = screen_picture_interval(&profile, false, Duration::ZERO, || Some(144_000));
        assert_eq!(screen, PICTURE_INTERVAL);
        let limits = |page| page_limits(page, false, true, Some(48.0), screen, None).picture;
        assert_eq!(limits(ScreenPage::Battlefield), PICTURE_INTERVAL);
        assert_eq!(limits(ScreenPage::MainMenu), MENU_INTERVAL);
    }

    #[test]
    fn a_scrolling_view_draws_every_refresh_while_draws_are_quick() {
        let profile = RetailOptionsProfile::default();
        let refresh = Duration::from_nanos(1_000_000_000_000 / 144_000);
        let scrolling = |draw| screen_picture_interval(&profile, true, draw, || Some(144_000));
        assert_eq!(scrolling(refresh / 2), refresh - refresh / 16);
        assert_eq!(
            scrolling(refresh / 2 + Duration::from_micros(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, true, Duration::ZERO, || None),
            PICTURE_INTERVAL
        );
    }

    #[test]
    fn high_refresh_paces_a_parked_battlefield_with_either_vsync_setting() {
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(LauncherCheckboxId::HighRefreshRateInBattle, true);
        let refresh = Duration::from_millis(10);
        let parked = |profile: &RetailOptionsProfile, draw| {
            screen_picture_interval(profile, false, draw, || Some(100_000))
        };
        assert_eq!(parked(&profile, refresh / 2), refresh - refresh / 16);
        profile.tick_box(LauncherCheckboxId::VSync, false);
        assert_eq!(parked(&profile, refresh / 2), refresh);
        assert_eq!(
            parked(&profile, refresh / 2 + Duration::from_nanos(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, false, Duration::from_millis(18), || Some(30_000)),
            Duration::from_nanos(1_000_000_000 / 30),
        );
    }
}
