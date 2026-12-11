//! Live whole-map picture stream coordinator for the read-only telemetry dashboard.
//!
//! While a dashboard viewer has the whole-map tab open, the frame loop becomes
//! a spectator: the simulation keeps ticking at its normal rate, the game
//! window shows only a text notice, and the whole battlefield is rendered
//! in one frame and pushed as one RGBA picture over the authenticated
//! WebSocket that carries JSON snapshots.

use super::GameScreen;
use crate::app::diagnostics::map_view::{
    Crop, MapViewFraming, OUTPUT_HEIGHT, OUTPUT_WIDTH, SavedView,
};
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::map_picture::canvas::WorldRect;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::renderer_state::RendererState;

/// Enter, leave or advance spectator mode. Called once per frame, before any
/// world instance is built, so the camera this frame uses is already settled.
pub(crate) fn sync(
    diag: &mut DiagnosticsState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
) {
    let wanted = diag
        .telemetry_server
        .as_ref()
        .is_some_and(|server| server.has_screen_clients())
        && *screen == GameScreen::InGame
        // The Options zoom composes through a second target; keep the
        // spectator on the plain one-target route for now.
        && renderer.upscale_pass.is_none()
        && match_state.sim_runtime.runtime().is_some();
    if !wanted {
        if diag.map_view.is_active() {
            stop(diag, renderer, match_state);
        }
        return;
    }
    if !diag.map_view.is_active() {
        start(diag, renderer, match_state);
    }
    arm_view(diag, renderer, match_state);
}

/// Whether this loop must draw although the window is minimised.
pub(crate) fn wants_frames_while_hidden(
    diag: &DiagnosticsState,
    renderer: &RendererState,
    screen: &GameScreen,
) -> bool {
    diag.map_view.is_active()
        && renderer.spectator_view_size().is_some()
        && *screen == GameScreen::InGame
}

fn start(diag: &mut DiagnosticsState, renderer: &mut RendererState, match_state: &mut MatchState) {
    let input = &match_state.input;
    let saved = SavedView {
        camera_x: input.camera_x(),
        camera_y: input.camera_y(),
        zoom_level: input.zoom_level(),
        zoom_target: input.zoom_target(),
        full_visibility: match_state.control.sandbox_full_visibility(),
    };
    match_state.control.set_sandbox_full_visibility(true);
    let framing = build_view(&match_state.sim_runtime);
    if let Some(view) = framing {
        renderer.set_spectator_view_size(Some(view.size));
        log::info!(
            "Whole-map spectator stream enabled: visible area {}x{} of a {}x{} frame, zoom {:.4}, camera ({:.0},{:.0})",
            view.crop.width,
            view.crop.height,
            view.size.0,
            view.size.1,
            view.zoom,
            view.camera.0,
            view.camera.1,
        );
    } else {
        renderer.set_spectator_view_size(None);
        log::warn!("Whole-map stream has no playable area yet");
    }
    let sink = diag
        .telemetry_server
        .as_ref()
        .map(|server| server.picture_sink());
    diag.map_view.start(saved, framing, sink);
}

fn stop(diag: &mut DiagnosticsState, renderer: &mut RendererState, match_state: &mut MatchState) {
    if let Some(saved) = diag.map_view.stop() {
        let input = &mut match_state.input;
        input.set_camera_position(saved.camera_x, saved.camera_y);
        input.set_zoom_level(saved.zoom_level);
        input.set_zoom_target(saved.zoom_target);
        match_state.control.set_sandbox_full_visibility(saved.full_visibility);
    }
    renderer.set_spectator_view_size(None);
    log::info!("Whole-map spectator stream disabled");
}

fn build_view(sim_runtime: &SimHost) -> Option<MapViewFraming> {
    let view = crate::app::input::camera::tactical_view_area(sim_runtime)?;
    let area = WorldRect::of_view_area(view)?;
    if area.w == 0 || area.h == 0 {
        return None;
    }
    let size = (OUTPUT_WIDTH, OUTPUT_HEIGHT);
    let zoom = (size.0 as f32 / area.w as f32).min(size.1 as f32 / area.h as f32);
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let crop_w = ((area.w as f32 * zoom).round() as u32).clamp(1, size.0);
    let crop_h = ((area.h as f32 * zoom).round() as u32).clamp(1, size.1);
    Some(MapViewFraming {
        size,
        camera: (area.x as f32, area.y as f32),
        zoom,
        crop: Crop {
            left: 0,
            top: 0,
            width: crop_w,
            height: crop_h,
        },
    })
}

fn arm_view(diag: &DiagnosticsState, renderer: &RendererState, match_state: &mut MatchState) {
    let (camera, zoom) = diag.map_view.camera_and_zoom();
    if renderer.spectator_view_size().is_none() || zoom <= 0.0 {
        return;
    }
    crate::app::input::camera::set_camera_position(&mut match_state.input, camera);
    let input = &mut match_state.input;
    input.set_zoom_immediate(zoom);
    match_state.control.set_sandbox_full_visibility(true);
}

/// Called immediately after `render_game`, before the frame is presented.
pub(crate) fn capture(
    diag: &mut DiagnosticsState,
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
) -> anyhow::Result<bool> {
    diag.map_view.capture_from_texture(
        &renderer.gpu.device(),
        renderer.gpu.config().format,
        renderer.game_frame_texture(),
        renderer.spectator_view_size(),
        encoder,
    )
}

/// Fill the window with the console's dark field in spectator mode.
pub(crate) fn clear_window(encoder: &mut wgpu::CommandEncoder, destination: &wgpu::Texture) {
    let view = destination.create_view(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Spectator window"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: 0.027,
                    g: 0.043,
                    b: 0.094,
                    a: 1.0,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
}

/// Pump completed readbacks and publish the finished picture.
pub(crate) fn poll_and_publish(
    diag: &mut DiagnosticsState,
    renderer: &RendererState,
    submission: &crate::render::frame_handoff::FrameSubmission,
) {
    let _ = submission.index();
    let server = diag.telemetry_server.as_ref();
    diag.map_view.poll_and_publish(
        &renderer.gpu.device(),
        renderer.spectator_view_size(),
        server,
    );
}
