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

/// Offline capture and test-service harness state for Westwood Online.
pub(crate) struct WolTestHarnessOwner {
    capture_provider: Option<crate::app::shell_wol::WolProvider>,
    buddies: Vec<String>,
    credentials: Vec<crate::ui::wol_login::WolCredential>,
    guest: WolTestGuest,
}

impl Default for WolTestHarnessOwner {
    fn default() -> Self {
        Self {
            capture_provider: None,
            buddies: test_service_buddies(),
            credentials: Vec::new(),
            guest: WolTestGuest::default(),
        }
    }
}

impl WolTestHarnessOwner {
    pub(crate) fn capture_provider(&self) -> Option<crate::app::shell_wol::WolProvider> {
        self.capture_provider
    }

    pub(crate) fn set_capture_provider(
        &mut self,
        provider: Option<crate::app::shell_wol::WolProvider>,
    ) {
        self.capture_provider = provider;
    }

    pub(crate) fn buddies(&self) -> &[String] {
        &self.buddies
    }

    pub(crate) fn add_buddy(&mut self, name: String) {
        if !self
            .buddies
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&name))
        {
            self.buddies.push(name);
        }
    }

    pub(crate) fn remove_buddy(&mut self, name: &str) {
        self.buddies.retain(|known| known != name);
    }

    pub(crate) fn credentials(&self) -> &[crate::ui::wol_login::WolCredential] {
        &self.credentials
    }

    pub(crate) fn store_credential(&mut self, nickname: String, password: String) {
        test_service::store_credential(&mut self.credentials, nickname, password);
    }

    pub(crate) fn forget_credential(&mut self, slot: u32) {
        self.credentials.retain(|stored| stored.slot != slot);
    }

    pub(crate) fn set_credentials(&mut self, credentials: Vec<crate::ui::wol_login::WolCredential>) {
        self.credentials = credentials;
    }

    pub(crate) fn guest(&self) -> WolTestGuest {
        self.guest
    }

    pub(crate) fn set_guest(&mut self, guest: WolTestGuest) {
        self.guest = guest;
    }
}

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
    let next = [
        crate::app::online_driver::wol::route(state, crate::app::online_driver::wol::WolCall::Poll)
            .deadline,
        live_service::poll(state),
        test_service::poll(state),
    ]
    .into_iter()
    .flatten()
    .min();
    live_service::note_match(&state.frontend);
    next
}
