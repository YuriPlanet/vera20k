//! Final-window Performance Stats panel, hidden at every launch until
//! Ctrl+Alt+F or the Options page's Performance Stats box shows it.
//!
//! The panel reads like the game's message line: rows of text on black
//! boxes, at the top left of the battlefield at the match zoom, or of the
//! window elsewhere. While it shows, the match's message list starts below
//! it. Its rows are in [`panel`]: rates and units, the
//! engine areas that took the most of the last second, the load on each core
//! and the GPU's share of each frame ([`crate::render::gpu_timer`], which
//! times the GPU only while the panel shows). The rows are localized text
//! ([`crate::i18n`]), so they draw with the process font, which draws
//! GAME.FNT's style without GAME.FNT until it loads ([`BitFont::without_fnt`]).
//! The panel is independent of tactical cameras,
//! optional dev overlays, and shell/offscreen composition. It is a
//! [`vera20k_gui::Gui`] tree ([`view`]).

mod panel;
mod view;

use crate::util::time::{Duration, Instant};
use std::cell::RefCell;

use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, InstanceBufferPool};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::Material;

use super::state::FrameTimer;
pub use panel::MatchSample;
use panel::{DOT, GREEN, HOT, PanelStats, Part, TRACK, WARM};
use view::PanelView;

/// The gap between the panel and the battlefield's or window's top and left
/// edges, and below it to the match's messages, in font pixels.
pub const EDGE: f32 = 4.0;
/// A core bar, in font pixels: its width, the gap to the next, its height and
/// its drop below the row's text top.
const BAR_WIDTH: f32 = 6.0;
const BAR_GAP: f32 = 2.0;
const BAR_HEIGHT: f32 = 12.0;
const BAR_DROP: f32 = 2.0;
const ELLIPSIS: &str = "...";
const POOL_KEY: &str = "window_fps";

pub struct PerformanceOverlay {
    visible: bool,
    /// The frame owner keeps the GPU timer running while it probes the first
    /// match frames of a GPU that draws from the system's memory
    /// (`presentation::render::FramePassLog`), panel or no panel.
    startup_probe: bool,
    /// Whether the panel also draws its Threads and Ticks rows.
    thread_rows: bool,
    /// One white texel, tinted into the row boxes and the core bars.
    white: BatchTexture,
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    /// Stepped through `&self` because the frame's last pass, the loading
    /// draws and the startup splash lend it beside the other renderer parts
    /// they read (`&PerformanceOverlay`). Main thread only.
    frame: RefCell<OverlayFrame>,
}

struct OverlayFrame {
    timer: FrameTimer,
    pool: InstanceBufferPool,
    view: PanelView,
    size: [u32; 2],
    /// The panel's depth attachment, made when it first shows (`draw`).
    depth: Option<wgpu::TextureView>,
    logged_first_frame: bool,
    simulation_rate: SimulationRate,
    stats: PanelStats,
    /// In a match, how far down the battlefield the panel reaches: see
    /// [`PerformanceOverlay::message_top`]. 0 elsewhere.
    message_top: i32,
    /// Bottom of the shown panel in window pixels; 0.0 while hidden.
    window_bottom: f32,
}

/// The Logic frames per second on the panel's Sim row, counted over
/// half-second windows of presented frames, so draws between two game frames
/// do not count.
#[derive(Default)]
struct SimulationRate {
    /// `None` outside a match, which hides the row.
    tps: Option<f32>,
    last_frame: Option<u32>,
    window_start_ms: u32,
    window_frames: u32,
}

impl SimulationRate {
    fn observe(&mut self, frame: u32, now_ms: u32, held: bool) {
        let mut tps = self.tps.unwrap_or(0.0);
        if self.last_frame != Some(frame) {
            match self.last_frame.map(|last| frame.wrapping_sub(last)) {
                Some(delta) if delta <= 300 => {
                    self.window_frames = self.window_frames.saturating_add(delta);
                }
                // A new match, or a jump no window could have held.
                _ => {
                    self.window_start_ms = now_ms;
                    self.window_frames = 0;
                    tps = 0.0;
                }
            }
            self.last_frame = Some(frame);
        }
        let elapsed = now_ms.wrapping_sub(self.window_start_ms);
        if held {
            self.window_start_ms = now_ms;
            self.window_frames = 0;
            tps = 0.0;
        } else if elapsed >= 500 {
            tps = self.window_frames as f32 * 1000.0 / elapsed as f32;
            self.window_start_ms = now_ms;
            self.window_frames = 0;
        }
        self.tps = Some(tps);
    }
}

/// Where the panel draws, in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelPlacement {
    /// The left edge of every row's box.
    pub left: f32,
    /// The top edge of the first row's box.
    pub top: f32,
    /// Window pixels per font pixel: the match zoom, as the game's messages.
    pub scale: f32,
    /// The widest a row may draw; a longer row loses its end.
    pub max_width: f32,
}

impl PanelPlacement {
    /// `EDGE` in from the top left of an area `width` wide at (`left`,
    /// `top`), at `scale` window pixels per font pixel.
    pub fn top_left(left: f32, top: f32, width: f32, scale: f32) -> Self {
        Self {
            left: left + EDGE * scale,
            top: top + EDGE * scale,
            scale,
            max_width: (width - 2.0 * (EDGE + 1.0) * scale).max(0.0),
        }
    }

    /// The battlefield's top rows, in frame pixels, that a match panel ending
    /// at window y `bottom` takes, with an `EDGE` gap below it. A frame pixel
    /// is one font pixel at the match zoom.
    pub fn battlefield_rows(self, bottom: f32) -> i32 {
        ((bottom - self.top) / self.scale + 2.0 * EDGE).ceil() as i32
    }
}

/// A match the panel reads its unit count, Most CPU areas and tick counts
/// from.
pub struct MatchPanel {
    pub placement: PanelPlacement,
    pub sample: Option<MatchSample>,
}

impl PerformanceOverlay {
    pub fn new(gpu: &GpuContext, batch: &BatchRenderer) -> Self {
        let (camera_buffer, camera_group) = batch.create_ui_camera(gpu.device());
        Self {
            visible: false,
            startup_probe: false,
            thread_rows: false,
            white: batch.create_texture(gpu, &[255; 4], 1, 1),
            camera_buffer,
            camera_group,
            frame: RefCell::new(OverlayFrame {
                timer: FrameTimer::new(),
                pool: InstanceBufferPool::new(),
                view: PanelView::new(),
                size: [gpu.config().width, gpu.config().height],
                depth: None,
                logged_first_frame: false,
                simulation_rate: SimulationRate::default(),
                stats: PanelStats::default(),
                message_top: 0,
                window_bottom: 0.0,
            }),
        }
    }

    /// Count a presented frame's Logic frames. `held` zeroes the rate.
    pub fn observe_simulation_frame(&self, binary_frame: u32, now_ms: u32, held: bool) {
        self.frame
            .borrow_mut()
            .simulation_rate
            .observe(binary_frame, now_ms, held);
    }

    /// Forget the rate: a match ended or a new one is loading.
    pub fn clear_simulation_rate(&self) {
        self.frame.borrow_mut().simulation_rate = SimulationRate::default();
    }

    /// One finished in-game render's phase spans, for the Most CPU row.
    pub fn record_render_phases(&self, phases: crate::app::diagnostics::state::RenderPhases) {
        if self.visible {
            self.frame.borrow_mut().stats.record_render(phases);
        }
    }

    /// Keep the GPU timer running for the frame owner's startup probe.
    pub fn set_startup_probe(&mut self, on: bool) {
        self.startup_probe = on;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Whether the shown panel has new figures for the next draw.
    pub fn readings_due(&self, now: Instant) -> bool {
        self.visible && self.frame.borrow_mut().stats.due(now)
    }

    /// The Options page's Performance Stats box.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Ctrl+Alt+F: show or hide the panel; returns whether it is now shown.
    pub fn toggle(&mut self) -> bool {
        self.visible = !self.visible;
        self.visible
    }

    /// Ctrl+Alt+G: show or hide the panel's Threads and Ticks rows; returns
    /// whether they are now shown. They draw with the panel, and like it
    /// start hidden at every launch.
    pub fn toggle_thread_rows(&mut self) -> bool {
        self.thread_rows = !self.thread_rows;
        self.thread_rows
    }

    /// Where the match's message list starts, in frame pixels from the
    /// battlefield's top: below the shown panel, from its last drawn frame,
    /// and 0 while it is hidden.
    pub fn message_top(&self) -> i32 {
        if !self.visible {
            return 0;
        }
        self.frame.borrow_mut().message_top
    }

    /// Bottom of the shown panel in window pixels (0.0 while hidden).
    pub fn window_bottom(&self) -> f32 {
        if !self.visible {
            return 0.0;
        }
        self.frame.borrow().window_bottom
    }

    /// Whether [`encode_at`](Self::encode_at) at `now` will close the current
    /// sampling window and consume a [`MatchSample`]. Callers can skip
    /// collecting per-match counters and CPU time when this returns `false`.
    pub fn sample_due(&self, now: Instant) -> bool {
        self.visible && self.frame.borrow().stats.due(now)
    }

    /// Call exactly once after all content has reached the acquired window
    /// surface, including synchronous loading repaints, before submission.
    /// `font` is the process font; `in_match` places the panel over a
    /// match's battlefield; `simulation_cpu` is the simulation thread's CPU
    /// time as its host last heard it (`SimHost::simulation_thread_cpu`),
    /// zero before the host exists. The dedicated camera avoids rewriting
    /// uniforms used by earlier passes.
    pub fn encode(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        font: &BitFont,
        in_match: Option<MatchPanel>,
        simulation_cpu: Duration,
    ) {
        self.encode_at(
            gpu,
            batch,
            encoder,
            destination,
            font,
            in_match,
            simulation_cpu,
            Instant::now(),
        );
    }

    /// Like [`encode`](Self::encode), using a caller-captured `now` paired with
    /// [`sample_due`](Self::sample_due) so window closure and sample collection
    /// share the exact same timestamp.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_at(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        font: &BitFont,
        in_match: Option<MatchPanel>,
        simulation_cpu: Duration,
        now: Instant,
    ) {
        let mut frame = self.frame.borrow_mut();
        // Keep measuring while hidden, so the first shown frame has a rate.
        frame.timer.sample(now);
        gpu.timer()
            .set_active(self.visible || self.startup_probe || cfg!(feature = "perf"));
        if !self.visible {
            frame.stats = PanelStats::default();
            frame.message_top = 0;
            frame.window_bottom = 0.0;
            return;
        }
        let size = [destination.width(), destination.height()];
        let over_battlefield = in_match.is_some();
        let (placement, sample) = match in_match {
            Some(panel) => (panel.placement, panel.sample),
            // Loading and menu screens: the window's own pixels, at the same
            // shell scale a match's battlefield uses, moved off the screen's
            // rounded corner and cutout.
            None => {
                #[cfg(target_os = "android")]
                let (dx, dy) = {
                    let insets = crate::util::display_insets::get();
                    (insets.left as f32, insets.top as f32)
                };
                #[cfg(not(target_os = "android"))]
                let (dx, dy) = (0.0, 0.0);
                let scale =
                    crate::ui::shell::geom::shell_scale_for_window(size[0] as i32, size[1] as i32)
                        .factor();
                (
                    PanelPlacement::top_left(dx, dy, size[0] as f32, scale),
                    None,
                )
            }
        };
        if frame.stats.due(now) {
            let frame_ms = frame.timer.frame_ms_mean();
            let tps = frame.simulation_rate.tps;
            let gpu_ms = gpu.timer().take_frame_ms();
            frame
                .stats
                .close_window(now, frame_ms, tps, sample, simulation_cpu, gpu_ms);
        }
        let frame = &mut *frame;
        let mut rows = panel::rows(&frame.stats.shown, self.thread_rows);
        let bottom = layout_rows(font, &mut rows, placement, &mut frame.view);
        frame.window_bottom = bottom;
        frame.message_top = if over_battlefield {
            placement.battlefield_rows(bottom)
        } else {
            0
        };
        frame.view.paint(font);
        if !frame.logged_first_frame {
            log::info!(
                "Performance panel: final window surface {}x{}, {} quads",
                size[0],
                size[1],
                frame.view.painted().instances().len()
            );
            frame.logged_first_frame = true;
        }
        self.draw(gpu, batch, encoder, destination, frame, font);
    }

    /// Upload the painted panel and draw its runs in order over the window
    /// surface.
    fn draw(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        frame: &mut OverlayFrame,
        font: &BitFont,
    ) {
        let size = [destination.width(), destination.height()];
        if frame.size != size {
            frame.depth = None;
            frame.size = size;
        }
        // The passthrough pipeline carries a depth state, so its pass needs
        // the attachment; a panel nobody shows holds none.
        let depth = frame
            .depth
            .get_or_insert_with(|| gpu.create_depth_texture());
        let camera = CameraUniform {
            screen_size: [size[0] as f32, size[1] as f32],
            camera_pos: [0.0; 2],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        gpu.queue()
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        frame
            .pool
            .upload(gpu, POOL_KEY, frame.view.painted().instances());
        let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Window FPS"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // The passthrough pipeline compares Always and writes no depth, so
        // the runs paint in order: boxes and bars under the text.
        if let Some((buffer, _)) = frame.pool.get(POOL_KEY) {
            for (material, range) in frame.view.painted().runs() {
                let texture = match material {
                    Material::Solid => &self.white,
                    Material::Glyphs => font.atlas(),
                    // The panel has no pictures, nor any shell skin.
                    Material::Pictures
                    | Material::Controls
                    | Material::Side
                    | Material::Column
                    | Material::Icons
                    | Material::PageArt
                    | Material::Popup
                    | Material::Sheet(_) => continue,
                };
                batch.draw_passthrough_range_bound(
                    &mut pass,
                    texture,
                    buffer,
                    &self.camera_group,
                    range.start,
                    range.len() as u32,
                );
            }
        }
    }
}

/// Lay `rows` out down from `placement.top` in reading order into `view`,
/// each on its own black box as the game's message line draws text,
/// left-aligned at `placement.left`, and return the last box's bottom edge. A
/// row too wide narrows as long translations do in VERA's boxes, and
/// [`fit_row`] shortens it only past the tightest squeeze.
fn layout_rows(
    font: &BitFont,
    rows: &mut [Vec<Part>],
    placement: PanelPlacement,
    view: &mut PanelView,
) -> f32 {
    let scale = placement.scale;
    let row_height = (font.cell_height() + 2.0) * scale;
    let left = placement.left.round();
    let mut box_top = placement.top.round();
    let max_width = placement.max_width / scale;
    view.begin(scale);
    for row in rows.iter_mut() {
        let fit = font
            .first_fit(|font| row_width(font, row) <= max_width)
            .unwrap_or_else(|tightest| tightest);
        font.fitted(fit, |font| {
            fit_row(font, row, max_width);
            let width = row_width(font, row) * scale + 2.0 * scale;
            view.solid([left, box_top], [width, row_height], [0; 3]);
            let text_top = box_top + scale;
            let mut x = left + scale;
            for part in row.iter() {
                match part {
                    Part::Text(text, rgb) => {
                        let width = font.text_width(text) as f32 * scale;
                        let size = [width, font.cell_height() * scale];
                        view.text([x, text_top], size, text, *rgb, fit);
                        x += width;
                    }
                    Part::Bars(loads) => {
                        let bar_top = text_top + BAR_DROP * scale;
                        for (index, &load) in loads.iter().enumerate() {
                            let bar_x = x + index as f32 * (BAR_WIDTH + BAR_GAP) * scale;
                            let size = [BAR_WIDTH * scale, BAR_HEIGHT * scale];
                            view.solid([bar_x, bar_top], size, TRACK);
                            let filled = (BAR_HEIGHT * load.clamp(0.0, 100.0) / 100.0)
                                .round()
                                .max(1.0);
                            let color = if load >= 90.0 {
                                HOT
                            } else if load >= 75.0 {
                                WARM
                            } else {
                                GREEN
                            };
                            view.solid(
                                [bar_x, bar_top + (BAR_HEIGHT - filled) * scale],
                                [size[0], filled * scale],
                                color,
                            );
                        }
                        x += bars_width(loads.len()) * scale;
                    }
                }
            }
        });
        box_top += row_height;
    }
    box_top
}

/// A row's width in font pixels.
fn row_width(font: &BitFont, row: &[Part]) -> f32 {
    row.iter()
        .map(|part| match part {
            Part::Text(text, _) => font.text_width(text) as f32,
            Part::Bars(loads) => bars_width(loads.len()),
        })
        .sum()
}

/// `count` core bars side by side, in font pixels.
fn bars_width(count: usize) -> f32 {
    (count as f32 * (BAR_WIDTH + BAR_GAP) - BAR_GAP).max(0.0)
}

/// Cut the end of a row wider than `max_width` font pixels: its last text
/// drops whole entries from its end, the least costly areas on the Most CPU
/// row, and only then loses characters behind an ellipsis.
fn fit_row(font: &BitFont, row: &mut [Part], max_width: f32) {
    let width = row_width(font, row);
    if width <= max_width {
        return;
    }
    let Some(Part::Text(text, _)) = row.last_mut() else {
        return;
    };
    let others = width - font.text_width(text) as f32;
    while others + font.text_width(text) as f32 > max_width {
        let Some(entry) = text.rfind(DOT) else {
            break;
        };
        text.truncate(entry);
    }
    if others + font.text_width(text) as f32 <= max_width {
        return;
    }
    crate::render::text_audit::cut_off(text, max_width as u32);
    *text = font.truncate_with_ellipsis(text, (max_width - others).max(0.0) as u32, ELLIPSIS);
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::render::batch::SpriteInstance;

    /// Lay out and paint as `encode` does: the bottom, and the solid quads.
    fn painted(
        font: &BitFont,
        rows: &mut [Vec<Part>],
        placement: PanelPlacement,
    ) -> (f32, Vec<SpriteInstance>) {
        let mut view = PanelView::new();
        let bottom = layout_rows(font, rows, placement, &mut view);
        let paint = view.paint(font);
        let (material, solids) = paint.runs()[0].clone();
        assert_eq!(material, Material::Solid);
        let solids = solids.start as usize..solids.end as usize;
        (bottom, paint.instances()[solids].to_vec())
    }

    #[test]
    fn simulation_rate_counts_logic_frames_not_draws() {
        let mut rate = SimulationRate::default();
        rate.observe(10, 100, false);
        for now in 101..500 {
            rate.observe(10, now, false);
        }
        rate.observe(11, 600, false);
        assert_eq!(rate.tps, Some(2.0)); // One Logic frame / 500 ms.
        rate.observe(11, 601, true);
        assert_eq!(rate.tps, Some(0.0));
    }

    #[test]
    fn a_row_too_wide_for_the_battlefield_loses_the_end_of_its_last_text() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(u16::from(b'a'), 4), (u16::from(b'.'), 1)],
            3,
        );
        let mut row = vec![
            Part::Text("aa".to_owned(), GREEN),
            Part::Bars(vec![50.0]),
            Part::Text("aaaaaaaa".to_owned(), WARM),
        ];
        let fits = row_width(&font, &row) - 9.0;
        fit_row(&font, &mut row, fits);
        assert!(row_width(&font, &row) <= fits);
        let Part::Text(text, _) = &row[2] else {
            panic!("the last part stays text");
        };
        assert!(text.ends_with(ELLIPSIS) && text.len() < "aaaaaaaa...".len());
    }

    #[test]
    fn a_row_too_wide_drops_whole_entries_before_cutting_a_word() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(u16::from(b'a'), 4), (0xB7, 2), (u16::from(b'.'), 1)],
            3,
        );
        let two = format!("aa{DOT}aaaa");
        let mut row = vec![Part::Text(format!("{two}{DOT}aaaaaa"), GREEN)];
        fit_row(&font, &mut row, font.text_width(&two) as f32 + 1.0);
        assert_eq!(row[0], Part::Text(two, GREEN));
    }

    #[test]
    fn a_row_a_little_too_wide_narrows_instead_of_losing_its_end() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let text = "Most CPU:  Objects 38%";
        let natural = font.text_width(text) as f32;
        let mut rows = vec![vec![Part::Text(text.to_owned(), GREEN)]];
        let placement = PanelPlacement {
            left: 0.0,
            top: 0.0,
            scale: 1.0,
            max_width: natural * 0.9,
        };
        let (_, boxes) = painted(&font, &mut rows, placement);
        assert_eq!(rows[0][0], Part::Text(text.to_owned(), GREEN));
        // The box holds the narrowed text and its 1-pixel margins.
        assert!(
            boxes[0].size[0] <= natural * 0.9 + 2.0,
            "{}",
            boxes[0].size[0]
        );
    }

    #[test]
    fn rows_hang_from_the_top_left_corner_above_the_messages() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'a'), 4)], 3);
        let mut rows = vec![
            vec![Part::Text("aa".to_owned(), GREEN)],
            vec![Part::Text("aaaa".to_owned(), GREEN)],
        ];
        // A 400-pixel battlefield at (100, 50), zoomed 2x.
        let placement = PanelPlacement::top_left(100.0, 50.0, 400.0, 2.0);
        let (bottom, boxes) = painted(&font, &mut rows, placement);
        // EDGE font pixels in from the top and left, the first row on top.
        let row_height = (font.cell_height() + 2.0) * 2.0;
        for (index, quad) in boxes.iter().enumerate() {
            assert_eq!(quad.position, [108.0, 58.0 + index as f32 * row_height]);
        }
        assert!(boxes[0].size[0] < boxes[1].size[0]);
        assert_eq!(bottom, 58.0 + 2.0 * row_height);
        // The message list starts an EDGE below the last row.
        let message_top = 50.0 + placement.battlefield_rows(bottom) as f32 * 2.0;
        assert_eq!(message_top, bottom + EDGE * 2.0);
    }
}
