//! Ore miner types, configuration, and ECS component.
//!
//! Defines the Miner component (state machine), CargoBale (discrete resource
//! unit), MinerConfig (tunable defaults), and ResourceType. Attached to
//! harvester entities (CMIN = Chrono Miner, HARV = War Miner).
//!
//! ## Dependency rules
//! - Part of sim/ -- may depend on rules/ for data-driven miner detection.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

mod harvest_mission;
#[cfg(all(test, tests_sim_h_o))]
pub mod miner_dock;
pub(crate) mod miner_system;
pub(crate) mod no_ore_rescan;
pub(crate) mod ore_scan;
mod refinery_dock;
mod store;
pub(crate) use refinery_dock::UnloadImage;
pub use store::MinerStore;
pub(crate) use store::adopt_storage;

pub use vera20k_sim_world::sim::miner::miner_state::{CargoBale, ResourceType};
pub use vera20k_sim_world::sim::miner::miner_state::{Miner, MinerConfig, MinerKind};

#[cfg(all(test, tests_sim_h_o))]
#[path = "outbound_drive_tests.rs"]
mod outbound_drive_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "pad_nudge_tests.rs"]
mod pad_nudge_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "no_ore_park_tests.rs"]
mod no_ore_park_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "factory_miss_tests.rs"]
mod factory_miss_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "no_ore_rescan_tests.rs"]
mod no_ore_rescan_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "refinery_reach_tests.rs"]
mod refinery_reach_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "store_tests.rs"]
mod store_tests;

pub use self::harvest_mission::mission_harvest;
pub(crate) use self::miner_system::extract_bale;
pub(crate) use self::refinery_dock::{
    clear_unload_anim_for_destination, clear_unload_latch, drain_first_slot, mission_unload,
    pay_refinery_owner, per_cell_release_dock_contact,
};

use crate::rules::object_type::ObjectType;

/// State machine for the miner harvest loop.
///
/// The decoded vocabulary of the Harvest mission cursor: the value of record
/// lives in `MissionCom::handler_state` and round-trips through
/// [`MinerState::cursor`] / [`MinerState::from_cursor`]. The discriminants are
/// explicit because they are the persisted/hashed cursor encoding.
/// `SearchOre = 0` deliberately coincides with the zeroed handler state every
/// mission transition writes, so a fresh Harvest assignment lands on the
/// FSM's initial state without a separate write.
///
/// The five states gamemd's Harvest handler holds keep gamemd's own cursor
/// numbering (`UnitClass::Mission_Harvest @ 0x0073E5E0`): `0` looking, `1`
/// cutting ore, `2` finding home, `3` the dock handoff, `4` going idle — the
/// handler never writes a cursor above `4`. Cursors `5..=7`, retired VERA
/// states (drive-to-ore, legacy unload, the old player return), decode as none.
///
/// Cursor `4` has one entry, as in gamemd: the bounded scan's miss with no
/// destination and no archive (`0x0073E8EA..0x0073E924`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MinerState {
    /// Looking for the nearest ore/gem cell to harvest.
    SearchOre = 0,
    /// Extracting bales from the current cell.
    Harvest = 1,
    /// Finding a refinery: HELLO the nearest free one in range, else wait by
    /// the nearest.
    ReturnToRefinery = 2,
    /// The dock handoff: queue Enter. The dock itself runs as the Enter and
    /// Unload missions (`refinery_dock`).
    Dock = 3,
    /// Parked because the bounded ore scan found nothing — gamemd's only
    /// entry into this cursor. Its dispatch queues Guard
    /// (`miner_system::handle_going_to_idle`).
    WaitNoOre = 4,
}

impl MinerState {
    /// Encode this state as the `MissionCom::handler_state` cursor dword.
    #[inline]
    pub fn cursor(self) -> u32 {
        self as u32
    }

    /// Decode a `MissionCom::handler_state` cursor dword. Unknown values yield
    /// `None`; callers decide the fallback (dispatch treats it as `SearchOre`
    /// with a debug assert — the only writers are the FSM commit and the
    /// zeroing mission transitions, so an unknown value is a logic error).
    pub fn from_cursor(raw: u32) -> Option<Self> {
        Some(match raw {
            0 => Self::SearchOre,
            1 => Self::Harvest,
            2 => Self::ReturnToRefinery,
            3 => Self::Dock,
            4 => Self::WaitNoOre,
            _ => return None,
        })
    }
}

/// Determine the miner chassis from parsed rules data.
///
/// Detection priority:
/// 1. `Enslaves=` present → Slave Miner (SMIN). Does NOT have `Harvester=yes`.
/// 2. `Harvester=yes` + `Teleporter=yes` → Chrono Miner (CMIN).
/// 3. `Harvester=yes` → War Miner (HARV).
pub fn miner_kind_for_object(object: &ObjectType) -> Option<MinerKind> {
    // Slave Miner detected via Enslaves= (SMIN does NOT have Harvester=yes).
    if object.enslaves.is_some() {
        return Some(MinerKind::Slave);
    }

    if !object.harvester && !object.weeder {
        return None;
    }

    if object.teleporter {
        Some(MinerKind::Chrono)
    } else {
        Some(MinerKind::War)
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn harvest_cursor_uses_the_native_numbering_for_the_states_gamemd_holds() {
        // gamemd's Harvest handler cursor: 0 looking, 1 cutting ore, 2 finding
        // home, 3 dock handoff, 4 going idle. Pinning the encoding is the whole
        // point of the field being comparable.
        assert_eq!(MinerState::SearchOre.cursor(), 0);
        assert_eq!(MinerState::Harvest.cursor(), 1);
        assert_eq!(MinerState::ReturnToRefinery.cursor(), 2);
        assert_eq!(MinerState::Dock.cursor(), 3);
        assert_eq!(MinerState::WaitNoOre.cursor(), 4);
    }

    #[test]
    fn miner_kind_detection_is_data_driven() {
        let mut war = ObjectType::from_ini_section(
            "MODHARV",
            crate::rules::ini_parser::IniFile::from_str("[MODHARV]\nHarvester=yes\n")
                .section("MODHARV")
                .expect("section"),
            crate::rules::object_type::ObjectCategory::Vehicle,
        );
        assert_eq!(miner_kind_for_object(&war), Some(MinerKind::War));

        war.teleporter = true;
        assert_eq!(miner_kind_for_object(&war), Some(MinerKind::Chrono));

        let weeder = ObjectType::from_ini_section(
            "WEEDTRUCK",
            crate::rules::ini_parser::IniFile::from_str("[WEEDTRUCK]\nWeeder=yes\n")
                .section("WEEDTRUCK")
                .expect("section"),
            crate::rules::object_type::ObjectCategory::Vehicle,
        );
        // `Weeder=` alone owns the native harvest mission; `Harvester=` is
        // not required (Phobos clears the stock gate).
        assert!(!weeder.harvester);
        assert_eq!(miner_kind_for_object(&weeder), Some(MinerKind::War));

        let non_harvester = ObjectType::from_ini_section(
            "E1",
            crate::rules::ini_parser::IniFile::from_str("[E1]\nFixtureOnly=1\n")
                .section("E1")
                .expect("section"),
            crate::rules::object_type::ObjectCategory::Infantry,
        );
        assert_eq!(miner_kind_for_object(&non_harvester), None);
    }
}
