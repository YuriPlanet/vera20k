//! The drivers the crates above `vera20k-sim` plug into a match.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::commander_bridge::CommanderTickFn;
use crate::sim::ext_state::ExtDriverVTable;
use crate::sim::intern::InternedId;
use crate::sim::teams::{SavedTeams, TeamDefinitions, TeamRoster};
use crate::sim::world::{FrameEffects, Simulation};

/// The team scripts, as the world reaches them: the roster they keep the live
/// teams in, and the passes that run every team, form a house's new teams and
/// bring a trigger's reinforcements. A world without them keeps its team
/// definitions and a save's teams ([`crate::sim::teams::DormantTeams`]) and
/// runs no team.
pub struct TeamDriver {
    /// The scripts' roster over these definitions and a save's live teams.
    /// Fails when the saved teams do not restore.
    pub roster: fn(
        TeamDefinitions,
        Option<&SavedTeams>,
    ) -> Result<Box<dyn TeamRoster>, crate::util::save_codec::Error>,
    /// Every live team's update for the frame.
    pub team_pass:
        fn(&mut Simulation, &RuleSet, Option<&OverlayTypeRegistry>, &mut FrameEffects<'_>),
    /// One house's team creation for the frame.
    pub team_creation: fn(&mut Simulation, &RuleSet, InternedId, &mut FrameEffects<'_>),
    /// A trigger's reinforcement team of this type at this waypoint: whether
    /// the action succeeded, and the cell its recent event names.
    pub reinforcements: TeamReinforcementFn,
    /// The same by chronoshift.
    pub chrono_reinforcements: TeamReinforcementFn,
    /// Phobos action 901: dropship `ship`'s loadout carried by a team of
    /// this type, under `owner_override`'s House when given, with the cargo
    /// kept for the next delivery when `persistent`. Whether it arrived.
    pub dropship_transport: DropshipTransportFn,
    /// VERA `DropshipDelivery=Chrono`: these units of this House warp in
    /// around this cell, outside any team. Whether any arrived.
    pub chrono_arrival: ChronoArrivalFn,
}

/// A loadout's chrono arrival ([`TeamDriver::chrono_arrival`]).
pub type ChronoArrivalFn = fn(
    &mut Simulation,
    InternedId,
    &[crate::sim::dropship_loadout::LoadoutType],
    (i16, i16),
    &RuleSet,
    Option<&OverlayTypeRegistry>,
    &mut FrameEffects<'_>,
) -> bool;

/// Phobos action 901's entry ([`TeamDriver::dropship_transport`]).
pub type DropshipTransportFn = fn(
    &mut Simulation,
    InternedId,
    i32,
    bool,
    Option<i32>,
    &RuleSet,
    Option<&OverlayTypeRegistry>,
    &mut FrameEffects<'_>,
) -> bool;

/// A trigger's reinforcement entry ([`TeamDriver::reinforcements`]).
pub type TeamReinforcementFn = fn(
    &mut Simulation,
    InternedId,
    i32,
    &RuleSet,
    Option<&OverlayTypeRegistry>,
    &mut FrameEffects<'_>,
) -> (bool, Option<(i16, i16)>);

/// The drivers of the crates above `vera20k-sim` that run a match: VERA AI's
/// commander think (`vera20k-sim-commander`), the simulation module host
/// (`vera20k-sim-ext`) and the team scripts (`vera20k-sim-teams`). A world
/// without them runs its VERA AI commanders idle, cannot restore saved
/// modules and runs no team.
///
/// `vera20k_core::sim_drivers()` gives them all. Every way a match starts or
/// loads passes them on: the headless scenario loader, the client's
/// `SimHost::install`, and [`StagedPlayerSave::load`], which takes them so
/// the restore can re-create the save's modules. Only tests that do not step
/// commanders, modules or team scripts use `SimDrivers::NONE` (debug/test
/// builds above `vera20k-sim` stop loudly if any commander or team work runs
/// without drivers).
///
/// [`StagedPlayerSave::load`]: crate::sim::snapshot::player_restore::StagedPlayerSave::load
#[derive(Clone, Copy)]
pub struct SimDrivers {
    /// VERA AI's commander think.
    pub commander: Option<CommanderTickFn>,
    /// The simulation module host.
    pub ext: Option<&'static ExtDriverVTable>,
    /// The team scripts.
    pub teams: Option<&'static TeamDriver>,
}

impl SimDrivers {
    /// No drivers, for tests that do not run VERA AI commanders, simulation
    /// modules or team scripts.
    #[cfg(any(test, feature = "test-support"))]
    pub const NONE: Self = Self {
        commander: None,
        ext: None,
        teams: None,
    };
}
