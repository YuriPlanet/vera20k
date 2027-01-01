//! Closing the game says goodbye on the network first.
//!
//! A window close or Quit leaves the online lobby, the relay and any LAN room
//! or match through the same owners Back and Quit use, then exits once they
//! finish or after `GOODBYE_WAIT`. An online match still running or on its
//! score screen finishes with the player's result, as the shell return's
//! does. One that has not begun ends for this player at once, and for the
//! others too unless they have begun it (`lan_service::leave_closed_start`),
//! on macOS also when the system quits the game (`App::exiting`).
//! Without this the others learn of the exit only from timeouts: the
//! relay's 10-minute silence limit, the lobby's session expiry or the LAN
//! lease. VERA product behavior; gamemd closes its WOL and LAN sessions on
//! exit through its own teardown.

use std::time::Duration;

use winit::event_loop::{ActiveEventLoop, ControlFlow};

use super::{App, AppState, Instant};
use crate::app::match_runtime::session::WayBack;

/// Long enough for a logout and relay departure round trip; short enough that
/// a closed window never seems stuck.
const GOODBYE_WAIT: Duration = Duration::from_secs(3);

/// How long a closing game waits for its relay to take the word that its
/// player leaves for now. Without it the match misses them half a minute later.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
const LEAVING_WAIT: Duration = Duration::from_secs(1);

impl App {
    /// Start the network goodbyes. False when nothing needs waiting for and
    /// the caller should exit now; otherwise the window is hidden and
    /// `poll_network_goodbye` exits later.
    pub(super) fn begin_network_goodbye(state: &mut AppState) -> bool {
        if state.exit.saying_goodbye() {
            return true;
        }
        // Before the goodbye's `finish`, which may go unanswered.
        crate::util::match_exit::leaving(crate::util::match_exit::Ended::Closed);
        // A closed window leaves a match for now wherever Quit does, and so
        // does one that closes on the way back to it.
        if !state.device_loss.is_lost() {
            #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
            if Self::leaves_for_now(&state.match_state) {
                Self::leave_screen(&mut state.platform, &mut state.audio);
                // The worker hands the match's orders back to the live transport.
                crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
                tell_leaving_for_now(&mut state.match_state);
            }
            if Self::leaves_for_now(&state.match_state) || loading_the_way_back(&state.match_state)
            {
                Self::keep_place(&mut state.external_launch, &mut state.match_state.session);
            }
        }
        // Before the visit retires, which would drop the route of a match
        // that still loads without a word.
        crate::app::lan_service::leave_closed_start(
            state.device_loss.is_lost(),
            state.match_state.lan_service.as_mut(),
            state.match_state.live_network.as_mut(),
            &state.match_state.session,
        );
        // External launches report and leave through docs/en/spawn.md's path.
        // For a live spawned online match, closing the window finishes the match
        // (and returns relay transport) before exit so the lobby never leaves
        // `session.match_id` dangling; GPU device loss exits immediately so the
        // player can still reconnect.
        if state.external_launch.is_external() {
            if state.device_loss.is_lost()
                || !crate::app::shell_wol::spawned_visit(state.frontend.wol.as_ref())
            {
                return false;
            }
            if state.match_state.live_network.is_some() {
                crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
                if let Some(report) = crate::app::lan_service::return_transport(
                    &state.match_state.sim_runtime,
                    &mut state.match_state.live_network,
                    &mut state.match_state.network_quality,
                    &mut state.match_state.session,
                    &mut state.match_state.lan_service,
                ) {
                    crate::app::shell_wol::keep_network_report(
                        state.frontend.wol.as_mut(),
                        &report,
                    );
                }
            }
            Self::record_match_result(
                &mut state.external_launch,
                &state.match_state,
                crate::app::external_launch::ExternalMatchResult::Quit,
            );
            crate::app::shell_wol::end_spawned_match(state.frontend.wol.as_mut());
            if !crate::app::shell_wol_driver::online_cleanup_pending(&state.frontend, &state.match_state) {
                return false;
            }
            Self::leave_screen(&mut state.platform, &mut state.audio);
            state.exit.begin_goodbye(Instant::now() + GOODBYE_WAIT);
            return true;
        }
        say_goodbye(state);
        if !crate::app::shell_wol_driver::online_cleanup_pending(&state.frontend, &state.match_state) {
            return false;
        }
        Self::leave_screen(&mut state.platform, &mut state.audio);
        state.exit.begin_goodbye(Instant::now() + GOODBYE_WAIT);
        true
    }

    /// Take the closing game off the screen: silence it, free the pointer
    /// and hide the window.
    pub(super) fn leave_screen(
        platform: &mut crate::app::PlatformState,
        audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    ) {
        audio.stop_theme();
        if let Some(sfx) = audio.sfx_player.as_mut() {
            sfx.stop_all();
        }
        // Window events stop now, so the focus loss that frees the cursor
        // lock never arrives.
        platform.release_cursor_confinement();
        platform.window.set_visible(false);
    }

    /// While goodbyes are pending, service only them; exit when they finish
    /// or the wait runs out. False when no goodbye is in progress.
    pub(super) fn poll_network_goodbye(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
        let Some(deadline) = state.exit.goodbye_deadline() else {
            return false;
        };
        let next = crate::app::shell_wol_driver::poll(state);
        let now = Instant::now();
        if crate::app::shell_wol_driver::online_cleanup_pending(&state.frontend, &state.match_state)
            && now < deadline
        {
            let wake = next
                .unwrap_or_else(|| now + Duration::from_millis(16))
                .min(deadline);
            event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        } else {
            event_loop.exit();
        }
        true
    }
}

/// The window closes on a match its player can come back to. The others hear
/// so at once, as after Quit, and the computer plays on without a gap.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn tell_leaving_for_now(match_state: &mut crate::app::match_runtime::state::MatchState) {
    use crate::app::match_runtime::frame_pacer::{wall_clock_bucket, wall_clock_ms};
    use crate::app::match_runtime::network_match::exit_awaits_unreachable_relay;

    // One who had quit already has said so.
    if match_state.session.way_back() == WayBack::Offered
        && (!App::leaves_for_now(match_state) || !App::queue_local_exit(match_state, true))
    {
        return;
    }
    let frame = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.session().binary_frame());
    let deadline = Instant::now() + LEAVING_WAIT;
    while Instant::now() < deadline
        && match_state.live_network.as_ref().is_some_and(|live| {
            !live.exit_delivered()
                && !exit_awaits_unreachable_relay(live, wall_clock_ms() as u32, frame)
        })
    {
        crate::app::lan_service::service_transport(
            true,
            match_state.lan_service.as_mut(),
            match_state.live_network.as_mut(),
            &mut match_state.sim_runtime,
            wall_clock_bucket(),
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether the game still loads the match that its player comes back to.
fn loading_the_way_back(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    match_state.session.way_back() == WayBack::Offered
        && match_state.live_network.is_none()
        && crate::app::lan_service::online_restore(match_state.lan_service.as_ref())
}

/// Leave whatever network visit is open. An online match first returns its
/// transport to the visit, which sends the relay departure; a LAN match
/// sends its departure through the match transport and flushes it.
fn say_goodbye(state: &mut AppState) {
    // The worker hands Queue_AI back to the live transport. Give that frame
    // its ordinary exchange pass before the goodbye takes the transport.
    if state.match_state.live_network.is_some() && !state.device_loss.is_lost() {
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
    }
    let online =
        state.match_state.session_mode() == crate::app::match_runtime::session::SessionMode::Wol;
    if online && state.match_state.live_network.is_some() {
        if let Some(report) = crate::app::lan_service::return_transport(
            &state.match_state.sim_runtime,
            &mut state.match_state.live_network,
            &mut state.match_state.network_quality,
            &mut state.match_state.session,
            &mut state.match_state.lan_service,
        ) {
            crate::app::shell_wol::keep_network_report(state.frontend.wol.as_mut(), &report);
        }
    }
    crate::app::shell_wol_driver::retire_visit_for_exit(
        &mut state.frontend,
        &mut state.external_launch,
        &state.platform.window,
        &mut state.match_state,
    );
    if state.match_state.lan_service.is_some() {
        let fallback_name = state
            .frontend
            .multiplayer_shell_runtime
            .local_participant()
            .name;
        crate::app::lan_service::close(
            &mut state.match_state.lan_service,
            state.match_state.live_network.as_mut(),
            &state.match_state.session,
            &fallback_name,
        );
    }
    if let Some(live) = state.match_state.live_network.take() {
        live.into_transport()
            .service_before_close(crate::app::match_runtime::frame_pacer::wall_clock_bucket);
    }
}
