//! Deterministic fixed-point math for the simulation layer.
//!
//! `SimFixed` (`I16F16`) is the default for fractional simulation quantities.
//! Integers and wider intermediates serve other ranges; selected mechanisms
//! preserve native rounding through the shared numeric owners. Determinism also
//! requires explicit conversion/overflow semantics, RNG and update ordering.
//!
//! ## Type
//! - `SimFixed` = `FixedI32<U16>` — 16 integer bits, 16 fractional bits
//!   - Range: −32768.0 to +32767.99998
//!   - Precision: ~0.000015 (1/65536)
//!
//! ## Dependency rules
//! - util/ has NO dependencies on other game modules.

use fixed::types::I16F16;

/// Primary simulation fixed-point type: 16 integer bits, 16 fractional bits.
/// Backed by `FixedI32<U16>` (aliased as `I16F16` in the `fixed` crate).
///
/// Range: −32768.0 to +32767.99998. Precision: ~0.000015 (1/65536).
/// Choose units and bound intermediate values for each mechanism. Absolute
/// world leptons on large maps do not fit; Location stores cell plus sub-cell.
pub type SimFixed = I16F16;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Zero.
pub const SIM_ZERO: SimFixed = SimFixed::ZERO;

/// One.
pub const SIM_ONE: SimFixed = SimFixed::ONE;

/// One half (0.5).
pub const SIM_HALF: SimFixed = SimFixed::lit("0.5");

/// RA2's native game-logic frame rate at normal speed: 15 logic frames per
/// second. The single authority for every INI minutes/seconds->frames
/// conversion (ROF, ReloadRate, C4Delay, ore growth, trigger time, ...).
pub const RA2_LOGIC_FRAMES_PER_SECOND: u32 = 15;

/// VERA's fixed simulation step rate in Hz (22 ms per tick on the client;
/// see `app::types::SIM_TICK_MS`). NOT the native logic-frame rate — INI
/// timing conversions use `RA2_LOGIC_FRAMES_PER_SECOND` above, and every
/// admitted frame is one of those frames whatever this rate paces it at.
pub const SIM_TICK_HZ: u32 = 45;

// ---------------------------------------------------------------------------
// RA2 speed conversion
// ---------------------------------------------------------------------------

/// TechnoType ReadINI71465F..71469F: clamp authored Speed to0..100,
/// multiply by256/100 and cap at255 whole leptons per native frame.
/// A missing/-1 override retains native type initialization; callers here
/// resolve that to their existing zero default before conversion.
pub fn ra2_speed_to_leptons_per_frame(raw_speed: i32) -> i32 {
    (raw_speed.clamp(0, 100) * 256 / 100).min(255)
}

/// Convert a rules.ini `Speed=` value to leptons per second using the authentic
/// RA2 formula.
///
/// `ra2_speed_to_leptons_per_frame` times the 15-frame second. The result is
/// in leptons/second, suitable for the lepton-based movement system where
/// progress counts to 256 per cell.
///
/// Examples: Speed=4 (HARV) → ~150 lep/sec, Speed=11 (E1) → ~420 lep/sec,
/// Speed=100 → ~3825 lep/sec. Speed=0 → 0 (immobile).
#[cfg(any(test, feature = "test-support"))]
pub fn ra2_speed_to_leptons_per_second(raw_speed: i32) -> SimFixed {
    // Conversion: leptons_per_tick = speed * 256 / 100, capped at 255.
    // leptons_per_second = leptons_per_tick * 15 (baseline = gamemd Slowest).
    let leptons_per_tick = ra2_speed_to_leptons_per_frame(raw_speed);
    SimFixed::from_num(leptons_per_tick * 15)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // RA2 speed conversion tests
    // -----------------------------------------------------------------------

    #[test]
    fn leptons_per_frame_clamps_scales_and_caps() {
        // Clamp to 0..100, scale by 256/100 (truncating), cap at 255.
        for (speed, leptons) in [
            (-5, 0),
            (0, 0),
            (1, 2),
            (4, 10),
            (99, 253),
            (100, 255),
            (120, 255),
        ] {
            assert_eq!(
                ra2_speed_to_leptons_per_frame(speed),
                leptons,
                "Speed={speed}"
            );
        }
    }

    #[test]
    fn test_lepton_speed_harvester() {
        // HARV: Speed=4. leptons/tick = 4*256/100 = 10. leptons/sec = 10*15 = 150.
        let speed: f32 = ra2_speed_to_leptons_per_second(4).to_num();
        assert!(
            (speed - 150.0).abs() < 1.0,
            "Speed=4: got {speed}, expected ~150"
        );
    }
}
