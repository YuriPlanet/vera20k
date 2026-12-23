//! A `CloakGenerator=` building's cloak field: the `CloakedByHouses` bits
//! (`CellClass+0x78`) of its owner's House that `BuildingClass::UpdateCloak
//! @ 0x00454DB0` sets around the building one ring per AI visit while it is
//! operational and clears again when it stops. That House's units,
//! infantry, aircraft and buildings inside the field cloak, the generator
//! included, and uncloak outside it (`world::techno_ai_cloak`, which reads
//! the bits).
//!
//! The state is the building's [`CloakField`] (`+0x6EB` direction, `+0x6EC`
//! radius). Writers:
//! - the operational edge dispatcher (`0x004549B0`): the on edge grows the
//!   field (`0x004549F8..0x00454A3A`), the off edge shrinks it
//!   (`0x00454B5F..0x00454B8A`);
//! - DisableStuff (`0x00452480`, `0x0045249D..0x004524CA`) shrinks it;
//! - DestructionEffects (`0x004416A2..0x004416E3`), the sale's end
//!   (`0x0044A292..0x0044A2D8`), ChangeOwner (`0x00448B70..0x00448BB1`) and
//!   the destructor (`0x0043BDFF..0x0043BE42`) drop it at once
//!   ([`Simulation::collapse_cloak_field`]); ChangeOwner then grows it again
//!   for the new owner while operational (`0x00448BED..0x00448C37`). VERA
//!   drops it for the destructor at UnInit, not at the later delete, so a
//!   destroyed generator drops it twice in one frame; the second drop finds
//!   only the cells a neighbour has not refilled yet, which is none.
//!
//! Each step draws the field into a square byte mask (`0x0089DDC0`) as a
//! filled midpoint circle (`0x007BB920`), so its shape is that circle,
//! clipped to the mask: the mask's side is the largest
//! `CloakRadiusInCells=` of any BuildingType plus 16 (`0x0045E9B8..0x0045EBA0`),
//! centred on the generator's cell.
//!
//! VERA runs only the field arm for the immediate drops; native calls the
//! whole UpdateCloak there, whose fade arm moves a cloaked building's own
//! fade by one stage on its way out of the world.

use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::sensor_lifecycle::sensor_reevaluate_residents;
use crate::sim::world::gap_generator::building_operational_state;
use vera20k_sim_world::sim::world::gap_generator_state::CloakField;

/// The side of the field mask (`0x0045E9B8..0x0045EBA0`): the largest
/// `CloakRadiusInCells=` of all BuildingTypes (signed, from 0) plus 16.
fn mask_width(rules: &RuleSet) -> i32 {
    rules
        .building_ids
        .iter()
        .filter_map(|id| rules.object(id))
        .map(|object| i32::from(object.cloak_radius_in_cells))
        .fold(0, i32::max)
        + 16
}

/// `0x007BB920`: a filled midpoint circle of `radius` around the mask's
/// centre (`width / 2` on both axes), drawn as four horizontal spans per
/// step and clipped to the mask.
fn fill_circle(mask: &mut [u8], width: i32, radius: i32, color: u8) {
    let centre = width / 2;
    let mut span = |x1: i32, x2: i32, row: i32| {
        if !(0..width).contains(&row) {
            return;
        }
        let (from, to) = (x1.min(x2).max(0), x1.max(x2).min(width - 1));
        for column in from..=to {
            mask[(row * width + column) as usize] = color;
        }
    };
    let (mut x, mut y, mut d) = (0, radius, 3 - 2 * radius);
    loop {
        span(centre + y, centre - y, centre + x);
        span(centre + x, centre - x, centre + y);
        span(centre + y, centre - y, centre - x);
        span(centre + x, centre - x, centre - y);
        if d < 0 {
            d += 4 * x + 6;
        } else {
            d += 4 * (x - y) + 10;
            y -= 1;
        }
        x += 1;
        if y < x {
            break;
        }
    }
}

/// The field of `id` (`+0x6EB/+0x6EC`), if it is a `CloakGenerator=`
/// building, with the type's `CloakRadiusInCells=`.
fn cloak_generator_field(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<(CloakField, i8)> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    object.cloak_generator.then(|| {
        (
            entity.building.gap_generator.cloak_field(),
            object.cloak_radius_in_cells,
        )
    })
}

/// DisableStuff's cloak arm (`0x0045249D..0x004524CA`): the field
/// shrinks, from the type's whole radius if it had none.
pub(crate) fn cloak_field_disable(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some((mut field, radius)) = cloak_generator_field(entities, interner, id, rules) else {
        return;
    };
    field.direction = -1;
    if field.radius == 0 {
        field.radius = radius;
    }
    if let Some(entity) = entities.get_mut(id) {
        *entity.building.gap_generator.cloak_field_mut() = field;
    }
}

impl Simulation {
    fn cloak_generator_field(&self, id: u64, rules: &RuleSet) -> Option<(CloakField, i8)> {
        cloak_generator_field(&self.substrate.entities, &self.interner, id, rules)
    }

    fn set_cloak_field(&mut self, id: u64, field: CloakField) {
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            *entity.building.gap_generator.cloak_field_mut() = field;
        }
    }

    /// The operational edge dispatcher's cloak arm (`0x004549B0`): the on
    /// edge grows a field that is not growing and not whole
    /// (`0x004549F8..0x00454A3A`); the off edge shrinks one that is not
    /// shrinking and not empty (`0x00454B5F..0x00454B8A`).
    pub(crate) fn cloak_field_operational_edge(
        &mut self,
        id: u64,
        operational: bool,
        rules: &RuleSet,
    ) {
        let Some((mut field, radius)) = self.cloak_generator_field(id, rules) else {
            return;
        };
        if operational {
            if field.direction > 0 || field.radius == radius {
                return;
            }
            field.direction = 1;
        } else {
            if field.direction < 0 || field.radius == 0 {
                return;
            }
            field.direction = -1;
        }
        self.set_cloak_field(id, field);
    }

    /// ChangeOwner's re-raise for the new owner (`0x00448BED..0x00448C37`):
    /// an operational generator grows its field again, from nothing if it
    /// was whole.
    pub(crate) fn cloak_field_after_owner_change(&mut self, id: u64, rules: &RuleSet) {
        let Some((mut field, radius)) = self.cloak_generator_field(id, rules) else {
            return;
        };
        if building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) != Some(true)
        {
            return;
        }
        field.direction = 1;
        if field.radius == radius {
            field.radius = 0;
        }
        self.set_cloak_field(id, field);
    }

    /// The immediate drop of DestructionEffects, the sale, ChangeOwner and
    /// the destructor: radius 1 shrinking, then one step that does not
    /// stop at the owner's buildings, which clears the whole circle at once.
    /// Answers whether `id` is a cloak generator, whose residents' follow-ups
    /// the caller then applies.
    #[must_use = "a dropped field owes its residents' follow-ups"]
    pub(crate) fn collapse_cloak_field(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> bool {
        if self.cloak_generator_field(id, rules).is_none() {
            return false;
        }
        self.set_cloak_field(
            id,
            CloakField {
                direction: -1,
                radius: 1,
            },
        );
        self.step_cloak_field(id, rules, registry, true);
        true
    }

    /// The field arm of `BuildingClass::UpdateCloak @ 0x00454DB0`
    /// (`0x00455059..0x004555C9`), run on each AI visit while the field
    /// grows or shrinks:
    /// - growing: a whole field rests (`0x004550C8`); otherwise the radius
    ///   grows by one and every cell of the new circle without the owner's
    ///   bit gets it;
    /// - shrinking: an empty field rests (`0x00455277`); otherwise the
    ///   radius shrinks by one and every cell of the type's whole circle
    ///   outside the new one loses the bit.
    ///
    /// The cells go row by row. Each changed cell calls back its ground
    /// residents (vt+0x420, [`sensor_reevaluate_residents`]); a cell that is
    /// the centre of one of the owner's buildings then ends the visit and
    /// gives the radius back, so the field waits a visit there
    /// (`0x0045525F`, `0x004555B0`), except in a drop (`no_pause`). A field
    /// that has shrunk to nothing wakes every resting, operational
    /// generator whose centre is closer than twice (this radius + 2) cells,
    /// so it fills the holes again (`0x0045546C..0x004555A0`).
    pub(crate) fn step_cloak_field(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        no_pause: bool,
    ) {
        let Some((mut field, type_radius)) = self.cloak_generator_field(id, rules) else {
            return;
        };
        if !field.animating() {
            return;
        }
        let Some((owner, centre)) = self.substrate.entities.get(id).and_then(|entity| {
            Some((
                entity.owner(),
                super::lifecycle::object_get_coords_cell(entity)?,
            ))
        }) else {
            return;
        };
        let Some(house) = self
            .houses
            .index_of(owner)
            .and_then(|index| u8::try_from(index).ok())
        else {
            return;
        };
        let growing = field.direction > 0;
        if (growing && field.radius == type_radius) || (!growing && field.radius == 0) {
            field.direction = 0;
            self.set_cloak_field(id, field);
            return;
        }
        let width = mask_width(rules);
        let mut mask = vec![0_u8; (width * width) as usize];
        // The cells a visit walks: those the mask leaves `walk` on.
        let walk = if growing {
            field.radius = field.radius.wrapping_add(1);
            fill_circle(&mut mask, width, i32::from(field.radius), 1);
            1
        } else {
            field.radius = field.radius.wrapping_sub(1);
            mask.fill(2);
            fill_circle(&mut mask, width, i32::from(type_radius), 0);
            if field.radius != 0 {
                fill_circle(&mut mask, width, i32::from(field.radius), 1);
            }
            0
        };
        self.set_cloak_field(id, field);
        let half = width / 2;
        let origin = (i32::from(centre.0) - half, i32::from(centre.1) - half);
        let mut residents = Vec::new();
        // A resting object reads the bit on its next visit (`0x006FA95B`):
        // wake those centred in a changed cell, on any layer.
        let mut changed_cells = std::collections::BTreeSet::new();
        for row in 0..width {
            for column in 0..width {
                if mask[(row * width + column) as usize] != walk {
                    continue;
                }
                let (Ok(rx), Ok(ry)) = (
                    u16::try_from(origin.0 + column),
                    u16::try_from(origin.1 + row),
                ) else {
                    continue;
                };
                let changed = if growing {
                    self.fog.set_cloaked_by_house(house, rx, ry)
                } else {
                    self.fog.clear_cloaked_by_house(house, rx, ry)
                };
                if !changed {
                    continue;
                }
                changed_cells.insert((rx, ry));
                sensor_reevaluate_residents(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    (rx, ry),
                    &mut residents,
                    registry,
                );
                if (growing || !no_pause) && self.owner_building_centre_at(owner, (rx, ry)) {
                    field.radius = if growing {
                        field.radius.wrapping_sub(1)
                    } else {
                        field.radius.wrapping_add(1)
                    };
                    self.set_cloak_field(id, field);
                    self.substrate.entities.wake_hidden_cells(&changed_cells);
                    return;
                }
            }
        }
        self.substrate.entities.wake_hidden_cells(&changed_cells);
        if !growing && field.radius == 0 {
            self.wake_neighbour_cloak_fields(id, centre, type_radius, rules);
        }
    }

    /// `0x0045520F..0x00455242`: the first ground building on the cell
    /// (`0x0047C520`) belongs to `owner` and its GetCoords is in the cell.
    fn owner_building_centre_at(
        &self,
        owner: crate::sim::intern::InternedId,
        cell: (u16, u16),
    ) -> bool {
        self.substrate
            .occupancy
            .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
            .and_then(|building| self.substrate.entities.get(building))
            .is_some_and(|building| {
                building.owner() == owner
                    && super::lifecycle::object_get_coords_cell(building) == Some(cell)
            })
    }

    /// `0x0045547A..0x004555A0`: every other live, operational generator at
    /// rest whose centre is closer than `2 * (radius + 2)` cells grows its
    /// field again, from nothing if it was whole.
    fn wake_neighbour_cloak_fields(
        &mut self,
        id: u64,
        centre: (u16, u16),
        radius: i8,
        rules: &RuleSet,
    ) {
        let reach = (i32::from(radius) + 2) * (i32::from(radius) + 2) * 4;
        let neighbours: Vec<u64> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|&(other, entity)| {
                other != id
                    && entity.category() == EntityCategory::Structure
                    && self.substrate.entities.is_object_alive(other)
                    && !entity.building.gap_generator.cloak_field().animating()
                    && self
                        .interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.cloak_generator)
                    && super::lifecycle::object_get_coords_cell(entity).is_some_and(|cell| {
                        let dx = i32::from((centre.0 as i16).wrapping_sub(cell.0 as i16));
                        let dy = i32::from((centre.1 as i16).wrapping_sub(cell.1 as i16));
                        dx * dx + dy * dy < reach
                    })
            })
            .map(|(other, _)| other)
            .collect();
        for other in neighbours {
            if building_operational_state(
                &self.substrate.entities,
                &self.interner,
                &self.power_states,
                self.session.binary_frame(),
                other,
                rules,
            ) != Some(true)
            {
                continue;
            }
            let Some((mut field, other_radius)) = self.cloak_generator_field(other, rules) else {
                continue;
            };
            field.direction = 1;
            if field.radius == other_radius {
                field.radius = 0;
            }
            if field.radius != 0 {
                field.radius = field.radius.wrapping_sub(1);
            }
            self.set_cloak_field(other, field);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "cloak_generator_tests.rs"]
mod tests;
