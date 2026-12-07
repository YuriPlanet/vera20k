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
//! - Team buttons down the battlefield's left edge, one for each team that
//!   has units, showing the cameo of its most frequent type, and a "+" while
//!   units are selected: a tap recalls the team (a second tap centres it, as
//!   the key does twice), holding one half a second puts the selection in
//!   that team, and "+" makes the selection the first empty team (the
//!   TeamSelect and TeamCreate keys). `presentation::touch_sidebar_panels`
//!   draws them and the menu.
//!
//! A tap or a long press on a cameo stays the mouse's left or right click.
//! A second finger makes any finger taken here part of the touch mapper's
//! gesture. The Touch Controls HUD (`TouchHud.kt`) has its own controls, so
//! none of this runs while it is on.

use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, Touch, TouchPhase, WindowEvent};

use crate::app::input::cameo_menu::{self, CameoMenuAction};
use crate::app::input::dispatch::WheelAction;
use crate::app::input::hotkeys::HotkeyCommand;
use crate::app::state::AppState;
use crate::sim::production::ProductionCategory;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

/// The touch mapper's long press (`input::touch`): a cameo held this long
/// right-clicks.
const LONG_PRESS: Duration = Duration::from_millis(400);
/// A team button held this long takes the selection.
pub(crate) const ASSIGN_PRESS: Duration = Duration::from_millis(500);
/// Finger travel, in logical pixels, that makes a touch a drag or a swipe
/// (the touch mapper's threshold).
const DRAG_LOGICAL_PX: f64 = 15.0;

/// The fingers the touch controls took, the open quantity menu, and where
/// the buttons were drawn last frame.
#[derive(Default)]
pub(crate) struct TouchSidebar {
    menu: Option<CameoMenu>,
    finger: Option<Finger>,
    /// Fingers passed on to the touch mapper, which plays them.
    passed: Vec<u64>,
    /// Where the team buttons and the menu's rows were drawn last frame, in
    /// window pixels `x, y, w, h`.
    teams: Vec<(TeamButton, [f32; 4])>,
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

/// A team button: team 0 to 9, or "+", the first empty one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TeamButton {
    Team(usize),
    New,
}

/// What a finger the touch controls took is doing.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// On a cameo of the build strip; `type_id` is `None` on a superweapon.
    Strip {
        type_id: Option<String>,
        /// A finished building, which a swipe takes onto the map.
        ready_building: bool,
        scrolling: bool,
        /// Finger travel not yet turned into rows, in window pixels.
        travel: f64,
        row: f64,
    },
    /// On a team button.
    Team(TeamButton),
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

    /// The team button a finger holds, and for how long.
    pub(crate) fn held_team(&self) -> Option<(TeamButton, Duration)> {
        let finger = self.finger.as_ref()?;
        match finger.kind {
            Kind::Team(button) => Some((button, finger.started.elapsed())),
            _ => None,
        }
    }

    /// Where this frame drew the team buttons and the menu's rows a finger
    /// can choose, for the next touches.
    pub(crate) fn set_drawn(
        &mut self,
        teams: Vec<(TeamButton, [f32; 4])>,
        rows: Vec<(CameoMenuAction, [f32; 4])>,
    ) {
        self.teams = teams;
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

    /// Nothing drawn: the menu closes and the buttons take no touch.
    pub(crate) fn clear_drawn(&mut self) {
        self.menu = None;
        self.teams.clear();
        self.rows.clear();
    }

    fn team_at(&self, point: [f32; 2]) -> Option<TeamButton> {
        self.teams
            .iter()
            .find(|(_, rect)| inside(*rect, point))
            .map(|(button, _)| *button)
    }

    fn row_at(&self, point: [f32; 2]) -> Option<CameoMenuAction> {
        self.rows
            .iter()
            .find(|(_, rect)| inside(*rect, point))
            .map(|(action, _)| *action)
    }
}

/// Whether the touch controls play: a match on the original sidebar, the
/// Touch Controls HUD off, no menu over it and no replay.
pub(crate) fn playing(state: &AppState) -> bool {
    !crate::app::mobile_hud::active()
        && state.frontend.screen == GameScreen::InGame
        && state.match_state.sim_runtime.runtime().is_some()
        && !state.match_state.match_presentation.in_game_menu.is_open()
        && !state.match_state.match_diagnostics.is_replay_playback()
}

/// A touch, before the touch mapper: `Some` takes it, with the mouse events
/// it means (a click on a cameo), `None` leaves it to the mapper.
pub(crate) fn touch(state: &mut AppState, touch: &Touch) -> Option<Vec<WindowEvent>> {
    let ended = matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled);
    let controls = &mut state.match_state.input.touch_sidebar;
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
                && playing(state)
                && let Some(kind) = take(state, touch.location)
            {
                let events = landed(state, &kind, touch);
                state.match_state.input.touch_sidebar.finger = Some(Finger {
                    id: touch.id,
                    kind,
                    origin: touch.location,
                    last: touch.location,
                    started: Instant::now(),
                });
                return Some(events);
            }
            hand_over(state, touch);
            state.match_state.input.touch_sidebar.passed.push(touch.id);
        } else if ended {
            controls.passed.retain(|id| *id != touch.id);
        }
        return None;
    }
    if touch.phase == TouchPhase::Moved {
        // A menu or another screen over the match: the finger does nothing
        // until it lifts.
        if !playing(state) {
            return Some(Vec::new());
        }
        return Some(moved(state, touch));
    }
    if !ended {
        return Some(Vec::new());
    }
    let Some(finger) = controls.finger.take() else {
        return Some(Vec::new());
    };
    if touch.phase == TouchPhase::Cancelled || !playing(state) {
        return Some(Vec::new());
    }
    Some(lifted(state, finger, touch))
}

/// A second finger while one is taken here: the two make the touch mapper's
/// gesture, so the mapper gets the first where it is now.
fn hand_over(state: &mut AppState, second: &Touch) {
    let input = &mut state.match_state.input;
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
    let scale = state.platform.window.scale_factor();
    let in_game = state.frontend.screen == GameScreen::InGame;
    let _ = input
        .touch_mapper
        .translate(&first, Instant::now(), in_game, scale);
}

/// What a finger that was just taken does as it lands.
fn landed(state: &mut AppState, kind: &Kind, touch: &Touch) -> Vec<WindowEvent> {
    match kind {
        Kind::Radar => {
            centre_on_radar(state, touch.location);
            Vec::new()
        }
        Kind::Place => vec![cursor_at(touch.device_id, touch.location)],
        _ => Vec::new(),
    }
}

/// What a finger landing at `at` takes, if anything.
fn take(state: &mut AppState, at: PhysicalPosition<f64>) -> Option<Kind> {
    let point = [at.x as f32, at.y as f32];
    let controls = &state.match_state.input.touch_sidebar;
    if controls.menu.is_some() {
        return Some(Kind::Menu(controls.row_at(point)));
    }
    if let Some(button) = controls.team_at(point) {
        return Some(Kind::Team(button));
    }
    if over_radar(state, at) {
        return Some(Kind::Radar);
    }
    let Some((item, rect)) = cameo_at(state, point) else {
        return (placing(state) && inside(battlefield_rect(state), point)).then_some(Kind::Place);
    };
    let ready_building = !item.is_superweapon
        && item.is_ready
        && matches!(
            item.queue_category,
            ProductionCategory::Building | ProductionCategory::Defense
        );
    Some(Kind::Strip {
        type_id: (!item.is_superweapon).then_some(item.type_id),
        ready_building,
        scrolling: false,
        travel: 0.0,
        row: f64::from(rect[3].max(8.0)),
    })
}

fn moved(state: &mut AppState, touch: &Touch) -> Vec<WindowEvent> {
    let threshold = drag_threshold(state);
    let Some(mut finger) = state.match_state.input.touch_sidebar.finger.clone() else {
        return Vec::new();
    };
    let mut events = Vec::new();
    let from_origin = (
        touch.location.x - finger.origin.x,
        touch.location.y - finger.origin.y,
    );
    let step = touch.location.y - finger.last.y;
    finger.last = touch.location;
    match finger.kind {
        Kind::Radar => centre_on_radar(state, touch.location),
        Kind::Place => events.push(cursor_at(touch.device_id, touch.location)),
        _ => {}
    }
    if let Kind::Strip {
        type_id,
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
                events.extend(click_at(touch.device_id, finger.origin, MouseButton::Left));
                events.push(cursor_at(touch.device_id, touch.location));
                finger.kind = Kind::Place;
            } else if swiped {
                if let Some(type_id) = type_id.clone() {
                    open_menu(state, &type_id, finger.origin);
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
                scroll_strip(state, finger.origin, down);
            }
        }
    }
    state.match_state.input.touch_sidebar.finger = Some(finger);
    events
}

fn lifted(state: &mut AppState, finger: Finger, touch: &Touch) -> Vec<WindowEvent> {
    let held = finger.started.elapsed();
    match finger.kind {
        Kind::Strip {
            scrolling: false, ..
        } => {
            let still = distance(touch.location, finger.origin) <= drag_threshold(state);
            let button = if held >= LONG_PRESS && still {
                MouseButton::Right
            } else {
                MouseButton::Left
            };
            click_at(touch.device_id, finger.origin, button).to_vec()
        }
        Kind::Place => {
            let point = [touch.location.x as f32, touch.location.y as f32];
            // The swipe's click may not have armed the placement (power
            // lost, the building gone): then the lift gives no order.
            if !placing(state) {
                Vec::new()
            } else if inside(battlefield_rect(state), point) {
                click_at(touch.device_id, touch.location, MouseButton::Left).to_vec()
            } else {
                // Put back over the sidebar.
                state.match_state.input.cancel_building_placement();
                Vec::new()
            }
        }
        Kind::Menu(row) => {
            // A finger slid off its row chooses nothing; the menu stays.
            let slop = drag_threshold(state) as f32;
            let controls = &state.match_state.input.touch_sidebar;
            if let Some(action) = row
                && !controls.rows.iter().any(|(at, rect)| {
                    *at == action && inside(grown(*rect, slop), lift_point(touch))
                })
            {
                return Vec::new();
            }
            let menu = state.match_state.input.touch_sidebar.menu.take();
            if let (Some(action), Some(menu)) = (row, menu)
                && cameo_menu::offers(menu.category, action, state.settings.shift_queue())
            {
                cameo_menu::apply(state, &menu.type_id, action);
            }
            Vec::new()
        }
        Kind::Team(button) => {
            // A finger slid off the button does nothing.
            let slop = drag_threshold(state) as f32;
            if !state
                .match_state
                .input
                .touch_sidebar
                .teams
                .iter()
                .any(|(at, rect)| *at == button && inside(grown(*rect, slop), lift_point(touch)))
            {
                return Vec::new();
            }
            let command = match button {
                TeamButton::Team(n) if held >= ASSIGN_PRESS => HotkeyCommand::TeamCreate(n),
                TeamButton::Team(n) => HotkeyCommand::TeamSelect(n),
                TeamButton::New => match first_empty_team(state) {
                    Some(n) => HotkeyCommand::TeamCreate(n),
                    None => return Vec::new(),
                },
            };
            crate::app::input::dispatch::dispatch_hud_hotkey(state, command);
            Vec::new()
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

fn open_menu(state: &mut AppState, type_id: &str, at: PhysicalPosition<f64>) {
    let Some(category) = cameo_menu::category(state, type_id) else {
        return;
    };
    let Some((_, cameo)) = cameo_at(state, [at.x as f32, at.y as f32]) else {
        return;
    };
    state.match_state.input.touch_sidebar.menu = Some(CameoMenu {
        type_id: type_id.to_string(),
        category,
        cameo,
    });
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
fn placing(state: &AppState) -> bool {
    state
        .match_state
        .input
        .targeting_mode
        .as_ref()
        .and_then(crate::app::types::TargetingMode::as_building_placement)
        .is_some()
}

/// Moves the cursor to window point `at`.
fn cursor_to(state: &mut AppState, at: PhysicalPosition<f64>) {
    crate::app::state::set_cursor_from_window(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state.input,
        at.x as f32,
        at.y as f32,
    );
}

fn rules_source(state: &AppState) -> crate::app::shell_rules::RulesSource {
    crate::app::shell_rules::RulesSource::of(state.frontend.shell_route, &state.frontend.screen)
}

/// The rules the match plays by.
pub(crate) fn rules(state: &AppState) -> Option<&crate::rules::ruleset::RuleSet> {
    crate::app::shell_rules::active_rules(
        rules_source(state),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    )
}

/// Whether window point `at` is on the radar's picture while it is online.
/// The radar's hit test reads the cursor, so it moves there for the test and
/// goes back unless the radar takes the finger.
fn over_radar(state: &mut AppState, at: PhysicalPosition<f64>) -> bool {
    let saved = state.match_state.input.saved_cursor();
    cursor_to(state, at);
    let over = crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        rules(state),
        &state.settings,
    );
    if !over {
        state.match_state.input.restore_cursor(saved);
    }
    over
}

/// The view centres on the radar point under window point `at`, whatever
/// the selection could do there (the radar's right press).
fn centre_on_radar(state: &mut AppState, at: PhysicalPosition<f64>) {
    cursor_to(state, at);
    let rules_source = rules_source(state);
    crate::app::input::radar::centre_view_at_cursor(
        &state.platform,
        &mut state.renderer,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.settings,
    );
}

/// SidebarUp / SidebarDown, a row, on the strip under window point `at`.
fn scroll_strip(state: &mut AppState, at: PhysicalPosition<f64>, down: bool) {
    cursor_to(state, at);
    crate::app::input::dispatch::sidebar_scroll_command(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.settings,
        if down {
            WheelAction::SidebarDown
        } else {
            WheelAction::SidebarUp
        },
    );
}

/// The build cameo under window point `point`, with its rect in window
/// pixels.
fn cameo_at(
    state: &AppState,
    point: [f32; 2],
) -> Option<(crate::ui::sidebar::SidebarItem, [f32; 4])> {
    let screen = &state.frontend.screen;
    let zoom = state.renderer.tactical_zoom(screen);
    let (x, y) = zoom.map_or((point[0], point[1]), |zoom| {
        zoom.window_to_source(point[0], point[1])
    });
    let frame = crate::app::state::sidebar_frame(
        &state.platform,
        &state.settings,
        &state.renderer,
        screen,
        &state.match_state.match_presentation.sidebar_layout_spec,
    );
    let (lx, ly) = frame.point_to_layout(x, y);
    let view = state
        .match_state
        .match_presentation
        .sidebar_projection
        .view()?;
    if view.observer.is_some() {
        return None;
    }
    let item = view.items.iter().find(|item| item.rect.contains(lx, ly))?;
    let rect = frame.rect_to_frame(item.rect);
    let to_window = |x: f32, y: f32| zoom.map_or((x, y), |zoom| zoom.source_to_window(x, y));
    let (x0, y0) = to_window(rect.x, rect.y);
    let (x1, y1) = to_window(rect.x + rect.w, rect.y + rect.h);
    Some((item.clone(), [x0, y0, x1 - x0, y1 - y0]))
}

/// The local player's team sizes, 0 to 9.
pub(crate) fn team_sizes(state: &AppState) -> [usize; 10] {
    let mut sizes = [0; 10];
    if let Some(frame) = state.match_state.sim_runtime.frame() {
        for (size, team) in sizes.iter_mut().zip(frame.control_groups()) {
            *size = team.len();
        }
    }
    sizes
}

/// Each team's most frequent live type, 0 to 9; a tie goes to the dearer
/// type, then the first name. Read from the published frame, like the
/// team digits over the units.
pub(crate) fn team_faces(state: &AppState) -> [Option<String>; 10] {
    let mut faces: [Option<String>; 10] = Default::default();
    let (Some(runtime), Some(frame)) = (
        state.match_state.sim_runtime.presentation(),
        state.match_state.sim_runtime.frame(),
    ) else {
        return faces;
    };
    let interner = runtime.simulation.interner();
    let rules = &runtime.resources.rules;
    for (face, team) in faces.iter_mut().zip(frame.control_groups()) {
        let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
        for &id in team {
            let type_ref = frame
                .object(id)
                .map(|object| object.type_ref())
                .or_else(|| {
                    let entity = runtime.simulation.entities().get(id)?;
                    entity.is_alive().then(|| entity.type_ref())
                });
            if let Some(type_ref) = type_ref {
                *counts.entry(interner.resolve(type_ref)).or_default() += 1;
            }
        }
        *face = counts
            .into_iter()
            .max_by(|a, b| {
                let cost = |name: &str| rules.object(name).map_or(0, |t| t.cost);
                a.1.cmp(&b.1)
                    .then(cost(a.0).cmp(&cost(b.0)))
                    .then(b.0.cmp(a.0))
            })
            .map(|(name, _)| name.to_string());
    }
    faces
}

/// The first team, 1 to 9 then 0, without units.
pub(crate) fn first_empty_team(state: &AppState) -> Option<usize> {
    let sizes = team_sizes(state);
    (1..=9).chain([0]).find(|&n| sizes[n] == 0)
}

fn drag_threshold(state: &AppState) -> f64 {
    DRAG_LOGICAL_PX * state.platform.window.scale_factor().max(1.0)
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

/// The battlefield in window pixels, `x, y, w, h`.
pub(crate) fn battlefield_rect(state: &AppState) -> [f32; 4] {
    let screen = &state.frontend.screen;
    let (frame_w, frame_h) = state.renderer.render_size(screen);
    let (x, y, w, h) = crate::app::state::sidebar_frame_for(
        &state.platform,
        &state.settings,
        &state.match_state.match_presentation.sidebar_layout_spec,
        frame_w,
        frame_h,
    )
    .tactical_rect();
    let to_window = |x: f32, y: f32| {
        state
            .renderer
            .tactical_zoom(screen)
            .map_or((x, y), |zoom| zoom.source_to_window(x, y))
    };
    let (x0, y0) = to_window(x as f32, y as f32);
    let (x1, y1) = to_window((x + w) as f32, (y + h) as f32);
    [x0, y0, x1 - x0, y1 - y0]
}
