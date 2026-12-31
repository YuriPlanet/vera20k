// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Local Rich Presence transport shared by the desktop game and launcher.
//! Only use on a background thread. Each socket owns one process's activity.

use serde_json::{Value, json};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Public application shared by the game and its desktop launcher.
pub const APPLICATION_ID: &str = "1578830580760584343";

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

const MAX_IPC_FRAME_BYTES: usize = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_millis(1500);

fn encode_ipc_frame(opcode: u32, payload: &Value) -> Result<Vec<u8>, String> {
    let body = serde_json::to_vec(payload)
        .map_err(|e| format!("Failed to serialize Discord IPC payload: {e}"))?;
    let len = u32::try_from(body.len()).map_err(|_| "Discord IPC payload too large".to_string())?;
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn read_ipc_frame<R: Read>(reader: &mut R) -> Result<(u32, Value), String> {
    let mut header = [0u8; 8];
    reader
        .read_exact(&mut header)
        .map_err(|e| format!("Failed reading Discord IPC header: {e}"))?;
    let op = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    if len > MAX_IPC_FRAME_BYTES {
        return Err(format!(
            "Discord IPC frame exceeds {MAX_IPC_FRAME_BYTES} bytes"
        ));
    }
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("Failed reading Discord IPC body: {e}"))?;
    let val: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("Invalid Discord IPC JSON response: {e}"))?;
    Ok((op, val))
}

#[cfg(unix)]
pub struct IpcSocket(std::os::unix::net::UnixStream);

#[cfg(windows)]
pub struct IpcSocket(std::fs::File);

// Keep one deadline for the entire reply, including partial frames and pings.
// The pipe or socket is nonblocking, and only the Discord worker ever waits.
struct Reply<'a, R> {
    stream: &'a mut R,
    deadline: Instant,
}

impl<R: Read> Read for Reply<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while Instant::now() < self.deadline {
            match self.stream.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                #[cfg(windows)]
                Err(e)
                    if e.raw_os_error()
                        == Some(windows_sys::Win32::Foundation::ERROR_NO_DATA as i32) => {}
                result => return result,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

#[cfg(unix)]
fn candidate_unix_ipc_paths() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let base = PathBuf::from(trimmed);
                if !dirs.contains(&base) {
                    dirs.push(base.clone());
                }
                // Flatpak & Snap Discord sandbox socket paths on Linux
                for sub in ["app/com.discordapp.Discord", "snap.discord"] {
                    let extra = base.join(sub);
                    if !dirs.contains(&extra) {
                        dirs.push(extra);
                    }
                }
            }
        }
    }
    let tmp = PathBuf::from("/tmp");
    if !dirs.contains(&tmp) {
        dirs.push(tmp);
    }

    let mut paths = Vec::new();
    for dir in dirs {
        for i in 0..10 {
            paths.push(dir.join(format!("discord-ipc-{i}")));
        }
    }
    paths
}

impl IpcSocket {
    #[cfg(unix)]
    pub fn connect_any() -> Result<Self, String> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        // TMPDIR may be shared by different local accounts.
        // SAFETY: geteuid reads the current process identity and takes no pointers.
        let uid = unsafe { libc::geteuid() };
        for path in candidate_unix_ipc_paths() {
            if std::fs::metadata(&path).is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid)
                && let Ok(stream) = std::os::unix::net::UnixStream::connect(&path)
                && stream.set_nonblocking(true).is_ok()
            {
                return Ok(Self(stream));
            }
        }
        Err("Discord client is not running locally.".to_string())
    }

    #[cfg(windows)]
    pub fn connect_any() -> Result<Self, String> {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use std::ptr::null;
        use windows_sys::Win32::System::Pipes::{PIPE_NOWAIT, SetNamedPipeHandleState};
        // Do not grant a local pipe server the ability to impersonate the game.
        const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
        for i in 0..10 {
            let pipe = format!(r"\\.\pipe\discord-ipc-{i}");
            if let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_SQOS_PRESENT)
                .open(&pipe)
            {
                // SAFETY: file owns this open pipe handle, the mode is valid
                // for the call and the two optional arguments are absent.
                let ok = unsafe {
                    SetNamedPipeHandleState(file.as_raw_handle(), &PIPE_NOWAIT, null(), null())
                };
                if ok != 0 {
                    return Ok(Self(file));
                }
            }
        }
        Err("Discord client is not running locally.".to_string())
    }

    fn send_and_read(&mut self, opcode: u32, payload: &Value) -> Result<(u32, Value), String> {
        let frame = encode_ipc_frame(opcode, payload)?;
        self.0
            .write_all(&frame)
            .map_err(|e| format!("Failed writing to Discord IPC: {e}"))?;
        let deadline = Instant::now() + IO_TIMEOUT;
        for _ in 0..4 {
            let (op, val) = read_ipc_frame(&mut Reply {
                stream: &mut self.0,
                deadline,
            })?;
            if op == OP_PING {
                let pong = encode_ipc_frame(OP_PONG, &val)?;
                self.0
                    .write_all(&pong)
                    .map_err(|e| format!("Failed answering Discord IPC ping: {e}"))?;
                continue;
            }
            return Ok((op, val));
        }
        Err("Too many interleaved Discord IPC ping frames.".to_string())
    }

    pub fn handshake(&mut self, app_id: &str) -> Result<(), String> {
        let payload = json!({ "v": 1, "client_id": app_id });
        let (op, val) = self.send_and_read(OP_HANDSHAKE, &payload)?;
        if op == OP_CLOSE {
            let msg = val
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Discord rejected handshake (check Application ID).");
            return Err(msg.to_string());
        }
        if op == OP_FRAME && val.get("evt").and_then(|e| e.as_str()) == Some("READY") {
            return Ok(());
        }
        Err("Unexpected Discord IPC handshake response.".to_string())
    }

    pub fn set_activity(&mut self, activity: Value) -> Result<(), String> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": NEXT.fetch_add(1, Ordering::Relaxed).to_string(),
        });
        let (op, val) = self.send_and_read(OP_FRAME, &payload)?;
        if op == OP_CLOSE {
            return Err("Discord closed IPC connection.".to_string());
        }
        if val.get("evt").and_then(|e| e.as_str()) == Some("ERROR") {
            let msg = val
                .get("data")
                .and_then(|d| d.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("Discord returned an activity error.");
            return Err(msg.to_string());
        }
        if op != OP_FRAME || val["cmd"] != "SET_ACTIVITY" || val["nonce"] != payload["nonce"] {
            return Err("Unexpected Discord activity response.".to_string());
        }
        Ok(())
    }

    pub fn close_gracefully(mut self) {
        let _ = self.set_activity(Value::Null);
        if let Ok(frame) = encode_ipc_frame(OP_CLOSE, &json!({})) {
            let _ = self.0.write_all(&frame);
        }
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn encode_and_decode_ipc_frame_roundtrips_and_rejects_oversized() {
        let payload = json!({ "v": 1, "client_id": "123456789012345678" });
        let bytes = encode_ipc_frame(OP_HANDSHAKE, &payload).unwrap();
        let mut cursor = Cursor::new(bytes);
        let (op, decoded) = read_ipc_frame(&mut cursor).unwrap();
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(decoded, payload);

        // Oversized frame header (> 64 KiB) is rejected
        let mut huge = Vec::new();
        huge.extend_from_slice(&OP_FRAME.to_le_bytes());
        huge.extend_from_slice(&((MAX_IPC_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(read_ipc_frame(&mut Cursor::new(huge)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn handshake_ping_publish_and_clear_over_a_local_socket() {
        let (stream, mut conn) = std::os::unix::net::UnixStream::pair().unwrap();
        stream.set_nonblocking(true).unwrap();
        conn.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        let server = std::thread::spawn(move || {
            let (op0, v0) = read_ipc_frame(&mut conn).unwrap();
            assert_eq!(op0, OP_HANDSHAKE);
            assert_eq!(v0["client_id"], "123456789012345678");
            let ping = json!({ "time": 1234 });
            conn.write_all(&encode_ipc_frame(OP_PING, &ping).unwrap())
                .unwrap();
            assert_eq!(read_ipc_frame(&mut conn).unwrap(), (OP_PONG, ping));
            let ready = encode_ipc_frame(OP_FRAME, &json!({ "evt": "READY", "data": {} })).unwrap();
            conn.write_all(&ready).unwrap();

            let mut previous = Value::Null;
            for activity in [json!({"details": "Queued · 1v1 Quick Match"}), Value::Null] {
                let (op, request) = read_ipc_frame(&mut conn).unwrap();
                assert_eq!(op, OP_FRAME);
                assert_eq!(request["cmd"], "SET_ACTIVITY");
                assert_eq!(
                    request["args"],
                    json!({"pid": std::process::id(), "activity": activity})
                );
                assert_ne!(request["nonce"], previous);
                previous = request["nonce"].clone();
                let ack = json!({ "cmd": "SET_ACTIVITY", "evt": null, "nonce": previous });
                conn.write_all(&encode_ipc_frame(OP_FRAME, &ack).unwrap())
                    .unwrap();
            }
            assert_eq!(read_ipc_frame(&mut conn).unwrap().0, OP_CLOSE);
        });

        let mut client = IpcSocket(stream);
        client.handshake("123456789012345678").unwrap();
        client
            .set_activity(json!({"details": "Queued · 1v1 Quick Match"}))
            .unwrap();

        client.close_gracefully();
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_stalled_partial_reply_times_out() {
        let (mut stream, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
        stream.set_nonblocking(true).unwrap();
        peer.write_all(&[1, 0]).unwrap();
        let mut reader = Reply {
            stream: &mut stream,
            deadline: Instant::now() + Duration::from_millis(30),
        };
        let mut header = [0u8; 8];
        assert_eq!(
            reader.read_exact(&mut header).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(&header[..2], &[1, 0]);
    }

    #[cfg(unix)]
    #[test]
    fn an_error_or_unrelated_response_is_never_an_acknowledgement() {
        for reply in [
            json!({"evt": "ERROR", "data": { "message": "Activity rejected" }}),
            json!({"cmd": "SET_ACTIVITY", "nonce": "unrelated"}),
        ] {
            let (stream, mut conn) = std::os::unix::net::UnixStream::pair().unwrap();
            conn.write_all(&encode_ipc_frame(OP_FRAME, &reply).unwrap())
                .unwrap();
            assert!(
                IpcSocket(stream)
                    .set_activity(json!({"details":"Main menu"}))
                    .is_err()
            );
        }
    }
}
