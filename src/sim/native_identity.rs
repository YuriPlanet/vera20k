//! Active-YR numeric `AbstractClass` identity and Scenario-owned continuation.
//!
//! This wrapping signed-32-bit namespace is independent of Rust's monotonic
//! collision-free stable handles and of every RNG stream. Constructors
//! preincrement it; they neither search for nor prevent duplicate values.

use crate::map::tubes::NativeMapTubes;
use crate::map::tubes::{
    NativeMapTubeReceipt, NativeMapTubesTakeError, RawTubeSection, TubeConstructionError,
    construct_raw_tube_section,
};
use crate::rules::ini_parser::IniFile;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::world::Simulation;

pub(crate) const FRESH_SCENARIO_NATIVE_ID_SEED: u32 = 1_000_000;
pub(crate) const MAP_READ_NATIVE_ID_RESERVATION: u32 = 0x2710;

/// VERA network startup policy: LAN and online games originally admitted with
/// more than one human share one pre-map checkpoint. The Full_Init checkpoint
/// follows each process's Rules history (the host's Create Random Map dialog,
/// an earlier Skirmish), so players would otherwise build worlds whose native
/// IDs differ, and the startup agreement hashes those IDs. Native LAN never
/// compared them (Receive64A0C0 checks only the seed at 64A5DD..64A5E8).
/// Solo games keep their actual Full_Init checkpoint.
/// This intentionally changes native-history phases: guided bullets use
/// UID-dependent modulo15 timing, powered-unit modulo30 sparks consume two Scenario draws, and gas/
/// particle UID cadence affects lifetime. Those algorithms remain unchanged;
/// the shared startup input makes the resulting trajectory deterministic.
pub fn network_native_id_prefix(
    mode: crate::sim::scenario_session::ScenarioGameMode,
    original_humans: usize,
) -> Option<u32> {
    use crate::sim::scenario_session::ScenarioGameMode;
    (matches!(mode, ScenarioGameMode::Lan | ScenarioGameMode::Wol) && original_humans > 1)
        .then_some(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum NativeFreshIdPhase {
    // Preserve these existing derived-Hash discriminants when adding phases.
    PrefixSaved,
    MapReadReserved,
    BuildingPrefix,
}

/// One Scenario's wrapping numeric-ID cursor. Original689310/689470 save/load
/// +214 as part of the raw Scenario block;683560 preserves it while resetting
/// the adjacent RNG. Evidence: tools/spatial_oracle/native_id_snapshot.
#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub struct NativeUniqueIdCursor {
    value: u32,
    saved_after_fresh_prefix: u32,
    phase: NativeFreshIdPhase,
}

impl NativeUniqueIdCursor {
    /// Campaign Full_Init686B20 runs optional named-INI Process and final
    /// root/LANG/map Process before its one actual House generation. Reset
    /// destroys registries without rewinding Scenario+214. Subsequent House,
    /// Super and Resize constructors use this same cursor before it is saved.
    pub(crate) fn begin_campaign_prefix(
        early_type_count: usize,
        rebuilt_type_count: usize,
    ) -> Self {
        let value = advance(
            advance(FRESH_SCENARIO_NATIVE_ID_SEED, early_type_count),
            rebuilt_type_count,
        );
        Self {
            value,
            saved_after_fresh_prefix: FRESH_SCENARIO_NATIVE_ID_SEED,
            phase: NativeFreshIdPhase::BuildingPrefix,
        }
    }

    /// The campaign's one MapClass::Resize565C10 follows House Read_INI.
    /// InitializeScenarioFromINI's call at `0x006874E2` goes through
    /// `RadarClass::CreateEmptyMap @ 0x00653F50`, which only forwards to it.
    /// Fill consumes no native IDs; mapreader4AD026 then saves this checkpoint
    /// before theater construction and the saved+0x2710 overwrite.
    pub(crate) fn finish_campaign_prefix_after_resize(
        &mut self,
        map_width: u32,
        map_height: u32,
    ) -> Result<(), NativeIdentityError> {
        if self.phase != NativeFreshIdPhase::BuildingPrefix {
            return Err(NativeIdentityError::FreshPrefixAlreadyFinished);
        }
        self.value = self
            .value
            .wrapping_add(resize_constructor_count(map_width, map_height));
        self.saved_after_fresh_prefix = self.value;
        self.phase = NativeFreshIdPhase::PrefixSaved;
        Ok(())
    }

    /// The explicit test/dev simulation entry starts with this declared cursor.
    /// Production descriptors install their original Full_Init prefix instead.
    pub fn for_synthetic_simulation() -> Self {
        Self {
            value: 0,
            saved_after_fresh_prefix: 0,
            phase: NativeFreshIdPhase::MapReadReserved,
        }
    }

    /// Original410230's no-Scenario branch stores zero, but admitted gameplay
    /// always owns a Scenario. A missing production prefix is an initialization
    /// defect, not permission to silently use that unrelated native branch.
    pub(crate) fn assign_runtime(cursor: &mut Option<Self>) -> i32 {
        cursor
            .as_mut()
            .expect("runtime constructor requires the admitted Scenario native-ID cursor")
            .next_id()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_at_current_value(value: u32) -> Self {
        Self {
            value,
            saved_after_fresh_prefix: value.wrapping_sub(MAP_READ_NATIVE_ID_RESERVATION),
            phase: NativeFreshIdPhase::MapReadReserved,
        }
    }

    fn from_saved_prefix(saved_after_fresh_prefix: u32) -> Self {
        Self {
            value: saved_after_fresh_prefix,
            saved_after_fresh_prefix,
            phase: NativeFreshIdPhase::PrefixSaved,
        }
    }

    /// Assign the next native ID. Addition deliberately wraps and the returned
    /// i32 preserves the resulting bit pattern.
    pub(crate) fn next_id(&mut self) -> i32 {
        self.value = self.value.wrapping_add(1);
        self.value as i32
    }

    /// Enter the map reader by setting from the saved Full_Init snapshot.
    ///
    /// Shadowed theater constructors may have advanced the current cursor in
    /// between; native overwrites that current value with `C_saved + 0x2710`.
    pub(crate) fn reserve_map_read_from_saved(&mut self) -> Result<u32, NativeIdentityError> {
        if self.phase == NativeFreshIdPhase::BuildingPrefix {
            return Err(NativeIdentityError::FreshPrefixNotFinished);
        }
        if self.phase != NativeFreshIdPhase::PrefixSaved {
            return Err(NativeIdentityError::MapReadReservationAlreadyApplied);
        }
        self.value = self
            .saved_after_fresh_prefix
            .wrapping_add(MAP_READ_NATIVE_ID_RESERVATION);
        self.phase = NativeFreshIdPhase::MapReadReserved;
        Ok(self.value)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn current_raw(&self) -> u32 {
        self.value
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn saved_after_fresh_prefix(&self) -> u32 {
        self.saved_after_fresh_prefix
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NativeIdentityError {
    #[error("accepted native-ID prefix must be installed before map and House construction")]
    AcceptedPrefixRequiresPreMapWorld,
    #[error("fresh native-ID prefix has not reached its saved Resize checkpoint")]
    FreshPrefixNotFinished,
    #[error("fresh native-ID prefix was already finished")]
    FreshPrefixAlreadyFinished,
    #[error("fresh native-ID map-read reservation was already applied")]
    MapReadReservationAlreadyApplied,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NativeMapTubeConstructionError {
    #[error("fresh Simulation has no native-ID cursor installed")]
    MissingFreshCursor,
    #[error("fresh Simulation already owns a raw [Tubes] receipt")]
    ReceiptAlreadyInstalled,
    #[error("fresh Simulation has not constructed its raw [Tubes] receipt")]
    ReceiptNotConstructed,
    #[error("fresh Simulation raw [Tubes] receipt was already bound")]
    ReceiptAlreadyBound,
    #[error(transparent)]
    Identity(#[from] NativeIdentityError),
    #[error(transparent)]
    Tube(#[from] TubeConstructionError),
}

impl Simulation {
    /// Effective saved pre-map checkpoint used by this world, independent of
    /// later allocations. It may be Full_Init's process-history result or an
    /// accepted network startup policy; replay records the actual chosen input.
    pub fn native_identity_prefix_checkpoint(&self) -> Option<u32> {
        native_identity_prefix_checkpoint(self.native_unique_ids.as_ref())
    }
}

/// Effective saved pre-map checkpoint used by this world, independent of
/// later allocations. It may be Full_Init's process-history result or an
/// accepted network startup policy; replay records the actual chosen input.
pub fn native_identity_prefix_checkpoint(
    native_unique_ids: Option<&crate::sim::native_identity::NativeUniqueIdCursor>,
) -> Option<u32> {
    native_unique_ids.and_then(|cursor| {
        (cursor.phase == NativeFreshIdPhase::MapReadReserved)
            .then_some(cursor.saved_after_fresh_prefix)
    })
}

impl Simulation {
    /// An immutable startup supplies its checkpoint: the actual recorded
    /// prefix for replay, or the network startup policy above. Install
    /// it at the same pre-map fence;
    /// mapreader4AD026 still performs the one saved+0x2710 reservation and all
    /// subsequent constructors allocate normally through this cursor.
    pub fn install_accepted_native_id_prefix(
        &mut self,
        checkpoint: u32,
    ) -> Result<(), NativeIdentityError> {
        install_accepted_native_id_prefix(
            &self.substrate.entities,
            &mut self.native_unique_ids,
            &self.houses,
            self.session.binary_frame(),
            self.session.tick(),
            checkpoint,
        )
    }
}

/// An immutable startup supplies its checkpoint: the actual recorded
/// prefix for replay, or the network startup policy above. Install
/// it at the same pre-map fence;
/// mapreader4AD026 still performs the one saved+0x2710 reservation and all
/// subsequent constructors allocate normally through this cursor.
pub fn install_accepted_native_id_prefix(
    entities: &EntityStore,
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    houses: &Houses,
    binary_frame: u32,
    tick: u64,
    checkpoint: u32,
) -> Result<(), NativeIdentityError> {
    if !houses.is_empty()
        || !entities.is_empty()
        || tick != 0
        || binary_frame != 0
        || native_unique_ids_slot
            .as_ref()
            .is_none_or(|cursor| cursor.phase != NativeFreshIdPhase::PrefixSaved)
    {
        return Err(NativeIdentityError::AcceptedPrefixRequiresPreMapWorld);
    }
    *native_unique_ids_slot = Some(NativeUniqueIdCursor::from_saved_prefix(checkpoint));
    Ok(())
}

impl Simulation {
    /// Immutable Scenario+214 cursor for capture. Reading never reserves IDs.
    pub fn native_identity_cursor(&self) -> Option<u32> {
        native_identity_cursor(self.native_unique_ids.as_ref())
    }
}

/// Immutable Scenario+214 cursor for capture. Reading never reserves IDs.
pub fn native_identity_cursor(
    native_unique_ids: Option<&crate::sim::native_identity::NativeUniqueIdCursor>,
) -> Option<u32> {
    native_unique_ids.map(|cursor| cursor.value)
}

/// Assign an object's native identity at its concrete constructor boundary.
/// Techno6F3254 spends its Scenario RNG word before the concrete Unit,
/// Infantry or Aircraft constructor calls Create_ID410230/68BCB0. Team
/// 6E8A90 and Script6913C0 use Abstract410170, whose identity remains -1;
/// neither consumes this cursor. A later failed admission retains the spent
/// identity. Never derive it from the independent Rust stable handle.
pub(crate) fn next_native_runtime_id(
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
) -> i32 {
    NativeUniqueIdCursor::assign_runtime(&mut *native_unique_ids_slot)
}

/// Assign one native numeric identity for an actual fresh-map constructor.
/// Stable Rust handles remain independent; callers must invoke this only
/// after the native-equivalent allocation/type gate has succeeded.
pub(crate) fn next_native_load_id(
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
) -> Result<i32, NativeMapTubeConstructionError> {
    native_unique_ids_slot
        .as_mut()
        .map(NativeUniqueIdCursor::next_id)
        .ok_or(NativeMapTubeConstructionError::MissingFreshCursor)
}

impl Simulation {
    /// Apply the one gameplay map-read reservation and construct every raw
    /// `[Tubes]` row in source order. This runs only after fallible asset-root
    /// discovery, so an earlier asset error leaves the saved prefix untouched.
    pub fn construct_native_map_tubes(
        &mut self,
        map_ini: &IniFile,
    ) -> Result<(), NativeMapTubeConstructionError> {
        construct_native_map_tubes(
            &mut self.native_unique_ids,
            &mut self.native_map_tubes,
            map_ini,
        )
    }
}

/// Apply the one gameplay map-read reservation and construct every raw
/// `[Tubes]` row in source order. This runs only after fallible asset-root
/// discovery, so an earlier asset error leaves the saved prefix untouched.
pub(crate) fn construct_native_map_tubes(
    native_unique_ids_slot: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    native_map_tubes: &mut NativeMapTubes,
    map_ini: &IniFile,
) -> Result<(), NativeMapTubeConstructionError> {
    Simulation::construct_native_map_tubes_with_allocator(
        &mut *native_unique_ids_slot,
        &mut *native_map_tubes,
        map_ini,
        |_| true,
    )
}

impl Simulation {
    fn construct_native_map_tubes_with_allocator(
        native_unique_ids: &mut Option<NativeUniqueIdCursor>,
        native_map_tubes: &mut NativeMapTubes,
        map_ini: &IniFile,
        mut allocate: impl FnMut(usize) -> bool,
    ) -> Result<(), NativeMapTubeConstructionError> {
        if !native_map_tubes.is_unconstructed() {
            return Err(NativeMapTubeConstructionError::ReceiptAlreadyInstalled);
        }
        let cursor = native_unique_ids
            .as_mut()
            .ok_or(NativeMapTubeConstructionError::MissingFreshCursor)?;
        cursor.reserve_map_read_from_saved()?;

        let raw_section = RawTubeSection::from_ini(map_ini);
        let receipt = native_map_tubes.install_receipt();
        let mut assign_native_id = || cursor.next_id();
        construct_raw_tube_section(raw_section, receipt, &mut allocate, &mut assign_native_id)?;
        Ok(())
    }
}

pub(crate) fn take_native_map_tubes_receipt(
    native_map_tubes: &mut NativeMapTubes,
) -> Result<NativeMapTubeReceipt, NativeMapTubeConstructionError> {
    native_map_tubes
        .take_receipt()
        .map_err(|error| match error {
            NativeMapTubesTakeError::NotConstructed => {
                NativeMapTubeConstructionError::ReceiptNotConstructed
            }
            NativeMapTubesTakeError::AlreadyBound => {
                NativeMapTubeConstructionError::ReceiptAlreadyBound
            }
        })
}

/// Consumed-once native-ID half of the stock-offline pre-Fill plan.
#[derive(Debug)]
pub(crate) struct NativeFreshIdPrefixReceipt {
    cursor: NativeUniqueIdCursor,
    #[cfg(any(test, feature = "test-support"))]
    checkpoints: NativeFreshIdPrefixCheckpoints,
}

impl NativeFreshIdPrefixReceipt {
    pub(crate) fn into_cursor(self) -> NativeUniqueIdCursor {
        self.cursor
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn checkpoints(&self) -> NativeFreshIdPrefixCheckpoints {
        self.checkpoints
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeFreshIdPrefixCheckpoints {
    pub(crate) after_early_types: u32,
    pub(crate) after_first_house_generation: u32,
    pub(crate) after_first_resize: u32,
    pub(crate) after_rebuilt_types: u32,
    pub(crate) after_final_house_generation: u32,
    pub(crate) after_final_resize: u32,
}

/// Fold the exact noncampaign Full_Init constructor generations without
/// constructing a second registry or touching Scenario RNG.
pub(crate) fn build_noncampaign_fresh_id_prefix(
    early_type_count: usize,
    first_super_weapon_type_count: usize,
    first_house_count: usize,
    rebuilt_type_count: usize,
    final_super_weapon_type_count: usize,
    final_house_count: usize,
    map_width: u32,
    map_height: u32,
) -> NativeFreshIdPrefixReceipt {
    let mut value = FRESH_SCENARIO_NATIVE_ID_SEED;
    value = advance(value, early_type_count);
    #[cfg(any(test, feature = "test-support"))]
    let after_early_types = value;
    value = advance(
        value,
        house_block_count(first_house_count, first_super_weapon_type_count),
    );
    #[cfg(any(test, feature = "test-support"))]
    let after_first_house_generation = value;
    value = value.wrapping_add(resize_constructor_count(map_width, map_height));
    #[cfg(any(test, feature = "test-support"))]
    let after_first_resize = value;
    value = advance(value, rebuilt_type_count);
    #[cfg(any(test, feature = "test-support"))]
    let after_rebuilt_types = value;
    value = advance(
        value,
        house_block_count(final_house_count, final_super_weapon_type_count),
    );
    #[cfg(any(test, feature = "test-support"))]
    let after_final_house_generation = value;
    value = value.wrapping_add(resize_constructor_count(map_width, map_height));
    #[cfg(any(test, feature = "test-support"))]
    let after_final_resize = value;

    NativeFreshIdPrefixReceipt {
        cursor: NativeUniqueIdCursor::from_saved_prefix(value),
        #[cfg(any(test, feature = "test-support"))]
        checkpoints: NativeFreshIdPrefixCheckpoints {
            after_early_types,
            after_first_house_generation,
            after_first_resize,
            after_rebuilt_types,
            after_final_house_generation,
            after_final_resize,
        },
    }
}

fn advance(value: u32, count: usize) -> u32 {
    value.wrapping_add(count as u32)
}

fn house_block_count(house_count: usize, super_weapon_type_count: usize) -> usize {
    house_count.wrapping_mul(super_weapon_type_count.wrapping_add(1))
}

fn resize_constructor_count(map_width: u32, map_height: u32) -> u32 {
    map_height
        .wrapping_mul(map_width.wrapping_mul(2).wrapping_sub(1))
        .wrapping_add(1)
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::{
        MAP_READ_NATIVE_ID_RESERVATION, NativeFreshIdPrefixCheckpoints,
        NativeMapTubeConstructionError, NativeUniqueIdCursor, build_noncampaign_fresh_id_prefix,
    };
    use crate::map::tubes::{AllocatedTubeParseError, TubeConstructionError};
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::Simulation;

    fn simulation_with_saved_prefix(saved: u32) -> Simulation {
        let mut simulation = Simulation::with_seed(0);
        *simulation.native_unique_ids = Some(NativeUniqueIdCursor::from_saved_prefix(saved));
        simulation
    }

    #[test]
    #[should_panic(
        expected = "runtime constructor requires the admitted Scenario native-ID cursor"
    )]
    fn runtime_identity_rejects_an_unstaged_production_descriptor() {
        let mut sim = Simulation::from_descriptor(&Default::default());
        crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids);
    }

    #[test]
    fn campaign_prefix_requires_one_resize_checkpoint_before_one_map_reservation() {
        let mut cursor = NativeUniqueIdCursor::begin_campaign_prefix(2, 5);
        assert_eq!(
            cursor.current_raw(),
            1_000_007,
            "ClearScene resets before E/P, not between them"
        );
        assert_eq!(
            cursor.reserve_map_read_from_saved(),
            Err(super::NativeIdentityError::FreshPrefixNotFinished)
        );
        cursor.next_id();
        cursor.next_id();
        cursor.finish_campaign_prefix_after_resize(2, 3).unwrap();
        let saved = cursor.saved_after_fresh_prefix();
        assert_eq!(saved, cursor.current_raw());
        assert_eq!(
            cursor.finish_campaign_prefix_after_resize(2, 3),
            Err(super::NativeIdentityError::FreshPrefixAlreadyFinished)
        );
        assert_eq!(
            cursor.current_raw(),
            saved,
            "rejected replay spends no Cell IDs"
        );
        cursor.next_id(); // shadowed theater construction
        assert_eq!(
            cursor.reserve_map_read_from_saved().unwrap(),
            saved.wrapping_add(MAP_READ_NATIVE_ID_RESERVATION)
        );
        let after = cursor.current_raw();
        assert_eq!(
            cursor.reserve_map_read_from_saved(),
            Err(super::NativeIdentityError::MapReadReservationAlreadyApplied)
        );
        assert_eq!(cursor.current_raw(), after);
    }

    #[test]
    fn runtime_identity_uses_native_wrap_and_changes_future_state_hash() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/native_id_snapshot.json",
        ))
        .unwrap();
        for case in corpus["cases"].as_array().unwrap() {
            let mut sim = Simulation::with_seed(0);
            *sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(
                case["input"].as_u64().unwrap() as u32,
            ));
            let hash = sim.state_hash();
            let rng = sim.scenario_rng.logical_state();
            let stable_cursor = sim.next_stable_object_id();
            assert_eq!(
                crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids)
                    as u32,
                case["next"].as_u64().unwrap() as u32,
            );
            assert_ne!(
                sim.state_hash(),
                hash,
                "future constructor phase is authority"
            );
            assert_eq!(sim.scenario_rng.logical_state(), rng);
            assert_eq!(sim.next_stable_object_id(), stable_cursor);
        }
    }

    #[test]
    fn native_id_continuation_survives_production_snapshot_envelope() {
        use crate::sim::snapshot::GameSnapshot;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/native_id_snapshot.json",
        ))
        .unwrap();
        for case in corpus["cases"].as_array().unwrap() {
            let input = case["input"].as_u64().unwrap() as u32;
            let mut sim =
                simulation_with_saved_prefix(input.wrapping_sub(MAP_READ_NATIVE_ID_RESERVATION));
            sim.session
                .set_map_name_for_test("native-id-continuation".into());
            let cursor = sim.native_unique_ids.as_mut().unwrap();
            cursor.reserve_map_read_from_saved().unwrap();
            assert_eq!(cursor.current_raw(), case["saved"].as_u64().unwrap() as u32);
            let bytes = GameSnapshot::save_validated(&sim, 17, 23, "native ID continuation", 0);
            let mut restored =
                GameSnapshot::load_validated(&bytes, 17, 23, "native-id-continuation").unwrap();
            let restored_cursor = restored.sim.native_unique_ids.as_mut().unwrap();
            assert_eq!(
                restored_cursor.current_raw(),
                case["loaded"].as_u64().unwrap() as u32
            );
            assert_eq!(
                restored_cursor.next_id() as u32,
                case["next"].as_u64().unwrap() as u32
            );
            assert!(restored_cursor.reserve_map_read_from_saved().is_err());
        }
    }

    #[test]
    fn fixture_b_folds_both_house_and_resize_generations_in_order() {
        let receipt = build_noncampaign_fresh_id_prefix(0, 2, 2, 5, 2, 2, 2, 3);
        assert_eq!(
            receipt.checkpoints(),
            NativeFreshIdPrefixCheckpoints {
                after_early_types: 1_000_000,
                after_first_house_generation: 1_000_006,
                after_first_resize: 1_000_016,
                after_rebuilt_types: 1_000_021,
                after_final_house_generation: 1_000_027,
                after_final_resize: 1_000_037,
            }
        );
        assert_eq!(receipt.cursor.saved_after_fresh_prefix(), 1_000_037);
    }

    #[test]
    fn raw_tubes_reserve_then_assign_every_source_row_in_order() {
        let ini = IniFile::from_str(
            "[Tubes]\n\
             7=7,0,6,4,0,6,6,-1\n\
             2=2,0,2,5,0,2,2,-1\n",
        );
        let mut simulation = simulation_with_saved_prefix(1_000_037);

        crate::sim::native_identity::construct_native_map_tubes(
            &mut simulation.native_unique_ids,
            &mut simulation.native_map_tubes,
            &ini,
        )
        .unwrap();

        assert_eq!(
            simulation.native_unique_ids.as_ref().unwrap().current_raw(),
            1_010_039
        );
        let receipt = simulation.native_map_tubes.as_ref().unwrap();
        assert_eq!(receipt.entries.len(), 2);
        assert_eq!(receipt.entries[0].native_init.source_entry_ordinal, 0);
        assert_eq!(receipt.entries[0].native_init.native_unique_id, 1_010_038);
        assert_eq!(receipt.entries[0].fact.entry, (7, 0));
        assert_eq!(receipt.entries[1].native_init.source_entry_ordinal, 1);
        assert_eq!(receipt.entries[1].native_init.native_unique_id, 1_010_039);
        assert_eq!(receipt.entries[1].fact.entry, (2, 0));
    }

    #[test]
    fn allocated_malformed_tube_spends_one_id_then_stops_the_section() {
        let ini = IniFile::from_str(
            "[Tubes]\n\
             first=7,0,6,4,0,6,6,-1\n\
             bad=1,2,2,4,2,2,2\n\
             later=7,0,6,4,0,6,6,-1\n",
        );
        let mut simulation = simulation_with_saved_prefix(1_000_037);
        let mut allocation_visits = Vec::new();

        let error = Simulation::construct_native_map_tubes_with_allocator(
            &mut simulation.native_unique_ids,
            &mut simulation.native_map_tubes,
            &ini,
            |source| {
                allocation_visits.push(source);
                true
            },
        )
        .unwrap_err();

        assert_eq!(allocation_visits, vec![0, 1]);
        assert_eq!(
            error,
            NativeMapTubeConstructionError::Tube(TubeConstructionError::AllocatedRowMalformed {
                ordinal: 1,
                native_unique_id: 1_010_039,
                error: AllocatedTubeParseError::PathRunsOutBeforeNativeStop,
            })
        );
        assert_eq!(
            simulation.native_unique_ids.as_ref().unwrap().current_raw(),
            1_010_039
        );
        let receipt = simulation.native_map_tubes.as_ref().unwrap();
        assert_eq!(receipt.entries.len(), 1);
        assert_eq!(receipt.entries[0].native_init.source_entry_ordinal, 0);
        assert_eq!(receipt.entries[0].native_init.native_unique_id, 1_010_038);
    }

    #[test]
    fn tube_allocation_null_spends_no_id_then_stops_the_section() {
        let ini = IniFile::from_str(
            "[Tubes]\n\
             null=1,2,2,4,2,2,2,-1\n\
             later=7,0,6,4,0,6,6,-1\n",
        );
        let mut simulation = simulation_with_saved_prefix(1_000_037);
        let mut allocation_visits = Vec::new();

        let error = Simulation::construct_native_map_tubes_with_allocator(
            &mut simulation.native_unique_ids,
            &mut simulation.native_map_tubes,
            &ini,
            |source| {
                allocation_visits.push(source);
                false
            },
        )
        .unwrap_err();

        assert_eq!(allocation_visits, vec![0]);
        assert_eq!(
            error,
            NativeMapTubeConstructionError::Tube(TubeConstructionError::AllocationNull {
                ordinal: 0,
            })
        );
        assert_eq!(
            simulation.native_unique_ids.as_ref().unwrap().current_raw(),
            1_010_037
        );
        assert!(
            simulation
                .native_map_tubes
                .as_ref()
                .unwrap()
                .entries
                .is_empty()
        );
    }

    #[test]
    fn empty_tube_section_still_consumes_the_one_map_read_reservation() {
        let ini = IniFile::from_str("[Map]\nSize=0,0,2,3\n");
        let mut simulation = simulation_with_saved_prefix(0xFFFF_FFF0);

        crate::sim::native_identity::construct_native_map_tubes(
            &mut simulation.native_unique_ids,
            &mut simulation.native_map_tubes,
            &ini,
        )
        .unwrap();

        assert_eq!(
            simulation.native_unique_ids.as_ref().unwrap().current_raw(),
            0x0000_2700
        );
        assert!(
            simulation
                .native_map_tubes
                .as_ref()
                .unwrap()
                .entries
                .is_empty()
        );
        assert_eq!(
            crate::sim::native_identity::construct_native_map_tubes(
                &mut simulation.native_unique_ids,
                &mut simulation.native_map_tubes,
                &ini
            )
            .unwrap_err(),
            NativeMapTubeConstructionError::ReceiptAlreadyInstalled
        );
    }
}
