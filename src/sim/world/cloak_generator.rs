//! BuildingClass::UpdateCloak 0x454DB0 owns the cloak field's two bytes.
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::direction::midpoint_circle_spans;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CloakGeneratorRuntime {
    /// Building+6EB: zero is stationary, positive grows, negative shrinks.
    direction: i8,
    /// Building+6EC: the signed radius of the last visit.
    radius: i8,
}

impl CloakGeneratorRuntime {
    fn start_growing(&mut self, limit: i8) {
        self.direction = 1;
        if self.radius == limit {
            self.radius = 0;
        }
    }
}

impl Simulation {
    fn cloak_generator_radius(&self, id: u64, rules: &RuleSet) -> Option<i8> {
        let entity = self.substrate.entities.get(id)?;
        if entity.category() != EntityCategory::Structure {
            return None;
        }
        let object = self.object_type(entity.type_ref(), rules)?;
        object.cloak_generator.then_some(object.cloak_radius_in_cells)
    }

    /// `0x4549F8..0x454A3A` and `0x454B5F..0x454B8A` change the next
    /// visit's direction. The operational edge does not paint any cell.
    pub(super) fn set_cloak_generator_operational(&mut self, id: u64, online: bool, rules: &RuleSet) {
        let Some(limit) = self.cloak_generator_radius(id, rules) else {
            return;
        };
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            let field = &mut entity.building.cloak_generator;
            if online && field.direction <= 0 && field.radius != limit {
                field.start_growing(limit);
            } else if !online && field.direction >= 0 && field.radius != 0 {
                field.direction = -1;
            }
        }
    }

    /// DisableStuff `0x4524A3..0x4524D1` asks for contraction even when
    /// another caller has already stopped the operational sender.
    pub(crate) fn disable_cloak_generator(&mut self, id: u64, rules: &RuleSet) {
        let Some(limit) = self.cloak_generator_radius(id, rules) else {
            return;
        };
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            let field = &mut entity.building.cloak_generator;
            field.direction = -1;
            if field.radius == 0 {
                field.radius = limit;
            }
        }
    }

    /// Building capture `0x448BF3..0x448C37` checks the new owner's power
    /// and schedules a fresh grow after the old owner's field was erased.
    pub(super) fn restart_captured_cloak_generator(&mut self, id: u64, rules: &RuleSet) {
        let Some(limit) = self.cloak_generator_radius(id, rules) else {
            return;
        };
        if self.building_operational_state(id, rules) == Some(true)
            && let Some(entity) = self.substrate.entities.get_mut(id)
        {
            entity.building.cloak_generator.start_growing(limit);
        }
    }

    /// `0x4416B8..0x4416E3`, `0x448B86..0x448BB1`, `0x44A2AC..D8`
    /// and the destructor `0x43BE19..0x43BE42` set radius one then visit the
    /// same virtual with argument one. This clears the old owner's entire
    /// configured mask without pausing on a friendly building anchor.
    pub(crate) fn clear_cloak_generator(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if self.cloak_generator_radius(id, rules).is_none() {
            return;
        }
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        if entity.building.cloak_generator == CloakGeneratorRuntime::default() {
            return;
        }
        entity.building.cloak_generator = CloakGeneratorRuntime { direction: -1, radius: 1 };
        super::techno_ai_cloak::tick_building_cloak(self, id, rules, registry, effects);
        self.visit_cloak_generator(id, rules, registry, true);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.building.cloak_generator = CloakGeneratorRuntime::default();
        }
    }

    /// `0x455059..0x4555C9`: change radius, scan the clipped native byte mask
    /// in Y/X order and publish only changed bits before visiting residents.
    pub(super) fn visit_cloak_generator(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        forced: bool,
    ) {
        let Some(limit) = self.cloak_generator_radius(id, rules) else {
            return;
        };
        let Some(width) = rules.cloak_generator_mask_width() else {
            return;
        };
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        let Some(center) = super::lifecycle::object_get_coords_cell(entity) else {
            return;
        };
        let owner = entity.owner();
        let Some(house) = self.houses.index_of(owner).and_then(|index| u8::try_from(index).ok()) else {
            return;
        };
        let field = &mut entity.building.cloak_generator;
        let growing = field.direction > 0;
        if field.direction == 0 {
            return;
        }
        if (growing && field.radius == limit) || (!growing && field.radius == 0) {
            *field = CloakGeneratorRuntime { direction: 0, radius: field.radius };
            return;
        }
        let previous = field.radius;
        let radius = if growing { previous.wrapping_add(1) } else { previous.wrapping_sub(1) };
        field.radius = radius;
        let outer = circle_rows(width, if growing { radius } else { limit });
        let inner = (!growing && radius != 0).then(|| circle_rows(width, radius));
        let middle = i32::from(width / 2);
        let [center_x, center_y] = [i32::from(center.0), i32::from(center.1)];
        let mut residents = Vec::new();
        for (y, &extent) in outer[..usize::from(width)].iter().enumerate() {
            if extent < 0 {
                continue;
            }
            let Ok(ry) = u16::try_from(center_y + y as i32 - middle) else {
                continue;
            };
            let preserved = inner.as_ref().map_or(-1, |rows| rows[y]);
            let right = (i32::from(width) - middle - 1).min(i32::from(extent));
            for dx in (-middle).max(-i32::from(extent))..=right {
                if !growing && dx.abs() <= i32::from(preserved) {
                    continue;
                }
                let Ok(rx) = u16::try_from(center_x + dx) else {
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
                self.sensor_reevaluate_residents((rx, ry), &mut residents, rules, registry);
                // 4551EF..455270 and 4553E9..4555C9 retry this radius when
                // a changed cell is a same-House building's anchor.
                if !forced
                    && self
                        .substrate
                        .occupancy
                        .first_building_on_layer(rx, ry, MovementLayer::Ground)
                        .and_then(|building| self.substrate.entities.get(building))
                        .is_some_and(|building| {
                            building.owner() == owner
                                && super::lifecycle::object_get_coords_cell(building) == Some((rx, ry))
                        })
                {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.building.cloak_generator.radius = previous;
                    }
                    return;
                }
            }
        }
        if !growing && radius == 0 {
            self.rescan_neighboring_cloak_generators(id, center, limit, rules);
        }
    }

    fn rescan_neighboring_cloak_generators(
        &mut self,
        id: u64,
        center: (u16, u16),
        limit: i8,
        rules: &RuleSet,
    ) {
        let distance = (i64::from(limit) + 2) * 2;
        let nearby: Vec<_> = self
            .substrate
            .entities
            .iter_sorted()
            .filter_map(|(other, entity)| {
                if other == id
                    || entity.category() != EntityCategory::Structure
                    || !entity.lifecycle.object_alive()
                    || entity.lifecycle.in_limbo()
                    || entity.building.cloak_generator.direction != 0
                {
                    return None;
                }
                let radius = self.cloak_generator_radius(other, rules)?;
                let cell = super::lifecycle::object_get_coords_cell(entity)?;
                let dx = i64::from(center.0) - i64::from(cell.0);
                let dy = i64::from(center.1) - i64::from(cell.1);
                (dx * dx + dy * dy < distance * distance
                    && self.building_operational_state(other, rules) == Some(true))
                    .then_some((other, radius))
            })
            .collect();
        // 455489..455598 prepares live nearby emitters to repaint their own
        // masks. It does not exempt a different House or refill our radius.
        for (other, limit) in nearby {
            if let Some(entity) = self.substrate.entities.get_mut(other) {
                let field = &mut entity.building.cloak_generator;
                field.start_growing(limit);
                if field.radius != 0 {
                    field.radius = field.radius.wrapping_sub(1);
                }
            }
        }
    }
}

/// `0x46546A..0x4654AB` caps this byte surface at positive i8 max + 16.
/// `0x7BB920` draws symmetric filled spans, so one width per row retains the
/// same pixels without allocating or reading the entire graphics surface.
fn circle_rows(width: u8, radius: i8) -> [i16; 143] {
    let mut rows = [-1; 143];
    let middle = i32::from(width / 2);
    midpoint_circle_spans(i32::from(radius), |y, _, right| {
        let target = middle + y;
        if (0..i32::from(width)).contains(&target) {
            let slot = &mut rows[target as usize];
            *slot = (*slot).max(right as i16);
        }
    });
    rows
}
