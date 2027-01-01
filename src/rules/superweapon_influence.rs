//! Immutable SW designation/inhibition configuration, read by the ordered
//! ProcessedType owner and projected with its other SWTypeExt metadata.

use crate::rules::superweapon_type::TechnoTypeReference;

/// Ares3.0 SWTypeExt constructor1003191B..10031945 clears vectors and flags;
/// ReadINI10033979..100339C1 reads Designators/AnyDesignator then
/// Inhibitors/AnyInhibitor. Typed pointer vectors are resolved by the Rules
/// registry, never by allocating missing TechnoTypes here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SuperWeaponInfluence {
    pub designators: Vec<TechnoTypeReference>,
    pub any_designator: bool,
    pub inhibitors: Vec<TechnoTypeReference>,
    pub any_inhibitor: bool,
}

/// TechnoTypeExt's nullable ranges are retained across reached INI passes:
/// an invalid later value must not erase an earlier explicit range.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TechnoSuperWeaponRules {
    /// TechnoTypeExt constructor: EAX=0 at1003CB80, byte store1003CC79.
    pub(crate) hunter_seeker_ignore: bool,
    pub designator_range: Option<i32>,
    pub inhibitor_range: Option<i32>,
    #[serde(default)]
    pub chronoshift: ChronoshiftRules,
}

/// TechnoTypeExt `Chronoshift.Allow`, `.IsVehicle` and `.Crushable`
/// (+0x160..+0x162): constructor 1003C710 stores the dword 0x10001 at +0x160
/// (Allow and Crushable true, IsVehicle false); LoadFromINI 1003DFB0 reads
/// each with Valueable<bool>. SW_ChronoWarp's lambda (1006F4D0) reads Allow
/// and IsVehicle, the Teleport make-room hook (718275, 1004B980) Crushable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ChronoshiftRules {
    pub allow: bool,
    pub is_vehicle: bool,
    pub crushable: bool,
}

impl Default for ChronoshiftRules {
    fn default() -> Self {
        Self {
            allow: true,
            is_vehicle: false,
            crushable: true,
        }
    }
}

impl TechnoSuperWeaponRules {
    /// Phobos `TechnoTypeExt` reads the same two range keys as Ares. Called
    /// outside the Ares reader block so a Phobos-only game still applies
    /// them; `phobos_shared_key_read` keeps the shared keys from selecting
    /// either extension by themselves.
    pub fn read_phobos_shared_pass(&mut self, section: &crate::rules::ini_parser::IniSection) {
        let designator_range = self.designator_range;
        let inhibitor_range = self.inhibitor_range;
        let (designator_range, inhibitor_range) =
            crate::rules::phobos_switch::phobos_shared_key_read(|| {
                (
                    section.read_ares_nullable_int("DesignatorRange", designator_range),
                    section.read_ares_nullable_int("InhibitorRange", inhibitor_range),
                )
            });
        self.designator_range = designator_range;
        self.inhibitor_range = inhibitor_range;
    }

    pub fn read_pass(&mut self, section: &crate::rules::ini_parser::IniSection) {
        // Ares TechnoTypeExt::LoadFromINI1003DEC0: Ignore1003ED8F,
        // then nullable reads at
        //1003EE23/1003EE39 via10008CC0: presence is set only on success.
        self.hunter_seeker_ignore =
            section.read_ares_bool("HunterSeeker.Ignore", self.hunter_seeker_ignore);
        self.designator_range =
            section.read_ares_nullable_int("DesignatorRange", self.designator_range);
        self.inhibitor_range =
            section.read_ares_nullable_int("InhibitorRange", self.inhibitor_range);
        let chronoshift = &mut self.chronoshift;
        chronoshift.allow = section.read_ares_bool("Chronoshift.Allow", chronoshift.allow);
        chronoshift.is_vehicle =
            section.read_ares_bool("Chronoshift.IsVehicle", chronoshift.is_vehicle);
        chronoshift.crushable =
            section.read_ares_bool("Chronoshift.Crushable", chronoshift.crushable);
    }
}
