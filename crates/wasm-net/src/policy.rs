//! Capability policy and SHA-256 consent validation for `net.wasm` transports.

use std::net::{IpAddr, SocketAddr};

/// Default upper bound on simultaneous OS UDP + TCP handles per transport module.
pub const MAX_OPEN_SOCKETS: usize = 32;
/// Default maximum raw game datagram payload size admitted across `vera:net@1.0`.
pub const MAX_GAME_DATAGRAM_BYTES: usize = 2048;
/// Default maximum linear memory (128 MiB) for Go `wasip1` + gVisor netstack modules.
pub const MAX_LINEAR_MEMORY_BYTES: usize = 128 * 1024 * 1024;
/// Maximum UTF-8 bytes for a published share address (e.g. `tcomFw...`).
pub const MAX_SHARE_ADDRESS_BYTES: usize = 512;
/// Maximum bytes logged from a single WASI `fd_write` or `net_report_status`.
pub const MAX_LOG_LINE_BYTES: usize = 4096;

/// Runtime security policy applied to every `vera:net@1.0` host call.
#[derive(Debug, Clone)]
pub struct NetPolicy {
    pub allow_loopback: bool,
    pub max_open_sockets: usize,
    pub max_game_datagram_bytes: usize,
    pub max_linear_memory_bytes: usize,
}

impl Default for NetPolicy {
    fn default() -> Self {
        Self {
            allow_loopback: false,
            max_open_sockets: MAX_OPEN_SOCKETS,
            max_game_datagram_bytes: MAX_GAME_DATAGRAM_BYTES,
            max_linear_memory_bytes: MAX_LINEAR_MEMORY_BYTES,
        }
    }
}

impl NetPolicy {
    /// Reject loopback destinations (`127.0.0.0/8`, `::1`, `localhost`) unless
    /// explicitly enabled for local test fixtures.
    pub fn check_host(&self, host: &str) -> bool {
        if self.allow_loopback {
            return true;
        }
        let trimmed = host.trim().trim_matches(|c| c == '[' || c == ']');
        if trimmed.eq_ignore_ascii_case("localhost")
            || trimmed.to_ascii_lowercase().ends_with(".localhost")
        {
            return false;
        }
        if let Ok(ip) = trimmed.parse::<IpAddr>() {
            return self.check_ip(ip);
        }
        true
    }

    pub fn check_ip(&self, ip: IpAddr) -> bool {
        if self.allow_loopback {
            return true;
        }
        !ip.is_loopback()
    }

    pub fn check_addr(&self, addr: SocketAddr) -> bool {
        self.check_ip(addr.ip())
    }
}

/// Checks whether a stored consent digest matches the current `net.wasm` bytes.
pub fn consent_matches(stored_sha256: Option<&str>, current_sha256: &str) -> bool {
    stored_sha256.is_some_and(|saved| saved.eq_ignore_ascii_case(current_sha256))
}
