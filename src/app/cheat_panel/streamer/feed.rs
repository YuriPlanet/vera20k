//! Receive only TikFinity Desktop gift notifications. No remote address, credentials,
//! commands or viewer data pass through this interface.
use crate::util::time::Instant;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
use serde_json::Value;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const INBOX_LIMIT: usize = 32;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const RECENT_IDS: usize = 256;

#[derive(Debug)]
pub(super) struct Gift {
    pub name: String,
    pub id: Option<u64>,
    pub repeats: u16,
    pub received: Instant,
}

impl Gift {
    pub fn matches(&self, key: &str) -> bool {
        match key.strip_prefix('#') {
            Some(id) => self.id.is_some_and(|value| id.parse::<u64>() == Ok(value)),
            None => !self.name.is_empty() && self.name.to_lowercase() == key.to_lowercase(),
        }
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("#{}", self.id.unwrap_or_default())
        } else {
            self.name.clone()
        }
    }
}

#[derive(Default)]
pub(super) struct Inbox {
    pub connected: bool,
    pub closed: bool,
    pub paused: bool,
    pub gifts: VecDeque<Gift>,
    pub dropped: u32,
}

pub(super) type Feed = Arc<Mutex<Inbox>>;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
#[derive(Default)]
struct Decoder {
    recent: VecDeque<(bool, u64, Option<u64>)>,
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
impl Decoder {
    fn gift(&mut self, text: &str) -> Option<Gift> {
        let event: Value = serde_json::from_str(text).ok()?;
        if event["event"] != "gift" {
            return None;
        }
        let data = event.get("data")?;
        let details = &data["gift"];
        let kind = number(&data["giftType"])
            .or_else(|| number(&details["type"]))
            .or_else(|| number(&details["gift_type"]));
        let end = &data["repeatEnd"];
        // A streak reports cumulative totals. Only the final notification pays out.
        if (kind == Some(1) || (kind.is_none() && !end.is_null()))
            && end != true
            && number(end) != Some(1)
        {
            return None;
        }
        let id = number(&data["giftId"])
            .or_else(|| number(&details["id"]))
            .or_else(|| number(&details["gift_id"]))
            .filter(|n| *n > 0);
        let name = [
            &data["giftName"],
            &details["name"],
            &data["extendedGiftInfo"]["name"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|s| super::valid_name(s) && !s.starts_with('#'))
        .unwrap_or("");
        if id.is_none() && name.is_empty() {
            return None;
        }
        let repeats = match data.get("repeatCount") {
            Some(value) => number(value)?.min(u64::from(u16::MAX)) as u16,
            None => 1,
        };
        if repeats == 0 {
            return None;
        }
        let group = number(&data["groupId"]).filter(|&n| n != 0 && kind == Some(1));
        let message = number(&data["msgId"]).or_else(|| number(&data["common"]["msgId"]));
        if let Some(key) = group.or(message).filter(|&n| n != 0) {
            let signature = (group.is_some(), key, id);
            if self.recent.contains(&signature) {
                return None;
            }
            if self.recent.len() == RECENT_IDS {
                self.recent.pop_front();
            }
            self.recent.push_back(signature);
        }
        Some(Gift {
            name: name.to_owned(),
            id,
            repeats,
            received: Instant::now(),
        })
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(super) fn connect() -> Option<Feed> {
    connect_loopback(21213)
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn connect_loopback(port: u16) -> Option<Feed> {
    let feed = Feed::default();
    let sink = Arc::downgrade(&feed);
    std::thread::Builder::new()
        .name("tikfinity".into())
        .spawn(move || {
            let _ = listen(&sink, port);
            if let Some(inbox) = sink.upgrade() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
            }
        })
        .ok()?;
    Some(feed)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub(super) fn connect() -> Option<Feed> {
    None
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn listen(sink: &std::sync::Weak<Mutex<Inbox>>, port: u16) -> Result<(), ()> {
    use std::net::{Ipv4Addr, TcpStream};
    use std::time::Duration;
    use tungstenite::{Error, Message, protocol::WebSocketConfig};

    let timeout = Duration::from_secs(2);
    let tcp =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout).map_err(drop)?;
    tcp.set_read_timeout(Some(timeout)).map_err(drop)?;
    tcp.set_write_timeout(Some(timeout)).map_err(drop)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(256 * 1024))
        .max_frame_size(Some(256 * 1024));
    // Use the existing loopback stream. Never follow WebSocket redirects.
    let (mut socket, _) = tungstenite::client::client_with_config(
        format!("ws://localhost:{port}/"),
        tcp,
        Some(config),
    )
    .map_err(drop)?;
    socket.get_ref().set_nonblocking(true).map_err(drop)?;
    sink.upgrade().ok_or(())?.lock().map_err(drop)?.connected = true;
    let mut decoder = Decoder::default();
    while sink.strong_count() != 0 {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let Some(gift) = decoder.gift(text.as_str()) else {
                    continue;
                };
                let mailbox = sink.upgrade().ok_or(())?;
                let mut inbox = mailbox.lock().map_err(drop)?;
                if !inbox.paused {
                    if inbox.gifts.len() < INBOX_LIMIT {
                        inbox.gifts.push_back(gift);
                    } else {
                        inbox.dropped = inbox.dropped.saturating_add(1);
                    }
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
    let _ = socket.close(None);
    Ok(())
}

#[cfg(all(
    test,
    tests_app_leaf,
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
mod tests;
