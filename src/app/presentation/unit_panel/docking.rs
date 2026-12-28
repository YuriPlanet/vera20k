//! Local placement of the unit drawer. The native command strip and the
//! button hit boxes never move. Only unused space can become a dock.
use super::{Hit, Layout, Rect, SidebarFrame};

pub(super) const MIN_DOCK_WIDTH: f32 = 334.;
const HEIGHT: f32 = 116.;
const MIN_WIDTH: f32 = 292.;
const MAX_WIDTH: f32 = 548.;
const WINDOW_MIN: [f32; 2] = [344., 148.];
const WINDOW_MAX: [f32; 2] = [548., 224.];
const GAP: f32 = 6.;
const CAP: f32 = 28.;

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Docked,
    Above,
    Window,
}

#[derive(Clone, Copy)]
struct Position {
    mode: Mode,
    slide: f32,
    width: f32,
    offset: [f32; 2],
    size: [f32; 2],
}

impl Default for Position {
    fn default() -> Self {
        Self {
            mode: Mode::Docked,
            slide: 1.,
            width: 384.,
            offset: [0.5, 0.5],
            size: [404., 164.],
        }
    }
}

#[derive(Clone, Copy)]
struct Grab {
    at: (f32, f32),
    layout: Layout,
    hit: Hit,
    target: Option<Position>,
}

#[derive(Default)]
pub(super) struct Placement {
    pub(super) commands_end: Option<f32>,
    pub(super) reserved: Vec<Rect>,
    saved: Position,
    grab: Option<Grab>,
}

fn fraction(offset: f32, travel: f32) -> f32 {
    if travel > 0. {
        (offset / travel).clamp(0., 1.)
    } else {
        0.
    }
}

fn field(frame: SidebarFrame) -> Rect {
    let (x, y, w, h) = frame.tactical_rect();
    Rect {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
    }
}

/// Return the free area to the right of the last native command and end cap.
fn rail(frame: SidebarFrame, commands_end: Option<f32>) -> Option<Rect> {
    let (left, top, width, height) = frame.strip();
    let play = field(frame);
    if height == 0 || top as f32 != play.y + play.h {
        return None;
    }
    let right = ((left + width) as f32).min(play.x + play.w);
    let free = right - commands_end?.max(left as f32) - (CAP * frame.scale()).round() - 2.;
    // Prefer a wider drawer, but keep the compact dock available on a
    // shorter strip without shrinking the type or covering an order.
    (free >= MIN_DOCK_WIDTH).then_some(Rect {
        x: right - free,
        y: top as f32,
        w: free,
        h: height as f32,
    })
}

impl Position {
    fn layout(self, frame: SidebarFrame, commands_end: Option<f32>) -> Option<Layout> {
        let play = field(frame);
        let strip = rail(frame, commands_end).filter(|_| self.mode == Mode::Docked);
        let expanded =
            self.mode == Mode::Window && play.w >= WINDOW_MIN[0] && play.h >= WINDOW_MIN[1];
        let (min_w, min_h, max_w, max_h) = if expanded {
            (WINDOW_MIN[0], WINDOW_MIN[1], play.w, play.h)
        } else {
            (
                if strip.is_some() {
                    MIN_DOCK_WIDTH
                } else {
                    MIN_WIDTH
                },
                HEIGHT,
                strip.map_or(play.w - GAP * 2., |r| r.w),
                play.h - GAP * 2.,
            )
        };
        let scale = frame
            .scale()
            .clamp(1., 1.5)
            .min(max_w / min_w)
            .min(max_h / min_h);
        if scale < 0.65 {
            return None;
        }
        let w = ((if expanded { self.size[0] } else { self.width }) * scale)
            .round()
            .min(max_w);
        let h = ((if expanded { self.size[1] } else { HEIGHT }) * scale)
            .round()
            .min(max_h);
        let (x, y) = if expanded {
            (
                play.x + (self.offset[0] * (play.w - w)).round(),
                play.y + (self.offset[1] * (play.h - h)).round(),
            )
        } else if let Some(strip) = strip {
            (strip.x + strip.w - w, strip.y + strip.h - h)
        } else {
            (
                play.x + GAP + (self.slide * (play.w - GAP * 2. - w)).round(),
                play.y + play.h - GAP - h,
            )
        };
        Some(Layout {
            frame,
            area: Rect { x, y, w, h },
            scale,
            docked: strip.is_some(),
            expanded,
        })
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

impl Placement {
    pub(super) fn layout(&self, frame: SidebarFrame) -> Option<Layout> {
        let desired = self.grab.and_then(|g| g.target).unwrap_or(self.saved);
        let layout = desired.layout(frame, self.commands_end)?;
        if !self
            .reserved
            .iter()
            .any(|&r| overlaps(r, layout.area) || layout.cap().is_some_and(|cap| overlaps(r, cap)))
        {
            return Some(layout);
        }

        // Keep the preferred dock untouched. Try the same column above
        // anything using it, then the other edge of the battlefield.
        let play = field(frame);
        let mut free = desired.layout(frame, None)?;
        let bottom = play.y + play.h - free.area.h - if free.expanded { 0. } else { GAP };
        let left = play.x + if free.expanded { 0. } else { GAP };
        let right = play.x + play.w - free.area.w - (left - play.x);
        for (x, y) in [(free.area.x, free.area.y), (right, bottom), (left, bottom)] {
            let mut area = Rect { x, y, ..free.area };
            // Each step clears at least one entire obstacle. Use the highest
            // conflicting edge so the result is independent of node order.
            while area.y >= play.y {
                let Some(top) = self
                    .reserved
                    .iter()
                    .filter(|&&r| overlaps(r, area))
                    .map(|r| r.y)
                    .min_by(f32::total_cmp)
                else {
                    free.area = area;
                    return Some(free);
                };
                area.y = top - GAP - area.h;
            }
        }
        // A full-screen client panel can leave no space for the drawer.
        None
    }

    pub(super) fn toggle(&mut self, layout: Layout) {
        self.saved.mode = if layout.expanded {
            Mode::Docked
        } else {
            Mode::Window
        };
    }

    pub(super) fn begin(&mut self, layout: Layout, at: (f32, f32), hit: Hit) {
        self.grab = Some(Grab {
            at,
            layout,
            hit,
            target: None,
        });
    }

    pub(super) fn held(&self) -> bool {
        self.grab.is_some()
    }

    pub(super) fn dragging(&self) -> bool {
        self.grab.is_some_and(|g| g.target.is_some())
    }

    pub(super) fn motion(&mut self, frame: SidebarFrame, at: (f32, f32)) {
        let Some(g) = self.grab.as_mut() else {
            return;
        };
        let dx = at.0 - g.at.0;
        let dy = at.1 - g.at.1;
        let l = g.layout;
        let s = l.scale;
        if g.target.is_none() && dx.hypot(dy) < 3. * s {
            return;
        }
        let area = l.area;
        let play = field(frame);
        let mut next = self.saved;
        if let Hit::Resize(ax, ay) = g.hit {
            if l.expanded {
                for (axis, side, delta, origin, limit, start, size) in [
                    (0, ax, dx, play.x, play.w, area.x, area.w),
                    (1, ay, dy, play.y, play.h, area.y, area.h),
                ] {
                    if side == 0 {
                        continue;
                    }
                    let room = if side < 0 {
                        start + size - origin
                    } else {
                        origin + limit - start
                    };
                    let max_size = room.min(WINDOW_MAX[axis] * s);
                    let new_size = (size + delta * f32::from(side))
                        .clamp((WINDOW_MIN[axis] * s).min(max_size), max_size);
                    let start = if side < 0 {
                        start + size - new_size
                    } else {
                        start
                    };
                    next.size[axis] = new_size / s;
                    next.offset[axis] = fraction(start - origin, limit - new_size);
                }
            } else {
                let room = if l.docked {
                    rail(frame, self.commands_end).map_or(area.w, |strip| strip.w)
                } else if ax < 0 {
                    area.x + area.w - play.x - GAP
                } else {
                    play.x + play.w - GAP - area.x
                };
                let width = (area.w + dx * f32::from(ax)).clamp((MIN_WIDTH * s).min(room), room);
                next.width = (width / s).clamp(MIN_WIDTH, MAX_WIDTH);
                if !l.docked {
                    let w = next.width * s;
                    let start = if ax < 0 { area.x + area.w - w } else { area.x };
                    next.slide = fraction(start - play.x - GAP, play.w - w - 2. * GAP);
                }
            }
        } else if l.expanded {
            if area.y + dy + area.h > play.y + play.h + 16. * s {
                next.mode = Mode::Docked;
                next.slide = 1.;
            } else {
                next.offset = [
                    fraction(area.x + dx - play.x, play.w - area.w),
                    fraction(area.y + dy - play.y, play.h - area.h),
                ];
            }
        } else {
            let depth = if l.docked {
                frame.strip().3 as f32 + GAP
            } else {
                0.
            };
            if depth + dy < -40. * s && play.w >= WINDOW_MIN[0] && play.h >= WINDOW_MIN[1] {
                next.mode = Mode::Window;
                if let Some(window) = next.layout(frame, self.commands_end) {
                    next.offset = [
                        fraction(at.0 - play.x - window.area.w * 0.5, play.w - window.area.w),
                        fraction(at.1 - play.y - 18. * s, play.h - window.area.h),
                    ];
                }
            } else if rail(frame, self.commands_end).is_some()
                && (depth + dy) * 2. >= frame.strip().3 as f32 + GAP
            {
                next.mode = Mode::Docked;
                next.slide = 1.;
            } else {
                next.mode = Mode::Above;
                if let Some(layout) = next.layout(frame, self.commands_end) {
                    next.slide = fraction(
                        area.x + dx - play.x - GAP,
                        play.w - layout.area.w - 2. * GAP,
                    );
                }
            }
        }
        g.target = Some(next);
    }

    pub(super) fn release(&mut self) {
        if let Some(p) = self.grab.take().and_then(|g| g.target) {
            self.saved = p;
        }
    }

    pub(super) fn cancel(&mut self) {
        self.grab = None;
    }
}

impl Layout {
    pub(super) fn can_expand(self) -> bool {
        let play = field(self.frame);
        play.w >= WINDOW_MIN[0] && play.h >= WINDOW_MIN[1]
    }

    pub(super) fn cap(self) -> Option<Rect> {
        if !self.docked {
            return None;
        }
        let (_, top, _, height) = self.frame.strip();
        let w = (CAP * self.frame.scale()).round();
        Some(Rect {
            x: self.area.x - w,
            y: top as f32,
            w,
            h: height as f32,
        })
    }

    pub(super) fn width(self) -> f32 {
        self.area.w / self.scale
    }
    pub(super) fn height(self) -> f32 {
        self.area.h / self.scale
    }

    pub(super) fn grip_y(self) -> f32 {
        if self.expanded { 6. } else { 4. }
    }
    pub(super) fn inset(self) -> f32 {
        if self.expanded { 12. } else { 8. }
    }
    pub(super) fn keys_left(self) -> f32 {
        self.inset() + if self.expanded { 93. } else { 79. }
    }
    pub(super) fn content_y(self) -> f32 {
        if self.expanded { 36. } else { 30. }
    }
    pub(super) fn order_y(self) -> f32 {
        self.footer() - if self.expanded { 26. } else { 27. }
    }
    pub(super) fn footer(self) -> f32 {
        self.height() - if self.expanded { 35. } else { 29. }
    }
    pub(super) fn pin_rect(self) -> Rect {
        self.radar_footer_key(1)
    }
    fn radar_footer_key(self, index: usize) -> Rect {
        // Keep space at the right for the three-digit bearing.
        let end = self.width() - self.inset() - 44.;
        self.key_row(self.keys_left(), end, self.footer(), index, 2)
    }
    pub(super) fn toggle_rect(self) -> Rect {
        Rect {
            x: self.width() - self.inset() - 48.,
            y: self.grip_y(),
            w: 23.,
            h: 21.,
        }
    }
    pub(super) fn close_rect(self) -> Rect {
        Rect {
            x: self.width() - self.inset() - 23.,
            y: self.grip_y(),
            w: 23.,
            h: 21.,
        }
    }

    /// Each row of keys snaps to the same pixel boundaries for drawing and input.
    pub(super) fn key_row(self, left: f32, right: f32, y: f32, i: usize, count: usize) -> Rect {
        let step = (right - left + 2.) / count.max(1) as f32;
        let edge = |i| left + (step * i as f32).round();
        Rect {
            x: edge(i),
            y,
            w: edge(i + 1) - edge(i) - 2.,
            h: 21.,
        }
    }

    pub(super) fn action_rect(self, i: usize) -> Rect {
        let left = self.keys_left();
        let right = self.width() - self.inset();
        let span = right - left;
        let t = self.order_y();
        let (x, y, w) = match i {
            0..=3 => {
                let marks = [0., 0.232, 0.454, 0.778, 1.];
                let a = ((span + 2.) * marks[i]).round();
                let b = ((span + 2.) * marks[i + 1]).round();
                (left + a, self.content_y(), b - a - 2.)
            }
            4 => return self.radar_footer_key(0),
            5 => {
                let pad = if span >= 222. { 27. } else { 0. };
                (
                    left + pad,
                    t,
                    span - (if pad > 0. { 136. } else { 106. }) - pad,
                )
            }
            6 => (right - 23., t, 23.),
            7 => (right - 74., t, 49.),
            8 => (right - 99., t, 23.),
            _ => unreachable!(),
        };
        Rect { x, y, w, h: 21. }
    }

    pub(super) fn resize_hit(self, x: f32, y: f32) -> Option<Hit> {
        let h = self.height();
        let w = self.width();
        if self.expanded {
            let corner = x >= w - 17. && y >= h - 17.;
            let ax = if x < 6. {
                -1
            } else if x >= w - 6. || corner {
                1
            } else {
                0
            };
            let ay = if y < 5. {
                -1
            } else if y >= h - 6. || corner {
                1
            } else {
                0
            };
            if ax != 0 || ay != 0 {
                return Some(Hit::Resize(ax, ay));
            }
        } else if x < 5. || (!self.docked && x > w - 5.) {
            return Some(Hit::Resize(if x < 5. { -1 } else { 1 }, 0));
        }
        None
    }
}
