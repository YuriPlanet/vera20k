//! Whether an object may stealth, which `cloak_disguise` grants.

use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;

/// Permanent instance stealth granted by CellClass::PickupCrate @0048294F.
/// HasStealthAbility @0070C5A0 reads the same Techno+3D2 byte that the
/// Unit/Infantry constructors seed from Cloakable= (@007355B4/@00517D86).
/// Types are immutable for a scenario; retain only the permanent instance
/// delta from that constructor seed. Keep it separate from cloak progress:
/// receiving it starts no timer
/// or transition, and leaving/re-entering the map cannot remove it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StealthAbility {
    granted: bool,
}

impl StealthAbility {
    /// The permanent capability: the type's seed or a crate's grant. An Ares
    /// attached-effect cloak is held in the object's Ares part, so ask
    /// [`GameEntity::cloak_ability_active`](crate::sim::game_entity::GameEntity::cloak_ability_active)
    /// where the object is at hand.
    pub fn active(self, type_seed: bool) -> bool {
        type_seed || self.granted
    }

    pub fn grant(&mut self) {
        self.granted = true;
    }

    pub fn granted(self) -> bool {
        self.granted
    }
}

/// Retained Techno disguise identity, re-disguise timer and firing blink
/// timer. Original `6F2CBE..6F2CDB` starts +1E0/+1E8 and +1EC/+1F4 at
/// construction with duration zero.
/// The intervening +1E4 word is uninitialized by that constructor and copied
/// from different stack slots by the two reveal writers. It has no established
/// behavioral meaning in this chain and is not deterministic cell state.
/// Native controls: `tools/spatial_oracle/mirage_disguise.{py,json,md}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DisguiseRuntime {
    disguised: bool,
    disguise_creation_frame: u32,
    disguise_type: Option<InternedId>,
    disguised_as_house: Option<InternedId>,
    reveal_timer: CdTimer,
    /// `+0x1EC`/`+0x1F4`: the frames a firing `DisguiseWhenStill=` Unit
    /// blinks (`UnitClass::Fire_At @ 0x0074143E..0x00741471`).
    blink_timer: CdTimer,
}

impl Default for DisguiseRuntime {
    fn default() -> Self {
        Self::new(0)
    }
}

impl DisguiseRuntime {
    /// `disguised_as_house`.
    pub fn disguised_as_house(&self) -> Option<InternedId> {
        self.disguised_as_house
    }

    /// `disguised`.
    pub fn disguised(&self) -> bool {
        self.disguised
    }

    pub const fn new(construction_frame: u32) -> Self {
        Self {
            disguised: false,
            disguise_creation_frame: 0,
            disguise_type: None,
            disguised_as_house: None,
            reveal_timer: CdTimer::started(construction_frame as i32, 0),
            blink_timer: CdTimer::started(construction_frame as i32, 0),
        }
    }

    pub const fn is_disguised(&self) -> bool {
        self.disguised
    }

    pub const fn creation_frame(&self) -> u32 {
        self.disguise_creation_frame
    }

    pub const fn type_id(&self) -> Option<InternedId> {
        self.disguise_type
    }

    pub const fn house(&self) -> Option<InternedId> {
        self.disguised_as_house
    }

    pub const fn reveal_timer(&self) -> CdTimer {
        self.reveal_timer
    }

    pub const fn blink_timer(&self) -> CdTimer {
        self.blink_timer
    }

    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.disguised.hash(hasher);
        self.disguise_creation_frame.hash(hasher);
        self.disguise_type.hash(hasher);
        self.disguised_as_house.hash(hasher);
        self.reveal_timer.hash(hasher);
        self.blink_timer.hash(hasher);
    }

    /// `InfantryClass::DisguiseAs` / `UnitClass::DisguiseAs`.
    pub fn acquire(
        &mut self,
        frame: u32,
        disguise_type: Option<InternedId>,
        house: Option<InternedId>,
    ) {
        self.raise(frame);
        self.disguise_type = disguise_type;
        self.disguised_as_house = house;
    }

    /// `TechnoClass::Init_Managers @ 0x006F421C..0x006F4271` for a
    /// `CanDisguise=`/`PermaDisguise=` type: the flag (`+0x1D8`), house
    /// (`+0x51C`) and type (`+0x518`), leaving the constructor's creation
    /// frame (`+0x1DC`).
    pub fn wear_from_construction(&mut self, disguise_type: Option<InternedId>, house: InternedId) {
        self.disguised = true;
        self.disguised_as_house = Some(house);
        self.disguise_type = disguise_type;
    }

    /// `TechnoClass::DisguiseAs @ 0x0070E280` for a non-null target: the flag
    /// (`+0x1D8`) and the frame it was raised (`+0x1DC`), keeping the type
    /// and house.
    pub fn raise(&mut self, frame: u32) {
        self.disguised = true;
        self.disguise_creation_frame = frame;
    }

    /// `UnitClass::ClearDisguise` additionally clears type and house.
    pub fn clear_unit(&mut self) {
        self.disguised = false;
        self.disguise_type = None;
        self.disguised_as_house = None;
    }

    /// The two native writers keep signed dword durations: UpdateDisguise
    /// `746AE7` uses Rules+1014, ReceiveDamage `70201A` uses `damage << 1`.
    pub fn block_reacquisition(&mut self, current_frame: u32, duration: i32) {
        self.reveal_timer.start(current_frame as i32, duration);
    }

    /// Techno701FCB..70202E after an admitted nonfatal Object result.
    /// The caller owns CanDisguise/!PermaDisguise admission. Unit746720
    /// clears identity as well as the raw flag; Infantry5227E5 and the
    /// base41C030 arm retain identity. The final damage operand is doubled
    /// as a wrapping signed dword even when this actor was already revealed.
    pub fn receive_damage_reveal(
        &mut self,
        current_frame: u32,
        modified_damage: i32,
        category: crate::map::entities::EntityCategory,
    ) {
        self.clear(category);
        self.block_reacquisition(current_frame, modified_damage.wrapping_shl(1));
    }

    /// The class ClearDisguise of a disguised object: Unit746720 clears
    /// identity as well as the raw flag; Infantry5227E5 and the base41C030
    /// arm drop only the flag. An undisguised object is left as it is.
    pub fn clear(&mut self, category: crate::map::entities::EntityCategory) {
        if self.disguised {
            if category == crate::map::entities::EntityCategory::Unit {
                self.clear_unit();
            } else {
                self.disguised = false;
            }
        }
    }

    /// Whether the re-disguise block is still running.
    pub fn reveal_blocks(&self, current_frame: u32) -> bool {
        !self.reveal_timer.expired(current_frame as i32)
    }

    /// `UnitClass::Fire_At @ 0x0074143E..0x00741471`: after a launched shot,
    /// a `DisguiseWhenStill=` Unit starts the blink at the current frame for
    /// the weapon's `DisguiseFakeBlinkTime=`. The intervening `+0x1F0` word
    /// is copied from a stack slot no reader takes.
    pub fn start_fire_blink(&mut self, current_frame: u32, duration: i32) {
        self.blink_timer.start(current_frame as i32, duration);
    }

    /// The blink's remaining frames: IsClearlyVisibleTo (`0x0070EE39..0x0070EE5D`)
    /// and Evaluate_Candidate (`0x006F84DE..0x006F8503`) read it alike.
    pub fn blink_remaining(&self, current_frame: u32) -> i32 {
        self.blink_timer.remaining(current_frame as i32)
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DisguiseRuntime {
    /// A fixture's state with every field given.
    pub fn from_raw_for_test(
        disguised: bool,
        disguise_creation_frame: u32,
        disguise_type: Option<InternedId>,
        disguised_as_house: Option<InternedId>,
        reveal_timer: CdTimer,
        blink_timer: CdTimer,
    ) -> Self {
        Self {
            disguised,
            disguise_creation_frame,
            disguise_type,
            disguised_as_house,
            reveal_timer,
            blink_timer,
        }
    }
}
