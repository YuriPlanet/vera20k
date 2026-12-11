//! Entry-layer driver for Westwood Online (`Layer::Entry`): coordinates the
//! WOL page timers, live HTTPS/relay service, and offline capture stand-in
//! service across `AppState`, `FrontendState`, and `MatchState`.

pub(crate) mod live_service;
pub(crate) mod test_service;

use crate::app::AppState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::util::time::Instant;

pub(crate) use live_service::leave_visit;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) use live_service::retire_visit_for_exit;
pub(crate) use live_service::match_start::begin_spawned_match;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use live_service::match_start::discard_spawned_visit;
pub(crate) use test_service::{
    WolTestGuest, default_buddies as test_service_buddies,
    matchbot_options as test_service_matchbot_options,
};

/// Both existing cleanup owners must finish before another online admission.
/// HTTP logout may complete while the same socket still retries its explicit
/// relay departure; this observation owns no retry or membership state.
pub(crate) fn online_cleanup_pending(frontend: &FrontendState, match_state: &MatchState) -> bool {
    let spawned_exiting = frontend
        .wol
        .as_ref()
        .and_then(|visit| visit.spawned())
        .is_some_and(|spawned| spawned.exiting());
    spawned_exiting
        || frontend.online_cleanup.pending()
        || crate::app::lan_service::online_retirement_pending(match_state.lan_service.as_ref())
}

/// The wait box's reveal timer, login drop list's scroll repeats, and the
/// online / offline WOL service pumps; the caller schedules the earliest
/// deadline with the other shell timers.
pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    [
        crate::app::shell_wol::poll_ui(state),
        live_service::poll(state),
        test_service::poll(state),
    ]
    .into_iter()
    .flatten()
    .min()
}
