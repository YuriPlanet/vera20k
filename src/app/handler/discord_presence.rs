// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Desktop activity is a projection of the visible game. Only the worker
//! touches Discord. No account, chat, room name or launch arguments go to it.

use super::{FrontendState, GameScreen, Maps, MatchState, Strings};
use crate::app::match_runtime::session::SessionMode;
use crate::app::shell_route::ShellRoute;
use crate::map::scenario_menu::MapMenuEntry;
use crate::skirmish_launch::SkirmishLaunchSession;
use crate::util::discord_ipc::IpcSocket;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Public identifier of the VERA20K game application.
const APPLICATION: &str = "1578830580760584343";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Activity {
    details: String,
    state: Option<String>,
    start: Option<u64>,
}

impl Activity {
    fn page(details: &str) -> Self {
        Self {
            details: details.to_owned(),
            state: None,
            start: None,
        }
    }

    fn match_card(
        label: &str,
        title: Option<String>,
        seats: Option<&SkirmishLaunchSession>,
        start: Option<u64>,
    ) -> Self {
        let details = match title {
            Some(title) => format!("{label} · {title}"),
            None => label.to_owned(),
        };
        let state = seats.and_then(|setup| {
            let humans = setup.humans.iter().filter(|h| !h.is_observer()).count();
            let ai = setup.opponents.len();
            let players = match humans {
                0 if ai == 0 => return None,
                0 => return Some(format!("{ai} AI")),
                1 => "1 player".to_owned(),
                _ => format!("{humans} players"),
            };
            Some(if ai == 0 {
                players
            } else {
                format!("{players} · {ai} AI")
            })
        });
        Self {
            details,
            state,
            start,
        }
    }

    fn payload(&self) -> Value {
        let mut activity = json!({
            "details": self.details,
            "assets": { "large_image": "vera20k", "large_text": "VERA20K" },
            "buttons": [{ "label": "Download VERA20K", "url": "https://vera20k.org/#download" }]
        });
        if let Some(state) = &self.state {
            activity["state"] = json!(state);
        }
        if let Some(start) = self.start {
            activity["timestamps"] = json!({ "start": start });
        }
        activity
    }
}

// A user map's title can be missing, or the catalog may substitute a file
// name. Never use a path or an unbounded string as a public profile label.
fn map_title(raw: &str) -> Option<String> {
    let title: String = raw
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let raw = title.trim();
    if raw.is_empty() || raw.contains(['/', '\\']) || raw.starts_with("MISSING:") {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    // Some catalog entries append a player range to the file fallback.
    if lower.split_whitespace().any(|word| {
        [".map", ".mpr", ".mmx", ".yro", ".yrm", ".ini", ".sed"]
            .iter()
            .any(|ext| word.ends_with(ext))
    }) {
        return None;
    }
    Some(raw[..raw.floor_char_boundary(90)].trim_end().to_owned())
}

fn offline_map(launch: &SkirmishLaunchSession, catalog: &[MapMenuEntry]) -> Option<String> {
    let file = launch.selected_map_file.as_deref()?;
    let map = catalog
        .iter()
        .find(|map| map.file_name.eq_ignore_ascii_case(file))?;
    map_title(&map.display_name)
}

fn current_map(game: &MatchState, maps: &Maps, strings: &Strings, room: bool) -> Option<String> {
    if let Some(name) =
        crate::app::match_runtime::session::map_display_name(maps.catalog(), &game.session)
            .and_then(map_title)
    {
        return Some(name);
    }
    if room {
        return None;
    }
    if let Some(launch) = game.startup.offline_launch()
        && let Some(title) = offline_map(launch, maps.catalog().shell_maps())
    {
        return Some(title);
    }
    let raw = game.map_meta.basic().name.as_deref()?;
    if raw.contains(':') {
        return map_title(&strings.label(raw, ""));
    }
    map_title(raw)
}

fn observer_seat(launch: &SkirmishLaunchSession) -> bool {
    launch
        .humans
        .get(launch.local_player_index)
        .is_some_and(|seat| seat.is_observer())
}

fn describe(
    frontend: &FrontendState,
    game: &MatchState,
    maps: &Maps,
    strings: &Strings,
    start: Option<u64>,
) -> Activity {
    let route = frontend.chrome.shell_route();
    let room = match frontend.chrome.screen() {
        GameScreen::MainMenu if route == ShellRoute::NetworkSetup => true,
        GameScreen::MainMenu => {
            return Activity::page(match route {
                ShellRoute::Wol | ShellRoute::WolLobby
                    if crate::app::shell_wol::lobby::quick_match_runner(frontend.wol.as_ref()) =>
                {
                    "Quick Match"
                }
                ShellRoute::WolLobby => "Browsing online games",
                ShellRoute::LanLobby => "Browsing LAN games",
                ShellRoute::Skirmish => "Setting up a skirmish",
                ShellRoute::Campaign => "Choosing a campaign",
                ShellRoute::Mods | ShellRoute::MixMods | ShellRoute::GetMods => "Browsing mods",
                _ => "Main menu",
            });
        }
        GameScreen::Loading => return Activity::page("Loading a game"),
        GameScreen::MissionResult { .. } => return Activity::page("Match results"),
        GameScreen::InGame => false,
    };
    let seats = game.session.network_setup().or_else(|| {
        if room {
            None
        } else {
            game.startup.offline_launch()
        }
    });
    let label = if room {
        if game.session.shell_mode() == Some(SessionMode::Lan) {
            "LAN lobby"
        } else {
            "Online lobby"
        }
    } else if game.match_diagnostics.is_replay_playback() {
        "Watching a replay"
    } else if game.is_watching() || seats.is_some_and(observer_seat) {
        "Spectating"
    } else if game.session.campaign_room().is_some() {
        "Co-op campaign"
    } else {
        match game.session_mode() {
            SessionMode::Campaign => "Campaign",
            SessionMode::Skirmish => "Skirmish",
            SessionMode::Lan => "LAN match",
            SessionMode::Wol => "Online match",
            SessionMode::Other => "In battle",
        }
    };
    Activity::match_card(label, current_map(game, maps, strings, room), seats, start)
}

#[derive(Default)]
pub(in crate::app) struct Presence {
    sender: Option<SyncSender<Activity>>,
    last: Option<Activity>,
    start: Option<u64>,
    next_sample: Option<Instant>,
}

impl Presence {
    pub(super) fn disconnect(&mut self) {
        // Dropping the sender wakes the worker, even during reconnect backoff.
        self.sender = None;
        self.last = None;
        self.next_sample = None;
    }

    pub(super) fn update(
        &mut self,
        enabled: bool,
        frontend: &FrontendState,
        game: &MatchState,
        maps: &Maps,
        strings: &Strings,
    ) {
        let playing = matches!(frontend.chrome.screen(), GameScreen::InGame);
        if !self.should_sample(enabled, playing) {
            return;
        }
        // A worker can own the world for part of a frame. Try again on the
        // next wake with a readable view, without joining a simulation tick.
        if playing && game.sim_runtime.runtime().is_none() {
            return;
        }
        self.next_sample = Some(Instant::now() + Duration::from_secs(1));
        self.publish(describe(frontend, game, maps, strings, self.start));
    }

    fn should_sample(&mut self, enabled: bool, playing: bool) -> bool {
        if playing != self.start.is_some() {
            self.start = playing.then(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            });
            self.next_sample = None;
        }
        if !enabled {
            if self.sender.is_some() || self.next_sample.is_some() {
                self.disconnect();
            }
            return false;
        }
        self.next_sample.is_none_or(|due| Instant::now() >= due)
    }

    fn publish(&mut self, activity: Activity) {
        if self.last.as_ref() == Some(&activity) {
            return;
        }
        if self.sender.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            if std::thread::Builder::new()
                .name("discord-presence".into())
                .spawn(move || run(rx))
                .is_err()
            {
                self.next_sample = Some(Instant::now() + Duration::from_secs(60));
                return;
            }
            self.sender = Some(tx);
        }
        if let Some(tx) = &self.sender {
            match tx.try_send(activity.clone()) {
                Ok(()) => self.last = Some(activity),
                Err(TrySendError::Full(_)) => {} // Resample instead of blocking a frame.
                Err(TrySendError::Disconnected(_)) => self.disconnect(),
            }
        }
    }
}

// A channel still yields its buffered value after the owner has opted out.
// Check that the sender is still present after draining any updates that
// arrived during the handshake, before handing a card to Discord.
fn ready_to_publish(rx: &Receiver<Activity>, activity: &mut Activity) -> bool {
    loop {
        match rx.try_recv() {
            Ok(next) => *activity = next,
            Err(mpsc::TryRecvError::Disconnected) => return false,
            Err(mpsc::TryRecvError::Empty) => return true,
        }
    }
}

fn run(rx: Receiver<Activity>) {
    let Ok(mut activity) = rx.recv() else { return };
    let mut socket: Option<IpcSocket> = None;
    let mut due = Instant::now();
    loop {
        // Coalesce short-lived menu transitions, rate-limit changes, and refresh
        // idle sessions so Discord can be opened or restarted during play.
        match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(next) => {
                activity = next;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if socket.is_none() {
            socket = IpcSocket::connect_any()
                .and_then(|mut ipc| {
                    ipc.handshake(APPLICATION)?;
                    Ok(ipc)
                })
                .ok();
        }
        if let Some(ipc) = &mut socket {
            if !ready_to_publish(&rx, &mut activity) {
                break;
            }
            if ipc.set_activity(activity.payload()).is_err() {
                socket = None;
            }
        }
        let sent = Instant::now();
        let wait = if socket.is_some() { 45 } else { 10 };
        match rx.recv_timeout(Duration::from_secs(wait)) {
            Ok(next) => {
                activity = next;
                due = sent + Duration::from_secs(4);
            }
            Err(RecvTimeoutError::Timeout) => due = Instant::now(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(ipc) = socket {
        ipc.close_gracefully();
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, battle_session};

    #[test]
    fn match_card_shares_only_public_details_and_excludes_observers() {
        let mut setup = battle_session(
            "/private/maps/file.map",
            &[(LaunchCountry::Russia, AiDifficulty::Easy)],
        );
        setup.humans[0].name = "Private player".into();
        let mut observer = setup.humans[0].clone();
        observer.set_observer(true);
        setup.humans.push(observer);
        assert!(!observer_seat(&setup));
        setup.local_player_index = 1;
        assert!(observer_seat(&setup));
        let card = Activity::match_card(
            "Skirmish",
            map_title("[8] Oceania"),
            Some(&setup),
            Some(123),
        );
        assert_eq!(
            card.payload(),
            json!({
                "details": "Skirmish · [8] Oceania",
                "state": "1 player · 1 AI",
                "timestamps": { "start": 123 },
                "assets": { "large_image": "vera20k", "large_text": "VERA20K" },
                "buttons": [{ "label": "Download VERA20K", "url": "https://vera20k.org/#download" }]
            })
        );
        setup.humans[1].set_observer(false);
        setup.opponents.clear();
        let lobby = Activity::match_card("Online lobby", None, Some(&setup), None).payload();
        assert_eq!(lobby["details"], "Online lobby");
        assert_eq!(lobby["state"], "2 players");
        assert!(lobby.get("timestamps").is_none());
        let menu = Activity::page("Main menu").payload();
        assert!(menu.get("state").is_none() && menu.get("timestamps").is_none());
    }

    #[test]
    fn map_names_never_use_paths_file_fallbacks_or_broken_unicode() {
        for label in [
            "",
            " \t\n",
            "/tmp/demo",
            "C:\\Maps\\arena",
            "SPAWNMAP.INI",
            "name.\u{202e}Map",
            "RandMap.Sed",
            "custom.MAP (2-4)",
            "MISSING:'Map:NoName'",
        ] {
            assert_eq!(map_title(label), None, "{label:?}");
        }
        assert_eq!(
            map_title("  \u{2066}海\n岛\u{2069} ").as_deref(),
            Some("海岛")
        );
        let long = format!("1{}", "海".repeat(90));
        assert_eq!(map_title(&long).unwrap(), format!("1{}", "海".repeat(29)));
    }

    #[test]
    fn offline_skirmish_uses_the_catalog_label_even_if_file_case_differs() {
        let setup = battle_session("EXAMPLE.MAP", &[]);
        let mut map = MapMenuEntry {
            file_name: "example.map".into(),
            display_name: "Island Battle (2-4)".into(),
            author: None,
            preview: Default::default(),
            multiplayer_start_waypoints: vec![],
            player_capacity: 4,
            preview_source_bounds: None,
        };
        assert_eq!(
            offline_map(&setup, std::slice::from_ref(&map)).as_deref(),
            Some("Island Battle (2-4)")
        );
        map.display_name = "example.map (2-4)".into();
        assert_eq!(offline_map(&setup, &[map]), None);
    }

    #[test]
    fn opt_out_during_handshake_discards_even_a_buffered_match_update() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut presence = Presence {
            sender: Some(tx),
            ..Default::default()
        };
        let mut current = Activity::page("Main menu");
        presence.publish(Activity::page("Loading a game"));
        assert!(ready_to_publish(&rx, &mut current));
        assert_eq!(current.details, "Loading a game");
        presence.publish(Activity::page("Skirmish"));
        assert!(!presence.should_sample(false, true));
        assert!(!ready_to_publish(&rx, &mut current));
    }

    #[test]
    fn disabling_during_a_match_disconnects_even_inside_the_sample_interval() {
        let mut presence = Presence::default();
        assert!(!presence.should_sample(false, false));
        assert!(presence.sender.is_none());
        assert!(presence.should_sample(true, true));
        let start = presence.start.unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        presence.sender = Some(tx);
        let card = Activity::match_card("Campaign", None, None, Some(start));
        presence.publish(card.clone());
        assert_eq!(rx.try_recv().unwrap(), card);
        presence.publish(card);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        presence.next_sample = Some(Instant::now() + Duration::from_secs(60));
        assert!(!presence.should_sample(true, true));
        assert!(!presence.should_sample(false, true));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert!(presence.last.is_none());
        assert!(presence.should_sample(true, true));
        assert_eq!(presence.start, Some(start));
        assert!(presence.should_sample(true, false));
        assert!(presence.start.is_none());
    }
}
