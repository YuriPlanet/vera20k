//! Android opt-in mapping for a match using the original sidebar. Resolve
//! the two fingers independently through the live chrome, then reuse normal
//! input dispatch for selection, production and orders.
use super::{
    ActiveEventLoop, App, AppState, ApplicationHandler, ElementState, GameScreen, Instant,
    MouseButton, WindowEvent, WindowId,
};
use crate::app::input::{
    camera, chrome_input, dispatch, messages, sidebar_eva,
    touch::classic::{Action, Context, Hit, cancel_if_blocked},
};
use crate::app::presentation::sidebar_render::current_sidebar_view;
use winit::dpi::PhysicalPosition;
use winit::event::{Touch, TouchPhase};

type Point = PhysicalPosition<f64>;

/// Check on redraw as well as touch. A remote pause can take the map
/// away while both fingers are resting and the camera is still moving.
pub(super) fn route(state: &mut AppState, interactive: bool) -> bool {
    let enabled = interactive
        && *state.frontend.chrome.screen() == GameScreen::InGame
        && state.persistence.pending_load.is_none()
        && state.settings.classic_touch()
        && !crate::touch_hud::active()
        && !state.match_state.menus.is_open()
        && !state.match_state.paused()
        && !state.match_state.is_input_locked()
        && state.match_state.input.touch_mapper().tracked_count() == 0;
    if cancel_if_blocked(&mut state.match_state.input, enabled) {
        chrome_input::cancel(&mut state.match_state.match_presentation);
    }
    enabled
}

/// Window pixels, inclusive. Do not clamp a sidebar or letterbox touch
/// into a battlefield hit, even with a custom sidebar width or UI scale.
fn field_bounds(state: &AppState) -> [f64; 4] {
    let screen = state.frontend.chrome.screen();
    let (x, y, w, h) = camera::tactical_viewport_px(
        &state.platform,
        &state.renderer,
        screen,
        state.match_state.match_presentation.sidebar_layout_spec(),
        &state.settings,
    );
    let (left, top, scale) = state
        .renderer
        .tactical_zoom(screen)
        .map_or((0.0, 0.0, 1.0), |z| {
            (z.origin.0 as f64, z.origin.1 as f64, f64::from(z.scale()))
        });
    [
        left + f64::from(x) * scale,
        top + f64::from(y) * scale,
        left + f64::from(x + w) * scale - 1.0,
        top + f64::from(y + h) * scale - 1.0,
    ]
}

fn hit(state: &AppState, p: Point) -> Hit {
    let screen = state.frontend.chrome.screen();
    let presentation = &state.match_state.match_presentation;
    let window = (p.x as f32, p.y as f32);
    let (x, y) = state
        .renderer
        .tactical_zoom(screen)
        .map_or(window, |z| z.window_to_source(window.0, window.1));
    let (x, y) = (x as i32, y as i32);
    if let Some((gui, nodes)) = chrome_input::chrome(presentation)
        && let Some(node) = gui.chrome_hit(x, y)
    {
        if node == nodes.minimap {
            return Hit::Minimap;
        }
        if let Some(slot) = nodes.cameos.iter().position(|&id| id == node)
            && let Some(item) =
                current_sidebar_view(presentation).and_then(|view| view.items.get(slot))
        {
            return Hit::Cameo {
                slot,
                ready_building: !item.is_superweapon
                    && item.is_ready
                    && sidebar_eva::is_structure_strip(item.queue_category),
            };
        }
    }
    let [left, top, right, bottom] = field_bounds(state);
    if (left..=right).contains(&p.x)
        && (top..=bottom).contains(&p.y)
        && !chrome_input::control_at(presentation, x, y)
    {
        Hit::Battlefield
    } else {
        Hit::Control
    }
}

/// Only the projected position can be sent to the tactical mouse. In
/// particular, don't accidentally click a button floating over the map.
fn map_target(state: &mut AppState, raw: Point, now: Instant) -> Option<Point> {
    let bounds = field_bounds(state);
    let p = state
        .match_state
        .input
        .touch_mapper_mut()
        .classic
        .target_point(
            raw,
            state.settings.placement_offset(),
            state.platform.window.scale_factor().max(1.0),
            bounds,
            now,
        );
    (hit(state, p) == Hit::Battlefield).then_some(p)
}

pub(super) fn poll_aim(state: &mut AppState) -> Option<WindowEvent> {
    let now = Instant::now();
    let (device_id, raw) = state
        .match_state
        .input
        .touch_mapper_mut()
        .classic
        .poll(now)?;
    if hit(state, raw) != Hit::Battlefield {
        return None;
    }
    Some(WindowEvent::CursorMoved {
        device_id,
        position: map_target(state, raw, now)?,
    })
}

fn can_fire(state: &AppState) -> bool {
    let game = &state.match_state;
    let gadgets = game.match_presentation.sidebar().gadgets();
    if game.messages.editing()
        || game.input.targeting_mode().is_some()
        || game.input.queued_order_mode() != crate::app::types::OrderMode::Move
        || game.input.skirmish_spawn().is_some()
        || game.input.ferry().armed()
        || game.input.guard_zone().armed()
        || crate::app::input::beacon::mode_active(gadgets)
        || gadgets.repair_mode_on
        || gadgets.sell_mode_on
        || gadgets.power_mode_on
        || game.is_watching()
        || game.match_diagnostics.is_replay_playback()
    {
        return false;
    }
    let Some(rt) = game.sim_runtime.runtime() else {
        return false;
    };
    let rules = &rt.resources.rules;
    let control = rt.simulation.control_projection();
    dispatch::selected_in_order(&game.input, &game.sim_runtime, Some(rules))
        .into_iter()
        .any(|id| {
            rt.simulation
                .local_techno_controllable_with(&control, id, rules)
        })
}

pub(super) fn handle(app: &mut App, event_loop: &ActiveEventLoop, id: WindowId, touch: &Touch) {
    let Some(state) = app.state.as_mut() else {
        return;
    };
    let target = hit(state, touch.location);
    let density = state.platform.window.scale_factor().max(1.0);
    // The message lane reserves space for every possible row even when empty.
    // Only a fresh press can use its chat shortcut. The map remains underneath.
    let message_lane = touch.phase == TouchPhase::Started
        && target == Hit::Battlefield
        && !state.match_state.input.touch_mapper().classic.active()
        && messages::lane_contains_window_px(
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.messages,
            touch.location.x as i32,
            touch.location.y as i32,
        );
    if message_lane
        && state.match_state.messages.editing()
        && crate::app::input_driver::chat_send_touch(state)
    {
        return;
    }
    let ctx = Context {
        hit: target,
        message_lane,
        placing: state.match_state.input.armed_building_type().is_some(),
        can_fire: target == Hit::Battlefield
            && matches!(touch.phase, TouchPhase::Started | TouchPhase::Ended)
            && can_fire(state),
        zoom: state.settings.pinch_zoom(),
        density,
    };
    let input = &mut state.match_state.input;
    input.set_cursor_from_touch(true);
    let now = Instant::now();
    let action = input.touch_mapper_mut().classic.step(touch, now, ctx);
    state.platform.window.request_redraw();
    let cursor = |position| WindowEvent::CursorMoved {
        device_id: touch.device_id,
        position,
    };
    let button = |button, state| WindowEvent::MouseInput {
        device_id: touch.device_id,
        button,
        state,
    };
    let click = |app: &mut App, point, which| {
        app.window_event(event_loop, id, cursor(point));
        app.window_event(event_loop, id, button(which, ElementState::Pressed));
        app.window_event(event_loop, id, button(which, ElementState::Released));
    };
    app.dispatching_touch = true;
    match action {
        Action::None => {}
        Action::Cursor(p) => app.window_event(event_loop, id, cursor(p)),
        Action::Click(p) => click(app, p, MouseButton::Left),
        Action::Right(p) => click(app, p, MouseButton::Right),
        Action::Chat => {
            crate::app::input_driver::chat_open_touch_edit(state);
        }
        Action::Aim { point, release } => {
            if let Some(p) = map_target(state, point, now) {
                if release {
                    // Scope Ctrl to the click, including on a refused order.
                    state.match_state.input.set_touch_force_fire(true);
                    click(app, p, MouseButton::Left);
                    if let Some(state) = app.state.as_mut() {
                        state.match_state.input.set_touch_force_fire(false);
                    }
                } else {
                    app.window_event(event_loop, id, cursor(p));
                }
            }
        }
        Action::BeginDrag(origin, at) => {
            app.window_event(event_loop, id, cursor(origin));
            app.window_event(
                event_loop,
                id,
                button(MouseButton::Left, ElementState::Pressed),
            );
            app.window_event(event_loop, id, cursor(at));
        }
        Action::EndDrag(at) => {
            app.window_event(event_loop, id, cursor(at));
            app.window_event(
                event_loop,
                id,
                button(MouseButton::Left, ElementState::Released),
            );
        }
        Action::CancelDrag => {
            input.cancel_minimap_press();
            input.selection_state_mut().cancel_drag();
            input.formation_line_mut().cancel();
            input.tactical_mouse_mut().reset_on_focus_loss();
            chrome_input::cancel(&mut state.match_state.match_presentation);
        }
        Action::CancelPlacement => {
            input.cancel_building_placement();
        }
        Action::Place {
            icon,
            point,
            release,
        } => {
            // Arm only upon leaving a ready icon for the map, never on the
            // first contact: a second finger can still mean a queue action.
            if let Some(icon) = icon {
                click(app, icon, MouseButton::Left);
            }
            if let Some(state) = app.state.as_mut()
                && state.match_state.input.armed_building_type().is_some()
                && let Some(p) = map_target(state, point, now)
            {
                if release {
                    click(app, p, MouseButton::Left);
                } else {
                    app.window_event(event_loop, id, cursor(p));
                }
            }
        }
        Action::Camera(pinch) => {
            let (input, world) = state.match_state.camera_mut();
            camera::apply_touch_pinch(
                &state.platform,
                &state.renderer,
                &GameScreen::InGame,
                input,
                world,
                &state.settings,
                false,
                pinch,
            );
        }
    }
    app.dispatching_touch = false;
}
