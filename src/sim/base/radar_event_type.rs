// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The radar event types (`CreateRadarEvent @ 0x0065FA70`'s ECX), which the
//! simulation names in its radar-event requests (`sim::radar`) and the saved
//! local view carries (`saved_local_view`). Plain data below the simulation.

/// Native runtime radar event type (`CreateRadarEvent @ 0x0065FA70`'s ECX).
/// The discriminant indexes the client's compiled type table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum RadarEventType {
    Combat = 0,
    Noncombat = 1,
    Dropzone = 2,
    BaseUnderAttack = 3,
    HarvesterUnderAttack = 4,
    EnemyObjectSensed = 5,
    UnitReady = 6,
    UnitLost = 7,
    UnitRepaired = 8,
    SpyInfiltration = 9,
    BuildingCaptured = 10,
    BeaconPlaced = 11,
    ConstructionComplete = 12,
    ImpactSilent = 13,
    BridgeRepaired = 14,
    StructureAbandoned = 15,
    AllyUnderAttack = 16,
}

impl TryFrom<i32> for RadarEventType {
    type Error = ();

    /// The compiled65FA70 type-table ordinal. Invalid native array indexes
    /// are rejected rather than addressing memory outside the table.
    fn try_from(index: i32) -> Result<Self, Self::Error> {
        Ok(match index {
            0 => Self::Combat,
            1 => Self::Noncombat,
            2 => Self::Dropzone,
            3 => Self::BaseUnderAttack,
            4 => Self::HarvesterUnderAttack,
            5 => Self::EnemyObjectSensed,
            6 => Self::UnitReady,
            7 => Self::UnitLost,
            8 => Self::UnitRepaired,
            9 => Self::SpyInfiltration,
            10 => Self::BuildingCaptured,
            11 => Self::BeaconPlaced,
            12 => Self::ConstructionComplete,
            13 => Self::ImpactSilent,
            14 => Self::BridgeRepaired,
            15 => Self::StructureAbandoned,
            16 => Self::AllyUnderAttack,
            _ => return Err(()),
        })
    }
}

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::RadarEventType;

    #[test]
    fn try_from_covers_valid_ordinals_and_rejects_out_of_range() {
        for ordinal in 0..=16 {
            let event = RadarEventType::try_from(ordinal).expect("valid radar event ordinal");
            assert_eq!(event as u8 as i32, ordinal);
        }
        assert_eq!(RadarEventType::try_from(-1), Err(()));
        assert_eq!(RadarEventType::try_from(17), Err(()));
        assert_eq!(RadarEventType::try_from(i32::MAX), Err(()));
    }
}
