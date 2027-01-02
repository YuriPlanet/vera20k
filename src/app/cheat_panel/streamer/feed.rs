//! Receive TikFinity Desktop gifts, like batches and team choices. Drop all other
//! chat on the socket thread. Only an ephemeral, connection-local viewer key
//! leaves the decoder, never an account identifier, name or raw message.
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
    pub coins: Option<u32>,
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

#[derive(Debug)]
pub(super) enum Event {
    Gift(Gift, Option<u64>),
    Likes {
        count: u32,
        received: Instant,
    },
    Team {
        viewer: u64,
        seat: u8,
        received: Instant,
    },
}

#[derive(Default)]
pub(super) struct Inbox {
    pub connected: bool,
    pub closed: bool,
    pub paused: bool,
    pub epoch: u64,
    /// The reader last ran out of buffered messages in this epoch.
    pub drained: u64,
    reader: Option<std::thread::Thread>,
    pub events: VecDeque<Event>,
    likes: Option<(u32, Instant)>,
    pub track_likes: bool,
    pub audience: bool,
    pub dropped: u32,
}

impl Inbox {
    pub fn transition(&mut self, paused: bool, audience: bool) {
        self.epoch = self.epoch.wrapping_add(1);
        self.paused = paused;
        self.audience = audience;
        self.events.clear();
        self.likes = None;
        if let Some(reader) = &self.reader {
            reader.unpark();
        }
    }

    pub fn drain(&mut self) -> VecDeque<Event> {
        let mut events = std::mem::take(&mut self.events);
        if let Some((count, received)) = self.likes.take() {
            events.push_back(Event::Likes { count, received });
        }
        events
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    fn push(&mut self, event: Event) {
        if let Event::Likes { count, received } = event {
            if self.track_likes {
                // Age a combined batch from its first event, so a busy
                // room cannot keep old taps alive across a long stall.
                let (previous, first) = self
                    .likes
                    .filter(|(_, t)| received.saturating_duration_since(*t) <= super::MAX_DELAY)
                    .unwrap_or((0, received));
                self.likes = Some((previous.saturating_add(count), first));
            }
        } else if self.events.len() < INBOX_LIMIT {
            self.events.push_back(event);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    pub fn accepting(&self) -> bool {
        self.connected && !self.closed && !self.paused && self.drained == self.epoch
    }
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
    viewers: std::hash::RandomState,
    recent_likes: VecDeque<u64>,
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
impl Decoder {
    fn viewer(&self, data: &Value) -> Option<u64> {
        use std::hash::BuildHasher;
        let user = &data["user"];
        for value in [
            &data["userId"],
            &user["userId"],
            &user["id"],
            &data["user_id"],
        ] {
            if let Some(id) = number(value).filter(|id| *id != 0) {
                return Some(self.viewers.hash_one(id));
            }
        }
        [&data["uniqueId"], &user["uniqueId"], &user["unique_id"]]
            .into_iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .find(|name| super::valid_name(name))
            .map(|name| self.viewers.hash_one(name.to_lowercase()))
    }

    fn event(&mut self, text: &str, audience: bool) -> Option<Event> {
        let event: Value = serde_json::from_str(text).ok()?;
        let data = event.get("data")?;
        match event["event"].as_str()? {
            "chat" if audience => {
                let seat = match data["comment"].as_str()?.trim() {
                    "1" => 0,
                    "2" => 1,
                    _ => return None,
                };
                Some(Event::Team {
                    seat,
                    viewer: self.viewer(data)?,
                    received: Instant::now(),
                })
            }
            "like" if !audience => {
                // likeCount is a delta. The room total may predate this match.
                let count = u32::try_from(number(&data["likeCount"])?)
                    .ok()
                    .filter(|&n| n > 0)?;
                if let Some(id) = number(&data["msgId"])
                    .or_else(|| number(&data["common"]["msgId"]))
                    .filter(|&id| id != 0)
                {
                    if self.recent_likes.contains(&id) {
                        return None;
                    }
                    if self.recent_likes.len() == RECENT_IDS {
                        self.recent_likes.pop_front();
                    }
                    self.recent_likes.push_back(id);
                }
                Some(Event::Likes {
                    count,
                    received: Instant::now(),
                })
            }
            "gift" => {
                let gift = self.gift_data(data)?;
                Some(Event::Gift(
                    gift,
                    if audience { self.viewer(data) } else { None },
                ))
            }
            _ => None,
        }
    }

    #[cfg(test)]
    fn gift(&mut self, text: &str) -> Option<Gift> {
        match self.event(text, false)? {
            Event::Gift(gift, _) => Some(gift),
            _ => None,
        }
    }

    fn gift_data(&mut self, data: &Value) -> Option<Gift> {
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
        let extended = &data["extendedGiftInfo"];
        let id = [
            &data["giftId"],
            &details["id"],
            &details["gift_id"],
            &extended["id"],
        ]
        .into_iter()
        .filter_map(number)
        .find(|&n| n > 0);
        let name = [&data["giftName"], &details["name"], &extended["name"]]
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
        let coins = [data, details, extended]
            .into_iter()
            .flat_map(|part| [&part["diamondCount"], &part["diamond_count"]])
            .filter_map(number)
            .filter_map(|n| u32::try_from(n).ok())
            .find(|&n| n > 0);
        Some(Gift {
            coins,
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
    // Discovery only establishes the connection. Discard anything that
    // arrives before the streamer explicitly starts interactions.
    let feed = Arc::new(Mutex::new(Inbox {
        paused: true,
        ..Inbox::default()
    }));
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
    {
        let mailbox = sink.upgrade().ok_or(())?;
        let mut inbox = mailbox.lock().map_err(drop)?;
        inbox.reader = Some(std::thread::current());
        inbox.connected = true;
    }
    let mut decoder = Decoder::default();
    while let Some(mailbox) = sink.upgrade() {
        // Sample before the read. After Start, Resume or a rematch, discard
        // already buffered events until we reach an empty socket in that
        // epoch. No lock is held across WebSocket reads or decoding.
        let (epoch, audience, armed) = {
            let inbox = mailbox.lock().map_err(drop)?;
            (inbox.epoch, inbox.audience, inbox.accepting())
        };
        match socket.read() {
            Ok(Message::Text(text)) if armed => {
                let Some(event) = decoder.event(text.as_str(), audience) else {
                    continue;
                };
                let mut inbox = mailbox.lock().map_err(drop)?;
                if !inbox.paused && epoch == inbox.epoch {
                    inbox.push(event);
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                mailbox.lock().map_err(drop)?.drained = epoch;
                std::thread::park_timeout(Duration::from_millis(20));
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
