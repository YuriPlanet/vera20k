//! State that `bounty` owns.

use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

/// TechnoExt+A8/AC, cleared by constructor10042DFE/10042E04. This queued
/// presentation survives saves and in-place conversion, but is not gameplay CRC.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BountyDisplayState {
    pending: i32,
    deadline: i32,
}

impl BountyDisplayState {
    /// Whether any queued bounty amount waits to be flushed in AI.
    #[inline]
    pub fn has_pending(&self) -> bool {
        self.pending != 0
    }

    /// Add `amount` to BountyDisplayAmount: a bounty payout, or Ares'
    /// produced cash (AddProduceCashDisplay 100117C0, `sim::credit_income`).
    pub fn queue(&mut self, amount: i32) {
        self.pending = self.pending.wrapping_add(amount);
    }

    ///10044497..100444E7 consumes the sum before checking presentation
    /// visibility. The absolute signed deadline is not a CdTimer.
    pub fn take_ready(&mut self, frame: i32, force: bool, delay: NativeF64Bits) -> Option<i32> {
        if self.pending == 0 || (!force && frame < self.deadline) {
            return None;
        }
        let amount = std::mem::take(&mut self.pending);
        //100444C2..100444E7: FTOL(delay * binary64(-900)), then SUB32
        // from the current Scenario frame. Reuse the shared numeric kernel.
        let offset = X87::ftol_i32_low_masked(X87::mul(
            X87::load_f64(delay),
            X87::load_f64(NativeF64Bits::from_bits(0xc08c_2000_0000_0000)),
        ));
        self.deadline = frame.wrapping_sub(offset);
        Some(amount)
    }
}
