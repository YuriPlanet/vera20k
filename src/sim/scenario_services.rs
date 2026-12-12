//! Out-of-frame scenario service inputs shared between simulation playback and app runtime.

use serde::{Deserialize, Serialize};

use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::superweapon::chrono_screen::step_chrono_screen;
use crate::sim::world::Simulation;

/// App service inputs which change scenario state between ordinary frames.
/// These replay the existing native owners; wall time and media stay outside sim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioServiceInput {
    /// Radar pause action acquires an untimed scenario pause credit.
    Pause,
    /// Radar resume action releases its scenario pause credit.
    Resume,
    /// Main tick observes that the system-clock timed pause has elapsed.
    ExpireTimedPause,
    /// Main tick advances the chrono screen fade outside an ordinary world frame.
    StepChronoScreen,
}

impl ScenarioServiceInput {
    pub fn apply(self, sim: &mut Simulation) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
        match self {
            Self::Pause => ScenarioPauseInput::Pause.apply(sim).into(),
            Self::Resume => ScenarioPauseInput::Resume.apply(sim).into(),
            Self::ExpireTimedPause => ScenarioPauseInput::ExpireTimedPause.apply(sim).into(),
            Self::StepChronoScreen => {
                // These write the world outside a frame step.
                sim.note_revision();
                step_chrono_screen(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                )
            }
        }
    }
}

/// The three [`ScenarioServiceInput`]s that change only the scenario pause
/// owner; [`Self::apply`] returns its typed change. Each records as the
/// [`ScenarioServiceInput`] of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioPauseInput {
    Pause,
    Resume,
    ExpireTimedPause,
}

impl ScenarioPauseInput {
    pub fn apply(self, sim: &mut Simulation) -> ScenarioPauseChange {
        // These write the world outside a frame step.
        sim.note_revision();
        match self {
            Self::Pause => sim.session.pause_scenario(0),
            Self::Resume => sim.session.resume_scenario(),
            Self::ExpireTimedPause => sim.session.expire_scenario_pause(),
        }
    }
}

impl From<ScenarioPauseInput> for ScenarioServiceInput {
    fn from(input: ScenarioPauseInput) -> Self {
        match input {
            ScenarioPauseInput::Pause => Self::Pause,
            ScenarioPauseInput::Resume => Self::Resume,
            ScenarioPauseInput::ExpireTimedPause => Self::ExpireTimedPause,
        }
    }
}
