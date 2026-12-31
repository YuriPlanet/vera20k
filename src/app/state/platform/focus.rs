//! Whether the game window is in front and visible, and the player's
//! attention while it is not.
//!
//! Presentation-only: never serialized or read by the deterministic
//! simulation.

use winit::window::UserAttentionType;

use super::PlatformState;

/// The window's foreground activation and visibility.
pub struct WindowFocus {
    /// Whether this application currently owns the foreground.
    ///
    /// gamemd tracks the same edge-triggered byte from `WM_ACTIVATEAPP` and
    /// parks its main tick in a sleep-and-network-only loop while it is clear:
    /// the frame counter, input, AI, map logic and per-tick update all stop.
    /// Only the message pump keeps running. Starts true — a window that never
    /// reports an activation edge must keep running. Whether a clear flag
    /// freezes the match is `focus_freeze_active`; input admission and the
    /// `WM_ACTIVATEAPP` audio-output gate read this flag directly.
    window_active: bool,
    /// The dashboard can keep an offline match active without taking
    /// keyboard, scrolling or pointer ownership away from its own window.
    dashboard_active: bool,
    /// Recheck X11 input focus while a keyboard grab masks real focus events.
    #[cfg(target_os = "linux")]
    x11_focus_recheck: Option<crate::util::time::Instant>,
    /// `[VERA] PauseOnFocusLoss`: whether a deactivated window freezes
    /// the match the way native does. Off, the match runs on in the background.
    pause_on_focus_loss: bool,
    /// Whether the window has no visible surface — minimised, or occluded on
    /// the platforms that report occlusion.
    ///
    /// Windows never emits `WindowEvent::Occluded` (winit only raises it from
    /// the iOS, X11, macOS and Web backends); a minimise arrives there as a
    /// zero-sized `Resized` instead. Both signals feed this flag, so the redraw
    /// loop parks on every platform.
    window_hidden: bool,
    /// Whether [`PlatformState::request_attention`] asked for the player's
    /// attention since the window was last active, so the regain edge clears
    /// it: X11 keeps its urgency hint until then.
    attention_requested: bool,
    /// Whether [`PlatformState::bring_to_front`] restored a hidden window
    /// that still owes its focus request: Windows raises a window only once
    /// it is restored, so the un-hide edge asks again.
    front_requested: bool,
}

impl WindowFocus {
    pub(super) fn new(pause_on_focus_loss: bool) -> Self {
        Self {
            window_active: true,
            dashboard_active: false,
            #[cfg(target_os = "linux")]
            x11_focus_recheck: None,
            pause_on_focus_loss,
            window_hidden: false,
            attention_requested: false,
            front_requested: false,
        }
    }

    /// Whether the battlefield itself may receive input.
    pub fn window_active(&self) -> bool {
        self.window_active
    }

    pub fn set_dashboard_active(&mut self, active: bool) {
        self.dashboard_active = active;
    }

    /// Both windows belong to the same match for simulation, audio and radar.
    pub fn application_active(&self) -> bool {
        self.window_active || self.dashboard_active
    }

    /// Whether the window has no visible surface.
    pub fn window_hidden(&self) -> bool {
        self.window_hidden
    }

    /// `[VERA] PauseOnFocusLoss`.
    pub fn pauses_on_focus_loss(&self) -> bool {
        self.pause_on_focus_loss
    }

    /// Take one foreground-activation edge: true when it changes the stored
    /// flag. gamemd handles `WM_ACTIVATEAPP` edge-triggered: it compares the
    /// new value against the stored one and does nothing when it is unchanged.
    pub fn activation_edge(&mut self, active: bool) -> bool {
        if self.window_active == active {
            return false;
        }
        self.window_active = active;
        true
    }

    /// Take one visibility edge: true when it changes the stored flag.
    pub fn visibility_edge(&mut self, hidden: bool) -> bool {
        if self.window_hidden == hidden {
            return false;
        }
        self.window_hidden = hidden;
        true
    }

    pub fn movie_activity(
        &self,
        session: Option<crate::app::session_types::SessionMode>,
    ) -> crate::app::movie_playback::MovieActivity {
        crate::app::movie_playback::MovieActivity::for_window(
            self.window_active,
            self.window_hidden,
            self.pause_on_focus_loss,
            session,
        )
    }

    /// When a focus loss that an X11 keyboard grab may have masked is
    /// checked again ([`PlatformState::defer_x11_focus_loss`]).
    #[cfg(target_os = "linux")]
    pub fn x11_focus_recheck(&self) -> Option<crate::util::time::Instant> {
        self.x11_focus_recheck
    }

    /// Whether the deferred focus loss is due: a due one is taken, and the
    /// caller runs the ordinary focus handler for it.
    #[cfg(target_os = "linux")]
    pub fn take_due_x11_focus_recheck(&mut self) -> bool {
        let due = self
            .x11_focus_recheck
            .is_some_and(|deadline| deadline <= crate::util::time::Instant::now());
        if due {
            self.x11_focus_recheck = None;
        }
        due
    }
}

impl PlatformState {
    /// VERA's own (gamemd never flashes its window): while another
    /// application is in front, flash the taskbar button (Windows), bounce
    /// the Dock icon (macOS) or mark the window urgent (X11, Wayland), so a
    /// player waiting in the background sees that their game needs them.
    /// `until_back` keeps the Dock icon bouncing until the player returns;
    /// otherwise it bounces once. Presentation-only.
    pub fn request_attention(&mut self, until_back: bool) {
        if self.focus.window_active {
            return;
        }
        let kind = if until_back {
            UserAttentionType::Critical
        } else {
            UserAttentionType::Informational
        };
        log::info!("Asked for the player's attention ({kind:?})");
        self.window.request_user_attention(Some(kind));
        self.focus.attention_requested = true;
    }

    /// VERA's own (gamemd never raises its window): a match is about to
    /// start, so restore a minimised window and bring it to the front with
    /// input focus. Window systems may refuse to hand over the foreground
    /// (Wayland, X11 window managers that prevent focus stealing, the
    /// browser); the attention request ([`Self::request_attention`]) stays
    /// asked until the player is back. Presentation-only.
    pub fn bring_to_front(&mut self) {
        if self.focus.window_active && !self.focus.window_hidden {
            return;
        }
        log::info!("Bringing the game window to the front");
        self.request_attention(true);
        if self.focus.window_hidden {
            self.window.set_minimized(false);
            self.focus.front_requested = true;
        }
        self.window.focus_window();
    }

    /// The window is visible again: finish a [`Self::bring_to_front`] that
    /// had to restore it first.
    pub fn window_shown(&mut self) {
        if std::mem::take(&mut self.focus.front_requested) && !self.focus.window_active {
            self.window.focus_window();
        }
    }

    /// The window is active again: drop a request the window system keeps.
    pub fn clear_attention(&mut self) {
        self.focus.front_requested = false;
        if std::mem::take(&mut self.focus.attention_requested) {
            self.window.request_user_attention(None);
        }
    }

    /// Take one X11 focus edge before the ordinary handler: true when it is
    /// a loss to drop for now. X11 global shortcuts grab the keyboard. Winit
    /// sends `Focused(false)` for that grab and suppresses another loss if
    /// real focus moves before the grab ends, so a loss while X11 still gives
    /// the window input focus is checked again 100 ms on. Every edge drops a
    /// recheck still pending.
    #[cfg(target_os = "linux")]
    pub fn defer_x11_focus_loss(&mut self, active: bool) -> bool {
        self.focus.x11_focus_recheck = None;
        if !active && self.focus.window_active && self.window.has_x11_input_focus() {
            self.focus.x11_focus_recheck =
                Some(crate::util::time::Instant::now() + std::time::Duration::from_millis(100));
            return true;
        }
        false
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::WindowFocus;

    #[test]
    fn viewer_gifts_focus_keeps_the_match_running_but_never_claims_game_input() {
        let mut focus = WindowFocus::new(true);
        assert!(focus.application_active());
        focus.activation_edge(false);
        assert!(!focus.application_active());
        focus.set_dashboard_active(true);
        assert!(focus.application_active());
        assert!(!focus.window_active());
        focus.set_dashboard_active(false);
        assert!(!focus.application_active());
        focus.activation_edge(true);
        focus.set_dashboard_active(true);
        focus.set_dashboard_active(false);
        assert!(focus.application_active() && focus.window_active());
    }
}
