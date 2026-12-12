//! Phobos `[VehicleType] KeepTargetOnMove`, ported from
//! `UnitExt::UpdateKeepTargetOnMove` (`src/Ext/Unit/Body.cpp:106-158`), its
//! Move-order hook (`Techno/Hooks.Misc.cpp:1122-1160`, `0x004C7462`) and its
//! `UnitClass::AI` call (`Techno/Hooks.cpp:60-82`, `0x00736480`).
//!
//! The ordinary Move event still clears a Foot's TarCom after the hook point
//! (`0x004C7467` SetTarget), so a type with the flag keeps the target only by
//! skipping that setter and writing the destination itself. A per-unit latch
//! then asks the range again in `UnitClass::AI`, after FootClass::AI and before
//! the Unit body's second Ready/Commence: the target is dropped once it is out
//! of the configured weapon's reach, or, while the Unit has stopped on Guard
//! with `NoMorePursuit=no`, an Attack mission is queued so it resumes pursuit.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::in_range;
use crate::sim::combat::line_of_fire::{CellBuildings, LineOfFireInputs};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::queue_mission;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::{FrameEffects, Simulation};

/// The Move arm's pre-setter hook: `0x004C7462` only keeps the target when
/// the event carries no target object, the actor is a Unit whose type
/// enables the feature, its TarCom is non-null and `IsCloseEnoughToAttack`
/// accepts that target (`CanFireAtTarget`, `0x006F7780`). The caller then
/// returns before `assign_target_represented` and the open-topped target
/// copy, as Phobos' return to `0x004C74C0` does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn keep_target_on_move_keeps_move_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Unit {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !object.keep_target_on_move || !rules.phobos() {
        return false;
    }
    let Some(target) = entity.attack_target.target() else {
        return false;
    };
    in_range::techno_can_fire_at_target(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        target,
        rules,
        Some(rules.overlay_registry()),
    )
}

impl Simulation {
    /// `UnitClass::AI`'s `UpdateKeepTargetOnMove` (`0x00736480`): run after
    /// FootClass::AI, before the Unit body's second Ready/Commence.
    pub(crate) fn update_keep_target_on_move(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if !entity.keep_target_on_move || entity.category() != EntityCategory::Unit {
            return;
        }
        let mission = entity.mission.effective().known();
        let target = entity.attack_target.target();
        let Some(target) = target else {
            // Phobos clears the latch when the target has gone.
            set_keep_target_on_move(&mut self.substrate.entities, id, false);
            return;
        };
        let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let enabled = rules.phobos() && object.keep_target_on_move;
        let weapon_index = object.keep_target_on_move_weapon;
        let no_more_pursuit = object.keep_target_on_move_no_more_pursuit;
        let extra_distance = object.keep_target_on_move_extra_distance;
        if !enabled {
            let _ = self.assign_target_represented(id, None, rules, frame_effects);
            set_keep_target_on_move(&mut self.substrate.entities, id, false);
            return;
        }
        // A stopped Unit that should keep pursuing re-enters Attack instead of
        // measuring the target out of range and dropping it.
        if mission == Some(MissionType::Guard) && !no_more_pursuit {
            queue_mission(&mut self.substrate.entities, id, MissionType::Attack);
            set_keep_target_on_move(&mut self.substrate.entities, id, false);
            return;
        }
        if !matches!(mission, Some(MissionType::Move) | Some(MissionType::Guard)) {
            return;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let weapon = if weapon_index >= 0 {
            combat_weapon::get_weapon(
                entity,
                object,
                weapon_index,
                &self.substrate.entities,
                rules,
                &self.interner,
            )
            .cloned()
        } else {
            let facts = combat_weapon::attacker_facts(entity, object);
            combat_weapon::select_weapon_against(
                rules,
                entity,
                object,
                &facts,
                Some(&target),
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                &self.interner,
                self.map.resolved_terrain.as_ref(),
                Some(&self.house_alliances),
            )
            .and_then(|(_, selected)| selected)
            .map(|selected| selected.weapon.clone())
        };
        // SelectWeapon/GetWeapon with no record asks no range, as Phobos'
        // `GetWeapon(index)` null branch leaves the latch alone.
        let Some(mut weapon) = weapon else {
            return;
        };
        // Phobos adds leptons to the record's `Range` for the duration of the
        // test. External data can ask for an absurd distance; clamp the
        // arithmetic rather than wrap into an always-in-range sentinel.
        if extra_distance != 0 {
            weapon.range_leptons = weapon.range_leptons.saturating_add(extra_distance);
        }
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return;
        };
        let los = LineOfFireInputs {
            overlay_grid: self.map.overlay_grid.as_ref(),
            overlay_registry: Some(rules.overlay_registry()),
            alliances: Some(&self.house_alliances),
            buildings: Some(CellBuildings::of(
                &self.substrate.occupancy,
                &self.substrate.entities,
            )),
        };
        if in_range::in_range_with_weapon(
            &self.substrate.entities,
            &self.terrain_objects,
            &self.interner,
            id,
            &target,
            terrain,
            &los,
            &weapon,
            rules,
        ) {
            return;
        }
        let _ = self.assign_target_represented(id, None, rules, frame_effects);
        set_keep_target_on_move(&mut self.substrate.entities, id, false);
    }
}

fn set_keep_target_on_move(entities: &mut EntityStore, id: u64, value: bool) {
    if let Some(entity) = entities.get_mut(id) {
        entity.keep_target_on_move = value;
    }
}
