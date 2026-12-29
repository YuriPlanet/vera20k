//! Replay each retained Display layer without sorting by texture or depth.
//! Draws keep retained parent order wherever their pixels overlap; disjoint
//! draws of one transaction family share a stage ([`super::object_stages`]),
//! so Anim bodies, shadows, lights, Sparks and status do not split the
//! ordinary pass per parent.

use crate::render::batch::BatchRenderer;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::palette_textures::PaletteSet;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::terrain_draw::{
    DestinationEditCommand, IntervalDraw, PackedComposite, PackedCompositePiece, PackedSpriteKind,
    SurfaceLineBatch, TerrainBatchStats, TerrainDrawRenderer, TranslucentShpCommand,
    translucent_shp_eligible,
};
use crate::render::unit_atlas::UnitAtlas;
use crate::render::unit_pose_cache::VxlPoseFrameCache;

use super::draw_plan_lowering::{ObjectDrawRun, ObjectLayerPass, ObjectTexture};
use super::object_stages::{ObjectStages, StageKind};
use crate::render::tactical_draw_plan::RenderZPolicy;

/// Native static trees6D97D0, background bases6D9920 and the subsequent
/// Display sweep6D8DB0 use the same sprite payload and GPU blitters at their
/// respective frame phases.
#[derive(Clone, Copy)]
pub(super) enum ObjectDrawPhase {
    StaticTree,
    BuildingBase,
    Display,
}

/// One planned draw. An ordinary item is one instance of `runs[run]`;
/// adjacent instances of one run re-coalesce into a single range at replay.
enum StageItem {
    Ordinary {
        run: usize,
        index: u32,
    },
    /// Index into the frame-local `packed_composites` side vector.
    Packed(usize),
    TranslucentShp(TranslucentShpCommand),
    Edit(DestinationEditCommand),
    /// A record of this frame's prepared combat-light renderer.
    Light(usize),
    Lines(SurfaceLineBatch),
    /// A status parent of `extras_runs` without a pulse marker: ordinary
    /// stores from the extras instance buffer.
    Status(usize),
}

/// Dispatch the already-lowered native Display sequence without re-sorting it.
///
/// Every run is a contiguous slice of one flat instance buffer. Texture page,
/// atlas family, and `SpriteInstance.depth` select only GPU state; none can
/// change the retained Display parent order carried by `TacticalDrawPlan`
/// for any pixel. Only a status run with a pulse marker is a barrier:
/// everything planned before it replays first.
pub(super) fn draw_native_object_pass<'a>(
    encoder: &mut wgpu::CommandEncoder,
    phase: ObjectDrawPhase,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    tactical: [u32; 4],
    batch: &'a BatchRenderer,
    buffer: Option<(&'a wgpu::Buffer, u32)>,
    ground: &'a ObjectLayerPass,
    overlay_atlas: Option<&'a OverlayAtlas>,
    unit_atlas: Option<&'a UnitAtlas>,
    pose_cache: Option<&'a VxlPoseFrameCache>,
    sprite_atlas: Option<&'a SpriteAtlas>,
    palette_set: Option<&'a PaletteSet>,
    zshape: &'a wgpu::BindGroup,
    extras: Option<(
        &'a crate::render::selection_overlay::SelectionOverlay,
        &'a wgpu::Buffer,
        Option<&'a crate::render::batch::BatchTexture>,
    )>,
    mut lights: Option<&mut crate::render::combat_light::CombatLightRenderer>,
) -> TerrainBatchStats {
    let mut stats = TerrainBatchStats::default();
    assert_eq!(
        buffer.map_or(0, |(_, count)| count as usize),
        ground.instances.len()
    );
    let packed_binding = |target| match target {
        ObjectTexture::VoxelGroup(_) => unreachable!("grouped draws are ordinary"),
        ObjectTexture::UnitAtlasPage(page) => unit_atlas
            .and_then(|atlas| atlas.pages().get(page))
            .zip(palette_set)
            .map(|(texture, palette)| {
                (
                    &texture.bind_group,
                    &palette.bind_group,
                    PackedSpriteKind::Voxel,
                )
            }),
        ObjectTexture::UnitPosePage(page) => pose_cache
            .and_then(|cache| cache.page_texture(page))
            .zip(palette_set)
            .map(|(texture, palette)| {
                (
                    &texture.bind_group,
                    &palette.bind_group,
                    PackedSpriteKind::Voxel,
                )
            }),
        ObjectTexture::ShpPage(page) => sprite_atlas
            .and_then(|atlas| atlas.pages().get(page))
            .map(|page| (&page.bind_group, zshape, PackedSpriteKind::Shp)),
        ObjectTexture::SpriteAtlasEdit(page, crate::render::terrain_draw::TerrainPiece::Shadow) => {
            sprite_atlas
                .and_then(|atlas| atlas.pages().get(page))
                .map(|page| (&page.bind_group, zshape, PackedSpriteKind::IndexMask))
        }
        ObjectTexture::TerrainShp(crate::render::terrain_draw::TerrainPiece::Body) => {
            overlay_atlas.map(|atlas| (&atlas.texture.bind_group, zshape, PackedSpriteKind::Shp))
        }
        _ => {
            unreachable!("packed source classification is retained by lowering")
        }
    };
    let runs = match phase {
        ObjectDrawPhase::StaticTree => &ground.static_tree_runs,
        ObjectDrawPhase::BuildingBase => &ground.building_base_runs,
        ObjectDrawPhase::Display => &ground.runs,
    };
    if runs.is_empty() {
        return stats;
    }
    let camera = batch.camera_uniform();
    let trace_index = if matches!(phase, ObjectDrawPhase::BuildingBase) {
        ground.trace_body.and_then(|(_, index)| {
            ground.instances.get(index as usize)
                .and_then(|instance| terrain.piece_footprint(instance, tactical))
                .map(|_| index)
        })
    } else { None };
    let mut replay = StageReplay {
        trace_index,
        coverage: None,
        color,
        depth,
        tactical,
        batch,
        buffer: buffer.map(|(buffer, _)| buffer),
        ground,
        runs,
        overlay_atlas,
        unit_atlas,
        pose_cache,
        sprite_atlas,
        palette_set,
        zshape,
        extras,
    };
    #[cfg(test)]
    let allow_ordinary_fast_path = !super::object_stages::SERIAL.get();
    #[cfg(not(test))]
    let allow_ordinary_fast_path = true;
    if allow_ordinary_fast_path
        && is_pure_ordinary_layer(
            runs,
            ground,
            terrain,
            tactical,
            extras.is_some(),
            lights.as_deref(),
            camera,
        )
    {
        if layer_has_visible_ordinary(runs, ground, terrain, tactical, extras.is_some()) {
            replay.coverage = replay.prepare_coverage(encoder, terrain, camera.zoom);
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                encoder, color, depth,
            );
            let [x, y, width, height] = tactical;
            pass.set_scissor_rect(x, y, width, height);
            let mut pass_state = crate::render::batch::SpritePassState::default();
            let mut i = 0;
            while i < runs.len() {
                let run = &runs[i];
                if run.packed_parent.is_some() {
                    i += 1;
                    continue;
                }
                match run.target {
                    ObjectTexture::SurfaceLines(_)
                    | ObjectTexture::CombatLight(_)
                    | ObjectTexture::TerrainShp(_)
                    | ObjectTexture::SpriteAtlasEdit(_, _) => {
                        i += 1;
                    }
                    ObjectTexture::Status(index) => {
                        if let Some((overlay, extras_buffer, font)) = extras {
                            super::object_extras::draw_status_run(
                                &mut pass,
                                batch,
                                overlay,
                                extras_buffer,
                                font,
                                &ground.extras_instances,
                                &ground.extras_runs[index],
                                1,
                            );
                            pass_state.reset();
                        }
                        i += 1;
                    }
                    _ => {
                        let buf = buffer
                            .expect("a sprite run has an uploaded instance buffer")
                            .0;
                        let start = run.start;
                        let mut count = run.count;
                        i += 1;
                        while let Some(next) = runs.get(i) {
                            if next.packed_parent.is_none()
                                && next.target == run.target
                                && next.render_z == run.render_z
                                && next.start == start + count
                            {
                                count += next.count;
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        replay.draw_ordinary(&mut pass, &mut pass_state, run, buf, start, count);
                    }
                }
            }
            drop(pass);
            terrain.note_external_passes(encoder, 1);
        }
        return stats;
    }
    let mut stage_grid = std::mem::take(terrain.stage_tile_grid_mut());
    let mut packed_composites: Vec<Option<PackedComposite<'a>>> = Vec::new();
    let mut stages = ObjectStages::with_grid(
        &mut stage_grid,
        [camera.screen_size[0] as u32, camera.screen_size[1] as u32],
    );
    // The strict-order test reference keeps every family apart.
    #[cfg(test)]
    let intervals = terrain.depth_tested_edits() && !super::object_stages::SERIAL.get();
    #[cfg(not(test))]
    let intervals = terrain.depth_tested_edits();
    let mut cursor = 0;
    while cursor < runs.len() {
        let run = &runs[cursor];
        match run.target {
            ObjectTexture::SurfaceLines(index) => {
                let lines = ground.line_batches[index];
                if let Some(rect) = terrain.surface_line_footprint(lines) {
                    stages.push(StageKind::Lines, rect, StageItem::Lines(lines));
                }
                cursor += 1;
                continue;
            }
            ObjectTexture::CombatLight(index) => {
                let lights = lights
                    .as_deref()
                    .expect("a System light has this frame's prepared renderer");
                let record = ground.light_record_base + index;
                if let Some(rect) = lights.footprint(record, tactical) {
                    stages.push(StageKind::Light, rect, StageItem::Light(record));
                }
                cursor += 1;
                continue;
            }
            ObjectTexture::Status(index) => {
                let status = &ground.extras_runs[index];
                if extras.is_none() {
                    // Without an overlay or buffer no status store draws.
                } else if super::object_extras::has_pulse_marker(status, &ground.extras_instances) {
                    stats.accumulate(replay.draw(
                        encoder,
                        terrain,
                        lights.as_deref_mut(),
                        stages.take(),
                        &mut packed_composites,
                    ));
                    super::object_extras::draw_status_runs(
                        encoder,
                        color,
                        depth,
                        terrain,
                        tactical,
                        batch,
                        extras.map(|(overlay, _, _)| overlay),
                        extras.map(|(_, buffer, _)| buffer),
                        &ground.extras_instances,
                        extras.and_then(|(_, _, font)| font),
                        &ground.extras_runs[index..index + 1],
                    );
                } else if let Some(rect) = super::object_extras::status_footprint(
                    terrain,
                    tactical,
                    status,
                    &ground.extras_instances,
                ) {
                    stages.push(StageKind::Ordinary, rect, StageItem::Status(index));
                }
                cursor += 1;
                continue;
            }
            _ => {}
        }
        if run.packed_parent.is_some() {
            // Unit73B140 shades the opaque source cache and composites once.
            // Native hull/turret/barrel source ownership survives atlas pages;
            // an ancillary SHP draw remains its own Convert490E50 operation.
            // See procedural_drawing_oracle/translucent_blitter_a.md.
            let start = cursor;
            cursor = packed_span_end(runs, cursor);
            if is_voxel_target(run.target) {
                let pieces: Vec<_> = runs[start..cursor]
                    .iter()
                    .flat_map(|run| {
                        let binding = packed_binding(run.target);
                        (run.start..run.start + run.count).filter_map(move |index| {
                            let (source, material, kind) = binding?;
                            Some(PackedCompositePiece {
                                index,
                                instance: &ground.instances[index as usize],
                                source,
                                material,
                                kind,
                            })
                        })
                    })
                    .collect();
                plan_packed(
                    &mut stages,
                    &mut packed_composites,
                    terrain,
                    tactical,
                    PackedComposite {
                        pieces,
                        render_z: run.render_z,
                    },
                );
            } else if let Some((source, material, kind)) = packed_binding(run.target) {
                let translucent_slot = match run.target {
                    ObjectTexture::ShpPage(page) => Some(page + 1),
                    ObjectTexture::TerrainShp(crate::render::terrain_draw::TerrainPiece::Body) => {
                        Some(0)
                    }
                    _ => None,
                };
                #[cfg(test)]
                let fast_translucent = !super::object_stages::SERIAL.get();
                #[cfg(not(test))]
                let fast_translucent = true;
                // Every SHP instance remains its own original source blit.
                for index in run.start..run.start + run.count {
                    let instance = &ground.instances[index as usize];
                    if fast_translucent
                        && let Some(atlas_slot) = translucent_slot
                        && kind == PackedSpriteKind::Shp
                        && translucent_shp_eligible(instance, run.render_z)
                    {
                        if let Some(rect) = terrain.piece_footprint(instance, tactical) {
                            stages.push(
                                StageKind::TranslucentShp,
                                rect,
                                StageItem::TranslucentShp(TranslucentShpCommand {
                                    index,
                                    render_z: run.render_z,
                                    atlas_slot,
                                }),
                            );
                        }
                    } else {
                        let piece = PackedCompositePiece {
                            index,
                            instance,
                            source,
                            material,
                            kind,
                        };
                        plan_packed(
                            &mut stages,
                            &mut packed_composites,
                            terrain,
                            tactical,
                            PackedComposite {
                                pieces: vec![piece],
                                render_z: run.render_z,
                            },
                        );
                    }
                }
            }
            continue;
        }
        if let Some((piece, atlas_slot)) = destination_edit(run.target) {
            // ReadOnly and ReadWrite edits each keep their order inside one
            // interval: waves, replays, or the live depth test
            // (`TerrainDrawRenderer::draw_span`).
            let kind = if intervals {
                StageKind::DepthTested
            } else if run.render_z == RenderZPolicy::ReadOnly {
                StageKind::EditReadOnly
            } else {
                StageKind::EditReadWrite
            };
            for index in run.start..run.start + run.count {
                if let Some(rect) =
                    terrain.piece_footprint(&ground.instances[index as usize], tactical)
                {
                    let command = DestinationEditCommand {
                        index,
                        piece,
                        render_z: run.render_z,
                        atlas_slot,
                    };
                    stages.push(kind, rect, StageItem::Edit(command));
                }
            }
            cursor += 1;
            continue;
        }
        for index in run.start..run.start + run.count {
            let instance = &ground.instances[index as usize];
            // Only an opaque body's unsafe signed candidates need manual
            // replay, one composite per instance: an ordinary run can coalesce
            // many Display parents, unlike native parent-grouped blend sources.
            if (is_opaque_voxel_run(run) && voxel_needs_manual_depth(instance, camera))
                || shp_needs_manual_depth(run, instance, camera)
            {
                if let Some((source, material, kind)) = packed_binding(run.target) {
                    let piece = PackedCompositePiece {
                        index,
                        instance,
                        source,
                        material,
                        kind,
                    };
                    let composite = PackedComposite {
                        pieces: vec![piece],
                        render_z: run.render_z,
                    };
                    plan_packed(
                        &mut stages,
                        &mut packed_composites,
                        terrain,
                        tactical,
                        composite,
                    );
                }
            } else if let Some(rect) = terrain.piece_footprint(instance, tactical) {
                let kind = if intervals && restarts_shadow_count(run, instance) {
                    StageKind::OpaqueBody
                } else {
                    StageKind::Ordinary
                };
                stages.push(kind, rect, StageItem::Ordinary { run: cursor, index });
            }
        }
        cursor += 1;
    }
    let planned = stages.take();
    drop(stages);
    *terrain.stage_tile_grid_mut() = stage_grid;
    stats.accumulate(replay.draw(encoder, terrain, lights, planned, &mut packed_composites));
    stats
}

/// Whether every visible run in `runs` is an ordinary sprite or non-pulse
/// status draw requiring no manual depth replay, destination edit, light, line,
/// or packed transaction. Offscreen non-ordinary runs contribute no pixels and
/// do not prevent the single-pass fast path.
fn is_pure_ordinary_layer(
    runs: &[ObjectDrawRun],
    ground: &ObjectLayerPass,
    terrain: &TerrainDrawRenderer,
    tactical: [u32; 4],
    has_extras: bool,
    lights: Option<&crate::render::combat_light::CombatLightRenderer>,
    camera: crate::render::batch::CameraUniform,
) -> bool {
    for run in runs {
        if run.packed_parent.is_some() {
            for index in run.start..run.start + run.count {
                if terrain
                    .piece_footprint(&ground.instances[index as usize], tactical)
                    .is_some()
                {
                    return false;
                }
            }
            continue;
        }
        match run.target {
            ObjectTexture::SurfaceLines(index) => {
                if terrain
                    .surface_line_footprint(ground.line_batches[index])
                    .is_some()
                {
                    return false;
                }
            }
            ObjectTexture::CombatLight(index) => {
                let record = ground.light_record_base + index;
                if lights.is_none_or(|l| l.footprint(record, tactical).is_some()) {
                    return false;
                }
            }
            ObjectTexture::TerrainShp(_) | ObjectTexture::SpriteAtlasEdit(_, _) => {
                for index in run.start..run.start + run.count {
                    if terrain
                        .piece_footprint(&ground.instances[index as usize], tactical)
                        .is_some()
                    {
                        return false;
                    }
                }
            }
            ObjectTexture::Status(index) => {
                if has_extras
                    && super::object_extras::has_pulse_marker(
                        &ground.extras_runs[index],
                        &ground.extras_instances,
                    )
                {
                    return false;
                }
            }
            ObjectTexture::VoxelGroup(_) => {}
            ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_) => {
                if is_opaque_voxel_run(run) {
                    for index in run.start..run.start + run.count {
                        let instance = &ground.instances[index as usize];
                        if voxel_needs_manual_depth(instance, camera)
                            && terrain.piece_footprint(instance, tactical).is_some()
                        {
                            return false;
                        }
                    }
                }
            }
            ObjectTexture::ShpPage(_) => {
                if run.render_z == RenderZPolicy::ReadWrite {
                    for index in run.start..run.start + run.count {
                        let instance = &ground.instances[index as usize];
                        if shp_needs_manual_depth(run, instance, camera)
                            && terrain.piece_footprint(instance, tactical).is_some()
                        {
                            return false;
                        }
                    }
                }
            }
        }
    }
    true
}

/// True as soon as any ordinary run in a pure-ordinary layer has at least one
/// visible footprint inside `tactical` (matching `ObjectStages` skipping an
/// empty pass).
fn layer_has_visible_ordinary(
    runs: &[ObjectDrawRun],
    ground: &ObjectLayerPass,
    terrain: &TerrainDrawRenderer,
    tactical: [u32; 4],
    has_extras: bool,
) -> bool {
    for run in runs {
        if run.packed_parent.is_some() {
            continue;
        }
        match run.target {
            ObjectTexture::SurfaceLines(_)
            | ObjectTexture::CombatLight(_)
            | ObjectTexture::TerrainShp(_)
            | ObjectTexture::SpriteAtlasEdit(_, _) => continue,
            ObjectTexture::Status(index) => {
                if has_extras
                    && super::object_extras::status_footprint(
                        terrain,
                        tactical,
                        &ground.extras_runs[index],
                        &ground.extras_instances,
                    )
                    .is_some()
                {
                    return true;
                }
            }
            _ => {
                for index in run.start..run.start + run.count {
                    if terrain
                        .piece_footprint(&ground.instances[index as usize], tactical)
                        .is_some()
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// A composite with no visible pixels draws nothing and is not planned.
fn plan_packed<'a>(
    stages: &mut ObjectStages<'_, StageItem>,
    packed_composites: &mut Vec<Option<PackedComposite<'a>>>,
    terrain: &TerrainDrawRenderer,
    tactical: [u32; 4],
    composite: PackedComposite<'a>,
) {
    let Some(rect) = terrain.packed_footprint(&composite, tactical) else {
        return;
    };
    let slot = packed_composites.len();
    packed_composites.push(Some(composite));
    stages.push(StageKind::Packed, rect, StageItem::Packed(slot));
}

/// The frame state every stage replays against.
struct StageReplay<'a> {
    trace_index: Option<u32>,
    coverage: Option<wgpu::BindGroup>,
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    tactical: [u32; 4],
    batch: &'a BatchRenderer,
    buffer: Option<&'a wgpu::Buffer>,
    ground: &'a ObjectLayerPass,
    runs: &'a [ObjectDrawRun],
    overlay_atlas: Option<&'a OverlayAtlas>,
    unit_atlas: Option<&'a UnitAtlas>,
    pose_cache: Option<&'a VxlPoseFrameCache>,
    sprite_atlas: Option<&'a SpriteAtlas>,
    palette_set: Option<&'a PaletteSet>,
    zshape: &'a wgpu::BindGroup,
    extras: Option<(
        &'a crate::render::selection_overlay::SelectionOverlay,
        &'a wgpu::Buffer,
        Option<&'a crate::render::batch::BatchTexture>,
    )>,
}

/// At wide zoom, downsampling every overlapping sprite costs more than
/// an extra visibility pass. Coverage can span atlas changes while every
/// body sees the same terrain depth. The instance index is its draw order.
fn coverage_runs(runs: &[ObjectDrawRun], zoom: f32) -> Option<Vec<(usize, std::ops::Range<u32>)>> {
    const MIN_UNITS: u32 = 512;
    if zoom > 0.5 {
        return None;
    }
    let mut groups: Vec<(usize, std::ops::Range<u32>)> = Vec::new();
    let mut units = 0;
    let mut end = 0;
    for run in runs {
        if run.render_z == RenderZPolicy::ReadWrite || run.packed_parent.is_some() {
            return None;
        }
        match run.target {
            ObjectTexture::VoxelGroup(page) => {
                if run.start < end || run.render_z != RenderZPolicy::ReadOnly {
                    return None;
                }
                end = run.start.checked_add(run.count)?;
                units += run.count;
                // Status uses a different buffer. A health bar after every
                // selected unit must not split the visibility draw per unit.
                if let Some((previous, span)) = groups.last_mut()
                    && *previous == page
                    && span.end == run.start
                {
                    span.end = end;
                } else {
                    groups.push((page, run.start..end));
                }
            }
            ObjectTexture::UnitAtlasPage(_)
            | ObjectTexture::UnitPosePage(_)
            | ObjectTexture::ShpPage(_)
            | ObjectTexture::Status(_) => {}
            _ => return None,
        }
    }
    (units >= MIN_UNITS).then_some(groups)
}

impl StageReplay<'_> {
    fn note_trace_range(&self, start: u32, count: u32) {
        if self.trace_index.is_some_and(|index| index >= start && index - start < count) {
            self.ground.trace_body_drawn.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Record only opaque body ownership. Draw colours and shadows in their
    /// existing positions in the ordinary pass, using that ownership directly.
    fn prepare_coverage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        terrain: &mut TerrainDrawRenderer,
        zoom: f32,
    ) -> Option<wgpu::BindGroup> {
        let buffer = self.buffer?;
        let palette = self.palette_set?;
        let pages = self.unit_atlas?.pages();
        let spans = coverage_runs(self.runs, zoom)?;
        let (words, snapshot) = terrain.voxel_coverage(self.depth)?;
        let groups = spans
            .into_iter()
            .filter_map(|(page, units)| Some((pages.get(page)?, units)));
        self.batch.mark_voxel_bodies(
            encoder,
            words,
            self.depth,
            self.tactical,
            &palette.bind_group,
            buffer,
            groups,
        );
        let snapshot = snapshot.clone();
        terrain.note_external_passes(encoder, 1);
        Some(snapshot)
    }

    /// Replay `stages`; `lights` edits the light stages' records.
    fn draw<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        terrain: &mut TerrainDrawRenderer,
        mut lights: Option<&mut crate::render::combat_light::CombatLightRenderer>,
        stages: Vec<(StageKind, Vec<StageItem>)>,
        packed_composites: &mut [Option<PackedComposite<'a>>],
    ) -> TerrainBatchStats {
        let mut stats = TerrainBatchStats::default();
        let buffer = || {
            self.buffer
                .expect("a sprite run has an uploaded instance buffer")
        };
        let (overlay_atlas, sprite_atlas) = (self.overlay_atlas, self.sprite_atlas);
        let atlas = |slot| {
            if slot == 0 {
                overlay_atlas.map(|atlas| &atlas.texture)
            } else {
                sprite_atlas.and_then(|atlas| atlas.pages().get(slot - 1))
            }
        };
        // A destination edit's last pass only draws into the live colour and
        // depth, so the next ordinary pass records it first. The strict-order
        // test reference keeps it in a pass of its own.
        #[cfg(test)]
        let joins = !super::object_stages::SERIAL.get();
        #[cfg(not(test))]
        let joins = true;
        let mut tail = None;
        for (kind, items) in stages {
            if !(joins && matches!(kind, StageKind::Ordinary | StageKind::OpaqueBody))
                && let Some(tail) = tail.take()
            {
                stats.passes += terrain.flush_tail(
                    encoder,
                    self.color,
                    self.depth,
                    tail,
                    self.batch,
                    &atlas,
                    buffer(),
                );
            }
            match kind {
                StageKind::DepthTested if !one_edit_family(&items) => {
                    let (span, span_tail) =
                        self.draw_interval(encoder, terrain, &atlas, buffer(), items);
                    stats.accumulate(span);
                    tail = span_tail;
                }
                StageKind::Ordinary | StageKind::OpaqueBody => {
                    let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                        encoder, self.color, self.depth,
                    );
                    if let Some(tail) = tail.take() {
                        terrain.record_tail(&mut pass, &tail, self.batch, &atlas, buffer());
                    }
                    let [x, y, width, height] = self.tactical;
                    pass.set_scissor_rect(x, y, width, height);
                    let mut pass_state = crate::render::batch::SpritePassState::default();
                    let mut items = items.iter().peekable();
                    while let Some(item) = items.next() {
                        let &StageItem::Ordinary { run, index: start } = item else {
                            let StageItem::Status(index) = *item else {
                                unreachable!("an ordinary stage holds ordinary draws and status");
                            };
                            let (overlay, extras_buffer, font) =
                                self.extras.expect("planned status has its overlay");
                            super::object_extras::draw_status_run(
                                &mut pass,
                                self.batch,
                                overlay,
                                extras_buffer,
                                font,
                                &self.ground.extras_instances,
                                &self.ground.extras_runs[index],
                                1,
                            );
                            pass_state.reset();
                            continue;
                        };
                        let first_run = &self.runs[run];
                        let mut count = 1;
                        while items
                            .next_if(|next| {
                                matches!(next, StageItem::Ordinary { run: next_run, index }
                                    if (*next_run == run
                                        || (self.runs[*next_run].target == first_run.target
                                            && self.runs[*next_run].render_z == first_run.render_z))
                                        && *index == start + count)
                            })
                            .is_some()
                        {
                            count += 1;
                        }
                        self.draw_ordinary(&mut pass, &mut pass_state, first_run, buffer(), start, count);
                    }
                    // Ordinary draws are submission boundaries as well as
                    // ordering fences. Many alternating Bullet/Anim parents must
                    // not fill Metal's native command-buffer pool before the
                    // frame reaches submission.
                    drop(pass);
                    terrain.note_external_passes(encoder, 1);
                }
                StageKind::Packed => {
                    let composites: Vec<_> = items
                        .into_iter()
                        .map(|item| match item {
                            StageItem::Packed(slot) => packed_composites[slot]
                                .take()
                                .expect("each planned packed composite replays once"),
                            _ => unreachable!("a packed stage holds packed composites"),
                        })
                        .collect();
                    let traced = self.trace_index.is_some_and(|index|
                        composites.iter().any(|c| c.pieces.iter().any(|p| p.index == index)));
                    let expected_pieces: usize = composites.iter().map(|c| c.pieces.len()).sum();
                    let (span, span_tail) = terrain.draw_packed_disjoint(
                        encoder,
                        self.color,
                        self.depth,
                        self.batch,
                        buffer(),
                        &composites,
                        self.tactical,
                    );
                    if traced && span.pieces == expected_pieces && span.waves > 0 {
                        self.ground.trace_body_drawn.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    stats.accumulate(span);
                    tail = span_tail;
                }
                StageKind::TranslucentShp => {
                    let commands: Vec<_> = items
                        .into_iter()
                        .map(|item| match item {
                            StageItem::TranslucentShp(command) => command,
                            _ => unreachable!("a translucent SHP stage holds translucent commands"),
                        })
                        .collect();
                    let traced = self.trace_index.is_some_and(|index|
                        commands.iter().any(|command| command.index == index));
                    let (span, span_tail) = terrain.draw_translucent_span(
                        encoder,
                        self.color,
                        self.depth,
                        self.batch,
                        &atlas,
                        buffer(),
                        &self.ground.instances,
                        &commands,
                        self.tactical,
                    );
                    if traced && span.pieces == commands.len() && span.waves > 0 {
                        self.ground.trace_body_drawn.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    stats.accumulate(span);
                    tail = span_tail;
                }
                StageKind::EditReadOnly | StageKind::EditReadWrite | StageKind::DepthTested => {
                    let commands = items.into_iter().map(|item| match item {
                        StageItem::Edit(command) => command,
                        _ => unreachable!("an edit stage holds destination edits"),
                    });
                    let (span, span_tail) = terrain.draw_span_tail(
                        encoder,
                        self.color,
                        self.depth,
                        self.batch,
                        &atlas,
                        buffer(),
                        &self.ground.instances,
                        commands,
                        self.tactical,
                    );
                    stats.accumulate(span);
                    tail = span_tail;
                }
                StageKind::Light => {
                    let records: Vec<_> = items
                        .into_iter()
                        .map(|item| match item {
                            StageItem::Light(record) => record,
                            _ => unreachable!("a light stage holds light records"),
                        })
                        .collect();
                    let lights = lights
                        .as_deref_mut()
                        .expect("a planned light has its renderer");
                    let passes = lights.draw_records(encoder, self.tactical, &records);
                    terrain.note_external_passes(encoder, passes);
                }
                StageKind::Lines => {
                    let ranges: Vec<_> = items
                        .into_iter()
                        .map(|item| match item {
                            StageItem::Lines(range) => range,
                            _ => unreachable!("a line stage holds surface-line ranges"),
                        })
                        .collect();
                    terrain.draw_surface_lines(encoder, self.color, &ranges);
                }
            }
        }
        if let Some(tail) = tail {
            stats.passes += terrain.flush_tail(
                encoder,
                self.color,
                self.depth,
                tail,
                self.batch,
                &atlas,
                buffer(),
            );
        }
        stats
    }

    /// A mixed depth-tested stage: its edits and opaque bodies in parent
    /// order, adjacent instances of one run as one range.
    fn draw_interval<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        terrain: &mut TerrainDrawRenderer,
        atlas: &impl Fn(usize) -> Option<&'a crate::render::batch::BatchTexture>,
        buffer: &wgpu::Buffer,
        items: Vec<StageItem>,
    ) -> (
        TerrainBatchStats,
        Option<crate::render::terrain_draw::LiveTail>,
    ) {
        let mut bodies: Vec<(usize, u32, u32)> = Vec::new();
        let mut draws = Vec::with_capacity(items.len());
        for item in items {
            match item {
                StageItem::Edit(command) => draws.push(IntervalDraw::Edit(command)),
                StageItem::Ordinary { run, index } => {
                    if let Some(IntervalDraw::Body(last)) = draws.last() {
                        let (last_run, start, count) = &mut bodies[*last as usize];
                        if *last_run == run && *start + *count == index {
                            *count += 1;
                            continue;
                        }
                    }
                    draws.push(IntervalDraw::Body(bodies.len() as u32));
                    bodies.push((run, index, 1));
                }
                _ => unreachable!("a depth-tested stage holds edits and opaque bodies"),
            }
        }
        let [x, y, width, height] = self.tactical;
        terrain.draw_interval_tail(
            encoder,
            self.color,
            self.depth,
            self.batch,
            atlas,
            buffer,
            &self.ground.instances,
            &draws,
            self.tactical,
            |pass, body| {
                let (run, start, count) = bodies[body as usize];
                let run = &self.runs[run];
                let ObjectTexture::ShpPage(page) = run.target else {
                    unreachable!("only SHP pages hold opaque bodies");
                };
                if let Some(page) = self.sprite_atlas.and_then(|atlas| atlas.pages().get(page)) {
                    pass.set_scissor_rect(x, y, width, height);
                    self.batch.draw_zsprite_counted_range(
                        pass,
                        page,
                        self.zshape,
                        buffer,
                        start,
                        count,
                        run.render_z == RenderZPolicy::ReadWrite,
                    );
                    self.note_trace_range(start, count);
                }
            },
        )
    }

    fn draw_ordinary<'pass>(
        &'pass self,
        pass: &mut wgpu::RenderPass<'pass>,
        pass_state: &mut crate::render::batch::SpritePassState,
        run: &ObjectDrawRun,
        buffer: &'pass wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        let batch = self.batch;
        match run.target {
            ObjectTexture::SurfaceLines(_)
            | ObjectTexture::CombatLight(_)
            | ObjectTexture::Status(_) => {
                unreachable!("surface commands replay before sprite dispatch")
            }
            ObjectTexture::TerrainShp(_) | ObjectTexture::SpriteAtlasEdit(_, _) => {
                unreachable!("native destination edits split normal runs")
            }
            ObjectTexture::VoxelGroup(page) => {
                if let (Some(palette), Some(texture)) = (
                    self.palette_set,
                    self.unit_atlas.and_then(|atlas| atlas.pages().get(page)),
                ) {
                    if let Some(coverage) = &self.coverage {
                        batch.draw_visible_voxels(
                            pass,
                            texture,
                            &palette.bind_group,
                            buffer,
                            start..start + count,
                            coverage,
                        );
                        pass_state.reset();
                        return;
                    }
                    batch.draw_voxel_groups(
                        pass,
                        pass_state,
                        texture,
                        &palette.bind_group,
                        buffer,
                        start,
                        count,
                    );
                }
            }
            ObjectTexture::UnitAtlasPage(page) => {
                if let (Some(palette), Some(texture)) = (
                    self.palette_set,
                    self.unit_atlas.and_then(|atlas| atlas.pages().get(page)),
                ) {
                    batch.draw_voxel_sprites_range_cached(
                        pass,
                        pass_state,
                        texture,
                        &palette.bind_group,
                        buffer,
                        start,
                        count,
                        run.render_z,
                    );
                }
            }
            ObjectTexture::UnitPosePage(page) => {
                if let (Some(texture), Some(palette)) = (
                    self.pose_cache.and_then(|cache| cache.page_texture(page)),
                    self.palette_set,
                ) {
                    batch.draw_voxel_sprites_range_cached(
                        pass,
                        pass_state,
                        texture,
                        &palette.bind_group,
                        buffer,
                        start,
                        count,
                        run.render_z,
                    );
                }
            }
            ObjectTexture::ShpPage(page) => {
                if let Some(texture) = self.sprite_atlas.and_then(|atlas| atlas.pages().get(page)) {
                    // The plan's Z policy selects the native leaf family:
                    // buildings write (`0x6E00` -> `0x004990e0`), everything
                    // else tests only (`0x2E00` -> `0x00494b60`).
                    match run.render_z {
                        RenderZPolicy::None => batch.draw_passthrough_range_cached(
                            pass, pass_state, texture, buffer, start, count,
                        ),
                        RenderZPolicy::ReadOnly => batch.draw_zsprite_range_cached(
                            pass,
                            pass_state,
                            texture,
                            self.zshape,
                            buffer,
                            start,
                            count,
                            false,
                        ),
                        RenderZPolicy::ReadWrite | RenderZPolicy::AlphaReadWrite => batch
                            .draw_zsprite_range_cached(
                                pass,
                                pass_state,
                                texture,
                                self.zshape,
                                buffer,
                                start,
                                count,
                                true,
                            ),
                    }
                    self.note_trace_range(start, count);
                }
            }
        }
    }
}

/// Whether a depth-tested stage is all edits of one Z policy, which
/// [`TerrainDrawRenderer::draw_span_tail`] schedules by itself.
fn one_edit_family(items: &[StageItem]) -> bool {
    let mut policy = None;
    items.iter().all(|item| match item {
        StageItem::Edit(command) => *policy.get_or_insert(command.render_z) == command.render_z,
        _ => false,
    })
}

/// Whether an ordinary draw can join a depth-tested interval: a Z-tested SHP
/// body whose every drawn pixel replaces the destination. Such a store leaves
/// no trace of what it covered, so it restarts the pixel's shadow count. The
/// alpha these conditions rule out is exactly `opaque_palette`'s and
/// `apply_fx`'s (zsprite_shader.wgsl); `AlphaReadWrite` may blend per pixel.
fn restarts_shadow_count(
    run: &ObjectDrawRun,
    instance: &crate::render::batch::SpriteInstance,
) -> bool {
    matches!(run.target, ObjectTexture::ShpPage(_))
        && matches!(
            run.render_z,
            RenderZPolicy::ReadOnly | RenderZPolicy::ReadWrite
        )
        && instance.alpha == 1.0
        && instance.draw_state.native_selector_bits() == 0
        && instance.draw_state.fx_flags == 0
        && instance.draw_state.fx_params[0] == 1.0
        && instance.palette_light.0[0] >> 24 != 0
}

/// Only fully opaque, native-paletted body stores have selector0 copy
/// semantics. Shadows/compatibility alpha and unsupported FX retain their
/// existing owners; sinking changes admission, already shared by both shaders.
fn is_opaque_voxel_run(run: &ObjectDrawRun) -> bool {
    run.packed_parent.is_none()
        && is_voxel_target(run.target)
        && run.render_z == RenderZPolicy::ReadOnly
}

/// Selector-0 copy semantics, which the packed replay reproduces.
fn copies_opaquely(instance: &crate::render::batch::SpriteInstance) -> bool {
    instance.draw_state.native_selector_bits() == 0
        && instance.alpha == 1.0
        && instance.draw_state.fx_params[0] == 1.0
        && instance.draw_state.fx_flags & !crate::render::draw_state::FX_SINKING_CLIP == 0
        && instance.palette_light.0[0] >> 24 != 0
}

/// Whether an opaque SHP body that writes Z (building bodies: leaves
/// 0x004958D0 / 0x004990E0) can reach a negative signed candidate. Native
/// always draws one; the depth test refuses it wherever its low 16 bits are
/// not below the stored word (zsprite_shader.wgsl `fs_write`), so such a body
/// replays through the packed path's signed compare.
///
/// RESIDUAL: in a depth-tested interval that replay leaves the pixels' shadow
/// count as it was, where the ordinary store restarts it
/// ([`restarts_shadow_count`]). Only bodies about 32K rows from the Z seed
/// replay this way.
fn shp_needs_manual_depth(
    run: &ObjectDrawRun,
    instance: &crate::render::batch::SpriteInstance,
    camera: crate::render::batch::CameraUniform,
) -> bool {
    let round = |value: f32| value.round_ties_even() as i32;
    run.packed_parent.is_none()
        && matches!(run.target, ObjectTexture::ShpPage(_))
        && run.render_z == RenderZPolicy::ReadWrite
        && copies_opaquely(instance)
        && crate::render::native_z::shp_candidate_may_be_negative(
            [round(instance.position[1]), round(instance.size[1]).max(1)],
            round(instance.z_adjust),
            camera.native_z_origin_row(),
        )
}

fn voxel_needs_manual_depth(
    instance: &crate::render::batch::SpriteInstance,
    camera: crate::render::batch::CameraUniform,
) -> bool {
    if !copies_opaquely(instance) {
        return false;
    }
    // The same signed bound covers ordinary CPU depths and page-backed
    // ones. A clipped vertical body cannot reach either end of the stored
    // range in these views. Other blits keep the full range check.
    use crate::render::foot_depth::gpu::{GRADIENT_MASK, MAX_ADJUST, bounded_view};
    use crate::render::native_z::{ZGradient, pack_voxel_z_gradient};
    if instance.z_gradient & GRADIENT_MASK == pack_voxel_z_gradient(ZGradient::Vertical, false)
        && instance.z_adjust.abs() <= MAX_ADJUST as f32
        && bounded_view(instance.draw_state.fx_params[3], camera.native_z_pan)
    {
        return false;
    }
    // GPU location13 aliases the CPU's zshape_origin as voxel z_rect.
    let rect = if instance.zshape_origin[1] > 0.0 {
        instance.zshape_origin
    } else {
        [instance.position[1], instance.size[1]]
    };
    let rect_top = rect[0].round() as i32;
    let rect_height = (rect[1].round() as i32).max(1);
    let mut clip = camera.view_rows(instance.draw_state.fx_params[3]);
    if instance.draw_state.fx_flags & crate::render::draw_state::FX_SINKING_CLIP != 0 {
        clip[1] = clip[1].min(instance.draw_state.sinking_row.round_ties_even() as i32);
    }
    if instance.z_gradient
        & (crate::render::native_z::Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
            | crate::render::native_z::Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG)
        != 0
        && (clip[1] <= clip[0] || clip[1] <= rect_top)
    {
        return false;
    }
    crate::render::native_z::voxel_depth_range(
        [rect_top, rect_height],
        instance.z_gradient,
        instance.z_adjust.round() as i32,
        camera.native_z_origin_row(),
        clip,
    )
    .is_none_or(|[min, max]| min < 0 || max > i32::from(u16::MAX))
}

fn is_voxel_target(target: ObjectTexture) -> bool {
    matches!(
        target,
        ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_)
    )
}

/// Only consecutive voxel pieces owned by the same native source-cache draw
/// share the final destination operation. Ordinary, SHP and other parents fence it.
fn packed_span_end(runs: &[ObjectDrawRun], start: usize) -> usize {
    let first = &runs[start];
    let mut end = start + 1;
    if is_voxel_target(first.target) {
        while end < runs.len()
            && is_voxel_target(runs[end].target)
            && runs[end].packed_parent == first.packed_parent
            && runs[end].render_z == first.render_z
        {
            end += 1;
        }
    }
    end
}

fn destination_edit(
    target: ObjectTexture,
) -> Option<(crate::render::terrain_draw::TerrainPiece, usize)> {
    match target {
        ObjectTexture::TerrainShp(piece) => Some((piece, 0)),
        ObjectTexture::SpriteAtlasEdit(page, piece) => Some((piece, page + 1)),
        _ => None,
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::super::draw_plan_lowering::{
        NativeDisplayOrder, ObjectPieceInstance, OwnedPlannedObject, lower_ground_object_instances,
    };
    use super::*;
    use crate::render::batch::SpriteInstance;
    use crate::render::draw_state::DrawState;
    use crate::render::tactical_draw_plan::SpriteEncoding;

    #[test]
    fn coverage_needs_ordered_opaque_groups_and_unchanged_depth() {
        let group = ObjectDrawRun {
            target: ObjectTexture::VoxelGroup(1),
            render_z: RenderZPolicy::ReadOnly,
            packed_parent: None,
            start: 7,
            count: 256,
        };
        let next = ObjectDrawRun {
            target: ObjectTexture::VoxelGroup(0),
            start: group.start + group.count + 1,
            ..group
        };
        let mut middle = ObjectDrawRun {
            target: ObjectTexture::ShpPage(1),
            start: group.start + group.count,
            count: 1,
            ..group
        };
        assert_eq!(
            coverage_runs(&[group, middle, next], 0.5),
            Some(vec![(1, 7..263), (0, 264..520)])
        );
        let status = ObjectDrawRun {
            target: ObjectTexture::Status(0),
            render_z: RenderZPolicy::None,
            count: 0,
            ..middle
        };
        let adjacent = ObjectDrawRun {
            start: 263,
            ..group
        };
        assert_eq!(
            coverage_runs(&[group, status, adjacent], 0.5),
            Some(vec![(1, 7..519)])
        );
        assert!(coverage_runs(&[group, middle, next], 1.0).is_none());
        assert!(coverage_runs(&[group], 0.25).is_none());
        assert!(coverage_runs(&[next, group], 0.25).is_none());
        middle.render_z = RenderZPolicy::ReadWrite;
        assert!(coverage_runs(&[group, middle, next], 0.25).is_none());
        middle.render_z = RenderZPolicy::ReadOnly;
        middle.packed_parent = Some(1);
        assert!(coverage_runs(&[group, middle, next], 0.25).is_none());
        middle.packed_parent = None;
        middle.target = ObjectTexture::CombatLight(0);
        assert!(coverage_runs(&[group, middle, next], 0.25).is_none());
    }

    #[test]
    fn opaque_voxel_manual_depth_preserves_effect_owners() {
        let camera = crate::render::terrain_draw_gpu_tests::camera([64, 96]);
        let mut safe = SpriteInstance {
            position: [27.0, 43.0],
            size: [18.0, 15.0],
            alpha: 1.0,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light: crate::render::palette_light::PaletteLight::new(
                [1000; 3], 53, 1000, true,
            ),
            draw_state: DrawState::default(),
            z_adjust: -65.0,
            ..Default::default()
        };
        let mut unsafe_body = safe;
        // Supplied render boundary near signed zero, using the real shader axis.
        unsafe_body.position[1] = 32768.0;
        assert!(!voxel_needs_manual_depth(&safe, camera));
        assert!(voxel_needs_manual_depth(&unsafe_body, camera));
        for target in [
            ObjectTexture::UnitAtlasPage(0),
            ObjectTexture::UnitAtlasPage(1),
            ObjectTexture::UnitPosePage(0),
            ObjectTexture::UnitPosePage(3),
        ] {
            assert!(is_opaque_voxel_run(&ObjectDrawRun {
                target,
                render_z: RenderZPolicy::ReadOnly,
                packed_parent: None,
                start: 0,
                count: 5
            }));
        }
        unsafe_body.draw_state.fx_flags = crate::render::draw_state::FX_SHADOW;
        assert!(
            !voxel_needs_manual_depth(&unsafe_body, camera),
            "shadow must keep its source owner"
        );
        unsafe_body.draw_state.fx_flags = crate::render::draw_state::FX_SINKING_CLIP;
        assert!(voxel_needs_manual_depth(&unsafe_body, camera));
        unsafe_body.alpha = 0.5;
        assert!(
            !voxel_needs_manual_depth(&unsafe_body, camera),
            "compatibility alpha retains its own shading"
        );
        safe.zshape_origin = [32768.0, 15.0];
        assert!(
            voxel_needs_manual_depth(&safe, camera),
            "the shared composite rect owns row Z"
        );

        // Sinking waterline clip feeds the bottom-seeded Z walk: an unclipped
        // sunken bottom reaching negative Z stays safely non-negative once
        // clamped to its retained waterline.
        let mut sinking = SpriteInstance {
            position: [0.0, 20.0],
            size: [16.0, 40.0],
            alpha: 1.0,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light: crate::render::palette_light::PaletteLight::new(
                [1000; 3], 53, 1000, true,
            ),
            draw_state: DrawState::default(),
            z_adjust: -32705.0,
            z_gradient: crate::render::native_z::pack_voxel_z_gradient(
                crate::render::native_z::ZGradient::Vertical,
                false,
            ),
            zshape_origin: [20.0, 40.0],
            ..Default::default()
        };
        assert!(
            voxel_needs_manual_depth(&sinking, camera),
            "unclipped bottom 60 reaches negative Z with z_adjust -32705"
        );
        crate::render::sinking::apply_waterline_clip(&mut sinking.draw_state, Some(45));
        assert!(
            !voxel_needs_manual_depth(&sinking, camera),
            "waterline clip at row 45 keeps bottom-seeded Z non-negative"
        );
        // Once fully submerged at or below the waterline, every fragment is
        // clipped away and does not need a manual-depth replay pass.
        crate::render::sinking::apply_waterline_clip(&mut sinking.draw_state, Some(20));
        assert!(
            !voxel_needs_manual_depth(&sinking, camera),
            "fully submerged sinking unit skips manual-depth replay"
        );
    }

    #[test]
    fn a_writing_shp_body_near_signed_zero_replays_manually() {
        let camera = crate::render::terrain_draw_gpu_tests::camera([64, 96]);
        let mut body = SpriteInstance {
            position: [27.0, 43.0],
            size: [18.0, 15.0],
            alpha: 1.0,
            tint: crate::map::lighting::DEFAULT_TINT,
            palette_light: crate::render::palette_light::PaletteLight::new(
                [1000; 3], 53, 1000, true,
            ),
            draw_state: DrawState::default(),
            z_adjust: -65.0,
            ..Default::default()
        };
        let mut run = ObjectDrawRun {
            target: ObjectTexture::ShpPage(0),
            render_z: RenderZPolicy::ReadWrite,
            packed_parent: None,
            start: 0,
            count: 1,
        };
        assert!(!shp_needs_manual_depth(&run, &body, camera));
        // Rows whose unstepped seed is about 100 above signed zero.
        body.position[1] = (camera.native_z_origin_row() + 32_668) as f32;
        assert!(shp_needs_manual_depth(&run, &body, camera));
        run.render_z = RenderZPolicy::ReadOnly;
        assert!(
            !shp_needs_manual_depth(&run, &body, camera),
            "a read-only body tests a negative candidate as 0 instead"
        );
    }

    /// A shimmered Unit can borrow the same terrain texture as an ordinary tree.
    /// Its packed Convert blit is a fence even though both are TerrainShp sources.
    fn destination_span_end(runs: &[ObjectDrawRun], start: usize) -> usize {
        let mut end = start;
        while end < runs.len()
            && runs[end].packed_parent.is_none()
            && destination_edit(runs[end].target).is_some()
        {
            end += 1;
        }
        end
    }

    #[test]
    fn tree_and_shadow_edits_do_not_absorb_a_following_mirage_blend() {
        use crate::render::terrain_draw::TerrainPiece;
        let order = NativeDisplayOrder::new(&[1, 2, 3]);
        let piece = |kind, bits| ObjectPieceInstance {
            target: ObjectTexture::TerrainShp(kind),
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance {
                draw_state: DrawState {
                    fx_params: [1.0, bits as f32, 1.0, 0.0],
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let pass = lower_ground_object_instances(vec![
            OwnedPlannedObject::object(
                order.object_draw(1, SpriteEncoding::Terrain).unwrap(),
                vec![piece(TerrainPiece::Body, 0), piece(TerrainPiece::Shadow, 0)],
            ),
            OwnedPlannedObject::object(
                order.object_draw(2, SpriteEncoding::Plain).unwrap(),
                vec![piece(TerrainPiece::Body, 4), piece(TerrainPiece::Shadow, 0)],
            ),
            OwnedPlannedObject::object(
                order.object_draw(3, SpriteEncoding::Plain).unwrap(),
                vec![piece(TerrainPiece::Body, 0)],
            ),
        ]);
        assert_eq!(destination_span_end(&pass.runs, 0), 2);
        assert_eq!(pass.runs[2].packed_parent, Some(2));
        assert_eq!(packed_span_end(&pass.runs, 2), 3);
        assert_eq!(destination_span_end(&pass.runs, 3), pass.runs.len());
    }

    #[test]
    fn no_z_anim_shadow_fences_depth_edits_in_retained_parent_order() {
        use crate::render::terrain_draw::TerrainPiece;
        let order = NativeDisplayOrder::new(&[9, 3]);
        let piece = |page, render_z| ObjectPieceInstance {
            target: ObjectTexture::SpriteAtlasEdit(page, TerrainPiece::Shadow),
            render_z,
            instance: SpriteInstance {
                draw_state: DrawState::from_native_selector(0, 1),
                ..Default::default()
            },
        };
        let pass = lower_ground_object_instances(vec![
            OwnedPlannedObject::object(
                order.object_draw(3, SpriteEncoding::Plain).unwrap(),
                vec![piece(0, RenderZPolicy::ReadOnly)],
            ),
            OwnedPlannedObject::object(
                order.object_draw(9, SpriteEncoding::Plain).unwrap(),
                vec![
                    piece(1, RenderZPolicy::ReadOnly),
                    piece(0, RenderZPolicy::None),
                ],
            ),
        ]);
        assert_eq!(pass.owners, [9, 9, 3]);
        assert_eq!(destination_span_end(&pass.runs, 0), 1);
        assert_eq!(pass.runs[1].packed_parent, Some(9));
        assert_eq!(packed_span_end(&pass.runs, 1), 2);
        assert_eq!(destination_span_end(&pass.runs, 2), 3);
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[path = "terrain_ground_gpu_tests.rs"]
mod terrain_ground_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "naval_sinking_gpu_tests.rs"]
mod naval_sinking_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "projectile_shape_gpu_tests.rs"]
mod projectile_shape_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "projectile_submission_gpu_tests.rs"]
mod projectile_submission_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "packed_material_gpu_tests.rs"]
mod packed_material_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "infantry_berserk_gpu_tests.rs"]
mod infantry_berserk_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "projectile_voxel_gpu_tests.rs"]
mod projectile_voxel_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "welding_gpu_tests.rs"]
mod welding_gpu_tests;

#[cfg(all(test, tests_app_presentation_render))]
#[path = "anim_shadow_gpu_tests.rs"]
mod anim_shadow_gpu_tests;
