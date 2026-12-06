//! A match that loads and waits at its first frame for a dashboard's start
//! (`vera-match.start`), so a recording opens with the match's own first frame
//! instead of whatever the clock had reached by the time the page attached.
//!
//! gamemd has no such hold; it is VERA's, and off unless the launch was made
//! for a dashboard (`VERA_TELEMETRY_ADDR`) or says so:
//! `RA2_HOLD_MATCH_START` decides, and `RA2_QUICKPLAY_HOLD` is its older name
//! and still decides (the quickplay shortcut was the first launch that wanted
//! it). `0` starts matches as they load. The hold is a pause
//! (`MatchState::spectate_hold`), not a modal: the match draws its first frame,
//! its menus open, and only a start request or leaving the match clears it.

use std::sync::OnceLock;

/// Whether this launch holds its matches. Decided once: the environment does
/// not change under a running process, and the answer is logged once.
pub(crate) fn requested() -> bool {
    static REQUESTED: OnceLock<bool> = OnceLock::new();
    *REQUESTED.get_or_init(|| {
        let explicit = std::env::var("RA2_HOLD_MATCH_START")
            .ok()
            .or_else(|| std::env::var("RA2_QUICKPLAY_HOLD").ok());
        let requested = decide(explicit.as_deref(), dashboard_launch());
        if requested {
            log::info!(
                "Match hold: a match loads at its first frame and waits for the dashboard's \
                 start (RA2_HOLD_MATCH_START=0 starts it as it loads)"
            );
        }
        requested
    })
}

/// Whether this process was launched for a dashboard. Only a dashboard build
/// has the server that can release the hold, so another build never takes one.
fn dashboard_launch() -> bool {
    #[cfg(feature = "telemetry-dashboard")]
    {
        std::env::var_os(crate::app::telemetry_server::ENV_ADDR).is_some()
    }
    #[cfg(not(feature = "telemetry-dashboard"))]
    {
        false
    }
}

/// The launch's answer: the explicit switch when it is one, else a dashboard
/// launch waits.
fn decide(explicit: Option<&str>, dashboard_launch: bool) -> bool {
    match explicit
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => dashboard_launch,
    }
}

/// Hold `state`'s match at its first frame. A save load continues where it
/// stopped and a netgame runs on other players' clocks, so neither waits.
pub(crate) fn arm(state: &mut crate::app::AppState) {
    if !requested() {
        return;
    }
    if state.match_state.live_network.is_some() {
        return;
    }
    let at_first_frame = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.session().tick() == 0);
    if !at_first_frame {
        return;
    }
    state.match_state.spectate_hold = true;
    log::info!("Match held at its first frame: the dashboard starts it (vera-match.start)");
}

#[cfg(all(test, tests_app))]
mod match_hold_tests {
    use super::decide;

    #[test]
    fn the_launch_says_whether_a_match_waits_for_the_dashboard() {
        assert!(decide(None, true), "a dashboard launch waits by default");
        assert!(!decide(None, false), "a plain launch keeps its own pace");
        assert!(decide(Some("1"), false), "an explicit switch wins");
        assert!(!decide(Some("0"), true), "an explicit 0 does not wait");
        assert!(decide(Some(" YES "), false));
        assert!(!decide(Some("off"), true));
        // An unrecognised value is no switch at all: the launch decides.
        assert!(decide(Some("maybe"), true));
        assert!(!decide(Some("maybe"), false));
    }
}
