//! Android gestures for the classic sidebar. Translate through the live
//! match geometry. The window handler owns delivery of the resulting events.

use super::{
    ElementState, GameScreen, Instant, MatchState, MouseButton, PlatformState, RendererState,
    RetailOptionsProfile, WindowEvent,
};
use crate::app::input::{
    camera, chrome_input, dispatch, messages, sidebar_eva,
    touch::{
        TouchSynthetics,
        classic::{Action, Context, Hit, cancel_if_blocked},
    },
};
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::ui::sidebar::cameo_order::CameoId;
use winit::dpi::PhysicalPosition;
use winit::event::{Touch, TouchPhase};

type Point = PhysicalPosition<f64>;

/// Recheck on redraw too. A remote pause can interrupt a stationary hold.
pub(super) fn route(game: &mut MatchState, battlefield: bool) -> bool {
    let enabled = battlefield
        && !game.menus.is_open()
        && !game.paused()
        && !game.is_input_locked()
        && !game.cheat_panel().is_open()
        && !crate::app::input::layout_edit::active(&game.match_presentation)
        && game.input.touch_mapper().tracked_count() == 0;
    if cancel_if_blocked(&mut game.input, enabled) {
        chrome_input::cancel(&mut game.match_presentation);
    }
    enabled
}

pub(super) struct Surface<'a> {
    pub platform: &'a PlatformState,
    pub renderer: &'a RendererState,
    pub settings: &'a RetailOptionsProfile,
}

/// A ready icon must be pressed through the regular sidebar before the
/// map can receive its preview. Re-enter with that pending placement only
/// after the window handler has delivered the first batch.
pub(super) enum Delivery {
    Chat,
    Mouse {
        events: TouchSynthetics,
        fire: bool,
        placement: Option<(Point, bool)>,
    },
}

impl Surface<'_> {
    /// Window pixels, inclusive. Keep projected previews inside the field.
    fn field_bounds(&self, game: &MatchState) -> [f64; 4] {
        let (x, y, w, h) = camera::tactical_viewport_px(
            self.platform,
            self.renderer,
            &GameScreen::InGame,
            game.match_presentation.sidebar_layout_spec(),
            self.settings,
        );
        let (left, top, scale) = self
            .renderer
            .tactical_zoom(&GameScreen::InGame)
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

    fn hit(&self, game: &MatchState, p: Point) -> Hit {
        let presentation = &game.match_presentation;
        let window = (p.x as f32, p.y as f32);
        let (x, y) = if let Some(z) = self.renderer.tactical_zoom(&GameScreen::InGame) {
            // window_to_source clamps the black bars onto the outermost
            // control or map cell. Reject them before that conversion.
            let (w, h) = z.frame_size();
            if !camera::viewport_contains((z.origin.0, z.origin.1, w, h), window) {
                return Hit::Outside;
            }
            z.window_to_source(window.0, window.1)
        } else {
            window
        };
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
                let Some(id) = game
                    .sim_runtime
                    .runtime()
                    .and_then(|rt| rt.simulation.interner().get(&item.type_id))
                else {
                    return Hit::Outside;
                };
                return Hit::Cameo {
                    slot,
                    product: if item.is_superweapon {
                        CameoId::SuperWeapon(id)
                    } else {
                        CameoId::Object(item.queue_category.build_type(id))
                    },
                    ready_building: !item.is_superweapon
                        && item.is_ready
                        && sidebar_eva::is_structure_strip(item.queue_category),
                };
            }
        }
        let [left, top, right, bottom] = self.field_bounds(game);
        if (left..=right).contains(&p.x)
            && (top..=bottom).contains(&p.y)
            && !chrome_input::control_at(presentation, x, y)
        {
            Hit::Battlefield
        } else {
            Hit::Control
        }
    }

    /// Check the projected position too, in case a floating control covers it.
    fn map_target(&self, game: &mut MatchState, raw: Point, now: Instant) -> Option<Point> {
        let bounds = self.field_bounds(game);
        let p = game.input.touch_mapper_mut().classic.target_point(
            raw,
            self.settings.placement_offset(),
            self.platform.window.scale_factor().max(1.0),
            bounds,
            now,
        );
        (self.hit(game, p) == Hit::Battlefield).then_some(p)
    }

    pub(super) fn poll_aim(&self, game: &mut MatchState) -> Option<WindowEvent> {
        let now = Instant::now();
        let (device_id, raw) = game.input.touch_mapper_mut().classic.poll(now)?;
        if self.hit(game, raw) != Hit::Battlefield {
            return None;
        }
        Some(WindowEvent::CursorMoved {
            device_id,
            position: self.map_target(game, raw, now)?,
        })
    }

    fn step(&self, game: &mut MatchState, touch: &Touch, now: Instant) -> Action {
        let target = self.hit(game, touch.location);
        // Only a fresh press can use the chat shortcut. The lane also
        // covers empty rows where ordinary map actions must still work.
        let message_lane = touch.phase == TouchPhase::Started
            && target == Hit::Battlefield
            && !game.input.touch_mapper().classic.active()
            && messages::lane_contains_window_px(
                self.renderer,
                &GameScreen::InGame,
                &game.messages,
                touch.location.x as i32,
                touch.location.y as i32,
            );
        if message_lane && game.messages.editing() {
            return Action::Chat;
        }
        let ctx = Context {
            hit: target,
            message_lane,
            placing: game.input.armed_building_type().is_some(),
            can_fire: target == Hit::Battlefield
                && matches!(touch.phase, TouchPhase::Started | TouchPhase::Ended)
                && can_fire(game),
            zoom: self.settings.pinch_zoom(),
            density: self.platform.window.scale_factor().max(1.0),
        };
        game.input.set_cursor_from_touch(true);
        self.platform.window.request_redraw();
        let action = game.input.touch_mapper_mut().classic.step(touch, now, ctx);
        action.recheck(|point| self.hit(game, point))
    }

    pub(super) fn translate(
        &self,
        game: &mut MatchState,
        touch: &Touch,
        now: Instant,
        placement: Option<(Point, bool)>,
    ) -> Delivery {
        let action = match placement {
            Some((point, release)) => Action::Place {
                icon: None,
                point,
                release,
            },
            None => self.step(game, touch, now),
        };
        let mut placement = None;
        let cursor = |position| {
            Some(WindowEvent::CursorMoved {
                device_id: touch.device_id,
                position,
            })
        };
        let left = |state| {
            Some(WindowEvent::MouseInput {
                device_id: touch.device_id,
                button: MouseButton::Left,
                state,
            })
        };
        let events = match action {
            Action::Cursor(p) => [cursor(p), None, None],
            Action::Click(p) => click(touch, p, MouseButton::Left),
            Action::Right(p, _) => click(touch, p, MouseButton::Right),
            Action::BeginDrag(origin, at) => {
                [cursor(origin), left(ElementState::Pressed), cursor(at)]
            }
            Action::EndDrag(at) => [cursor(at), left(ElementState::Released), None],
            Action::Place {
                icon: Some((icon, _)),
                point,
                release,
            } => {
                placement = Some((point, release));
                click(touch, icon, MouseButton::Left)
            }
            Action::Place { .. } if game.input.armed_building_type().is_none() => {
                Default::default()
            }
            Action::Aim { point, release } | Action::Place { point, release, .. } => {
                match self.map_target(game, point, now) {
                    Some(p) if release => click(touch, p, MouseButton::Left),
                    Some(p) => [cursor(p), None, None],
                    None => Default::default(),
                }
            }
            Action::Camera(pinch) => {
                let (input, world) = game.camera_mut();
                camera::apply_touch_pinch(
                    self.platform,
                    self.renderer,
                    &GameScreen::InGame,
                    input,
                    world,
                    self.settings,
                    false,
                    pinch,
                );
                Default::default()
            }
            Action::CancelDrag => {
                // Keep the remaining contacts for a possible two-finger pan.
                game.input.cancel_minimap_press();
                game.input.selection_state_mut().cancel_drag();
                game.input.formation_line_mut().cancel();
                game.input.tactical_mouse_mut().reset_on_focus_loss();
                chrome_input::cancel(&mut game.match_presentation);
                Default::default()
            }
            Action::CancelPlacement => {
                game.input.cancel_building_placement();
                Default::default()
            }
            Action::Chat => return Delivery::Chat,
            Action::None => Default::default(),
        };
        Delivery::Mouse {
            events,
            fire: matches!(action, Action::Aim { release: true, .. }),
            placement,
        }
    }
}

fn click(touch: &Touch, point: Point, button: MouseButton) -> TouchSynthetics {
    let edge = |state| {
        Some(WindowEvent::MouseInput {
            device_id: touch.device_id,
            button,
            state,
        })
    };
    [
        Some(WindowEvent::CursorMoved {
            device_id: touch.device_id,
            position: point,
        }),
        edge(ElementState::Pressed),
        edge(ElementState::Released),
    ]
}

fn can_fire(game: &MatchState) -> bool {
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
