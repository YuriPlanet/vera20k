//! Pure data model, layout, and hit-testing for the in-game host spectator
//! offer and active-spectators control HUD (`Layer::Ui`).
//!
//! When a spectator starts watching an online match, the host sees a
//! non-blocking offer card (`<name> is watching`) with `Allow`, `Kick`, and
//! `Ban` buttons tucked beside the top-right edge of the battlefield. After
//! dismissal or timeout, a compact clickable `Spectators: N` badge stays
//! visible while anyone watches so the host can still kick or ban at any time.

use crate::ui::sidebar::Rect;

/// How long a newly joined spectator's offer card stays expanded automatically
/// before collapsing back to the compact `Spectators: N` badge.
pub const WATCHER_TOAST_DURATION_MS: u64 = 25_000;
const MAX_VISIBLE_ROWS: usize = 10;
const EMPTY_RECT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatcherEntry {
    pub name: String,
    pub joined_at_ms: u64,
    pub dismissed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatcherOfferState {
    match_id: Option<String>,
    watchers: Vec<WatcherEntry>,
    panel_open: bool,
    toast_until_ms: Option<u64>,
}

impl WatcherOfferState {
    pub fn reset(&mut self) {
        self.match_id = None;
        self.watchers.clear();
        self.panel_open = false;
        self.toast_until_ms = None;
    }

    pub fn match_id(&self) -> Option<&str> {
        self.match_id.as_deref()
    }

    pub fn watchers(&self) -> &[WatcherEntry] {
        &self.watchers
    }

    pub fn is_empty(&self) -> bool {
        self.watchers.is_empty()
    }

    pub fn panel_open(&self) -> bool {
        self.panel_open && !self.watchers.is_empty()
    }

    /// Record a spectator who started watching `match_id`, surfacing the
    /// offer card for `WATCHER_TOAST_DURATION_MS`.
    pub fn on_watcher_joined(&mut self, match_id: &str, name: String, now_ms: u64) {
        if self.match_id.as_deref() != Some(match_id) {
            self.watchers.clear();
            self.panel_open = false;
            self.match_id = Some(match_id.to_owned());
        }
        self.watchers
            .retain(|entry| !entry.name.eq_ignore_ascii_case(&name));
        self.watchers.insert(
            0,
            WatcherEntry {
                name,
                joined_at_ms: now_ms,
                dismissed: false,
            },
        );
        self.toast_until_ms = Some(now_ms.saturating_add(WATCHER_TOAST_DURATION_MS));
    }

    /// Remove a spectator who stopped watching (or was kicked/banned).
    pub fn on_watcher_left(&mut self, match_id: &str, name: &str) {
        if self.match_id.as_deref() != Some(match_id) {
            return;
        }
        self.remove_watcher(name);
    }

    /// Optimistically remove a spectator after the host clicks Kick or Ban.
    pub fn remove_watcher(&mut self, name: &str) {
        self.watchers
            .retain(|entry| !entry.name.eq_ignore_ascii_case(name));
        if self.watchers.is_empty() {
            self.panel_open = false;
            self.toast_until_ms = None;
        } else if !self.watchers.iter().any(|entry| !entry.dismissed) {
            self.toast_until_ms = None;
        }
    }

    /// Dismiss the offer card for `name` (host clicked Allow).
    pub fn dismiss_watcher(&mut self, name: &str) {
        for entry in &mut self.watchers {
            if entry.name.eq_ignore_ascii_case(name) {
                entry.dismissed = true;
            }
        }
        if !self.watchers.iter().any(|entry| !entry.dismissed) {
            self.toast_until_ms = None;
        }
    }

    /// Toggle the expanded active-spectators list from the compact badge.
    pub fn toggle_panel(&mut self) {
        if self.watchers.is_empty() {
            self.panel_open = false;
            return;
        }
        self.panel_open = !self.panel_open;
        if self.panel_open {
            for entry in &mut self.watchers {
                entry.dismissed = true;
            }
            self.toast_until_ms = None;
        }
    }

    /// Collapse the automatic offer toast once its timeout elapses.
    pub fn tick(&mut self, now_ms: u64) {
        if self.toast_until_ms.is_some_and(|until| now_ms >= until) {
            for entry in &mut self.watchers {
                entry.dismissed = true;
            }
            self.toast_until_ms = None;
        }
    }

    /// The newest undismissed spectator offer currently shown as a toast.
    pub fn toast_watcher(&self, now_ms: u64) -> Option<&WatcherEntry> {
        if self.panel_open {
            return None;
        }
        let until = self.toast_until_ms?;
        if now_ms >= until {
            return None;
        }
        self.watchers.iter().find(|entry| !entry.dismissed)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatcherToastRects {
    pub name: String,
    pub header_rect: Rect,
    pub allow_rect: Rect,
    pub kick_rect: Rect,
    pub ban_rect: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatcherRowRects {
    pub name: String,
    pub name_rect: Rect,
    pub kick_rect: Rect,
    pub ban_rect: Rect,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WatcherOfferLayout {
    pub visible: bool,
    pub watcher_count: usize,
    pub badge_rect: Rect,
    pub panel_rect: Rect,
    pub toast: Option<WatcherToastRects>,
    pub rows: Vec<WatcherRowRects>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatcherOfferHit {
    ToggleBadge,
    Allow { name: String },
    Kick { name: String },
    Ban { name: String },
    PanelBackground,
}

impl WatcherOfferLayout {
    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        if !self.visible {
            return false;
        }
        self.badge_rect.contains(x, y)
            || (self.panel_rect.w > 0.0 && self.panel_rect.contains(x, y))
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<WatcherOfferHit> {
        if !self.visible {
            return None;
        }
        if self.badge_rect.contains(x, y) {
            return Some(WatcherOfferHit::ToggleBadge);
        }
        if let Some(toast) = &self.toast {
            if toast.allow_rect.contains(x, y) {
                return Some(WatcherOfferHit::Allow {
                    name: toast.name.clone(),
                });
            }
            if toast.kick_rect.contains(x, y) {
                return Some(WatcherOfferHit::Kick {
                    name: toast.name.clone(),
                });
            }
            if toast.ban_rect.contains(x, y) {
                return Some(WatcherOfferHit::Ban {
                    name: toast.name.clone(),
                });
            }
        }
        for row in &self.rows {
            if row.kick_rect.contains(x, y) {
                return Some(WatcherOfferHit::Kick {
                    name: row.name.clone(),
                });
            }
            if row.ban_rect.contains(x, y) {
                return Some(WatcherOfferHit::Ban {
                    name: row.name.clone(),
                });
            }
        }
        if self.panel_rect.w > 0.0 && self.panel_rect.contains(x, y) {
            return Some(WatcherOfferHit::PanelBackground);
        }
        None
    }
}

/// Compute screen-space layout for the spectator offer card / badge, docked at
/// the top-right corner of the tactical battlefield (left of `sidebar_left_x`
/// and below `tactical_top_y`).
pub fn compute_layout(
    state: &WatcherOfferState,
    viewport_w: f32,
    viewport_h: f32,
    sidebar_left_x: f32,
    tactical_top_y: f32,
    ui_scale: f32,
    now_ms: u64,
) -> WatcherOfferLayout {
    if state.is_empty() || viewport_w <= 0.0 || viewport_h <= 0.0 {
        return WatcherOfferLayout::default();
    }
    let s = ui_scale.clamp(0.75, 2.5);
    let margin = (10.0 * s).round();
    let top_y = (tactical_top_y.max(0.0) + margin).min((viewport_h - 40.0).max(0.0));
    let right_edge = (sidebar_left_x.min(viewport_w) - margin).max(margin + 120.0 * s);

    let badge_w = (128.0 * s).round().min((right_edge - margin).max(80.0));
    let badge_h = (22.0 * s).round();
    let badge_rect = Rect {
        x: (right_edge - badge_w).max(margin),
        y: top_y,
        w: badge_w,
        h: badge_h,
    };

    let card_gap = (4.0 * s).round();
    let pad = (8.0 * s).round();
    let btn_gap = (6.0 * s).round();
    let panel_y = badge_rect.y + badge_rect.h + card_gap;

    if state.panel_open() {
        let visible_count = state.watchers().len().min(MAX_VISIBLE_ROWS);
        let panel_w = (268.0 * s).round().min((right_edge - margin).max(180.0));
        let avail_h = (viewport_h - panel_y - margin).max(40.0);
        let base_row_h = (24.0 * s).round();
        let row_gap = (4.0 * s).round();
        let max_row_h = ((avail_h - pad * 2.0 - (visible_count.saturating_sub(1) as f32) * row_gap)
            / (visible_count.max(1) as f32))
            .floor()
            .max(16.0);
        let row_h = base_row_h.min(max_row_h);
        let panel_h =
            pad * 2.0 + (visible_count as f32) * row_h + (visible_count.saturating_sub(1) as f32) * row_gap;
        let panel_rect = Rect {
            x: (right_edge - panel_w).max(margin),
            y: panel_y,
            w: panel_w,
            h: panel_h,
        };
        let btn_w = (50.0 * s).round();
        let mut rows = Vec::with_capacity(visible_count);
        for (i, entry) in state.watchers().iter().take(visible_count).enumerate() {
            let y = panel_rect.y + pad + (i as f32) * (row_h + row_gap);
            let ban_rect = Rect {
                x: panel_rect.x + panel_rect.w - pad - btn_w,
                y,
                w: btn_w,
                h: row_h,
            };
            let kick_rect = Rect {
                x: ban_rect.x - btn_gap - btn_w,
                y,
                w: btn_w,
                h: row_h,
            };
            let name_rect = Rect {
                x: panel_rect.x + pad,
                y,
                w: (kick_rect.x - btn_gap - (panel_rect.x + pad)).max(40.0),
                h: row_h,
            };
            rows.push(WatcherRowRects {
                name: entry.name.clone(),
                name_rect,
                kick_rect,
                ban_rect,
            });
        }
        return WatcherOfferLayout {
            visible: true,
            watcher_count: state.watchers().len(),
            badge_rect,
            panel_rect,
            toast: None,
            rows,
        };
    }

    if let Some(entry) = state.toast_watcher(now_ms) {
        let panel_w = (268.0 * s).round().min((right_edge - margin).max(180.0));
        let header_h = (20.0 * s).round();
        let btn_h = (24.0 * s).round();
        let panel_h = pad * 2.0 + header_h + (6.0 * s).round() + btn_h;
        let panel_rect = Rect {
            x: (right_edge - panel_w).max(margin),
            y: panel_y,
            w: panel_w,
            h: panel_h,
        };
        let header_rect = Rect {
            x: panel_rect.x + pad,
            y: panel_rect.y + pad,
            w: (panel_rect.w - pad * 2.0).max(40.0),
            h: header_h,
        };
        let btn_y = header_rect.y + header_rect.h + (6.0 * s).round();
        let inner_w = (panel_rect.w - pad * 2.0 - btn_gap * 2.0).max(90.0);
        let btn_w = (inner_w / 3.0).floor();
        let allow_rect = Rect {
            x: panel_rect.x + pad,
            y: btn_y,
            w: btn_w,
            h: btn_h,
        };
        let kick_rect = Rect {
            x: allow_rect.x + btn_w + btn_gap,
            y: btn_y,
            w: btn_w,
            h: btn_h,
        };
        let ban_rect = Rect {
            x: kick_rect.x + btn_w + btn_gap,
            y: btn_y,
            w: (panel_rect.x + panel_rect.w - pad - (kick_rect.x + btn_w + btn_gap)).max(btn_w),
            h: btn_h,
        };
        return WatcherOfferLayout {
            visible: true,
            watcher_count: state.watchers().len(),
            badge_rect,
            panel_rect,
            toast: Some(WatcherToastRects {
                name: entry.name.clone(),
                header_rect,
                allow_rect,
                kick_rect,
                ban_rect,
            }),
            rows: Vec::new(),
        };
    }

    WatcherOfferLayout {
        visible: true,
        watcher_count: state.watchers().len(),
        badge_rect,
        panel_rect: EMPTY_RECT,
        toast: None,
        rows: Vec::new(),
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    #[test]
    fn watcher_join_shows_offer_toast_and_hits_buttons() {
        let mut state = WatcherOfferState::default();
        state.on_watcher_joined("m1", "Scout".into(), 1_000);
        let layout = compute_layout(&state, 1280.0, 720.0, 1112.0, 32.0, 1.0, 2_000);
        assert!(layout.visible);
        assert!(layout.badge_rect.y >= 42.0);
        assert_eq!(layout.watcher_count, 1);
        let toast = layout.toast.as_ref().expect("offer toast visible");
        assert_eq!(toast.name, "Scout");
        assert_eq!(
            layout.hit_test(toast.allow_rect.x + 2.0, toast.allow_rect.y + 2.0),
            Some(WatcherOfferHit::Allow {
                name: "Scout".into()
            })
        );
        assert_eq!(
            layout.hit_test(toast.kick_rect.x + 2.0, toast.kick_rect.y + 2.0),
            Some(WatcherOfferHit::Kick {
                name: "Scout".into()
            })
        );
        assert_eq!(
            layout.hit_test(toast.ban_rect.x + 2.0, toast.ban_rect.y + 2.0),
            Some(WatcherOfferHit::Ban {
                name: "Scout".into()
            })
        );
        assert_eq!(
            layout.hit_test(layout.badge_rect.x + 2.0, layout.badge_rect.y + 2.0),
            Some(WatcherOfferHit::ToggleBadge)
        );
    }

    #[test]
    fn dismiss_and_timeout_keep_badge_until_watchers_leave() {
        let mut state = WatcherOfferState::default();
        state.on_watcher_joined("m1", "Scout".into(), 1_000);
        state.dismiss_watcher("Scout");
        let layout = compute_layout(&state, 1280.0, 720.0, 1112.0, 0.0, 1.0, 2_000);
        assert!(layout.visible);
        assert!(layout.toast.is_none());
        assert!(layout.rows.is_empty());

        // Clicking badge opens full active-spectators list with Kick/Ban controls.
        state.toggle_panel();
        let expanded = compute_layout(&state, 1280.0, 720.0, 1112.0, 0.0, 1.0, 2_000);
        assert_eq!(expanded.rows.len(), 1);
        assert_eq!(
            expanded.hit_test(
                expanded.rows[0].ban_rect.x + 2.0,
                expanded.rows[0].ban_rect.y + 2.0
            ),
            Some(WatcherOfferHit::Ban {
                name: "Scout".into()
            })
        );

        // Up to all 10 lobby watchers stay visible and clickable in the list.
        for i in 2..=10 {
            state.on_watcher_joined("m1", format!("Viewer{i}"), 1_000 + i * 100);
        }
        let all_ten = compute_layout(&state, 1280.0, 720.0, 1112.0, 32.0, 1.0, 2_500);
        assert_eq!(all_ten.rows.len(), 10);

        // Removing all watchers hides everything.
        for i in 2..=10 {
            state.on_watcher_left("m1", &format!("Viewer{i}"));
        }
        state.on_watcher_left("m1", "Scout");
        let empty = compute_layout(&state, 1280.0, 720.0, 1112.0, 0.0, 1.0, 3_000);
        assert!(!empty.visible);
    }

    #[test]
    fn toast_auto_collapses_after_timeout() {
        let mut state = WatcherOfferState::default();
        state.on_watcher_joined("m1", "Scout".into(), 1_000);
        state.tick(1_000 + WATCHER_TOAST_DURATION_MS);
        assert!(state.toast_watcher(1_000 + WATCHER_TOAST_DURATION_MS).is_none());
        assert!(!state.is_empty());
    }
}
