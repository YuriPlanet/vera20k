//!487A10 damage/repair adapter to the shared numeric cell-entry authority.
use super::*;

pub(super) fn impassable(
    live: &mut LivePublication<'_>,
    object: CellObjectMember,
    cell: Cell,
) -> Result<bool, String> {
    live.sim
        .entry_reads(live.rules)
        .classify_object(
            object,
            cell,
            crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
        )
        .map(|code| code == 7)
}
