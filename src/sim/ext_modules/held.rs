pub use crate::sim::ext_state::held::*;

impl super::Host<'_, '_> {
    /// `set` of `IgnorePrerequisites` (0 or 1) or `InstantProduction` (a
    /// mask of the six factory kinds) on house `index` (module docs). A
    /// change of `IgnorePrerequisites` asks for the house's tech-tree
    /// recheck (House+0x1FC), as the trainer's Tech All does, so its
    /// sidebar and superweapons follow at the late house step.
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
        let (Some(owner), Ok(house)) = (
            self.sim.houses.order().get(index).copied(),
            u32::try_from(index),
        ) else {
            return Ok(vera20k_wasm_ext::Status::Gone);
        };
        let held = self.sim.ext_modules.held_mut();
        let mut controls = held.house_controls(house);
        let was = controls.ignore_prerequisites;
        match name {
            "IgnorePrerequisites" => controls.ignore_prerequisites = value == 1,
            _ => controls.instant_production = value as u8,
        }
        held.set_house_controls(house, controls);
        if was != controls.ignore_prerequisites {
            self.sim.houses.request_house_tech_tree_recheck(owner);
        }
        Ok(vera20k_wasm_ext::Status::Ok)
    }
}
