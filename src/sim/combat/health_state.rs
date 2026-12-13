//! Object health component state and health-category predicate.

use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

/// Signed actual object health, owned by this module: constructors start it
/// with [`Health::new`], damage commits write it, and other writers go through
/// [`Health::set`] or [`Health::heal`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Health {
    current: i32,
}

impl Health {
    /// A health of `current`: a new object's, or a value a caller only reads
    /// a ratio from.
    pub const fn new(current: i32) -> Self {
        Self { current }
    }

    /// The signed actual health.
    #[inline]
    pub const fn current(self) -> i32 {
        self.current
    }

    /// Whether this health represents a living object (`current > 0`).
    #[inline]
    pub const fn is_alive(self) -> bool {
        self.current > 0
    }

    /// Store `value` directly (for kill, post-mortem, repair, conversion, or
    /// map admission stores outside damage application).
    pub fn set(&mut self, value: i32) {
        self.current = value;
    }

    /// Install a fixture's health.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: i32) {
        self.current = value;
    }

    /// Add `amount` with wrapping.
    pub fn heal(&mut self, amount: i32) {
        self.current = self.current.wrapping_add(amount);
    }

    /// Signed health ratio using 53-bit chop arithmetic; zero strength keeps
    /// the masked infinity/NaN result for the caller's comparison.
    #[inline]
    pub fn ratio(self, strength: i32) -> crate::util::native_x87::MaskedX87Value {
        crate::sim::sim_geo::health_ratio(self.current, strength)
    }

    /// Set health from a positive ordered fraction of `strength`, raising a
    /// zero integer product to 1.
    pub fn set_fraction(&mut self, fraction: NativeF64Bits, strength: i32) {
        let fraction = X87::load_f64(fraction);
        self.current = if X87::compare(fraction, X87::load_i32(0)) == MaskedX87Ordering::Greater {
            let product = X87::ftol_i32_low_masked(X87::mul(fraction, X87::load_i32(strength)));
            if product == 0 { 1 } else { product }
        } else {
            0
        };
    }

    /// Whether [`Self::ratio`] is at least 1.0 under ordered comparison.
    pub fn is_full(self, strength: i32) -> bool {
        match strength.cmp(&0) {
            std::cmp::Ordering::Greater => self.current >= strength,
            std::cmp::Ordering::Less => self.current <= strength,
            std::cmp::Ordering::Equal => self.current > 0,
        }
    }

    /// Compare the ratio without converting masked values to a host float.
    pub fn compare_ratio(self, strength: i32, threshold: f64) -> MaskedX87Ordering {
        X87::compare(
            self.ratio(strength),
            X87::load_f64(NativeF64Bits::from_bits(threshold.to_bits())),
        )
    }
}

/// Health band (0 = red, 1 = yellow, 2 = green) using inclusive red/yellow
/// thresholds and live type strength.
pub fn health_category(current: i32, strength: i32, red: f64, yellow: f64) -> u8 {
    use crate::util::native_x87::MaskedX87Ordering::Greater;
    let health = Health::new(current);
    let above_red = health.compare_ratio(strength, red) == Greater;
    if current > 0 && !above_red {
        0
    } else if above_red && health.compare_ratio(strength, yellow) != Greater {
        1
    } else {
        2
    }
}
