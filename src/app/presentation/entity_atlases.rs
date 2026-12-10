//! Presentation-side entity atlas growth, cell lighting sync, and occupied
//! overlay render-index updates driven after simulation ticks.

use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;

/// Check the entity atlases against the looks changed since the last check
/// ([`EntityAtlasCheck`]): whether they may lack something the world draws.
/// A world away on the simulation thread is checked once it is back.
///
/// [`EntityAtlasCheck`]: crate::render::entity_atlas_growth::EntityAtlasCheck
pub(crate) fn atlas_check_finds_miss(
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
) -> bool {
    if sim_runtime.is_lent() {
        return false;
    }
    let Some(runtime) = sim_runtime.runtime() else {
        return false;
    };
    let house_colors = presentation
        .relation_color_map
        .as_ref()
        .unwrap_or(&presentation.house_color_map);
    let miss = presentation.atlas_check.finds_miss(
        &runtime.simulation,
        Some(&runtime.resources.rules),
        presentation.sprite_atlas.as_ref(),
        presentation.unit_atlas.as_ref(),
        house_colors,
    );
    if !miss {
        presentation
            .atlas_check
            .checked(&runtime.simulation, house_colors);
    }
    miss
}

/// The presentation-owned light transaction's pass work
/// ([`MatchLighting::after_pass`](crate::app::presentation::lighting::MatchLighting::after_pass)).
pub(crate) fn refresh_cell_lighting(
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
) {
    let Some(runtime) = sim_runtime.runtime() else {
        return;
    };
    let Some(terrain) = runtime.resources.terrain_template.as_ref() else {
        return;
    };
    presentation.lighting.after_pass(
        terrain,
        &runtime.simulation,
        presentation.in_game_options.detail_level,
    );
}

/// Admit the voxel models and grow the SHP atlas when the atlas check finds a
/// changed look they lack, and again after a growth publishes. A new voxel
/// model's pictures are drawn the first time a frame shows them
/// ([`crate::render::unit_atlas::admit_world_and_image_models`]); the SHP raster runs on
/// a worker ([`EntityAtlasGrowth::start`]) and [`publish_entity_atlas_growth`]
/// completes it. Reuses the process asset manager instead of creating a new
/// one (avoids re-opening all MIX archives from disk).
///
/// [`EntityAtlasGrowth::start`]: crate::render::entity_atlas_growth::EntityAtlasGrowth::start
pub(crate) fn refresh_entity_atlases(
    renderer: &RendererState,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    process_assets: &ProcessAssets,
) {
    // The refresh asks the live world's objects, which the world copy beside
    // a lent tick lacks: a refresh asked then (a growth published beside the
    // tick) waits for the tick's tail.
    let lent = sim_runtime.is_lent();
    presentation.atlas_refresh_owed = lent;
    if lent {
        return;
    }
    let Some(rt) = sim_runtime.runtime() else {
        return;
    };
    let Some(asset_manager) = process_assets.manager() else {
        log::warn!("Atlas refresh skipped: no asset manager available");
        return;
    };
    crate::render::unit_atlas::admit_world_and_image_models(
        &mut presentation.unit_atlas,
        rt.simulation.entities(),
        rt.simulation.ext_module_images(),
        asset_manager,
        Some(&rt.resources.rules),
        Some(rt.simulation.interner()),
        renderer.gpu.device().limits().max_texture_dimension_2d,
    );
    let house_colors = presentation
        .relation_color_map
        .as_ref()
        .unwrap_or(&presentation.house_color_map);
    presentation.atlas_growth.start(
        &crate::render::entity_atlas_growth::GrowthSource {
            sim: &rt.simulation,
            rules: Some(&rt.resources.rules),
            asset_manager,
            house_colors,
            theater_name: &presentation.theater_name,
            theater_ext: &presentation.theater_ext,
            max_texture_dimension_2d: renderer.gpu.device().limits().max_texture_dimension_2d,
        },
        presentation.sprite_atlas.as_ref(),
    );
    // A growth this found running checks the whole world again once it
    // publishes (`publish_entity_atlas_growth`).
    presentation
        .atlas_check
        .checked(&rt.simulation, house_colors);
}

/// Publish the finished atlas growths before a picture is judged, then start
/// the growths the world still needs. `wait` blocks until none runs, so
/// captures draw complete atlases and never depend on worker timing.
pub(crate) fn publish_entity_atlas_growth(
    renderer: &RendererState,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    process_assets: &ProcessAssets,
    wait: bool,
) {
    loop {
        let gpu = &renderer.gpu;
        if !presentation.atlas_growth.publish(
            gpu.device(),
            gpu.queue(),
            &renderer.batch_renderer,
            &mut presentation.sprite_atlas,
            wait,
        ) {
            return;
        }
        refresh_entity_atlases(renderer, sim_runtime, presentation, process_assets);
        if !wait {
            return;
        }
    }
}

/// Upsert authoritative occupied-overlay entries into `presentation.overlays`.
///
/// Background: the overlay renderer iterates `presentation.overlays`, the static list
/// loaded from the map's `[OverlayPack]`. Sim-side mutations that create new
/// overlay cells (TIBTRE ore spawn, ore_growth spread) update `OverlayGrid`
/// but never touched `presentation.overlays`, so the new cells were invisible even
/// though their sim state and pathfinding were correct. A coordinate can also
/// be cleared and later receive a different overlay variant; the renderer only
/// accepts live data when the cached identity matches. This sync therefore
/// inserts absent coordinates and updates identity plus frame in place for
/// existing coordinates. Candidates may be one frame's delta or the full live
/// occupied set returned after snapshot restoration.
///
/// Cleared cached entries are render-inert because the renderer treats live
/// `OverlayGrid` state as authoritative; a later occupied update or post-load
/// snapshot replaces their stale identity. Unrelated entries retain their order
/// and fields.
pub(crate) fn upsert_occupied_overlay_render_entries(
    presentation: &mut MatchPresentationState,
    candidates: Vec<crate::map::overlay::OverlayEntry>,
) {
    let synced = presentation.overlays.upsert_occupied(candidates);
    if synced != 0 {
        log::trace!(
            "Synced {} occupied cells from OverlayGrid to state.overlays",
            synced
        );
    }
}

// The slot-retaining coordinate upsert lives on OverlayRenderIndex (F08);
// its contract tests moved with it. Tests here drive the index directly.
#[cfg(test)]
fn upsert_overlay_entries(
    existing: &mut Vec<crate::map::overlay::OverlayEntry>,
    candidates: Vec<crate::map::overlay::OverlayEntry>,
) -> usize {
    let mut index = crate::app::presentation::overlay_index::OverlayRenderIndex::default();
    index.replace_from_source(std::mem::take(existing));
    let synced = index.upsert_occupied(candidates);
    *existing = index.as_slice().to_vec();
    synced
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::upsert_overlay_entries;
    use crate::map::overlay::OverlayEntry;

    fn entry(rx: u16, ry: u16, overlay_id: u8, frame: u8) -> OverlayEntry {
        OverlayEntry {
            rx,
            ry,
            overlay_id,
            frame,
        }
    }

    #[test]
    fn upsert_updates_existing_and_inserts_absent_coordinates() {
        let mut existing = vec![entry(5, 5, 2, 0)];
        let candidates = vec![entry(5, 5, 2, 3), entry(6, 6, 2, 0)];
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 2);
        assert_eq!(existing.len(), 2);
        assert_eq!(existing[0].frame, 3);
        assert_eq!((existing[1].rx, existing[1].ry), (6, 6));
    }

    #[test]
    fn upsert_identical_existing_entries_is_a_noop() {
        let mut existing = vec![entry(1, 1, 2, 0), entry(2, 2, 3, 5)];
        let candidates = existing.clone();
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 0);
    }
}
