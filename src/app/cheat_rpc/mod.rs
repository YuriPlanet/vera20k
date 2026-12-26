//! Optional local JSON-RPC 2.0 endpoint driven by the offline Cheat Panel.
//!
//! The panel owns an explicit on/off switch; while enabled, a loopback-only
//! listener accepts authenticated requests from an LLM or a streaming
//! middleware. Parsing and admission happen on the game thread so the network
//! threads never reach `Simulation`.

pub mod http;
pub mod protocol;
pub mod query;

#[cfg(all(test, tests_app_leaf))]
#[path = "tests.rs"]
mod tests;

pub use http::CheatRpcServer;

/// Single owner of the optional Cheat Panel RPC listener and its
/// per-match auto-start acknowledgement. Stored in `MatchState` and serviced
/// by `app::cheat_panel_runtime`.
#[derive(Default)]
pub struct CheatRpcOwner {
    #[cfg(not(target_arch = "wasm32"))]
    server: Option<CheatRpcServer>,
    auto_start_disabled: bool,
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

    pub fn endpoint_url(&self) -> Option<&str> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.server.as_ref().map(CheatRpcServer::endpoint_url)
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    pub fn auto_start_disabled(&self) -> bool {
        self.auto_start_disabled
    }

    pub fn disable_auto_start(&mut self) {
        self.auto_start_disabled = true;
    }

    /// Start on a loopback OS-assigned port, returning the token-bearing URL.
    /// The URL is also printed to the local terminal and written to
    /// `logs/cheat-rpc-url.txt` so a double-clicked launch can still read it.
    pub fn start(&mut self) -> Result<String, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(server) = &self.server {
                return Ok(server.endpoint_url().to_owned());
            }
            let server = CheatRpcServer::start("127.0.0.1:0".parse().expect("loopback address"))
                .map_err(|error| error.to_string())?;
            let url = server.endpoint_url().to_owned();
            let directory = std::path::Path::new("logs");
            if let Err(error) = std::fs::create_dir_all(directory)
                .and_then(|_| std::fs::write(directory.join("cheat-rpc-url.txt"), format!("{url}\n")))
            {
                log::warn!("Cheat RPC URL file unavailable: {error}");
            }
            eprintln!("Cheat RPC endpoint: {url}");
            self.server = Some(server);
            Ok(url)
        }
        #[cfg(target_arch = "wasm32")]
        {
            Err("unsupported on wasm".to_owned())
        }
    }

    pub fn stop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.server.take().is_some() {
                // The token-bearing URL is a bearer credential: remove the
                // local file when the endpoint stops.
                let _ = std::fs::remove_file(std::path::Path::new("logs/cheat-rpc-url.txt"));
            }
        }
    }

    pub fn drain_calls(&self) -> Vec<protocol::RpcCall> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.server
                .as_ref()
                .map(CheatRpcServer::drain_calls)
                .unwrap_or_default()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Vec::new()
        }
    }
}
