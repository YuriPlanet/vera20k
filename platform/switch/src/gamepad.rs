//! Two reserved gamepad schemes, as data only.
//!
//! Nothing here is wired into the frame loop. The sticks already drive the
//! pointer and the camera (`winit-horizon` reads them every frame), so they are
//! deliberately absent from these tables: only button and chord meanings are
//! being fixed here.

#![allow(dead_code)]

/// The two schemes the port plans to offer. The chosen one is not stored yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    /// Direct chords, the PlayStation Red Alert layout: the sidebar stays as it
    /// is and every extra verb is a shoulder-modifier chord.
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
    /// the coarse pointer.
    Nudge,
    /// Click at the cursor or the touch point.
    Confirm,
    CancelSelection,
    /// Normal → sell → repair → guard.
    CycleSpecialCursor,
    ToggleSidebar,
    /// Held directions move inside the sidebar grid.
    SidebarFocus,
    /// Held directions move the view from the minimap.
    MinimapFocus,
    /// Held on its own (see `HELD`), never a chord.
    CursorSpeed,
    RepeatBuild,
    Scatter,
    ForceAttack,
    ForceMove,
    Guard,
    TeamCreate(u8),
    TeamSelect(u8),
    SelectVisible,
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

/// PlayStation Red Alert's layout, mapped onto the Switch pad. Every verb rides
/// on a shoulder modifier; no sidebar or cursor redesign is needed.
pub const CHORDED: &[Binding] = &[
    bind(&[], Button::Up, Action::Nudge),
    bind(&[], Button::Down, Action::Nudge),
    bind(&[], Button::Left, Action::Nudge),
    bind(&[], Button::Right, Action::Nudge),
    bind(&[], Button::A, Action::Confirm),
    bind(&[], Button::B, Action::CancelSelection),
    bind(&[], Button::X, Action::CycleSpecialCursor),
    bind(&[], Button::Y, Action::ToggleSidebar),
    bind(&[Button::R], Button::A, Action::RepeatBuild),
    bind(&[Button::R], Button::B, Action::Scatter),
    bind(&[Button::R], Button::X, Action::ForceAttack),
    bind(&[Button::R], Button::Y, Action::ForceMove),
    bind(&[Button::Zl], Button::A, Action::TeamCreate(1)),
    bind(&[Button::Zl], Button::B, Action::TeamCreate(2)),
    bind(&[Button::Zl], Button::X, Action::TeamCreate(3)),
    bind(&[Button::Zl], Button::Y, Action::TeamCreate(4)),
    bind(&[Button::Zr], Button::A, Action::TeamSelect(1)),
    bind(&[Button::Zr], Button::B, Action::TeamSelect(2)),
    bind(&[Button::Zr], Button::X, Action::TeamSelect(3)),
    bind(&[Button::Zr], Button::Y, Action::TeamSelect(4)),
    bind(&[Button::Zl, Button::Zr], Button::A, Action::Guard),
    bind(&[Button::Zl, Button::Zr], Button::B, Action::SelectVisible),
    bind(&[], Button::Plus, Action::Exit),
];

/// Reserves the focus layout. The sidebar and minimap borrow the directions, so
/// the chords stay short; it cannot ship before those two focus modes exist.
pub const FOCUS: &[Binding] = &[
    bind(&[], Button::Up, Action::Nudge),
    bind(&[], Button::Down, Action::Nudge),
    bind(&[], Button::Left, Action::Nudge),
    bind(&[], Button::Right, Action::Nudge),
    bind(&[], Button::A, Action::Confirm),
    bind(&[], Button::B, Action::CancelSelection),
    bind(&[], Button::Y, Action::SidebarFocus),
    bind(&[], Button::X, Action::MinimapFocus),
    bind(&[Button::R], Button::A, Action::RepeatBuild),
    bind(&[Button::R], Button::B, Action::Scatter),
    bind(&[Button::R], Button::X, Action::ForceAttack),
    bind(&[Button::R], Button::Y, Action::ForceMove),
    bind(&[Button::Zl], Button::A, Action::TeamCreate(1)),
    bind(&[Button::Zl], Button::B, Action::TeamCreate(2)),
    bind(&[Button::Zl], Button::X, Action::TeamCreate(3)),
    bind(&[Button::Zl], Button::Y, Action::TeamCreate(4)),
    bind(&[Button::Zr], Button::A, Action::TeamSelect(1)),
    bind(&[Button::Zr], Button::B, Action::TeamSelect(2)),
    bind(&[Button::Zr], Button::X, Action::TeamSelect(3)),
    bind(&[Button::Zr], Button::Y, Action::TeamSelect(4)),
    bind(&[Button::Zl, Button::Zr], Button::A, Action::Guard),
    bind(&[Button::Zl, Button::Zr], Button::B, Action::SelectVisible),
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
    fn the_chorded_scheme_reaches_every_verb_without_a_focus_mode() {
        for action in [
            Action::CycleSpecialCursor,
            Action::ToggleSidebar,
            Action::RepeatBuild,
            Action::Scatter,
            Action::ForceAttack,
            Action::ForceMove,
            Action::Guard,
            Action::SelectVisible,
            Action::TeamCreate(4),
            Action::TeamSelect(4),
        ] {
            assert!(
                CHORDED.iter().any(|binding| binding.action == action),
                "{action:?} is unreachable in the chorded scheme"
            );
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
