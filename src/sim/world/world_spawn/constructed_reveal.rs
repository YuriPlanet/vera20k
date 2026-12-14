//! Unlimbo of a constructed object: a destroyed structure's upgrade host
//! first, then a wall, then the common class entry.
//!
//! Phobos' `BuildingStartFacing` replaces the caller's `DirType` here, at
//! `0x006F6D9E`: the construction constructor already holds the ruled direction
//! in the body facing, so Unlimbo's AH is that value.

use super::construction::{entity_object_type, structure_start_facing_applies};
use super::{constructed_upgrade_host, unlimbo_class_entry};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_upgrades::try_install_building_upgrade;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, UninitContext,
};

impl Simulation {
    /// Infantry51DFF0 places its requested floor coordinate before the common
    /// Object5F4F1B class query. Rejection retains the constructor-held pose
    /// and facing; a successful Techno snaps facing before its idle callback.
    pub(super) fn reveal_constructed_object(
        &mut self,
        stable_id: u64,
        requested_position: RevealPosition,
        facing: u8,
        placement: PlacementEvidence,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        if let Some(host) = constructed_upgrade_host(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            stable_id,
            requested_position,
            rules,
            true,
        ) {
            let installed = host.is_some_and(|host| {
                try_install_building_upgrade(
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &mut self.expiry_listeners,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.super_weapons,
                    &mut self.alpha_shapes,
                    stable_id,
                    host,
                    rules,
                )
            });
            if installed {
                self.uninit_with_context(
                    stable_id,
                    UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            return installed.then_some(stable_id);
        }
        if let Some(outcome) = self.unlimbo_constructed_wall(
            stable_id,
            requested_position,
            rules,
            overlay_registry,
            frame_effects,
            true,
        ) {
            return (outcome == RevealOutcome::Consumed).then_some(stable_id);
        }
        let is_infantry = self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
        let (requested_position, placement) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &mut self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            stable_id,
            requested_position,
            placement,
            rules,
        )?;
        if placement == PlacementEvidence::RejectedEarly {
            let _ = self.try_reveal_entity_with_context(
                stable_id,
                RevealRequest {
                    position: requested_position,
                    placement,
                    logic_eligible: true,
                },
                UninitContext::new(rules).with_effects(frame_effects),
            );
            return None;
        }

        let unlimbo_facing = ruled_structure_facing(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            stable_id,
            rules,
        )
        .unwrap_or(facing);
        let outcome = self.try_reveal_entity_with_context(
            stable_id,
            RevealRequest {
                position: requested_position,
                placement,
                logic_eligible: true,
            },
            UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(Some(unlimbo_facing)),
        );
        if !matches!(outcome, RevealOutcome::Revealed { .. }) {
            return None;
        }
        if let Some(entity) = self.substrate.entities.get_mut(stable_id)
            && is_infantry
        {
            // Infantry51E114 restores its class water sentinel after Foot.
            entity.mission_leaf.reset_infantry_water_state();
        }
        Self::initialize_cloak_after_unlimbo(
            &self.interner,
            &self.session,
            &mut self.substrate,
            stable_id,
            rules,
        );
        // Phobos `BuildingTypeExt::PlaceDown` removes the `CanBeBuiltOn`
        // Terrain object the building now covers (`Hooks.Placing.cpp`:
        // `CanBeBuiltOn` recognized at MapClass::PlaceDown / overlay Unlimbo).
        // Do it after the building is actually revealed so a refused Unlimbo
        // can never consume the Terrain.
        self.remove_buildable_terrain_under(stable_id, rules);
        Some(stable_id)
    }

    pub(super) fn remove_buildable_terrain_under(&mut self, stable_id: u64, rules: &RuleSet) {
        if !rules.phobos() {
            return;
        }
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let Some(ty) = entity_object_type(&self.interner, entity, rules) else {
            return;
        };
        let origin = (entity.position.rx(), entity.position.ry());
        let cells: Vec<(u16, u16)> = ty
            .foundation
            .cell_offsets()
            .map(|(dx, dy)| {
                (
                    origin.0.wrapping_add(dx as u16),
                    origin.1.wrapping_add(dy as u16),
                )
            })
            .collect();
        for cell in cells {
            let Some(id) = self.terrain_objects.id_at(cell) else {
                continue;
            };
            let Some(object) = self.terrain_objects.get(id) else {
                continue;
            };
            let Some(terrain_type) = rules
                .terrain_object_type_case_insensitive(self.interner.resolve(object.type_ref()))
            else {
                continue;
            };
            if !terrain_type.can_be_built_on(
                rules.general.tibtree_can_be_built_on,
                rules.general.terrain_can_be_built_on,
            ) {
                continue;
            }
            self.retire_non_entity_object(id, UninitContext::new(rules));
        }
    }
}

/// The direction a ruled structure carries into Unlimbo (`0x006F6D9E`): the
/// constructor already holds Phobos' `BuildingStartFacing` in the body facing,
/// so Unlimbo's AH is that value instead of the placement caller's direction.
/// `None` leaves the caller direction in place (a stock game, a laser fence and
/// every non-structure).
fn ruled_structure_facing(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    stable_id: u64,
    rules: &RuleSet,
) -> Option<u8> {
    let entity = entities.get(stable_id)?;
    let object = entity_object_type(interner, entity, rules)?;
    structure_start_facing_applies(object, entity.category(), rules)
        .then(|| entities.body_facing_dir(stable_id, session.binary_frame()))
        .flatten()
}
