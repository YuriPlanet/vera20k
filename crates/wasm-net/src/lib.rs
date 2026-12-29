//! Transport-agnostic Wasm network transport plugin host (`vera:net@1.0`).
//!
//! Runs a mod-supplied `net.wasm` on a dedicated worker thread using Wasmtime 51
//! (Cranelift on Windows/Linux, Pulley on hardened macOS) with epoch interruption
//! on shutdown. Completely separate from `vera20k-wasm-ext`'s
//! deterministic `rules.wasm`/`ui.wasm` simulation sandbox.

pub mod abi;
pub mod policy;

#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::collections::HashMap;
use std::io;
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::io::{Read, Write};
use std::net::Ipv4Addr;
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::net::{Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::sync::mpsc::TryRecvError;
use std::sync::mpsc::{self, Receiver, SyncSender};
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::thread;
use std::thread::JoinHandle;
#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use policy::NetPolicy;

/// Virtual IPv4 subnet reserved for pluggable Wasm transport peers (`10.200.0.0/16`).
pub const VIRTUAL_NET_PREFIX_A: u8 = 10;
pub const VIRTUAL_NET_PREFIX_B: u8 = 200;

/// Returns `true` when `ip` lies in `10.200.0.0/16`.
pub fn is_virtual_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == VIRTUAL_NET_PREFIX_A && octets[1] == VIRTUAL_NET_PREFIX_B
}

/// One raw VERA20K datagram exchanged between `UdpIo` and `net.wasm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDatagram {
    pub peer: Ipv4Addr,
    pub src_port: u16,
    pub dst_port: u16,
    pub payload: Vec<u8>,
}

/// Current lifecycle state published by a `net.wasm` worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetTransportStatus {
    Idle,
    Bootstrapping,
    Ready { share_address: String },
    Error(String),
}

enum ControlCmd {
    StartHost {
        primary_port: u16,
        alternate_port: u16,
    },
    Connect {
        address: String,
        reply: mpsc::Sender<Result<Ipv4Addr, String>>,
    },
    Stop,
}

/// Shared non-blocking datagram channel handle between `UdpIo` and the
/// `wasm-net-transport` worker thread.
pub struct NetTransportIo {
    outbound_tx: Mutex<SyncSender<NetDatagram>>,
    inbound_rx: Mutex<Receiver<NetDatagram>>,
}

impl std::fmt::Debug for NetTransportIo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetTransportIo").finish_non_exhaustive()
    }
}

impl NetTransportIo {
    pub fn try_send(&self, packet: NetDatagram) -> io::Result<()> {
        let tx = self
            .outbound_tx
            .lock()
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        match tx.try_send(packet) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err(io::Error::from(io::ErrorKind::ConnectionAborted))
            }
        }
    }

    pub fn try_recv(&self) -> Option<NetDatagram> {
        self.inbound_rx.lock().ok()?.try_recv().ok()
    }
}

/// Running handle for a mod-provided `net.wasm` transport worker thread.
pub struct NetTransportHandle {
    control_tx: SyncSender<ControlCmd>,
    io: Arc<NetTransportIo>,
    status: Arc<Mutex<NetTransportStatus>>,
    stop_flag: Arc<AtomicBool>,
    interrupt: Arc<dyn Fn() + Send + Sync>,
    worker: Option<JoinHandle<()>>,
}

impl NetTransportHandle {
    /// Validate and spawn a `net.wasm` transport worker thread.
    pub fn spawn(wasm_bytes: Vec<u8>, policy: NetPolicy) -> Result<Self, String> {
        abi::validate_module_imports(&wasm_bytes)?;
        #[cfg(not(any(
            target_os = "wasi",
            target_os = "horizon",
            all(target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            spawn_native(wasm_bytes, policy)
        }
        #[cfg(any(
            target_os = "wasi",
            target_os = "horizon",
            all(target_arch = "wasm32", target_os = "unknown")
        ))]
        {
            let _ = (wasm_bytes, policy);
            Err("net.wasm transports are not supported on this platform".into())
        }
    }

    pub fn status(&self) -> NetTransportStatus {
        if self.worker.is_none() {
            return NetTransportStatus::Idle;
        }
        self.status
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| NetTransportStatus::Error("status lock poisoned".into()))
    }

    pub fn share_address(&self) -> Option<String> {
        match self.status() {
            NetTransportStatus::Ready { share_address } => Some(share_address),
            _ => None,
        }
    }

    pub fn start_host(&self, primary_port: u16, alternate_port: u16) -> Result<(), String> {
        self.control_tx
            .try_send(ControlCmd::StartHost {
                primary_port,
                alternate_port,
            })
            .map_err(|_| "net transport worker is not accepting commands".into())
    }

    pub fn connect(&self, address: String) -> Result<Receiver<Result<Ipv4Addr, String>>, String> {
        let (reply, rx) = mpsc::channel();
        self.control_tx
            .try_send(ControlCmd::Connect { address, reply })
            .map_err(|_| String::from("net transport worker is not accepting commands"))?;
        Ok(rx)
    }

    pub fn io(&self) -> Arc<NetTransportIo> {
        Arc::clone(&self.io)
    }

    pub fn send_datagram(&self, packet: NetDatagram) -> bool {
        self.io.try_send(packet).is_ok()
    }

    pub fn recv_datagram(&self) -> Option<NetDatagram> {
        self.io.try_recv()
    }

    fn request_stop(&self) {
        if self.worker.is_some() {
            self.stop_flag.store(true, Ordering::Release);
            let _ = self.control_tx.try_send(ControlCmd::Stop);
            (self.interrupt)();
        }
    }

    /// Wait for termination when the caller needs a synchronous shutdown.
    /// A system lookup or connection can still be in progress.
    pub fn stop(&mut self) {
        self.request_stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for NetTransportHandle {
    fn drop(&mut self) {
        // A lobby closes on the game thread. The worker owns its sockets
        // and store, and can finish an outstanding system call on its own.
        self.request_stop();
    }
}

#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
fn wasm_cache_key(bytes: &[u8]) -> (usize, u64, u64) {
    let mut fnv: u64 = 0xcbf2_9ce4_8422_2325;
    let mut djb: u64 = 5381;
    for &b in bytes {
        fnv ^= u64::from(b);
        fnv = fnv.wrapping_mul(0x0000_0100_0000_01b3);
        djb = djb.wrapping_mul(33).wrapping_add(u64::from(b));
    }
    (bytes.len(), fnv, djb)
}

#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
fn compiled_module_cache() -> &'static Mutex<Option<((usize, u64, u64), wasmtime::Engine, wasmtime::Module)>> {
    static CACHE: OnceLock<Mutex<Option<((usize, u64, u64), wasmtime::Engine, wasmtime::Module)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

#[cfg(not(any(
    target_os = "wasi",
    target_os = "horizon",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
fn spawn_native(wasm_bytes: Vec<u8>, policy: NetPolicy) -> Result<NetTransportHandle, String> {
    use wasmtime::{Caller, Config, Engine, Linker, Module, Store};

    let cache_key = wasm_cache_key(&wasm_bytes);
    let cached = compiled_module_cache()
        .lock()
        .ok()
        .and_then(|guard| {
            guard.as_ref().and_then(|(k, eng, modu)| {
                (*k == cache_key).then(|| (eng.clone(), modu.clone()))
            })
        });

    let (engine, cached_module) = if let Some((eng, modu)) = cached {
        (eng, Some(modu))
    } else {
        let mut config = Config::new();
        config.epoch_interruption(true);
        #[cfg(target_os = "macos")]
        {
            config
                .target("pulley64")
                .map_err(|e| format!("pulley target error: {e}"))?;
        }
        let eng = Engine::new(&config).map_err(|e| format!("wasmtime engine error: {e}"))?;
        (eng, None)
    };

    let (control_tx, control_rx) = mpsc::sync_channel::<ControlCmd>(64);
    let (outbound_tx, outbound_rx) = mpsc::sync_channel::<NetDatagram>(4096);
    let (inbound_tx, inbound_rx) = mpsc::sync_channel::<NetDatagram>(4096);
    let status = Arc::new(Mutex::new(NetTransportStatus::Bootstrapping));
    let stop_flag = Arc::new(AtomicBool::new(false));

    let engine_for_interrupt = engine.clone();
    let interrupt = Arc::new(move || {
        engine_for_interrupt.increment_epoch();
    });

    let status_worker = Arc::clone(&status);
    let stop_worker = Arc::clone(&stop_flag);
    let start_instant = Instant::now();

    let worker = thread::Builder::new()
        .name("wasm-net-transport".into())
        .spawn(move || {
            let module = if let Some(m) = cached_module {
                log::info!(target: "net_transport", "Reused cached compiled net.wasm module");
                m
            } else {
                log::info!(
                    target: "net_transport",
                    "Compiling net.wasm ({:.1} MiB) on background worker thread",
                    wasm_bytes.len() as f64 / (1024.0 * 1024.0)
                );
                let compile_start = Instant::now();
                match Module::new(&engine, &wasm_bytes) {
                    Ok(m) => {
                        log::info!(
                            target: "net_transport",
                            "Compiled net.wasm in {} ms",
                            compile_start.elapsed().as_millis()
                        );
                        if let Ok(mut guard) = compiled_module_cache().lock() {
                            *guard = Some((cache_key, engine.clone(), m.clone()));
                        }
                        m
                    }
                    Err(e) => {
                        let msg = format!("wasm compile error: {e}");
                        log::warn!(target: "net_transport", "{msg}");
                        if let Ok(mut st) = status_worker.lock() {
                            *st = NetTransportStatus::Error(msg);
                        }
                        return;
                    }
                }
            };
            drop(wasm_bytes);
            if stop_worker.load(Ordering::Acquire) {
                return;
            }
            struct HostState {
                policy: NetPolicy,
                limits: wasmtime::StoreLimits,
                next_handle: i32,
                udp: HashMap<i32, UdpSocket>,
                tcp: HashMap<i32, TcpStream>,
                tcp_read_buf: Vec<u8>,
                udp_recv_buf: Vec<u8>,
                did_io: bool,
                outbound_rx: Receiver<NetDatagram>,
                inbound_tx: SyncSender<NetDatagram>,
                status: Arc<Mutex<NetTransportStatus>>,
                start_instant: Instant,
                stop_flag: Arc<AtomicBool>,
            }

            impl HostState {
                fn open_sockets(&self) -> usize {
                    self.udp.len() + self.tcp.len()
                }
            }

            fn read_mem(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32) -> Option<Vec<u8>> {
                if ptr < 0 || len < 0 {
                    return None;
                }
                let mem = caller.get_export("memory")?.into_memory()?;
                let start = ptr as usize;
                let end = start.checked_add(len as usize)?;
                let data = mem.data(&*caller);
                data.get(start..end).map(|s| s.to_vec())
            }

            fn write_mem(caller: &mut Caller<'_, HostState>, ptr: i32, bytes: &[u8]) -> bool {
                if ptr < 0 {
                    return false;
                }
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return false;
                };
                let start = ptr as usize;
                let Some(end) = start.checked_add(bytes.len()) else {
                    return false;
                };
                let data = mem.data_mut(caller);
                let Some(dst) = data.get_mut(start..end) else {
                    return false;
                };
                dst.copy_from_slice(bytes);
                true
            }

            let mut linker = Linker::<HostState>::new(&engine);

            // --- vera:net@1.0 ---
            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "udp_bind",
                |mut caller: Caller<'_, HostState>, family: i32, port: i32| -> i32 {
                    if caller.data().stop_flag.load(Ordering::Acquire)
                        || (port != 0 && !(1024..=65535).contains(&port))
                    {
                        return abi::errno::EACCES;
                    }
                    let state = caller.data_mut();
                    if state.open_sockets() >= state.policy.max_open_sockets {
                        return abi::errno::EMFILE;
                    }
                    let bind_addr = match family {
                        4 => SocketAddr::from((Ipv4Addr::UNSPECIFIED, port as u16)),
                        6 => SocketAddr::from((Ipv6Addr::UNSPECIFIED, port as u16)),
                        _ => return abi::errno::EINVAL,
                    };
                    let Ok(socket) = UdpSocket::bind(bind_addr) else {
                        return abi::errno::EPERM;
                    };
                    if socket.set_nonblocking(true).is_err() {
                        return abi::errno::EPERM;
                    }
                    let h = state.next_handle;
                    state.next_handle = state.next_handle.saturating_add(1);
                    state.udp.insert(h, socket);
                    h
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "udp_local_addr",
                |mut caller: Caller<'_, HostState>, handle: i32, out_ptr: i32, out_cap: i32| -> i32 {
                    let Some(local) = caller
                        .data()
                        .udp
                        .get(&handle)
                        .and_then(|s| s.local_addr().ok())
                    else {
                        return abi::errno::EINVAL;
                    };
                    let resolved = match local {
                        SocketAddr::V4(v4) if v4.ip().is_unspecified() => {
                            let lan_ip = UdpSocket::bind("0.0.0.0:0")
                                .ok()
                                .and_then(|probe| {
                                    probe.connect("1.1.1.1:80").ok()?;
                                    match probe.local_addr().ok()?.ip() {
                                        std::net::IpAddr::V4(ip) if !ip.is_unspecified() => {
                                            Some(ip)
                                        }
                                        _ => None,
                                    }
                                })
                                .unwrap_or(*v4.ip());
                            SocketAddr::from((lan_ip, v4.port()))
                        }
                        other => other,
                    };
                    let addr_str = resolved.to_string();
                    let bytes = addr_str.as_bytes();
                    if out_cap < 0 || bytes.len() > out_cap as usize {
                        return abi::errno::EINVAL;
                    }
                    if write_mem(&mut caller, out_ptr, bytes) {
                        bytes.len() as i32
                    } else {
                        abi::errno::EINVAL
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "udp_send_to",
                |mut caller: Caller<'_, HostState>,
                 handle: i32,
                 addr_ptr: i32,
                 addr_len: i32,
                 data_ptr: i32,
                 data_len: i32|
                 -> i32 {
                    if data_len < 0 || data_len as usize > policy::MAX_GAME_DATAGRAM_BYTES
                        || !(1..=128).contains(&addr_len)
                    {
                        return abi::errno::EINVAL;
                    }
                    let (Some(addr_bytes), Some(data)) = (
                        read_mem(&mut caller, addr_ptr, addr_len),
                        read_mem(&mut caller, data_ptr, data_len),
                    ) else {
                        return abi::errno::EINVAL;
                    };
                    let Ok(addr_str) = std::str::from_utf8(&addr_bytes) else {
                        return abi::errno::EINVAL;
                    };
                    let Ok(target) = addr_str.parse::<SocketAddr>() else {
                        return abi::errno::EINVAL;
                    };
                    let res = {
                        let state = caller.data();
                        if state.stop_flag.load(Ordering::Acquire) || !state.policy.check_addr(target) {
                            return abi::errno::EACCES;
                        }
                        let Some(socket) = state.udp.get(&handle) else {
                            return abi::errno::EINVAL;
                        };
                        socket.send_to(&data, target)
                    };
                    match res {
                        Ok(n) => {
                            if n > 0 {
                                caller.data_mut().did_io = true;
                            }
                            n as i32
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => abi::errno::EAGAIN,
                        Err(_) => abi::errno::ECONNRESET,
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "udp_recv_from",
                |mut caller: Caller<'_, HostState>,
                 handle: i32,
                 addr_out: i32,
                 addr_cap: i32,
                 data_out: i32,
                 data_cap: i32|
                 -> i32 {
                    if addr_cap < 0 || data_cap < 0 {
                        return abi::errno::EINVAL;
                    }
                    let max_len = (data_cap as usize).min(policy::MAX_GAME_DATAGRAM_BYTES);
                    let recv = {
                        let state = caller.data_mut();
                        let Some(socket) = state.udp.get(&handle) else {
                            return abi::errno::EINVAL;
                        };
                        socket.recv_from(&mut state.udp_recv_buf[..max_len])
                    };
                    match recv {
                        Ok((n, src)) => {
                            let addr_str = src.to_string();
                            let addr_bytes = addr_str.as_bytes();
                            if addr_bytes.len() > addr_cap as usize {
                                return abi::errno::EINVAL;
                            }
                            let payload = caller.data().udp_recv_buf[..n].to_vec();
                            if !write_mem(&mut caller, addr_out, addr_bytes)
                                || !write_mem(&mut caller, data_out, &payload)
                            {
                                return abi::errno::EINVAL;
                            }
                            if addr_bytes.len() < addr_cap as usize {
                                let _ = write_mem(
                                    &mut caller,
                                    addr_out + addr_bytes.len() as i32,
                                    &[0u8],
                                );
                            }
                            if n > 0 {
                                caller.data_mut().did_io = true;
                            }
                            n as i32
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => abi::errno::EAGAIN,
                        Err(_) => abi::errno::ECONNRESET,
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "udp_close",
                |mut caller: Caller<'_, HostState>, handle: i32| -> i32 {
                    if caller.data_mut().udp.remove(&handle).is_some() {
                        abi::errno::OK
                    } else {
                        abi::errno::EINVAL
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "tcp_connect",
                |mut caller: Caller<'_, HostState>,
                 host_ptr: i32,
                 host_len: i32,
                 port: i32,
                 _use_tls: i32|
                 -> i32 {
                    if !(1..=65535).contains(&port) || !(1..=255).contains(&host_len) {
                        return abi::errno::EINVAL;
                    }
                    let Some(host_bytes) = read_mem(&mut caller, host_ptr, host_len) else {
                        return abi::errno::EINVAL;
                    };
                    let Ok(host) = std::str::from_utf8(&host_bytes) else {
                        return abi::errno::EINVAL;
                    };
                    let state = caller.data_mut();
                    if state.stop_flag.load(Ordering::Acquire) || !state.policy.check_host(host) {
                        return abi::errno::EACCES;
                    }
                    if state.open_sockets() >= state.policy.max_open_sockets {
                        return abi::errno::EMFILE;
                    }
                    let Ok(addrs) = (host, port as u16).to_socket_addrs() else {
                        return abi::errno::ECONNRESET;
                    };
                    let mut validated = Vec::new();
                    for addr in addrs {
                        if !state.policy.check_addr(addr) {
                            return abi::errno::EACCES;
                        }
                        validated.push(addr);
                    }
                    let Some(target) = validated.first().copied() else {
                        return abi::errno::ECONNRESET;
                    };
                    // A shutdown while resolving a name must not initiate a connection.
                    if state.stop_flag.load(Ordering::Acquire) {
                        return abi::errno::ECONNRESET;
                    }
                    let Ok(stream) = TcpStream::connect_timeout(&target, Duration::from_secs(10)) else {
                        return abi::errno::ECONNRESET;
                    };
                    if state.stop_flag.load(Ordering::Acquire) || stream.set_nonblocking(true).is_err() {
                        return abi::errno::ECONNRESET;
                    }
                    let _ = stream.set_nodelay(true);
                    let h = state.next_handle;
                    state.next_handle = state.next_handle.saturating_add(1);
                    state.tcp.insert(h, stream);
                    h
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "tcp_poll_ready",
                |caller: Caller<'_, HostState>, handle: i32| -> i32 {
                    if caller.data().tcp.contains_key(&handle) {
                        abi::errno::OK
                    } else {
                        abi::errno::EINVAL
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "tcp_read",
                |mut caller: Caller<'_, HostState>, handle: i32, out_ptr: i32, out_cap: i32| -> i32 {
                    if out_cap < 0 {
                        return abi::errno::EINVAL;
                    }
                    let max_len = (out_cap as usize).min(64 * 1024);
                    let res = {
                        let state = caller.data_mut();
                        let Some(stream) = state.tcp.get_mut(&handle) else {
                            return abi::errno::EINVAL;
                        };
                        stream.read(&mut state.tcp_read_buf[..max_len])
                    };
                    match res {
                        Ok(n) => {
                            if n > 0 {
                                let chunk = caller.data().tcp_read_buf[..n].to_vec();
                                if !write_mem(&mut caller, out_ptr, &chunk) {
                                    return abi::errno::EINVAL;
                                }
                                caller.data_mut().did_io = true;
                            }
                            n as i32
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => abi::errno::EAGAIN,
                        Err(_) => abi::errno::ECONNRESET,
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "tcp_write",
                |mut caller: Caller<'_, HostState>, handle: i32, data_ptr: i32, data_len: i32| -> i32 {
                    if caller.data().stop_flag.load(Ordering::Acquire) {
                        return abi::errno::ECONNRESET;
                    }
                    if data_len < 0 || data_len as usize > 256 * 1024 {
                        return abi::errno::EINVAL;
                    }
                    let Some(data) = read_mem(&mut caller, data_ptr, data_len) else {
                        return abi::errno::EINVAL;
                    };
                    let res = {
                        let Some(stream) = caller.data_mut().tcp.get_mut(&handle) else {
                            return abi::errno::EINVAL;
                        };
                        stream.write(&data)
                    };
                    match res {
                        Ok(n) => {
                            if n > 0 {
                                caller.data_mut().did_io = true;
                            }
                            n as i32
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => abi::errno::EAGAIN,
                        Err(_) => abi::errno::ECONNRESET,
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "tcp_close",
                |mut caller: Caller<'_, HostState>, handle: i32| -> i32 {
                    if caller.data_mut().tcp.remove(&handle).is_some() {
                        abi::errno::OK
                    } else {
                        abi::errno::EINVAL
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "game_deliver_datagram",
                |mut caller: Caller<'_, HostState>,
                 peer_v4: i32,
                 src_port: i32,
                 dst_port: i32,
                 data_ptr: i32,
                 data_len: i32|
                 -> i32 {
                    let peer = Ipv4Addr::from(peer_v4 as u32);
                    if !is_virtual_ipv4(peer)
                        || !(0..=65535).contains(&src_port)
                        || !(0..=65535).contains(&dst_port)
                        || data_len < 0
                        || data_len as usize > caller.data().policy.max_game_datagram_bytes
                    {
                        return abi::errno::EINVAL;
                    }
                    let Some(payload) = read_mem(&mut caller, data_ptr, data_len) else {
                        return abi::errno::EINVAL;
                    };
                    let packet = NetDatagram {
                        peer,
                        src_port: src_port as u16,
                        dst_port: dst_port as u16,
                        payload,
                    };
                    match caller.data().inbound_tx.try_send(packet) {
                        Ok(()) => {
                            caller.data_mut().did_io = true;
                            abi::errno::OK
                        }
                        Err(_) => {
                            log::warn!(target: "net_transport", "inbound_tx full: dropped game datagram");
                            abi::errno::EAGAIN
                        }
                    }
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "game_poll_outbound",
                |mut caller: Caller<'_, HostState>, hdr_out: i32, data_out: i32, data_cap: i32| -> i32 {
                    if data_cap < 0 {
                        return abi::errno::EINVAL;
                    }
                    let packet = match caller.data().outbound_rx.try_recv() {
                        Ok(p) => p,
                        Err(TryRecvError::Empty) => return abi::errno::EAGAIN,
                        Err(TryRecvError::Disconnected) => return abi::errno::ECONNRESET,
                    };
                    if packet.payload.len() > data_cap as usize {
                        return abi::errno::EINVAL;
                    }
                    let hdr = abi::encode_outbound_header(
                        u32::from(packet.peer),
                        packet.src_port,
                        packet.dst_port,
                        0,
                    );
                    if !write_mem(&mut caller, hdr_out, &hdr)
                        || !write_mem(&mut caller, data_out, &packet.payload)
                    {
                        return abi::errno::EINVAL;
                    }
                    caller.data_mut().did_io = true;
                    packet.payload.len() as i32
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "net_wait",
                |caller: Caller<'_, HostState>, timeout_ms: i32| -> i32 {
                    if caller.data().stop_flag.load(Ordering::Acquire) {
                        return 0;
                    }
                    let ms = timeout_ms.clamp(0, 100) as u64;
                    if ms > 0 {
                        thread::sleep(Duration::from_millis(ms));
                    }
                    1
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "net_set_share_address",
                |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> i32 {
                    if len < 0 || len as usize > policy::MAX_SHARE_ADDRESS_BYTES {
                        return abi::errno::EINVAL;
                    }
                    let Some(bytes) = read_mem(&mut caller, ptr, len) else {
                        return abi::errno::EINVAL;
                    };
                    let Ok(share_address) = String::from_utf8(bytes) else {
                        return abi::errno::EINVAL;
                    };
                    log::info!(
                        target: "net_transport",
                        "Share address published ({} bytes)",
                        share_address.len()
                    );
                    if let Ok(mut st) = caller.data().status.lock() {
                        *st = NetTransportStatus::Ready { share_address };
                    }
                    abi::errno::OK
                },
            );

            let _ = linker.func_wrap(
                abi::NET_IMPORT_MODULE,
                "net_report_status",
                |mut caller: Caller<'_, HostState>, code: i32, msg_ptr: i32, msg_len: i32| -> i32 {
                    if msg_len < 0 || msg_len as usize > policy::MAX_LOG_LINE_BYTES {
                        return abi::errno::EINVAL;
                    }
                    let Some(bytes) = read_mem(&mut caller, msg_ptr, msg_len) else {
                        return abi::errno::EINVAL;
                    };
                    let msg = String::from_utf8_lossy(&bytes).into_owned();
                    if code < 0 {
                        log::warn!(target: "net_transport", "status({code}): {msg}");
                    } else {
                        log::info!(target: "net_transport", "status({code}): {msg}");
                    }
                    if let Ok(mut st) = caller.data().status.lock() {
                        *st = if code < 0 {
                            NetTransportStatus::Error(msg)
                        } else {
                            NetTransportStatus::Bootstrapping
                        };
                    }
                    abi::errno::OK
                },
            );

            // --- Minimal wasi_snapshot_preview1 ---
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "clock_time_get",
                |mut caller: Caller<'_, HostState>, id: i32, _prec: i64, out: i32| -> i32 {
                    let nanos: u64 = match id {
                        0 => SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_nanos() as u64)
                            .unwrap_or(0),
                        1 => caller.data().start_instant.elapsed().as_nanos() as u64,
                        _ => return 28,
                    };
                    if write_mem(&mut caller, out, &nanos.to_le_bytes()) {
                        0
                    } else {
                        21
                    }
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "random_get",
                |mut caller: Caller<'_, HostState>, ptr: i32, len: i32| -> i32 {
                    if len < 0 || len as usize > 64 * 1024 {
                        return 28;
                    }
                    let mut buf = vec![0u8; len as usize];
                    if getrandom::fill(&mut buf).is_err() {
                        return 29; // EIO
                    }
                    if write_mem(&mut caller, ptr, &buf) { 0 } else { 21 }
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "args_sizes_get",
                |mut caller: Caller<'_, HostState>, argc: i32, buf_sz: i32| -> i32 {
                    let ok = write_mem(&mut caller, argc, &0u32.to_le_bytes())
                        && write_mem(&mut caller, buf_sz, &0u32.to_le_bytes());
                    if ok { 0 } else { 21 }
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "args_get",
                |_caller: Caller<'_, HostState>, _argv: i32, _buf: i32| -> i32 { 0 },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "environ_sizes_get",
                |mut caller: Caller<'_, HostState>, cnt: i32, buf_sz: i32| -> i32 {
                    let ok = write_mem(&mut caller, cnt, &0u32.to_le_bytes())
                        && write_mem(&mut caller, buf_sz, &0u32.to_le_bytes());
                    if ok { 0 } else { 21 }
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "environ_get",
                |_caller: Caller<'_, HostState>, _env: i32, _buf: i32| -> i32 { 0 },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "fd_write",
                |mut caller: Caller<'_, HostState>, fd: i32, iovs: i32, iovs_len: i32, nwritten: i32| -> i32 {
                    if fd != 1 && fd != 2 {
                        return 8; // EBADF
                    }
                    if !(0..=64).contains(&iovs_len) {
                        return 28; // EINVAL
                    }
                    let mut total = 0usize;
                    let mut line = Vec::new();
                    for i in 0..iovs_len as usize {
                        let Some(off) = i.checked_mul(8).and_then(|o| i32::try_from(o).ok()) else {
                            return 21;
                        };
                        let Some(entry_ptr) = iovs.checked_add(off) else {
                            return 21;
                        };
                        let Some(hdr) = read_mem(&mut caller, entry_ptr, 8) else {
                            return 21;
                        };
                        let base = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as i32;
                        let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as i32;
                        if len < 0 || len as usize > 64 * 1024 {
                            return 28;
                        }
                        if let Some(chunk) = read_mem(&mut caller, base, len) {
                            total = total.saturating_add(chunk.len());
                            if line.len() < policy::MAX_LOG_LINE_BYTES {
                                let keep = chunk.len().min(policy::MAX_LOG_LINE_BYTES - line.len());
                                line.extend_from_slice(&chunk[..keep]);
                            }
                        }
                    }
                    if !line.is_empty() {
                        log::debug!(target: "net_transport", "{}", String::from_utf8_lossy(&line).trim_end());
                    }
                    if write_mem(&mut caller, nwritten, &(total as u32).to_le_bytes()) {
                        0
                    } else {
                        21
                    }
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "poll_oneoff",
                |mut caller: Caller<'_, HostState>, _in: i32, _out: i32, _nsub: i32, nevents: i32| -> i32 {
                    thread::sleep(Duration::from_millis(1));
                    if nevents > 0 && !write_mem(&mut caller, nevents, &0u32.to_le_bytes()) {
                        return 21;
                    }
                    0
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "sched_yield",
                |_caller: Caller<'_, HostState>| -> i32 {
                    thread::yield_now();
                    0
                },
            );
            let _ = linker.func_wrap(
                abi::WASI_PREVIEW1_MODULE,
                "proc_exit",
                |caller: Caller<'_, HostState>, _code: i32| -> wasmtime::Result<()> {
                    // Exiting must stop both the current call and the worker.
                    // Even an exit during a connection must retire its invitation.
                    let state = caller.data();
                    state.stop_flag.store(true, Ordering::Release);
                    if let Ok(mut status) = state.status.lock() {
                        *status = NetTransportStatus::Error("transport exited".into());
                    }
                    Err(wasmtime::Error::msg("transport exited"))
                },
            );
            // Safe no-filesystem stubs for Go 1.27 wasip1 stdlib static imports.
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_close", |_c: Caller<'_, HostState>, _fd: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_fdstat_get", |_c: Caller<'_, HostState>, fd: i32, _out: i32| -> i32 { if fd == 1 || fd == 2 { 0 } else { 8 } });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_fdstat_set_flags", |_c: Caller<'_, HostState>, _fd: i32, _flags: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_filestat_get", |_c: Caller<'_, HostState>, _fd: i32, _out: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_prestat_get", |_c: Caller<'_, HostState>, _fd: i32, _out: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_prestat_dir_name", |_c: Caller<'_, HostState>, _fd: i32, _p: i32, _l: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_read", |_c: Caller<'_, HostState>, _fd: i32, _iov: i32, _iovl: i32, _nw: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_readdir", |_c: Caller<'_, HostState>, _fd: i32, _b: i32, _bl: i32, _ck: i64, _bu: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "fd_sync", |_c: Caller<'_, HostState>, _fd: i32| -> i32 { 8 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_filestat_get", |_c: Caller<'_, HostState>, _fd: i32, _fl: i32, _p: i32, _pl: i32, _out: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_open", |_c: Caller<'_, HostState>, _fd: i32, _df: i32, _p: i32, _pl: i32, _of: i32, _rb: i64, _ri: i64, _ff: i32, _out: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_readlink", |_c: Caller<'_, HostState>, _fd: i32, _p: i32, _pl: i32, _b: i32, _bl: i32, _bu: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_remove_directory", |_c: Caller<'_, HostState>, _fd: i32, _p: i32, _pl: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_rename", |_c: Caller<'_, HostState>, _fd: i32, _p1: i32, _l1: i32, _fd2: i32, _p2: i32, _l2: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "path_unlink_file", |_c: Caller<'_, HostState>, _fd: i32, _p: i32, _pl: i32| -> i32 { 44 });
            let _ = linker.func_wrap(abi::WASI_PREVIEW1_MODULE, "sock_shutdown", |_c: Caller<'_, HostState>, _fd: i32, _how: i32| -> i32 { 8 });

            let limits = wasmtime::StoreLimitsBuilder::new()
                // The byte limit applies to each memory separately. The
                // transport ABI reads one exported linear memory.
                .memories(1)
                .memory_size(policy.max_linear_memory_bytes)
                .build();
            let host_state = HostState {
                policy,
                limits,
                next_handle: 1,
                udp: HashMap::new(),
                tcp: HashMap::new(),
                tcp_read_buf: vec![0u8; 64 * 1024],
                udp_recv_buf: vec![0u8; policy::MAX_GAME_DATAGRAM_BYTES],
                did_io: false,
                outbound_rx,
                inbound_tx,
                status: status_worker.clone(),
                start_instant,
                stop_flag: stop_worker.clone(),
            };
            let mut store = Store::new(&engine, host_state);
            store.limiter(|state| &mut state.limits);
            store.set_epoch_deadline(1);
            store.epoch_deadline_callback(|store| {
                if store.data().stop_flag.load(Ordering::Acquire) {
                    Err(wasmtime::Error::msg("net transport stopped"))
                } else {
                    Ok(wasmtime::UpdateDeadline::Continue(1))
                }
            });

            // The interrupt may have arrived before the store acquired
            // its deadline. In that case even a Wasm start function must
            // stay uncalled.
            if stop_worker.load(Ordering::Acquire) {
                return;
            }
            let instance = match linker.instantiate(&mut store, &module) {
                Ok(inst) => inst,
                Err(err) => {
                    if let Ok(mut st) = status_worker.lock() {
                        *st = NetTransportStatus::Error(format!("instantiate failed: {err}"));
                    }
                    return;
                }
            };

            // Go wasip1 modules require `_initialize` (reactor) or `_start`
            // (command) before calling any `//go:wasmexport` function.
            if let Ok(initialize) = instance.get_typed_func::<(), ()>(&mut store, "_initialize") {
                if let Err(err) = initialize.call(&mut store, ()) {
                    let msg = format!("_initialize failed: {err}");
                    log::warn!(target: "net_transport", "{msg}");
                    if let Ok(mut st) = status_worker.lock() {
                        *st = NetTransportStatus::Error(msg);
                    }
                    return;
                }
            } else if let Ok(start) = instance.get_typed_func::<(), ()>(&mut store, "_start") {
                if let Err(err) = start.call(&mut store, ()) {
                    let msg = format!("_start failed: {err}");
                    log::warn!(target: "net_transport", "{msg}");
                    if let Ok(mut st) = status_worker.lock() {
                        *st = NetTransportStatus::Error(msg);
                    }
                    return;
                }
            }

            if let Ok(init) = instance.get_typed_func::<(), i32>(&mut store, "vera_net_init") {
                match init.call(&mut store, ()) {
                    Ok(code) => log::info!(target: "net_transport", "vera_net_init() -> {code}"),
                    Err(err) => {
                        let msg = format!("vera_net_init trapped: {err}");
                        log::warn!(target: "net_transport", "{msg}");
                        if let Ok(mut st) = status_worker.lock() {
                            *st = NetTransportStatus::Error(msg);
                        }
                        return;
                    }
                }
            }

            let host_start = instance.get_typed_func::<(i32, i32), i32>(&mut store, "vera_net_host_start").ok();
            let connect = instance.get_typed_func::<(i32, i32), i32>(&mut store, "vera_net_connect").ok();
            let alloc = instance.get_typed_func::<i32, i32>(&mut store, "vera_net_alloc").ok();
            let free = instance.get_typed_func::<(i32, i32), ()>(&mut store, "vera_net_free").ok();
            let poll = instance.get_typed_func::<i64, i32>(&mut store, "vera_net_poll").ok();
            let stop_fn = instance.get_typed_func::<(), i32>(&mut store, "vera_net_stop").ok();

            while !stop_worker.load(Ordering::Acquire) {
                while let Ok(cmd) = control_rx.try_recv() {
                    if stop_worker.load(Ordering::Acquire) {
                        break;
                    }
                    match cmd {
                        ControlCmd::StartHost {
                            primary_port,
                            alternate_port,
                        } => {
                            if let Ok(mut st) = status_worker.lock() {
                                *st = NetTransportStatus::Bootstrapping;
                            }
                            if let Some(f) = &host_start {
                                log::info!(
                                    target: "net_transport",
                                    "Calling vera_net_host_start({primary_port}, {alternate_port})"
                                );
                                match f.call(&mut store, (primary_port as i32, alternate_port as i32)) {
                                    Ok(code) => {
                                        log::info!(target: "net_transport", "vera_net_host_start() -> {code}");
                                    }
                                    Err(err) => {
                                        let msg = format!("host_start failed: {err}");
                                        log::warn!(target: "net_transport", "{msg}");
                                        if let Ok(mut st) = status_worker.lock() {
                                            *st = NetTransportStatus::Error(msg);
                                        }
                                        return;
                                    }
                                }
                            }
                        }
                        ControlCmd::Connect { address, reply } => {
                            let res = match (&connect, &alloc) {
                                (Some(connect_fn), Some(alloc_fn)) => {
                                    let bytes = address.as_bytes();
                                    match alloc_fn.call(&mut store, bytes.len() as i32) {
                                        Ok(ptr) if ptr >= 0 => {
                                            let wrote = instance
                                                .get_memory(&mut store, "memory")
                                                .and_then(|mem| {
                                                    let start = ptr as usize;
                                                    let end = start.checked_add(bytes.len())?;
                                                    let dst = mem.data_mut(&mut store).get_mut(start..end)?;
                                                    dst.copy_from_slice(bytes);
                                                    Some(())
                                                })
                                                .is_some();
                                            let out = if wrote {
                                                match connect_fn.call(&mut store, (ptr, bytes.len() as i32)) {
                                                    Ok(v4) if v4 > 0 => {
                                                        let ip = Ipv4Addr::from(v4 as u32);
                                                        if is_virtual_ipv4(ip) {
                                                            Ok(ip)
                                                        } else {
                                                            Err("transport returned non-virtual IPv4".into())
                                                        }
                                                    }
                                                    Ok(code) => Err(format!("transport connect error {code}")),
                                                    Err(err) => Err(format!("transport connect trapped: {err}")),
                                                }
                                            } else {
                                                Err("failed to copy address into net.wasm memory".into())
                                            };
                                            if !stop_worker.load(Ordering::Acquire)
                                                && let Some(free_fn) = &free
                                                && free_fn.call(&mut store, (ptr, bytes.len() as i32)).is_err()
                                            {
                                                Err("transport address cleanup failed".into())
                                            } else {
                                                out
                                            }
                                        }
                                        _ => Err("net.wasm alloc failed".into()),
                                    }
                                }
                                _ => Err("net.wasm missing vera_net_connect or vera_net_alloc".into()),
                            };
                            // A result obtained before shutdown is no
                            // longer a usable peer once the worker exits.
                            let _ = reply.send(if stop_worker.load(Ordering::Acquire) {
                                Err("transport stopped".into())
                            } else {
                                res
                            });
                        }
                        ControlCmd::Stop => {
                            stop_worker.store(true, Ordering::Release);
                            break;
                        }
                    }
                }
                if stop_worker.load(Ordering::Acquire) {
                    break;
                }
                if let Some(poll_fn) = &poll {
                    store.data_mut().did_io = false;
                    let now_ms = start_instant.elapsed().as_millis() as i64;
                    if let Err(err) = poll_fn.call(&mut store, now_ms) {
                        if !stop_worker.load(Ordering::Acquire) {
                            let msg = format!("poll trapped: {err}");
                            log::warn!(target: "net_transport", "{msg}");
                            if let Ok(mut st) = status_worker.lock() {
                                *st = NetTransportStatus::Error(msg);
                            }
                        }
                        break;
                    }
                }
                if !store.data().did_io {
                    thread::sleep(Duration::from_millis(2));
                }
            }
            // Do not call back into a module that exited or trapped.
            // A normal stop from the application already interrupts Wasm.
            if let Some(f) = &stop_fn
                && status_worker.lock().is_ok_and(|s| !matches!(*s, NetTransportStatus::Error(_)))
            {
                let _ = f.call(&mut store, ());
            }
        })
        .map_err(|e| format!("failed to spawn net transport worker: {e}"))?;

    Ok(NetTransportHandle {
        control_tx,
        io: Arc::new(NetTransportIo {
            outbound_tx: Mutex::new(outbound_tx),
            inbound_rx: Mutex::new(inbound_rx),
        }),
        status,
        stop_flag,
        interrupt,
        worker: Some(worker),
    })
}

#[cfg(test)]
mod tests;
