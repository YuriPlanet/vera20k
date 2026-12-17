//! Whether an object may stealth, which `cloak_disguise` grants.

/// Permanent instance stealth granted by CellClass::PickupCrate @0048294F.
/// HasStealthAbility @0070C5A0 reads the same Techno+3D2 byte that the
/// Unit/Infantry constructors seed from Cloakable= (@007355B4/@00517D86).
/// Types are immutable for a scenario; retain only the permanent instance
/// delta from that constructor seed. Keep it separate from cloak progress:
/// receiving it starts no timer
/// or transition, and leaving/re-entering the map cannot remove it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StealthAbility {
    granted: bool,
}

impl StealthAbility {
    /// The permanent capability: the type's seed or a crate's grant. An Ares
    /// attached-effect cloak is held in the object's Ares part, so ask
    /// [`GameEntity::cloak_ability_active`](crate::sim::game_entity::GameEntity::cloak_ability_active)
    /// where the object is at hand.
    pub fn active(self, type_seed: bool) -> bool {
        type_seed || self.granted
    }

    pub fn grant(&mut self) {
        self.granted = true;
    }

    pub fn granted(self) -> bool {
        self.granted
    }
}
