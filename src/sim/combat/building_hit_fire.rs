//! BuildingReceiveDamage44270B..4428F9 foundation-cell OnFire construction.

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::foundation::Foundation;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::anim_class::{AnimConstructorInput, AnimWorldCoord};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::cell_grid;
use crate::sim::world::gated::LifecycleTestEvents;

pub(super) fn spawn(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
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
    waves: &mut WaveStore,
    path_grid: Option<&PathGrid>,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    building: u64,
    warhead: InternedId,
    entry_foundation: &Foundation,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let sparky = interner
        .warhead_type(warhead, rules)
        .is_some_and(|warhead| warhead.sparky);
    for (dx, dy) in entry_foundation.cell_offsets() {
        let Some(target) = substrate.entities.get(building) else {
            break;
        };
        // Virtual+1B8 -> Abstract41BEA0 reads live Location, signed /256,
        // then words. Native44273E/442745 add the old offsets as words.
        let (x, y) =
            crate::sim::movement::coord_cell(ground_pose::position_world_coord(&target.position));
        let x = i32::from(x.wrapping_add(dx)) * 256 + 128;
        let y = i32::from(y.wrapping_add(dy)) * 256 + 128;
        // Map578080 precedes the Sparky test, including its shared Dummy
        // lookup. No bridge-deck adjustment belongs to this ground query.
        let Some(z) =
            ground_pose::ground_surface_z_at([x, y], false, resolved_terrain.as_ref(), path_grid)
        else {
            // Preserve the shared ground owner's unsupported-slope/missing
            // headless-map boundary rather than inventing a fire height.
            continue;
        };
        if !sparky {
            continue;
        }
        let Some(kind) = substrate
            .entities
            .get(building)
            .and_then(|target| interner.object_type(target.type_ref(), rules))
        else {
            break;
        };
        //442793..4427C0 rereads current Type width/height, excluding bib.
        let (width, height) = kind.foundation.dimensions();
        let selected = rng.next_range_i32_inclusive(0, i32::from(width) + i32::from(height) + 5);
        let slot = match selected {
            1..=5 => 0,
            6..=8 => 1,
            9 => 2,
            _ => continue,
        };
        let loops = if slot < 2 {
            rng.next_range_i32_inclusive(1, 3)
        } else {
            1
        };
        let (x, y) = super::super::inviso_scatter::random_direction_coord(
            cell_grid(
                playfield_bounds,
                playfield_size_height,
                resolved_terrain.as_ref(),
            ),
            &mut *rng,
            x,
            y,
            0x60,
            super::super::inviso_scatter::RandomDirectionSnap::Preserve,
        );
        let Some(name) = rules.general.on_fire.get(slot) else {
            // Native442832/442892/4428DE dereferences the selected slot
            // without a length check. Recover invalid native memory access
            // by skipping this fire AFTER the preceding loop/direction draws.
            continue;
        };
        let coordinate = AnimWorldCoord { x, y, z };
        let (rx, ry, sub_x, sub_y, level) = coordinate.to_cell_sub_z();
        let descriptor = AnimClassSpawnDescriptor {
            loop_count: loops,
            draw_flags: 0x600,
            owner: Some(building),
            ..AnimClassSpawnDescriptor::new(interner.intern(name), rx, ry, sub_x, sub_y, level)
        };
        // Anim421EA0 completes Start before SetOwner424B50, through the
        // shared constructor. This fire owns no periodic damage-fire slot.
        let _ = spawn_anim_at_world_with_constructor(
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
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            coordinate,
            AnimConstructorInput::Runtime,
            houses,
        );
    }
}
