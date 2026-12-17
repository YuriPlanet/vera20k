//! State that `docking::building_dock` owns.

/// The pending entry (QueueUpToEnter, `Unit+0x500`): the Techno a Foot waits
/// to enter, independent of its Radio contacts. The Techno constructor
/// clears it (`0x006F310C`).
///
/// - [`Self::install`]: the class destination setters' Enter arms: the
///   Infantry setter's for a Unit or Building already in radio contact
///   (`0x0051AC6D..0x0051ACC5`); the Unit setter's for a Unit or a
///   `UnitAbsorb=` building while it holds no contact (`0x00741C4F..
///   0x00741CCC`, `0x00741CE5..0x00741D0D`); and the `UnitRepair=` arms
///   (`UnitClass::Set_Destination` `0x00741D9F`, `AircraftClass::
///   Set_Destination` `0x0041ABC4`), for a building holding no free slot.
/// - [`Self::clear`]: `FootClass::TryEnterTransport`'s admission, refusal
///   and dead-building drop (`0x0070D84F`, `0x0070D87F`, `0x0070D8D8`), its
///   parking tail's dead-building drop (`0x0070D96D`), the depot's release
///   arms (`BuildingClass::MissionRepairAndProduce`: `0x0044BEE2`,
///   `0x0044BFB5`, `0x0044C3D6`, `0x0044C4B1`), the depot's death
///   (`BuildingClass::ReceiveDamage`, `0x004425AA`) and an order event
///   (`EventClass::Execute`, `0x004C7353`).
/// - [`Self::expire`]: `TechnoClass::PointerExpired`'s clear of a matching
///   entry (`0x00707AF5`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PendingEntry(Option<u64>);

impl PendingEntry {
    pub const EMPTY: Self = Self(None);

    /// The Techno waited for.
    pub const fn get(self) -> Option<u64> {
        self.0
    }

    /// A class destination setter's store of the Techno it waits for (see the
    /// type).
    pub fn install(&mut self, target: u64, _: crate::sim::authority_tokens::NameNote) {
        self.0 = Some(target);
    }

    /// Drop the entry (see the type).
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// PointerExpired: drop the entry only when it is `expired`.
    pub fn expire(&mut self, expired: u64) {
        if self.0 == Some(expired) {
            self.0 = None;
        }
    }
}
