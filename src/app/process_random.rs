//! The process's random sources outside the simulation: the Main cell the
//! interface draws from, the seed the process started with, and the UI
//! thread's CRT stream.

use crate::sim::rng::MainRng;
use crate::util::legacy_crt_rng::LegacyCrtRng;

/// The process's random sources outside a running simulation.
pub(crate) struct ProcessRandom {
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
    pub(crate) fn new(startup_seed: u32) -> Self {
        Self {
            main: MainRng::new(u64::from(startup_seed)),
            startup_seed,
            crt: LegacyCrtRng::default(),
        }
    }

    /// The process Main cell (`state::process_main_draws`). Its draws and a
    /// fresh install's cursor go through the cell itself.
    pub(crate) fn main(&self) -> &MainRng {
        &self.main
    }

    /// The process start `g_RngSeed` (`0xA8ED94`).
    pub(crate) fn startup_seed(&self) -> u32 {
        self.startup_seed
    }

    /// The UI thread's CRT stream, which LAN host setup reseeds and the
    /// saved-seed dialog draws file names from.
    pub(crate) fn crt_mut(&mut self) -> &mut LegacyCrtRng {
        &mut self.crt
    }
}
