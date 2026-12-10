//! The process's random sources outside the simulation: the Main cell the
//! interface draws from, the seed the process started with, and the UI
//! thread's CRT stream.

use crate::sim::rng::MainRng;
use crate::util::legacy_crt_rng::LegacyCrtRng;

/// The process's random sources outside a running simulation.
pub struct ProcessRandom {
    /// Retained process Main cell. A successful fresh install moves its
    /// loading-advanced cursor here and binds the simulation to the same cell.
    /// Audio, Theme and RMG continue that cursor behind the shell; the setup
    /// seed before the first scenario comes from shell Scenario.
    main: MainRng,
    /// The process start `g_RngSeed` (`0xA8ED94`) before any match reseeds
    /// it; WOL hosts publish the resident seed (C2 draws none).
    startup_seed: u32,
    /// UI-thread CRT state shared by storage dialogs, preserved across routes.
    /// Native tactical sparkle/network consumption is still an integration gap;
    /// do not infer exact post-game filenames from this initial state.
    crt: LegacyCrtRng,
}

impl ProcessRandom {
    /// The sources at process start: Main seeded from the start seed, and
    /// the CRT stream in its initial state.
    pub fn new(startup_seed: u32) -> Self {
        Self {
            main: MainRng::new(u64::from(startup_seed)),
            startup_seed,
            crt: LegacyCrtRng::default(),
        }
    }

    /// The process Main cell (`state::process_main_draws`). Its draws and a
    /// fresh install's cursor go through the cell itself.
    pub fn main(&self) -> &MainRng {
        &self.main
    }

    /// The process start `g_RngSeed` (`0xA8ED94`).
    pub fn startup_seed(&self) -> u32 {
        self.startup_seed
    }

    /// The UI thread's CRT stream, which LAN host setup reseeds and the
    /// saved-seed dialog draws file names from.
    pub fn crt_mut(&mut self) -> &mut LegacyCrtRng {
        &mut self.crt
    }
}

/// The app's Main886B88 draws: voices, the theme and the other interface
/// draws. The app keeps its own process cell; a fresh install moves the
/// bootstrap cursor into it and the scenario's simulation continues from
/// there in a cell of its own (`Simulation::install_fresh_process_main`), so
/// the two threads share no RNG (docs/en/sim-thread.md).
pub fn process_main_draws(frontend: &MainRng) -> crate::sim::rng::MainRngDraws {
    frontend.draws()
}

#[cfg(all(test, tests_app_leaf))]
mod main_draw_tests {
    use super::process_main_draws;
    use crate::sim::{
        rng::{MainRng, SimRng},
        world::Simulation,
    };

    #[test]
    fn an_installed_scenario_draws_its_own_main_from_the_installed_cursor() {
        let frontend = MainRng::new(31);
        let retained = frontend.draws();
        let mut installed = Simulation::with_seed(42);
        let scenario = installed.rng_state().scenario;
        let mut reference = SimRng::new(42);
        for _ in 0..7 {
            assert_eq!(
                installed.main_rng_mut_for_test().next_u32(),
                reference.next_u32()
            );
        }
        installed.install_fresh_process_main(&frontend);
        // The app's cell takes the bootstrap cursor ...
        assert_eq!(frontend.logical_state(), reference.logical_state());
        // ... and so does the simulation's, but they draw apart.
        assert_eq!(installed.rng_state().main, reference.logical_state());
        let mut world = reference.clone();
        assert_eq!(
            process_main_draws(&frontend).ranged(0, 4),
            reference.next_range_i32_inclusive(0, 4)
        );
        assert_eq!(
            installed.main_rng_mut_for_test().next_u32(),
            world.next_u32()
        );
        assert_eq!(retained.next_u32(), reference.next_u32());
        assert_eq!(installed.rng_state().main, world.logical_state());
        assert_eq!(installed.rng_state().scenario, scenario);
    }

    #[test]
    fn a_loaded_save_does_not_overwrite_the_app_main_cell() {
        let frontend = MainRng::new(31);
        let before = frontend.logical_state();
        let mut loaded = Simulation::with_seed(99);
        loaded.main_rng_mut_for_test().next_u32();
        let saved = loaded.rng_state().main;
        assert_ne!(saved, before);
        assert_eq!(frontend.logical_state(), before);
        assert_eq!(loaded.rng_state().main, saved);
    }
}
