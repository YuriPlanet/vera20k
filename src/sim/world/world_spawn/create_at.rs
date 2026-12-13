//! A whole object made at a coordinate in one operation: a Wasm module's
//! `CreateObject`.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionId;
use crate::sim::world::{FrameEffects, PlacementEvidence, Simulation, UninitContext};

impl Simulation {
    /// A Wasm module's `CreateObject`: TechnoType `object` for `owner`,
    /// constructed in limbo, then unlimboed at `coord` facing north with
    /// the placement the map's own objects get, or removed again when it
    /// may not stand there. A building gets its grand opening, and the
    /// object takes `mission` as its next mission. `None` when nothing
    /// stands.
    pub fn create_object_at(
        &mut self,
        object: &ObjectType,
        owner: InternedId,
        coord: DriveCoord,
        mission: Option<MissionId>,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let created = self.construct_object_limbo_at_height(
            object.id.as_str(),
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        )?;
        let Some(placed) = self.reveal_constructed_object_at_coord_with_overlay_context(
            created,
            coord,
            0,
            PlacementEvidence::EvaluateMark,
            rules,
            overlay_registry,
            frame_effects,
        ) else {
            let context = UninitContext::new(rules).with_effects(frame_effects);
            self.uninit_with_context(created, context);
            return None;
        };
        if object.category == ObjectCategory::Building {
            self.grand_opening(placed, false, false, rules, overlay_registry, frame_effects);
        }
        if let Some(mission) = mission
            && let Some((entity, entity_mission)) =
                self.substrate.entities.get_mut_with_mission(placed)
        {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                entity_mission,
                mission,
            );
        }
        Some(placed)
    }
}
