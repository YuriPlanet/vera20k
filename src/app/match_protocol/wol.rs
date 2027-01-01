//! Shared WOL server, status, ladder, and match-list value records
//! (`Layer::Match`).

use crate::ui::wol_lobby::WolRoomSummary;

/// Which WOLAPI stands behind the visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WolProvider {
    /// VERA's authenticated HTTPS lobby and UDP relay.
    Online,
    /// No Westwood online components (every retail install today): the
    /// WOLAPI object cannot be created (`0x00786390` -> `0x00785711`).
    Unavailable,
    /// A diagnostics/test service drains requests and injects events.
    Controlled,
    /// VERA's offline stand-in service (`shell_wol::test_service`), which only
    /// shell captures select.
    TestService,
}

/// One server record (`0xF8` bytes; IRC type at +0x5F). `name` is the text
/// at +0x18; its display name is the part after the first ':'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WolServer {
    pub name: String,
}

impl WolServer {
    /// The text after the first ':' (`strchr` at `0x00787220`/`0x0078756E`);
    /// none without a ':' or with nothing after it.
    pub fn display_name(&self) -> Option<&str> {
        self.name
            .split_once(':')
            .map(|(_, rest)| rest)
            .filter(|rest| !rest.is_empty())
    }

    /// `0x0078686E..0x007868B5`: the name with everything through the
    /// first ':' removed, as the persona stores it.
    pub fn persona_server(&self) -> &str {
        self.name
            .split_once(':')
            .map_or(&self.name, |(_, rest)| rest)
    }
}

/// The server sink's IRC records in their native order and the record its
/// preferred-server selection left in `[0xB76468]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WolServerList {
    pub servers: Vec<WolServer>,
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WolApiStatus {
    Available,
    /// `TXT_APIMISSING`: missing or invalid.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WolLoginAccepted {
    /// The message of the day the login sink stores in `[0xB73AE0]`.
    pub motd: String,
    /// VERA: the lobby lets a room's players visit the public lobby
    /// (docs/en/lobby-protocol.md "Visiting the lobby").
    pub lobby_visits: bool,
    /// VERA: the lobby offers `campaign_rooms` (docs/en/lobby-protocol.md).
    pub campaign_rooms: bool,
    pub official_rulesets: bool,
    /// VERA: the lobby takes the host's Auto-ready in a room's options
    /// (`auto_ready_option`, docs/en/lobby-protocol.md "Auto-ready").
    pub auto_ready_option: bool,
    /// VERA: the lobby takes Computer Takeover in a room's options, and lets
    /// a player who left such a match back into it (`computer_takeover`,
    /// docs/en/lobby-protocol.md "Computer Takeover").
    pub computer_takeover: bool,
    /// VERA: the lobby turns the in-match chat box on in its matches
    /// (`chat_box`, docs/en/lobby-protocol.md "Chat box").
    pub chat_box: bool,
    /// VERA: the lobby carries the host's call for Accept
    /// (`start_prompt`, docs/en/lobby-protocol.md "Start prompt").
    pub start_prompt: bool,
}

/// One ladder record (`0x6C` bytes) of the ladder sink
/// `CNetUtilEventSink+0x10` (`0x007A3100`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WolLadderRecord {
    pub name: String,
    /// `+0x08`.
    pub wins: i32,
    /// `+0x0C`.
    pub losses: i32,
    /// `+0x10`.
    pub points: i32,
    /// VERA's OS in hundredths, which the lobby sends beside `points`, the
    /// OS rounded; not in the native record.
    pub os_hundredths: i32,
    /// `+0x1C`.
    pub rank: i32,
    /// `+0x20`.
    pub disconnects: i32,
}

impl WolLadderRecord {
    /// The OS as the leaderboard shows it, to the hundredth: `48.51`.
    pub fn os_text(&self) -> String {
        let os = self.os_hundredths.max(0);
        format!("{}.{:02}", os / 100, os % 100)
    }
}

/// One high-score record (`0x44` bytes) of `CNetUtilEventSink+0x24`
/// (`0x007A3B30`); the player list compares its fields unsigned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WolHighScoreRecord {
    /// `+0x1C`.
    pub name: String,
    /// `+0x0C`: the badge's points.
    pub points: u32,
    /// `+0x10`: the rank the digits show.
    pub rank: u32,
    /// `+0x14`: one bit per finished co-op campaign.
    pub coop: u32,
}

/// VERA online: one running match (docs/en/lobby-protocol.md "Watching"), with
/// what the game list shows and who plays it: one the player can watch, or
/// one the list shows only as running.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WolMatch {
    /// What `watch` names.
    pub match_id: String,
    /// The room's name; empty when it has none.
    pub name: String,
    pub map: String,
    /// Zero, as is `max_watchers`, for a match the player may not watch.
    pub watchers: u32,
    pub max_watchers: u32,
    /// The playing humans; none of a match the player may not watch.
    pub names: Vec<String>,
    pub summary: Option<WolRoomSummary>,
    /// The player may watch it (`matches`), rather than only see it run
    /// (`running`).
    pub watchable: bool,
    /// Its room has a password; a match the player can watch never has one.
    pub keyed: bool,
    /// VERA: the lobby's id of the room it is played in, by which the game
    /// list names that room once it is open again; empty from a lobby that
    /// does not say.
    pub room_id: String,
    /// VERA: the running match is on another version or build of VERA20k.
    pub other_version: bool,
    /// VERA: the running match's VERA20k version string when `other_version` is true.
    pub version: Option<String>,
}

impl WolMatch {
    /// VERA: a match the player may not watch, whose room they may wait to
    /// join once it ends: the lobby names the room.
    pub fn waitable(&self) -> bool {
        !self.watchable && !self.other_version && !self.room_id.is_empty() && !self.name.is_empty()
    }
}

/// The server status that completes the list wait with event 1, and that
/// means a lost connection outside it.
pub const SERVER_STATUS_READY: u32 = 0x0004_012F;
pub const NET_STATUS_LOST: u32 = SERVER_STATUS_READY;
