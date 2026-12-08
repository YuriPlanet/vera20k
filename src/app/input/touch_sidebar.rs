//! Android's touch controls for the original sidebar, beside the touch
//! mapper's two-finger pan (`input::touch`):
//!
//! - A finger on the radar always moves the view there, also with units
//!   selected, and drags it along; it never gives an order.
//! - Team buttons down the battlefield's left edge, one for each team that
//!   has units, showing the cameo of its most frequent type, and a "+" while
//!   units are selected: a tap recalls the team (a second tap centres it, as
//!   the key does twice), holding one half a second puts the selection in
//!   that team, and "+" makes the selection the first empty team (the
//!   TeamSelect and TeamCreate keys). `presentation::touch_sidebar_panels`
//!   draws them.
//!
//! With a mouse, a left click on the radar with units selected orders them
//! there (gamemd's radar is a second battlefield); a finger cannot hover to
//! see the order first, so on a touchscreen the radar only moves the view,
//! as its right press does. A second finger makes the radar finger part of
//! the touch mapper's gesture. The Touch Controls HUD (`TouchHud.kt`) has its
//! own radar handling, so none of this runs while it is on.
//!
//! The touch handler reads what a finger lands on ([`Scene`]) and carries
//! out the [`Step`]s a touch returns.

// Linux test builds compile it without the Android touch handler.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use winit::dpi::PhysicalPosition;
use winit::event::{Touch, TouchPhase};

use crate::app::input::hotkeys::HotkeyCommand;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::util::time::{Duration, Instant};

/// A team button held this long takes the selection.
pub(crate) const ASSIGN_PRESS: Duration = Duration::from_millis(500);
/// Finger travel, in logical pixels, that a lifted finger may have slid off
/// its button (the touch mapper's drag threshold).
const DRAG_LOGICAL_PX: f64 = 15.0;

/// The finger the touch controls took, and where the buttons were drawn
/// last frame.
#[derive(Default)]
pub(crate) struct TouchSidebar {
    finger: Option<Finger>,
    /// Fingers passed on to the touch mapper, which plays them.
    passed: Vec<u64>,
    /// Where the team buttons were drawn last frame, in window pixels
    /// `x, y, w, h`.
    teams: Vec<(TeamButton, [f32; 4])>,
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
    /// On the radar: the view follows the finger.
    Radar,
    /// On a team button.
    Team(TeamButton),
}

#[derive(Clone, Debug)]
struct Finger {
    id: u64,
    kind: Kind,
    last: PhysicalPosition<f64>,
    started: Instant,
}

impl TouchSidebar {
    /// The team button a finger holds, and for how long.
    pub(crate) fn held_team(&self) -> Option<(TeamButton, Duration)> {
        let finger = self.finger.as_ref()?;
        match finger.kind {
            Kind::Team(button) => Some((button, finger.started.elapsed())),
            Kind::Radar => None,
        }
    }

    /// Where this frame drew the team buttons, for the next touches.
    pub(crate) fn set_drawn(&mut self, teams: Vec<(TeamButton, [f32; 4])>) {
        self.teams = teams;
    }

    /// Forget every finger: a touch stream can end without an `Ended` when
    /// the window loses focus, and Android reuses the lost finger's id for
    /// the next touch.
    pub(crate) fn reset(&mut self) {
        self.finger = None;
        self.passed.clear();
    }

    /// Nothing drawn: the buttons take no touch.
    pub(crate) fn clear_drawn(&mut self) {
        self.teams.clear();
    }

    fn team_at(&self, point: [f32; 2]) -> Option<TeamButton> {
        self.teams
            .iter()
            .find(|(_, rect)| inside(*rect, point))
            .map(|(button, _)| *button)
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
    /// The first team, 1 to 9 then 0, without units.
    pub(crate) first_empty_team: Option<usize>,
    /// Units are selected: a held team button only then takes them.
    pub(crate) selected: bool,
    /// Under a finger that starts: `None` for other phases.
    pub(crate) landing: Option<Landing>,
}

/// What is under a finger that starts.
pub(crate) struct Landing {
    /// On the radar's picture while it is online.
    pub(crate) radar: bool,
}

/// What a touch has the client do, in order.
#[derive(Debug)]
pub(crate) enum Step {
    /// The view centres on the radar point under the window point, whatever
    /// the selection could do there (the radar's right press).
    CentreOnRadar(PhysicalPosition<f64>),
    /// A team key.
    Team(HotkeyCommand),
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
                && let Some(kind) = take(&input.touch_sidebar, scene, touch.location)
            {
                let steps = landed(&kind, touch);
                input.touch_sidebar.finger = Some(Finger {
                    id: touch.id,
                    kind,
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
        return Some(moved(input, touch));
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
        Kind::Team(_) => Vec::new(),
    }
}

/// What a finger landing at `at` takes, if anything.
fn take(controls: &TouchSidebar, scene: &Scene, at: PhysicalPosition<f64>) -> Option<Kind> {
    if let Some(button) = controls.team_at([at.x as f32, at.y as f32]) {
        return Some(Kind::Team(button));
    }
    scene
        .landing
        .as_ref()
        .is_some_and(|landing| landing.radar)
        .then_some(Kind::Radar)
}

fn moved(input: &mut MatchInputState, touch: &Touch) -> Vec<Step> {
    let Some(finger) = input.touch_sidebar.finger.as_mut() else {
        return Vec::new();
    };
    finger.last = touch.location;
    match finger.kind {
        Kind::Radar => vec![Step::CentreOnRadar(touch.location)],
        Kind::Team(_) => Vec::new(),
    }
}

fn lifted(input: &mut MatchInputState, scene: &Scene, finger: Finger, touch: &Touch) -> Vec<Step> {
    let Kind::Team(button) = finger.kind else {
        return Vec::new();
    };
    // A finger slid off the button does nothing.
    let slop = drag_threshold(scene) as f32;
    let point = [touch.location.x as f32, touch.location.y as f32];
    if !input
        .touch_sidebar
        .teams
        .iter()
        .any(|(at, rect)| *at == button && inside(grown(*rect, slop), point))
    {
        return Vec::new();
    }
    let command = match button {
        // Held with nothing selected it would empty the team: nothing.
        TeamButton::Team(_) if finger.started.elapsed() >= ASSIGN_PRESS && !scene.selected => {
            return Vec::new();
        }
        TeamButton::Team(n) if finger.started.elapsed() >= ASSIGN_PRESS => {
            HotkeyCommand::TeamCreate(n)
        }
        TeamButton::Team(n) => HotkeyCommand::TeamSelect(n),
        TeamButton::New => match scene.first_empty_team {
            Some(n) => HotkeyCommand::TeamCreate(n),
            None => return Vec::new(),
        },
    };
    vec![Step::Team(command)]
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

/// The local player's team sizes, 0 to 9.
pub(crate) fn team_sizes(sim_runtime: &SimHost) -> [usize; 10] {
    let mut sizes = [0; 10];
    if let Some(frame) = sim_runtime.frame() {
        for (size, team) in sizes.iter_mut().zip(frame.control_groups()) {
            *size = team.len();
        }
    }
    sizes
}

/// Each team's most frequent live type, 0 to 9; a tie goes to the dearer
/// type, then the first name. Read from the published frame, like the
/// team digits over the units.
pub(crate) fn team_faces(sim_runtime: &SimHost) -> [Option<String>; 10] {
    let mut faces: [Option<String>; 10] = Default::default();
    let (Some(runtime), Some(frame)) = (sim_runtime.presentation(), sim_runtime.frame()) else {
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

/// The first team, 1 to 9 then 0, without units, of `sizes`
/// ([`team_sizes`]).
pub(crate) fn first_empty_team(sizes: &[usize; 10]) -> Option<usize> {
    (1..=9).chain([0]).find(|&n| sizes[n] == 0)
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

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::DeviceId;

    fn touch_at(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(x, y),
            force: None,
            id,
        }
    }

    fn scene(radar: bool) -> Scene {
        Scene {
            playing: true,
            in_game: true,
            scale: 1.0,
            first_empty_team: Some(2),
            selected: true,
            landing: Some(Landing { radar }),
        }
    }

    #[test]
    fn a_radar_finger_only_moves_the_view_and_follows_the_finger() {
        let mut input = MatchInputState::new(Default::default());
        let steps = touch(
            &mut input,
            &scene(true),
            &touch_at(1, TouchPhase::Started, 10.0, 20.0),
        )
        .expect("taken");
        assert!(matches!(steps[..], [Step::CentreOnRadar(at)] if at.x == 10.0));
        let moving = Scene {
            landing: None,
            ..scene(true)
        };
        let steps = touch(
            &mut input,
            &moving,
            &touch_at(1, TouchPhase::Moved, 14.0, 20.0),
        )
        .expect("taken");
        assert!(matches!(steps[..], [Step::CentreOnRadar(at)] if at.x == 14.0));
        // Lifting gives no click.
        let steps = touch(
            &mut input,
            &moving,
            &touch_at(1, TouchPhase::Ended, 14.0, 20.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
    }

    #[test]
    fn a_finger_off_the_radar_and_a_second_finger_go_to_the_mapper() {
        let mut input = MatchInputState::new(Default::default());
        assert!(
            touch(
                &mut input,
                &scene(false),
                &touch_at(1, TouchPhase::Started, 10.0, 20.0)
            )
            .is_none()
        );
        let mut input = MatchInputState::new(Default::default());
        let _ = touch(
            &mut input,
            &scene(true),
            &touch_at(1, TouchPhase::Started, 10.0, 20.0),
        );
        // A second finger hands the radar finger to the mapper, and the
        // handler then gives it the second: the pair pans.
        let second = touch_at(2, TouchPhase::Started, 60.0, 20.0);
        assert!(touch(&mut input, &scene(true), &second).is_none());
        let _ = input
            .touch_mapper
            .translate(&second, Instant::now(), true, 1.0);
        assert!(input.touch_mapper.pan_active());
    }

    #[test]
    fn team_buttons_recall_assign_and_make_a_new_team() {
        let mut input = MatchInputState::new(Default::default());
        input.touch_sidebar.set_drawn(vec![
            (TeamButton::Team(1), [0.0, 100.0, 40.0, 40.0]),
            (TeamButton::New, [0.0, 150.0, 40.0, 40.0]),
        ]);
        let tap = |input: &mut MatchInputState, id, (x, y)| {
            let start = touch(
                input,
                &scene(false),
                &touch_at(id, TouchPhase::Started, x, y),
            );
            assert!(start.is_some_and(|steps| steps.is_empty()));
            touch(input, &scene(false), &touch_at(id, TouchPhase::Ended, x, y)).expect("taken")
        };
        assert!(matches!(
            tap(&mut input, 1, (20.0, 120.0))[..],
            [Step::Team(HotkeyCommand::TeamSelect(1))]
        ));
        // "+" puts the selection in the first empty team.
        assert!(matches!(
            tap(&mut input, 2, (20.0, 170.0))[..],
            [Step::Team(HotkeyCommand::TeamCreate(2))]
        ));
        // Held half a second, a team button takes the selection.
        let _ = touch(
            &mut input,
            &scene(false),
            &touch_at(3, TouchPhase::Started, 20.0, 120.0),
        );
        input.touch_sidebar.finger.as_mut().unwrap().started =
            Instant::now() - ASSIGN_PRESS - Duration::from_millis(1);
        let steps = touch(
            &mut input,
            &scene(false),
            &touch_at(3, TouchPhase::Ended, 20.0, 120.0),
        )
        .expect("taken");
        assert!(matches!(
            steps[..],
            [Step::Team(HotkeyCommand::TeamCreate(1))]
        ));
        // Held with nothing selected: nothing, the team keeps its units.
        let empty = Scene {
            selected: false,
            ..scene(false)
        };
        let _ = touch(
            &mut input,
            &empty,
            &touch_at(5, TouchPhase::Started, 20.0, 120.0),
        );
        input.touch_sidebar.finger.as_mut().unwrap().started =
            Instant::now() - ASSIGN_PRESS - Duration::from_millis(1);
        let steps = touch(
            &mut input,
            &empty,
            &touch_at(5, TouchPhase::Ended, 20.0, 120.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
        // Slid off the button: nothing.
        let _ = touch(
            &mut input,
            &scene(false),
            &touch_at(4, TouchPhase::Started, 20.0, 120.0),
        );
        let steps = touch(
            &mut input,
            &scene(false),
            &touch_at(4, TouchPhase::Ended, 200.0, 120.0),
        )
        .expect("taken");
        assert!(steps.is_empty());
    }

    #[test]
    fn the_first_empty_team_counts_one_to_nine_then_zero() {
        let mut sizes = [3; 10];
        assert_eq!(first_empty_team(&sizes), None);
        sizes[0] = 0;
        assert_eq!(first_empty_team(&sizes), Some(0));
        sizes[4] = 0;
        assert_eq!(first_empty_team(&sizes), Some(4));
    }
}
