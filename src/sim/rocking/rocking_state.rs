//! State that `rocking` owns.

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
    /// A fixture's four native words.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_native_for_test(
        angle_sideways: NativeF32Bits,
        angle_forwards: NativeF32Bits,
        vel_sideways: NativeF32Bits,
        vel_forwards: NativeF32Bits,
    ) -> Self {
        Self {
            angle_sideways,
            angle_forwards,
            vel_sideways,
            vel_forwards,
        }
    }

    /// Techno70B280's impulse stores both rates.
    pub fn kick(&mut self, vel_forwards: NativeF32Bits, vel_sideways: NativeF32Bits) {
        self.vel_forwards = vel_forwards;
        self.vel_sideways = vel_sideways;
    }

    /// An ion blast tilts both angles.
    pub fn tilt(&mut self, angle_sideways: NativeF32Bits, angle_forwards: NativeF32Bits) {
        self.angle_sideways = angle_sideways;
        self.angle_forwards = angle_forwards;
    }

    /// Both axes at rest: no rate, and a positive-zero angle. The axis step
    /// of an ordinary visit (`0x0070B700`/`0x0070B963`) zeroes the angle of
    /// an axis without a rate and writes nothing else, so such a state keeps
    /// its words.
    pub fn at_rest(&self) -> bool {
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn vel_sideways(&self) -> SimFixed {
        fixed(self.vel_sideways)
    }
    #[cfg(any(test, feature = "test-support"))]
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

    /// Kratos `StandEffect::OnGScreenRender` (`StandEffect.cpp:791..824`):
    /// copy the master's tilt angles into this Stand, rotated into the Stand's
    /// body frame by the facing difference `stand - master`, and clear the
    /// Stand's own angular rates so its rocking integrator cannot drift.
    pub fn sync_tilt_from(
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

    pub fn spin_for_crash(rocking: &mut Option<Box<Self>>, sideways: SimFixed, forwards: SimFixed) {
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
    pub fn set_vel_sideways_native(&mut self, velocity: NativeF32Bits) {
        self.vel_sideways = velocity;
    }

    /// Drive4B19F7 replaces Techno+334 with its binary32 pre-crush rate.
    pub fn set_vel_forwards_native(&mut self, velocity: NativeF32Bits) {
        self.vel_forwards = velocity;
    }

    /// Unit73B05B..73B06E, after Cell480CB0(-1) regardless of its return:
    /// FADD the overlay extra (stock binary32 `0x7F4E38`, +0.02), then FSTP
    /// Techno+334. Phobos replaces the constant with
    /// `CrushOverlayExtraForwardTilt`.
    /// Original numeric controls: unit_per_cell_overlay.json.
    pub fn recoil_after_overlay_crush(&mut self, extra: NativeF32Bits) {
        self.vel_forwards = store(X::add(load(self.vel_forwards), load(extra)));
    }

    /// Crush_Or_Prescatter_Cell's tail after crushing a Unit
    /// (`0x00741939..0x00741954`): FCOMP of Techno+334 with binary32 0.0
    /// (`0x007E1748`); on C3 (equal, either zero, or unordered) the store of
    /// binary32 -0.05 (`0xBD4CCCCD`). Phobos's `TiltsWhenCrushes.Vehicles`
    /// hook replaces the whole conditional with an unconditional authored
    /// rate; `force` selects that path.
    pub fn tilt_after_unit_crush(&mut self, rate: NativeF32Bits, force: bool) {
        if force {
            self.vel_forwards = rate;
            return;
        }
        let forwards = f32::from_bits(self.vel_forwards.bits());
        if forwards == 0.0 || forwards.is_nan() {
            self.vel_forwards = rate;
        }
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

pub fn fixed(word: NativeF32Bits) -> SimFixed {
    SimFixed::saturating_from_num(f32::from_bits(word.bits()))
}

pub fn fixed_word(value: SimFixed) -> NativeF32Bits {
    NativeF32Bits::from_bits(value.to_num::<f32>().to_bits())
}

pub fn load(word: NativeF32Bits) -> X87Value {
    X::load_f32(word).expect("finite rocking state")
}

pub fn store(value: X87Value) -> NativeF32Bits {
    X::store_f32_masked_chop(value)
}

pub fn double(bits: u64) -> X87Value {
    X::load_f64(NativeF64Bits::from_bits(bits)).unwrap()
}

pub fn absolute(value: X87Value) -> X87Value {
    if X::compare(value, X::load_i32(0)) == crate::util::native_x87::X87Ordering::Less {
        X::neg(value)
    } else {
        value
    }
}

pub const PI4: NativeF32Bits = NativeF32Bits::from_bits(0x3f49_0fdb);

pub const PI2: NativeF32Bits = NativeF32Bits::from_bits(0x3fc9_0fdb);

pub const PI10: NativeF32Bits = NativeF32Bits::from_bits(0x3ea0_d97c);

pub const BASE: NativeF32Bits = NativeF32Bits::from_bits(0x3b03_126f); //7F4E70

/// Pure caller inputs, not competing per-entity state. Production has no
/// DirectRocker-link writer yet; native controls supply that branch.
#[derive(Debug, Clone, Copy)]
pub struct RockingUpdateInputs {
    pub direct_rocker_linked: bool,
    pub is_foot: bool,
    pub crush_slowdown: bool,
    pub sinking: bool,
    pub crashing: bool,
    pub balloon_hover: bool,
    pub body_facing: u16,
    pub fallback: NativeF32Bits,
}

pub fn gt(left: X87Value, right: X87Value) -> bool {
    X::compare(left, right) == X87Ordering::Greater
}

pub fn lt(left: X87Value, right: X87Value) -> bool {
    X::compare(left, right) == X87Ordering::Less
}

///70B700/70B963. The two axes share control flow but deliberately differ
/// at their stored-sum comparison and unlinked damping branches.
pub fn advance_axis(
    angle: &mut NativeF32Bits,
    rate: &mut NativeF32Bits,
    sideways: bool,
    cap: NativeF32Bits,
    linked: bool,
    fallback: NativeF32Bits,
) {
    let previous = load(*angle);
    let epsilon = double(0x3ef4_f8b5_88e3_68f1);
    let was_positive = gt(previous, epsilon);
    let was_negative = lt(previous, X::neg(epsilon));
    let out_of_range = gt(previous, load(PI2)) || lt(previous, X::neg(load(PI2)));
    if X::compare(load(*rate), X::load_i32(0)) == X87Ordering::Equal {
        *angle = NativeF32Bits::POSITIVE_ZERO;
    } else {
        let sum = X::add(load(*rate), previous);
        *angle = store(sum);
        // Sideways compares its retained x87 sum; forwards reloads the FST
        // local at70BA23. Adjacent-float controls distinguish these paths.
        let compared_sum = if sideways { sum } else { load(*angle) };
        if !linked
            && !out_of_range
            && ((gt(compared_sum, load(cap)) && lt(previous, load(cap)))
                || (lt(compared_sum, X::neg(load(cap))) && gt(previous, X::neg(load(cap)))))
        {
            *angle = if gt(compared_sum, load(cap)) {
                cap
            } else {
                NativeF32Bits::from_bits(cap.bits() ^ 0x8000_0000)
            };
            *rate = NativeF32Bits::POSITIVE_ZERO;
        }
        let velocity = load(*rate);
        let next = if was_positive {
            if linked && !out_of_range {
                X::sub(velocity, X::mul(load(fallback), load(BASE)))
            } else if out_of_range {
                X::add(velocity, load(BASE))
            } else if sideways && gt(velocity, X::load_i32(0)) {
                X::sub(velocity, load(BASE))
            } else {
                X::sub(velocity, double(0x3f74_7ae1_5800_0000)) //7F4E68
            }
        } else if linked && !out_of_range {
            X::add(velocity, X::mul(load(fallback), load(BASE)))
        } else if out_of_range {
            X::sub(velocity, load(BASE))
        } else if sideways && lt(velocity, X::load_i32(0)) {
            X::add(velocity, load(BASE))
        } else {
            X::add(velocity, double(0x3f74_7ae1_5800_0000))
        };
        *rate = store(next);
    }
    if (was_positive && lt(load(*angle), epsilon))
        || (was_negative && gt(load(*angle), X::neg(epsilon)))
    {
        *angle = NativeF32Bits::POSITIVE_ZERO;
        *rate = NativeF32Bits::POSITIVE_ZERO;
    }
}

pub fn advance_state(state: &mut RockingState, inputs: RockingUpdateInputs) -> bool {
    //70B5AE: retained ship sinking precedes crash and ordinary branches.
    if inputs.sinking {
        if lt(absolute(load(state.angle_forwards)), load(PI4)) {
            let sector = crate::util::direction_tables::dir_from_facing16(inputs.body_facing);
            let previous = load(state.angle_forwards);
            let delta = double(0x3f84_7ae1_47ae_147b); //7E3808, double0.01
            state.angle_forwards = store(if sector == 0 || sector > 5 {
                X::sub(previous, delta)
            } else {
                X::add(previous, delta)
            });
        }
        return false;
    }
    if inputs.crashing {
        advance_crash_spin(state, inputs.balloon_hover);
        return false;
    }
    advance_axis(
        &mut state.angle_sideways,
        &mut state.vel_sideways,
        true,
        PI4,
        inputs.direct_rocker_linked,
        inputs.fallback,
    );
    let cap = if inputs.is_foot && inputs.crush_slowdown {
        PI10
    } else {
        PI4
    };
    advance_axis(
        &mut state.angle_forwards,
        &mut state.vel_forwards,
        false,
        cap,
        inputs.direct_rocker_linked,
        inputs.fallback,
    );
    needs_damage(state)
}

///70B63D crash branch. It integrates retained rates without damping and
/// returns before ordinary wide-angle damage. BalloonHover clamps each
/// angle from below and only sideways from above.
pub fn advance_crash_spin(state: &mut RockingState, balloon_hover: bool) {
    state.angle_forwards = store(X::add(load(state.vel_forwards), load(state.angle_forwards)));
    state.angle_sideways = store(X::add(load(state.vel_sideways), load(state.angle_sideways)));
    if balloon_hover {
        let negative = X::neg(load(PI4));
        if lt(load(state.angle_forwards), negative) {
            state.angle_forwards = NativeF32Bits::from_bits(PI4.bits() ^ 0x8000_0000);
        }
        if lt(load(state.angle_sideways), negative) {
            state.angle_sideways = NativeF32Bits::from_bits(PI4.bits() ^ 0x8000_0000);
        } else if !lt(load(state.angle_sideways), load(PI4)) {
            state.angle_sideways = PI4;
        }
    }
}

pub fn needs_damage(state: &RockingState) -> bool {
    [state.angle_sideways, state.angle_forwards]
        .into_iter()
        .any(|angle| {
            X::compare(load(angle), load(NativeF32Bits::from_bits(0x4049_0fdb)))
                == X87Ordering::Greater
                || X::compare(load(angle), load(NativeF32Bits::from_bits(0xc049_0fdb)))
                    == X87Ordering::Less
        })
}
