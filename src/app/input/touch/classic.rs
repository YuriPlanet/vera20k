//! Classic Android battle gestures. One contact stream has one owner until
//! release. Never press the right button just to pan: a release can deselect,
//! place an order, or abandon a product, depending on the active UI.
use super::{DUPLICATE_CONTACT_PX, LONG_PRESS, Pinch, distance, drag_threshold};
use crate::app::input::state::MatchInputState;
use crate::ui::sidebar::cameo_order::CameoId;
use crate::util::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, Touch, TouchPhase};

#[cfg(all(test, tests_app_input_d_z))]
mod tests;

type Point = PhysicalPosition<f64>;

/// Distances on the glass in dp. Only camera speed is measured from the
/// original anchor after recognition: resting the fingers keeps scrolling.
const SLOP: f64 = 10.0;
const SCROLL_LIMIT: f64 = 112.0;
const TAP_TIME: Duration = Duration::from_millis(350);
const PINCH_GRACE: Duration = Duration::from_millis(50);
// Leave room for a fingertip at the glass edges and before the sidebar.
// The command bar already puts the bottom of the field within easy reach.
const EDGE_BAND_DP: f64 = 48.0;
const BOTTOM_BAND_DP: f64 = 20.0;
const EDGE_DWELL: Duration = Duration::from_millis(200);
const EDGE_SPEED_DP_PER_SEC: f64 = 80.0;

/// A release during a shared pause goes to the menu mapper. Clear the
/// old contacts before handing off, leaving a ready building armed.
/// Return whether the host must also drop its chrome capture.
pub fn cancel_if_blocked(input: &mut MatchInputState, enabled: bool) -> bool {
    if enabled || !input.touch_mapper().classic.active() {
        return false;
    }
    input.cancel_tactical_drag();
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Outside,
    Battlefield,
    Minimap,
    Cameo {
        slot: usize,
        product: CameoId,
        ready_building: bool,
    },
    Control,
}

#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub hit: Hit,
    /// The first finger landed in the chat shortcut area over the battlefield.
    pub message_lane: bool,
    pub placing: bool,
    pub can_fire: bool,
    pub zoom: bool,
    pub density: f64,
}

/// Actions carry raw window coordinates. Both targeting gestures use the
/// same offset for preview and commit, without shifting taps or box drags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    None,
    Cursor(Point),
    Click(Point),
    Right(Point, Hit),
    Aim {
        point: Point,
        release: bool,
    },
    BeginDrag(Point, Point),
    EndDrag(Point),
    CancelDrag,
    Place {
        icon: Option<(Point, Hit)>,
        point: Point,
        release: bool,
    },
    CancelPlacement,
    Camera(Pinch),
    Chat,
}

impl Action {
    /// A finger can stay on a slot for several orders. The sidebar can
    /// scroll or rebuild between samples, even if that finger never moves.
    pub fn recheck(self, hit_at: impl FnOnce(Point) -> Hit) -> Self {
        match self {
            Self::Right(at, expected)
            | Self::Place {
                icon: Some((at, expected)),
                ..
            } => {
                if hit_at(at) != expected {
                    return Self::None;
                }
            }
            _ => {}
        }
        self
    }
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    id: u64,
    anchor: Point,
    at: Point,
    hit: Hit,
}

#[derive(Clone, Copy, Debug)]
enum PairMode {
    Pending,
    Scroll,
    Zoom,
}

#[derive(Clone, Copy, Debug)]
struct Pair {
    mode: PairMode,
    origin: Point,
    initial_span: f64,
    previous_span: f64,
    joined: Instant,
    first_motion: Option<Instant>,
    moved: bool,
    can_pan: bool,
    can_tap: bool,
    placing: bool,
}

#[derive(Clone, Copy, Debug)]
enum Hold {
    None,
    Aim(DeviceId),
    Chat,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Pending {
        down: Instant,
        hold: Hold,
    },
    Drag,
    Aim,
    Place,
    Pair(Pair),
    Grab {
        origin: Point,
        last: Point,
    },
    /// One finger is parked on a production icon between taps.
    Repeat,
    /// Ignore survivors of a completed or cancelled gesture.
    Spent,
}

#[derive(Debug)]
pub struct ClassicTouch {
    contacts: [Option<Contact>; 3],
    phase: Phase,
    scroll: Option<(i32, i32)>,
    edge: Option<EdgeScroll>,
}

impl ClassicTouch {
    pub(super) const fn new() -> Self {
        Self {
            contacts: [None; 3],
            phase: Phase::Spent,
            scroll: None,
            edge: None,
        }
    }

    pub fn active(&self) -> bool {
        self.contacts[0].is_some()
    }

    pub fn aiming(&self) -> bool {
        matches!(self.phase, Phase::Aim)
    }

    pub(crate) fn dragging(&self) -> bool {
        matches!(self.phase, Phase::Drag)
    }

    /// The camera samples this every scroll step, even between motion events.
    pub fn scroll(&self) -> Option<(i32, i32)> {
        self.scroll
    }

    /// A stationary finger generates no Move. Give the host the last raw
    /// point once, so the reticle jumps clear of the finger at 400 ms.
    pub fn poll(&mut self, now: Instant) -> Option<(DeviceId, Point)> {
        if let Phase::Pending {
            down,
            hold: Hold::Aim(device),
        } = self.phase
            && now.saturating_duration_since(down) >= LONG_PRESS
        {
            self.phase = Phase::Aim;
            return self.contacts[0].map(|finger| (device, finger.at));
        }
        None
    }

    /// The hand drives the camera. The offset moves only the order/preview.
    pub fn target_point(
        &mut self,
        raw: Point,
        offset: [i32; 2],
        density: f64,
        bounds: [f64; 4],
        now: Instant,
    ) -> Point {
        if matches!(self.phase, Phase::Aim | Phase::Place) {
            self.edge = EdgeScroll::track(self.edge, raw, bounds, density, now);
        }
        let [x, y, right, bottom] = bounds;
        Point::new(
            (raw.x + f64::from(offset[0]) * density).clamp(x, right.max(x)),
            (raw.y + f64::from(offset[1]) * density).clamp(y, bottom.max(y)),
        )
    }

    /// Window pixels per second. The camera owns the step clock and zoom.
    pub fn edge_velocity(&self, now: Instant) -> Option<(f32, f32)> {
        let edge = self.edge?;
        let elapsed = now
            .saturating_duration_since(edge.since)
            .checked_sub(EDGE_DWELL)?;
        let ramp = (elapsed.as_secs_f32() / 0.3).min(1.0);
        Some((edge.vx * ramp, edge.vy * ramp))
    }

    pub fn step(&mut self, touch: &Touch, now: Instant, ctx: Context) -> Action {
        let pos = touch.location;
        if touch.phase == TouchPhase::Cancelled || !pos.x.is_finite() || !pos.y.is_finite() {
            let dragging = self.dragging();
            *self = Self::new();
            return if dragging {
                Action::CancelDrag
            } else {
                Action::None
            };
        }
        // This sample itself will preview or commit the current position.
        let _ = self.poll(now);
        if touch.phase == TouchPhase::Started {
            return self.start(touch, now, ctx);
        }
        let Some(index) = self
            .contacts
            .iter()
            .position(|c| c.is_some_and(|f| f.id == touch.id))
        else {
            return Action::None;
        };
        if let Some(f) = &mut self.contacts[index] {
            f.at = pos;
        }
        let up = touch.phase == TouchPhase::Ended;
        if up || ctx.hit != Hit::Battlefield {
            self.edge = None;
        }
        let action = match self.phase {
            Phase::Pair(pair) => self.pair_step(pair, index, now, ctx, up),
            Phase::Grab { origin, last } if !up => {
                let next = self.center();
                self.phase = Phase::Grab { origin, last: next };
                Action::Camera(Pinch {
                    origin,
                    from: last,
                    to: next,
                    scale: 1.0,
                })
            }
            Phase::Spent | Phase::Grab { .. } | Phase::Repeat => {
                if let Phase::Repeat = self.phase
                    && let Some(f) = self.contacts[0]
                    && (ctx.hit != f.hit || distance(f.anchor, pos) > SLOP * ctx.density)
                {
                    self.phase = Phase::Spent;
                }
                Action::None
            }
            _ => self.single(pos, ctx, now, up),
        };
        if up {
            self.contacts[index..].rotate_left(1);
            self.contacts[2] = None;
            self.scroll = None;
            if !self.active() || !matches!(self.phase, Phase::Repeat) {
                self.phase = Phase::Spent;
            }
        }
        action
    }

    fn center(&self) -> Point {
        let mut sum = Point::new(0.0, 0.0);
        let mut n = 0.0;
        for f in self.contacts.iter().flatten() {
            sum.x += f.at.x;
            sum.y += f.at.y;
            n += 1.0;
        }
        Point::new(sum.x / n, sum.y / n)
    }

    fn start(&mut self, touch: &Touch, now: Instant, ctx: Context) -> Action {
        let p = touch.location;
        if self
            .contacts
            .iter()
            .flatten()
            .any(|f| f.id == touch.id || distance(f.at, p) <= DUPLICATE_CONTACT_PX)
        {
            return Action::None;
        }
        let Some(index) = self.contacts.iter().position(Option::is_none) else {
            return Action::None;
        };
        self.contacts[index] = Some(Contact {
            id: touch.id,
            anchor: p,
            at: p,
            hit: ctx.hit,
        });
        self.scroll = None;
        self.edge = None;
        if ctx.hit == Hit::Outside {
            let dragging = self.dragging();
            self.phase = Phase::Spent;
            return if dragging {
                Action::CancelDrag
            } else {
                Action::None
            };
        }
        if index == 0 {
            let field = ctx.hit == Hit::Battlefield;
            if field && ctx.placing {
                self.phase = Phase::Place;
                return Action::Place {
                    icon: None,
                    point: p,
                    release: false,
                };
            }
            let hold = if field && ctx.can_fire {
                Hold::Aim(touch.device_id)
            } else if field && ctx.message_lane {
                Hold::Chat
            } else {
                Hold::None
            };
            self.phase = Phase::Pending { down: now, hold };
            return Action::Cursor(p);
        }
        if matches!(self.phase, Phase::Spent) {
            return Action::None;
        }
        if index == 2 {
            self.phase = if matches!(self.phase, Phase::Pair(pair) if pair.can_pan)
                && ctx.hit == Hit::Battlefield
            {
                let origin = self.center();
                Phase::Grab {
                    origin,
                    last: origin,
                }
            } else {
                Phase::Spent
            };
            return Action::None;
        }
        let dragging = self.dragging();
        let aiming = self.aiming();
        let placing = matches!(self.phase, Phase::Place) || ctx.placing;
        let origin = self.center();
        let first = self.contacts[0]
            .as_mut()
            .expect("second contact has a first");
        // A building dragged out of its icon is already on the map.
        if matches!(self.phase, Phase::Place) {
            first.hit = Hit::Battlefield;
        }
        if !matches!(first.hit, Hit::Cameo { .. }) {
            first.anchor = first.at;
        }
        let span = distance(first.at, p);
        let can_pan = first.hit == Hit::Battlefield && ctx.hit == Hit::Battlefield;
        self.phase = Phase::Pair(Pair {
            mode: PairMode::Pending,
            origin,
            initial_span: span,
            previous_span: span,
            joined: now,
            first_motion: None,
            moved: false,
            can_pan,
            // A second finger cancels a shot without also deselecting.
            can_tap: !dragging && (!aiming || matches!(ctx.hit, Hit::Cameo { .. })),
            placing,
        });
        if dragging {
            Action::CancelDrag
        } else {
            Action::None
        }
    }

    fn single(&mut self, pos: Point, ctx: Context, now: Instant, up: bool) -> Action {
        let Some(f) = self.contacts[0] else {
            return Action::None;
        };
        let field = ctx.hit == Hit::Battlefield;
        match self.phase {
            Phase::Aim if field && (!up || ctx.can_fire) => Action::Aim {
                point: pos,
                release: up,
            },
            Phase::Place if ctx.placing && field => Action::Place {
                icon: None,
                point: pos,
                release: up,
            },
            Phase::Drag if up => Action::EndDrag(pos),
            Phase::Drag => Action::Cursor(pos),
            Phase::Pending { down, hold } => {
                let dragged = distance(f.anchor, pos) > drag_threshold(ctx.density);
                if dragged
                    && field
                    && matches!(
                        f.hit,
                        Hit::Cameo {
                            ready_building: true,
                            ..
                        }
                    )
                {
                    // A second ready icon cannot replace a pending placement.
                    // Consume this drag so its release cannot place the first one.
                    if ctx.placing {
                        self.phase = Phase::Spent;
                        return Action::None;
                    }
                    self.phase = Phase::Place;
                    return Action::Place {
                        icon: Some((f.anchor, f.hit)),
                        point: pos,
                        release: up,
                    };
                }
                // The original press point routes the same left drag to
                // box selection or the radar's pan with no order on release.
                if dragged && !up && matches!(f.hit, Hit::Battlefield | Hit::Minimap) {
                    self.phase = Phase::Drag;
                    return Action::BeginDrag(f.anchor, pos);
                }
                if !up {
                    return Action::Cursor(pos);
                }
                if dragged || f.hit != ctx.hit {
                    return Action::None;
                }
                if matches!(hold, Hold::Chat) && now.saturating_duration_since(down) >= LONG_PRESS {
                    return Action::Chat;
                }
                Action::Click(pos)
            }
            _ => Action::None,
        }
    }

    fn pair_step(
        &mut self,
        mut pair: Pair,
        index: usize,
        now: Instant,
        ctx: Context,
        up: bool,
    ) -> Action {
        let [Some(a), Some(b), _] = self.contacts else {
            return Action::None;
        };
        let d = ctx.density.max(1.0);
        let moved_a = distance(a.anchor, a.at);
        let moved_b = distance(b.anchor, b.at);
        pair.moved |= moved_a.max(moved_b) > SLOP * d;
        if up {
            if ctx.hit == Hit::Outside
                || pair.moved
                || !pair.can_tap
                || now.saturating_duration_since(pair.joined) > TAP_TIME
            {
                return Action::None;
            }
            if pair.placing {
                return Action::CancelPlacement;
            }
            // Any one finger can hit the icon. Two different icons are ambiguous.
            let icon = match (a.hit, b.hit) {
                (Hit::Cameo { slot: i, .. }, Hit::Cameo { slot: j, .. }) if i != j => {
                    return Action::None;
                }
                (Hit::Cameo { .. }, _) => Some(0),
                (_, Hit::Cameo { .. }) => Some(1),
                _ => None,
            };
            if let Some(target) = icon {
                if index != target {
                    self.phase = Phase::Repeat;
                }
                let icon = [a, b][target];
                return Action::Right(icon.anchor, icon.hit);
            }
            // Ordinary right-click targets (including the radar) are
            // independent of the stricter two-battlefield-finger pan gate.
            return Action::Right(a.anchor, a.hit);
        }
        let center = self.center();
        let span = distance(a.at, b.at);
        let motion = distance(center, pair.origin);
        let separation = (span - pair.initial_span).abs();
        if pair.can_pan && matches!(pair.mode, PairMode::Pending) && pair.moved {
            // Android delivers a move for each id separately. Give the other
            // finger a chance to move before calling a single moving end a pinch.
            let since = pair.first_motion.get_or_insert(now);
            let both = moved_a.min(moved_b) > 2.0 * d;
            let same_way = (a.at.x - a.anchor.x) * (b.at.x - b.anchor.x)
                + (a.at.y - a.anchor.y) * (b.at.y - b.anchor.y)
                > 0.0;
            if both && same_way && motion > SLOP * d && motion * 2.0 > separation {
                pair.mode = PairMode::Scroll;
            } else if ctx.zoom
                && separation > SLOP * d
                && (both || now.saturating_duration_since(*since) >= PINCH_GRACE)
                && (!same_way || separation >= motion * 1.6)
            {
                pair.mode = PairMode::Zoom;
            }
        }
        let action = match pair.mode {
            PairMode::Pending => Action::None,
            PairMode::Scroll => {
                // Leave a dead zone when the fingers come back to the anchor.
                let length = motion / d;
                let gain = if motion == 0.0 {
                    0.0
                } else {
                    (length - SLOP).clamp(0.0, SCROLL_LIMIT) / motion
                };
                self.scroll = Some((
                    ((center.x - pair.origin.x) * gain).round() as i32,
                    ((center.y - pair.origin.y) * gain).round() as i32,
                ));
                Action::None
            }
            PairMode::Zoom => {
                // Zoom around the original midpoint, never scroll while zooming.
                let min = super::MIN_PINCH_SPREAD * d;
                let ratio = span.max(min) / pair.previous_span.max(min);
                pair.previous_span = span;
                Action::Camera(Pinch {
                    origin: pair.origin,
                    from: pair.origin,
                    to: pair.origin,
                    scale: ratio,
                })
            }
        };
        self.phase = Phase::Pair(pair);
        action
    }
}

#[derive(Debug, Clone, Copy)]
struct EdgeScroll {
    since: Instant,
    vx: f32,
    vy: f32,
}

impl EdgeScroll {
    fn track(
        previous: Option<Self>,
        raw: Point,
        [left, top, right, bottom]: [f64; 4],
        density: f64,
        now: Instant,
    ) -> Option<Self> {
        let strength =
            |distance: f64, band_dp: f64| (1.0 - distance / (band_dp * density)).clamp(0.0, 1.0);
        let dx = strength(right - raw.x, EDGE_BAND_DP) - strength(raw.x - left, EDGE_BAND_DP);
        let dy = strength(bottom - raw.y, BOTTOM_BAND_DP) - strength(raw.y - top, EDGE_BAND_DP);
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        // Cap diagonal speed. Sliding along an edge preserves dwell, but a
        // jump to a different edge has to dwell again.
        let gain = EDGE_SPEED_DP_PER_SEC * density / dx.hypot(dy).max(1.0);
        let vx = (dx * gain) as f32;
        let vy = (dy * gain) as f32;
        let since = previous
            .filter(|old| old.vx * vx + old.vy * vy > 0.0)
            .map_or(now, |old| old.since);
        Some(Self { since, vx, vy })
    }
}
