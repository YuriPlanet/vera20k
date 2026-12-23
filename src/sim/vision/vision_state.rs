//! State that `vision` owns.

use crate::sim::intern::InternedId;
use crate::sim::vision::fog_objects_state::FrozenBuilding;
use serde::{Deserialize, Serialize};

/// Stable Rust identity for one native FoggedObjectClass allocation.
pub type FoggedObjectId = u64;

/// One shared FoggedObjectClass allocation and its ordered Cell links.
/// The diagnostic source ID never controls the snapshot lifetime.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FoggedObjectFootprintRecord {
    pub id: FoggedObjectId,
    /// VERA's per-house projection of native `CurrentPlayer` fog state.
    pub viewer: InternedId,
    pub source_entity_id: u64,
    /// Occupy-list order, with the anchor already applied and invalid cells
    /// omitted by the caller that owns map bounds.
    pub occupied_cells: Vec<(u16, u16)>,
    #[serde(default)]
    pub drawing: Option<FrozenBuilding>,
}
