//! Hardware mouse and touchpad events forwarded by VeraActivity. winit's
//! Android backend routes touch contacts and drops mouse hover and wheel events.

use std::collections::HashMap;
use std::sync::Mutex;
use winit::dpi::PhysicalPosition;
use winit::event::{
    DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
};

use super::android_stylus::{
    STYLUS_HOLD, TOOL_ERASER, TOOL_STYLUS, translate_stylus, translate_stylus_hold,
};

pub(super) const DOWN: i32 = 0;
pub(super) const UP: i32 = 1;
pub(super) const MOVE: i32 = 2;
pub(super) const CANCEL: i32 = 3;
pub(super) const POINTER_DOWN: i32 = 5;
pub(super) const POINTER_UP: i32 = 6;
pub(super) const HOVER_MOVE: i32 = 7;
pub(super) const SCROLL: i32 = 8;
pub(super) const HOVER_ENTER: i32 = 9;
pub(super) const HOVER_EXIT: i32 = 10;
pub(super) const BUTTON_PRESS: i32 = 11;
pub(super) const BUTTON_RELEASE: i32 = 12;
pub(super) const TOOL_FINGER: i32 = 1;
pub(super) const BUTTONS: [(i32, MouseButton); 5] = [
    (1, MouseButton::Left),
    (2, MouseButton::Right),
    (4, MouseButton::Middle),
    (8, MouseButton::Back),
    (16, MouseButton::Forward),
];

/// One MotionEvent from Android's UI thread. Coordinates are window pixels
/// and event_time is Android's monotonic uptime in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerEvent {
    pub device_id: i32,
    pub event_time: i64,
    pub action: i32,
    pub action_button: i32,
    pub buttons: i32,
    pub x: f32,
    pub y: f32,
    pub vscroll: f32,
    pub hscroll: f32,
    pub scroll: f32,
    pub tool: i32,
    pub pressure: f32,
    pub tilt: f32,
    pub orientation: f32,
    /// True for the OnePlus Pencil's own mouse device; its side button is a
    /// wheel pulse rather than `BUTTON_STYLUS_PRIMARY`.
    pub pencil: bool,
}

static QUEUE: Mutex<Vec<PointerEvent>> = Mutex::new(Vec::new());

/// Queue an event. The UI thread wakes winit when the queue becomes nonempty.
pub fn push(event: PointerEvent) -> bool {
    let Ok(mut queue) = QUEUE.lock() else {
        return false;
    };
    let wake = queue.is_empty();
    if event.action == HOVER_MOVE
        && let Some(last) = queue.last_mut()
        && last.action == HOVER_MOVE
        && last.device_id == event.device_id
    {
        *last = event;
    } else {
        queue.push(event);
    }
    wake
}

pub(crate) fn take() -> Vec<PointerEvent> {
    QUEUE
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Device {
    pub(super) held: i32,
    scroll_sample: Option<(i64, f32, f32)>,
    pub(super) stylus: super::android_stylus::StylusState,
}

/// Button transitions and zero-axis touchpad samples belong to each device.
#[derive(Default)]
pub(crate) struct PointerTracker {
    devices: HashMap<i32, Device>,
    /// A pencil side-button pulse turns the next stylus contact into a map pan.
    pen_pan_until: Option<i64>,
}

impl PointerTracker {
    pub(crate) fn translate(
        &mut self,
        event: PointerEvent,
        in_game: bool,
        out: &mut Vec<WindowEvent>,
    ) {
        // The activity's hold timer (`StylusInput.kt`) knows no device, so a
        // hold belongs to the stylus that is down; with none down it is stale.
        if event.action == STYLUS_HOLD && matches!(event.tool, TOOL_STYLUS | TOOL_ERASER) {
            let assist = self
                .pen_pan_until
                .is_some_and(|until| event.event_time <= until);
            let Some(device) = self
                .devices
                .values_mut()
                .find(|device| device.stylus.contact)
            else {
                return;
            };
            if in_game && !assist && !device.stylus.pan_only && !device.stylus.side {
                translate_stylus_hold(device, event, out);
            } else {
                device.stylus.pending = None;
                device.stylus.tap = None;
            }
            return;
        }
        let device = self.devices.entry(event.device_id).or_default();
        let id = DeviceId::dummy();
        if event.pencil && event.action == SCROLL && in_game {
            self.pen_pan_until = Some(event.event_time.saturating_add(3000));
            return;
        }
        let cursor = || WindowEvent::CursorMoved {
            device_id: id,
            position: PhysicalPosition::new(f64::from(event.x), f64::from(event.y)),
        };
        if matches!(event.tool, TOOL_STYLUS | TOOL_ERASER) {
            let assist = self
                .pen_pan_until
                .is_some_and(|until| event.event_time <= until);
            translate_stylus(device, event, in_game, out, assist);
            if matches!(event.action, UP | POINTER_UP | CANCEL) {
                self.pen_pan_until = None;
            }
            return;
        }
        let mut held = device.held;
        match event.action {
            SCROLL => {
                // Physical wheels report axes. A touchpad with no axes can
                // instead report successive gesture positions in window pixels.
                let vertical = if event.vscroll == 0.0 {
                    event.scroll
                } else {
                    event.vscroll
                };
                let delta = if vertical != 0.0 || event.hscroll != 0.0 {
                    device.scroll_sample = None;
                    MouseScrollDelta::LineDelta(event.hscroll, vertical)
                } else if event.tool == TOOL_FINGER {
                    let previous =
                        device
                            .scroll_sample
                            .replace((event.event_time, event.x, event.y));
                    let Some((time, x, y)) = previous else { return };
                    if !(0..=250).contains(&(event.event_time.saturating_sub(time))) {
                        return;
                    }
                    let (dx, dy) = (event.x - x, event.y - y);
                    if dx == 0.0 && dy == 0.0 {
                        return;
                    }
                    if in_game {
                        out.push(WindowEvent::PanGesture {
                            device_id: id,
                            delta: PhysicalPosition::new(dx, dy),
                            phase: TouchPhase::Moved,
                        });
                        return;
                    }
                    MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                        f64::from(dx),
                        f64::from(dy),
                    ))
                } else {
                    return;
                };
                out.push(cursor());
                out.push(WindowEvent::MouseWheel {
                    device_id: id,
                    delta,
                    phase: TouchPhase::Moved,
                });
            }
            HOVER_ENTER | HOVER_MOVE | MOVE | DOWN | POINTER_DOWN | POINTER_UP | UP
            | BUTTON_PRESS | BUTTON_RELEASE => {
                // Duplicate DOWN/BUTTON_PRESS and BUTTON_RELEASE/UP reports
                // deliver each transition once. Android reports all held bits
                // on ordinary mouse events; some finger-tool touchpads send
                // their primary press without a bit.
                let bit = if event.tool == TOOL_FINGER && event.action_button == 0 {
                    1
                } else {
                    event.action_button
                };
                match event.action {
                    BUTTON_PRESS => held |= bit,
                    BUTTON_RELEASE => held &= !bit,
                    UP => held = 0,
                    DOWN if event.tool == TOOL_FINGER && event.buttons == 0 => held |= 1,
                    HOVER_MOVE | HOVER_ENTER => {}
                    MOVE | POINTER_DOWN | POINTER_UP
                        if event.tool == TOOL_FINGER && event.buttons == 0 => {}
                    _ => held = event.buttons,
                }
                if matches!(event.action, DOWN | BUTTON_PRESS | HOVER_ENTER) {
                    device.scroll_sample = None;
                }
                out.push(cursor());
            }
            CANCEL | HOVER_EXIT => {
                held = 0;
                device.scroll_sample = None;
            }
            _ => return,
        }
        push_button_edges(id, held, device.held, out);
        device.held = held;
        if held == 0 && device.scroll_sample.is_none() {
            self.devices.remove(&event.device_id);
        }
    }
}

pub(super) fn push_button_edges(
    id: DeviceId,
    held: i32,
    previous: i32,
    out: &mut Vec<WindowEvent>,
) {
    for (bit, button) in BUTTONS {
        if (held ^ previous) & bit != 0 {
            let state = if held & bit == 0 {
                ElementState::Released
            } else {
                ElementState::Pressed
            };
            out.push(WindowEvent::MouseInput {
                device_id: id,
                state,
                button,
            });
        }
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn duplicate_click_reports_deliver_one_press_and_one_release() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        for (action, action_button, buttons) in [
            (DOWN, 0, 1),
            (BUTTON_PRESS, 1, 1),
            (BUTTON_RELEASE, 1, 0),
            (UP, 0, 0),
        ] {
            pointer.translate(
                PointerEvent {
                    action,
                    action_button,
                    buttons,
                    ..Default::default()
                },
                true,
                &mut out,
            );
        }
        let edges: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                WindowEvent::MouseInput {
                    button: MouseButton::Left,
                    state,
                    ..
                } => Some(*state),
                _ => None,
            })
            .collect();
        assert_eq!(edges, [ElementState::Pressed, ElementState::Released]);
    }

    #[test]
    fn the_first_wheel_at_an_offset_position_scrolls_without_panning() {
        let mut out = Vec::new();
        PointerTracker::default().translate(
            PointerEvent {
                action: SCROLL,
                x: 900.0,
                y: 600.0,
                vscroll: -1.0,
                ..Default::default()
            },
            true,
            &mut out,
        );
        assert!(matches!(
            out.as_slice(),
            [
                WindowEvent::CursorMoved { .. },
                WindowEvent::MouseWheel {
                    delta: MouseScrollDelta::LineDelta(0.0, -1.0),
                    ..
                }
            ]
        ));
    }

    #[test]
    fn a_touchpad_without_scroll_axes_pans_only_between_gesture_samples() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let sample = PointerEvent {
            action: SCROLL,
            tool: TOOL_FINGER,
            x: 120.0,
            y: 90.0,
            ..Default::default()
        };
        pointer.translate(sample, true, &mut out);
        pointer.translate(
            PointerEvent {
                x: 126.0,
                y: 88.0,
                event_time: 12,
                ..sample
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                event_time: 900,
                ..sample
            },
            true,
            &mut out,
        );
        assert!(
            matches!(out.as_slice(), [WindowEvent::PanGesture { delta, .. }] if (delta.x, delta.y) == (6.0, -2.0))
        );
    }
}
