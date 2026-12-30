//! The game's mirror of the server-side buddy list and the buddies'
//! statuses: one owner for the names `0xB73AA8`, the locate queue
//! `0xB76980` with its pending locate `[0xB73ACC]`/`[0xB779D0]`, the status
//! map `0xB76990`, the channel map `0xB76608`, the ladder queue `0xB779B0`
//! and the game-list refresh time `[0xB778C8]`. The globals outlive every
//! WOL visit; `0x116`'s init and the lobby runner's entry clear them.
//!
//! Writers: the buddy-list sink `0x007AC220`, Add Buddy `0x0079DFE0`,
//! Remove `0x0079CBA0`, the status refresh `0x0079CE70` and `0x116`'s timer,
//! and the find sink's buddy branch (`0x007A9970`, taken whenever a buddy
//! locate is pending). The lobby's `DisplayBuddies` filter (`0x0077D4C0`)
//! and `0x116`'s rows (`0x0079AF10`) read them. VERA's modern UI, which
//! has no `0x116`, keeps the names (the filter and the player card) and the
//! ladder queue but sends no buddy locate. No RNG is drawn here.

use crate::util::time::{Duration, Instant};
use std::collections::{HashMap, VecDeque};

use super::service::{self, WolLadderRecord, WolServiceRequest};
use crate::app::frontend::online_owners::WolAccountOwner;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::renderer_state::RendererState;
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;
use crate::ui::wol_lobby::{GAME_CHANNEL, WolChannel};

/// The statuses the find sink stores (`0xB76990`); 6 has no writer.
pub const FIND_DISABLED: i32 = 1;
pub const OFFLINE: i32 = 2;
pub const ONLINE: i32 = 3;
pub const IN_CHAT: i32 = 4;
pub const IN_GAME: i32 = 5;
/// `0x84A21C` `Lob_40_` and `0x84A224` `Lob_35_` (Quick Match lobbies),
/// or a listed game's flags `0x800`/`0x1000` while `GameMode` is 4.
pub const QUICK_MATCH: i32 = 7;
pub const QUICK_MATCH_COOP: i32 = 8;

/// A pending locate younger than this (`time()` seconds) is waited for.
const LOCATE_HOLD: Duration = Duration::from_secs(5);
/// `0x116`'s timer re-requests the game list once `time() - [0xB778C8] >
/// 30`.
const GAMES_REFRESH: Duration = Duration::from_secs(30);
/// `0x0079D110` takes at most ten names off the ladder queue.
const LADDER_BATCH: usize = 10;

/// The mirror and its queues.
#[derive(Debug, Default)]
pub struct WolBuddies {
    names: Vec<String>,
    queue: VecDeque<String>,
    locating: Option<(String, Instant)>,
    statuses: HashMap<String, i32>,
    channels: HashMap<String, WolChannel>,
    ladder_queue: VecDeque<String>,
    games_at: Option<Instant>,
    /// `[0xB76E24]`: the selected buddy (static Wstring `0x0077CA30`);
    /// `0x116`'s init leaves it, and `0x11E`'s reply-to falls back to it.
    selected: String,
    /// VERA: the player the match's chat box asked the service to add, until
    /// it answers.
    adding: Vec<String>,
}

impl WolBuddies {
    pub fn selected(&self) -> &str {
        &self.selected
    }

    pub fn set_selected(&mut self, name: String) {
        self.selected = name;
    }

    pub fn clear_selected(&mut self) {
        self.selected.clear();
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn status(&self, name: &str) -> Option<i32> {
        self.statuses.get(name).copied()
    }

    pub fn channel(&self, name: &str) -> Option<&WolChannel> {
        self.channels.get(name)
    }

    /// VERA: the service sent the buddy list; the players the match's chat
    /// box asked to add who are on it now.
    pub fn take_added(&mut self, names: &[String]) -> Vec<String> {
        let listed = |asked: &String| names.iter().any(|name| name.eq_ignore_ascii_case(asked));
        let (added, waiting) = std::mem::take(&mut self.adding).into_iter().partition(listed);
        self.adding = waiting;
        added
    }

    /// VERA: the match's chat box waits for the service to add a buddy.
    pub fn adding(&self) -> bool {
        !self.adding.is_empty()
    }

    /// VERA: the service refused to add a buddy; the player, if the match's
    /// chat box asked. The service answers in the order it was asked.
    pub fn take_refused(&mut self) -> Option<String> {
        (!self.adding.is_empty()).then(|| self.adding.remove(0))
    }

    /// `0x0079C520`: a name that may become a buddy.
    pub fn valid_new(&self, name: &str, local: &str) -> bool {
        valid_new_buddy(&self.names, name, local)
    }

    /// `0x116`'s init and the lobby runner's entry: the names, the locate
    /// queue, the status map and the channel map.
    fn clear(&mut self) {
        self.names.clear();
        self.queue.clear();
        self.statuses.clear();
        self.channels.clear();
        self.adding.clear();
    }

    /// The add paths: the name joins the buddies, the locate queue and the
    /// ladder queue.
    fn append(&mut self, name: String) {
        self.queue.push_back(name.clone());
        self.ladder_queue.push_back(name.clone());
        self.names.push(name);
    }

    /// The locate kick every add path and the find sink share: a pending
    /// locate younger than 5 s is waited for; otherwise the queue's head
    /// becomes the pending locate.
    /// VERA: the modern UI has no `0x116`, the statuses' only reader, so it
    /// locates no buddy, and no pending buddy locate takes the answer to the
    /// player's own locate (`0x007A9986`).
    fn next_locate(&mut self, now: Instant, modern_ui: bool) -> Option<String> {
        if modern_ui {
            return None;
        }
        if let Some((_, sent)) = &self.locating
            && now.saturating_duration_since(*sent) < LOCATE_HOLD
        {
            return None;
        }
        self.locating = None;
        let name = self.queue.pop_front()?;
        self.locating = Some((name.clone(), now));
        Some(name)
    }

    /// `0x0079CBA0`: the name leaves the buddies and both maps; the locate
    /// queue keeps it.
    fn remove(&mut self, name: &str) {
        self.names.retain(|known| known != name);
        self.channels.remove(name);
        self.statuses.remove(name);
    }

    /// The find sink's buddy branch (`0x007A9986..0x007AA10B`) for the
    /// pending locate: the status from the channel (`games` is the game
    /// list `[0xB76AE8]`) or the result code, else the old one.
    fn located(&mut self, name: String, result: &Result<WolChannel, u32>, games: &[WolChannel]) {
        let old = self.status(&name).unwrap_or(0);
        let status = match result {
            Ok(channel) if channel.kind == 0 => {
                let prefix = |p: &str| {
                    channel
                        .name
                        .get(..p.len())
                        .is_some_and(|head| head.eq_ignore_ascii_case(p))
                };
                if prefix("Lob_40_") {
                    QUICK_MATCH
                } else if prefix("Lob_35_") {
                    QUICK_MATCH_COOP
                } else {
                    IN_CHAT
                }
            }
            Ok(channel) => {
                // GameMode is 4 throughout WOL: a listed game's flags
                // promote it to a Quick Match status.
                let listed = games.iter().find(|game| {
                    crate::util::native_string::crt_strcmpi(&game.name, &channel.name).is_eq()
                });
                match listed.map(|game| game.game_flags) {
                    Some(flags) if flags & 0x1000 != 0 => QUICK_MATCH_COOP,
                    Some(flags) if flags & 0x800 != 0 => QUICK_MATCH,
                    _ => IN_GAME,
                }
            }
            Err(0x0004_0131) => ONLINE,
            Err(0x0004_0130) => OFFLINE,
            Err(0x0004_0132) => FIND_DISABLED,
            Err(_) => old,
        };
        match result {
            Ok(channel) => {
                self.channels.insert(name.clone(), channel.clone());
            }
            Err(_) => {
                self.channels.remove(&name);
            }
        }
        self.statuses.insert(name, status);
    }

    fn ladder_batch(&mut self) -> Vec<String> {
        let count = self.ladder_queue.len().min(LADDER_BATCH);
        self.ladder_queue.drain(..count).collect()
    }
}

/// `0x0079C520` over `names`: not empty, not this user (`[0xB73E40]`,
/// case-insensitive), none of `" ,;"` (`0x0084BA18`) and not already a
/// buddy (case-insensitive).
pub fn valid_new_buddy(names: &[String], name: &str, local: &str) -> bool {
    !name.is_empty()
        && !name.eq_ignore_ascii_case(local)
        && !name.contains([' ', ',', ';'])
        && !names.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// The pending-locate kick: API+0x60 for the next queued name.
fn kick_locate(mut wol: Option<&mut WolVisit>, buddies: &mut WolBuddies) {
    let modern_ui = wol.as_deref().is_none_or(|visit| visit.modern_ui());
    if let Some(name) = buddies.next_locate(Instant::now(), modern_ui) {
        service::request(wol.as_deref_mut(), WolServiceRequest::Locate(name));
    }
}

/// `0x0079D110`: up to ten names of the ladder queue to the ladder API,
/// as ladder and high-score requests.
pub(super) fn request_ladder(mut wol: Option<&mut WolVisit>, buddies: &mut WolBuddies) {
    let names = buddies.ladder_batch();
    if !names.is_empty() {
        service::request(
            wol.as_deref_mut(),
            WolServiceRequest::LadderRecords(names.clone()),
        );
        service::request(wol, WolServiceRequest::HighScores(names));
    }
}

/// `0x116`'s init (`0x0079E6E6..0x0079E7FE`) and the lobby runner's entry
/// (`0x00787BC8..`): the mirror cleared, API+0xDC, then outside Quick
/// Match the status refresh `0x0079CE70`, then the ladder queue from the
/// (empty) buddies (`0x0079D2F0`).
pub(super) fn restart(mut wol: Option<&mut WolVisit>, buddies: &mut WolBuddies) {
    buddies.clear();
    service::request(wol.as_deref_mut(), WolServiceRequest::ListBuddies);
    if !super::quick_match::mode_active(wol.as_deref()) {
        refresh(wol.as_deref_mut(), buddies);
    }
    buddies.ladder_queue = buddies.names.iter().cloned().collect();
    request_ladder(wol, buddies);
}

/// `0x0079CE70` (and Refresh `0x704`, the timer body without its 30 s
/// test): the game list with autoping (`0x0077EF90(0x29, 1)`), the locate
/// queue rebuilt from the buddies and one locate started.
pub(super) fn refresh(mut wol: Option<&mut WolVisit>, buddies: &mut WolBuddies) {
    buddies.games_at = Some(Instant::now());
    buddies.queue = buddies.names.iter().cloned().collect();
    service::request(
        wol.as_deref_mut(),
        WolServiceRequest::ListChannels {
            kind: GAME_CHANNEL,
            flags: 1,
        },
    );
    kick_locate(wol, buddies);
}

/// `0x116`'s `WM_TIMER` 0 (every 1000 ms): the refresh once more than 30 s
/// passed since the last one.
pub(super) fn timer(wol: Option<&mut WolVisit>, buddies: &mut WolBuddies, now: Instant) {
    let due = buddies
        .games_at
        .is_none_or(|at| now.saturating_duration_since(at) > GAMES_REFRESH);
    if due {
        refresh(wol, buddies);
    }
}

/// `0x0079DFE0`'s Add after API+0xE0: a name the sink has not already added
/// joins the mirror, a locate starts and the ladder is asked.
pub(super) fn add(mut wol: Option<&mut WolVisit>, buddies: &mut WolBuddies, name: String) {
    service::request(
        wol.as_deref_mut(),
        WolServiceRequest::AddBuddy(name.clone()),
    );
    if !buddies
        .names
        .iter()
        .any(|known| known.eq_ignore_ascii_case(&name))
    {
        buddies.append(name);
        kick_locate(wol.as_deref_mut(), buddies);
    }
    request_ladder(wol, buddies);
}

/// VERA's chat box: whether its menu offers to add `name` as a buddy: there
/// is a service to ask, the name could be one, and neither side is a guest.
/// The game knows another guest only by an assigned name; the service refuses
/// one who chose a name.
pub fn can_add_in_match(
    wol: Option<&WolVisit>,
    buddies: &WolBuddies,
    name: &str,
    account: &WolAccountOwner,
) -> bool {
    wol.is_some_and(|visit| visit.api)
        && !account.guest()
        && !crate::ui::wol_account::is_guest_nickname(name)
        && buddies.valid_new(name, account.nickname())
}

/// VERA's chat box: asks the service to add `name` as a buddy. They join the
/// mirror when its answer lists them ([`buddy_list_received`]): it may refuse,
/// as it does for a guest.
pub fn add_in_match(wol: Option<&mut WolVisit>, buddies: &mut WolBuddies, name: String) {
    buddies.adding.push(name.clone());
    service::request(wol, WolServiceRequest::AddBuddy(name));
}

/// `0x0079CBA0`, then API+0xE4.
pub(super) fn remove(wol: Option<&mut WolVisit>, buddies: &mut WolBuddies, name: &str) {
    buddies.remove(name);
    service::request(wol, WolServiceRequest::RemoveBuddy(name.to_owned()));
}

/// The buddy-list sink `0x007AC220`: each valid user joins the mirror and
/// a locate starts; then the ladder is asked and an open `0x116` rebuilds
/// its rows and enables Refresh again.
pub(super) fn buddy_list_received(
    mut wol: Option<&mut WolVisit>,
    buddies: &mut WolBuddies,
    account: &WolAccountOwner,
    lobby_globals: &WolLobbyGlobals,
    runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    result: Result<Vec<String>, u32>,
) {
    let Ok(users) = result else {
        return;
    };
    let local = account.nickname().to_owned();
    for user in users {
        if buddies.valid_new(&user, &local) {
            buddies.append(user);
            kick_locate(wol.as_deref_mut(), buddies);
        }
    }
    request_ladder(wol.as_deref_mut(), buddies);
    super::buddy::buddies_changed(
        wol,
        buddies,
        lobby_globals,
        runtime,
        dialogs,
        window,
        strings,
        renderer,
        true,
    );
}

/// The find sink while a buddy locate is pending: the answer becomes that
/// buddy's status, an open `0x116` rebuilds its rows, and the next queued
/// name is located at once. False when no buddy locate is pending.
pub(super) fn located(
    mut wol: Option<&mut WolVisit>,
    buddies: &mut WolBuddies,
    lobby_globals: &WolLobbyGlobals,
    runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    result: &Result<WolChannel, u32>,
) -> bool {
    let Some((name, _)) = buddies.locating.take() else {
        return false;
    };
    let games = super::lobby::games(wol.as_deref()).to_vec();
    buddies.located(name, result, &games);
    super::buddy::buddies_changed(
        wol.as_deref_mut(),
        buddies,
        lobby_globals,
        runtime,
        dialogs,
        window,
        strings,
        renderer,
        false,
    );
    kick_locate(wol, buddies);
    true
}

/// The ladder table's limit: the sink empties a table holding more
/// (`0x007A31D3`).
const LADDER_TABLE_LIMIT: usize = 2000;

/// The ladder sink `0x007A3100`. In a match it only flags the sidebar, and
/// no records (or a failure) do nothing. Otherwise a table above 2000 records is emptied, and each record
/// with points (`+0x10`) other than -1 joins it and, under a rank sort,
/// sorts its user again (`0x007A3966..0x007A39C4`). Then the player list
/// is refilled (`0x00783C80`), the next batch asked and an open `0x116`
/// shows the statistics.
/// RESIDUAL: the sidebar's ladder-update flag (`0x007A3121`) has no reader
/// in VERA; the `0x57F` ladder list it fills instead of the player list is
/// not ported.
pub(super) fn ladder_received(
    mut wol: Option<&mut WolVisit>,
    buddies: &mut WolBuddies,
    lobby_globals: &mut WolLobbyGlobals,
    runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    records: Vec<WolLadderRecord>,
) {
    if wol.as_deref().is_none_or(|visit| visit.in_game) || records.is_empty() {
        return;
    }
    let ladder = lobby_globals.ladder_mut();
    if ladder.len() > LADDER_TABLE_LIMIT {
        ladder.clear();
    }
    for record in records {
        if record.points == -1 {
            continue;
        }
        let name = record.name.clone();
        lobby_globals
            .ladder_mut()
            .insert(name.to_ascii_lowercase(), record);
        super::lobby::rank_changed(wol.as_deref_mut(), lobby_globals, &name);
    }
    super::lobby::refill_players(wol.as_deref_mut(), lobby_globals, runtime);
    request_ladder(wol.as_deref_mut(), buddies);
    super::buddy::stats_changed(
        wol,
        buddies,
        lobby_globals,
        dialogs,
        window,
        strings,
        renderer,
    );
}

#[cfg(all(test, tests_app_online_wol))]
mod tests {
    use super::*;

    fn channel(kind: u32, name: &str, flags: u32) -> WolChannel {
        WolChannel {
            kind,
            name: name.into(),
            game_flags: flags,
            ..Default::default()
        }
    }

    #[test]
    fn validity_refuses_self_separators_and_known_buddies() {
        let mut buddies = WolBuddies::default();
        buddies.append("Tanya".into());
        assert!(buddies.valid_new("Boris", "Tester"));
        for name in ["", "tester", "a b", "a,b", "a;b", "TANYA"] {
            assert!(!buddies.valid_new(name, "Tester"), "{name}");
        }
    }

    #[test]
    fn a_buddy_added_in_a_match_is_confirmed_only_by_the_services_list() {
        let mut buddies = WolBuddies::default();
        let mut account = WolAccountOwner::default();
        account.set_nickname("Tester".into());
        assert!(!can_add_in_match(None, &buddies, "Boris", &account));
        add_in_match(None, &mut buddies, "Boris".into());
        assert!(buddies.names().is_empty(), "not before the answer");
        assert!(buddies.take_added(&["Tanya".into()]).is_empty());
        let listed = ["Tanya".into(), "boris".into()];
        assert_eq!(buddies.take_added(&listed), ["Boris"]);
        assert!(buddies.take_added(&listed).is_empty(), "said once");
        add_in_match(None, &mut buddies, "Zed".into());
        assert_eq!(buddies.take_refused().as_deref(), Some("Zed"));
        assert_eq!(buddies.take_refused(), None);
        // Two at once: each answer is about its own player.
        add_in_match(None, &mut buddies, "Yuri".into());
        add_in_match(None, &mut buddies, "Boris".into());
        assert_eq!(buddies.take_refused().as_deref(), Some("Yuri"));
        assert_eq!(buddies.take_added(&listed), ["Boris"]);
        // One still open when the next lobby visit begins is forgotten.
        add_in_match(None, &mut buddies, "Yuri".into());
        buddies.clear();
        assert!(!buddies.adding());
    }

    #[test]
    fn guests_neither_add_nor_are_offered_as_buddies() {
        let buddies = WolBuddies::default();
        let mut visit = WolVisit::open(false);
        visit.api = true;
        let mut account = WolAccountOwner::default();
        account.set_nickname("Tester".into());
        let offered = |account: &WolAccountOwner, name: &str| {
            can_add_in_match(Some(&visit), &buddies, name, account)
        };
        assert!(offered(&account, "Boris"));
        assert!(!offered(&account, "Tester"));
        assert!(!offered(&account, "Guest57216"), "an assigned guest name");
        assert!(offered(&account, "Guest1"), "a name someone chose");
        account.set_guest(true);
        assert!(!offered(&account, "Boris"), "a guest keeps no buddies");
        account.set_guest(false);
        assert!(offered(&account, "Boris"));
    }

    #[test]
    fn locates_wait_five_seconds_then_take_the_queue_head() {
        let mut buddies = WolBuddies::default();
        buddies.append("A".into());
        buddies.append("B".into());
        let now = Instant::now();
        assert_eq!(buddies.next_locate(now, false).as_deref(), Some("A"));
        assert_eq!(
            buddies.next_locate(now + Duration::from_secs(4), false),
            None
        );
        assert_eq!(
            buddies
                .next_locate(now + Duration::from_secs(5), false)
                .as_deref(),
            Some("B")
        );
        assert_eq!(
            buddies.next_locate(now + Duration::from_secs(11), false),
            None
        );
        assert!(buddies.locating.is_none());
    }

    /// VERA: the modern UI starts no buddy locate, so none is pending to
    /// take the answer to the player's own (`0x007A9986`).
    #[test]
    fn the_modern_ui_starts_no_buddy_locate() {
        let mut buddies = WolBuddies::default();
        buddies.append("A".into());
        assert_eq!(buddies.next_locate(Instant::now(), true), None);
        assert!(buddies.locating.is_none());
    }

    #[test]
    fn the_find_sink_maps_channels_and_codes_to_statuses() {
        let mut buddies = WolBuddies::default();
        let games = [channel(GAME_CHANNEL, "qm's_game", 0x800)];
        let cases = [
            (Ok(channel(0, "Lob_41_3", 0)), IN_CHAT),
            (Ok(channel(0, "lob_40_1", 0)), QUICK_MATCH),
            (Ok(channel(0, "Lob_35_0", 0)), QUICK_MATCH_COOP),
            (Ok(channel(GAME_CHANNEL, "x's_game", 0)), IN_GAME),
            (Ok(channel(GAME_CHANNEL, "QM's_game", 0)), QUICK_MATCH),
            (Err(0x0004_0131), ONLINE),
            (Err(0x0004_0132), FIND_DISABLED),
            (Err(0x0004_0130), OFFLINE),
            // An unknown code keeps the old status.
            (Err(0x8000_4005), OFFLINE),
        ];
        for (result, status) in cases {
            buddies.located("A".into(), &result, &games);
            assert_eq!(buddies.status("A"), Some(status), "{result:?}");
            assert_eq!(buddies.channel("A").is_some(), result.is_ok());
        }
        buddies.remove("A");
        assert_eq!(buddies.status("A"), None);
    }

    #[test]
    fn ladder_batches_take_ten_names() {
        let mut buddies = WolBuddies::default();
        for index in 0..12 {
            buddies.append(format!("n{index}"));
        }
        assert_eq!(buddies.ladder_batch().len(), 10);
        assert_eq!(buddies.ladder_batch(), ["n10", "n11"]);
        assert!(buddies.ladder_batch().is_empty());
    }
}
