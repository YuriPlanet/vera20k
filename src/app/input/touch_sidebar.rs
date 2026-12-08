//! Android's touch controls for the original sidebar, beside the touch
//! mapper's two-finger pan (`input::touch`): a finger on the radar always
//! moves the view there, also with units selected, and drags it along; it
//! never gives an order.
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

use winit::dpi::PhysicalPosition;
use winit::event::{Touch, TouchPhase};

use crate::app::input::state::MatchInputState;
use crate::util::time::Instant;

/// The finger the touch controls took.
#[derive(Default)]
pub(crate) struct TouchSidebar {
    finger: Option<Finger>,
    /// Fingers passed on to the touch mapper, which plays them.
    passed: Vec<u64>,
}

/// What a finger the touch controls took is doing.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// On the radar: the view follows the finger.
    Radar,
}

#[derive(Clone, Debug)]
struct Finger {
    id: u64,
    kind: Kind,
    last: PhysicalPosition<f64>,
}

impl TouchSidebar {
    /// Forget every finger: a touch stream can end without an `Ended` when
    /// the window loses focus, and Android reuses the lost finger's id for
    /// the next touch.
    pub(crate) fn reset(&mut self) {
        self.finger = None;
        self.passed.clear();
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
                && let Some(kind) = take(scene)
            {
                let steps = landed(&kind, touch);
                input.touch_sidebar.finger = Some(Finger {
                    id: touch.id,
                    kind,
                    last: touch.location,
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
    if ended {
        controls.finger = None;
    }
    Some(Vec::new())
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
    }
}

/// What a finger landing takes, if anything.
fn take(scene: &Scene) -> Option<Kind> {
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
    }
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
}
