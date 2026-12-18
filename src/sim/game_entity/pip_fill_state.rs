//! State that `game_entity::pip_fill` owns.

use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

/// Ordered numeric kernel shared by708D15..708D2A and the independent
/// Tiberium draw quantities70A230..70A29C. Native PC53/chop division,
/// multiplication and addition precede ftol7C5F00; the caller consumes only
/// its low signed dword, including masked invalid/overflow conversions.
/// Each caller retains its own minimum or drawing bounds.
pub fn rounded_pip_quantity(amount: i32, denominator: i32, maximum: i32) -> i32 {
    X87::ftol_i32_low_masked(X87::add(
        X87::mul(
            X87::div(X87::load_i32(amount), X87::load_i32(denominator)),
            X87::load_i32(maximum),
        ),
        X87::load_f64(NativeF64Bits::from_bits(0x3fe0_0000_0000_0000)),
    ))
}
