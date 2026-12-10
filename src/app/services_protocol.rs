//! Pure `Layer::Services` protocol vocabulary shared across the LAN, online
//! (WOL), and setup transports without naming `Layer::Pages` or `Layer::Entry`.

use crate::app::match_protocol::network_setup::HostOptions;
use crate::app::match_protocol::wol::{
    WolApiStatus, WolHighScoreRecord, WolLadderRecord, WolLoginAccepted, WolMatch, WolServer,
    WolServerList,
};
use crate::skirmish_launch::SkirmishHumanSlot;
use crate::ui::wol_chat::WolChatLine;
use crate::ui::wol_lobby::{WolChannel, WolMember};
use crate::ui::wol_login::WolCredential;
use crate::util::time::Instant;

/// Accepted LAN guest join fields carried from `lan_service` to `shell_lan`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LanJoinAcceptance {
    pub(crate) game_id: u64,
    pub(crate) local: SkirmishHumanSlot,
    pub(crate) host: SkirmishHumanSlot,
    pub(crate) observer_row: Option<u8>,
}

/// The lobby's `/v1/stats` counts the online welcome/sign-in page uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub(crate) struct LobbyStats {
    pub(crate) online: u32,
    pub(crate) games_24h: u32,
}

pub(crate) const STATS_PATH: &str = "/v1/stats";
/// The `/v1/stats` answer is well under a kilobyte.
pub(crate) const MAX_STATS_BYTES: u32 = 64 * 1024;

/// VERA-only lobby refusal codes shared between the online transport and lobby pages.
pub(crate) const KEPT_OUT_JOIN_ERROR: u32 = 0xA004_0072;
pub(crate) const ROOM_NAME_TAKEN: u32 = 0xA004_0073;
pub(crate) const WATCH_UNKNOWN_MATCH: u32 = 0xA004_0074;
pub(crate) const WATCH_MATCH_ACTIVE: u32 = 0xA004_0075;
pub(crate) const WATCHERS_FULL: u32 = 0xA004_0076;

/// Channel and member roster received when joining or reopening a WOL room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WolJoined {
    pub(crate) channel: WolChannel,
    pub(crate) members: Vec<WolMember>,
}

// Deliberately no Debug: the ticket and keys are relay credentials.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DecodedRelayGrant {
    pub(crate) ticket: Vec<u8>,
    pub(crate) key: [u8; 32],
    pub(crate) payload_key: [u8; 32],
    pub(crate) ordering_certificate: Vec<u8>,
    pub(crate) federation: Option<Vec<u8>>,
}

/// Quick Match request fields (`0x007A0872..0x007A0CA2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchRequest {
    pub(crate) country: i32,
    pub(crate) color: i32,
    pub(crate) match_by_resolution: bool,
    /// `None` when the nickname is not in the locale table: no `LOC`.
    pub(crate) locale: Option<i32>,
    pub(crate) width: i32,
}

/// Transport and hardware fields for a Quick Match request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MatchTransport {
    /// `Get_Performance_Profile` `0x005355D0`.
    pub(crate) rating: i32,
    /// `IPXAddressClass::CopyAddressParts` on the local address.
    pub(crate) address: i32,
    /// `[0xABFEC8] & 0xFFFF`.
    pub(crate) nat: i32,
    /// `[0xA8E228]`, the UDP port.
    pub(crate) port: i32,
}

impl MatchRequest {
    /// The text API+0x30 sends, built from the literal pieces at
    /// `0x0084D1F0..0x0084D170` and `sprintf("%d")` numbers.
    pub(crate) fn text(&self, transport: MatchTransport) -> String {
        let mut text = format!(
            "Match COU={}, COL={}, MBR={}",
            self.country,
            self.color,
            u8::from(self.match_by_resolution)
        );
        if let Some(locale) = self.locale {
            text.push_str(&format!(", LOC={locale}"));
        }
        text.push_str(&format!(
            ", RAT={}, RES={}, ADR={}, NAT={}, PRT={}",
            transport.rating, self.width, transport.address, transport.nat, transport.port
        ));
        text
    }
}

/// Destination metadata for an asynchronous online chat translation reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TranslatedLine {
    /// `visit`: a line of the public lobby a visitor looks round from their
    /// room, which goes to the lobby page while they still do.
    Wol {
        prefix: Vec<u16>,
        color: u32,
        visit: bool,
    },
    Match {
        name: String,
        color: i32,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum WolServiceRequest {
    /// `WOL__EnsureWolapiObject` `0x00786390`.
    EnsureApi,
    /// Read the credential store (API+0x90, slots 1..32).
    ListCredentials,
    /// `0x00797640`: API+0x10 with these SKU flags (`0x2900`, or `0x2300`
    /// for mode 3).
    FetchServers { flags: u32 },
    /// `0xC4`'s Disconnect during the connect: `SetEvent(event 0)` ends the
    /// running wait.
    CancelWait,
    /// `0x007864C0`: API+0x14 with the selected record, nickname and password.
    Connect {
        server: WolServer,
        nickname: String,
        password: String,
        changed: bool,
        remember: bool,
        generated_guest: bool,
    },
    /// VERA online: a lobby account request; the answer is
    /// [`WolServiceEvent::Account`].
    Account {
        attempt: u64,
        request: crate::ui::wol_account::AccountRequest,
    },
    /// VERA online: Remember password was unticked for the remembered
    /// account; this computer forgets its sign-in, here and at the lobby.
    ForgetSignIn,
    /// Forget Account: API+0x94(slot, "", "", 1).
    ForgetCredential { slot: u32 },
    /// Remember after a login: `0x00789500(nickname, password, changed, locale)`.
    StoreCredential {
        nickname: String,
        password: String,
        changed: bool,
        locale: i32,
    },
    /// API+0xBC: the locales of these users.
    RequestLocales { names: Vec<String> },
    /// API+0xB8: this user's locale.
    SetLocale(i32),
    /// API+0xD0: how many locales the service knows.
    LocaleCount,
    /// `0x0077F120`: API+0x18 for channel type `kind` with `flags`.
    ListChannels { kind: u32, flags: u32 },
    /// `0x00788800`: API+0x20 with the record and its key at `+0xD7`.
    JoinChannel { channel: WolChannel, key: String },
    /// API+0x24: leave the current channel.
    LeaveChannel,
    /// VERA: a game room's member also joins the public lobby to look round it.
    VisitLobby,
    /// VERA: the visitor leaves the public lobby for their room.
    EndVisit,
    /// VERA: the lobby page's chat while visiting, to the visited lobby.
    VisitChat { line: WolChatLine, to: Vec<String> },
    /// VERA: the lobby page's action line while visiting.
    VisitEmote { text: Vec<u16>, to: Vec<String> },
    /// VERA HTTPS cleanup intent when the visit returns while its live service
    /// is borrowed by a callback.
    MatchReturned,
    /// API+0x34 from the logout `0x00785EA0`.
    Logout,
    /// `0x00789B60`: API+0x1C with the new game channel's record and its key.
    CreateChannel {
        channel: WolChannel,
        key: String,
        ranked: bool,
    },
    /// `0x0077E1D0`, the pager `0x0078A6B0`/`0x0078A8F0` or the locate `0x0078A470`.
    Chat { line: WolChatLine, to: Vec<String> },
    /// `0x0077E300`: an action line, private to `to` when any.
    Emote { text: Vec<u16>, to: Vec<String> },
    /// `0x0077E110`: API+0x7C with `[WOnline] LangFilter`.
    SetLangFilter(i32),
    /// `0x0077E110`: API+0x68 with AllowFind and AllowPage.
    SetFindPage { find: i32, page: i32 },
    /// API+0xB0: a squad's record.
    SquadInfo { id: i32 },
    /// API+0xDC: the buddy list.
    ListBuddies,
    /// API+0xE0: Add Buddy.
    AddBuddy(String),
    /// API+0xE4: Remove Buddy.
    RemoveBuddy(String),
    /// API+0x60: locate buddy.
    Locate(String),
    /// The ladder API `[0xAC1170]` vt+0x14 for the names.
    LadderRecords(Vec<String>),
    /// The ladder API vt+0x38 for the names.
    HighScores(Vec<String>),
    /// `0x007A0690`: API+0x30, private Quick Match request to the matchbot.
    RequestMatch {
        matchbot: String,
        request: MatchRequest,
    },
    /// VERA's chat translation of a received line into `target`.
    Translate {
        text: Vec<u16>,
        target: crate::ui::chat_translation::ChatLanguage,
        line: TranslatedLine,
    },
    /// VERA online: the running matches the player can watch.
    ListMatches,
    /// VERA online: the lobby's `watch` of a listed match.
    Watch { match_id: String },
}

impl std::fmt::Debug for WolServiceRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WolServiceRequest")
            .field("kind", &std::mem::discriminant(self))
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WolServiceEvent {
    Api(WolApiStatus),
    Credentials(Vec<WolCredential>),
    NetStatus(u32),
    ServerList(Result<WolServerList, ()>),
    Login(Result<WolLoginAccepted, u32>),
    Channels {
        kind: u32,
        channels: Vec<WolChannel>,
    },
    Joined(Result<WolJoined, u32>),
    RoomReopened(WolJoined),
    HostChanged {
        name: String,
        channel: Option<WolChannel>,
    },
    VisitJoined(WolJoined),
    VisitUserJoined(WolMember),
    VisitUserLeft(String),
    VisitMessage {
        from: WolMember,
        text: Vec<u16>,
        localized: bool,
        private: bool,
        action: bool,
        sent_at: Option<u64>,
    },
    UserJoined(WolMember),
    UserLeft(String),
    ChannelLeft,
    PlayerChoices {
        from: String,
        slot: crate::skirmish_launch::SkirmishLocalSlot,
        observer: bool,
    },
    PlayerReady {
        from: String,
        value: i32,
    },
    MapStatus {
        from: String,
        status: u8,
    },
    Squad {
        id: i32,
        squad: Result<crate::ui::wol_lobby::WolSquad, u32>,
    },
    Created(Result<Vec<WolMember>, u32>),
    Page {
        from: WolMember,
        text: Vec<u16>,
        ansi: bool,
    },
    PageResult(Result<(), u32>),
    Account(Result<crate::ui::wol_account::AccountSuccess, String>),
    Message {
        from: WolMember,
        text: Vec<u16>,
        localized: bool,
        warning: bool,
        private: bool,
        action: bool,
        ansi: bool,
        options: Option<Box<HostOptions>>,
        sent_at: Option<u64>,
    },
    Located(Result<WolChannel, u32>),
    LadderSeason(Option<u32>),
    Ladder(Vec<WolLadderRecord>),
    HighScores(Result<Vec<WolHighScoreRecord>, u32>),
    Buddies(Result<Vec<String>, u32>),
    UserLocales(Result<Vec<(String, i32)>, u32>),
    LocaleCount(i32),
    Kicked {
        channel: WolChannel,
        user: WolMember,
        by: WolMember,
    },
    ChannelBan {
        name: String,
        banned: bool,
    },
    Matches(Vec<WolMatch>),
    WatchRefused(u32),
}

/// What the WOL login flow waits for.
#[derive(Debug, Clone, Default)]
pub(crate) enum Awaiting {
    #[default]
    Nothing,
    Api,
    /// Both event 1 and event 9 = `0x4012F` must arrive, in either order.
    Servers {
        ready: bool,
        list: Option<WolServerList>,
    },
    /// Waiting non-blockingly for the background launcher-ticket exchange.
    LauncherExchange {
        deadline: Instant,
    },
    /// `0x007864C0`'s wait: 100 ms polls with a 30 000 ms budget.
    Connect {
        deadline: Instant,
    },
    /// The locale wait after the connect (`0x00786A4E..0x00786AB8`).
    Locale {
        deadline: Instant,
    },
}
