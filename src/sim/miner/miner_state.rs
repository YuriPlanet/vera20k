//! State that `miner` owns.

use crate::rules::object_type::ObjectType;
use crate::sim::miner::refinery_dock_state::drain_first_slot;

/// Ore/gem presentation classification; not a native TiberiumClass identity.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ResourceType {
    Ore,
    Gem,
}

/// One discrete cargo bale carried by a miner.
///
/// Each harvest tick pops one bale worth of resource from the map cell and
/// pushes it into the miner's cargo hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CargoBale {
    /// Native StorageClass slot. Grouping and payment use this identity;
    /// multiple types can have the same ore/gem presentation classification.
    pub tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,
    /// Presentation only: native Storage slot 1 is gems; the other slots are ore.
    pub resource_type: ResourceType,
    pub value: u16,
}

impl CargoBale {
    /// Unit Harvest_Ore_Tick73D450 and Infantry Harvest522E70 preserve the
    /// Cell's native Tiberium index when storing the reduction. Value comes
    /// from that TiberiumClass; Image does not change Storage slot identity.
    /// Native executions: spatial_oracle/harvest_field.json ore_tick rows.
    pub fn from_reduction(
        reduction: crate::sim::tiberium::tiberium_state::ReduceTiberiumOutcome,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        if reduction.removed_amount == 0 {
            return None;
        }
        Self::of_type(reduction.tiberium_type?, reduction.resource_type?, rules)
    }

    /// One bale of a native Tiberium index, valued from that TiberiumClass.
    pub fn of_type(
        tiberium_type: crate::rules::tiberium_type::TiberiumTypeId,
        resource_type: ResourceType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Option<Self> {
        let ty = rules.tiberium_types.get(tiberium_type)?;
        Some(Self {
            tiberium_type,
            resource_type,
            // Retain the existing whole-bale/u16 credit representation.
            value: ty.value.clamp(0, i32::from(u16::MAX)) as u16,
        })
    }
}

/// StorageClass::AddAmount @ 0x006C9690, represented as whole bales.
/// Native adds to the selected slot without clearing or capacity clamping;
/// harvesting owns its admission limit, while Full reinforcements add the
/// positive Type.Storage to a freshly zeroed hold (CreateMembers65DE7B).
/// Both holds that stand for Techno Storage (`+0x33C`), the [`Miner`]'s and
/// the [`crate::sim::slave_manager_state::SlaveLink`]'s, add through it.
pub fn add_amount(hold: &mut Vec<CargoBale>, bale: CargoBale, amount: u16) {
    hold.extend(std::iter::repeat_n(bale, usize::from(amount)));
}

/// Which miner chassis this entity uses.
/// Determines movement behavior (drive vs chrono-teleport) and cargo capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MinerKind {
    /// Soviet War Miner (HARV): drives both ways, armed, large cargo.
    War,
    /// Allied Chrono Miner (CMIN): drives to ore, teleports back to refinery.
    Chrono,
    /// Yuri Slave Miner (SMIN): deploys into refinery (YAREFN), spawns slave infantry.
    /// Does not harvest directly — slaves harvest and deposit at the deployed building.
    Slave,
    /// Retained StorageClass data after an in-place conversion to a type
    /// without a miner role. The ore, unload latch and cursor are not reset.
    Inactive,
}

/// Tunable configuration for the miner/refinery/resource system.
///
/// Ship with RA2-like defaults; override for balance mods.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MinerConfig {
    // -- Cargo capacities (in bales) --
    /// War Miner bale capacity (1000 / 25 = 40 bales for ore).
    pub war_miner_capacity: u16,
    /// Chrono Miner bale capacity (500 / 25 = 20 bales for ore).
    pub chrono_miner_capacity: u16,
}

impl Default for MinerConfig {
    fn default() -> Self {
        Self {
            // War Miner: 40 bales * 25 = 1000 ore, 40 * 50 = 2000 gems
            war_miner_capacity: 40,
            // Chrono Miner: 20 bales * 25 = 500 ore, 20 * 50 = 1000 gems
            chrono_miner_capacity: 20,
        }
    }
}

/// A harvester's hold and latches. `MinerStore` owns every record; the
/// entity carries no copy.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Miner {
    kind: MinerKind,
    // NOTE: the FSM cursor (`state`) retired from this struct at the
    // substate-authority flip — `MissionCom::handler_state` is the cursor of
    // record. Read it via `GameEntity::miner_state(Some(record))`.
    /// Retired: the refinery VERA's old player return order pinned. The
    /// order is now gamemd's MEGAMISSION Enter on the refinery
    /// (`Command::MegaMission`), and nothing writes this; a save from before
    /// may restore a stale id, which only the state hash reads. The field
    /// keeps its place in saves and the hash until the sim-scale layout
    /// change removes it.
    reserved_refinery: Option<u64>,
    /// Discrete cargo bales currently carried.
    cargo: Vec<CargoBale>,
    /// Maximum number of bales this miner can carry.
    capacity_bales: u16,
    /// Unit+0x6D1 unload-active latch.
    #[serde(default)]
    unload_active: bool,
    /// Unit+0x6D2, set while Mission_Harvest works an ore cell: state 0's
    /// scan hit and state 1's hop write 1, state 0's entry and a failed
    /// Harvest_Ore_Tick write 0 (`0x0073E75B`, `0x0073E87D`, `0x0073E99A`,
    /// `0x0073EB19`). `UnitClass::Draw` (`0x0073CEC0`) draws OREGATH
    /// from it while the locomotor is not moving.
    #[serde(default)]
    harvesting: bool,
}

impl Miner {
    /// `UnitClass::IsHarvesting` rises as the harvest starts.
    pub fn begin_harvest(&mut self) {
        self.harvesting = true;
    }

    /// The harvest ends.
    pub fn end_harvest(&mut self) {
        self.harvesting = false;
    }

    /// Unit+0x6D1: the unload image starts.
    pub fn start_unload(&mut self) {
        self.unload_active = true;
    }

    /// Drop Unit+0x6D1; whether it was set.
    pub fn end_unload(&mut self) -> bool {
        std::mem::replace(&mut self.unload_active, false)
    }

    /// The whole cargo leaves the miner.
    pub fn take_cargo(&mut self) -> Vec<CargoBale> {
        std::mem::take(&mut self.cargo)
    }

    /// An empty hold takes `cargo` whole.
    pub fn load_cargo(&mut self, cargo: Vec<CargoBale>) {
        self.cargo = cargo;
    }

    /// `more` joins the end of the hold.
    pub fn top_up(&mut self, more: Vec<CargoBale>) {
        self.cargo.extend(more);
    }

    /// The refinery drains the lowest slot, at most `limit` bales
    /// (`drain_first_slot`).
    pub fn drain_cargo(
        &mut self,
        limit: i32,
    ) -> Option<(crate::rules::tiberium_type::TiberiumTypeId, i32)> {
        drain_first_slot(&mut self.cargo, limit)
    }

    /// `UnitClass::IsHarvesting`, the bit the DiscardOn harvesting condition
    /// reads.
    pub fn is_harvesting(&self) -> bool {
        self.harvesting
    }

    /// Create a new miner in SearchOre state with the given kind and config.
    ///
    /// `obj_storage` is the per-unit `Storage=` value from rules.ini (in bales).
    /// When > 0 it overrides the kind-based default in `config`, matching gamemd
    /// reading TechnoTypeClass+0x800 directly as the harvester's max capacity.
    /// Pass 0 to use the kind default.
    pub fn new(kind: MinerKind, config: &MinerConfig, obj_storage: u16) -> Self {
        let capacity_bales = match kind {
            MinerKind::War => {
                if obj_storage > 0 {
                    obj_storage
                } else {
                    config.war_miner_capacity
                }
            }
            MinerKind::Chrono => {
                if obj_storage > 0 {
                    obj_storage
                } else {
                    config.chrono_miner_capacity
                }
            }
            // Slave Miners never harvest (their slaves do), so nothing admits
            // bales against this capacity. A Full team still fills their
            // Storage with Type.Storage (CreateMembers 0x0065DE7B), which no
            // reader consumes for a Slave Miner.
            MinerKind::Slave => 0,
            MinerKind::Inactive => 0,
        };
        Self {
            kind,
            reserved_refinery: None,
            cargo: Vec::with_capacity(capacity_bales as usize),
            capacity_bales,
            unload_active: false,
            harvesting: false,
        }
    }

    /// The chassis.
    pub fn kind(&self) -> MinerKind {
        self.kind
    }

    /// Ares10043740 changes the live Type without reconstructing Unit storage.
    /// Unit Harvest73E5E0 reads the new Type's Storage (+800); only VERA's
    /// derived role/capacity change, not its existing bales or unload state.
    pub fn rebind_type(&mut self, kind: Option<MinerKind>, object: &ObjectType) {
        self.kind = kind.unwrap_or(MinerKind::Inactive);
        // The constructor's compatibility default is not a current-Type read:
        // a conversion to Storage=0 retains zero rather than a chassis default.
        self.capacity_bales = object.storage.max(0) as u16;
    }

    /// The retired return-order refinery (see the field).
    pub fn reserved_refinery(&self) -> Option<u64> {
        self.reserved_refinery
    }

    /// The bales in the hold, oldest first.
    pub fn cargo(&self) -> &[CargoBale] {
        &self.cargo
    }

    /// [`add_amount`] on this Miner's hold.
    pub fn add_bales(&mut self, bale: CargoBale, amount: u16) {
        add_amount(&mut self.cargo, bale, amount);
    }

    /// The hold's capacity in bales.
    pub fn capacity_bales(&self) -> u16 {
        self.capacity_bales
    }

    /// Unit+0x6D1, the unload latch.
    pub fn unload_active(&self) -> bool {
        self.unload_active
    }

    /// Unit+0x6D2, the harvest latch.
    pub fn harvesting(&self) -> bool {
        self.harvesting
    }

    /// Install a fixture's hold.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cargo_for_test(&mut self, cargo: Vec<CargoBale>) {
        self.cargo = cargo;
    }

    /// Install a fixture's unload latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_unload_active_for_test(&mut self, active: bool) {
        self.unload_active = active;
    }

    /// Install a fixture's harvest latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_harvesting_for_test(&mut self, harvesting: bool) {
        self.harvesting = harvesting;
    }

    /// True when cargo is at capacity.
    pub fn is_full(&self) -> bool {
        self.cargo.len() as u16 >= self.capacity_bales
    }

    /// Total credit value of all bales currently in the hold.
    #[cfg(any(test, feature = "test-support"))]
    pub fn cargo_value(&self) -> u32 {
        self.cargo.iter().map(|b| b.value as u32).sum()
    }
}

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
