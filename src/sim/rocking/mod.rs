//! Authoritative body rocking: Techno70B280 impulses and70B570 updates.
//!
//! The four retained native binary32 words are the sole simulation state.
//! Keeping tiny nonzero rates matters: native damping can amplify them on the
//! next visit. Quantizing them to I16F16 first loses that gameplay branch.
//! Arithmetic uses the existing deterministic x87 numeric owners, not host
//! floating-point arithmetic. Native controls: unit_rocker_impulse.json and
//! unit_rocking_update.json. Drive/Ship slope state remains locomotor-owned.

pub mod impulse;
pub(crate) mod ion_blast;
pub mod rocking_system;
pub mod self_destruct;

#[cfg(all(test, tests_sim_p_s))]
#[path = "rocking_tests.rs"]
mod rocking_tests;

pub use impulse::{RockerImpulse, apply_rocker_impulse};
pub(crate) use rocking_system::{update, updates};

use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Ordering, X87Value,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RockingState {
    angle_sideways: NativeF32Bits,
    angle_forwards: NativeF32Bits,
    vel_sideways: NativeF32Bits,
    vel_forwards: NativeF32Bits,
}

impl Default for RockingState {
    fn default() -> Self {
        Self {
            angle_sideways: NativeF32Bits::POSITIVE_ZERO,
            angle_forwards: NativeF32Bits::POSITIVE_ZERO,
            vel_sideways: NativeF32Bits::POSITIVE_ZERO,
            vel_forwards: NativeF32Bits::POSITIVE_ZERO,
        }
    }
}

impl RockingState {
    /// Both axes at rest: no rate, and a positive-zero angle. The axis step
    /// of an ordinary visit (`0x0070B700`/`0x0070B963`) zeroes the angle of
    /// an axis without a rate and writes nothing else, so such a state keeps
    /// its words.
    pub(crate) fn at_rest(&self) -> bool {
        [
            (self.angle_sideways, self.vel_sideways),
            (self.angle_forwards, self.vel_forwards),
        ]
        .into_iter()
        .all(|(angle, rate)| {
            angle == NativeF32Bits::POSITIVE_ZERO
                && X::compare(load(rate), X::load_i32(0))
                    == crate::util::native_x87::X87Ordering::Equal
        })
    }

    /// Compatibility boundary only; simulation and pose consumers retain the
    /// native words. A value outside I16F16 saturates at this read boundary.
    pub fn angle_sideways(&self) -> SimFixed {
        fixed(self.angle_sideways)
    }
    pub fn angle_forwards(&self) -> SimFixed {
        fixed(self.angle_forwards)
    }
    #[cfg(test)]
    pub fn vel_sideways(&self) -> SimFixed {
        fixed(self.vel_sideways)
    }
    #[cfg(test)]
    pub fn vel_forwards(&self) -> SimFixed {
        fixed(self.vel_forwards)
    }

    pub fn angles_native(&self) -> [f32; 2] {
        [self.angle_sideways, self.angle_forwards].map(|word| f32::from_bits(word.bits()))
    }

    /// AngleSideways, AngleForwards, RateSideways, RateForwards, in native
    /// field order328/32C/330/334. Hash/save never quantize these words.
    pub fn native_bits(&self) -> [u32; 4] {
        [
            self.angle_sideways,
            self.angle_forwards,
            self.vel_sideways,
            self.vel_forwards,
        ]
        .map(NativeF32Bits::bits)
    }

    pub(crate) fn spin_for_crash(
        rocking: &mut Option<Box<Self>>,
        sideways: SimFixed,
        forwards: SimFixed,
    ) {
        let state = rocking.get_or_insert_with(Box::default);
        state.vel_sideways = fixed_word(sideways);
        state.vel_forwards = fixed_word(forwards);
    }

    /// Parasite629A46 writes sideways angle; ExitUnit62A869 clears it.
    /// Neither writer changes either angular rate.
    pub fn set_angle_sideways(&mut self, angle: SimFixed) {
        self.angle_sideways = fixed_word(angle);
    }

    /// Direct native rate writers replace only Techno+330. CaptureManager
    /// 471C78 uses a binary32 literal; quantizing through SimFixed would lose
    /// its value before the next ordinary RockingUpdate70B570 visit.
    pub(crate) fn set_vel_sideways_native(&mut self, velocity: NativeF32Bits) {
        self.vel_sideways = velocity;
    }

    /// Drive4B19F7 replaces Techno+334 with its binary32 pre-crush rate.
    pub(crate) fn set_vel_forwards_native(&mut self, velocity: NativeF32Bits) {
        self.vel_forwards = velocity;
    }

    /// Unit73B05B..73B06E, after Cell480CB0(-1) regardless of its return:
    /// FADD the overlay extra (stock binary32 `0x7F4E38`, +0.02), then FSTP
    /// Techno+334. Phobos replaces the constant with
    /// `CrushOverlayExtraForwardTilt`.
    /// Original numeric controls: unit_per_cell_overlay.json.
    pub(crate) fn recoil_after_overlay_crush(&mut self, extra: NativeF32Bits) {
        self.vel_forwards = store(X::add(load(self.vel_forwards), load(extra)));
    }

    /// Crush_Or_Prescatter_Cell's tail after crushing a Unit
    /// (`0x00741939..0x00741954`): FCOMP of Techno+334 with binary32 0.0
    /// (`0x007E1748`); on C3 (equal, either zero, or unordered) the store of
    /// binary32 -0.05 (`0xBD4CCCCD`). Phobos's `TiltsWhenCrushes.Vehicles`
    /// hook replaces the whole conditional with an unconditional authored
    /// rate; `force` selects that path.
    pub(crate) fn tilt_after_unit_crush(&mut self, rate: NativeF32Bits, force: bool) {
        if force {
            self.vel_forwards = rate;
            return;
        }
        let forwards = f32::from_bits(self.vel_forwards.bits());
        if forwards == 0.0 || forwards.is_nan() {
            self.vel_forwards = rate;
        }
    }

    /// Kratos `StandEffect::OnGScreenRender` (`StandEffect.cpp:791..824`):
    /// copy the master's tilt angles into this Stand, rotated into the Stand's
    /// body frame by the facing difference `stand - master`, and clear the
    /// Stand's own angular rates so its rocking integrator cannot drift.
    pub(crate) fn sync_tilt_from(
        &mut self,
        master_sideways: NativeF32Bits,
        master_forwards: NativeF32Bits,
        stand_facing: u16,
        master_facing: u16,
    ) {
        // Binary64 pi and 2*pi from gamemd's x87 constants.
        const PI_F64: NativeF64Bits = NativeF64Bits::from_bits(0x4009_21fb_5444_2d18);
        const TWO_PI_F64: NativeF64Bits = NativeF64Bits::from_bits(0x4019_21fb_5444_2d18);
        let mut forwards = load(master_forwards);
        let mut sideways = load(master_sideways);
        let stand_rad = X::load_f64(crate::util::direction_tables::radians_from_facing16(
            stand_facing,
        ))
        .expect("stand facing radians are finite");
        let master_rad = X::load_f64(crate::util::direction_tables::radians_from_facing16(
            master_facing,
        ))
        .expect("master facing radians are finite");
        let mut theta = X::sub(stand_rad, master_rad);
        let pi = X::load_f64(PI_F64).expect("pi is finite");
        let two_pi = X::load_f64(TWO_PI_F64).expect("two pi is finite");
        let negative_pi = X::neg(pi);
        while X::compare(theta, pi) == X87Ordering::Greater {
            theta = X::sub(theta, two_pi);
        }
        while X::compare(theta, negative_pi) == X87Ordering::Less {
            theta = X::add(theta, two_pi);
        }
        if X::compare(theta, X::load_i32(0)) != X87Ordering::Equal {
            let table = crate::util::retail_trig::TrigTable::embedded();
            let cos = table.cos_from_table(theta);
            let sin = table.sin_from_table(theta);
            let next_forwards = X::sub(X::mul(forwards, cos), X::mul(sideways, sin));
            let next_sideways = X::add(X::mul(forwards, sin), X::mul(sideways, cos));
            forwards = next_forwards;
            sideways = next_sideways;
        }
        self.angle_sideways = store(sideways);
        self.angle_forwards = store(forwards);
        self.vel_sideways = NativeF32Bits::POSITIVE_ZERO;
        self.vel_forwards = NativeF32Bits::POSITIVE_ZERO;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_angle_forwards_for_test(&mut self, angle: SimFixed) {
        self.angle_forwards = fixed_word(angle);
    }
    /// Retained binary32 angles I16F16 cannot hold, as RockingUpdate70B570
    /// leaves them; the setters above quantize through SimFixed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_angles_native_for_test(&mut self, [sideways, forwards]: [f32; 2]) {
        self.angle_sideways = NativeF32Bits::from_bits(sideways.to_bits());
        self.angle_forwards = NativeF32Bits::from_bits(forwards.to_bits());
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_neutral(&self) -> bool {
        self.angles_native()
            .iter()
            .all(|angle| angle.abs() <= 0.00002)
    }
}

fn fixed(word: NativeF32Bits) -> SimFixed {
    SimFixed::saturating_from_num(f32::from_bits(word.bits()))
}
fn fixed_word(value: SimFixed) -> NativeF32Bits {
    NativeF32Bits::from_bits(value.to_num::<f32>().to_bits())
}
pub(super) fn load(word: NativeF32Bits) -> X87Value {
    X::load_f32(word).expect("finite rocking state")
}
pub(super) fn double(bits: u64) -> X87Value {
    X::load_f64(NativeF64Bits::from_bits(bits)).unwrap()
}
pub(super) fn store(value: X87Value) -> NativeF32Bits {
    X::store_f32_masked_chop(value)
}
pub(super) fn absolute(value: X87Value) -> X87Value {
    if X::compare(value, X::load_i32(0)) == crate::util::native_x87::X87Ordering::Less {
        X::neg(value)
    } else {
        value
    }
}
