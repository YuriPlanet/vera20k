//! Stylus and eraser events forwarded by VeraActivity.
//!
//! The platform-side vendor quirks are normalised by `StylusInput.kt`; this
//! module only decides what a normalised pen gesture means in the game.

use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, ElementState, MouseButton, TouchPhase, WindowEvent};

use super::android_mouse::{
    BUTTON_PRESS, BUTTON_RELEASE, CANCEL, DOWN, Device, HOVER_ENTER, HOVER_EXIT, HOVER_MOVE, MOVE,
    POINTER_DOWN, POINTER_UP, PointerEvent, UP, push, push_button_edges,
};

pub(super) const STYLUS_HOLD: i32 = 100;
pub(super) const TOOL_STYLUS: i32 = 2;
#[cfg(all(test, tests_app_input_a_c))]
pub(super) const TOOL_MOUSE: i32 = 3;
pub(super) const TOOL_ERASER: i32 = 4;
pub(super) const BUTTON_STYLUS_PRIMARY: i32 = 32;
pub(super) const BUTTON_STYLUS_SECONDARY: i32 = 64;
/// The pen pressure (0..1) at which a stylus contact becomes a selection drag.
pub(super) const STYLUS_BOX_PRESSURE: f32 = 0.25;
/// A stylus contact that moved less than this on release is a tap, not a drag.
pub(super) const STYLUS_TAP_SLOP: f32 = 8.0;
/// A pressed stylus must move this far before it becomes a selection drag; a
/// tap at the down point must not become a move order for the selected units.
pub(super) const STYLUS_DRAG_SLOP: f32 = 4.0;
/// A side-button pan sample older than this starts a new gesture.
pub(super) const STYLUS_PAN_SAMPLE_MS: i64 = 250;

#[derive(Default)]
pub(super) struct StylusState {
    pub(super) contact: bool,
    pub(super) heavy: bool,
    pub(super) side: bool,
    pub(super) pan: Option<(i64, f32, f32)>,
    pub(super) tap: Option<(i64, f32, f32)>,
    pub(super) pending: Option<(i64, f32, f32)>,
    pub(super) pan_only: bool,
}

/// The OPPO/OnePlus Pencil double-click broadcast, delivered as a side-button
/// pulse so the next stylus contact pans the map.
pub fn pencil_assist(event_time: i64) -> bool {
    push(PointerEvent {
        action: super::android_mouse::SCROLL,
        vscroll: -1.0,
        event_time,
        pencil: true,
        ..Default::default()
    })
}

/// A heavy stylus press held still for the touch mapper's 400 ms long press:
/// a right click, which unselects with the default right-click setting.
pub fn pencil_hold(x: f32, y: f32, event_time: i64) -> bool {
    push(hold_event(x, y, event_time))
}

/// The event [`pencil_hold`] queues. The activity's hold timer
/// (`StylusInput.kt`) knows no device, so it carries none, and
/// `PointerTracker::translate` gives it to the stylus that is down.
fn hold_event(x: f32, y: f32, event_time: i64) -> PointerEvent {
    PointerEvent {
        action: STYLUS_HOLD,
        x,
        y,
        event_time,
        tool: TOOL_STYLUS,
        pencil: true,
        ..Default::default()
    }
}

/// A held stylus press: end the drag, letting go of its left button, and
/// right-click, which clears the selection under the default right-click
/// setting.
pub(super) fn translate_stylus_hold(
    device: &mut Device,
    event: PointerEvent,
    out: &mut Vec<WindowEvent>,
) {
    let id = DeviceId::dummy();
    if device.stylus.heavy {
        let held = device.held & !1;
        push_button_edges(id, held, device.held, out);
        device.held = held;
    }
    device.stylus.heavy = false;
    device.stylus.tap = None;
    device.stylus.pending = None;
    device.stylus.pan_only = false;
    out.push(WindowEvent::CursorMoved {
        device_id: id,
        position: PhysicalPosition::new(f64::from(event.x), f64::from(event.y)),
    });
    out.push(WindowEvent::MouseInput {
        device_id: id,
        state: ElementState::Pressed,
        button: MouseButton::Right,
    });
    out.push(WindowEvent::MouseInput {
        device_id: id,
        state: ElementState::Released,
        button: MouseButton::Right,
    });
}

/// A stylus or eraser: pressure starts a selection drag in a match, the
/// side button pans the map like two fingers, and menus take it as a mouse.
pub(super) fn translate_stylus(
    device: &mut Device,
    event: PointerEvent,
    in_game: bool,
    out: &mut Vec<WindowEvent>,
    assist: bool,
) {
    let id = DeviceId::dummy();
    let cursor = |out: &mut Vec<WindowEvent>| {
        out.push(WindowEvent::CursorMoved {
            device_id: id,
            position: PhysicalPosition::new(f64::from(event.x), f64::from(event.y)),
        });
    };
    let mut held = device.held;
    let side_bits = BUTTON_STYLUS_PRIMARY | BUTTON_STYLUS_SECONDARY;
    let side_now = event.buttons & side_bits != 0 || event.action_button & side_bits != 0;
    let side = device.stylus.side || assist;
    if assist {
        device.stylus.pan_only = true;
    }

    if matches!(event.action, DOWN | POINTER_DOWN) {
        device.stylus.contact = true;
        device.stylus.pan_only = false;
    }
    if matches!(event.action, UP | POINTER_UP | CANCEL | HOVER_EXIT) {
        device.stylus.contact = false;
    }
    match event.action {
        BUTTON_RELEASE if event.action_button & side_bits != 0 => device.stylus.side = false,
        UP | POINTER_UP | CANCEL | HOVER_EXIT => device.stylus.side = false,
        _ if side_now => {
            device.stylus.side = true;
            device.stylus.pan_only = true;
        }
        _ => {}
    }

    if !in_game {
        match event.action {
            DOWN | POINTER_DOWN | BUTTON_PRESS if !side_now => held |= 1,
            UP | POINTER_UP | BUTTON_RELEASE | CANCEL => held &= !1,
            _ => {}
        }
        if !matches!(event.action, CANCEL | HOVER_EXIT) {
            cursor(out);
        }
        push_button_edges(id, held, device.held, out);
        device.held = held;
        return;
    }

    if side {
        if device.stylus.heavy {
            held &= !1;
            device.stylus.heavy = false;
        }
        device.stylus.tap = None;
        device.stylus.pending = None;
        if device.stylus.contact {
            match event.action {
                DOWN | MOVE | POINTER_DOWN => {
                    if let Some((time, x, y)) = device.stylus.pan {
                        let dt = event.event_time.saturating_sub(time);
                        let (dx, dy) = (event.x - x, event.y - y);
                        if (0..=STYLUS_PAN_SAMPLE_MS).contains(&dt) && (dx != 0.0 || dy != 0.0) {
                            out.push(WindowEvent::PanGesture {
                                device_id: id,
                                delta: PhysicalPosition::new(dx, dy),
                                phase: TouchPhase::Moved,
                            });
                        }
                    }
                    device.stylus.pan = Some((event.event_time, event.x, event.y));
                }
                _ => device.stylus.pan = None,
            }
        } else {
            device.stylus.pan = None;
            if matches!(event.action, HOVER_ENTER | HOVER_MOVE) {
                cursor(out);
            }
        }
        if matches!(event.action, UP | POINTER_UP | CANCEL) {
            device.stylus.pan_only = false;
        }
        push_button_edges(id, held, device.held, out);
        device.held = held;
        return;
    }

    device.stylus.pan = None;
    if device.stylus.pan_only {
        if !matches!(event.action, CANCEL | HOVER_EXIT) {
            cursor(out);
        }
        if matches!(event.action, UP | POINTER_UP | CANCEL) {
            device.stylus.pan_only = false;
        }
        push_button_edges(id, held, device.held, out);
        device.held = held;
        return;
    }

    match event.action {
        DOWN | POINTER_DOWN => {
            cursor(out);
            if event.pressure >= STYLUS_BOX_PRESSURE {
                device.stylus.heavy = false;
                device.stylus.tap = None;
                device.stylus.pending = Some((event.event_time, event.x, event.y));
            } else {
                device.stylus.heavy = false;
                device.stylus.tap = Some((event.event_time, event.x, event.y));
            }
        }
        MOVE => {
            cursor(out);
            if event.pressure >= STYLUS_BOX_PRESSURE {
                // The tip's first contact sample can be lighter than the
                // threshold: a Wacom Intuos Pro over USB OTG reports 0.02–0.2
                // on ACTION_DOWN and only passes 0.25 on the following MOVEs, so
                // the anchor is the point the contact started from, whichever
                // field recorded it (a heavy down keeps `pending`, a light one
                // keeps `tap` for the release click).
                if let Some((_, x, y)) = device.stylus.pending.or(device.stylus.tap) {
                    let dx = event.x - x;
                    let dy = event.y - y;
                    if dx * dx + dy * dy > STYLUS_DRAG_SLOP * STYLUS_DRAG_SLOP {
                        held |= 1;
                        device.stylus.heavy = true;
                        device.stylus.pending = None;
                        device.stylus.tap = None;
                    }
                }
            } else if device.stylus.heavy {
                held &= !1;
                device.stylus.heavy = false;
            }
        }
        UP | POINTER_UP => {
            cursor(out);
            if device.stylus.heavy {
                held &= !1;
                device.stylus.heavy = false;
            } else if let Some((_, x, y)) = device
                .stylus
                .tap
                .take()
                .or_else(|| device.stylus.pending.take())
            {
                let dx = event.x - x;
                let dy = event.y - y;
                if dx * dx + dy * dy <= STYLUS_TAP_SLOP * STYLUS_TAP_SLOP {
                    out.push(WindowEvent::MouseInput {
                        device_id: id,
                        state: ElementState::Pressed,
                        button: MouseButton::Left,
                    });
                    out.push(WindowEvent::MouseInput {
                        device_id: id,
                        state: ElementState::Released,
                        button: MouseButton::Left,
                    });
                }
            }
            device.stylus.tap = None;
            device.stylus.pending = None;
            device.stylus.contact = false;
        }
        CANCEL | HOVER_EXIT => {
            held = 0;
            device.stylus.heavy = false;
            device.stylus.tap = None;
            device.stylus.pending = None;
            device.stylus.contact = false;
        }
        HOVER_ENTER | HOVER_MOVE => cursor(out),
        BUTTON_PRESS => {
            if event.action_button == 1 {
                held |= 1;
            }
        }
        BUTTON_RELEASE => {
            if event.action_button == 1 {
                held &= !1;
            }
        }
        _ => {}
    }
    push_button_edges(id, held, device.held, out);
    device.held = held;
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::app::input::android_mouse::{PointerEvent, PointerTracker, SCROLL};

    fn mouse_edges(out: &[WindowEvent]) -> Vec<ElementState> {
        out.iter()
            .filter_map(|event| match event {
                WindowEvent::MouseInput {
                    button: MouseButton::Left,
                    state,
                    ..
                } => Some(*state),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_light_stylus_tap_clicks_once_on_release() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                pressure: 0.1,
                ..base
            },
            true,
            &mut out,
        );
        assert!(mouse_edges(&out).is_empty(), "light contact does not press");
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 20,
                x: 42.0,
                ..base
            },
            true,
            &mut out,
        );
        assert_eq!(
            mouse_edges(&out),
            [ElementState::Pressed, ElementState::Released]
        );
    }

    #[test]
    fn a_heavy_stylus_contact_drags_a_selection_until_release() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 120.0,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 32,
                ..base
            },
            true,
            &mut out,
        );
        assert_eq!(
            mouse_edges(&out),
            [ElementState::Pressed, ElementState::Released]
        );
    }

    #[test]
    fn a_heavy_stylus_does_not_press_until_it_moves() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            true,
            &mut out,
        );
        assert!(
            mouse_edges(&out).is_empty(),
            "the down point issues no order"
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 8,
                x: 42.0,
                ..base
            },
            true,
            &mut out,
        );
        assert!(
            mouse_edges(&out).is_empty(),
            "a small wobble issues no order"
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 52.0,
                ..base
            },
            true,
            &mut out,
        );
        assert_eq!(mouse_edges(&out), [ElementState::Pressed]);
    }

    #[test]
    fn a_pencil_wheel_pulse_cancels_a_pending_stylus_press() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                tool: TOOL_MOUSE,
                action: SCROLL,
                vscroll: -1.0,
                pencil: true,
                ..Default::default()
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 60.0,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 24,
                x: 100.0,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 32,
                ..base
            },
            true,
            &mut out,
        );
        assert!(mouse_edges(&out).is_empty(), "the pan does not click");
        assert!(
            out.iter()
                .any(|event| matches!(event, WindowEvent::PanGesture { .. }))
        );
    }

    #[test]
    fn a_held_stylus_right_clicks_without_left_clicking() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: STYLUS_HOLD,
                event_time: 2000,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 2100,
                ..base
            },
            true,
            &mut out,
        );
        let right: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                WindowEvent::MouseInput {
                    button: MouseButton::Right,
                    state,
                    ..
                } => Some(*state),
                _ => None,
            })
            .collect();
        assert_eq!(right, [ElementState::Pressed, ElementState::Released]);
        assert!(mouse_edges(&out).is_empty(), "the hold is not a left click");
    }

    #[test]
    fn a_light_first_sample_still_drags_when_the_pressure_rises() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            ..Default::default()
        };
        // A Wacom pen's tip reports 0.02–0.2 on the first contact sample
        // (measured on an Intuos Pro M over USB OTG); the force arrives on the
        // following MOVEs.
        pointer.translate(
            PointerEvent {
                action: DOWN,
                pressure: 0.02,
                ..base
            },
            true,
            &mut out,
        );
        assert!(
            mouse_edges(&out).is_empty(),
            "the down point issues no order"
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 120.0,
                pressure: 0.45,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 32,
                x: 120.0,
                pressure: 0.1,
                ..base
            },
            true,
            &mut out,
        );
        assert_eq!(
            mouse_edges(&out),
            [ElementState::Pressed, ElementState::Released],
            "the drag presses once and releases once"
        );
    }

    #[test]
    fn a_light_stylus_drag_does_not_click() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.1,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 140.0,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 32,
                x: 140.0,
                ..base
            },
            true,
            &mut out,
        );
        assert!(mouse_edges(&out).is_empty());
    }

    #[test]
    fn the_stylus_side_button_pans_without_a_selection() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: BUTTON_PRESS,
                action_button: BUTTON_STYLUS_PRIMARY,
                buttons: BUTTON_STYLUS_PRIMARY,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: DOWN,
                buttons: BUTTON_STYLUS_PRIMARY,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: MOVE,
                event_time: 16,
                x: 70.0,
                buttons: BUTTON_STYLUS_PRIMARY,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: BUTTON_RELEASE,
                action_button: BUTTON_STYLUS_PRIMARY,
                ..base
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 32,
                ..base
            },
            true,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|event| matches!(event, WindowEvent::PanGesture { .. })),
            "the side button moves the map"
        );
        assert!(
            mouse_edges(&out).is_empty(),
            "the side button does not select"
        );
    }

    #[test]
    fn a_stylus_in_a_menu_clicks_regardless_of_pressure() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        let base = PointerEvent {
            tool: TOOL_STYLUS,
            x: 40.0,
            y: 60.0,
            pressure: 0.05,
            ..Default::default()
        };
        pointer.translate(
            PointerEvent {
                action: DOWN,
                ..base
            },
            false,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                action: UP,
                event_time: 20,
                ..base
            },
            false,
            &mut out,
        );
        assert_eq!(
            mouse_edges(&out),
            [ElementState::Pressed, ElementState::Released]
        );
    }

    #[test]
    fn a_pencil_wheel_pulse_turns_the_next_stylus_drag_into_a_pan() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        pointer.translate(
            PointerEvent {
                tool: TOOL_MOUSE,
                action: SCROLL,
                vscroll: -1.0,
                pencil: true,
                ..Default::default()
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                tool: TOOL_STYLUS,
                action: DOWN,
                x: 40.0,
                y: 60.0,
                pressure: 0.6,
                pencil: true,
                ..Default::default()
            },
            true,
            &mut out,
        );
        pointer.translate(
            PointerEvent {
                tool: TOOL_STYLUS,
                action: MOVE,
                event_time: 16,
                x: 100.0,
                y: 90.0,
                pressure: 0.6,
                pencil: true,
                ..Default::default()
            },
            true,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|event| matches!(event, WindowEvent::PanGesture { .. })),
            "the pencil wheel pulse starts a map pan"
        );
        assert!(mouse_edges(&out).is_empty(), "the pencil does not select");
    }

    /// A heavy pen contact on an input device of its own, as Android numbers
    /// it, rather than the device 0 a hold carries.
    fn pen(action: i32, event_time: i64, x: f32) -> PointerEvent {
        PointerEvent {
            device_id: 7,
            action,
            event_time,
            tool: TOOL_STYLUS,
            x,
            y: 60.0,
            pressure: 0.6,
            ..Default::default()
        }
    }

    /// The hold arrives without a device, as `pencil_hold` queues it; it still
    /// ends the press of the pen that is down, so the pen's release clicks
    /// nothing after the right click.
    #[test]
    fn a_hold_ends_the_press_of_the_pen_that_is_down() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        pointer.translate(pen(DOWN, 0, 40.0), true, &mut out);
        pointer.translate(hold_event(40.0, 60.0, 400), true, &mut out);
        pointer.translate(pen(UP, 500, 40.0), true, &mut out);
        assert!(out.iter().any(|event| matches!(
            event,
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            }
        )));
        assert!(mouse_edges(&out).is_empty(), "the release does not click");
    }

    /// A hold that ends a selection drag lets go of the drag's left button, so
    /// the next drag presses it again.
    #[test]
    fn a_hold_during_a_drag_lets_the_next_drag_press() {
        let mut pointer = PointerTracker::default();
        let mut out = Vec::new();
        pointer.translate(pen(DOWN, 0, 40.0), true, &mut out);
        pointer.translate(pen(MOVE, 100, 50.0), true, &mut out);
        pointer.translate(hold_event(50.0, 60.0, 400), true, &mut out);
        pointer.translate(pen(UP, 500, 50.0), true, &mut out);
        pointer.translate(pen(DOWN, 600, 40.0), true, &mut out);
        pointer.translate(pen(MOVE, 700, 80.0), true, &mut out);
        pointer.translate(pen(UP, 800, 80.0), true, &mut out);
        assert_eq!(
            mouse_edges(&out),
            [
                ElementState::Pressed,
                ElementState::Released,
                ElementState::Pressed,
                ElementState::Released
            ]
        );
    }
}
