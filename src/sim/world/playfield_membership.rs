//! A Techno's playfield membership (`TechnoClass+0x3D5`): the record and the
//! writers that compute it from the map's playfield.

#[cfg(all(test, tests_sim_world_p_s))]
use super::Simulation;
use super::UninitContext;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;

pub(crate) use vera20k_sim_world::sim::world::playfield_membership_state::PlayfieldMembership;

/// FootAI4DA63B..670, after Techno/radiation and before Process: an
/// unadmitted BalloonHover Foot enters when its physical Cell is inside.
/// GetCell+1BC is Object5F6960 on all three Foot class tables; reuse its
/// two Map565730 lookups, then Map578540's retained-Cell query. PerCell
/// and Unlimbo instead retain their packed-coordinate578460 semantics.
/// Original gamemd.exe body/callers; no RNG, timer or detach operation.
pub(super) fn promote_balloon_playfield_membership_before_process(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some((entity, status)) = entities.get_with_status(stable_id) else {
        return;
    };
    if !entity.category().is_foot()
        || status.in_playfield()
        || interner
            .object_type(entity.type_ref(), rules)
            .is_none_or(|object| !object.balloon_hover)
    {
        return;
    }
    let (Some(bounds), Some(terrain)) = (playfield_bounds, resolved_terrain) else {
        // A partial Rust world has no Map authority for this writer.
        return;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let cell = crate::sim::movement::ground_pose::query_object_cell(
        &cells,
        crate::sim::movement::ground_pose::position_world_coord(&entity.position),
    );
    if crate::sim::cell_rect::retained_cell_is_in_playfield(cell, Some(bounds), &cells)
        && let Some(status) = entities.status_mut(stable_id)
    {
        status.in_playfield_mut().enter();
    }
}

/// Exact mode-one query for the stored TechnoClass+0x3D5 writer family.
/// Absence means there is no live MapClass authority, not rectangular or
/// permissive fallback authority.
pub(super) fn entity_playfield_membership_mode_one(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    stable_id: u64,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<bool> {
    let bounds = (playfield_bounds)?;
    let entity = entities.get(stable_id)?;
    Some(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        ),
        Some(bounds),
        terrain,
    ))
}

/// Unlimbo's exact establishment writer (`TechnoClass::Unlimbo @
/// 0x006F6CFE`).
pub(super) fn establish_entity_playfield_membership_on_unlimbo(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
    context: UninitContext<'_>,
) {
    let Some(member) = entity_playfield_membership_mode_one(
        playfield_bounds,
        &*entities,
        stable_id,
        context.terrain().or(terrain),
    ) else {
        return;
    };
    if let Some(status) = entities.status_mut(stable_id) {
        status.in_playfield_mut().store(member);
    }
}

/// Ordinary per-cell movement writer (`0x006F511A..0x006F5139`): only
/// promote 0 -> 1. A unit that walks back outside retains membership until
/// an exact writer (teleport or Set_Clipped_LocalSize) clears it.
pub(crate) fn promote_entity_playfield_membership_after_move(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    stable_id: u64,
) {
    if entities
        .status(stable_id)
        .is_none_or(crate::sim::entity_store::HotStatus::in_playfield)
    {
        return;
    }
    if entity_playfield_membership_mode_one(playfield_bounds, &*entities, stable_id, terrain)
        == Some(true)
        && let Some(status) = entities.status_mut(stable_id)
    {
        status.in_playfield_mut().enter();
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "playfield_membership_tests.rs"]
mod tests;
