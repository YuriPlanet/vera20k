//! `FootClass::PerCellProcess @ 0x004D882F..0x004D896E`: the range stop a
//! Foot takes on entering a cell while it chases a Foot TarCom.
//!
//! Walk infantry take the whole stop at their completion (`walk_host.rs`). A
//! unit takes it from its locomotor's PerCell (a Drive or Ship track terminal
//! in `track_host.rs`, Hover's Process, a Jumpjet's touchdown, a Teleport
//! arrival).

use super::ground_pose;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::bomb::BombList;
use crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld;
use crate::sim::combat::{self, TargetKind};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_approach::foot_target_weapon;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;

/// Whether the range stop halts `id`; the caller then applies its class's
/// `Set_Destination(NULL, 1)` and the `+0x5E0 = -1` write
/// (`0x004D8960..0x004D896E`).
///
/// The weapon is selected against TarCom first (`0x004D883A`); only a Foot
/// TarCom (`+0x14 & 4`, `0x004D8852`) is measured, from the target's
/// actual coordinate:
/// - an `OpenTopped=` mover: the 3-D distance is strictly under
///   GetWeaponRange of that weapon, which caps it at the riders' shortest
///   (`0x004D885C..0x004D88F4`);
/// - any other mover: InRange against the cell under the target
///   (`0x004D88F9..0x004D8914`). Its map lookup precedes the gates below
///   and can stamp the shared Dummy.
///
/// The stop then needs [`range_stop_admits`]. No draw. `registry` feeds
/// only the InRange arm's line of fire.
pub(super) fn foot_per_cell_range_stop(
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
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let Some((actor, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let Some(target) = hot.attack_target().target() else {
        return false;
    };
    let TargetKind::Entity(target_id) = target else {
        return false;
    };
    let Some(target_entity) = entities.get(target_id) else {
        return false;
    };
    if target_entity.category() == EntityCategory::Structure {
        return false;
    }
    let Some(actor_type) = interner.object_type(actor.type_ref(), rules) else {
        return false;
    };
    let mission = hot.mission();
    let admits = range_stop_admits(actor, mission);
    // Actual target coordinate, independent of any retained locomotor head.
    let xyz = ground_pose::position_world_coord(&target_entity.position);
    let target_cell = ((xyz.x / 256) as i16, (xyz.y / 256) as i16);
    // When the target cell is a real map cell (or OpenTopped measures 3-D
    // distance directly), the range check cannot stamp the fallback cell, so
    // non-admitted missions and queued moves can return before weapon selection
    // and line-of-fire checks.
    if !admits
        && (actor_type.open_topped
            || resolved_terrain.is_none_or(|terrain| {
                terrain
                    .native_fixed_cell_index(target_cell.0, target_cell.1)
                    .is_some()
            }))
    {
        return false;
    }
    let reached = (|| {
        let selection_world = WeaponSelectionWorld {
            houses,
            bombs,
            occupancy: Some(occupancy),
        };
        let (index, selected) = foot_target_weapon(
            entities,
            interner,
            terrain_objects,
            alliances,
            Some(&selection_world),
            resolved_terrain,
            overlays,
            binary_frame,
            actor,
            actor_type,
            target,
            rules,
        )?;
        if actor_type.open_topped {
            let own = ground_pose::position_world_coord(&actor.position);
            let distance = crate::util::native_x87::distance_3d_leptons(
                [own.x, own.y, own.z],
                [xyz.x, xyz.y, xyz.z],
            );
            let range = combat::combat_weapon::weapon_range(
                actor, actor_type, index, entities, rules, interner,
            );
            return Some(distance < range);
        }
        let terrain = resolved_terrain?;
        let cell = terrain.native_cell_identity(target_cell);
        // Reuse the existing range/source owners with the SAME weapon;
        // selecting again against a Cell would change the native slot. An
        // empty slot is never in range (0x006F7237), after the lookup.
        combat::in_range::cell_target_in_range(
            actor,
            cell,
            selected?.weapon,
            rules,
            interner,
            terrain,
            &combat::line_of_fire::LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
            },
            Some(entities),
        )
    })()
    .unwrap_or(false);
    reached && admits
}

/// The range stop's gates after its measurement: Rescue, Area Guard, Attack
/// or Hunt (`0x004D8916..0x004D8950`) with an empty NavQueue (`+0x598`,
/// `0x004D8956`).
fn range_stop_admits(entity: &GameEntity, mission: crate::sim::mission::MissionCom) -> bool {
    [21, 11, 1, 15].contains(&mission.effective().raw()) && entity.navigation.nav_queue().is_empty()
}
