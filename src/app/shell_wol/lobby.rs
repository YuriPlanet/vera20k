//! The custom lobby runner `0x00787770` and dialog `0x113`'s app adapter.
//!
//! The runner creates `0x113` hidden behind the wait box, prints the MOTD,
//! requests the chat-lobby list, joins a lobby picked by `0x00788180` and
//! only then shows the dialog. While it shows, its proc `0x0078AC10` drives
//! the lists, chat, sorts, Create (`0x00789B60`) and Join (`0x00789960`
//! with admission `0x0079BA60` and the join `0x00788800`), and the chat
//! sink's OnJoin (`0x007A5890`) answers joins. Every service exchange is a
//! [`WolServiceRequest`]/[`WolServiceEvent`]; nothing here fabricates a
//! result. No RNG is drawn on these paths.
//!
//! Records the WOL globals hold (`0xB76AE8` games, `0xB73E18` lobbies,
//! `0xB77908` users, `0xB76B44` current and `0xB73BE8` pending channel) live
//! in [`WolLobby`]; the dialog's children in [`WolLobbyState`]. The process
//! globals the runner keeps across visits are [`WolLobbyGlobals`].
//!
//! The Buddy List runner `0x0079F140` (WOL mode 5, [`super::buddy`]) runs
//! the same Create (`0x00789B60`) and Join (`0x00789960`) over the empty
//! backdrop with `0x116` ended, so a [`WolLobby`] with [`Runner::Buddy`]
//! carries its records and its Create/Join steps; `0x113` never shows then,
//! and where that runner's tails differ the buddy owner continues. The
//! Quick Match runner `0x0079FC40` ([`super::quick_match`],
//! [`Runner::QuickMatch`]) likewise keeps its lobby, game channel and users
//! here, with the native mode 1-3 branches of the shared sinks.

use crate::app::shell_route::ShellRoute;
use crate::util::time::{Duration, Instant};

use super::WolPage;
use super::service::{self, WolServiceEvent, WolServiceRequest};
use crate::app::frontend::shell_layout;
use crate::app::shell_lan::ChatTargets;
use crate::app::shell_network_setup as setup;
use crate::app::ui_sound::UiSound;
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::modal::ShellBox;
use crate::ui::wol_chat::{self, WolChatFilter, WolChatLine, WolLobbyChatLine};
use crate::ui::wol_lobby::*;
use crate::ui::wol_shell::WolWaitBox;

mod create;
mod events;
mod help;
mod input;
mod join;
mod runners;
mod visit;
use help::scenario_description;

use super::{
    WOL_LOBBY_DIALOG, WolEffects, WolRuntime, WolShellOwners, WolSlide, WolVisit, buddies, buddy,
    leaf, page, persona, player_card, quick_match, translation,
};
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
#[cfg(test)]
use create::republished_limit;
#[cfg(test)]
use create::slot_ex_info;
pub use create::{commit_create, republish_channel};
use create::{
    create_confirmed, create_ended, created_channel, ex_info, leave_then_create, send_create,
};
use events::in_setup_channel;
pub(super) use events::{
    ReceivedMessage, channel_ban, kicked, located, message_received, net_status, page_received,
    page_result, service_event,
};
pub(super) use help::locale_name;
pub use help::{badge_help, player_badge, status_help};
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
pub use input::ime_edit_rect;
#[cfg(any(target_os = "android", target_os = "horizon"))]
pub use input::ime_gui;
pub use input::{create_layout, key_press, popup_scale, sync};
pub(super) use input::{cursor_moved, mouse};
#[cfg(test)]
use join::JoinErrorReply;
#[cfg(test)]
use join::join_error_reply;
pub use join::{
    WATCH_BANNED, WATCH_KICKED, WATCH_MATCH_ACTIVE, WATCH_UNKNOWN_MATCH, WATCHERS_FULL,
};
use join::{
    QUEUED_LIST_TAG, RUNNING_LIST_TAG, RUNNING_NOT_WATCHABLE, WATCH_LIST_TAG, created,
    enter_game_as_guest, join_failed_tail, joined, request_games,
};
pub use runners::host_setup_left;
use runners::new_runner;
pub(super) use runners::{
    buddy_dialog_opens, buddy_find_game, buddy_join, buddy_runner_resumes, open_runner,
    quick_match_box, quick_match_create, quick_match_join, quick_match_join_game,
    quick_match_leave_and_return,
};
use visit::{
    back_to_room, selected_admits, take_visit, visit_failed, visit_joined, visit_room_left,
    visit_settles, visit_user_joined, visit_user_left,
};
pub use visit::{page_target, visit_ends};
pub use visit::{visit_lobby, visiting};

/// The list wait `0x0077F120` gives up after 30 s.
const LIST_WAIT: Duration = Duration::from_millis(30_000);
// The initial VERA public lobby; native diagnostic catalogs keep their rooms.
pub const PUBLIC_LOBBY_NAME: &str = "Lob_41_2";
/// The modern UI's name for `PUBLIC_LOBBY_NAME` in place of its base name
/// `TXT_LOB_3` (index `2 % 8`, retail "German Bunker"); the legacy UI keeps
/// the retail names.
const PUBLIC_LOBBY_TITLE: &str = "VERA20K Online";
const PUBLIC_LOBBY_BASE: usize = 2;
/// `0x00788800`/`0x00789B60`: at most 150 x 100 ms for the leave.
const LEAVE_WAIT: Duration = Duration::from_millis(15_000);
/// The game list. VERA asks every 5 s, so a game someone creates shows up
/// soon; native `SetTimer(0, 30000)` asked every 30.
const GAMES_PERIOD: Duration = Duration::from_millis(5_000);
/// `SetTimer(1, 53000)`: the lobbies.
const LOBBIES_PERIOD: Duration = Duration::from_millis(53_000);
/// Refresh `0x55D` disables itself for `SetTimer(0x55D, 3000)`.
const REFRESH_HOLD: Duration = Duration::from_millis(3000);
/// VERA: how long the room a player waits to join may be missing from both
/// the game list and the running matches before the wait ends. A room whose
/// next match starts is in neither while its players connect and probe (up
/// to a minute).
const NEXT_ROOM_GONE: Duration = Duration::from_millis(120_000);
/// RESIDUAL: a custom game's channel takes 7 users natively (`0xC3`'s proc
/// `0x0078DB70` sets `[0xB77DC4] = 7` at `0x0078DC57`, which `0x00789B60`
/// copies into the record); VERA's takes every network slot, for 30 players.
const CREATE_MAX_USERS: i32 = crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT as i32;
/// The create result `0x800401F8` shows `TXT_BAD_CHANKEY`.
const BAD_CHANNEL_KEY: u32 = 0x8004_01F8;

/// Globals the lobby keeps for the process (BSS 0 at start; the WOL reset
/// `0x00780110` leaves them alone).
#[derive(Debug, Clone, Default)]
pub struct WolLobbyGlobals {
    /// `[0xB77DD4]`: the chat lobby number the picker rejoins.
    lobby_number: i32,
    /// `[0xB77E44]` and `[0xB77E48]`.
    game_sort: GameSort,
    player_sort: PlayerSort,
    /// `[0xA8B540]`: Create's Limit Screen Resolution.
    limit_resolution: bool,
    /// `[0xB77E8C]`: the `0xCF` control that last notified, never reset.
    page_last_control: u16,
    /// The ladder table `0xB77D80` (`[0xB77E0C]` outside mode 3; `0x00780110`
    /// clears only the clan and mode-3 tables) and the high-score table
    /// `0xB76640`, keyed by the ASCII-lowered name the lookups use
    /// (`0x007B5B30`).
    /// RESIDUAL: Quick Match's mode-3 ladder table `0xB73AF8`, which the
    /// WOL reset clears, shares this table.
    ladder: std::collections::HashMap<String, service::WolLadderRecord>,
    high_scores: std::collections::HashMap<String, service::WolHighScoreRecord>,
    /// VERA: the VERA20K Online season the tables were filled in, `None`
    /// before its first `ladder` event ([`Self::ladder_season`]).
    ladder_season: Option<Option<u32>>,
    /// VERA: what the online page's games hide, as the player last ticked it
    /// (Hide Full, Hide Locked).
    room_filter: RoomFilter,
}

impl WolLobbyGlobals {
    pub fn lobby_number(&self) -> i32 {
        self.lobby_number
    }

    pub fn set_lobby_number(&mut self, number: i32) {
        self.lobby_number = number;
    }

    pub fn game_sort(&self) -> GameSort {
        self.game_sort
    }

    pub fn player_sort(&self) -> PlayerSort {
        self.player_sort
    }

    pub fn page_last_control_mut(&mut self) -> &mut u16 {
        &mut self.page_last_control
    }

    pub fn ladder(&self) -> &std::collections::HashMap<String, service::WolLadderRecord> {
        &self.ladder
    }

    pub fn ladder_mut(
        &mut self,
    ) -> &mut std::collections::HashMap<String, service::WolLadderRecord> {
        &mut self.ladder
    }

    /// VERA: a `ladder` event from VERA20K Online's `season` (`None` when
    /// none runs). A season other than the one the tables were filled in
    /// empties both, so the season before's ranks and badges go; true then,
    /// for the listed players to be asked again (docs/en/lobby-protocol.md).
    pub fn ladder_season(&mut self, season: Option<u32>) -> bool {
        let changed = self.ladder_season.is_some_and(|held| held != season);
        self.ladder_season = Some(season);
        if changed {
            self.ladder.clear();
            self.high_scores.clear();
        }
        changed
    }
}

/// The user-list sink sends its ladder batch once it holds more than 20
/// names (`0x007A74E3`) and takes names from the first 99 users only
/// (`0x007A7454`).
const LADDER_BATCH_LIMIT: usize = 20;
const LADDER_LISTED_USERS: usize = 100;

/// The decoded result of a joined channel: its record and its users.
pub use crate::app::services_protocol::WolJoined;

#[derive(Debug, Clone)]
enum Step {
    /// The runner's first list (`ListChannels(0, 0)`) behind the wait box.
    ListingLobbies {
        deadline: Instant,
    },
    /// A chat-lobby join; `entry` shows the dialog afterwards.
    JoiningLobby {
        entry: bool,
        request: Option<OnlineRequest>,
    },
    Ready,
    /// A leave before a join or create (`WOL:LeavingChannel`).
    Leaving {
        deadline: Instant,
        then: AfterLeave,
    },
    Creating {
        observe: bool,
        channel: WolChannel,
        request: Option<OnlineRequest>,
    },
    JoiningGame {
        request: Option<OnlineRequest>,
    },
    /// The visitor keeps their seat until the online lobby commits the join.
    SwitchingRoom {
        request: Option<OnlineRequest>,
    },
    /// The Buddy List runner's second game-list request for Join.
    FindingGame {
        name: String,
        deadline: Instant,
    },
    /// VERA: a watch row's `watch` behind the wait box, until the lobby
    /// grants it ([`watch_admitted`]) or refuses it.
    Watching {
        match_id: String,
        request: Option<OnlineRequest>,
    },
    /// VERA: the room's Lobby, until the public lobby's `joined` marked
    /// `visit` ([`visit_lobby`]).
    Visiting {
        request: Option<OnlineRequest>,
    },
}

/// Correlation for the online provider only. The lobby step continues to own
/// admission; this ID prevents an old HTTP error from ending a later attempt.
#[derive(Debug, Clone, Copy)]
struct OnlineRequest {
    id: u64,
    deadline: Instant,
}

impl Step {
    fn online_request(&self) -> Option<OnlineRequest> {
        match self {
            Self::JoiningLobby { request, .. }
            | Self::JoiningGame { request }
            | Self::SwitchingRoom { request }
            | Self::Creating { request, .. }
            | Self::Watching { request, .. }
            | Self::Visiting { request } => *request,
            _ => None,
        }
    }

    fn online_request_mut(&mut self) -> Option<&mut Option<OnlineRequest>> {
        match self {
            Self::JoiningLobby { request, .. }
            | Self::JoiningGame { request }
            | Self::SwitchingRoom { request }
            | Self::Creating { request, .. }
            | Self::Watching { request, .. }
            | Self::Visiting { request } => Some(request),
            _ => None,
        }
    }

    fn bind_online_request(&mut self, id: u64, now: Instant) -> bool {
        let Some(request) = self.online_request_mut() else {
            return false;
        };
        *request = Some(OnlineRequest {
            id,
            deadline: now + LIST_WAIT,
        });
        true
    }

    fn accepts_online_result(&self, id: u64) -> bool {
        self.online_request()
            .is_some_and(|request| request.id == id)
    }

    // A switch is retried under its original request ID. A timed leave
    // would evict the player from their original room on a lost reply.
    fn timed_request(&self) -> Option<OnlineRequest> {
        if matches!(self, Self::SwitchingRoom { .. }) {
            None
        } else {
            self.online_request()
        }
    }

    fn take_leave_continuation(&mut self) -> Option<AfterLeave> {
        if !matches!(self, Self::Leaving { .. }) {
            return None;
        }
        let Self::Leaving { then, .. } = std::mem::replace(self, Self::Ready) else {
            unreachable!("checked leaving step");
        };
        Some(then)
    }
}

/// Bind the transport request to the existing join/create step before sending.
pub fn bind_online_request(wol: Option<&mut WolVisit>, id: u64) -> bool {
    lobby_mut(wol).is_some_and(|lobby| lobby.step.bind_online_request(id, Instant::now()))
}

/// Whether a response still belongs to the current lobby admission.
pub fn online_request_pending(wol: Option<&WolVisit>, id: u64) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.step.accepts_online_result(id))
}

pub fn switching_room(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| matches!(lobby.step, Step::SwitchingRoom { .. }))
}

/// A rejected online command enters the same reducer as a service callback;
/// that event is returned for the caller to route through `service_event`.
/// Stale failures cannot close a different attempt, even for the same room.
#[must_use]
pub fn online_request_failed(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
    id: u64,
    code: u32,
) -> Option<WolServiceEvent> {
    let lobby = lobby(targets.wol.as_ref())?;
    if !lobby.step.accepts_online_result(id) {
        return None;
    }
    let event = match lobby.step {
        Step::Creating { .. } => WolServiceEvent::Created(Err(code)),
        Step::Watching { .. } => WolServiceEvent::WatchRefused(code),
        Step::Visiting { .. } => {
            visit_failed(
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                renderer,
            );
            return None;
        }
        _ => WolServiceEvent::Joined(Err(code)),
    };
    Some(event)
}

#[derive(Debug, Clone)]
enum AfterLeave {
    Join {
        channel: WolChannel,
        key: String,
        game: bool,
        entry: bool,
    },
    Create {
        channel: WolChannel,
        key: String,
        observe: bool,
        ranked: bool,
    },
    /// The Quick Match runner's exit (`0x007A03A0..0x007A0410`): it
    /// returns 0 whether or not the leave finished.
    Return,
}

/// What closing a lobby box continues with.
#[derive(Debug, Clone)]
enum BoxThen {
    /// `0x007A5890`'s failure tail; `close` when it set event 5.
    JoinFailed { close: bool },
    /// Create's boxes: the lobby back with Join disabled.
    CreateFailed,
    /// VERA: a refused watch's box: the lobby's commands back.
    WatchFailed,
    /// `0x00789960`'s `WOL:ResolutionLimited*` Yes/No.
    Resolution { channel: WolChannel },
    /// The runner gives up and returns 0: the welcome.
    Close,
    /// `0x007AB670`'s box for this user's kick out of a chat lobby.
    Kicked,
    /// A box of the Quick Match runner.
    QuickMatch(QuickMatchBoxThen),
}

/// What closing a Quick Match runner's box continues with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QuickMatchBoxThen {
    /// The runner returns 0 at once (the lobby-list boxes,
    /// `0x0079FD37..0x0079FE44`).
    Return,
    /// The runner's exit tail, then 0 (`0x007A0282`).
    Exit,
    /// Create's boxes: `0x00789B60` returned 0.
    CreateFailed,
}

/// Which runner owns the records and the Create/Join steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    /// The custom lobby runner `0x00787770` with `0x113`.
    Lobby,
    /// The Buddy List runner `0x0079F140`: `0x113` never exists.
    Buddy,
    /// The Quick Match runner `0x0079FC40` with `0x117`.
    QuickMatch,
}

/// Result of an ordinary refresh of the public lobby's watch list.
pub enum WatchListRefresh {
    Failed,
    Listed,
    Unsupported,
}

/// One runner of the custom lobby.
#[derive(Debug)]
pub struct WolLobby {
    pub runner: Runner,
    pub ui: WolLobbyState,
    games: Vec<WolChannel>,
    lobbies: Vec<WolChannel>,
    members: Vec<WolMember>,
    current: Option<WolChannel>,
    pending: Option<WolChannel>,
    /// `0x113` shows (it is created hidden).
    pub shown: bool,
    /// `Shell__DrawEmptyBackdrop` painted over the dialog for a popup or a
    /// Create/Join wait.
    pub covered: bool,
    pub wait: Option<WolWaitBox>,
    message: Option<(ShellBox, BoxThen)>,
    step: Step,
    postmatch: bool,
    games_at: Instant,
    lobbies_at: Instant,
    refresh_at: Option<Instant>,
    /// A game join's result that arrived while the dialog slid out.
    deferred: Option<Result<WolJoined, u32>>,
    /// `0x00789960`'s record while its password popup `0xE1` runs.
    joining: Option<WolChannel>,
    /// VERA: the passworded match ID waiting for password popup `0xE1`.
    watching_key: Option<String>,
    /// VERA: the running matches the modern list shows, those to watch
    /// first.
    matches: Vec<service::WolMatch>,
    /// This public lobby has already warned about a failed watch-list refresh.
    watch_list_stale: bool,
    /// VERA: the public lobby this player looks round from their game room
    /// ([`visit_lobby`]).
    visit: Option<LobbyVisit>,
    /// VERA: the room of a running match this player waits to join.
    next_room: Option<NextRoom>,
}

/// VERA: the room of a running match this player waits to join once the
/// match ends (docs/en/Networking.md, the game list). The player stays in the
/// chat lobby meanwhile; [`join_next_room`] joins.
#[derive(Debug)]
struct NextRoom {
    /// [`WolChannel::id`].
    id: String,
    /// The room's name when the player asked, for the lines about the wait.
    name: String,
    /// Since when neither list has shown the room.
    unseen_since: Option<Instant>,
}

impl NextRoom {
    /// The room, open again in the game list. By its id: while its match
    /// plays, another room may take its name.
    fn listed<'a>(&self, games: &'a [WolChannel]) -> Option<&'a WolChannel> {
        games.iter().find(|channel| channel.id == self.id)
    }

    /// Whether the room may still open: a list shows it, or it has been
    /// missing from both for less than [`NEXT_ROOM_GONE`].
    fn still_there(
        &mut self,
        games: &[WolChannel],
        matches: &[service::WolMatch],
        now: Instant,
    ) -> bool {
        if self.listed(games).is_some() || matches.iter().any(|watch| watch.room_id == self.id) {
            self.unseen_since = None;
            return true;
        }
        let since = *self.unseen_since.get_or_insert(now);
        now < since + NEXT_ROOM_GONE
    }
}

/// VERA: the public lobby a game room's member visits (docs/en/lobby-protocol.md
/// "Visiting the lobby"). The runner's channel and members stay the room's,
/// which goes on hidden; the lobby page shows these.
#[derive(Debug)]
struct LobbyVisit {
    channel: WolChannel,
    members: Vec<WolMember>,
}

impl WolLobby {
    fn watch_refresh_notice(&mut self, refresh: WatchListRefresh) -> Option<&'static str> {
        // Quick Match and the buddy runner have no public watch list.
        if self.runner != Runner::Lobby {
            return None;
        }
        let stale = matches!(refresh, WatchListRefresh::Failed);
        let previously_stale = std::mem::replace(&mut self.watch_list_stale, stale);
        match (refresh, previously_stale) {
            (WatchListRefresh::Failed, false) => Some("VERA:WatchListStale"),
            (WatchListRefresh::Listed, true) => Some("VERA:WatchListUpdated"),
            _ => None,
        }
    }

    /// The modern lobby lists only VERA20K Online; the Quick Match runner,
    /// which shows no list, looks for its `Lob_40_` lobby in all of them.
    fn set_lobbies(&mut self, mut channels: Vec<WolChannel>) {
        if self.ui.is_modern() && self.runner != Runner::QuickMatch {
            channels.retain(|channel| channel.name == PUBLIC_LOBBY_NAME);
        }
        self.lobbies = channels;
    }

    /// `[0xB76B10] == 0`: the current channel record's kind is 0, or no
    /// channel is current.
    fn chat_kind_current(&self) -> bool {
        self.current
            .as_ref()
            .is_none_or(|channel| channel.kind == 0)
    }

    /// This user's join of `channel` with its user list. The join sink
    /// `0x007A5890` copies the record into `[0xB76B10]` before the user-list
    /// sink `0x007A7110` lists the users anew: while that kind is 0 each
    /// joins by the player sort, otherwise `0x007ACA00` appends each at the
    /// count, in the listed order (`0x007A72A6..0x007A7346`).
    fn users_listed(
        &mut self,
        channel: WolChannel,
        listed: Vec<WolMember>,
        sort: PlayerSort,
        rank: &dyn Fn(&str) -> i32,
    ) {
        self.current = Some(channel);
        self.members.clear();
        if !self.chat_kind_current() {
            self.members = listed;
            return;
        }
        for member in listed {
            insert_member(&mut self.members, member, sort, rank);
        }
    }

    /// The join sink's insert of another user (`0x007A66B3`): by the player
    /// sort into a channel of kind 0, otherwise [`insert_game_member`].
    fn user_joined(&mut self, member: WolMember, sort: PlayerSort, rank: &dyn Fn(&str) -> i32) {
        if self.chat_kind_current() {
            insert_member(&mut self.members, member, sort, rank);
        } else {
            insert_game_member(&mut self.members, member);
        }
    }

    /// The grant answered the watch command. The map transfer and relay
    /// admission now own their deadlines while the lobby keeps the wait box.
    pub fn watch_granted(&mut self, granted: &str) {
        if let Step::Watching { match_id, request } = &mut self.step
            && match_id == granted
        {
            *request = None;
        }
    }

    pub fn message(&self) -> Option<&ShellBox> {
        self.message.as_ref().map(|(message, _)| message)
    }

    /// The dialog or its popup takes input: no box, no wait.
    pub fn interactive(&self) -> bool {
        (self.shown || self.ui.popup.is_some()) && self.message.is_none() && self.wait.is_none()
    }

    /// VERA: this player waits to join the room `room_id` once its match
    /// ends.
    fn waits_for(&self, room_id: &str) -> bool {
        self.next_room
            .as_ref()
            .is_some_and(|next| next.id == room_id)
    }
}

pub fn layout(wol: Option<&WolVisit>, gpu: &GpuContext) -> WolLobbyLayout {
    shell_layout::on_wide(
        gpu,
        super::wide_pages(wol),
        |w, h, scale| match lobby(wol) {
            Some(lobby) => lobby.ui.layout(w, h, scale),
            None => WolLobbyLayout::new(w, h, scale, &PAGE),
        },
        WolLobbyLayout::widened,
    )
}

/// [`layout`] as the online page's chat view lays it out, whichever view
/// shows: the log the lobby's chat wraps its messages to.
pub fn chat_layout(wol: Option<&WolVisit>, gpu: &GpuContext) -> WolLobbyLayout {
    shell_layout::on_wide(
        gpu,
        super::wide_pages(wol),
        |w, h, scale| match lobby(wol) {
            Some(lobby) => lobby.ui.chat_layout(w, h, scale),
            None => WolLobbyLayout::new(w, h, scale, &PAGE),
        },
        WolLobbyLayout::widened,
    )
}

fn lobby(wol: Option<&WolVisit>) -> Option<&WolLobby> {
    wol?.lobby.as_deref()
}

/// The custom lobby runner, whose `0x113` is in the shell stack (also
/// while hidden under C2/C9 or Options).
fn lobby_dialog(wol: Option<&WolVisit>) -> Option<&WolLobby> {
    lobby(wol).filter(|lobby| lobby.runner == Runner::Lobby)
}

/// The Buddy List runner holds the records.
fn buddy_runner(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.runner == Runner::Buddy)
}

/// The Quick Match runner holds the records.
pub fn quick_match_runner(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.runner == Runner::QuickMatch)
}

/// The current channel's users `[0xB77908]`, in list order.
pub(super) fn members(wol: Option<&WolVisit>) -> &[WolMember] {
    lobby(wol).map_or(&[], |lobby| &lobby.members)
}

/// The current channel's user names, in list order (`[0xB77900]` of them).
pub fn member_names(wol: Option<&WolVisit>) -> impl DoubleEndedIterator<Item = &str> {
    members(wol).iter().map(|member| member.name.as_str())
}

/// How many users the current channel has (`[0xB77900]`).
pub fn member_count(wol: Option<&WolVisit>) -> usize {
    members(wol).len()
}

/// The dialog a runner's closed box or wait returns the input to.
fn runner_dialog(wol: Option<&WolVisit>) -> crate::ui::shell::descriptor::DialogResourceId {
    if super::quick_match::page_open(wol) {
        crate::ui::wol_quick_match::DIALOG
    } else {
        super::WOL_LOBBY_DIALOG
    }
}

/// The game list `[0xB76AE8]` of the running runner.
pub(super) fn games(wol: Option<&WolVisit>) -> &[WolChannel] {
    lobby(wol).map_or(&[], |lobby| &lobby.games)
}

/// The chat-lobby list `[0xB73E18]` of the running runner.
pub(super) fn lobbies(wol: Option<&WolVisit>) -> &[WolChannel] {
    lobby(wol).map_or(&[], |lobby| &lobby.lobbies)
}

/// VERA: the running matches the modern list shows; a match row's
/// `record` indexes them.
pub fn watch_matches(wol: Option<&WolVisit>) -> &[service::WolMatch] {
    lobby(wol).map_or(&[], |lobby| &lobby.matches)
}

/// This user is in a channel (`[0xB77DD0]`): a leave will see its OnPart.
pub fn in_channel(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.current.is_some())
}

pub fn current_channel(wol: Option<&WolVisit>) -> Option<WolChannel> {
    lobby(wol)?.current.clone()
}

/// A start pick can change the number of people the room admits without
/// changing its roster. The lobby enforces the last advertised limit.
pub fn people_limit_changed(wol: Option<&WolVisit>, session: &MatchSession) -> bool {
    session.host()
        && lobby(wol)
            .and_then(|lobby| lobby.current.as_ref())
            .is_some_and(|channel| {
                session
                    .network_people_capacity()
                    .is_some_and(|limit| limit != channel.max_users)
            })
}

/// A leave is out (`WOL:LeavingChannel`): VERA keeps its channel current
/// until the leave lands, where native's wait (`0x00792BE0`) runs nothing
/// else first.
pub fn leaving(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| matches!(lobby.step, Step::Leaving { .. }))
}

fn lobby_mut(wol: Option<&mut WolVisit>) -> Option<&mut WolLobby> {
    wol?.lobby.as_deref_mut()
}

/// The request can finish after the player entered a room. The retained public
/// transcript owns its notice even while the room covers it.
pub fn watch_list_refresh(
    renderer: &RendererState,
    wol: &mut Option<WolVisit>,
    refresh: WatchListRefresh,
) {
    if let Some(key) = lobby_mut(wol.as_mut()).and_then(|lobby| lobby.watch_refresh_notice(refresh))
    {
        crate::app::shell_lan::append_wol_lobby_chat(
            renderer,
            wol,
            LanChatLine {
                text: crate::i18n::tr(key).encode_utf16().collect(),
                color: u32::MAX,
            },
            None,
        );
    }
}

fn request(wol: Option<&mut WolVisit>, request: WolServiceRequest) {
    service::request(wol, request);
}

fn units(strings: &Strings, key: &str) -> Vec<u16> {
    strings.text(key).encode_utf16().collect()
}

/// `0x005E2700` with color -1 into the lobby's transcript.
fn message_line(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
    text: String,
) {
    crate::app::shell_lan::append_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

fn echo(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
    text: Vec<u16>,
    color: u32,
) {
    crate::app::shell_lan::append_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine { text, color },
    );
}

/// A line of the game room's, which goes to it also while its player visits
/// the lobby ([`crate::app::shell_lan::append_room_chat`]).
fn room_line(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
    text: String,
) {
    crate::app::shell_lan::append_room_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// The login nickname `[0xB73E40]` (the MultiPlayer handle).
fn nickname(account: &crate::app::frontend::online_owners::WolAccountOwner) -> String {
    account.nickname().to_owned()
}

fn admission_context(wol: Option<&WolVisit>, process_assets: &ProcessAssets) -> AdmissionContext {
    AdmissionContext {
        quick_match: super::quick_match::mode_active(wol),
        clan_id: squad_id(wol),
        local_hash: if wol.is_some_and(|visit| visit.lobby_official_rulesets) {
            None
        } else {
            local_ini_hash(process_assets)
        },
        vera_rooms: modern_lobby(wol),
    }
}

/// `[0xB77E04] ^ [0xB77E08] ^ [0xB77E00]`.
pub fn local_ini_hash(process_assets: &ProcessAssets) -> Option<i32> {
    process_assets
        .native_ini_hashes()
        .map(|hashes| hashes.combined())
}

/// The current channel's kind for the room tests `0x0077D940`/`0x0077D970`:
/// tournament `+0x14` and the clan bit of `+0x20` (`[0xB76B24]`,
/// `[0xB76B30]`), copied from the server's record on create and join.
pub fn room(wol: Option<&WolVisit>) -> crate::app::match_runtime::session::NetworkRoom {
    let current = wol
        .and_then(|visit| visit.lobby.as_deref())
        .and_then(|lobby| lobby.current.as_ref());
    crate::app::match_runtime::session::NetworkRoom {
        tournament: current.is_some_and(|channel| channel.tournament != 0),
        clan: current.is_some_and(|channel| channel.game_flags & GAME_CLAN != 0),
    }
}

/// What the matched OnGameStart and Start Game Now hand the match.
/// `[0xB779C4]` is the current channel's tournament value, 2 in a clan room
/// (`0x007A7D0E..0x007A7D49`). In a clan room Start Game Now splits the
/// channel users, in list order, into two name lists by squad
/// (`0x00795250..0x0079546E`): the first squad seen, or a user while it is
/// 0, joins the first list; the next squad the second; a third is left out.
/// RESIDUAL: native builds the lists when the lobby runner calls Start Game
/// Now (`0x007800EC`), after OnGameStart; VERA takes them at the matched
/// OnGameStart, so a user parting in between stays listed. The WDT builder
/// for `[0xA8B244]` 3 (`0x0079546E..0x00795574`) is dormant for custom games.
pub fn start_terms(
    wol: Option<&WolVisit>,
) -> crate::app::match_runtime::session::WolStartTerms {
    let mut terms = lobby(wol)
        .and_then(|lobby| Some(start_terms_for(lobby.current.as_ref()?, &lobby.members)))
        .unwrap_or_default();
    terms.quick_coop = super::quick_match::quick_coop(wol);
    terms
}

fn start_terms_for(
    current: &WolChannel,
    members: &[WolMember],
) -> crate::app::match_runtime::session::WolStartTerms {
    let clan = current.game_flags & GAME_CLAN != 0;
    let mut squad_lists: [Vec<String>; 2] = Default::default();
    if clan {
        let mut squads = [0; 2];
        for member in members {
            let list = if squads[0] == 0 || member.squad == squads[0] {
                0
            } else if squads[1] == 0 || member.squad == squads[1] {
                1
            } else {
                continue;
            };
            squads[list] = member.squad;
            squad_lists[list].push(member.name.clone());
        }
    }
    crate::app::match_runtime::session::WolStartTerms {
        tournament: if clan { 2 } else { current.tournament },
        squad_lists,
        quick_coop: false,
    }
}

/// C2's clan start test (`0x0079096A..0x00790B18`) over the channel users.
pub fn clan_teams_even(wol: Option<&WolVisit>, observer: Option<&str>) -> bool {
    lobby(wol).is_some_and(|lobby| clan_split_even(&lobby.members, observer))
}

/// Every user but the observer row's node is in a squad, there are exactly
/// two squads, and they have as many users each. The observer's name
/// compares under `_stricmp` (`0x007C8D20` at `0x00790A22`).
/// RESIDUAL: native narrows the observer row's name to 9 characters first
/// (`0x007C91D0` at `0x007909E6`); WOL nicknames are no longer.
fn clan_split_even(members: &[WolMember], observer: Option<&str>) -> bool {
    let mut squads: [(i32, usize); 2] = [(0, 0); 2];
    for member in members {
        if observer
            .is_some_and(|name| crate::util::native_string::crt_strcmpi(&member.name, name).is_eq())
        {
            continue;
        }
        if member.squad == 0 {
            return false;
        }
        match squads
            .iter_mut()
            .find(|(id, _)| *id == member.squad || *id == 0)
        {
            Some(entry) => *entry = (member.squad, entry.1 + 1),
            None => return false,
        }
    }
    squads[0].1 == squads[1].1
}

/// `[0xB77DE4]`: the user's squad id.
pub fn squad_id(wol: Option<&WolVisit>) -> i32 {
    wol.map_or(0, |visit| visit.squad_id)
}

/// API+0xB0 for squad `id`, counted in `[0xB77DDC]`; 0 asks for the user's
/// own, which `[0xB77DE0]` marks.
fn request_squad(mut wol: Option<&mut WolVisit>, id: i32) {
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    visit.squad_requests += 1;
    if id == 0 {
        visit.squad_own_pending = true;
    }
    request(wol.as_deref_mut(), WolServiceRequest::SquadInfo { id });
}

/// The squad sink `+0x80` (`0x007A4EC0`). The user's own request takes the
/// id even when it failed (`0x007A4EE8..0x007A4F2D`); a failure then ends
/// here (`0x007A4EFC`/`0x007A4F38`). Each channel user of that squad takes
/// its tag and name and is sorted again; a success that leaves no request
/// outstanding refills the player list (`0x007A51F3..0x007A5200`).
/// RESIDUAL: the clan-ladder request for the tag (API2+0x14) is the
/// backend's.
pub(super) fn squad(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    id: i32,
    squad: Result<crate::ui::wol_lobby::WolSquad, u32>,
) {
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    visit.squad_requests = visit.squad_requests.saturating_sub(1);
    let last = visit.squad_requests == 0;
    if visit.squad_own_pending {
        visit.squad_own_pending = false;
        visit.squad_id = id;
    }
    let Ok(squad) = squad else {
        return;
    };
    if let Some(lobby) = lobby_mut(wol.as_deref_mut()) {
        let (mut matched, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut lobby.members)
            .into_iter()
            .partition(|member| member.squad == id);
        lobby.members = rest;
        for member in &mut matched {
            member.clan_tag = squad.tag.clone();
            member.clan_name = squad.name.clone();
        }
        insert_members(wol.as_deref_mut(), wol_lobby_globals, matched);
    }
    if last {
        refill_players(wol, wol_lobby_globals, multiplayer_shell_runtime);
    }
}

/// One request of the user-list sink, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ListedRequest {
    Squad(i32),
    /// Ladder and high-score requests with the same lowered names.
    Ladder(Vec<String>),
}

/// The user-list sink's requests (`0x007A7187..0x007A781A`), user by user
/// in the listed order (the user included): a squad whose tag is not
/// known yet is asked (`0x007A7193..0x007A71C6`); the lowered name of each
/// of the first 99 users the ladder table lacks joins the batch, which
/// goes out whenever it holds more than 20 names, and once more at the
/// end when not empty.
/// RESIDUAL: the clan-ladder request for a known tag (API+0x14 with SKU
/// `0x802100`, `0x007A71D1..0x007A7267`) is the backend's.
fn listed_requests(listed: &[WolMember], ranked: impl Fn(&str) -> bool) -> Vec<ListedRequest> {
    let mut requests = Vec::new();
    let mut batch = Vec::new();
    for (position, member) in listed.iter().enumerate() {
        if member.squad != 0 && member.clan_tag.is_empty() {
            requests.push(ListedRequest::Squad(member.squad));
        }
        let key = member.name.to_ascii_lowercase();
        if !ranked(&key) && position + 1 < LADDER_LISTED_USERS {
            batch.push(key);
        }
        if batch.len() > LADDER_BATCH_LIMIT {
            requests.push(ListedRequest::Ladder(std::mem::take(&mut batch)));
        }
    }
    if !batch.is_empty() {
        requests.push(ListedRequest::Ladder(batch));
    }
    requests
}

/// VERA: the modern lobby asks for every listed user, not only those its
/// table lacks, since VERA20K Online's records change with each rated game
/// while the table lasts the process; the native lobby keeps its records.
fn request_listed(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    listed: &[WolMember],
) {
    let modern = modern_lobby(wol.as_deref());
    let ladder = &wol_lobby_globals.ladder;
    let requests = listed_requests(listed, |key| !modern && ladder.contains_key(key));
    for listed in requests {
        match listed {
            ListedRequest::Squad(squad) => request_squad(wol.as_deref_mut(), squad),
            ListedRequest::Ladder(names) => request_ladders(wol.as_deref_mut(), names),
        }
    }
    // 0x007A73C8: queue listed users' locales for the lobby's locale table
    // (`0xB765F8`) so `user_help` (`0x00780A90`) can display other users'
    // `WOL:Locale%02d` entries.
    if let Some(visit) = wol {
        for member in listed {
            visit.queue_locale(&member.name);
        }
        visit.flush_locale_queue();
    }
}

/// API vt+0x14 and vt+0x38 with the same names.
fn request_ladders(mut wol: Option<&mut WolVisit>, names: Vec<String>) {
    request(
        wol.as_deref_mut(),
        WolServiceRequest::LadderRecords(names.clone()),
    );
    request(wol.as_deref_mut(), WolServiceRequest::HighScores(names));
}

/// The ladder rank `0x00782320` sorts by: the ladder table's, else -1.
fn ladder_rank(
    ladder: &std::collections::HashMap<String, service::WolLadderRecord>,
    name: &str,
) -> i32 {
    ladder
        .get(&name.to_ascii_lowercase())
        .map_or(-1, |record| record.rank)
}

/// The runner with the player sort `[0xB77E48]` and the ladder rank
/// `0x00782320` sorts by.
fn sort_lobby(
    wol: Option<&mut WolVisit>,
    globals: &WolLobbyGlobals,
    then: impl FnOnce(&mut WolLobby, PlayerSort, &dyn Fn(&str) -> i32),
) {
    let Some(lobby) = wol.and_then(|visit| visit.lobby.as_deref_mut()) else {
        return;
    };
    then(lobby, globals.player_sort, &|name: &str| {
        ladder_rank(&globals.ladder, name)
    });
}

/// Each member joins the lobby's users by the player sort.
fn insert_members(
    wol: Option<&mut WolVisit>,
    globals: &WolLobbyGlobals,
    members: impl IntoIterator<Item = WolMember>,
) {
    sort_lobby(wol, globals, |lobby, sort, rank| {
        for member in members {
            insert_member(&mut lobby.members, member, sort, rank);
        }
    });
}

/// VERA: a `ladder` event's season ([`WolLobbyGlobals::ladder_season`]).
/// When it changed, the player list drops the ranks and badges it showed
/// and, outside a match, asks again for its users' records; after a match
/// the lobby's list asks anyway.
pub(super) fn ladder_season(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &mut WolLobbyGlobals,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    season: Option<u32>,
) {
    if !wol_lobby_globals.ladder_season(season) {
        return;
    }
    refill_players(
        wol.as_deref_mut(),
        wol_lobby_globals,
        multiplayer_shell_runtime,
    );
    if wol.as_deref().is_none_or(|visit| visit.in_game) {
        return;
    }
    let listed = lobby(wol.as_deref()).map_or_else(Vec::new, |lobby| lobby.members.clone());
    request_listed(wol, wol_lobby_globals, &listed);
}

/// The ladder sink's re-sort (`0x007A3966..0x007A39C4`): under a rank
/// sort, while the current channel's kind (`[0xB76B10]`) is 0, the user of a
/// stored record leaves the users and joins them again.
pub(super) fn rank_changed(
    mut wol: Option<&mut WolVisit>,
    globals: &WolLobbyGlobals,
    name: &str,
) {
    let sort = globals.player_sort;
    if !matches!(sort, 2 | 3) || !chat_kind_current(wol.as_deref()) {
        return;
    }
    let Some(lobby) = lobby_mut(wol.as_deref_mut()) else {
        return;
    };
    let Some(at) = lobby
        .members
        .iter()
        .position(|member| crate::util::native_string::crt_strcmpi(&member.name, name).is_eq())
    else {
        return;
    };
    let member = lobby.members.remove(at);
    insert_members(wol, globals, [member]);
}

/// `[0xB76B10] == 0`: the current channel record's kind is 0, or no
/// channel is current.
fn chat_kind_current(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_none_or(WolLobby::chat_kind_current)
}

/// The high-score sink `0x007A3B30`: each record replaces the table's
/// record of its lowered name. A failure is only logged. Nothing is
/// refreshed.
pub(super) fn high_scores_received(
    lobby_globals: &mut WolLobbyGlobals,
    result: Result<Vec<service::WolHighScoreRecord>, u32>,
) {
    let records = match result {
        Ok(records) => records,
        Err(code) => {
            log::debug!("WOL high scores failed: {code:#x}");
            return;
        }
    };
    let table = &mut lobby_globals.high_scores;
    for record in records {
        table.insert(record.name.to_ascii_lowercase(), record);
    }
}

/// `[0xA8EB84]`: Options' ScreenWidth, the running shell width while the
/// profile holds none.
pub(super) fn options_screen(
    gpu: &GpuContext,
    options_profile: &RetailOptionsProfile,
) -> (i32, i32) {
    let (width, height) = options_profile.screen_size();
    if width > 0 && height > 0 {
        (width, height)
    } else {
        let (w, h) = shell_layout::shell_screen_size(gpu);
        (w as i32, h as i32)
    }
}

/// The `Lob_41_<n>` base names `TXT_LOB_1..8` as this visit shows them.
pub fn base_names(wol: Option<&WolVisit>, strings: &Strings) -> [String; 8] {
    let modern = wol.is_some_and(|visit| visit.modern_ui());
    lobby_base_names(modern, |key| strings.text(key))
}

fn lobby_base_names(modern: bool, text: impl Fn(&str) -> String) -> [String; 8] {
    std::array::from_fn(|index| match index {
        PUBLIC_LOBBY_BASE if modern => PUBLIC_LOBBY_TITLE.into(),
        _ => text(&format!("TXT_LOB_{}", index + 1)),
    })
}

/// `0x00780110`'s view of the runner's wait box `0x792BE0(0)`; an open one
/// only takes the new text.
fn show_wait(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    key: &str,
) {
    let fresh = service::wait_box(strings, key);
    let Some(lobby) = lobby_mut(wol) else {
        return;
    };
    match lobby.wait.as_mut() {
        Some(open) => open.shell_box.body = fresh.shell_box.body,
        None => lobby.wait = Some(fresh),
    }
    lobby.ui.release_buttons();
    dialogs.reset_to(crate::ui::wol_shell::WAIT_DIALOG);
}

/// `0x00792BE0(0)`: only an open box takes the text.
fn retext_wait(wol: Option<&mut WolVisit>, strings: &Strings, key: &str) {
    let text = strings.text(key);
    if let Some(wait) = lobby_mut(wol).and_then(|lobby| lobby.wait.as_mut()) {
        wait.shell_box.body = text;
    }
}

fn close_wait(mut wol: Option<&mut WolVisit>, dialogs: &mut DialogController) {
    if let Some(lobby) = lobby_mut(wol.as_deref_mut()) {
        lobby.wait = None;
    }
    let dialog = runner_dialog(wol.as_deref());
    dialogs.reset_to(dialog);
}

fn show_box(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    key: &str,
    yes_no: bool,
    then: BoxThen,
) {
    let message = service::message_box(strings, strings.text(key), yes_no);
    put_box(wol, dialogs, message, then);
}

/// Replace the open lobby box's text, for a VERA-specific reason.
pub fn replace_box_body(wol: Option<&mut WolVisit>, body: &str) -> bool {
    let Some((message, _)) = lobby_mut(wol).and_then(|lobby| lobby.message.as_mut()) else {
        return false;
    };
    message.body = body.to_owned();
    true
}

fn put_box(
    wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    message: ShellBox,
    then: BoxThen,
) {
    let dialog = message.dialog;
    let Some(lobby) = lobby_mut(wol) else {
        return;
    };
    lobby.message = Some((message, then));
    lobby.ui.release_buttons();
    dialogs.reset_to(dialog);
}

/// The runner `0x00787770` entered after the login (`postmatch` false) or
/// after a match (true). A hidden lobby kept while C2/C9 ran is shown again
/// instead: setup Back left its game channel and set `[0xB77DD8]`, so the
/// runner rejoins its chat lobby.
pub fn open(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    postmatch: bool,
) {
    let observer = owners.multiplayer_shell_runtime.lan_observer();
    let motd = owners.wol.as_mut().and_then(|visit| visit.motd.take());
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    // Runner entry clears [0xB77DC1] (0x00787973).
    visit.in_game = false;
    if visit.disconnected {
        // 0x007879B6: after a lost connection the runner logs in again
        // first, and a failed login ends it (the welcome).
        visit.relogin = Some(postmatch);
        // The lost connection took the kept game room with it.
        rt.session.take_network_room_return();
        visit.lobby = None;
        visit.page = WolPage::Backdrop { wait: None };
        super::leaf::free_art(owners.wol_art, DIALOG);
        rt.session.leave_network();
        owners.chrome.set_shell_route(ShellRoute::Wol);
        service::begin_flow(owners, rt, effects);
        return;
    }
    if rt.session.network_return_context().is_none() {
        rt.session
            .enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
    }
    visit.page = WolPage::Lobby;
    // Disjoint from the visit's borrow.
    let login = crate::ui::wol_login::DIALOG;
    owners.wol_art.free(login);
    owners.chrome.set_shell_route(ShellRoute::WolLobby);
    rt.dialogs.reset_to(super::WOL_LOBBY_DIALOG);
    let now = Instant::now();
    let returning = postmatch && rt.session.awaiting_wol_room_return();
    if !returning {
        rt.session.take_network_room_return();
    }
    let resume = !postmatch && visit.lobby.is_some();
    if resume {
        let lobby = visit.lobby.as_deref_mut().expect("checked");
        // C2 Back (0x790060..0x7900BE) leaves without waiting; the runner's
        // 0x788A30 (0x787ED8) then leaves the game channel again before
        // joining (0x788800, 0x7888AD), whose OnPart shows TXT_YOULEFT
        // here. A channel C9 already left is gone.
        if lobby
            .current
            .as_ref()
            .is_none_or(|current| current.kind != GAME_CHANNEL)
        {
            lobby.current = None;
            lobby.members.clear();
        }
        lobby.shown = true;
        lobby.covered = false;
        lobby.ui.set_observer(observer);
        lobby.step = Step::Ready;
        refill_players(
            owners.wol.as_mut(),
            owners.wol_lobby_globals,
            owners.multiplayer_shell_runtime,
        );
        switch_lobby(owners, rt, effects);
        return;
    }
    visit.lobby = Some(new_runner(
        Runner::Lobby,
        observer,
        postmatch,
        now,
        !visit.legacy_ui,
    ));
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
        rt.renderer,
        rt.shell_art,
        rt.process_assets,
        rt.settings,
    );
    super::leaf::open_art(
        owners.wol_art,
        rt.shell_layout,
        rt.process_assets,
        rt.renderer,
        DIALOG,
    );
    // The MOTD [0xB73AE0], and the global is cleared.
    if let Some(motd) = motd.filter(|motd| !motd.is_empty()) {
        let modern = owners.wol.as_ref().is_some_and(|visit| visit.modern_ui());
        for row in motd_rows(&motd, modern) {
            message_line(
                &mut owners.chat_targets(),
                rt.dialogs,
                rt.shell_layout,
                rt.session,
                rt.session_mode,
                rt.renderer,
                row,
            );
        }
    }
    // VERA: a player whose own original game files keep them out of the
    // original game's rooms hears it on arrival, before any join or Quick
    // Match is refused (`agreement::original_files_notice`).
    if let Some(notice) = (!postmatch)
        .then(|| setup::agreement::original_files_notice(rt.process_assets))
        .flatten()
    {
        let mut targets = owners.chat_targets();
        crate::app::shell_lan::append_chat(
            rt.renderer,
            &mut targets,
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            LanChatLine {
                text: notice.encode_utf16().collect(),
                color: wol_chat::WARNING_COLOR,
            },
        );
    }
    show_wait(
        owners.wol.as_mut(),
        rt.dialogs,
        rt.strings,
        "GUI:LoginComplete",
    );
    // 0x00787BC8: the buddy mirror restarts (API+0xDC, 0x0079CE70 outside
    // Quick Match, 0x0079D2F0) before the chat-lobby list.
    // 0x00787B33..0x00787B53: the user's own squad.
    request_squad(owners.wol.as_mut(), 0);
    super::buddies::restart(owners.wol.as_mut(), owners.wol_buddies);
    if returning {
        await_room(owners.wol.as_mut(), rt.dialogs, rt.strings);
    } else {
        list_lobbies(owners.wol.as_mut(), rt.dialogs, rt.strings);
    }
}

/// The MOTD's transcript rows (runner `0x00787770`, `[0xB73AE0]`): one per
/// `strtok("\n")` token, then a blank row. VERA20K Online's chat lobby
/// leaves the blank row out; the native shell UI keeps it.
fn motd_rows(motd: &str, modern: bool) -> Vec<String> {
    let mut rows: Vec<String> = crate::rules::ini_value::strtok(motd, &['\n'])
        .map(str::to_owned)
        .collect();
    if !modern {
        rows.push("\n".to_owned());
    }
    rows
}

/// The runner's first list (`ListChannels(0, 0)`) behind `TXT_REQ_CHANLIST`.
fn list_lobbies(mut wol: Option<&mut WolVisit>, dialogs: &mut DialogController, strings: &Strings) {
    show_wait(wol.as_deref_mut(), dialogs, strings, "TXT_REQ_CHANLIST");
    request(wol, WolServiceRequest::ListChannels { kind: 0, flags: 0 });
}

/// VERA: the match came from VERA's own room, which stayed joined. The
/// lobby gives it back once every player has finished; until then a wait
/// box shows, whose button gives up the room for the chat lobby.
fn await_room(mut wol: Option<&mut WolVisit>, dialogs: &mut DialogController, strings: &Strings) {
    if let Some(lobby) = lobby_mut(wol.as_deref_mut()) {
        // MatchSession owns the room return. This list only fills the rows.
        lobby.step = Step::Ready;
    }
    // The chat lobbies still come, so leaving the room later finds one.
    request(
        wol.as_deref_mut(),
        WolServiceRequest::ListChannels { kind: 0, flags: 0 },
    );
    show_wait(wol.as_deref_mut(), dialogs, strings, "TXT_REQ_CHANLIST");
    let cancel = strings.text("GUI:Cancel");
    if let Some(wait) = lobby_mut(wol).and_then(|lobby| lobby.wait.as_mut()) {
        wait.shell_box.body = crate::i18n::tr("VERA:ReturningToRoom");
        wait.shell_box
            .set_caption(crate::ui::wol_shell::WAIT_DISCONNECT, cancel);
    }
}

/// VERA: the lobby refused to keep the room (one from before rooms came
/// back), so a runner waiting for it goes on to the chat lobby.
pub fn room_refused(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    renderer: &RendererState,
) {
    if awaiting_room(session) {
        room_not_returned(
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            renderer,
            false,
        );
    }
}

pub fn awaiting_room(session: &MatchSession) -> bool {
    session.awaiting_wol_room_return()
}

/// VERA: the kept room is gone (it closed, or the player gave up waiting).
/// The runner goes on as after any match: the chat-lobby list, then a join.
/// The join itself leaves the room on the lobby if it is still there.
fn room_not_returned(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    renderer: &RendererState,
    closed: bool,
) {
    session.take_network_room_return();
    let Some(lobby) = lobby_mut(targets.wol.as_mut()) else {
        return;
    };
    lobby.current = None;
    lobby.members.clear();
    // The next waits take their own box, with its Disconnect again.
    lobby.wait = None;
    lobby.step = Step::ListingLobbies {
        deadline: Instant::now() + LIST_WAIT,
    };
    if closed {
        message_line(
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            renderer,
            crate::i18n::tr("VERA:GameRoomClosed"),
        );
    }
    list_lobbies(targets.wol.as_mut(), dialogs, strings);
}

/// VERA: the lobby gave back the room this player stayed in, owner first.
/// Its owner opens the host's setup again from the settings it started
/// with (Dropships too, if they hosted the match with it), or on the
/// campaign's next stage after BC6's Continue, or on the campaign mission the
/// players voted for or could not start; the others enter it as after a join.
fn room_reopened(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    joined: WolJoined,
) {
    if !awaiting_room(rt.session) {
        // The player gave up waiting; the chat-lobby join leaves the room.
        log::debug!("WOL room reopened after the wait ended");
        return;
    }
    let room_return = rt.session.take_network_room_return();
    let dropships = room_return.dropships();
    let (resume, campaign) = match room_return {
        crate::app::match_runtime::session::NetworkRoomReturn::Wol {
            cooperative,
            campaign,
            ..
        } => (cooperative, campaign),
        _ => (None, None),
    };
    let listed = joined.members.clone();
    let channel = joined.channel.clone();
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.step = Step::Ready;
    }
    sort_lobby(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        |lobby, sort, rank| {
            lobby.users_listed(channel, joined.members, sort, rank);
        },
    );
    request_listed(owners.wol.as_mut(), owners.wol_lobby_globals, &listed);
    close_wait(owners.wol.as_mut(), rt.dialogs);
    let observe = owners.multiplayer_shell_runtime.lan_create_observer();
    if !open_game_room(owners, rt, effects, &listed, observe, resume) {
        return;
    }
    if dropships {
        rt.session.keep_network_dropships();
    }
    let Some(campaign) = campaign else {
        return;
    };
    let route = owners.chrome.shell_route();
    if let Err(error) = setup::campaign_room::resume_in_wol_room(
        rt.config.game_config(),
        rt.renderer,
        rt.shell_art,
        route,
        owners.multiplayer_setup,
        owners.network_setup_protocol,
        owners.wol,
        rt.dialogs,
        rt.shell_layout,
        rt.lan_service,
        rt.session,
        rt.session_mode,
        rt.process_assets,
        rt.strings,
        *campaign,
        listed.iter().map(|member| member.name.as_str()),
    ) {
        log::warn!("WOL campaign continuation refused: {error:#}");
        message_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            crate::i18n::tr("VERA:CampaignRoomUnavailable"),
        );
    }
}

/// The others in a room this game hosts again take rows as joiners would,
/// in the lobby's order, so the host's options name them all; VERA's room
/// does not tell them as joins. Everyone still here stays: past this host's
/// own Max players, or with no seat free, the room grows and they watch.
fn seat_again(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    listed: &[WolMember],
    me: &str,
) {
    if let Some(protocol) = owners.network_setup_protocol.as_mut() {
        protocol.quiet_joins();
    }
    for name in listed
        .iter()
        .map(|member| member.name.clone())
        .filter(|name| !name.eq_ignore_ascii_case(me))
    {
        if rt.session.network_several_observers() && rt.session.network_join_row(false).is_none() {
            let people = rt
                .session
                .network_setup()
                .map_or(0, |launch| launch.humans.len() + 1);
            let grown = rt
                .session
                .set_network_people_limit(u8::try_from(people).unwrap_or(u8::MAX))
                .and_then(|()| rt.session.set_network_spectators(true));
            if let Err(error) = grown {
                log::warn!("WOL room grows for {name}: {error:#}");
            }
        }
        let route = owners.chrome.shell_route();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(route, owners.chrome.screen()),
            rt.shell_rules,
            rt.sim_runtime.rules(),
        );
        let joined = setup::user_joined(
            rt.platform,
            rt.config.game_config(),
            rt.renderer,
            rt.shell_art,
            route,
            owners.skirmish_shell_state,
            owners.skirmish_aux,
            owners.multiplayer_shell_runtime,
            owners.multiplayer_setup,
            owners.network_setup_protocol,
            owners.wol,
            owners.wol_art,
            rt.dialogs,
            rt.shell_layout,
            rt.maps,
            rt.lan_service.as_ref(),
            rt.session,
            rt.session_mode,
            rules,
            rt.process_assets,
            rt.strings,
            &mut effects.sounds,
            name,
        );
        if let Err(error) = joined {
            log::warn!("WOL room seats its players again: {error:#}");
        }
    }
}

/// Opens the game room this player just came into or back to: as its host
/// when the lobby lists it as the owner, from this game's own room
/// settings (on the campaign's next stage with `resume`), seating everyone
/// else listed, and otherwise as a guest.
fn open_game_room(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    listed: &[WolMember],
    observe: bool,
    resume: Option<crate::app::match_runtime::session::CooperativeResume>,
) -> bool {
    let me = nickname(owners.wol_account);
    let host = listed
        .iter()
        .any(|member| member.flags & MEMBER_OPERATOR != 0 && member.name.eq_ignore_ascii_case(&me));
    if host {
        commit_create(owners, rt, effects, observe);
        // Before anyone is seated again: the Cooperative mode admits only
        // its two players.
        if let Some(resume) = resume.filter(|_| !observe)
            && let Err(error) = crate::app::shell_network_setup::resume_cooperative(
                rt.config.game_config(),
                owners.skirmish_aux,
                owners.multiplayer_shell_runtime,
                owners.network_setup_protocol,
                rt.maps,
                rt.session,
                rt.process_assets,
                resume,
            )
        {
            log::warn!("WOL reopened room keeps its mode: {error:#}");
        }
        seat_again(owners, rt, effects, listed, &me);
    } else {
        enter_game_as_guest(owners, rt, effects);
    }
    host
}

/// Makes `name` the host in a room's member list, first, without the old
/// host, where a guest's game takes its host from
/// (`setup::guest_users_listed`); returns the old host's name.
fn pass_room(members: &mut Vec<WolMember>, name: &str) -> Option<String> {
    let old = members
        .iter()
        .find(|member| member.flags & MEMBER_OPERATOR != 0)
        .map(|member| member.name.clone());
    members.retain(|member| Some(&member.name) != old.as_ref());
    for member in members.iter_mut() {
        member.flags &= !MEMBER_OPERATOR;
    }
    if let Some(index) = members
        .iter()
        .position(|member| member.name.eq_ignore_ascii_case(name))
    {
        let mut host = members.remove(index);
        host.flags |= MEMBER_OPERATOR;
        members.insert(0, host);
    }
    old
}

/// VERA: the host left, and the lobby made `name` the room's host, renaming
/// a room it named for the old host (`host_changed`, docs/en/lobby-protocol.md
/// "Host handover"); the old host's `member_left` follows. The room opens
/// again as after a match: the new host's game from its own room settings,
/// seating everyone still here, and the others' games enter it as after a
/// join. The chat stays. A join still sliding in opens the room as it is
/// now ([`joined`]).
fn host_changed(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    name: String,
    channel: Option<WolChannel>,
) {
    let Some(runner) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    if !runner
        .current
        .as_ref()
        .is_some_and(|current| current.kind == GAME_CHANNEL)
    {
        if let Some(Ok(joined)) = runner.deferred.as_mut() {
            pass_room(&mut joined.members, &name);
            if let Some(channel) = channel {
                joined.channel = channel;
            }
        }
        return;
    }
    if let Some(channel) = channel {
        runner.current = Some(channel);
    }
    let old = pass_room(&mut runner.members, &name);
    refill_players(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
    );
    if !in_setup_channel(
        owners.chrome.shell_route(),
        owners.network_setup_protocol.as_ref(),
        owners.wol.as_ref(),
    ) || quick_match_runner(owners.wol.as_ref())
    {
        return;
    }
    let chat = owners
        .multiplayer_setup
        .as_mut()
        .map(|ui| std::mem::take(&mut ui.chat));
    let observe = rt
        .session
        .network_setup()
        .is_some_and(|launch| launch.local_player().is_observer());
    let listed = lobby(owners.wol.as_ref())
        .map(|lobby| lobby.members.clone())
        .unwrap_or_default();
    // A visitor's room opens again hidden: the lobby page stays as it is,
    // with any box or page open over it.
    let page = visiting(owners.wol.as_ref()).then(|| {
        let shown = lobby(owners.wol.as_ref()).map(|lobby| (lobby.shown, lobby.covered));
        (std::mem::take(rt.dialogs), shown)
    });
    let host = open_game_room(owners, rt, effects, &listed, observe, None);
    if let (Some(chat), Some(ui)) = (chat, owners.multiplayer_setup.as_mut()) {
        ui.chat = chat;
    }
    if let Some((controller, shown)) = page {
        crate::app::shell_network_setup::hide_room(
            owners.chrome,
            owners.skirmish_shell_state,
            owners.multiplayer_setup,
            owners.wol.as_ref(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
        );
        *rt.dialogs = controller;
        let join = selected_admits(owners, rt);
        if let (Some(lobby), Some((shown, covered))) = (lobby_mut(owners.wol.as_mut()), shown) {
            lobby.shown = shown;
            lobby.covered = covered;
            lobby.ui.set_commands(true, join, false);
        }
    }
    if let Some(old) = old {
        room_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            crate::i18n::tr_fill("VERA:PlayerLeftRoom", &[("name", &old)]),
        );
    }
    room_line(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        if host {
            crate::i18n::tr("VERA:NowHost")
        } else {
            crate::i18n::tr_fill("VERA:NewHost", &[("name", &name)])
        },
    );
}

fn refill_games(
    mut wol: Option<&mut WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    maps: &Maps,
    strings: &Strings,
) {
    let sort = wol_lobby_globals.game_sort;
    let Some(lobby) = lobby(wol.as_deref()) else {
        return;
    };
    let mut rows = game_rows(
        &lobby.games,
        sort,
        lobby.ui.observer(),
        lobby.ui.is_modern(),
    );
    // VERA: the modern list tags a room whose exInfo names a co-op
    // campaign's map with the Cooperative mode's name (MPModesMD.ini).
    let tag = maps
        .modes()
        .iter()
        .find(|mode| mode.class == crate::skirmish_modes::MpModeClass::Cooperative)
        .map(|mode| strings.text(&mode.ui_name_key));
    for row in &mut rows {
        let channel = &lobby.games[row.record];
        if lobby.ui.is_modern() {
            let fallback_map = if channel
                .summary
                .as_ref()
                .and_then(|s| s.map.as_ref())
                .is_none()
            {
                scenario_description(maps.catalog(), strings, &channel.ex_info().scenario)
            } else {
                String::new()
            };
            if let Some(heading) =
                room_heading(&channel.name, channel.summary.as_ref(), &fallback_map)
            {
                row.text = heading;
            }
        }
        if channel.other_version {
            row.tag = Some(
                channel
                    .version
                    .as_deref()
                    .filter(|v| !v.is_empty())
                    .map_or_else(|| crate::i18n::tr("VERA:OtherVersionTag"), |v| format!("v{v}")),
            );
        } else if cooperative_campaign(multiplayer_shell_runtime, channel).is_some() {
            row.tag = tag.clone();
        }
    }
    let tags = MatchTags {
        watch: &crate::i18n::tr(WATCH_LIST_TAG),
        running: &crate::i18n::tr(RUNNING_LIST_TAG),
        queued: &crate::i18n::tr(QUEUED_LIST_TAG),
    };
    let next_room = lobby.next_room.as_ref().map(|next| next.id.as_str());
    if !lobby.matches.is_empty() {
        rows.extend(watch_rows(&lobby.matches, &tags, next_room));
    }
    if lobby.ui.is_modern() {
        // VERA: the online page's filter row hides the rest.
        let filter = wol_lobby_globals.room_filter;
        let search = lobby.ui.search_text();
        rows.retain(|row| filter.shows(row, &search));
    }
    if let Some(lobby) = lobby_mut(wol.as_deref_mut()) {
        lobby.ui.replace_games(rows);
    }
}

/// Build a modern row only from published facts. Older listings can still
/// supply a known map. With no added information, keep the original count.
fn room_heading(
    name: &str,
    summary: Option<&WolRoomSummary>,
    fallback_map: &str,
) -> Option<String> {
    let format = summary.and_then(|summary| match &summary.teams {
        _ if summary.forming => Some(crate::i18n::tr("VERA:LobbyTeamsForming")),
        Some(teams) if teams.is_empty() => Some(crate::i18n::tr("VERA:LobbyFfa")),
        Some(teams) => Some(
            teams
                .iter()
                .filter(|&&seats| seats > 0)
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join("v"),
        ),
        None => None,
    });
    let map = summary
        .and_then(|summary| summary.map.as_deref())
        .unwrap_or(fallback_map);
    if format.is_none() && (name.is_empty() || map.is_empty() || map == name) {
        return None;
    }
    let parts = [name, format.as_deref().unwrap_or_default(), map];
    Some(
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" - "),
    )
}

/// The modern list's tags of running matches: one to watch, one the player
/// may not watch, and one whose room they wait to join.
struct MatchTags<'a> {
    watch: &'a str,
    running: &'a str,
    queued: &'a str,
}

/// Matches follow open rooms. The match ID keys selection across refreshes.
/// Older listings without a descriptive header retain their viewer counts.
/// VERA: a match the player may not watch is greyed and tagged running, or
/// queued while they wait to join its room `next_room`, with its room's lock.
fn watch_rows(
    matches: &[service::WolMatch],
    tags: &MatchTags,
    next_room: Option<&str>,
) -> Vec<WolGameRow> {
    matches
        .iter()
        .enumerate()
        .map(|(record, watch)| {
            let name = if watch.name.is_empty() {
                &watch.map
            } else {
                &watch.name
            };
            let heading = room_heading(&watch.name, watch.summary.as_ref(), &watch.map);
            let (text, greyed, full, tag) = if watch.watchable {
                let counted = || format!("{name} {}/{}", watch.watchers, watch.max_watchers);
                let full = watch.watchers >= watch.max_watchers;
                (heading.unwrap_or_else(counted), full, full, tags.watch.to_owned())
            } else {
                let queued = watch.waitable() && next_room == Some(watch.room_id.as_str());
                let tag = if queued {
                    tags.queued.to_owned()
                } else if watch.other_version {
                    watch
                        .version
                        .as_deref()
                        .filter(|v| !v.is_empty())
                        .map_or_else(|| tags.running.to_owned(), |v| format!("{} (v{v})", tags.running))
                } else {
                    tags.running.to_owned()
                };
                (heading.unwrap_or_else(|| name.clone()), true, false, tag)
            };
            WolGameRow {
                record,
                name: watch.match_id.clone(),
                text,
                greyed,
                full,
                kind: GameTypeIcon::Plain,
                keyed: watch.keyed,
                limit_icon: None,
                ping: -1,
                tag: Some(tag),
                watch: true,
            }
        })
        .collect()
}

/// The co-op campaign whose map a game's exInfo names.
fn cooperative_campaign(runtime: &MultiplayerShellRuntime, channel: &WolChannel) -> Option<usize> {
    runtime.cooperative_campaign_for_scenario(&channel.ex_info().scenario)
}

fn refill_lobbies(wol: Option<&mut WolVisit>) {
    let Some(lobby) = lobby_mut(wol) else {
        return;
    };
    let current = lobby.current.as_ref().map(|channel| channel.name.clone());
    let rows = lobby_rows(&lobby.lobbies);
    lobby.ui.replace_lobbies(rows, current.as_deref());
}

/// `0x00783C80`: the chat lobby's users with their ladder ranks and
/// high-score cells; in a game channel it shows nothing the custom lobby
/// can see.
/// RESIDUAL: the colors of mode 4 with `[0xA8B244]` 3 (`0x00783F02`) are
/// not ported; the cells' tooltips (`0x4A8` records) have no reader, as
/// nothing sends the list `0x4AD`.
pub(super) fn refill_players(
    mut wol: Option<&mut WolVisit>,
    globals: &WolLobbyGlobals,
    runtime: &crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
) {
    let campaigns = runtime.cooperative_campaign_count();
    let Some(lobby) = wol
        .as_deref_mut()
        .and_then(|visit| visit.lobby.as_deref_mut())
    else {
        return;
    };
    // A visitor's lobby page lists the lobby they visit.
    let (current, members) = match &lobby.visit {
        Some(visit) => (Some(&visit.channel), &visit.members),
        None => (lobby.current.as_ref(), &lobby.members),
    };
    let rows = match current {
        Some(channel) if channel.kind == 0 => members
            .iter()
            .map(|member| {
                let key = member.name.to_ascii_lowercase();
                let icons = globals
                    .high_scores
                    .get(&key)
                    .map_or_else(Vec::new, |record| {
                        score_icons(
                            PlayerScore {
                                points: record.points,
                                rank: record.rank,
                                coop: record.coop,
                            },
                            campaigns,
                        )
                    });
                WolPlayerRow::from_member(
                    member,
                    globals.ladder.get(&key).map(|record| record.rank),
                    icons,
                )
            })
            .collect(),
        _ => Vec::new(),
    };
    lobby.ui.replace_players(rows);
    if lobby.ui.is_modern() {
        refill_lobbies(wol);
    }
}

/// `0x0079BA60` for the selected game row (`show` prints its refusal).
/// VERA: a match to watch passes; its `watch` is the lobby's to refuse. One
/// the player may not watch says so.
fn admit_row(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    row: usize,
    observer: bool,
    show: bool,
) -> bool {
    let Some(lobby) = lobby(owners.wol.as_ref()) else {
        return false;
    };
    let Some(row) = lobby.ui.game_rows.get(row) else {
        return false;
    };
    // A visitor cannot watch or rejoin their own room. Another room's
    // admission is responsible for switching their membership.
    if row.watch {
        let watch = lobby.matches.get(row.record);
        let watchable = watch.is_some_and(|watch| watch.watchable);
        let visiting = lobby.visit.is_some();
        // VERA: Join on a match the player may not watch waits for its room
        // instead, where the lobby names it ([`wait_for_room`]); a visitor
        // has a room of their own.
        let waitable = !visiting && watch.is_some_and(service::WolMatch::waitable);
        if !watchable && !waitable && show {
            let text = if watch.is_some_and(|watch| watch.other_version) {
                rt.strings.text("TXT_MISMATCH")
            } else {
                crate::i18n::tr(RUNNING_NOT_WATCHABLE)
            };
            message_line(
                &mut owners.chat_targets(),
                rt.dialogs,
                rt.shell_layout,
                rt.session,
                rt.session_mode,
                rt.renderer,
                text,
            );
        }
        return (watchable || waitable) && !visiting;
    }
    let Some(channel) = lobby.games.get(row.record) else {
        return false;
    };
    if lobby.visit.is_some()
        && lobby
            .current
            .as_ref()
            .is_some_and(|room| room.name == channel.name)
    {
        return false;
    }
    match admit(
        channel,
        observer,
        admission_context(owners.wol.as_ref(), rt.process_assets),
    ) {
        Ok(()) => true,
        Err(key) => {
            if let (true, Some(key)) = (show, key) {
                admission_refused(owners, rt, key);
            }
            false
        }
    }
}

/// What a game's refused admission says in the lobby's chat.
fn admission_refused(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, key: &str) {
    let text = if key == crate::ui::wol_lobby::RULES_DIFFER {
        crate::app::shell_network_setup::agreement::rules_differ_text(
            owners.mods,
            rt.process_assets,
        )
    } else {
        rt.strings.text(key)
    };
    message_line(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        text,
    );
}

fn selected_channel(lobby: &WolLobby) -> Option<WolChannel> {
    lobby
        .ui
        .selected_game()
        .filter(|row| !row.watch)
        .and_then(|row| lobby.games.get(row.record))
        .cloned()
}

/// The runner's lobby switch (`[0xB77DD8]`): controls off, the picker
/// without skipping crowded lobbies, the join; no lobby closes the runner.
fn switch_lobby(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, effects: &mut WolEffects) {
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.ui.set_commands(false, false, true);
    }
    if !join_picked_lobby(owners, rt, effects, false, false) {
        if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
            lobby.ui.set_enabled(BACK, true);
        }
        close_runner(owners, rt, effects);
    }
}

/// `0x00788A30`: pick (`0x00788180`) and join with the lobby key. False
/// when no chat lobby exists.
fn join_picked_lobby(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    skip_full: bool,
    entry: bool,
) -> bool {
    let number = owners.wol_lobby_globals.lobby_number;
    let Some(lobby) = lobby(owners.wol.as_ref()) else {
        return false;
    };
    let Some((record, number)) = pick_lobby(&lobby.lobbies, number, skip_full) else {
        return false;
    };
    let channel = lobby.lobbies[record].clone();
    owners.wol_lobby_globals.lobby_number = number;
    join_channel(owners, rt, effects, channel, LOBBY_KEY, false, entry);
    // 0x00788A30 refills the game list after its join.
    refill_games(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
        rt.maps,
        rt.strings,
    );
    true
}

/// `0x00788800`: leave the current channel first (`WOL:LeavingChannel`
/// through `0x00792BE0(1)`, up to 150 x 100 ms), then copy the key
/// (`+0xD7`), remember the pending channel `[0xB73BE8]` and request the join
/// behind the box retexted `TXT_JOINLOB`. A channel already joined or
/// pending is not joined again (it returns 0 without a request). When visiting
/// from a VERA room, send the join directly so refusal preserves that room.
/// Any game-join slide is recorded on `effects`.
fn join_channel(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    channel: WolChannel,
    key: &str,
    game: bool,
    entry: bool,
) {
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let named = |known: &Option<WolChannel>| {
        known
            .as_ref()
            .is_some_and(|known| known.name == channel.name)
    };
    if named(&lobby.current) || named(&lobby.pending) {
        // The game list never holds the current chat lobby and the commands
        // are off while a join is pending: unreachable for a game.
        log::debug!(
            "WOL join of {} skipped: already joined or pending",
            channel.name
        );
        if game {
            join_failed_locally(owners, rt, true);
        }
        return;
    }
    if lobby.current.is_some() && !(game && lobby.visit.is_some()) {
        lobby.step = Step::Leaving {
            deadline: Instant::now() + LEAVE_WAIT,
            then: AfterLeave::Join {
                channel,
                key: key.to_owned(),
                game,
                entry,
            },
        };
        request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
        show_wait(
            owners.wol.as_mut(),
            rt.dialogs,
            rt.strings,
            "WOL:LeavingChannel",
        );
        return;
    }
    if let Some(slide) = send_join(
        owners.wol.as_mut(),
        rt.dialogs,
        rt.strings,
        channel,
        key.to_owned(),
        game,
        entry,
    ) {
        effects.request_slide(slide);
    }
}

/// The join's request behind `TXT_JOINLOB`; returns the slide to run when
/// joining a game from the shown lobby dialog.
fn send_join(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    channel: WolChannel,
    key: String,
    game: bool,
    entry: bool,
) -> Option<WolSlide> {
    let lobby = lobby_mut(wol.as_deref_mut())?;
    lobby.pending = Some(channel.clone());
    if game {
        // VERA: joining a game ends the wait for another's room.
        lobby.next_room = None;
    }
    let switching = game && lobby.visit.is_some();
    lobby.step = if switching {
        Step::SwitchingRoom { request: None }
    } else if game {
        Step::JoiningGame { request: None }
    } else {
        Step::JoiningLobby {
            entry,
            request: None,
        }
    };
    show_wait(wol.as_deref_mut(), dialogs, strings, "TXT_JOINLOB");
    request(
        wol.as_deref_mut(),
        WolServiceRequest::JoinChannel { channel, key },
    );
    if game && !switching && lobby_dialog(wol.as_deref()).is_some() {
        // 0x00789960 returned true: 0x0078C281 slides the dialog out
        // (0x006071E0), draws the empty backdrop and hides it; C9 comes from
        // the join sink afterwards.
        return Some(WolSlide::LobbyHide);
    }
    None
}

/// `0x00785740` for this user: `TXT_YOULEFT` with the room text (a
/// `Lob_41_<n>` name as `TXT_JOINED_S` shows it, else the raw name; not in
/// Quick Match), then the channel record and its users cleared. The line
/// reaches the lobby's transcript under any wait box (`0x005E2700` walks
/// the dialog stack). The modern lobby never names its one chat lobby.
fn left_channel(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    let Some(current) = lobby_mut(owners.wol.as_mut()).and_then(|lobby| {
        lobby.members.clear();
        lobby.current.take()
    }) else {
        return;
    };
    // 0x785764..0x785788: PlayerLeft in a channel of a nonzero type.
    if current.kind != 0 {
        effects.sounds.push(UiSound::PlayerLeft);
    }
    if super::quick_match::mode_active(owners.wol.as_ref()) {
        return;
    }
    let room = match current.lobby_number() {
        Some(_) if modern_lobby(owners.wol.as_ref()) => return,
        Some(number) => {
            WolLobbyRow::joined_name(number, &base_names(owners.wol.as_ref(), rt.strings))
        }
        None => current.name,
    };
    let text = crate::assets::csf_file::format_csf(
        &rt.strings.text("TXT_YOULEFT"),
        &[crate::assets::csf_file::CsfArg::Str(&room)],
    );
    message_line(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        text,
    );
}

/// The Room name VERA's online Create Game starts with; OK with it unchanged
/// creates gamemd's own name.
fn default_room_name(nickname: &str) -> String {
    crate::i18n::tr_fill("VERA:DefaultRoomName", &[("nickname", &nickname)])
}

/// VERA's line for a guest entering a modern-lobby game room (gamemd's C9
/// prints none): it names the room's operator, its host, and the room's own
/// name when the host gave it one, and says who starts the game, since the
/// room accepts for its guests. `users` is the room's user list without the
/// local player, as `(name, operator)`.
fn joined_game_line(users: &[(String, bool)], room: &str) -> Option<String> {
    let (host, _) = users.iter().find(|(_, operator)| *operator)?;
    // gamemd's own name is "%s's_game" (`0x00789B60`).
    Some(if room.eq_ignore_ascii_case(&format!("{host}'s_game")) {
        crate::i18n::tr_fill("VERA:JoinedGame", &[("host", host)])
    } else {
        crate::i18n::tr_fill("VERA:JoinedNamedGame", &[("host", host), ("room", &room)])
    })
}

/// The label of VERA's line for the host of a modern-lobby game room
/// (gamemd's C2 prints none): its guests accept on their own
/// (`setup::service::auto_accept`).
const HOST_ROOM_LINE: &str = "VERA:HostRoomHint";

/// VERA's own online lobby, not gamemd's.
pub fn modern_lobby(wol: Option<&WolVisit>) -> bool {
    lobby(wol).is_some_and(|lobby| lobby.ui.is_modern())
}

/// `0x00785740` for this user while C2/C9 is up: its `TXT_YOULEFT` goes to
/// that dialog (`[0x7EEF28]`) and closes with it; the channel record and its
/// users clear, then the dialog closes (`0x785970`, `0x7859F9`) with
/// PlayerLeft.
fn setup_channel_left(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.members.clear();
        lobby.current = None;
    }
    let leave = setup::local_left(
        rt.shell_art,
        owners.wol.as_ref(),
        owners.multiplayer_shell_runtime,
        owners.multiplayer_setup,
        owners.network_setup_protocol,
        owners.skirmish_shell_state,
        rt.shell_layout,
        rt.maps,
        rt.lan_service,
        rt.session,
        rt.session_mode,
        &mut effects.sounds,
    );
    if let Some(dialog) = leave {
        effects.leave_setup = Some(dialog);
    }
}

/// The leave finished (the sink cleared `[0xB77DD0]`) or its 15 s ran out.
fn leave_finished(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    left: bool,
) {
    if left {
        left_channel(owners, rt, effects);
    }
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let Some(then) = lobby.step.take_leave_continuation() else {
        if left {
            refill_players(
                owners.wol.as_mut(),
                owners.wol_lobby_globals,
                owners.multiplayer_shell_runtime,
            );
            refill_lobbies(owners.wol.as_mut());
        }
        return;
    };
    refill_players(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
    );
    refill_lobbies(owners.wol.as_mut());
    match then {
        AfterLeave::Join {
            channel,
            key,
            game,
            entry,
        } => {
            if left {
                if let Some(slide) = send_join(
                    owners.wol.as_mut(),
                    rt.dialogs,
                    rt.strings,
                    channel,
                    key,
                    game,
                    entry,
                ) {
                    effects.request_slide(slide);
                }
            } else {
                // Still in the channel: 0x00788800 returns 1. The box keeps
                // flag 1 ([0xB77DC8] only loses 0x40), so it stays open.
                join_failed_locally(owners, rt, game);
            }
        }
        // 0x00789B60 closes the box (0x00792EC0) and creates whether or
        // not the leave finished.
        AfterLeave::Create {
            channel,
            key,
            observe,
            ranked,
        } => {
            close_wait(owners.wol.as_mut(), rt.dialogs);
            send_create(
                owners.wol.as_mut(),
                owners.wol_account,
                owners.multiplayer_shell_runtime,
                rt.config.game_config(),
                rt.dialogs,
                rt.strings,
                channel,
                key,
                observe,
                ranked,
            );
        }
        AfterLeave::Return => {
            close_wait(owners.wol.as_mut(), rt.dialogs);
            close_runner(owners, rt, effects);
        }
    }
}

/// `0x00789960` returned false: every command back, Join as admitted.
/// The Buddy List runner goes back to its dialog loop.
fn join_failed_locally(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, game: bool) {
    if buddy_runner(owners.wol.as_ref()) {
        super::buddy::stopped(owners, rt);
        return;
    }
    if quick_match_runner(owners.wol.as_ref()) {
        if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
            lobby.step = Step::Ready;
        }
        if game {
            super::quick_match::game_joined(owners, rt, false);
        } else {
            super::quick_match::lobby_join_failed(owners.wol.as_mut(), rt.dialogs, rt.strings);
        }
        return;
    }
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    lobby.covered = false;
    lobby.step = Step::Ready;
    if game {
        lobby.ui.set_commands(true, true, false);
    } else {
        lobby.ui.set_commands(true, false, true);
    }
}

/// The runner returns 0 (`LAB_00787F98`): the dialog closes without a
/// slide and `WOL_Main` shows the welcome (mode 0), or the online lobby
/// again for a Quick Match runner that lobby started.
fn close_runner(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, effects: &mut WolEffects) {
    take_visit(owners, rt);
    let quick_match = quick_match_runner(owners.wol.as_ref());
    if quick_match {
        super::quick_match::runner_closed(owners.wol.as_mut());
    }
    if let Some(visit) = owners.wol.as_mut() {
        visit.lobby = None;
    }
    super::leaf::free_art(owners.wol_art, DIALOG);
    rt.session.leave_network();
    if quick_match && super::quick_match::return_to_lobby(owners, rt, effects) {
        return;
    }
    super::reopen_wol_welcome(owners, rt, effects);
}

/// Start Game Now's abort: its leave (`0x00794E00`), then event 6's
/// (`0x00787F95`), and the runner returns 0.
pub(super) fn start_aborted(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
    if quick_match_runner(owners.wol.as_ref()) {
        // Event 6 ends the Quick Match runner through its exit tail.
        super::quick_match::start_aborted(owners, rt, effects);
        return;
    }
    request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
    close_runner(owners, rt, effects);
}

/// Back's teardown has run: event 6 leaves the channel (API+0x24) and the
/// runner returns 0.
pub fn commit_back(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
    close_runner(owners, rt, effects);
}

/// Buddy List's teardown has run (`0x0078BF7D`): the runner ends as for
/// Back with mode 5 and return mode 4. The mode-loop pass applies and the
/// login category is unchanged, so `WOL_Main` runs the Buddy List runner at
/// once (`0x0077B482`).
/// VERA: the online page's Quick Match ends the runner the same way with
/// mode 1, so the Quick Match runner `0x0079FC40` follows with the login kept.
pub fn commit_runner_switch(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    mode: crate::ui::wol_shell::WolMode,
) {
    request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
    if let Some(visit) = owners.wol.as_mut() {
        visit.lobby = None;
        visit.mode = Some(mode);
        visit.return_mode = Some(crate::ui::wol_shell::WolMode::CustomMatch);
    }
    super::leaf::free_art(owners.wol_art, DIALOG);
    super::apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    super::open_lobby(owners, rt, effects, false);
}

/// The runner's records end with it (the Buddy List runner returned).
pub(super) fn drop_runner(wol: Option<&mut WolVisit>) {
    if let Some(visit) = wol {
        visit.lobby = None;
    }
}

/// The Join slide has run: the empty backdrop shows under the wait, and
/// `0x0078C2A0` enables the command column again. A join result that came
/// during the slide is delivered now (the native slide pumps no messages).
pub fn commit_hide(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    let deferred = lobby_mut(owners.wol.as_mut()).and_then(|lobby| {
        lobby.shown = false;
        lobby.covered = false;
        lobby.ui.set_commands(true, true, false);
        lobby.deferred.take()
    });
    if let Some(result) = deferred {
        joined(owners, rt, effects, result);
    }
}

/// The Join button (`show` when the row differs from `[0x84A23C]`) and a
/// double-click both reach `0x00789960` after admission; any join slide
/// is recorded on `effects`.
fn begin_join(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    row: usize,
    show: bool,
) {
    let observer = owners.multiplayer_shell_runtime.lan_observer();
    let admitted = admit_row(owners, rt, row, observer, show);
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    lobby.ui.join_row = Some(row);
    lobby.ui.set_enabled(JOIN, admitted);
    if !admitted {
        return;
    }
    if let Some((match_id, keyed)) = selected_match(lobby) {
        if keyed {
            lobby.ui.set_commands(false, false, false);
            lobby.covered = true;
            lobby.ui.open_password();
            lobby.joining = None;
            lobby.watching_key = Some(match_id);
            rt.dialogs.reset_to(PASSWORD_DIALOG);
            sync(
                rt.shell_art,
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_buddies,
                owners.wol_lobby_globals,
                owners.wol_art,
                rt.strings,
                rt.renderer,
            );
        } else {
            begin_watch(
                owners.wol.as_mut(),
                rt.dialogs,
                rt.strings,
                match_id,
                String::new(),
            );
        }
        return;
    }
    if let Some((id, name)) = selected_running_room(lobby) {
        wait_for_room(owners, rt, id, name);
        return;
    }
    let Some(channel) = selected_channel(lobby) else {
        return;
    };
    lobby.ui.set_commands(false, false, false);
    continue_join(owners, rt, effects, channel);
}

/// VERA: the match ID and whether it requires a password for the selected watch row.
fn selected_match(lobby: &WolLobby) -> Option<(String, bool)> {
    lobby
        .ui
        .selected_game()
        .filter(|row| row.watch)
        .and_then(|row| lobby.matches.get(row.record))
        .filter(|watch| watch.watchable)
        .map(|watch| (watch.match_id.clone(), watch.keyed))
}

/// VERA: the room of the selected running match, which the player may wait
/// to join, and its name.
fn selected_running_room(lobby: &WolLobby) -> Option<(String, String)> {
    lobby
        .ui
        .selected_game()
        .filter(|row| row.watch)
        .and_then(|row| lobby.matches.get(row.record))
        .filter(|watch| watch.waitable())
        .map(|watch| (watch.room_id.clone(), watch.name.clone()))
}

/// VERA: Join on a running match the player may not watch waits for its
/// room, or, on the room already waited for, stops waiting. The player stays
/// in the chat lobby; [`join_next_room`] joins once the game list shows the
/// room open again.
fn wait_for_room(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, id: String, name: String) {
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let key = if lobby.waits_for(&id) {
        lobby.next_room = None;
        "VERA:NextRoomDropped"
    } else {
        lobby.next_room = Some(NextRoom {
            id,
            name: name.clone(),
            unseen_since: None,
        });
        "VERA:NextRoomQueued"
    };
    refill_games(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
        rt.maps,
        rt.strings,
    );
    let text = crate::i18n::tr_fill(key, &[("room", &name)]);
    message_line(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        text,
    );
}

/// VERA: the game list shows the room this player waits for open again.
/// While the custom lobby's page takes input, as Join needs, the wait ends
/// and the room is joined as Join on its row would; a refusal names the
/// room, then says why.
fn join_next_room(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    wol_page_takes_input: bool,
) {
    let takes_input = input::takes_input(
        owners.wol.as_ref(),
        owners.network_setup_protocol.as_ref(),
        wol_page_takes_input,
    );
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    let Some(channel) = lobby
        .next_room
        .as_ref()
        .and_then(|next| next.listed(&lobby.games))
        .cloned()
    else {
        return;
    };
    if !(takes_input
        && lobby.runner == Runner::Lobby
        && matches!(lobby.step, Step::Ready)
        && lobby.visit.is_none())
    {
        return;
    }
    lobby.next_room = None;
    refill_games(
        owners.wol.as_mut(),
        owners.wol_lobby_globals,
        owners.multiplayer_shell_runtime,
        rt.maps,
        rt.strings,
    );
    let observer = owners.multiplayer_shell_runtime.lan_observer();
    let context = admission_context(owners.wol.as_ref(), rt.process_assets);
    if let Err(key) = admit(&channel, observer, context) {
        let text = crate::i18n::tr_fill("VERA:NextRoomRefused", &[("room", &channel.name)]);
        message_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            text,
        );
        if let Some(key) = key {
            admission_refused(owners, rt, key);
        }
        return;
    }
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    lobby.ui.set_commands(false, false, false);
    continue_join(owners, rt, effects, channel);
}

/// VERA: the wait for a room that neither list has shown for
/// [`NEXT_ROOM_GONE`] ends: it closed, or its match ended without it.
fn check_next_room(
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    renderer: &RendererState,
) {
    let Some(lobby) = lobby_mut(targets.wol.as_mut()) else {
        return;
    };
    let Some(next) = lobby.next_room.as_mut() else {
        return;
    };
    if next.still_there(&lobby.games, &lobby.matches, Instant::now()) {
        return;
    }
    let name = lobby.next_room.take().map(|next| next.name);
    let text = crate::i18n::tr_fill("VERA:NextRoomGone", &[("room", &name.unwrap_or_default())]);
    message_line(
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        renderer,
        text,
    );
}

/// VERA: Join on a watch row sends the lobby's `watch` for its match
/// behind the wait box (docs/en/lobby-protocol.md "Watching"). The player
/// stays in the chat lobby meanwhile.
fn begin_watch(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    match_id: String,
    key: String,
) {
    let Some(lobby) = lobby_mut(wol.as_deref_mut()) else {
        return;
    };
    lobby.ui.set_commands(false, false, false);
    // Watching a match ends the wait for another's room.
    lobby.next_room = None;
    lobby.step = Step::Watching {
        match_id: match_id.clone(),
        request: None,
    };
    show_wait(wol.as_deref_mut(), dialogs, strings, "VERA:ContactingOnline");
    request(wol, WolServiceRequest::Watch { match_id, key });
}

/// VERA: whether the lobby page waits for a watch's grant.
pub fn awaits_watch(wol: Option<&WolVisit>, match_id: &str) -> bool {
    lobby(wol).is_some_and(|lobby| matches!(&lobby.step, Step::Watching { match_id: awaited, .. } if awaited == match_id))
}

/// VERA: the relay admitted the watch that [`Step::Watching`] waits for:
/// the wait closes as a joined game's does, and the match loads. A watch
/// keeps no room, so the lobby comes back after it as after any match.
/// False when no watch was waiting.
pub fn watch_admitted(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    session: &mut MatchSession,
) -> bool {
    let Some(lobby) = lobby_mut(wol.as_deref_mut()) else {
        return false;
    };
    if !matches!(lobby.step, Step::Watching { .. }) {
        return false;
    }
    lobby.step = Step::Ready;
    close_wait(wol, dialogs);
    session.take_network_room_return();
    true
}

/// VERA: a granted watch could not start (its map, version or relay): the
/// wait closes, when it is still up, and a box says why.
pub fn watch_failed(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    key: &str,
) {
    let Some(lobby) = lobby_mut(wol.as_deref_mut()) else {
        return;
    };
    if matches!(lobby.step, Step::Watching { .. }) {
        lobby.step = Step::Ready;
        close_wait(wol.as_deref_mut(), dialogs);
    }
    show_box(wol, dialogs, strings, key, false, BoxThen::WatchFailed);
}

/// VERA: the lobby refused the watch, or it went unanswered: the wait
/// closes and a box says why.
fn watch_refused(
    mut wol: Option<&mut WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    code: u32,
) {
    let Some(lobby) = lobby_mut(wol.as_deref_mut()) else {
        return;
    };
    if !matches!(lobby.step, Step::Watching { .. }) {
        log::debug!("stale WOL watch refusal");
        return;
    }
    lobby.step = Step::Ready;
    close_wait(wol.as_deref_mut(), dialogs);
    show_box(
        wol,
        dialogs,
        strings,
        watch_refusal_key(code),
        false,
        BoxThen::WatchFailed,
    );
}

/// The text of a refused `watch`; other failures show the lobby's usual
/// refusal.
pub(super) fn watch_refusal_key(code: u32) -> &'static str {
    match code {
        0x8004_0071 => "TXT_BADPASS",
        WATCH_UNKNOWN_MATCH => "VERA:WatchUnknownMatch",
        WATCH_MATCH_ACTIVE => "VERA:WatchMatchActive",
        WATCHERS_FULL => "VERA:WatchersFull",
        WATCH_KICKED => "VERA:WatchKickedRefused",
        WATCH_BANNED => "VERA:WatchBannedRefused",
        _ => "VERA:OnlineRequestRefused",
    }
}

/// `0x00789960` past admission: the resolution limit, then the password;
/// any join slide is recorded on `effects`.
fn continue_join(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    channel: WolChannel,
) {
    let limit = channel.screen_limit();
    if limit < options_screen(&rt.renderer.gpu, rt.settings).0 {
        let key = if channel.game_flags & GAME_LIMIT_800 != 0 {
            "WOL:ResolutionLimited800"
        } else {
            "WOL:ResolutionLimited640"
        };
        show_box(
            owners.wol.as_mut(),
            rt.dialogs,
            rt.strings,
            key,
            true,
            BoxThen::Resolution { channel },
        );
        return;
    }
    if channel.keyed() {
        // Shell__DrawEmptyBackdrop, then 0xE1.
        if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
            lobby.covered = true;
            lobby.ui.open_password();
            lobby.watching_key = None;
            lobby.joining = Some(channel);
        }
        rt.dialogs.reset_to(PASSWORD_DIALOG);
        sync(
            rt.shell_art,
            owners.wol.as_mut(),
            owners.wol_account,
            owners.wol_buddies,
            owners.wol_lobby_globals,
            owners.wol_art,
            rt.strings,
            rt.renderer,
        );
        return;
    }
    join_channel(owners, rt, effects, channel, "", true, false);
}

/// The `WOL:ResolutionLimited*` answer; any join slide is recorded on
/// `effects`.
fn answer_resolution(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    channel: WolChannel,
    yes: bool,
) {
    let limit = channel.screen_limit();
    if yes {
        // OptionsClass::WriteToINI 0x5FAD10 with the limited size.
        let (width, height) = limited_screen(limit);
        rt.settings.accept_resolution_limit(width, height);
        crate::app::persistence::options::persist_options_profile(rt.config, rt.settings);
    }
    if limit < options_screen(&rt.renderer.gpu, rt.settings).0 {
        join_failed_locally(owners, rt, true);
        return;
    }
    if channel.keyed() {
        continue_join(owners, rt, effects, channel);
    } else {
        join_channel(owners, rt, effects, channel, "", true, false);
    }
}

/// Android: BACK on a lobby popup, which is its Cancel: the Create Game box
/// returns to the lobby and a password prompt abandons the join.
#[cfg(target_os = "android")]
pub fn cancel_popup(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) -> bool {
    let Some((covered, prompting_password)) = lobby(owners.wol.as_ref())
        .map(|lobby| (lobby.covered, lobby.joining.is_some() || lobby.watching_key.is_some()))
    else {
        return false;
    };
    if !covered {
        return false;
    }
    let action = if prompting_password {
        WolPopupAction::PasswordCancelled
    } else {
        WolPopupAction::CreateCancelled
    };
    popup_action(owners, rt, effects, action);
    true
}

/// A popup's result; any password join slide is recorded on `effects`.
fn popup_action(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    action: WolPopupAction,
) {
    // The popup's destruction repaints the dialog under it.
    if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
        lobby.covered = false;
    }
    match action {
        WolPopupAction::CreateConfirmed {
            password,
            clan,
            limit,
            observe,
            room,
            name,
            ranked,
        } => {
            if let Some(room) = room {
                owners.room_prefs.set_room_limits(room);
            }
            if let Some(ranked) = ranked {
                owners.room_prefs.set_wol_room_unranked(!ranked);
            }
            // An untouched Room name keeps gamemd's "%s's_game".
            let default = default_room_name(&nickname(owners.wol_account));
            let name = name.filter(|name| *name != default);
            owners.room_prefs.set_wol_room_name(name.clone());
            let ranked = ranked.unwrap_or(true);
            create_confirmed(
                owners, rt, password, name, clan, limit, observe, ranked,
            );
        }
        WolPopupAction::CreateCancelled => {
            if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
                lobby.ui.close_popup();
            }
            create_ended(owners, rt);
        }
        WolPopupAction::PasswordConfirmed(password) => {
            let (watching_match, channel) = lobby_mut(owners.wol.as_mut())
                .map(|lobby| {
                    lobby.ui.close_popup();
                    (lobby.watching_key.take(), lobby.joining.take())
                })
                .unwrap_or((None, None));
            rt.dialogs.reset_to(super::WOL_LOBBY_DIALOG);
            if let Some(match_id) = watching_match {
                begin_watch(
                    owners.wol.as_mut(),
                    rt.dialogs,
                    rt.strings,
                    match_id,
                    super::live_service::requests::normalize_room_password(&password),
                );
                return;
            }
            match channel {
                // Spaces become '_' across create, join, and watch.
                Some(channel) => join_channel(
                    owners,
                    rt,
                    effects,
                    channel,
                    &super::live_service::requests::normalize_room_password(&password),
                    true,
                    false,
                ),
                None => join_failed_locally(owners, rt, true),
            }
        }
        WolPopupAction::PasswordCancelled => {
            if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
                lobby.ui.close_popup();
                lobby.joining = None;
                lobby.watching_key = None;
            }
            rt.dialogs.reset_to(super::WOL_LOBBY_DIALOG);
            join_failed_locally(owners, rt, true);
        }
    }
}

/// `0x0078AC10`'s 0x540 Enter after `0x005EDD00`.
fn send_chat(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, text: Vec<u16>) {
    let commands = wol_chat::WolChatCommands {
        page: units(rt.strings, "TXT_PAGE_COMMAND"),
        reply: units(rt.strings, "TXT_REPLY_COMMAND"),
        reply_short: units(rt.strings, "TXT_REPLY_COMMAND_SHORT"),
        online: units(rt.strings, "TXT_ONLINE_COMMAND"),
    };
    let filters = wol_chat::WolChatFilterCommands {
        buddy: units(rt.strings, "TXT_BUDDY_FILTER"),
        clan: units(rt.strings, "TXT_CLAN_FILTER"),
    };
    let last_pager = super::last_pager(owners.wol.as_ref()).map(str::to_owned);
    let nickname = nickname(owners.wol_account);
    let line = match wol_chat::parse_lobby(&text, &commands, &filters, last_pager.is_some()) {
        WolLobbyChatLine::Filter(filter) => {
            // 0x78B3F4/0x78B4DF flip the live DisplayBuddies/DisplayClan
            // bytes without saving; the next WOL entry re-reads VERA.INI.
            let live = &mut owners.wol_preferences;
            let on = match filter {
                WolChatFilter::Buddy => live.toggle_display_buddies(),
                WolChatFilter::Clan => live.toggle_display_clan(),
            };
            let notice = units(rt.strings, filter.notice(on));
            echo(
                &mut owners.chat_targets(),
                rt.dialogs,
                rt.shell_layout,
                rt.session,
                rt.session_mode,
                rt.renderer,
                notice,
                wol_chat::EMOTE_COLOR,
            );
            return;
        }
        WolLobbyChatLine::Line(line) => line,
    };
    let to = lobby(owners.wol.as_ref())
        .map(|lobby| lobby.ui.private_targets())
        .unwrap_or_default();
    let in_channel = lobby(owners.wol.as_ref()).is_some_and(|lobby| lobby.current.is_some());
    let echo_line = match &line {
        WolChatLine::Notice(key) => {
            let text = rt.strings.text(key);
            message_line(
                &mut owners.chat_targets(),
                rt.dialogs,
                rt.shell_layout,
                rt.session,
                rt.session_mode,
                rt.renderer,
                text,
            );
            return;
        }
        WolChatLine::Locate { .. } => None,
        WolChatLine::Page { name, text } => Some((
            wol_chat::page_echo(&nickname, name, text),
            wol_chat::PRIVATE_COLOR,
        )),
        WolChatLine::Reply { text } => {
            let target: Vec<u16> = last_pager.unwrap_or_default().encode_utf16().collect();
            Some((
                wol_chat::page_echo(&nickname, &target, text),
                wol_chat::PRIVATE_COLOR,
            ))
        }
        WolChatLine::Say(text) => {
            if !in_channel {
                let text = rt.strings.text("TXT_NOT_IN_CHAN");
                message_line(
                    &mut owners.chat_targets(),
                    rt.dialogs,
                    rt.shell_layout,
                    rt.session,
                    rt.session_mode,
                    rt.renderer,
                    text,
                );
                return;
            }
            // 0x0077E1D0 sends privately to the selected users.
            Some((
                wol_chat::say_echo(&nickname, text),
                if to.is_empty() {
                    wol_chat::SAY_COLOR
                } else {
                    wol_chat::PRIVATE_COLOR
                },
            ))
        }
    };
    let to = if matches!(line, WolChatLine::Say(_)) {
        to
    } else {
        Vec::new()
    };
    super::chat_sent(owners.wol.as_mut(), &line);
    // A visitor's lobby page talks in the lobby they visit.
    let chat = if visiting(owners.wol.as_ref()) {
        WolServiceRequest::VisitChat { line, to }
    } else {
        WolServiceRequest::Chat { line, to }
    };
    request(owners.wol.as_mut(), chat);
    if let Some((text, color)) = echo_line {
        echo(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            text,
            color,
        );
    }
}

/// `0x3ED`: outside a channel `TXT_NOT_IN_CHAN`, an empty edit
/// `TXT_ENTER_MESSAGE`, else `0x0077E300` (private to the selected users).
fn send_emote(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>, text: Vec<u16>) {
    let Some(lobby) = lobby(owners.wol.as_ref()) else {
        return;
    };
    let to = lobby.ui.private_targets();
    if lobby.current.is_none() {
        let text = rt.strings.text("TXT_NOT_IN_CHAN");
        message_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            text,
        );
        return;
    }
    if text.is_empty() {
        let text = rt.strings.text("TXT_ENTER_MESSAGE");
        message_line(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            text,
        );
        return;
    }
    let nickname = nickname(owners.wol_account);
    let color = if to.is_empty() {
        wol_chat::EMOTE_COLOR
    } else {
        wol_chat::PRIVATE_EMOTE_COLOR
    };
    echo(
        &mut owners.chat_targets(),
        rt.dialogs,
        rt.shell_layout,
        rt.session,
        rt.session_mode,
        rt.renderer,
        wol_chat::emote_echo(&nickname, &text),
        color,
    );
    let emote = if visiting(owners.wol.as_ref()) {
        WolServiceRequest::VisitEmote { text, to }
    } else {
        WolServiceRequest::Emote { text, to }
    };
    request(owners.wol.as_mut(), emote);
}

/// `0x00789B60` up to its popup: Limit Screen Resolution is cleared on a
/// wide screen, the commands go off and `0xC3` shows over the empty
/// backdrop.
pub(super) fn begin_create(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) {
    let observer = owners.multiplayer_shell_runtime.lan_observer();
    let (width, _) = options_screen(&rt.renderer.gpu, rt.settings);
    let globals = &mut owners.wol_lobby_globals;
    if width > 0x3FF {
        globals.limit_resolution = false;
    }
    let limit = globals.limit_resolution;
    let squad = squad_id(owners.wol.as_ref());
    let room = owners.room_prefs.room_limits();
    let ranked = !owners.room_prefs.wol_room_unranked();
    let name = owners
        .room_prefs
        .wol_room_name()
        .map(str::to_owned)
        .unwrap_or_else(|| default_room_name(&nickname(owners.wol_account)));
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    lobby.ui.set_commands(false, false, false);
    lobby.ui.select_row(GAMES, None);
    lobby.covered = true;
    // +0x13 starts as [0xAC10C8] == 1. VERA's lobby also offers its room's
    // Max players limit, name, and Ranked game.
    let room = lobby
        .ui
        .is_modern()
        .then_some((room, name.as_str(), ranked));
    lobby.ui.open_create(width, limit, squad, observer, room);
    rt.dialogs.reset_to(CREATE_DIALOG);
    // Its widgets on their layout before it paints.
    sync(
        rt.shell_art,
        owners.wol.as_mut(),
        owners.wol_account,
        owners.wol_buddies,
        owners.wol_lobby_globals,
        owners.wol_art,
        rt.strings,
        rt.renderer,
    );
}

/// A lobby action; any leave or join slide is recorded on `effects`.
pub(super) fn dispatch(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    action: WolLobbyAction,
) {
    match action {
        WolLobbyAction::Create => begin_create(owners, rt),
        WolLobbyAction::Join => {
            let Some(lobby) = lobby(owners.wol.as_ref()) else {
                return;
            };
            let Some(row) = lobby.ui.selected_row(GAMES) else {
                return;
            };
            let show = lobby.ui.join_row != Some(row);
            begin_join(owners, rt, effects, row, show);
        }
        // A visitor's Back goes back to their room.
        WolLobbyAction::Back if visiting(owners.wol.as_ref()) => back_to_room(owners, rt),
        WolLobbyAction::Back => {
            effects.request_slide(WolSlide::LobbyBack);
        }
        WolLobbyAction::Refresh => {
            if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
                lobby.ui.set_enabled(REFRESH, false);
                lobby.refresh_at = Some(Instant::now() + REFRESH_HOLD);
            }
            request_games(owners.wol.as_mut());
        }
        WolLobbyAction::GameSort(control) => {
            let globals = &mut owners.wol_lobby_globals;
            if let Some(sort) = toggle_game_sort(control, globals.game_sort) {
                globals.game_sort = sort;
                refill_games(
                    owners.wol.as_mut(),
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                    rt.maps,
                    rt.strings,
                );
            }
        }
        WolLobbyAction::PlayerSort(control) => {
            let globals = &mut owners.wol_lobby_globals;
            if let Some(sort) = toggle_player_sort(control, globals.player_sort) {
                globals.player_sort = sort;
                let globals = &*owners.wol_lobby_globals;
                if let Some(lobby) = owners
                    .wol
                    .as_mut()
                    .and_then(|visit| visit.lobby.as_deref_mut())
                {
                    let rank = |name: &str| ladder_rank(&globals.ladder, name);
                    match lobby.visit.as_mut() {
                        Some(visit) => resort_members(&mut visit.members, sort, &rank),
                        None => resort_members(&mut lobby.members, sort, &rank),
                    }
                }
                refill_players(
                    owners.wol.as_mut(),
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                );
            }
        }
        WolLobbyAction::SelectGame { row, double } => {
            let observer = owners.multiplayer_shell_runtime.lan_observer();
            let Some(lobby) = lobby(owners.wol.as_ref()) else {
                return;
            };
            let name = lobby.ui.game_rows.get(row).map(|row| row.name.clone());
            let show = double || name != lobby.ui.admitted_name;
            let admitted = admit_row(owners, rt, row, observer, show);
            let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
                return;
            };
            lobby.ui.admitted_name = name;
            if double && admitted {
                begin_join(owners, rt, effects, row, false);
                return;
            }
            lobby.ui.set_enabled(JOIN, admitted);
        }
        WolLobbyAction::SelectLobby(row) => {
            let Some(lobby) = lobby(owners.wol.as_ref()) else {
                return;
            };
            let Some(record) = lobby.ui.lobby_rows.get(row) else {
                return;
            };
            let named = |known: &Option<WolChannel>| {
                known
                    .as_ref()
                    .is_some_and(|known| known.name == record.name)
            };
            if named(&lobby.current) || named(&lobby.pending) {
                return;
            }
            owners.wol_lobby_globals.lobby_number = record.number;
            switch_lobby(owners, rt, effects);
        }
        WolLobbyAction::Chat(text) => send_chat(owners, rt, text),
        WolLobbyAction::Emote(text) => send_emote(owners, rt, text),
        WolLobbyAction::ObserverChanged(observer) => {
            owners.multiplayer_shell_runtime.set_lan_observer(observer);
        }
        // 0x0078B829: 0x113 slides out over the empty backdrop before 0x2BC.
        WolLobbyAction::Options => {
            effects.request_slide(WolSlide::LobbyOptions);
        }
        WolLobbyAction::Page => super::page::open_page_dialog(
            owners.wol.as_mut(),
            owners.wol_account,
            owners.wol_lobby_globals,
            rt.dialogs,
            &rt.platform.window,
            rt.session,
            rt.sim_runtime,
            rt.strings,
            rt.renderer,
            None,
        ),
        // 0x0078BF7D: mode 5 with return mode 4; event 6 then ends the
        // runner as Back does, and WOL_Main runs the Buddy List runner.
        WolLobbyAction::Unported(BUDDY) => {
            effects.request_slide(WolSlide::LobbyRunnerSwitch(
                crate::ui::wol_shell::WolMode::PlayBuddy,
            ));
        }
        WolLobbyAction::BackToRoom => back_to_room(owners, rt),
        // VERA: the other view's lists and edit take the pointer's place.
        WolLobbyAction::View => {
            sync(
                rt.shell_art,
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_buddies,
                owners.wol_lobby_globals,
                owners.wol_art,
                rt.strings,
                rt.renderer,
            );
            cursor_moved(owners, rt, effects);
        }
        // VERA: a shorter list keeps its top row within the rows it shows.
        WolLobbyAction::FilterToggled(control) => {
            owners.wol_lobby_globals.room_filter.toggle(control);
            refill_games(
                owners.wol.as_mut(),
                owners.wol_lobby_globals,
                owners.multiplayer_shell_runtime,
                rt.maps,
                rt.strings,
            );
            sync(
                rt.shell_art,
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_buddies,
                owners.wol_lobby_globals,
                owners.wol_art,
                rt.strings,
                rt.renderer,
            );
        }
        WolLobbyAction::SearchChanged => {
            refill_games(
                owners.wol.as_mut(),
                owners.wol_lobby_globals,
                owners.multiplayer_shell_runtime,
                rt.maps,
                rt.strings,
            );
            sync(
                rt.shell_art,
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_buddies,
                owners.wol_lobby_globals,
                owners.wol_art,
                rt.strings,
                rt.renderer,
            );
        }
        // VERA: the online page's Quick Match ends the runner as Buddy List
        // does, with return mode 4, and the Quick Match runner follows.
        WolLobbyAction::QuickMatch => {
            effects.request_slide(WolSlide::LobbyRunnerSwitch(
                crate::ui::wol_shell::WolMode::QuickMatch,
            ));
        }
        WolLobbyAction::Unported(control) => {
            // Clan/Tournament/News (0x00773E90 web pages) need the
            // embedded browser.
            log::warn!("WOL lobby control {control:#x} is not implemented; 0x113 stays");
        }
        WolLobbyAction::Popup(action) => popup_action(owners, rt, effects, action),
    }
}

/// A lobby box or wait-box button released: its answer (OK or Yes 0, No
/// 1; the wait box's Disconnect 0, WOL Check Status 1).
pub(super) fn box_command(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    answer: usize,
) {
    let returning_to_room = awaiting_room(rt.session);
    let Some(lobby) = lobby_mut(owners.wol.as_mut()) else {
        return;
    };
    if let Some((_, then)) = lobby.message.take() {
        let dialog = runner_dialog(owners.wol.as_ref());
        rt.dialogs.reset_to(dialog);
        match then {
            BoxThen::QuickMatch(then) => super::quick_match::box_closed(owners, rt, effects, then),
            BoxThen::JoinFailed { close } => join_failed_tail(owners, rt, effects, close),
            BoxThen::CreateFailed => create_ended(owners, rt),
            BoxThen::WatchFailed => {
                if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
                    lobby
                        .ui
                        .set_commands(true, lobby.ui.selected_game().is_some(), false);
                }
            }
            BoxThen::Resolution { channel } => {
                answer_resolution(owners, rt, effects, channel, answer == 0);
            }
            BoxThen::Close => close_runner(owners, rt, effects),
            BoxThen::Kicked => {
                // The next lobby pick moves on, then 0x00785740.
                owners.wol_lobby_globals.lobby_number += 1;
                left_channel(owners, rt, effects);
                if let Some(lobby) = lobby_mut(owners.wol.as_mut()) {
                    lobby.step = Step::Ready;
                }
                refill_players(
                    owners.wol.as_mut(),
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                );
                refill_lobbies(owners.wol.as_mut());
                refill_games(
                    owners.wol.as_mut(),
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                    rt.maps,
                    rt.strings,
                );
            }
        }
        return;
    }
    if answer == 1 {
        log::warn!("WOL Check Status needs the embedded browser; not opened");
        return;
    }
    if !lobby.wait.as_ref().is_some_and(|wait| wait.shown) {
        return;
    }
    // Disconnect, event 0, ends the runner's wait: LAB_00787F98.
    let runner = lobby.runner;
    match lobby.step {
        // 0x0077F120 failed during Join's second list: the Buddy List
        // runner searches again, finds nothing and loops.
        Step::FindingGame { .. } => {
            request(owners.wol.as_mut(), WolServiceRequest::CancelWait);
            super::buddy::stopped(owners, rt);
        }
        _ if returning_to_room => room_not_returned(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.strings,
            rt.renderer,
            false,
        ),
        // Event 0: the Quick Match runner's exit.
        _ if runner == Runner::QuickMatch => {
            request(owners.wol.as_mut(), WolServiceRequest::CancelWait);
            super::quick_match::exit(owners, rt, effects);
        }
        _ => {
            request(owners.wol.as_mut(), WolServiceRequest::CancelWait);
            close_runner(owners, rt, effects);
        }
    }
}

/// The runner's timeouts, the wait box reveal, the dialog's timers (only
/// while it is the current window) and the shared scrollbar repeats: returns
/// the next deadline.
pub(super) fn poll(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    wol_page_takes_input: bool,
) -> Option<Instant> {
    // Every pass polls: build the layout only while a lobby runs.
    if lobby(owners.wol.as_ref()).is_none() {
        return None;
    }
    let now = Instant::now();
    let online_provider = owners
        .wol
        .as_ref()
        .is_some_and(|visit| visit.provider == super::WolProvider::Online);
    let page_open = super::page::page_dialog(owners.wol.as_ref()).is_some();
    let lobby = lobby_mut(owners.wol.as_mut())?;
    if let Some(wait) = lobby.wait.as_mut() {
        wait.poll(now);
    }
    if let Some(request_id) = lobby
        .step
        .timed_request()
        .filter(|request| now >= request.deadline && lobby.deferred.is_none())
        .map(|request| request.id)
    {
        // An uncertain HTTP outcome may have joined on the server. Queue a
        // normal leave behind that command before allowing another attempt.
        // A watch joins no channel: the player is still in the chat lobby.
        // A lobby visit keeps the room, which a leave would give up.
        let send_leave = !matches!(lobby.step, Step::Watching { .. } | Step::Visiting { .. });
        if send_leave {
            request(owners.wol.as_mut(), WolServiceRequest::LeaveChannel);
        }
        if let Some(event) = online_request_failed(
            &mut owners.chat_targets(),
            rt.dialogs,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.renderer,
            request_id,
            0x8000_4005,
        ) {
            service::service_event(owners, rt, effects, wol_page_takes_input, event);
        }
        return None;
    }
    match lobby.step {
        Step::ListingLobbies { deadline } if now >= deadline => {
            // 0x0077F120 gave up: the runner's box, then the welcome. The
            // Buddy List runner returns 0 with return mode 0 and no box.
            lobby.step = Step::Ready;
            // The Quick Match runner clears its away text and returns 0
            // without a box too (0x0079FD5C..0x0079FD75).
            let buddy = matches!(lobby.runner, Runner::Buddy | Runner::QuickMatch);
            close_wait(owners.wol.as_mut(), rt.dialogs);
            if buddy {
                close_runner(owners, rt, effects);
                return None;
            }
            show_box(
                owners.wol.as_mut(),
                rt.dialogs,
                rt.strings,
                "TXT_CANT_CONNECT",
                false,
                BoxThen::Close,
            );
            return None;
        }
        Step::FindingGame { deadline, .. } if now >= deadline => {
            lobby.step = Step::Ready;
            close_wait(owners.wol.as_mut(), rt.dialogs);
            super::buddy::stopped(owners, rt);
            return None;
        }
        Step::Leaving { deadline, .. } if now >= deadline => {
            leave_finished(owners, rt, effects, false);
            return None;
        }
        _ => {}
    }
    let mut deadlines: Vec<Instant> = Vec::new();
    deadlines.extend(lobby.step.timed_request().map(|request| request.deadline));
    deadlines.extend(
        lobby
            .wait
            .as_ref()
            .filter(|wait| !wait.shown)
            .map(WolWaitBox::reveal_at),
    );
    if let Step::ListingLobbies { deadline }
    | Step::Leaving { deadline, .. }
    | Step::FindingGame { deadline, .. } = lobby.step
    {
        deadlines.push(deadline);
    }
    if let Some(at) = lobby.refresh_at {
        if now >= at {
            lobby.refresh_at = None;
            lobby.ui.set_enabled(REFRESH, true);
        } else {
            deadlines.push(at);
        }
    }
    // The timers run only while 0x113 is the current window.
    let current_window = lobby.interactive() && lobby.ui.popup.is_none() && !page_open;
    let mut requests = Vec::new();
    if current_window {
        if now >= lobby.games_at {
            lobby.games_at = now + GAMES_PERIOD;
            requests.push(WolServiceRequest::ListChannels {
                kind: GAME_CHANNEL,
                flags: 1,
            });
            if online_provider {
                requests.push(WolServiceRequest::ListMatches);
            }
        }
        if now >= lobby.lobbies_at {
            lobby.lobbies_at = now + LOBBIES_PERIOD;
            requests.push(WolServiceRequest::ListChannels { kind: 0, flags: 0 });
        }
        deadlines.push(lobby.games_at);
        deadlines.push(lobby.lobbies_at);
        // A held scroll arrow's repeat.
        deadlines.extend(lobby.ui.poll());
    }
    for request in requests {
        self::request(owners.wol.as_mut(), request);
    }
    deadlines.into_iter().min()
}

#[cfg(all(test, tests_app_online_wol))]
mod tests;
