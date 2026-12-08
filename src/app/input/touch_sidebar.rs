//! Android's touch controls for the original sidebar, beside the touch
//! mapper's two-finger pan (`input::touch`):
//!
//! - One finger dragged up or down over the build strip scrolls it, a row
//!   for each cameo height the finger travels (the wheel's SidebarUp and
//!   SidebarDown, `SidebarClass::Scroll @ 0x006A6A00`).
//! - Swiped left from a cameo it opens that cameo's quantity menu: build 1,
//!   5 or 10, endlessly, hold or cancel (`input::cameo_menu`). A tap on a row
//!   chooses it; a tap anywhere else closes the menu. Swiped left from a
//!   finished building it takes the building out onto the map instead.
//! - Placing a building: a finger on the battlefield carries the building's
//!   outline with it, and lifting it there places the building; lifted over
//!   the sidebar it puts the building back (the right click's cancel).
//! - A finger on the radar always moves the view there, also with units
//!   selected, and drags it along; it never gives an order.
//!
//! `presentation::touch_sidebar_panels` draws the menu.
//!
//! A tap or a long press on a cameo stays the mouse's left or right click.
//! A second finger makes any finger taken here part of the touch mapper's
//! gesture. The Touch Controls HUD (`TouchHud.kt`) has its own controls, so
//! none of this runs while it is on.
//!
//! The touch handler reads what a finger lands on ([`Scene`]) and carries
//! out the [`Step`]s a touch returns.

// Linux test builds compile it without the Android touch handler.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, Touch, TouchPhase, WindowEvent};

use crate::app::input::cameo_menu::{self, CameoMenuAction};
use crate::app::input::state::MatchInputState;
use crate::sim::production::ProductionCategory;
use crate::util::time::{Duration, Instant};

/// The touch mapper's long press (`input::touch`): a cameo held this long
/// right-clicks.
const LONG_PRESS: Duration = Duration::from_millis(400);
/// Finger travel, in logical pixels, that makes a touch a drag or a swipe
/// (the touch mapper's threshold).
const DRAG_LOGICAL_PX: f64 = 15.0;

/// The finger the touch controls took, the open quantity menu, and where
/// its rows were drawn last frame.
#[derive(Default)]
pub(crate) struct TouchSidebar {
    menu: Option<CameoMenu>,
    finger: Option<Finger>,
    /// Fingers passed on to the touch mapper, which plays them.
    passed: Vec<u64>,
    /// Where the menu's rows were drawn last frame, in window pixels
    /// `x, y, w, h`.
    rows: Vec<(CameoMenuAction, [f32; 4])>,
}

/// The open quantity menu.
#[derive(Clone, Debug)]
pub(crate) struct CameoMenu {
    pub(crate) type_id: String,
    pub(crate) category: ProductionCategory,
    /// The cameo, in window pixels `x, y, w, h`.
    pub(crate) cameo: [f32; 4],
}

/// What a finger the touch controls took is doing.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// On a cameo of the build strip; `type_id` is `None` on a superweapon.
    Strip {
        type_id: Option<String>,
        /// The cameo in window pixels, and its type's strip, for its menu.
        cameo: [f32; 4],
        category: Option<ProductionCategory>,
        /// A finished building, which a swipe takes onto the map.
        ready_building: bool,
        scrolling: bool,
        /// Finger travel not yet turned into rows, in window pixels.
        travel: f64,
        row: f64,
    },
    /// On a row of the open menu, or beside it (`None`: closes it).
    Menu(Option<CameoMenuAction>),
    /// On the radar: the view follows the finger.
    Radar,
    /// Carrying the building being placed.
    Place,
    /// Swiped: the rest of the touch does nothing.
    Spent,
}

#[derive(Clone, Debug)]
struct Finger {
    id: u64,
    kind: Kind,
    origin: PhysicalPosition<f64>,
    last: PhysicalPosition<f64>,
    started: Instant,
}

impl TouchSidebar {
    /// The open quantity menu.
    pub(crate) fn menu(&self) -> Option<&CameoMenu> {
        self.menu.as_ref()
    }

    /// Where this frame drew the menu's rows a finger can choose, for the
    /// next touches.
    pub(crate) fn set_drawn(&mut self, rows: Vec<(CameoMenuAction, [f32; 4])>) {
        self.rows = rows;
    }

    /// Forget every finger and close the menu: a touch stream can end
    /// without an `Ended` when the window loses focus, and Android reuses the
    /// lost finger's id for the next touch.
    pub(crate) fn reset(&mut self) {
        self.finger = None;
        self.passed.clear();
        self.menu = None;
    }

    /// Nothing drawn: the menu closes.
    pub(crate) fn clear_drawn(&mut self) {
        self.menu = None;
        self.rows.clear();
    }

    fn row_at(&self, point: [f32; 2]) -> Option<CameoMenuAction> {
        self.rows
            .iter()
            .find(|(_, rect)| inside(*rect, point))
            .map(|(action, _)| *action)
    }
}

/// What the touch controls need to know of the client for one touch, read
/// by the touch handler.
pub(crate) struct Scene {
    /// The controls play: a match on the original sidebar, the Touch
    /// Controls HUD off, no menu over it and no replay.
    pub(crate) playing: bool,
    pub(crate) in_game: bool,
    /// The window's scale factor.
    pub(crate) scale: f64,
    /// The battlefield in window pixels, `x, y, w, h`.
    pub(crate) battlefield: [f32; 4],
    /// `[VERA] ShiftQueue=`.
    pub(crate) shift_queue: bool,
    /// Under a finger that starts: `None` for other phases.
    pub(crate) landing: Option<Landing>,
}

/// What is under a finger that starts.
pub(crate) struct Landing {
    /// On the radar's picture while it is online.
    pub(crate) radar: bool,
    /// A build cameo with its rect in window pixels, and its type's strip.
    pub(crate) cameo: Option<(
        crate::ui::sidebar::SidebarItem,
        [f32; 4],
        Option<ProductionCategory>,
    )>,
}

/// What a touch has the client do, in order.
#[derive(Debug)]
pub(crate) enum Step {
    /// A mouse event, dispatched as the mouse's.
    Event(WindowEvent),
    /// The view centres on the radar point under the window point, whatever
    /// the selection could do there (the radar's right press).
    CentreOnRadar(PhysicalPosition<f64>),
    /// SidebarDown (`down`) or SidebarUp, a row, on the strip under the
    /// window point.
    ScrollStrip(PhysicalPosition<f64>, bool),
    /// A quantity-menu choice (`dispatch::apply_cameo_menu`).
    CameoMenu(String, CameoMenuAction),
}

/// A touch, before the touch mapper: `Some` takes it, with what it means,
/// `None` leaves it to the mapper.
pub(crate) fn touch(
    input: &mut MatchInputState,
    scene: &Scene,
    touch: &Touch,
) -> Option<Vec<Step>> {
    let ended = matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled);
    let controls = &mut input.touch_sidebar;
    if touch.phase == TouchPhase::Started {
        // A new touch under a lost finger's id (its `Ended` never came) is a
        // new finger, not that one's continuation.
        if controls.finger.as_ref().is_some_and(|f| f.id == touch.id) {
            controls.finger = None;
        }
        controls.passed.retain(|id| *id != touch.id);
    }
    if controls.finger.as_ref().is_none_or(|f| f.id != touch.id) {
        if touch.phase == TouchPhase::Started {
            let first = controls.passed.is_empty() && controls.finger.is_none();
            if first
                && scene.playing
                && let Some(kind) = take(input, scene, touch.location)
            {
                let steps = landed(&kind, touch);
                input.touch_sidebar.finger = Some(Finger {
                    id: touch.id,
                    kind,
                    origin: touch.location,
                    last: touch.location,
                    started: Instant::now(),
                });
                return Some(steps);
            }
            hand_over(input, scene, touch);
            input.touch_sidebar.passed.push(touch.id);
        } else if ended {
            controls.passed.retain(|id| *id != touch.id);
        }
        return None;
    }
    if touch.phase == TouchPhase::Moved {
        // A menu or another screen over the match: the finger does nothing
        // until it lifts.
        if !scene.playing {
            return Some(Vec::new());
        }
        return Some(moved(input, scene, touch));
    }
    if !ended {
        return Some(Vec::new());
    }
    let Some(finger) = controls.finger.take() else {
        return Some(Vec::new());
    };
    if touch.phase == TouchPhase::Cancelled || !scene.playing {
        return Some(Vec::new());
    }
    Some(lifted(input, scene, finger, touch))
}

/// A second finger while one is taken here: the two make the touch mapper's
/// gesture, so the mapper gets the first where it is now.
fn hand_over(input: &mut MatchInputState, scene: &Scene, second: &Touch) {
    let Some(finger) = input.touch_sidebar.finger.take() else {
        return;
    };
    input.touch_sidebar.passed.push(finger.id);
    let first = Touch {
        device_id: second.device_id,
        phase: TouchPhase::Started,
        location: finger.last,
        force: None,
        id: finger.id,
    };
    let _ = input
        .touch_mapper
        .translate(&first, Instant::now(), scene.in_game, scene.scale);
}

/// What a finger that was just taken does as it lands.
fn landed(kind: &Kind, touch: &Touch) -> Vec<Step> {
    match kind {
        Kind::Radar => vec![Step::CentreOnRadar(touch.location)],
        Kind::Place => vec![Step::Event(cursor_at(touch.device_id, touch.location))],
        _ => Vec::new(),
    }
}

/// What a finger landing at `at` takes, if anything.
fn take(input: &MatchInputState, scene: &Scene, at: PhysicalPosition<f64>) -> Option<Kind> {
    let point = [at.x as f32, at.y as f32];
    let controls = &input.touch_sidebar;
    if controls.menu.is_some() {
        return Some(Kind::Menu(controls.row_at(point)));
    }
    let landing = scene.landing.as_ref()?;
    if landing.radar {
        return Some(Kind::Radar);
    }
    let Some((item, rect, category)) = landing.cameo.clone() else {
        return (placing(input) && inside(scene.battlefield, point)).then_some(Kind::Place);
    };
    let ready_building = !item.is_superweapon
        && item.is_ready
        && matches!(
            item.queue_category,
            ProductionCategory::Building | ProductionCategory::Defense
        );
    let menu_allowed = !item.is_superweapon
        && (!item.at_build_limit
            || item.queued_count > 0
            || item.is_building_this_type
            || item.is_ready);
    Some(Kind::Strip {
        type_id: menu_allowed.then_some(item.type_id),
        cameo: rect,
        category,
        ready_building,
        scrolling: false,
        travel: 0.0,
        row: f64::from(rect[3].max(8.0)),
    })
}

fn moved(input: &mut MatchInputState, scene: &Scene, touch: &Touch) -> Vec<Step> {
    let threshold = drag_threshold(scene);
    let Some(mut finger) = input.touch_sidebar.finger.clone() else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    let from_origin = (
        touch.location.x - finger.origin.x,
        touch.location.y - finger.origin.y,
    );
    let step = touch.location.y - finger.last.y;
    finger.last = touch.location;
    match finger.kind {
        Kind::Radar => steps.push(Step::CentreOnRadar(touch.location)),
        Kind::Place => steps.push(Step::Event(cursor_at(touch.device_id, touch.location))),
        _ => {}
    }
    if let Kind::Strip {
        type_id,
        cameo,
        category,
        ready_building,
        scrolling,
        travel,
        row: _,
    } = &mut finger.kind
    {
        let left = -from_origin.0;
        let swiped = left > threshold && left > from_origin.1.abs();
        if !*scrolling {
            if swiped && *ready_building {
                // The cameo's click arms the placement; the finger carries
                // the building from here.
                steps.extend(
                    click_at(touch.device_id, finger.origin, MouseButton::Left).map(Step::Event),
                );
                steps.push(Step::Event(cursor_at(touch.device_id, touch.location)));
                finger.kind = Kind::Place;
            } else if swiped {
                if let (Some(type_id), Some(category)) = (type_id.clone(), *category) {
                    input.touch_sidebar.menu = Some(CameoMenu {
                        type_id,
                        category,
                        cameo: *cameo,
                    });
                }
                finger.kind = Kind::Spent;
            } else if from_origin.1.abs() > threshold {
                *scrolling = true;
                *travel = from_origin.1;
            }
        } else {
            *travel += step;
        }
        if let Kind::Strip {
            scrolling: true,
            travel,
            row,
            ..
        } = &mut finger.kind
        {
            // The finger moves the cameos with it: up shows the rows below.
            while travel.abs() >= *row {
                let down = *travel < 0.0;
                *travel -= row.copysign(*travel);
                steps.push(Step::ScrollStrip(finger.origin, down));
            }
        }
    }
    input.touch_sidebar.finger = Some(finger);
    steps
}

fn lifted(input: &mut MatchInputState, scene: &Scene, finger: Finger, touch: &Touch) -> Vec<Step> {
    let held = finger.started.elapsed();
    let events = |events: &[WindowEvent]| events.iter().cloned().map(Step::Event).collect();
    match finger.kind {
        Kind::Strip {
            scrolling: false, ..
        } => {
            if distance(touch.location, finger.origin) > drag_threshold(scene) {
                return Vec::new();
            }
            let button = if held >= LONG_PRESS {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            events(&click_at(touch.device_id, finger.origin, button))
        }
        Kind::Place => {
            let point = [touch.location.x as f32, touch.location.y as f32];
            // The swipe's click may not have armed the placement (power
            // lost, the building gone): then the lift gives no order.
            if !placing(input) {
                Vec::new()
            } else if held >= LONG_PRESS
                && distance(touch.location, finger.origin) <= drag_threshold(scene)
            {
                // A long, still press stays the right click: it puts the
                // building back, as before these controls.
                events(&click_at(
                    touch.device_id,
                    touch.location,
                    MouseButton::Right,
                ))
            } else if inside(scene.battlefield, point) {
                events(&click_at(
                    touch.device_id,
                    touch.location,
                    MouseButton::Left,
                ))
            } else {
                // Put back over the sidebar.
                input.cancel_building_placement();
                Vec::new()
            }
        }
        Kind::Menu(row) => {
            // A finger slid off its row chooses nothing; the menu stays.
            let slop = drag_threshold(scene) as f32;
            let controls = &mut input.touch_sidebar;
            if let Some(action) = row
                && !controls.rows.iter().any(|(at, rect)| {
                    *at == action && inside(grown(*rect, slop), lift_point(touch))
                })
            {
                return Vec::new();
            }
            let menu = controls.menu.take();
            match (row, menu) {
                (Some(action), Some(menu))
                    if cameo_menu::offers(menu.category, action, scene.shift_queue) =>
                {
                    vec![Step::CameoMenu(menu.type_id, action)]
                }
                _ => Vec::new(),
            }
        }
        Kind::Strip { .. } | Kind::Radar | Kind::Spent => Vec::new(),
    }
}

/// Where a lifted finger is, in window pixels.
fn lift_point(touch: &Touch) -> [f32; 2] {
    [touch.location.x as f32, touch.location.y as f32]
}

/// `rect` (`x, y, w, h`) grown by `by` on every side.
fn grown(rect: [f32; 4], by: f32) -> [f32; 4] {
    [
        rect[0] - by,
        rect[1] - by,
        rect[2] + 2.0 * by,
        rect[3] + 2.0 * by,
    ]
}

fn cursor_at(device_id: winit::event::DeviceId, position: PhysicalPosition<f64>) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id,
        position,
    }
}

/// The mouse's click of `button` at `position`.
fn click_at(
    device_id: winit::event::DeviceId,
    position: PhysicalPosition<f64>,
    button: MouseButton,
) -> [WindowEvent; 3] {
    [
        cursor_at(device_id, position),
        WindowEvent::MouseInput {
            device_id,
            state: ElementState::Pressed,
            button,
        },
        WindowEvent::MouseInput {
            device_id,
            state: ElementState::Released,
            button,
        },
    ]
}

/// Whether a building waits to be placed.
fn placing(input: &MatchInputState) -> bool {
    input
        .targeting_mode
        .as_ref()
        .and_then(crate::app::types::TargetingMode::as_building_placement)
        .is_some()
}

fn drag_threshold(scene: &Scene) -> f64 {
    DRAG_LOGICAL_PX * scene.scale.max(1.0)
}

fn inside(rect: [f32; 4], point: [f32; 2]) -> bool {
    point[0] >= rect[0]
        && point[0] < rect[0] + rect[2]
        && point[1] >= rect[1]
        && point[1] < rect[1] + rect[3]
}

fn distance(a: PhysicalPosition<f64>, b: PhysicalPosition<f64>) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::sidebar::{Rect, SidebarItem};
    use winit::event::DeviceId;

    const CAMEO: [f32; 4] = [500.0, 100.0, 60.0, 48.0];

    fn touch_at(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(x, y),
            force: None,
            id,
        }
    }

    fn item(category: ProductionCategory, ready: bool) -> SidebarItem {
        SidebarItem {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 60.0,
                h: 48.0,
            },
            type_id: "E1".into(),
            display_name: "GI".into(),
            cost: Some(200),
            has_cameo_art: true,
            alt_cameo: false,
            flash_darkened: false,
            queue_category: category,
            enabled: true,
            at_build_limit: false,
            progress: 0.0,
            queued_count: 0,
            is_building_this_type: false,
            is_held_this_type: false,
            is_ready: ready,
            is_on_hold: false,
            is_armed: false,
            is_superweapon: false,
            super_weapon_section: None,
            super_weapon_display: None,
        }
    }

    fn scene(cameo: Option<SidebarItem>) -> Scene {
        Scene {
            playing: true,
            in_game: true,
            scale: 1.0,
            battlefield: [0.0, 0.0, 480.0, 480.0],
            shift_queue: true,
            landing: Some(Landing {
                radar: false,
                cameo: cameo.map(|item| {
                    let category = Some(item.queue_category);
                    (item, CAMEO, category)
                }),
            }),
        }
    }

    fn moving() -> Scene {
        Scene {
            landing: None,
            ..scene(None)
        }
    }

    fn events(steps: &[Step]) -> Vec<&'static str> {
        steps
            .iter()
            .map(|step| match step {
                Step::Event(WindowEvent::CursorMoved { .. }) => "move",
                Step::Event(WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Left,
                    ..
                }) => "left",
                Step::Event(WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Right,
                    ..
                }) => "right",
                Step::Event(WindowEvent::MouseInput { .. }) => "up",
                Step::Event(_) => "event",
                Step::CentreOnRadar(_) => "radar",
                Step::ScrollStrip(_, true) => "down",
                Step::ScrollStrip(_, false) => "scroll-up",
                Step::CameoMenu(..) => "menu",
            })
            .collect()
    }

    #[test]
    fn a_tap_on_a_cameo_stays_the_left_click() {
        let mut input = MatchInputState::new(Default::default());
        let land = scene(Some(item(ProductionCategory::Infantry, false)));
        let steps = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 520.0, 120.0),
        );
        assert!(steps.is_some_and(|steps| steps.is_empty()));
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 522.0, 121.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["move", "left", "up"]);
    }

    #[test]
    fn dragging_the_strip_scrolls_a_row_per_cameo_height() {
        let mut input = MatchInputState::new(Default::default());
        let land = scene(Some(item(ProductionCategory::Infantry, false)));
        let _ = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 520.0, 300.0),
        );
        // Up by two and a half cameo heights: the rows below come up, twice.
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Moved, 520.0, 300.0 - 2.5 * 48.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["down", "down"]);
        // Lifting a scroll clicks nothing.
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 520.0, 150.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
    }

    #[test]
    fn a_left_swipe_opens_the_menu_and_a_row_chooses() {
        let mut input = MatchInputState::new(Default::default());
        let land = scene(Some(item(ProductionCategory::Infantry, false)));
        let _ = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 520.0, 120.0),
        );
        let _ = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Moved, 480.0, 122.0),
        );
        let _ = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 480.0, 122.0),
        );
        assert_eq!(
            input.touch_sidebar.menu().map(|m| m.type_id.as_str()),
            Some("E1")
        );
        input.touch_sidebar.set_drawn(vec![
            (CameoMenuAction::Build(5), [380.0, 100.0, 100.0, 30.0]),
            (CameoMenuAction::Hold, [380.0, 140.0, 100.0, 30.0]),
        ]);
        // A finger slid off its row chooses nothing; the menu stays.
        let _ = touch(
            &mut input,
            &land,
            &touch_at(2, TouchPhase::Started, 400.0, 110.0),
        );
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(2, TouchPhase::Ended, 300.0, 300.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
        assert!(input.touch_sidebar.menu().is_some());
        let _ = touch(
            &mut input,
            &land,
            &touch_at(3, TouchPhase::Started, 400.0, 110.0),
        );
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(3, TouchPhase::Ended, 401.0, 111.0),
        )
        .expect("taken");
        assert!(matches!(
            &steps[..],
            [Step::CameoMenu(id, CameoMenuAction::Build(5))] if id == "E1"
        ));
        assert!(input.touch_sidebar.menu().is_none());
    }

    #[test]
    fn a_finished_building_swiped_left_is_carried_onto_the_map() {
        let mut input = MatchInputState::new(Default::default());
        let land = scene(Some(item(ProductionCategory::Building, true)));
        let _ = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 520.0, 120.0),
        );
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Moved, 470.0, 122.0),
        )
        .expect("taken");
        // The cameo's click arms the placement; the outline follows.
        assert_eq!(events(&steps), ["move", "left", "up", "move"]);
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Moved, 300.0, 200.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["move"]);
        // No placement armed (this test has no match): the lift gives no
        // order.
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 300.0, 200.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
    }

    #[test]
    fn a_radar_finger_only_moves_the_view_and_follows_the_finger() {
        let mut input = MatchInputState::new(Default::default());
        let mut land = scene(None);
        land.landing.as_mut().unwrap().radar = true;
        let steps = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 10.0, 20.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["radar"]);
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Moved, 14.0, 20.0),
        )
        .expect("taken");
        assert!(matches!(steps[..], [Step::CentreOnRadar(at)] if at.x == 14.0));
        // Lifting gives no click.
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 14.0, 20.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
    }

    #[test]
    fn a_second_finger_hands_a_cameo_finger_to_the_two_finger_pan() {
        let mut input = MatchInputState::new(Default::default());
        let land = scene(Some(item(ProductionCategory::Infantry, false)));
        let _ = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 520.0, 120.0),
        );
        let second = touch_at(2, TouchPhase::Started, 300.0, 120.0);
        assert!(touch(&mut input, &land, &second).is_none());
        let _ = input
            .touch_mapper
            .translate(&second, Instant::now(), true, 1.0);
        assert!(input.touch_mapper.pan_active());
        // The first finger's lift is the mapper's now: no click here.
        assert!(
            touch(
                &mut input,
                &moving(),
                &touch_at(1, TouchPhase::Ended, 520.0, 120.0)
            )
            .is_none()
        );
    }

    #[test]
    fn a_long_still_press_while_placing_stays_the_right_click() {
        let mut input = MatchInputState::new(Default::default());
        input.targeting_mode = Some(crate::app::types::TargetingMode::BuildingPlacement(
            crate::app::input::state::BuildingPlacementTarget::for_test("GAPOWR"),
        ));
        let land = scene(None);
        let steps = touch(
            &mut input,
            &land,
            &touch_at(1, TouchPhase::Started, 200.0, 200.0),
        )
        .expect("the battlefield finger carries the building");
        assert_eq!(events(&steps), ["move"]);
        input.touch_sidebar.finger.as_mut().unwrap().started =
            Instant::now() - LONG_PRESS - Duration::from_millis(1);
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(1, TouchPhase::Ended, 202.0, 201.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["move", "right", "up"]);
        // A short tap there places it: the left click.
        let _ = touch(
            &mut input,
            &land,
            &touch_at(2, TouchPhase::Started, 200.0, 200.0),
        );
        let steps = touch(
            &mut input,
            &moving(),
            &touch_at(2, TouchPhase::Ended, 200.0, 200.0),
        )
        .expect("taken");
        assert_eq!(events(&steps), ["move", "left", "up"]);
    }
}
