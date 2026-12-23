//! Hover locomotor runtime state, speed ramp, and altitude spring arithmetic.

use super::facing_class::FacingClass;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_kernel_math::native_xyz_distance;
use crate::sim::sim_geo::DriveCoord;
use crate::util::direction_tables::facing16_from_delta;
use crate::util::native_x87::{
    MaskedX87Chop53 as X, MaskedX87Ordering, MaskedX87Value, NativeF64Bits, distance_3d_leptons,
};

const FRAMES_PER_MINUTE: NativeF64Bits = NativeF64Bits::from_bits(0x408c_2000_0000_0000);
const EVEN_ID_BOB_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3ff1_9999_9999_999a);
const TWO_PI: NativeF64Bits = NativeF64Bits::from_bits(0x4019_21fb_5444_2d18);

/// Retained hover locomotor state.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct HoverRuntime {
    destination: Option<DriveCoord>,
    head: Option<DriveCoord>,
    facing: FacingClass,
    speed_request: NativeF64Bits,
    speed_current: NativeF64Bits,
    speed_mult: NativeF64Bits,
    bob_offset: NativeF64Bits,
    shove_turning: bool,
    shove_steps: i32,
    pushed: bool,
}

impl Default for HoverRuntime {
    fn default() -> Self {
        Self {
            destination: None,
            head: None,
            facing: FacingClass::new(0, 0),
            speed_request: NativeF64Bits::POSITIVE_ZERO,
            speed_current: NativeF64Bits::POSITIVE_ZERO,
            speed_mult: NativeF64Bits::ONE,
            bob_offset: NativeF64Bits::POSITIVE_ZERO,
            shove_turning: false,
            shove_steps: 0,
            pushed: false,
        }
    }
}

impl HoverRuntime {
    /// Rebuild the steering facing at twice the type's `ROT=`, heading 0.
    pub fn link(&mut self, rot: i32) {
        self.facing = FacingClass::new(0, rot.wrapping_mul(2));
    }

    pub fn head(&self) -> Option<DriveCoord> {
        self.head
    }

    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination
    }

    pub fn assign_destination(&mut self, destination: Option<DriveCoord>) {
        self.destination = destination;
    }

    /// Store the accepted head coordinate.
    pub fn set_head(&mut self, head: Option<DriveCoord>) {
        self.head = head;
    }

    pub fn clear_head(&mut self) {
        self.head = None;
    }

    pub fn take_head(&mut self) -> Option<DriveCoord> {
        self.head.take()
    }

    pub fn facing_current(&self, frame: u32) -> u16 {
        self.facing.current(frame)
    }

    pub fn speed_request(&self) -> NativeF64Bits {
        self.speed_request
    }

    pub fn speed_current(&self) -> NativeF64Bits {
        self.speed_current
    }

    pub fn speed_mult(&self) -> NativeF64Bits {
        self.speed_mult
    }

    pub fn bob_offset(&self) -> NativeF64Bits {
        self.bob_offset
    }

    pub fn request_full_speed(&mut self) {
        self.speed_request = NativeF64Bits::ONE;
    }

    pub fn request_is_positive(&self) -> bool {
        self.speed_request.bits() != 0 && self.speed_request.bits() >> 63 == 0
    }

    pub fn is_shove_turning(&self) -> bool {
        self.shove_turning
    }

    pub fn shove_steps(&self) -> i32 {
        self.shove_steps
    }

    pub fn begin_shove(&mut self, steps: i32) {
        self.shove_turning = true;
        self.shove_steps = steps;
    }

    pub fn stop_shove_turning(&mut self) {
        self.shove_turning = false;
    }

    pub fn pay_shove_steps(&mut self, paid: i32) {
        self.shove_steps -= paid;
        if self.shove_steps == 0 {
            self.shove_turning = false;
        }
    }

    pub fn is_pushed(&self) -> bool {
        self.pushed
    }

    pub fn clear_pushed(&mut self) {
        self.pushed = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_speed_request_for_test(&mut self, value: NativeF64Bits) {
        self.speed_request = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_shove_for_test(&mut self, turning: bool, steps: i32) {
        self.shove_turning = turning;
        self.shove_steps = steps;
    }

    pub fn is_moving(&self) -> bool {
        self.destination.is_some() || self.head.is_some()
    }

    /// A signed zero or NaN is stationary. Negative speeds and both
    /// infinities still count as motion while a destination or head is held.
    #[inline]
    pub fn is_moving_now(&self) -> bool {
        let magnitude = self.speed_request.bits() & !(1_u64 << 63);
        self.is_moving() && magnitude != 0 && magnitude <= 0x7ff0_0000_0000_0000
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn moving_for_test(destination: Option<DriveCoord>, request: NativeF64Bits) -> Self {
        Self {
            destination,
            speed_request: request,
            ..Self::default()
        }
    }

    pub fn stop_moving(&mut self) -> bool {
        if self.destination == self.head {
            return false;
        }
        self.destination = None;
        true
    }

    pub fn zero_speeds(&mut self) {
        self.speed_request = NativeF64Bits::POSITIVE_ZERO;
        self.speed_current = NativeF64Bits::POSITIVE_ZERO;
    }

    pub fn step_leptons(&self, foot_speed: i32) -> i32 {
        X::ftol_i32_low_masked(X::mul(X::load_i32(foot_speed), load(self.speed_current)))
    }

    pub fn choose_request(&mut self, foot: DriveCoord, head: DriveCoord, airborne: bool, frame: u32) {
        let desired = facing16_from_delta(head.x.wrapping_sub(foot.x), head.y.wrapping_sub(foot.y));
        if self.pushed {
            self.facing.snap(desired, frame);
        } else {
            self.facing.set(desired, frame);
        }
        let turn = (self.facing.current(frame).wrapping_sub(desired) as i16).unsigned_abs();
        if !(self.pushed || (airborne && turn <= 0x2000)) {
            self.speed_request = NativeF64Bits::POSITIVE_ZERO;
            return;
        }
        let near = match self.destination {
            None => distance_3d_leptons([foot.x, foot.y, foot.z], [head.x, head.y, head.z]) < 0x100,
            Some(destination) => {
                native_xyz_distance(
                    foot.x.wrapping_sub(destination.x),
                    foot.y.wrapping_sub(destination.y),
                    foot.z.wrapping_sub(destination.z),
                ) < 0x100
            }
        };
        if near {
            self.speed_request = NativeF64Bits::HALF;
        } else {
            self.speed_request = NativeF64Bits::ONE;
            if self.pushed {
                self.speed_current = NativeF64Bits::ONE;
            }
        }
    }

    pub fn ramp_speed(&mut self, boost: bool, rules: &RuleSet) {
        use MaskedX87Ordering::{Greater, Less, Unordered};
        let zero = X::load_i32(0);
        let one = load(NativeF64Bits::ONE);
        if X::compare(load(self.speed_request), zero) == Greater {
            self.speed_mult = if boost {
                rules.general.hover_boost
            } else {
                NativeF64Bits::ONE
            };
        }
        let mut target = X::mul(load(self.speed_mult), load(self.speed_request));
        if matches!(X::compare(one, target), Less | Unordered) {
            target = one;
        }
        if X::compare(target, load(self.speed_current)) == Greater {
            let raised = X::add(
                reciprocal_minutes(rules.general.hover_acceleration),
                load(self.speed_current),
            );
            self.speed_current = store(if matches!(X::compare(raised, target), Less | Unordered) {
                raised
            } else {
                target
            });
        }
        if matches!(
            X::compare(target, load(self.speed_current)),
            Less | Unordered
        ) {
            let lowered = X::sub(
                load(self.speed_current),
                reciprocal_minutes(rules.general.hover_brake),
            );
            self.speed_current = store(if X::compare(lowered, zero) == Greater {
                lowered
            } else {
                zero
            });
        }
    }

    pub fn altitude_step(
        &mut self,
        height: i32,
        climbing: bool,
        id: i32,
        frame: i32,
        powered: bool,
        rules: &RuleSet,
    ) -> i32 {
        let general = &rules.general;
        let hover_height = general.hover_height;
        let lift_height = if climbing {
            height.wrapping_sub(hover_height)
        } else {
            height
        };
        let resting = X::ftol_i32_low_masked(X::add(X::load_i32(height), load(self.bob_offset)));
        let scale = load(if id & 1 != 0 {
            NativeF64Bits::ONE
        } else {
            EVEN_ID_BOB_SCALE
        });
        let period = X::mul(
            X::mul(scale, load(general.hover_bob)),
            load(FRAMES_PER_MINUTE),
        );
        let counter = frame.wrapping_add(id.wrapping_mul(2));
        let remainder = counter
            .checked_rem(X::ftol_i32_low_masked(period))
            .unwrap_or(0);
        let phase = X::div(X::mul(X::load_i32(remainder), load(TWO_PI)), period);
        let sine = MaskedX87Value::from(
            crate::util::retail_trig::TrigTable::embedded().sin_from_table(phase),
        );
        let mut visible = X::ftol_i32_low_masked(X::add(X::add(sine, sine), X::load_i32(resting)));
        if visible < 0 {
            self.bob_offset = NativeF64Bits::POSITIVE_ZERO;
            visible = 0;
        }
        let gravity = X::load_i32(general.gravity);
        if lift_height < hover_height {
            if powered {
                let cruise = X::load_i32(hover_height);
                let deficit = X::sub(X::add(cruise, cruise), X::load_i32(lift_height));
                let lift = X::mul(X::div(deficit, cruise), gravity);
                self.bob_offset = store(X::add(lift, load(self.bob_offset)));
            }
            if lift_height < hover_height / 4 {
                self.bob_offset = store(X::add(
                    X::load_i32(general.gravity / 3),
                    load(self.bob_offset),
                ));
            }
        }
        let settled = X::sub(load(self.bob_offset), gravity);
        self.bob_offset = store(X::mul(settled, load(general.hover_dampen)));
        visible
    }
}

fn reciprocal_minutes(minutes: NativeF64Bits) -> MaskedX87Value {
    X::div(
        load(NativeF64Bits::ONE),
        X::mul(load(minutes), load(FRAMES_PER_MINUTE)),
    )
}

fn load(bits: NativeF64Bits) -> MaskedX87Value {
    X::load_f64(bits)
}

fn store(value: MaskedX87Value) -> NativeF64Bits {
    X::store_f64_masked_chop(value)
}
