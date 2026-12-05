//! Phobos `[Warhead] AirstrikeTargets=`: which target kinds an `Airstrike=`
//! warhead may designate.
//!
//! Source: Phobos `src/Utilities/Enum.h` (`AffectedTarget`),
//! `src/Utilities/EnumFunctions.cpp::IsTechnoEligible` and the reader in
//! `src/Utilities/TemplateDef.h`; read into `WarheadTypeExt::AirstrikeTargets`
//! (`src/Ext/WarheadType/Body.cpp:400`) with the default
//! `AffectedTarget::Building` (`src/Ext/WarheadType/Body.h:495`).
//!
//! The list is comma-separated, case-insensitive and trimmed. Phobos'
//! `Aircraft` token is accepted by the shared reader; the airstrike call tests
//! aircraft through the `units` bit, so an aircraft-only list admits nothing
//! and `aircraft,units` admits aircraft. `land` and `water` alone carry no
//! content bit, so `IsTechnoEligible` falls through to `allowed != None` and
//! each admits every Techno; `empty` adds `NoContent`, which enters the
//! contents branch and admits no Techno unless the list also names
//! `infantry`, `units` or `buildings`.
//!
//! `AirstrikeTargets=` is read through `phobos_switch::phobos_read`, so the
//! key turns Phobos on; `RuleSet::phobos()` decides whether the parsed set
//! acts. The value is retained when Phobos is off.

/// One target kind an airstrike warhead may designate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirstrikeKind {
    Infantry,
    /// Vehicles and any other `Unit` (what gamemd calls a non-infantry,
    /// non-building techno).
    Unit,
    Aircraft,
    Building,
}

impl AirstrikeKind {
    /// Phobos `IsTechnoEligible`'s Building arm: a building whose
    /// `Is1x1WithUndeploy` answer is true (`BuildingClass` vt+0x80 ->
    /// `0x00457620` -> `BuildingTypeClass__Is1x1WithUndeploy @ 0x00465D40`)
    /// reads the `units` bit; every other building reads `buildings`.
    pub fn for_building(is_1x1_with_undeploy: bool) -> Self {
        if is_1x1_with_undeploy {
            Self::Unit
        } else {
            Self::Building
        }
    }
}

/// The `AirstrikeTargets=` bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AirstrikeTargets(u8);

impl Default for AirstrikeTargets {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl AirstrikeTargets {
    const LAND: Self = Self(1 << 0);
    const WATER: Self = Self(1 << 1);
    const NO_CONTENT: Self = Self(1 << 2);
    pub const NONE: Self = Self(0);
    pub const INFANTRY: Self = Self(1 << 3);
    pub const UNIT: Self = Self(1 << 4);
    pub const BUILDING: Self = Self(1 << 5);
    const AIRCRAFT: Self = Self(1 << 6);
    pub const ALL: Self = Self(0xFF);

    /// The bits `IsTechnoEligible`'s contents branch tests before falling
    /// through to `allowed != None`.
    const ALL_CONTENTS: Self = Self(
        Self::NO_CONTENT.0 | Self::INFANTRY.0 | Self::UNIT.0 | Self::BUILDING.0 | Self::AIRCRAFT.0,
    );

    /// `AirstrikeTargets=` with the documented default `buildings`.
    pub const DEFAULT: Self = Self::BUILDING;

    /// Read the name list. `None` when a token is empty or unknown, which
    /// leaves the retained default in place like the reader's failed parse.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let mut parsed = Self::NONE;
        for part in raw.split(',') {
            let token = part.trim();
            if token.is_empty() {
                return None;
            }
            let flag = if token.eq_ignore_ascii_case("infantry") {
                Self::INFANTRY
            } else if token.eq_ignore_ascii_case("units") {
                Self::UNIT
            } else if token.eq_ignore_ascii_case("buildings") {
                Self::BUILDING
            } else if token.eq_ignore_ascii_case("aircraft") {
                Self::AIRCRAFT
            } else if token.eq_ignore_ascii_case("all") {
                Self::ALL
            } else if token.eq_ignore_ascii_case("none") {
                Self::NONE
            } else if token.eq_ignore_ascii_case("land") {
                Self::LAND
            } else if token.eq_ignore_ascii_case("water") {
                Self::WATER
            } else if token.eq_ignore_ascii_case("empty") {
                Self::NO_CONTENT
            } else {
                return None;
            };
            parsed = Self(parsed.0 | flag.0);
        }
        Some(parsed)
    }

    /// Whether a target of `kind` may be designated, following
    /// `IsTechnoEligible`'s contents test with `considerAircraftSeparately`
    /// off (the airstrike call's setting).
    ///
    /// `Aircraft` reads the `units` bit. A list with a contents bit tests the
    /// target kind's bit; one without (only `land` or `water`) admits every
    /// Techno, and one with only `aircraft`/`empty` contents bits refuses every
    /// Techno. `none` designates nothing, not everything.
    pub fn allows(self, kind: AirstrikeKind) -> bool {
        if self.0 & Self::ALL_CONTENTS.0 != 0 {
            let bit = match kind {
                AirstrikeKind::Infantry => Self::INFANTRY,
                AirstrikeKind::Unit | AirstrikeKind::Aircraft => Self::UNIT,
                AirstrikeKind::Building => Self::BUILDING,
            };
            self.0 & bit.0 != 0
        } else {
            self.0 != 0
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "airstrike_targets_tests.rs"]
mod tests;
