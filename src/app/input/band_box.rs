// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One pointer gesture, from press through the selection decision on release.

type Point = (f32, f32);

#[derive(Debug, Default)]
enum Drag {
    #[default]
    Idle,
    Pending(Point),
    Active {
        start: Point,
        end: Point,
    },
}

#[derive(Debug, Default)]
pub struct BandBoxState(Drag);

fn bounds((x, y): Point, (u, v): Point) -> (f32, f32, f32, f32) {
    (x.min(u), y.min(v), x.max(u), y.max(v))
}

impl BandBoxState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_drag(&mut self, x: f32, y: f32) {
        self.0 = Drag::Pending((x, y));
    }

    /// The live pointer decides activation. Only the displayed edge
    /// is clamped to the viewport. Return true on the crossing alone.
    pub fn update_drag_clamped(&mut self, x: f32, y: f32, clamped: Point) -> bool {
        match &mut self.0 {
            Drag::Pending(start) => {
                let (dx, dy) = (x - start.0, y - start.1);
                if (dx * dx + dy * dy).sqrt() >= 5.0 {
                    self.0 = Drag::Active {
                        start: *start,
                        end: clamped,
                    };
                    return true;
                }
            }
            Drag::Active { end, .. } => *end = clamped,
            Drag::Idle => {}
        }
        false
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn update_drag(&mut self, x: f32, y: f32) -> bool {
        self.update_drag_clamped(x, y, (x, y))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_dragging(&self) -> bool {
        !matches!(self.0, Drag::Idle)
    }

    pub fn is_band_box_active(&self) -> bool {
        matches!(self.0, Drag::Active { .. })
    }

    pub fn drag_rect(&self) -> Option<(f32, f32, f32, f32)> {
        match self.0 {
            Drag::Active { start, end } => Some(bounds(start, end)),
            _ => None,
        }
    }

    pub fn end_drag(&mut self, x: f32, y: f32) -> SelectAction {
        match std::mem::take(&mut self.0) {
            Drag::Idle => SelectAction::None,
            Drag::Pending(_) => SelectAction::Click(x, y),
            Drag::Active { start, .. } => {
                let (left, top, right, bottom) = bounds(start, (x, y));
                SelectAction::BoxSelect(left, top, right, bottom)
            }
        }
    }

    pub fn cancel_drag(&mut self) {
        self.0 = Drag::Idle;
    }
}

/// Result of ending a selection drag.
#[derive(Debug, Clone, Copy)]
pub enum SelectAction {
    /// No drag was active.
    None,
    /// Single click at screen position (x, y).
    Click(f32, f32),
    /// Box select with screen rectangle (min_x, min_y, max_x, max_y).
    BoxSelect(f32, f32, f32, f32),
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn test_selection_state_box() {
        let mut sel = BandBoxState::new();
        sel.begin_drag(100.0, 100.0);
        assert!(sel.update_drag(200.0, 200.0));
        assert!(sel.is_band_box_active());
        let action = sel.end_drag(200.0, 200.0);
        match action {
            SelectAction::BoxSelect(min_x, min_y, max_x, max_y) => {
                assert!((min_x - 100.0).abs() < 0.1);
                assert!((min_y - 100.0).abs() < 0.1);
                assert!((max_x - 200.0).abs() < 0.1);
                assert!((max_y - 200.0).abs() < 0.1);
            }
            _ => panic!("Expected BoxSelect"),
        }
    }

    #[test]
    fn test_drag_threshold_matches_native_truncated_distance() {
        let mut sel = BandBoxState::new();
        sel.begin_drag(100.0, 100.0);
        assert!(!sel.update_drag(104.9, 100.0));
        assert!(!sel.is_band_box_active());
        assert!(sel.update_drag(104.0, 103.0));
        assert!(sel.is_band_box_active());
        assert!(!sel.update_drag(110.0, 110.0));
    }

    /// The truncated integer distance first exceeds four at five pixels.
    #[test]
    fn band_box_activation_boundary_agrees_with_the_native_truncated_root() {
        use crate::util::native_x87::distance_3d_leptons;

        // Exactly 25: the table returns 5.0 and ftol keeps 5, which passes `> 4`.
        for (dx, dy) in [(3, 4), (4, 3), (5, 0), (0, 5)] {
            assert_eq!(
                distance_3d_leptons([0, 0, 0], [dx, dy, 0]),
                5,
                "({dx},{dy}) must reach the activation threshold"
            );
        }
        // The integer sums immediately below stay at 4 and do not activate.
        for (dx, dy) in [(3, 3), (4, 2), (4, 0)] {
            assert!(
                distance_3d_leptons([0, 0, 0], [dx, dy, 0]) <= 4,
                "({dx},{dy}) must stay pending"
            );
        }

        for x in -6..=6 {
            for y in -6..=6 {
                let mut sel = BandBoxState::new();
                sel.begin_drag(0.0, 0.0);
                assert_eq!(
                    sel.update_drag(x as f32, y as f32),
                    distance_3d_leptons([0, 0, 0], [x, y, 0]) > 4,
                );
            }
        }
    }

    #[test]
    fn threshold_uses_raw_motion_and_release_consumes_the_gesture() {
        let mut sel = BandBoxState::new();
        sel.begin_drag(8., 7.);
        assert!(!sel.update_drag_clamped(9., 7., (2., 1.)));
        assert_eq!(sel.drag_rect(), None);
        assert!(matches!(sel.end_drag(9., 7.), SelectAction::Click(9., 7.)));
        sel.begin_drag(8., 7.);
        assert!(sel.update_drag_clamped(2., 1., (7., 6.)));
        assert_eq!(sel.drag_rect(), Some((7., 6., 8., 7.)));
        assert!(!sel.update_drag_clamped(8., 7., (8., 7.)));
        assert!(matches!(
            sel.end_drag(4., 5.),
            SelectAction::BoxSelect(4., 5., 8., 7.)
        ));
        assert!(matches!(sel.end_drag(4., 5.), SelectAction::None));
    }

    #[test]
    fn test_cancel_drag() {
        let mut sel = BandBoxState::new();
        sel.begin_drag(100.0, 100.0);
        assert!(sel.is_dragging());
        sel.cancel_drag();
        assert!(!sel.is_dragging());
        let action = sel.end_drag(200.0, 200.0);
        assert!(matches!(action, SelectAction::None));
    }
}
