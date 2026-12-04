//! The two gamepad schemes as data.
//!
//! Scheme A is what the client runs: `winit-horizon`'s poll resolves the chords
//! into F13-F24 and the engine answers those keys from `PAD_CHORD_KEYS`.
//! Scheme B stays reserved until the sidebar and minimap get a focus mode.

#![allow(dead_code)]

/// The two schemes the port offers. Only the chorded one is wired in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    /// Direct chords, the PlayStation Red Alert layout: the sidebar stays as it
    /// is and every extra verb is a shoulder chord.
    Chorded,
    /// Focus-based: `Y` hands the directions to the sidebar, `X` to the
    /// minimap. Needs the sidebar and minimap focus work first.
    Focus,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L,
    R,
    Zl,
    Zr,
    Plus,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Held directions nudge the pointer a slow step at a time; the sticks stay
    /// the coarse pointer. Not wired: the d-pad still sends retail keys.
    Nudge,
    /// Click at the cursor or the touch point.
    Confirm,
    CancelSelection,
    SellMode,
    RepairMode,
    /// `R` + click, which is retail's Ctrl click — what the pad already sends.
    ForceFire,
    ForceMove,
    Scatter,
    Guard,
    TeamCreate(u8),
    TeamSelect(u8),
    /// Held directions move inside the sidebar grid.
    SidebarFocus,
    /// Held directions move the view from the minimap.
    MinimapFocus,
    /// Held on its own (see `HELD`), never a chord.
    CursorSpeed,
    Exit,
}

pub struct Binding {
    pub modifiers: &'static [Button],
    pub button: Button,
    pub action: Action,
}

const fn bind(modifiers: &'static [Button], button: Button, action: Action) -> Binding {
    Binding {
        modifiers,
        button,
        action,
    }
}

/// Verbs that take effect while the button is held, with no chord partner.
pub const HELD: &[(Button, Action)] = &[(Button::L, Action::CursorSpeed)];

/// What the client runs today. `X` and `Y` are the sell and repair cursors; `R`
/// keeps its Ctrl so its clicks force fire and force move, and turns `X` and `Y`
/// into scatter and guard; `ZL` and `ZR` are pure prefixes that make the four
/// face buttons create and select teams 1-4.
pub const CHORDED: &[Binding] = &[
    bind(&[], Button::Up, Action::Nudge),
    bind(&[], Button::Down, Action::Nudge),
    bind(&[], Button::Left, Action::Nudge),
    bind(&[], Button::Right, Action::Nudge),
    bind(&[], Button::A, Action::Confirm),
    bind(&[], Button::B, Action::CancelSelection),
    bind(&[], Button::X, Action::SellMode),
    bind(&[], Button::Y, Action::RepairMode),
    bind(&[Button::R], Button::A, Action::ForceFire),
    bind(&[Button::R], Button::B, Action::ForceMove),
    bind(&[Button::R], Button::X, Action::Scatter),
    bind(&[Button::R], Button::Y, Action::Guard),
    bind(&[Button::Zl], Button::A, Action::TeamCreate(1)),
    bind(&[Button::Zl], Button::B, Action::TeamCreate(2)),
    bind(&[Button::Zl], Button::X, Action::TeamCreate(3)),
    bind(&[Button::Zl], Button::Y, Action::TeamCreate(4)),
    bind(&[Button::Zr], Button::A, Action::TeamSelect(1)),
    bind(&[Button::Zr], Button::B, Action::TeamSelect(2)),
    bind(&[Button::Zr], Button::X, Action::TeamSelect(3)),
    bind(&[Button::Zr], Button::Y, Action::TeamSelect(4)),
    bind(&[], Button::Plus, Action::Exit),
];

/// Reserves the focus layout: the same verbs, but `Y` gives the directions to
/// the sidebar and `X` to the minimap, so the chords stay short.
pub const FOCUS: &[Binding] = &[
    bind(&[], Button::Up, Action::Nudge),
    bind(&[], Button::Down, Action::Nudge),
    bind(&[], Button::Left, Action::Nudge),
    bind(&[], Button::Right, Action::Nudge),
    bind(&[], Button::A, Action::Confirm),
    bind(&[], Button::B, Action::CancelSelection),
    bind(&[], Button::Y, Action::SidebarFocus),
    bind(&[], Button::X, Action::MinimapFocus),
    bind(&[Button::R], Button::A, Action::ForceFire),
    bind(&[Button::R], Button::B, Action::ForceMove),
    bind(&[Button::Zl], Button::A, Action::TeamCreate(1)),
    bind(&[Button::Zl], Button::B, Action::TeamCreate(2)),
    bind(&[Button::Zl], Button::X, Action::TeamCreate(3)),
    bind(&[Button::Zl], Button::Y, Action::TeamCreate(4)),
    bind(&[Button::Zr], Button::A, Action::TeamSelect(1)),
    bind(&[Button::Zr], Button::B, Action::TeamSelect(2)),
    bind(&[Button::Zr], Button::X, Action::TeamSelect(3)),
    bind(&[Button::Zr], Button::Y, Action::TeamSelect(4)),
    bind(&[], Button::Plus, Action::Exit),
];

pub const fn table(scheme: Scheme) -> &'static [Binding] {
    match scheme {
        Scheme::Chorded => CHORDED,
        Scheme::Focus => FOCUS,
    }
}

/// The action a press of `button` means while exactly `held` modifiers are down.
pub fn action_for(scheme: Scheme, held: &[Button], button: Button) -> Option<Action> {
    table(scheme)
        .iter()
        .find(|binding| binding.button == button && binding.modifiers == held)
        .map(|binding| binding.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Scheme; 2] = [Scheme::Chorded, Scheme::Focus];

    #[test]
    fn no_chord_is_bound_twice() {
        for scheme in ALL {
            let mut seen = Vec::new();
            for binding in table(scheme) {
                let key = (binding.modifiers, binding.button);
                assert!(
                    !seen.contains(&key),
                    "{scheme:?} binds {:?}+{:?} twice",
                    binding.modifiers,
                    binding.button
                );
                seen.push(key);
            }
        }
    }

    #[test]
    fn the_tables_leave_the_sticks_alone() {
        for scheme in ALL {
            for direction in [Button::Up, Button::Down, Button::Left, Button::Right] {
                assert_eq!(
                    action_for(scheme, &[], direction),
                    Some(Action::Nudge),
                    "{scheme:?} must leave the bare direction on the pointer"
                );
                for modifier in [Button::L, Button::R] {
                    assert_eq!(
                        action_for(scheme, &[modifier], direction),
                        None,
                        "{scheme:?} must not take the camera back from the right stick"
                    );
                }
            }
            assert_eq!(action_for(scheme, &[], Button::A), Some(Action::Confirm));
            assert_eq!(
                action_for(scheme, &[], Button::B),
                Some(Action::CancelSelection)
            );
        }
    }

    #[test]
    fn r_keeps_the_force_click_and_owns_scatter_and_guard() {
        for scheme in ALL {
            assert_eq!(
                action_for(scheme, &[Button::R], Button::A),
                Some(Action::ForceFire)
            );
            assert_eq!(
                action_for(scheme, &[Button::R], Button::B),
                Some(Action::ForceMove)
            );
        }
        assert_eq!(
            action_for(Scheme::Chorded, &[], Button::X),
            Some(Action::SellMode)
        );
        assert_eq!(
            action_for(Scheme::Chorded, &[], Button::Y),
            Some(Action::RepairMode)
        );
        assert_eq!(
            action_for(Scheme::Chorded, &[Button::R], Button::X),
            Some(Action::Scatter)
        );
        assert_eq!(
            action_for(Scheme::Chorded, &[Button::R], Button::Y),
            Some(Action::Guard)
        );
    }

    #[test]
    fn every_face_button_reaches_a_team_under_both_shoulders() {
        for scheme in ALL {
            for (index, button) in [Button::A, Button::B, Button::X, Button::Y]
                .into_iter()
                .enumerate()
            {
                let slot = u8::try_from(index + 1).unwrap();
                assert_eq!(
                    action_for(scheme, &[Button::Zl], button),
                    Some(Action::TeamCreate(slot))
                );
                assert_eq!(
                    action_for(scheme, &[Button::Zr], button),
                    Some(Action::TeamSelect(slot))
                );
            }
        }
    }

    #[test]
    fn modifiers_are_never_bound_to_an_action_by_themselves() {
        for scheme in ALL {
            for button in [Button::L, Button::R, Button::Zl, Button::Zr] {
                assert_eq!(action_for(scheme, &[], button), None);
            }
        }
    }

    #[test]
    fn holding_l_speeds_the_pointer_up_without_a_chord() {
        assert_eq!(
            HELD.iter()
                .find(|(button, _)| *button == Button::L)
                .map(|(_, action)| *action),
            Some(Action::CursorSpeed)
        );
    }
}
