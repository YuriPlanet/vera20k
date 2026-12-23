//! State that `world::gap_generator` owns.

use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Retained Building gap admission, separate from per-viewer cell receipts.
///
/// `TechnoClass::TechnoClass @ 0x006F2B40` clears `+0x269`/`+0x26C` and
/// `BuildingClass::BuildingClass @ 0x0043B740` clears `+0x6C8`; the original
/// Building save/load preserves all three fields. See the Phase3 gap report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapGeneratorRuntime {
    /// `+0x269`/`+0x26C` belong to each represented native local player's
    /// client. A single viewer's SpySat bracket can change them before
    /// `BuildingClass+0x6C8`.
    viewers: BTreeMap<InternedId, GapDeposit>,
    /// The super-charge: `TechnoClass+0x268` (GetSensorRange `0x004566D5`
    /// picks `SuperGapRadiusInCells=`; What_Action reads it at `0x004472AA`)
    /// together with `BuildingClass+0x669` (GetPowerDrain `0x0044E89F` adds
    /// the type's extra drain). The constructors clear them (`0x006F2DA2`,
    /// `0x0043B8AB`); every other writer stores both together: the
    /// Mission_Unload toggle (`0x0044E300`/`0x0044E306`,
    /// `0x0044E342`/`0x0044E349`) and the operational-off reset
    /// (`0x00454BBF`/`0x00454BC6`). Unlike `+0x269`, the toggle's inputs are
    /// simulation state, so one flag serves every client.
    #[serde(default)]
    supercharged: bool,
    /// A `CloakGenerator=` building's field (`BuildingClass+0x6EB/+0x6EC`).
    #[serde(default)]
    cloak_field: CloakField,
}

impl std::hash::Hash for GapGeneratorRuntime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.viewers.hash(state);
        // An uncharged generator keeps its established stream.
        if self.supercharged {
            b"gap-supercharged-v1".hash(state);
        }
        // A building that never raised a cloak field keeps it too.
        if self.cloak_field != CloakField::default() {
            b"cloak-field-v1".hash(state);
            self.cloak_field.hash(state);
        }
    }
}

impl GapGeneratorRuntime {
    /// The Mission_Unload toggle and the operational-off reset store
    /// `+0x268`/`+0x669` together.
    pub fn supercharge(&mut self, charge: bool) {
        self.supercharged = charge;
    }

    /// `viewer`'s deposit radius (`+0x26C`).
    pub fn record_radius(&mut self, viewer: InternedId, radius: i32) {
        self.viewers.entry(viewer).or_default().radius = radius;
    }

    /// One viewer's gap add or removal: the latch (`+0x269`) becomes
    /// `active`, and a deposit without a radius takes `radius`. Answers the
    /// deposit's radius, or none when the latch was already `active`.
    pub fn switch_deposit(&mut self, viewer: InternedId, active: bool, radius: i32) -> Option<i32> {
        let deposit = self.viewers.entry(viewer).or_default();
        if deposit.active == active {
            return None;
        }
        if deposit.radius == 0 {
            deposit.radius = radius;
        }
        deposit.active = active;
        Some(deposit.radius)
    }

    /// Each viewer's deposit.
    pub fn viewers(&self) -> &BTreeMap<InternedId, GapDeposit> {
        &self.viewers
    }

    /// `TechnoClass+0x268` / `BuildingClass+0x669`.
    pub fn supercharged(&self) -> bool {
        self.supercharged
    }

    /// The cloak field (`BuildingClass+0x6EB/+0x6EC`).
    pub fn cloak_field(&self) -> CloakField {
        self.cloak_field
    }

    /// The cloak field, for `world::cloak_generator` to step.
    pub fn cloak_field_mut(&mut self) -> &mut CloakField {
        &mut self.cloak_field
    }

    /// Drop `viewer`'s deposit, as in a world without its map.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_viewer_for_test(&mut self, viewer: InternedId) {
        self.viewers.remove(&viewer);
    }
}

/// A `CloakGenerator=` building's field, which `BuildingClass::UpdateCloak
/// @ 0x00454DB0` grows or shrinks by one cell of radius per AI visit
/// (`world::cloak_generator`). The constructor zeroes both bytes
/// (`0x0043B99D`, `0x0043B9A3`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CloakField {
    /// `BuildingClass+0x6EB`: 1 while the field grows, -1 while it shrinks,
    /// 0 at rest.
    pub direction: i8,
    /// `BuildingClass+0x6EC`: the radius in cells the field has reached.
    pub radius: i8,
}

impl CloakField {
    /// The field still grows or shrinks, so UpdateCloak steps it
    /// (`0x00455059`).
    pub const fn animating(self) -> bool {
        self.direction != 0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GapDeposit {
    /// `TechnoClass+0x269`: deposit admission, even when no hostile viewer is
    /// present.
    active: bool,
    /// `TechnoClass+0x26C`: lazily copied signed `Type+0xCD2`, retained after
    /// removal.
    radius: i32,
}

impl GapDeposit {
    /// `TechnoClass+0x269`.
    pub fn active(&self) -> bool {
        self.active
    }

    /// `TechnoClass+0x26C`.
    pub fn radius(&self) -> i32 {
        self.radius
    }
}

/// The building's last operational sample, `BuildingClass+0x6C8`: the
/// `0x004555D0` result `BuildingClass::Update @ 0x0043FB20` takes for every
/// building and stores after its edge dispatcher returns (`0x0043FBEF`). A
/// change of sample runs the operational edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastOperational {
    operational: bool,
}

impl LastOperational {
    /// `BuildingClass::Update` stores the sample after its edge dispatcher
    /// returns (`0x0043FBEF`).
    pub fn sample(&mut self, operational: bool) {
        self.operational = operational;
    }

    /// The last sample was operational.
    pub const fn is_operational(self) -> bool {
        self.operational
    }

    /// Install a fixture's sample.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, operational: bool) {
        self.operational = operational;
    }
}
