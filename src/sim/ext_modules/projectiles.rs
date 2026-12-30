pub use crate::sim::ext_state::projectiles::*;

use vera20k_wasm_ext::{Area, FindPage, Invalid, NAME_PROJECTILE, Query, Status, property_id};

use super::{ExtModules, Reader, Ref, View, cell_ref, decode_ref, point_in_area, type_ref};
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

impl Reader<'_> {
    /// `find` over the projectiles in flight, in creation (stable ID) order.
    /// `type` takes a projectile type, `owner` the firer's house: a
    /// projectile whose firer is gone has none.
    pub(super) fn find_projectiles(
        &self,
        query: &Query,
        cap: usize,
    ) -> Result<(FindPage, Status), Invalid> {
        let wanted = match decode_ref(query.type_ref)? {
            None => None,
            Some(Ref::Type {
                kind: NAME_PROJECTILE,
                id,
            }) if self.rules.projectile_at(id).is_some() => Some(id as i32),
            Some(_) => {
                return Err(Invalid(format!(
                    "{:#x} is not a projectile type for a Projectiles query",
                    query.type_ref
                )));
            }
        };
        let owner = match query.owner {
            0 => None,
            owner => match self.house(owner)? {
                Some(owner) => Some(owner),
                None => return Ok((FindPage::default(), Status::Gone)),
            },
        };
        let centre = match query.area {
            Area::Map => (0, 0),
            Area::Circle { cell, .. } | Area::Rect { cell, .. } => match self.area_cell(cell)? {
                Some((x, y)) => (x as u16, y as u16),
                None => return Ok((FindPage::default(), Status::NotFound)),
            },
        };
        let after = u64::try_from(query.after).unwrap_or(0);
        let mut page = FindPage::default();
        for (&id, projectile) in self.projectiles.iter() {
            // A detonated bullet stays stored until the late delete.
            if id < after || !self.logic.contains(id) {
                continue;
            }
            let reference = id as i64;
            // A seat gate lists only the projectiles it can see (own,
            // allied or over a cell in current sight); the public projectile
            // find must not enumerate hidden enemy bullets.
            if self.gate.is_some_and(|gate| !gate.lists(reference)) {
                if !page.skip(reference) {
                    break;
                }
                continue;
            }
            if page.found.len() == cap || !page.examine(reference, query) {
                break;
            }
            let position = projectile.position();
            if !point_in_area(
                [position.x, position.y],
                (position.x.div_euclid(256), position.y.div_euclid(256)),
                query.area,
                centre.0,
                centre.1,
            ) || wanted.is_some_and(|wanted| {
                projectile_type_index(self.interner, self.rules, projectile) != wanted
            }) {
                continue;
            }
            if let Some(owner) = owner {
                let matches_owner = if let Some(gate) = self.gate {
                    // A restricted reader may filter only on a source and
                    // owner it is allowed to read. Looking up the real firer
                    // here would turn owner= into a hidden-source oracle.
                    let (Some(source_prop), Some(owner_prop)) =
                        (property_id("Source"), property_id("Owner"))
                    else {
                        return Ok((FindPage::default(), Status::Unsupported));
                    };
                    let (source, source_status) =
                        gate.clause_read(reference, source_prop, View::default())?;
                    if source_status != Status::Ok || source == 0 {
                        false
                    } else {
                        let (seen_owner, owner_status) =
                            gate.clause_read(source, owner_prop, View::default())?;
                        owner_status == Status::Ok && seen_owner == query.owner
                    }
                } else {
                    // Map/Mod simulation readers retain the native owner filter.
                    self.entities
                        .get(projectile.source_id())
                        .is_some_and(|source| source.owner() == owner)
                };
                if !matches_owner {
                    continue;
                }
            }
            match self.passes(reference, query)? {
                Some(true) => page.found.push((reference, reference)),
                Some(false) => {}
                None => return Ok((FindPage::default(), Status::Unsupported)),
            }
        }
        Ok((page, Status::Ok))
    }
}

/// `set` of `Data0` or `Data1` on the live projectile `id` at frame `now`. The
/// host writes `Target` (`Simulation::retarget_module_projectile`); the other
/// projectile properties are read-only (appendix 7.4).
pub(super) fn write_property(
    modules: &mut ExtModules,
    id: u64,
    now: u32,
    name: &str,
    value: i64,
) -> Status {
    let half = match name {
        "Data0" => 0,
        "Data1" => 1,
        _ => return Status::Refused,
    };
    modules.set_projectile_data(id, now, half, value);
    Status::Ok
}
