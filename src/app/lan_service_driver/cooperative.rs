//! Frame-loop driver for the LAN Cooperative result dialog BC6 (`Layer::Entry`).

use crate::app::AppState;
use crate::app::lan_service::{self, LanService, service_transport};

/// One service pass while the round is open; false outside it.
pub(super) fn poll(state: &mut AppState, now: u32) -> bool {
    if state.match_state.live_network.is_some()
        || state.match_state.session.cooperative_round().is_none()
    {
        return false;
    }
    crate::app::online_driver::coop_poll_start_deadline(state, now);
    if state.match_state.session.cooperative_round().is_none() {
        return false;
    }
    loop {
        let Some(incoming) = state
            .match_state
            .lan_service
            .as_mut()
            .and_then(LanService::pop_global_received)
        else {
            break;
        };
        let decoded = lan_service::cooperative::decode_packet(
            state.match_state.lan_service.as_ref(),
            &state.match_state.session,
            &incoming,
            now,
        );
        match decoded {
            Ok(Some(event)) => {
                if let Err(error) = crate::app::online_driver::coop_service_event(state, event) {
                    log::debug!("Ignored co-op round packet: {error:#}");
                }
            }
            Ok(None) => {}
            Err(error) => log::debug!("Ignored co-op round packet: {error:#}"),
        }
        service_transport(
            state.platform.focus.window_hidden(),
            state.match_state.lan_service.as_mut(),
            state.match_state.live_network.as_mut(),
            &mut state.match_state.sim_runtime,
            now,
        );
        // Go or Quit closed the round: later packets (the next mission's
        // loading) belong to the ordinary service.
        if state.match_state.session.cooperative_round().is_none() {
            return false;
        }
    }
    super::drain_match_requests(state);
    true
}
