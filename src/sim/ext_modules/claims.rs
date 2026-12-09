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
        let Some(owner) = self.sim.houses.order().get(index).copied() else {
            return Ok(Status::Gone);
        };
        let Some(state) = self.sim.houses.get(&owner) else {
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
        let status = write_claim(
            &self.sim.substrate.occupancy,
            &mut self.sim.substrate.entities,
            &self.sim.substrate.miners,
            &self.sim.interner,
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            &mut self.sim.ext_modules,
            self.sim.session.binary_frame(),
            owner,
            index,
            self.source,
            value as u8,
            self.rules,
        );
        // Inside the object pass its sight walks keep their viewers; the
        // pass seats the house at its end (`settle_module_seats`).
        if self.sim.reveal_viewers.pass_clients().is_none() {
            self.sim.settle_module_seats(self.rules);
        }
        Ok(status)
    }
}
