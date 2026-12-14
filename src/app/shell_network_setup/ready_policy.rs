//! VERA's rooms with the host's Auto-ready off: a guest's game no longer
//! presses Accept for its player, who accepts with the Accept button (it
//! then reads Ready) or the ready star on its own row, and can take the
//! ready back. The host's switch rides in its options as `auto_ready`: on LAN
//! always, online only to a lobby that lists `auto_ready_option`
//! (docs/en/lobby-protocol.md "Auto-ready"). Without it the room keeps the
//! old ways ([`RoomPolicy::LEGACY`]): every guest accepts by itself.

use super::NetworkSetupProtocol;
use crate::app::match_protocol::room_policy::{ReadyMode, RoomPolicy};
use crate::app::match_runtime::session::MatchSession;
use crate::app::shell_wol::WolVisit;
use crate::ui::multiplayer_setup::SetupDialog;

/// What the room's Auto-ready keeps for the local player between frames
/// ([`NetworkSetupProtocol::ready`]).
#[derive(Debug, Clone)]
pub(super) struct ReadyState {
    /// The room's Auto-ready: the host's own switch, or what the host's
    /// options last said (missing is on).
    pub auto_ready: bool,
    /// The ready mode the room last told this guest about.
    told: Option<ReadyMode>,
    /// The host's Start sent its final settings without the switch
    /// ([`NetworkSetupProtocol::start_sent_as_auto_ready`]). If the room
    /// outlives that start, its options go out again with the switch off.
    reask: bool,
    /// Whether the room waited for this guest's own Accept at the last poll
    /// ([`accept_awaited`]).
    awaited: bool,
}

impl Default for ReadyState {
    fn default() -> Self {
        Self {
            auto_ready: true,
            told: None,
            reask: false,
            awaited: false,
        }
    }
}

impl ReadyState {
    /// The ready mode to tell the player about, once each time it changes.
    pub(super) fn tell(&mut self, mode: ReadyMode) -> Option<ReadyMode> {
        (self.told.replace(mode) != Some(mode)).then_some(mode)
    }

    /// Whether to call a player in another window for their Accept now:
    /// true once each time the wait begins while the window is in the
    /// background. A wait that begins in front (the player just joined) is
    /// kept until the player switches away, so it is not used up unseen.
    pub(super) fn await_accept(&mut self, awaited: bool, window_active: bool) -> bool {
        if window_active {
            self.awaited = false;
            return false;
        }
        let was = std::mem::replace(&mut self.awaited, awaited);
        awaited && !was
    }

    /// The host changed the settings: a guest still waited on is called
    /// again, whether or not they had accepted before.
    pub(super) fn rearm_accept_call(&mut self) {
        self.awaited = false;
    }
}

impl NetworkSetupProtocol {
    /// The host's Start published its final settings without `auto_ready`,
    /// though the switch is off: a new revision retires every ready, and
    /// these settings only resolve what the room already agreed to, so each
    /// guest's game accepts them by itself, as in any room. Guests that
    /// accept by hand would be asked for a second click, unprompted, while
    /// the host's start ran into its deadline.
    pub fn start_sent_as_auto_ready(&mut self) {
        self.ready.reask = true;
    }

    /// Once: that start ended and the room is still open (aborted, refused
    /// or timed out), so the host publishes its options again, with the
    /// switch off, and the guests accept by hand as before.
    pub fn take_ready_reask(&mut self) -> bool {
        !self.start_phase.in_progress() && std::mem::take(&mut self.ready.reask)
    }
}

/// Whether the room's options may carry the host's Auto-ready: LAN rooms
/// always, online rooms on a lobby that takes the field.
fn carries_auto_ready(wol: Option<&WolVisit>, dialog: SetupDialog) -> bool {
    !dialog.wol() || crate::app::shell_wol::lobby_auto_ready_option(wol)
}

/// How the room's guests accept, as this player's game follows it.
pub(crate) fn room_policy(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    dialog: SetupDialog,
) -> RoomPolicy {
    if carries_auto_ready(wol, dialog) {
        RoomPolicy::auto_ready(protocol.is_none_or(|protocol| protocol.ready.auto_ready))
    } else {
        RoomPolicy::LEGACY
    }
}

/// VERA's room: the local guest's Accept and ready star toggle its ready,
/// in a room whose guests do not accept by themselves.
pub(super) fn ready_toggle(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    dialog: SetupDialog,
) -> bool {
    dialog.modern
        && !dialog.host
        && protocol.is_some_and(|protocol| !protocol.quick_match && !protocol.external)
        && room_policy(wol, protocol, dialog).ready_mode != ReadyMode::Auto
}

/// Whether the host may switch its room's Auto-ready.
pub(super) fn auto_ready_switchable(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    dialog: SetupDialog,
) -> bool {
    dialog.host
        && dialog.modern
        && protocol.is_some_and(|protocol| !protocol.quick_match && !protocol.external)
        && carries_auto_ready(wol, dialog)
}

/// An online room whose guests accept by hand, as its host's game has it:
/// the switch is off and the lobby takes it (`lobby_takes_it`). Quick Match
/// never has one.
fn by_hand(protocol: &NetworkSetupProtocol, lobby_takes_it: bool) -> bool {
    !protocol.quick_match && lobby_takes_it && !protocol.ready.auto_ready
}

/// [`published_auto_ready`] for a lobby that takes the field or does not.
fn published(protocol: &NetworkSetupProtocol, lobby_takes_it: bool) -> Option<bool> {
    (by_hand(protocol, lobby_takes_it) && !protocol.start_phase.in_progress()).then_some(false)
}

/// Whether the host's online room has its guests accept by hand
/// ([`published_auto_ready`] outside a start).
pub fn hand_ready_room(wol: Option<&WolVisit>, protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| {
        by_hand(protocol, crate::app::shell_wol::lobby_auto_ready_option(wol))
    })
}

/// The host's online options' `auto_ready`: sent only while off, and only
/// to a lobby that takes it, so every other room sends the options it sent
/// before. A start under way sends none either, from its final settings
/// on: they are an Auto-ready revision
/// ([`NetworkSetupProtocol::start_sent_as_auto_ready`]).
pub fn published_auto_ready(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
) -> Option<bool> {
    published(protocol?, crate::app::shell_wol::lobby_auto_ready_option(wol))
}

/// VERA: whether to call this guest, in another window, for their own
/// Accept: the host's room has Auto-ready off and the player has not
/// accepted these settings (after joining and after each host change; a
/// Start's final settings are accepted by themselves). True once each time the
/// wait begins or the host changes the settings, and for a wait that began
/// in front, once when the player switches away
/// ([`ReadyState::await_accept`]).
pub(super) fn accept_awaited(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &MatchSession,
    dialog: SetupDialog,
    window_active: bool,
) -> bool {
    let awaited = ready_toggle(wol, protocol.as_ref(), dialog)
        && protocol.as_ref().is_some_and(|protocol| !protocol.locked)
        && super::view::accept_enabled(wol, protocol.as_ref(), session);
    protocol
        .as_mut()
        .is_some_and(|protocol| protocol.ready.await_accept(awaited, window_active))
}

/// The host's Auto-ready switch: its next options carry it to the guests,
/// and it is remembered for the host's next room.
pub(super) fn switch_auto_ready(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    room_prefs: &mut crate::app::frontend::online_owners::OnlineRoomPrefsOwner,
    dialog: SetupDialog,
) {
    if !auto_ready_switchable(wol, protocol.as_ref(), dialog) {
        return;
    }
    let Some(state) = protocol.as_mut().map(|protocol| &mut protocol.ready) else {
        return;
    };
    let on = !state.auto_ready;
    state.auto_ready = on;
    room_prefs.set_auto_ready(on);
    super::actions::queue(protocol, super::NetworkSetupRequest::PublishOptions);
}

/// The local guest's Not ready: its ready taken back, with `A0` or the
/// lobby's `ready:false`.
pub(super) fn withdraw(
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
) -> anyhow::Result<()> {
    let index = session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
        .local_player_index;
    anyhow::ensure!(!session.host(), "the host is always ready");
    if session.network_player_ready(index) {
        session.set_network_player_ready(index, false)?;
        super::actions::queue(protocol, super::NetworkSetupRequest::Ready(false));
    }
    Ok(())
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;

    #[test]
    fn missing_auto_ready_is_the_old_way() {
        assert_eq!(RoomPolicy::default(), RoomPolicy::LEGACY);
        assert!(RoomPolicy::auto_ready(true).ready_mode.automatic());
        assert!(!RoomPolicy::auto_ready(false).ready_mode.automatic());
    }

    #[test]
    fn the_ready_mode_is_told_once_per_change() {
        let mut state = ReadyState::default();
        assert_eq!(state.tell(ReadyMode::Manual), Some(ReadyMode::Manual));
        assert_eq!(state.tell(ReadyMode::Manual), None);
        assert_eq!(state.tell(ReadyMode::Auto), Some(ReadyMode::Auto));
    }

    /// Start's final settings carry no switch, and neither does anything
    /// else the host publishes while that start is under way. A start that
    /// ends in the room publishes the switch again, once.
    #[test]
    fn a_start_sends_no_switch_and_publishes_it_again_if_it_ends_in_the_room() {
        use crate::ui::multiplayer_setup::SetupFlavor;
        let mut host = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: true,
            },
            false,
        );
        assert_eq!(published(&host, true), None, "Auto-ready is on");
        assert!(!host.take_ready_reask(), "no start sent anything");
        host.set_auto_ready(false);
        assert_eq!(published(&host, true), Some(false));
        assert_eq!(published(&host, false), None, "a lobby without the field");

        // Start is submitted before its final settings are read.
        assert!(host.submit_start(Vec::new()));
        assert!(by_hand(&host, true));
        assert_eq!(published(&host, true), None);
        host.start_sent_as_auto_ready();
        assert!(!host.take_ready_reask(), "the start is still under way");
        host.abort_start();
        assert_eq!(published(&host, true), Some(false));
        assert!(host.take_ready_reask());
        assert!(!host.take_ready_reask(), "asked once");
    }

    #[test]
    fn an_awaited_accept_calls_once_each_time_it_begins() {
        let mut state = ReadyState::default();
        assert!(!state.await_accept(false, false));
        assert!(state.await_accept(true, false));
        assert!(!state.await_accept(true, false));
        assert!(!state.await_accept(false, false));
        assert!(state.await_accept(true, false));
    }

    #[test]
    fn a_wait_begun_in_front_calls_once_the_player_switches_away() {
        let mut state = ReadyState::default();
        // Joined in front: the room waits, but nobody needs calling yet.
        assert!(!state.await_accept(true, true));
        assert!(!state.await_accept(true, true));
        // Never accepted, switched away: called once.
        assert!(state.await_accept(true, false));
        assert!(!state.await_accept(true, false));
    }

    #[test]
    fn each_host_change_calls_a_guest_still_waited_on() {
        let mut state = ReadyState::default();
        assert!(state.await_accept(true, false));
        state.rearm_accept_call();
        assert!(state.await_accept(true, false));
        assert!(!state.await_accept(true, false));
    }
}
