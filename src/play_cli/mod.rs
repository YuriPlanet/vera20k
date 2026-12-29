//! JSON Lines control of one GPU-free skirmish. A tool module beside the
//! engine: it reads the simulation's own owners and issues its commands
//! through them.

mod command;
mod observe;
pub mod protocol;
mod session;
mod view;

pub use command::{Order, Request};
pub use observe::{BuildOption, Event, Factory, FinishReason, House, Object, Observation};
pub use protocol::Outcome;
pub use session::{Session, SessionOptions};
pub use view::{FrameView, ViewRect};

#[cfg(all(test, tests_play_cli))]
#[path = "tests.rs"]
mod tests;
