//! State that `aircraft::kratos_attitude` owns.

use crate::util::native_x87::NativeF32Bits;

fn zero_angle_bits() -> NativeF32Bits {
    NativeF32Bits::POSITIVE_ZERO
}

/// Keep the saved wire layout byte- and schema-compatible with the previous
/// raw `f32` fields while the runtime holds exact native bit patterns.
mod native_f32_serde {
    use super::NativeF32Bits;

    pub fn serialize<S>(bits: &NativeF32Bits, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_f32(f32::from_bits(bits.bits()))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<NativeF32Bits, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        <f32 as serde::Deserialize>::deserialize(deserializer)
            .map(|value| NativeF32Bits::from_bits(value.to_bits()))
    }
}

/// Kratos `AircraftAttitude` per-object runtime state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "KratosAircraftAttitude")]
pub struct KratosAircraftAttitude {
    /// `PitchAngle` (Kratos component member), retained as native binary32 bits.
    #[serde(with = "native_f32_serde", default = "zero_angle_bits")]
    pitch: NativeF32Bits,
    /// `_targetAngle`.
    #[serde(with = "native_f32_serde", default = "zero_angle_bits")]
    target: NativeF32Bits,
    /// Retained `_location` snapshot, `[X, Y, Z]` leptons.
    #[serde(default)]
    pub location: [i32; 3],
    /// Interned id index the state was set up for; a type change resets it
    /// like Kratos `ExtChanged -> Setup`.
    #[serde(default)]
    pub type_ref: u32,
}

impl Default for KratosAircraftAttitude {
    fn default() -> Self {
        Self {
            pitch: NativeF32Bits::POSITIVE_ZERO,
            target: NativeF32Bits::POSITIVE_ZERO,
            location: [0; 3],
            type_ref: 0,
        }
    }
}

impl KratosAircraftAttitude {
    /// Kratos `Setup` for the type `type_ref` at `location`: level pitch and
    /// target, as a new object or a type change (`ExtChanged`) starts.
    pub const fn setup(location: [i32; 3], type_ref: u32) -> Self {
        Self {
            pitch: NativeF32Bits::POSITIVE_ZERO,
            target: NativeF32Bits::POSITIVE_ZERO,
            location,
            type_ref,
        }
    }

    /// Level the pitch (a carried, dead or destination-less aircraft).
    pub fn level(&mut self) {
        self.pitch = NativeF32Bits::POSITIVE_ZERO;
    }

    /// The pitch and its target, which the per-frame smoothing and the head
    /// update (`UpdateHeadToCoord`) write together.
    pub fn pitch_and_target_mut(&mut self) -> (&mut NativeF32Bits, &mut NativeF32Bits) {
        (&mut self.pitch, &mut self.target)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_radians(pitch: f32, target: f32, location: [i32; 3], type_ref: u32) -> Self {
        Self {
            pitch: NativeF32Bits::from_bits(pitch.to_bits()),
            target: NativeF32Bits::from_bits(target.to_bits()),
            location,
            type_ref,
        }
    }

    pub fn pitch_radians(&self) -> f32 {
        f32::from_bits(self.pitch.bits())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn target_radians(&self) -> f32 {
        f32::from_bits(self.target.bits())
    }

    pub fn pitch_bits(&self) -> u32 {
        self.pitch.bits()
    }

    pub fn target_bits(&self) -> u32 {
        self.target.bits()
    }

    pub fn is_active(&self) -> bool {
        !self.pitch.is_zero() || !self.target.is_zero()
    }
}
