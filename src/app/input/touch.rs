//! Touch → mouse translation for touchscreens.
//!
//! RA2's UI is a mouse UI: every screen reads the cursor position and the
//! button edges through the same `CursorMoved`/`MouseInput` paths the OS mouse
//! drives. A touchscreen has no cursor, and Windows delivers its contacts as
//! `WindowEvent::Touch` only (winit registers the window for touch and consumes
//! `WM_TOUCH`, which stops the system's mouse synthesis), so this mapper
//! re-issues each touch as the gesture it means:
//!
//! - a quick release clicks the left button — select, order, UI;
//! - a drag past the threshold holds the left button from the touch origin,
//!   which is RA2's own select box over the battlefield and its slider/list
//!   drag over the sidebar and menus;
//! - two fingers move and zoom the camera with the hand (grab style: the map
//!   follows the fingers, and their spread zooms it), reported as a `pinch`
//!   for the caller to apply — native RA2's right-drag pan is a joystick that
//!   keeps gliding while the finger rests, which overshoots badly on a
//!   touchscreen, and its release can fire the right-click cancel ladder;
//! - with Android one-finger pan (Camera Stick off + touch HUD), a single-finger
//!   drag pans the same way; a long still press keeps today's path (unit under
//!   the finger, or the select box on empty ground via [`TouchMouseMapper::begin_held_box`]);
//! - a long, still touch fires the right button — RA2's cancel/context action;
//! - so does a quick, still tap with two fingers in a match, once as the last
//!   finger lifts.
//!
//! A touch first only moves the cursor: the button decision waits until the
//! gesture is unambiguous.
//!
//! A third finger is ignored, and so is a second finger outside a match: both
//! would otherwise steal the gesture the hand is already making. A contact
//! that lands on top of a tracked finger is a second delivery of that finger,
//! not a new one (`DUPLICATE_CONTACT_PX`).
//!
//! The call site drives this on every host except Linux, where the exclusion is
//! X11-only: those desktops keep driving the pointer from touch, so translating
//! again would double every click. A Wayland touchscreen delivers `wl_touch`
//! with no pointer events to fall back on, so it gets no input here. macOS has
//! no touchscreen. Capture sessions are input-sealed everywhere: they keep
//! counting raw touches as violations.
//!
//! The mapper owns no game state and never reaches the simulation. `translate`
//! takes the current `Instant`, the in-game flag and the window scale factor as
//! parameters so every boundary is testable without a clock or a running app.

// The module stays compiled on every host so its gestures keep their tests
// there; only the call site is Windows-bound.
#![cfg_attr(
    target_os = "linux",
    expect(dead_code, reason = "only the Windows input path calls it")
)]

use crate::util::time::{Duration, Instant};

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, ElementState, MouseButton, Touch, TouchPhase, WindowEvent};

/// Opt-in Android gestures for the original battle sidebar. Keep other
/// screens, the HUD and the default mapper on their original path.
#[cfg(any(target_os = "android", test))]
pub mod classic;

/// A pending touch held this long without leaving its origin becomes a right
/// click immediately.
const LONG_PRESS: Duration = Duration::from_millis(400);
/// Two fingers that lift this soon after the second one landed tapped: the
/// right button, unless they moved past [`TAP_SLOP`].
const TWO_FINGER_TAP: Duration = Duration::from_millis(350);
/// How far, in logical pixels, a two-finger tap may wobble. Fingertips never
/// rest on one pixel.
const TAP_SLOP: f64 = 10.0;
/// Movement beyond this many logical pixels from the touch origin upgrades a
/// pending touch into a drag — Rusted Warfare's touch threshold. Multiplied
/// by the window scale factor so the hand travel stays the same on every
/// display density.
const DRAG_THRESHOLD_LOGICAL_PX: f64 = 15.0;
/// A contact this close to a tracked finger repeats it rather than adding one.
/// winit 0.30 reissues every Windows touch from two paths under two ids
/// (`WM_TOUCH`'s `TOUCHINPUT.dwID` and `WM_POINTER*`'s `pointerId`), so one
/// physical finger can arrive twice; taking the copy as a second finger would
/// turn every tap into a two-finger pan. Two fingers cannot share a point.
const DUPLICATE_CONTACT_PX: f64 = 2.0;
/// Fingers tracked at once: a lone finger drives the cursor, a pair drives the
/// camera pan.
const MAX_FINGERS: usize = 2;
/// Below this finger spread, in logical pixels (times the window's scale
/// factor), a pinch step keeps the zoom: the ratio of two tiny distances is
/// noise.
const MIN_PINCH_SPREAD: f64 = 16.0;
/// How far the spread must change from where the two fingers landed before a
/// two-finger gesture zooms at all: a plain pan's small drift keeps the zoom.
const PINCH_DEADBAND: f64 = 0.06;
/// Synthetic events one touch can mean. The longest step is a click: move to
/// the point, press, release.
const MAX_SYNTHETICS: usize = 3;

/// Synthetic events for one touch, in dispatch order.
pub type TouchSynthetics = [Option<WindowEvent>; MAX_SYNTHETICS];

/// One touch translated into what the app should do with it.
#[derive(Debug, Default)]
pub struct TouchOutput {
    /// Mouse events to dispatch, in order.
    pub events: TouchSynthetics,
    /// One step of a two-finger pan and pinch. `None` outside one.
    pub pinch: Option<Pinch>,
    /// The touch HUD's long press, the finger resting where it landed: the
    /// caller shows what is under it or starts the select box there
    /// ([`TouchMouseMapper::begin_held_box`]). Never without the HUD.
    pub held: bool,
    /// The touch HUD's tap: a lone finger's quick release that clicked.
    pub tapped: bool,
    /// The right click in `events` is a two-finger tap, not a long press.
    pub two_finger_tap: bool,
}

/// One step of the two-finger gesture, in window pixels: the map point under
/// the fingers' previous centroid moves to the new centroid, and the view
/// zooms by the change in their spread, so both fingers stay on the map
/// points they started on (VERA; gamemd has no touch or world zoom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    /// The fingers' centroid when the second one landed: where the gesture
    /// started, which decides whether it moves the map at all.
    pub origin: PhysicalPosition<f64>,
    pub from: PhysicalPosition<f64>,
    pub to: PhysicalPosition<f64>,
    /// New spread over previous spread: above 1 zooms in.
    pub scale: f64,
}

impl TouchOutput {
    fn events(events: TouchSynthetics) -> Self {
        Self {
            events,
            ..Self::default()
        }
    }
}

/// One tracked finger's last known position.
#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    pos: PhysicalPosition<f64>,
}

/// The gesture the tracked finger set is currently driving.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    /// One finger down, no button synthesized yet; the cursor follows.
    Pending,
    /// A synthesized left-button drag: the select box, or a slider/list drag.
    Drag,
    /// Two-finger camera pan and pinch; `origin` is the centroid when the
    /// second finger landed, `last` the previous centroid, `spread` the
    /// previous distance between the fingers, `landed` their distance when
    /// the second one landed and `zooming` whether the spread has left
    /// [`PINCH_DEADBAND`] since.
    Pan {
        origin: PhysicalPosition<f64>,
        last: PhysicalPosition<f64>,
        spread: f64,
        landed: f64,
        zooming: bool,
    },
    /// The touch HUD's long press, waiting for the caller: it shows what is
    /// under the finger, or turns the press into the select box.
    Held,
    /// A long-press right click fired; the touch's remaining events are
    /// consumed.
    Done,
}

/// Translates winit touch events into the synthetic mouse events they mean.
#[derive(Debug)]
pub struct TouchMouseMapper {
    #[cfg(any(target_os = "android", test))]
    pub classic: classic::ClassicTouch,
    /// Tracked fingers, oldest first — the survivor of a broken multi-finger
    /// gesture re-anchors from the oldest.
    fingers: [Option<Finger>; MAX_FINGERS],
    gesture: Gesture,
    /// The pending finger's origin, kept for the select-box jump-back and the
    /// long-press stillness check.
    origin: PhysicalPosition<f64>,
    started: Option<Instant>,
    /// Set when a pan's remaining finger is re-anchored: that finger was part
    /// of a multi-finger gesture, so its lift must not click and its hold
    /// must not fire the context button. Cleared on the next fresh touch or
    /// when it turns into a select drag.
    suppress_tap: bool,
    /// When the second finger landed, while the two can still be a tap. Set
    /// only for two fresh fingers; cleared when they move, when a third lands
    /// or when one is cancelled.
    two_finger_tap: Option<Instant>,
    /// The browser touch HUD is on for this touch: a long press is
    /// [`TouchOutput::held`] instead of the right button, and a tap reports
    /// [`TouchOutput::tapped`]. Off everywhere else.
    hud: bool,
    /// A long press first noticed at its release, reported with it.
    held_at_release: bool,
    /// When set with the touch HUD, a single-finger drag past the threshold
    /// pans the camera instead of synthesizing a left-button select drag.
    /// Long-press is unchanged (HUD held / select box). Stylus and classic
    /// touch do not use this flag. Caller clears this over the minimap,
    /// while targeting, and over in-game overlays.
    one_finger_pan: bool,
}

impl TouchMouseMapper {
    pub const fn new() -> Self {
        Self {
            #[cfg(any(target_os = "android", test))]
            classic: classic::ClassicTouch::new(),
            fingers: [None, None],
            gesture: Gesture::Pending,
            origin: PhysicalPosition::new(0.0, 0.0),
            started: None,
            suppress_tap: false,
            two_finger_tap: None,
            hud: false,
            held_at_release: false,
            one_finger_pan: false,
        }
    }

    /// Enable one-finger grab pan (Camera Stick off + touch HUD). Call before `translate`.
    /// Clear for minimap, placement/targeting, cheat panel, and layout edit.
    pub fn set_one_finger_pan(&mut self, enabled: bool) {
        self.one_finger_pan = enabled;
    }

    /// Whether the next touch plays the browser touch HUD's gestures; the
    /// caller sets it as that finger lands.
    pub fn set_touch_hud(&mut self, hud: bool) {
        self.hud = hud;
    }

    /// The touch HUD's long press on empty ground draws the select box from
    /// where the finger landed: press the left button there, as a drag does.
    /// Anything else ends the press ([`Self::end_held`]).
    pub fn begin_held_box(&mut self, device_id: DeviceId) -> TouchSynthetics {
        if self.gesture != Gesture::Held {
            return none();
        }
        self.gesture = Gesture::Drag;
        [
            Some(Self::cursor_at(device_id, self.origin)),
            Some(WindowEvent::MouseInput {
                device_id,
                state: ElementState::Pressed,
                button: MouseButton::Left,
            }),
            None,
        ]
    }

    /// The touch HUD's long press of a finger that has not moved at all: no
    /// touch event comes while it rests, so the caller asks each frame. Returns
    /// where the finger landed once the press is long enough, as
    /// [`TouchOutput::held`] does.
    pub fn poll_held(&mut self, now: Instant) -> Option<PhysicalPosition<f64>> {
        let due = self.hud
            && self.gesture == Gesture::Pending
            && !self.suppress_tap
            && self.tracked() == 1
            && self
                .started
                .is_some_and(|start| now.duration_since(start) >= LONG_PRESS);
        due.then(|| {
            self.gesture = Gesture::Held;
            self.origin
        })
    }

    /// The touch HUD's long press was answered otherwise: the rest of the
    /// touch does nothing.
    pub fn end_held(&mut self) {
        if self.gesture == Gesture::Held {
            self.gesture = Gesture::Done;
        }
    }

    /// Drop every tracked touch. A stream can end without an `Ended` — the
    /// contact is cancelled, or the window loses focus with fingers down — and
    /// a phantom finger would turn every later tap into a second finger.
    pub fn reset(&mut self) {
        #[cfg(any(target_os = "android", test))]
        {
            self.classic = classic::ClassicTouch::new();
        }
        self.held_at_release = false;
        self.fingers = [None; MAX_FINGERS];
        self.gesture = Gesture::Pending;
        self.origin = PhysicalPosition::new(0.0, 0.0);
        self.started = None;
        self.suppress_tap = false;
        self.two_finger_tap = None;
    }

    /// Whether `id` is currently tracked as a down finger.
    pub fn tracks_finger(&self, id: u64) -> bool {
        self.finger_tracked(id)
    }

    /// Number of currently tracked fingers (0..=2).
    pub fn tracked_count(&self) -> usize {
        self.tracked()
    }

    /// Whether a single-finger drag gesture is active (past the drag threshold).
    pub fn drag_active(&self) -> bool {
        #[cfg(any(target_os = "android", test))]
        if self.classic.dragging() {
            return true;
        }
        matches!(self.gesture, Gesture::Drag)
    }

    /// Android's classic radar and floating HUD both reserve a finger
    /// drag for camera movement. Mouse presses and quick taps keep orders.
    pub fn minimap_drag(&self, from_touch: bool, android: bool) -> bool {
        from_touch && (android || self.hud) && self.drag_active()
    }

    /// Whether a two-finger pan owns the camera right now. The app inhibits
    /// edge auto-scroll while it does, standing in for the tactical capture
    /// native's right-drag pan holds.
    pub fn pan_active(&self) -> bool {
        matches!(self.gesture, Gesture::Pan { .. })
    }

    /// Map one touch into the events and camera motion it means. `in_game`
    /// gates the two-finger pan; `scale` is the window's scale factor, which
    /// scales the drag threshold.
    pub fn translate(
        &mut self,
        touch: &Touch,
        now: Instant,
        in_game: bool,
        scale: f64,
    ) -> TouchOutput {
        match touch.phase {
            TouchPhase::Started => self.on_finger_down(touch, now, in_game),
            TouchPhase::Moved => {
                self.finger_moved(touch);
                self.on_finger_move(touch, now, scale)
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let tap_pending = self.two_finger_tap.is_some();
                let events = self.on_finger_up(
                    touch,
                    now,
                    scale,
                    in_game && cfg!(target_os = "android"),
                );
                self.finger_remove(touch.id);
                let held = std::mem::take(&mut self.held_at_release);
                let tapped = self.hud
                    && matches!(
                        events[2],
                        Some(WindowEvent::MouseInput {
                            button: MouseButton::Left,
                            state: ElementState::Released,
                            ..
                        })
                    );
                let two_finger_tap = tap_pending
                    && matches!(
                        events[2],
                        Some(WindowEvent::MouseInput {
                            button: MouseButton::Right,
                            ..
                        })
                    );
                TouchOutput {
                    held,
                    tapped,
                    two_finger_tap,
                    ..TouchOutput::events(events)
                }
            }
        }
    }

    // --- finger table ---------------------------------------------------

    fn tracked(&self) -> usize {
        self.fingers.iter().flatten().count()
    }

    fn finger_tracked(&self, id: u64) -> bool {
        self.fingers.iter().flatten().any(|finger| finger.id == id)
    }

    fn finger_moved(&mut self, touch: &Touch) {
        for slot in &mut self.fingers {
            if let Some(finger) = slot
                && finger.id == touch.id
            {
                finger.pos = touch.location;
            }
        }
    }

    /// Remove a finger and keep the table dense, so the next touch takes the
    /// free slot instead of overwriting a live finger.
    fn finger_remove(&mut self, id: u64) {
        let mut dense = [None; MAX_FINGERS];
        for (slot, finger) in self
            .fingers
            .iter()
            .flatten()
            .filter(|finger| finger.id != id)
            .enumerate()
        {
            dense[slot] = Some(*finger);
        }
        self.fingers = dense;
    }

    /// The distance between the two tracked fingers, 0 with fewer.
    fn spread(&self) -> f64 {
        match self.fingers {
            [Some(a), Some(b)] => distance(a.pos, b.pos),
            _ => 0.0,
        }
    }

    fn centroid(&self) -> PhysicalPosition<f64> {
        let mut sum = (0.0, 0.0);
        for finger in self.fingers.iter().flatten() {
            sum.0 += finger.pos.x;
            sum.1 += finger.pos.y;
        }
        let count = self.tracked().max(1) as f64;
        PhysicalPosition::new(sum.0 / count, sum.1 / count)
    }

    /// Put the oldest surviving finger back into the pending state, so a drag
    /// can continue naturally after a multi-finger gesture ends. The excluded
    /// finger is the one being lifted and may still be in the table.
    fn reanchor_as_pending(&mut self, now: Instant, lifting: u64) {
        if let Some(finger) = self
            .fingers
            .iter()
            .flatten()
            .find(|finger| finger.id != lifting)
            .copied()
        {
            self.gesture = Gesture::Pending;
            self.origin = finger.pos;
            self.started = Some(now);
            // The finger rode a multi-finger gesture: lifting it must not
            // click, and only a real drag may start a select.
            self.suppress_tap = true;
        } else {
            self.gesture = Gesture::Done;
            self.started = None;
        }
    }

    // --- gesture edges --------------------------------------------------

    fn on_finger_down(&mut self, touch: &Touch, now: Instant, in_game: bool) -> TouchOutput {
        let tracked_before = self.tracked();
        // A copy of a tracked contact, not a new finger (see
        // `DUPLICATE_CONTACT_PX`); it stays untracked, so its moves and its
        // lift fall through the guards below.
        if self
            .fingers
            .iter()
            .flatten()
            .any(|finger| distance(finger.pos, touch.location) <= DUPLICATE_CONTACT_PX)
        {
            return TouchOutput::default();
        }
        // A further finger past the pan pair is ignored, and so is any second
        // finger outside a match: it never joins the finger table.
        if tracked_before >= MAX_FINGERS || (tracked_before == 1 && !in_game) {
            self.two_finger_tap = None;
            return TouchOutput::default();
        }
        let Some(slot) = self.fingers.iter().position(Option::is_none) else {
            return TouchOutput::default();
        };
        self.fingers[slot] = Some(Finger {
            id: touch.id,
            pos: touch.location,
        });
        let events = if tracked_before == 0 {
            // First finger: start pending and follow the cursor.
            self.gesture = Gesture::Pending;
            self.origin = touch.location;
            self.started = Some(now);
            self.suppress_tap = false;
            self.two_finger_tap = None;
            [Some(Self::cursor_moved(touch)), None, None]
        } else {
            // Second finger: take over as the camera pan, releasing the
            // select button the first finger may hold.
            let release = match self.gesture {
                Gesture::Drag => Some(Self::mouse_input(
                    touch,
                    ElementState::Released,
                    MouseButton::Left,
                )),
                Gesture::Pending | Gesture::Pan { .. } | Gesture::Held | Gesture::Done => None,
            };
            // A finger already dragging, held, or left over from a pan is not
            // the first half of a tap.
            self.two_finger_tap =
                (self.gesture == Gesture::Pending && !self.suppress_tap).then_some(now);
            let centroid = self.centroid();
            let spread = self.spread();
            self.gesture = Gesture::Pan {
                origin: centroid,
                last: centroid,
                spread,
                landed: spread,
                zooming: false,
            };
            [
                release,
                Some(Self::cursor_at(touch.device_id, centroid)),
                None,
            ]
        };
        TouchOutput::events(events)
    }

    fn on_finger_move(&mut self, touch: &Touch, now: Instant, scale: f64) -> TouchOutput {
        if !self.finger_tracked(touch.id) {
            return TouchOutput::default();
        }
        match self.gesture {
            Gesture::Done | Gesture::Held => TouchOutput::default(),
            Gesture::Pending => {
                let threshold = drag_threshold(scale);
                let held = !self.suppress_tap
                    && self
                        .started
                        .is_some_and(|start| now.duration_since(start) >= LONG_PRESS);
                if held && distance(touch.location, self.origin) <= threshold && self.hud {
                    // The touch HUD's long press: the caller decides.
                    self.gesture = Gesture::Held;
                    return TouchOutput {
                        events: [
                            Some(Self::cursor_at(touch.device_id, self.origin)),
                            None,
                            None,
                        ],
                        held: true,
                        ..TouchOutput::default()
                    };
                }
                if held && distance(touch.location, self.origin) <= threshold {
                    // Long press: fire the context click right away.
                    self.gesture = Gesture::Done;
                    return TouchOutput::events(Self::click_at(touch, MouseButton::Right));
                }
                if distance(touch.location, self.origin) > threshold {
                    // One-finger pan (touch HUD only): immediate drag moves the
                    // camera. Select box stays on the long-press path /
                    // begin_held_box. Require `hud` so classic sidebar drags
                    // keep left-button behavior; stylus uses its own module.
                    // Caller leaves this off over the minimap (scrub needs
                    // Drag), while targeting, and over in-game overlays.
                    if self.one_finger_pan && self.hud {
                        let pos = touch.location;
                        self.gesture = Gesture::Pan {
                            origin: pos,
                            last: pos,
                            spread: 0.0,
                            landed: 0.0,
                            zooming: false,
                        };
                        self.suppress_tap = true;
                        TouchOutput {
                            events: [Some(Self::cursor_moved(touch)), None, None],
                            ..TouchOutput::default()
                        }
                    } else {
                        // Upgrade to the select box: press the left button where
                        // the finger landed, so the box starts at the origin. The
                        // same path drags sliders and lists over the UI.
                        self.gesture = Gesture::Drag;
                        self.suppress_tap = false;
                        TouchOutput::events([
                            Some(Self::cursor_at(touch.device_id, self.origin)),
                            Some(Self::mouse_input(
                                touch,
                                ElementState::Pressed,
                                MouseButton::Left,
                            )),
                            None,
                        ])
                    }
                } else {
                    // Still pending: the cursor follows the finger.
                    TouchOutput::events([Some(Self::cursor_moved(touch)), None, None])
                }
            }
            // The select box and UI drags follow the finger.
            Gesture::Drag => TouchOutput::events([Some(Self::cursor_moved(touch)), None, None]),
            // The camera follows the fingers: the map moves with the hand, so
            // the camera moves against it.
            Gesture::Pan {
                origin,
                last,
                spread,
                landed,
                zooming,
            } => {
                let centroid = self.centroid();
                let new_spread = self.spread();
                let slop = tap_slop(scale);
                if distance(origin, centroid) > slop || (new_spread - landed).abs() > slop {
                    self.two_finger_tap = None;
                }
                // Fingers this close together give no usable ratio. A window
                // scale below 1 never shrinks the minimum.
                let minimum = MIN_PINCH_SPREAD * scale.max(1.0);
                // Fingers that landed too close measure the deadband from
                // their first usable spread, so the gesture can still zoom
                // once they move apart.
                let landed = if landed < minimum { new_spread } else { landed };
                let usable = spread >= minimum && new_spread >= minimum && landed >= minimum;
                let zooming =
                    zooming || (usable && (new_spread / landed - 1.0).abs() > PINCH_DEADBAND);
                let scale = if zooming && usable {
                    new_spread / spread
                } else {
                    1.0
                };
                self.gesture = Gesture::Pan {
                    origin,
                    last: centroid,
                    spread: new_spread,
                    landed,
                    zooming,
                };
                TouchOutput {
                    events: [Some(Self::cursor_at(touch.device_id, centroid)), None, None],
                    pinch: Some(Pinch {
                        origin,
                        from: last,
                        to: centroid,
                        scale,
                    }),
                    ..TouchOutput::default()
                }
            }
        }
    }

    fn on_finger_up(
        &mut self,
        touch: &Touch,
        now: Instant,
        scale: f64,
        android_match: bool,
    ) -> TouchSynthetics {
        if !self.finger_tracked(touch.id) {
            return none();
        }
        let remaining = self.tracked() - 1;
        match self.gesture {
            Gesture::Done => none(),
            Gesture::Held => {
                self.gesture = Gesture::Done;
                none()
            }
            Gesture::Pending => {
                // Read the start before clearing it: the fallback below needs
                // the real hold time.
                let start = self.pending_started(now);
                let suppressed = std::mem::take(&mut self.suppress_tap);
                let two_finger_tap = self.two_finger_tap.take();
                self.gesture = Gesture::Done;
                self.started = None;
                if touch.phase == TouchPhase::Ended
                    && two_finger_tap
                        .is_some_and(|landed| now.duration_since(landed) <= TWO_FINGER_TAP)
                    && distance(touch.location, self.origin) <= tap_slop(scale)
                {
                    return Self::click_at(touch, MouseButton::Right);
                }
                // A pan's remaining finger lifts without clicking, and a
                // cancelled contact is not a click either.
                if suppressed || touch.phase != TouchPhase::Ended {
                    return none();
                }
                let threshold = drag_threshold(scale);
                let held = now.duration_since(start) >= LONG_PRESS;
                let still = distance(touch.location, self.origin) <= threshold;
                // Android may coalesce a quick swipe into just down/up.
                // No drag was started, so there is no button to release.
                if android_match && !still {
                    return none();
                }
                if held && still && self.hud {
                    // The touch HUD's long press, noticed only as it lifts.
                    self.held_at_release = true;
                    return [
                        Some(Self::cursor_at(touch.device_id, self.origin)),
                        None,
                        None,
                    ];
                }
                let button = if held && still {
                    // Long-press fallback for coarse event delivery: the live
                    // check in the move handler usually fires first.
                    MouseButton::Right
                } else {
                    // A quick release clicks.
                    MouseButton::Left
                };
                Self::click_at(touch, button)
            }
            Gesture::Drag => {
                // The drag is single-finger, so its own lift ends it; a second
                // finger taking over cannot normally reach here, but must not
                // leave the button latched if it does.
                if remaining == 0 {
                    self.gesture = Gesture::Done;
                } else {
                    self.reanchor_as_pending(now, touch.id);
                }
                // The band box ends where the finger lifted, not at its last
                // move.
                [
                    Some(Self::cursor_at(touch.device_id, touch.location)),
                    Some(Self::mouse_input(
                        touch,
                        ElementState::Released,
                        MouseButton::Left,
                    )),
                    None,
                ]
            }
            Gesture::Pan { .. } if remaining == 0 => {
                self.gesture = Gesture::Done;
                none()
            }
            Gesture::Pan { origin, landed, .. } => {
                // A lift can carry a move of its own.
                self.finger_moved(touch);
                let slop = tap_slop(scale);
                if touch.phase != TouchPhase::Ended
                    || distance(origin, self.centroid()) > slop
                    || (self.spread() - landed).abs() > slop
                {
                    self.two_finger_tap = None;
                }
                // One finger of the pan stays down: it continues as a fresh
                // pending touch, free to select or drag from here.
                self.reanchor_as_pending(now, touch.id);
                none()
            }
        }
    }

    /// The pending start instant, treating a lost clock as "just started".
    fn pending_started(&self, now: Instant) -> Instant {
        self.started.unwrap_or(now)
    }

    // --- synthetic events -------------------------------------------------

    fn cursor_at(device_id: DeviceId, position: PhysicalPosition<f64>) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id,
            position,
        }
    }

    fn cursor_moved(touch: &Touch) -> WindowEvent {
        Self::cursor_at(touch.device_id, touch.location)
    }

    fn mouse_input(touch: &Touch, state: ElementState, button: MouseButton) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: touch.device_id,
            state,
            button,
        }
    }

    /// A press and release of `button` where the finger lifted.
    fn click_at(touch: &Touch, button: MouseButton) -> TouchSynthetics {
        [
            Some(Self::cursor_at(touch.device_id, touch.location)),
            Some(Self::mouse_input(touch, ElementState::Pressed, button)),
            Some(Self::mouse_input(touch, ElementState::Released, button)),
        ]
    }
}

fn none() -> TouchSynthetics {
    Default::default()
}

fn drag_threshold(scale: f64) -> f64 {
    DRAG_THRESHOLD_LOGICAL_PX * scale.max(1.0)
}

fn tap_slop(scale: f64) -> f64 {
    TAP_SLOP * scale.max(1.0)
}

fn distance(a: PhysicalPosition<f64>, b: PhysicalPosition<f64>) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use winit::event::Force;

    fn touch(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(x, y),
            force: Some(Force::Calibrated {
                force: 1.0,
                max_possible_force: 1.0,
                altitude_angle: None,
            }),
            id,
        }
    }

    /// Render synthetic mouse events as short names, e.g. "move", "Pressed Left".
    fn names(output: TouchOutput) -> Vec<String> {
        output
            .events
            .into_iter()
            .flatten()
            .map(|event| match event {
                WindowEvent::CursorMoved { .. } => "move".to_owned(),
                WindowEvent::MouseInput { state, button, .. } => format!(
                    "{:?} {}",
                    state,
                    match button {
                        MouseButton::Left => "Left",
                        MouseButton::Right => "Right",
                        _ => "Other",
                    }
                ),
                _ => "other".to_owned(),
            })
            .collect()
    }

    /// One finger step at scale 1.0; the tests scale distances off it.
    const STEP: f64 = DRAG_THRESHOLD_LOGICAL_PX + 1.0;

    // --- one finger ------------------------------------------------------

    #[test]
    fn a_quick_tap_clicks_the_left_button() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0);
        assert!(!mapper.pan_active());

        let click = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 42.0, 60.0),
            now + Duration::from_millis(80),
            true,
            1.0,
        ));

        // The click lands where the finger lifted, so the cursor moves there
        // before the button edge.
        assert_eq!(
            click,
            vec![
                "move".to_owned(),
                "Pressed Left".to_owned(),
                "Released Left".to_owned()
            ]
        );
    }

    #[test]
    fn a_ui_drag_uses_the_same_select_gesture() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 300.0, 400.0), now, true, 1.0));

        let upgrade = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 300.0 + STEP, 400.0),
            now,
            true,
            1.0,
        ));

        // Over the sidebar the same left-button drag moves a slider or list,
        // so the press must land on the grabbed origin, not the moved finger.
        assert_eq!(upgrade, vec!["move".to_owned(), "Pressed Left".to_owned()]);
    }

    #[test]
    fn one_finger_pan_with_hud_drags_the_camera_not_the_select_box() {
        let mut mapper = TouchMouseMapper::new();
        mapper.set_touch_hud(true);
        mapper.set_one_finger_pan(true);
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0);
        let out = mapper.translate(
            &touch(1, TouchPhase::Moved, 100.0 + STEP, 100.0),
            now,
            true,
            1.0,
        );
        assert!(mapper.pan_active());
        assert!(!names(out).iter().any(|n| n.contains("Left")));
    }

    #[test]
    fn one_finger_pan_off_or_without_hud_keeps_select_drag() {
        for (hud, pan_opt) in [(false, true), (true, false), (false, false)] {
            let mut mapper = TouchMouseMapper::new();
            mapper.set_touch_hud(hud);
            mapper.set_one_finger_pan(pan_opt);
            let now = Instant::now();
            let _ = mapper.translate(&touch(1, TouchPhase::Started, 50.0, 50.0), now, true, 1.0);
            let upgrade = names(mapper.translate(
                &touch(1, TouchPhase::Moved, 50.0 + STEP, 50.0),
                now,
                true,
                1.0,
            ));
            assert!(!mapper.pan_active(), "hud={hud} pan_opt={pan_opt}");
            assert_eq!(
                upgrade,
                vec!["move".to_owned(), "Pressed Left".to_owned()],
                "hud={hud} pan_opt={pan_opt}"
            );
        }
    }

    #[test]
    fn one_finger_pan_long_press_on_hud_still_reports_held() {
        let mut mapper = TouchMouseMapper::new();
        mapper.set_touch_hud(true);
        mapper.set_one_finger_pan(true);
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 80.0, 90.0), now, true, 1.0);
        let out = mapper.translate(
            &touch(1, TouchPhase::Moved, 80.0, 90.0),
            now + LONG_PRESS + Duration::from_millis(10),
            true,
            1.0,
        );
        assert!(out.held);
        assert!(!mapper.pan_active());
    }

    #[test]
    fn menu_touches_keep_the_plain_click_gestures() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(
            &touch(1, TouchPhase::Started, 100.0, 100.0),
            now,
            false,
            1.0,
        ));

        // A second finger cannot pan on a menu, so it is ignored...
        let second = names(mapper.translate(
            &touch(2, TouchPhase::Started, 200.0, 200.0),
            now,
            false,
            1.0,
        ));

        // ...and the first finger still drags the select box / slider.
        let drag = names(mapper.translate(
            &touch(1, TouchPhase::Moved, 100.0 + STEP, 100.0),
            now,
            false,
            1.0,
        ));

        assert!(second.is_empty());
        assert_eq!(drag, vec!["move".to_owned(), "Pressed Left".to_owned()]);
    }

    // --- long press ------------------------------------------------------

    #[test]
    fn a_long_press_without_any_move_fires_on_release() {
        // Coarse delivery can skip move events entirely; the release must
        // still read as a long press, not as a tap.
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = names(mapper.translate(&touch(1, TouchPhase::Started, 40.0, 60.0), now, true, 1.0));

        let fired = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 40.0, 60.0),
            now + LONG_PRESS + Duration::from_millis(50),
            true,
            1.0,
        ));

        assert_eq!(
            fired,
            vec![
                "move".to_owned(),
                "Pressed Right".to_owned(),
                "Released Right".to_owned()
            ]
        );
    }

    // --- two fingers -----------------------------------------------------

    #[test]
    fn two_fingers_pan_the_camera_grab_style() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));

        let takeover =
            mapper.translate(&touch(2, TouchPhase::Started, 200.0, 200.0), now, true, 1.0);
        assert!(takeover.pinch.is_none());
        assert!(mapper.pan_active());
        assert_eq!(names(takeover), vec!["move".to_owned()]);

        // Finger 2 moves right and down by 20 px: the centroid follows by
        // 10 px and the spread grows by a fifth, which zooms in.
        let pan = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 220.0), now, true, 1.0);
        let pinch = pan.pinch.expect("pinch step");
        assert_eq!(names(pan), vec!["move".to_owned()]);
        assert_eq!(pinch.from, PhysicalPosition::new(150.0, 150.0));
        assert_eq!(pinch.to, PhysicalPosition::new(160.0, 160.0));
        assert!((pinch.scale - 1.2).abs() < 1e-9);

        // No button was ever synthesized: lifting simply ends the pan.
        let lift = mapper.translate(
            &touch(2, TouchPhase::Ended, 220.0, 220.0),
            now + Duration::from_millis(40),
            true,
            1.0,
        );
        assert!(!mapper.pan_active());
        assert!(names(lift).is_empty());
    }

    #[test]
    fn a_pinch_keeps_the_centroid_it_started_at() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0);
        let _ = mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0);
        // However far the hand moves, the gesture started at (150, 100): the
        // caller gates the whole gesture on that point, not on each step's.
        for x in [400.0, 900.0, 1400.0] {
            let pinch = mapper
                .translate(&touch(2, TouchPhase::Moved, x, 100.0), now, true, 1.0)
                .pinch
                .expect("pinch step");
            assert_eq!(pinch.origin, PhysicalPosition::new(150.0, 100.0));
        }
    }

    #[test]
    fn a_plain_pan_keeps_the_zoom_until_the_fingers_really_pinch() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 2.0);
        let _ = mapper.translate(&touch(2, TouchPhase::Started, 300.0, 100.0), now, true, 2.0);
        // A 3% drift of the spread while panning: no zoom.
        let drift = mapper.translate(&touch(2, TouchPhase::Moved, 306.0, 140.0), now, true, 2.0);
        assert_eq!(drift.pinch.expect("pinch step").scale, 1.0);
        // Past the deadband the steps zoom, each by its own change.
        let _ = mapper.translate(&touch(2, TouchPhase::Moved, 330.0, 140.0), now, true, 2.0);
        let pinch = mapper
            .translate(&touch(2, TouchPhase::Moved, 340.0, 140.0), now, true, 2.0)
            .pinch
            .expect("pinch step");
        assert!(pinch.scale > 1.0);
        // Fingers closer than the scaled minimum spread give no ratio.
        let mut close = TouchMouseMapper::new();
        let _ = close.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 2.0);
        let _ = close.translate(&touch(2, TouchPhase::Started, 120.0, 100.0), now, true, 2.0);
        let step = close.translate(&touch(2, TouchPhase::Moved, 160.0, 100.0), now, true, 2.0);
        assert_eq!(step.pinch.expect("pinch step").scale, 1.0);
    }

    #[test]
    fn fingers_that_land_close_together_zoom_once_they_spread() {
        // At scale 2 the minimum spread is 32 px; the fingers land 20 apart.
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 2.0);
        let _ = mapper.translate(&touch(2, TouchPhase::Started, 120.0, 100.0), now, true, 2.0);
        let mut step = |x: f64| {
            mapper
                .translate(&touch(2, TouchPhase::Moved, x, 100.0), now, true, 2.0)
                .pinch
                .expect("pinch step")
                .scale
        };
        // The first usable spread (60) is where the deadband now starts.
        assert_eq!(step(160.0), 1.0);
        // 3% past it: still a pan.
        assert_eq!(step(162.0), 1.0);
        // Well past it: the step zooms by its own change.
        assert!((step(190.0) - 90.0 / 62.0).abs() < 1e-9);
    }

    #[test]
    fn the_minimum_pinch_spread_never_shrinks_below_scale_one() {
        // At scale 0.5 a 12 px spread is still under the 16 px minimum.
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ = mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 0.5);
        let _ = mapper.translate(&touch(2, TouchPhase::Started, 112.0, 100.0), now, true, 0.5);
        let step = mapper.translate(&touch(2, TouchPhase::Moved, 115.0, 100.0), now, true, 0.5);
        assert_eq!(step.pinch.expect("pinch step").scale, 1.0);
    }

    #[test]
    fn lifting_a_pan_finger_never_clicks() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 200.0), now, true, 1.0));
        let _ = names(mapper.translate(&touch(2, TouchPhase::Moved, 260.0, 260.0), now, true, 1.0));

        // One finger leaves the pan; the other must not turn its own lift
        // into a left click (it was part of a gesture, not a tap).
        let _ = names(mapper.translate(
            &touch(2, TouchPhase::Ended, 260.0, 260.0),
            now + Duration::from_millis(40),
            true,
            1.0,
        ));
        let last_lift = names(mapper.translate(
            &touch(1, TouchPhase::Ended, 100.0, 100.0),
            now + Duration::from_millis(90),
            true,
            1.0,
        ));

        assert!(last_lift.is_empty());
    }

    /// Land finger 1 at (100, 100) and finger 2 at (200, 100), play `steps`
    /// at window scale 2, and return the clicks and camera steps they made,
    /// the same with the touch HUD and one-finger pan on or off.
    fn two_finger_steps(steps: &[(u64, TouchPhase, f64, u64)]) -> (Vec<String>, usize) {
        let [plain, hud, pan] = [(false, false), (true, false), (true, true)]
            .map(|(hud, pan)| two_finger_steps_with(hud, pan, steps));
        assert_eq!(plain, hud, "{steps:?}");
        assert_eq!(plain, pan, "{steps:?}");
        plain
    }

    fn two_finger_steps_with(
        hud: bool,
        one_finger_pan: bool,
        steps: &[(u64, TouchPhase, f64, u64)],
    ) -> (Vec<String>, usize) {
        let mut mapper = TouchMouseMapper::new();
        mapper.set_touch_hud(hud);
        mapper.set_one_finger_pan(one_finger_pan);
        let start = Instant::now();
        let _ = mapper.translate(
            &touch(1, TouchPhase::Started, 100.0, 100.0),
            start,
            true,
            2.0,
        );
        let _ = mapper.translate(
            &touch(2, TouchPhase::Started, 200.0, 100.0),
            start,
            true,
            2.0,
        );
        let mut clicks = Vec::new();
        let mut camera = 0;
        for &(finger, phase, x, millis) in steps {
            let output = mapper.translate(
                &touch(finger, phase, x, 100.0),
                start + Duration::from_millis(millis),
                true,
                2.0,
            );
            camera += usize::from(output.pinch.is_some());
            let two_finger_tap = output.two_finger_tap;
            let made: Vec<_> = names(output)
                .into_iter()
                .filter(|name| name != "move")
                .collect();
            assert_eq!(two_finger_tap, !made.is_empty(), "{made:?}");
            clicks.extend(made);
        }
        (clicks, camera)
    }

    #[test]
    fn a_stationary_two_finger_tap_context_clicks_once_on_the_last_lift() {
        use TouchPhase::{Ended, Moved};
        let right = vec!["Pressed Right".to_owned(), "Released Right".to_owned()];
        // Either finger may lift first, and both may wobble, before the first
        // lift and after it. The finger left behind never moves the camera.
        for (steps, camera) in [
            (vec![(2, Ended, 200.0, 100), (1, Ended, 100.0, 110)], 0),
            (vec![(1, Ended, 100.0, 100), (2, Ended, 200.0, 110)], 0),
            (
                vec![
                    (1, Moved, 106.0, 40),
                    (2, Moved, 194.0, 50),
                    (1, Ended, 106.0, 100),
                    (2, Moved, 190.0, 105),
                    (2, Ended, 190.0, 110),
                ],
                2,
            ),
        ] {
            assert_eq!(
                two_finger_steps(&steps),
                (right.clone(), camera),
                "{steps:?}"
            );
        }
    }

    #[test]
    fn moving_or_cancelling_a_two_finger_gesture_never_context_clicks() {
        use TouchPhase::{Cancelled, Ended, Moved, Started};
        for steps in [
            // A pan, also one that comes back or shows only at the lift.
            vec![
                (1, Moved, 150.0, 40),
                (1, Moved, 100.0, 60),
                (1, Ended, 100.0, 80),
                (2, Ended, 200.0, 90),
            ],
            vec![(1, Ended, 160.0, 80), (2, Ended, 200.0, 90)],
            vec![(1, Ended, 100.0, 80), (2, Ended, 230.0, 90)],
            // A cancelled contact, first or last.
            vec![(2, Cancelled, 200.0, 80), (1, Ended, 100.0, 90)],
            vec![(2, Ended, 200.0, 80), (1, Cancelled, 100.0, 90)],
            // Too slow, or a third finger.
            vec![(2, Ended, 200.0, 80), (1, Ended, 100.0, 400)],
            vec![
                (3, Started, 300.0, 20),
                (2, Ended, 200.0, 80),
                (1, Ended, 100.0, 90),
            ],
            // A finger left over from a pan starts no tap.
            vec![
                (1, Moved, 160.0, 40),
                (1, Ended, 160.0, 60),
                (1, Started, 100.0, 80),
                (1, Ended, 100.0, 100),
                (2, Ended, 200.0, 110),
            ],
        ] {
            assert!(two_finger_steps(&steps).0.is_empty(), "{steps:?}");
        }
    }

    #[test]
    fn a_third_finger_is_ignored() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let _ =
            names(mapper.translate(&touch(1, TouchPhase::Started, 100.0, 100.0), now, true, 1.0));
        let _ =
            names(mapper.translate(&touch(2, TouchPhase::Started, 200.0, 100.0), now, true, 1.0));

        let third =
            names(mapper.translate(&touch(3, TouchPhase::Started, 300.0, 100.0), now, true, 1.0));
        assert!(third.is_empty());

        // The pan keeps following the two fingers it started with: moving
        // finger 2 right by 20 px moves the centroid by 10 px.
        let pan = mapper.translate(&touch(2, TouchPhase::Moved, 220.0, 100.0), now, true, 1.0);
        let pinch = pan.pinch.expect("pinch step");
        assert_eq!((pinch.from.x, pinch.to.x), (150.0, 160.0));
    }

    #[test]
    fn one_contact_delivered_twice_is_still_one_finger() {
        // winit reissues a Windows touch from `WM_TOUCH` and `WM_POINTER*`
        // under two ids. The copy must not read as a second finger, or the
        // first tap of every gesture becomes a two-finger pan.
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        let first =
            names(mapper.translate(&touch(7, TouchPhase::Started, 120.0, 90.0), now, true, 1.0));
        let copy =
            names(mapper.translate(&touch(8, TouchPhase::Started, 120.5, 90.5), now, true, 1.0));

        assert_eq!(first, vec!["move".to_owned()]);
        assert!(copy.is_empty());
        assert!(!mapper.pan_active());

        // The surviving finger still selects and clicks normally.
        let upgrade = names(mapper.translate(
            &touch(7, TouchPhase::Moved, 120.0 + STEP, 90.0),
            now,
            true,
            1.0,
        ));
        assert_eq!(upgrade, vec!["move".to_owned(), "Pressed Left".to_owned()]);
    }

    #[test]
    fn an_android_swipe_with_no_move_sample_cannot_click_on_release() {
        let now = Instant::now();
        for hud in [false, true] {
            for (end, click) in [(22.0, true), (65.0, false)] {
                let mut mapper = TouchMouseMapper::new();
                mapper.set_touch_hud(hud);
                mapper.translate(&touch(1, TouchPhase::Started, 20.0, 20.0), now, true, 2.0);
                let up = touch(1, TouchPhase::Ended, end, 20.0);
                let events = mapper.on_finger_up(&up, now, 2.0, true);
                assert_eq!(
                    events.into_iter().flatten().count(),
                    if click { 3 } else { 0 }
                );
            }
        }
    }

    #[test]
    fn minimap_drag_keeps_taps_and_does_not_depend_on_the_android_hud() {
        for hud in [false, true] {
            let mut mapper = TouchMouseMapper::new();
            mapper.set_touch_hud(hud);
            let now = Instant::now();
            let mut send = |phase, x| {
                mapper.translate(&touch(1, phase, x, 20.0), now, true, 1.0);
                (
                    mapper.minimap_drag(true, true),
                    mapper.minimap_drag(true, false),
                    mapper.minimap_drag(false, true),
                )
            };
            assert_eq!(send(TouchPhase::Started, 20.0), (false, false, false));
            assert_eq!(send(TouchPhase::Ended, 20.0), (false, false, false));
            send(TouchPhase::Started, 20.0);
            assert_eq!(send(TouchPhase::Moved, 65.0), (true, hud, false));
            assert_eq!(send(TouchPhase::Ended, 65.0), (false, false, false));
        }
    }

    #[test]
    fn finger_tracking_and_drag_queries_follow_the_gesture_lifecycle() {
        let mut mapper = TouchMouseMapper::new();
        let now = Instant::now();
        assert_eq!(mapper.tracked_count(), 0);
        assert!(!mapper.tracks_finger(1));
        assert!(!mapper.drag_active());

        let _ = mapper.translate(&touch(1, TouchPhase::Started, 40.0, 40.0), now, true, 1.0);
        assert_eq!(mapper.tracked_count(), 1);
        assert!(mapper.tracks_finger(1));
        assert!(!mapper.drag_active());

        // Passing the drag threshold activates drag while keeping finger 1 tracked.
        let _ = mapper.translate(
            &touch(1, TouchPhase::Moved, 40.0 + STEP, 40.0),
            now,
            true,
            1.0,
        );
        assert_eq!(mapper.tracked_count(), 1);
        assert!(mapper.tracks_finger(1));
        assert!(mapper.drag_active());

        // A second finger transitions to pan (no longer a single-finger drag)
        // while keeping both fingers tracked.
        let _ = mapper.translate(&touch(2, TouchPhase::Started, 200.0, 200.0), now, true, 1.0);
        assert_eq!(mapper.tracked_count(), 2);
        assert!(mapper.tracks_finger(1));
        assert!(mapper.tracks_finger(2));
        assert!(!mapper.drag_active());

        // Lifting finger 1 removes only finger 1.
        let _ = mapper.translate(
            &touch(1, TouchPhase::Ended, 40.0 + STEP, 40.0),
            now,
            true,
            1.0,
        );
        assert_eq!(mapper.tracked_count(), 1);
        assert!(!mapper.tracks_finger(1));
        assert!(mapper.tracks_finger(2));
    }

    // --- reset and the edge-scroll gate ----------------------------------
}
