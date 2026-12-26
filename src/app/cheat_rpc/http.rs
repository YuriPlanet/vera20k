//! Loopback-only HTTP/1.1 transport for the offline cheat RPC endpoint.
//!
//! The accept and worker threads parse JSON-RPC 2.0, authenticate a random
//! per-launch token, and enqueue a bounded [`RpcCall`]. They never touch
//! `Simulation`: the game thread drains calls and sends each reply back.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::app::cheat_rpc::protocol::{
    RpcCall, RpcError, SERVER_ERROR, format_response, parse_request_with_id,
};

const MAX_HTTP_HEAD: usize = 8 * 1024;
const MAX_HTTP_LINE: usize = 2048;
const MAX_HEADERS: usize = 32;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_PENDING_CALLS: usize = 32;
const MAX_WORKERS: usize = 8;
const POLL: Duration = Duration::from_millis(50);
const IO_DEADLINE: Duration = Duration::from_secs(2);
const REPLY_DEADLINE: Duration = Duration::from_secs(2);

struct Shared {
    stop: AtomicBool,
    workers: AtomicUsize,
    secret: [u8; 32],
    authority: String,
    localhost: String,
    calls: Mutex<VecDeque<RpcCall>>,
}

impl Shared {
    fn host_allowed(&self, host: &str) -> bool {
        host == self.authority || host == self.localhost
    }

    fn authenticates(&self, token: Option<&str>) -> bool {
        let Some(token) = token.filter(|token| token.len() == 64) else {
            return false;
        };
        let mut decoded = [0_u8; 32];
        for (byte, pair) in decoded.iter_mut().zip(token.as_bytes().chunks_exact(2)) {
            let hex = |value: u8| match value {
                b'0'..=b'9' => Some(value - b'0'),
                b'a'..=b'f' => Some(value - b'a' + 10),
                _ => None,
            };
            let (Some(high), Some(low)) = (hex(pair[0]), hex(pair[1])) else {
                return false;
            };
            *byte = high * 16 + low;
        }
        let difference = decoded
            .iter()
            .zip(self.secret)
            .fold(0, |difference, (a, b)| difference | (a ^ b));
        difference == 0
    }
}

/// Owns the local JSON-RPC listener. Dropping it stops the accept thread and
/// clears every queued call.
pub struct CheatRpcServer {
    addr: SocketAddr,
    endpoint_url: String,
    shared: Arc<Shared>,
    accept_thread: Option<thread::JoinHandle<()>>,
}

impl CheatRpcServer {
    pub fn start(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "cheat RPC requires a loopback address",
            ));
        }
        let mut secret = [0_u8; 32];
        getrandom::fill(&mut secret)
            .map_err(|_| io::Error::other("cheat RPC credential generation failed"))?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let authority = addr.to_string();
        let localhost = format!("localhost:{}", addr.port());
        let mut token = String::with_capacity(64);
        for byte in secret {
            use std::fmt::Write;
            write!(token, "{byte:02x}").expect("write to String");
        }
        let endpoint_url = format!("http://{authority}/rpc?token={token}");
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            workers: AtomicUsize::new(0),
            secret,
            authority,
            localhost,
            calls: Mutex::new(VecDeque::new()),
        });
        let accept_shared = Arc::clone(&shared);
        let accept_thread = thread::Builder::new()
            .name("cheat-rpc-accept".into())
            .spawn(move || accept_loop(listener, accept_shared))?;
        Ok(Self {
            addr,
            endpoint_url,
            shared,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Acquire)
    }

    pub fn request_stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
    }

    /// Complete URL including the per-launch token, for display in the panel.
    pub fn endpoint_url(&self) -> &str {
        &self.endpoint_url
    }

    /// Non-blocking handoff of parsed calls to the game thread.
    pub fn drain_calls(&self) -> Vec<RpcCall> {
        self.shared
            .calls
            .lock()
            .map(|mut calls| {
                calls.retain(|call| !call.is_cancelled());
                calls.drain(..).collect()
            })
            .unwrap_or_default()
    }

    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
        if let Ok(mut calls) = self.shared.calls.lock() {
            calls.clear();
        }
    }
}

impl Drop for CheatRpcServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
    loop {
        workers.retain(|handle| !handle.is_finished());
        if shared.stop.load(Ordering::Acquire) {
            for handle in workers {
                let _ = handle.join();
            }
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.workers.load(Ordering::Acquire) >= MAX_WORKERS {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                shared.workers.fetch_add(1, Ordering::AcqRel);
                let worker_shared = Arc::clone(&shared);
                let spawned = thread::Builder::new()
                    .name("cheat-rpc-worker".into())
                    .spawn(move || {
                        let _ = serve_connection(stream, &worker_shared);
                        worker_shared.workers.fetch_sub(1, Ordering::AcqRel);
                    });
                match spawned {
                    Ok(handle) => workers.push(handle),
                    Err(_) => {
                        shared.workers.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                thread::sleep(POLL);
            }
            Err(_) => {
                for handle in workers {
                    let _ = handle.join();
                }
                return;
            }
        }
    }
}

fn drop_cancelled_calls(shared: &Shared) {
    if let Ok(mut calls) = shared.calls.lock() {
        calls.retain(|call| !call.is_cancelled());
    }
}

fn check_progress(stop: &AtomicBool, deadline: Instant) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "cheat RPC stopped",
        ))
    } else if Instant::now() >= deadline {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "cheat RPC I/O deadline",
        ))
    } else {
        Ok(())
    }
}

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

fn write_until(
    writer: &mut impl Write,
    mut bytes: &[u8],
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<()> {
    while !bytes.is_empty() {
        check_progress(stop, deadline)?;
        match writer.write(bytes) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "cheat RPC peer stopped reading",
                ));
            }
            Ok(written) => bytes = &bytes[written..],
            Err(error) if retryable(&error) => (),
            Err(error) => return Err(error),
        }
    }
    check_progress(stop, deadline)
}

fn read_request_head(
    reader: &mut impl Read,
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<(String, Vec<u8>)> {
    let mut bytes = Vec::with_capacity(MAX_HTTP_HEAD);
    let mut chunk = [0_u8; 1024];
    loop {
        check_progress(stop, deadline)?;
        let capacity = (MAX_HTTP_HEAD - bytes.len()).min(chunk.len());
        if capacity == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP head too large",
            ));
        }
        match reader.read(&mut chunk[..capacity]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete HTTP head",
                ));
            }
            Ok(read) => {
                check_progress(stop, deadline)?;
                bytes.extend_from_slice(&chunk[..read]);
                if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    let tail = bytes.split_off(end + 4);
                    bytes.truncate(end);
                    let head = String::from_utf8(bytes).map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "non-ASCII HTTP head")
                    })?;
                    return Ok((head, tail));
                }
            }
            Err(error) if retryable(&error) => (),
            Err(error) => return Err(error),
        }
    }
}

fn http_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

struct Request<'a> {
    path: &'a str,
    headers: Vec<(&'a str, &'a str)>,
}

impl<'a> Request<'a> {
    fn parse(head: &'a str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let first = lines.next()?;
        if first.len() > MAX_HTTP_LINE {
            return None;
        }
        let mut words = first.split(' ');
        let method = words.next()?;
        let path = words.next()?;
        if method != "POST"
            || words.next()? != "HTTP/1.1"
            || words.next().is_some()
            || !path.starts_with('/')
            || !path.bytes().all(|byte| (33..=126).contains(&byte))
        {
            return None;
        }
        let mut headers: Vec<(&str, &str)> = Vec::new();
        for line in lines {
            if headers.len() == MAX_HEADERS || line.len() > MAX_HTTP_LINE {
                return None;
            }
            let (name, value) = line.split_once(':')?;
            if name.is_empty()
                || !name.bytes().all(http_token)
                || !value
                    .bytes()
                    .all(|byte| byte == b'\t' || (32..=126).contains(&byte))
                || headers
                    .iter()
                    .any(|(prior, _)| prior.eq_ignore_ascii_case(name))
            {
                return None;
            }
            headers.push((name, value.trim_matches([' ', '\t'])));
        }
        let request = Self { path, headers };
        if request.header("Transfer-Encoding").is_some() {
            return None;
        }
        Some(request)
    }

    fn header(&self, key: &str) -> Option<&'a str> {
        self.headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| *value)
    }

    fn admitted_host(&self, shared: &Shared) -> bool {
        self.header("Host").is_some_and(|host| {
            shared.host_allowed(host)
                && self
                    .header("Origin")
                    .is_none_or(|origin| origin == format!("http://{host}"))
        })
    }

    fn bearer_token(&self) -> Option<&'a str> {
        self.header("Authorization")?
            .strip_prefix("Bearer ")
    }

    fn query_token(&self) -> Option<&'a str> {
        let (_, query) = self.path.split_once('?')?;
        query.split('&').find_map(|pair| pair.strip_prefix("token="))
    }
}

fn read_body(
    stream: &mut TcpStream,
    head_tail: Vec<u8>,
    length: usize,
    shared: &Shared,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    if length > MAX_BODY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request body too large",
        ));
    }
    let mut body = head_tail;
    if body.len() > length {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected body bytes",
        ));
    }
    while body.len() < length {
        check_progress(&shared.stop, deadline)?;
        let mut chunk = [0_u8; 1024];
        let capacity = (length - body.len()).min(chunk.len());
        match stream.read(&mut chunk[..capacity]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete request body",
                ));
            }
            Ok(read) => body.extend_from_slice(&chunk[..read]),
            Err(error) if retryable(&error) => (),
            Err(error) => return Err(error),
        }
    }
    Ok(body)
}

fn serve_connection(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(POLL))?;
    stream.set_write_timeout(Some(POLL))?;
    let deadline = Instant::now() + IO_DEADLINE;
    let (head, tail) = match read_request_head(&mut stream, &shared.stop, deadline) {
        Ok(request) => request,
        Err(_) => return serve_status(&mut stream, shared, 400, "Bad Request", "bad request"),
    };
    let Some(request) = Request::parse(&head) else {
        return serve_status(&mut stream, shared, 400, "Bad Request", "bad request");
    };
    if !request.admitted_host(shared)
        || !shared.authenticates(request.bearer_token().or_else(|| request.query_token()))
    {
        return serve_status(&mut stream, shared, 403, "Forbidden", "forbidden");
    }
    let (path, _) = request.path.split_once('?').unwrap_or((request.path, ""));
    if path != "/rpc" {
        return serve_status(&mut stream, shared, 404, "Not Found", "not found");
    }
    let Some(length) = request
        .header("Content-Length")
        .and_then(|value| value.parse::<usize>().ok())
    else {
        return serve_status(&mut stream, shared, 400, "Bad Request", "bad request");
    };
    let body = match read_body(&mut stream, tail, length, shared, deadline) {
        Ok(body) => body,
        Err(_) => return serve_status(&mut stream, shared, 400, "Bad Request", "bad request"),
    };
    let (id, parsed) = parse_request_with_id(&body);
    let (method, params) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            let response = format_response(&id, Err(error));
            return serve_json(&mut stream, shared, response.as_bytes(), 200, "OK");
        }
    };
    if shared.stop.load(Ordering::Acquire) {
        return serve_status(&mut stream, shared, 503, "Service Unavailable", "stopped");
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let admitted = {
        let mut calls = match shared.calls.lock() {
            Ok(calls) => calls,
            Err(_) => return serve_status(&mut stream, shared, 503, "Service Unavailable", "stopped"),
        };
        if calls.len() >= MAX_PENDING_CALLS {
            false
        } else {
            calls.push_back(RpcCall {
                id: id.clone(),
                method,
                params,
                reply: sender,
                cancelled: Arc::clone(&cancelled),
            });
            true
        }
    };
    if !admitted {
        let error = RpcError::new(SERVER_ERROR, "RPC queue full");
        let response = format_response(&id, Err(error));
        return serve_json(&mut stream, shared, response.as_bytes(), 200, "OK");
    }
    let response = match receiver.recv_timeout(REPLY_DEADLINE) {
        Ok(response) => response,
        Err(_) => {
            cancelled.store(true, Ordering::Release);
            drop_cancelled_calls(shared);
            let error = RpcError::new(SERVER_ERROR, "RPC timed out or endpoint stopped");
            format_response(&id, Err(error))
        }
    };
    serve_json(&mut stream, shared, response.as_bytes(), 200, "OK")
}

fn serve_status(
    stream: &mut TcpStream,
    shared: &Shared,
    status: u16,
    reason: &str,
    message: &str,
) -> io::Result<()> {
    let body = format!("{{\"error\":\"{message}\"}}");
    serve_json(stream, shared, body.as_bytes(), status, reason)
}

fn serve_json(
    stream: &mut TcpStream,
    shared: &Shared,
    bytes: &[u8],
    status: u16,
    reason: &str,
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    let deadline = Instant::now() + IO_DEADLINE;
    write_until(stream, head.as_bytes(), &shared.stop, deadline)?;
    write_until(stream, bytes, &shared.stop, deadline)
}
