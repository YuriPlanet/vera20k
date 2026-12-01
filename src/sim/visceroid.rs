//! A visceroid's own AI: `UnitClass::UpdateVisceroid @ 0x00737180`, which
//! `UnitClass::AI @ 0x007360C0` calls for a `SmallVisceroid=` or
//! `LargeVisceroid=` type (`0x0073666B..0x00736685`), after Fire_At_Target
//! and Facing_Update and before its Reload (vt+0x424).
//!
//! - Idle frames: on a Stage value of 90 or more, a value `% 5 == 4` restarts
//!   the Stage at `RandomRanged(0, 2) * 30` and the update ends there, as it
//!   does for any other value; below 90, a value `% 30 == 29` takes a new
//!   `RandomRanged(0, 2) * 30` and the Stage restarts at rate 1 either way
//!   (`0x00737198..0x00737255`). Both draws are Scenario's.
//! - A moving one (locomotor vt+0x10) does nothing more.
//! - A small one looks at the first ground object of each neighbour cell, N
//!   first (`0x0089F688`): the first small visceroid Unit it finds is sent to
//!   it (vt+0x480(this, 1)) unless that one has a NavCom (`+0x5A4`) or a
//!   TarCom (`+0x2B4`), when nothing happens; then its wander direction
//!   resets (`0x00737280..0x0073736C`).
//! - With neither NavCom nor TarCom of its own it wanders: it keeps its
//!   direction (`+0x6D4`) on a `RandomRanged(0, 2)` other than 0, else (or
//!   with none) stores `RandomRanged(0, 7)`; it heads for the neighbour cell
//!   there when its Can_Enter_Cell (vt+0x1AC) admits it, and otherwise the
//!   direction resets (`0x0073730E..0x00737419`).
//!
//! gamemd has no merge: two small visceroids come together and stay small.
//! Ares merges them ([`ares_visceroid_merge`], hook `0x00739F21`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::store_techno_type;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::first_ground_cell_object;
use crate::sim::world::foot_can_enter;
use crate::sim::world::gated::DebugTools;
use crate::util::direction::DIRECTION_DELTAS;

/// UnitClass `+0x6D4` `IdleWanderDirection`: the direction a visceroid's
/// wander last took, -1 for none (constructor `0x00735410`). Only
/// [`Simulation::unit_update_visceroid`] writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct IdleWander {
    direction: i32,
}

impl Default for IdleWander {
    fn default() -> Self {
        Self { direction: -1 }
    }
}

impl IdleWander {
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        std::hash::Hash::hash(&self.direction, hasher);
    }
}

impl Simulation {
    /// `UnitClass::UpdateVisceroid @ 0x00737180` for the Unit `id`; see the
    /// module doc.
    pub(crate) fn unit_update_visceroid(&mut self, id: u64, rules: &RuleSet) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        if entity.category() != EntityCategory::Unit
            || !(object.small_visceroid || object.large_visceroid)
        {
            return;
        }
        let small = object.small_visceroid;
        let now = self.session.binary_frame() as i32;
        let value = entity.native_stage().value();
        if value >= 90 {
            if value % 5 == 4 {
                let value = self.scenario_rng.next_range_i32_inclusive(0, 2) * 30;
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.restart_native_stage(value, now, 1);
                }
            }
            return;
        }
        let value = if value % 30 == 29 {
            self.scenario_rng.next_range_i32_inclusive(0, 2) * 30
        } else {
            value
        };
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return;
        };
        entity.restart_native_stage(value, now, 1);
        if crate::sim::movement::motion_query::is_moving(entity) != Some(false) {
            return;
        }
        let cell = (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        );
        if small {
            for (dx, dy) in DIRECTION_DELTAS {
                let Some(other) = first_ground_unit(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.terrain_objects,
                    cell.0 + dx,
                    cell.1 + dy,
                ) else {
                    continue;
                };
                let Some(other_entity) = self.substrate.entities.get(other) else {
                    continue;
                };
                if !self
                    .object_type(other_entity.type_ref(), rules)
                    .is_some_and(|object| object.small_visceroid)
                {
                    continue;
                }
                if other_entity.navigation.nav_com().is_some()
                    || other_entity.attack_target.target().is_some()
                {
                    return;
                }
                let _ = crate::sim::mission::authority::leave_destination_represented(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    other,
                    Some(NavTargetRef::object(id)),
                    rules,
                    false,
                );
                set_idle_wander(&mut self.substrate.entities, id, -1);
                return;
            }
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if entity.navigation.nav_com().is_some() || entity.attack_target.target().is_some() {
            return;
        }
        let kept = entity.seldom.idle_wander.direction;
        let direction = if kept == -1 || self.scenario_rng.next_range_i32_inclusive(0, 2) == 0 {
            let direction = self.scenario_rng.next_range_i32_inclusive(0, 7);
            set_idle_wander(&mut self.substrate.entities, id, direction);
            direction
        } else {
            kept
        };
        let (dx, dy) = DIRECTION_DELTAS[(direction & 7) as usize];
        let target = (cell.0 + dx, cell.1 + dy);
        if wander_cell_admits(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            cell,
            target,
            direction,
            rules,
        ) && let (Ok(rx), Ok(ry)) = (u16::try_from(target.0), u16::try_from(target.1))
        {
            let _ = crate::sim::mission::authority::leave_destination_represented(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                id,
                Some(NavTargetRef::cell(rx, ry)),
                rules,
                false,
            );
            return;
        }
        set_idle_wander(&mut self.substrate.entities, id, -1);
    }
}

/// The first ground object of a cell (`CellClass+0xE4`), when it is a
/// Unit (What_Am_I 1).
fn first_ground_unit(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    x: i32,
    y: i32,
) -> Option<u64> {
    let cell = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    match first_ground_cell_object(occupancy, terrain_objects, cell)? {
        CellObjectMember::Entity(id) => entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Unit)
            .map(|_| id),
        _ => None,
    }
}

/// The wander's Can_Enter_Cell (vt+0x1AC) for `target` in `direction`,
/// at the visceroid's effective cell level (`0x005F5F00`) from its own
/// cell: code 0 admits.
fn wander_cell_admits(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    cell: (i32, i32),
    target: (i32, i32),
    direction: i32,
    rules: &RuleSet,
) -> bool {
    let (Some(terrain), Some(entity)) = (resolved_terrain, entities.get(id)) else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let narrow = |(x, y): (i32, i32)| (x as i16, y as i16);
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let args = InfantryEntryArgs {
        direction,
        height: crate::sim::movement::ground_pose::query_object_cell_height(
            &cells,
            coord,
            entity.on_bridge(),
        ),
        previous_cell: Some(cells.lookup(narrow(cell))),
    };
    foot_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        resolved_terrain,
        overlays,
        ares_firestorm,
        id,
        cells.lookup(narrow(target)),
        args,
        rules,
    )
    .is_ok_and(|code| code == 0)
}

/// Ares 3.0 `UnitClass_UpdatePosition_Visceroid @ 1004C530` (hook
/// `0x00739F21`, Per_Cell_Process's arrival arm right after
/// Contact_With_Whom): a small visceroid whose NavCom (`+0x5A4`) is
/// another small visceroid Unit, arriving in that one's cell (both
/// GetCoords), makes it the `[General] LargeVisceroid=` type at that
/// type's Strength ([`store_techno_type`]), refreshes its cell's
/// threat (`TechnoClass::UpdateThreatInCell`) and leaves the game itself
/// (UnInit, no death or kill; left for the world caller, which applies
/// it when this returns); Per_Cell_Process ends there (`0x0073B0A5`).
/// Answers whether it merged.
pub(crate) fn ares_visceroid_merge(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let small = |interner: &StringInterner, entity: &crate::sim::game_entity::GameEntity| {
        entity.category() == EntityCategory::Unit
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.small_visceroid)
    };
    let Some(entity) = substrate.entities.get(id).filter(|e| small(&*interner, e)) else {
        return false;
    };
    let Some(large) = rules.general.large_visceroid.as_deref().and_then(|name| {
        rules.object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, name)
    }) else {
        return false;
    };
    let Some(other) = entity
        .navigation
        .nav_com()
        .and_then(NavTargetRef::object_id)
        .filter(|&other| {
            substrate
                .entities
                .get(other)
                .is_some_and(|e| small(&*interner, e))
        })
    else {
        return false;
    };
    let terrain = resolved_terrain;
    let cell = |id: u64| {
        substrate.entities.get(id).map(|entity| {
            let coord = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
            (coord.x >> 8, coord.y >> 8)
        })
    };
    if cell(id) != cell(other) {
        return false;
    }
    store_techno_type(&mut substrate.entities, &mut *interner, other, large, rules);
    // Health at the new type's Strength (`+0x6C`).
    if let Some(entity) = substrate.entities.get_mut(other) {
        entity.health.set(large.strength);
    }
    refresh_spatial_threat(
        &mut *substrate,
        &*interner,
        alliances,
        &mut *houses,
        resolved_terrain,
        other,
        rules,
        None,
    );
    substrate
        .call_follow_ups
        .push(crate::sim::world::CallFollowUp::Teardown(
            crate::sim::world::Teardown::UnInit { id, effects: true },
        ));
    true
}

fn set_idle_wander(entities: &mut EntityStore, id: u64, direction: i32) {
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.idle_wander.direction = direction;
    }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "visceroid_tests.rs"]
mod tests;
