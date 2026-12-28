//! Optional local JSON-RPC 2.0 endpoint driven by the offline Cheat Panel.
//!
//! The panel owns an explicit on/off switch; while enabled, a loopback-only
//! listener accepts authenticated requests from an LLM or a streaming
//! middleware. Parsing and admission happen on the game thread so the network
//! threads never reach `Simulation`.

/// Desktop builds can hand the token to the player through the system clipboard.
pub const SUPPORTED: bool = cfg!(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
));

#[cfg(not(target_arch = "wasm32"))]
mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod protocol;
#[cfg(not(target_arch = "wasm32"))]
pub mod query;

#[cfg(all(test, tests_app_leaf, not(target_arch = "wasm32")))]
#[path = "tests.rs"]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
use http::CheatRpcServer;

/// Single owner of the optional Cheat Panel RPC listener and its
/// per-match auto-start acknowledgement. Stored in `MatchState` and serviced
/// by `app::cheat_panel_runtime`.
#[derive(Default)]
pub struct CheatRpcOwner {
    #[cfg(not(target_arch = "wasm32"))]
    server: Option<CheatRpcServer>,
    auto_start_disabled: bool,
    copy_requested: bool,
}

impl CheatRpcOwner {
    pub fn is_running(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.server.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    pub fn endpoint(&self) -> Option<std::net::SocketAddr> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.server.as_ref().map(CheatRpcServer::addr)
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    /// A failed accept loop can leave a server handle behind. Retire its
    /// address and outstanding copy request until the player starts again.
    pub fn retire_exited_listener(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self
            .server
            .as_ref()
            .is_some_and(CheatRpcServer::listener_exited)
        {
            self.stop();
            self.disable_auto_start();
            return true;
        }
        false
    }

    pub fn auto_start_disabled(&self) -> bool {
        self.auto_start_disabled
    }

    pub fn disable_auto_start(&mut self) {
        self.auto_start_disabled = true;
    }

    /// Starting the listener never publishes its credential.
    pub fn start(&mut self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if SUPPORTED {
            if self.server.is_none() {
                let addr = (std::net::Ipv4Addr::LOCALHOST, 0).into();
                self.server = Some(CheatRpcServer::start(addr).map_err(|error| error.to_string())?);
            }
            return Ok(());
        }
        Err("local RPC requires desktop clipboard support".into())
    }

    pub fn stop(&mut self) {
        self.copy_requested = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.server = None;
        }
    }

    /// A click authorizes one copy from this listener, on the event loop.
    pub fn request_token_copy(&mut self) {
        self.copy_requested = self.is_running();
    }

    pub fn copy_token_if_requested(&mut self, copy: impl FnOnce(&str) -> bool) -> Option<bool> {
        if !std::mem::take(&mut self.copy_requested) {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Some(copy(&self.server.as_ref()?.token()))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = copy;
            None
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn drain_calls(&self) -> Vec<protocol::RpcCall> {
        self.server
            .as_ref()
            .map(CheatRpcServer::drain_calls)
            .unwrap_or_default()
    }
}
