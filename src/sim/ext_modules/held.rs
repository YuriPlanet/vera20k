pub use crate::sim::ext_state::held::*;

impl super::Host<'_, '_> {
    /// `set` of `IgnorePrerequisites` (0 or 1) or `InstantProduction` (a
    /// mask of the six factory kinds) on house `index` (module docs),
    /// through `Simulation::set_module_house_controls`, which rechecks the
    /// house's tech tree when `IgnorePrerequisites` changes.
    pub(super) fn write_house_controls(
        &mut self,
        index: usize,
        name: &str,
        value: i64,
    ) -> Result<vera20k_wasm_ext::Status, vera20k_wasm_ext::Invalid> {
        let valid = match name {
            "IgnorePrerequisites" => (0..=1).contains(&value),
            _ => (0..=i64::from(crate::sim::production::ALL_FACTORY_KINDS)).contains(&value),
        };
        if !valid {
            return Err(vera20k_wasm_ext::Invalid(format!(
                "{name} {value:#x} is out of range"
            )));
        }
        let Ok(house) = u32::try_from(index) else {
            return Ok(vera20k_wasm_ext::Status::Gone);
        };
        let mut controls = self.sim.ext_modules().held().house_controls(house);
        match name {
            "IgnorePrerequisites" => controls.ignore_prerequisites = value == 1,
            _ => controls.instant_production = value as u8,
        }
        Ok(if self.sim.set_module_house_controls(house, controls) {
            vera20k_wasm_ext::Status::Ok
        } else {
            vera20k_wasm_ext::Status::Gone
        })
    }
}
