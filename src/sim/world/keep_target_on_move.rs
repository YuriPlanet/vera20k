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

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::bomb::BombList;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::in_range;
use crate::sim::combat::line_of_fire::{CellBuildings, LineOfFireInputs};
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_against_with_world,
};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;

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
    houses: &Houses,
    bombs: &BombList,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if !entity.category().is_unit() {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !object.keep_target_on_move || !rules.phobos() {
        return false;
    }
    let Some(target) = entities.attack_target_of(id) else {
        return false;
    };
    let selection_world = WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    };
    in_range::techno_can_fire_at_target_with_world(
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
        Some(&selection_world),
    )
}

/// What `UnitClass::AI`'s `UpdateKeepTargetOnMove` asks the caller to do after
/// measuring the current target. Keeping the decision as data leaves the
/// object pass to apply target and mission changes through their owners.
pub(crate) enum KeepTargetAction {
    Keep,
    ClearLatch,
    DropTarget,
    QueueAttack,
}

/// `UnitClass::AI`'s `UpdateKeepTargetOnMove` (`0x00736480`): run after
/// FootClass::AI, before the Unit body's second Ready/Commence.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_keep_target_on_move(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    occupancy: &OccupancyGrid,
    house_alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &BombList,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> KeepTargetAction {
    let Some((entity, core, orders)) = entities.get_with_core_and_mission(id) else {
        return KeepTargetAction::Keep;
    };
    if !entity.keep_target_on_move || !entity.category().is_unit() {
        return KeepTargetAction::Keep;
    }
    let mission = orders.effective().known();
    let target = core.attack_target().target();
    let Some(target) = target else {
        // Phobos clears the latch when the target has gone.
        return KeepTargetAction::ClearLatch;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return KeepTargetAction::Keep;
    };
    let enabled = rules.phobos() && object.keep_target_on_move;
    let weapon_index = object.keep_target_on_move_weapon;
    let no_more_pursuit = object.keep_target_on_move_no_more_pursuit;
    let extra_distance = object.keep_target_on_move_extra_distance;
    if !enabled {
        return KeepTargetAction::DropTarget;
    }
    // A stopped Unit that should keep pursuing re-enters Attack instead of
    // measuring the target out of range and dropping it.
    if mission == Some(MissionType::Guard) && !no_more_pursuit {
        return KeepTargetAction::QueueAttack;
    }
    if !matches!(mission, Some(MissionType::Move) | Some(MissionType::Guard)) {
        return KeepTargetAction::Keep;
    }
    let weapon = if weapon_index >= 0 {
        combat_weapon::get_weapon(entity, object, weapon_index, entities, rules, interner).cloned()
    } else {
        let facts = combat_weapon::attacker_facts_with_gattling_stage(
            entity,
            *orders,
            object,
            entities.gattling(id).stage(),
        );
        let selection_world = WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        };
        select_weapon_against_with_world(
            rules,
            entity,
            object,
            &facts,
            Some(&target),
            entities,
            terrain_objects,
            overlay_grid,
            binary_frame,
            interner,
            resolved_terrain,
            Some(house_alliances),
            Some(&selection_world),
        )
        .and_then(|(_, selected)| selected)
        .map(|selected| selected.weapon.clone())
    };
    // SelectWeapon/GetWeapon with no record asks no range, as Phobos'
    // `GetWeapon(index)` null branch leaves the latch alone.
    let Some(mut weapon) = weapon else {
        return KeepTargetAction::Keep;
    };
    // Phobos adds leptons to the record's `Range` for the duration of the
    // test. External data can ask for an absurd distance; clamp the
    // arithmetic rather than wrap into an always-in-range sentinel.
    if extra_distance != 0 {
        weapon.range_leptons = weapon.range_leptons.saturating_add(extra_distance);
    }
    let Some(terrain) = resolved_terrain else {
        return KeepTargetAction::Keep;
    };
    let los = LineOfFireInputs {
        overlay_grid,
        overlay_registry: Some(rules.overlay_registry()),
        alliances: Some(house_alliances),
        buildings: Some(CellBuildings::of(occupancy, entities)),
    };
    if in_range::in_range_with_weapon(
        entities,
        terrain_objects,
        interner,
        id,
        &target,
        terrain,
        &los,
        &weapon,
        rules,
    ) {
        return KeepTargetAction::Keep;
    }
    KeepTargetAction::DropTarget
}

pub(crate) fn set_keep_target_on_move(entities: &mut EntityStore, id: u64, value: bool) {
    if let Some(entity) = entities.get_mut(id) {
        entity.keep_target_on_move = value;
    }
}
