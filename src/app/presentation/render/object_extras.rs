//! Replay clock, wrench, rank, health, scale pips and lines in Extras order.
//! Other status families retain their existing owners and open parity bounds.
use super::draw_plan_lowering::{
    ExtrasDrawOp, FrameHealthBar, FrameHealthBatch, ObjectExtrasRun, ObjectLayerPass, StatusBatch,
};
use crate::app::presentation::sidebar_render::begin_main_load_pass;
use crate::app::presentation::ui_overlays::{OVERLAY_EXACT_ZOOM_MIN, StatusTextRun};
use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, SpriteInstance};
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::{
    PackedCompositePiece, PackedSpriteKind, StageTileGrid, TerrainDrawRenderer,
};

/// Wheel zoom has no stock YR equivalent. Zoomed health strips draw after the
/// world, on the frame's pixel lattice: mobile strips grow by whole steps and
/// keep their pixel size for the rest, their middle where the world puts it
/// (`ui_overlays::unit_strip_pixel_zoom`); building strips follow the
/// projected roof. Keep retained parent order and
/// one upload; removing these ranges also suppresses the initial Building
/// Extras visit. At wheel zoom 1 the original interleaved Display replay
/// stays authoritative (an Options zoom scales it with the world camera).
/// The strips are placed on the frame's lattice here, which the world
/// blitters' whole-world-pixel snap would undo, so they draw through
/// `vs_frame` with a camera at the world camera's zoom
/// (`docs/en/zoom-one-pass.md`).
pub(super) fn defer_health_to_frame(layer: &mut ObjectLayerPass, camera: [f32; 2], zoom: f32) {
    if zoom == 1.0 {
        return;
    }
    for run in &mut layer.extras_runs {
        let ObjectExtrasRun::Status {
            solid_backgrounds,
            solid_fills,
            background,
            shield_background,
            fills,
            ..
        } = run
        else {
            continue;
        };
        if solid_backgrounds.start == solid_backgrounds.end
            && solid_fills.start == solid_fills.end
            && background.is_none()
            && shield_background.is_none()
            && fills.start == fills.end
        {
            continue;
        }
        let health = FrameHealthBar {
            solid_backgrounds: std::mem::replace(
                solid_backgrounds,
                solid_backgrounds.start..solid_backgrounds.start,
            ),
            solid_fills: std::mem::replace(solid_fills, solid_fills.start..solid_fills.start),
            background: background.take(),
            shield_background: shield_background.take(),
            fills: std::mem::replace(fills, fills.start..fills.start),
        };
        let first = (!health.solid_backgrounds.is_empty())
            .then_some(health.solid_backgrounds.start)
            .or_else(|| (!health.solid_fills.is_empty()).then_some(health.solid_fills.start))
            .or(health.background)
            .or(health.shield_background)
            .unwrap_or(health.fills.start);
        let origin = layer.extras_instances[first as usize].position;
        let frame_origin: [f32; 2] =
            std::array::from_fn(|axis| ((origin[axis] - camera[axis]) * zoom + 0.5).floor());
        let clamp_min_px = zoom < OVERLAY_EXACT_ZOOM_MIN;
        for index in health
            .solid_backgrounds
            .clone()
            .chain(health.solid_fills.clone())
            .chain(health.background)
            .chain(health.shield_background)
            .chain(health.fills.clone())
        {
            let instance = &mut layer.extras_instances[index as usize];
            // The producer keeps mobile pips at their pixels times a whole
            // step above 100% and emits proportional solid bars below 100%;
            // other building rows retain world dimensions.
            // Snap on the FINAL lattice, never on the native world target.
            // Quantize one common origin and the integer local offsets:
            // independently rounding large world coordinates at a half-pixel
            // tie gives adjacent pips different results after f32 cancellation.
            for axis in 0..2 {
                let offset = ((instance.position[axis] - origin[axis]) * zoom).round();
                instance.position[axis] = camera[axis] + (frame_origin[axis] + offset) / zoom;
                let px = (instance.size[axis] * zoom).round();
                let px = if clamp_min_px { px.max(1.0) } else { px };
                instance.size[axis] = px / zoom;
            }
        }
        layer.frame_health.push(health);
    }
}

/// Compact consecutive plain status parents and deferred frame health bars into
/// pairwise-disjoint waves so each sub-layer (`rank`, `PIPBRD`, `PIPS`, `PIPS2`,
/// non-pulsing `self_heal`) draws in one instanced call per wave instead of
/// switching textures per unit. Whenever two parents' padded footprints share
/// an 8 px screen tile, the later parent goes to a strictly later wave so
/// Display parent order is preserved pixel-identically.
pub(super) fn prepare_status_batches(
    layer: &mut ObjectLayerPass,
    camera: CameraUniform,
    tile_grid: &mut StageTileGrid,
) {
    layer.extras_batches.clear();
    layer.frame_health_batches.clear();
    if layer.extras_instances.is_empty() {
        return;
    }
    let has_batchable_status = count_max_plain_span(&layer.extras_runs, &layer.extras_instances) >= 2;
    let has_batchable_frame = layer.frame_health.len() >= 2;
    if !has_batchable_status && !has_batchable_frame {
        return;
    }
    const STATUS_TILE: u32 = 8;
    let screen = [
        camera.screen_size[0].max(1.0) as u32,
        camera.screen_size[1].max(1.0) as u32,
    ];
    let old = std::mem::take(&mut layer.extras_instances);
    let mut compacted = Vec::with_capacity(old.len());

    // Compact `extras_runs` while remapping each run's indices in place so
    // initial Building Extras (`ObjectTexture::Status(index)`) keep valid slices.
    let mut i = 0;
    while i < layer.extras_runs.len() {
        if !is_plain_batchable_status(&layer.extras_runs[i], &old) {
            remap_status_run(&mut layer.extras_runs[i], &old, &mut compacted);
            layer.extras_batches.push(ExtrasDrawOp::Run(i));
            i += 1;
            continue;
        }
        let start = i;
        while i < layer.extras_runs.len() && is_plain_batchable_status(&layer.extras_runs[i], &old) {
            i += 1;
        }
        if i - start < 2 {
            remap_status_run(&mut layer.extras_runs[start], &old, &mut compacted);
            layer.extras_batches.push(ExtrasDrawOp::Run(start));
            continue;
        }
        let (cols, rows, _) = tile_grid.prepare(screen, STATUS_TILE);
        let mut waves: Vec<Vec<usize>> = Vec::new();
        for run_idx in start..i {
            let rect = plain_status_screen_rect(&layer.extras_runs[run_idx], &old, camera, screen);
            let wave = assign_tile_wave(rect, cols, rows, STATUS_TILE, tile_grid, waves.len());
            if wave >= waves.len() {
                waves.resize_with(wave + 1, Vec::new);
            }
            waves[wave].push(run_idx);
        }
        tile_grid.clear_dirty();
        for members in waves {
            let rank_start = compacted.len() as u32;
            for &run_idx in &members {
                if let ObjectExtrasRun::Status { rank: Some(idx), .. } =
                    &mut layer.extras_runs[run_idx]
                {
                    let new_idx = compacted.len() as u32;
                    compacted.push(old[*idx as usize]);
                    *idx = new_idx;
                }
            }
            let rank_end = compacted.len() as u32;

            let bg_start = compacted.len() as u32;
            for &run_idx in &members {
                if let ObjectExtrasRun::Status {
                    background,
                    shield_background,
                    ..
                } = &mut layer.extras_runs[run_idx]
                {
                    if let Some(idx) = background {
                        let new_idx = compacted.len() as u32;
                        compacted.push(old[*idx as usize]);
                        *idx = new_idx;
                    }
                    if let Some(idx) = shield_background {
                        let new_idx = compacted.len() as u32;
                        compacted.push(old[*idx as usize]);
                        *idx = new_idx;
                    }
                }
            }
            let bg_end = compacted.len() as u32;

            let fills_start = compacted.len() as u32;
            for &run_idx in &members {
                if let ObjectExtrasRun::Status { fills, .. } = &mut layer.extras_runs[run_idx]
                    && fills.start < fills.end
                {
                    let new_start = compacted.len() as u32;
                    compacted.extend_from_slice(&old[fills.start as usize..fills.end as usize]);
                    let new_end = compacted.len() as u32;
                    *fills = new_start..new_end;
                }
            }
            let fills_end = compacted.len() as u32;

            let scale_start = compacted.len() as u32;
            for &run_idx in &members {
                if let ObjectExtrasRun::Status { scale, .. } = &mut layer.extras_runs[run_idx]
                    && scale.start < scale.end
                {
                    let new_start = compacted.len() as u32;
                    compacted.extend_from_slice(&old[scale.start as usize..scale.end as usize]);
                    let new_end = compacted.len() as u32;
                    *scale = new_start..new_end;
                }
            }
            let scale_end = compacted.len() as u32;

            let heal_start = compacted.len() as u32;
            for &run_idx in &members {
                if let ObjectExtrasRun::Status {
                    self_heal: Some(idx),
                    ..
                } = &mut layer.extras_runs[run_idx]
                {
                    let new_idx = compacted.len() as u32;
                    compacted.push(old[*idx as usize]);
                    *idx = new_idx;
                }
            }
            let heal_end = compacted.len() as u32;

            if rank_start != rank_end
                || bg_start != bg_end
                || fills_start != fills_end
                || scale_start != scale_end
                || heal_start != heal_end
            {
                layer.extras_batches.push(ExtrasDrawOp::Batch(StatusBatch {
                    rank: rank_start..rank_end,
                    backgrounds: bg_start..bg_end,
                    fills: fills_start..fills_end,
                    scale: scale_start..scale_end,
                    self_heal: heal_start..heal_end,
                }));
            }
        }
    }

    // Compact deferred zoomed frame health bars into pairwise-disjoint waves.
    if !layer.frame_health.is_empty() {
        let (cols, rows, _) = tile_grid.prepare(screen, STATUS_TILE);
        let mut waves: Vec<Vec<usize>> = Vec::new();
        for (idx, health) in layer.frame_health.iter().enumerate() {
            let rect = frame_health_screen_rect(health, &old, camera, screen);
            let wave = assign_tile_wave(rect, cols, rows, STATUS_TILE, tile_grid, waves.len());
            if wave >= waves.len() {
                waves.resize_with(wave + 1, Vec::new);
            }
            waves[wave].push(idx);
        }
        tile_grid.clear_dirty();
        for members in waves {
            let solid_bg_start = compacted.len() as u32;
            for &idx in &members {
                let health = &mut layer.frame_health[idx];
                if !health.solid_backgrounds.is_empty() {
                    let new_start = compacted.len() as u32;
                    compacted.extend_from_slice(
                        &old[health.solid_backgrounds.start as usize
                            ..health.solid_backgrounds.end as usize],
                    );
                    let new_end = compacted.len() as u32;
                    health.solid_backgrounds = new_start..new_end;
                }
            }
            let solid_bg_end = compacted.len() as u32;
            let solid_fill_start = compacted.len() as u32;
            for &idx in &members {
                let health = &mut layer.frame_health[idx];
                if !health.solid_fills.is_empty() {
                    let new_start = compacted.len() as u32;
                    compacted.extend_from_slice(
                        &old[health.solid_fills.start as usize..health.solid_fills.end as usize],
                    );
                    let new_end = compacted.len() as u32;
                    health.solid_fills = new_start..new_end;
                }
            }
            let solid_fill_end = compacted.len() as u32;
            let bg_start = compacted.len() as u32;
            for &idx in &members {
                let health = &mut layer.frame_health[idx];
                if let Some(bg) = &mut health.background {
                    let new_idx = compacted.len() as u32;
                    compacted.push(old[*bg as usize]);
                    *bg = new_idx;
                }
                if let Some(sbg) = &mut health.shield_background {
                    let new_idx = compacted.len() as u32;
                    compacted.push(old[*sbg as usize]);
                    *sbg = new_idx;
                }
            }
            let bg_end = compacted.len() as u32;
            let fills_start = compacted.len() as u32;
            for &idx in &members {
                let health = &mut layer.frame_health[idx];
                if !health.fills.is_empty() {
                    let new_start = compacted.len() as u32;
                    compacted.extend_from_slice(
                        &old[health.fills.start as usize..health.fills.end as usize],
                    );
                    let new_end = compacted.len() as u32;
                    health.fills = new_start..new_end;
                }
            }
            let fills_end = compacted.len() as u32;
            if solid_bg_start != solid_bg_end
                || solid_fill_start != solid_fill_end
                || bg_start != bg_end
                || fills_start != fills_end
            {
                layer.frame_health_batches.push(FrameHealthBatch {
                    solid_backgrounds: solid_bg_start..solid_bg_end,
                    solid_fills: solid_fill_start..solid_fill_end,
                    backgrounds: bg_start..bg_end,
                    fills: fills_start..fills_end,
                });
            }
        }
    }

    layer.extras_instances = compacted;
}

fn count_max_plain_span(runs: &[ObjectExtrasRun], instances: &[SpriteInstance]) -> usize {
    let mut best = 0;
    let mut cur = 0;
    for run in runs {
        if is_plain_batchable_status(run, instances) {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

fn is_plain_batchable_status(run: &ObjectExtrasRun, instances: &[SpriteInstance]) -> bool {
    let ObjectExtrasRun::Status {
        bomb_clock: None,
        wrench: None,
        power_off: None,
        rank_insignia: None,
        self_heal,
        solid_backgrounds,
        solid_fills,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes: None,
        digital_text,
        digital_shapes,
        talk_bubble: None,
        ..
    } = run
    else {
        return false;
    };
    if self_heal.is_some_and(|idx| instances[idx as usize].draw_state.native_selector_bits() != 0) {
        return false;
    }
    solid_backgrounds.is_empty()
        && solid_fills.is_empty()
        && group_rectangles.is_empty()
        && group_text.is_empty()
        && health_text_rectangles.is_empty()
        && health_text_text.is_empty()
        && digital_text.is_empty()
        && digital_shapes.is_empty()
}

fn remap_range(
    range: &mut std::ops::Range<u32>,
    old: &[SpriteInstance],
    out: &mut Vec<SpriteInstance>,
) {
    if range.start >= range.end {
        *range = 0..0;
        return;
    }
    let start = out.len() as u32;
    out.extend_from_slice(&old[range.start as usize..range.end as usize]);
    *range = start..out.len() as u32;
}

fn remap_opt(idx: &mut Option<u32>, old: &[SpriteInstance], out: &mut Vec<SpriteInstance>) {
    if let Some(slot) = idx {
        let new_slot = out.len() as u32;
        out.push(old[*slot as usize]);
        *slot = new_slot;
    }
}

fn remap_status_run(
    run: &mut ObjectExtrasRun,
    old: &[SpriteInstance],
    out: &mut Vec<SpriteInstance>,
) {
    let ObjectExtrasRun::Status {
        bomb_clock,
        wrench,
        power_off,
        rank,
        background,
        shield_background,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        self_heal,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        return;
    };
    remap_opt(bomb_clock, old, out);
    remap_opt(wrench, old, out);
    remap_opt(power_off, old, out);
    remap_opt(rank, old, out);
    remap_opt(background, old, out);
    remap_opt(shield_background, old, out);
    remap_range(solid_backgrounds, old, out);
    remap_range(solid_fills, old, out);
    remap_range(fills, old, out);
    remap_range(scale, old, out);
    remap_opt(self_heal, old, out);
    remap_range(group_rectangles, old, out);
    remap_range(group_text, old, out);
    remap_range(health_text_rectangles, old, out);
    remap_range(health_text_text, old, out);
    if let Some((_, range)) = health_text_shapes {
        remap_range(range, old, out);
    }
    for (_, rects, text) in digital_text {
        remap_range(rects, old, out);
        remap_range(text, old, out);
    }
    for (_, idx) in digital_shapes {
        let new_idx = out.len() as u32;
        out.push(old[*idx as usize]);
        *idx = new_idx;
    }
    remap_opt(talk_bubble, old, out);
}

fn sprite_padded_screen_rect(
    instance: &SpriteInstance,
    camera: CameraUniform,
    screen: [u32; 2],
    extra_pad: f32,
) -> Option<[u32; 4]> {
    let pad = extra_pad
        + if camera.zoom != 1.0 {
            0.5 * camera.zoom.max(1.0)
        } else {
            0.0
        };
    let left = ((instance.position[0] - camera.camera_pos[0]) * camera.zoom
        + camera.subpixel_offset[0]
        - pad)
        .floor() as i32;
    let top = ((instance.position[1] - camera.camera_pos[1]) * camera.zoom
        + camera.subpixel_offset[1]
        - pad)
        .floor() as i32;
    let right = ((instance.position[0] + instance.size[0] - camera.camera_pos[0]) * camera.zoom
        + camera.subpixel_offset[0]
        + pad)
        .ceil() as i32;
    let bottom = ((instance.position[1] + instance.size[1] - camera.camera_pos[1]) * camera.zoom
        + camera.subpixel_offset[1]
        + pad)
        .ceil() as i32;
    let x = left.max(0);
    let y = top.max(0);
    let r = right.min(screen[0] as i32);
    let b = bottom.min(screen[1] as i32);
    (r > x && b > y).then_some([x as u32, y as u32, (r - x) as u32, (b - y) as u32])
}

fn union_rect(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x = a[0].min(b[0]);
    let y = a[1].min(b[1]);
    [
        x,
        y,
        (a[0] + a[2]).max(b[0] + b[2]) - x,
        (a[1] + a[3]).max(b[1] + b[3]) - y,
    ]
}

fn plain_status_screen_rect(
    run: &ObjectExtrasRun,
    instances: &[SpriteInstance],
    camera: CameraUniform,
    screen: [u32; 2],
) -> Option<[u32; 4]> {
    let ObjectExtrasRun::Status {
        rank,
        background,
        shield_background,
        fills,
        scale,
        self_heal,
        ..
    } = run
    else {
        return None;
    };
    [*rank, *background, *shield_background, *self_heal]
        .into_iter()
        .flatten()
        .chain(fills.clone())
        .chain(scale.clone())
        .filter_map(|idx| sprite_padded_screen_rect(&instances[idx as usize], camera, screen, 0.0))
        .reduce(union_rect)
}

fn frame_health_screen_rect(
    health: &FrameHealthBar,
    instances: &[SpriteInstance],
    camera: CameraUniform,
    screen: [u32; 2],
) -> Option<[u32; 4]> {
    [health.background, health.shield_background]
        .into_iter()
        .flatten()
        .chain(health.solid_backgrounds.clone())
        .chain(health.solid_fills.clone())
        .chain(health.fills.clone())
        .filter_map(|idx| sprite_padded_screen_rect(&instances[idx as usize], camera, screen, 1.0))
        .reduce(union_rect)
}

fn assign_tile_wave(
    rect: Option<[u32; 4]>,
    cols: u32,
    rows: u32,
    tile: u32,
    tile_grid: &mut StageTileGrid,
    next_wave: usize,
) -> usize {
    let Some([x, y, width, height]) = rect else {
        return 0;
    };
    let x0 = (x / tile).min(cols - 1) as usize;
    let y0 = (y / tile).min(rows - 1) as usize;
    let x1 = ((x + width.max(1) - 1) / tile).min(cols - 1) as usize;
    let y1 = ((y + height.max(1) - 1) / tile).min(rows - 1) as usize;
    let stride = cols as usize;
    let (_, _, grid) = tile_grid.prepare_raw();
    let mut wave = 0u16;
    for ty in y0..=y1 {
        let row = ty * stride;
        for &val in &grid[row + x0..=row + x1] {
            wave = wave.max(val);
        }
    }
    let mark = wave.saturating_add(1);
    for ty in y0..=y1 {
        let row = ty * stride;
        for cell in &mut grid[row + x0..=row + x1] {
            *cell = (*cell).max(mark);
        }
    }
    tile_grid.mark_dirty_rows(y0, y1);
    if wave == u16::MAX {
        next_wave
    } else {
        wave as usize
    }
}

/// Final-frame health keeps the same PIPBRD/E00 and PIPS/600 material owner
/// as native Extras. Zoomed health is UI above the completed battlefield,
/// before timers/chrome.
/// Its quads are not snapped to world pixels ([`draw_health_bar`]'s `on_frame`).
pub(super) fn draw_frame_health<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: Option<&'a SelectionOverlay>,
    buffer: Option<&'a wgpu::Buffer>,
    layer: &ObjectLayerPass,
    cameras: [&'a wgpu::BindGroup; 2],
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    if !layer.frame_health_batches.is_empty() {
        for wave in &layer.frame_health_batches {
            if !wave.solid_backgrounds.is_empty() {
                batch.draw_frame_passthrough_range(
                    pass,
                    overlay.white_texture(),
                    buffer,
                    cameras[0],
                    wave.solid_backgrounds.clone(),
                );
            }
            if !wave.solid_fills.is_empty() {
                batch.draw_frame_passthrough_range(
                    pass,
                    overlay.white_texture(),
                    buffer,
                    cameras[1],
                    wave.solid_fills.clone(),
                );
            }
            if !wave.backgrounds.is_empty()
                && let Some(shape) = overlay.pipbrd()
            {
                batch.draw_frame_passthrough_range(
                    pass,
                    shape.texture(),
                    buffer,
                    cameras[0],
                    wave.backgrounds.clone(),
                );
            }
            if !wave.fills.is_empty()
                && let Some(shape) = overlay.pips()
            {
                batch.draw_frame_passthrough_range(
                    pass,
                    shape.texture(),
                    buffer,
                    cameras[1],
                    wave.fills.clone(),
                );
            }
        }
        return;
    }
    for health in &layer.frame_health {
        draw_health_bar(
            pass,
            batch,
            overlay,
            buffer,
            health.solid_backgrounds.clone(),
            health.solid_fills.clone(),
            [health.background, health.shield_background],
            health.fills.clone(),
            cameras,
            true,
        );
    }
}

/// Native6F5190/70A990/6F64A0: rank and PIPBRD E00 consume A (493DF0);
/// PIPS/PIPS2 600 bypasses A (4912B0). Neither shape reads or writes Z. Commands
/// and ranges belong only to this frame's retained Display traversal.
pub(super) fn draw_object_extras(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    font: Option<&BatchTexture>,
    layer: &ObjectLayerPass,
) {
    if !layer.extras_batches.is_empty() {
        let is_ordinary_op = |op: &ExtrasDrawOp| match op {
            ExtrasDrawOp::Batch(_) => true,
            ExtrasDrawOp::Run(run_idx) => {
                let run = &layer.extras_runs[*run_idx];
                matches!(run, ObjectExtrasRun::Status { .. })
                    && pulse_marker(run, &layer.extras_instances).is_none()
            }
        };
        let mut next = 0;
        while next < layer.extras_batches.len() {
            if is_ordinary_op(&layer.extras_batches[next]) {
                let start = next;
                while layer.extras_batches.get(next).is_some_and(is_ordinary_op) {
                    next += 1;
                }
                if let (Some(overlay), Some(buffer)) = (overlay, buffer) {
                    let mut pass = begin_main_load_pass(encoder, color, depth);
                    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
                    for op in &layer.extras_batches[start..next] {
                        match op {
                            ExtrasDrawOp::Batch(status_batch) => {
                                draw_status_batch(&mut pass, batch, overlay, buffer, status_batch);
                            }
                            ExtrasDrawOp::Run(run_idx) => {
                                draw_status_run(
                                    &mut pass,
                                    batch,
                                    overlay,
                                    buffer,
                                    font,
                                    &layer.extras_instances,
                                    &layer.extras_runs[*run_idx],
                                    1,
                                );
                            }
                        }
                    }
                    drop(pass);
                    terrain.note_external_passes(encoder, 1);
                }
                continue;
            }
            let ExtrasDrawOp::Run(run_idx) = layer.extras_batches[next] else {
                unreachable!("ordinary batches handled above");
            };
            if let ObjectExtrasRun::Lines {
                batch: line_batch, ..
            } = &layer.extras_runs[run_idx]
            {
                terrain.draw_surface_lines(encoder, color, std::slice::from_ref(line_batch));
                next += 1;
                continue;
            }
            let start_run = run_idx;
            let mut count = 1;
            while let Some(ExtrasDrawOp::Run(next_idx)) = layer.extras_batches.get(next + count) {
                if *next_idx == start_run + count
                    && matches!(
                        layer.extras_runs[*next_idx],
                        ObjectExtrasRun::Status { .. }
                    )
                    && pulse_marker(&layer.extras_runs[*next_idx], &layer.extras_instances)
                        .is_some()
                {
                    count += 1;
                } else {
                    break;
                }
            }
            draw_status_runs(
                encoder,
                color,
                depth,
                terrain,
                clip,
                batch,
                overlay,
                buffer,
                &layer.extras_instances,
                font,
                &layer.extras_runs[start_run..start_run + count],
            );
            next += count;
        }
        return;
    }
    let mut next = 0;
    while next < layer.extras_runs.len() {
        if let ObjectExtrasRun::Lines { batch, .. } = &layer.extras_runs[next] {
            terrain.draw_surface_lines(encoder, color, std::slice::from_ref(batch));
            next += 1;
            continue;
        }
        // Adjacent status parents share one attachment pass; each keeps its
        // clock->wrench->rank->border->fill->scale->heal->group order. Lines fence Z.
        let start = next;
        while matches!(
            layer.extras_runs.get(next),
            Some(ObjectExtrasRun::Status { .. })
        ) {
            next += 1;
        }
        draw_status_runs(
            encoder,
            color,
            depth,
            terrain,
            clip,
            batch,
            overlay,
            buffer,
            &layer.extras_instances,
            font,
            &layer.extras_runs[start..next],
        );
    }
}

fn draw_status_batch<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    status: &StatusBatch,
) {
    if !status.rank.is_empty()
        && let Some(shape) = overlay.pips()
    {
        batch.draw_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            status.rank.start,
            status.rank.end - status.rank.start,
        );
    }
    if !status.backgrounds.is_empty()
        && let Some(shape) = overlay.pipbrd()
    {
        batch.draw_passthrough_range_bound(
            pass,
            shape.texture(),
            buffer,
            batch.camera_bind_group(),
            status.backgrounds.start,
            status.backgrounds.end - status.backgrounds.start,
        );
    }
    if !status.fills.is_empty()
        && let Some(shape) = overlay.pips()
    {
        batch.draw_passthrough_range_bound(
            pass,
            shape.texture(),
            buffer,
            batch.surface_camera_bind_group(),
            status.fills.start,
            status.fills.end - status.fills.start,
        );
    }
    if !status.scale.is_empty()
        && let Some(shape) = overlay.scale_pips()
    {
        batch.draw_with_buffer_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            status.scale.start,
            status.scale.end - status.scale.start,
        );
    }
    if !status.self_heal.is_empty()
        && let Some(shape) = overlay.pips()
    {
        batch.draw_with_buffer_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            status.self_heal.start,
            status.self_heal.end - status.self_heal.start,
        );
    }
}

/// Shared material owner for initial Building Extras and the late Techno
/// sweep. Native70A990/6F64A0/4AED70: rank/border E00 reads A, fills600 bypass A; neither
/// reads or writes Z. The caller retains phase and parent order.
pub(super) fn draw_status_runs(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    instances: &[SpriteInstance],
    font: Option<&BatchTexture>,
    runs: &[ObjectExtrasRun],
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    let mut pass = begin_main_load_pass(encoder, color, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    let mut next = 0;
    let mut pieces = Vec::new();
    while next < runs.len() {
        if pulse_marker(&runs[next], instances).is_some() {
            //70A64C601 is non-idempotent. Only complete, disjoint parent
            //status clips may commute: prefixes, packed markers, then groups.
            //Any marker/health/scale/font overlap ends this adjacent batch.
            let end = next
                + terrain.disjoint_sprite_prefix(
                    runs[next..]
                        .iter()
                        .take_while(|run| pulse_marker(run, instances).is_some())
                        .map(|run| status_instances(run, instances)),
                    clip,
                );
            debug_assert!(end > next);
            pieces.clear();
            for run in &runs[next..end] {
                draw_status_prefix(&mut pass, batch, overlay, buffer, font, run, 1);
                let (index, instance) = pulse_marker(run, instances).unwrap();
                pieces.push(PackedCompositePiece {
                    index,
                    instance,
                    source: &overlay.pips().unwrap().texture().bind_group,
                    material: batch.default_zshape_bind_group(),
                    kind: PackedSpriteKind::IndexMask,
                });
            }
            drop(pass);
            terrain.note_external_passes(encoder, 1);
            // Original492670/496250 half each nonzero-index destination,
            // ignoring palette/A/Z. Overlapping parents never share this mask.
            terrain.draw_packed_composite(
                encoder,
                color,
                depth,
                batch,
                buffer,
                &pieces,
                RenderZPolicy::None,
                Some(clip),
            );
            pass = begin_main_load_pass(encoder, color, depth);
            pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
            for run in &runs[next..end] {
                draw_status_group(&mut pass, batch, overlay, buffer, font, run);
            }
            next = end;
            continue;
        }
        let end = rank_run_end(runs, next);
        draw_status_run(
            &mut pass,
            batch,
            overlay,
            buffer,
            font,
            instances,
            &runs[next],
            (end - next) as u32,
        );
        next = end;
    }
    drop(pass);
    terrain.note_external_passes(encoder, 1);
}

/// One status parent without a pulse marker: only ordinary stores, which
/// compose in submission order inside any main load pass. `rank_count`
/// extends its rank pip over that many following rank-only parents.
pub(super) fn draw_status_run<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    font: Option<&'a BatchTexture>,
    instances: &[SpriteInstance],
    run: &ObjectExtrasRun,
    rank_count: u32,
) {
    draw_status_prefix(pass, batch, overlay, buffer, font, run, rank_count);
    let ObjectExtrasRun::Status { self_heal, .. } = run else {
        unreachable!("line parents fence status attachment passes");
    };
    if let (Some(index), Some(shape)) = (self_heal, overlay.pips()) {
        assert_eq!(
            instances[*index as usize].draw_state.native_selector_bits(),
            0
        );
        batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    draw_status_group(pass, batch, overlay, buffer, font, run);
}

/// Whether this status parent's self-heal marker is a packed composite,
/// which needs passes of its own rather than ordinary stores.
pub(super) fn has_pulse_marker(run: &ObjectExtrasRun, instances: &[SpriteInstance]) -> bool {
    pulse_marker(run, instances).is_some()
}

/// Every pixel one status parent's stores can reach, or `None` when none is
/// visible. Iterates each emitted field directly so compacted `extras_instances`
/// layouts keep tight footprints.
pub(super) fn status_footprint(
    terrain: &TerrainDrawRenderer,
    tactical: [u32; 4],
    run: &ObjectExtrasRun,
    instances: &[SpriteInstance],
) -> Option<[u32; 4]> {
    let ObjectExtrasRun::Status {
        bomb_clock,
        wrench,
        power_off,
        rank,
        background,
        shield_background,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        self_heal,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        return None;
    };
    let mut bounds: Option<[u32; 4]> = None;
    let mut include = |idx: u32| {
        if let Some(rect) = terrain.piece_footprint(&instances[idx as usize], tactical) {
            bounds = Some(match bounds {
                Some(prev) => union_rect(prev, rect),
                None => rect,
            });
        }
    };
    for idx in [
        *bomb_clock,
        *wrench,
        *power_off,
        *rank,
        *background,
        *shield_background,
        *self_heal,
        *talk_bubble,
    ]
    .into_iter()
    .flatten()
    {
        include(idx);
    }
    for &(_, idx) in digital_shapes {
        include(idx);
    }
    if let Some((_, range)) = health_text_shapes {
        for idx in range.clone() {
            include(idx);
        }
    }
    for (_, rects, text) in digital_text {
        for idx in rects.clone() {
            include(idx);
        }
        for idx in text.clone() {
            include(idx);
        }
    }
    for range in [
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
    ] {
        for idx in range.clone() {
            include(idx);
        }
    }
    bounds
}

fn pulse_marker<'a>(
    run: &ObjectExtrasRun,
    instances: &'a [SpriteInstance],
) -> Option<(u32, &'a SpriteInstance)> {
    let ObjectExtrasRun::Status {
        self_heal: Some(index),
        ..
    } = run
    else {
        return None;
    };
    let instance = &instances[*index as usize];
    (instance.draw_state.native_selector_bits() == 1).then_some((*index, instance))
}

/// Ranges are owned by lowering. Include every emitted status family, even
/// empty/split-prefix runs; holes can only make the conservative bound larger.
fn status_instances<'a>(
    run: &ObjectExtrasRun,
    instances: &'a [SpriteInstance],
) -> &'a [SpriteInstance] {
    let ObjectExtrasRun::Status {
        bomb_clock,
        wrench,
        power_off,
        rank,
        background,
        shield_background,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        self_heal,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        unreachable!("only a status run has status instances");
    };
    let mut first = u32::MAX;
    let mut last = 0;
    for index in [
        *bomb_clock,
        *wrench,
        *power_off,
        *rank,
        *background,
        *shield_background,
        *self_heal,
        *talk_bubble,
    ]
    .into_iter()
    .flatten()
    {
        first = first.min(index);
        last = last.max(index + 1);
    }
    for (_, index) in digital_shapes {
        first = first.min(*index);
        last = last.max(*index + 1);
    }
    if let Some((_, range)) = health_text_shapes {
        if !range.is_empty() {
            first = first.min(range.start);
            last = last.max(range.end);
        }
    }
    for (_, rectangles, text) in digital_text {
        if !rectangles.is_empty() {
            first = first.min(rectangles.start);
            last = last.max(rectangles.end);
        }
        if !text.is_empty() {
            first = first.min(text.start);
            last = last.max(text.end);
        }
    }
    for range in [
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
    ] {
        if !range.is_empty() {
            first = first.min(range.start);
            last = last.max(range.end);
        }
    }
    &instances[first.min(last) as usize..last as usize]
}

fn draw_status_prefix<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    font: Option<&'a BatchTexture>,
    run: &ObjectExtrasRun,
    rank_count: u32,
) {
    let ObjectExtrasRun::Status {
        bomb_clock,
        bomb_image,
        wrench,
        power_off,
        rank,
        rank_insignia,
        background,
        shield_background,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        ..
    } = run
    else {
        unreachable!("line parents fence status attachment passes");
    };
    // The instance was cut from the carrier's `IvanBomb.Image` when one
    // loaded, else BOMBCURS.SHP; its strip's texture is the one to bind.
    if let (Some(index), Some(shape)) = (bomb_clock, overlay.bomb_strip(*bomb_image)) {
        //6F524E: MOUSEPAL N1, E00/493DF0 consumes A and bypasses Z.
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    if let (Some(index), Some(shape)) = (wrench, overlay.repair_wrench()) {
        //6F5340: MOUSEPAL N1, E00/493DF0 consumes A and bypasses Z.
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    // Ares 10049FE0 draws POWEROFF.SHP after the wrench with the same flags
    // (`power_off` is `None` unless the Rules were read the Ares way).
    if let (Some(index), Some(shape)) = (power_off, overlay.power_off()) {
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    // A custom insignia rank was cut from its own SHP; binding the PIPS strip
    // would stretch that whole strip over the insignia's quad.
    let rank_shape = match rank_insignia {
        Some(name) => overlay.insignia_shape(name),
        None => overlay.pips(),
    };
    if let (Some(index), Some(shape)) = (rank, rank_shape) {
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, rank_count);
    }
    // Kratos `TechnoClass::DrawHealthBar` hooks (0x6F65D1 building, 0x6F683C
    // mobile) call `HealthText::DrawHealthBar` before the stock pips draw.
    // Text mode uses the GAME.FNT surface material; custom SHP digits use the
    // centered `DSurface::DrawSHP` (flags 0x600) passthrough material.
    draw_status_text_material(
        pass,
        batch,
        overlay.white_texture(),
        font,
        buffer,
        health_text_rectangles.clone(),
        health_text_text.clone(),
        batch.surface_camera_bind_group(),
    );
    if let Some((name, range)) = health_text_shapes
        && let Some(shape) = overlay.health_text_shape(name)
        && !range.is_empty()
    {
        batch.draw_with_buffer_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            range.start,
            range.end - range.start,
        );
    }
    draw_health_bar(
        pass,
        batch,
        overlay,
        buffer,
        solid_backgrounds.clone(),
        solid_fills.clone(),
        [*background, *shield_background],
        fills.clone(),
        [batch.camera_bind_group(), batch.surface_camera_bind_group()],
        false,
    );
    if let Some(shape) = overlay.scale_pips() {
        //709A90 physical PIPS2 uses plain600 neutral-A/no-Z stores.
        batch.draw_with_buffer_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            scale.start,
            scale.end - scale.start,
        );
    }
}

/// Native6F64A0: PIPBRD E00 reads A; PIPS600 bypasses it. Both bypass Z.
/// `on_frame`: the strip was placed on the frame's pixel lattice
/// ([`defer_health_to_frame`]), so its quads are not snapped to whole world
/// pixels, which a zoomed world camera's blitters do.
fn draw_health_bar<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    solid_backgrounds: std::ops::Range<u32>,
    solid_fills: std::ops::Range<u32>,
    backgrounds: [Option<u32>; 2],
    fills: std::ops::Range<u32>,
    cameras: [&'a wgpu::BindGroup; 2],
    on_frame: bool,
) {
    let draw = |pass: &mut wgpu::RenderPass<'a>,
                texture: &'a BatchTexture,
                camera: &'a wgpu::BindGroup,
                instances: std::ops::Range<u32>| {
        if on_frame {
            batch.draw_frame_passthrough_range(pass, texture, buffer, camera, instances);
        } else {
            batch.draw_passthrough_range_bound(
                pass,
                texture,
                buffer,
                camera,
                instances.start,
                instances.end - instances.start,
            );
        }
    };
    if !solid_backgrounds.is_empty() {
        draw(&mut *pass, overlay.white_texture(), cameras[0], solid_backgrounds);
    }
    if !solid_fills.is_empty() {
        draw(&mut *pass, overlay.white_texture(), cameras[1], solid_fills);
    }
    if let Some(shape) = overlay.pipbrd() {
        // Both health and Phobos shield borders are PIPBRD/E00. Their UVs
        // belong to this texture, independently of the following PIPS fills.
        for index in backgrounds.into_iter().flatten() {
            draw(&mut *pass, shape.texture(), cameras[0], index..index + 1);
        }
    }
    if let Some(shape) = overlay.pips() {
        draw(&mut *pass, shape.texture(), cameras[1], fills);
    }
}

fn draw_status_group<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    font: Option<&'a BatchTexture>,
    run: &ObjectExtrasRun,
) {
    let ObjectExtrasRun::Status {
        group_rectangles,
        group_text,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        unreachable!("line parents fence status attachment passes");
    };
    //70A6FD..70A987: black fill, packed House outline, GAME.FNT glyph;
    //Surface7BB050/7BADC0/434120 bypass A/Z.
    draw_status_text_material(
        pass,
        batch,
        overlay.white_texture(),
        font,
        buffer,
        group_rectangles.clone(),
        group_text.clone(),
        batch.surface_camera_bind_group(),
    );
    // Phobos DigitalDisplay: each entry is either text or custom-SHP glyphs,
    // submitted at its `[DigitalDisplayTypes]` list position. VERA's
    // Convenience Help rows (`u32::MAX`) follow every Display.
    let mut texts = digital_text.iter().peekable();
    let mut shapes = digital_shapes.iter().peekable();
    loop {
        let take_text = match (texts.peek(), shapes.peek()) {
            (Some((text, _, _)), Some((shape, _))) => text <= shape,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if take_text {
            let (_, rectangles, text) = texts.next().expect("peeked text");
            draw_status_text_material(
                pass,
                batch,
                overlay.white_texture(),
                font,
                buffer,
                rectangles.clone(),
                text.clone(),
                batch.surface_camera_bind_group(),
            );
        } else {
            let (catalog, index) = shapes.next().expect("peeked shape");
            if let Some(shape) = overlay.digital_shape(*catalog as usize) {
                batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
            }
        }
    }
    if let (Some(index), Some(shape)) = (talk_bubble, overlay.talk_bubble()) {
        //6F5EDE flags600: ordinary centered, opaque plain53-row Convert,
        //no A/Z access. The existing passthrough material owns this path.
        batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
}

/// Building43E7B0/70AA60's one ordered text pass at Tactical6D957A. The
/// frame producer retains BuildingClass::Array order; each backing/outline
/// and glyph is submitted before the following Building's label.
pub(super) fn draw_building_status_text(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    font: Option<&BatchTexture>,
    runs: &[StatusTextRun],
    camera: &wgpu::BindGroup,
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    if runs.is_empty() {
        return;
    }
    let mut pass = begin_main_load_pass(encoder, color, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    for run in runs {
        draw_status_text_material(
            &mut pass,
            batch,
            overlay.white_texture(),
            font,
            buffer,
            run.rectangles.clone(),
            run.text.clone(),
            camera,
        );
    }
    drop(pass);
    terrain.note_external_passes(encoder, 1);
}

/// Surface7BB050/7BADC0/434120: opaque black backing, packed House-color
/// outline, then GAME.FNT. Both native text callers bypass A and Z.
fn draw_status_text_material<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    white: &'a BatchTexture,
    font: Option<&'a BatchTexture>,
    buffer: &'a wgpu::Buffer,
    rectangles: std::ops::Range<u32>,
    text: std::ops::Range<u32>,
    camera: &'a wgpu::BindGroup,
) {
    batch.draw_passthrough_range_bound(
        pass,
        white,
        buffer,
        camera,
        rectangles.start,
        rectangles.end - rectangles.start,
    );
    if let Some(font) = font {
        batch.draw_passthrough_range_bound(
            pass,
            font,
            buffer,
            camera,
            text.start,
            text.end - text.start,
        );
    }
}

/// Only adjacent rank-only parents with contiguous uploaded instances can
/// share a draw. Health, line, material and phase boundaries remain fences;
/// increasing instance order preserves the retained Display order.
fn rank_run_end(runs: &[ObjectExtrasRun], start: usize) -> usize {
    let ObjectExtrasRun::Status {
        #[cfg(test)]
        parent: _,
        bomb_clock: None,
        bomb_image: _,
        wrench: None,
        power_off: None,
        rank: Some(first),
        rank_insignia: first_insignia,
        background: None,
        shield_background: None,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        self_heal: None,
        talk_bubble: None,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        digital_text,
        digital_shapes,
    } = &runs[start]
    else {
        return start + 1;
    };
    if solid_backgrounds.start != solid_backgrounds.end
        || solid_fills.start != solid_fills.end
        || !fills.is_empty()
        || !scale.is_empty()
        || !group_rectangles.is_empty()
        || !group_text.is_empty()
        || !health_text_rectangles.is_empty()
        || !health_text_text.is_empty()
        || health_text_shapes.is_some()
        || !digital_text.is_empty()
        || !digital_shapes.is_empty()
    {
        return start + 1;
    }
    let mut end = start + 1;
    while let Some(ObjectExtrasRun::Status {
        #[cfg(test)]
        parent: _,
        bomb_clock: None,
        bomb_image: _,
        wrench: None,
        power_off: None,
        rank: Some(index),
        rank_insignia,
        background: None,
        shield_background: None,
        solid_backgrounds,
        solid_fills,
        fills,
        scale,
        self_heal: None,
        talk_bubble: None,
        group_rectangles,
        group_text,
        health_text_rectangles,
        health_text_text,
        health_text_shapes,
        digital_text,
        digital_shapes,
    }) = runs.get(end)
    {
        if solid_backgrounds.start != solid_backgrounds.end
            || solid_fills.start != solid_fills.end
            || !fills.is_empty()
            || !scale.is_empty()
            || !group_rectangles.is_empty()
            || !group_text.is_empty()
            || !health_text_rectangles.is_empty()
            || !health_text_text.is_empty()
            || health_text_shapes.is_some()
            || !digital_text.is_empty()
            || !digital_shapes.is_empty()
            || *index != *first + (end - start) as u32
            || rank_insignia != first_insignia
        {
            break;
        }
        end += 1;
    }
    end
}

#[cfg(all(test, tests_app_presentation_render))]
#[path = "object_extras_tests.rs"]
mod tests;
