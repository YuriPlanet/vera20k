//! Offline skirmish interactions. Only selected presets and team choices
//! can turn feed events into bounded, validated trainer requests.
mod audience;
pub use audience::Rematch;
mod dashboard;
mod feed;
mod layout;
mod likes;
mod modes;
mod picker;
mod presets;
pub(super) use modes::Guide;
pub use modes::{Effect, Mode, Page};
pub use picker::Source;

use super::{
    CheatPanelAction, CheatPanelData, CheatPanelState, SpawnCatalogEntry, SpawnFilter,
    SpawnHouseEntry,
};
use crate::app::os_clipboard::OsClipboard;
use crate::i18n::{tr, tr_fill};
use crate::util::time::{Duration, Instant};
pub use layout::WindowProfile;
pub(super) use layout::{CONTENT, Layout, Target};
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
    pub rival: Option<String>,
    pub wave: bool,
    pub effect: Effect,
    pub unit: String,
    pub count: u16,
    pub target_house: Option<String>,
    pub waypoint: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Modes,
    Guide,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Menu(Menu),
    Tab(Page),
    Mode(Mode),
    Guide,
    GuidePage(i8),
    Preview,
    CopyGuide,
    Start,
    Stop,
    Connect,
    Disconnect,
    Pause,
    Resume,
    UseLast,
    Browse(Source),
    Pick(usize),
    Turn(i8),
    Back,
    ClearSearch,
    Likes,
    Row(usize),
    Scroll(i8),
    New,
    Copy,
    Paste,
    Delete,
    Player(i8),
    Location(i8),
    Unit(i8),
    Effect(i8),
    Test,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Gift,
    Threshold,
    Cooldown,
    Unit,
    Count,
}

impl Field {
    pub(super) fn next(self) -> Self {
        match self {
            Self::Gift => Self::Threshold,
            Self::Threshold => Self::Cooldown,
            Self::Cooldown => Self::Unit,
            Self::Unit => Self::Count,
            Self::Count => Self::Gift,
        }
    }
}

#[derive(Default)]
pub(super) struct Edit {
    pub effect: Effect,
    pub gift: String,
    pub likes: bool,
    pub threshold: String,
    pub cooldown: String,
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
            likes: p.likes.is_some(),
            threshold: p.likes.map(|l| l.every.to_string()).unwrap_or_default(),
            cooldown: p.likes.map(|l| l.cooldown.to_string()).unwrap_or_default(),
            effect: p.effect,
            unit: p.unit.clone(),
            count: p.count.to_string(),
            player: p.player,
            waypoint: p.waypoint,
            exact_unit: true,
        }
    }

    pub fn visible(&self, field: Field) -> bool {
        match field {
            Field::Gift => !self.likes,
            Field::Threshold | Field::Cooldown => self.likes,
            Field::Unit => self.effect == Effect::Units,
            Field::Count => matches!(self.effect, Effect::Units | Effect::Credits),
        }
    }

    fn cycle_effect(&mut self, delta: i8) {
        use Effect::*;
        let choices = [Units, Credits, IronCurtain, Nuke, Storm];
        let index = choices.iter().position(|&value| value == self.effect);
        if let Some(&value) = cycle(&choices, index, delta) {
            self.effect = value;
            if value == Credits {
                self.count = "250".into();
                self.waypoint = None;
            } else {
                self.count = "1".into();
            }
        }
    }

    pub fn field(&mut self, field: Field) -> &mut String {
        match field {
            Field::Gift => &mut self.gift,
            Field::Threshold => &mut self.threshold,
            Field::Cooldown => &mut self.cooldown,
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
    pub mode: Mode,
    mode_to_save: Option<Mode>,
    pack: Vec<Preset>,
    pub page: Page,
    pub live: bool,
    /// The button has been pressed, but the socket reader hasn't finished
    /// draining the previous epoch. Don't advertise live gifts yet.
    pub starting: bool,
    pub game_paused: bool,
    pub guide: modes::Guide,
    pub guide_dirty: bool,
    opponent_ready: bool,
    duel: bool,
    pub audience: audience::Audience,
    cooldowns: Vec<(Effect, Instant)>,
    pub offline: bool,
    retry_at: Option<Instant>,
    pub activity: VecDeque<Notice>,
    pub recent: usize,
    pub dashboard: dashboard::Input,
    pub announcements: Vec<Announcement>,
    tick: u64,
    storm_delay: u64,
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
    pub recent_gifts: VecDeque<picker::Choice>,
    likes: likes::Meter,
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
    strike: Option<Effect>,
    through_tick: u64,
}

pub(super) struct Notice {
    pub gift: String,
    pub recipient: Option<String>,
    pub result: String,
    pub success: bool,
}

impl Streamer {
    pub fn active(&self) -> bool {
        self.live && !self.starting && self.connected && !self.paused && !self.game_paused
    }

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
                    .max((i + 1).saturating_sub(self.editor_rows()))
                    .min(self.rows.len().saturating_sub(self.editor_rows()));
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
            .min(self.rows.len().saturating_sub(self.editor_rows()));
    }

    fn draft(
        &self,
        catalog: &[SpawnCatalogEntry],
        houses: &[SpawnHouseEntry],
    ) -> Result<Preset, &'static str> {
        let e = &self.edit;
        let count = e.count.parse::<u16>().unwrap_or(0);
        let (unit, count) = match e.effect {
            Effect::Units => {
                let unit = e.unit_match(catalog).ok_or("VERA:CheatUnit")?;
                if !(1..=MAX_UNITS).contains(&count) {
                    return Err("VERA:StreamBadCount");
                }
                (unit.id.clone(), count)
            }
            Effect::Credits => {
                if !(1..=5000).contains(&count) {
                    return Err("VERA:StreamBadCredits");
                }
                (String::new(), count)
            }
            _ => (String::new(), 1),
        };
        let likes = if e.likes {
            let rule = likes::LikeRule {
                every: e.threshold.parse().unwrap_or(0),
                cooldown: e.cooldown.parse().unwrap_or(0),
            };
            if !rule.valid() {
                return Err("VERA:StreamBadLikes");
            }
            Some(rule)
        } else {
            None
        };
        let preset = Preset {
            likes,
            effect: e.effect,
            gift: e.gift.trim().to_owned(),
            unit,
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
            gift: self.trigger_label(p),
            player: p.player,
            test: false,
            rival: None,
            wave: false,
            effect: p.effect,
            target_house,
            unit: p.unit.clone(),
            waypoint: p.waypoint,
            count: match p.effect {
                Effect::Units => {
                    let limit = if self.mode == Mode::Custom {
                        MAX_UNITS
                    } else if matches!(p.unit.as_str(), "HTNK" | "APOC" | "ZEP") {
                        4
                    } else {
                        12
                    };
                    p.count.saturating_mul(repeats).min(limit)
                }
                Effect::Credits => p.count.saturating_mul(repeats).min(5000),
                _ => 1,
            },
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
        self.choose_mode(Mode::Custom);
        self.select(Some(i.min(self.rows.len().saturating_sub(1))));
        Ok(())
    }

    pub fn queued(&self) -> usize {
        self.pending.len()
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.live && self.connected {
            self.paused = paused;
            self.flush(paused || self.game_paused);
        }
    }

    fn flush(&mut self, paused: bool) {
        self.clear_like_queue();
        self.pending.clear();
        self.next_spawn = None;
        if let Some(feed) = &self.feed {
            let mut inbox = feed.lock().unwrap_or_else(|e| e.into_inner());
            inbox.track_likes = self.like_rule().is_some();
            inbox.transition(paused, self.mode == Mode::Audience);
            self.starting = !paused;
        }
    }

    fn stop(&mut self) {
        if self.live {
            self.page = Page::Play;
            self.dashboard.dismiss();
        }
        self.live = false;
        self.likes = likes::Meter::default();
        self.recent = 0;
        self.paused = false;
        self.dashboard.feedback = None;
        self.audience = audience::Audience::default();
        self.announcements.clear();
        self.guide.preview = false;
        self.guide.index = 0;
        self.flush(true);
    }

    fn disconnect(&mut self) {
        self.stop();
        self.feed = None;
        self.connected = false;
    }

    fn detect(&mut self, now: Instant) {
        if !self.available
            || !self.initialized
            || self.offline
            || self.running()
            || self.retry_at.is_some_and(|due| now < due)
        {
            return;
        }
        self.retry_at = Some(now + Duration::from_secs(3));
        self.feed = feed::connect();
    }

    fn cooling(&self, effect: Effect, now: Instant) -> bool {
        self.cooldowns
            .iter()
            .any(|&(e, until)| e == effect && until > now)
    }

    fn notice(&mut self, gift: String, result: String, success: bool) {
        self.record(gift, result, None, success);
    }

    fn record(&mut self, gift: String, result: String, recipient: Option<String>, success: bool) {
        self.message = match &recipient {
            Some(target) => format!("{gift}   •   {target}  {result}"),
            None => format!("{gift}   •   {result}"),
        };
        self.activity.push_front(Notice {
            gift,
            result,
            recipient,
            success,
        });
        self.activity.truncate(10);
        if self.live {
            self.recent = (self.recent + 1).min(3);
        }
    }

    fn poll(&mut self, now: Instant, game_paused: bool) -> (bool, Option<Spawn>) {
        self.detect(now);
        let Some(feed) = &self.feed else {
            return (false, None);
        };
        let muted = !self.live || game_paused || self.paused;
        let (connected, closed, starting, events, dropped) = {
            let mut inbox = feed.lock().unwrap_or_else(|e| e.into_inner());
            if inbox.paused != muted {
                inbox.transition(muted, self.mode == Mode::Audience);
            }
            (
                inbox.connected,
                inbox.closed,
                !muted && !inbox.accepting(),
                inbox.drain(),
                std::mem::take(&mut inbox.dropped),
            )
        };
        self.dropped = self.dropped.saturating_add(dropped);
        if closed {
            // Never deliver old orders after the link is gone. Count both
            // matched gifts in the inbox and groups waiting for the next slot.
            let unseen = events
                .iter()
                .filter(|event| matches!(event, feed::Event::Gift(gift, _) if self.active_rows().iter().any(|p| gift.matches(&p.gift))))
                .count();
            self.dropped = self
                .dropped
                .saturating_add((self.pending.len() + unseen) as u32);
            if self.connected || connected {
                self.message = tr("VERA:StreamLost");
            }
            if self.live {
                self.stop();
            }
            self.feed = None;
            self.connected = false;
            self.retry_at = Some(now + Duration::from_secs(3));
            return (true, None);
        }
        let mut changed = self.connected != connected
            || self.starting != starting
            || dropped > 0
            || !events.is_empty();
        self.starting = starting;
        if connected && !self.connected && self.message == tr("VERA:StreamLost") {
            self.message.clear();
        }
        self.connected = connected;
        if muted || starting {
            self.clear_like_queue();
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
        for event in events {
            let (gift, viewer) = match event {
                feed::Event::Likes { count, received } => {
                    self.add_likes(count, received, now);
                    continue;
                }
                feed::Event::Team {
                    viewer,
                    seat,
                    received,
                } => {
                    if now.saturating_duration_since(received) <= MAX_DELAY
                        && let Some(join) = self.join(viewer, seat)
                    {
                        if self.pending.len() < LIMIT / 2 {
                            self.pending.push_back((received, join));
                        } else {
                            self.dropped = self.dropped.saturating_add(1);
                        }
                    }
                    continue;
                }
                feed::Event::Gift(gift, viewer) => (gift, viewer),
            };
            self.remember_gift(&gift);
            // An explicit ID wins over a name if both refer to the same gift.
            let Some(rule) = self
                .active_rows()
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
                if !rule.gift.starts_with('#') {
                    order.gift = gift.label();
                }
                if self.mode == Mode::Audience {
                    self.team_order(&mut order, viewer);
                }
                self.pending.push_back((gift.received, order));
            } else {
                self.notice(gift.label(), tr("VERA:StreamNoPlayer"), false);
            }
        }
        let mut delivery = None;
        while self.next_spawn.is_none_or(|deadline| now >= deadline)
            && let Some((_, order)) = self.pending.pop_front()
        {
            if self.cooling(order.effect, now) {
                self.notice(order.gift, tr("VERA:StreamRecharging"), false);
                self.dropped = self.dropped.saturating_add(1);
                changed = true;
                continue;
            }
            self.next_spawn = Some(now + GAP);
            delivery = Some(order);
            break;
        }
        if self.like_waiting() {
            let likes = self.poll_likes(now);
            changed |= !self.like_waiting();
            delivery = delivery.or(likes);
        }
        (changed || delivery.is_some(), delivery)
    }
}

impl CheatPanelData {
    pub(super) fn stream_button(&mut self, button: Button) -> Option<CheatPanelAction> {
        let stream = &mut self.streamer;
        if !stream.available || !stream.initialized {
            return None;
        }
        if let Button::Menu(menu) = button {
            if !stream.visible(button) {
                return None;
            }
            let input = &mut stream.dashboard;
            input.menu = (input.menu != Some(menu)).then_some(menu);
            stream.confirm_delete = false;
            return None;
        }
        stream.dashboard.menu = None;
        if stream.live
            && !matches!(
                button,
                Button::Tab(_)
                    | Button::Guide
                    | Button::GuidePage(_)
                    | Button::CopyGuide
                    | Button::Stop
                    | Button::Pause
                    | Button::Resume
                    | Button::Mode(_)
            )
        {
            return None;
        }
        let confirm = std::mem::take(&mut stream.confirm_delete);
        stream.message.clear();
        stream.dashboard.feedback = None;
        match button {
            Button::Tab(page) => {
                stream.dashboard.dismiss();
                stream.page = page;
                stream.dashboard.browse_page = 0;
            }
            Button::Mode(mode) => {
                if stream.live {
                    stream.dashboard.show_feedback("VERA:StreamStopFirst");
                } else {
                    stream.choose_mode(mode);
                }
            }
            Button::Guide => {
                stream.guide.hidden = !stream.guide.hidden;
                stream.guide.preview = false;
            }
            Button::GuidePage(d) if stream.visible(button) => stream.page_guide(d),
            Button::CopyGuide if !stream.guide.lines.is_empty() => stream.clipboard = Some(button),
            Button::Preview if !stream.live && !stream.guide.lines.is_empty() => {
                stream.guide.index = 0;
                stream.guide.next = None;
                stream.guide.preview = !stream.guide.preview;
            }
            Button::Start if stream.page == Page::Play && stream.connected && !stream.live => {
                if let Some(warning) = stream.blocked_reason() {
                    stream.message = warning;
                } else {
                    stream.flush(false);
                    stream.live = true;
                    stream.recent = 0;
                    stream.dashboard.dismiss();
                    stream.dashboard.show_feedback("VERA:StreamReplay");
                    stream.guide.preview = false;
                    stream.guide.next = None;
                    stream.guide.index = 0;
                    stream.likes = likes::Meter::default();
                    stream.dropped = 0;
                }
            }
            Button::Stop => stream.stop(),
            Button::Connect => {
                stream.offline = false;
                stream.retry_at = None;
                stream.detect(Instant::now());
            }
            Button::Disconnect => {
                stream.offline = true;
                stream.disconnect();
            }
            Button::Pause | Button::Resume if stream.connected => {
                stream.set_paused(button == Button::Pause);
            }
            Button::UseLast if stream.visible(button) => {
                if let Some(choice) = stream.recent_gifts.front().cloned() {
                    stream.choose_gift(choice);
                }
            }
            Button::ClearSearch => {
                if let Some(picker) = &mut stream.dashboard.picker {
                    picker.query.clear();
                    picker.filter();
                }
            }
            Button::Browse(source) if stream.editing() => stream.browse(source),
            Button::Pick(slot) if stream.editing() => stream.pick_gift(slot),
            Button::Back => stream.dashboard.dismiss(),
            Button::Turn(d) => {
                if let Some(picker) = &mut stream.dashboard.picker {
                    picker.turn(d);
                }
            }
            Button::Likes if stream.editing() && !stream.edit.likes => stream.edit_likes(),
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
                    if stream.cooling(p.effect, Instant::now()) {
                        stream.message = tr("VERA:StreamRecharging");
                        return None;
                    }
                    let mut order = stream.order(&p, 1)?;
                    // A draft is always a custom rule, even when the Play
                    // screen still has a built-in pack selected.
                    order.count = p.count;
                    order.test = true;
                    stream.dashboard.show_feedback("VERA:StreamReplay");
                    return Some(CheatPanelAction::StreamSpawn(order));
                }
                Ok(p) => match stream.store(Some(p)) {
                    Ok(()) => stream.message = tr("VERA:StreamSaved"),
                    Err(key) => stream.message = tr(key),
                },
            },
            Button::Effect(d) => stream.edit.cycle_effect(d),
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
        if enabled {
            // A newly admitted dashboard supersedes any earlier suspended series.
            self.ending_audience = None;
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

    /// The active guide still needs the current houses after the window closes.
    pub fn needs_gift_editor(&self) -> bool {
        let s = &self.data.streamer;
        self.gifts_enabled() && (s.dashboard.request_open || s.dashboard.open || s.live)
    }

    pub fn gift_recharging(&self, effect: Effect) -> bool {
        self.data.streamer.cooling(effect, Instant::now())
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
        if spawn.wave {
            // Ambient waves never displace a viewer's announcement.
            return;
        }
        let player = if spawn.rival.is_some() {
            tr_fill("VERA:StreamTeam", &[("n", &(spawn.player + 1))])
        } else {
            Streamer::seat_label(spawn.player)
        };
        let result_text = |n: u16| match spawn.effect {
            Effect::Units => format!("+{n} {unit}"),
            Effect::Credits => format!("+{n} {}", spawn.effect.label()),
            _ => spawn.effect.label(),
        };
        let success = matches!(result, Ok(n) if n > 0);
        let detail = match &result {
            Ok(n) if *n == spawn.count => result_text(*n),
            Ok(n) => format!("{n}/{} {unit}", spawn.count),
            Err(message) => message.clone(),
        };
        if success
            && matches!(
                spawn.effect,
                Effect::Nuke | Effect::Storm | Effect::IronCurtain
            )
        {
            let seconds = if spawn.effect == Effect::IronCurtain {
                15
            } else {
                30
            };
            stream
                .cooldowns
                .push((spawn.effect, Instant::now() + Duration::from_secs(seconds)));
            stream.guide_dirty = true;
        }
        if !spawn.test
            && let Ok(n) = result.as_ref()
            && *n > 0
        {
            let recipient = if spawn.player == 0 && spawn.rival.is_none() {
                tr("VERA:StreamHost")
            } else {
                player.clone()
            };
            // A nuke descends for about 200 game frames. The storm has
            // its own rules-driven warning. Keep both labels visible
            // through impact even on slower speeds or during other gifts.
            let hold = match spawn.effect {
                Effect::Nuke => 260,
                Effect::Storm => stream.storm_delay.saturating_add(60),
                _ => 0,
            };
            let strike = (hold != 0).then_some(spawn.effect);
            stream
                .announcements
                .retain(|notice| notice.strike != strike);
            stream.announcements.push(Announcement {
                strike,
                through_tick: stream.tick.saturating_add(hold),
                gift: gift.clone(),
                result: format!("{recipient}   {}", result_text(*n)),
                color: stream
                    .player(spawn.player, &self.data.snapshot.houses)
                    .map(|h| h.color_rgb),
                expires: Instant::now() + Duration::from_secs(4),
            });
        }
        stream.record(gift, detail, result.is_ok().then_some(player), success);
        self.data.touch();
    }

    pub fn prepare_streamer(
        &mut self,
        dir: Option<&Path>,
        remembered_mode: Option<Mode>,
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
            let default_mode = if stream.path.as_deref().is_some_and(Path::is_file) {
                Mode::Custom
            } else {
                Mode::Reinforcements
            };
            stream.select_mode(remembered_mode.unwrap_or(default_mode));
            self.data.touch();
            return;
        }
        match stream.clipboard.take() {
            Some(Button::CopyGuide) => {
                let copied = clipboard.copy_text(&stream.guide_text());
                stream.dashboard.show_feedback(if copied {
                    "VERA:StreamGuideCopied"
                } else {
                    "VERA:StreamCopyError"
                });
            }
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

    pub fn refresh_gift_guide(&mut self) {
        self.data.update_guide();
    }

    pub fn poll_streamer(&mut self, game_paused: bool, tick: u64, storm_delay: i32) {
        if !self.gifts_enabled() {
            return;
        }
        let now = Instant::now();
        let stream = &mut self.data.streamer;
        stream.tick = tick;
        stream.storm_delay = storm_delay.max(0) as u64;
        let before = stream.cooldowns.len();
        stream.cooldowns.retain(|&(_, until)| until > now);
        stream.guide_dirty |= before != stream.cooldowns.len();
        self.data.update_guide();
        let stream = &mut self.data.streamer;
        let was_paused = std::mem::replace(&mut stream.game_paused, game_paused);
        let visible = stream.guide_visible();
        let expired = stream.dashboard.expire_feedback(now);
        if stream.guide.tick(now, visible) || game_paused != was_paused || expired {
            self.data.touch();
        }
        let notices = &mut self.data.streamer.announcements;
        let before = notices.len();
        notices.retain(|notice| now < notice.expires || tick < notice.through_tick);
        if notices.len() != before {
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
