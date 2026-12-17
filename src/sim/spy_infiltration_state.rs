//! State that `spy_infiltration` owns.

use crate::sim::intern::InternedId;

/// A building's DisplayProductionTo (`BuildingClass+0x210`, Ares
/// `IndexBitfield<HouseClass*>`): the houses whose spies entered it with
/// `SpyEffect.RevealProduction` or `SpyEffect.RevealRadar`. Ares'
/// infiltration adds them (`ares_infiltrated_by`), the
/// building's destruction clears them (`BuildingClass_Destroy_OldSpy1`, hook
/// `0x0044161C`) and a change of owner drops the new owner
/// (`BuildingClass_ChangeOwnership_OldSpy1`/`2`, hooks `0x00448312` and
/// `0x00448D95`). The selected-building status text reads it (Ares
/// `BuildingClass_DrawVisible`, hook `0x0043E7B0`).
///
/// RESIDUAL: Ares' `UpdateDisplayTo` (`0x0044F7A0`) also folds the bits of
/// `SpyEffect.RevealRadar` buildings, and the `SpyEffect.KeepRadar` houses
/// of HouseExt `RadarPersist` (`+0x44`), into the owner's RadarVisibleTo
/// (`HouseClass+0x54E4`), which the RevealArea gate (`0x00567AC1`,
/// `0x0056757F`) reads to map the owner's reveals for those houses. VERA
/// keeps no RadarVisibleTo (`vision::reveal_admits`), so a radar spy sees
/// nothing of the owner's sight. Trigger: a spy entering a
/// `SpyEffect.RevealRadar=` building; no retail type sets it.
///
/// RESIDUAL: `DrawHealthBar @ 0x006F64A0`'s pip arm tests the bit at the
/// player's HouseType index (`Type+0x34`), which Ares' house-index bits
/// match only where the two indices agree; VERA leaves that arm out, so a
/// spied building's pips stay hidden. Presentation only.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DisplayProductionTo(std::collections::BTreeSet<InternedId>);

impl DisplayProductionTo {
    pub fn contains(&self, house: InternedId) -> bool {
        self.0.contains(&house)
    }

    pub fn add(&mut self, house: InternedId) {
        self.0.insert(house);
    }

    /// `0x0044161C`: the destroyed building shows nothing any more.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// `0x00448312`, `0x00448D95`: the new owner's bit goes.
    pub fn remove(&mut self, house: InternedId) {
        self.0.remove(&house);
    }

    /// Folded only while a house is in it.
    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if !self.0.is_empty() {
            std::hash::Hash::hash(b"ares-display-production-to-v1", hasher);
            std::hash::Hash::hash(&self.0, hasher);
        }
    }
}
