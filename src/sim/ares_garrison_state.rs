//! State that `ares_garrison` owns.

use crate::sim::intern::InternedId;

/// A building's `OwnerBeforeRaid` (BuildingExt `+0x8`): the house it
/// belonged to before an occupier of another house raided it. Only this
/// module writes it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct RaidState {
    owner_before_raid: Option<InternedId>,
}

impl RaidState {
    /// `owner_before_raid`.
    pub fn owner_before_raid(&self) -> Option<InternedId> {
        self.owner_before_raid
    }

    /// A raid takes the building from `owner`.
    pub fn raid_from(&mut self, owner: InternedId) {
        self.owner_before_raid = Some(owner);
    }

    /// The raid ends.
    pub fn end_raid(&mut self) {
        self.owner_before_raid = None;
    }

    /// Whether the building is raided (`OwnerBeforeRaid` set).
    pub fn raided(self) -> bool {
        self.owner_before_raid.is_some()
    }

    /// Folded only while the building is raided.
    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(owner) = self.owner_before_raid {
            std::hash::Hash::hash(b"ares-owner-before-raid-v1", hasher);
            std::hash::Hash::hash(&owner, hasher);
        }
    }
}
