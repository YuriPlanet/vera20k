//! Offline skirmish gift presets. The background reader can only supply gifts.
//! Only saved rules can turn them into a bounded, validated trainer request.
mod dashboard;
mod feed;
mod layout;
mod presets;

use super::{
    CheatPanelAction, CheatPanelData, CheatPanelState, SpawnCatalogEntry, SpawnFilter,
    SpawnHouseEntry,
};
use crate::app::os_clipboard::OsClipboard;
use crate::i18n::{tr, tr_fill};
use crate::util::time::{Duration, Instant};
pub(super) use layout::{Layout, Target};
pub(super) use presets::MAX_PRESETS;
use presets::Preset;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

pub const SUPPORTED: bool = cfg!(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux"
));

pub(super) const ROWS: usize = 4;
const MAX_UNITS: u16 = 50;
const GAP: Duration = Duration::from_millis(500);
const MAX_DELAY: Duration = Duration::from_secs(10);
const LIMIT: usize = 20;

fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawn {
    pub gift: String,
    pub player: usize,
    pub test: bool,
    pub unit: String,
    pub count: u16,
    pub target_house: Option<String>,
    pub waypoint: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Presets,
    Activity,
    Connect,
    Disconnect,
    Pause,
    Resume,
    UseLast,
    Row(usize),
    Scroll(i8),
    New,
    Copy,
    Paste,
    Delete,
    Player(i8),
    Location(i8),
    Unit(i8),
    Test,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Gift,
    Unit,
    Count,
}

impl Field {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Gift => Self::Unit,
            Self::Unit => Self::Count,
            Self::Count => Self::Gift,
        }
    }
}

#[derive(Default)]
pub(super) struct Edit {
    pub gift: String,
    pub unit: String,
    pub count: String,
    pub player: usize,
    pub waypoint: Option<u32>,
    // A saved ID missing from a different mod must not match a partial name.
    exact_unit: bool,
}

impl Edit {
    fn from_preset(p: &Preset) -> Self {
        Self {
            gift: p.gift.clone(),
            unit: p.unit.clone(),
            count: p.count.to_string(),
            player: p.player,
            waypoint: p.waypoint,
            exact_unit: true,
        }
    }

    pub fn field(&mut self, field: Field) -> &mut String {
        match field {
            Field::Gift => &mut self.gift,
            Field::Unit => {
                self.exact_unit = false;
                &mut self.unit
            }
            Field::Count => &mut self.count,
        }
    }

    pub fn unit_match<'a>(
        &self,
        catalog: &'a [SpawnCatalogEntry],
    ) -> Option<&'a SpawnCatalogEntry> {
        let query = self.unit.trim().to_lowercase();
        if query.is_empty() {
            return None;
        }
        catalog
            .iter()
            .filter(|e| e.category != SpawnFilter::Building)
            .find(|e| e.id.eq_ignore_ascii_case(&query))
            .or_else(|| {
                if self.exact_unit {
                    return None;
                }
                catalog.iter().find(|e| {
                    e.category != SpawnFilter::Building
                        && (e.display_name.to_lowercase().contains(&query)
                            || e.id.to_lowercase().contains(&query))
                })
            })
    }

    fn cycle_unit(&mut self, catalog: &[SpawnCatalogEntry], delta: i8) {
        let units: Vec<_> = catalog
            .iter()
            .filter(|e| e.category != SpawnFilter::Building)
            .collect();
        let selected = self
            .unit_match(catalog)
            .and_then(|entry| units.iter().position(|&e| e.id == entry.id));
        if let Some(next) = cycle(&units, selected, delta) {
            self.unit.clone_from(&next.id);
        }
    }
}

fn cycle<T>(items: &[T], selected: Option<usize>, delta: i8) -> Option<&T> {
    if items.is_empty() {
        return None;
    }
    let index = match selected {
        Some(i) => (i as isize + delta as isize).rem_euclid(items.len() as isize) as usize,
        None if delta < 0 => items.len() - 1,
        None => 0,
    };
    items.get(index)
}

#[derive(Default)]
pub(super) struct Streamer {
    pub available: bool,
    pub activity_open: bool,
    pub activity: VecDeque<Notice>,
    pub dashboard: dashboard::Input,
    pub announcement: Option<Announcement>,
    pub message: String,
    initialized: bool,
    path: Option<PathBuf>,
    pub rows: Vec<Preset>,
    pub selected: Option<usize>,
    pub first: usize,
    pub edit: Edit,
    pub confirm_delete: bool,
    clipboard: Option<Button>,
    // Freeze the seat order once for this match. An eliminated player must
    // never redirect their gifts to the next player on the list.
    players: Vec<String>,
    waypoints: Vec<Option<u32>>,
    feed: Option<feed::Feed>,
    pub connected: bool,
    pub paused: bool,
    pub last_gift: Option<String>,
    pub dropped: u32,
    pending: VecDeque<(Instant, Spawn)>,
    next_spawn: Option<Instant>,
}

/// The only gift data drawn on the battlefield. History and errors stay private.
pub(super) struct Announcement {
    pub gift: String,
    pub result: String,
    pub color: Option<[u8; 3]>,
    expires: Instant,
}

pub(super) struct Notice {
    pub gift: String,
    pub result: String,
    pub success: bool,
}

impl Streamer {
    pub fn running(&self) -> bool {
        self.feed.is_some()
    }

    pub fn player<'a>(
        &self,
        n: usize,
        houses: &'a [SpawnHouseEntry],
    ) -> Option<&'a SpawnHouseEntry> {
        if n == 0 {
            return houses.iter().find(|h| h.is_local);
        }
        let key = self.players.get(n - 1)?;
        houses.iter().find(|h| h.house_key == *key)
    }

    pub fn seat_label(player: usize) -> String {
        if player == 0 {
            tr("VERA:CheatMe")
        } else {
            tr_fill("VERA:StreamSeat", &[("n", &player)])
        }
    }

    pub fn location(&self, waypoint: Option<u32>) -> String {
        match waypoint {
            None => tr("VERA:StreamBase"),
            Some(n) if self.waypoints.contains(&waypoint) => {
                tr_fill("VERA:StreamWaypoint", &[("n", &n)])
            }
            Some(n) => format!("{} !", tr_fill("VERA:StreamWaypoint", &[("n", &n)])),
        }
    }

    fn select(&mut self, index: Option<usize>) {
        self.confirm_delete = false;
        self.selected = index.filter(|&i| i < self.rows.len());
        self.edit = match self.selected {
            Some(i) => {
                self.first = self
                    .first
                    .min(i)
                    .max((i + 1).saturating_sub(ROWS))
                    .min(self.rows.len().saturating_sub(ROWS));
                Edit::from_preset(&self.rows[i])
            }
            None => Edit {
                count: "1".into(),
                ..Edit::default()
            },
        };
    }

    pub fn scroll(&mut self, delta: i8) {
        self.first = self
            .first
            .saturating_add_signed(delta as isize)
            .min(self.rows.len().saturating_sub(ROWS));
    }

    fn draft(
        &self,
        catalog: &[SpawnCatalogEntry],
        houses: &[SpawnHouseEntry],
    ) -> Result<Preset, &'static str> {
        let e = &self.edit;
        let unit = e.unit_match(catalog).ok_or("VERA:CheatUnit")?;
        let count = e
            .count
            .parse::<u16>()
            .ok()
            .filter(|n| (1..=MAX_UNITS).contains(n))
            .ok_or("VERA:StreamBadCount")?;
        let preset = Preset {
            gift: e.gift.trim().to_owned(),
            unit: unit.id.clone(),
            count,
            player: e.player,
            waypoint: e.waypoint,
        };
        if !preset.valid() {
            return Err("VERA:StreamBadGift");
        }
        if self.player(e.player, houses).is_none() {
            return Err("VERA:StreamNoPlayer");
        }
        if !self.waypoints.contains(&e.waypoint) {
            return Err("VERA:StreamNoWaypoint");
        }
        Ok(preset)
    }

    fn order(&self, p: &Preset, repeats: u16) -> Option<Spawn> {
        let target_house = if p.player == 0 {
            None
        } else {
            Some(self.players.get(p.player - 1)?.clone())
        };
        Some(Spawn {
            gift: p.gift.clone(),
            player: p.player,
            test: false,
            target_house,
            unit: p.unit.clone(),
            waypoint: p.waypoint,
            count: p.count.saturating_mul(repeats).min(MAX_UNITS),
        })
    }

    fn store(&mut self, replacement: Option<Preset>) -> Result<(), &'static str> {
        let mut rows = self.rows.clone();
        let i = self.selected.unwrap_or(rows.len());
        if let Some(p) = replacement {
            if rows
                .iter()
                .enumerate()
                .any(|(j, other)| i != j && p.gift.to_lowercase() == other.gift.to_lowercase())
            {
                return Err("VERA:StreamDuplicate");
            }
            if i == rows.len() {
                if rows.len() == presets::MAX_PRESETS {
                    return Err("VERA:StreamFull");
                }
                rows.push(p);
            } else {
                rows[i] = p;
            }
        } else if i < rows.len() {
            rows.remove(i);
        } else {
            return Err("VERA:StreamSelect");
        }
        let path = self.path.as_ref().ok_or("VERA:StreamWriteError")?;
        presets::save(path, &rows).map_err(|_| "VERA:StreamWriteError")?;
        self.rows = rows;
        self.select(Some(i.min(self.rows.len().saturating_sub(1))));
        Ok(())
    }

    pub fn queued_units(&self) -> u32 {
        self.pending
            .iter()
            .map(|(_, spawn)| u32::from(spawn.count))
            .sum()
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.connected {
            self.paused = paused;
            self.flush(paused);
        }
    }

    fn flush(&mut self, paused: bool) {
        self.pending.clear();
        self.next_spawn = None;
        if let Some(feed) = &self.feed {
            let mut inbox = feed.lock().unwrap_or_else(|e| e.into_inner());
            inbox.paused = paused;
            inbox.gifts.clear();
        }
    }

    fn disconnect(&mut self) {
        self.feed = None;
        self.connected = false;
        self.paused = false;
        self.flush(false);
    }

    fn notice(&mut self, gift: String, result: String, success: bool) {
        self.message = format!("{gift}   •   {result}");
        self.activity.push_front(Notice {
            gift,
            result,
            success,
        });
        self.activity.truncate(10);
    }

    fn poll(&mut self, now: Instant, game_paused: bool) -> (bool, Option<Spawn>) {
        let Some(feed) = &self.feed else {
            return (false, None);
        };
        let muted = game_paused || self.paused;
        let (connected, closed, gifts, dropped) = {
            let mut inbox = feed.lock().unwrap_or_else(|e| e.into_inner());
            inbox.paused = muted;
            (
                inbox.connected,
                inbox.closed,
                std::mem::take(&mut inbox.gifts),
                std::mem::take(&mut inbox.dropped),
            )
        };
        self.dropped = self.dropped.saturating_add(dropped);
        if closed {
            // Never deliver old orders after the link is gone. Count both
            // matched gifts in the inbox and groups waiting for the next slot.
            let unseen = gifts
                .iter()
                .filter(|gift| self.rows.iter().any(|p| gift.matches(&p.gift)))
                .count();
            self.dropped = self
                .dropped
                .saturating_add((self.pending.len() + unseen) as u32);
            self.message = tr(if connected || self.connected {
                "VERA:StreamLost"
            } else {
                "VERA:StreamFailed"
            });
            self.disconnect();
            return (true, None);
        }
        let mut changed = self.connected != connected || dropped > 0 || !gifts.is_empty();
        self.connected = connected;
        if muted {
            changed |= !self.pending.is_empty();
            self.pending.clear();
            self.next_spawn = None;
            return (changed, None);
        }
        while self
            .pending
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > MAX_DELAY)
        {
            self.pending.pop_front();
            self.dropped = self.dropped.saturating_add(1);
            changed = true;
        }
        for gift in gifts {
            self.last_gift = Some(gift.label());
            // An explicit ID wins over a name if both refer to the same gift.
            let Some(rule) = self
                .rows
                .iter()
                .filter(|r| gift.matches(&r.gift))
                .max_by_key(|r| r.gift.starts_with('#'))
            else {
                continue;
            };
            if self.pending.len() == LIMIT
                || now.saturating_duration_since(gift.received) > MAX_DELAY
            {
                self.dropped = self.dropped.saturating_add(1);
            } else if let Some(mut order) = self.order(rule, gift.repeats) {
                order.gift = gift.label();
                self.pending.push_back((gift.received, order));
            } else {
                self.notice(gift.label(), tr("VERA:StreamNoPlayer"), false);
            }
        }
        if self.next_spawn.is_none_or(|deadline| now >= deadline)
            && let Some((_, order)) = self.pending.pop_front()
        {
            self.next_spawn = Some(now + GAP);
            return (true, Some(order));
        }
        (changed, None)
    }
}

impl CheatPanelData {
    pub(super) fn stream_button(&mut self, button: Button) -> Option<CheatPanelAction> {
        let stream = &mut self.streamer;
        if !stream.available || !stream.initialized {
            return None;
        }
        let confirm = std::mem::take(&mut stream.confirm_delete);
        stream.message.clear();
        match button {
            Button::Presets | Button::Activity => {
                stream.activity_open = button == Button::Activity;
            }
            Button::Connect if !stream.running() => {
                stream.feed = feed::connect();
                stream.last_gift = None;
                stream.dropped = 0;
                if !stream.running() {
                    stream.message = tr("VERA:StreamFailed");
                }
            }
            Button::Disconnect => stream.disconnect(),
            Button::Pause | Button::Resume if stream.connected => {
                stream.set_paused(button == Button::Pause);
            }
            Button::UseLast => {
                if let Some(name) = &stream.last_gift {
                    stream.edit.gift.clone_from(name);
                }
            }
            Button::Row(i) => stream.select(Some(i)),
            Button::Scroll(d) => stream.scroll(d),
            Button::New => {
                stream.select(None);
                stream.dashboard.field = Some(Field::Gift);
            }
            Button::Copy | Button::Paste => stream.clipboard = Some(button),
            Button::Delete if stream.selected.is_some() && !confirm => {
                stream.confirm_delete = true;
                stream.message = tr("VERA:StreamConfirm");
            }
            Button::Delete => match stream.store(None) {
                Ok(()) => stream.message = tr("VERA:StreamRemoved"),
                Err(key) => stream.message = tr(key),
            },
            Button::Save | Button::Test => match stream.draft(&self.catalog, &self.snapshot.houses)
            {
                Err(key) => stream.message = tr(key),
                Ok(p) if button == Button::Test => {
                    let mut order = stream.order(&p, 1)?;
                    order.test = true;
                    return Some(CheatPanelAction::StreamSpawn(order));
                }
                Ok(p) => match stream.store(Some(p)) {
                    Ok(()) => stream.message = tr("VERA:StreamSaved"),
                    Err(key) => stream.message = tr(key),
                },
            },
            Button::Unit(d) => stream.edit.cycle_unit(&self.catalog, d),
            Button::Player(d) => {
                let choices: Vec<_> = (0..=stream.players.len())
                    .filter(|&i| stream.player(i, &self.snapshot.houses).is_some())
                    .collect();
                let current = choices.iter().position(|&i| i == stream.edit.player);
                if let Some(&index) = cycle(&choices, current, d) {
                    stream.edit.player = index;
                }
            }
            Button::Location(d) => {
                let current = stream
                    .waypoints
                    .iter()
                    .position(|&v| v == stream.edit.waypoint);
                if let Some(&location) = cycle(&stream.waypoints, current, d) {
                    stream.edit.waypoint = location;
                }
            }
            _ => {}
        }
        None
    }
}

impl CheatPanelState {
    pub fn allow_streamer(&mut self, enabled: bool) {
        if self.data.streamer.available == enabled {
            return;
        }
        self.data.streamer = Streamer {
            available: enabled,
            ..Streamer::default()
        };
        self.data.streamer.dashboard.request_open = enabled;
        if !enabled {
            self.data
                .pending_actions
                .retain(|a| !matches!(a, CheatPanelAction::StreamSpawn(_)));
        }
        self.data.touch();
    }

    pub fn gifts_enabled(&self) -> bool {
        self.data.admitted && self.data.streamer.available
    }

    /// While the dashboard is closed, live spawns still validate against
    /// the simulation. No need to rebuild the editor's house list every frame.
    pub fn needs_gift_editor(&self) -> bool {
        let input = &self.data.streamer.dashboard;
        self.gifts_enabled() && (input.request_open || input.open)
    }

    pub fn report_gift(&mut self, spawn: &Spawn, result: Result<u16, String>) {
        let unit = self
            .data
            .catalog
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(&spawn.unit))
            .map_or(spawn.unit.as_str(), |e| e.display_name.as_str());
        let stream = &mut self.data.streamer;
        let gift = if spawn.test {
            format!("{} / {}", tr("VERA:StreamTest"), spawn.gift)
        } else {
            spawn.gift.clone()
        };
        let player = Streamer::seat_label(spawn.player);
        let success = matches!(result, Ok(n) if n > 0);
        let detail = match &result {
            Ok(n) if *n == spawn.count => format!("{player}   +{n} {unit}"),
            Ok(n) => format!("{player}   {n}/{} {unit}", spawn.count),
            Err(message) => message.clone(),
        };
        if !spawn.test
            && let Ok(n) = result.as_ref()
            && *n > 0
        {
            let recipient = if spawn.player == 0 {
                tr("VERA:StreamHost")
            } else {
                player
            };
            stream.announcement = Some(Announcement {
                gift: gift.clone(),
                result: format!("{recipient}   +{n} {unit}"),
                color: stream
                    .player(spawn.player, &self.data.snapshot.houses)
                    .map(|h| h.color_rgb),
                expires: Instant::now() + Duration::from_secs(4),
            });
        }
        stream.notice(gift, detail, success);
        self.data.touch();
    }

    pub fn prepare_streamer(
        &mut self,
        dir: Option<&Path>,
        clipboard: &mut OsClipboard,
        players: impl FnOnce() -> Vec<String>,
        valid_waypoint: impl Fn(u32) -> bool,
    ) {
        let stream = &mut self.data.streamer;
        if !stream.available {
            return;
        }
        if !stream.initialized {
            stream.initialized = true;
            stream.players = players();
            stream.waypoints = std::iter::once(None)
                .chain(
                    (0..crate::map::waypoints::WAYPOINT_SLOT_COUNT)
                        .filter(|&n| valid_waypoint(n))
                        .map(Some),
                )
                .collect();
            stream.path = dir.map(|p| p.join("StreamerGifts.json"));
            stream.rows = match stream.path.as_deref().map(presets::load) {
                Some(Ok(list)) => list,
                None => presets::starter_set(),
                Some(Err(())) => {
                    // Do not replace unreadable or newer presets with defaults.
                    stream.path = None;
                    stream.message = tr("VERA:StreamReadError");
                    Vec::new()
                }
            };
            stream.select(Some(0));
            self.data.touch();
            return;
        }
        match stream.clipboard.take() {
            Some(Button::Copy) => {
                let copied = stream
                    .selected
                    .and_then(|i| stream.rows[i].code())
                    .is_some_and(|code| clipboard.copy_text(&code));
                stream.message = tr(if copied {
                    "VERA:StreamCopied"
                } else {
                    "VERA:StreamCopyError"
                });
            }
            Some(Button::Paste) => {
                if let Some(p) = clipboard.text().as_deref().and_then(Preset::from_code) {
                    stream.select(
                        stream
                            .rows
                            .iter()
                            .position(|r| r.gift.to_lowercase() == p.gift.to_lowercase()),
                    );
                    stream.edit = Edit::from_preset(&p);
                    stream.message = tr("VERA:StreamPasted");
                } else {
                    stream.message = tr("VERA:StreamPasteError");
                }
            }
            _ => return,
        }
        self.data.touch();
    }

    pub fn poll_streamer(&mut self, game_paused: bool) {
        let now = Instant::now();
        if self
            .data
            .streamer
            .announcement
            .as_ref()
            .is_some_and(|notice| now >= notice.expires)
        {
            self.data.streamer.announcement = None;
            self.data.touch();
        }
        let (changed, order) = self.data.streamer.poll(now, game_paused);
        if let Some(spawn) = order {
            self.queue_action(CheatPanelAction::StreamSpawn(spawn));
        }
        if changed {
            self.data.touch();
        }
    }
}

#[cfg(all(
    test,
    tests_app_leaf,
    any(target_os = "windows", target_os = "macos", target_os = "linux")
))]
mod tests;
