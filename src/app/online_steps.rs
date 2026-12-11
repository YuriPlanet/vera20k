//! Transitional shell/service step vocabulary for online pages until the
//! online layer untangles its deferred shell-exit continuations.

use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::shell_driver::ShellExitThen;

/// What an input handler or poll asks its entry point to run, at the point it
/// returned (`App::apply_step`).
#[must_use = "a step runs only when App::apply_step applies it"]
pub(crate) enum ClientStep {
    RoomNotice(&'static str),
    CloseReplays,
    WatchReplay(ShellSlideKind),
    ReturnToReplays,
    StartNetworkGame(crate::ui::multiplayer_setup::SetupDialog, u32),
    /// Leave the active network setup dialog and reopen its service lobby.
    LeaveSetup(crate::ui::multiplayer_setup::SetupDialog),
    /// `leave_shell_dialog(kind, then)`: slide out, run `then` when the slide ends.
    Leave(ShellSlideKind, ShellExitThen),
    /// A route change or rebuild step that runs at once.
    Now(ShellExitThen),
}

/// One thing a transport service's translator would have applied, in its
/// order (`App::apply_service_steps`).
#[must_use = "a step runs only when App::apply_service_steps applies it"]
pub(crate) enum ServiceStep {
    /// `shell_network_setup::service_event(event)`: its error stops the list.
    Setup(crate::app::shell_network_setup::NetworkSetupEvent),
    /// A page step or a rebuild step (`App::apply_step`).
    Client(ClientStep),
}
