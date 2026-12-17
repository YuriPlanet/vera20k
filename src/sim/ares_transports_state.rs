//! State that `ares_transports` owns.

use crate::map::entities::EntityCategory;

/// TechnoExt `PayloadCreated` (`+0x9E`, false from the constructor
/// 10042CA0): this object's InitialPayload has been made, or it never gets
/// one. Only this module writes it; it survives a type conversion, as the
/// TechnoExt does.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct InitialPayloadState {
    created: bool,
}

impl InitialPayloadState {
    /// TechnoClass_Init_1 (`1004A530`, hook `0x6F407D`): an object
    /// constructed while `IKnowWhatImDoing` (A8E7AC) is raised after frame 0
    /// counts as having made its payload.
    pub fn mark_created(&mut self) {
        self.created = true;
    }

    /// CreateInitialPayload's guard: whether this call makes the payload;
    /// either way the object has made it afterwards.
    pub fn take(&mut self) -> bool {
        !std::mem::replace(&mut self.created, true)
    }

    /// Folded once created, so an object in a game without Ares (always
    /// pending) adds nothing. An Infantry's state is never read
    /// (FootClass_Put skips Infantry and a conversion keeps the class), so it
    /// is not folded.
    pub fn hash_state(&self, category: EntityCategory, hasher: &mut impl std::hash::Hasher) {
        if self.created && category != EntityCategory::Infantry {
            std::hash::Hash::hash(b"ares-initial-payload-created-v1", hasher);
        }
    }
}
