use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::anim_class::{AnimConstructorInput, AnimWorldCoord};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;

/// AircraftClass::AI414ED0..414F42, after Foot/alive/sinking and before
/// off-map removal: emit at raw Object.Location on the global frame's
/// signed remainder. Anim421EA0 owns all constructor draws and lifecycle;
/// this producer adds no timer, attachment, house or RNG draw.
pub(crate) fn emit_aircraft_trailer(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) -> Result<(), String> {
    let Some(entity) = substrate.entities.get(id) else {
        return Ok(());
    };
    if !entity.category().is_aircraft() {
        return Ok(());
    }
    let coord = AnimWorldCoord::from(position_world_coord(&entity.position));
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return Ok(());
    };
    let trailer = object.aircraft_trailer();
    let Some(animation) = trailer.animation() else {
        //414EFC skips even an invalid divisor when the pointer is null.
        return Ok(());
    };
    let frame = session.binary_frame() as i32;
    let delay = trailer.spawn_delay();
    let remainder = frame.checked_rem(delay).ok_or_else(|| {
        format!("AircraftClass::AI414F06 cannot divide signed frame {frame} by SpawnDelay {delay}")
    })?;
    if remainder != 0 {
        return Ok(());
    }
    let type_name = interner.intern(animation);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: 1,
        draw_flags: 0x600,
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
    };
    let spawned = spawn_anim_at_world_with_constructor(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
        AnimConstructorInput::Runtime,
        houses,
    )
    .map_err(|error| format!("AircraftClass::AI414F42 trailer: {error}"))?;
    if rules.phobos() {
        // Phobos `AircraftClass_AI_Trailer` (`Ext/Aircraft/Hooks.cpp`,
        // `0x414F10`): the trailer keeps the aircraft's house through
        // `SetAnimOwnerHouseKind(anim, owner, nullptr, false, true)`,
        // `SetInvoker(pThis)` and `IsTechnoTrailerAnim`.
        let owner = substrate
            .entities
            .get(id)
            .map(crate::sim::game_entity::GameEntity::owner);
        if let Some(house) = owner {
            let type_id = interner.intern(animation);
            if let Some(houses) = houses {
                crate::sim::combat::destruction_effects::apply_phobos_set_anim_owner_house_kind(
                    &mut *substrate,
                    &*interner,
                    rng,
                    houses,
                    spawned,
                    type_id,
                    rules,
                    Some(house),
                );
            } else {
                substrate.set_anim_owner_house(spawned, house);
            }
            substrate.set_anim_invoker(spawned, Some(id), Some(house));
        }
        substrate.mark_anim_techno_trailer(spawned);
    }
    Ok(())
}
