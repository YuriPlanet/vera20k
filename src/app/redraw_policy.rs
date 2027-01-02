//! Entry-layer policy inputs to [`crate::app::match_runtime::redraw_gate::RedrawGate`].
//!
//! Computes [`StillFrame`] and [`DrawLimits`] from the current screen and live
//! owners so the pure Leaf `RedrawGate` state machine stays free of upward
//! references.

use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::ScreenPage;
use crate::app::match_runtime::frame_pacer::FRAME_BUCKET;
use crate::app::match_runtime::redraw_gate::{
    DrawLimits, MENU_INTERVAL, PICTURE_INTERVAL, PictureClock, StillFrame, screen_picture_cadence,
};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::util::time::Duration;

/// The picture the current pass would draw, when it can stay on screen.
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
    if *frontend.chrome.screen() != GameScreen::InGame {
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
        && *frontend.chrome.screen() == GameScreen::InGame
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
        && !input.tactical_mouse().left_held()
        && !input.tactical_mouse().right_held()
        && !simulation.is_some_and(|sim| {
            presentation
                .effects().screen_shake()
                .decays_at(sim.session().binary_frame())
        });
    if !still {
        return None;
    }
    let revision = simulation.map(|sim| sim.revision());
    let tooltip = presentation
        .tooltips()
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
                    && match_state
                        .menus
                        .saved_game_browser()
                        .is_some_and(|browser| browser.caret_visible()),
                panel_due,
                fonts,
            })
        }
        ScreenPage::Battlefield => {
            let detail = presentation.detail();
            let moving = match_state.paused()
                || !crate::app::input::camera::zoom_settled(&match_state.input)
                || presentation
                    .radar().radar_anim()
                    .is_some_and(|radar| radar.housing_moving())
                || crate::app::radar_movie::has_pending(&match_state.match_presentation)
                || presentation.effects().chrono_screen().active()
                || presentation.radar_coverage().in_motion()
                || presentation.atlases().shroud_buffer().is_some_and(|shroud| shroud.is_fading())
                || presentation.sidebar().power_bar_anim().in_motion()
                || message_needs_draw(platform, match_state, diag)
                || detail.threshold_wraps()
                // Ares' FPS counter line shows each new sample's average.
                || (presentation.toggles().ares_fps_counter()
                    && rules.is_some_and(crate::rules::ruleset::RuleSet::ares))
                || (crate::app::state::use_software_cursor(
                    platform,
                    renderer,
                    shell_art,
                    frontend,
                    match_state,
                    rules,
                    settings,
                ) && input.software_cursor_step_due())
                || crate::app::presentation::super_timers::blink_due(
                    diag,
                    match_state.presentation_view(),
                )
                || match_state.cheat_panel().has_pending_actions()
                || match_state.cheat_panel().is_dragging();
            (!moving).then(|| StillFrame::Battlefield {
                revision,
                composite: presentation.effects().tactical_composite().ticks(),
                camera: [input.camera_x(), input.camera_y(), input.zoom_level()].map(f32::to_bits),
                shake_px,
                tooltip,
                sidebar_view: presentation.sidebar().projection().view_revision(),
                messages: match_state.messages.messages().len(),
                teammate_cursors: if settings.teammate_cursors() {
                    presentation.teammate_cursors().picture_key(clock.wall_ms())
                } else {
                    0
                },
                detail_fps: detail.frame_rate(),
                talk_bubble: presentation.effects().talk_bubble().shown(clock.wall_ms()),
                atlas_growths: presentation.atlases().atlas_growth_published(),
                modules: match_state.ui_modules.as_ref().map(|ui| {
                    crate::app::ui_modules::paint::layers_key(presentation.dialog_ui().gui(), ui)
                }),
                cheat_panel: match_state.cheat_panel().revision(),
                panel_due,
                fonts,
            })
        }
        _ => None,
    }
}

/// A typing message can request a draw when the picture would otherwise
/// stand. Camera changes, unit motion and input keep their usual deadlines.
fn message_needs_draw(
    platform: &PlatformState,
    match_state: &MatchState,
    diag: &DiagnosticsState,
) -> bool {
    let messages = &match_state.messages;
    if messages.messages().is_empty() {
        return false;
    }
    if platform.capture.running() || platform.redraw_gate.auditing() {
        return messages.revealing();
    }
    let frame_ms = crate::app::match_runtime::network_match::game_frame_ms(
        &platform.frame_pacer,
        match_state.live_network.as_ref(),
        &match_state.sim_runtime,
    );
    // Use the same clock as advance_messages, including its wraparound.
    let now = match_state
        .match_diagnostics
        .presentation_now_ms(diag, &match_state.sim_runtime);
    messages
        .list()
        .reveal_due(now as u32, reveal_interval_ms(frame_ms))
}

/// A paint consumes whole 16 ms typing steps and drops any remainder.
/// Round down so a 22 ms network frame still permits a step at 16 ms.
/// An unlimited game has no extra wait.
fn reveal_interval_ms(game_frame_ms: Option<f32>) -> u32 {
    let bucket = FRAME_BUCKET.as_millis() as u32;
    game_frame_ms.unwrap_or_default() as u32 / bucket * bucket
}

/// The picture of a shell page outside a match, when it can stay on screen
/// (issue #4032).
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
            .chrome.first_paint_slide()
            .is_some_and(|wave| !wave.is_complete());
    if sliding
        // Heading and status line repaint on their own timers until the
        // reveal ends; a static that never started cannot repaint.
        || !frontend.chrome.page_title().is_settled()
        || !frontend.chrome.status_line().is_settled()
        // The browser's prompt box runs its own statics, and a software
        // cursor moves without input.
        || browser.prompt.is_some()
        || !platform.hardware_cursor.on_cursor_plane()
        || persistence.pending_load.is_some()
        || frontend.quit_cascade.is_some()
        || match_state.input.tactical_mouse().left_held()
        || match_state.input.tactical_mouse().right_held()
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
            .tooltips()
            .active()
            .map(|tip| (tip.id, tip.x, tip.y)),
        panel_due: renderer.performance_overlay.readings_due(clock.at),
        fonts: crate::render::text_engine::fetched_fonts(),
    })
}

/// The limits the picture just presented sets, plus any VSync early-wake lead
/// for multi-refresh pacing. `status_step` says it showed a new step of a
/// status-line reveal.
pub(crate) fn draw_limits<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    movies: &MoviesPage,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    saved_games: &SavedGamesPage,
    status_step: bool,
) -> (DrawLimits, Duration) {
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
    let (picture_interval, vsync_lead) =
        if page == ScreenPage::Battlefield && !platform.capture.running() {
            screen_picture_cadence(
                settings,
                crate::app::input::camera::scrolling(&match_state.input),
                platform.frame_pacer.draw_work(),
                || platform.window.current_monitor()?.refresh_rate_millihertz(),
            )
        } else {
            (PICTURE_INTERVAL, Duration::ZERO)
        };
    let limits = page_limits(
        page,
        status_step,
        platform.hardware_cursor.on_cursor_plane(),
        crate::app::match_runtime::network_match::game_frame_ms(
            &platform.frame_pacer,
            match_state.live_network.as_ref(),
            &match_state.sim_runtime,
        ),
        picture_interval,
    );
    let lead = if page == ScreenPage::Battlefield {
        vsync_lead
    } else {
        Duration::ZERO
    };
    (limits, lead)
}

fn page_limits(
    page: ScreenPage,
    status_step: bool,
    os_cursor: bool,
    game_frame_ms: Option<f32>,
    picture_interval: Duration,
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
        | ScreenPage::MixMods
        | ScreenPage::GetMods
        | ScreenPage::PlayProfiles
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
    match_state: &MatchState,
    simulation: Option<&crate::sim::world::Simulation>,
    clock: PictureClock,
) -> bool {
    let Some(live) = match_state.live_network.as_ref() else {
        return false;
    };
    match_state.match_presentation.effects().tactical_composite().animated()
        || simulation.is_some_and(|sim| {
            live.recovery_status(clock.wall_ms() as u32, sim.session().binary_frame())
                .is_some()
        })
}

#[cfg(all(test, any(tests_app, tests_app_match_host)))]
mod tests {
    use super::*;

    #[test]
    fn menus_battles_and_loads_have_their_own_limits() {
        let limits = |page, status_step, os_cursor| {
            page_limits(page, status_step, os_cursor, Some(48.0), PICTURE_INTERVAL)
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
            page_limits(ScreenPage::Battlefield, false, true, None, PICTURE_INTERVAL).pointer,
            Some(FRAME_BUCKET * 2),
            "unlimited speed has no game frame to wait for"
        );
    }

    #[test]
    fn a_typing_message_only_wakes_a_still_battlefield_when_due() {
        use crate::app::match_runtime::redraw_gate::{ProbeVerdict, RedrawGate};
        use crate::ui::messages::{MessageList, MessagePost};
        use crate::util::time::Instant;

        let mut messages = MessageList::new(3, 0, 6, 500);
        messages.add_message(
            &MessagePost {
                prefix: None,
                text: "Reinforcements",
                rgb: [1.0; 3],
                timeout_ms: None,
                silent: false,
            },
            0,
            &|text| text.len() as i32 * 10,
        );
        let delay = reveal_interval_ms(Some(32.0));
        assert!(messages.reveal_due(100, delay), "first paint");
        messages.advance_reveal(100);
        assert!(!messages.reveal_due(116, delay));
        assert!(messages.reveal_due(132, delay));
        messages.advance_reveal(132);
        assert_eq!(messages.messages()[0].reveal_count(), 3);
        assert!(messages.reveal_due(148, reveal_interval_ms(Some(22.0))));
        assert!(!messages.reveal_due(148, reveal_interval_ms(Some(96.0))));
        assert_eq!(reveal_interval_ms(None), 0);
        assert_eq!(reveal_interval_ms(Some(8.0)), 0);

        let t = Instant::now();
        let mut gate = RedrawGate::default();
        let picture = |x, now| {
            if messages.reveal_due(now, reveal_interval_ms(Some(96.0))) {
                return None;
            }
            Some(StillFrame::Battlefield {
                revision: Some(1),
                composite: 1,
                camera: [x, 0, 0],
                shake_px: None,
                tooltip: None,
                sidebar_view: 0,
                messages: 1,
                teammate_cursors: 0,
                detail_fps: 15,
                talk_bubble: false,
                atlas_growths: 0,
                modules: None,
                cheat_panel: 0,
                panel_due: false,
                fonts: 0,
            })
        };
        let limits = page_limits(
            ScreenPage::Battlefield,
            false,
            true,
            Some(96.0),
            PICTURE_INTERVAL,
        );
        gate.record_presented(picture(0, 132), t, limits);
        let next = t + PICTURE_INTERVAL;
        assert_eq!(
            gate.probe_verdict(picture(0, 148), next, false),
            ProbeVerdict::Stands
        );
        assert_eq!(
            gate.probe_verdict(picture(1, 148), next, false),
            ProbeVerdict::Draw
        );
        assert_eq!(
            gate.probe_verdict(picture(0, 148), next, true),
            ProbeVerdict::DrawMotion
        );

        assert_eq!(
            gate.probe_verdict(picture(0, 228), t + Duration::from_millis(96), false),
            ProbeVerdict::Draw
        );

        messages.advance_reveal(1_000);
        assert!(!messages.reveal_due(1_100, delay), "finished message");
    }
}
