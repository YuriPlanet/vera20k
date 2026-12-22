//! State that `mcv_deploy` owns.

/// Unit+0x68C, the runtime Deploy continuation (not the type's
/// DeployToFire). `UnitClass::Deploy @ 0x007393C0` raises it when the unit
/// must turn first (`0x0073965F`, [`Self::raise`]) and clears it on a refusal
/// (`0x0073957A`, `0x00739AA7`, [`Self::clear`]), as do the port's own
/// unavailable-prerequisite exits and a refused retry ([`finish_retry`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DeployContinuation {
    pending: bool,
}

impl DeployContinuation {
    /// The deploy continues after the turn.
    pub const fn is_pending(self) -> bool {
        self.pending
    }

    /// Deploy's write when the unit must turn first.
    pub fn raise(&mut self) {
        self.pending = true;
    }

    /// Deploy's and the retry's clear.
    pub fn clear(&mut self) {
        self.pending = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, pending: bool) {
        self.pending = pending;
    }
}
