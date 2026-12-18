//! Shared tooltip service model (study S1): the native tooltip-manager
//! equivalent consumed by BOTH the in-game sidebar and the front-end shells.
//!
//! Pure and clock-injected: every entry point takes `now_ms: u64`; the app
//! driver (`app::input::tooltips`) is the only place that reads the wall clock.
//! Timer semantics reproduce the native single-timer state machine: one
//! deadline serves both the show delay and the visible-tip duration; polling
//! once per frame lands edges within a frame of the wall-clock deadline —
//! observably identical to the OS-timer pump at any playable frame rate.
//!
//! ## Dependency rules
//! - ui/ module: std only — no render/, assets/, audio/, net/.

/// Delay before a tip shows (native ctor hardcodes 1000 — NOT INI-driven).
pub const TOOLTIP_DELAY_MS: u64 = 1000;
/// Auto-hide duration once shown (native ctor hardcodes 10000).
pub const TOOLTIP_DURATION_MS: u64 = 10_000;
/// Tip text cap (native buffer is 0x100 wide chars).
pub const TOOLTIP_TEXT_CAP_CHARS: usize = 256;

/// Tip rect with INCLUSIVE-both-edges containment — deliberately different
/// from the gadget half-open rule (study S1): the x+w / y+h pixel row/column
/// still hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TipRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl TipRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains_inclusive(&self, px: i32, py: i32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// One registered tip region. Text is resolved by the driver at sync time
/// (per frame), matching native 724AD0's resolve-before-draw. EMPTY text reproduces the
/// native "NULL text ⇒ Show fails ⇒ no tip" outcome. A driver may resolve only
/// the text a pass reads ([`TooltipService::pass_reads_text`]) and leave the
/// rest empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipRegion {
    pub id: u32,
    pub rect: TipRect,
    pub text: String,
    /// When true (sidebar cameos), anchor the popup beside the owning region's
    /// corner rather than below the cursor.
    pub corner_anchored: bool,
}

impl TipRegion {
    pub fn new(id: u32, rect: TipRect, text: String) -> Self {
        Self {
            id,
            rect,
            text,
            corner_anchored: false,
        }
    }

    pub fn corner_anchored(id: u32, rect: TipRect, text: String) -> Self {
        Self {
            id,
            rect,
            text,
            corner_anchored: true,
        }
    }
}

/// The currently visible tip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveTip {
    pub id: u32,
    pub text: String,
    /// Cursor position captured at show (contract lane §3.3 show snapshot).
    pub x: i32,
    pub y: i32,
    pub shown_at_ms: u64,
    /// Owning region rect when `corner_anchored` is set on the region.
    pub anchor_rect: Option<TipRect>,
}

#[derive(Debug, Default)]
pub struct TooltipService {
    enabled: bool,
    regions: Vec<TipRegion>,
    active: Option<ActiveTip>,
    /// The single timer slot: pending show-delay OR visible-tip duration.
    timer_deadline_ms: Option<u64>,
    /// Cameo-style zero-delay override (contract lane §3.4 hover hook).
    delay_override_ms: Option<u64>,
    mouse_x: i32,
    mouse_y: i32,
    /// Tactical viewport rect reported by the driver so drawing can wrap and
    /// clamp tactical vs sidebar tips against their respective panes.
    tactical_rect: Option<TipRect>,
    /// High-water `[width, height]` retained across refreshes of the same
    /// visible tooltip and cleared whenever the tooltip hides or changes.
    sticky_size: [u32; 2],
}

impl TooltipService {
    pub fn new() -> Self {
        Self {
            enabled: true,
            ..Default::default()
        }
    }

    fn delay_ms(&self) -> u64 {
        self.delay_override_ms.unwrap_or(TOOLTIP_DELAY_MS)
    }

    /// Register one region; duplicate ids are rejected (native behavior).
    pub fn register(&mut self, region: TipRegion) -> bool {
        if self.regions.iter().any(|r| r.id == region.id) {
            return false;
        }
        self.regions.push(region);
        true
    }

    /// Unregister by id; hides the tip first when it is the visible one.
    pub fn unregister(&mut self, id: u32) -> bool {
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.active = None;
            self.sticky_size = [0, 0];
        }
        let before = self.regions.len();
        self.regions.retain(|r| r.id != id);
        self.regions.len() != before
    }

    /// Update the registered regions while keeping any visible tip's duration
    /// and sticky size when its region remains non-empty.
    pub fn sync_regions(&mut self, regions: &[TipRegion]) {
        if let Some(active) = &mut self.active {
            if let Some(region) = regions.iter().find(|r| r.id == active.id)
                && !region.text.is_empty()
            {
                active.text = region.text.chars().take(TOOLTIP_TEXT_CAP_CHARS).collect();
                active.anchor_rect = region.corner_anchored.then_some(region.rect);
            } else {
                self.active = None;
                self.sticky_size = [0, 0];
            }
        }
        self.regions.clear();
        self.regions.extend_from_slice(regions);
    }

    pub fn set_tactical_rect(&mut self, rect: Option<TipRect>) {
        self.tactical_rect = rect;
    }

    pub fn tactical_rect(&self) -> Option<TipRect> {
        self.tactical_rect
    }

    pub fn sticky_size(&self) -> [u32; 2] {
        self.sticky_size
    }

    /// Record the measured `[width, height]` for the active tooltip and return
    /// the sticky high-water `[width, height]` until the tooltip hides/resets.
    pub fn record_sticky_size(&mut self, width: u32, height: u32) -> [u32; 2] {
        let [prev_w, prev_h] = self.sticky_size;
        let next = [prev_w.max(width), prev_h.max(height)];
        self.sticky_size = next;
        next
    }

    /// WM_MOUSEMOVE200: 724247 kills/rearms the ordinary delay, then calls
    /// hide478DB0 -> 724AB0 even inside the same region. A zero delay takes
    /// the immediate region/text path72429E instead. Original-byte evidence:
    /// tools/bridge_click_oracle/README.md; manager724200/724AD0.
    pub fn on_mouse_move(&mut self, x: i32, y: i32, now_ms: u64) {
        if !self.enabled {
            return;
        }
        self.mouse_x = x;
        self.mouse_y = y;
        if self.delay_ms() == 0 {
            self.show_current_region(now_ms);
            return;
        }
        self.active = None;
        self.sticky_size = [0, 0];
        self.timer_deadline_ms = Some(now_ms + self.delay_ms());
    }

    /// CursorCheat's 724251 -> 72429E branch bypasses the show delay and
    /// refreshes an already visible tip on every move. Button dismissal and
    /// the ordinary duration timer still belong to this same service.
    pub fn on_mouse_move_immediate(&mut self, x: i32, y: i32, now_ms: u64) {
        if !self.enabled {
            return;
        }
        self.mouse_x = x;
        self.mouse_y = y;
        self.show_current_region(now_ms);
    }

    /// Any mouse button press/release (all 6 native button messages,
    /// including middle): kill the timer + hide.
    pub fn on_button(&mut self, _now_ms: u64) {
        self.timer_deadline_ms = None;
        if self.active.is_some() {
            self.active = None;
            self.sticky_size = [0, 0];
        }
    }

    /// The timer pump (call once per frame). Native WM_TIMER semantics: a
    /// firing timer with a visible tip hides it (duration expiry) and arms
    /// nothing; otherwise the cursor is hit-tested against the regions in
    /// REGISTRATION order (first match wins, inclusive edges) and a
    /// non-empty-text match shows + re-arms the duration timer.
    pub fn poll(&mut self, now_ms: u64) {
        if !self.enabled {
            return;
        }
        let Some(deadline) = self.timer_deadline_ms else {
            return;
        };
        if now_ms < deadline {
            return;
        }
        self.timer_deadline_ms = None;
        if self.active.is_some() {
            self.active = None;
            self.sticky_size = [0, 0];
            return;
        }
        self.show_current_region(now_ms);
    }

    /// Shared immediate/delayed hit-test and show.
    fn show_current_region(&mut self, now_ms: u64) {
        self.active = None;
        self.sticky_size = [0, 0];
        let hit = self
            .regions
            .iter()
            .find(|r| r.rect.contains_inclusive(self.mouse_x, self.mouse_y));
        if let Some(r) = hit
            && !r.text.is_empty()
        {
            let text: String = r.text.chars().take(TOOLTIP_TEXT_CAP_CHARS).collect();
            self.active = Some(ActiveTip {
                id: r.id,
                text,
                x: self.mouse_x,
                y: self.mouse_y,
                shown_at_ms: now_ms,
                anchor_rect: r.corner_anchored.then_some(r.rect),
            });
            self.timer_deadline_ms = Some(now_ms + TOOLTIP_DURATION_MS);
        }
    }

    pub fn active(&self) -> Option<&ActiveTip> {
        self.active.as_ref()
    }

    /// Whether the [`Self::sync_regions`] of a pass at `now_ms` and the
    /// [`Self::poll`] after it read the text of region `id` at `rect`: the
    /// visible tip's, which its redraw resolves again (724AD0), or, once the
    /// timer is due, that of a region holding the cursor, which a show
    /// resolves (724200's WM_TIMER hit test). They read no other text.
    pub fn pass_reads_text(&self, id: u32, rect: TipRect, now_ms: u64) -> bool {
        self.active.as_ref().is_some_and(|tip| tip.id == id)
            || (self.enabled
                && self
                    .timer_deadline_ms
                    .is_some_and(|deadline| now_ms >= deadline)
                && rect.contains_inclusive(self.mouse_x, self.mouse_y))
    }

    /// A live provider can prepare its answer before a pending delay elapses.
    pub fn may_read_text(&self, id: u32, rect: TipRect) -> bool {
        self.active.as_ref().is_some_and(|tip| tip.id == id)
            || (self.enabled
                && self.timer_deadline_ms.is_some()
                && rect.contains_inclusive(self.mouse_x, self.mouse_y))
    }

    /// Whether [`Self::on_mouse_move`] shows the tip of the region it moves
    /// into at once: a zero delay takes 724200's immediate path, which hit
    /// tests the cursor and resolves the text at that move.
    pub fn shows_on_move(&self) -> bool {
        self.enabled && self.delay_ms() == 0
    }

    /// Cameo-hover hook (slice A2 consumer; exposed + tested now): zero delay
    /// while highlighted, restored on leave.
    pub fn set_delay_override(&mut self, delay_ms: Option<u64>) {
        self.delay_override_ms = delay_ms;
    }

    /// Enable gate; disabling kills the timer and hides immediately.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.timer_deadline_ms = None;
            self.active = None;
            self.sticky_size = [0, 0];
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn region(id: u32, x: i32, y: i32, w: i32, h: i32, text: &str) -> TipRegion {
        TipRegion::new(id, TipRect::new(x, y, w, h), text.to_string())
    }

    fn service_with(regions: &[TipRegion]) -> TooltipService {
        let mut s = TooltipService::new();
        for r in regions {
            assert!(s.register(r.clone()));
        }
        s
    }

    #[test]
    fn shows_after_exactly_1000_ms_of_stillness() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(999);
        assert!(s.active().is_none(), "1 ms early: nothing");
        s.poll(1000);
        let tip = s.active().expect("shown at the deadline");
        assert_eq!(tip.id, 1);
        assert_eq!(tip.shown_at_ms, 1000);
        assert_eq!((tip.x, tip.y), (5, 5), "cursor captured at show");
    }

    #[test]
    fn ordinary_move_dismisses_same_region_tip_and_restarts_delay() {
        let mut s = service_with(&[region(500, 0, 0, 100, 100, "unknown")]);
        s.on_mouse_move(20, 20, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        s.on_mouse_move(21, 20, 1100);
        assert!(
            s.active().is_none(),
            "WM_MOUSEMOVE calls the native hide slot"
        );
        s.poll(2099);
        assert!(s.active().is_none());
        s.poll(2100);
        assert_eq!((s.active().unwrap().x, s.active().unwrap().y), (21, 20));
    }

    #[test]
    fn coordinates_refresh_visible_tip_and_restore_ordinary_delay() {
        let mut s = service_with(&[region(500, 0, 0, 100, 100, "(10,20)")]);
        s.on_mouse_move_immediate(5, 6, 100);
        assert_eq!(s.active().unwrap().text, "(10,20)");
        s.sync_regions(&[region(500, 0, 0, 100, 100, "(11,20)")]);
        s.on_mouse_move_immediate(7, 6, 200);
        let tip = s.active().unwrap();
        assert_eq!((&*tip.text, tip.x, tip.shown_at_ms), ("(11,20)", 7, 200));
        s.poll(10_199);
        assert!(s.active().is_some());
        s.poll(10_200);
        assert!(s.active().is_none());
        s.on_mouse_move_immediate(8, 6, 11_000);
        s.on_button(11_001);
        s.poll(30_000);
        assert!(s.active().is_none());
        s.on_mouse_move(9, 6, 31_000);
        s.poll(31_999);
        assert!(s.active().is_none());
        s.poll(32_000);
        assert!(s.active().is_some());
        s.set_enabled(false);
        s.on_mouse_move_immediate(10, 6, 33_000);
        assert!(s.active().is_none());
    }

    #[test]
    fn duration_auto_hide_re_arm() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        s.poll(10_999);
        assert!(s.active().is_some(), "duration is 10000 ms from show");
        s.poll(11_000);
        assert!(s.active().is_none(), "auto-hide at shown+10000");
        s.poll(50_000);
        assert!(s.active().is_none(), "stays hidden until the next move");
    }

    #[test]
    fn inclusive_both_edges_vs_control_half_open() {
        // Region {x:10, y:10, w:5, h:5}: the (15,15) corner pixel HITS the
        // tip rect (inclusive) but MISSES a control rect of the same numbers
        // (half-open) — the deliberate 1-px observable difference (study S1).
        let mut s = service_with(&[region(1, 10, 10, 5, 5, "tip")]);
        s.on_mouse_move(15, 15, 0);
        s.poll(1000);
        assert!(s.active().is_some(), "inclusive edge hits");
        let control_rect = crate::ui::shell::geom::RectPx::new(10, 10, 5, 5);
        assert!(
            !control_rect.contains(15, 15),
            "same point misses the control rect"
        );
        // One past the inclusive edge misses.
        let mut s2 = service_with(&[region(1, 10, 10, 5, 5, "tip")]);
        s2.on_mouse_move(16, 15, 0);
        s2.poll(1000);
        assert!(s2.active().is_none());
    }

    #[test]
    fn first_registered_wins_on_overlap() {
        let mut s = service_with(&[
            region(1, 0, 0, 100, 100, "first"),
            region(2, 0, 0, 10, 10, "second-smaller"),
        ]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert_eq!(
            s.active().unwrap().text,
            "first",
            "registration order, NOT smallest-area (unlike the gadget rule)"
        );
    }

    #[test]
    fn empty_text_never_shows() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(
            s.active().is_none(),
            "NULL/empty text ⇒ Show fails ⇒ no tip"
        );
    }

    #[test]
    fn sync_regions_keeps_active_iff_id_survives() {
        let mut s = service_with(&[region(1, 0, 0, 10, 10, "tip")]);
        s.on_mouse_move(5, 5, 0);
        s.poll(1000);
        assert!(s.active().is_some());
        // Same id, moved rect: tip survives.
        s.sync_regions(&[region(1, 100, 100, 10, 10, "tip")]);
        assert!(s.active().is_some());
        // Id gone: hides.
        s.sync_regions(&[region(2, 0, 0, 10, 10, "other")]);
        assert!(s.active().is_none());
    }
}
