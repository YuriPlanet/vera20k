//! Compatibility shims for the autoplay assistant layer.
//!
//! Upstream moved these read-only queries from `impl Simulation` methods to
//! free functions taking explicit substrate fields. The assistant observes
//! through `&Simulation` and calls the method form. These wrappers forward to
//! the upstream free functions with the same inputs, so the assistant keeps
//! one call shape while the engine keeps its field-explicit API. No behavior
//! is reimplemented here.

use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::build_site::LiftedUnit;
use crate::sim::intern::InternedId;
use crate::rules::ruleset::RuleSet;
use crate::sim::superweapon::ares_house_relation as ares_house_relation_free;
use crate::sim::world::Simulation;

impl Simulation {
    pub(crate) fn mission_ready_to_commence(&self, receiver: u64, rules: &RuleSet) -> bool {
        crate::sim::mission::authority::mission_ready_to_commence(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            receiver,
            rules,
        )
    }

    pub(crate) fn parasite_can_infect(
        &self,
        owner: u64,
        victim: Option<u64>,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::combat::parasite::parasite_can_infect(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            owner,
            victim,
            rules,
        )
    }

    pub(crate) fn can_be_perma_mind_controlled(&self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::capture_manager::can_be_perma_mind_controlled(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        )
    }

    pub(crate) fn ares_house_relation(
        &self,
        owner: InternedId,
        other: InternedId,
    ) -> crate::rules::superweapon_targeting::HouseMask {
        ares_house_relation_free(&self.interner, &self.house_alliances, owner, other)
    }

    pub(crate) fn unit_in_contact_war_factory(&self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::production::production_spawn::unit_in_contact_war_factory(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            id,
            rules,
        )
    }

    pub(crate) fn can_undeploy_building_runtime(
        &self,
        stable_id: u64,
        delegated: bool,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::world::world_spawn::can_undeploy_building_runtime(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            stable_id,
            delegated,
            rules,
        )
    }

    /// Native origin for a prospective owned building conversion.
    pub(crate) fn undeploy_origin(&self, rules: &RuleSet, id: u64) -> Option<(u16, u16)> {
        let entity = self.substrate.entities.get(id)?;
        let ty = self.object_type(entity.type_ref(), rules)?;
        ty.undeploys_into.as_ref()?;
        let (width, height) = ty.foundation.dimensions();
        let (rx, ry) = (entity.position.rx(), entity.position.ry());
        if width > 2 || height > 2 {
            Some((rx.saturating_add(1), ry.saturating_add(1)))
        } else {
            Some((rx, ry))
        }
    }

    /// Whether the DeploysInto foundation fits at the unit's own cell, with
    /// that unit lifted. Forwards to the upstream placement query.
    pub(crate) fn deploy_site_admits(&self, stable_id: u64, rules: &RuleSet, yard: &ObjectType) -> bool {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return false;
        };
        self.deploy_site_admits_at(stable_id, rules, yard, (entity.position.rx(), entity.position.ry()))
    }

    pub(crate) fn deploy_site_admits_at(
        &self,
        stable_id: u64,
        rules: &RuleSet,
        yard: &ObjectType,
        cell: (u16, u16),
    ) -> bool {
        if self.substrate.entities.get(stable_id).is_none() {
            return false;
        }
        let origin = crate::sim::world::world_spawn::deploy_origin_from_unit_cell(
            cell.0,
            cell.1,
            &yard.foundation,
        );
        let lifted = crate::sim::build_site::LiftedUnit::read(
            &self.substrate,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            stable_id,
        );
        crate::sim::build_site::can_place_building_at(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            rules,
            None,
            yard,
            origin,
            None,
            None,
            Some(&lifted),
        )
    }
}

/// Assistant-facing placement query with the pre-refactor argument shape.
/// Forwards to the engine's field-explicit `can_place_building_at`.
pub(crate) fn can_place_building_at_sim(
    sim: &Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    ty: &ObjectType,
    origin: (i16, i16),
    house: Option<InternedId>,
    native_cells: Option<&NativeCellQuery<'_>>,
    lifted: Option<&LiftedUnit>,
) -> bool {
    crate::sim::build_site::can_place_building_at(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        rules,
        registry,
        ty,
        origin,
        house,
        native_cells,
        lifted,
    )
}


// ---- Assistant-facing shims over the field-explicit engine API ----

pub(crate) fn can_select_factory_primary_sim(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
) -> bool {
    crate::sim::production::can_select_factory_primary(
        &sim.substrate.entities, &sim.interner, sim.production(), rules, id,
    )
}

pub(crate) fn find_factory_sim(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    skip_busy_airfield: bool,
    require_online: bool,
    require_can_build: bool,
) -> Option<u64> {
    crate::sim::production::find_factory(
        &sim.substrate.entities, &sim.interner, &sim.type_tech_levels,
        sim.production(), &sim.session, &sim.debug_tools, &sim.houses,
        &sim.trigger_runtime, &sim.ext_modules, rules, owner, obj,
        skip_busy_airfield, require_online, require_can_build,
    )
}

pub(crate) fn techno_refund_sim(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
) -> Option<i32> {
    crate::sim::production::techno_refund(
        &sim.substrate.entities, &sim.interner, &sim.session, &sim.houses, rules, id,
    )
}

pub(crate) fn super_weapon_available_sim(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
) -> bool {
    crate::sim::superweapon::super_weapon_available(
        &sim.substrate.entities, &sim.interner, &sim.session, &sim.houses,
        &sim.super_weapons, rules, owner, name,
    )
}

pub(crate) fn can_load_query_sim(
    sim: &Simulation,
    carrier: u64,
    from: u64,
    rules: &RuleSet,
) -> crate::sim::radio::RadioResponse {
    crate::sim::radio::receive::can_load_query(
        &sim.substrate.occupancy, &sim.substrate.entities, &sim.interner,
        &sim.house_alliances, &sim.ares_tunnels, carrier, from, rules,
    )
}

pub(crate) fn building_can_be_occupied_by_sim(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    infantry: u64,
) -> bool {
    crate::sim::passenger::building_can_be_occupied_by(
        sim.playfield_bounds(), &sim.substrate.entities, &sim.interner,
        &sim.type_tech_levels, &sim.house_alliances, &sim.houses,
        sim.resolved_terrain.as_ref(), rules, building, infantry,
    )
}

pub(crate) fn can_enter_transport_sim(
    sim: &Simulation,
    rules: &RuleSet,
    passenger: u64,
    carrier: u64,
) -> bool {
    crate::sim::passenger::can_enter_transport(
        sim.playfield_bounds(), &sim.substrate.occupancy, &sim.substrate.entities,
        &sim.interner, &sim.type_tech_levels, &sim.house_alliances, &sim.houses,
        sim.resolved_terrain.as_ref(), &sim.ares_tunnels, rules, passenger, carrier,
    )
}

pub(crate) fn can_build_sim(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
    skip_tech: bool,
    count_in_production: bool,
) -> crate::sim::production::CanBuild {
    crate::sim::production::can_build(
        &sim.substrate.entities, &sim.interner, &sim.type_tech_levels,
        sim.production(), &sim.session, &sim.debug_tools, &sim.houses,
        &sim.trigger_runtime, &sim.ext_modules, rules, owner, obj,
        skip_tech, count_in_production,
    )
}

pub(crate) fn find_base_building_site_sim(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    key: crate::sim::ai_base_site::SiteKey,
) -> (i16, i16) {
    crate::sim::ai_base_site::find_base_building_site(
        sim.playfield_bounds(), sim.playfield_size_height(),
        sim.object_placement_scope_depth(), &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation, sim.base_reservations(),
        &sim.substrate.entities, &sim.interner, &sim.terrain_objects,
        &sim.session, &sim.debug_tools, &sim.houses, sim.zone_grid(),
        sim.path_grid.as_deref(), sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(), rules, owner, ty, key,
    )
}
