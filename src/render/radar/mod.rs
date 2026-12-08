//! The sidebar radar (`RadarClass`): the generated terrain surface and its
//! geometry, the retained object tracker, the client-local event array, the
//! housing animation, the minimap renderer that draws them, and VERA's
//! optional HD radar.

pub mod anim;
pub mod compose;
pub mod current_cell;
pub mod events;
#[cfg(any(test, feature = "test-support"))]
pub use events::saved_radar_fixture;
pub use events::{ClientRadarEvents, SavedRadarEventsError};
pub mod geometry;
pub mod hd;
pub mod helpers;
pub mod interaction;
pub use interaction::{NativeRadarCameraTarget, NativeRadarInputTarget};
pub mod minimap;
pub mod projection;
pub mod terrain;
pub mod terrain_updates;
pub use terrain_updates::RadarTerrainBacklog;
pub mod tracker;
pub mod viewport;
pub mod visibility;
pub mod visibility_cache;
pub use visibility::RadarFacts;
