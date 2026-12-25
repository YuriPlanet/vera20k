//! State that `hunter_seeker` owns.

use crate::sim::intern::InternedId;

/// A Super as Ares TechnoExt::SuperWeapon (+0xA0) holds it: assigned
/// before Put by SW_HunterSeeker::Activate's callback (installed Ares
/// 0x10072190), and by SW_EMPulse::Activate (10071200) on each cannon it
/// fires. House supers retain their identity for the scenario's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AttachedSuper {
    pub owner: InternedId,
    pub sw_type: InternedId,
}
