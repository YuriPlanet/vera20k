//! Camera positioning — keyboard scroll, mouse edge scroll, zoom, and clamping.
//!
//! Split from `match_runtime::sim_tick` to separate camera control from sim advancement.
//!
//! ## Coordinate frames
//! Three frames meet in this file and mixing them is the classic bug here:
//! * **World pixels** — what `terrain::iso_to_screen` / `absolute_leptons_to_screen`
//!   produce. `camera_x`/`camera_y` live in this frame and name the world point
//!   drawn at window pixel `(0, 0)`. Within world pixels there are two anchors
//!   that differ by half a tile: `iso_to_screen` gives a cell's *tile* corner,
//!   while an entity standing on that cell is drawn on the cell's diamond
//!   centre. `cell_centre_world_point` gives the centre at the base level.
//!   A bookmark also accounts for the height of the slope at that point.
//! * **Window pixels** — `render_width()` × `render_height()`, cursor position,
//!   sidebar width. The batch shader maps `screen = (world - camera) * zoom`, so
//!   converting a window-pixel extent into world pixels is a divide by `zoom`.
//! * **Tactical-viewport pixels** — window pixels minus the sidebar column on the
//!   right. gamemd anchors the camera on the centre of *this* rect, not the
//!   window's, and its scroll clamp carries the same `viewport/2` terms.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::types::ScrollDir;
use crate::map::terrain;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarChromeLayoutSpec;
use crate::util::time::Instant;

/// Read-only view of match, layout, and options state needed by camera
/// queries, scrolling, and clamping (`Layer::Input`).
#[derive(Clone, Copy)]
pub struct CameraWorld<'a> {
    pub sim_runtime: &'a SimHost,
    pub sidebar_layout_spec: &'a SidebarChromeLayoutSpec,
    /// Fallback world rectangle `(origin_x, origin_y, world_width, world_height)`
    /// from the loaded terrain grid (`None` when no terrain grid is installed).
    pub terrain_rect: Option<(f32, f32, f32, f32)>,
    pub scroll_rate: u32,
    pub is_replay: bool,
    pub panel_dragged: bool,
}

/// Arrow-key scroll distance in world pixels per scroll step.
///
/// gamemd's main tick reads one flat constant for every arrow key. This path has
/// no coast ramp and no `ScrollRate` term — that machinery belongs to mouse edge
/// scrolling alone — and holding two arrows moves the full distance on both axes
/// because each key issues its own scroll.
const KEY_SCROLL_DISTANCE: f32 = 21.0;

/// Shift scales the arrow-scroll distance by 2.5 and the product goes through
/// the same truncating float-to-long as the rest of the scroll math, so the
/// boosted step is 52 px rather than 52.5.
const KEY_SCROLL_SHIFT_MULTIPLIER: f32 = 2.5;

/// Ctrl replaces the distance with the map's longer side in cells, shifted left
/// by the lepton-per-cell shift. That overshoots every stock map, so the clamp
/// catches it and the view lands on the map border in a single frame.
const KEY_SCROLL_CTRL_CELL_SHIFT: u32 = 8;

/// Camera-owned requests and the retained cinematic focus transaction.
/// Native Scroll_Map (0x4A9840 -> 0x6D8530) accumulates a requested view;
/// keyboard input at the end of Main_Tick survives until the next mouse poll
/// and Tactical__AI commit. This is a request, not a second camera position.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PendingCameraScroll {
    world_pixels: (f32, f32),
    focus: CameraFocus,
    last_ai_frame: u32,
}

impl Default for PendingCameraScroll {
    fn default() -> Self {
        // TacticalCtor6D1C20 initializes +A8 to -1, allowing frame0's AI.
        Self {
            world_pixels: (0.0, 0.0),
            focus: CameraFocus::default(),
            last_ai_frame: u32::MAX,
        }
    }
}

/// Save the committed tactical center, excluding outstanding scroll requests.
/// This is the inverse of the same viewport conversion every camera move uses.
pub fn saved_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> crate::sim::snapshot::SavedTacticalView {
    let (width, height) =
        tactical_centring_size(platform, renderer, screen, sidebar_layout_spec, settings);
    let center = tactical_camera_center(
        (input.camera_x(), input.camera_y()),
        width as f32,
        height as f32,
        input.zoom_level(),
    );
    input
        .pending_camera_scroll()
        .saved_view(center, input.zoom_level())
}

pub fn validate_saved_tactical_view(
    saved: &crate::sim::snapshot::SavedTacticalView,
) -> Result<(), String> {
    if saved
        .view_center_world_pixels
        .iter()
        .any(|value| !value.is_finite())
        || !saved.zoom.is_finite()
        // Any positive zoom the camera ever held (replays and the HD capture
        // zoom reached 0.25); the restore clamps it into the wheel's range.
        || !(saved.zoom > 0.0 && saved.zoom <= MAX_ZOOM)
    {
        return Err("nonfinite view or unsupported zoom".to_owned());
    }
    if saved.focus_rate_bits != 0 && !CameraFocus::RATE_BITS.contains(&saved.focus_rate_bits) {
        return Err("unknown focus rate".to_owned());
    }
    let progress = f32::from_bits(saved.focus_progress_bits);
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err("focus progress outside zero through one".to_owned());
    }
    Ok(())
}

/// TacticalLoad6DBD20 restores the committed center, preserves focus/stamp,
/// resets requested to current, clamps against the restored map and
/// recomputes the current viewport (6D8B30). The caller installs the new map
/// geometry first. A headless envelope has no local view and clears outgoing
/// cinematic work. Executed controls: fast_scroll.json/camera_save_load.
pub fn restore_tactical_view(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    saved: Option<crate::sim::snapshot::SavedTacticalView>,
) {
    // A loaded game gets a new Z buffer (`Set_View_Dimensions` from
    // `Load_Game_Content_From_Stream`), so the Z seed starts over.
    renderer.native_z_seed.reset();
    *input.pending_camera_scroll_mut() = PendingCameraScroll::default();
    let Some(saved) = saved else {
        return;
    };
    let viewport = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let floor = minimum_zoom(platform, input, world, settings, sw, sh);
    restore_camera_input(input, &saved, viewport, player_zooms(settings), floor);
    let point = clamp_camera_point_for_state(
        platform,
        input,
        world,
        settings,
        (input.camera_x(), input.camera_y()),
        sw,
        sh,
    );
    input.set_camera_position(point.0, point.1);
}

/// Keep the saved view distance while any available zoom control is enabled.
pub fn player_zooms(settings: &RetailOptionsProfile) -> bool {
    settings.mouse_wheel_zoom() || (cfg!(target_os = "android") && settings.pinch_zoom())
}

/// Restore the local camera transaction before the map-specific clamp. The
/// player's wheel preference can replace saved zoom, but never the saved
/// center or cinematic focus. Options' whole-frame Zoom is independent.
fn restore_camera_input(
    input: &mut crate::app::input::state::MatchInputState,
    saved: &crate::sim::snapshot::SavedTacticalView,
    viewport: (u32, u32),
    mouse_wheel_zoom: bool,
    minimum: f32,
) {
    let zoom = if mouse_wheel_zoom {
        saved.zoom.clamp(minimum, MAX_ZOOM)
    } else {
        1.0
    };
    input.set_zoom_immediate(zoom);
    let point = tactical_camera_top_left(
        (
            saved.view_center_world_pixels[0],
            saved.view_center_world_pixels[1],
        ),
        viewport.0 as f32,
        viewport.1 as f32,
        zoom,
    );
    input.set_camera_position(point.0, point.1);
    input.pending_camera_scroll_mut().restore_saved_view(saved);
}

impl PendingCameraScroll {
    fn saved_view(&self, center: (f32, f32), zoom: f32) -> crate::sim::snapshot::SavedTacticalView {
        crate::sim::snapshot::SavedTacticalView {
            view_center_world_pixels: [center.0, center.1],
            zoom,
            focus_start: self.focus.start,
            focus_target: self.focus.target,
            focus_rate_bits: self.focus.rate_bits,
            focus_progress_bits: self.focus.progress_bits,
            last_ai_frame: self.last_ai_frame,
        }
    }

    fn restore_saved_view(&mut self, saved: &crate::sim::snapshot::SavedTacticalView) {
        // TacticalLoad6DBD20 copies committed view into requested view. The
        // pending pointer/keyboard delta is discarded; trajectory and stamp
        // survive the original raw Load/no-init path.
        self.world_pixels = (0.0, 0.0);
        self.focus = CameraFocus {
            start: saved.focus_start,
            target: saved.focus_target,
            rate_bits: saved.focus_rate_bits,
            progress_bits: saved.focus_progress_bits,
        };
        self.last_ai_frame = saved.last_ai_frame;
    }
}

pub fn reset_camera_for_new_scenario(input: &mut MatchInputState) {
    *input.pending_camera_scroll_mut() = PendingCameraScroll::default();
}

/// Tactical+C8..DC. Start and target are native absolute tactical pixels,
/// distinct from VERA's viewport top-left. They are trajectory endpoints, not
/// a second committed view. Original FocusOn6D2420 copies the current view;
/// TacticalAI6D2540 owns progress, interpolation and completion cleanup.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct CameraFocus {
    start: [i32; 2],
    target: [i32; 2],
    rate_bits: u32,
    progress_bits: u32,
}

/// Logic-frame admission, separate from render frequency and wall-clock coast.
#[derive(Clone, Copy)]
struct CameraAiFrame {
    frame: u32,
    scenario_started: bool,
    replay_blocked: bool,
}

impl CameraFocus {
    /// Original rates at8428EC, captured through FocusOn, not fitted to video.
    /// These are the five admitted velocities. An out-of-range native read is
    /// not a deterministic malformed-map contract and is rejected by Rust.
    const RATE_BITS: [u32; 5] = [
        0x3ac4_9ba6,
        0x3b44_9ba6,
        0x3bf5_c28f,
        0x3cf5_c28f,
        0x3d75_c28f,
    ];

    fn advance(&mut self) -> [i32; 2] {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering};
        let load = |bits| X87Chop53::load_f32(NativeF32Bits::from_bits(bits)).unwrap();
        let one = X87Chop53::load_f64(NativeF64Bits::ONE).unwrap();
        //6D25B5..25DE stores the float, but compares the unstored sum against1.
        let sum = X87Chop53::add(load(self.progress_bits), load(self.rate_bits));
        self.progress_bits = if X87Chop53::compare(sum, one) == X87Ordering::Greater {
            NativeF32Bits::ONE.bits()
        } else {
            X87Chop53::store_f32(sum).unwrap().bits()
        };
        let progress = load(self.progress_bits);
        let remaining = X87Chop53::sub(one, progress);
        //75F5C0 evaluates target*t + start*(1-t), then ftol, separately per
        //axis. Rewriting it as start+(target-start)*t changes native rounding.
        let center = std::array::from_fn(|axis| {
            X87Chop53::ftol_i32_low_masked(X87Chop53::add(
                X87Chop53::mul(X87Chop53::load_i32(self.target[axis]), progress),
                X87Chop53::mul(X87Chop53::load_i32(self.start[axis]), remaining),
            ))
        });
        if self.progress_bits == NativeF32Bits::ONE.bits() {
            *self = Self::default();
        }
        center
    }
}

impl PendingCameraScroll {
    fn request(&mut self, movement: (f32, f32)) {
        self.world_pixels.0 += movement.0;
        self.world_pixels.1 += movement.1;
    }

    fn is_idle(&self) -> bool {
        self.world_pixels == (0.0, 0.0) && !self.focus_running()
    }

    /// A cinematic pan owns the view; each game frame replaces it.
    fn focus_running(&self) -> bool {
        self.focus.target != [0, 0] && self.focus.rate_bits != 0
    }

    /// Mouse693060 rejects tactical text while Tactical+D8's focus rate is
    /// ordered nonzero. Pending scroll deltas/target coordinates are separate.
    pub fn blocks_tactical_tooltip(&self) -> bool {
        let rate = f32::from_bits(self.focus.rate_bits);
        rate != 0.0 && !rate.is_nan()
    }

    fn clear(&mut self) {
        self.world_pixels = (0.0, 0.0);
    }

    /// Consume all requests in one clamp, as Tactical__AI does at 0x6D26F9.
    /// Keeping this transaction together prevents opposing mouse/key requests
    /// at a boundary from losing their outward component to an earlier clamp.
    fn commit(
        &mut self,
        current: (f32, f32),
        mouse: (f32, f32),
        clamp: impl FnOnce((f32, f32)) -> (f32, f32),
    ) -> (f32, f32) {
        let requests = std::mem::take(&mut self.world_pixels);
        if (requests.0 + mouse.0, requests.1 + mouse.1) == (0.0, 0.0) {
            //6D26F9 skips the clamp when requested and committed views match.
            // Idle requests leave the committed view untouched.
            return current;
        }
        clamp((
            current.0 + requests.0 + mouse.0,
            current.1 + requests.1 + mouse.1,
        ))
    }

    /// One port of FocusOn6D2420. Projection and its height adjustment share
    /// the existing lepton owner; the target is clamped only during AI.
    /// Native controls: tools/input_oracle/fast_scroll.json focus_sequences.
    fn focus_on(
        &mut self,
        current: (f32, f32),
        coord: [i32; 3],
        velocity: i32,
        viewport: (f32, f32),
        zoom: f32,
    ) -> bool {
        let Some(rate_bits) = usize::try_from(velocity)
            .ok()
            .and_then(|index| CameraFocus::RATE_BITS.get(index).copied())
        else {
            return false;
        };
        let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
        let target = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        self.focus = CameraFocus {
            start: [
                (current.0 + viewport.0 / (2.0 * zoom) - bias.0) as i32,
                (current.1 + viewport.1 / (2.0 * zoom) - bias.1) as i32,
            ],
            target: [(target.0 - bias.0) as i32, (target.1 - bias.1) as i32],
            rate_bits,
            progress_bits: 0,
        };
        true
    }

    /// Original TacticalAI6D2540 focus/request ordering. Repeated visits in
    /// frame N can commit fresh input but cannot advance cinematic progress.
    /// A focus visit replaces the pending request, even at its final frame.
    fn advance_ai(
        &mut self,
        current: (f32, f32),
        mouse: (f32, f32),
        admission: CameraAiFrame,
        viewport: (f32, f32),
        zoom: f32,
        clamp: impl FnOnce((f32, f32)) -> (f32, f32),
    ) -> (f32, f32) {
        self.request(mouse);
        if admission.replay_blocked {
            return current;
        }
        let focus_active = admission.scenario_started && self.focus_running();
        let advance_focus = self.last_ai_frame != admission.frame && focus_active;
        self.last_ai_frame = admission.frame;
        if advance_focus {
            let center = self.focus.advance();
            self.clear();
            let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
            clamp(tactical_camera_top_left(
                (center[0] as f32 + bias.0, center[1] as f32 + bias.1),
                viewport.0,
                viewport.1,
                zoom,
            ))
        } else {
            self.commit(current, (0.0, 0.0), clamp)
        }
    }
}

/// Queue a Horizon two-finger drag in the existing camera transaction when the
/// gesture began over the battlefield (ignoring the sidebar and black bars,
/// matching Android's `pinch_starts_on_battlefield`).
#[cfg(target_os = "horizon")]
pub fn apply_horizon_touch_pan(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
    blocked: bool,
    origin: (f64, f64),
    window_delta: (f32, f32),
) -> bool {
    if blocked
        || scroll_input_locked(world)
        || !pinch_starts_on_battlefield(
            renderer.tactical_zoom(screen),
            tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings),
            winit::dpi::PhysicalPosition::new(origin.0, origin.1),
        )
    {
        return false;
    }
    queue_touch_pan(input, renderer.frame_scale(screen), window_delta);
    true
}

/// Queue a Horizon two-finger drag in the existing camera transaction.
///
/// The backend reports window pixels. Convert through the match upscale pass
/// first, then through the logical view zoom, and invert the motion because
/// dragging the terrain right moves the camera left.
#[cfg(any(target_os = "horizon", test))]
pub fn queue_touch_pan(
    input: &mut crate::app::input::state::MatchInputState,
    render_scale: f32,
    window_delta: (f32, f32),
) {
    if !window_delta.0.is_finite() || !window_delta.1.is_finite() {
        return;
    }
    let scale = render_scale * input.zoom_level();
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    input
        .pending_camera_scroll_mut()
        .request((-window_delta.0 / scale, -window_delta.1 / scale));
}

/// An absolute view change replaces the committed and requested view together
/// (SetViewToCoordInstant 0x6D6070, stores 0x6D613F..0x6D6153). Follow,
/// bookmarks, minimap and loading all enter through this owner.
pub fn set_camera_position(
    input: &mut crate::app::input::state::MatchInputState,
    point: (f32, f32),
) {
    input.set_camera_position(point.0, point.1);
    input.pending_camera_scroll_mut().clear();
}

/// Absolute guard for unbounded wheel input, before the loaded map and the
/// tactical viewport set the actual limit in `whole_map_zoom`.
pub const MIN_ZOOM: f32 = 1.0 / 128.0;
/// The closest wheel zoom: a world pixel four frame pixels wide.
pub const MAX_ZOOM: f32 = 4.0;

/// Per-notch wheel zoom factor for `[VERA] WheelZoomStep=` (`1..=20%`).
fn wheel_zoom_step_factor(step_percent: u8) -> f32 {
    let step =
        crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_step(i32::from(step_percent));
    1.0 + f32::from(step) / 100.0
}

/// Critically damped spring frequencies (rad/s) for `[VERA] WheelZoomSmoothness=`
/// levels `1..=10` (`0` is instant / no spring; `6` is the default `17.0` rad/s).
const WHEEL_ZOOM_SMOOTHNESS_OMEGA: [f64; 10] = [
    56.0, // 1: ~69 ms to 90%
    40.0, // 2: ~97 ms to 90%
    31.0, // 3: ~125 ms to 90%
    25.0, // 4: ~156 ms to 90%
    20.5, // 5: ~190 ms to 90%
    17.0, // 6: ~229 ms to 90% (default)
    14.0, // 7: ~278 ms to 90%
    12.0, // 8: ~324 ms to 90%
    10.0, // 9: ~389 ms to 90%
    8.5,  // 10: ~458 ms to 90%
];

fn wheel_zoom_omega(smoothness: u8) -> Option<f64> {
    let level = crate::ui::main_menu_dialogs::options::clamp_wheel_zoom_smoothness(i32::from(
        smoothness,
    ));
    level
        .checked_sub(1)
        .map(|index| WHEEL_ZOOM_SMOOTHNESS_OMEGA[usize::from(index)])
}

/// Zoom floor that keeps the tactical viewport inside the playable map on both
/// axes so zooming out never exposes space outside the map edges. A small map
/// that is already smaller than the viewport at stock distance never forces
/// the player's camera to zoom in above 1.
#[cfg(test)]
fn whole_map_zoom(view: (f32, f32), map: (f32, f32)) -> f32 {
    whole_map_zoom_for((0.0, 0.0), view, map)
}

/// Same as [`whole_map_zoom`], accounting for a non-zero tactical viewport
/// `origin` in frame pixels (such as a left sidebar or top bar). Because the
/// renderer rounds the camera to whole world pixels, reserving 1 world pixel
/// when an axis has a non-zero origin guarantees an integer camera position
/// exists that covers both map edges simultaneously.
fn whole_map_zoom_for(origin: (f32, f32), view: (f32, f32), map: (f32, f32)) -> f32 {
    if ![origin.0, origin.1, view.0, view.1, map.0, map.1]
        .iter()
        .all(|v| v.is_finite())
        || origin.0 < 0.0
        || origin.1 < 0.0
        || view.0 <= 0.0
        || view.1 <= 0.0
        || map.0 <= 0.0
        || map.1 <= 0.0
    {
        return 0.5;
    }
    let axis_cover = |origin_px: f32, view_px: f32, extent: f32| {
        if extent <= view_px {
            return 1.0;
        }
        let usable = if origin_px > 0.0 {
            (extent - 1.0).max(view_px)
        } else {
            extent
        };
        let mut cover = view_px / usable;
        // Guard against f32 division rounding down by 1 ULP, which would make
        // the visible extent slightly wider or taller than the usable area.
        if cover < 1.0 && view_px / cover > usable {
            cover = cover.next_up();
        }
        cover
    };
    let cover = axis_cover(origin.0, view.0, map.0).max(axis_cover(origin.1, view.1, map.1));
    cover.clamp(MIN_ZOOM, 1.0)
}

// ---------------------------------------------------------------------------
// Scroll clock — a deliberate difference from gamemd.
// ---------------------------------------------------------------------------
//
// gamemd moves the view a fixed distance per Main_Tick: mouse scrolling from the
// input poll at 0x55D8AB (-> 0x692F30), arrow keys from 0x55DD42..0x55DD96. The
// map therefore scrolls faster at a faster GameSpeed. VERA keeps every distance
// but takes them on a wall-clock step of its own, so the scroll speed is the same
// at every game speed, offline and online. One step is one radar-timer unit,
// 16 ms: the interval of GameSpeed 1, whose offline scroll speed is the one every
// speed now has. Only movement left the game frame; Main_Tick's poll still writes
// the right-drag latch.
//
// A step is still sampled once per radar-timer unit, with gamemd's distance, but
// its distance is spread over the unit: each pass moves the view by the share of
// the unit that passed since the last pass. A picture then shows the view where
// its own moment puts it, so the scroll looks even at every picture rate, where a
// whole step per unit made one picture in 25 jump two steps at 60 Hz and left
// some pictures of a faster screen with none.

/// The most scroll steps one pass may owe, 128 ms of scrolling: enough to hold
/// the speed through slow frames, while a stall cannot jump the view far.
const MAX_SCROLL_CATCH_UP_STEPS: u32 = 8;

/// One scroll step in microseconds: a radar-timer unit.
const SCROLL_STEP_US: u64 = 1_000 << RADAR_TIMER_MS_SHIFT;

/// The scrolling one pass owes, in scroll steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollSteps {
    /// The pass may not scroll, or no time has passed.
    None,
    /// One whole step sampled now and moved at once: a game frame's own step
    /// under a held view, an exact poll, or a clock's first pass.
    Whole,
    /// Follow owns the view. A watcher can still advance wheel zoom for this frame.
    ZoomOnly,
    /// The time since the last pass, as points on the scroll clock in steps.
    Span { from: f64, to: f64 },
}

impl ScrollSteps {
    /// Steps on the camera clock, including wheel zoom during Follow.
    pub fn owed(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Whole | Self::ZoomOnly => 1.0,
            Self::Span { from, to } => (to - from) as f32,
        }
    }

    /// Each radar-timer unit a span touches, oldest first, with the share of
    /// the unit inside the span.
    fn shares(self) -> impl Iterator<Item = (u32, f32)> {
        let (from, to) = match self {
            Self::Span { from, to } if to > from => (from, to),
            _ => (0.0, 0.0),
        };
        (from.floor() as u64..to.ceil() as u64).map(move |unit| {
            let start = (unit as f64).max(from);
            let end = ((unit + 1) as f64).min(to);
            (unit as u32, (end - start) as f32)
        })
    }
}

/// The whole window pixels of `movement` plus what earlier passes left, the
/// nearest; the rest waits in `carry`. The view then stays on whole window
/// pixels, as whole steps kept it, and loses no distance. A pass that does not
/// scroll drops the rest.
fn whole_window_pixels(carry: &mut (f32, f32), movement: (f32, f32)) -> (f32, f32) {
    if movement == (0.0, 0.0) {
        *carry = (0.0, 0.0);
        return movement;
    }
    let total = (carry.0 + movement.0, carry.1 + movement.1);
    let whole = (total.0.round(), total.1.round());
    *carry = (total.0 - whole.0, total.1 - whole.1);
    whole
}

/// Integrate a physical window velocity on the scroll clock, keeping fractional
/// tactical pixels for the next pass. Return the step in world pixels.
#[cfg(any(target_os = "horizon", all(test, tests_app_input_a_c)))]
fn stick_scroll_step(
    velocity: (f32, f32),
    steps: ScrollSteps,
    render_scale: f32,
    zoom: f32,
    carry: &mut (f32, f32),
) -> (f32, f32) {
    if velocity == (0.0, 0.0) {
        *carry = (0.0, 0.0);
        return (0.0, 0.0);
    }
    if !render_scale.is_finite() || render_scale <= 0.0 || !zoom.is_finite() || zoom <= 0.0 {
        *carry = (0.0, 0.0);
        return (0.0, 0.0);
    }
    let seconds_per_step = SCROLL_STEP_US as f32 / 1_000_000.0;
    let time_per_scale = steps.owed() * seconds_per_step / render_scale;
    let step = whole_window_pixels(
        carry,
        (velocity.0 * time_per_scale, velocity.1 * time_per_scale),
    );
    (step.0 / zoom, step.1 / zoom)
}

// ---------------------------------------------------------------------------
// Edge auto-scroll — gamemd's CoastLevel ramp.
// ---------------------------------------------------------------------------
//
// Verified by live decompilation of the edge-scroll entry point this session.
// The mechanism is: a one-pixel at-edge band around the whole window; a
// nine-zone reference point that turns "which edge am I pushing" into a
// direction; a coast counter that ramps once per 16 ms while the cursor stays
// at the edge and decays at the same cadence once it leaves; and a speed table
// indexed by `8 - coast`, capped by the player's `[Options] ScrollRate`.

/// Raw per-step scroll distances before the rules multiplier, indexed by
/// `8 - CoastLevel`. Read verbatim out of the running image this session.
///
/// Index 0 is unreachable in a stock game: the cap below forces the index to at
/// least `ScrollRate + 1`, and the options slider never reports `ScrollRate` below 0.
const EDGE_SCROLL_SPEED_TABLE: [i32; 9] = [448, 384, 320, 256, 192, 128, 64, 32, 16];

/// Constructor fallback for `[AudioVisual] ScrollMultiplier`.
const DEFAULT_SCROLL_MULTIPLIER: f64 = 0.07;

/// Fraction of the window width that splits the nine-zone direction bands on X.
const EDGE_SCROLL_ZONE_FRACTION_X: f64 = 0.16;
/// Fraction of the window height that splits the nine-zone direction bands on Y.
const EDGE_SCROLL_ZONE_FRACTION_Y: f64 = 0.21;

/// gamemd's radar timer counts `timeGetTime() >> 4`, so one unit is 16 ms.
const RADAR_TIMER_MS_SHIFT: u32 = 4;
/// CoastLevel moves by one step per radar-timer tick, up or down.
const COAST_STEP_TICKS: u32 = 1;

/// Radians to 16-bit direction units. Negative because screen Y grows downward
/// while the direction word increases clockwise from north.
const DIR16_PER_RADIAN: f64 = -(32768.0 / std::f64::consts::PI);

/// Camera step per octant in window pixels, ordered N, NE, E, SE, S, SW, W, NW —
/// the same eight `(dx, dy)` pairs gamemd's scroll routine indexes.
///
/// Diagonals move the full distance on **both** axes; they are not normalised.
const OCTANT_DELTA: [(f32, f32); 8] = [
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
    (-1.0, -1.0),
];

/// Live edge-scroll ramp state. One instance per `AppState`.
#[derive(Debug, Clone)]
pub struct EdgeScrollState {
    /// Wall-clock origin for the radar timer. Edge scroll is driven by the real
    /// cursor, so it is presentation state and never enters the sim.
    epoch: crate::util::time::Instant,
    /// gamemd's CoastLevel: 0 is the slowest creep, higher is faster.
    coast_level: i32,
    /// Last direction octant. Retained so the map keeps coasting in the same
    /// direction while the counter decays after the cursor leaves the edge.
    octant: usize,
    /// Radar-timer stamp of the last coast change. `None` matches gamemd's
    /// zero-delay start, where the very first step is allowed immediately.
    last_coast_change: Option<u32>,
    /// When the last pass settled its scroll steps, in microseconds on the
    /// scroll clock.
    last_scroll_pass: Option<u64>,
    /// The mouse's step for one radar-timer unit, in world pixels: sampled
    /// once, then shared by the passes inside the unit.
    mouse_step: Option<(u32, (f32, f32))>,
    /// Mouse and arrow-key scrolling under one window pixel, waiting for the
    /// next pass ([`whole_window_pixels`]).
    mouse_carry: (f32, f32),
    key_carry: (f32, f32),
    #[cfg(target_os = "horizon")]
    stick_carry: (f32, f32),
    /// Radar-timer stamp of the last pass the mouse or the arrow keys
    /// scrolled in.
    last_scrolled: Option<u32>,
}

impl Default for EdgeScrollState {
    fn default() -> Self {
        Self {
            epoch: crate::util::time::Instant::now(),
            coast_level: 0,
            octant: 0,
            last_coast_change: None,
            last_scroll_pass: None,
            mouse_step: None,
            mouse_carry: (0.0, 0.0),
            key_carry: (0.0, 0.0),
            #[cfg(target_os = "horizon")]
            stick_carry: (0.0, 0.0),
            last_scrolled: None,
        }
    }
}

impl EdgeScrollState {
    /// The scroll clock, in microseconds.
    fn clock_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    /// Current radar-timer reading (16 ms units).
    pub fn radar_timer(&self) -> u32 {
        (self.clock_us() / SCROLL_STEP_US) as u32
    }

    /// Take the scroll steps a pass at `now_us` on the scroll clock owes: the
    /// time since the last pass. Every pass stamps the clock, so time the
    /// camera could not move is never owed. While `view_held`, each game
    /// frame rewrites the view, so a step between frames would draw and then
    /// snap back; only the frame's own step runs, as in gamemd.
    pub fn take_scroll_steps(
        &mut self,
        now_us: u64,
        admitted: bool,
        view_held: bool,
        game_frame: bool,
    ) -> ScrollSteps {
        self.take_scroll_steps_capped(now_us, admitted, view_held, game_frame, MAX_SCROLL_CATCH_UP_STEPS)
    }

    pub fn take_scroll_steps_capped(
        &mut self,
        now_us: u64,
        admitted: bool,
        view_held: bool,
        game_frame: bool,
        max_steps: u32,
    ) -> ScrollSteps {
        let last = self.last_scroll_pass.replace(now_us);
        if !admitted {
            return ScrollSteps::None;
        }
        if view_held {
            return if game_frame {
                ScrollSteps::Whole
            } else {
                ScrollSteps::None
            };
        }
        let Some(last) = last else {
            return ScrollSteps::Whole;
        };
        let to = now_us as f64 / SCROLL_STEP_US as f64;
        let from = (last as f64 / SCROLL_STEP_US as f64).max(to - f64::from(max_steps));
        if to > from {
            ScrollSteps::Span { from, to }
        } else {
            ScrollSteps::None
        }
    }

    /// Note a pass that scrolled, for [`scrolling`].
    fn note_scrolled(&mut self) {
        self.last_scrolled = Some(self.radar_timer());
    }

    fn timer_expired(&self, now: u32) -> bool {
        match self.last_coast_change {
            None => true,
            Some(stamp) => now.wrapping_sub(stamp) >= COAST_STEP_TICKS,
        }
    }

    fn ramp_up(&mut self, now: u32) {
        if self.timer_expired(now) {
            self.last_coast_change = Some(now);
            self.coast_level += 1;
        }
    }

    fn decay(&mut self, now: u32) {
        if self.timer_expired(now) {
            self.last_coast_change = Some(now);
            self.coast_level = (self.coast_level - 1).max(0);
        }
    }

    fn coasting_direction(&self) -> Option<ScrollDir> {
        (self.coast_level > 0).then(|| scroll_dir_from_octant(self.octant))
    }
}

/// Nine-zone reference coordinate for one axis.
///
/// Below `fraction` of the axis the reference is the near edge, above
/// `1 - fraction` it is the far edge, and in between it is the axis midpoint.
/// The midpoint divide is gamemd's `size / 2` truncating toward zero.
fn zone_reference(value: i32, size: i32, fraction: f64) -> i32 {
    let value = value as f64;
    let size_f = size as f64;
    if value < size_f * fraction {
        0
    } else if value <= (1.0 - fraction) * size_f {
        size / 2
    } else {
        size - 1
    }
}

/// Turn an at-edge cursor position into one of eight scroll directions.
///
/// gamemd takes `atan2` from the window centre toward the nine-zone reference
/// point, converts the angle to a 16-bit direction word, rounds that to the
/// 8-bit direction byte, then rounds again to an octant. Only nine reference
/// points exist, so the result is a small fixed table in practice; the angle
/// arithmetic is reproduced rather than tabulated because the zone split
/// depends on the window's aspect ratio.
fn edge_scroll_octant(x: i32, y: i32, view_w: i32, view_h: i32) -> usize {
    let ref_x = zone_reference(x, view_w, EDGE_SCROLL_ZONE_FRACTION_X);
    let ref_y = zone_reference(y, view_h, EDGE_SCROLL_ZONE_FRACTION_Y);
    let centre_x = view_w / 2;
    let centre_y = view_h / 2;

    let angle = f64::from(centre_y - ref_y).atan2(f64::from(ref_x - centre_x));
    // gamemd's float-to-long helper runs with the x87 rounding mode set to
    // chop, so every conversion here truncates toward zero.
    let dir16 = ((angle - std::f64::consts::FRAC_PI_2) * DIR16_PER_RADIAN).trunc() as i32 as u16;
    // 16-bit direction word to direction byte, then byte to octant. Both are the
    // native "add half a step, then shift" rounding, and both wrap to north.
    let dir8 = crate::util::direction_tables::round_facing16_to_8(dir16);
    usize::from(crate::util::direction::direction_from_facing(dir8))
}

fn scroll_dir_from_octant(octant: usize) -> ScrollDir {
    match octant & 7 {
        0 => ScrollDir::N,
        1 => ScrollDir::NE,
        2 => ScrollDir::E,
        3 => ScrollDir::SE,
        4 => ScrollDir::S,
        5 => ScrollDir::SW,
        6 => ScrollDir::W,
        _ => ScrollDir::NW,
    }
}

fn scroll_dir_octant(dir: ScrollDir) -> usize {
    match dir {
        ScrollDir::N => 0,
        ScrollDir::NE => 1,
        ScrollDir::E => 2,
        ScrollDir::SE => 3,
        ScrollDir::S => 4,
        ScrollDir::SW => 5,
        ScrollDir::W => 6,
        ScrollDir::NW => 7,
    }
}

/// Active edge-scroll intent for a cursor position. The trigger is exactly the
/// outermost integer pixel of the whole window, sidebar included.
pub fn edge_scroll_intent(
    cursor: (f32, f32),
    view_w: i32,
    view_h: i32,
) -> Option<ScrollDir> {
    if view_w <= 0 || view_h <= 0 {
        return None;
    }
    let x = cursor.0.floor() as i32;
    let y = cursor.1.floor() as i32;
    (x <= 0 || y <= 0 || x >= view_w - 1 || y >= view_h - 1)
        .then(|| scroll_dir_from_octant(edge_scroll_octant(x, y, view_w, view_h)))
}

/// No wall-clock-driven camera input is active in an accepted map capture.
/// Keep this observation beside the private coast/pan state it checks.
pub fn camera_input_idle(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> bool {
    input.only_planning_keys_held()
        && input.pending_camera_scroll().is_idle()
        && !input.minimap_press_active()
        && !input.tactical_mouse().is_captured()
        && !input.tactical_mouse().left_held
        && !input.tactical_mouse().right_held
        && !input.tactical_mouse().right_pan_engaged
        && input.edge_scroll().coasting_direction().is_none()
        && !touch_owns_pointer(input)
        && edge_scroll_intent(
            (input.cursor_x(), input.cursor_y()),
            renderer.render_width(screen) as i32,
            renderer.render_height(screen) as i32,
        )
        .is_none()
}

/// One edge-scroll step. Returns the camera delta in **window pixels**.
///
/// `view_w`/`view_h` are the full window, sidebar included: gamemd's at-edge
/// test adds the sidebar surface width to the composition surface width, so the
/// east band sits at the far right of the screen, past the sidebar — hovering
/// just left of the sidebar does *not* scroll.
///
/// `scroll_rate` is the internal `[Options] ScrollRate` (0 fastest .. 6 slowest).
///
/// `movement_allowed` is the one-pixel preflight through the tactical clamp.
/// A blocked active edge skips the timer block; a blocked coast still decays.
/// `right_button_held` selects the slower `clamp(index + 1, 4, 8)` lane.
fn edge_scroll_step_with_context(
    state: &mut EdgeScrollState,
    cursor: (f32, f32),
    view_w: i32,
    view_h: i32,
    scroll_rate: u32,
    scroll_multiplier: f64,
    right_button_held: bool,
    movement_allowed: bool,
    now: u32,
) -> (f32, f32) {
    let active_direction = edge_scroll_intent(cursor, view_w, view_h);

    // ScrollRate caps the peak speed by flooring the table index, and the coast
    // counter is written back clamped so it cannot run away above the cap.
    // Native applies this cap before a blocked active-edge request returns.
    // The array clamp also makes a user-edited value outside the stock slider
    // range safe without changing ordinary 0..=6 behavior.
    let rate_floor = i32::try_from(scroll_rate)
        .unwrap_or(i32::MAX)
        .saturating_add(1);
    let base_index = ((8 - state.coast_level).max(rate_floor))
        .clamp(0, EDGE_SCROLL_SPEED_TABLE.len() as i32 - 1);
    state.coast_level = 8 - base_index;

    if let Some(direction) = active_direction {
        // 0x00692C19..0x00692D4D store the direction (B0565C) before the
        // one-pixel preflight at 0x00692DEB, so a blocked active edge still
        // turns a later coast; it returns before the timer and ramp change.
        state.octant = scroll_dir_octant(direction);
        if !movement_allowed {
            return (0.0, 0.0);
        }
    } else if state.coast_level == 0 {
        // Idle: nothing moves, but the decay timer is still serviced.
        state.decay(now);
        return (0.0, 0.0);
    }

    let index = if right_button_held {
        base_index.saturating_add(1).clamp(4, 8)
    } else {
        base_index
    };

    // Truncating float-to-long, matching gamemd's chop rounding mode: the stock
    // multiplier turns the table into 1, 2, 4, 8, 13, 17, 22, 26, 31 px/step.
    let distance =
        (f64::from(EDGE_SCROLL_SPEED_TABLE[index as usize]) * scroll_multiplier).trunc() as f32;

    if active_direction.is_some() {
        state.ramp_up(now);
    } else {
        state.decay(now);
    }

    if !movement_allowed {
        // A blocked coast still reaches the normal decay above.
        return (0.0, 0.0);
    }

    let (dx, dy) = OCTANT_DELTA[state.octant];
    (dx * distance, dy * distance)
}

// ---------------------------------------------------------------------------
// Camera bookmarks — the View1..4 / SetView1..4 commands.
// ---------------------------------------------------------------------------

/// Number of camera bookmark slots. gamemd ships exactly four commands per
/// direction (`View1..View4`, `SetView1..SetView4`), bound to F1..F4 and
/// Ctrl+F1..Ctrl+F4 in the stock keyboard INI.
pub const VIEW_BOOKMARK_SLOTS: usize = 4;

/// The four camera bookmark slots.
///
/// Each slot is a **cell**, not a pixel or lepton position: the recall command
/// projects the cell centre and lands it at the middle of the tactical viewport,
/// then runs the same clamp every other scroll source uses. Recall is an instant
/// jump, not a glide.
///
/// All four slots are seeded with the scenario's opening view at map load, so a
/// recall before any set is a valid "go home" rather than a jump to the map
/// corner. That is why the slots are plain cells rather than `Option`s — the
/// native structure has no empty state.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewBookmarks {
    slots: [(u16, u16); VIEW_BOOKMARK_SLOTS],
}

impl ViewBookmarks {
    /// Seed every slot with one cell (the map-load chained assignment).
    pub fn seed_all(&mut self, rx: u16, ry: u16) {
        self.slots = [(rx, ry); VIEW_BOOKMARK_SLOTS];
    }

    /// Store `cell` in one slot. Out-of-range slots are ignored.
    pub fn set(&mut self, slot: usize, rx: u16, ry: u16) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = (rx, ry);
        }
    }

    /// Read one slot.
    pub fn get(&self, slot: usize) -> Option<(u16, u16)> {
        self.slots.get(slot).copied()
    }

    /// ScenarioSave689310/Load689470 preserves all four raw CellStruct pairs.
    /// The signed native words retain their bits in this owner's u16 storage.
    pub fn saved_cells(&self) -> [[u16; 2]; VIEW_BOOKMARK_SLOTS] {
        self.slots.map(|(rx, ry)| [rx, ry])
    }

    pub fn restore_saved_cells(&mut self, cells: [[u16; 2]; VIEW_BOOKMARK_SLOTS]) {
        self.slots = cells.map(|[rx, ry]| (rx, ry));
    }
}

/// The cell under the centre of the tactical viewport — the point `SetView`
/// captures. gamemd reads the *view's* coordinate, not the cursor's, so a
/// bookmark records where the player is looking rather than where the mouse
/// happens to sit.
pub fn tactical_centre_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
) -> (u16, u16) {
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    let (world_x, world_y) = tactical_camera_center(
        (input.camera_x(), input.camera_y()),
        tactical_w as f32,
        tactical_h as f32,
        input.zoom_level(),
    );
    crate::app::match_runtime::sim_tick::world_point_to_cell(
        world_x,
        world_y,
        world.sim_runtime.runtime().and_then(|rt| {
            crate::app::match_runtime::sim_tick::tactical_cells(&rt.simulation)
        }),
    )
}

/// `SetView<slot+1>` — capture the current view into a bookmark.
pub fn set_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    slot: usize,
) {
    let (rx, ry) = tactical_centre_cell(platform, renderer, screen, input, world, settings);
    input.view_bookmarks_mut().set(slot, rx, ry);
    log::info!("SetView{}: bookmark set to cell ({rx}, {ry})", slot + 1);
}

/// A bookmark stores a cell. Recall samples the current ground at its
/// centre, including the ramp but excluding any bridge deck.
fn bookmark_world_point(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> (f32, f32) {
    let (level, slope) = terrain
        .and_then(|grid| grid.ground_fields_at(rx, ry))
        .unwrap_or_default();
    if slope != 0 {
        let centre = crate::sim::components::DriveCoord::cell(rx, ry, 0);
        // Some ramps meet the base at the centre. Keep the flat projection
        // there, including on very high and deformed terrain.
        if let Ok(z) = crate::util::lepton::ground_height_leptons(level, slope, centre.x, centre.y)
            && z != crate::util::lepton::flat_ground_height_leptons(level)
        {
            return crate::util::lepton::absolute_leptons_to_screen(centre.x, centre.y, z);
        }
    }
    cell_centre_world_point(rx, ry, level)
}

/// `View<slot+1>` — jump the camera to a bookmark.
/// With a building armed, its foundation follows the cursor's new Cell
/// (the View1..View4 commands, `0x005373C3`, `0x005374B3`, `0x005375A3`,
/// `0x00537693`).
pub fn recall_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    slot: usize,
) {
    let Some((rx, ry)) = input.view_bookmarks().get(slot) else {
        return;
    };
    let terrain = world
        .sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.resolved_terrain());
    let target = bookmark_world_point(terrain, rx, ry);
    center_camera_on_world_point(platform, renderer, screen, input, world, settings, target);
    update_building_placement_preview(
        platform,
        renderer,
        screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
}

/// Seed all four bookmarks with the cell the view is currently centred on.
/// Called from the map-load path, which is where gamemd's scenario reader
/// fills the four slots with the opening view.
pub fn seed_view_bookmarks_from_opening_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    authored_home: Option<(u16, u16)>,
) {
    let (rx, ry) = authored_home
        .unwrap_or_else(|| tactical_centre_cell(platform, renderer, screen, input, world, settings));
    input.view_bookmarks_mut().seed_all(rx, ry);
}

// ---------------------------------------------------------------------------
// Right-drag map pan.
// ---------------------------------------------------------------------------

/// Default `SM_CXDRAG` / `SM_CYDRAG` value used by the non-Windows development
/// fallback. The retail Windows path reads the live per-machine metrics.
#[cfg(not(windows))]
const DEFAULT_SYSTEM_DRAG_METRIC_PX: i32 = 4;

#[cfg(windows)]
const SM_CXDRAG: i32 = 68;
#[cfg(windows)]
const SM_CYDRAG: i32 = 69;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
}

/// Current Windows drag metrics, or the ordinary Windows default on development
/// targets that do not expose `GetSystemMetrics`.
fn system_drag_metrics_px() -> (i32, i32) {
    #[cfg(windows)]
    {
        // SAFETY: GetSystemMetrics is a process-wide read with no pointer
        // arguments. SM_CXDRAG and SM_CYDRAG return pixel counts.
        unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) }
    }
    #[cfg(not(windows))]
    {
        (DEFAULT_SYSTEM_DRAG_METRIC_PX, DEFAULT_SYSTEM_DRAG_METRIC_PX)
    }
}

/// gamemd crosses the right-drag latch when either axis is strictly greater
/// than twice its corresponding Windows drag metric. This is per-axis, not a
/// Euclidean-distance test.
fn right_drag_threshold_crossed(
    delta_x: f32,
    delta_y: f32,
    drag_metric_x: i32,
    drag_metric_y: i32,
) -> bool {
    delta_x.abs() > drag_metric_x.saturating_mul(2) as f32
        || delta_y.abs() > drag_metric_y.saturating_mul(2) as f32
}

/// Reconstruct physical mouse pixels from the zoomed frame's coordinates for
/// the right-drag threshold. Resolution zoom is VERA's: gamemd draws one
/// screen pixel per game pixel, so measuring the threshold in physical pixels
/// keeps the hand travel the same at every zoom. Pan distances stay in frame
/// pixels, so the map scrolls at gamemd's speed for the same view. Rounding the
/// inverse zoom avoids f32 division noise changing the strict threshold at,
/// e.g., 150%. Unscaled inputs retain their existing subpixel behavior.
fn window_mouse_pixels(source_distance: f32, resolution_scale: f32) -> f32 {
    if resolution_scale == 1.0 {
        source_distance
    } else {
        (source_distance * resolution_scale).round()
    }
}

/// The stock rate multiplies the displacement by 1/4: a 100 px drag moves
/// the camera 25 px per scroll step.
const RIGHT_DRAG_RATE_BIAS: u32 = 1;

/// Distance from a screen border, in pixels, inside which an anchor makes a
/// drag pushing further toward that border boost.
const RIGHT_DRAG_EDGE_BAND_PX: f32 = 10.0;
/// Minimum displacement the edge boost substitutes before the multiply.
const RIGHT_DRAG_EDGE_MIN_PX: i32 = 5;
/// The edge-boost multiplier (a left shift by two in the original).
const RIGHT_DRAG_EDGE_BOOST: i32 = 4;

/// Tactical mouse capture plus the right-drag pan's anchor and latches.
///
/// gamemd sets one "a button is captured" byte on the left *and* the right press
/// inside the play area and clears it on the matching release. While it is set,
/// the per-frame mouse block routes to the band-box or right-drag branch and
/// edge auto-scroll early-returns — which is why pushing a band box into a
/// screen border does not scroll the map in the original.
#[derive(Debug, Clone, Copy, Default)]
pub struct TacticalMouseState {
    /// A tactical mouse button holds the capture.
    captured: bool,
    /// Left button physically down.
    left_held: bool,
    /// Right button physically down.
    right_held: bool,
    /// Right-press anchor in render-target pixels.
    right_anchor: (f32, f32),
    /// The right drag has passed the system drag threshold. Once set, the
    /// release no longer runs the cancel/deselect ladder.
    right_threshold_crossed: bool,
    /// The right drag owns the camera (the band box did not win the race).
    right_pan_engaged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightDragPoll {
    Idle,
    CancelBandBox,
    Pan,
}

impl TacticalMouseState {
    /// The one physical-button record for tactical, gadget and scrolling
    /// consumers. Original54F5C0->53EC90 reads live OS state, independently
    /// of6930A0's message gate. Record every edge before any UI/input lock.
    /// Source: tools/input_oracle/README.md; fast_scroll.json update_cases.
    pub fn record_physical_button(&mut self, button: winit::event::MouseButton, held: bool) {
        match button {
            winit::event::MouseButton::Left => self.left_held = held,
            winit::event::MouseButton::Right => self.right_held = held,
            _ => {}
        }
    }

    /// Keep a viewer's camera capture in sync even when a sidebar button
    /// handles the pointer edge.
    pub fn record_viewer_button(&mut self, button: winit::event::MouseButton, held: bool) {
        if button == winit::event::MouseButton::Right && !held {
            let _ = self.end_right_press();
        } else {
            self.record_physical_button(button, held);
        }
    }

    pub fn left_held(&self) -> bool {
        self.left_held
    }

    pub fn right_held(&self) -> bool {
        self.right_held
    }

    pub fn is_captured(&self) -> bool {
        self.captured
    }

    #[cfg(test)]
    pub fn right_threshold_crossed(&self) -> bool {
        self.right_threshold_crossed
    }

    #[cfg(test)]
    pub fn set_right_threshold_crossed_for_test(&mut self, crossed: bool) {
        self.right_threshold_crossed = crossed;
    }

    /// A new view resets tactical capture, not the physical buttons retained
    /// by native Input/GetAsyncKeyState across Scenario transitions.
    pub fn reset_for_new_view(&mut self) {
        *self = Self {
            left_held: self.left_held,
            right_held: self.right_held,
            ..Self::default()
        };
    }

    /// Winit can lose release edges while unfocused. Discard this client's
    /// physical record and gesture together at that existing lifecycle edge.
    pub fn reset_on_focus_loss(&mut self) {
        *self = Self::default();
    }

    /// Whether a press edge may arm anything and take the capture.
    ///
    /// `Tactical_Mouse_Message_Handler` 0x006930A0 keeps ONE capture byte at
    /// `+0x555A` for both buttons, and cases 0x201 (test at 0x00693194) and
    /// 0x204 (test at 0x006932D5) each require it to be clear before they arm.
    /// So whichever button presses first owns the gesture: a left press during a
    /// right-drag pan arms no band box, and a right press during a band drag
    /// records no pan anchor. Both are dropped rather than layered.
    pub fn press_may_arm(&self) -> bool {
        !self.captured
    }

    /// Left press edge. Returns whether the caller should arm the band drag.
    ///
    /// The physical-button byte is recorded either way, because
    /// `ScrollClass__UpdateMouseScrolling` 0x00692F30 gates on the capture byte
    /// first (0x00692F85) and then picks its branch from the LIVE button state
    /// via `Input__IsLogicalMouseButtonActive` — button 1 before button 2. That
    /// is what lets a left press interrupt a right-drag pan mid-gesture even
    /// when the press itself armed nothing.
    pub fn begin_left_press(&mut self) -> bool {
        self.left_held = true;
        if !self.press_may_arm() {
            return false;
        }
        self.captured = true;
        true
    }

    /// Left release edge. Returns whether the caller should run the release body.
    ///
    /// Case 0x202 (test at 0x00693232) gates on the same shared byte and does
    /// not test which button set it: with the byte clear it exits having done
    /// nothing, and with it set it runs `BandBox_LeftUp` 0x004AB9B0 and drops
    /// the capture even when the right button was the one holding it.
    pub fn end_left_press(&mut self) -> bool {
        self.left_held = false;
        if !self.captured {
            return false;
        }
        self.captured = false;
        // The threshold latch deliberately SURVIVES. Native's case 0x202 writes
        // only the capture byte, at 0x00693290; the latch `this+0x5558`
        // (0x00884D40) is SET at 0x006934B6 inside `Tactical_RightDrag_Pan` and
        // cleared at 0x0069333F (case 0x204) and 0x006933B4 (case 0x205). Note
        // `get_xrefs_to` alone sees only those two absolute stores — every other
        // access is `this`-relative and produces no data xref, the standing
        // `param_1` pointer-arithmetic pitfall.
        //
        // Clearing it here would flip the right-release cancel ladder, which
        // case 0x205 gates at 0x00693397 and calls at 0x006933C6 only when the
        // latch is CLEAR: a pan that crossed the threshold, then took a left
        // click and a second still-held left press, would drop the player's
        // whole selection on the right release where gamemd is silent.
        //
        // The engaged latch is cleared purely to keep the two pan latches from
        // disagreeing about a gesture that has ended. It is a write native lacks
        // — `this+0x554C` is only ever set, never cleared after a gesture — but
        // it is unobservable: `right_drag_owns_frame` requires the capture, and
        // the capture can only come back through `begin_right_drag`, which
        // resets both latches anyway.
        self.right_pan_engaged = false;
        true
    }

    /// Right press inside the play area: record the anchor and take the capture.
    /// The press itself has no game effect in gamemd.
    pub fn begin_right_drag(&mut self, cursor: (f32, f32)) {
        self.right_anchor = cursor;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
        self.captured = true;
    }

    /// Drop the capture and both right-drag latches.
    pub fn release(&mut self) {
        self.captured = false;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
    }

    /// Scroll::Cancel_Mouse6938C0 releases only capture. The physical
    /// buttons and retained pan/coast/focus state survive this callback.
    pub fn cancel_mouse_drag(&mut self) {
        self.captured = false;
    }

    /// WM_RBUTTONUP at 0x693397 tests the already-polled threshold, then
    /// releases capture. Some(true) admits the caller's cancel/deselect ladder.
    pub fn end_right_press(&mut self) -> Option<bool> {
        self.right_held = false;
        if !self.captured {
            return None;
        }
        let cancel = !self.right_threshold_crossed;
        self.release();
        Some(cancel)
    }

    /// The engaged right drag still holds the mouse: a scroll step pans. Only
    /// `poll_right_drag` engages it.
    fn right_pan_active(&self) -> bool {
        self.right_drag_owns_frame() && self.right_pan_engaged
    }

    /// True while the right button owns the per-frame mouse block. The left
    /// button is tested first in the original, so a band box in progress keeps
    /// the pan from running.
    fn right_drag_owns_frame(&self) -> bool {
        self.captured && self.right_held && !self.left_held
    }

    /// One admitted GScreen input poll: 0x692F30 -> 0x693440. Message edges
    /// do not advance this latch; in particular, release never measures a drag.
    fn poll_right_drag(
        &mut self,
        cursor: (f32, f32),
        drag_metrics: (i32, i32),
        band_box: bool,
        resolution_scale: f32,
    ) -> RightDragPoll {
        if !self.right_drag_owns_frame() {
            return RightDragPoll::Idle;
        }
        self.right_threshold_crossed |= right_drag_threshold_crossed(
            window_mouse_pixels(cursor.0 - self.right_anchor.0, resolution_scale),
            window_mouse_pixels(cursor.1 - self.right_anchor.1, resolution_scale),
            drag_metrics.0,
            drag_metrics.1,
        );
        if !self.right_threshold_crossed {
            return RightDragPoll::Idle;
        }
        if !self.right_pan_engaged {
            if band_box {
                return RightDragPoll::CancelBandBox;
            }
            self.right_pan_engaged = true;
        }
        RightDragPoll::Pan
    }
}

/// One right-drag pan step, in world pixels, for `ScrollMethod = 0` (the stock
/// value — the two cursor-warping methods have no in-game UI and ship disabled).
///
/// RESIDUAL (dormant, RA2MD.INI `ScrollMethod=` is 0 unless edited by hand):
/// `0x00693440` picks the method through `0x005FBF70`; methods 1 (`0x006936D3`) and
/// 2 (`0x0069362C`, inverted) move 12/(rate+1) per pixel and warp the cursor back to
/// the anchor. VERA reads and saves the key but always pans with method 0.
///
/// The displacement is measured from the **anchor**, not from the previous
/// step, so the gesture behaves like a joystick: the further the cursor sits
/// from the press point, the faster the map slides, every step the button is
/// held. The original uses a chopped reciprocal multiply, not division.
/// Native identity and executable vectors: tools/input_oracle/README.md.
fn right_drag_pan_step(
    anchor: (f32, f32),
    cursor: (f32, f32),
    view_w: f32,
    view_h: f32,
    scroll_rate: u32,
) -> (f32, f32) {
    // The native handler works on integer mouse coordinates.
    let mut dx = (cursor.0 - anchor.0).trunc() as i32;
    let mut dy = (cursor.1 - anchor.1).trunc() as i32;

    // An anchor pinned against a border still scrolls outward when the cursor
    // cannot travel any further. The native test is asymmetric — the X arm
    // compares against `width - 1` and the Y arm against the raw height.
    if dx == 0 {
        if anchor.0 <= 0.0 {
            dx = -1;
        } else if anchor.0 >= view_w - 1.0 {
            dx = 1;
        }
    }
    if dy == 0 {
        if anchor.1 <= 0.0 {
            dy = -1;
        } else if anchor.1 >= view_h {
            dy = 1;
        }
    }

    // Anchor within ten pixels of a border, dragging further that way: force at
    // least five pixels of displacement, then multiply by four.
    if anchor.0 < RIGHT_DRAG_EDGE_BAND_PX && dx < 0 {
        dx = dx.min(-RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    } else if anchor.0 > view_w - RIGHT_DRAG_EDGE_BAND_PX && dx > 0 {
        dx = dx.max(RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    }
    if anchor.1 < RIGHT_DRAG_EDGE_BAND_PX && dy < 0 {
        dy = dy.min(-RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    } else if anchor.1 > view_h - RIGHT_DRAG_EDGE_BAND_PX && dy > 0 {
        dy = dy.max(RIGHT_DRAG_EDGE_MIN_PX) * RIGHT_DRAG_EDGE_BOOST;
    }

    (
        right_drag_axis_distance(dx, scroll_rate) as f32,
        right_drag_axis_distance(dy, scroll_rate) as f32,
    )
}

/// 0x693440's method-zero reciprocal/product/ftol, reduced to integer math for
/// the options owner's 0..6 rate range. With PC=53/chop, 1/d is exact for d=1,2,4
/// and strictly below exact for d=3,5,6,7. At nonzero exact multiples the product
/// therefore truncates one pixel short. Otherwise its error for i32 screen
/// displacements is far below the smallest remainder (1/7), preserving quotient.
/// See the native oracle's boundary vectors and bounded derivation; no host FPU
/// mode or emulated x87 is needed for this presentation-only calculation.
fn right_drag_axis_distance(displacement: i32, scroll_rate: u32) -> i32 {
    debug_assert!(
        scroll_rate <= 6,
        "the live options owner projects rates to 0..6"
    );
    let divisor = i64::from(scroll_rate) + i64::from(RIGHT_DRAG_RATE_BIAS);
    let displacement = i64::from(displacement);
    let quotient = displacement / divisor;
    let reciprocal_shortfall =
        displacement != 0 && displacement % divisor == 0 && matches!(divisor, 3 | 5 | 6 | 7);
    (quotient - i64::from(reciprocal_shortfall) * displacement.signum()) as i32
}

/// One admitted input poll of the right-drag owner: 0x692F30 -> 0x693440. It
/// alone writes the latch, so a press released between two polls stays a click.
fn latch_right_drag(renderer: &RendererState, screen: &GameScreen, input: &mut MatchInputState) {
    let resolution_scale = renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale());
    let cursor = (input.cursor_x(), input.cursor_y());
    let band_box_active = input.selection_state().is_band_box_active();
    let poll = input.tactical_mouse_mut().poll_right_drag(
        cursor,
        system_drag_metrics_px(),
        band_box_active,
        resolution_scale,
    );
    if poll == RightDragPoll::CancelBandBox {
        input.selection_state_mut().cancel_drag();
    }
}

/// One scroll step of an engaged right-drag pan, as a request in world pixels.
/// Committing and clamping it belongs to the later Tactical__AI/pre-follow seam.
fn right_drag_pan_request(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    world: CameraWorld<'_>,
) -> (f32, f32) {
    if !input.tactical_mouse().right_pan_active() {
        return (0.0, 0.0);
    }
    let (dx, dy) = right_drag_pan_step(
        input.tactical_mouse().right_anchor,
        (input.cursor_x(), input.cursor_y()),
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
        world.scroll_rate,
    );
    // The pan distance is in window pixels. Stock YR has no world zoom, so the
    // divide is VERA-internal and exact at zoom 1.0.
    (dx / input.zoom_level(), dy / input.zoom_level())
}

/// Arrow-key scroll distance for one scroll step, in world pixels.
///
/// Shift is tested before Ctrl in the original, so Shift wins when both are
/// held. The Ctrl distance is derived from the map's longer side; with no map
/// loaded there is nothing to jump across and the distance is zero.
fn keyboard_scroll_distance(input: &MatchInputState, world: CameraWorld<'_>) -> f32 {
    if crate::app::input::dispatch::is_shift_held(input) {
        (KEY_SCROLL_DISTANCE * KEY_SCROLL_SHIFT_MULTIPLIER).trunc()
    } else if input.hotkey_modifiers().control_key() || input.touch_force_fire() {
        // The unit panel's Force Fire is a pending order. It must not
        // turn an arrow-key pan into a Ctrl jump while choosing a target.
        let cells = world
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
            .map_or(0u32, |sim| {
                u32::from(sim.fog().width().max(sim.fog().height()))
            });
        (cells << KEY_SCROLL_CTRL_CELL_SHIFT) as f32
    } else {
        KEY_SCROLL_DISTANCE
    }
}

/// The simulation has locked tactical input; a replay's camera stays free.
fn scroll_input_locked(world: CameraWorld<'_>) -> bool {
    !world.is_replay
        && world
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().input_locked())
}

/// The arrow keys' scrolling over `steps`. Main_Tick's keyboard requests run
/// after logic (0x55DD42..0x55DD96), and remain pending until the next
/// Tactical__AI commit with that frame's mouse.
pub fn queue_keyboard_scroll(
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    messages_editing: bool,
    steps: ScrollSteps,
) {
    let owed = steps.owed();
    if steps == ScrollSteps::ZoomOnly || owed == 0.0 || scroll_input_locked(world) {
        return;
    }
    let held = |arrow| !messages_editing && input.is_camera_scroll_key_held(arrow);
    // In window pixels: the steps owed at one step's distance.
    let key_distance = keyboard_scroll_distance(input, world) * owed;
    let mut movement = (0.0, 0.0);
    if held(winit::keyboard::KeyCode::ArrowLeft) {
        movement.0 -= key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowRight) {
        movement.0 += key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowUp) {
        movement.1 -= key_distance;
    }
    if held(winit::keyboard::KeyCode::ArrowDown) {
        movement.1 += key_distance;
    }
    if movement != (0.0, 0.0) {
        input.edge_scroll_mut().note_scrolled();
    }
    if steps != ScrollSteps::Whole {
        movement = whole_window_pixels(&mut input.edge_scroll_mut().key_carry, movement);
    }
    let zoom = input.zoom_level();
    input
        .pending_camera_scroll_mut()
        .request((movement.0 / zoom, movement.1 / zoom));
}

/// The scroll steps this pass owes (see the scroll clock above). `admitted` is
/// the pass's lifecycle gate, `frames_running` says game frames are running,
/// whatever this pass's timing, and `game_frame` says one runs in this pass.
pub fn take_scroll_steps(
    input: &mut crate::app::input::state::MatchInputState,
    admitted: bool,
    frames_running: bool,
    game_frame: bool,
) -> ScrollSteps {
    take_scroll_steps_capped(
        input,
        admitted,
        frames_running,
        game_frame,
        MAX_SCROLL_CATCH_UP_STEPS,
    )
}

/// Same as [`take_scroll_steps`] with a caller-specified step cap, used at the
/// end of a watcher's 200 ms fast-forward slice so arrow-key and edge-scroll
/// velocity stays faithful to wall time instead of truncating at 128 ms.
pub fn take_scroll_steps_capped(
    input: &mut crate::app::input::state::MatchInputState,
    admitted: bool,
    frames_running: bool,
    game_frame: bool,
    max_steps: u32,
) -> ScrollSteps {
    let following = frames_running && input.follow_target().is_some();
    let view_held = following || (frames_running && input.pending_camera_scroll().focus_running());
    let now_us = input.edge_scroll().clock_us();
    let steps = input
        .edge_scroll_mut()
        .take_scroll_steps_capped(now_us, admitted, view_held, game_frame, max_steps);
    if following {
        // A threaded frame can show a pan before Follow recenters the view.
        // Keep the clock running, but discard any motion from before Follow.
        input.pending_camera_scroll_mut().clear();
        let scroll = input.edge_scroll_mut();
        scroll.coast_level = 0;
        scroll.last_coast_change = None;
        scroll.mouse_step = None;
        scroll.mouse_carry = (0.0, 0.0);
        scroll.key_carry = (0.0, 0.0);
        if steps == ScrollSteps::Whole {
            return ScrollSteps::ZoomOnly;
        }
    }
    steps
}

/// Whether the mouse or the arrow keys scrolled the view in the last pass or
/// the one before: while they do, each picture shows the view somewhere new.
pub fn scrolling(input: &crate::app::input::state::MatchInputState) -> bool {
    let clock = input.edge_scroll();
    clock
        .last_scrolled
        .is_some_and(|at| clock.radar_timer().wrapping_sub(at) <= 1)
}

/// Sample this pass's mouse scrolling, returning world-pixel movement without
/// committing the view: Main_Tick's input poll (0x55D8AB) writes the right-drag
/// latch when `input_poll` says this pass is one, then the mouse's step of each
/// radar-timer unit in `steps` counts by its share. `None` means no step was
/// owed or Follow holds the view.
pub fn sample_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    input_poll: bool,
    steps: ScrollSteps,
) -> Option<(f32, f32)> {
    if input_poll && !scroll_input_locked(world) {
        latch_right_drag(renderer, screen, input);
    }
    let movement = match steps {
        ScrollSteps::None | ScrollSteps::ZoomOnly => return None,
        ScrollSteps::Whole => {
            let now = input.edge_scroll().radar_timer();
            unit_mouse_step(
                platform,
                renderer,
                screen,
                input,
                world,
                rules_source,
                shell_rules,
                settings,
                now,
                true,
            )
        }
        // Oldest first, so the coast ramps once per unit as it would over
        // that time.
        ScrollSteps::Span { .. } => steps.shares().fold((0.0, 0.0), |sum, (unit, share)| {
            let step = unit_mouse_step(
                platform,
                renderer,
                screen,
                input,
                world,
                rules_source,
                shell_rules,
                settings,
                unit,
                false,
            );
            (sum.0 + step.0 * share, sum.1 + step.1 * share)
        }),
    };
    if movement != (0.0, 0.0) {
        input.edge_scroll_mut().note_scrolled();
    }
    if steps == ScrollSteps::Whole {
        return Some(movement);
    }
    // The carry is in window pixels; the steps are in world pixels.
    let zoom = input.zoom_level();
    let whole = whole_window_pixels(
        &mut input.edge_scroll_mut().mouse_carry,
        (movement.0 * zoom, movement.1 * zoom),
    );
    Some((whole.0 / zoom, whole.1 / zoom))
}

/// Sample Horizon's right-stick camera pan over the same radar-timer `steps`
/// used by mouse scrolling, returning world-pixel movement.
#[cfg(target_os = "horizon")]
pub fn sample_horizon_stick_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    steps: ScrollSteps,
    blocked: bool,
) -> (f32, f32) {
    let velocity = platform.window.horizon_camera_pan().velocity;
    if blocked || scroll_input_locked(world) {
        input.edge_scroll_mut().stick_carry = (0.0, 0.0);
        return (0.0, 0.0);
    }
    let render_scale = renderer
        .tactical_zoom(screen)
        .map_or(1.0, crate::ui::main_menu_dialogs::options::ZoomGeometry::scale);
    let zoom = input.zoom_level();
    let movement = stick_scroll_step(
        velocity,
        steps,
        render_scale,
        zoom,
        &mut input.edge_scroll_mut().stick_carry,
    );
    if movement != (0.0, 0.0) {
        input.edge_scroll_mut().note_scrolled();
    }
    movement
}

/// The mouse's scroll step for radar-timer unit `unit`, in world pixels. A
/// unit is sampled once and its later passes share that step; `fresh` samples
/// it again, for a whole step taken at once.
fn unit_mouse_step(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    unit: u32,
    fresh: bool,
) -> (f32, f32) {
    match input.edge_scroll().mouse_step {
        Some((sampled, step)) if sampled == unit && !fresh => step,
        _ => {
            let step = mouse_scroll_step(
                platform,
                renderer,
                screen,
                input,
                world,
                rules_source,
                shell_rules,
                settings,
                unit,
            );
            input.edge_scroll_mut().mouse_step = Some((unit, step));
            step
        }
    }
}

/// One native mouse input poll taken as one scroll step.
pub fn poll_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> (f32, f32) {
    sample_mouse_scroll(
        platform,
        renderer,
        screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        true,
        ScrollSteps::Whole,
    )
    .unwrap_or_default()
}

/// One scroll step of the mouse at radar-timer reading `now`, in world pixels.
/// Captured right drag and uncaptured edge/coast are mutually exclusive in
/// 0x692F30.
fn mouse_scroll_step(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    now: u32,
) -> (f32, f32) {
    if scroll_input_locked(world) {
        return (0.0, 0.0);
    }
    // Sample both touch scroll modes on the PC scroll clock so they keep
    // working while the fingers rest.
    #[cfg(any(target_os = "android", test))]
    {
        let classic = &input.touch_mapper().classic;
        if let Some((dx, dy)) = classic.scroll() {
            let axis =
                |n| right_drag_axis_distance(n, world.scroll_rate) as f32 / input.zoom_level();
            return (axis(dx), axis(dy));
        }
        if classic.active()
            && let Some((vx, vy)) = classic.edge_velocity(crate::util::time::Instant::now())
        {
            let scale = renderer.tactical_zoom(screen).map_or(1.0, |z| z.scale());
            let step = SCROLL_STEP_US as f32 / 1_000_000.0 / scale / input.zoom_level();
            return (vx * step, vy * step);
        }
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;

    // Edge scrolling pauses while hovering a planning mode node, while any
    // tactical mouse button holds capture (band-box or right-drag pan), while
    // dragging the minimap or a panel (the cheat panel, a client module's
    // node), or while touch owns the pointer.
    // When the OS pointer leaves the client window unconfined, feed a centered
    // point so active edge scrolling stops and any existing coast decays cleanly.
    if !input.tactical_mouse().is_captured()
        && !input.minimap_press_active()
        && !touch_owns_pointer(input)
        && !world.panel_dragged
    {
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            world.sim_runtime.rules(),
        );
        if crate::app::input::planning_mode::hover_node(
            platform,
            renderer,
            screen,
            input,
            world.sim_runtime,
            world.sidebar_layout_spec,
            rules,
            settings,
        )
        .is_some()
        {
            return (0.0, 0.0);
        }
        let pointer_in_window = platform.pointer.in_client() || platform.pointer.held();
        let cursor = edge_scroll_position(
            platform,
            input,
            (sw, sh),
            world.sidebar_layout_spec,
            settings,
        );
        let effective_cursor = effective_edge_scroll_cursor(pointer_in_window, cursor, sw, sh);
        let scroll_rate = world.scroll_rate;
        let active_direction = edge_scroll_intent(effective_cursor, sw as i32, sh as i32);
        let requested_direction =
            active_direction.or_else(|| input.edge_scroll().coasting_direction());
        let movement_allowed = requested_direction.is_none_or(|direction| {
            camera_scroll_direction_allowed(platform, input, world, settings, direction, sw, sh)
        });
        let scroll_multiplier =
            rules.map_or(DEFAULT_SCROLL_MULTIPLIER, |rules| rules.general.scroll_multiplier);
        let right_held = input.tactical_mouse().right_held();
        let (dx, dy) = edge_scroll_step_with_context(
            input.edge_scroll_mut(),
            effective_cursor,
            sw as i32,
            sh as i32,
            scroll_rate,
            scroll_multiplier,
            right_held,
            movement_allowed,
            now,
        );
        // The speed table is in window pixels. Stock YR has no world zoom, so
        // the divide is VERA-internal: it keeps the on-screen scroll rate
        // constant across VERA's zoom range and is exact at zoom 1.0.
        return (dx / input.zoom_level(), dy / input.zoom_level());
    }
    right_drag_pan_request(renderer, screen, input, world)
}

/// Tactical__AI commits the accumulated request before follow (0x6D26F9),
/// clamping once against the current frame's authoritative LocalSize.
pub fn commit_camera_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    mouse: (f32, f32),
) {
    let current = (input.camera_x(), input.camera_y());
    let mut pending = std::mem::take(input.pending_camera_scroll_mut());
    let point = pending.commit(current, mouse, |point| {
        clamp_camera_point_for_state(
            platform,
            input,
            world,
            settings,
            point,
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        )
    });
    *input.pending_camera_scroll_mut() = pending;
    let (dx, dy) = (point.0 - current.0, point.1 - current.1);
    if dx != 0.0 || dy != 0.0 {
        input.offset_zoom_anchor_world(dx, dy);
    }
    input.set_camera_position(point.0, point.1);
}

/// The admitted Logic visit owns cinematic progress, irrespective of whether
/// this visit sampled mouse input. `frame` is its pre-increment binary frame;
/// the simulation has already committed N+1 by the time presentation runs.
pub fn advance_camera_ai(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    briefing_open: bool,
    mouse: (f32, f32),
    frame: u32,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    let current = (input.camera_x(), input.camera_y());
    let admission = CameraAiFrame {
        frame,
        // The restate briefing zeroes g_ScenarioStarted while it is open
        // (0x0065F537), on the opening peer only.
        scenario_started: !briefing_open
            && world
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().started()),
        // The ordinary app currently admits the offline session route with
        // native replay flags0. Native playback bit2 is covered by the shared
        // owner controls; a production playback host remains a separate gap.
        replay_blocked: false,
    };
    let mut pending = std::mem::take(input.pending_camera_scroll_mut());
    let point = pending.advance_ai(
        current,
        mouse,
        admission,
        (width as f32, height as f32),
        input.zoom_level(),
        |point| {
            clamp_camera_point_for_state(
                platform,
                input,
                world,
                settings,
                point,
                renderer.render_width(screen) as f32,
                renderer.render_height(screen) as f32,
            )
        },
    );
    *input.pending_camera_scroll_mut() = pending;
    let (dx, dy) = (point.0 - current.0, point.1 - current.1);
    if dx != 0.0 || dy != 0.0 {
        input.offset_zoom_anchor_world(dx, dy);
    }
    input.set_camera_position(point.0, point.1);
}

/// Team Script34 and TAction48 use FocusOn6D2420 with their literal velocity; TAction112 uses
/// SetViewToCoordInstant6D6070. Coordinates are resolved by simulation before
/// its hash, including the canonical CellClass Dummy query effects.
pub fn apply_trigger_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    coord: [i32; 3],
    velocity: Option<i32>,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    let viewport = (width as f32, height as f32);
    let current = (input.camera_x(), input.camera_y());
    let zoom = input.zoom_level();
    if let Some(velocity) = velocity {
        if !input.pending_camera_scroll_mut().focus_on(
            current,
            coord,
            velocity,
            viewport,
            zoom,
        ) {
            log::warn!("Trigger48 rejected invalid camera velocity {velocity}");
        }
    } else {
        let target = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        center_view(input, target, viewport);
        let render_size = (
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        );
        clamp_camera_to_playable_area(
            platform,
            renderer,
            input,
            world,
            settings,
            render_size.0,
            render_size.1,
        );
    }
}

/// Exact camera polls use the same fixed interval as exact scrolling. Live
/// passes can run many times in one picture, or once after a long catch-up.
#[derive(Clone, Copy)]
pub enum ZoomClock {
    Live,
    ExactStep,
}

/// Only the displayed scale leaves the camera. Keep subpixel movement between
/// very short service passes, even if they round to the same displayed f32.
pub(super) struct ZoomMotion {
    level: f64,
    target: f32,
    /// Natural log of scale per second, so doubling and halving feel alike.
    velocity: f64,
    last_update: Option<Instant>,
}

impl ZoomMotion {
    pub(super) fn new(level: f32) -> Self {
        Self {
            level: f64::from(level),
            target: level,
            velocity: 0.0,
            last_update: None,
        }
    }

    pub(super) fn level(&self) -> f32 {
        self.level as f32
    }

    pub(super) fn target(&self) -> f32 {
        self.target
    }

    pub(super) fn set_level(&mut self, level: f32) {
        // The map clamp checks the displayed value on every pass.
        if self.level() != level {
            self.level = f64::from(level);
            self.velocity = 0.0;
            self.last_update = None;
        }
    }

    pub(super) fn set_target(&mut self, target: f32) {
        if self.level() == target {
            *self = Self::new(target);
        } else {
            if (f64::from(target) - self.level) * self.velocity < 0.0 {
                self.velocity = 0.0;
                self.last_update = None;
            }
            self.target = target;
        }
    }

    fn wheel_target(&self, lines: f32, step_percent: u8) -> f32 {
        let factor = wheel_zoom_step_factor(step_percent).powf(lines);
        let target = self.target * factor;
        // Opposite clicks in one input batch cancel. Once moving, a reversal
        // must not keep chasing an old burst ahead of the displayed view.
        let reversing = self.velocity * f64::from(lines) < 0.0;
        if reversing && (target - self.level()) * lines < 0.0 {
            self.level() * factor
        } else {
            target
        }
        .clamp(MIN_ZOOM, MAX_ZOOM)
    }

    fn elapsed(&mut self, clock: ZoomClock) -> f64 {
        self.elapsed_at(match clock {
            ZoomClock::Live => Some(Instant::now()),
            ZoomClock::ExactStep => None,
        })
    }

    fn elapsed_at(&mut self, now: Option<Instant>) -> f64 {
        let last = std::mem::replace(&mut self.last_update, now);
        match (last, now) {
            (Some(last), Some(now)) => now.saturating_duration_since(last).as_secs_f64(),
            _ => SCROLL_STEP_US as f64 / 1_000_000.0,
        }
    }

    fn advance(&mut self, seconds: f64, omega: Option<f64>) {
        let Some(omega) = omega else {
            *self = Self::new(self.target);
            return;
        };
        if seconds <= 0.0 {
            return;
        }
        // Exact solution of a critically damped spring in log scale. From
        // rest (1 + w*t) * exp(-w*t) leaves 10% of the gap after ~3.89 / w s
        // (~229 ms at default smoothness 6, w = 17.0).
        let target = f64::from(self.target);
        let error = (self.level / target).ln();
        let slope = self.velocity + omega * error;
        let decay = (-omega * seconds).exp();
        let remaining = (error + slope * seconds) * decay;
        // A closer target (for example after resizing) can put the old
        // velocity on a path through it. Stop exactly there, without bounce.
        if remaining.abs() < 1e-5 || remaining * error <= 0.0 {
            *self = Self::new(self.target);
        } else {
            self.level = target * remaining.exp();
            self.velocity = (self.velocity - omega * slope * seconds) * decay;
        }
    }
}

/// VERA wheel zoom, live match and replay alike: each notch multiplies the
/// zoom target by `1 + WheelZoomStep / 100` (default 4% per notch, configurable
/// `1..=20%`), a wheel-up notch (`lines > 0`) zooming in. Trackpad and browser
/// pixel deltas arrive as fractional notches normalized by the window scale
/// factor (`handler.rs`), so they zoom by the same factor per notch.
///
/// Zooming in anchors on the cursor, as a 3D camera dollies toward the point it
/// is aimed at; zooming out anchors on the tactical viewport centre so the view
/// opens symmetrically instead of drifting away from an off-centre cursor. The
/// anchor and stored camera share the frame's corner (`tactical_centring_size`),
/// so `anchor / zoom + camera` stays fixed while `animate_zoom` eases the zoom.
///
/// Stock YR has no world zoom: in a live match the wheel reaches this only
/// with `[VERA] MouseWheelZoom=` on and the cursor over the battlefield;
/// otherwise it is the sidebar strip scroll, as in gamemd. A touchscreen's
/// pinch zooms through [`apply_touch_pinch`] instead.
pub fn wheel_zoom(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    (input, world): (&mut MatchInputState, CameraWorld<'_>),
    settings: &RetailOptionsProfile,
    lines: f32,
) {
    let now = Instant::now();
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let floor = minimum_zoom(platform, input, world, settings, sw, sh);
    let (cw, ch) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    let centre = [cw as f32 / 2.0, ch as f32 / 2.0];
    wheel_zoom_at(
        input,
        lines,
        now,
        floor,
        centre,
        settings.wheel_zoom_step(),
        settings.wheel_zoom_smoothness(),
        |input| {
            clamp_camera_to_playable_area(platform, renderer, input, world, settings, sw, sh);
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn wheel_zoom_at(
    input: &mut MatchInputState,
    lines: f32,
    now: Instant,
    minimum: f32,
    centre: [f32; 2],
    step_percent: u8,
    smoothness: u8,
    mut clamp: impl FnMut(&mut MatchInputState),
) {
    if !lines.is_finite() || lines == 0.0 {
        return;
    }
    let omega = wheel_zoom_omega(smoothness);
    // A second notch can arrive between two draws. Finish the time up to
    // this event with the previous target and anchor before accepting it.
    if !zoom_settled(input) {
        let seconds = input.zoom_mut().elapsed_at(Some(now));
        advance_zoom_with(input, minimum, seconds, omega);
        clamp(input);
    }
    let target = input.zoom_mut().wheel_target(lines, step_percent).max(minimum);
    if (target / input.zoom_target()).ln().abs() < 1e-6 {
        return;
    }
    let anchor = if target < input.zoom_level() {
        centre
    } else {
        [input.cursor_x(), input.cursor_y()]
    };
    ease_zoom_around(input, anchor, target);
    if omega.is_none() {
        advance_zoom_with(input, minimum, 0.0, None);
        clamp(input);
    } else if !zoom_settled(input) {
        input.zoom_mut().last_update = Some(now);
    }
}

/// VERA: one step of the two-finger touch gesture (`input::touch::Pinch`).
/// The map point under the fingers' previous centroid lands under the new
/// one at the zoom times the spread's change, so both fingers stay on the
/// map points they put down on until a zoom limit or the map edge stops the
/// view. Android's pinch setting applies with either sidebar. Other
/// touchscreens keep two-finger panning.
// Its caller is the touch handler, which Linux builds without.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn apply_touch_pinch(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    blocked: bool,
    pinch: crate::app::input::touch::Pinch,
) {
    let zoom = renderer.tactical_zoom(screen);
    // Not under an open in-game menu, and only when the fingers started over
    // the battlefield: fingers on the sidebar, its panels or a black bar
    // beside the frame leave the map.
    if blocked
        || !pinch_starts_on_battlefield(
            zoom,
            tactical_viewport_px(
                platform,
                renderer,
                screen,
                world.sidebar_layout_spec,
                settings,
            ),
            pinch.origin,
        )
    {
        return;
    }
    let pinch = if cfg!(target_os = "android") && settings.pinch_zoom() {
        pinch
    } else {
        crate::app::input::touch::Pinch {
            scale: 1.0,
            ..pinch
        }
    };
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    // Solve at the distance the camera will actually keep.
    let floor = minimum_zoom(platform, input, world, settings, sw, sh);
    pinch_view(input, zoom, pinch, floor);
    clamp_camera_to_playable_area(platform, renderer, input, world, settings, sw, sh);
}

/// Whether a two-finger gesture that started at window pixel `origin` began
/// over the battlefield (`battlefield`, in frame pixels). At an Options zoom
/// or frame shape that leaves black bars, a start on a bar is outside:
/// `ZoomGeometry::window_to_source` clamps into the frame, so the frame's
/// own rectangle is tested first.
// Its caller is the touch handler, which Linux builds without.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn pinch_starts_on_battlefield(
    zoom: Option<crate::ui::main_menu_dialogs::options::ZoomGeometry>,
    battlefield: (u32, u32, u32, u32),
    origin: winit::dpi::PhysicalPosition<f64>,
) -> bool {
    let at = (origin.x as f32, origin.y as f32);
    zoom.map_or_else(
        || viewport_contains(battlefield, at),
        |zoom| {
            let (width, height) = zoom.frame_size();
            viewport_contains((zoom.origin.0, zoom.origin.1, width, height), at)
                && viewport_contains(battlefield, zoom.window_to_source(at.0, at.1))
        },
    )
}

/// Pan by a displacement in physical window pixels. Convert through both
/// the Options frame scale and tactical zoom. Carry any running zoom ease
/// along so that the next frame does not undo the movement.
pub fn pan_window_pixels(input: &mut MatchInputState, frame_scale: f32, dx: f32, dy: f32) {
    let scale = frame_scale * input.zoom_level();
    if !scale.is_finite() || scale <= 0.0 || !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let (x, y) = (dx / scale, dy / scale);
    input.offset_zoom_anchor_world(x, y);
    set_camera_position(input, (input.camera_x() + x, input.camera_y() + y));
}

/// [`apply_touch_pinch`] on the camera alone. The fingers are in window
/// pixels; the Options zoom (`zoom`) scales the match frame the camera's
/// pixels are counted in, so they go into frame pixels first, unclamped: a
/// centroid that crosses a black bar still moves the map on both axes.
// Its caller is the touch handler, which Linux builds without.
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn pinch_view(
    input: &mut MatchInputState,
    zoom: Option<crate::ui::main_menu_dialogs::options::ZoomGeometry>,
    pinch: crate::app::input::touch::Pinch,
    min_zoom: f32,
) {
    let scale = pinch.scale as f32;
    if scale == 1.0 || !scale.is_finite() || scale <= 0.0 {
        pan_window_pixels(
            input,
            zoom.map_or(1.0, |geometry| geometry.scale()),
            (pinch.from.x - pinch.to.x) as f32,
            (pinch.from.y - pinch.to.y) as f32,
        );
        return;
    }
    let frame = |point: winit::dpi::PhysicalPosition<f64>| {
        let point = (point.x as f32, point.y as f32);
        zoom.map_or(point, |zoom| {
            (
                (point.0 - zoom.origin.0 as f32) / zoom.scale(),
                (point.1 - zoom.origin.1 as f32) / zoom.scale(),
            )
        })
    };
    let (from, to) = (frame(pinch.from), frame(pinch.to));
    let zoom = input.zoom_level();
    let world = (
        from.0 / zoom + input.camera_x(),
        from.1 / zoom + input.camera_y(),
    );
    let zoom = (zoom * scale).clamp(min_zoom.min(MAX_ZOOM), MAX_ZOOM);
    input.set_zoom_immediate(zoom);
    set_camera_position(input, (world.0 - to.0 / zoom, world.1 - to.1 / zoom));
}

/// Restore the stock tactical scale when the player turns wheel zoom off.
pub fn reset_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) {
    ease_zoom_to_centre(
        platform,
        renderer,
        screen,
        input,
        sidebar_layout_spec,
        settings,
        1.0,
    );
}

/// VERA: a middle-button press over the battlefield puts the wheel zoom back
/// to the stock 1. gamemd's tactical handler has no middle-button case and no
/// world zoom, so the press does nothing unless the player turned wheel zoom
/// on. Returns whether the press was taken.
pub fn middle_press_resets_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> bool {
    let battlefield =
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings);
    let centring =
        tactical_centring_size(platform, renderer, screen, sidebar_layout_spec, settings);
    middle_press_view_reset(input, battlefield, centring, settings.mouse_wheel_zoom())
}

/// [`middle_press_resets_view_distance`] for a battlefield at `battlefield`
/// in the frame, its centring size (`tactical_centring_size`) and the
/// player's wheel zoom setting.
fn middle_press_view_reset(
    input: &mut crate::app::input::state::MatchInputState,
    battlefield: (u32, u32, u32, u32),
    (width, height): (u32, u32),
    mouse_wheel_zoom: bool,
) -> bool {
    if !mouse_wheel_zoom || !viewport_contains(battlefield, (input.cursor_x(), input.cursor_y())) {
        return false;
    }
    ease_zoom_around(input, [width as f32 / 2.0, height as f32 / 2.0], 1.0);
    true
}

/// Ease the wheel zoom to `zoom` around the battlefield's centre
/// (`animate_zoom` keeps it in place): the reset to 1 and a capture's wheel
/// zoom.
pub fn ease_zoom_to_centre(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
    zoom: f32,
) {
    let (width, height) =
        tactical_centring_size(platform, renderer, screen, sidebar_layout_spec, settings);
    ease_zoom_around(input, [width as f32 / 2.0, height as f32 / 2.0], zoom);
}

/// Start an ease to `zoom` (clamped to the wheel's range) that keeps the
/// world point now at frame pixel `anchor` there (`animate_zoom`).
fn ease_zoom_around(input: &mut MatchInputState, anchor: [f32; 2], zoom: f32) {
    let current = input.zoom_level();
    input.set_zoom_anchor(
        [
            anchor[0] / current + input.camera_x(),
            anchor[1] / current + input.camera_y(),
        ],
        anchor,
    );
    input.set_zoom_target(zoom.clamp(MIN_ZOOM, MAX_ZOOM));
}

/// Whether the cursor is over the battlefield rather than the sidebar column
/// or the bottom command strip, in the frame pixels the cursor uses.
pub fn cursor_over_battlefield(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> bool {
    viewport_contains(
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings),
        input.cursor_position(),
    )
}

/// The battlefield point the player is pointing at now, in world pixels.
pub fn spawn_pointer_world_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
    over_chrome: bool,
    sim_runtime: &SimHost,
) -> Option<(f32, f32)> {
    let pointer = input.pointer_in_window()?;
    // A tap supplies window coordinates even when the hardware mouse is outside.
    if !(platform.pointer.in_client() || touch_owns_pointer(input))
        || !cursor_over_battlefield(
            platform,
            renderer,
            screen,
            input,
            sidebar_layout_spec,
            settings,
        )
    {
        return None;
    }
    if let Some(zoom) = renderer.tactical_zoom(screen) {
        let (width, height) = zoom.frame_size();
        if !platform.pointer.held()
            && !viewport_contains((zoom.origin.0, zoom.origin.1, width, height), pointer)
        {
            return None;
        }
    }
    let (x, y) = input.cursor_position();
    // A floating sidebar (including its radar) can cover the tactical rectangle.
    if viewport_contains(
        crate::app::presentation::sidebar_surface::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            sidebar_layout_spec,
        )
        .column(),
        (x, y),
    ) {
        return None;
    }
    // A live control there, Phobos' superweapon column included.
    if over_chrome || cursor_outside_map(input, sim_runtime) {
        return None;
    }
    Some(screen_point_to_world(input, x, y))
}

/// Whether a point lies inside a viewport in the same coordinate space.
pub fn viewport_contains(
    (left, top, width, height): (u32, u32, u32, u32),
    (x, y): (f32, f32),
) -> bool {
    let (x, y) = (x - left as f32, y - top as f32);
    x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32
}

/// Whether [`animate_zoom`] would leave the zoom and camera as they are.
pub fn zoom_settled(input: &MatchInputState) -> bool {
    input.zoom_level() == input.zoom_target()
}

/// Animate zoom_level toward zoom_target each frame, adjusting the camera so
/// the anchor world point stays at the anchor screen position.
pub fn animate_zoom(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    clock: ZoomClock,
) {
    if zoom_settled(input) {
        return;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let floor = minimum_zoom(platform, input, world, settings, sw, sh);
    let seconds = input.zoom_mut().elapsed(clock);
    let omega = wheel_zoom_omega(settings.wheel_zoom_smoothness());
    advance_zoom_with(input, floor, seconds, omega);
    clamp_camera_to_playable_area(platform, renderer, input, world, settings, sw, sh);
}

#[cfg(test)]
fn advance_zoom(input: &mut MatchInputState, minimum: f32, seconds: f64) {
    let omega = wheel_zoom_omega(
        crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_SMOOTHNESS_DEFAULT,
    );
    advance_zoom_with(input, minimum, seconds, omega);
}

fn advance_zoom_with(
    input: &mut MatchInputState,
    minimum: f32,
    seconds: f64,
    omega: Option<f64>,
) {
    // Limit the destination before moving the anchor. Extra wheel events at
    // the limit must leave the camera still and reverse on the first notch.
    let target = input.zoom_target().clamp(minimum, MAX_ZOOM);
    input.set_zoom_target(target);
    if zoom_settled(input) {
        return;
    }
    let previous = input.zoom_level();
    input.zoom_mut().advance(seconds, omega);
    let zoom = input.zoom_level();
    if previous == zoom {
        return;
    }
    let point = (
        input.zoom_anchor_world()[0] - input.zoom_anchor_screen()[0] / zoom,
        input.zoom_anchor_world()[1] - input.zoom_anchor_screen()[1] / zoom,
    );
    // A zoom step is relative. Keep any keyboard pan already queued for
    // the next camera commit, which moves the anchor along with the view.
    input.set_camera_position(point.0, point.1);
}

/// A jump during a glide (minimap, bookmark or follow) supplies a new
/// focus. Otherwise the next zoom step jumps back to the old cursor.
fn center_view(input: &mut MatchInputState, world: (f32, f32), viewport: (f32, f32)) {
    let point = tactical_camera_top_left(world, viewport.0, viewport.1, input.zoom_level());
    set_camera_position(input, point);
    if !zoom_settled(input) {
        let half = tactical_camera_half_extents(viewport.0, viewport.1, 1.0);
        input.set_zoom_anchor([world.0, world.1], [half.0, half.1]);
    }
}

/// Camera top-left, in world pixels, that puts `world` at the centre of the
/// **tactical** viewport rather than the centre of the window.
///
/// Original UpdateViewport6D8B30 truncates the integer viewport half before
/// subtracting it (6D8B57..6D8B90). Preserve that odd-dimension behavior. VERA's
/// presentation-only zoom divides those window-pixel half-extents into world
/// pixels. Executed controls: fast_scroll.json/camera_save_load.
pub fn tactical_camera_top_left(
    world: (f32, f32),
    tactical_w: f32,
    tactical_h: f32,
    zoom: f32,
) -> (f32, f32) {
    let half = tactical_camera_half_extents(tactical_w, tactical_h, zoom);
    (world.0 - half.0, world.1 - half.1)
}

fn tactical_camera_half_extents(tactical_w: f32, tactical_h: f32, zoom: f32) -> (f32, f32) {
    (
        (tactical_w / 2.0).trunc() / zoom,
        (tactical_h / 2.0).trunc() / zoom,
    )
}

fn tactical_camera_center(
    top_left: (f32, f32),
    tactical_w: f32,
    tactical_h: f32,
    zoom: f32,
) -> (f32, f32) {
    let half = tactical_camera_half_extents(tactical_w, tactical_h, zoom);
    (top_left.0 + half.0, top_left.1 + half.1)
}

/// The tactical viewport, in render-target pixels, as `(x, y, w, h)`.
///
/// The native engine keeps exactly one tactical rect and clips **every**
/// battlefield draw to it: an object intersects its own screen rect with the
/// tactical rect and hands the intersection to its blitter as a clip rect, and
/// the depth and shroud buffers are allocated at the rect's dimensions, not the
/// screen's. The sidebar lives on its own surface that is blitted alongside, so
/// no battlefield pixel can reach the sidebar column even when a sprite,
/// bracket or health bar overhangs the boundary.
///
/// VERA composites the whole frame into one render target, so that guarantee has
/// to come from a scissor rect instead — otherwise the battlefield is drawn
/// across the full window and only *covered* by whatever sidebar art happens to
/// be opaque that frame.
///
pub fn tactical_viewport_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (u32, u32, u32, u32) {
    crate::app::presentation::sidebar_surface::tactical_viewport_px_for_spec(
        platform,
        renderer,
        screen,
        sidebar_layout_spec,
        settings,
    )
}

/// The tactical view's height in world pixels, where a blit clipped to the
/// view ends (`DrawState::fx_params` w).
pub fn tactical_view_height(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> f32 {
    tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings).3 as f32
        / input.zoom_level()
}

/// The tactical dimensions of the current match frame: Active YR's frame less
/// the sidebar column and the bottom strip, at the Sidebar size
/// (`ui::sidebar::SidebarFrame::tactical_size`).
pub fn tactical_viewport_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (u32, u32) {
    // The spectator's whole-map frame has no sidebar: the tactical viewport
    // is the entire dedicated render target, so the scissor covers the map.
    #[cfg(feature = "telemetry-dashboard")]
    if *screen == GameScreen::InGame
        && let Some(size) = renderer.spectator_view_size()
    {
        return size;
    }
    crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        sidebar_layout_spec,
    )
    .tactical_size()
}

/// The frame area the camera centres on, in frame pixels: the battlefield and
/// as much again as it is set in from the frame's corner on each axis, so the
/// area starts at the corner and its middle is the battlefield's.
///
/// The stored camera is the world point shown at the frame's corner, which
/// keeps `world = camera + cursor` and `screen = world - camera` true wherever
/// a layout puts the battlefield. Every conversion between a view centre and
/// the camera takes this size. It is the battlefield's own size when the
/// battlefield starts at the corner, as the original's does.
pub fn tactical_centring_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (u32, u32) {
    let (x, y, width, height) =
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings);
    (width + 2 * x, height + 2 * y)
}

/// The battlefield's top-left corner, in frame pixels.
pub fn tactical_origin_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (x, y, _, _) =
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings);
    (x as i32, y as i32)
}

/// What an overlay laid out in the battlefield's own pixels (its corner at
/// 0, 0) adds to them for a screen-space lane: the world camera the UI shader
/// subtracts, plus the battlefield's corner in the frame.
pub fn battlefield_lane_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> [f32; 2] {
    let (x, y) = tactical_origin_px(platform, renderer, screen, sidebar_layout_spec, settings);
    [input.camera_x() + x as f32, input.camera_y() + y as f32]
}

/// The battlefield's top-left corner in the frame, in world pixels at the
/// view's zoom: the stored camera plus this is the world point shown there.
pub fn tactical_origin_world(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (f32, f32) {
    let (x, y, _, _) =
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings);
    let zoom = input.zoom_level();
    (x as f32 / zoom, y as f32 / zoom)
}

/// The client's tactical battlefield rectangle in world pixels: its top-left
/// corner at the current camera and its extent from the tactical viewport
/// divided by the zoom. Both presentation admission and local-only simulation
/// gates such as Phobos `ShakeIsLocal` read this one rectangle.
pub fn local_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> crate::util::rect::LocalTacticalView {
    let (x, y, width, height) =
        tactical_viewport_px(platform, renderer, screen, sidebar_layout_spec, settings);
    crate::util::rect::LocalTacticalView::from_viewport(
        [input.camera_x(), input.camera_y()],
        [x, y, width, height],
        input.zoom_level(),
    )
}

/// World-pixel position of the cell centre at its base level. The radar
/// shortcut uses this even on slopes.
///
/// gamemd's camera-set builds the cell-centre lepton coordinate `(cell << 8) +
/// 0x80` on both axes and projects it. VERA's reproduction of that same point is
/// `util::lepton::lepton_to_screen` at the cell centre, which is the centre of
/// the cell's diamond: `iso_to_screen + (TILE_WIDTH/2, TILE_HEIGHT/2)`. Both
/// half-tiles are needed because `iso_to_screen` anchors the north-west corner
/// of the tile's diamond bounding box, and the projected cell coordinate sits
/// half a tile east and half a tile south of it.
///
/// Keeping this identical to the entity projection is the whole contract:
/// centring on a cell has to put a unit standing there at the tactical centre,
/// and `centring_lands_a_unit_on_that_cell_at_the_tactical_centre` fails the
/// moment the two drift apart.
pub fn cell_centre_world_point(rx: u16, ry: u16, z: u8) -> (f32, f32) {
    let (nw_x, nw_y) = terrain::iso_to_screen(rx, ry, z);
    (
        nw_x + terrain::TILE_WIDTH / 2.0,
        nw_y + terrain::TILE_HEIGHT / 2.0,
    )
}

/// The view centre `CenterViewCommandClass` picks for a selection, in absolute
/// leptons. `None` when nothing is selected.
///
/// `CenterViewCommandClass::Execute` 0x00536E00 bails on an empty selection and
/// otherwise hands off to 0x004AE290, which is this reduction:
///
/// 1. Sum every selected object's coordinate (`+0x9C`, `+0xA0`, `+0xA4`) and
///    divide by the count — the plain centroid.
/// 2. **For three or more objects only**, find the object farthest from that
///    centroid and average again with it removed: `(sum - outlier) / (n - 1)`.
///    Dropping the straggler is what stops one scout on the far side of the map
///    from dragging the view off the group the player actually looked at.
///
/// Two details of the original are load-bearing and reproduced exactly.
/// `CoordStruct__Distance3D` 0x0041C380 truncates `sqrt(dx²+dy²+dz²)` to an
/// integer before the comparison, and the comparison is a strict `<` against the
/// running best, so objects whose distances truncate to the same lepton tie and
/// the earliest in selection order wins. And the running best starts at zero
/// with the outlier initialised to the origin, so a 3+ selection whose objects
/// all sit exactly on the centroid never replaces it and divides the full sum by
/// `n - 1` — a native quirk that lands the view off the group. It needs every
/// object on the identical lepton coordinate, which stacking rules make
/// unreachable in ordinary play; it is reproduced rather than silently repaired.
pub fn selection_view_centre_leptons(coords: &[(i32, i32, i32)]) -> Option<(i32, i32, i32)> {
    let count = i32::try_from(coords.len()).ok().filter(|n| *n > 0)?;
    // A 20,000-unit selection can exceed a 32-bit sum on either map
    // axis. Keep the full sums through the second average as well.
    let mut sum = (0i64, 0i64, 0i64);
    for &(x, y, z) in coords {
        sum.0 += i64::from(x);
        sum.1 += i64::from(y);
        sum.2 += i64::from(z);
    }
    let average = |(x, y, z): (i64, i64, i64), n: i32| {
        let divisor = i64::from(n);
        Some((
            i32::try_from(x / divisor).ok()?,
            i32::try_from(y / divisor).ok()?,
            i32::try_from(z / divisor).ok()?,
        ))
    };
    let mean = average(sum, count)?;
    if count <= 2 {
        return Some(mean);
    }

    let mut best_distance = 0i32;
    let mut outlier = (0i32, 0i32, 0i32);
    for &coord in coords {
        let distance = crate::util::native_x87::distance_3d_leptons(
            [mean.0, mean.1, mean.2],
            [coord.0, coord.1, coord.2],
        );
        if best_distance < distance {
            best_distance = distance;
            outlier = coord;
        }
    }

    sum.0 -= i64::from(outlier.0);
    sum.1 -= i64::from(outlier.1);
    sum.2 -= i64::from(outlier.2);
    average(sum, count - 1)
}

/// Put an absolute lepton coordinate at the centre of the tactical viewport.
///
/// `TacticalClass__SetViewToCoordInstant` takes the whole coordinate, so the
/// centre keeps both its sub-cell offset and its **Z**: the Z runs through
/// `Tactical__AdjustForZ`, and dropping it would miss by 15 px per elevation
/// level and by 216 px on an aircraft at the stock `FlightLevel` of 1500.
pub fn center_camera_on_lepton_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    lepton_x: i32,
    lepton_y: i32,
    lepton_z: i32,
) {
    let world_pt = crate::util::lepton::absolute_leptons_to_screen(lepton_x, lepton_y, lepton_z);
    center_camera_on_world_point(platform, renderer, screen, input, world, settings, world_pt);
}

pub fn center_camera_on_world_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    world_pt: (f32, f32),
) {
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    center_view(input, world_pt, (tactical_w as f32, tactical_h as f32));
    clamp_camera_to_playable_area(platform, renderer, input, world, settings, sw, sh);
}

/// Home7315A0: use the shared SetView6D6070 owner, then clear the Follow
/// pair through the input owner (4AEB30 at731826), even without a target.
/// Refresh an armed building's foundation (4A91B0 at73181A) after SetView.
pub fn apply_home_camera(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    coord: Option<[i32; 3]>,
) {
    if let Some([x, y, z]) = coord {
        center_camera_on_lepton_point(
            platform, renderer, screen, input, world, settings, x, y, z,
        );
    }
    update_building_placement_preview(
        platform,
        renderer,
        screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
    input.clear_follow_target();
    // A complete redraw (`0x00731832`): the move keeps the Z seed.
    renderer.native_z_seed.complete_redraw();
}

/// `CenterView` (Numpad 5 in the stock archive): snap the tactical view onto the
/// current selection. Nothing selected means nothing happens.
pub fn center_view_on_selection(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let ordered = crate::app::input::dispatch::selected_stable_ids_in_order(
        world.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, world.sim_runtime.rules()),
        input.selection_order(),
        input.selection_order_pending(),
    );
    let coords: Vec<(i32, i32, i32)> = {
        let Some(sim) = world.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        ordered
            .iter()
            .filter_map(|id| sim.entities().get_with_status(*id))
            .map(|(entity, status)| entity_lepton_coord(sim, entity, status.on_bridge()))
            .collect()
    };
    let Some((cx, cy, cz)) = selection_view_centre_leptons(&coords) else {
        return;
    };
    center_camera_on_lepton_point(
        platform, renderer, screen, input, world, settings, cx, cy, cz,
    );
    // Every caller asks for a complete redraw next (`0x00536688`,
    // `0x00536AF8`, `0x00536E1A`, `0x007314AA`), so the move keeps the Z seed.
    renderer.native_z_seed.complete_redraw();
}

/// `Follow` (F): latch the camera onto the selection, or let it go.
///
/// `FollowCommandClass::Execute` 0x00537A10 is a toggle with a bias toward
/// releasing: with nothing selected, or while already following anything at all,
/// it clears the `DisplayClass` pair; only an idle camera plus a live selection
/// latches, and it latches the FIRST object in the selection array rather than
/// anything nearer the cursor.
pub fn toggle_follow_target(
    input: &mut MatchInputState,
    sim_runtime: &SimHost,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
) {
    let already_following = input.follow_target().is_some();
    let first_selected = crate::app::input::dispatch::selected_stable_ids_in_order(
        sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules()),
        input.selection_order(),
        input.selection_order_pending(),
    )
    .first()
    .copied();
    input.set_follow_target(match first_selected {
        Some(id) if !already_following => Some(id),
        _ => None,
    });
}

/// Drive the follow camera for this tick.
///
/// Native hangs this off the very end of `LogicClass__PerTickUpdate`
/// 0x0055B6B8, after every object, factory and house has updated: read the
/// follow object and snap the view straight onto its coordinate. There is no
/// easing and no dead zone, so the followed unit stays pinned to the centre and
/// the player cannot scroll away while the latch is held.
///
/// The pair is cleared from two lifecycle points — `ObjectClass__Detach_All`
/// 0x005F5306 and `ObjectClass__Deselect` 0x005F4513 — so the camera is handed
/// back when the followed object dies, leaves the selection, or runs
/// Detach_All in this Logic visit while it lives on (a cloaking submarine)
/// or a Deselect (a logic Select's Unselect_All, or Limbo as in an Ares rubble
/// kick-out) drops it before a later Select in the same visit selects it
/// again ([`LifecycleOutput::FollowReleased`] in `outputs`).
///
/// [`LifecycleOutput::FollowReleased`]: crate::sim::world::LifecycleOutput::FollowReleased
pub fn update_follow_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    outputs: &[crate::sim::world::LifecycleOutput],
) {
    let Some(id) = input.follow_target() else {
        return;
    };
    if outputs.contains(&crate::sim::world::LifecycleOutput::FollowReleased { stable_id: id }) {
        input.clear_follow_target();
        return;
    }
    let coord = world
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .and_then(|sim| {
            sim.entities()
                .get_with_status(id)
                .filter(|(_, status)| status.is_object_alive() && sim.entities().is_selected(id))
                .map(|(entity, status)| entity_lepton_coord(sim, entity, status.on_bridge()))
        });
    let Some((x, y, z)) = coord else {
        input.clear_follow_target();
        return;
    };
    center_camera_on_lepton_point(platform, renderer, screen, input, world, settings, x, y, z);
}

/// An entity's absolute lepton coordinate, the VERA equivalent of the native
/// object's `+0x9C`/`+0xA0`/`+0xA4` triple.
/// The Z is the composed world height, not the terrain level: a Kirov at the
/// stock `FlightLevel` sits about six cells up in coordinate space, and the
/// straggler search is a 3D distance, so feeding it ground height would drop a
/// different object and move the centre on X and Y as well as Y-by-Z.
fn entity_lepton_coord(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
) -> (i32, i32, i32) {
    let coord = crate::sim::movement::ground_pose::object_location(
        entity,
        on_bridge,
        sim.resolved_terrain(),
    );
    (coord.x, coord.y, coord.z)
}

pub fn center_camera_on_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    rx: u16,
    ry: u16,
) {
    let z = world
        .sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.resolved_terrain())
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level);
    let world_pt = cell_centre_world_point(rx, ry, z);
    center_camera_on_world_point(platform, renderer, screen, input, world, settings, world_pt);
}

pub fn clamp_camera_to_playable_area(
    platform: &PlatformState,
    _renderer: &RendererState,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    sw: f32,
    sh: f32,
) {
    // The whole-map spectator owns the camera and the zoom: it frames one fixed
    // world rectangle at a fixed zoom, and the clamp would re-centre an
    // oversized view on the playable area, moving the picture off the rectangle
    // the stream crops to.
    #[cfg(feature = "telemetry-dashboard")]
    if _renderer.spectator_view_size().is_some() {
        return;
    }
    let minimum = if input.zoom_level() < 1.0 || input.zoom_target() < 1.0 {
        minimum_zoom(platform, input, world, settings, sw, sh)
    } else {
        1.0
    };
    input.set_zoom_level(input.zoom_level().clamp(minimum, MAX_ZOOM));
    input.set_zoom_target(input.zoom_target().clamp(minimum, MAX_ZOOM));
    let (camera_x, camera_y) = clamp_camera_point_for_state(
        platform,
        input,
        world,
        settings,
        (input.camera_x(), input.camera_y()),
        sw,
        sh,
    );
    input.set_camera_position(camera_x, camera_y);
}

/// The playable rectangle can change during a mission or a window resize.
/// Count just the battlefield, including layouts with a left or top inset.
fn minimum_zoom(
    platform: &PlatformState,
    _input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    sw: f32,
    sh: f32,
) -> f32 {
    #[cfg(feature = "video")]
    if let Some(zoom) = _input.zoom_floor_override() {
        return zoom;
    }
    if platform.capture.map_picture() {
        return MIN_ZOOM;
    }
    let area = match world.sim_runtime.runtime() {
        Some(runtime) => runtime
            .view()
            .playfield_authority()
            .0
            .map(tactical_scroll_rect),
        None => world.terrain_rect,
    };
    let Some((_, _, width, height)) = area else {
        return 0.5;
    };
    let (ox, oy, w, h) = camera_viewport(platform, world, settings, sw, sh);
    whole_map_zoom_for((ox as f32, oy as f32), (w as f32, h as f32), (width, height))
}

fn camera_viewport(
    platform: &PlatformState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    sw: f32,
    sh: f32,
) -> (u32, u32, u32, u32) {
    crate::app::presentation::sidebar_surface::sidebar_frame_for(
        platform,
        settings,
        world.sidebar_layout_spec,
        sw as u32,
        sh as u32,
    )
    .tactical_rect()
}

/// The current normalized MapClass LocalSize and its revision, read from the
/// simulation for every consumer, so trigger action 0x28 and a restored
/// timeline reach the minimap's `(bounds, revision)` gate on its next frame.
pub fn playfield_presentation_authority(
    sim_runtime: &SimHost,
) -> (Option<crate::map::playfield::PlayfieldBounds>, u64) {
    // Non-match renderer fixtures have no MapClass authority.
    sim_runtime
        .runtime()
        .map_or((None, 0), |runtime| runtime.view().playfield_authority())
}

fn clamp_camera_point_for_state(
    platform: &PlatformState,
    input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    point: (f32, f32),
    sw: f32,
    sh: f32,
) -> (f32, f32) {
    // VERA-only: a map picture puts the camera where a map's own preview
    // shows, which can reach rows past the playable area's edges.
    if platform.capture.map_picture() {
        return point;
    }
    let (origin_x, origin_y, viewport_w, viewport_h) =
        camera_viewport(platform, world, settings, sw, sh);
    let origin = (origin_x as f32, origin_y as f32);
    let viewport = (viewport_w as f32, viewport_h as f32);
    // What has to stay inside the map is the battlefield, which a layout may
    // start further in than the frame's corner, where the stored camera is.
    let zoom = input.zoom_level();
    if let Some(runtime) = world.sim_runtime.runtime() {
        // The radar rectangle enumerates mode-zero cells. Tactical6D8640
        // instead reads the five final MapClass LocalSize fields directly,
        // including its northern headroom. These are distinct consumers of
        // the same map authority, not interchangeable pixel rectangles.
        return runtime
            .view()
            .playfield_authority()
            .0
            .map_or(point, |bounds| {
                clamp_camera_point_to_rect_with_origin(
                    point,
                    tactical_scroll_rect(bounds),
                    origin,
                    viewport,
                    zoom,
                )
            });
    }
    // Renderer fixtures without a simulation clamp to the whole grid.
    let Some(terrain_rect) = world.terrain_rect else {
        return point;
    };
    clamp_camera_point_to_rect_with_origin(point, terrain_rect, origin, viewport, zoom)
}

#[cfg(test)]
fn clamp_camera_point_to_local_bounds(
    point: (f32, f32),
    bounds: crate::map::playfield::PlayfieldBounds,
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    // Oversized views deliberately use VERA's stable centering policy in
    // clamp_camera_point_to_rect instead of native alternating bounds.
    clamp_camera_point_to_rect(point, tactical_scroll_rect(bounds), viewport, zoom)
}

/// The scroll rectangle of Tactical::ClampViewCenter `0x006D8640`, as VERA
/// world `(x, y, width, height)`: the one owner of that extent. Its absolute
/// centre bounds convert to a world top-left through the shared projection's
/// row bias; the viewport/2 terms cancel. Retain x86 wrapping integer
/// arithmetic before presentation conversion. Executed controls include all
/// edges and shifted LocalSize: fast_scroll.json.
pub fn tactical_scroll_rect(
    bounds: crate::map::playfield::PlayfieldBounds,
) -> (f32, f32, f32, f32) {
    let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
    let left = bounds
        .off_fc
        .wrapping_mul(2)
        .wrapping_sub(bounds.base)
        .wrapping_mul(30);
    let top = bounds
        .base
        .wrapping_sub(5)
        .wrapping_add(bounds.off_100.wrapping_mul(2))
        .wrapping_mul(15);
    let width = bounds.off_104.wrapping_mul(60);
    let height = bounds.off_108.wrapping_mul(60).wrapping_add(270) / 2;
    (
        left as f32 + bias.0 + 30.0,
        top as f32 + bias.1,
        width as f32,
        height as f32,
    )
}

/// The world rectangle `(x, y, width, height)` that clamped views of scroll
/// `area` show: every top-left the clamp allows, across the visible extent.
/// It starts 30 px left of the area, the half cell `tactical_scroll_rect`
/// adds back.
fn shown_world_rect(area: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (area.0 - 30.0, area.1, area.2, area.3)
}

/// The world rectangle the tactical camera can show on the loaded map
/// (`shown_world_rect` of its scroll rectangle), or None before a simulation
/// has its LocalSize. Pictures of whole maps (`app::map_picture`) are framed
/// by it.
pub fn tactical_view_area(sim_runtime: &SimHost) -> Option<(f32, f32, f32, f32)> {
    let runtime = sim_runtime.runtime()?;
    let bounds = runtime.view().playfield_authority().0?;
    Some(shown_world_rect(tactical_scroll_rect(bounds)))
}

/// The border is still part of the viewport for zoom and pan gestures, but
/// it has no map target. Use the same rounded camera as the battlefield.
pub fn cursor_outside_map(input: &MatchInputState, sim_runtime: &SimHost) -> bool {
    tactical_view_area(sim_runtime).is_some_and(|area| outside_map(input, area))
}

fn outside_map(input: &MatchInputState, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
    // Match world_block_corner in tactical_a.wgsl (including the integer
    // target-pixel subpixel_offset when zoomed in). The 1/64 pixel shift
    // decides which side owns a pixel exactly on a projected map edge.
    let scale = input.cursor_frame_scale();
    let zoom = input.zoom_level() * scale;
    let shift = if zoom == 1.0 { 0.0 } else { 1.0 / 64.0 };
    let camera = [input.camera_x(), input.camera_y()];
    let rounded = [camera[0].round() + 0.0, camera[1].round() + 0.0];
    let subpixel = crate::render::batch::camera_subpixel_offset(camera, rounded, zoom);
    let outside = |cursor: f32, cam_round: f32, sub: f32, start: f32, extent: f32| {
        // Convert the first covered pixel back to the cursor's space.
        // Multiplying a stored coordinate by 3.5 can lose a pixel to rounding.
        let edge = |world: f32| {
            let projected = (world - cam_round) * zoom + shift + sub;
            (projected - 0.5).ceil() / scale
        };
        cursor < edge(start) || cursor >= edge(start + extent)
    };
    outside(input.cursor_x(), rounded[0], subpixel[0], x, w)
        || outside(input.cursor_y(), rounded[1], subpixel[1], y, h)
}

/// Video-only: fit the entire playable map into one frame and pin the camera
/// to its centre. This framing has its own distance and no extra border.
#[cfg(feature = "video")]
pub fn frame_whole_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
) -> anyhow::Result<()> {
    use anyhow::{Context as _, ensure};

    let (x, y, world_w, world_h) = tactical_view_area(world.sim_runtime)
        .context("the loaded map has no visible area for a whole-map video")?;
    ensure!(
        world_w > 0.0 && world_h > 0.0,
        "the map's visible area is empty"
    );
    let (view_w, view_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        world.sidebar_layout_spec,
        settings,
    );
    ensure!(view_w > 0 && view_h > 0, "the tactical viewport is empty");
    let zoom = (view_w as f32 / world_w).min(view_h as f32 / world_h);
    ensure!(
        zoom.is_finite() && zoom > 0.0,
        "the whole-map zoom is not usable"
    );
    let (cx, cy) = tactical_camera_top_left(
        (x + world_w / 2.0, y + world_h / 2.0),
        view_w as f32,
        view_h as f32,
        zoom,
    );
    input.set_zoom_immediate(zoom);
    input.set_zoom_floor_override(Some(zoom));
    set_camera_position(input, (cx, cy));
    let (sw, sh) = (
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
    );
    clamp_camera_to_playable_area(platform, renderer, input, world, settings, sw, sh);
    Ok(())
}

#[cfg(test)]
fn clamp_camera_point_to_rect(
    point: (f32, f32),
    area: (f32, f32, f32, f32),
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    clamp_camera_point_to_rect_with_origin(point, area, (0.0, 0.0), viewport, zoom)
}

fn clamp_camera_point_to_rect_with_origin(
    point: (f32, f32),
    area: (f32, f32, f32, f32),
    origin: (f32, f32),
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    let (x_min, y_min, area_w, area_h) = shown_world_rect(area);
    // Keep fitting axes strictly inside the playable map at every zoom level.
    // Because the renderer and `outside_map` snap the camera via `round()`,
    // tighten the outer clamp walls to whole world pixels (`ceil` on the near
    // wall, `floor` on the far wall) so fractional-zoom rounding cannot expose
    // a 1 px border sliver at 150%/200% Options zoom or with a left/top inset.
    // At stock zoom 1.0 both bounds are already exact integers. An oversized
    // axis on a genuinely tiny map stays centered even while edge scrolling.
    let clamp_axis = |value: f32, low: f32, extent: f32, origin_px: f32, view_px: f32| {
        let visible = view_px / zoom;
        let low_cam = low - origin_px / zoom;
        if extent <= visible {
            return low_cam + (extent - visible) / 2.0;
        }
        let lo = low_cam.ceil();
        let hi = (low + extent - (origin_px + view_px) / zoom).floor();
        if lo > hi {
            low_cam + (extent - visible) / 2.0
        } else {
            value.clamp(lo, hi)
        }
    };
    let x = clamp_axis(point.0, x_min, area_w, origin.0, viewport.0);
    let y = clamp_axis(point.1, y_min, area_h, origin.1, viewport.1);
    (x, y)
}

fn camera_scroll_direction_allowed(
    platform: &PlatformState,
    input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
    direction: ScrollDir,
    sw: f32,
    sh: f32,
) -> bool {
    if world.terrain_rect.is_none() {
        return true;
    }
    let (dx, dy) = OCTANT_DELTA[scroll_dir_octant(direction)];
    let candidate = (
        input.camera_x() + dx / input.zoom_level(),
        input.camera_y() + dy / input.zoom_level(),
    );
    let clamped =
        clamp_camera_point_for_state(platform, input, world, settings, candidate, sw, sh);
    requested_scroll_survives_clamp((input.camera_x(), input.camera_y()), clamped, direction)
}

fn requested_scroll_survives_clamp(
    current: (f32, f32),
    clamped: (f32, f32),
    direction: ScrollDir,
) -> bool {
    let (dx, dy) = OCTANT_DELTA[scroll_dir_octant(direction)];
    (dx != 0.0 && clamped.0 != current.0) || (dy != 0.0 && clamped.1 != current.1)
}

/// The cursor a right-drag pan shows, or `None` when no pan owns the frame.
///
/// `Some(None)` is the plain pan cursor; `Some(Some(dir))` is the directional
/// variant that says the map cannot scroll any further that way.
///
/// `Tactical_RightDrag_Pan` 0x00693440 ends every engaged frame by probing all
/// four cardinals with a dry-run `Scroll_Map(dir, 1, 0)` and setting one bit per
/// direction that came back blocked — bit index `dir / 2`, so bit 0 = north,
/// 1 = east, 2 = south, 3 = west. It then indexes the 16-entry cursor table at
/// `DAT_0083E790` with that mask and hands the result to the shape setter
/// (`vtable +0x48`). Read out of the binary, that table is:
///
/// ```text
///  mask 0 -> 0x3D    1 (N) -> 0x3E    3 (N|E) -> 0x3F    2 (E) -> 0x40
///  6 (E|S) -> 0x41   4 (S) -> 0x42   12 (S|W) -> 0x43    8 (W) -> 0x44
///  9 (W|N) -> 0x45   every other mask -> 0x3D
/// ```
///
/// So 0x3D is the unconstrained pan shape and 0x3E..0x45 are the eight compass
/// directions in N, NE, E, SE, S, SW, W, NW order. Contradictory masks — north
/// AND south blocked, for instance — fall back to the plain shape rather than
/// picking a diagonal.
pub fn right_drag_pan_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
) -> Option<Option<ScrollDir>> {
    // The gate is the capture, not the latch. Native writes this cursor from
    // INSIDE `Tactical_RightDrag_Pan`, and `ScrollClass__UpdateMouseScrolling`
    // 0x00692F30 only calls that with the capture byte +0x555A set, button 1
    // inactive and button 2 active — which is `right_drag_owns_frame`. Gating on
    // the engaged latch alone would let a left click taken mid-pan strand it set
    // (the left release clears the capture, and the right release then skips its
    // own cleanup), leaving the pan cursor suppressing every other cursor for
    // the rest of the match.
    if !input.tactical_mouse().right_drag_owns_frame() || !input.tactical_mouse().right_pan_engaged {
        return None;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let mut mask: u8 = 0;
    for (bit, dir) in [ScrollDir::N, ScrollDir::E, ScrollDir::S, ScrollDir::W]
        .into_iter()
        .enumerate()
    {
        if !camera_scroll_direction_allowed(platform, input, world, settings, dir, sw, sh) {
            mask |= 1 << bit;
        }
    }
    Some(blocked_mask_to_scroll_dir(mask))
}

/// The compass direction native's 16-entry pan-cursor table assigns to a
/// blocked-direction mask, or `None` for the unconstrained pan shape.
fn blocked_mask_to_scroll_dir(mask: u8) -> Option<ScrollDir> {
    Some(match mask {
        1 => ScrollDir::N,
        3 => ScrollDir::NE,
        2 => ScrollDir::E,
        6 => ScrollDir::SE,
        4 => ScrollDir::S,
        12 => ScrollDir::SW,
        8 => ScrollDir::W,
        9 => ScrollDir::NW,
        _ => return None,
    })
}

/// Whether a touch, not the OS pointer, owns the cursor this frame.
///
/// gamemd's edge scroll assumes a mouse that leaves the band when the hand
/// does. A touch device has none: the mapper parks a synthetic cursor at the
/// last contact, so the band would stay engaged with nothing to carry it away,
/// and a touch pan holds no button, so it cannot hold the tactical capture that
/// freezes the band for native's right-drag pan.
pub fn touch_owns_pointer(input: &crate::app::input::state::MatchInputState) -> bool {
    input.cursor_from_touch() || input.touch_mapper().pan_active()
}

/// Only the camera and its arrow use this position. Keep the real pointer
/// available for clicks and let it cross onto a neighbouring display.
fn edge_scroll_position(
    platform: &PlatformState,
    input: &MatchInputState,
    size: (f32, f32),
    layout: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> (f32, f32) {
    let cursor = input.cursor_position();
    if !cfg!(target_os = "macos")
        || platform.capture.running()
        || input.pointer_in_window().is_none()
    {
        return cursor;
    }
    let edge_x = mac_edge_x(
        cursor.0,
        size.0,
        platform.window.scale_factor() as f32,
        input.cursor_frame_scale(),
    );
    if edge_x == cursor.0 {
        return cursor;
    }
    // The command strip owns its arrow even at the side of the window.
    let frame = crate::app::presentation::sidebar_surface::sidebar_frame_for(
        platform,
        settings,
        layout,
        size.0 as u32,
        size.1 as u32,
    );
    if super::cursor::command_bar_arrow_hit(frame, cursor.0, cursor.1) {
        return cursor;
    }
    (edge_x, cursor.1)
}

/// At a display seam the pointer can pass the last column without ever
/// resting on it. Allow four Mac points at either side, converted to frame
/// pixels. Keep the top and bottom rows at their usual thresholds.
fn mac_edge_x(x: f32, width: f32, backing_scale: f32, frame_scale: f32) -> f32 {
    let band = (4.0 * backing_scale / frame_scale).min(width * 0.25);
    if x < band {
        0.0
    } else if x >= width - band {
        width - 1.0
    } else {
        x
    }
}

/// Cursor coordinates fed to edge-scroll stepping: centered when an unconfined
/// OS pointer has left the client window so active edge motion stops and any
/// existing coast decays cleanly.
fn effective_edge_scroll_cursor(
    pointer_in_window: bool,
    cursor: (f32, f32),
    sw: f32,
    sh: f32,
) -> (f32, f32) {
    if pointer_in_window {
        cursor
    } else {
        (sw * 0.5, sh * 0.5)
    }
}

/// Direction shown by the edge-scroll cursor arrow before tactical border
/// clamping, including coast decay while inside the window and suppressing
/// feedback when outside the window, under touch/drag, or over a planning node.
#[allow(clippy::too_many_arguments)]
fn edge_scroll_cursor_direction(
    pointer_in_window: bool,
    touch_owned: bool,
    panel_dragged: bool,
    planning_hovered: bool,
    cursor: (f32, f32),
    sw: i32,
    sh: i32,
    edge_scroll: &EdgeScrollState,
) -> Option<ScrollDir> {
    if !pointer_in_window || touch_owned || panel_dragged || planning_hovered {
        return None;
    }
    edge_scroll_intent(cursor, sw, sh).or_else(|| edge_scroll.coasting_direction())
}

/// Active edge or coast-decay scroll intent plus whether the tactical clamp
/// removes all requested components. Cursor feedback and motion share this
/// probe, keeping the directional arrow visible while inertia coasts down and
/// suppressing it when the pointer leaves the window or hovers a planning node.
pub fn edge_scroll_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    world: CameraWorld<'_>,
    settings: &RetailOptionsProfile,
) -> Option<(ScrollDir, bool)> {
    // The band is inhibited for motion (`poll_mouse_scroll`), so it must not
    // light its arrow either.
    let pointer_in_window = platform.pointer.in_client() || platform.pointer.held();
    let planning_hovered = crate::app::input::planning_mode::hover_node(
        platform,
        renderer,
        screen,
        input,
        world.sim_runtime,
        world.sidebar_layout_spec,
        world.sim_runtime.rules(),
        settings,
    )
    .is_some();
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let cursor = edge_scroll_position(
        platform,
        input,
        (sw, sh),
        world.sidebar_layout_spec,
        settings,
    );
    let direction = edge_scroll_cursor_direction(
        pointer_in_window,
        touch_owns_pointer(input),
        world.panel_dragged,
        planning_hovered,
        cursor,
        sw as i32,
        sh as i32,
        input.edge_scroll(),
    )?;
    Some((
        direction,
        !camera_scroll_direction_allowed(platform, input, world, settings, direction, sw, sh),
    ))
}

pub fn screen_point_to_world(
    input: &MatchInputState,
    screen_x: f32,
    screen_y: f32,
) -> (f32, f32) {
    crate::app::match_runtime::sim_tick::screen_point_to_world_with_camera(
        (screen_x, screen_y),
        (input.camera_x(), input.camera_y()),
        input.zoom_level(),
    )
}

/// Shared owner for screen-space cursor -> map-cell resolution in the app layer.
///
/// This is the entry point UI/input code should use when starting from screen
/// coordinates and the current camera.
pub fn screen_point_to_world_cell(
    input: &MatchInputState,
    sim_runtime: &SimHost,
    screen_x: f32,
    screen_y: f32,
) -> (u16, u16) {
    let (world_x, world_y) = screen_point_to_world(input, screen_x, screen_y);
    crate::app::match_runtime::sim_tick::world_point_to_cell(
        world_x,
        world_y,
        sim_runtime
            .runtime()
            .and_then(|rt| crate::app::match_runtime::sim_tick::tactical_cells(&rt.simulation)),
    )
}

/// Re-centre the foundation ([`crate::app::match_runtime::sim_tick::FoundationCentre`])
/// through its latch ([`crate::app::input::state::FoundationLatch`]) and refresh
/// the armed building's preview there.
#[allow(clippy::too_many_arguments, reason = "camera preview refresh needs explicit narrow borrows")]
pub fn update_building_placement_preview(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    world: CameraWorld<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    centre: crate::app::match_runtime::sim_tick::FoundationCentre,
) {
    let over_viewport = cursor_over_battlefield(
        platform,
        renderer,
        screen,
        input,
        world.sidebar_layout_spec,
        settings,
    );
    if over_viewport && cursor_outside_map(input, world.sim_runtime) {
        input.clear_building_placement_preview();
        return;
    }
    let cursor_cell = |input: &MatchInputState| {
        screen_point_to_world_cell(input, world.sim_runtime, input.cursor_x(), input.cursor_y())
    };
    let Some(type_id) = input.armed_building_type() else {
        input.clear_building_placement_preview();
        // The world copy beside a lent tick has no Cell heights to pick with.
        if !world.sim_runtime.is_lent()
            && let Some(cell) = centre.cell(
                input.foundation_latch().origin().is_some(),
                over_viewport,
                || cursor_cell(input),
            )
        {
            input.foundation_latch_mut().follow(cell);
        }
        return;
    };
    let cheat_owner = input.cheat_building_owner();
    if cheat_owner.is_none() && input.building_placement_issuer().is_none() {
        // Product-only pointer expiry retains the current type/foundation;
        // it is neither an abandon nor a permission to emit another PLACE.
        // RESIDUAL: `0x004A91B0` reads only the foundation (+0x117C), not the
        // product (+0x11A4), so natively the grid keeps following the cursor
        // after the product expires; here it stays where it was.
        return;
    }
    // The owner's buildings bound the build area (`is_within_build_area`),
    // and the world copy beside a lent tick has no objects: the preview
    // answered before the tick left stands until it is back.
    if world.sim_runtime.is_lent() {
        return;
    }
    let (Some(sim), Some(rules)) = (
        world.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            world.sim_runtime.rules(),
        ),
    ) else {
        input.clear_building_placement_preview();
        return;
    };
    if let Some(owner) = cheat_owner {
        // Remember only the cheat preview's origin while off the battlefield.
        // Its unrestricted visibility must never enter ordinary construction's latch.
        let previous = input.building_placement_preview().map(|p| (p.rx, p.ry));
        let preview = (|| {
            let owner = sim.interner().try_resolve(owner)?;
            let object = rules.object_in_category(crate::rules::object_type::ObjectCategory::Building, type_id)?;
            let (rx, ry) = centre
                .cell(previous.is_some(), over_viewport, || cursor_cell(input))
                .map(|cell| crate::sim::skirmish_cheats::cheat_building_origin(object, cell))
                .or(previous)?;
            let overlays = crate::app::shell_rules::active_overlays(shell_rules, world.sim_runtime.rules());
            crate::sim::production::placement_preview_for_cheat_with_overlays(
                sim, rules, owner, type_id, rx, ry, overlays,
            )
        })();
        input.set_building_placement_preview(preview);
        return;
    }
    let Some(owner) = world.sim_runtime.local_player_owner() else {
        input.clear_building_placement_preview();
        return;
    };
    let (fw, fh, foundation_str) = rules
        .object(type_id)
        .map(|obj| {
            let (w, h) = obj.foundation.dimensions();
            (w, h, obj.foundation.clone())
        })
        .unwrap_or((1, 1, crate::rules::foundation::Foundation::default()));
    // Log at info level once per type_id change so it's visible in console.
    // Process-wide, like the log it throttles.
    static LAST_LOG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let hash: u64 = type_id
        .as_bytes()
        .iter()
        .fold(0u64, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as u64));
    if LAST_LOG.swap(hash, std::sync::atomic::Ordering::Relaxed) != hash {
        log::info!(
            "Placement preview: type={} foundation=\"{}\" → {}x{}",
            type_id,
            foundation_str,
            fw,
            fh,
        );
    }
    let mut latch = *input.foundation_latch();
    // UpdateFoundationCenter4A91B0 takes the cursor's Cell from
    // `RadarClass::Click_Cell_Calc @ 0x00653760` (`0x004A9251`): the
    // tactical ScreenPixelToCell answer this shared inverse ports.
    // UpdateFoundationCenter4A91B0 uses center + the type's active offset.
    // Resolve it before admission/ground/shroud, through the shared owner
    // also used by a fresh LeftUp; rendering consumes the resulting Cells.
    let origin = centre
        .cell(
            latch.origin().is_some(),
            over_viewport,
            || cursor_cell(input),
        )
        .map(|cell| foundation_str.placement_origin_at_cursor(cell));
    let overlays =
        crate::app::shell_rules::active_overlays(shell_rules, world.sim_runtime.rules());
    let preview = latch.place(origin, |(rx, ry)| {
        crate::sim::production::placement_preview_for_owner_with_overlays(
            sim, rules, owner, type_id, rx, ry, overlays,
        )
    });
    *input.foundation_latch_mut() = latch;
    input.set_building_placement_preview(preview);
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn aiming_a_panel_order_keeps_normal_arrow_key_distance() {
        use crate::app::input::state::UnitTarget;
        let mut input = MatchInputState::new(Default::default());
        let world = CameraWorld {
            sim_runtime: &crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test(),
            sidebar_layout_spec: &Default::default(),
            terrain_rect: None,
            scroll_rate: DEFAULT_SCROLL_RATE,
            is_replay: false,
            panel_dragged: false,
        };
        for target in [UnitTarget::ForceFire, UnitTarget::Advance] {
            input.arm_unit_target(target);
            assert_eq!(keyboard_scroll_distance(&input, world), KEY_SCROLL_DISTANCE);
            assert!(input.cancel_unit_target());
        }
    }

    #[test]
    fn tactical_tooltip_gate_reads_focus_rate_independently_of_pending_scroll() {
        let mut pending = PendingCameraScroll::default();
        pending.world_pixels = (21.0, 0.0);
        assert!(!pending.blocks_tactical_tooltip());
        pending.focus.rate_bits = CameraFocus::RATE_BITS[0];
        assert!(
            pending.blocks_tactical_tooltip(),
            "zero target does not bypass693060"
        );
        pending.focus.rate_bits = (-0.0_f32).to_bits();
        assert!(!pending.blocks_tactical_tooltip());
        pending.focus.rate_bits = f32::NAN.to_bits();
        assert!(
            !pending.blocks_tactical_tooltip(),
            "unordered native comparison setsC3"
        );
    }

    const WINDOW_W: f32 = 1024.0;
    const WINDOW_H: f32 = 768.0;
    const SIDEBAR_W: f32 = 168.0;
    const TACTICAL_W: f32 = WINDOW_W - SIDEBAR_W;
    const TACTICAL_H: f32 = WINDOW_H - crate::ui::sidebar::BOTTOM_STRIP_HEIGHT_PX as f32;

    #[test]
    fn pan_distance_on_screen_is_independent_of_both_zooms() {
        for density in [1.0, 2.0, 2.625] {
            for frame in [1.0, 2.0, 2.25] {
                for tactical in [0.5, 1.0, 2.0, 4.0] {
                    let mut input = MatchInputState::new(Default::default());
                    input.set_zoom_immediate(tactical);
                    // A tenth of a second at full stick travel, or the same
                    // physical pixel delta from the pen or two fingers.
                    pan_window_pixels(&mut input, frame, 40.0 * density, -12.0 * density);
                    let to_dp = frame * tactical / density;
                    assert!((input.camera_x() * to_dp - 40.0).abs() < 0.001);
                    assert!((input.camera_y() * to_dp + 12.0).abs() < 0.001);
                }
            }
        }
    }

    /// Screen position the batch shader gives a world point for a camera.
    fn screen_of(world: (f32, f32), camera: (f32, f32), zoom: f32) -> (f32, f32) {
        ((world.0 - camera.0) * zoom, (world.1 - camera.1) * zoom)
    }

    /// Where the production entity path draws a ground unit standing on a cell.
    /// `render::locomotor_visual::ground_screen_position` forwards straight to
    /// this, so it is the same projection a real unit gets.
    fn entity_world_point(rx: u16, ry: u16, z: u8) -> (f32, f32) {
        use crate::util::lepton::{CELL_CENTER_LEPTON, lepton_to_screen};
        lepton_to_screen(rx, ry, CELL_CENTER_LEPTON, CELL_CENTER_LEPTON, z)
    }

    #[test]
    fn bookmark_recall_uses_the_live_ramp_centre_and_keeps_radar_on_the_base_level() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let mut grid = test_grid(21, 2, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = if y == 0 { 2 } else { 7 };
            cell.slope_type = x as u8;
            cell
        });
        for (y, level, half) in [(0, 2, 7.0), (1, 7, 8.0)] {
            for x in 0..=20 {
                let (sx, sy) = cell_centre_world_point(x, y, level);
                let lift = match x {
                    0 | 5..=8 => 0.0,
                    9..=16 => 15.0,
                    _ => half,
                };
                assert_eq!(bookmark_world_point(Some(&grid), x, y), (sx, sy - lift));
            }
        }
        let mut slots = ViewBookmarks::default();
        slots.seed_all(1, 0);
        let cell = grid.cell_mut_for_test(1, 0).unwrap();
        cell.level = 14;
        cell.slope_type = 9;
        cell.has_bridge_deck = true;
        cell.bridge_deck_level = 18;
        grid.refresh_hot_cells();
        for slot in 0..VIEW_BOOKMARK_SLOTS {
            let (rx, ry) = slots.get(slot).unwrap();
            let (sx, sy) = cell_centre_world_point(rx, ry, 14);
            assert_eq!(bookmark_world_point(Some(&grid), rx, ry), (sx, sy - 15.0));
        }
    }

    #[test]
    fn ramps_with_no_centre_lift_match_flat_ground_at_extended_levels() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let levels = [-3i8, -1, 14, 20, 127];
        let grid = test_grid(5, 5, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = levels[y as usize] as u8;
            cell.slope_type = if x == 0 { 0 } else { x as u8 + 4 };
            cell
        });
        for (y, level) in levels.into_iter().enumerate() {
            for x in 0..5 {
                assert_eq!(
                    bookmark_world_point(Some(&grid), x, y as u16),
                    cell_centre_world_point(x, y as u16, level as u8)
                );
            }
        }
    }

    #[test]
    fn a_bookmark_on_a_ramp_restores_the_cell_for_a_one_tile_foundation() {
        use crate::app::match_runtime::sim_tick::world_point_to_cell;
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let grid = test_grid(120, 110, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = 2;
            cell.slope_type = u8::from((x, y) == (112, 99));
            cell
        });
        let origin = |(x, y)| {
            let cursor = world_point_to_cell(x + 120.0, y - 10.0, Some(&grid));
            crate::rules::foundation::placement_origin_at_cursor("1x1", cursor)
        };
        let bookmark = bookmark_world_point(Some(&grid), 112, 99);
        assert_eq!(bookmark, (390.0, 3158.0));
        assert_eq!(origin(bookmark), (113, 96));
        assert_eq!(origin(cell_centre_world_point(112, 99, 2)), (114, 97));
    }

    #[test]
    fn unusable_bookmark_terrain_keeps_the_cell_projection() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let grid = test_grid(1, 1, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = 4;
            cell.slope_type = u8::MAX;
            cell
        });
        assert_eq!(
            bookmark_world_point(Some(&grid), 0, 0),
            cell_centre_world_point(0, 0, 4)
        );
        for terrain in [None, Some(&grid)] {
            assert_eq!(
                bookmark_world_point(terrain, u16::MAX, 123),
                cell_centre_world_point(u16::MAX, 123, 0)
            );
        }
    }

    #[test]
    fn selection_centre_stays_with_large_armies_on_colossal_maps() {
        // All three rectangles have centre (550, 500) in cell units.
        // The corners tie. Reversing selection changes which corner is removed.
        for (width, y, reversed_y) in [
            (100, 128_001, 127_998),
            (160, 128_000, 127_999),
            (200, 128_000, 127_999),
        ] {
            let left = 550 - width / 2;
            let mut army: Vec<_> = (450..550)
                .flat_map(|row| {
                    (left..left + width).map(move |x| (x * 256 + 128, row * 256 + 128, 0))
                })
                .collect();
            assert_eq!(
                selection_view_centre_leptons(&army),
                Some((140_801, y, 0)),
                "width {width}"
            );
            army.reverse();
            assert_eq!(
                selection_view_centre_leptons(&army),
                Some((140_798, reversed_y, 0)),
                "width {width}, reversed"
            );
        }
    }

    #[test]
    fn selection_centre_keeps_signed_rounding_and_distance_ties() {
        let centre = selection_view_centre_leptons;
        assert_eq!(centre(&[]), None);
        assert_eq!(centre(&[(5, 6, 7)]), Some((5, 6, 7)));
        assert_eq!(centre(&[(-4, 2, 1), (1, 3, 8)]), Some((-1, 2, 4)));
        // The first and last distances tie after whole-lepton truncation.
        assert_eq!(
            centre(&[(257, 0, 0), (130, 0, 0), (0, 0, 0)]),
            Some((65, 0, 0))
        );
        assert_eq!(
            centre(&[(0, 0, 800), (0, 0, 0), (256, 0, 0)]),
            Some((128, 0, 0))
        );
        assert_eq!(centre(&[(6, 8, 10); 3]), Some((9, 12, 15)));
    }

    #[test]
    fn centring_lands_a_unit_on_that_cell_at_the_tactical_centre() {
        // The invariant that matters: put a unit on a cell, centre on that cell,
        // and the unit must sit at the tactical viewport's centre. Anchoring the
        // camera anywhere else -- window centre, or the tile diamond's centre --
        // fails this.
        for (rx, ry, z) in [(10_u16, 10_u16, 0_u8), (0, 0, 0), (37, 12, 3), (63, 1, 2)] {
            let unit = entity_world_point(rx, ry, z);
            let camera = tactical_camera_top_left(
                cell_centre_world_point(rx, ry, z),
                TACTICAL_W,
                TACTICAL_H,
                1.0,
            );
            let (sx, sy) = screen_of(unit, camera, 1.0);
            assert!(
                (sx - TACTICAL_W / 2.0).abs() < 1e-3,
                "cell ({rx},{ry},z={z}): sx {sx}"
            );
            assert!(
                (sy - TACTICAL_H / 2.0).abs() < 1e-3,
                "cell ({rx},{ry},z={z}): sy {sy}"
            );
        }
    }

    /// The centring target IS the tile diamond's centre, because that is where
    /// gamemd projects a cell's coordinate and therefore where it draws a unit
    /// standing on that cell.
    ///
    /// This test previously asserted the opposite — that the target was the tile
    /// row, 15 px above the diamond centre — and it was right about the *code*
    /// and wrong about the *engine*: the entity projection it was checked
    /// against was itself half a tile high, so both sides agreed on the wrong
    /// row. With the entity anchor now on the diamond centre, the target follows
    /// it there. The invariant the pair really encodes is the assertion below
    /// that the two are equal; the literals are the hand-walked fixture.
    #[test]
    fn centring_target_is_the_tile_diamond_centre_where_a_unit_stands() {
        // Hand-walked fixture: cell (10, 10) at ground level.
        //   iso_to_screen        = (30*(10-10) - 30, 15*(10+10) + 15) = (-30, 315)
        //   diamond centre       = iso_to_screen + (30, 15)           = (  0, 330)
        assert_eq!(cell_centre_world_point(10, 10, 0), (0.0, 330.0));
        assert_eq!(
            cell_centre_world_point(10, 10, 0),
            entity_world_point(10, 10, 0),
            "centring on a cell must target exactly where a unit on it is drawn"
        );

        let camera = tactical_camera_top_left(
            cell_centre_world_point(10, 10, 0),
            TACTICAL_W,
            TACTICAL_H,
            1.0,
        );
        // Tactical rect is 1024 - 168 = 856 wide, so its centre is x = 428.
        assert_eq!(camera, (-428.0, -38.0));
        // Guard against the pre-fix behaviour, which anchored on the window
        // centre and put the target 84 px east of the tactical centre.
        assert_ne!(camera.0, 0.0 - WINDOW_W / 2.0);
    }

    // -- edge scroll ---------------------------------------------------------

    const VIEW_W: i32 = 1024;
    const VIEW_H: i32 = 768;
    /// Stock `[Options] ScrollRate` default (0 fastest .. 6 slowest).
    const DEFAULT_SCROLL_RATE: u32 = 3;

    fn state() -> EdgeScrollState {
        EdgeScrollState::default()
    }

    /// A slow pass owes the time it missed up to the cap, time the camera
    /// could not move is not owed, and a view follow or a cinematic pan holds
    /// moves only with the game frame.
    #[test]
    fn scroll_steps_owe_slow_passes_but_not_time_out_of_play() {
        let mut clock = EdgeScrollState::default();
        let mut take = |units: f64, admitted, view_held, game_frame| {
            let now_us = (units * SCROLL_STEP_US as f64) as u64;
            clock.take_scroll_steps(now_us, admitted, view_held, game_frame)
        };
        assert_eq!(take(100.0, true, false, false), ScrollSteps::Whole);
        assert_eq!(take(100.0, true, false, true), ScrollSteps::None);
        assert_eq!(take(102.5, true, false, false).owed(), 2.5);
        assert_eq!(
            take(112.0, true, false, false).owed(),
            8.0,
            "the speed holds past the cap"
        );
        assert_eq!(take(200.0, false, false, false), ScrollSteps::None);
        assert_eq!(
            take(201.0, true, false, false).owed(),
            1.0,
            "time in a menu is not owed"
        );
        assert_eq!(take(202.0, true, true, false), ScrollSteps::None);
        assert_eq!(take(203.0, true, true, true), ScrollSteps::Whole);
    }

    #[test]
    fn follow_blocks_edge_motion_during_a_frame_and_discards_old_coast() {
        let mut input = MatchInputState::new(Default::default());
        let edge = |state: &mut EdgeScrollState| {
            edge_scroll_step_with_context(
                state,
                ((VIEW_W - 1) as f32, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                DEFAULT_SCROLL_MULTIPLIER,
                false,
                true,
                0,
            )
        };
        let first = edge(input.edge_scroll_mut());
        assert!(first.0 > 0.0);
        input.edge_scroll_mut().mouse_step = Some((0, first));
        input.edge_scroll_mut().mouse_carry = (0.4, 0.0);
        input.pending_camera_scroll_mut().request((21.0, 0.0));
        input.set_follow_target(Some(7));

        // The view can be drawn before a threaded frame returns. A whole
        // pan here would shift the view for that picture, then snap back.
        let frame = take_scroll_steps(&mut input, true, true, true);
        assert_eq!(frame, ScrollSteps::ZoomOnly);
        assert_eq!(frame.owed(), 1.0, "watcher zoom still advances");
        input.press_held_key(winit::keyboard::KeyCode::ArrowRight);
        let world = CameraWorld {
            sim_runtime: &crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test(),
            sidebar_layout_spec: &Default::default(),
            terrain_rect: None,
            scroll_rate: DEFAULT_SCROLL_RATE,
            is_replay: false,
            panel_dragged: false,
        };
        queue_keyboard_scroll(&mut input, world, false, frame);
        assert!(input.pending_camera_scroll().is_idle());
        assert_eq!(
            take_scroll_steps(&mut input, true, true, false),
            ScrollSteps::None
        );
        assert!(input.edge_scroll().coasting_direction().is_none());
        assert!(input.edge_scroll().mouse_step.is_none());
        assert_eq!(input.edge_scroll().mouse_carry, (0.0, 0.0));

        input.clear_follow_target();
        assert_eq!(edge(input.edge_scroll_mut()), first);
    }

    #[test]
    fn follow_leaves_stopped_frames_and_cinematic_pans_alone() {
        let mut input = MatchInputState::new(Default::default());
        input.set_follow_target(Some(7));
        assert_eq!(
            take_scroll_steps(&mut input, true, false, false),
            ScrollSteps::Whole
        );
        assert_eq!(
            take_scroll_steps(&mut input, false, true, true),
            ScrollSteps::None
        );
        input.clear_follow_target();
        let focus = &mut input.pending_camera_scroll_mut().focus;
        focus.target = [10, 10];
        focus.rate_bits = CameraFocus::RATE_BITS[0];
        assert_eq!(
            take_scroll_steps(&mut input, true, true, true),
            ScrollSteps::Whole
        );
        assert_eq!(
            take_scroll_steps(&mut input, true, true, false),
            ScrollSteps::None
        );
    }

    #[test]
    fn mac_edge_band_handles_both_sides_of_a_display_seam_at_each_scale() {
        use crate::ui::main_menu_dialogs::options::{FrameShape, ZoomGeometry};

        let mut input = MatchInputState::new(Default::default());
        for (backing, percent) in [(1.0, 100), (2.0, 100), (2.0, 150), (2.0, 200)] {
            let zoom = ZoomGeometry::new(1800, 1200, percent, FrameShape::Window);
            let size = (zoom.src_width as f32, zoom.src_height as f32);
            let band = 4.0 * backing;
            for (point, expected) in [
                ((band - 0.5, 600.0), Some(ScrollDir::W)),
                ((band, 600.0), None),
                ((1800.0 - band, 600.0), Some(ScrollDir::E)),
                ((1800.0 - band - 0.5, 600.0), None),
                ((900.0, band - 0.5), None),
                ((900.0, 1200.0 - band), None),
                ((900.0, 0.0), Some(ScrollDir::N)),
                ((900.0, 1199.0), Some(ScrollDir::S)),
                ((2.0, 2.0), Some(ScrollDir::NW)),
                ((1800.0 - 168.0 * zoom.scale(), 600.0), None),
            ] {
                input.set_cursor_from_window(point, Some(zoom), false);
                let x = mac_edge_x(
                    input.cursor_x(),
                    size.0,
                    backing,
                    input.cursor_frame_scale(),
                );
                let cursor = (x, input.cursor_y());
                assert_eq!(
                    edge_scroll_intent(cursor, size.0 as i32, size.1 as i32),
                    expected,
                    "point {point:?}, scale {backing}, zoom {percent}"
                );
                assert_eq!(input.pointer_in_window(), Some(point));
            }
        }
    }

    #[test]
    fn only_live_mac_pointer_events_widen_the_scroll_edge() {
        use crate::app::persistence::options_profile::RETAIL_SHELL_SIZE;
        use crate::app::state::PlatformWindow;
        use winit::dpi::PhysicalSize;

        let size = PhysicalSize::new(800, 600);
        let near = (3.0, 300.0);
        for capture in [None, Some(size)] {
            let platform = PlatformState::new(
                PlatformWindow::headless(size),
                false,
                capture,
                RETAIL_SHELL_SIZE,
                "test",
                "test".into(),
            );
            let mut input = MatchInputState::new(Default::default());
            input.set_cursor_from_window(near, None, false);
            let sample = |input: &MatchInputState| {
                edge_scroll_position(
                    &platform,
                    input,
                    (800.0, 600.0),
                    &Default::default(),
                    &Default::default(),
                )
            };
            let sampled = sample(&input);
            let widened = cfg!(target_os = "macos") && capture.is_none();
            assert_eq!(sampled, if widened { (0.0, 300.0) } else { near });
            assert_eq!(input.cursor_position(), near, "clicks use the real point");
            input.reset_window_cursor_motion();
            assert_eq!(sample(&input), near);
            // The command bar owns the arrow over its buttons, including
            // the rows just above the original bottom edge.
            for point in [(300.0, 597.0), (3.0, 580.0)] {
                input.set_cursor_from_window(point, None, false);
                assert_eq!(sample(&input), point);
            }
        }
    }

    #[test]
    fn mac_edge_band_moves_and_shows_the_arrow_only_inside_the_window() {
        let size = (800.0, 600.0);
        let near = (3.0, 300.0);
        assert_eq!(edge_scroll_intent(near, 800, 600), None);
        let cursor = (mac_edge_x(near.0, size.0, 1.0, 1.0), near.1);
        for inside in [false, true] {
            let mut edge = state();
            let direction =
                edge_scroll_cursor_direction(inside, false, false, false, cursor, 800, 600, &edge);
            assert_eq!(direction, inside.then_some(ScrollDir::W));
            let movement = edge_scroll_step_with_context(
                &mut edge,
                effective_edge_scroll_cursor(inside, cursor, size.0, size.1),
                800,
                600,
                DEFAULT_SCROLL_RATE,
                DEFAULT_SCROLL_MULTIPLIER,
                false,
                true,
                0,
            );
            assert_eq!(movement, if inside { (-1.0, 0.0) } else { (0.0, 0.0) });
        }
    }

    #[test]
    fn item82_uncaptured_rmb_caps_edge_speed_at_thirteen() {
        let mut st = state();
        st.coast_level = 7;
        let (dx, dy) = edge_scroll_step_with_context(
            &mut st,
            ((VIEW_W - 1) as f32, 300.0),
            VIEW_W,
            VIEW_H,
            0,
            DEFAULT_SCROLL_MULTIPLIER,
            true,
            true,
            0,
        );
        assert_eq!((dx, dy), (13.0, 0.0));
    }

    #[test]
    fn item82_edge_distance_uses_loaded_scroll_multiplier() {
        let mut st = state();
        assert_eq!(
            edge_scroll_step_with_context(
                &mut st,
                ((VIEW_W - 1) as f32, 300.0),
                VIEW_W,
                VIEW_H,
                DEFAULT_SCROLL_RATE,
                0.125,
                false,
                true,
                0,
            ),
            (2.0, 0.0),
        );
    }

    // Shared clamp coverage comes from the original executable's retained
    // camera/focus sequences in fast_scroll_tests. The previous hand-derived
    // rectangle test certified an extra15px southern inset that native lacks.

    // -- right-drag pan ------------------------------------------------------

    /// A left click taken mid-pan ends the pan cursor but must NOT rewrite the
    /// threshold latch, because the right release reads that latch to decide
    /// whether to run its cancel ladder.
    #[test]
    fn a_left_release_mid_pan_ends_the_pan_but_keeps_the_threshold_latch() {
        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        mouse.right_threshold_crossed = true;
        mouse.right_pan_engaged = true;
        assert!(mouse.right_drag_owns_frame());

        // Left press is swallowed by the shared capture byte but still recorded.
        assert!(!mouse.begin_left_press());
        assert!(!mouse.right_drag_owns_frame(), "left freezes the pan");

        // Left release takes the capture, so the pan can no longer own a frame.
        assert!(mouse.end_left_press());
        assert!(!mouse.captured);
        assert!(!mouse.right_drag_owns_frame());
        assert!(
            mouse.right_threshold_crossed,
            "the threshold latch survives; the right-release cancel ladder reads it"
        );

        // A second left press re-takes the capture. The right release that
        // follows must still see a crossed threshold and stay silent — clearing
        // the latch above would have made it drop the whole selection.
        assert!(mouse.begin_left_press());
        assert!(mouse.captured);
        assert!(mouse.right_threshold_crossed);
    }

    /// The four press/release orderings of a two-button chord, against the one
    /// shared capture byte. Both press cases refuse to arm while it is set, and
    /// the left release runs its body whenever it is set, whichever button set
    /// it — so the release still fires after a swallowed press.
    #[test]
    fn one_capture_byte_arbitrates_both_buttons_across_all_four_orderings() {
        // Baseline: an uncontested left click arms and then releases.
        let mut mouse = TacticalMouseState::default();
        assert!(mouse.begin_left_press());
        assert!(mouse.captured);
        assert!(mouse.end_left_press());
        assert!(!mouse.captured);

        // R-down, L-down, L-up, R-up. The left press is swallowed, but its
        // release still runs the body and takes the capture away from the pan.
        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        assert!(!mouse.begin_left_press());
        assert!(mouse.left_held, "the live button byte is recorded anyway");
        assert!(!mouse.right_drag_owns_frame(), "left freezes the pan");
        assert_eq!(mouse.right_anchor, (100.0, 100.0), "anchor is untouched");
        assert!(mouse.end_left_press());
        assert!(!mouse.captured);

        // R-down, L-down, R-up, L-up. The right release already cleared the
        // byte, so the trailing left release does nothing at all.
        let mut mouse = TacticalMouseState {
            right_held: true,
            ..Default::default()
        };
        mouse.begin_right_drag((100.0, 100.0));
        assert!(!mouse.begin_left_press());
        mouse.right_held = false;
        mouse.release();
        assert!(!mouse.end_left_press());

        // L-down, R-down, L-up. The right press finds the byte set, so it is
        // swallowed and records no anchor; the left release still owns the
        // ending and hands the byte back.
        let mut mouse = TacticalMouseState::default();
        assert!(mouse.begin_left_press());
        mouse.right_held = true;
        if mouse.press_may_arm() {
            mouse.begin_right_drag((250.0, 250.0));
        }
        assert_eq!(
            mouse.right_anchor,
            (0.0, 0.0),
            "the swallowed right press left the anchor alone"
        );
        assert!(mouse.end_left_press());
        assert!(mouse.press_may_arm(), "the byte is free again");
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "fast_scroll_tests.rs"]
mod fast_scroll_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "camera_bounds_tests.rs"]
mod camera_bounds_tests;

#[cfg(test)]
const TEST_VIEWPORT_CENTRE: [f32; 2] = [600.0, 400.0];

#[cfg(test)]
fn wheel_event(input: &mut MatchInputState, lines: f32) {
    use crate::ui::main_menu_dialogs::options::{
        WHEEL_ZOOM_SMOOTHNESS_DEFAULT, WHEEL_ZOOM_STEP_DEFAULT,
    };
    let now = input.zoom_mut().last_update.unwrap_or_else(Instant::now);
    wheel_zoom_at(
        input,
        lines,
        now,
        MIN_ZOOM,
        TEST_VIEWPORT_CENTRE,
        WHEEL_ZOOM_STEP_DEFAULT,
        WHEEL_ZOOM_SMOOTHNESS_DEFAULT,
        |_| {},
    );
}

#[cfg(test)]
#[test]
fn wheel_zoom_is_continuous_anchors_in_on_cursor_out_on_centre_and_clamps() {
    use crate::app::input::state::MatchInputState;
    use crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_STEP_DEFAULT;
    let step = wheel_zoom_step_factor(WHEEL_ZOOM_STEP_DEFAULT);
    let mut input = MatchInputState::new(Default::default());
    input.set_camera_position(300.0, 200.0);
    input.set_cursor_position(640.0, 100.0);
    // Default 4% per notch; half a notch (a trackpad) moves by 1.04^0.5, not
    // to a discrete tier.
    wheel_event(&mut input, 1.0);
    assert!((input.zoom_target() - step).abs() < 1e-6);
    assert!((1.039..=1.041).contains(&input.zoom_target()));
    wheel_event(&mut input, 9.0);
    assert!((input.zoom_target() - step.powi(10)).abs() < 1e-5);
    assert_eq!(input.zoom_level(), 1.0, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen(), [640.0, 100.0]);
    assert_eq!(input.zoom_anchor_world(), [940.0, 300.0]);
    input.set_zoom_target(1.0);
    wheel_event(&mut input, -0.5);
    assert!((input.zoom_target() - step.powf(-0.5)).abs() < 1e-6);
    assert_eq!(input.zoom_anchor_screen(), TEST_VIEWPORT_CENTRE);
    assert_eq!(
        input.zoom_anchor_world(),
        [
            TEST_VIEWPORT_CENTRE[0] + 300.0,
            TEST_VIEWPORT_CENTRE[1] + 200.0,
        ]
    );
    // The ends hold; no notch is lost to a tier.
    wheel_event(&mut input, -300.0);
    assert_eq!(input.zoom_target(), MIN_ZOOM);
    wheel_event(&mut input, 350.0);
    assert_eq!(input.zoom_target(), MAX_ZOOM);
    assert_eq!(input.zoom_anchor_screen(), [640.0, 100.0]);

    // Custom step percentage and instant smoothness (0) apply immediately around
    // the cursor when zooming in and the viewport centre when zooming out.
    let mut custom = MatchInputState::new(Default::default());
    custom.set_camera_position(300.0, 200.0);
    custom.set_cursor_position(640.0, 100.0);
    let now = Instant::now();
    wheel_zoom_at(
        &mut custom,
        1.0,
        now,
        MIN_ZOOM,
        TEST_VIEWPORT_CENTRE,
        10,
        0,
        |_| {},
    );
    assert!(zoom_settled(&custom));
    assert!((custom.zoom_level() - 1.10).abs() < 1e-6);
    assert!(((940.0 - custom.camera_x()) * 1.10 - 640.0).abs() < 1e-3);
    assert!(((300.0 - custom.camera_y()) * 1.10 - 100.0).abs() < 1e-3);
    let centre_world = (
        custom.camera_x() + TEST_VIEWPORT_CENTRE[0] / custom.zoom_level(),
        custom.camera_y() + TEST_VIEWPORT_CENTRE[1] / custom.zoom_level(),
    );
    wheel_zoom_at(
        &mut custom,
        -1.0,
        now,
        MIN_ZOOM,
        TEST_VIEWPORT_CENTRE,
        10,
        0,
        |_| {},
    );
    assert!(zoom_settled(&custom));
    assert!((custom.zoom_level() - 1.0).abs() < 1e-6);
    assert!((custom.camera_x() + TEST_VIEWPORT_CENTRE[0] - centre_world.0).abs() < 1e-3);
    assert!((custom.camera_y() + TEST_VIEWPORT_CENTRE[1] - centre_world.1).abs() < 1e-3);

    // Smoothness 0 settles in one advance_zoom_with call (used by middle-click
    // reset and captures); smoothness 10 (smoothest) converges across the full
    // 128x range within map_observation's 256 exact-step budget.
    let mut instant_reset = MatchInputState::new(Default::default());
    instant_reset.set_zoom_immediate(0.5);
    ease_zoom_around(&mut instant_reset, TEST_VIEWPORT_CENTRE, 1.0);
    advance_zoom_with(&mut instant_reset, MIN_ZOOM, 0.016, wheel_zoom_omega(0));
    assert!(zoom_settled(&instant_reset));
    assert_eq!(instant_reset.zoom_level(), 1.0);

    let mut smoothest = MatchInputState::new(Default::default());
    ease_zoom_around(&mut smoothest, TEST_VIEWPORT_CENTRE, MIN_ZOOM);
    let step_s = SCROLL_STEP_US as f64 / 1_000_000.0;
    let omega_max = wheel_zoom_omega(
        crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_SMOOTHNESS_MAX,
    );
    for _ in 0..256 {
        if zoom_settled(&smoothest) {
            break;
        }
        advance_zoom_with(&mut smoothest, MIN_ZOOM, step_s, omega_max);
    }
    assert!(zoom_settled(&smoothest));
    assert_eq!(smoothest.zoom_level(), MIN_ZOOM);
}

/// Half a tile on **both** axes from the tile corner — the Y half is the one
/// that used to be missing, which put every camera move 15 px north of the
/// unit it was supposed to centre on.
#[test]
fn cell_centre_shifts_half_a_tile_on_both_axes_from_the_tile_corner() {
    for (rx, ry, z) in [(0_u16, 0_u16, 0_u8), (5, 9, 2), (63, 1, 0)] {
        let (nw_x, nw_y) = terrain::iso_to_screen(rx, ry, z);
        let (cx, cy) = cell_centre_world_point(rx, ry, z);
        assert_eq!(cx - nw_x, terrain::TILE_WIDTH / 2.0);
        assert_eq!(cy - nw_y, terrain::TILE_HEIGHT / 2.0);
    }
}

#[cfg(test)]
#[test]
fn a_middle_press_resets_the_view_distance_only_with_wheel_zoom_over_the_battlefield() {
    use crate::app::input::state::MatchInputState;
    let viewport = (1000, 700);
    let huge = 1.0 / 1.5;
    let zoomed_out = |cursor: (f32, f32)| {
        let mut input = MatchInputState::new(Default::default());
        input.set_zoom_immediate(huge);
        input.set_camera_position(300.0, 200.0);
        input.set_cursor_position(cursor.0, cursor.1);
        input
    };

    // Over the battlefield with the setting on: back to the stock scale,
    // easing around the tactical view's centre.
    let mut input = zoomed_out((999.0, 699.0));
    let battlefield = (0, 0, viewport.0, viewport.1);
    assert!(middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        true
    ));
    assert_eq!(input.zoom_target(), 1.0);
    assert_eq!(input.zoom_level(), huge, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen(), [500.0, 350.0]);
    assert_eq!(
        input.zoom_anchor_world(),
        [500.0 / huge + 300.0, 350.0 / huge + 200.0]
    );

    // The setting off (stock play), or the cursor on the sidebar column's
    // first pixel: the press does nothing.
    let mut input = zoomed_out((500.0, 350.0));
    assert!(!middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        false
    ));
    assert_eq!(input.zoom_target(), huge);
    let mut input = zoomed_out((1000.0, 350.0));
    assert!(!middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        true
    ));
    assert_eq!(input.zoom_target(), huge);
}

#[cfg(test)]
#[test]
fn a_touch_pinch_that_starts_on_a_black_bar_leaves_the_map() {
    use winit::dpi::PhysicalPosition;
    // gamemd's 4:3 frame in a wide window: 1440x1080 at x = 480, with a
    // black bar on each side.
    let geometry = crate::ui::main_menu_dialogs::options::ZoomGeometry::new(
        2400,
        1080,
        100,
        crate::ui::main_menu_dialogs::options::FrameShape::Original,
    );
    assert_eq!(geometry.origin, (480, 0));
    let battlefield = (0, 0, 1272, 1080);
    let starts = |x: f64| {
        pinch_starts_on_battlefield(Some(geometry), battlefield, PhysicalPosition::new(x, 500.0))
    };
    assert!(!starts(200.0), "the left bar is not the battlefield");
    assert!(!starts(2300.0), "nor is the right one");
    assert!(starts(600.0));
    assert!(!starts(1800.0), "the sidebar, inside the frame");
    // Without an Options zoom the window is the frame.
    assert!(pinch_starts_on_battlefield(
        None,
        battlefield,
        PhysicalPosition::new(200.0, 500.0)
    ));
}

#[cfg(test)]
#[test]
fn a_touch_pan_over_a_black_bar_still_moves_the_map() {
    use crate::app::input::state::MatchInputState;
    use crate::app::input::touch::Pinch;
    use winit::dpi::PhysicalPosition;
    let geometry = crate::ui::main_menu_dialogs::options::ZoomGeometry::new(
        2400,
        1080,
        100,
        crate::ui::main_menu_dialogs::options::FrameShape::Original,
    );
    let mut input = MatchInputState::new(Default::default());
    input.set_camera_position(300.0, 200.0);
    // The centroid moves 100 px left and 20 px down, all of it over the left
    // bar: the map follows on both axes.
    pinch_view(
        &mut input,
        Some(geometry),
        Pinch {
            origin: PhysicalPosition::new(600.0, 500.0),
            from: PhysicalPosition::new(400.0, 500.0),
            to: PhysicalPosition::new(300.0, 520.0),
            scale: 1.0,
        },
        MIN_ZOOM,
    );
    assert_eq!((input.camera_x(), input.camera_y()), (400.0, 180.0));
}

#[cfg(test)]
#[test]
fn a_plain_touch_pan_leaves_a_running_zoom_ease_alone() {
    use crate::app::input::state::MatchInputState;
    use crate::app::input::touch::Pinch;
    use winit::dpi::PhysicalPosition;
    let mut input = MatchInputState::new(Default::default());
    input.set_camera_position(300.0, 200.0);
    // The wheel is easing the view from 2 to 1 around a map point.
    input.set_zoom_level(2.0);
    input.set_zoom_target(1.0);
    input.set_zoom_anchor_world_for_test([550.0, 350.0]);
    let step = |scale| Pinch {
        origin: PhysicalPosition::new(500.0, 300.0),
        from: PhysicalPosition::new(500.0, 300.0),
        to: PhysicalPosition::new(480.0, 300.0),
        scale,
    };
    pinch_view(&mut input, None, step(1.0), MIN_ZOOM);
    assert_eq!((input.zoom_level(), input.zoom_target()), (2.0, 1.0));
    // 20 px at zoom 2 is 10 map pixels, for the camera and the ease's anchor.
    assert_eq!((input.camera_x(), input.camera_y()), (310.0, 200.0));
    assert_eq!(input.zoom_anchor_world(), [560.0, 350.0]);
    // A real pinch takes the zoom over: no ease, the target is where it is.
    pinch_view(&mut input, None, step(1.5), MIN_ZOOM);
    assert_eq!((input.zoom_level(), input.zoom_target()), (3.0, 3.0));
}

#[cfg(test)]
#[test]
fn a_touch_pinch_keeps_both_fingers_on_their_map_points() {
    use crate::app::input::state::MatchInputState;
    use crate::app::input::touch::TouchMouseMapper;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, Touch, TouchPhase};
    let touch = |id, phase, x, y| Touch {
        device_id: DeviceId::dummy(),
        phase,
        location: PhysicalPosition::new(x, y),
        force: None,
        id,
    };
    // A phone at 225%: the match frame is a third of the window's pixels
    // wide, so a finger's window pixel is not the camera's frame pixel.
    let geometry = crate::ui::main_menu_dialogs::options::ZoomGeometry::new(
        2400,
        1080,
        225,
        crate::ui::main_menu_dialogs::options::FrameShape::Window,
    );
    let world = |input: &MatchInputState, (x, y): (f64, f64)| {
        let (x, y) = geometry.window_to_source(x as f32, y as f32);
        (
            x / input.zoom_level() + input.camera_x(),
            y / input.zoom_level() + input.camera_y(),
        )
    };
    let mut input = MatchInputState::new(Default::default());
    input.set_camera_position(300.0, 200.0);
    let mut mapper = TouchMouseMapper::new();
    let now = crate::util::time::Instant::now();
    let (a, b) = ((300.0, 300.0), (900.0, 600.0));
    let (a_world, b_world) = (world(&input, a), world(&input, b));
    let _ = mapper.translate(&touch(1, TouchPhase::Started, a.0, a.1), now, true, 1.0);
    let _ = mapper.translate(&touch(2, TouchPhase::Started, b.0, b.1), now, true, 1.0);

    // Spread out (zoom in), then far together (zoom out) while moving; the
    // view does not rotate, so the pair keeps its direction.
    let (mut a, mut b) = (a, b);
    for (id, x, y) in [
        (2, 1500.0, 900.0),
        (1, 150.0, 225.0),
        (2, 600.0, 450.0),
        (1, 180.0, 240.0),
    ] {
        if id == 1 {
            a = (x, y);
        } else {
            b = (x, y);
        }
        let step = mapper.translate(&touch(id, TouchPhase::Moved, x, y), now, true, 1.0);
        pinch_view(
            &mut input,
            Some(geometry),
            step.pinch.expect("pinch step"),
            MIN_ZOOM,
        );
        let (a_now, b_now) = (world(&input, a), world(&input, b));
        for (now, start) in [(a_now, a_world), (b_now, b_world)] {
            assert!((now.0 - start.0).abs() < 0.01 && (now.1 - start.1).abs() < 0.01);
        }
    }
    // The last spread is 0.7 of the first. Pinching zooms out without an ease.
    assert!(input.zoom_level() < 1.0);
    assert_eq!(input.zoom_level(), input.zoom_target());
}

#[cfg(test)]
#[test]
fn horizon_touch_pan_scales_and_inverts_window_delta() {
    use crate::app::input::state::MatchInputState;

    let mut input = MatchInputState::new(Default::default());
    input.set_zoom_level(2.0);
    queue_touch_pan(&mut input, 1.5, (30.0, -15.0));
    let next = input
        .pending_camera_scroll_mut()
        .commit((100.0, 200.0), (0.0, 0.0), |p| p);
    assert!((next.0 - 90.0).abs() < 1e-4);
    assert!((next.1 - 205.0).abs() < 1e-4);

    // Non-finite or non-positive scale inputs are ignored safely.
    queue_touch_pan(&mut input, 0.0, (10.0, 10.0));
    queue_touch_pan(&mut input, 1.0, (f32::NAN, 10.0));
    let unchanged = input
        .pending_camera_scroll_mut()
        .commit(next, (0.0, 0.0), |p| p);
    assert_eq!(unchanged, next);
}

#[cfg(test)]
#[test]
fn watcher_catch_up_slice_preserves_arrow_scroll_and_wheel_zoom() {
    use crate::app::input::state::MatchInputState;
    use winit::keyboard::KeyCode;

    let mut input = MatchInputState::new(Default::default());
    // Seed the scroll clock at t = 0 and advance by one full 200 ms catch-up slice.
    assert_eq!(
        input.edge_scroll_mut().take_scroll_steps_capped(0, true, false, true, 16),
        ScrollSteps::Whole
    );
    let steps = input
        .edge_scroll_mut()
        .take_scroll_steps_capped(200_000, true, false, true, 16);
    assert!(
        steps.owed() >= 12.0 && steps.owed() <= 13.0,
        "200 ms slice must not be truncated at the 8-step cap (got {})",
        steps.owed()
    );

    // Holding ArrowRight across the slice queues proportional horizontal camera scroll.
    input.press_held_key(KeyCode::ArrowRight);
    let sim_runtime = crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test();
    let sidebar_layout_spec = Default::default();
    let world = CameraWorld {
        sim_runtime: &sim_runtime,
        sidebar_layout_spec: &sidebar_layout_spec,
        terrain_rect: None,
        scroll_rate: 3,
        is_replay: false,
        panel_dragged: false,
    };
    queue_keyboard_scroll(&mut input, world, false, steps);
    let moved = input
        .pending_camera_scroll_mut()
        .commit((100.0, 200.0), (0.0, 0.0), |p| p);
    assert!(
        moved.0 > 100.0,
        "held ArrowRight during catch-up slice must move camera right (got {moved:?})"
    );
    assert!((moved.1 - 200.0).abs() < 1e-4);

    // Wheel zoom during catch-up updates zoom_target and easing over the slice moves zoom_level.
    let initial_zoom = input.zoom_level();
    wheel_event(&mut input, 2.0);
    assert!(input.zoom_target() > initial_zoom);
    advance_zoom(&mut input, MIN_ZOOM, 0.200);
    assert!(
        input.zoom_level() > initial_zoom + (input.zoom_target() - initial_zoom) * 0.5,
        "wheel zoom must advance promptly during catch-up slice (start={initial_zoom}, target={}, now={})",
        input.zoom_target(),
        input.zoom_level()
    );
}

#[cfg(all(test, tests_app_input_a_c))]
#[test]
fn windowed_edge_scroll_stops_outside_client_and_keeps_coast_arrow() {
    let mut edge = EdgeScrollState::default();
    let (sw, sh) = (800, 600);

    // Unconfined pointer left the window while parked at x=0: centered feed
    // yields zero motion and no directional arrow.
    let outside_cursor = effective_edge_scroll_cursor(false, (0.0, 300.0), sw as f32, sh as f32);
    assert_eq!(
        edge_scroll_cursor_direction(false, false, false, false, (0.0, 300.0), sw, sh, &edge),
        None
    );
    let delta = edge_scroll_step_with_context(
        &mut edge,
        outside_cursor,
        sw,
        sh,
        3,
        DEFAULT_SCROLL_MULTIPLIER,
        false,
        true,
        0,
    );
    assert_eq!(delta, (0.0, 0.0));

    // Re-enter at the left edge to build inertia, then move inward: directional
    // arrow remains visible while inertia coasts down.
    for step in 0..4u32 {
        let cursor = effective_edge_scroll_cursor(true, (0.0, 300.0), sw as f32, sh as f32);
        let _ = edge_scroll_step_with_context(
            &mut edge,
            cursor,
            sw,
            sh,
            3,
            DEFAULT_SCROLL_MULTIPLIER,
            false,
            true,
            step * 80,
        );
    }
    assert_eq!(edge.coasting_direction(), Some(ScrollDir::W));
    assert_eq!(
        edge_scroll_cursor_direction(true, false, false, false, (400.0, 300.0), sw, sh, &edge),
        Some(ScrollDir::W),
        "directional scroll arrow must remain visible during inertia coast decay"
    );

    // Hovering a planning node or leaving the client window suppresses the arrow.
    assert_eq!(
        edge_scroll_cursor_direction(true, false, false, true, (0.0, 300.0), sw, sh, &edge),
        None
    );
    assert_eq!(
        edge_scroll_cursor_direction(false, false, false, false, (400.0, 300.0), sw, sh, &edge),
        None
    );
}
