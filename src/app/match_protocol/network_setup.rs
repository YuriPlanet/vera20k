//! Shared LAN/WOL network-setup request, event, and phase vocabulary
//! (`Layer::Match`).

use crate::app::match_protocol::campaign_room::CampaignRoom;
use crate::app::match_runtime::session::{MatchSession, NetworkMapMetadata, NetworkReturnContext};
use crate::app::session_types::NetworkVacancy;
use crate::skirmish_launch::{
    LaunchTeam, NETWORK_PLAYER_SLOT_COUNT, SkirmishHumanSlot, SkirmishLaunchSession,
    SkirmishLocalSlot,
};
use crate::ui::multiplayer_setup::SetupFlavor;
use crate::ui::wol_chat::WolChatLine;

/// One server user record of the game channel at OnGameStart. `flags` bit0
/// marks the channel owner (`0x794F6F..`: the first such row decides).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WolStartUser {
    pub name: String,
    pub flags: u32,
}

/// Requests are service-boundary observations. They never create a peer,
/// acknowledge readiness or complete GO without an admitted response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkSetupRequest {
    PublishOptions,
    PublishRoster,
    /// Cooperative's campaign record, the `C0` text type `0x17` carries to
    /// every guest (`0x0049D680` through `0x005E3720`).
    PublishCooperativeCampaign(String),
    MapStatus(u8),
    PrepareMapForHandoff {
        received_budget: i32,
    },
    PlayerChoices {
        row: u8,
        slot: SkirmishLocalSlot,
        observer: bool,
    },
    Ready(bool),
    RequestAcceptance,
    Kick {
        name: String,
        /// VERA's rooms: the host's own kick, which keeps the player out of
        /// the room for five minutes. Joins the host turns away do not.
        keep_out: bool,
    },
    Leave,
    Chat(Vec<u16>),
    Go {
        agreed_seed: u32,
        max_ahead_frames: i32,
    },
    /// WOL chat through API+0x3C/+0xE8/+0xF8/+0x60 (`0077E1D0`, `0077E300`,
    /// `0078A6B0`, `0078A8F0`, `0078A470`). Locally echoed lines are not
    /// requests. Reply targets are resolved by the service from `00B77E30`.
    WolChat(WolChatLine),
    WolEmote(Vec<u16>),
    /// C2 commit `0x790BB9`: API+0x48 StartGame with every channel user.
    StartGame {
        users: Vec<String>,
    },
    /// VERA's room: the host's countdown was aborted before the lobby's
    /// `start`; the final settings' preparation ends.
    CancelStart,
    /// `0078F000`: channel mode/topic/limit advertisement of this game.
    Advertise,
    /// VERA's room: the host's Balance sends `/balance` as typed.
    Balance,
    /// Host join sink `007A6E7D`: tell a new user which row is the observer
    /// row (`"O<digit>"`, 8 when there is none).
    ObserverSlot {
        name: String,
        row: u8,
    },
}

/// The setup's start as its inputs see it. The online live service owns the
/// outstanding request (`StartPreparation`) and sets this phase with it; the
/// classic WOL service goes from Idle straight to Submitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPhase {
    Idle,
    /// VERA's online host: the final settings are published and the guests
    /// accept that revision; the lobby's `start` is not sent yet.
    Preparing,
    /// WOL `00B77DEC`/`00B77E28` after the host's StartGame request, until
    /// the server's OnGameStart rejects it; a matching OnGameStart holds it
    /// (`[0xB77E28] = 2`) until the abort or the match. A guest enters it
    /// only there.
    Submitted,
}

impl StartPhase {
    /// Native's drops while StartGame is pending: the parse's option texts,
    /// `A` and `K` (`0x5E3E73..0x5E3E90`) and a guest's `R` (`0x7A8260`).
    /// Preparing takes them:
    /// its guests' `A` and `K` on the final revision complete it, and an `R`
    /// cancels it.
    pub fn submitted(self) -> bool {
        self == Self::Submitted
    }

    /// The host's room holds still from its Start until the abort or the
    /// match: its edits, the join queue and a newcomer's seat wait, as C2's
    /// do while StartGame is pending. While the guests accept, only a guest's
    /// own change, the host's kick or a departure changes the settings, and
    /// each cancels the start.
    pub fn in_progress(self) -> bool {
        self != Self::Idle
    }
}

/// The native blocking GO loops decide which global packets are consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanGoReceiveMode {
    Normal,
    Defer,
    RepliesOnly,
}

/// A host's full options as `0x005E3D10`'s default (digit-led) arm decodes
/// them: from the host, or in Quick Match from the matchbot's `Start`
/// (`[0xB73714]`), which the host applies too (`0x007A6DE2..0x007A6DF3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOptions {
    pub launch: SkirmishLaunchSession,
    pub map_metadata: NetworkMapMetadata,
    pub vacancies: [NetworkVacancy; NETWORK_PLAYER_SLOT_COUNT],
    pub observer_row: Option<u8>,
    pub cooperative_difficulty: i32,
    pub seed: Option<u32>,
}

pub enum NetworkSetupEvent {
    ParticipantJoined(SkirmishHumanSlot),
    ParticipantLeft {
        index: usize,
    },
    /// A guest's `R` to the host: WOL's `0x007A8260`, LAN's Type18
    /// (`0x005E0D1C`).
    PlayerChoices {
        index: usize,
        choices: SkirmishLocalSlot,
        observer: bool,
    },
    /// The VERA lobby's answer to the host's `/balance`: each participant
    /// (by index) that moves to another team, and that team.
    Teams(Vec<(usize, u8)>),
    PlayerReady {
        index: usize,
        accepted: bool,
    },
    MapStatus {
        index: usize,
        status: u8,
    },
    HostSetup(HostOptions),
    CampaignHostSetup {
        options: HostOptions,
        room: CampaignRoom,
    },
    StartPrompt,
    /// Accepted LAN protocol timing, independent of local input-delay settings.
    Timing {
        protocol: i32,
        response_times: [u32; 2],
    },
    /// The host's `C0` campaign text (packet `0x17` at `+0x2F`).
    CooperativeCampaign(String),
    HostGo {
        agreed_seed: u32,
        max_ahead_frames: i32,
    },
    GoCompleted,
    /// Explicit capture input, never emitted by the physical transport.
    ControlledGoCompleted,
    /// Type13 from a participant in the host's current GO reply wait.
    GoAcknowledged {
        source_index: usize,
    },
    HostLeft,
    Kicked,
    /// WOL OnGameStart (`CChatEventSink+0x5C`, `0x7A7C80`) with the server's
    /// user list and the ping table `0xB7790C` the timing block reads.
    GameStarted {
        users: Vec<WolStartUser>,
        pings: Vec<i32>,
    },
    /// WOL Start Game Now's verify `0x7947B0` began; with connection pairs
    /// it checks node 0 (`0x00794809`).
    VerifyStarted {
        pairs: bool,
    },
    /// A peer's verify reply (`0x00793D20`): `node` in the start order.
    PeerConnected {
        node: usize,
    },
    /// The scenario negotiation `0x795CD0`'s result: 0 goes on to the
    /// match, 1 aborts silently, 2 aborts behind "Scenarios don't match".
    Negotiated {
        result: u8,
    },
}

/// A room needs a start per playing House, or one per playing team
/// plus a start per unteamed House when the room shares bases.
pub fn starts_needed(launch: &SkirmishLaunchSession, shared: bool, flavor: SetupFlavor) -> i32 {
    let people = launch.human_start_owners();
    if !shared {
        let ai = match flavor {
            SetupFlavor::Wol => launch.opponents.len() as i32,
            SetupFlavor::Lan => launch.ai_player_count,
        };
        return people.count() as i32 + ai;
    }
    // Online the lobby counts every published House. LAN shares bases among
    // the people bound to rows; a node awaiting its row occupies no base yet.
    let people =
        people.filter(|human| flavor == SetupFlavor::Wol || human.raw_slot_index.is_some());
    let mut teams = Vec::new();
    let mut alone = 0;
    for team in people
        .map(|human| human.slot.team)
        .chain(launch.opponents.iter().map(|ai| ai.team))
    {
        match team {
            LaunchTeam::Team(team) if !teams.contains(&team) => teams.push(team),
            LaunchTeam::Team(_) => {}
            LaunchTeam::None => alone += 1,
        }
    }
    (teams.len() + alone) as i32
}

/// The network visit an external launch enters: GameMode 4 (relay) or 3
/// (direct LAN) with the launcher's canonical session admitted as this
/// client's setup. Source 0 is the room owner, as in the lobby's
/// `game_started` users, and the direct host.
pub fn accept_external_session(
    session: &mut MatchSession,
    launch: SkirmishLaunchSession,
    context: NetworkReturnContext,
) -> anyhow::Result<()> {
    let host = launch.local_player_index == 0;
    session.enter_network(context);
    session.accept_network_setup(launch, host, None, false)
}
