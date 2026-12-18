//! State that `native_identity` owns.

pub const FRESH_SCENARIO_NATIVE_ID_SEED: u32 = 1_000_000;

pub const MAP_READ_NATIVE_ID_RESERVATION: u32 = 0x2710;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NativeFreshIdPhase {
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
    pub fn begin_campaign_prefix(early_type_count: usize, rebuilt_type_count: usize) -> Self {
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
    pub fn finish_campaign_prefix_after_resize(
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
    pub fn assign_runtime(cursor: &mut Option<Self>) -> i32 {
        cursor
            .as_mut()
            .expect("runtime constructor requires the admitted Scenario native-ID cursor")
            .next_id()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_at_current_value(value: u32) -> Self {
        Self {
            value,
            saved_after_fresh_prefix: value.wrapping_sub(MAP_READ_NATIVE_ID_RESERVATION),
            phase: NativeFreshIdPhase::MapReadReserved,
        }
    }

    pub fn from_saved_prefix(saved_after_fresh_prefix: u32) -> Self {
        Self {
            value: saved_after_fresh_prefix,
            saved_after_fresh_prefix,
            phase: NativeFreshIdPhase::PrefixSaved,
        }
    }

    /// Assign the next native ID. Addition deliberately wraps and the returned
    /// i32 preserves the resulting bit pattern.
    pub fn next_id(&mut self) -> i32 {
        self.value = self.value.wrapping_add(1);
        self.value as i32
    }

    /// Enter the map reader by setting from the saved Full_Init snapshot.
    ///
    /// Shadowed theater constructors may have advanced the current cursor in
    /// between; native overwrites that current value with `C_saved + 0x2710`.
    pub fn reserve_map_read_from_saved(&mut self) -> Result<u32, NativeIdentityError> {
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
    pub fn current_raw(&self) -> u32 {
        self.value
    }

    /// Scenario+214, the next native unique id this cursor hands out.
    pub fn value(&self) -> u32 {
        self.value
    }

    /// Where the fresh-id prefix stands (`NativeFreshIdPhase`).
    pub fn phase(&self) -> NativeFreshIdPhase {
        self.phase
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn saved_after_fresh_prefix(&self) -> u32 {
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

pub fn resize_constructor_count(map_width: u32, map_height: u32) -> u32 {
    map_height
        .wrapping_mul(map_width.wrapping_mul(2).wrapping_sub(1))
        .wrapping_add(1)
}

pub fn advance(value: u32, count: usize) -> u32 {
    value.wrapping_add(count as u32)
}
