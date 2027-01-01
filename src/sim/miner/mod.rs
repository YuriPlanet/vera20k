//! Ore miner types, configuration, and ECS component.
//!
//! Defines the Miner component (state machine), CargoBale (discrete resource
//! unit), MinerConfig (tunable defaults), and ResourceType. Attached to
//! harvester entities (CMIN = Chrono Miner, HARV = War Miner).
//!
//! ## Dependency rules
//! - Part of sim/ -- may depend on rules/ for data-driven miner detection.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub use vera20k_sim_world::sim::miner::miner_state::MinerState;
mod harvest_mission;
#[cfg(all(test, tests_sim_h_o))]
pub mod miner_dock;
pub(crate) mod miner_system;
pub(crate) mod no_ore_rescan;
pub(crate) mod ore_scan;
mod refinery_dock;
mod store;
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
#[path = "refinery_loss_tests.rs"]
mod refinery_loss_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "refinery_reach_tests.rs"]
mod refinery_reach_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "store_tests.rs"]
mod store_tests;

pub use self::harvest_mission::mission_harvest;
pub(crate) use self::miner_system::extract_bale;
pub use self::miner_system::on_harvest_field;
pub(crate) use self::refinery_dock::{
    clear_unload_anim_for_destination, clear_unload_latch, drain_first_slot, mission_unload,
    pay_refinery_owner, per_cell_release_dock_contact,
};

use crate::rules::object_type::ObjectType;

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
