//! A powered `CloakGenerator=yes` building covers its owner's objects one
//! ring per visit. Each cell has one bit per house, so when a field
//! disappears nearby generators sweep their circles again to refill holes.
//! The ordinary cloak rules handle each object's fade and detection.

use super::lifecycle::{LifecycleOutput, object_get_coords_cell};
use super::{FrameChannel, ObjectSubstrate};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::sensor_reevaluate_residents;
use crate::sim::vision::FogState;
use crate::sim::world::gap_generator::building_operational_state;

/// The same square clips every field, even those of smaller generators.
fn mask_width(rules: &RuleSet) -> i32 {
    rules
        .building_ids
        .iter()
        .filter_map(|id| rules.object(id))
        .map(|object| i32::from(object.cloak_radius_in_cells))
        .fold(0, i32::max)
        + 16
}

/// A filled midpoint circle of `radius` around the mask's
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

fn generator_radius(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i8> {
    let entity = entities.get(id)?;
    if !entity.category().is_structure() {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    // A nonpositive signed radius has no rings. Do not wrap through the map.
    (object.cloak_generator && object.cloak_radius_in_cells > 0)
        .then_some(object.cloak_radius_in_cells)
}

pub(super) fn cloak_field_operational_edge(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    operational: bool,
    rules: &RuleSet,
) {
    if let Some(limit) = generator_radius(entities, interner, id, rules)
        && let Some(entity) = entities.get_mut(id)
    {
        entity
            .building
            .gap_generator
            .cloak_power_changed(operational, limit);
    }
}

pub(super) fn cloak_field_after_owner_change(
    entities: &mut EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    if let Some(limit) = generator_radius(entities, interner, id, rules)
        && building_operational_state(entities, interner, power_states, frame, id, rules)
            == Some(true)
        && let Some(entity) = entities.get_mut(id)
    {
        entity
            .building
            .gap_generator
            .raise_cloak_field(limit, false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldVisit {
    Tick,
    Collapse,
}

/// Update the owner's cells in row order. A newly changed friendly building
/// centre pauses the ring until the next visit, except during an immediate
/// drop on sale, destruction or capture. The caller applies the queued
/// resident callbacks after the walk.
#[must_use = "apply resident follow-ups after a field visit"]
pub(crate) fn step_cloak_field(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    visit: FieldVisit,
) -> bool {
    let Some(type_radius) = generator_radius(&substrate.entities, interner, id, rules) else {
        return false;
    };
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    let owner = entity.owner();
    let Some(centre) = object_get_coords_cell(entity) else {
        return false;
    };
    let Some(house) = houses
        .index_of(owner)
        .and_then(|index| u8::try_from(index).ok())
    else {
        return false;
    };
    let collapse = visit == FieldVisit::Collapse;
    let Some(field) = entity
        .building
        .gap_generator
        .advance_cloak_field(type_radius, collapse)
    else {
        return false;
    };
    let growing = field.direction > 0;
    let width = mask_width(rules);
    let mut mask = vec![0_u8; (width * width) as usize];
    // The cells a visit walks: those the mask leaves `walk` on.
    let walk = if growing {
        fill_circle(&mut mask, width, i32::from(field.radius), 1);
        1
    } else {
        mask.fill(2);
        fill_circle(&mut mask, width, i32::from(type_radius), 0);
        if field.radius != 0 {
            fill_circle(&mut mask, width, i32::from(field.radius), 1);
        }
        0
    };
    let half = width / 2;
    let origin = (i32::from(centre.0) - half, i32::from(centre.1) - half);
    let mut residents = Vec::new();
    // Wake resting objects centred on changed cells, on any layer.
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
                fog.set_cloaked_by_house(house, rx, ry)
            } else {
                fog.clear_cloaked_by_house(house, rx, ry)
            };
            if !changed {
                continue;
            }
            changed_cells.insert((rx, ry));
            sensor_reevaluate_residents(
                &substrate.occupancy,
                &mut substrate.entities,
                &mut substrate.call_follow_ups,
                session,
                fog,
                lifecycle_outputs,
                houses,
                (rx, ry),
                &mut residents,
                registry,
            );
            if !collapse
                && owner_building_centre_at(
                    &substrate.occupancy,
                    &substrate.entities,
                    owner,
                    (rx, ry),
                )
            {
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.building.gap_generator.pause_cloak_ring();
                }
                substrate.entities.wake_hidden_cells(&changed_cells);
                return true;
            }
        }
    }
    substrate.entities.wake_hidden_cells(&changed_cells);
    if !growing && field.radius == 0 {
        wake_neighbour_cloak_fields(
            &mut substrate.entities,
            interner,
            power_states,
            session.binary_frame(),
            id,
            centre,
            type_radius,
            rules,
        );
    }
    true
}

fn owner_building_centre_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    owner: crate::sim::intern::InternedId,
    cell: (u16, u16),
) -> bool {
    occupancy
        .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
        .and_then(|building| entities.get(building))
        .is_some_and(|building| {
            building.owner() == owner
                && super::lifecycle::object_get_coords_cell(building) == Some(cell)
        })
}

/// Every other live, operational generator at
/// rest whose centre is closer than `2 * (radius + 2)` cells grows its
/// field again, from nothing if it was whole.
fn wake_neighbour_cloak_fields(
    entities: &mut EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    frame: u32,
    id: u64,
    centre: (u16, u16),
    radius: i8,
    rules: &RuleSet,
) {
    let reach = (i64::from(radius) + 2).pow(2) * 4;
    let neighbours: Vec<u64> = entities
        .iter_sorted()
        .filter(|&(other, entity)| {
            other != id
                && entity.category().is_structure()
                && entities.is_object_alive(other)
                && !entity.building.gap_generator.cloak_field().animating()
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.cloak_generator)
                && super::lifecycle::object_get_coords_cell(entity).is_some_and(|cell| {
                    let dx = i64::from(centre.0) - i64::from(cell.0);
                    let dy = i64::from(centre.1) - i64::from(cell.1);
                    dx * dx + dy * dy < reach
                })
        })
        .map(|(other, _)| other)
        .collect();
    for other in neighbours {
        if building_operational_state(entities, interner, power_states, frame, other, rules)
            != Some(true)
        {
            continue;
        }
        if let Some(limit) = generator_radius(entities, interner, other, rules)
            && let Some(entity) = entities.get_mut(other)
        {
            entity.building.gap_generator.raise_cloak_field(limit, true);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "cloak_generator_tests.rs"]
mod tests;
