//! State that `world::techno_ai::foot_patrol` owns.

use crate::map::cell_index::NativeCellIdentity;

/// Foot+5DC. Constructor4D3314 stores NULL; Load4DB5DA swizzles the saved
/// Cell pointer. A mission change alone never clears it. The shared Dummy
/// remains the same allocation when later map queries change its coordinates.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PatrolPost {
    cell: Option<NativeCellIdentity>,
}

impl PatrolPost {
    /// The patrol takes post at `cell`.
    pub fn take_post(&mut self, cell: NativeCellIdentity) {
        self.cell = Some(cell);
    }

    /// The patrol leaves its post.
    pub fn leave_post(&mut self) {
        self.cell = None;
    }

    pub const fn cell(self) -> Option<NativeCellIdentity> {
        self.cell
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PatrolPost {
    /// Install a fixture's post.
    pub fn set_for_test(&mut self, cell: Option<NativeCellIdentity>) {
        self.cell = cell;
    }
}
