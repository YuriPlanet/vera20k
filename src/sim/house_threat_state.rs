//! The threat an object last published to the spatial threat maps, which
//! `house_threat` stores.

/// Techno `+0x508`, the threat this object last published to its enemies'
/// spatial maps. The constructor leaves the dword unwritten
/// (`0x006F310C..0x006F311E`); `None` keeps that domain until the first
/// publication. Publishing stores the value ([`Self::publish`]: Unlimbo
/// `0x006F6ED2`, `AddCellThreat` `0x0070F689`, ChangeOwner `0x00701774`,
/// `UpdateThreatInCell` `0x0070F71B`) and withdrawing stores 0
/// ([`Self::withdraw`]: Limbo `0x006F6C2F`, `RemoveCellThreat` `0x0070F6C2`,
/// ChangeOwner `0x00701719`, `UpdateThreatInCell` `0x0070F706`). It is
/// independent of the current type and garrison threat and survives saves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SpatialThreat(Option<i32>);

impl SpatialThreat {
    /// The last published threat, or `None` before the first publication.
    pub const fn get(self) -> Option<i32> {
        self.0
    }

    /// Store the threat just added to the maps.
    pub fn publish(&mut self, value: i32) {
        self.0 = Some(value);
    }

    /// Store 0 after the threat is removed from the maps.
    pub fn withdraw(&mut self) {
        self.0 = Some(0);
    }
}
