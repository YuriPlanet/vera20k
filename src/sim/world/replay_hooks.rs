//! Cohesive replay and harness configuration hooks on `Simulation`.

use crate::sim::anim_class::{effect_anims_presented, present_effect_anims};
use crate::sim::movement::path_batch::{batch_path_searches, path_batch_stats};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::install_fixture_path_grid;
use crate::sim::world::{Simulation, batch_target_scans, restore_replay_startup};

impl Simulation {
    pub(crate) fn bind_checkpoint_drivers(
        &mut self,
        fresh: &Self,
    ) -> Result<(), crate::util::save_codec::Error> {
        self.commander_driver = fresh.commander_driver;
        self.team_driver = fresh.team_driver;
        self.wake_teams()
    }

    /// Whether this simulation has the normal App's batched paths, target
    /// scans, presentation effect anims, and separate turn streams enabled.
    pub fn replay_presentation_enabled(&self) -> bool {
        path_batch_stats(self.path_batch.as_ref()).is_some()
            && self.target_scans_batched()
            && effect_anims_presented(&self.effect_anims)
            && self.turn_streams_separate()
    }

    /// Install an authored replay's recorded startup session and RNG cursors.
    pub fn restore_replay_startup_state(
        &mut self,
        admitted: ScenarioSession,
        scenario_rng: SimRng,
        main_rng: SimRng,
        mapgen_rng: SimRng,
    ) -> Result<(), String> {
        restore_replay_startup(
            &mut self.session,
            &mut self.scenario_rng,
            &mut self.main_rng,
            &mut self.mapgen_rng,
            &self.houses,
            admitted,
            scenario_rng,
            main_rng,
            mapgen_rng,
        )
    }

    /// Configure an authored replay world with the normal match batching,
    /// presentation effect anims, separate turn streams, and idle sleep mode.
    pub fn prepare_authored_replay_world(&mut self) {
        batch_path_searches(&mut self.path_batch);
        batch_target_scans(&mut self.scan_batch);
        present_effect_anims(&mut self.effect_anims);
        self.separate_turn_streams(true);
        self.sleep_idle_objects_in_match();
    }

    /// Whether paths, target scans, idle objects, effect anims and turn
    /// streams work as an ordinary match on screen has them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn match_batching_for_test(&self) -> [bool; 5] {
        [
            path_batch_stats(self.path_batch.as_ref()).is_some(),
            self.target_scans_batched(),
            self.idle_sleep.on,
            effect_anims_presented(&self.effect_anims),
            self.turn_streams_separate(),
        ]
    }

    /// Enable batched path searches and target scans for evidence harnesses.
    #[cfg(any(test, feature = "test-support"))]
    pub fn enable_batched_queries_for_test(&mut self) {
        batch_path_searches(&mut self.path_batch);
        batch_target_scans(&mut self.scan_batch);
    }

    /// Install a fixture path grid on the simulation map before replay runs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_fixture_path_grid_for_test(&mut self, path_grid: Option<&PathGrid>) {
        install_fixture_path_grid(&mut self.map.path_grid, path_grid);
    }
}
