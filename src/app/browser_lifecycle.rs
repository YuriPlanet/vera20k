//! Wasm host notifications at the existing scenario and application boundaries.
//! These are browser product semantics, not additional native gameplay rules.

use serde_json::json;
use winit::event_loop::{ActiveEventLoop, ControlFlow};

use super::external_launch::{ExternalLaunch, ExternalMatchResult};
use super::spawn_launch::ExternalLaunchReport;
use super::{App, AppState, Instant};

fn browser_local_house<'a>(sim: Option<&'a crate::sim::world::Simulation>) -> Option<&'a str> {
    sim.and_then(|sim| {
        sim.session()
            .current_house()
            .map(|owner| sim.house_display_name(owner))
    })
}

impl App {
    /// Snapshot before the existing teardown clears clocks, map identity and
    /// network membership. Reading the score snapshot spends no Scenario RNG.
    pub(super) fn browser_match_ended(
        external_launch: &ExternalLaunch,
        match_state: &crate::app::match_runtime::state::MatchState,
        fallback: ExternalMatchResult,
    ) {
        if !crate::web::match_running() {
            return;
        }
        let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
        let outcome = sim.and_then(|sim| {
            match_state
                .local_player_owner()
                .and_then(|owner| sim.interner().get(owner))
                .and_then(|owner| sim.ready_outcome_for_owner(owner))
        });
        let result = external_launch
            .result()
            .or_else(|| {
                outcome.map(|outcome| match outcome.kind {
                    crate::sim::house_state::HouseOutcomeKind::Victory => ExternalMatchResult::Won,
                    crate::sim::house_state::HouseOutcomeKind::Defeat => ExternalMatchResult::Lost,
                })
            })
            .unwrap_or(fallback);
        let mut report = if external_launch.is_external() {
            Self::external_launch_report(
                Some(external_launch),
                Some(&match_state.network_quality),
                None,
                None,
            )
        } else {
            let mut report = ExternalLaunchReport::new(Some(result), None, None);
            report.network_quality = match_state.network_quality.report();
            report
        };
        if !external_launch.is_external() {
            report.frames = sim.map_or(0, |sim| sim.session().binary_frame());
            report.duration_seconds = f64::from(
                match_state
                    .scenario_elapsed_clock
                    .elapsed_seconds(crate::app::match_runtime::frame_pacer::wall_clock_ms()),
            );
        }
        let mut report = serde_json::to_value(report).expect("launch report serializes");
        report["map"] =
            serde_json::to_value(&match_state.map_meta.source()).expect("map source serializes");
        report["map_name"] = json!(match_state.map_meta.basic().name);
        report["local_house"] = json!(browser_local_house(sim));
        report["seed"] = json!(sim.map(|sim| sim.session().seed().to_string()));
        // Null means the native score owner did not finalize a score (e.g.
        // abort/co-op); never fabricate a winner bonus for those paths.
        report["scores"] =
            json!(
                sim.and_then(|sim| sim.terminal_score_snapshot().map(|snapshot| {
                    snapshot.rows.iter().map(|row| json!({
                "house": sim.house_display_name(row.owner),
                "country": row.country.map(|country| sim.interner().resolve(country)),
                "survived": row.survived,
                "kills": row.kills, "losses": row.losses, "built": row.built,
                "raw_score": row.raw_score, "score": row.score,
            })).collect::<Vec<_>>()
                }))
            );
        crate::web::match_ended(report);
    }

    /// Stop accepting game input while the established online cleanup owners
    /// finish. Only then deliver the report and immediately exit winit.
    pub(super) fn poll_browser_exit(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
        if !state.exit.browser_exit_pending() {
            return false;
        }
        let deadline = crate::app::shell_wol_driver::poll(state);
        if crate::app::shell_wol_driver::online_cleanup_pending(&state.frontend, &state.match_state)
            || state.match_state.lan_service.is_some()
        {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                deadline.unwrap_or_else(|| Instant::now() + std::time::Duration::from_millis(16)),
            ));
            return true;
        }
        let report = Self::external_launch_report(
            Some(&state.external_launch),
            Some(&state.match_state.network_quality),
            None,
            None,
        );
        crate::web::spawn_finished(&report.json());
        event_loop.exit();
        true
    }

    /// App::exiting is shared by Quit, the missing-assets card and startup
    /// failures. Drop browser resources before reporting engine-exited.
    pub(super) fn browser_exiting(&mut self) {
        let error = self
            .startup_failure
            .as_deref()
            .or_else(|| {
                self.state.as_ref().and_then(|state| {
                    state
                        .external_launch
                        .error()
                        .or(state.frontend.main_menu.shell_error())
                })
            })
            .map(str::to_owned);
        crate::web::request_exit(error.as_deref());
        if let Some(state) = self.state.as_mut() {
            Self::browser_match_ended(
                &state.external_launch,
                &state.match_state,
                ExternalMatchResult::Quit,
            );
            // A direct window/error exit may bypass external-launch cleanup.
            // Deliver any retained report before the terminal notification.
            if state.external_launch.is_external() {
                let report = Self::external_launch_report(
                    Some(&state.external_launch),
                    Some(&state.match_state.network_quality),
                    error.as_deref(),
                    None,
                );
                crate::web::spawn_finished(&report.json());
            }
            state.audio.stop_theme();
            if let Some(sfx) = state.audio.sfx_player.as_mut() {
                sfx.stop_all();
            }
            state.platform.release_cursor_confinement();
            state.platform.window.set_cursor_visible(true);
        }
        self.pending_initialization = None;
        let started = self.state.take().is_some();
        crate::web::engine_exited();
        // The host's existing "Exited" status follows a started engine only;
        // a failed startup keeps its "Startup failed" status on the page.
        if started {
            crate::web::status("Exited");
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::browser_local_house;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn browser_local_house_uses_the_stored_name_for_repeated_houses() {
        let mut sim = Simulation::with_seed(37);
        let first = sim.intern("GDI");
        let duplicate = sim.intern("\0HOUSE:1:GDI");
        sim.houses_mut_for_test()
            .register(HouseState::new(first, 0, None, true, 1000, 10));
        let mut second = HouseState::new(duplicate, 0, None, false, 1000, 10);
        second.initialize_scenario_name("GDI");
        sim.houses_mut_for_test().register(second);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(duplicate));

        assert_eq!(sim.interner().resolve(duplicate), "\0HOUSE:1:GDI");
        assert_eq!(browser_local_house(Some(&sim)), Some("GDI"));
    }
}
