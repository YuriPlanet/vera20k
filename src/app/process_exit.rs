//! How the process leaves: a closing game waits for its network goodbyes
//! (`App::poll_network_goodbye`), a browser launch closes its network owners
//! before the engine exits (`App::poll_browser_exit`), and a copy that asked
//! for a fresh start starts the next one once it is gone (`app::restart`).

use crate::app::restart::Restart;
use crate::util::time::Instant;

/// The process's exit, while it waits on the network.
#[derive(Default)]
pub(crate) struct ProcessExit {
    /// The game is closing and waits until this for its network goodbyes
    /// (`App::poll_network_goodbye`).
    goodbye_deadline: Option<Instant>,
    /// Browser launch is closing its network owners before engine exit.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    browser_exit_pending: bool,
    /// The fresh start the Mods page or the edition switch asked for. Kept
    /// to the end of the run, when the event loop's exit hands it to
    /// `entry::finish` (`App::finish_run`).
    restart: Option<Restart>,
}

impl ProcessExit {
    /// Start the game again once this copy has shut down. The caller then
    /// leaves the way Exit Game does.
    pub(crate) fn ask_restart(&mut self, restart: Restart) {
        self.restart = Some(restart);
    }

    /// The fresh start asked for, for `entry::finish` once the event loop
    /// has ended.
    pub(crate) fn take_restart(&mut self) -> Option<Restart> {
        self.restart.take()
    }

    /// The window is closed: wait for the network goodbyes until `deadline`.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn begin_goodbye(&mut self, deadline: Instant) {
        self.goodbye_deadline = Some(deadline);
    }

    /// When the wait for the network goodbyes ends, while the game waits.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn goodbye_deadline(&self) -> Option<Instant> {
        self.goodbye_deadline
    }

    /// The closing game waits for its network goodbyes.
    pub(crate) fn saying_goodbye(&self) -> bool {
        self.goodbye_deadline.is_some()
    }

    /// The browser launch begins closing its network owners.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn begin_browser_exit(&mut self) {
        self.browser_exit_pending = true;
    }

    /// The browser launch is closing its network owners before engine exit;
    /// never on the desktop.
    pub(crate) fn browser_exit_pending(&self) -> bool {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let pending = self.browser_exit_pending;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let pending = false;
        pending
    }
}
