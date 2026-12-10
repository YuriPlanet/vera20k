pub use crate::sim::ext_state::claims::*;

use vera20k_wasm_ext::{DOMAIN_ALL, Invalid, Status};

use super::Host;

impl Host<'_, '_> {
    /// `set` of `ControlDomains` on house `index` (module docs).
    pub(super) fn write_control_domains(
        &mut self,
        index: usize,
        value: i64,
    ) -> Result<Status, Invalid> {
        if !(0..=DOMAIN_ALL).contains(&value) {
            return Err(Invalid(format!(
                "ControlDomains {value:#x} is not a set of Domain bits"
            )));
        }
        let Some(owner) = self.sim.houses().order().get(index).copied() else {
            return Ok(Status::Gone);
        };
        let Some(state) = self.sim.houses().get(&owner) else {
            return Ok(Status::Gone);
        };
        // RFC 6i "Claims": the condition `order` uses (6g "Houses").
        // `is_human` covers the local player's house; the local house
        // itself is per-client and never decides lockstep state.
        if state.is_human() || state.is_defeated() {
            return Ok(Status::Refused);
        }
        let Ok(index) = u32::try_from(index) else {
            return Ok(Status::Gone);
        };
        Ok(self
            .sim
            .write_module_claim(owner, index, self.source, value as u8, self.rules))
    }
}
