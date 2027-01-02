//! Veterancy component state, rank sampling, ability predicates, and
//! deterministic experience accumulation math.

use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{Ability, ObjectType};
use crate::sim::flashing_state::Flashing;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

/// Rank ids, in evaluation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VeterancyRank {
    Rookie,
    Veteran,
    Elite,
}

/// Rank projection value for a rookie.
pub const RANK_ROOKIE_U16: u16 = 0;
/// Rank projection value for a veteran.
pub const RANK_VETERAN_U16: u16 = 100;
/// Rank projection value for an elite.
pub const RANK_ELITE_U16: u16 = 200;

/// Single-precision threshold for Veteran (1.0f).
const VETERAN_THRESHOLD_BITS: u32 = 0x3F80_0000;
/// Single-precision threshold for Elite (2.0f).
const ELITE_THRESHOLD_BITS: u32 = 0x4000_0000;

/// Cached rank-level codes.
pub const LEVEL_ELITE: i8 = 0;
pub const LEVEL_VETERAN: i8 = 1;
pub const LEVEL_ROOKIE: i8 = 2;
/// Unsampled initial cache value.
pub const LEVEL_UNSAMPLED: i8 = -1;

/// One promotion announced by a techno's per-tick update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Promotion {
    Veteran,
    Elite,
}

/// Per-entity veterancy accumulator (stored as exact IEEE-754 f32 bits) and
/// last-sampled rank cache for crossing detection.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Veterancy {
    raw: NativeF32Bits,
    rank_cache: i8,
}

impl Default for Veterancy {
    fn default() -> Self {
        Self::new(RANK_ROOKIE_U16)
    }
}

impl Veterancy {
    /// A new object's veterancy at an explicit rank, never sampled.
    pub fn new(rank_u16: u16) -> Self {
        Self {
            raw: raw_for_rank(rank_u16),
            rank_cache: LEVEL_UNSAMPLED,
        }
    }

    pub fn raw(&self) -> NativeF32Bits {
        self.raw
    }

    pub fn rank_cache(&self) -> i8 {
        self.rank_cache
    }

    pub fn rank(&self) -> u16 {
        rank_u16(self.raw)
    }

    pub fn rank_kind(&self) -> VeterancyRank {
        rank_of(self.raw)
    }

    pub fn set_from_percent(&mut self, percent: i32) {
        self.raw = raw_from_percent(percent);
    }

    pub fn inherit(&mut self, from: &Veterancy) {
        self.inherit_raw(from.raw);
    }

    pub fn inherit_raw(&mut self, raw: NativeF32Bits) {
        self.raw = raw;
    }

    pub fn set_elite(&mut self) {
        self.raw = NativeF32Bits::from_bits(ELITE_THRESHOLD_BITS);
    }

    pub fn set_veteran(&mut self) {
        self.raw = NativeF32Bits::from_bits(VETERAN_THRESHOLD_BITS);
    }

    pub fn set_rookie(&mut self) {
        self.raw = NativeF32Bits::POSITIVE_ZERO;
    }

    /// Sets the rank outright, as VeterancyStruct's SetRookie, SetVeteran and
    /// SetElite do; the next AI_Update sample announces a promotion as it does
    /// for a crate's.
    pub fn set_rank(&mut self, rank: VeterancyRank) {
        match rank {
            VeterancyRank::Rookie => self.set_rookie(),
            VeterancyRank::Veteran => self.set_veteran(),
            VeterancyRank::Elite => self.set_elite(),
        }
    }

    pub fn sample_promotion(
        &mut self,
        flashing: &mut Flashing,
        elite_flash_timer: i32,
    ) -> Option<Promotion> {
        if !self.rank_changed() {
            return None;
        }
        let prev = self.rank_cache;
        let curr = veterancy_level(self.raw);
        self.rank_cache = curr;
        if prev == LEVEL_UNSAMPLED {
            return None;
        }
        match curr {
            LEVEL_ELITE => {
                flashing.start(elite_flash_timer);
                Some(Promotion::Elite)
            }
            LEVEL_VETERAN => Some(Promotion::Veteran),
            _ => None,
        }
    }

    pub fn rank_changed(&self) -> bool {
        self.rank_cache != veterancy_level(self.raw)
    }

    pub fn award_kill(
        &mut self,
        recipient_cost: i32,
        points: i32,
        trainable: bool,
        veteran_ratio: f64,
        veteran_cap: f64,
    ) {
        if !trainable || points <= 0 || recipient_cost <= 0 {
            return;
        }
        self.raw = accumulate(self.raw, recipient_cost, points, veteran_ratio, veteran_cap);
    }

    pub fn level(&self) -> i8 {
        veterancy_level(self.raw)
    }

    pub fn store_level(&mut self, level: i8) {
        self.rank_cache = level;
    }

    /// Phobos `SpawnManagerClass_AI_PromoteSpawns @ 0x6B7282`'s
    /// `VeterancyStruct::Add(owner - child)`: when this object's veterancy is
    /// below the owner's, add the difference under the ambient 53-bit x87
    /// word, cap at `[General] VeteranCap` and store the narrowed `f32`. The
    /// rank cache stays untouched so the next `AI_Update` sample announces
    /// the crossing.
    pub fn promote_toward(&mut self, owner: NativeF32Bits, veteran_cap: f64) {
        use crate::util::native_x87::{MaskedX87Chop53 as M, MaskedX87Ordering, NativeF64Bits};
        if !(f32::from_bits(self.raw.bits()) < f32::from_bits(owner.bits())) {
            return;
        }
        let difference = M::sub(M::load_f32(owner), M::load_f32(self.raw));
        let cap = M::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let sum = M::add(difference, M::load_f32(self.raw));
        let stored = if M::compare(sum, cap) == MaskedX87Ordering::Less {
            sum
        } else {
            cap
        };
        self.raw = M::store_f32_masked_chop(stored);
    }

    pub fn add_ares_kill_experience(
        &mut self,
        recipient_cost: i32,
        weighted: i32,
        veteran_ratio: f64,
        veteran_cap: f64,
    ) {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        if recipient_cost == 0 || weighted <= 0 {
            return;
        }
        let quotient = X87::div(
            X87::load_i32(weighted),
            X87::mul(
                X87::load_i32(recipient_cost),
                X87::load_f64(NativeF64Bits::from_bits(veteran_ratio.to_bits())),
            ),
        );
        let sum = X87::add(quotient, X87::load_f32(self.raw));
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(sum, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            sum
        };
        self.raw = X87::store_f32_masked_chop(stored);
        if X87::compare(
            X87::load_f32(self.raw),
            X87::load_f64(NativeF64Bits::POSITIVE_ZERO),
        ) == MaskedX87Ordering::Less
        {
            self.raw = NativeF32Bits::POSITIVE_ZERO;
        }
    }

    pub fn apply_academy_bonus(
        &mut self,
        bonus: crate::util::native_x87::NativeF64Bits,
        veteran_cap: f64,
    ) {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        let bonus = X87::load_f64(bonus);
        if X87::compare(bonus, X87::load_f32(self.raw)) != MaskedX87Ordering::Greater {
            return;
        }
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(bonus, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            bonus
        };
        self.raw = X87::store_f32_masked_chop(stored);
    }

    pub fn add_promotion_experience(
        &mut self,
        experience: crate::util::native_x87::NativeF64Bits,
        veteran_cap: f64,
    ) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        let zero = X87::load_f64(NativeF64Bits::POSITIVE_ZERO);
        let experience = X87::load_f64(experience);
        if X87::compare(experience, zero) == MaskedX87Ordering::Equal {
            return false;
        }
        let sum = X87::add(experience, X87::load_f32(self.raw));
        let floored = if X87::compare(zero, sum) == MaskedX87Ordering::Greater {
            zero
        } else {
            sum
        };
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(floored, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            floored
        };
        self.raw = X87::store_f32_masked_chop(stored);
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Veterancy {
    pub fn set_rank_for_test(&mut self, rank_u16: u16) {
        self.raw = raw_for_rank(rank_u16);
    }

    pub fn set_raw_for_test(&mut self, raw: NativeF32Bits) {
        self.raw = raw;
    }

    pub fn set_rank_cache_for_test(&mut self, rank_cache: i8) {
        self.rank_cache = rank_cache;
    }
}

pub fn rank_of(raw: NativeF32Bits) -> VeterancyRank {
    let value = f32::from_bits(raw.bits());
    if value >= f32::from_bits(ELITE_THRESHOLD_BITS) {
        VeterancyRank::Elite
    } else if value >= f32::from_bits(VETERAN_THRESHOLD_BITS) {
        VeterancyRank::Veteran
    } else {
        VeterancyRank::Rookie
    }
}

pub fn rank_u16(raw: NativeF32Bits) -> u16 {
    match rank_of(raw) {
        VeterancyRank::Rookie => RANK_ROOKIE_U16,
        VeterancyRank::Veteran => RANK_VETERAN_U16,
        VeterancyRank::Elite => RANK_ELITE_U16,
    }
}

pub fn rank_from_u16(rank_u16: u16) -> VeterancyRank {
    if rank_u16 >= RANK_ELITE_U16 {
        VeterancyRank::Elite
    } else if rank_u16 >= RANK_VETERAN_U16 {
        VeterancyRank::Veteran
    } else {
        VeterancyRank::Rookie
    }
}

pub fn veterancy_level(raw: NativeF32Bits) -> i8 {
    match rank_of(raw) {
        VeterancyRank::Elite => LEVEL_ELITE,
        VeterancyRank::Veteran => LEVEL_VETERAN,
        VeterancyRank::Rookie => LEVEL_ROOKIE,
    }
}

pub fn raw_for_rank(rank_u16: u16) -> NativeF32Bits {
    if rank_u16 >= RANK_ELITE_U16 {
        NativeF32Bits::from_bits(ELITE_THRESHOLD_BITS)
    } else if rank_u16 >= RANK_VETERAN_U16 {
        NativeF32Bits::from_bits(VETERAN_THRESHOLD_BITS)
    } else {
        NativeF32Bits::POSITIVE_ZERO
    }
}

pub fn raw_from_percent(percent: i32) -> NativeF32Bits {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};

    let scale = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B))
        .expect("the native percent scale is finite");
    X87Chop53::store_f32(X87Chop53::mul(X87Chop53::load_i32(percent), scale))
        .expect("every signed i32 percentage fits in a finite single")
}

pub fn raw_is_veteran(raw: NativeF32Bits) -> bool {
    let value = f32::from_bits(raw.bits());
    (1.0..2.0).contains(&value)
}

pub fn raw_is_rookie(raw: NativeF32Bits) -> bool {
    let value = f32::from_bits(raw.bits());
    (0.0..1.0).contains(&value)
}

pub fn raw_is_negative(raw: NativeF32Bits) -> bool {
    f32::from_bits(raw.bits()) < 0.0
}

pub fn raw_is_elite(raw: NativeF32Bits) -> bool {
    f32::from_bits(raw.bits()) >= 2.0
}

pub fn has_weapon_ability(rank: VeterancyRank, object: &ObjectType, ability: Ability) -> bool {
    match rank {
        VeterancyRank::Rookie => false,
        VeterancyRank::Veteran => object.veteran_abilities.has(ability),
        VeterancyRank::Elite => {
            object.veteran_abilities.has(ability) || object.elite_abilities.has(ability)
        }
    }
}

pub fn is_crusher(rank: VeterancyRank, object: &ObjectType) -> bool {
    object.crusher || has_weapon_ability(rank, object, Ability::Crusher)
}

pub fn holds_c4(rank: VeterancyRank, object: &ObjectType) -> bool {
    object.c4 || has_weapon_ability(rank, object, Ability::C4)
}

pub fn ftol_scale(value: i32, multiplier: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
    X::ftol_i32_low_masked(X::mul(
        X::load_i32(value),
        X::load_f64(NativeF64Bits::from_bits(multiplier.to_bits())),
    ))
}

pub fn current_type_speed(
    type_speed: i32,
    house_bonus: crate::util::native_x87::NativeF32Bits,
    speed_multiplier: crate::util::native_x87::NativeF64Bits,
    veteran_speed: Option<f64>,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};
    let speed = if house_bonus == NativeF32Bits::ONE && speed_multiplier == NativeF64Bits::ONE {
        type_speed
    } else {
        X::ftol_i32_low_masked(X::mul(
            X::mul(X::load_i32(type_speed), X::load_f32(house_bonus)),
            X::load_f64(speed_multiplier),
        ))
    };
    veteran_speed.map_or(speed, |veteran_speed| ftol_scale(speed, veteran_speed))
}

pub fn locomotor_consults_current_speed(kind: Option<LocomotorKind>) -> bool {
    !matches!(
        kind,
        Some(LocomotorKind::Fly | LocomotorKind::Jumpjet | LocomotorKind::Rocket)
    )
}

pub fn mover_speed_leptons_per_second(
    raw_type_speed: i32,
    loco_kind: Option<LocomotorKind>,
    rank: VeterancyRank,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    house_bonus: crate::util::native_x87::NativeF32Bits,
    speed_multiplier: crate::util::native_x87::NativeF64Bits,
    max_speed: impl FnOnce(i32) -> i32,
) -> SimFixed {
    let type_speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(raw_type_speed);
    mover_speed_leptons_per_second_from_type_leptons(
        type_speed,
        loco_kind,
        rank,
        object,
        veteran_speed,
        house_bonus,
        speed_multiplier,
        max_speed,
    )
}

/// [`mover_speed_leptons_per_second`] when the caller already holds the native
/// whole-lepton Type+678 speed. Phobos' Tunnel speed hook writes
/// `SubterraneanSpeed` there and calls `GetCurrentSpeed`, so it must not run
/// through the percent conversion again.
pub fn mover_speed_leptons_per_second_from_type_leptons(
    type_speed: i32,
    loco_kind: Option<LocomotorKind>,
    rank: VeterancyRank,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    house_bonus: crate::util::native_x87::NativeF32Bits,
    speed_multiplier: crate::util::native_x87::NativeF64Bits,
    max_speed: impl FnOnce(i32) -> i32,
) -> SimFixed {
    let speed = match object {
        Some(object) if locomotor_consults_current_speed(loco_kind) => current_type_speed(
            max_speed(type_speed),
            house_bonus,
            speed_multiplier,
            has_weapon_ability(rank, object, Ability::Faster).then_some(veteran_speed),
        ),
        _ => type_speed,
    };
    // Leptons/second saturates where native's integer has no ceiling; only a
    // factor product past 2184 leptons per frame reaches it.
    SimFixed::saturating_from_num(i64::from(speed) * 15)
}

pub fn veteran_sight_cells(sight: i32, sight_ability: bool, veteran_sight: f64) -> i32 {
    if sight_ability && veteran_sight != 0.0 {
        ftol_scale(sight, veteran_sight)
    } else {
        sight
    }
}

pub fn self_heal_interval_frames(repair_rate_minutes: f64) -> i32 {
    crate::rules::ruleset::native_minutes_to_frames(repair_rate_minutes)
}

pub fn kill_award_points(
    victim_cost: i32,
    victim_rank: VeterancyRank,
    killer_is_ally: bool,
) -> i32 {
    if killer_is_ally || victim_cost <= 0 {
        return 0;
    }
    match victim_rank {
        VeterancyRank::Rookie => victim_cost,
        VeterancyRank::Veteran => victim_cost.saturating_mul(2),
        VeterancyRank::Elite => victim_cost.saturating_mul(3),
    }
}

pub fn accumulate(
    raw: NativeF32Bits,
    recipient_cost: i32,
    points: i32,
    veteran_ratio: f64,
    veteran_cap: f64,
) -> NativeF32Bits {
    use crate::util::native_x87::{MaskedX87Chop53 as M, MaskedX87Ordering, NativeF64Bits};
    if points <= 0 {
        return raw;
    }
    let cap = M::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
    let denominator = M::mul(
        M::load_i32(recipient_cost),
        M::load_f64(NativeF64Bits::from_bits(veteran_ratio.to_bits())),
    );
    let delta = M::div(M::load_i32(points), denominator);
    let sum = M::add(delta, M::load_f32(raw));
    let stored = if M::compare(sum, cap) == MaskedX87Ordering::Less {
        sum
    } else {
        cap
    };
    M::store_f32_masked_chop(stored)
}
