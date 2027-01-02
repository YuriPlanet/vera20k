//! A second desktop surface for Viewer Gifts. Never composite the controls
//! into the game, even if the window cannot be created or presented.
use std::sync::Arc;

use super::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::cheat_panel::{CheatPanelState, streamer::WindowProfile, view};
use crate::app::renderer_state::RendererState;
use crate::i18n::tr;
use crate::render::bit_font::BitFont;
use crate::render::color_vision::{ColorVisionPass, Mat3};
use crate::render::gpu::{GpuContext, ModalSurface};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, Theme, Window, WindowAttributes, WindowId};

pub(super) struct Dashboard {
    window: Arc<Window>,
    surface: ModalSurface,
    depth: wgpu::TextureView,
    size: (u32, u32),
    profile: WindowProfile,
    saved_sizes: [Option<LogicalSize<f64>>; 3],
    font: BitFont,
    // The filter caches a size-specific target. Keep the game's cache intact.
    correction: Option<ColorVisionPass>,
    last_matrix: Option<Mat3>,
    revision: Option<u64>,
    cursor: (f32, f32),
    cursor_icon: CursorIcon,
    modifiers: ModifiersState,
    occluded: bool,
}

fn dimensions(window: &Window) -> (u32, u32) {
    let size = window.inner_size();
    (size.width, size.height)
}

impl Dashboard {
    fn open(
        event_loop: &ActiveEventLoop,
        _game_window: &super::PlatformWindow,
        renderer: &RendererState,
        profile: WindowProfile,
    ) -> anyhow::Result<Self> {
        let (width, height) = profile.size();
        let (min_width, min_height) = profile.minimum();
        let attrs = WindowAttributes::default()
            .with_title(format!("VERA20K — {} · TikFinity", tr("VERA:ViewerGifts")))
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(min_width, min_height))
            .with_theme(Some(Theme::Dark))
            .with_visible(false)
            .with_active(false);
        let window = Arc::new(event_loop.create_window(attrs)?);
        // For a windowed game, prefer the empty space beside the map.
        // Don't move the game or put controls on an unexpected monitor.
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(game) = _game_window.as_winit()
            && let Some(monitor) = game.current_monitor()
            && let Ok(pos) = game.outer_position()
        {
            let origin = monitor.position();
            let right = origin.x + monitor.size().width as i32;
            let bottom = origin.y + monitor.size().height as i32;
            let outer = window.outer_size();
            let next = pos.x + game.outer_size().width as i32;
            let left = pos.x - outer.width as i32;
            let x = if next + outer.width as i32 <= right {
                next
            } else {
                left
            };
            if x >= origin.x
                && x + outer.width as i32 <= right
                && pos.y >= origin.y
                && pos.y + outer.height as i32 <= bottom
            {
                window.set_outer_position(PhysicalPosition::new(x, pos.y));
            }
        }
        let size = dimensions(&window);
        let gpu = &renderer.gpu;
        let (surface, correction) =
            match gpu.create_modal_surface(window.clone(), size.0, size.1, true)? {
                Some(surface) => (surface, Some(ColorVisionPass::new())),
                None => {
                    // A render-only swapchain still supports all dashboard controls.
                    let Some(surface) =
                        gpu.create_modal_surface(window.clone(), size.0, size.1, false)?
                    else {
                        anyhow::bail!("no compatible secondary surface");
                    };
                    (surface, None)
                }
            };
        let depth = gpu.create_depth_texture_of((size.0.max(1), size.1.max(1)));
        // The controls have their own vector font and atlas. Opening or
        // resizing them never switches the battlefield's typeface or layout cache.
        let mut font = BitFont::without_fnt(gpu.device(), gpu.queue(), &renderer.batch_renderer);
        font.set_noto(true);
        window.set_visible(true);
        Ok(Self {
            window,
            surface,
            depth,
            size,
            profile,
            saved_sizes: [None; 3],
            font,
            correction,
            last_matrix: None,
            revision: None,
            cursor: (-1., -1.),
            cursor_icon: CursorIcon::Default,
            modifiers: ModifiersState::empty(),
            occluded: false,
        })
    }

    // Remember the size the operator chose on each page. Pause and resume
    // don't change profiles, so they never disturb a live window.
    fn sync_profile(&mut self, panel: &mut CheatPanelState) {
        let next = panel.dashboard_profile();
        if next == self.profile {
            return;
        }
        let current = self.window.inner_size();
        if current.width == 0 || current.height == 0 || self.window.is_minimized() == Some(true) {
            // Wait for restoration before remembering a size or applying the next one.
            return;
        }
        let resize = !self.window.is_maximized() && self.window.fullscreen().is_none();
        if resize {
            self.saved_sizes[self.profile as usize] =
                Some(current.to_logical(self.window.scale_factor()));
        }
        self.profile = next;
        let (min_w, min_h) = next.minimum();
        self.window
            .set_min_inner_size(Some(LogicalSize::new(min_w, min_h)));
        if resize {
            let (w, h) = next.size();
            let size =
                self.saved_sizes[next as usize].unwrap_or(LogicalSize::new(w as f64, h as f64));
            let _ = self.window.request_inner_size(size);
        }
        self.revision = None;
        panel.dashboard_resized(dimensions(&self.window));
        self.sync_ime(panel);
        self.window.request_redraw();
    }

    fn encode_color_vision(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        matrix: Option<Mat3>,
    ) {
        if let (Some(pass), Some(matrix)) = (&self.correction, matrix) {
            pass.encode(gpu.device(), gpu.queue(), encoder, target, matrix);
        }
    }

    fn draw(
        &mut self,
        panel: &CheatPanelState,
        renderer: &RendererState,
        matrix: Option<Mat3>,
    ) -> anyhow::Result<()> {
        if self.occluded || (self.revision == Some(panel.revision()) && self.last_matrix == matrix)
        {
            return Ok(());
        }
        let icon = panel.dashboard_cursor();
        if icon != self.cursor_icon {
            self.window.set_cursor(icon);
            self.cursor_icon = icon;
        }
        let size = dimensions(&self.window);
        if size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        let gpu = &renderer.gpu;
        if self.size != size {
            gpu.resize_modal_surface(&mut self.surface, size.0, size.1);
            self.depth = gpu.create_depth_texture_of(size);
            self.size = size;
        }
        let Some(frame) = gpu.acquire_modal_frame(&mut self.surface)? else {
            self.window.request_redraw();
            return Ok(());
        };
        let target = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        self.font
            .begin_frame(gpu.device(), &renderer.batch_renderer);
        let draws = view::dashboard_draws(&self.font, panel, renderer.status_screen_fill(), size);
        crate::app::frontend::shell_pass::encode_sprite_pass_at(
            gpu,
            &renderer.batch_renderer,
            &mut encoder,
            (&target, &self.depth),
            size,
            "Viewer Gifts",
            &draws,
        );
        self.encode_color_vision(gpu, &mut encoder, &frame.texture, matrix);
        self.last_matrix = matrix;
        gpu.hand_off_frame(encoder, frame);
        self.revision = Some(panel.revision());
        Ok(())
    }

    fn sync_ime(&self, panel: &CheatPanelState) {
        let field = panel.dashboard_ime_rect(dimensions(&self.window));
        self.window.set_ime_allowed(field.is_some());
        if let Some(field) = field {
            self.window.set_ime_cursor_area(
                PhysicalPosition::new(field.x as i32, field.y as i32),
                PhysicalSize::new(field.w as u32, field.h as u32),
            );
        }
    }
}

impl PlatformState {
    fn dashboard_focus(
        &mut self,
        panel: &mut CheatPanelState,
        audio: &mut AppAudioRuntime,
        active: bool,
    ) {
        self.focus.set_dashboard_active(active);
        if !active {
            panel.dashboard_blur();
        }
        // Input and pointer confinement still follow only the battlefield.
        crate::audio::speaker_gate::set_window_active(self.focus.application_active());
        audio.apply_score_output_gate();
        audio.apply_sfx_output_gate();
        self.window.request_redraw();
    }

    /// Hide the control window without stopping the current gift session.
    pub fn close_dashboard(&mut self, panel: &mut CheatPanelState, audio: &mut AppAudioRuntime) {
        if self.streamer_window.take().is_some() {
            panel.dashboard_closed();
            self.dashboard_focus(panel, audio, false);
        }
    }

    pub fn dashboard_is_open(&self) -> bool {
        self.streamer_window.is_some()
    }

    pub fn drive_dashboard(
        &mut self,
        event_loop: &ActiveEventLoop,
        panel: &mut CheatPanelState,
        renderer: &RendererState,
        audio: &mut AppAudioRuntime,
        matrix: Option<Mat3>,
        in_game: bool,
    ) {
        if !panel.gifts_enabled() || !in_game {
            self.close_dashboard(panel, audio);
            return;
        }
        if panel.take_dashboard_request() {
            if self.streamer_window.is_none() {
                match Dashboard::open(
                    event_loop,
                    &self.window,
                    renderer,
                    panel.dashboard_profile(),
                ) {
                    Ok(window) => self.streamer_window = Some(Box::new(window)),
                    Err(err) => log::warn!("Could not open Viewer Gifts: {err:#}"),
                }
            }
            if let Some(dashboard) = &self.streamer_window {
                panel.dashboard_opened();
                panel.dashboard_resized(dimensions(&dashboard.window));
                dashboard.window.set_minimized(false);
                dashboard.window.focus_window();
                dashboard.window.request_redraw();
            }
        }
        if let Some(dashboard) = &mut self.streamer_window {
            dashboard.sync_profile(panel);
            if let Err(err) = dashboard.draw(panel, renderer, matrix) {
                log::warn!("Could not draw Viewer Gifts: {err:#}");
                self.close_dashboard(panel, audio);
            }
        }
    }

    /// Called only for non-game IDs. Never forward a late key, resize or close
    /// from a disposed window to the game.
    pub fn handle_dashboard_event(
        &mut self,
        id: WindowId,
        event: WindowEvent,
        panel: &mut CheatPanelState,
        audio: &mut AppAudioRuntime,
    ) {
        let Some(dashboard) = self
            .streamer_window
            .as_mut()
            .filter(|d| d.window.id() == id)
        else {
            return;
        };
        if !panel.gifts_enabled() {
            self.close_dashboard(panel, audio);
            return;
        }
        let size = dimensions(&dashboard.window);
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                self.close_dashboard(panel, audio)
            }
            WindowEvent::Focused(active) => {
                dashboard.modifiers = ModifiersState::empty();
                self.dashboard_focus(panel, audio, active);
            }
            WindowEvent::RedrawRequested => dashboard.revision = None,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                dashboard.revision = None;
                panel.dashboard_resized(size);
                panel.dashboard_pointer(size, dashboard.cursor.0, dashboard.cursor.1);
                dashboard.sync_ime(panel);
            }
            WindowEvent::Occluded(occluded) => {
                dashboard.occluded = occluded;
                dashboard.revision = None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                dashboard.cursor = (position.x as f32, position.y as f32);
                panel.dashboard_pointer(size, dashboard.cursor.0, dashboard.cursor.1);
            }
            WindowEvent::CursorLeft { .. } => {
                dashboard.cursor = (-1., -1.);
                panel.dashboard_pointer(size, -1., -1.);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: button,
                ..
            } => {
                panel.dashboard_pointer(size, dashboard.cursor.0, dashboard.cursor.1);
                panel.dashboard_click(button.is_pressed());
                dashboard.sync_ime(panel);
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                panel.dashboard_scroll(lines);
                panel.dashboard_pointer(size, dashboard.cursor.0, dashboard.cursor.1);
            }
            WindowEvent::ModifiersChanged(modifiers) => dashboard.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state.is_pressed() => {
                let mods = dashboard.modifiers;
                if panel.dashboard_shortcut(mods, event.physical_key, event.repeat) {
                    return;
                }
                let text = if mods.control_key() || mods.super_key() {
                    None
                } else {
                    event.text.as_deref()
                };
                if panel.dashboard_key(&event.logical_key, text) {
                    self.close_dashboard(panel, audio);
                } else {
                    dashboard.sync_ime(panel);
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => panel.dashboard_text(&text),
            _ => {}
        }
    }
}
