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
//!   centre. `cell_centre_world_point` converts the first into the second and
//!   is what every camera move targets.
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
use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::types::ScrollDir;
use crate::map::terrain;
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_dialogs::options::RightDragScroll;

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
pub(crate) struct PendingCameraScroll {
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
pub(crate) fn saved_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> crate::sim::snapshot::SavedTacticalView {
    let input = &match_state.input;
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let center = tactical_camera_center(
        (input.camera_x, input.camera_y),
        width as f32,
        height as f32,
        input.zoom_level,
    );
    input
        .pending_camera_scroll
        .saved_view(center, input.zoom_level)
}

pub(crate) fn validate_saved_tactical_view(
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
pub(crate) fn restore_tactical_view(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    saved: Option<crate::sim::snapshot::SavedTacticalView>,
) {
    // A loaded game gets a new Z buffer (`Set_View_Dimensions` from
    // `Load_Game_Content_From_Stream`), so the Z seed starts over.
    renderer.native_z_seed.reset();
    match_state.input.pending_camera_scroll = PendingCameraScroll::default();
    let Some(saved) = saved else {
        return;
    };
    // A loaded game keeps its saved zoom, HD art or not.
    renderer.hd_art_zoom.keep_match_zoom();
    let viewport = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    restore_camera_input(
        &mut match_state.input,
        &saved,
        viewport,
        settings.mouse_wheel_zoom(),
    );
    let point = clamp_camera_point_for_state(
        platform,
        match_state,
        settings,
        (match_state.input.camera_x, match_state.input.camera_y),
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
    );
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

/// Restore the local camera transaction before the map-specific clamp. The
/// player's wheel preference can replace saved zoom, but never the saved
/// center or cinematic focus. Options' whole-frame Zoom is independent.
fn restore_camera_input(
    input: &mut crate::app::input::state::MatchInputState,
    saved: &crate::sim::snapshot::SavedTacticalView,
    viewport: (u32, u32),
    mouse_wheel_zoom: bool,
) {
    let zoom = if mouse_wheel_zoom {
        saved.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    };
    input.zoom_level = zoom;
    input.zoom_target = zoom;
    let point = tactical_camera_top_left(
        (
            saved.view_center_world_pixels[0],
            saved.view_center_world_pixels[1],
        ),
        viewport.0 as f32,
        viewport.1 as f32,
        zoom,
    );
    input.camera_x = point.0;
    input.camera_y = point.1;
    input.pending_camera_scroll.restore_saved_view(saved);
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

pub(crate) fn reset_camera_for_new_scenario(input: &mut MatchInputState) {
    input.pending_camera_scroll = PendingCameraScroll::default();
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
    pub(crate) fn blocks_tactical_tooltip(&self) -> bool {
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

/// An absolute view change replaces the committed and requested view together
/// (SetViewToCoordInstant 0x6D6070, stores 0x6D613F..0x6D6153). Follow,
/// bookmarks, minimap, loading and VERA zoom all enter through this owner.
pub(crate) fn set_camera_position(
    input: &mut crate::app::input::state::MatchInputState,
    point: (f32, f32),
) {
    input.camera_x = point.0;
    input.camera_y = point.1;
    input.pending_camera_scroll.clear();
}

/// The wheel zoom's playable range, continuous between the ends. At 0.5 the
/// battlefield shows twice the stock view on each axis; `constrain_zoom_to_texture`
/// can raise the minimum so the view fits one A texture.
pub(crate) const MIN_ZOOM: f32 = 0.5;
/// The closest wheel zoom: a world pixel four frame pixels wide.
pub(crate) const MAX_ZOOM: f32 = 4.0;
/// Wheel notches that double (or halve) the zoom: 2^(1/4) per notch.
const NOTCHES_PER_DOUBLING: f32 = 4.0;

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
pub(crate) enum ScrollSteps {
    /// The pass may not scroll, or no time has passed.
    None,
    /// One whole step sampled now and moved at once: a game frame's own step
    /// under a held view, an exact poll, or a clock's first pass.
    Whole,
    /// The time since the last pass, as points on the scroll clock in steps.
    Span { from: f64, to: f64 },
}

impl ScrollSteps {
    /// The steps owed, whole and part.
    pub(crate) fn owed(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Whole => 1.0,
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
pub(crate) struct EdgeScrollState {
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
    pub(crate) fn radar_timer(&self) -> u32 {
        (self.clock_us() / SCROLL_STEP_US) as u32
    }

    /// Take the scroll steps a pass at `now_us` on the scroll clock owes: the
    /// time since the last pass. Every pass stamps the clock, so time the
    /// camera could not move is never owed. While `view_held`, each game
    /// frame rewrites the view, so a step between frames would draw and then
    /// snap back; only the frame's own step runs, as in gamemd.
    pub(crate) fn take_scroll_steps(
        &mut self,
        now_us: u64,
        admitted: bool,
        view_held: bool,
        game_frame: bool,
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
        let from =
            (last as f64 / SCROLL_STEP_US as f64).max(to - f64::from(MAX_SCROLL_CATCH_UP_STEPS));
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
pub(crate) fn edge_scroll_intent(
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
pub(crate) fn camera_input_idle(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> bool {
    input
        .keys_held
        .iter()
        .all(|key| input.planning.owns_key(*key))
        && input.pending_camera_scroll.is_idle()
        && !input.minimap_press_active()
        && !input.tactical_mouse.captured
        && !input.tactical_mouse.left_held
        && !input.tactical_mouse.right_held
        && !input.tactical_mouse.right_pan_engaged
        && input.edge_scroll.coasting_direction().is_none()
        && !touch_owns_pointer(input)
        && edge_scroll_intent(
            (input.cursor_x, input.cursor_y),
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
pub(crate) const VIEW_BOOKMARK_SLOTS: usize = 4;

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
pub(crate) struct ViewBookmarks {
    slots: [(u16, u16); VIEW_BOOKMARK_SLOTS],
}

impl ViewBookmarks {
    /// Seed every slot with one cell (the map-load chained assignment).
    pub(crate) fn seed_all(&mut self, rx: u16, ry: u16) {
        self.slots = [(rx, ry); VIEW_BOOKMARK_SLOTS];
    }

    /// Store `cell` in one slot. Out-of-range slots are ignored.
    pub(crate) fn set(&mut self, slot: usize, rx: u16, ry: u16) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = (rx, ry);
        }
    }

    /// Read one slot.
    pub(crate) fn get(&self, slot: usize) -> Option<(u16, u16)> {
        self.slots.get(slot).copied()
    }

    /// ScenarioSave689310/Load689470 preserves all four raw CellStruct pairs.
    /// The signed native words retain their bits in this owner's u16 storage.
    pub(crate) fn saved_cells(&self) -> [[u16; 2]; VIEW_BOOKMARK_SLOTS] {
        self.slots.map(|(rx, ry)| [rx, ry])
    }

    pub(crate) fn restore_saved_cells(&mut self, cells: [[u16; 2]; VIEW_BOOKMARK_SLOTS]) {
        self.slots = cells.map(|[rx, ry]| (rx, ry));
    }
}

/// The cell under the centre of the tactical viewport — the point `SetView`
/// captures. gamemd reads the *view's* coordinate, not the cursor's, so a
/// bookmark records where the player is looking rather than where the mouse
/// happens to sit.
pub(crate) fn tactical_centre_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> (u16, u16) {
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let (world_x, world_y) = tactical_camera_center(
        (match_state.input.camera_x, match_state.input.camera_y),
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    crate::app::match_runtime::sim_tick::world_point_to_cell(
        world_x,
        world_y,
        match_state.sim_view().and_then(|view| {
            crate::app::match_runtime::sim_tick::tactical_cells(view.simulation())
        }),
    )
}

/// `SetView<slot+1>` — capture the current view into a bookmark.
pub(crate) fn set_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    slot: usize,
) {
    let (rx, ry) = tactical_centre_cell(platform, renderer, screen, match_state, settings);
    match_state.input.view_bookmarks.set(slot, rx, ry);
    log::info!("SetView{}: bookmark set to cell ({rx}, {ry})", slot + 1);
}

/// `View<slot+1>` — jump the camera to a bookmark.
/// With a building armed, its foundation follows the cursor's new Cell
/// (the View1..View4 commands, `0x005373C3`, `0x005374B3`, `0x005375A3`,
/// `0x00537693`).
pub(crate) fn recall_view_bookmark(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    slot: usize,
) {
    let Some((rx, ry)) = match_state.input.view_bookmarks.get(slot) else {
        return;
    };
    center_camera_on_cell(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        settings,
        rx,
        ry,
    );
    crate::app::match_runtime::sim_tick::update_building_placement_preview(
        platform,
        renderer,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        settings,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
}

/// Seed all four bookmarks with the cell the view is currently centred on.
/// Called from the map-load path, which is where gamemd's scenario reader
/// fills the four slots with the opening view.
pub(crate) fn seed_view_bookmarks_from_opening_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    authored_home: Option<(u16, u16)>,
) {
    let (rx, ry) = authored_home
        .unwrap_or_else(|| tactical_centre_cell(platform, renderer, screen, match_state, settings));
    match_state.input.view_bookmarks.seed_all(rx, ry);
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

/// The Drag methods' numerator over `rate + 1`: double `12.0` at `0x007ED8D8`,
/// where the stock pan has `1.0` at `0x007E1718`. At the default rate a pixel
/// of pointer travel moves the view three.
const RIGHT_DRAG_TRAVEL_SCALE: f64 = 12.0;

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
pub(crate) struct TacticalMouseState {
    /// A tactical mouse button holds the capture.
    pub(crate) captured: bool,
    /// Left button physically down.
    left_held: bool,
    /// Right button physically down.
    right_held: bool,
    /// Right-press anchor in render-target pixels.
    pub(crate) right_anchor: (f32, f32),
    /// The right drag has passed the system drag threshold. Once set, the
    /// release no longer runs the cancel/deselect ladder.
    pub(crate) right_threshold_crossed: bool,
    /// The right drag owns the camera (the band box did not win the race).
    right_pan_engaged: bool,
    /// Where the Drag methods measure the OS pointer's travel from, in window
    /// pixels: the pointer at the right press, then the point they put it
    /// back on. `None` for a press no pointer made (a touch). Where the
    /// window holds the pointer still instead ([`held_drag_pan_pass`]), it
    /// only says a pointer made the press.
    pub(crate) right_anchor_window: Option<(f32, f32)>,
    /// The Drag methods' view movement owed and not yet made, in the pan's
    /// window pixels: the part pixel a pass leaves for the next.
    right_drag_owed: (f64, f64),
    /// The mouse's own motion since the last Drag pass, in window pixels,
    /// gathered from the right press ([`Self::note_pointer_motion`]).
    pointer_motion: (f32, f32),
    /// The window refused to move the pointer during this drag, which glides
    /// from then on. The next press tries again.
    pointer_warp_refused: bool,
    /// A refusal was logged. Once a run is enough: a window that refuses one
    /// move usually refuses them all, as Wayland does. A new view and a focus
    /// loss keep it.
    warp_refusal_logged: bool,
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
    pub(crate) fn record_physical_button(&mut self, button: winit::event::MouseButton, held: bool) {
        match button {
            winit::event::MouseButton::Left => self.left_held = held,
            winit::event::MouseButton::Right => self.right_held = held,
            _ => {}
        }
    }

    /// Keep a viewer's camera capture in sync even when a sidebar button
    /// handles the pointer edge.
    pub(crate) fn record_viewer_button(&mut self, button: winit::event::MouseButton, held: bool) {
        if button == winit::event::MouseButton::Right && !held {
            let _ = self.end_right_press();
        } else {
            self.record_physical_button(button, held);
        }
    }

    pub(crate) fn left_held(&self) -> bool {
        self.left_held
    }

    pub(crate) fn right_held(&self) -> bool {
        self.right_held
    }

    /// A new view resets tactical capture, not the physical buttons retained
    /// by native Input/GetAsyncKeyState across Scenario transitions.
    pub(crate) fn reset_for_new_view(&mut self) {
        *self = Self {
            left_held: self.left_held,
            right_held: self.right_held,
            warp_refusal_logged: self.warp_refusal_logged,
            ..Self::default()
        };
    }

    /// Winit can lose release edges while unfocused. Discard this client's
    /// physical record and gesture together at that existing lifecycle edge.
    pub(crate) fn reset_on_focus_loss(&mut self) {
        *self = Self {
            warp_refusal_logged: self.warp_refusal_logged,
            ..Self::default()
        };
    }

    /// Whether a press edge may arm anything and take the capture.
    ///
    /// `Tactical_Mouse_Message_Handler` 0x006930A0 keeps ONE capture byte at
    /// `+0x555A` for both buttons, and cases 0x201 (test at 0x00693194) and
    /// 0x204 (test at 0x006932D5) each require it to be clear before they arm.
    /// So whichever button presses first owns the gesture: a left press during a
    /// right-drag pan arms no band box, and a right press during a band drag
    /// records no pan anchor. Both are dropped rather than layered.
    pub(crate) fn press_may_arm(&self) -> bool {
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
    pub(crate) fn begin_left_press(&mut self) -> bool {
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
    pub(crate) fn end_left_press(&mut self) -> bool {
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
    /// The press itself has no game effect in gamemd. `pointer` is the OS
    /// pointer's window position, where the Drag methods put it back.
    pub(crate) fn begin_right_drag(&mut self, cursor: (f32, f32), pointer: Option<(f32, f32)>) {
        self.right_anchor = cursor;
        self.right_anchor_window = pointer;
        self.right_drag_owed = (0.0, 0.0);
        self.pointer_motion = (0.0, 0.0);
        self.pointer_warp_refused = false;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
        self.captured = true;
    }

    /// Drop the capture and both right-drag latches.
    pub(crate) fn release(&mut self) {
        self.captured = false;
        self.right_threshold_crossed = false;
        self.right_pan_engaged = false;
        self.right_drag_owed = (0.0, 0.0);
        self.pointer_motion = (0.0, 0.0);
    }

    /// Scroll::Cancel_Mouse6938C0 releases only capture. The physical
    /// buttons and retained pan/coast/focus state survive this callback.
    pub(crate) fn cancel_mouse_drag(&mut self) {
        self.captured = false;
    }

    /// WM_RBUTTONUP at 0x693397 tests the already-polled threshold, then
    /// releases capture. Some(true) admits the caller's cancel/deselect ladder.
    pub(crate) fn end_right_press(&mut self) -> Option<bool> {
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

    /// Whether this drag pans by pointer travel: a Drag method is chosen, a
    /// pointer made the press, and the window has not refused to move it.
    fn drags_by_travel(&self, scroll: RightDragScroll) -> bool {
        scroll != RightDragScroll::Glide
            && self.right_anchor_window.is_some()
            && !self.pointer_warp_refused
    }

    /// The engaged right drag pans by pointer travel this pass.
    fn pans_by_travel(&self, scroll: RightDragScroll) -> bool {
        self.right_pan_active() && self.drags_by_travel(scroll)
    }

    /// The mouse moved `delta` window pixels, as the window reports it apart
    /// from the pointer, which a held pointer does not follow. A right drag a
    /// pointer made gathers it for [`held_drag_pan_pass`]; true when this one
    /// did.
    pub(crate) fn note_pointer_motion(&mut self, delta: (f32, f32)) -> bool {
        let gathers = self.right_drag_owns_frame() && self.right_anchor_window.is_some();
        if gathers {
            self.pointer_motion.0 += delta.0;
            self.pointer_motion.1 += delta.1;
        }
        gathers
    }

    /// Add the pointer's `travel` since it was last put back, in window
    /// pixels, to the view movement owed: 12/(rate+1) pixels per frame pixel,
    /// `ScrollMethod = 1`'s scale (`0x006936D3`), which `0x00693440` picks
    /// through the Options getter `0x005FBF70`. Method 2 (`0x0069362C`,
    /// `inverted`) reverses both axes (`0x00693631`), so the map follows the
    /// hand.
    ///
    /// Deliberate differences, so the map moves with the hand alone and at
    /// one ratio:
    /// - gamemd runs the stock pan's border substitutions and edge boost
    ///   ([`right_drag_displacement`]) before every method's scale. With the
    ///   pointer put back each step they no longer stand for a pointer that
    ///   cannot travel further: a drag pressed on the left, top or right edge
    ///   pixel moves 60 pixels a step with the hand still, and a pixel toward
    ///   a border less than ten away moves 60 where it moves 3 elsewhere
    ///   (default rate). VERA's point to put the pointer back on stays inside
    ///   the border instead ([`drag_pointer_home`]).
    /// - gamemd cuts each step's product to whole pixels, by a reciprocal
    ///   chopped at PC53 that lands an exact multiple of 5 or 7 one pixel
    ///   short. At rates 4 and 6 a slow hand would then move the map less
    ///   than a fast one, and a fast picture rate less than a slow one: one
    ///   pixel a pass moves 2 or 1 where 2.4 or 1.7 are due. VERA keeps the
    ///   part pixel for the next pass.
    fn add_drag_travel(
        &mut self,
        travel: (f32, f32),
        resolution_scale: f32,
        inverted: bool,
        scroll_rate: u32,
    ) {
        let divisor = f64::from(scroll_rate + RIGHT_DRAG_RATE_BIAS) * f64::from(resolution_scale);
        let scale = if inverted {
            -RIGHT_DRAG_TRAVEL_SCALE
        } else {
            RIGHT_DRAG_TRAVEL_SCALE
        };
        self.right_drag_owed.0 += f64::from(travel.0) * scale / divisor;
        self.right_drag_owed.1 += f64::from(travel.1) * scale / divisor;
    }

    /// The whole pixels of the view movement owed, cut toward zero as gamemd
    /// cuts its steps; the part pixel waits for the next pass. A sum within a
    /// hair of a whole pixel is that pixel, so rounding noise in the scales
    /// costs none.
    fn take_drag_movement(&mut self) -> (f32, f32) {
        fn whole(owed: &mut f64) -> f32 {
            if (*owed - owed.round()).abs() < 1e-9 {
                *owed = owed.round();
            }
            let whole = owed.trunc();
            *owed -= whole;
            whole as f32
        }
        (
            whole(&mut self.right_drag_owed.0),
            whole(&mut self.right_drag_owed.1),
        )
    }
}

/// One right-drag pan step, in window pixels, for the stock `ScrollMethod = 0`
/// (Glide). [`drag_pan_pass`] has methods 1 and 2.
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
    let offset = (
        (cursor.0 - anchor.0).trunc() as i32,
        (cursor.1 - anchor.1).trunc() as i32,
    );
    let (dx, dy) = right_drag_displacement(anchor, offset, view_w, view_h);
    (
        right_drag_axis_distance(dx, scroll_rate) as f32,
        right_drag_axis_distance(dy, scroll_rate) as f32,
    )
}

/// The displacement `0x00693440` scales, from the pointer's integer `offset`
/// from the anchor: every method substitutes and boosts the same way before
/// its own scale. VERA's Drag methods skip it
/// ([`TacticalMouseState::add_drag_travel`]).
fn right_drag_displacement(
    anchor: (f32, f32),
    offset: (i32, i32),
    view_w: f32,
    view_h: f32,
) -> (i32, i32) {
    let (mut dx, mut dy) = offset;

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

    (dx, dy)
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

/// Where a Drag puts the OS pointer back, in window pixels: the whole pixel
/// under `anchor`, so a warp in whole pixels (Windows, X11) lands on it
/// exactly, kept [`RIGHT_DRAG_EDGE_BAND_PX`] inside the `window`, so a drag
/// pressed against the edge of a full-screen or cursor-locked window can still
/// travel outward. gamemd puts it back on the anchor itself.
fn drag_pointer_home(anchor: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    let axis = |at: f32, size: f32| {
        let far = (size - 1.0 - RIGHT_DRAG_EDGE_BAND_PX).max(RIGHT_DRAG_EDGE_BAND_PX);
        at.floor().clamp(RIGHT_DRAG_EDGE_BAND_PX, far)
    };
    (axis(anchor.0, window.0), axis(anchor.1, window.1))
}

/// One pass of a Drag pan, as a request in world pixels: move by the
/// pointer's travel since the last pass and put the pointer back
/// ([`drag_pointer_home`]). `None` when the pass pans the stock way: Glide is
/// chosen, a touch made the press, or the window refused to move the pointer
/// during this drag.
///
/// gamemd puts the pointer back on the anchor inside each step that moves
/// (`ClientToScreen` + `SetCursorPos`, `0x00693682..0x006936C8`), once a
/// frame, so the pointer's offset at the next step is its travel since this
/// one. VERA does it each pass that may scroll and moves by that pass's travel
/// at once, outside the 16 ms scroll clock: the view keeps up with the hand at
/// any picture rate, the drawn cursor stays on the press point, and the view
/// stops in the pass the hand does. Only a pointer event since the last
/// put-back means the hand moved. `move_pointer` moves the OS pointer to a
/// window point.
fn drag_pan_pass<E: std::fmt::Display>(
    input: &mut MatchInputState,
    scroll: RightDragScroll,
    window: (f32, f32),
    resolution_scale: f32,
    scroll_rate: u32,
    move_pointer: impl FnOnce((f32, f32)) -> Result<(), E>,
) -> Option<(f32, f32)> {
    let mouse = &input.tactical_mouse;
    if !mouse.pans_by_travel(scroll) {
        return None;
    }
    let anchor = mouse.right_anchor_window?;
    if let Some(pointer) = input.pointer_in_window().filter(|&at| at != anchor) {
        let home = drag_pointer_home(anchor, window);
        if pointer != home
            && let Err(err) = move_pointer(home)
        {
            let mouse = &mut input.tactical_mouse;
            if !std::mem::replace(&mut mouse.warp_refusal_logged, true) {
                log::warn!(
                    "Right-Drag Scroll cannot move the pointer here ({err}); right drags glide"
                );
            }
            mouse.pointer_warp_refused = true;
            return None;
        }
        let mouse = &mut input.tactical_mouse;
        mouse.add_drag_travel(
            (pointer.0 - anchor.0, pointer.1 - anchor.1),
            resolution_scale,
            scroll == RightDragScroll::DragInverted,
            scroll_rate,
        );
        mouse.right_anchor_window = Some(home);
        let press = mouse.right_anchor;
        input.pointer_put_back(press, home);
    }
    let (dx, dy) = input.tactical_mouse.take_drag_movement();
    // Window pixels, as the stock pan's; the world-zoom divide is VERA's own.
    Some((dx / input.zoom_level, dy / input.zoom_level))
}

/// One pass of a Drag pan on a window that holds the pointer still while the
/// pan runs ([`drag_holds_pointer`]), as a request in world pixels: move by
/// the mouse's own motion since the last pass
/// ([`TacticalMouseState::note_pointer_motion`]), the travel
/// [`drag_pan_pass`] measures, and put nothing back. The pointer and the drawn
/// cursor stay where the hold caught them, a few pixels past the press. `None`
/// when the pass pans the stock way: Glide is chosen, or a touch made the
/// press.
///
/// macOS draws the game's cursor itself and moves it with the hand between
/// passes, so a put-back each pass would make the cursor run ahead of the view
/// and snap back many times a second.
fn held_drag_pan_pass(
    input: &mut MatchInputState,
    scroll: RightDragScroll,
    resolution_scale: f32,
    scroll_rate: u32,
) -> Option<(f32, f32)> {
    let mouse = &mut input.tactical_mouse;
    if !mouse.pans_by_travel(scroll) {
        return None;
    }
    let travel = std::mem::take(&mut mouse.pointer_motion);
    mouse.add_drag_travel(
        travel,
        resolution_scale,
        scroll == RightDragScroll::DragInverted,
        scroll_rate,
    );
    let (dx, dy) = mouse.take_drag_movement();
    Some((dx / input.zoom_level, dy / input.zoom_level))
}

/// Whether the window holds the pointer still while a Drag pan runs and
/// reports the mouse's own motion ([`held_drag_pan_pass`]), instead of the pan
/// putting the pointer back each pass: macOS. Windows and X11 keep gamemd's
/// put-back ([`drag_pan_pass`]): the motion they report apart from the pointer
/// is the device's raw motion, without the pointer speed the player set, and
/// X11 cannot hold the pointer in winit 0.30.
const POINTER_HELD_FOR_DRAG: bool = cfg!(target_os = "macos");

/// This pass's Drag pan on the game window ([`held_drag_pan_pass`] or
/// [`drag_pan_pass`]). Locked input pans nothing.
fn drag_pan(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> Option<(f32, f32)> {
    if scroll_input_locked(match_state) {
        return None;
    }
    let resolution_scale = renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale());
    let scroll_rate = match_state.match_presentation.in_game_options.scroll_rate;
    let scroll = settings.right_drag_scroll();
    if POINTER_HELD_FOR_DRAG {
        return held_drag_pan_pass(
            &mut match_state.input,
            scroll,
            resolution_scale,
            scroll_rate,
        );
    }
    let size = platform.window.inner_size();
    drag_pan_pass(
        &mut match_state.input,
        scroll,
        (size.width as f32, size.height as f32),
        resolution_scale,
        scroll_rate,
        |(x, y)| {
            let target = winit::dpi::PhysicalPosition::new(f64::from(x), f64::from(y));
            platform.window.set_cursor_position(target)
        },
    )
}

/// Whether a Drag pan holds the OS pointer still this frame
/// ([`held_drag_pan_pass`]): an engaged right drag a pointer made pans with a
/// Drag method, in a match whose input is free, on a window that holds the
/// pointer for it ([`POINTER_HELD_FOR_DRAG`]).
/// `PlatformState::hold_pointer_for_drag` follows it every frame, so the
/// pointer is free again the frame the drag ends, however it ends.
pub(crate) fn drag_holds_pointer(
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> bool {
    POINTER_HELD_FOR_DRAG
        && *screen == GameScreen::InGame
        && !scroll_input_locked(match_state)
        && match_state
            .input
            .tactical_mouse
            .pans_by_travel(settings.right_drag_scroll())
}

/// One admitted input poll of the right-drag owner: 0x692F30 -> 0x693440. It
/// alone writes the latch, so a press released between two polls stays a click.
fn latch_right_drag(renderer: &RendererState, screen: &GameScreen, input: &mut MatchInputState) {
    let resolution_scale = renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale());
    let cursor = (input.cursor_x, input.cursor_y);
    let poll = input.tactical_mouse.poll_right_drag(
        cursor,
        system_drag_metrics_px(),
        input.selection_state.is_band_box_active(),
        resolution_scale,
    );
    if poll == RightDragPoll::CancelBandBox {
        input.selection_state.cancel_drag();
    }
}

/// One scroll step of an engaged right-drag pan, as a request in world pixels.
/// Committing and clamping it belongs to the later Tactical__AI/pre-follow seam.
fn right_drag_pan_request(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
) -> (f32, f32) {
    if !match_state.input.tactical_mouse.right_pan_active() {
        return (0.0, 0.0);
    }
    let (dx, dy) = right_drag_pan_step(
        match_state.input.tactical_mouse.right_anchor,
        (match_state.input.cursor_x, match_state.input.cursor_y),
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
        match_state.match_presentation.in_game_options.scroll_rate,
    );
    // The pan distance is in window pixels. Stock YR has no world zoom, so the
    // divide is VERA-internal and exact at zoom 1.0.
    (
        dx / match_state.input.zoom_level,
        dy / match_state.input.zoom_level,
    )
}

/// Arrow-key scroll distance for one scroll step, in world pixels.
///
/// Shift is tested before Ctrl in the original, so Shift wins when both are
/// held. The Ctrl distance is derived from the map's longer side; with no map
/// loaded there is nothing to jump across and the distance is zero.
fn keyboard_scroll_distance(match_state: &MatchState) -> f32 {
    if crate::app::input::dispatch::is_shift_held(&match_state.input) {
        (KEY_SCROLL_DISTANCE * KEY_SCROLL_SHIFT_MULTIPLIER).trunc()
    } else if crate::app::input::dispatch::is_ctrl_held(&match_state.input) {
        let cells = match_state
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
fn scroll_input_locked(match_state: &MatchState) -> bool {
    !match_state.match_diagnostics.is_replay_playback()
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.session().input_locked())
}

/// The arrow keys' scrolling over `steps`. Main_Tick's keyboard requests run
/// after logic (0x55DD42..0x55DD96), and remain pending until the next
/// Tactical__AI commit with that frame's mouse.
pub(crate) fn queue_keyboard_scroll(match_state: &mut MatchState, steps: ScrollSteps) {
    let owed = steps.owed();
    if owed == 0.0 || scroll_input_locked(match_state) {
        return;
    }
    let held = |arrow| {
        !match_state.match_presentation.message_list.editing()
            && match_state
                .input
                .camera_scroll_keys
                .held(&match_state.input.keys_held, arrow)
    };
    // In window pixels: the steps owed at one step's distance.
    let key_distance = keyboard_scroll_distance(match_state) * owed;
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
    let input = &mut match_state.input;
    if movement != (0.0, 0.0) {
        input.edge_scroll.note_scrolled();
    }
    if steps != ScrollSteps::Whole {
        movement = whole_window_pixels(&mut input.edge_scroll.key_carry, movement);
    }
    input
        .pending_camera_scroll
        .request((movement.0 / input.zoom_level, movement.1 / input.zoom_level));
}

/// The scroll steps this pass owes (see the scroll clock above). `admitted` is
/// the pass's lifecycle gate, `frames_running` says game frames are running,
/// whatever this pass's timing, and `game_frame` says one runs in this pass.
pub(crate) fn take_scroll_steps(
    input: &mut crate::app::input::state::MatchInputState,
    admitted: bool,
    frames_running: bool,
    game_frame: bool,
) -> ScrollSteps {
    let view_held = frames_running
        && (input.follow_target.is_some() || input.pending_camera_scroll.focus_running());
    let now_us = input.edge_scroll.clock_us();
    input
        .edge_scroll
        .take_scroll_steps(now_us, admitted, view_held, game_frame)
}

/// Whether the mouse or the arrow keys scrolled the view in the last pass or
/// the one before: while they do, each picture shows the view somewhere new.
pub(crate) fn scrolling(input: &crate::app::input::state::MatchInputState) -> bool {
    let clock = &input.edge_scroll;
    clock
        .last_scrolled
        .is_some_and(|at| clock.radar_timer().wrapping_sub(at) <= 1)
}

/// Sample this pass's mouse scrolling, returning world-pixel movement without
/// committing the view: Main_Tick's input poll (0x55D8AB) writes the right-drag
/// latch when `input_poll` says this pass is one, then the mouse's step of each
/// radar-timer unit in `steps` counts by its share; a Drag pan
/// ([`drag_pan`]) moves by the pass's travel instead. `None` means no
/// step was owed.
pub(crate) fn sample_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    input_poll: bool,
    steps: ScrollSteps,
) -> Option<(f32, f32)> {
    if input_poll && !scroll_input_locked(match_state) {
        latch_right_drag(renderer, &frontend.screen, &mut match_state.input);
    }
    let drag = if steps == ScrollSteps::None {
        None
    } else {
        drag_pan(platform, renderer, &frontend.screen, match_state, settings)
    };
    let movement = match (drag, steps) {
        (_, ScrollSteps::None) => return None,
        // A Drag pan moves by this pass's own travel, outside the scroll clock.
        (Some(movement), _) => movement,
        (_, ScrollSteps::Whole) => {
            let now = match_state.input.edge_scroll.radar_timer();
            unit_mouse_step(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                now,
                true,
            )
        }
        // Oldest first, so the coast ramps once per unit as it would over
        // that time.
        (_, ScrollSteps::Span { .. }) => steps.shares().fold((0.0, 0.0), |sum, (unit, share)| {
            let step = unit_mouse_step(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                unit,
                false,
            );
            (sum.0 + step.0 * share, sum.1 + step.1 * share)
        }),
    };
    let input = &mut match_state.input;
    if movement != (0.0, 0.0) {
        input.edge_scroll.note_scrolled();
    }
    if steps == ScrollSteps::Whole {
        return Some(movement);
    }
    // The carry is in window pixels; the steps are in world pixels.
    let zoom = input.zoom_level;
    let whole = whole_window_pixels(
        &mut input.edge_scroll.mouse_carry,
        (movement.0 * zoom, movement.1 * zoom),
    );
    Some((whole.0 / zoom, whole.1 / zoom))
}

/// The mouse's scroll step for radar-timer unit `unit`, in world pixels. A
/// unit is sampled once and its later passes share that step; `fresh` samples
/// it again, for a whole step taken at once.
fn unit_mouse_step(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    unit: u32,
    fresh: bool,
) -> (f32, f32) {
    match match_state.input.edge_scroll.mouse_step {
        Some((sampled, step)) if sampled == unit && !fresh => step,
        _ => {
            let step = mouse_scroll_step(
                platform,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
                unit,
            );
            match_state.input.edge_scroll.mouse_step = Some((unit, step));
            step
        }
    }
}

/// One native mouse input poll taken as one scroll step.
pub(crate) fn poll_mouse_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> (f32, f32) {
    sample_mouse_scroll(
        platform,
        renderer,
        frontend,
        match_state,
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
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    now: u32,
) -> (f32, f32) {
    if scroll_input_locked(match_state) {
        return (0.0, 0.0);
    }
    let sw = renderer.render_width(&frontend.screen) as f32;
    let sh = renderer.render_height(&frontend.screen) as f32;

    // RESIDUAL: UpdateMouseScrolling (0x00692F30) also returns at 0x00692F7F
    // while PlanMgr's hover test 0x0063AB60 finds a planning node under the
    // mouse, so a node in the one-pixel edge band holds the view; VERA scrolls.
    // gamemd's edge scroll early-returns while any tactical mouse button holds
    // the capture, so the map is frozen for the whole of a band-box or
    // right-drag gesture. The minimap-drag inhibit is VERA-internal: gamemd's
    // minimap re-centres only on press, while this flag owns the gesture here.
    if !match_state.input.tactical_mouse.captured
        && !match_state.input.minimap_press_active()
        && !touch_owns_pointer(&match_state.input)
    {
        let scroll_rate = match_state.match_presentation.in_game_options.scroll_rate;
        let active_direction = edge_scroll_intent(
            (match_state.input.cursor_x, match_state.input.cursor_y),
            sw as i32,
            sh as i32,
        );
        let requested_direction =
            active_direction.or_else(|| match_state.input.edge_scroll.coasting_direction());
        let movement_allowed = requested_direction.is_none_or(|direction| {
            camera_scroll_direction_allowed(platform, match_state, settings, direction, sw, sh)
        });
        let scroll_multiplier = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            &match_state.sim_runtime,
        )
        .map_or(DEFAULT_SCROLL_MULTIPLIER, |rules| {
            rules.general.scroll_multiplier
        });
        let (dx, dy) = edge_scroll_step_with_context(
            &mut match_state.input.edge_scroll,
            (match_state.input.cursor_x, match_state.input.cursor_y),
            sw as i32,
            sh as i32,
            scroll_rate,
            scroll_multiplier,
            match_state.input.tactical_mouse.right_held(),
            movement_allowed,
            now,
        );
        // The speed table is in window pixels. Stock YR has no world zoom, so
        // the divide is VERA-internal: it keeps the on-screen scroll rate
        // constant across VERA's zoom range and is exact at zoom 1.0.
        return (
            dx / match_state.input.zoom_level,
            dy / match_state.input.zoom_level,
        );
    }
    right_drag_pan_request(renderer, &frontend.screen, match_state)
}

/// Tactical__AI commits the accumulated request before follow (0x6D26F9),
/// clamping once against the current frame's authoritative LocalSize.
pub(crate) fn commit_camera_scroll(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    mouse: (f32, f32),
) {
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    let mut pending = std::mem::take(&mut match_state.input.pending_camera_scroll);
    let point = pending.commit(current, mouse, |point| {
        clamp_camera_point_for_state(
            platform,
            match_state,
            settings,
            point,
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        )
    });
    match_state.input.pending_camera_scroll = pending;
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

/// The admitted Logic visit owns cinematic progress, irrespective of whether
/// this visit sampled mouse input. `frame` is its pre-increment binary frame;
/// the simulation has already committed N+1 by the time presentation runs.
pub(crate) fn advance_camera_ai(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    mouse: (f32, f32),
    frame: u32,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    let admission = CameraAiFrame {
        frame,
        // The restate briefing zeroes g_ScenarioStarted while it is open
        // (0x0065F537), on the opening peer only.
        scenario_started: match_state.match_presentation.in_game_menu
            != crate::ui::pause_menu::InGameMenuState::MissionBriefing
            && match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().started()),
        // The ordinary app currently admits the offline session route with
        // native replay flags0. Native playback bit2 is covered by the shared
        // owner controls; a production playback host remains a separate gap.
        replay_blocked: false,
    };
    let mut pending = std::mem::take(&mut match_state.input.pending_camera_scroll);
    let point = pending.advance_ai(
        current,
        mouse,
        admission,
        (width as f32, height as f32),
        match_state.input.zoom_level,
        |point| {
            clamp_camera_point_for_state(
                platform,
                match_state,
                settings,
                point,
                renderer.render_width(screen) as f32,
                renderer.render_height(screen) as f32,
            )
        },
    );
    match_state.input.pending_camera_scroll = pending;
    match_state.input.camera_x = point.0;
    match_state.input.camera_y = point.1;
}

/// Team Script34 and TAction48 use FocusOn6D2420 with their literal velocity; TAction112 uses
/// SetViewToCoordInstant6D6070. Coordinates are resolved by simulation before
/// its hash, including the canonical CellClass Dummy query effects.
pub(crate) fn apply_trigger_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    coord: [i32; 3],
    velocity: Option<i32>,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let viewport = (width as f32, height as f32);
    let current = (match_state.input.camera_x, match_state.input.camera_y);
    if let Some(velocity) = velocity {
        if !match_state.input.pending_camera_scroll.focus_on(
            current,
            coord,
            velocity,
            viewport,
            match_state.input.zoom_level,
        ) {
            log::warn!("Trigger48 rejected invalid camera velocity {velocity}");
        }
    } else {
        let target = crate::util::lepton::absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        let point =
            tactical_camera_top_left(target, viewport.0, viewport.1, match_state.input.zoom_level);
        let render_size = (
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        );
        set_camera_position(&mut match_state.input, point);
        clamp_camera_to_playable_area(
            platform,
            renderer,
            match_state,
            settings,
            render_size.0,
            render_size.1,
        );
    }
}

/// Smoothing factor for zoom animation. Each frame, zoom_level moves this
/// fraction of the remaining distance toward zoom_target. 0.35 ≈ snappy ease-out.
const ZOOM_EASE: f32 = 0.35;
/// Snap threshold — when zoom_level is this close to zoom_target, jump to it.
const ZOOM_SNAP: f32 = 0.002;

/// VERA wheel zoom, live match and replay alike: each notch multiplies the
/// zoom target by 2^(1/4) (four notches double it), a wheel-up notch
/// (`lines > 0`) zooming in. Trackpad pixel deltas arrive as fractional
/// lines (`handler.rs`), so they zoom by the same factor per line.
///
/// Anchored on the cursor, as a 3D camera dollies toward the point it is
/// aimed at: the world point under the cursor stays under it while
/// `animate_zoom` eases the zoom. The cursor and the stored camera share the
/// frame's corner (`tactical_centring_size`), so `cursor / zoom + camera` is
/// that world point wherever the layout puts the battlefield.
///
/// Stock YR has no world zoom: in a live match the wheel reaches this only
/// with `[VERA] MouseWheelZoom=` on and the cursor over the battlefield;
/// otherwise it is the sidebar strip scroll, as in gamemd. Android's pinch
/// ([`pinch_zoom`]) reaches it in a battle played with Touch Controls,
/// whether or not `MouseWheelZoom=` is on.
pub(crate) fn wheel_zoom(input: &mut MatchInputState, lines: f32) {
    if !lines.is_finite() || lines == 0.0 {
        return;
    }
    let target =
        (input.zoom_target * (lines / NOTCHES_PER_DOUBLING).exp2()).clamp(MIN_ZOOM, MAX_ZOOM);
    if (target - input.zoom_target).abs() < 1e-6 {
        return;
    }
    let anchor = [input.cursor_x, input.cursor_y];
    ease_zoom_around(input, anchor, target);
}

/// Android's touch HUD pinch (`[VERA] TouchControls=`, not `MouseWheelZoom=`,
/// lets it zoom) uses the same limits and anchoring as wheel zoom.
#[cfg(target_os = "android")]
pub(crate) fn pinch_zoom(input: &mut MatchInputState, factor: f32) {
    wheel_zoom(input, factor.log2() * NOTCHES_PER_DOUBLING);
}

/// Restore the stock tactical scale when the player turns wheel zoom off.
pub(crate) fn reset_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) {
    ease_zoom_to_centre(platform, renderer, screen, match_state, settings, 1.0);
}

/// VERA: a middle-button press over the battlefield puts the wheel zoom back
/// to the stock 1. gamemd's tactical handler has no middle-button case and no
/// world zoom, so the press does nothing unless the player turned wheel zoom
/// on. Returns whether the press was taken.
pub(crate) fn middle_press_resets_view_distance(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> bool {
    let battlefield = tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let centring = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    middle_press_view_reset(
        &mut match_state.input,
        battlefield,
        centring,
        settings.mouse_wheel_zoom(),
    )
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
    if !mouse_wheel_zoom || !viewport_contains(battlefield, (input.cursor_x, input.cursor_y)) {
        return false;
    }
    ease_zoom_around(input, [width as f32 / 2.0, height as f32 / 2.0], 1.0);
    true
}

/// Ease the wheel zoom to `zoom` around the battlefield's centre
/// (`animate_zoom` keeps it in place): the reset to 1, a capture's wheel
/// zoom, and HD art's zoomed view (`render::hd_switch::DEFAULT_ZOOM`).
pub(crate) fn ease_zoom_to_centre(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    zoom: f32,
) {
    let (width, height) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    ease_zoom_around(
        &mut match_state.input,
        [width as f32 / 2.0, height as f32 / 2.0],
        zoom,
    );
}

/// Start an ease to `zoom` (clamped to the wheel's range) that keeps the
/// world point now at frame pixel `anchor` there (`animate_zoom`).
fn ease_zoom_around(input: &mut MatchInputState, anchor: [f32; 2], zoom: f32) {
    let current = input.zoom_level;
    input.zoom_anchor_world = [
        anchor[0] / current + input.camera_x,
        anchor[1] / current + input.camera_y,
    ];
    input.zoom_anchor_screen = anchor;
    input.zoom_target = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
}

/// Whether the cursor is over the battlefield rather than the sidebar column
/// or the bottom command strip, in the frame pixels the cursor uses.
pub(crate) fn cursor_over_battlefield(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> bool {
    viewport_contains(
        tactical_viewport_px(
            platform,
            renderer,
            screen,
            &match_state.match_presentation,
            settings,
        ),
        match_state.input.cursor_position(),
    )
}

/// The battlefield point the player is pointing at now, in world pixels.
pub(crate) fn spawn_pointer_world_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> Option<(f32, f32)> {
    let pointer = match_state.input.pointer_in_window()?;
    // A tap supplies window coordinates even when the hardware mouse is outside.
    if !(platform.pointer.in_client() || touch_owns_pointer(&match_state.input))
        || !cursor_over_battlefield(platform, renderer, screen, match_state, settings)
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
    let (x, y) = match_state.input.cursor_position();
    // A floating sidebar (including its radar) can cover the tactical rectangle.
    if viewport_contains(
        crate::app::state::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            &match_state.match_presentation.sidebar_layout_spec,
        )
        .column(),
        (x, y),
    ) {
        return None;
    }
    // A live control there, Phobos' superweapon column included.
    let (px, py) = match_state.input.cursor_px();
    if crate::app::input::chrome_input::control_at(&match_state.match_presentation, px, py) {
        return None;
    }
    Some(crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        x,
        y,
    ))
}

/// Whether the frame-pixel point lies inside the battlefield's rectangle.
fn viewport_contains((left, top, width, height): (u32, u32, u32, u32), (x, y): (f32, f32)) -> bool {
    let (x, y) = (x - left as f32, y - top as f32);
    x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32
}

/// Whether [`animate_zoom`] would leave the zoom and camera as they are.
pub(crate) fn zoom_settled(input: &MatchInputState) -> bool {
    (input.zoom_level - input.zoom_target).abs() <= 1e-7
}

/// Animate zoom_level toward zoom_target each frame, adjusting the camera so
/// the anchor world point stays at the anchor screen position.
pub(crate) fn animate_zoom(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) {
    let diff = match_state.input.zoom_target - match_state.input.zoom_level;
    if diff.abs() < ZOOM_SNAP {
        if (match_state.input.zoom_level - match_state.input.zoom_target).abs() > 1e-7 {
            match_state.input.zoom_level = match_state.input.zoom_target;
            let sw = renderer.render_width(screen) as f32;
            let sh = renderer.render_height(screen) as f32;
            clamp_camera_to_playable_area(platform, renderer, match_state, settings, sw, sh);
        }
        return;
    }

    match_state.input.zoom_level += diff * ZOOM_EASE;

    // Adjust camera so the anchor world point stays at the anchor screen position:
    //   anchor_world_x = anchor_screen_x / zoom + camera_x
    //   camera_x = anchor_world_x - anchor_screen_x / zoom
    let point = (
        match_state.input.zoom_anchor_world[0]
            - match_state.input.zoom_anchor_screen[0] / match_state.input.zoom_level,
        match_state.input.zoom_anchor_world[1]
            - match_state.input.zoom_anchor_screen[1] / match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, point);

    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    clamp_camera_to_playable_area(platform, renderer, match_state, settings, sw, sh);
}

/// Camera top-left, in world pixels, that puts `world` at the centre of the
/// **tactical** viewport rather than the centre of the window.
///
/// Original UpdateViewport6D8B30 truncates the integer viewport half before
/// subtracting it (6D8B57..6D8B90). Preserve that odd-dimension behavior. VERA's
/// presentation-only zoom divides those window-pixel half-extents into world
/// pixels. Executed controls: fast_scroll.json/camera_save_load.
pub(crate) fn tactical_camera_top_left(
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
pub(crate) fn tactical_viewport_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (u32, u32, u32, u32) {
    crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .tactical_rect()
}

/// The tactical view's height in world pixels, where a blit clipped to the
/// view ends (`DrawState::fx_params` w).
pub(crate) fn tactical_view_height(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> f32 {
    tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    )
    .3 as f32
        / match_state.input.zoom_level
}

/// The tactical dimensions of the current match frame: Active YR's frame less
/// the sidebar column and the bottom strip, at the Sidebar size
/// (`ui::sidebar::SidebarFrame::tactical_size`).
pub(crate) fn tactical_viewport_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (u32, u32) {
    crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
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
pub(crate) fn tactical_centring_size(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (u32, u32) {
    let (x, y, width, height) =
        tactical_viewport_px(platform, renderer, screen, presentation, settings);
    (width + 2 * x, height + 2 * y)
}

/// The battlefield's top-left corner, in frame pixels.
pub(crate) fn tactical_origin_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (i32, i32) {
    let (x, y, _, _) = tactical_viewport_px(platform, renderer, screen, presentation, settings);
    (x as i32, y as i32)
}

/// What an overlay laid out in the battlefield's own pixels (its corner at
/// 0, 0) adds to them for a screen-space lane: the world camera the UI shader
/// subtracts, plus the battlefield's corner in the frame.
pub(crate) fn battlefield_lane_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> [f32; 2] {
    let (x, y) = tactical_origin_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    [
        match_state.input.camera_x + x as f32,
        match_state.input.camera_y + y as f32,
    ]
}

/// The battlefield's top-left corner in the frame, in world pixels at the
/// view's zoom: the stored camera plus this is the world point shown there.
pub(crate) fn tactical_origin_world(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> (f32, f32) {
    let (x, y, _, _) = tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let zoom = match_state.input.zoom_level;
    (x as f32 / zoom, y as f32 / zoom)
}

/// World-pixel position of a cell's **projected cell coordinate** — the point a
/// "go here" camera move should land on, and where an entity standing on that
/// cell is drawn.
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
pub(crate) fn cell_centre_world_point(rx: u16, ry: u16, z: u8) -> (f32, f32) {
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
pub(crate) fn selection_view_centre_leptons(coords: &[(i32, i32, i32)]) -> Option<(i32, i32, i32)> {
    let count = i32::try_from(coords.len()).ok().filter(|n| *n > 0)?;
    // Native accumulates in a 32-bit register and wraps; a debug build would
    // otherwise panic where gamemd keeps going. Unreachable below five figures
    // of selected units, but the project's scale target is 20 000.
    let sum = coords.iter().fold((0i32, 0i32, 0i32), |acc, c| {
        (
            acc.0.wrapping_add(c.0),
            acc.1.wrapping_add(c.1),
            acc.2.wrapping_add(c.2),
        )
    });
    // C integer division truncates toward zero, and so does Rust's.
    let mean = (sum.0 / count, sum.1 / count, sum.2 / count);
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

    let divisor = count - 1;
    Some((
        (sum.0 - outlier.0) / divisor,
        (sum.1 - outlier.1) / divisor,
        (sum.2 - outlier.2) / divisor,
    ))
}

/// Put an absolute lepton coordinate at the centre of the tactical viewport.
///
/// `TacticalClass__SetViewToCoordInstant` takes the whole coordinate, so the
/// centre keeps both its sub-cell offset and its **Z**: the Z runs through
/// `Tactical__AdjustForZ`, and dropping it would miss by 15 px per elevation
/// level and by 216 px on an aircraft at the stock `FlightLevel` of 1500.
pub(crate) fn center_camera_on_lepton_point(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    lepton_x: i32,
    lepton_y: i32,
    lepton_z: i32,
) {
    let world = crate::util::lepton::absolute_leptons_to_screen(lepton_x, lepton_y, lepton_z);
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let (cx, cy) = tactical_camera_top_left(
        world,
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, (cx, cy));
    clamp_camera_to_playable_area(platform, renderer, match_state, settings, sw, sh);
}

/// Home7315A0: use the shared SetView6D6070 owner, then clear the Follow
/// pair through the input owner (4AEB30 at731826), even without a target.
/// Refresh an armed building's foundation (4A91B0 at73181A) after SetView.
pub(crate) fn apply_home_camera(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    coord: Option<[i32; 3]>,
) {
    if let Some([x, y, z]) = coord {
        center_camera_on_lepton_point(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            settings,
            x,
            y,
            z,
        );
    }
    crate::app::match_runtime::sim_tick::update_building_placement_preview(
        platform,
        renderer,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        settings,
        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
    );
    match_state.input.follow_target = None;
    // A complete redraw (`0x00731832`): the move keeps the Z seed.
    renderer.native_z_seed.complete_redraw();
}

/// `CenterView` (Numpad 5 in the stock archive): snap the tactical view onto the
/// current selection. Nothing selected means nothing happens.
pub(crate) fn center_view_on_selection(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let ordered = crate::app::input::dispatch::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let coords: Vec<(i32, i32, i32)> = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        ordered
            .iter()
            .filter_map(|id| sim.entities().get(*id))
            .map(|entity| entity_lepton_coord(sim, entity))
            .collect()
    };
    let Some((cx, cy, cz)) = selection_view_centre_leptons(&coords) else {
        return;
    };
    center_camera_on_lepton_point(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        settings,
        cx,
        cy,
        cz,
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
pub(crate) fn toggle_follow_target(
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
) {
    let already_following = match_state.input.follow_target.is_some();
    let first_selected = crate::app::input::dispatch::selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .first()
    .copied();
    match_state.input.follow_target = match first_selected {
        Some(id) if !already_following => Some(id),
        _ => None,
    };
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
pub(crate) fn update_follow_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    outputs: &[crate::sim::world::LifecycleOutput],
) {
    let Some(id) = match_state.input.follow_target else {
        return;
    };
    if outputs.contains(&crate::sim::world::LifecycleOutput::FollowReleased { stable_id: id }) {
        match_state.input.follow_target = None;
        return;
    }
    let coord = match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .and_then(|sim| {
            sim.entities()
                .get(id)
                .filter(|entity| {
                    entity.lifecycle.object_alive() && entity.seldom.selection.is_selected()
                })
                .map(|entity| entity_lepton_coord(sim, entity))
        });
    let Some((x, y, z)) = coord else {
        match_state.input.follow_target = None;
        return;
    };
    center_camera_on_lepton_point(platform, renderer, screen, match_state, settings, x, y, z);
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
) -> (i32, i32, i32) {
    let coord = crate::sim::movement::ground_pose::object_location(entity, sim.resolved_terrain());
    (coord.x, coord.y, coord.z)
}

pub(crate) fn center_camera_on_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    rx: u16,
    ry: u16,
) {
    let z = match_state
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level);
    let world = cell_centre_world_point(rx, ry, z);
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let (tactical_w, tactical_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let (cx, cy) = tactical_camera_top_left(
        world,
        tactical_w as f32,
        tactical_h as f32,
        match_state.input.zoom_level,
    );
    set_camera_position(&mut match_state.input, (cx, cy));
    clamp_camera_to_playable_area(platform, renderer, match_state, settings, sw, sh);
}

pub(crate) fn clamp_camera_to_playable_area(
    platform: &PlatformState,
    renderer: &RendererState,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    sw: f32,
    sh: f32,
) {
    constrain_zoom_to_texture(renderer, &mut match_state.input, sw, sh);
    let (camera_x, camera_y) = clamp_camera_point_for_state(
        platform,
        match_state,
        settings,
        (match_state.input.camera_x, match_state.input.camera_y),
        sw,
        sh,
    );
    match_state.input.camera_y = camera_y;
    match_state.input.camera_x = camera_x;
}

fn constrain_zoom_to_texture(
    renderer: &RendererState,
    input: &mut MatchInputState,
    sw: f32,
    sh: f32,
) {
    // VERA-only zoom: the complete logical view must fit the one A source.
    // A truncated texture would make its missing edge appear fully revealed.
    // Native1x is unaffected: the render target itself already fits this limit.
    let texture_floor = extent_zoom_floor(
        [sw, sh],
        renderer.gpu.device().limits().max_texture_dimension_2d,
    );
    #[cfg(feature = "video")]
    let minimum_zoom = input
        .zoom_floor_override
        .unwrap_or(MIN_ZOOM)
        .max(texture_floor);
    #[cfg(not(feature = "video"))]
    let minimum_zoom = MIN_ZOOM.max(texture_floor);
    input.zoom_level = input.zoom_level.clamp(minimum_zoom, MAX_ZOOM);
    input.zoom_target = input.zoom_target.clamp(minimum_zoom, MAX_ZOOM);
}

fn extent_zoom_floor(extent: [f32; 2], texture_limit: u32) -> f32 {
    extent[0].max(extent[1]) / texture_limit as f32
}

/// The current normalized MapClass LocalSize and its revision, read from the
/// simulation for every consumer, so trigger action 0x28 and a restored
/// timeline reach the minimap's `(bounds, revision)` gate on its next frame.
pub(crate) fn playfield_presentation_authority(
    sim_runtime: &SimHost,
) -> (Option<crate::map::playfield::PlayfieldBounds>, u64) {
    // Non-match renderer fixtures have no MapClass authority.
    sim_runtime
        .runtime()
        .map_or((None, 0), |runtime| runtime.view().playfield_authority())
}

fn clamp_camera_point_for_state(
    platform: &PlatformState,
    match_state: &MatchState,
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
    let (frame_w, frame_h) = (sw.max(0.0) as u32, sh.max(0.0) as u32);
    let (origin_x, origin_y, viewport_w, viewport_h) = crate::app::state::sidebar_frame_for(
        platform,
        settings,
        &match_state.match_presentation.sidebar_layout_spec,
        frame_w,
        frame_h,
    )
    .tactical_rect();
    let viewport = (viewport_w as f32, viewport_h as f32);
    // What has to stay inside the map is the battlefield, which a layout may
    // start further in than the frame's corner, where the stored camera is.
    let zoom = match_state.input.zoom_level;
    let origin = (origin_x as f32 / zoom, origin_y as f32 / zoom);
    let point = (point.0 + origin.0, point.1 + origin.1);
    let to_camera = |corner: (f32, f32)| (corner.0 - origin.0, corner.1 - origin.1);
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        // The radar rectangle enumerates mode-zero cells. Tactical6D8640
        // instead reads the five final MapClass LocalSize fields directly,
        // including its northern headroom. These are distinct consumers of
        // the same map authority, not interchangeable pixel rectangles.
        return to_camera(
            runtime
                .view()
                .playfield_authority()
                .0
                .map_or(point, |bounds| {
                    clamp_camera_point_to_local_bounds(point, bounds, viewport, zoom)
                }),
        );
    }
    // Renderer fixtures without a simulation clamp to the whole grid.
    let Some(grid) = &match_state.match_presentation.terrain_grid else {
        return to_camera(point);
    };
    to_camera(clamp_camera_point_to_rect(
        point,
        (
            grid.origin_x,
            grid.origin_y,
            grid.world_width,
            grid.world_height,
        ),
        viewport,
        zoom,
    ))
}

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
pub(crate) fn tactical_scroll_rect(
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
pub(crate) fn tactical_view_area(sim_runtime: &SimHost) -> Option<(f32, f32, f32, f32)> {
    let runtime = sim_runtime.runtime()?;
    let bounds = runtime.view().playfield_authority().0?;
    Some(shown_world_rect(tactical_scroll_rect(bounds)))
}

/// Video-only: fit the entire playable map into one frame and pin the camera
/// to its centre. The zoom may fall below the game's 0.5 wheel floor; the
/// GPU texture floor still applies in `clamp_camera_to_playable_area`.
#[cfg(feature = "video")]
pub(crate) fn frame_whole_tactical_view(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
) -> anyhow::Result<()> {
    use anyhow::{Context as _, ensure};

    let (x, y, world_w, world_h) = tactical_view_area(&match_state.sim_runtime)
        .context("the loaded map has no visible area for a whole-map video")?;
    ensure!(
        world_w > 0.0 && world_h > 0.0,
        "the map's visible area is empty"
    );
    let (view_w, view_h) = tactical_centring_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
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
    match_state.input.zoom_level = zoom;
    match_state.input.zoom_target = zoom;
    match_state.input.zoom_floor_override = Some(zoom);
    set_camera_position(&mut match_state.input, (cx, cy));
    let (sw, sh) = (
        renderer.render_width(screen) as f32,
        renderer.render_height(screen) as f32,
    );
    clamp_camera_to_playable_area(platform, renderer, match_state, settings, sw, sh);
    Ok(())
}

fn clamp_camera_point_to_rect(
    point: (f32, f32),
    area: (f32, f32, f32, f32),
    viewport: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    let (x_min, y_min, area_w, area_h) = shown_world_rect(area);
    let visible_w = viewport.0 / zoom;
    let visible_h = viewport.1 / zoom;
    let x_max = x_min + area_w - visible_w;
    let y_max = y_min + area_h - visible_h;

    // Native comparison order is Y low/high, then X low/high. Each side is a
    // strict comparison, so an exact boundary remains untouched. When a map
    // is smaller than the tactical viewport, the native low/high pair is
    // inverted and alternates on every presentation frame (native control:
    // fast_scroll.json/focus_view_larger_than_local_rect). For large viewports
    // and VERA's presentation-only zoom, center that axis instead; repeated
    // clamps must leave the committed view unchanged.
    let clamp_axis = |value: f32, low: f32, high: f32, extent: f32, visible: f32| {
        if extent <= visible {
            low + (extent - visible) / 2.0
        } else if value < low {
            low
        } else if value > high {
            high
        } else {
            value
        }
    };
    let x = clamp_axis(point.0, x_min, x_max, area_w, visible_w);
    let y = clamp_axis(point.1, y_min, y_max, area_h, visible_h);
    (x, y)
}

fn camera_scroll_direction_allowed(
    platform: &PlatformState,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
    direction: ScrollDir,
    sw: f32,
    sh: f32,
) -> bool {
    if match_state.match_presentation.terrain_grid.is_none() {
        return true;
    }
    let (dx, dy) = OCTANT_DELTA[scroll_dir_octant(direction)];
    let candidate = (
        match_state.input.camera_x + dx / match_state.input.zoom_level,
        match_state.input.camera_y + dy / match_state.input.zoom_level,
    );
    let clamped = clamp_camera_point_for_state(platform, match_state, settings, candidate, sw, sh);
    requested_scroll_survives_clamp(
        (match_state.input.camera_x, match_state.input.camera_y),
        clamped,
        direction,
    )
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
pub(crate) fn right_drag_pan_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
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
    if !match_state.input.tactical_mouse.right_drag_owns_frame()
        || !match_state.input.tactical_mouse.right_pan_engaged
    {
        return None;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let mut mask: u8 = 0;
    for (bit, dir) in [ScrollDir::N, ScrollDir::E, ScrollDir::S, ScrollDir::W]
        .into_iter()
        .enumerate()
    {
        if !camera_scroll_direction_allowed(platform, match_state, settings, dir, sw, sh) {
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
pub(crate) fn touch_owns_pointer(input: &crate::app::input::state::MatchInputState) -> bool {
    input.cursor_from_touch || input.touch_mapper.pan_active()
}

/// Active edge intent plus whether the tactical clamp removes all requested
/// components. Cursor feedback and motion both use this exact probe.
/// RESIDUAL: native also shows the coast direction's arrow while the view
/// coasts off the edge (0x00692D52 reaches the cursor calls at 0x00692DFF and
/// 0x00692E0F); VERA shows it only at the edge, a fraction of a second less.
pub(crate) fn edge_scroll_cursor_state(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> Option<(ScrollDir, bool)> {
    // The band is inhibited for motion (`poll_mouse_scroll`), so it must not
    // light its arrow either.
    if touch_owns_pointer(&match_state.input) {
        return None;
    }
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let direction = edge_scroll_intent(
        (match_state.input.cursor_x, match_state.input.cursor_y),
        sw as i32,
        sh as i32,
    )?;
    Some((
        direction,
        !camera_scroll_direction_allowed(platform, match_state, settings, direction, sw, sh),
    ))
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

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
        mouse.begin_right_drag((100.0, 100.0), None);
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
        mouse.begin_right_drag((100.0, 100.0), None);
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
        mouse.begin_right_drag((100.0, 100.0), None);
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
            mouse.begin_right_drag((250.0, 250.0), None);
        }
        assert_eq!(
            mouse.right_anchor,
            (0.0, 0.0),
            "the swallowed right press left the anchor alone"
        );
        assert!(mouse.end_left_press());
        assert!(mouse.press_may_arm(), "the byte is free again");
    }

    /// The window the Drag tests put the pointer back in.
    const DRAG_WINDOW: (f32, f32) = (800.0, 600.0);

    /// A pass of the default rate (three view pixels a pixel) that records
    /// where it moved the OS pointer.
    fn drag_pass(
        input: &mut MatchInputState,
        scroll: RightDragScroll,
        resolution_scale: f32,
        moves: &mut Vec<(f32, f32)>,
    ) -> Option<(f32, f32)> {
        drag_pan_pass(input, scroll, DRAG_WINDOW, resolution_scale, 3, |to| {
            moves.push(to);
            Ok::<(), &str>(())
        })
    }

    /// A right press with the pointer at window point `at`, its pan engaged.
    fn engaged_drag(at: (f32, f32)) -> MatchInputState {
        let mut input = MatchInputState::new(Default::default());
        input.set_cursor_from_window(at, None, false);
        let mouse = &mut input.tactical_mouse;
        mouse.record_physical_button(winit::event::MouseButton::Right, true);
        mouse.begin_right_drag(at, Some(at));
        mouse.right_threshold_crossed = true;
        mouse.right_pan_engaged = true;
        input
    }

    /// A Drag pass moves by the pointer's travel since the last pass, puts
    /// both pointers back on the press point, and stops in the pass the hand
    /// does, wherever the press was.
    #[test]
    fn drag_pass_moves_by_each_pass_travel_and_puts_the_pointer_back() {
        use RightDragScroll::{Drag, DragInverted};
        let mut moves = Vec::new();
        let mut input = MatchInputState::new(Default::default());
        input.set_cursor_from_window((200.0, 150.0), None, false);
        input
            .tactical_mouse
            .record_physical_button(winit::event::MouseButton::Right, true);
        let (press, pointer) = (input.cursor_position(), input.pointer_for_press());
        input.tactical_mouse.begin_right_drag(press, pointer);
        input.set_cursor_from_window((210.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            None,
            "nothing before the pan engages"
        );
        let poll =
            input
                .tactical_mouse
                .poll_right_drag(input.cursor_position(), (4, 4), false, 1.0);
        assert_eq!(poll, RightDragPoll::Pan);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((30.0, 0.0)),
            "the crossing travel moves at once"
        );
        assert_eq!(moves, [(200.0, 150.0)]);
        assert_eq!(input.cursor_position(), (200.0, 150.0));
        assert_eq!(input.pointer_in_window(), Some((200.0, 150.0)));

        let at_rest = drag_pass(&mut input, Drag, 1.0, &mut moves);
        assert_eq!(at_rest, Some((0.0, 0.0)));
        assert_eq!(moves.len(), 1, "a pointer on the press point stays");
        input.set_cursor_from_window((204.0, 149.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((12.0, -3.0))
        );
        input.set_cursor_from_window((195.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, DragInverted, 1.0, &mut moves),
            Some((15.0, 0.0))
        );

        // At a 200% resolution zoom a window pixel is half a frame pixel, a
        // pixel and a half of view: the part pixel waits for the next pass,
        // and a release drops only a part pixel.
        input.set_cursor_from_window((203.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 2.0, &mut moves),
            Some((4.0, 0.0))
        );
        input.set_cursor_from_window((201.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 2.0, &mut moves),
            Some((2.0, 0.0))
        );
        assert_eq!(input.tactical_mouse.end_right_press(), Some(false));
        assert_eq!(drag_pass(&mut input, Drag, 1.0, &mut moves), None);
    }

    /// The pointer goes back to a whole window pixel at least ten inside the
    /// window, so a warp in whole pixels lands where the next pass measures
    /// from, and a drag pressed on an edge can still travel outward. On the
    /// left edge pixel gamemd's border rules would move 60 pixels a step with
    /// the hand still, and 60 for a pixel toward the edge.
    #[test]
    fn drag_puts_the_pointer_back_on_a_whole_pixel_inside_the_edges() {
        use RightDragScroll::Drag;
        let mut moves = Vec::new();
        let mut input = engaged_drag((0.0, 150.0));
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((0.0, 0.0))
        );
        assert!(moves.is_empty(), "a still hand leaves the pointer alone");
        // Down along the edge: the pointer goes back inside, the drawn cursor
        // to the press point.
        input.set_cursor_from_window((0.0, 153.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((0.0, 9.0))
        );
        assert_eq!(moves, [(10.0, 150.0)]);
        assert_eq!(input.cursor_position(), (0.0, 150.0));
        // Outward from there, and still at rest.
        input.set_cursor_from_window((4.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((-18.0, 0.0))
        );
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((0.0, 0.0))
        );
        let mut input = engaged_drag((799.0, 599.0));
        input.set_cursor_from_window((799.0, 598.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((0.0, -3.0))
        );
        assert_eq!(moves.last(), Some(&(789.0, 589.0)));

        // A press between pixels: the first pass measures from it, later ones
        // from the whole pixel the pointer went to, so the warp's own event
        // (X11) moves nothing.
        let mut input = engaged_drag((200.6, 150.4));
        input.set_cursor_from_window((203.6, 150.4), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((9.0, 0.0))
        );
        assert_eq!(moves.last(), Some(&(200.0, 150.0)));
        input.set_cursor_from_window((200.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((0.0, 0.0))
        );
        input.set_cursor_from_window((199.0, 150.0), None, false);
        assert_eq!(
            drag_pass(&mut input, Drag, 1.0, &mut moves),
            Some((-3.0, 0.0))
        );
    }

    /// The view moves 12/(rate+1) pixels a pixel however the travel splits
    /// into passes: at rate 4, five passes of a pixel move it 12, as one pass
    /// of five does, where gamemd's whole steps would move 10 and 11.
    #[test]
    fn drag_keeps_the_part_pixel_between_passes() {
        let mut input = engaged_drag((200.0, 150.0));
        let pass = |input: &mut MatchInputState, to: (f32, f32)| {
            input.set_cursor_from_window(to, None, false);
            let ok = |_: (f32, f32)| Ok::<(), &str>(());
            drag_pan_pass(input, RightDragScroll::Drag, DRAG_WINDOW, 1.0, 4, ok)
                .expect("a Drag pass")
        };
        let mut moved = (0.0, 0.0);
        for _ in 0..5 {
            let step = pass(&mut input, (201.0, 149.0));
            moved = (moved.0 + step.0, moved.1 + step.1);
        }
        assert_eq!(moved, (12.0, -12.0));
        assert_eq!(pass(&mut input, (205.0, 145.0)), (12.0, -12.0));
    }

    /// Only a press the pointer made drags by travel, and Glide never does. A
    /// window that refuses to move the pointer leaves the rest of that drag to
    /// the stock pan, and the next press tries again; the refusal is logged
    /// once a run.
    #[test]
    fn drag_methods_glide_without_a_pointer_to_put_back() {
        use RightDragScroll::{Drag, DragInverted, Glide};
        let mut moves = Vec::new();
        let mut input = engaged_drag((200.0, 150.0));
        input.set_cursor_from_window((205.0, 150.0), None, false);
        assert!(input.tactical_mouse.drags_by_travel(DragInverted));
        assert_eq!(drag_pass(&mut input, Glide, 1.0, &mut moves), None);
        input.tactical_mouse.begin_right_drag((200.0, 150.0), None);
        input.tactical_mouse.right_threshold_crossed = true;
        input.tactical_mouse.right_pan_engaged = true;
        let touch = drag_pass(&mut input, Drag, 1.0, &mut moves);
        assert_eq!(touch, None, "a touch's press has no pointer");
        assert!(moves.is_empty());

        let mut input = engaged_drag((200.0, 150.0));
        input.set_cursor_from_window((205.0, 150.0), None, false);
        let refuse = |_: (f32, f32)| Err::<(), &str>("refused");
        assert_eq!(
            drag_pan_pass(&mut input, Drag, DRAG_WINDOW, 1.0, 3, refuse),
            None
        );
        assert_eq!(
            input.cursor_position(),
            (205.0, 150.0),
            "the stock pan reads the offset"
        );
        assert_eq!(drag_pass(&mut input, Drag, 1.0, &mut moves), None);
        assert!(moves.is_empty(), "no second try this drag");
        input.tactical_mouse.reset_for_new_view();
        input.tactical_mouse.reset_on_focus_loss();
        assert!(input.tactical_mouse.warp_refusal_logged);
        input
            .tactical_mouse
            .begin_right_drag((200.0, 150.0), Some((200.0, 150.0)));
        assert!(
            input.tactical_mouse.drags_by_travel(Drag),
            "the next press tries"
        );
    }

    /// A pass of the default rate on a window that holds the pointer still.
    fn held_pass(
        input: &mut MatchInputState,
        scroll: RightDragScroll,
        resolution_scale: f32,
    ) -> Option<(f32, f32)> {
        held_drag_pan_pass(input, scroll, resolution_scale, 3)
    }

    /// Where the window holds the pointer still (macOS), a Drag pass moves by
    /// the mouse's own motion since the last pass, from the press on, and
    /// leaves the pointer and the drawn cursor alone. A still hand stops the
    /// view in that pass, and the part pixel waits as on the put-back path.
    #[test]
    fn held_drag_moves_by_the_mouse_motion_and_leaves_the_pointer() {
        use RightDragScroll::{Drag, DragInverted};
        let mut input = MatchInputState::new(Default::default());
        input.set_cursor_from_window((200.0, 150.0), None, false);
        assert!(
            !input.tactical_mouse.note_pointer_motion((3.0, 0.0)),
            "no drag gathers nothing"
        );
        input
            .tactical_mouse
            .record_physical_button(winit::event::MouseButton::Right, true);
        let (press, pointer) = (input.cursor_position(), input.pointer_for_press());
        input.tactical_mouse.begin_right_drag(press, pointer);
        assert!(input.tactical_mouse.note_pointer_motion((4.0, 0.0)));
        input.set_cursor_from_window((204.0, 150.0), None, false);
        assert!(input.tactical_mouse.note_pointer_motion((5.5, 0.0)));
        input.set_cursor_from_window((209.5, 150.0), None, false);
        assert_eq!(
            held_pass(&mut input, Drag, 1.0),
            None,
            "nothing before the pan engages"
        );
        let poll =
            input
                .tactical_mouse
                .poll_right_drag(input.cursor_position(), (4, 4), false, 1.0);
        assert_eq!(poll, RightDragPoll::Pan);
        assert!(input.tactical_mouse.pans_by_travel(Drag));
        // The travel since the press moves at once: 9.5 pixels, 28.5 of view.
        assert_eq!(held_pass(&mut input, Drag, 1.0), Some((28.0, 0.0)));
        assert_eq!(input.cursor_position(), (209.5, 150.0));
        assert_eq!(input.pointer_in_window(), Some((209.5, 150.0)));
        // The held pointer's own events carry no travel, and the half pixel
        // waits for the next motion.
        input.set_cursor_from_window((209.5, 150.0), None, false);
        assert_eq!(held_pass(&mut input, Drag, 1.0), Some((0.0, 0.0)));
        input.tactical_mouse.note_pointer_motion((0.5, -2.0));
        assert_eq!(held_pass(&mut input, Drag, 1.0), Some((2.0, -6.0)));
        input.tactical_mouse.note_pointer_motion((-2.0, 4.0));
        assert_eq!(held_pass(&mut input, DragInverted, 1.0), Some((6.0, -12.0)));
        // A 200% resolution zoom: a pixel and a half of view a pixel.
        input.tactical_mouse.note_pointer_motion((1.0, 0.0));
        assert_eq!(held_pass(&mut input, Drag, 2.0), Some((1.0, 0.0)));
        input.tactical_mouse.note_pointer_motion((1.0, 0.0));
        assert_eq!(held_pass(&mut input, Drag, 2.0), Some((2.0, 0.0)));

        // A release ends the drag, and motion after it gathers nothing.
        assert_eq!(input.tactical_mouse.end_right_press(), Some(false));
        assert!(!input.tactical_mouse.note_pointer_motion((5.0, 5.0)));
        assert!(!input.tactical_mouse.pans_by_travel(Drag));
        assert_eq!(held_pass(&mut input, Drag, 1.0), None);
    }

    /// A press drops motion left from before it; Glide and a touch's press
    /// pan the stock way, and a band box's left button takes the frame.
    #[test]
    fn held_drag_glides_for_glide_and_a_touch() {
        use RightDragScroll::{Drag, Glide};
        let mut input = engaged_drag((200.0, 150.0));
        assert!(input.tactical_mouse.note_pointer_motion((7.0, 0.0)));
        input
            .tactical_mouse
            .begin_right_drag((200.0, 150.0), Some((200.0, 150.0)));
        input.tactical_mouse.right_threshold_crossed = true;
        input.tactical_mouse.right_pan_engaged = true;
        assert_eq!(
            held_pass(&mut input, Drag, 1.0),
            Some((0.0, 0.0)),
            "a new press starts from nothing"
        );
        assert!(input.tactical_mouse.note_pointer_motion((1.0, 0.0)));
        assert!(!input.tactical_mouse.pans_by_travel(Glide));
        assert_eq!(held_pass(&mut input, Glide, 1.0), None);
        input
            .tactical_mouse
            .record_physical_button(winit::event::MouseButton::Left, true);
        assert!(!input.tactical_mouse.note_pointer_motion((1.0, 0.0)));
        assert_eq!(held_pass(&mut input, Drag, 1.0), None);

        let mut input = engaged_drag((200.0, 150.0));
        input.tactical_mouse.begin_right_drag((200.0, 150.0), None);
        input.tactical_mouse.right_threshold_crossed = true;
        input.tactical_mouse.right_pan_engaged = true;
        assert!(
            !input.tactical_mouse.note_pointer_motion((5.0, 0.0)),
            "a touch's press has no mouse"
        );
        assert_eq!(held_pass(&mut input, Drag, 1.0), None);
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "fast_scroll_tests.rs"]
mod fast_scroll_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "camera_bounds_tests.rs"]
mod camera_bounds_tests;

#[cfg(test)]
#[test]
fn wheel_zoom_is_continuous_anchored_on_the_cursor_and_clamped_at_the_ends() {
    use crate::app::input::state::MatchInputState;
    let mut input = MatchInputState::new(Default::default());
    (input.camera_x, input.camera_y) = (300.0, 200.0);
    (input.cursor_x, input.cursor_y) = (640.0, 100.0);
    // Four notches double the zoom; half a line (a trackpad) moves it by
    // 2^(1/8), not to a step.
    wheel_zoom(&mut input, 4.0);
    assert!((input.zoom_target - 2.0).abs() < 1e-6);
    assert_eq!(input.zoom_level, 1.0, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen, [640.0, 100.0]);
    assert_eq!(input.zoom_anchor_world, [940.0, 300.0]);
    input.zoom_target = 1.0;
    wheel_zoom(&mut input, -0.5);
    assert!((input.zoom_target - 0.125_f32.exp2().recip()).abs() < 1e-6);
    // The ends hold; no notch is lost to a tier.
    wheel_zoom(&mut input, -100.0);
    assert_eq!(input.zoom_target, MIN_ZOOM);
    wheel_zoom(&mut input, 100.0);
    assert_eq!(input.zoom_target, MAX_ZOOM);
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
        (input.zoom_level, input.zoom_target) = (huge, huge);
        (input.camera_x, input.camera_y) = (300.0, 200.0);
        (input.cursor_x, input.cursor_y) = cursor;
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
    assert_eq!(input.zoom_target, 1.0);
    assert_eq!(input.zoom_level, huge, "the ease is animate_zoom's");
    assert_eq!(input.zoom_anchor_screen, [500.0, 350.0]);
    assert_eq!(
        input.zoom_anchor_world,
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
    assert_eq!(input.zoom_target, huge);
    let mut input = zoomed_out((1000.0, 350.0));
    assert!(!middle_press_view_reset(
        &mut input,
        battlefield,
        viewport,
        true
    ));
    assert_eq!(input.zoom_target, huge);
}
