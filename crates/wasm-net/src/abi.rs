//! ABI constants, import allowlists, and load-time validation for `vera:net@1.0`.

pub const NET_IMPORT_MODULE: &str = "vera:net@1.0";
pub const WASI_PREVIEW1_MODULE: &str = "wasi_snapshot_preview1";

/// Errno-style negative status codes returned by `vera:net@1.0` host imports.
pub mod errno {
    pub const OK: i32 = 0;
    pub const EPERM: i32 = -1;
    pub const EAGAIN: i32 = -11;
    pub const EACCES: i32 = -13;
    pub const EINVAL: i32 = -22;
    pub const EMFILE: i32 = -24;
    pub const ECONNRESET: i32 = -104;
    pub const ETIMEDOUT: i32 = -110;
    pub const ENOSYS: i32 = -38;
}

/// Allowed `vera:net@1.0` host imports.
pub const NET_IMPORTS: &[&str] = &[
    "udp_bind",
    "udp_local_addr",
    "udp_send_to",
    "udp_recv_from",
    "udp_close",
    "tcp_connect",
    "tcp_poll_ready",
    "tcp_read",
    "tcp_write",
    "tcp_close",
    "game_deliver_datagram",
    "game_poll_outbound",
    "net_wait",
    "net_set_share_address",
    "net_report_status",
];

/// Minimal `wasi_snapshot_preview1` imports permitted for Go `GOOS=wasip1` runtime boot.
/// Runtime calls (clock, random, poll, stdio log, empty args/env, yield, exit) work;
/// the static fs/fd imports emitted by Go's stdlib init are stubbed to return
/// `EBADF`/`ENOSYS`/`ENOENT` with zero real filesystem access.
pub const WASI_ALLOWED_IMPORTS: &[&str] = &[
    "clock_time_get",
    "random_get",
    "poll_oneoff",
    "fd_write",
    "args_sizes_get",
    "args_get",
    "environ_sizes_get",
    "environ_get",
    "sched_yield",
    "proc_exit",
];

/// Static `wasi_snapshot_preview1` fs/fd imports emitted by Go 1.27's `wasip1`
/// stdlib (`os`/`syscall` init) that are always stubbed to error codes (no host
/// filesystem access).
pub const WASI_STUBBED_IMPORTS: &[&str] = &[
    "fd_close",
    "fd_fdstat_get",
    "fd_fdstat_set_flags",
    "fd_filestat_get",
    "fd_prestat_dir_name",
    "fd_prestat_get",
    "fd_read",
    "fd_readdir",
    "fd_sync",
    "path_filestat_get",
    "path_open",
    "path_readlink",
    "path_remove_directory",
    "path_rename",
    "path_unlink_file",
    "sock_shutdown",
];

/// Validate that a `net.wasm` module imports only from the allowed `vera:net@1.0`
/// and minimal `wasi_snapshot_preview1` surfaces.
pub fn validate_module_imports(wasm_bytes: &[u8]) -> Result<(), String> {
    use wasmparser::{Parser, Payload};

    for payload in Parser::new(0).parse_all(wasm_bytes) {
        let payload = payload.map_err(|err| format!("invalid wasm module: {err}"))?;
        if let Payload::ImportSection(reader) = payload {
            for import in reader.into_imports() {
                let import = import.map_err(|err| format!("invalid wasm import: {err}"))?;
                let allowed = match import.module {
                    NET_IMPORT_MODULE => NET_IMPORTS.contains(&import.name),
                    WASI_PREVIEW1_MODULE => {
                        WASI_ALLOWED_IMPORTS.contains(&import.name)
                            || WASI_STUBBED_IMPORTS.contains(&import.name)
                    }
                    _ => false,
                };
                if !allowed {
                    return Err(format!(
                        "disallowed import {}::{} in net.wasm",
                        import.module, import.name
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Encode the 12-byte header written by `game_poll_outbound`:
/// `[peer_v4: u32 BE][src_port: u16 LE][dst_port: u16 LE][flags: u32 LE]`.
pub fn encode_outbound_header(peer_v4: u32, src_port: u16, dst_port: u16, flags: u32) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..4].copy_from_slice(&peer_v4.to_be_bytes());
    out[4..6].copy_from_slice(&src_port.to_le_bytes());
    out[6..8].copy_from_slice(&dst_port.to_le_bytes());
    out[8..12].copy_from_slice(&flags.to_le_bytes());
    out
}
