//! Leaf movement component state types and pure flight/cell math owned by
//! `vera20k-sim-world`.

use crate::map::tube_facts::TubeId;
use crate::sim::cell_kernel_math::{CellQueryPoint, infantry_preferred_spot};
use crate::sim::sim_geo::DriveCoord;
use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};

/// Truncate a world coordinate to its packed signed map cell coordinates.
pub fn coord_cell(coord: DriveCoord) -> (i16, i16) {
    (
        crate::util::lepton::lepton_to_cell_packed(coord.x),
        crate::util::lepton::lepton_to_cell_packed(coord.y),
    )
}

/// Caller frame and configured blocked-path delay duration for accepted destinations.
#[derive(Debug, Clone, Copy)]
pub struct DestinationTiming {
    pub binary_frame: u32,
    pub blockage_path_delay_ticks: i32,
}

impl DestinationTiming {
    pub const fn new(binary_frame: u32, blockage_path_delay_ticks: i32) -> Self {
        Self {
            binary_frame,
            blockage_path_delay_ticks,
        }
    }

    pub fn from_rules(binary_frame: u32, rules: &crate::rules::ruleset::RuleSet) -> Self {
        Self::new(binary_frame, rules.general.blockage_path_delay_ticks)
    }
}

/// Active tube transit state carried by a moving unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LowBridgeTubeMovementState {
    tube_id: TubeId,
    cursor: u8,
    target: DriveCoord,
}

impl LowBridgeTubeMovementState {
    /// Construct a new active tube transit from the cell's tube index and first step target.
    pub fn entered(index: TubeId, target: DriveCoord) -> Option<Self> {
        let byte = index.0 as u8;
        (byte != u8::MAX).then_some(Self {
            tube_id: TubeId(u16::from(byte)),
            cursor: 0,
            target,
        })
    }

    pub fn tube_id(&self) -> TubeId {
        self.tube_id
    }

    pub fn cursor(&self) -> u8 {
        self.cursor
    }

    pub fn target(&self) -> DriveCoord {
        self.target
    }

    pub fn advance_cursor(&mut self) {
        self.cursor = self.cursor.saturating_add(1);
    }

    pub fn shift_target(&mut self, dx_cells: i32, dy_cells: i32, dz_leptons: i32) {
        self.target.x = self.target.x.wrapping_add(dx_cells.wrapping_mul(256));
        self.target.y = self.target.y.wrapping_add(dy_cells.wrapping_mul(256));
        self.target.z = self.target.z.wrapping_add(dz_leptons);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(tube_id: TubeId, cursor: u8, target: DriveCoord) -> Self {
        Self {
            tube_id,
            cursor,
            target,
        }
    }
}

/// Sub-cell spot (0..=4) held by an infantry unit in its current cell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct InfantrySpot(Option<u8>);

impl InfantrySpot {
    pub const fn new(spot: Option<u8>) -> Self {
        Self(spot)
    }

    pub const fn get(self) -> Option<u8> {
        self.0
    }

    pub fn hold(&mut self, spot: u8) {
        self.0 = Some(spot);
    }

    pub fn hold_offset(
        &mut self,
        sub_x: crate::util::fixed_math::SimFixed,
        sub_y: crate::util::fixed_math::SimFixed,
    ) {
        self.0 = Some(infantry_preferred_spot(CellQueryPoint {
            x: sub_x.to_num::<i32>(),
            y: sub_y.to_num::<i32>(),
        }));
    }

    pub fn release(&mut self) {
        self.0 = None;
    }
}

/// Controls whether cell marking writes raw occupation bits while a mover is in transit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct OccupationEnable(bool);

impl Default for OccupationEnable {
    fn default() -> Self {
        Self::constructed()
    }
}

impl OccupationEnable {
    pub const fn constructed() -> Self {
        Self(true)
    }

    pub const fn get(self) -> bool {
        self.0
    }

    pub fn suspend(&mut self) {
        self.0 = false;
    }

    pub fn resume(&mut self) {
        self.0 = true;
    }
}

/// Scatter request flags (`forced` and `no_kidding`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScatterFlags {
    pub forced: bool,
    pub no_kidding: bool,
}

impl ScatterFlags {
    pub const fn new(forced: bool, no_kidding: bool) -> Self {
        Self { forced, no_kidding }
    }
}

/// Techno `+0x1F8`. A Unit's forces its next destination setter call to run even
/// for an unchanged NavCom; an infantryman's marks him as leaving Limbo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SetterForceReassign {
    raised: bool,
}

impl SetterForceReassign {
    pub const fn is_raised(self) -> bool {
        self.raised
    }

    pub fn raise(&mut self) {
        self.raised = true;
    }

    pub fn clear(&mut self) {
        self.raised = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, raised: bool) {
        self.raised = raised;
    }
}

/// Minimum creep speed fraction (0.05) used by flying movement and landing checks.
pub const MIN_CREEP_SPEED: NativeF64Bits = NativeF64Bits::from_bits(0x3fa9_9999_9999_999a);

/// Fly speed computed from type speed and current speed fraction.
pub fn current_fly_speed(type_speed: i32, fraction: NativeF64Bits) -> i32 {
    X::ftol_i32_low_masked(X::mul(
        X::load_i32(type_speed),
        X::load_f64(fraction).expect("constructor-owned Fly speed is finite"),
    ))
}

/// Inputs governing whether a flying unit slows down when approaching its destination.
#[derive(Debug, Clone, Copy)]
pub struct FlySlowFacts {
    pub aircraft: bool,
    pub locked: bool,
    pub fly_by: bool,
    pub strafe_or_fighter: bool,
    pub ammo: i32,
}

pub fn fly_may_slow(landing: bool, cruise: bool, facts: &FlySlowFacts) -> bool {
    if facts.aircraft && facts.locked {
        return false;
    }
    if landing || !cruise {
        return true;
    }
    if facts.aircraft && facts.fly_by {
        return false;
    }
    if facts.aircraft && !facts.strafe_or_fighter {
        return true;
    }
    facts.ammo == 0
}

/// Inputs used to choose a flying unit's target speed fraction.
#[derive(Debug, Clone, Copy)]
pub struct FlySpeedFacts {
    pub health: i32,
    pub height: i32,
    pub distance: i32,
    pub slow: FlySlowFacts,
    pub hunter_seeker: bool,
    pub target: bool,
    pub slowdown_distance: i32,
}
