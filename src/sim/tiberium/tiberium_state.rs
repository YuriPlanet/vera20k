//! State that `tiberium` owns.

use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::miner::miner_state::ResourceType;

/// Result of one `Reduce_Tiberium` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReduceTiberiumOutcome {
    pub tiberium_type: Option<TiberiumTypeId>,
    pub removed_amount: u16,
    pub resource_type: Option<ResourceType>,
    pub fully_removed: bool,
}

impl ReduceTiberiumOutcome {
    pub fn none() -> Self {
        Self {
            removed_amount: 0,
            tiberium_type: None,
            resource_type: None,
            fully_removed: false,
        }
    }
}
