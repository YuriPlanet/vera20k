pub use crate::sim::ext_state::projectiles::*;

use vera20k_wasm_ext::{NAME_PROJECTILE, Status};

use super::{Host, Reader, cell_ref, type_ref};
use crate::sim::projectile::ProjectileTarget;

impl Reader<'_> {
    /// A projectile's property (appendix 7.4).
    pub(super) fn projectile_property(&self, id: u64, name: &str) -> (i64, Status) {
        let Some(projectile) = self.projectiles.get(id) else {
            return (0, Status::Gone);
        };
        let position = projectile.position();
        let [vx, vy, vz] = projectile.velocity().native().map(fixed_component);
        let value = match name {
            "Type" => match projectile_type_index(self.interner, self.rules, projectile) {
                -1 => return (0, Status::NotFound),
                index => type_ref(NAME_PROJECTILE, index as u32),
            },
            // `Category` 4: Projectile (appendix 8.3).
            "Category" => 4,
            "X" => i64::from(position.x),
            "Y" => i64::from(position.y),
            "Z" => i64::from(position.z),
            "Cell" => match (
                u16::try_from(position.x / 256),
                u16::try_from(position.y / 256),
            ) {
                (Ok(x), Ok(y)) => cell_ref(x, y),
                _ => return (0, Status::Gone),
            },
            "VX" => vx,
            "VY" => vy,
            "VZ" => vz,
            "Source" => match projectile.source_id() {
                source if self.entities.get(source).is_some() => source as i64,
                _ => 0,
            },
            "Target" => match projectile.target() {
                ProjectileTarget::Entity(target) => target as i64,
                ProjectileTarget::Cell { rx, ry } => cell_ref(rx, ry),
                _ => 0,
            },
            "Data0" => self.ext_modules.projectiles().data(id, 0),
            "Data1" => self.ext_modules.projectiles().data(id, 1),
            _ => return (0, Status::Unsupported),
        };
        (value, Status::Ok)
    }
}

impl Host<'_, '_> {
    /// `set` of `Data0` or `Data1` on a projectile; the other projectile
    /// properties are read-only (appendix 7.4).
    pub(super) fn write_projectile_property(&mut self, id: u64, name: &str, value: i64) -> Status {
        if self.sim.projectiles.get(id).is_none() {
            return Status::Gone;
        }
        let half = match name {
            "Data0" => 0,
            "Data1" => 1,
            _ => return Status::Refused,
        };
        let now = self.sim.session.binary_frame();
        self.sim
            .ext_modules
            .projectiles_mut()
            .set_data(id, now, half, value);
        Status::Ok
    }
}
