//! JSON Lines control of one GPU-free skirmish. A tool module beside the
//! engine: it reads the simulation's own owners and issues its commands
//! through them.

mod command;
mod observe;
pub mod protocol;
mod roster;
mod session;
mod view;

pub use command::{Order, Request};
pub use observe::{BuildOption, Event, Factory, FinishReason, House, Object, Observation};
pub use protocol::Outcome;
pub use crate::skirmish_launch::expanded_roster::{
    CheckedExpandedRoster, ExpandedRosterV1, RosterCountry, RosterDifficulty, SeatController,
    SeatSpec,
};
pub use roster::{load_expanded_roster_file, parse_expanded_roster_json};
pub use session::{
    ComputeMode, DEFAULT_SPATIAL_TILE_SIDE, Session, SessionOptions, parse_spatial_mode,
    parse_spatial_tile, resolve_spatial_options,
};
pub use view::{FrameView, ViewRect};

#[cfg(all(test, tests_play_cli))]
#[path = "tests.rs"]
mod tests;
