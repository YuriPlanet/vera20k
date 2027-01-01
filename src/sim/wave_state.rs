//! State that `wave` owns.

use crate::util::native_x87::{NativeF64Bits, X87Chop53};
use crate::util::retail_trig::TrigTable;

/// `WaveClass::Init_Tables @ 0x0075F020`'s sine tables: entry `i` is
/// `ftol(SinFromTable(i * frequency) * 12.0 + 0.49)` (`0x0075F087..0x0075F0B4`).
pub fn wave_sine_table<const N: usize>(frequency: NativeF64Bits) -> [i16; N] {
    std::array::from_fn(|i| {
        let frequency = X87Chop53::load_f64(frequency).unwrap();
        let angle =
            X87Chop53::store_f64(X87Chop53::mul(X87Chop53::load_i32(i as i32), frequency)).unwrap();
        let sine = TrigTable::embedded().sin_from_table(X87Chop53::load_f64(angle).unwrap());
        let amplitude =
            X87Chop53::load_f64(NativeF64Bits::from_bits(0x4028_0000_0000_0000)).unwrap();
        let bias = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3fdf_5c28_f5c2_8f5c)).unwrap();
        X87Chop53::ftol_i32_low_masked(X87Chop53::add(X87Chop53::mul(sine, amplitude), bias)) as i16
    })
}

/// The 500-entry Sonic table at `0x00B46254` (frequency 0.125). WaveClass's
/// Sonic pixel displacement and AI_Fire's stream wobble (`0x0062FC90`) read it.
pub fn sonic_wave_table() -> &'static [i16; 500] {
    static TABLE: crate::util::sync::OnceLock<[i16; 500]> = crate::util::sync::OnceLock::new();
    TABLE.get_or_init(|| wave_sine_table(NativeF64Bits::from_bits(0x3fc0_0000_0000_0000)))
}
