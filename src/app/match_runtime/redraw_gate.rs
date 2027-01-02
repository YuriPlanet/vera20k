//! Redraw scheduling for a visible window.
//!
//! Offline, a picture that did not change was still drawn on every display
//! refresh: the in-game menu pages over a frozen match, and the battlefield
//! between game frames, kept the GPU busy (issue #3605). After a present
//! whose picture can stand, `about_to_wait` probes instead of redrawing: the
//! probe runs the ordinary pass (match service, audio and presentation
//! timers) and stops short of drawing while the picture's inputs are
//! unchanged, so every drawn frame still follows exactly one service. Window
//! events draw at once.
//!
//! A picture that does change is limited as well (issue #4032): a draw on
//! every refresh is more than a weak GPU can carry. Each present leaves
//! [`DrawLimits`] for the draws after it, and explicit `request_redraw` calls
//! follow them too, because most shell pages ask for the next draw from the
//! end of each one. Pointer motion alone waits longer: the window system
//! draws the cursor (`input::hardware_cursor`), so a move only changes what
//! the pointer hovers, which gamemd also shows once per game frame. While a
//! draw waits the loop keeps probing, so the match service holds its cadence.
//! A probing loop also wakes when the match's next frame comes due
//! ([`RedrawGate::probe_wake`]): each frame then ticks and draws on time, not
//! up to a service interval late.
//!
//! The battlefield stands only while nothing on it moves by itself. Effects
//! that step inside the tactical composite or read its clock (electric
//! bolts, trails, radiation beams, laser jitter, airstrike flares,
//! mind-control links, psychic lines, planning dashes, superweapon range
//! pulses, flying credits) move once per Main_Tick
//! ([`crate::app::presentation::tactical_composite`]), so the picture keys on
//! the tick count. Owners stepped once per pass or once per draw after a
//! wall-clock interval (zoom easing, radar housing and movies, the power bar,
//! the chrono screen, message typing) keep drawing until they settle; the
//! cursor animation and superweapon timer blinks draw again once their
//! deadline passes.
//!
//! A network match composites on every draw, as ThrottleFrame renders while
//! it waits, so its battlefield stands between frames only while the last
//! composite held none of those effects or lines
//! ([`crate::app::presentation::tactical_composite::TacticalComposite::animated`])
//! and no recovery line, which reads the wall clock, shows.

use super::frame_pacer::{FRAME_BUCKET, SERVICE_WAKE};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::shell_route::ScreenPage;
use crate::ui::pause_menu::InGameMenuState;
use crate::util::time::{Duration, Instant};

/// Default interval between draws of a changing battlefield, about 62 per second.
pub const PICTURE_INTERVAL: Duration = FRAME_BUCKET;

/// With high refresh enabled, a changing battlefield can use each monitor
/// refresh. The default also allows this while scrolling with VSync. Recent
/// draw work excludes the wait for the screen and must fit in half a refresh
/// to leave time for the match. Ask the window for its rate only when needed.
pub fn screen_picture_interval(
    profile: &RetailOptionsProfile,
    scrolling: bool,
    draw_work: Duration,
    monitor_rate: impl FnOnce() -> Option<u32>,
) -> Duration {
    if !profile.high_refresh_rate_in_battle() && !(profile.vsync() && scrolling) {
        return PICTURE_INTERVAL;
    }
    let Some(millihertz) = monitor_rate().filter(|rate| (30_000..=1_000_000).contains(rate)) else {
        return PICTURE_INTERVAL;
    };
    let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz));
    if draw_work > refresh / 2 {
        // FIFO already limits slow displays. A software-paced fallback must
        // also stay within the monitor's refresh rate.
        return if profile.vsync() {
            PICTURE_INTERVAL
        } else {
            PICTURE_INTERVAL.max(refresh)
        };
    }
    // FIFO waits for the screen. Admit the draw slightly early to avoid
    // missing a refresh. Without VSync the software deadline sets the pace.
    if profile.vsync() {
        refresh - refresh / 16
    } else {
        refresh
    }
}

/// Same as [`screen_picture_interval`], plus a VSync early-wake lead when a
/// high-refresh display is divided down to an integer multiple of refreshes
/// near [`PICTURE_INTERVAL`] (for example every 2nd refresh on a 120 Hz screen
/// when high refresh in battle is off). Anchoring the next wake to
/// `acquire_done + interval - lead` keeps exact steady frame pacing without
/// alternating 1-refresh and 2-refresh beats or extra GPU load.
pub fn screen_picture_cadence(
    profile: &RetailOptionsProfile,
    scrolling: bool,
    draw_work: Duration,
    monitor_rate: impl FnOnce() -> Option<u32>,
) -> (Duration, Duration) {
    if profile.high_refresh_rate_in_battle() || (profile.vsync() && scrolling) {
        return (
            screen_picture_interval(profile, scrolling, draw_work, monitor_rate),
            Duration::ZERO,
        );
    }
    if !profile.vsync() {
        return (PICTURE_INTERVAL, Duration::ZERO);
    }
    let Some(millihertz) = monitor_rate().filter(|rate| (30_000..=1_000_000).contains(rate)) else {
        return (PICTURE_INTERVAL, Duration::ZERO);
    };
    let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz));
    // Lock onto exact integer multiples of the display refresh only when a
    // multiple falls cleanly near the ~60 Hz power cap (e.g., 60 Hz -> 1x,
    // 120 Hz -> 2x, 180 Hz -> 3x, 240 Hz -> 4x). Rates like 90 Hz or 144 Hz
    // without a ~60 Hz divisor keep `PICTURE_INTERVAL` rather than inflating
    // draw rate above the cap or dropping to 45/48 FPS.
    let div = ((PICTURE_INTERVAL.as_nanos() + refresh.as_nanos() / 2) / refresh.as_nanos()).max(1)
        as u32;
    let target = refresh.saturating_mul(div);
    if target < Duration::from_millis(15) || target > Duration::from_millis(18) {
        return (PICTURE_INTERVAL, Duration::ZERO);
    }
    if draw_work > target / 2 {
        return (PICTURE_INTERVAL, Duration::ZERO);
    }
    if div == 1 {
        (refresh - refresh / 16, Duration::ZERO)
    } else {
        (target, refresh / 4)
    }
}

/// The same on a menu or lobby page, about 33 draws a second. The pages' own
/// timers step every 30 ms (`ui::shell::slide::WAVE_TICK_MS`,
/// `ui::shell::static_reveal::KIND1_TIMER_INTERVAL`), so every step still gets
/// its draw.
pub const MENU_INTERVAL: Duration = Duration::from_millis(30);

/// The wall clock a pass's picture is judged by. It is read once, before the
/// probe check and the draw: a deadline that passes during the draw then
/// costs one extra draw instead of leaving a stale picture.
#[derive(Debug, Clone, Copy)]
pub struct PictureClock {
    pub at: Instant,
    wall_ms: u64,
}

impl PictureClock {
    pub fn now() -> Self {
        Self {
            at: Instant::now(),
            wall_ms: super::frame_pacer::wall_clock_ms(),
        }
    }

    pub fn wall_ms(self) -> u64 {
        self.wall_ms
    }
}

/// How soon the draws after a present may follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawLimits {
    /// The shortest time from this draw to the next one of a changed picture.
    pub picture: Duration,
    /// How long pointer motion alone may wait for a draw. `None` while the
    /// frame itself holds the cursor, so motion changes the picture.
    pub pointer: Option<Duration>,
}

/// The inputs a still picture is drawn from: two passes with equal values
/// draw the same pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillFrame {
    /// An offline in-game menu page.
    Menu {
        menu: InGameMenuState,
        /// The world's [`crate::sim::world::Simulation::revision`].
        revision: Option<u64>,
        /// The screen shake offset drawn, in screen pixels.
        shake_px: Option<[i32; 2]>,
        /// The shown tooltip's region and anchor.
        tooltip: Option<(u32, i32, i32)>,
        /// Whether the Save page draws its name caret.
        caret: bool,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        /// Fonts the browser build fetched, which text may now draw with
        /// ([`crate::render::text_engine::fetched_fonts`]).
        fonts: usize,
    },
    /// A shell page outside the match whose own clock owners have stopped.
    Shell {
        page: ScreenPage,
        /// The browser's top row, row count and selected row.
        list: (usize, usize, Option<usize>),
        /// Changes when the browser's rows are replaced or one leaves.
        rows_revision: u64,
        /// Whether the browser's edit draws its caret.
        caret: bool,
        /// The shown tooltip's region and anchor.
        tooltip: Option<(u32, i32, i32)>,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        fonts: usize,
    },
    /// The battlefield with its sidebar and HUD.
    Battlefield {
        revision: Option<u64>,
        /// The Main_Ticks counted: each owes a tactical composite.
        composite: u64,
        /// Camera x and y, in world pixels, and the zoom, as bits.
        camera: [u32; 3],
        shake_px: Option<[i32; 2]>,
        tooltip: Option<(u32, i32, i32)>,
        /// The sidebar view's revision.
        sidebar_view: u64,
        /// The message rows shown; each new or expired row changes it.
        messages: usize,
        /// The teammate cursors' `picture_key`, 0 while none are drawn.
        teammate_cursors: u64,
        /// The published detail frame rate (lasers, beams, particles).
        detail_fps: u32,
        /// Whether the talk bubble shows.
        talk_bubble: bool,
        /// Atlas growths published; each draws sprites the last picture
        /// lacked.
        atlas_growths: u64,
        /// The client modules' and the map's layers while the match has
        /// them (`ui_modules::paint::layers_key`): a node a module
        /// made, removed, moved or rewrote changes it, and so does the
        /// layout their drawing gives them, which the picture judged after
        /// the draw already holds, and a button the pointer came over,
        /// left, held down or let go.
        modules: Option<((usize, u64), u64, u64, u64)>,
        /// The floating offline Cheat Panel's visual revision (0 when hidden).
        cheat_panel: u64,
        /// Whether the shown performance panel has new figures.
        panel_due: bool,
        fonts: usize,
    },
}

/// What `about_to_wait` should run next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextPass {
    /// Draw and present.
    Draw,
    /// Service the match; draw in the same pass only if the picture changed
    /// and the limits let it.
    Probe,
}

/// What a probe does about the picture it would draw, after its service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeVerdict {
    Draw,
    /// Only a visible unit's position or facing changed between ticks. Show
    /// it with the same tactical effects the previous picture showed.
    DrawMotion,
    /// The presented picture is still right.
    Stands,
    /// The picture's inputs did not change, but the pointer moved: what it
    /// hovers shows when its limit passes.
    PointerWaits,
    /// A draw is owed and the picture limit holds it.
    DrawWaits,
}

#[derive(Debug, Clone, Copy)]
struct LastDraw {
    started: Instant,
    limits: DrawLimits,
    /// Nominal cadence grid deadline advancing by `limits.picture` per draw,
    /// independent of any early-wake VSync lead so immediate acquisition can
    /// never exceed the intended draw rate.
    nominal_due: Instant,
    /// The earliest the next draw of a changed picture may start. Under the
    /// same picture limit draws keep a grid of that limit: a draw that
    /// started late does not push the next one back, which would hold a
    /// match that redraws every limit below its rate (a 16 ms limit drawing
    /// about 50 times a second instead of 62). The next one may come early by
    /// at most half the limit, so draws are never closer than that and their
    /// rate never passes the limit's.
    picture_due: Instant,
}

/// When the draw after one that started at `started` under `limits` may
/// start, following `previous`'s nominal grid ([`LastDraw::nominal_due`]),
/// with optional VSync early-wake `vsync_lead` applied only to the wake time.
fn next_picture_due(
    previous: Option<LastDraw>,
    started: Instant,
    limits: DrawLimits,
    vsync_lead: Duration,
) -> (Instant, Instant) {
    let lead = vsync_lead.min(limits.picture / 2);
    let fresh_nominal = started + limits.picture;
    let nominal_due = match previous {
        Some(previous)
            if previous.limits.picture == limits.picture && !limits.picture.is_zero() =>
        {
            (previous.nominal_due + limits.picture)
                .clamp(started + limits.picture / 2, fresh_nominal + lead)
        }
        _ => fresh_nominal,
    };
    let picture_due = nominal_due
        .checked_sub(lead)
        .unwrap_or(started)
        .max(started + limits.picture / 2);
    (nominal_due, picture_due)
}

#[derive(Debug, Default)]
pub struct RedrawGate {
    /// A window event other than pointer motion arrived since the last
    /// present.
    input_since_present: bool,
    /// The pointer moved since the last present.
    pointer_since_present: bool,
    /// A `request_redraw` waited for the limits since the last present.
    redraw_held: bool,
    /// The last presented picture, when it may stay on screen.
    presented: Option<StillFrame>,
    last_draw: Option<LastDraw>,
    /// No probe runs before this: pointer events can wake the loop far more
    /// often than the match needs its service.
    next_probe: Option<Instant>,
    audit: Option<GateAudit>,
}

/// The gate's consistency check, on with `VERA20K_REDRAW_GATE_AUDIT=1`:
/// every present is read back, and each pass the gate would skip is drawn
/// anyway and must match the picture on screen pixel for pixel. A mismatch
/// and a running count go to the log.
#[derive(Debug, Default)]
struct GateAudit {
    /// The last present's BGRA8 pixels.
    pixels: Vec<u8>,
    /// Skipped passes drawn for the check, and how many of them differed.
    checked: u64,
    differed: u64,
}

impl RedrawGate {
    /// The gate, with its audit when `VERA20K_REDRAW_GATE_AUDIT=1`.
    pub fn from_environment() -> Self {
        let audit = std::env::var("VERA20K_REDRAW_GATE_AUDIT").is_ok_and(|value| value == "1");
        Self {
            audit: audit.then(GateAudit::default),
            ..Self::default()
        }
    }

    /// Whether skipped passes are drawn and every present read back.
    pub fn auditing(&self) -> bool {
        self.audit.is_some()
    }

    /// Check a present's pixels. `skipped` marks a pass the gate would have
    /// skipped: its picture must equal the last present's.
    pub fn audit_presented(&mut self, pixels: Vec<u8>, skipped: bool) {
        let Some(audit) = self.audit.as_mut() else {
            return;
        };
        if skipped {
            audit.checked += 1;
            if pixels != audit.pixels {
                audit.differed += 1;
                let changed = pixels
                    .chunks_exact(4)
                    .zip(audit.pixels.chunks_exact(4))
                    .filter(|(now, before)| now != before)
                    .count();
                log::warn!(
                    "redraw gate audit: a skipped pass drew {changed} changed pixels over {:?}",
                    self.presented
                );
            }
            if audit.checked.is_power_of_two() || audit.checked % 4096 == 0 {
                log::info!(
                    "redraw gate audit: {} skipped passes drawn, {} differed",
                    audit.checked,
                    audit.differed
                );
            }
        }
        audit.pixels = pixels;
    }

    /// Any window event may change the next picture, and draws at once.
    pub fn note_input(&mut self) {
        self.input_since_present = true;
    }

    /// The pointer moved: the next picture may change, within its limit.
    pub fn note_pointer_motion(&mut self) {
        self.pointer_since_present = true;
    }

    /// Record a present whose draw began at `started`. `still` is `None` while
    /// the picture may change without input, which keeps it drawing within
    /// `limits`.
    pub fn record_presented(
        &mut self,
        still: Option<StillFrame>,
        started: Instant,
        limits: DrawLimits,
    ) {
        self.record_presented_with_lead(still, started, limits, Duration::ZERO);
    }

    /// Record a present whose next wake uses `vsync_lead` before an exact
    /// multi-refresh VSync grid step (`started` should be post-`acquire_frame`
    /// when `vsync_lead > 0`).
    pub fn record_presented_with_lead(
        &mut self,
        still: Option<StillFrame>,
        started: Instant,
        limits: DrawLimits,
        vsync_lead: Duration,
    ) {
        self.input_since_present = false;
        self.pointer_since_present = false;
        self.redraw_held = false;
        self.presented = still;
        let (nominal_due, picture_due) = next_picture_due(self.last_draw, started, limits, vsync_lead);
        self.last_draw = Some(LastDraw {
            started,
            limits,
            nominal_due,
            picture_due,
        });
    }

    /// Input draws at once, and so does pointer motion past its limit.
    fn input_draw_due(&self, now: Instant) -> bool {
        self.input_since_present
            || (self.pointer_since_present
                && self.last_draw.is_none_or(|last| {
                    last.limits
                        .pointer
                        .is_none_or(|limit| now >= last.started + limit)
                }))
    }

    fn inside_picture_limit(&self, now: Instant) -> bool {
        self.last_draw.is_some_and(|last| now < last.picture_due)
    }

    pub fn picture_interval(&self) -> Duration {
        self.last_draw
            .map_or(PICTURE_INTERVAL, |draw| draw.limits.picture)
    }

    pub fn next_pass(&self, now: Instant) -> NextPass {
        if self.input_draw_due(now) {
            NextPass::Draw
        } else if self.inside_picture_limit(now) || (self.presented.is_some() && !self.redraw_held)
        {
            NextPass::Probe
        } else {
            NextPass::Draw
        }
    }

    /// A redraw was asked for. Returns whether it must wait for the limits;
    /// the wait is remembered, so the picture draws once they pass.
    pub fn hold_requested_draw(&mut self, now: Instant) -> bool {
        let hold = !self.input_draw_due(now) && self.inside_picture_limit(now);
        self.redraw_held |= hold;
        hold
    }

    /// After a probe's service: what happens to `current`, the picture it
    /// would draw.
    pub fn probe_verdict(
        &self,
        current: Option<StillFrame>,
        now: Instant,
        unit_moved: bool,
    ) -> ProbeVerdict {
        if self.input_draw_due(now) {
            return ProbeVerdict::Draw;
        }
        let stands = !self.redraw_held && current.is_some() && current == self.presented;
        match (stands, self.pointer_since_present) {
            (true, _) if unit_moved && self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (true, _) if unit_moved => ProbeVerdict::DrawMotion,
            (true, false) => ProbeVerdict::Stands,
            (true, true) => ProbeVerdict::PointerWaits,
            (false, _) if self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (false, _) => ProbeVerdict::Draw,
        }
    }

    /// Whether a probe may run now.
    pub fn probe_due(&self, now: Instant) -> bool {
        self.next_probe.is_none_or(|at| now >= at)
    }

    /// When a probing loop should wake: for its next service, or sooner when
    /// a limit passes. A service wake already past starts the next one.
    /// `frame_due` is when the match's next frame comes due, if its timer
    /// says (`LocalFramePacer::until_next_frame`): the service moves up to
    /// it, so the frame ticks and draws on time instead of up to a
    /// [`SERVICE_WAKE`] late. One already due moves nothing: the pass that
    /// just ran did not admit it, and waking for it again would spin.
    pub fn probe_wake(&mut self, now: Instant, frame_due: Option<Instant>) -> Instant {
        let mut service = match self.next_probe {
            Some(at) if at > now => at,
            _ => *self.next_probe.insert(now + SERVICE_WAKE),
        };
        if let Some(due) = frame_due.filter(|due| *due > now && *due < service) {
            service = *self.next_probe.insert(due);
        }
        let Some(last) = self.last_draw else {
            return service;
        };
        let pointer = last
            .limits
            .pointer
            .filter(|_| self.pointer_since_present)
            .map(|limit| last.started + limit);
        let wake = [Some(last.picture_due), pointer]
            .into_iter()
            .flatten()
            .filter(|at| *at > now)
            .fold(service, Instant::min);
        if wake < service {
            self.next_probe = Some(wake);
        }
        wake
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::LauncherCheckboxId;

    const LIMITS: DrawLimits = DrawLimits {
        picture: Duration::from_millis(16),
        pointer: Some(Duration::from_millis(64)),
    };

    fn menu(revision: u64, caret: bool, shake: [i32; 2]) -> StillFrame {
        StillFrame::Menu {
            menu: InGameMenuState::Menu,
            revision: Some(revision),
            shake_px: Some(shake),
            tooltip: None,
            caret,
            panel_due: false,
            fonts: 0,
        }
    }

    fn shell(list: (usize, usize, Option<usize>), caret: bool) -> StillFrame {
        StillFrame::Shell {
            page: ScreenPage::LoadSavedGame,
            list,
            rows_revision: 0,
            caret,
            tooltip: None,
            panel_due: false,
            fonts: 0,
        }
    }

    fn battlefield(revision: u64, camera_x: f32, sidebar_view: u64, bubble: bool) -> StillFrame {
        StillFrame::Battlefield {
            revision: Some(revision),
            composite: revision,
            camera: [camera_x, 240.0, 1.0].map(f32::to_bits),
            shake_px: Some([0, 0]),
            tooltip: None,
            sidebar_view,
            messages: 2,
            teammate_cursors: 0,
            detail_fps: 15,
            talk_bubble: bubble,
            atlas_growths: 0,
            modules: None,
            cheat_panel: 0,
            panel_due: false,
            fonts: 0,
        }
    }

    #[test]
    fn a_still_menu_is_probed_until_input_arrives() {
        let t = Instant::now();
        let shown = menu(120, false, [0, 0]);
        let mut gate = RedrawGate::default();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(t), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Stands
        );
        gate.note_input();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn a_still_shell_page_stands_and_a_scrolled_list_draws() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let shown = shell((0, 3, Some(0)), false);
        let mut replaced = shown;
        if let StillFrame::Shell { rows_revision, .. } = &mut replaced {
            *rows_revision = 1;
        }
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, false),
            ProbeVerdict::Stands
        );
        for changed in [
            shell((1, 3, Some(0)), false),
            shell((0, 4, Some(0)), false),
            shell((0, 3, Some(1)), false),
            shell((0, 3, Some(0)), true),
            replaced,
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
    }

    #[test]
    fn a_world_change_caret_blink_or_shake_step_draws() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(menu(120, false, [0, 0])), t, LIMITS);
        for changed in [
            menu(121, false, [0, 0]),
            menu(120, true, [0, 0]),
            menu(120, false, [-1, 0]),
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        assert_eq!(
            gate.probe_verdict(None, after_limit, false),
            ProbeVerdict::Draw
        );
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    /// A standing battlefield is probed; a world change, a scroll, a new
    /// sidebar view, a talk bubble running out or new performance figures
    /// draws, and a draw that showed motion (recorded as `None`) keeps
    /// drawing.
    #[test]
    fn a_still_battlefield_draws_on_world_camera_view_or_bubble_changes() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let shown = battlefield(120, 480.0, 7, true);
        let mut new_figures = shown;
        if let StillFrame::Battlefield { panel_due, .. } = &mut new_figures {
            *panel_due = true;
        }
        // A client module's node changed the match GUI.
        let mut module_nodes = shown;
        if let StillFrame::Battlefield { modules, .. } = &mut module_nodes {
            *modules = Some(((1, 1), 0, 0, 0));
        }
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, false),
            ProbeVerdict::Stands
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), t, true),
            ProbeVerdict::DrawWaits
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, true),
            ProbeVerdict::DrawMotion
        );
        for changed in [
            battlefield(121, 480.0, 7, true),
            battlefield(120, 481.0, 7, true),
            battlefield(120, 480.0, 8, true),
            battlefield(120, 480.0, 7, false),
            menu(120, false, [0, 0]),
            new_figures,
            module_nodes,
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    #[test]
    fn pointer_motion_waits_for_its_limit_unless_the_frame_holds_the_cursor() {
        let t = Instant::now();
        let shown = battlefield(120, 480.0, 7, true);
        let early = t + Duration::from_millis(20);
        let pointer_limit = t + LIMITS.pointer.unwrap();
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(early), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), early, false),
            ProbeVerdict::PointerWaits
        );
        let wake = gate.probe_wake(early, None);
        assert_eq!(wake, early + SERVICE_WAKE);
        assert!(!gate.probe_due(early + Duration::from_millis(1)));
        assert!(gate.probe_due(wake));
        // The last wake before the limit lands on it.
        assert_eq!(
            gate.probe_wake(pointer_limit - Duration::from_millis(4), None),
            pointer_limit
        );
        assert_eq!(gate.next_pass(pointer_limit), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), pointer_limit, false),
            ProbeVerdict::Draw
        );

        gate.note_input();
        assert_eq!(gate.next_pass(early), NextPass::Draw);

        let cursor_in_frame = DrawLimits {
            pointer: None,
            ..LIMITS
        };
        gate.record_presented(Some(shown), t, cursor_in_frame);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn a_scrolling_view_draws_every_refresh_while_draws_are_quick() {
        let profile = RetailOptionsProfile::default();
        let refresh = Duration::from_nanos(1_000_000_000_000 / 144_000);
        let scrolling = |draw| screen_picture_interval(&profile, true, draw, || Some(144_000));
        assert_eq!(scrolling(refresh / 2), refresh - refresh / 16);
        assert_eq!(
            scrolling(refresh / 2 + Duration::from_micros(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, true, Duration::ZERO, || None),
            PICTURE_INTERVAL
        );
    }

    #[test]
    fn high_refresh_paces_a_parked_battlefield_with_either_vsync_setting() {
        let mut profile = RetailOptionsProfile::default();
        profile.tick_box(LauncherCheckboxId::HighRefreshRateInBattle, true);
        let refresh = Duration::from_millis(10);
        let parked = |profile: &RetailOptionsProfile, draw| {
            screen_picture_interval(profile, false, draw, || Some(100_000))
        };
        assert_eq!(parked(&profile, refresh / 2), refresh - refresh / 16);
        profile.tick_box(LauncherCheckboxId::VSync, false);
        assert_eq!(parked(&profile, refresh / 2), refresh);
        assert_eq!(
            parked(&profile, refresh / 2 + Duration::from_nanos(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, false, Duration::from_millis(18), || Some(30_000)),
            Duration::from_nanos(1_000_000_000 / 30),
        );
    }

    #[test]
    fn vsync_cadence_locks_120hz_without_exceeding_60fps_or_missing_probe_wake() {
        let profile = RetailOptionsProfile::default();
        let refresh = Duration::from_nanos(1_000_000_000_000 / 120_000);
        let (interval, lead) =
            screen_picture_cadence(&profile, false, Duration::from_millis(2), || Some(120_000));
        assert_eq!(interval, refresh * 2);
        assert_eq!(lead, refresh / 4);
        // Non-60Hz-divisor high refresh rates (90 Hz, 144 Hz) keep PICTURE_INTERVAL
        // instead of exceeding the 60 Hz cap or dropping to 45/48 FPS.
        assert_eq!(
            screen_picture_cadence(&profile, false, Duration::from_millis(2), || Some(90_000)),
            (PICTURE_INTERVAL, Duration::ZERO)
        );
        assert_eq!(
            screen_picture_cadence(&profile, false, Duration::from_millis(2), || Some(144_000)),
            (PICTURE_INTERVAL, Duration::ZERO)
        );

        let mut gate = RedrawGate::default();
        let limits = DrawLimits {
            picture: interval,
            pointer: None,
        };
        // Even if surface acquisition returns immediately at the early wake
        // (no VSync block), the nominal grid holds steady at 60 FPS (2*refresh)
        // instead of shrinking to (2*refresh - lead) on every frame.
        let t0 = Instant::now();
        gate.record_presented_with_lead(None, t0, limits, lead);
        let first_wake = gate.probe_wake(t0 + refresh, None);
        assert_eq!(first_wake, t0 + interval - lead);
        assert!(
            gate.probe_due(first_wake),
            "early picture wake must also advance next_probe"
        );
        gate.record_presented_with_lead(None, first_wake, limits, lead);
        // Next draw is held for a full `interval` after `first_wake` (60 FPS),
        // never shrinking to `interval - lead` on repeated immediate acquires.
        assert_eq!(
            gate.next_pass(first_wake + interval - Duration::from_micros(1)),
            NextPass::Probe
        );
        assert_eq!(gate.next_pass(first_wake + interval), NextPass::Draw);
        let second_wake = gate.probe_wake(first_wake + interval - Duration::from_millis(2), None);
        assert_eq!(second_wake, first_wake + interval);
        assert!(gate.probe_due(second_wake));
    }
}
