//! Production BB/BC/BD checkpoints. These WRITES LAN/MultiPlayer preferences:
//! use an isolated RA2_DIR. Inputs enter the existing UI/service adapters;
//! MatchSession alone owns accepted participants, setup and loading admission.

use super::*;
use crate::app::diagnostics::shell_capture::host::{
    CaptureLoadingFrame, LeaveShellThen, ShellCaptureHost, ShellFrontendMut, ShellFrontendView,
    ShellLoadingView, ShellMatchView, entry,
};
use crate::app::frontend::skirmish_session::cooperative::encode_name;
use crate::app::input::multiplayer_setup as setup_input;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{
    NetworkMapMetadata, NetworkSendRequest, NetworkVacancy, SessionMode,
};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::shell_lan::{self as lobby, LanJoinAcceptance, LanServiceEvent, LanServiceRequest};
use crate::app::shell_network_setup::{self as setup, NetworkSetupEvent, NetworkSetupRequest};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_rules::{RulesSource, active_rules};
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::skirmish_launch::*;
use crate::ui::lan_shell::{LanChatLine, LanGameRow, LanPlayerRow};
use crate::ui::shell::geom::RectPx;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

mod live;
mod helpers;
mod social;
use helpers::*;

const TRANSFER_FILE: &str = "CONTROLLED.MAP";
/// The Soviet campaign's first map (`coopcampmd.ini` `[Soviet]` `Map1`).
const COOP_MAP: &str = "C2S01MD.MAP";
const TRANSFER_ROOT_MARKER: &str = ".vera20k-lan-capture-root";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanTarget {
    OnlineHost,
    OnlineGuest,
    OnlineTimeoutHost,
    OnlineQuitHost,
    /// Runs through the real300-frame prefix and remains in the live match
    /// until the external test driver kills it or blackholes its UDP route.
    OnlineFailureGuest,
    /// Online Cooperative: the first stage is won, BC6's Continue returns
    /// both players to the kept room on the next stage, and the host starts it.
    OnlineCoopHost,
    OnlineCoopGuest,
    /// A third account watches the host's running match from the lobby's
    /// watch list, past its catch-up, follows the next player with Tab and
    /// leaves with Escape.
    OnlineWatch,
    LiveHost,
    LiveGuest,
    LiveCampaignHost,
    LiveCampaignGuest,
    LiveTimeoutHost,
    LiveQuitHost,
    /// The timeout and quit hosts' guest: plays the shared 300-frame prefix,
    /// then its process ends without leaving, so the host meets a real peer
    /// disappearance.
    LiveFailureGuest,
    LiveDesyncHost,
    LiveDesyncGuest,
    /// LAN Cooperative through BC6 Continue to the retried mission.
    LiveCoopHost,
    /// The host takes Use Saved Campaign from a seeded coopsave.ini.
    LiveCoopSavedHost,
    LiveCoopGuest,
    /// The saved last stage is won; `0xBC7` stays on the host's screen.
    LiveCoopFinalHost,
    /// The final guest presses `0xBC7`'s Continue back to the shell.
    LiveCoopFinalGuest,
    BattleHost,
    BattleGuest,
    Lobby,
    Chat,
    Discovery,
    Back,
    Host,
    HostSettings,
    SoloStart,
    ChooseMap,
    ChooseMapCancel,
    HostBack,
    HostMissingMap,
    HostReadiness,
    HostGo,
    GuestUnconfigured,
    Guest,
    Accepted,
    HostChange,
    ColorChange,
    Kick,
    HostLeft,
    ModernHostLeft,
    /// VERA's Create Game box over the lobby, its host room, and that
    /// room's Choose Map, Create Random Map and, over a generated map,
    /// Save Map, which saves nothing.
    ModernCreate,
    ModernHost,
    ModernChooseMap,
    ModernRandomMap,
    ModernSeedBrowser,
    NoMap,
    TransferEligible,
    /// The guest's map is still missing at GO: map preparation fails and the
    /// CE notice shows (`fail_go_handoff`).
    GoMapFailure,
    /// The same notice's OK back to BB.
    GoMapFailureReturn,
    GuestGo,
    HostAbortReturn,
    /// Tab opens Diplomacy over a two-human LAN match: each row shows its
    /// own House's UI name.
    HostDiplomacy,
    /// The peer sends EXIT during a two-human LAN match: its House is
    /// marked, its connection dropped and `TXT_LEFT_GAME` posted, while the
    /// match runs on and Diplomacy hides that row's chat box.
    HostPeerLeft,
    /// The peer's House is flagged to die and the remaining human wins: the
    /// multiplayer score dialog 0x108 under `GUI:MultiplayerScore`.
    Score,
    /// Alliances in a three-player match: the host ticks the peer's Allies
    /// box, the peer's ALLY answers, and 0x73 shows the box checked with the
    /// partner mark after both `TXT_HAS_ALLIED` lines.
    IngameAlly,
    /// In-battle chat: a received line, the peer's Diplomacy chat box
    /// cleared, an Enter line that goes nowhere, a `\` line to everyone and
    /// a Backspace (allies) line left open on the frame.
    IngameChat,
    /// Taunts: an F5 taunt sent to the peer and played locally, a second
    /// one refused by the 5 s clock, a received taunt played, then 0x73's
    /// TauntsOn box cleared and a received taunt refused.
    IngameTaunt,
    /// The host's Choose Map creates a random map (Generate, Use Map); BC
    /// publishes `RandMap.Sed` with the generator's option digest, and the
    /// two-player match loads the generated map.
    HostRandomMap,
    /// B6 Observe in a two-human LAN match, through the executed DESTRUCT and
    /// the local defeat to the re-armed menu and its Observe-less B6.
    HostObserve,
    /// The same three-human match stopped on B6 with Observe offered.
    HostObserveOffered,
    GuestAbortReturn,
    RemoteLoadingProgress,
    HostObserver,
    HostObserverGo,
    JoinDenied,
    JoinDeniedReturn,
    JoinTimeoutReturn,
    ParticipantLeft,
    StartPrompt,
    StartPromptAccepted,
    LoadingTimeoutReturn,
    /// Choose Map over BC with Cooperative clicked: `+0x4C`'s campaign rows.
    CoopChooser,
    /// Use Map on the Soviet campaign row: BC in Cooperative with the
    /// campaign's description and stage countries, its C0 published.
    CoopHost,
    /// That BC once a guest joins: its country admitted by the stage
    /// (`+0x1C`, `+0x28`) and the campaign published again (`+0x94`).
    CoopJoin,
    /// The two-human Cooperative match through Start to its first loading
    /// frame.
    CoopHostGo,
    /// BD given Cooperative host options and the host's C0: the campaign's
    /// description and stage countries.
    CoopGuest,
    /// The Cooperative match won (its AI Houses flagged to die, a
    /// controlled outcome): `+0xA0` advanced the record and BC6 opened.
    CoopResult,
    /// BC6's Continue, the guest's ready and ack, and the next mission's
    /// first loading frame.
    CoopNext,
    /// The Cooperative match lost (both humans flagged to die): BC6 after
    /// the defeat, then the same mission's first loading frame.
    CoopRetry,
}

pub(crate) const LAN_CHECKPOINTS: &[(&str, LanTarget)] = &[
    ("online-live-host", LanTarget::OnlineHost),
    ("online-live-guest", LanTarget::OnlineGuest),
    ("online-live-timeout-host", LanTarget::OnlineTimeoutHost),
    ("online-live-quit-host", LanTarget::OnlineQuitHost),
    ("online-live-failure-guest", LanTarget::OnlineFailureGuest),
    ("online-live-coop-host", LanTarget::OnlineCoopHost),
    ("online-live-coop-guest", LanTarget::OnlineCoopGuest),
    ("online-live-watch", LanTarget::OnlineWatch),
    ("lan-live-host", LanTarget::LiveHost),
    ("lan-live-guest", LanTarget::LiveGuest),
    ("lan-live-campaign-host", LanTarget::LiveCampaignHost),
    ("lan-live-campaign-guest", LanTarget::LiveCampaignGuest),
    ("lan-live-timeout-host", LanTarget::LiveTimeoutHost),
    ("lan-live-quit-host", LanTarget::LiveQuitHost),
    ("lan-live-failure-guest", LanTarget::LiveFailureGuest),
    ("lan-live-desync-host", LanTarget::LiveDesyncHost),
    ("lan-live-desync-guest", LanTarget::LiveDesyncGuest),
    ("lan-live-coop-host", LanTarget::LiveCoopHost),
    ("lan-live-coop-saved-host", LanTarget::LiveCoopSavedHost),
    ("lan-live-coop-guest", LanTarget::LiveCoopGuest),
    ("lan-live-coop-final-host", LanTarget::LiveCoopFinalHost),
    ("lan-live-coop-final-guest", LanTarget::LiveCoopFinalGuest),
    ("lan-battle-host", LanTarget::BattleHost),
    ("lan-battle-guest", LanTarget::BattleGuest),
    ("lan-0xbb-steady", LanTarget::Lobby),
    ("lan-0xbb-chat", LanTarget::Chat),
    ("lan-0xbb-discovery", LanTarget::Discovery),
    ("lan-0xbb-join-denied", LanTarget::JoinDenied),
    ("lan-0xbb-join-denied-return", LanTarget::JoinDeniedReturn),
    ("lan-0xbb-join-timeout-return", LanTarget::JoinTimeoutReturn),
    ("lan-0xbb-back", LanTarget::Back),
    ("lan-0xbc-steady", LanTarget::Host),
    ("lan-0xbc-participant-left", LanTarget::ParticipantLeft),
    ("lan-0xbc-settings", LanTarget::HostSettings),
    ("lan-0xbc-solo-start", LanTarget::SoloStart),
    ("lan-0x6b-steady", LanTarget::ChooseMap),
    ("lan-0x6b-cancel", LanTarget::ChooseMapCancel),
    ("lan-0x6b-coop-campaigns", LanTarget::CoopChooser),
    ("lan-0xbc-coop-soviet", LanTarget::CoopHost),
    ("lan-0xbc-coop-join", LanTarget::CoopJoin),
    ("lan-coop-host-loading-first", LanTarget::CoopHostGo),
    ("lan-0xbd-coop-campaign", LanTarget::CoopGuest),
    ("lan-0xbc6-coop-result", LanTarget::CoopResult),
    ("lan-coop-next-loading", LanTarget::CoopNext),
    ("lan-coop-defeat-retry", LanTarget::CoopRetry),
    ("lan-0xbc-back", LanTarget::HostBack),
    ("lan-0xbc-missing-map", LanTarget::HostMissingMap),
    ("lan-0xbc-readiness", LanTarget::HostReadiness),
    ("lan-host-loading-first", LanTarget::HostGo),
    ("lan-0xbd-unconfigured", LanTarget::GuestUnconfigured),
    ("lan-0xbd-steady", LanTarget::Guest),
    ("lan-0xbd-accepted", LanTarget::Accepted),
    ("lan-0xbd-start-prompt", LanTarget::StartPrompt),
    (
        "lan-0xbd-start-prompt-accepted",
        LanTarget::StartPromptAccepted,
    ),
    ("lan-0xbd-host-change", LanTarget::HostChange),
    ("lan-0xbd-color-change", LanTarget::ColorChange),
    ("lan-0xbd-kick", LanTarget::Kick),
    ("lan-0xbd-host-left", LanTarget::HostLeft),
    ("lan-host-close-notice", LanTarget::ModernHostLeft),
    ("lan-modern-create", LanTarget::ModernCreate),
    ("lan-modern-host", LanTarget::ModernHost),
    ("lan-modern-choose-map", LanTarget::ModernChooseMap),
    ("lan-modern-random-map", LanTarget::ModernRandomMap),
    ("lan-modern-seed-browser", LanTarget::ModernSeedBrowser),
    ("lan-0xbd-no-map", LanTarget::NoMap),
    ("lan-0xbd-transfer-eligible", LanTarget::TransferEligible),
    ("lan-go-map-failure", LanTarget::GoMapFailure),
    ("lan-go-map-failure-return", LanTarget::GoMapFailureReturn),
    ("lan-guest-loading-first", LanTarget::GuestGo),
    ("lan-host-abort-return", LanTarget::HostAbortReturn),
    ("lan-host-diplomacy", LanTarget::HostDiplomacy),
    ("lan-ingame-peer-left", LanTarget::HostPeerLeft),
    ("lan-score", LanTarget::Score),
    ("lan-ingame-chat", LanTarget::IngameChat),
    ("lan-ingame-ally", LanTarget::IngameAlly),
    ("lan-ingame-taunt", LanTarget::IngameTaunt),
    ("lan-host-random-map", LanTarget::HostRandomMap),
    ("lan-host-observe", LanTarget::HostObserve),
    ("lan-host-observe-offered", LanTarget::HostObserveOffered),
    (
        "lan-loading-timeout-return",
        LanTarget::LoadingTimeoutReturn,
    ),
    ("lan-0xbc-host-observer", LanTarget::HostObserver),
    ("lan-observer-loading-first", LanTarget::HostObserverGo),
    ("lan-guest-abort-return", LanTarget::GuestAbortReturn),
    (
        "lan-remote-loading-progress",
        LanTarget::RemoteLoadingProgress,
    ),
];
impl LanTarget {
    pub(crate) fn online(self) -> bool {
        matches!(
            self,
            Self::OnlineHost
                | Self::OnlineGuest
                | Self::OnlineTimeoutHost
                | Self::OnlineQuitHost
                | Self::OnlineFailureGuest
                | Self::OnlineCoopHost
                | Self::OnlineCoopGuest
                | Self::OnlineWatch
        )
    }
    pub(crate) fn online_failure(self) -> bool {
        matches!(
            self,
            Self::OnlineTimeoutHost | Self::OnlineQuitHost | Self::OnlineFailureGuest
        )
    }
    pub(crate) fn online_guest(self) -> bool {
        matches!(
            self,
            Self::OnlineGuest | Self::OnlineFailureGuest | Self::OnlineCoopGuest
        )
    }
    pub(crate) fn desync_failure(self) -> bool {
        matches!(self, Self::LiveDesyncHost | Self::LiveDesyncGuest)
    }
    pub(crate) fn live(self) -> bool {
        matches!(
            self,
            Self::OnlineHost
                | Self::OnlineGuest
                | Self::OnlineTimeoutHost
                | Self::OnlineQuitHost
                | Self::OnlineFailureGuest
                | Self::OnlineCoopHost
                | Self::OnlineCoopGuest
                | Self::OnlineWatch
                | Self::LiveHost
                | Self::LiveGuest
                | Self::LiveCampaignHost
                | Self::LiveCampaignGuest
                | Self::LiveTimeoutHost
                | Self::LiveQuitHost
                | Self::LiveFailureGuest
                | Self::LiveDesyncHost
                | Self::LiveDesyncGuest
                | Self::LiveCoopHost
                | Self::LiveCoopSavedHost
                | Self::LiveCoopGuest
                | Self::LiveCoopFinalHost
                | Self::LiveCoopFinalGuest
                | Self::BattleHost
                | Self::BattleGuest
        )
    }
    /// Plays as players do, without a service.
    pub(crate) fn modern(self) -> bool {
        matches!(
            self,
            Self::ModernHostLeft
                | Self::ModernCreate
                | Self::ModernHost
                | Self::ModernChooseMap
                | Self::ModernRandomMap
                | Self::ModernSeedBrowser
        )
    }
    pub(crate) fn live_cooperative(self) -> bool {
        matches!(
            self,
            Self::OnlineCoopHost
                | Self::OnlineCoopGuest
                | Self::LiveCoopHost
                | Self::LiveCoopSavedHost
                | Self::LiveCoopGuest
                | Self::LiveCoopFinalHost
                | Self::LiveCoopFinalGuest
        )
    }
    fn host_observer(self) -> bool {
        matches!(
            self,
            Self::HostObserver | Self::HostObserverGo | Self::ParticipantLeft
        )
    }
    fn missing_map(self) -> bool {
        matches!(
            self,
            Self::NoMap | Self::TransferEligible | Self::GoMapFailure | Self::GoMapFailureReturn
        )
    }
    fn cooperative_host(self) -> bool {
        matches!(
            self,
            Self::CoopChooser
                | Self::CoopHost
                | Self::CoopJoin
                | Self::CoopHostGo
                | Self::CoopResult
                | Self::CoopNext
                | Self::CoopRetry
        )
    }
    fn cooperative_continuation(self) -> bool {
        matches!(self, Self::CoopResult | Self::CoopNext | Self::CoopRetry)
    }
    fn guest(self) -> bool {
        matches!(
            self,
            Self::GuestUnconfigured
                | Self::Guest
                | Self::Accepted
                | Self::StartPrompt
                | Self::StartPromptAccepted
                | Self::HostChange
                | Self::ColorChange
                | Self::Kick
                | Self::HostLeft
                | Self::ModernHostLeft
                | Self::NoMap
                | Self::TransferEligible
                | Self::GoMapFailure
                | Self::GoMapFailureReturn
                | Self::GuestGo
                | Self::GuestAbortReturn
                | Self::RemoteLoadingProgress
                | Self::JoinDenied
                | Self::JoinDeniedReturn
                | Self::JoinTimeoutReturn
                | Self::CoopGuest
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LanPhase {
    Main,
    Lobby,
    Join,
    JoinDenied,
    JoinTimeout,
    JoinRecovered,
    Host,
    SettingsControl(u8),
    SettingsPopup {
        step: u8,
        control: u16,
        index: usize,
        value: i32,
    },
    Guest,
    Configured,
    Prompt(Instant),
    Accepted,
    HostReady,
    Chooser,
    /// VERA's room's Create Random Map: settle, Generate, then Save Map.
    ModernRandomMap(u8),
    ChooserReturn,
    Returned,
    MainReturn,
    Notice,
    Loading,
    RemoteProgress,
    AbortInput,
    Leaving,
    /// After Observe: the match runs on until the local House is defeated.
    Observing,
    /// The re-armed menu's route to B6, which stops when B6 presents.
    ObservedAbort,
    /// A controlled peer EXIT was delivered: waiting for its execution.
    PeerLeaving {
        tick: u64,
    },
    /// The match was won: waiting for the score dialog.
    ScoreWait,
    /// The co-op AI Houses were flagged to die: waiting for BC6.
    CoopOutcome,
    /// BC6's continuation step `n` (one per frame).
    CoopRound(u8),
    /// The next co-op mission is loading: waiting for its first frame.
    CoopNextLoading,
    /// In-battle chat step `n` (one per frame).
    Chat(u8),
    /// Alliance step `n`; a step may wait several frames.
    Ally(u8),
    /// Taunt step `n` (one per frame).
    Taunt(u8),
    /// Normal Create Random Map -> Generate -> Use Map input.
    RandomMap,
    Settle(u32),
}

pub(super) struct LanCapture {
    live: Option<live::LiveLanCapture>,
    target: LanTarget,
    phase: LanPhase,
    route: Vec<Value>,
    inputs: Value,
    admitted: Option<Value>,
    abort_input: Option<abort_return::AbortReturnInput>,
    observed_exit_cascade: bool,
    observed_runtime: Option<Value>,
    join_requested_at: Option<Instant>,
    loading_wait_reported_at: Option<Instant>,
    /// Offline 0x102 mode/map before LAN Choose Map; the LAN chooser must not
    /// write the Skirmish dialog's retained selection.
    offline_selection: Option<(i32, usize)>,
    /// The random-map route has committed `RandMap.Sed` to BC.
    random_map_committed: bool,
    random_map_input: Option<RandomMapInput>,
    /// The Cooperative route has used its campaign row on BC.
    cooperative_committed: bool,
    /// The co-op continuation's first mission.
    cooperative_first_map: Option<String>,
}
impl LanCapture {
    pub(super) fn configure_live(
        &mut self,
        config: Option<super::super::LiveLanConfig>,
        online: Option<super::super::LiveOnlineConfig>,
    ) {
        if self.target.online() {
            self.live = online.map(|config| live::LiveLanCapture::new_online(self.target, config));
        } else if self.target.live() {
            self.live = config.map(|config| live::LiveLanCapture::new(self.target, config));
        }
    }
    pub(super) fn new(target: LanTarget) -> Self {
        Self {
            live: None,
            target,
            phase: LanPhase::Main,
            route: Vec::new(),
            admitted: None,
            abort_input: None,
            observed_exit_cascade: false,
            observed_runtime: None,
            join_requested_at: None,
            loading_wait_reported_at: None,
            offline_selection: None,
            random_map_committed: false,
            random_map_input: None,
            cooperative_committed: false,
            cooperative_first_map: None,
            inputs: if target.live() {
                Value::Null
            } else {
                super::native_corpus("tools/storage_oracle/lan_shell_controls.json")
                    .expect("native LAN corpus")
            },
        }
    }
    pub(super) fn timeout(&self) -> Duration {
        if self.target.online()
            || self.target.desync_failure()
            || matches!(self.target, LanTarget::LiveHost | LanTarget::LiveGuest)
        {
            return Duration::from_secs(2400);
        }
        if self.target.live() {
            // Only the extended diagnostic opening gets more wall time;
            // network and production deadlines remain their ordinary owners.
            return Duration::from_secs(
                if matches!(
                    self.target,
                    LanTarget::BattleHost
                        | LanTarget::BattleGuest
                        | LanTarget::LiveCampaignHost
                        | LanTarget::LiveCampaignGuest
                ) {
                    300
                } else {
                    180
                },
            );
        }
        // Original peer wait is3600 wall-clock buckets (57.6s). Only this
        // diagnostic budget grows; loading retains its production timer.
        Duration::from_secs(
            if matches!(
                self.target,
                LanTarget::LoadingTimeoutReturn
                    | LanTarget::HostObserve
                    | LanTarget::HostObserveOffered
                    | LanTarget::Score
                    | LanTarget::CoopResult
                    | LanTarget::CoopNext
                    | LanTarget::CoopRetry
            ) {
                120
            } else {
                60
            },
        )
    }
    fn event(&mut self, frame: u32, action: &str) {
        log::debug!("LAN capture {:?} frame {frame}: {action}", self.target);
        self.route.push(json!({"frame":frame,"action":action}));
    }
    fn settle(&mut self, host: &mut dyn ShellCaptureHost) {
        let route = {
            let owners = host.owners_mut();
            MoviesCapture::restore_neutral_pointer(&owners.renderer.gpu, owners.match_state.input);
            owners.frontend.chrome.shell_route()
        };
        if route == ShellRoute::LanLobby {
            entry::lan_cursor_moved(host);
        } else if route == ShellRoute::NetworkSetup {
            entry::setup_cursor_moved(host);
        }
        self.phase = LanPhase::Settle(SETTLE_FRAMES);
    }
    fn human(&self, host: bool) -> Result<SkirmishHumanSlot> {
        Ok(SkirmishHumanSlot {
            raw_slot_index: Some(if host { 0 } else { 1 }),
            name: self.inputs[if host { "host_name" } else { "peer_name" }]
                .as_str()
                .context("native name")?
                .into(),
            role: if host && self.target.host_observer() {
                LaunchHumanRole::Observer
            } else {
                LaunchHumanRole::default()
            },
            slot: SkirmishLocalSlot {
                country: LaunchCountry::America,
                country_random: false,
                color_index: self.inputs[if host { "host_color" } else { "peer_color" }]
                    .as_u64()
                    .context("native color")? as u8,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
            },
        })
    }
    fn drain_requests(
        &mut self,
        network_setup_protocol: &mut Option<NetworkSetupProtocol>,
    ) -> Vec<NetworkSetupRequest> {
        let requests = network_setup_protocol
            .as_mut()
            .map(|p| p.take_service_requests())
            .unwrap_or_default();
        self.route.push(
            json!({"setup_requests":requests.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>()}),
        );
        requests
    }
    fn host_options(
        &self,
        maps: &Maps,
        session: &MatchSession,
        process_assets: &ProcessAssets,
    ) -> Result<SkirmishLaunchSession> {
        let mut launch = session
            .network_setup()
            .context("admitted guest setup")?
            .clone();
        let values = &self.inputs["host_options"];
        let mode_id = values["mode_id"].as_i64().context("native mode")? as i32;
        let mode = if self.target == LanTarget::CoopGuest {
            cooperative_mode(maps.modes())?
        } else {
            maps.modes()
                .iter()
                .find(|m| m.id == mode_id)
                .context("retail native mode")?
        };
        launch.mode = SkirmishLaunchMode::from_game_mode(mode);
        let file = if self.target == LanTarget::CoopGuest {
            COOP_MAP
        } else if self.target.missing_map() {
            self.assert_map_absent(maps.catalog(), process_assets)?;
            TRANSFER_FILE
        } else {
            let file = values["map"].as_str().context("native map")?;
            ensure!(
                maps.catalog()
                    .shell_maps()
                    .iter()
                    .any(|m| m.file_name.eq_ignore_ascii_case(file)),
                "native map missing from production catalog"
            );
            file
        };
        launch.selected_map_file = Some(file.into());
        // Packet7/5E00B0 constructs the guest's local node first; roster
        // packets append the host later. Preserve that admitted source order
        // while mapping full-options values by identity (5E3D10).
        self.assert_guest_order(session, true)?;
        for human in &mut launch.humans {
            let values = self.human(human.name == self.human(true)?.name)?;
            human.slot = values.slot;
        }
        launch.opponents.clear();
        launch.ai_player_count = 0;
        launch.options.starting_credits =
            values["credits"].as_i64().context("native credits")? as i32;
        launch.options.game_speed = values["speed"].as_i64().context("native speed")? as i32;
        launch.options.unit_count = values["units"].as_i64().context("native units")? as i32;
        launch.options.short_game = values["short_game"].as_bool().context("native shortgame")?;
        launch.options.super_weapons = values["super_weapons"].as_bool().context("native SW")?;
        launch.options.build_off_ally = values["build_off_ally"]
            .as_bool()
            .context("native allies")?;
        launch.options.mcv_redeploy = values["mcv_redeploy"].as_bool().context("native MCV")?;
        launch.options.crates = values["crates"].as_bool().context("native crates")?;
        Ok(launch)
    }
    fn publish_setup(
        &self,
        host: &mut dyn ShellCaptureHost,
        launch: SkirmishLaunchSession,
    ) -> Result<()> {
        let mut vacancies =
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT];
        vacancies[7] = NetworkVacancy::Closed;
        let map_metadata = if self.target == LanTarget::CoopGuest {
            let owners = host.owners();
            setup::local_map_metadata(
                owners.config.game_config(),
                owners.maps.catalog(),
                owners.process_assets,
                COOP_MAP,
            )?
        } else {
            self.map_metadata()?
        };
        entry::setup_service_event(
            host,
            NetworkSetupEvent::HostSetup(crate::app::shell_network_setup::HostOptions {
                launch,
                vacancies,
                map_metadata,
                // Packet7+57 -> observer reservation8316A4/5E08C8. A
                // Cooperative host has none: its +0x20 (0x005C1A10) clears
                // it and sends "O8".
                observer_row: if self.target == LanTarget::CoopGuest {
                    None
                } else {
                    Some(
                        self.inputs["host_options"]["observer_row"]
                            .as_u64()
                            .context("native observer row")? as u8,
                    )
                },
                cooperative_difficulty: 0,
                seed: Some(self.seed()?),
            }),
        )?;
        self.assert_guest_order(host.owners().match_state.session, true)
    }
    fn assert_guest_order(&self, session: &MatchSession, host_admitted: bool) -> Result<()> {
        let launch = session.network_setup().context("BD")?;
        ensure!(
            launch.local_player_index == 0,
            "native guest local node must remain source index0"
        );
        ensure!(
            launch.humans.len() == if host_admitted { 2 } else { 1 },
            "unexpected admitted guest roster"
        );
        let local = self.human(false)?;
        ensure!(
            launch.humans[0].name == local.name
                && launch.humans[0].raw_slot_index == local.raw_slot_index,
            "packet7 must create only the local node, independently of visible row1"
        );
        if host_admitted {
            let host = self.human(true)?;
            ensure!(
                launch.humans[1].name == host.name
                    && launch.humans[1].raw_slot_index == host.raw_slot_index,
                "later host node must append at source index1 with visible row0"
            );
        }
        Ok(())
    }
    fn apply_timing(&mut self, host: &mut dyn ShellCaptureHost, is_host: bool) -> Result<()> {
        let corpus: Value = super::native_corpus("tools/storage_oracle/lan_lobby.json")?;
        let row = corpus["timing"]
            .as_array()
            .context("native timing corpus")?
            .iter()
            .find(|row| row["name"] == "p2_zero")
            .context("native zero-response timing control")?;
        let response = row["responses"][0].as_u64().context("native response")? as u32;
        let protocol = row["protocol"].as_i64().context("native protocol")? as i32;
        entry::setup_service_event(
            host,
            NetworkSetupEvent::Timing {
                protocol,
                response_times: [response, response],
            },
        )?;
        let max_ahead = host.owners().match_state.session.network_max_ahead_frames();
        ensure!(
            max_ahead == Some(row["max_ahead"].as_i64().context("native timing output")? as i32),
            "native timing control diverged"
        );
        self.route.push(json!({"timing_input": {"native_case":"p2_zero", "host":is_host, "protocol":protocol, "responses":[response,response]}, "final_max_ahead":max_ahead}));
        Ok(())
    }

    fn map_metadata(&self) -> Result<NetworkMapMetadata> {
        let values = &self.inputs["host_options"];
        Ok(NetworkMapMetadata {
            display_name: values["display_name"]
                .as_str()
                .context("native decoded map label")?
                .into(),
            player_capacity: values["capacity"]
                .as_i64()
                .context("native raw map capacity")? as i32,
            official: !self.target.missing_map() || self.target == LanTarget::NoMap,
            byte_length: values["map_bytes"]
                .as_i64()
                .context("native advertised bytes")? as i32,
            digest: values["digest"]
                .as_str()
                .context("native advertised digest")?
                .into(),
            source_sha256: String::new(),
            effective_digest: String::new(),
        })
    }
    fn assert_map_absent(
        &self,
        scenario_catalog: &ScenarioCatalog,
        process_assets: &ProcessAssets,
    ) -> Result<PathBuf> {
        let assets = process_assets
            .manager()
            .context("retained assets for missing-map control")?;
        let root = fs::canonicalize(assets.ra2_dir())?;
        ensure!(
            !fs::read_dir(&root)?.any(|entry| entry.is_ok_and(|entry| entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(TRANSFER_FILE))),
            "missing-map control refuses existing {TRANSFER_FILE}"
        );
        ensure!(
            assets.resolve_ref(TRANSFER_FILE).is_none(),
            "missing-map control already resolves through VFS"
        );
        ensure!(
            !scenario_catalog
                .shell_maps()
                .iter()
                .any(|map| map.file_name.eq_ignore_ascii_case(TRANSFER_FILE)),
            "missing-map control already exists in catalog"
        );
        Ok(root)
    }
    /// Click Cooperative in the chooser's game types: `+0x4C` lists the
    /// campaigns. The other routes then use the Soviet row.
    fn cooperative_chooser(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        let labels = click_cooperative_mode(host)?;
        self.route
            .push(json!({"frame":frame,"action":"Cooperative clicked in 0x6B","rows":labels}));
        if self.target == LanTarget::CoopChooser {
            self.settle(host);
            return Ok(());
        }
        use_soviet_campaign_row(host, &labels)?;
        self.event(frame, "Soviet campaign row used");
        self.phase = LanPhase::ChooserReturn;
        Ok(())
    }

    /// BC after Use Map on the Soviet row: Cooperative on its first map,
    /// the stage's description, Random countries and the published C0.
    fn assert_cooperative_campaign_used(
        &mut self,
        renderer: &RendererState,
        frontend: &mut ShellFrontendMut<'_>,
        dialogs: &crate::ui::shell::controller::DialogController,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        maps: &Maps,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        frame: u32,
    ) -> Result<()> {
        let mode_id = cooperative_mode(maps.modes())?.id;
        let launch = match_state.session.network_setup().context("BC")?;
        ensure!(launch.mode.id == mode_id, "Use Map left Cooperative");
        let file = launch.selected_map_file.clone().context("campaign map")?;
        ensure!(
            file.eq_ignore_ascii_case(COOP_MAP),
            "the Soviet row chose {file}"
        );
        ensure!(
            launch.local_slot().country_random,
            "the Soviet first stage has three countries: Random"
        );
        let requests = self.drain_requests(frontend.network_setup_protocol);
        let text = requests
            .iter()
            .find_map(|request| match request {
                NetworkSetupRequest::PublishCooperativeCampaign(text) => Some(text.clone()),
                _ => None,
            })
            .context("Use Map published no C0")?;
        ensure!(
            text.starts_with("C0,1,0,"),
            "C0 names another campaign: {text}"
        );
        let view = setup::view(
            renderer,
            &frontend.setup_view_ctx(match_state.session, match_state.session_mode()),
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
        .context("BC")?;
        ensure!(
            view.cooperative && view.cooperative_description.is_some(),
            "BC lacks the campaign description"
        );
        self.route
            .push(json!({"frame":frame,"action":"Cooperative campaign on BC",
            "map":file,"c0":text,"description":view.cooperative_description}));
        Ok(())
    }

    /// The guest's join in Cooperative: its America is not a Soviet stage
    /// country, so it takes the stage default (Random), and `+0x94`
    /// publishes the campaign with both names.
    fn assert_cooperative_join(
        &mut self,
        network_setup_protocol: &mut Option<NetworkSetupProtocol>,
        session: &MatchSession,
        frame: u32,
    ) -> Result<()> {
        let peer = self.human(false)?.name;
        let launch = session.network_setup().context("BC")?;
        let guest = launch
            .humans
            .iter()
            .find(|human| human.name == peer)
            .context("joined guest")?;
        ensure!(
            guest.slot.country_random,
            "the stage admitted the guest's America"
        );
        let requests = self.drain_requests(network_setup_protocol);
        let text = requests
            .iter()
            .find_map(|request| match request {
                NetworkSetupRequest::PublishCooperativeCampaign(text) => Some(text.clone()),
                _ => None,
            })
            .context("the join published no C0")?;
        let names = format!(
            ",{},{}",
            encode_name(self.human(true)?.name.as_bytes()),
            encode_name(peer.as_bytes())
        );
        ensure!(
            text.starts_with("C0,1,0,") && text.ends_with(&names),
            "the join's C0 lacks the campaign or names: {text}"
        );
        self.route
            .push(json!({"frame":frame,"action":"guest joined Cooperative BC","c0":text}));
        Ok(())
    }

    /// The host's C0 for the Soviet campaign at its first stage (variant 0
    /// each), names in the host's order.
    fn guest_receives_campaign(&mut self, host: &mut dyn ShellCaptureHost, frame: u32) -> Result<()> {
        let text = format!(
            "C0,1,0,0,0,0,0,0,0,0,0,0,0,0,0,-1,{},{}",
            encode_name(self.human(true)?.name.as_bytes()),
            encode_name(self.human(false)?.name.as_bytes())
        );
        entry::setup_service_event(host, NetworkSetupEvent::CooperativeCampaign(text.clone()))?;
        let owners = host.owners();
        let rules = active_rules(
            RulesSource::of(
                owners.frontend.chrome.shell_route(),
                owners.frontend.chrome.screen(),
            ),
            owners.shell_rules,
            owners.match_state.sim_runtime.rules(),
        );
        let view = setup::view(
            owners.renderer,
            &owners.frontend.setup_view_ctx(
                owners.match_state.session,
                owners.match_state.session_mode(),
            ),
            owners.dialogs,
            owners.shell_layout,
            owners.maps,
            rules,
            owners.process_assets,
            owners.strings,
        )
        .context("BD")?;
        let expected = owners.strings.label("NAME:COOPDESC21", "NAME:COOPDESC21");
        ensure!(
            view.cooperative && view.cooperative_description.as_deref() == Some(expected.as_str()),
            "BD lacks the received campaign's description"
        );
        ensure!(
            owners
                .match_state
                .session
                .network_setup()
                .context("BD")?
                .local_slot()
                .country_random,
            "the received stage has three countries: Random"
        );
        self.route
            .push(json!({"frame":frame,"action":"host C0 received on BD","c0":text}));
        Ok(())
    }

    /// Create Random Map once it has settled, or Save Map over the map it
    /// then generates. Nothing presses Save Map's own Save.
    fn modern_random_map(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        step: u8,
    ) -> Result<()> {
        if step == 2 {
            ensure!(
                host.owners()
                    .frontend
                    .skirmish_shell_state
                    .saved_seed_browser()
                    .is_some(),
                "Save Map opened no browser"
            );
            self.settle(host);
            return Ok(());
        }
        enum Action {
            Wait,
            Settle,
            Click((i32, i32), &'static str, u8),
        }
        let action = {
            let owners = host.owners();
            let shell = owners.frontend.skirmish_shell_state;
            let setup = shell.random_map_setup_modal();
            if owners.frontend.shell_exit.is_some()
                || !MoviesCapture::slide_settled(&owners.frontend, ShellSlideKind::RandomMap)
                || !setup.is_some_and(|setup| setup.statics.is_terminal())
            {
                Action::Wait
            } else if self.target == LanTarget::ModernRandomMap {
                Action::Settle
            } else {
                let generated = setup.is_some_and(|setup| setup.generated && !setup.generating);
                let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
                    owners.renderer,
                    owners.frontend.chrome.screen(),
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.skirmish_shell_state,
                );
                if step == 0 {
                    Action::Click(centre(layout.rect(0x620)), "0x105 Generate Map", 1)
                } else if generated {
                    Action::Click(centre(layout.rect(0x6C3)), "0x105 Save Map", 2)
                } else {
                    Action::Wait
                }
            }
        };
        match action {
            Action::Wait => {}
            Action::Settle => self.settle(host),
            Action::Click(point, label, next) => {
                random_map_click(host, point, false);
                self.event(frame, label);
                self.phase = LanPhase::ModernRandomMap(next);
            }
        }
        Ok(())
    }

    pub(super) fn isolated_root(process_assets: &ProcessAssets) -> Result<PathBuf> {
        let assets = process_assets
            .manager()
            .context("retained assets for an isolated root")?;
        Self::marked_root(assets.ra2_dir())
    }

    pub(super) fn isolated_settings_root(game_config: Option<&GameConfig>) -> Result<PathBuf> {
        let config = game_config.context("capture game config")?;
        Self::marked_root(config.paths.settings_dir())
    }

    fn marked_root(directory: &std::path::Path) -> Result<PathBuf> {
        let root = fs::canonicalize(directory)?;
        let marker = fs::symlink_metadata(root.join(TRANSFER_ROOT_MARKER))
            .context("capture writes require an explicitly marked isolated directory")?;
        ensure!(
            marker.is_file()
                && !marker.file_type().is_symlink()
                && fs::read(root.join(TRANSFER_ROOT_MARKER))?
                    == b"VERA20k isolated shell capture fixture\n",
            "isolated capture marker has wrong identity"
        );
        Ok(root)
    }

    fn timing(&self) -> Result<i32> {
        Ok(self.inputs["max_ahead_frames"]
            .as_i64()
            .context("native GO timing")? as i32)
    }
    fn seed(&self) -> Result<u32> {
        Ok(self.inputs["host_options"]["seed"]
            .as_u64()
            .context("native seed")? as u32)
    }

    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.target.live() {
            return self
                .live
                .as_mut()
                .context("live LAN configuration")?
                .after_present(host, rendered, frame);
        }
        {
            let owners = host.owners();
            if frame.is_multiple_of(120) {
                let rules = active_rules(
                    RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                log::debug!(
                    "LAN capture {:?} frame {frame}: phase={:?} rendered={rendered:?} route={:?} slide={:?} wave={} title_terminal={} main={:?}",
                    self.target,
                    self.phase,
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.slide_active_shell(),
                    owners.frontend.chrome.first_paint_slide().is_some(),
                    owners.frontend.chrome.page_title().is_terminal(),
                    MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        rules,
                        owners.settings,
                    ),
                );
            }
            ensure!(
                owners.frontend.main_menu.shell_error().is_none(),
                "LAN capture encountered shell fallback"
            );
        }
        if self.abort_return()
            && self.target != LanTarget::LoadingTimeoutReturn
            && self.phase == LanPhase::Loading
        {
            let peer_completion = {
                let owners = host.owners_mut();
                if *owners.frontend.chrome.screen() == GameScreen::Loading {
                    let reports = owners
                        .match_state
                        .session
                        .take_network_loading_progress_reports();
                    // The local terminal report is display100, including random maps
                    // whose raw milestones were halved before publication. A peer
                    // loading the same map reports the same terminal value.
                    if let Some(&terminal) = reports.iter().find(|percent| **percent >= 100) {
                        let local = owners
                            .match_state
                            .session
                            .network_setup()
                            .context("frozen loading roster")?
                            .local_player_index;
                        let peers = owners
                            .match_state
                            .session
                            .network_connected_source_indices()
                            .iter()
                            .copied()
                            .filter(|index| *index != local)
                            .collect::<Vec<_>>();
                        Some((peers, terminal, reports))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some((peers, terminal, reports)) = peer_completion {
                for index in &peers {
                    ensure!(
                        entry::accept_loading_progress(host, *index, terminal),
                        "controlled peer completion was refused"
                    );
                }
                self.route.push(json!({"frame":frame,
                    "action":"controlled remote loading completion after actual local report",
                    "sources":peers,"percent":terminal,"reports":reports}));
            }
        }
        if self.target == LanTarget::LoadingTimeoutReturn && self.phase == LanPhase::Loading {
            let owners = host.owners_mut();
            if *owners.frontend.chrome.screen() == GameScreen::Loading {
                let reports = owners
                    .match_state
                    .session
                    .take_network_loading_progress_reports();
                if self.loading_wait_reported_at.is_none() && reports.contains(&100) {
                    self.loading_wait_reported_at = Some(Instant::now());
                    self.event(
                        frame,
                        "actual local100 reported; remote completion deliberately withheld",
                    );
                }
                ensure!(
                    owners
                        .match_state
                        .session
                        .network_connected_source_indices()
                        .len()
                        == 2,
                    "timeout disconnect preceded installed runtime"
                );
            }
        }
        match self.phase {
            LanPhase::Main
                if rendered == PresentedShell::MainMenu && {
                    let owners = host.owners();
                    steady_main_menu_capture_ready(
                        MainMenuCaptureSnapshot::from_state(
                            owners.platform,
                            owners.renderer,
                            owners.shell_art,
                            &owners.frontend,
                            &owners.match_state,
                            active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            ),
                            owners.settings,
                        )
                        .scaled_as_reference(),
                    )?
                } =>
            {
                entry::leave_shell_dialog(
                    host,
                    ShellSlideKind::MainMenu,
                    LeaveShellThen::MainMenuAction(
                        crate::ui::main_menu_shell::MainMenuShellAction::Network,
                    ),
                );
                ensure!(
                    host.owners().frontend.shell_exit.is_some(),
                    "Network must tear down MainMenu"
                );
                self.event(frame, "MainMenu Network");
                self.phase = LanPhase::Lobby;
            }
            LanPhase::Lobby
                if rendered == PresentedShell::LanLobby && lobby_settled(&host.owners().frontend) =>
            {
                let name = self.human(!self.target.guest())?.name;
                let name_rect = {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.session_mode() == SessionMode::Lan
                            && owners.match_state.session.network_setup().is_none(),
                        "BB acquired a competing setup"
                    );
                    lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                        .rect(crate::ui::lan_shell::NAME)
                        .unwrap_or_default()
                };
                lobby_click(host, name_rect);
                entry::lan_key_press(host, Some(KeyCode::Home), None);
                for _ in 0..32 {
                    entry::lan_key_press(host, Some(KeyCode::Delete), None);
                }
                entry::lan_key_press(host, None, Some(&name));
                self.event(frame, "BB native-control name input");
                // Set the real BB checkbox through its native icon hit owner.
                // This also makes repeated captures independent of saved preference.
                let want_observer = self.target.host_observer();
                let obs_rect = {
                    let owners = host.owners();
                    let current = owners.frontend.multiplayer_shell_runtime.lan_observer();
                    (current != want_observer
                        || (want_observer
                            && !owners
                                .frontend
                                .multiplayer_shell_runtime
                                .lan_create_observer()))
                    .then(|| {
                        lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                            .rect(crate::ui::lan_shell::OBSERVER_TOGGLE)
                            .unwrap_or_default()
                    })
                };
                if let Some(rect) = obs_rect {
                    lobby_click(host, rect);
                    let second_rect = {
                        let owners = host.owners();
                        (want_observer
                            && !owners
                                .frontend
                                .multiplayer_shell_runtime
                                .lan_create_observer())
                        .then(|| {
                            lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                                .rect(crate::ui::lan_shell::OBSERVER_TOGGLE)
                                .unwrap_or_default()
                        })
                    };
                    if let Some(rect) = second_rect {
                        lobby_click(host, rect);
                    }
                }

                match self.target {
                    LanTarget::Lobby => self.settle(host),
                    LanTarget::Back => {
                        lobby_button(host, crate::ui::lan_shell::BACK)?;
                        // The real click completes before restoring the sealed
                        // cursor required by the returning MainMenu snapshot.
                        {
                            let owners = host.owners_mut();
                            MoviesCapture::restore_neutral_pointer(
                                &owners.renderer.gpu,
                                owners.match_state.input,
                            );
                        }
                        self.phase = LanPhase::MainReturn;
                    }
                    LanTarget::Chat => {
                        let chat_rect = {
                            let owners = host.owners();
                            lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
                                .rect(crate::ui::lan_shell::CHAT)
                                .unwrap_or_default()
                        };
                        lobby_click(host, chat_rect);
                        entry::lan_key_press(host, None, Some("Hello"));
                        entry::lan_key_press(host, Some(KeyCode::Enter), None);
                        {
                            let mut owners = host.owners_mut();
                            let requests = owners
                                .frontend
                                .lan
                                .as_mut()
                                .context("BB")?
                                .take_service_requests();
                            ensure!(requests.iter().any(|r|matches!(r,LanServiceRequest::Chat{text,..} if text==&"Hello\r\n".encode_utf16().collect::<Vec<_>>())),"native chat Enter payload missing");
                            let incoming = "[ControlledPeer] Hello back"
                                .encode_utf16()
                                .collect::<Vec<_>>();
                            {
                                let session_mode = owners.match_state.session_mode();
                                let mut targets = owners.frontend.chat_targets();
                                lobby::append_chat(
                                    owners.renderer,
                                    &mut targets,
                                    owners.dialogs,
                                    owners.shell_layout,
                                    owners.match_state.session,
                                    session_mode,
                                    LanChatLine {
                                        text: incoming.clone(),
                                        color: 0x0000_F0F0,
                                    },
                                );
                            }
                            ensure!(
                                owners
                                    .frontend
                                    .lan
                                    .as_ref()
                                    .context("BB")?
                                    .lobby()
                                    .chat
                                    .lines
                                    .iter()
                                    .any(|line| line.text == incoming),
                                "incoming chat did not reach shared transcript"
                            );
                        }
                        self.settle(host);
                    }
                    target if target.guest() || target == LanTarget::Discovery => {
                        let host_name = self.human(true)?.name;
                        let row_rect = {
                            let owners = host.owners_mut();
                            let mut sounds = UiSounds::default();
                            {
                                let session_mode = owners.match_state.session_mode();
                                let route = owners.frontend.chrome.shell_route();
                                let screen = owners.frontend.chrome.screen().clone();
                                let mut targets = crate::app::shell_lan::ChatTargets {
                                    route,
                                    lan: Some(owners.frontend.lan),
                                    multiplayer_setup: owners.frontend.multiplayer_setup,
                                    wol: owners.frontend.wol,
                                };
                                lobby::service_event(
                                    owners.renderer,
                                    &screen,
                                    &mut targets,
                                    owners.frontend.multiplayer_shell_runtime,
                                    owners.frontend.mods,
                                    owners.dialogs,
                                    owners.shell_layout,
                                    owners.match_state.session,
                                    session_mode,
                                    owners.process_assets,
                                    owners.strings,
                                    &mut sounds,
                                    LanServiceEvent::Games(vec![LanGameRow {
                                        id: 1,
                                        name: host_name.clone(),
                                        open: true,
                                    }]),
                                );
                            }
                            play_ui_sounds(
                                active_rules(
                                    RulesSource::of(
                                        owners.frontend.chrome.shell_route(),
                                        owners.frontend.chrome.screen(),
                                    ),
                                    owners.shell_rules,
                                    owners.match_state.sim_runtime.rules(),
                                ),
                                owners.process_assets.audio_catalog(),
                                &mut owners.audio.sfx_player,
                                sounds,
                            );
                            // The second row: 26 pixels down at 800x600.
                            let layout =
                                lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide());
                            let rect = layout.rect(crate::ui::lan_shell::GAMES).unwrap_or_default();
                            let down = (26.0 * layout.page.scale.factor()).round() as i32;
                            RectPx::new(rect.x + 8, rect.y + down, 4, 4)
                        };
                        lobby_click(host, row_rect);
                        {
                            let owners = host.owners_mut();
                            let mut sounds = UiSounds::default();
                            {
                                let session_mode = owners.match_state.session_mode();
                                let route = owners.frontend.chrome.shell_route();
                                let screen = owners.frontend.chrome.screen().clone();
                                let mut targets = crate::app::shell_lan::ChatTargets {
                                    route,
                                    lan: Some(owners.frontend.lan),
                                    multiplayer_setup: owners.frontend.multiplayer_setup,
                                    wol: owners.frontend.wol,
                                };
                                lobby::service_event(
                                    owners.renderer,
                                    &screen,
                                    &mut targets,
                                    owners.frontend.multiplayer_shell_runtime,
                                    owners.frontend.mods,
                                    owners.dialogs,
                                    owners.shell_layout,
                                    owners.match_state.session,
                                    session_mode,
                                    owners.process_assets,
                                    owners.strings,
                                    &mut sounds,
                                    LanServiceEvent::Players {
                                        game_id: Some(1),
                                        players: vec![LanPlayerRow {
                                            name: host_name,
                                            color: None,
                                            side_icon: None,
                                            host: true,
                                            accepted: true,
                                        }],
                                    },
                                );
                            }
                            play_ui_sounds(
                                active_rules(
                                    RulesSource::of(
                                        owners.frontend.chrome.shell_route(),
                                        owners.frontend.chrome.screen(),
                                    ),
                                    owners.shell_rules,
                                    owners.match_state.sim_runtime.rules(),
                                ),
                                owners.process_assets.audio_catalog(),
                                &mut owners.audio.sfx_player,
                                sounds,
                            );
                            ensure!(
                                owners
                                    .frontend
                                    .lan
                                    .as_ref()
                                    .and_then(|r| r.lobby().selected_game())
                                    .is_some_and(|g| g.id == 1),
                                "real game row selection failed"
                            );
                        }
                        if target == LanTarget::Discovery {
                            self.settle(host);
                        } else {
                            self.join_requested_at = Some(Instant::now());
                            lobby_button(host, crate::ui::lan_shell::JOIN)?;
                            self.phase = LanPhase::Join;
                        }
                    }
                    LanTarget::ModernCreate => {
                        lobby_button(host, crate::ui::lan_shell::CREATE)?;
                        ensure!(
                            host.owners().frontend.lan.is_some_and(|lan| lan.creating()),
                            "New did not open Create Game"
                        );
                        self.settle(host);
                    }
                    target if target.modern() => {
                        create_lan_game(host)?;
                        self.phase = LanPhase::Host;
                    }
                    _ => {
                        lobby_button(host, crate::ui::lan_shell::CREATE)?;
                        self.phase = LanPhase::Host;
                    }
                }
            }
            LanPhase::Join => {
                {
                    let owners = host.owners_mut();
                    let runtime = owners.frontend.lan.as_mut().context("pending join BB")?;
                    ensure!(
                        runtime.pending_game() == Some(1),
                        "Join was not admitted through native validation"
                    );
                    ensure!(
                        runtime
                            .take_service_requests()
                            .iter()
                            .any(|r| matches!(r, LanServiceRequest::Join { game_id: 1, .. })),
                        "no real join request"
                    );
                }
                if self.target == LanTarget::JoinTimeoutReturn {
                    // The ordinary poll/deadline owner runs its actual600*16ms
                    // timer. This driver neither polls it nor advances its clock.
                    self.phase = LanPhase::JoinTimeout;
                    return Ok(());
                }
                if matches!(
                    self.target,
                    LanTarget::JoinDenied | LanTarget::JoinDeniedReturn
                ) {
                    {
                        let owners = host.owners_mut();
                        let mut sounds = UiSounds::default();
                        {
                            let session_mode = owners.match_state.session_mode();
                            let route = owners.frontend.chrome.shell_route();
                            let screen = owners.frontend.chrome.screen().clone();
                            let mut targets = crate::app::shell_lan::ChatTargets {
                                route,
                                lan: Some(owners.frontend.lan),
                                multiplayer_setup: owners.frontend.multiplayer_setup,
                                wol: owners.frontend.wol,
                            };
                            lobby::service_event(
                                owners.renderer,
                                &screen,
                                &mut targets,
                                owners.frontend.multiplayer_shell_runtime,
                                owners.frontend.mods,
                                owners.dialogs,
                                owners.shell_layout,
                                owners.match_state.session,
                                session_mode,
                                owners.process_assets,
                                owners.strings,
                                &mut sounds,
                                LanServiceEvent::JoinDenied {
                                    game_id: 1,
                                    reason: 1,
                                },
                            );
                        }
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            ),
                            owners.process_assets.audio_catalog(),
                            &mut owners.audio.sfx_player,
                            sounds,
                        );
                    }
                    self.event(frame, "controlled type8 reason1 after real Join");
                    self.phase = LanPhase::JoinDenied;
                    return Ok(());
                }
                let step = {
                    let owners = host.owners_mut();
                    lobby::join_accepted(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.lan,
                        LanJoinAcceptance {
                            game_id: 1,
                            local: self.human(false)?,
                            host: self.human(true)?,
                            observer_row: Some(
                                self.inputs["host_options"]["observer_row"]
                                    .as_u64()
                                    .context("native packet7 observer row")?
                                    as u8,
                            ),
                        },
                    )
                };
                if let Some(step) = step {
                    entry::lan_apply_step(host, step);
                }
                self.event(frame, "controlled type7 acceptance after real Join");
                self.phase = LanPhase::Guest;
            }
            LanPhase::JoinDenied if rendered == PresentedShell::LanLobby => {
                {
                    let owners = host.owners();
                    let runtime = owners.frontend.lan.context("denied BB")?;
                    ensure!(
                        runtime.pending_game().is_none()
                            && runtime.modal() == Some("TXT_GAME_FULL")
                            && runtime.lobby().enabled
                            && runtime.lobby().selection_enabled,
                        "native join denial did not release pending request and open CE"
                    );
                }
                if self.target == LanTarget::JoinDenied {
                    self.settle(host);
                } else {
                    entry::lan_key_press(host, Some(KeyCode::Enter), None);
                    self.phase = LanPhase::JoinRecovered;
                }
            }
            LanPhase::JoinTimeout if rendered == PresentedShell::LanLobby => {
                let owners = host.owners();
                let runtime = owners.frontend.lan.context("timed join BB")?;
                if runtime.pending_game().is_none() {
                    let elapsed = self
                        .join_requested_at
                        .context("join issue observation")?
                        .elapsed();
                    ensure!(
                        elapsed >= Duration::from_millis(600 * 16),
                        "join timer returned before its native interval"
                    );
                    ensure!(runtime.modal().is_none(), "join timeout invented a modal");
                    self.route.push(json!({"frame":frame,"action":"actual join timeout elapsed","elapsed_ms":elapsed.as_millis()}));
                    self.phase = LanPhase::JoinRecovered;
                }
            }
            LanPhase::JoinRecovered
                if rendered == PresentedShell::LanLobby && lobby_settled(&host.owners().frontend) =>
            {
                {
                    let owners = host.owners_mut();
                    let runtime = owners.frontend.lan.as_mut().context("recovered BB")?;
                    ensure!(
                        runtime.pending_game().is_none()
                            && runtime.modal().is_none()
                            && runtime.lobby().enabled
                            && runtime.lobby().selection_enabled
                            && !runtime.lobby().chat.lines.is_empty()
                            && runtime
                                .lobby()
                                .selected_game()
                                .is_some_and(|game| game.id == 1),
                        "join return failed to restore the same active lobby"
                    );
                    let requests = runtime.take_service_requests();
                    ensure!(
                        requests.contains(&LanServiceRequest::Refresh),
                        "join return omitted refresh request"
                    );
                    if self.target == LanTarget::JoinTimeoutReturn {
                        ensure!(
                            requests.contains(&LanServiceRequest::CancelJoin { game_id: 1 }),
                            "timeout omitted CancelJoin"
                        );
                    }
                    ensure!(
                        owners.match_state.session.network_setup().is_none()
                            && owners.frontend.multiplayer_setup.is_none(),
                        "failed join created an admitted setup"
                    );
                    self.route.push(json!({"frame":frame,"action":"join returned to enabled BB", "requests":requests.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>()}));
                }
                self.settle(host);
            }
            LanPhase::Host
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                } =>
            {
                self.event(frame, "BC steady");
                if self.target.host_observer() {
                    let owners = host.owners();
                    let launch = owners
                        .match_state
                        .session
                        .network_setup()
                        .context("observer BC")?;
                    ensure!(
                        launch.local_player_index == 0
                            && launch.humans[0].raw_slot_index == Some(0)
                            && launch.humans[0].is_observer()
                            && owners.match_state.session.network_observer_row() == Some(0),
                        "real BB observer preference did not admit host observer source0/raw0/O0"
                    );
                }

                match self.target {
                    LanTarget::Host | LanTarget::HostObserver | LanTarget::ModernHost => {
                        self.settle(host)
                    }
                    LanTarget::HostBack => {
                        setup_button(host, crate::ui::multiplayer_setup::BACK)?;
                        self.phase = LanPhase::Returned;
                    }
                    LanTarget::HostRandomMap if !self.random_map_committed => {
                        setup_button(host, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.random_map_input = Some(RandomMapInput::new(None));
                        self.phase = LanPhase::RandomMap;
                    }
                    target if target.cooperative_host() && !self.cooperative_committed => {
                        self.offline_selection = Some(offline_selection(
                            host.owners().frontend.skirmish_shell_state,
                        ));
                        setup_button(host, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.phase = LanPhase::Chooser;
                    }
                    LanTarget::CoopHost => self.settle(host),
                    LanTarget::ChooseMap
                    | LanTarget::ChooseMapCancel
                    | LanTarget::ModernChooseMap
                    | LanTarget::ModernRandomMap
                    | LanTarget::ModernSeedBrowser => {
                        self.offline_selection = Some(offline_selection(
                            host.owners().frontend.skirmish_shell_state,
                        ));
                        setup_button(host, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.phase = LanPhase::Chooser;
                    }
                    LanTarget::HostSettings => {
                        let (before, icon) = {
                            let owners = host.owners_mut();
                            self.drain_requests(owners.frontend.network_setup_protocol);
                            let before = owners
                                .match_state
                                .session
                                .network_setup()
                                .context("BC")?
                                .options
                                .short_game;
                            let rules = active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            );
                            let layout = setup_input::layout(
                                owners.renderer,
                                &owners.frontend.setup_view_ctx(
                                    owners.match_state.session,
                                    owners.match_state.session_mode(),
                                ),
                                owners.dialogs,
                                owners.shell_layout,
                                owners.maps,
                                rules,
                                owners.process_assets,
                                owners.strings,
                            );
                            let icon = crate::ui::skirmish_shell::checkbox_icon_rect(
                                layout.checkboxes[0],
                                layout.page.scale,
                            );
                            (before, icon)
                        };
                        setup_click(host, icon);
                        {
                            let owners = host.owners_mut();
                            ensure!(
                                owners
                                    .match_state
                                    .session
                                    .network_setup()
                                    .context("BC")?
                                    .options
                                    .short_game
                                    != before,
                                "real checkbox did not change owner"
                            );
                            ensure!(
                                self.drain_requests(owners.frontend.network_setup_protocol)
                                    .contains(&NetworkSetupRequest::PublishOptions),
                                "checkbox omitted host options publication"
                            );
                        }
                        self.event(frame, "BC Short Game checkbox icon clicked");
                        self.phase = LanPhase::SettingsControl(0);
                    }
                    LanTarget::SoloStart => {
                        setup_button(host, crate::ui::multiplayer_setup::START)?;
                        {
                            let owners = host.owners();
                            let setup_ui = owners.frontend.multiplayer_setup.as_ref().context("BC")?;
                            ensure!(setup_ui.notice.is_none(), "solo start is chat, not modal");
                            ensure!(
                                !setup_ui.chat.lines.is_empty(),
                                "solo start lacks native chat warning"
                            );
                        }
                        self.settle(host);
                    }
                    _ => {
                        if self.observe() {
                            // Observe needs a third live House; the default
                            // map seats two. Commit a larger one through the
                            // production Use Map owner.
                            let file = {
                                let owners = host.owners_mut();
                                let mode_id = owners
                                    .match_state
                                    .session
                                    .network_setup()
                                    .context("BC")?
                                    .mode
                                    .id;
                                let index = owners
                                    .maps
                                    .catalog()
                                    .shell_maps()
                                    .iter()
                                    .position(|map| map.player_capacity >= 3)
                                    .context("a map for three players")?;
                                let session_mode = owners.match_state.session_mode();
                                crate::app::shell_network_setup::commit_map_selection(
                                    owners.config.game_config(),
                                    owners.shell_art,
                                    owners.frontend.wol.as_ref(),
                                    owners.frontend.skirmish_shell_state,
                                    owners.frontend.skirmish_aux,
                                    owners.frontend.multiplayer_shell_runtime,
                                    owners.frontend.network_setup_protocol,
                                    owners.shell_layout,
                                    owners.maps,
                                    owners.match_state.session,
                                    session_mode,
                                    owners.process_assets,
                                    mode_id,
                                    index,
                                    None,
                                )?;
                                owners
                                    .match_state
                                    .session
                                    .network_setup()
                                    .and_then(|launch| launch.selected_map_file.clone())
                            };
                            self.route.push(json!({"frame":frame,
                                "action":"three-player map committed through Use Map","map":file}));
                        }
                        entry::setup_service_event(
                            host,
                            NetworkSetupEvent::ParticipantJoined(self.human(false)?),
                        )?;
                        if self.target == LanTarget::CoopJoin {
                            {
                                let owners = host.owners_mut();
                                self.assert_cooperative_join(
                                    owners.frontend.network_setup_protocol,
                                    owners.match_state.session,
                                    frame,
                                )?;
                            }
                            self.settle(host);
                            return Ok(());
                        }
                        if matches!(
                            self.target,
                            LanTarget::HostObserverGo
                                | LanTarget::ParticipantLeft
                                | LanTarget::HostObserve
                                | LanTarget::HostObserveOffered
                                | LanTarget::IngameAlly
                        ) {
                            let mut second = self.human(false)?;
                            second.name = self.inputs["observer_peer"]["name"]
                                .as_str()
                                .context("declared second peer")?
                                .into();
                            second.raw_slot_index = Some(2);
                            second.slot.color_index = self.inputs["observer_peer"]["color"]
                                .as_u64()
                                .context("declared peer color")?
                                as u8;
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::ParticipantJoined(second),
                            )?;
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::MapStatus {
                                    index: 2,
                                    status: 1,
                                },
                            )?;
                            let owners = host.owners();
                            let launch = owners
                                .match_state
                                .session
                                .network_setup()
                                .context("observer roster")?;
                            // Observe needs a third live House, so its
                            // second peer plays; elsewhere the host observes.
                            let players = if self.observe() { 3 } else { 2 };
                            ensure!(
                                launch.humans.len() == 3
                                    && launch
                                        .humans
                                        .iter()
                                        .filter(|human| !human.is_observer())
                                        .count()
                                        == players
                                    && launch
                                        .humans
                                        .iter()
                                        .map(|human| human.raw_slot_index)
                                        .collect::<Vec<_>>()
                                        == vec![Some(0), Some(1), Some(2)],
                                "observer source roster changed declared bindings"
                            );
                        }
                        if self.target == LanTarget::ParticipantLeft {
                            // Original5E10F2 removes the admitted source node;
                            // its raw setup row does not renumber surviving peers.
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::PlayerReady {
                                    index: 2,
                                    accepted: true,
                                },
                            )?;
                            let removed = self.human(false)?.name;
                            let before = host
                                .owners()
                                .match_state
                                .session
                                .network_setup()
                                .context("three-node BC")?
                                .humans[2]
                                .clone();
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::ParticipantLeft { index: 1 },
                            )?;
                            {
                                let owners = host.owners();
                                let launch = owners
                                    .match_state
                                    .session
                                    .network_setup()
                                    .context("BC retained")?;
                                ensure!(
                                    launch.humans.len() == 2
                                        && launch.local_player_index == 0
                                        && launch.humans[1] == before
                                        && launch.house_roster_is_consistent(),
                                    "departure did not compact source nodes without changing the survivor"
                                );
                                ensure!(
                                    owners.match_state.session.network_player_ready(1)
                                        && owners.match_state.session.network_map_status(1)
                                            == Some(1),
                                    "departure lost surviving peer admission state"
                                );
                                let rules = active_rules(
                                    RulesSource::of(
                                        owners.frontend.chrome.shell_route(),
                                        owners.frontend.chrome.screen(),
                                    ),
                                    owners.shell_rules,
                                    owners.match_state.sim_runtime.rules(),
                                );
                                let view = setup::view(
                                    owners.renderer,
                                    &owners.frontend.setup_view_ctx(
                                        owners.match_state.session,
                                        owners.match_state.session_mode(),
                                    ),
                                    owners.dialogs,
                                    owners.shell_layout,
                                    owners.maps,
                                    rules,
                                    owners.process_assets,
                                    owners.strings,
                                )
                                .context("BC projection after departure")?;
                                ensure!(
                                    view.dialog.host
                                        // Visible vacant rows retain their country flag;
                                        // only participant status must disappear.
                                        && view.row_icons[1].as_ref().is_none_or(|icon| {
                                            !icon.host && !icon.accepted
                                        })
                                        && view.row_icons[2].as_ref().is_some_and(|icon| {
                                            !icon.host && icon.accepted
                                        })
                                        && view.combos.iter().all(|combo| combo
                                            .choices
                                            .iter()
                                            .all(|choice| choice.text != removed)),
                                    "removed peer remains in the rendered BC projection"
                                );
                                ensure!(
                                    owners.frontend.chrome.shell_route()
                                        == ShellRoute::NetworkSetup
                                        && owners
                                            .frontend
                                            .multiplayer_setup
                                            .as_ref()
                                            .context("BC")?
                                            .notice
                                            .is_none(),
                                    "nonhost departure left setup or invented a modal"
                                );
                                self.route.push(json!({"frame":frame,"action":"nonhost participant left",
                                    "removed_source":1,"survivor_source":1,"survivor_raw_row":2,
                                    "player_left_sound":rules.and_then(|rules|rules.general.player_left_sound())}));
                            }
                            self.settle(host);
                            return Ok(());
                        }
                        if self.target != LanTarget::HostMissingMap {
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::MapStatus {
                                    index: 1,
                                    status: 1,
                                },
                            )?;
                        }
                        setup_button(host, crate::ui::multiplayer_setup::START)?;
                        if self.target == LanTarget::HostMissingMap {
                            self.settle(host);
                        } else {
                            {
                                let owners = host.owners_mut();
                                let requests =
                                    self.drain_requests(owners.frontend.network_setup_protocol);
                                ensure!(
                                    requests.contains(&NetworkSetupRequest::RequestAcceptance),
                                    "host did not request readiness: {requests:?}; chat {:?}",
                                    owners
                                        .frontend
                                        .multiplayer_setup
                                        .as_ref()
                                        .map(|setup| &setup.chat.lines)
                                );
                            }
                            if self.target == LanTarget::HostReadiness {
                                self.settle(host);
                            } else {
                                self.phase = LanPhase::HostReady;
                            }
                        }
                    }
                }
            }
            LanPhase::HostReady => {
                self.apply_timing(host, true)?;
                entry::setup_service_event(
                    host,
                    NetworkSetupEvent::PlayerReady {
                        index: 1,
                        accepted: true,
                    },
                )?;
                if self.target == LanTarget::HostObserverGo || self.observe() {
                    entry::setup_service_event(
                        host,
                        NetworkSetupEvent::PlayerReady {
                            index: 2,
                            accepted: true,
                        },
                    )?;
                }
                ensure!(
                    *host.owners().frontend.chrome.screen() == GameScreen::MainMenu,
                    "A1 must not auto start"
                );
                setup_button(host, crate::ui::multiplayer_setup::START)?;
                {
                    let owners = host.owners_mut();
                    ensure!(
                        self.drain_requests(owners.frontend.network_setup_protocol)
                            .iter()
                            .any(|r| matches!(r, NetworkSetupRequest::Go { .. })),
                        "real second Start did not request GO"
                    );
                    if self.target == LanTarget::HostObserverGo {
                        let corpus: Value =
                            super::native_corpus("tools/storage_oracle/lan_lobby.json")?;
                        let control = corpus["assignments"]
                            .as_array()
                            .context("native assignment controls")?
                            .iter()
                            .find(|row| row["name"] == "observer_between_random_humans")
                            .context("native observer assignment")?;
                        let index = control["initial"]["humans"]
                            .as_array()
                            .context("native human inputs")?
                            .iter()
                            .position(|row| row[0] == -3)
                            .context("native observer node")?;
                        let color = control["result"]["humans"][index][2]
                            .as_u64()
                            .context("native observer color")?
                            as u8;
                        ensure!(
                            owners
                                .match_state
                                .session
                                .network_setup()
                                .context("resolved observer setup")?
                                .local_slot()
                                .color_index
                                == color,
                            "host observer assignment differs from executed native special color"
                        );
                    }
                    self.admitted = Some(session_receipt(
                        owners.frontend.chrome.screen(),
                        &owners.match_state.as_view(),
                    ));
                }
                entry::setup_service_event(host, NetworkSetupEvent::ControlledGoCompleted)?;
                self.phase = LanPhase::Loading;
            }
            LanPhase::SettingsControl(step)
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                } =>
            {
                use crate::ui::multiplayer_setup::{CREDITS, SPEED, SetupColumn, UNITS};
                if step <= 4 {
                    let candidate = {
                        let owners = host.owners_mut();
                        let rules = active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        );
                        let ctx = owners.frontend.setup_view_ctx(
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        );
                        let view = setup::view(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        )
                        .context("BC settings view")?;
                        let layout = setup_input::layout(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        );
                        ensure!(!view.locked, "settings driver encountered locked BC");
                        let chosen = if step < 4 {
                            let column = [
                                SetupColumn::Country,
                                SetupColumn::Color,
                                SetupColumn::Start,
                                SetupColumn::Team,
                            ][usize::from(step)];
                            let row = owners
                                .match_state
                                .session
                                .network_setup()
                                .context("BC choices")?
                                .local_player()
                                .raw_slot_index
                                .context("local setup row")?;
                            let control = column.control(usize::from(row));
                            let combo = view.combo(control).context("local combo")?;
                            ensure!(
                                combo.enabled && combo.visible,
                                "local {column:?} is disabled"
                            );
                            // A start another player holds would share its House;
                            // these routes play separate Houses.
                            let launch = owners.match_state.session.network_setup();
                            let held = |value: i32| {
                                column == SetupColumn::Start
                                    && launch.is_some_and(|launch| {
                                        launch.humans.iter().any(|human| {
                                            human.raw_slot_index.is_some_and(|other| other != row)
                                                && human.slot.start_position
                                                    == LaunchStartPosition::Position(value as u8)
                                        })
                                    })
                            };
                            let (index, choice) = combo
                                .choices
                                .iter()
                                .enumerate()
                                .take(column.visible_rows())
                                .find(|(index, choice)| {
                                    choice.value >= 0
                                        && Some(*index) != combo.selected
                                        && !held(choice.value)
                                })
                                .context("different concrete choice on first popup page")?;
                            Some((control, index, choice.value))
                        } else {
                            // Pick only a native-enabled Open row that actually offers Easy AI.
                            // No slot is manufactured by the diagnostic driver.
                            (0..8u8).find_map(|row| {
                                (owners.match_state.session.network_vacancy(row)
                                    == Some(NetworkVacancy::Open))
                                .then(|| view.combo(SetupColumn::Player.control(usize::from(row))))
                                .flatten()
                                .filter(|combo| combo.visible && combo.enabled)
                                .and_then(|combo| {
                                    combo
                                        .choices
                                        .iter()
                                        .enumerate()
                                        .take(SetupColumn::Player.visible_rows())
                                        .find(|(_, choice)| choice.value == 4)
                                        .map(|(index, choice)| (combo.id, index, choice.value))
                                })
                            })
                        };
                        if let Some((control, index, value)) = chosen {
                            let face = layout.control_rect(control).context("combo face")?;
                            let arrow = crate::ui::skirmish_shell::combo_arrow_hit_rect(
                                face,
                                layout.page.scale,
                            );
                            self.drain_requests(owners.frontend.network_setup_protocol);
                            Some((control, index, value, arrow))
                        } else {
                            None
                        }
                    };
                    if let Some((control, index, value, arrow)) = candidate {
                        setup_click(host, arrow);
                        {
                            let owners = host.owners();
                            ensure!(
                                setup_input::open_list(
                                    crate::app::shell_network_setup::dialog(
                                        owners.frontend.wol,
                                        owners.shell_layout,
                                        owners.match_state.session,
                                        owners.match_state.session_mode(),
                                    ),
                                    owners.dialogs,
                                )
                                .map(|(id, _)| id)
                                    == Some(control),
                                "actual combo arrow did not open its popup"
                            );
                        }
                        self.route
                            .push(json!({"frame":frame,"action":"BC combo arrow clicked",
                            "control":control,"requested_item_data":value}));
                        // Let the real popup render before its row receives the next click.
                        self.phase = LanPhase::SettingsPopup {
                            step,
                            control,
                            index,
                            value,
                        };
                    } else {
                        self.event(frame, "BC has no legal Open row offering Easy AI");
                        self.phase = LanPhase::SettingsControl(step + 1);
                    }
                } else if step < 8 {
                    let control = [SPEED, CREDITS, UNITS][usize::from(step - 5)];
                    let (before, expected, x, y) = {
                        let owners = host.owners_mut();
                        let rules = active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        );
                        let ctx = owners.frontend.setup_view_ctx(
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        );
                        let view = setup::view(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        )
                        .context("BC settings view")?;
                        let layout = setup_input::layout(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        );
                        ensure!(!view.locked, "settings driver encountered locked BC");
                        let bar = view
                            .trackbars
                            .iter()
                            .find(|bar| bar.id == control && bar.enabled && bar.visible)
                            .context("enabled BC trackbar")?;
                        let rect = layout.control_rect(control).context("trackbar window")?;
                        let y = rect.y + rect.h / 2;
                        // Ask the gui's trackbar rule (what its widget does with a
                        // press) for a non-thumb jump. The actual mouse handler
                        // performs the change and publication.
                        let range = bar.window_range();
                        let scale = layout.page.scale;
                        let (x, expected) = (rect.x..rect.x + rect.w)
                            .find_map(|x| match range.press_in(bar.value, x, y, rect, scale) {
                                vera20k_gui::shell::trackbar::TrackbarPress::Jump(value)
                                    if value != bar.value =>
                                {
                                    Some((x, value))
                                }
                                _ => None,
                            })
                            .context("trackbar has no different admitted jump")?;
                        let before = bar.value;
                        self.drain_requests(owners.frontend.network_setup_protocol);
                        (before, expected, x, y)
                    };
                    setup_click(host, RectPx::new(x, y, 1, 1));
                    let actual = {
                        let owners = host.owners_mut();
                        let options = &owners
                            .match_state
                            .session
                            .network_setup()
                            .context("trackbar session")?
                            .options;
                        let actual = match control {
                            SPEED => crate::ui::shell::game_speed::SpeedContext::Network
                                .visual_position(options.game_speed),
                            CREDITS => options.starting_credits,
                            UNITS => options.unit_count,
                            _ => unreachable!(),
                        };
                        ensure!(
                            actual == expected && actual != before,
                            "trackbar did not change canonical options"
                        );
                        ensure!(
                            !setup_input::slider_held(owners.dialogs),
                            "trackbar capture survived mouse release"
                        );
                        ensure!(
                            self.drain_requests(owners.frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::PublishOptions),
                            "trackbar omitted options publication"
                        );
                        actual
                    };
                    self.route
                        .push(json!({"frame":frame,"action":"BC trackbar clicked",
                        "control":control,"before":before,"after":actual,"point":[x,y]}));
                    self.phase = LanPhase::SettingsControl(step + 1);
                } else {
                    let chat_rect = {
                        let owners = host.owners_mut();
                        let rules = active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        );
                        let ctx = owners.frontend.setup_view_ctx(
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        );
                        let view = setup::view(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        )
                        .context("BC settings view")?;
                        ensure!(!view.locked, "settings driver encountered locked BC");
                        let chat_rect = setup_input::layout(
                            owners.renderer,
                            &ctx,
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        )
                        .chat;
                        self.drain_requests(owners.frontend.network_setup_protocol);
                        chat_rect
                    };
                    setup_click(host, chat_rect);
                    entry::setup_key_press(host, None, Some("Setup ready"));
                    entry::setup_key_press(host, Some(KeyCode::Enter), None);
                    {
                        let owners = host.owners_mut();
                        let expected = "Setup ready\r\n".encode_utf16().collect::<Vec<_>>();
                        ensure!(
                            self.drain_requests(owners.frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::Chat(expected)),
                            "BC chat Enter omitted native CRLF service payload"
                        );
                        let chat = &owners
                            .frontend
                            .multiplayer_setup
                            .as_ref()
                            .context("BC chat")?
                            .chat;
                        ensure!(
                            crate::app::input::multiplayer_setup::chat_text(
                                crate::app::shell_network_setup::dialog(
                                    owners.frontend.wol.as_ref(),
                                    owners.shell_layout,
                                    owners.match_state.session,
                                    owners.match_state.session_mode(),
                                ),
                                owners.dialogs,
                            )
                            .is_empty(),
                            "chat Enter did not clear NewEdit"
                        );
                        ensure!(
                            chat.lines.iter().any(|line| {
                                String::from_utf16_lossy(&line.text).contains("Setup ready")
                            }),
                            "BC chat did not reach its local transcript"
                        );
                    }
                    self.event(frame, "BC chat typed and Enter submitted");
                    self.settle(host);
                }
            }
            LanPhase::SettingsPopup {
                step,
                control,
                index,
                value,
            } if rendered == PresentedShell::NetworkSetup => {
                use crate::ui::multiplayer_setup::SetupColumn;
                let row_rect = {
                    let owners = host.owners();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let view = setup::view(
                        owners.renderer,
                        &owners.frontend.setup_view_ctx(
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        ),
                        owners.dialogs,
                        owners.shell_layout,
                        owners.maps,
                        rules,
                        owners.process_assets,
                        owners.strings,
                    )
                    .context("presented settings popup")?;
                    let open = setup_input::open_list(
                        crate::app::shell_network_setup::dialog(
                            owners.frontend.wol,
                            owners.shell_layout,
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        ),
                        owners.dialogs,
                    );
                    ensure!(
                        open.map(|(id, _)| id) == Some(control),
                        "settings popup changed before presentation"
                    );
                    let popup = open.context("presented popup geometry")?.1.popup;
                    ensure!(
                        view.combo(control)
                            .and_then(|combo| combo.choices.get(index))
                            .map(|choice| choice.value)
                            == Some(value),
                        "popup item identity changed before click"
                    );
                    popup.row_rect(index).context("visible popup choice")?
                };
                setup_click(host, row_rect);
                {
                    let owners = host.owners_mut();
                    ensure!(
                        setup_input::open_list(
                            crate::app::shell_network_setup::dialog(
                                owners.frontend.wol.as_ref(),
                                owners.shell_layout,
                                owners.match_state.session,
                                owners.match_state.session_mode(),
                            ),
                            owners.dialogs,
                        )
                        .is_none(),
                        "choice click did not close popup"
                    );
                    let (column, row) =
                        SetupColumn::decode(control).context("setup control identity")?;
                    let launch = owners
                        .match_state
                        .session
                        .network_setup()
                        .context("selected setup")?;
                    if column == SetupColumn::Player {
                        ensure!(
                            launch
                                .opponents
                                .iter()
                                .any(|ai| ai.raw_slot_index == row as u8
                                    && ai.difficulty == AiDifficulty::Easy),
                            "Open row did not become canonical Easy AI"
                        );
                        ensure!(
                            owners
                                .match_state
                                .session
                                .network_vacancy(row as u8)
                                .is_none(),
                            "AI row remained vacant"
                        );
                    } else {
                        let slot = owners
                            .match_state
                            .session
                            .network_row_choices(row as u8)
                            .context("canonical selected row")?;
                        let matches = match column {
                            SetupColumn::Country => {
                                !slot.country_random && i32::from(slot.country.raw_index()) == value
                            }
                            SetupColumn::Color => {
                                !slot.color_random && i32::from(slot.color_index) == value
                            }
                            SetupColumn::Start => {
                                slot.start_position == LaunchStartPosition::Position(value as u8)
                            }
                            SetupColumn::Team => slot.team == LaunchTeam::Team(value as u8),
                            SetupColumn::Player => unreachable!(),
                        };
                        ensure!(
                            matches,
                            "actual popup selection did not update canonical {column:?}"
                        );
                    }
                    self.route.push(
                        json!({"frame":frame,"action":"presented BC popup choice clicked",
                        "control":control,"column":format!("{column:?}"),"row":row,"item_data":value,
                        "canonical_setup":launch}),
                    );
                    ensure!(
                        self.drain_requests(owners.frontend.network_setup_protocol)
                            .contains(&NetworkSetupRequest::PublishOptions),
                        "host combo omitted options publication"
                    );
                }
                self.phase = LanPhase::SettingsControl(step + 1);
            }
            LanPhase::Guest
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, false)
                } =>
            {
                {
                    let owners = host.owners();
                    self.assert_guest_order(owners.match_state.session, false)?;
                    ensure!(
                        owners
                            .match_state
                            .session
                            .network_setup()
                            .context("BD")?
                            .selected_map_file
                            .is_none(),
                        "type7 invented a configured map"
                    );
                }
                if self.target == LanTarget::GuestUnconfigured {
                    self.settle(host);
                } else {
                    entry::setup_service_event(
                        host,
                        NetworkSetupEvent::ParticipantJoined(self.human(true)?),
                    )?;
                    let launch = {
                        let owners = host.owners();
                        self.assert_guest_order(owners.match_state.session, true)?;
                        self.host_options(
                            owners.maps,
                            owners.match_state.session,
                            owners.process_assets,
                        )?
                    };
                    self.publish_setup(host, launch)?;
                    if self.target == LanTarget::CoopGuest {
                        self.guest_receives_campaign(host, frame)?;
                    }
                    let status = if self.target == LanTarget::NoMap {
                        0
                    } else if self.target.missing_map() {
                        2
                    } else {
                        1
                    };
                    {
                        let owners = host.owners_mut();
                        ensure!(
                            owners.match_state.session.network_map_status(0) == Some(status),
                            "production map availability did not produce expected K{status}"
                        );
                        let requests = self.drain_requests(owners.frontend.network_setup_protocol);
                        ensure!(
                            requests.contains(&NetworkSetupRequest::MapStatus(status)),
                            "production map availability did not publish K{status}"
                        );
                        let rules = active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        );
                        ensure!(
                            setup::view(
                                owners.renderer,
                                &owners.frontend.setup_view_ctx(
                                    owners.match_state.session,
                                    owners.match_state.session_mode(),
                                ),
                                owners.dialogs,
                                owners.shell_layout,
                                owners.maps,
                                rules,
                                owners.process_assets,
                                owners.strings,
                            )
                            .context("configured guest view")?
                            .accept_enabled
                                == (status != 0),
                            "map availability and Accept disagree"
                        );
                    }
                    self.event(
                        frame,
                        "controlled host metadata; actual production local map availability",
                    );
                    self.phase = LanPhase::Configured;
                }
            }
            LanPhase::Configured
                if {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, false)
                } =>
            {
                match self.target {
                    LanTarget::Guest
                    | LanTarget::CoopGuest
                    | LanTarget::NoMap
                    | LanTarget::TransferEligible => self.settle(host),
                    LanTarget::StartPrompt | LanTarget::StartPromptAccepted => {
                        self.drain_requests(host.owners_mut().frontend.network_setup_protocol);
                        entry::setup_service_event(host, NetworkSetupEvent::StartPrompt)?;
                        {
                            let owners = host.owners_mut();
                            let rules = active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            );
                            let view = setup::view(
                                owners.renderer,
                                &owners.frontend.setup_view_ctx(
                                    owners.match_state.session,
                                    owners.match_state.session_mode(),
                                ),
                                owners.dialogs,
                                owners.shell_layout,
                                owners.maps,
                                rules,
                                owners.process_assets,
                                owners.strings,
                            )
                            .context("prompted BD")?;
                            ensure!(
                                view.start_requested
                                    && view.accept_enabled
                                    && !owners.match_state.session.network_player_ready(0),
                                "host Start prompt changed readiness or omitted the eligible button prompt"
                            );
                            let expected = owners
                                .strings
                                .label("GUI:HostGameStartJoiner", "GUI:HostGameStartJoiner");
                            let actual = owners
                                .frontend
                                .multiplayer_setup
                                .as_ref()
                                .context("BD")?
                                .chat
                                .lines
                                .iter()
                                .flat_map(|line| line.text.iter().copied())
                                .collect::<Vec<_>>();
                            ensure!(
                                String::from_utf16_lossy(&actual)
                                    .chars()
                                    .filter(|c| !c.is_whitespace())
                                    .collect::<String>()
                                    .contains(
                                        &expected
                                            .chars()
                                            .filter(|c| !c.is_whitespace())
                                            .collect::<String>()
                                    ),
                                "host Start prompt omitted localized chat"
                            );
                            ensure!(
                                self.drain_requests(owners.frontend.network_setup_protocol)
                                    .is_empty(),
                                "host prompt emitted readiness before Accept"
                            );
                        }
                        self.phase = LanPhase::Prompt(Instant::now());
                    }
                    LanTarget::Kick | LanTarget::HostLeft | LanTarget::ModernHostLeft => {
                        entry::setup_service_event(
                            host,
                            if self.target == LanTarget::Kick {
                                NetworkSetupEvent::Kicked
                            } else {
                                NetworkSetupEvent::HostLeft
                            },
                        )?;
                        self.phase = LanPhase::Returned;
                    }
                    _ => {
                        self.drain_requests(host.owners_mut().frontend.network_setup_protocol);
                        setup_button(host, crate::ui::multiplayer_setup::ACCEPT)?;
                        ensure!(
                            self.drain_requests(host.owners_mut().frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::Ready(true)),
                            "real Accept did not emit A1"
                        );
                        self.phase = LanPhase::Accepted;
                    }
                }
            }
            LanPhase::Prompt(started)
                if rendered == PresentedShell::NetworkSetup
                    && started.elapsed() >= Duration::from_millis(1100)
                    && {
                        let owners = host.owners();
                        setup_settled(&owners.frontend, owners.shell_layout, false)
                    } =>
            {
                // Let the production renderer advance its own one-second
                // native Accept flash timer; never set its private phase.
                {
                    let owners = host.owners();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let view = setup::view(
                        owners.renderer,
                        &owners.frontend.setup_view_ctx(
                            owners.match_state.session,
                            owners.match_state.session_mode(),
                        ),
                        owners.dialogs,
                        owners.shell_layout,
                        owners.maps,
                        rules,
                        owners.process_assets,
                        owners.strings,
                    )
                    .context("presented prompt")?;
                    ensure!(
                        view.start_requested && view.accept_enabled,
                        "prompt disappeared before presentation"
                    );
                }
                self.event(frame, "prompted BD presented with real flash timer");
                if self.target == LanTarget::StartPrompt {
                    self.settle(host);
                } else {
                    setup_button(host, crate::ui::multiplayer_setup::ACCEPT)?;
                    {
                        let owners = host.owners_mut();
                        let requests = self.drain_requests(owners.frontend.network_setup_protocol);
                        ensure!(
                            requests == vec![NetworkSetupRequest::Ready(true)],
                            "prompted real Accept must emit exactly one A1"
                        );
                        let rules = active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        );
                        let view = setup::view(
                            owners.renderer,
                            &owners.frontend.setup_view_ctx(
                                owners.match_state.session,
                                owners.match_state.session_mode(),
                            ),
                            owners.dialogs,
                            owners.shell_layout,
                            owners.maps,
                            rules,
                            owners.process_assets,
                            owners.strings,
                        )
                        .context("accepted BD")?;
                        ensure!(
                            !view.start_requested && !view.accept_enabled,
                            "Accept retained prompt or remained eligible"
                        );
                    }
                    self.phase = LanPhase::Accepted;
                }
            }
            LanPhase::Accepted => {
                ensure!(
                    host.owners().match_state.session.network_player_ready(0),
                    "A1 not owned by session"
                );
                match self.target {
                    LanTarget::Accepted | LanTarget::StartPromptAccepted => self.settle(host),
                    LanTarget::ColorChange => {
                        let mut launch = {
                            let owners = host.owners();
                            self.host_options(
                                owners.maps,
                                owners.match_state.session,
                                owners.process_assets,
                            )?
                        };
                        launch.humans[1].slot.color_index = 3;
                        self.publish_setup(host, launch)?;
                        {
                            let owners = host.owners_mut();
                            ensure!(
                                owners.match_state.session.network_player_ready(0),
                                "color-only update cleared A1"
                            );
                            ensure!(
                                !self
                                    .drain_requests(owners.frontend.network_setup_protocol)
                                    .contains(&NetworkSetupRequest::Ready(false)),
                                "color-only update emitted A0"
                            );
                        }
                        self.settle(host);
                    }
                    LanTarget::HostChange => {
                        let mut launch = {
                            let owners = host.owners();
                            self.host_options(
                                owners.maps,
                                owners.match_state.session,
                                owners.process_assets,
                            )?
                        };
                        launch.options.starting_credits = self.inputs["changed_credits"]
                            .as_i64()
                            .context("declared credits")?
                            as i32;
                        self.publish_setup(host, launch)?;
                        {
                            let owners = host.owners_mut();
                            ensure!(
                                !owners.match_state.session.network_player_ready(0),
                                "material change failed to clear readiness"
                            );
                            ensure!(
                                self.drain_requests(owners.frontend.network_setup_protocol)
                                    .iter()
                                    .filter(|request| **request == NetworkSetupRequest::Ready(false))
                                    .count()
                                    == 1,
                                "material change must emit exactly one A0"
                            );
                        }
                        self.settle(host);
                    }
                    _ => {
                        entry::setup_service_event(
                            host,
                            NetworkSetupEvent::HostGo {
                                agreed_seed: self.seed()?,
                                max_ahead_frames: self.timing()?,
                            },
                        )?;
                        {
                            let owners = host.owners_mut();
                            ensure!(
                                self.drain_requests(owners.frontend.network_setup_protocol)
                                    .contains(&NetworkSetupRequest::PrepareMapForHandoff {
                                        received_budget: self.timing()?
                                    }),
                                "GO bypassed map service"
                            );
                            self.admitted = Some(session_receipt(
                                owners.frontend.chrome.screen(),
                                &owners.match_state.as_view(),
                            ));
                        }
                        self.apply_timing(host, false)?;
                        if matches!(
                            self.target,
                            LanTarget::GuestGo
                                | LanTarget::GuestAbortReturn
                                | LanTarget::RemoteLoadingProgress
                        ) {
                            entry::setup_service_event(
                                host,
                                NetworkSetupEvent::ControlledGoCompleted,
                            )?;
                            self.phase = LanPhase::Loading;
                        } else {
                            // The transport's map preparation for GO: the map
                            // is still missing, so the handoff fails.
                            ensure!(
                                entry::setup_prepare_lan_guest_handoff(host).is_err(),
                                "GO prepared a missing map"
                            );
                            self.phase = LanPhase::Notice;
                        }
                    }
                }
            }
            LanPhase::Notice if rendered == PresentedShell::NetworkSetup => {
                ensure!(
                    host.owners()
                        .frontend
                        .multiplayer_setup
                        .as_ref()
                        .context("BD")?
                        .notice
                        .is_some(),
                    "failed GO map lacks CE notice"
                );
                if self.target == LanTarget::GoMapFailureReturn {
                    entry::setup_key_press(host, Some(KeyCode::Enter), None);
                    self.phase = LanPhase::Returned;
                } else {
                    self.settle(host);
                }
            }
            LanPhase::Chooser
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    MoviesCapture::slide_settled(&owners.frontend, ShellSlideKind::ChooseMap)
                        && owners
                            .frontend
                            .skirmish_shell_state
                            .choose_map_modal()
                            .as_ref()
                            .is_some_and(|modal| modal.statics.is_terminal())
                } =>
            {
                {
                    let owners = host.owners();
                    ensure!(
                        owners
                            .frontend
                            .skirmish_shell_state
                            .choose_map_modal()
                            .is_some(),
                        "chooser not active"
                    );
                    ensure!(
                        self.offline_selection
                            == Some(offline_selection(owners.frontend.skirmish_shell_state)),
                        "LAN Choose Map wrote the offline Skirmish selection"
                    );
                }
                if self.target.cooperative_host() {
                    self.cooperative_chooser(host, frame)?;
                } else if matches!(
                    self.target,
                    LanTarget::ChooseMap | LanTarget::ModernChooseMap
                ) {
                    self.settle(host);
                } else if self.target.modern() {
                    let point = {
                        let owners = host.owners();
                        let layout = crate::app::frontend::shell_layout::choose_map_layout(
                            owners.renderer,
                            owners.frontend.chrome.screen(),
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.skirmish_shell_state,
                        );
                        centre(layout.rect(0x583))
                    };
                    random_map_click(host, point, true);
                    ensure!(
                        host.owners().frontend.shell_exit.is_some(),
                        "Create Random Map did not close the chooser"
                    );
                    self.event(frame, "chooser Create Random Map");
                    self.phase = LanPhase::ModernRandomMap(0);
                } else {
                    let (pressed, leave) = {
                        let owners = host.owners_mut();
                        owners.match_state.input.set_cursor_position(720., 556.);
                        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                            owners.frontend.network_setup_protocol.as_ref(),
                        );
                        let mut sounds = UiSounds::default();
                        let (pressed, leave) =
                            crate::app::shell_skirmish::handle_choose_map_modal_mouse_down(
                                owners.platform,
                                owners.config,
                                owners.renderer,
                                owners.shell_art,
                                owners.frontend.chrome,
                                owners.frontend.skirmish_shell_state,
                                owners.frontend.skirmish_aux,
                                owners.frontend.multiplayer_shell_runtime,
                                owners.dialogs,
                                owners.maps,
                                owners.match_state.input,
                                owners.match_state.session,
                                setup_open,
                                owners.strings,
                                &mut sounds,
                            );
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            ),
                            owners.process_assets.audio_catalog(),
                            &mut owners.audio.sfx_player,
                            sounds,
                        );
                        (pressed, leave)
                    };
                    if let Some(leave) = leave {
                        entry::apply_choose_map_leave(host, leave);
                    }
                    ensure!(pressed, "chooser Cancel press rejected");
                    let leave = {
                        let owners = host.owners_mut();
                        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                            owners.frontend.network_setup_protocol.as_ref(),
                        );
                        let mut sounds = UiSounds::default();
                        let leave = crate::app::shell_skirmish::handle_choose_map_modal_mouse_up(
                            owners.platform,
                            owners.config,
                            owners.renderer,
                            owners.frontend.chrome,
                            owners.frontend.skirmish_shell_state,
                            owners.frontend.skirmish_aux,
                            owners.frontend.multiplayer_shell_runtime,
                            owners.dialogs,
                            owners.maps,
                            owners.match_state.input,
                            owners.match_state.session,
                            setup_open,
                            owners.strings,
                            &mut sounds,
                        );
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            ),
                            owners.process_assets.audio_catalog(),
                            &mut owners.audio.sfx_player,
                            sounds,
                        );
                        leave
                    };
                    if let Some(leave) = leave {
                        entry::apply_choose_map_leave(host, leave);
                    }
                    self.phase = LanPhase::ChooserReturn;
                }
            }
            LanPhase::ChooserReturn
                if rendered == PresentedShell::NetworkSetup && {
                    let owners = host.owners();
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                } =>
            {
                if self.target.cooperative_host() {
                    let mut owners = host.owners_mut();
                    ensure!(
                        owners
                            .frontend
                            .skirmish_shell_state
                            .choose_map_modal()
                            .is_none(),
                        "chooser survived Cancel"
                    );
                    ensure!(
                        self.offline_selection
                            == Some(offline_selection(owners.frontend.skirmish_shell_state)),
                        "LAN Choose Map Cancel wrote the offline Skirmish selection"
                    );
                    let rules_source = RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    );
                    let rules = active_rules(
                        rules_source,
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let match_view = owners.match_state.as_view();
                    self.assert_cooperative_campaign_used(
                        owners.renderer,
                        &mut owners.frontend,
                        owners.dialogs,
                        owners.shell_layout,
                        owners.maps,
                        &match_view,
                        rules,
                        owners.process_assets,
                        owners.strings,
                        frame,
                    )?;
                    self.cooperative_committed = true;
                    self.phase = LanPhase::Host;
                } else {
                    {
                        let owners = host.owners();
                        ensure!(
                            owners
                                .frontend
                                .skirmish_shell_state
                                .choose_map_modal()
                                .is_none(),
                            "chooser survived Cancel"
                        );
                        ensure!(
                            self.offline_selection
                                == Some(offline_selection(owners.frontend.skirmish_shell_state)),
                            "LAN Choose Map Cancel wrote the offline Skirmish selection"
                        );
                    }
                    self.settle(host);
                }
            }
            LanPhase::Returned
                if rendered == PresentedShell::LanLobby && lobby_settled(&host.owners().frontend) =>
            {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.frontend.multiplayer_setup.is_none()
                            && owners.frontend.network_setup_protocol.is_none()
                            && owners.match_state.session.network_setup().is_none(),
                        "setup owner survived return"
                    );
                    let bb = owners.frontend.lan.context("returned BB")?.lobby();
                    ensure!(bb.games.is_empty(), "returned BB retained old games");
                    if self.target == LanTarget::ModernHostLeft {
                        let key = "VERA:HostLeftRoomClosed";
                        let expected = owners.strings.label(key, key);
                        let text: Vec<_> = bb
                            .chat
                            .lines
                            .iter()
                            .flat_map(|line| line.text.iter().copied())
                            .collect();
                        let actual = String::from_utf16_lossy(&text);
                        ensure!(
                            actual.split_whitespace().collect::<String>()
                                == expected.split_whitespace().collect::<String>(),
                            "returned LAN lobby should show the host-close notice exactly once"
                        );
                    } else {
                        ensure!(bb.chat.lines.is_empty(), "returned BB retained old chat");
                    }
                }
                self.settle(host);
            }
            LanPhase::MainReturn
                if rendered == PresentedShell::MainMenu && {
                    let owners = host.owners();
                    steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
                        owners.platform,
                        owners.renderer,
                        owners.shell_art,
                        &owners.frontend,
                        &owners.match_state,
                        active_rules(
                            RulesSource::of(
                                owners.frontend.chrome.shell_route(),
                                owners.frontend.chrome.screen(),
                            ),
                            owners.shell_rules,
                            owners.match_state.sim_runtime.rules(),
                        ),
                        owners.settings,
                    ))?
                } =>
            {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.frontend.lan.is_none()
                            && owners.match_state.session_mode() != SessionMode::Lan,
                        "LAN survived MainMenu return"
                    );
                }
                self.settle(host);
            }
            LanPhase::Loading
                if self.target == LanTarget::RemoteLoadingProgress && {
                    let owners = host.owners();
                    *owners.frontend.chrome.screen() == GameScreen::Loading
                        && owners.loading.next_native_frame() == Some(CaptureLoadingFrame::First)
                } =>
            {
                // The original renderer has now created its immutable source
                // rows. Supply only the remote service milestone, never local progress.
                ensure!(
                    entry::accept_loading_progress(host, 1, 50),
                    "remote loading service input refused"
                );
                ensure!(
                    !entry::accept_loading_progress(host, 0, 50),
                    "local loading progress accepted remote input"
                );
                self.event(
                    frame,
                    "controlled remote source1 progress50; local source0 untouched",
                );
                self.phase = LanPhase::RemoteProgress;
            }
            LanPhase::Loading
                if self.abort_return()
                    && *host.owners().frontend.chrome.screen() == GameScreen::InGame =>
            {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.session_mode() == SessionMode::Lan,
                        "installed LAN became offline"
                    );
                    if self.target == LanTarget::LoadingTimeoutReturn {
                        let elapsed = self
                            .loading_wait_reported_at
                            .context("actual local100 report before timeout")?
                            .elapsed();
                        // This receipt observes after presentation, not at the
                        // timer's bucket anchor; bound it below57s without changing
                        // the actual3600-bucket production timeout.
                        ensure!(
                            elapsed >= Duration::from_secs(57),
                            "peer wait returned before the native initial timeout"
                        );
                        let launch = owners
                            .match_state
                            .session
                            .network_setup()
                            .context("frozen launch after timeout")?;
                        let local = launch.local_player_index;
                        ensure!(
                            launch.humans.len() == 2
                                && owners
                                    .match_state
                                    .session
                                    .network_connected_source_indices()
                                    == [local],
                            "timeout changed historical roster or retained disconnected live membership"
                        );
                        let peer = (0..launch.humans.len())
                            .find(|index| *index != local)
                            .context("remote source")?;
                        let slots = crate::sim::scenario_bootstrap::normalized_launch_slots(launch);
                        let peer_slot = slots
                            .iter()
                            .find(|slot| slot.is_controlled_by(peer))
                            .context("canonical source-to-House binding")?;
                        let local_slot = slots
                            .iter()
                            .find(|slot| slot.is_controlled_by(local))
                            .context("canonical local binding")?;
                        let sim = &owners
                            .match_state
                            .sim_runtime
                            .runtime()
                            .context("installed timeout runtime")?
                            .simulation;
                        let owner = sim
                            .interner()
                            .get(&peer_slot.owner_name)
                            .context("constructed remote House")?;
                        let local_owner = sim
                            .interner()
                            .get(&local_slot.owner_name)
                            .context("constructed local House")?;
                        ensure!(
                            sim.session().tick() == 0
                                && sim.session().binary_frame() == 0
                                && sim
                                    .houses()
                                    .get(&owner)
                                    .is_some_and(|house| house.is_to_die())
                                && sim
                                    .houses()
                                    .get(&local_owner)
                                    .is_some_and(|house| !house.is_to_die()),
                            "timeout did not flag only the mapped remote House before first simulation tick"
                        );
                        let template = owners
                            .strings
                            .label("TXT_CONNECTION_LOST", "TXT_CONNECTION_LOST");
                        let text = crate::assets::csf_file::format_csf(
                            &template,
                            &[crate::assets::csf_file::CsfArg::Str(
                                &launch.humans[peer].name,
                            )],
                        );
                        let squash = |text: &str| text.split_whitespace().collect::<String>();
                        ensure!(
                            owners
                                .match_state
                                .messages
                                .list()
                                .messages()
                                .iter()
                                .any(|message| squash(&message.text) == squash(&text)),
                            "production connection-lost message missing"
                        );
                        self.route.push(json!({"frame":frame,"action":"native peer wait expired and runtime installed",
                            "elapsed_since_observed_local100_ms":elapsed.as_millis(),"historical_sources":launch.humans.len(),
                            "connected_sources":owners.match_state.session.network_connected_source_indices(),
                            "disconnected_source":peer,"mapped_house":peer_slot.owner_name,"pending_flag_to_die":true,
                            "message_rows":owners.match_state.messages.list().messages().iter().map(|message|&message.text).collect::<Vec<_>>()}));
                    }
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("installed LAN runtime")?
                        .simulation;
                    ensure!(
                        sim.session().started() && sim.session().game_mode_nonzero(),
                        "LAN runtime was not admitted"
                    );
                    self.observed_runtime = Some(json!({"mode":"Lan", "tick":sim.session().tick(),
                        "current_house":sim.session().current_house().map(|id|sim.interner().resolve(id)),
                        "map":sim.session().map_name(),"host":owners.match_state.session.host()}));
                }
                if self.target.cooperative_continuation() {
                    let owners = host.owners_mut();
                    let runtime = owners
                        .match_state
                        .sim_runtime
                        .write_sim(SimWrite::Debug)
                        .context("installed co-op runtime")?;
                    let sim = &mut runtime.simulation;
                    let lose = self.target == LanTarget::CoopRetry;
                    let doomed: Vec<_> = sim
                        .houses()
                        .in_order()
                        .filter(|house| house.is_human() == lose && !house.multiplay_passive())
                        .map(|house| house.name())
                        .collect();
                    ensure!(!doomed.is_empty(), "no co-op House to flag");
                    self.cooperative_first_map = Some(sim.session().map_name().to_owned());
                    for owner in &doomed {
                        sim.flag_house_to_die(*owner);
                    }
                    let names: Vec<String> = doomed
                        .iter()
                        .map(|owner| sim.interner().resolve(*owner).to_string())
                        .collect();
                    self.route.push(json!({"frame":frame,
                        "action":if lose {
                            "controlled co-op defeat: both human Houses flagged to die"
                        } else {
                            "controlled co-op win: every AI House flagged to die"
                        },
                        "houses":names}));
                    self.phase = LanPhase::CoopOutcome;
                    return Ok(());
                }
                if self.target == LanTarget::HostPeerLeft {
                    let tick = {
                        let mut owners = host.owners_mut();
                        queue_peer_command(
                            &mut owners.match_state,
                            1,
                            crate::sim::command::Command::ExitMatch,
                        )?;
                        sim_tick(owners.match_state.sim_runtime)?
                    };
                    self.route
                        .push(json!({"frame":frame,"action":"controlled peer EXIT","tick":tick}));
                    self.phase = LanPhase::PeerLeaving { tick };
                    return Ok(());
                }
                if self.target == LanTarget::Score {
                    let owners = host.owners_mut();
                    let peer = owners
                        .match_state
                        .session
                        .network_source_owner(1)
                        .context("the peer's House")?;
                    let sim = &mut owners
                        .match_state
                        .sim_runtime
                        .write_sim(SimWrite::Debug)
                        .context("installed LAN runtime")?
                        .simulation;
                    let peer = sim.interner().get(&peer).context("the peer's House")?;
                    sim.flag_house_to_die(peer);
                    self.route.push(json!({"frame":frame,
                        "action":"controlled win: the peer's House flagged to die"}));
                    self.phase = LanPhase::ScoreWait;
                    return Ok(());
                }
                if self.target == LanTarget::HostRandomMap {
                    let owners = host.owners();
                    let runtime = owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("installed LAN runtime")?;
                    let map = runtime.simulation.session().map_name().to_string();
                    ensure!(
                        map.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED),
                        "the LAN match did not load the random map: {map}"
                    );
                    self.route
                        .push(json!({"frame":frame,"action":"random map loaded",
                        "map":map,"tick":runtime.simulation.session().tick()}));
                    self.phase = LanPhase::Settle(SETTLE_FRAMES);
                    return Ok(());
                }
                if self.target == LanTarget::IngameChat {
                    self.phase = LanPhase::Chat(0);
                    return self.chat_step(host, frame, 0);
                }
                if self.target == LanTarget::IngameAlly {
                    self.phase = LanPhase::Ally(0);
                    return self.ally_step(host, frame, 0);
                }
                if self.target == LanTarget::IngameTaunt {
                    self.phase = LanPhase::Taunt(0);
                    return self.taunt_step(host, frame, 0);
                }
                if self.target == LanTarget::HostDiplomacy {
                    super::super::skirmish::press_diplomacy_tab(host)?;
                    let owners = host.owners();
                    let view = diplomacy_view_of(
                        &owners.frontend,
                        owners.maps,
                        &owners.match_state,
                        owners.shell_rules,
                        owners.strings,
                    );
                    let names: Vec<String> = view
                        .rows
                        .iter()
                        .flatten()
                        .map(|row| row.name.clone())
                        .collect();
                    let expected = ["host_name", "peer_name"]
                        .map(|key| self.inputs[key].as_str().unwrap_or_default().to_string());
                    ensure!(
                        expected
                            .iter()
                            .all(|name| names.iter().filter(|row| *row == name).count() == 1),
                        "Diplomacy rows {names:?} do not name each human by its own handle {expected:?}"
                    );
                    self.route.push(
                        json!({"frame":frame,"action":"Tab","dialog":0x73,"row_names":names}),
                    );
                    self.phase = LanPhase::Settle(2);
                    return Ok(());
                }
                let choice = match self.target {
                    LanTarget::HostObserve => Some(crate::ui::shell::abort::AbortButton::Secondary),
                    LanTarget::HostObserveOffered => None,
                    _ => Some(crate::ui::shell::abort::AbortButton::Leave),
                };
                self.abort_input = Some(abort_return::AbortReturnInput::begin(
                    host,
                    &mut self.route,
                    frame,
                    abort_return::AbortGoal::Choose(choice),
                    true,
                )?);
                self.phase = LanPhase::AbortInput;
            }
            LanPhase::AbortInput => {
                if self
                    .abort_input
                    .as_mut()
                    .context("LAN abort input")?
                    .after_present(host, &mut self.route, frame)?
                {
                    self.phase = match self.target {
                        LanTarget::HostObserve => LanPhase::Observing,
                        LanTarget::HostObserveOffered => {
                            let owners = host.owners();
                            let rules = active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            );
                            let layout = crate::app::input::abort::current_abort_layout(
                                owners.platform,
                                owners.renderer,
                                owners.frontend.chrome.screen(),
                                owners.match_state.sim_runtime,
                                owners.match_state.match_presentation,
                                owners.match_state.menus,
                                rules,
                                owners.settings,
                            )
                            .context("B6 geometry")?;
                            ensure!(
                                layout.secondary_kind
                                    == crate::ui::shell::abort::AbortSecondary::Observe,
                                "three live humans were not offered Observe"
                            );
                            LanPhase::Settle(2)
                        }
                        _ => LanPhase::Leaving,
                    };
                }
            }
            LanPhase::Observing => {
                let defeated = {
                    let owners = host.owners();
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("Observe lost its installed runtime")?
                        .simulation;
                    ensure!(
                        owners.match_state.scenario_exit.is_none() && !sim.quit_requested(),
                        "Observe ended the match"
                    );
                    if sim.local_player_defeated() {
                        let tick = sim.session().tick();
                        let destructs_pending =
                            sim.pending_command_snapshot().iter().any(|command| {
                                matches!(command.payload, crate::sim::command::Command::Destruct)
                            });
                        ensure!(!destructs_pending, "defeat preceded the DESTRUCT execution");
                        // MPlayer_Defeated's local line (4FC271..4FC2DB) names the
                        // House by its own +0x1602A, the host's handle.
                        let template = owners
                            .strings
                            .label("TXT_PLAYER_DEFEATED", "TXT_PLAYER_DEFEATED");
                        let line = crate::assets::csf_file::format_csf(
                            &template,
                            &[crate::assets::csf_file::CsfArg::Str(
                                self.inputs["host_name"].as_str().unwrap_or_default(),
                            )],
                        );
                        let rows: Vec<String> = owners
                            .match_state
                            .messages
                            .list()
                            .messages()
                            .iter()
                            .map(|message| message.text.clone())
                            .collect();
                        let squash = |text: &str| text.split_whitespace().collect::<String>();
                        ensure!(
                            rows.iter().any(|row| squash(row) == squash(&line)),
                            "the local defeat line {line:?} is missing from {rows:?}"
                        );
                        self.route.push(
                            json!({"frame":frame,"action":"local House defeated after DESTRUCT",
                            "tick":tick,"latch":owners.match_state.menus.modal_latch(),
                            "message_rows":rows}),
                        );
                        true
                    } else {
                        false
                    }
                };
                if defeated {
                    self.abort_input = Some(abort_return::AbortReturnInput::begin(
                        host,
                        &mut self.route,
                        frame,
                        abort_return::AbortGoal::Choose(None),
                        true,
                    )?);
                    self.phase = LanPhase::ObservedAbort;
                }
            }
            LanPhase::ObservedAbort => {
                if self
                    .abort_input
                    .as_mut()
                    .context("LAN observed abort input")?
                    .after_present(host, &mut self.route, frame)?
                {
                    let owners = host.owners();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let layout = crate::app::input::abort::current_abort_layout(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        owners.match_state.sim_runtime,
                        owners.match_state.match_presentation,
                        owners.match_state.menus,
                        rules,
                        owners.settings,
                    )
                    .context("B6 geometry after defeat")?;
                    ensure!(
                        layout.secondary_kind == crate::ui::shell::abort::AbortSecondary::Hidden,
                        "a defeated House was offered Observe"
                    );
                    self.phase = LanPhase::Settle(2);
                }
            }
            LanPhase::PeerLeaving { tick } => {
                let peer_name = self.inputs["peer_name"].as_str().unwrap_or_default();
                let (ticked, rows) = {
                    let owners = host.owners();
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("the peer's EXIT lost the runtime")?
                        .simulation;
                    ensure!(
                        owners.match_state.scenario_exit.is_none() && !sim.quit_requested(),
                        "a peer's EXIT ended the local match"
                    );
                    let peer = owners
                        .match_state
                        .session
                        .network_source_owner(1)
                        .and_then(|owner| sim.interner().get(&owner))
                        .context("the peer's House")?;
                    if !sim.houses()[&peer].left_game() {
                        return Ok(());
                    }
                    // Wait a few frames past the execution: the match runs on.
                    if sim.session().tick() < tick + 8 {
                        return Ok(());
                    }
                    ensure!(
                        !sim.houses()[&peer].is_to_die() && !sim.houses()[&peer].is_defeated(),
                        "the departed House was killed while the local human is alive"
                    );
                    ensure!(
                        owners
                            .match_state
                            .session
                            .network_connected_source_indices()
                            == [0],
                        "the peer's connection was not dropped"
                    );
                    let template = owners.strings.label("TXT_LEFT_GAME", "TXT_LEFT_GAME");
                    let line = crate::assets::csf_file::format_csf(
                        &template,
                        &[crate::assets::csf_file::CsfArg::Str(peer_name)],
                    );
                    let rows: Vec<String> = owners
                        .match_state
                        .messages
                        .list()
                        .messages()
                        .iter()
                        .map(|message| message.text.clone())
                        .collect();
                    ensure!(
                        rows.iter().filter(|row| **row == line).count() == 1,
                        "the left-game line {line:?} is not in {rows:?} exactly once"
                    );
                    (sim.session().tick(), rows)
                };
                super::super::skirmish::press_diplomacy_tab(host)?;
                {
                    let owners = host.owners();
                    let view = diplomacy_view_of(
                        &owners.frontend,
                        owners.maps,
                        &owners.match_state,
                        owners.shell_rules,
                        owners.strings,
                    );
                    let peer_row = view
                        .rows
                        .iter()
                        .flatten()
                        .find(|row| row.name == peer_name)
                        .context("the peer's Diplomacy row")?;
                    ensure!(
                        peer_row.chat.is_none(),
                        "Diplomacy kept the departed House's chat box"
                    );
                }
                self.route
                    .push(json!({"frame":frame,"action":"peer EXIT executed",
                    "tick":ticked,"message_rows":rows,"connected":[0],"dialog":0x73}));
                self.phase = LanPhase::Settle(2);
            }
            LanPhase::CoopOutcome => {
                let owners = host.owners();
                if !crate::app::input::coop_score::active(
                    owners.frontend.chrome,
                    owners.frontend.scores,
                ) {
                    return Ok(());
                }
                ensure!(
                    owners.frontend.scores.score_page().is_none(),
                    "the co-op exit opened the score dialog"
                );
                let page = owners
                    .frontend
                    .scores
                    .coop_score_page()
                    .context("BC6 page")?;
                let rows: Vec<&str> = page
                    .model
                    .rows
                    .iter()
                    .map(|row| row.name.as_str())
                    .collect();
                let lose = self.target == LanTarget::CoopRetry;
                ensure!(
                    page.victory != lose && page.model.can_continue,
                    "BC6 after the first mission"
                );
                let launch = owners
                    .match_state
                    .session
                    .network_setup()
                    .context("the round roster")?;
                let round = owners
                    .match_state
                    .session
                    .cooperative_round()
                    .context("the round phase")?;
                ensure!(
                    !round.local_ready()
                        && owners
                            .match_state
                            .session
                            .cooperative_round_continue_enabled(),
                    "BC6 opens unready with Continue enabled"
                );
                let next = launch.selected_map_file.clone();
                let first = self
                    .cooperative_first_map
                    .as_deref()
                    .context("the first map")?;
                ensure!(
                    next.as_deref()
                        .is_some_and(|next| next.eq_ignore_ascii_case(first))
                        == lose,
                    "a win selects the next map and a defeat the same one: {first} -> {next:?}"
                );
                self.route
                    .push(json!({"frame":frame,"action":"BC6 opened","rows":rows,
                    "next_map":next,"next_mission":page.model.next_mission,"time":page.model.time,
                    "description":page.model.description}));
                self.phase = if matches!(self.target, LanTarget::CoopNext | LanTarget::CoopRetry) {
                    LanPhase::CoopRound(0)
                } else {
                    LanPhase::Settle(SETTLE_FRAMES)
                };
            }
            LanPhase::CoopRound(step) => {
                use crate::app::match_runtime::session::CooperativeRoundEvent;
                match step {
                    0 => {
                        let point = {
                            let owners = host.owners_mut();
                            let layout = crate::app::input::coop_score::layout(
                                &owners.renderer.gpu,
                                owners.shell_layout.wide(),
                            );
                            let rect = layout
                                .control_rect(crate::ui::coop_score_shell::CONTINUE)
                                .context("Continue rect")?;
                            let point = set_window_pointer_to_rect_center(
                                owners.renderer,
                                owners.frontend.chrome.screen(),
                                owners.match_state.input,
                                rect,
                            );
                            let mut sounds = UiSounds::default();
                            let rules = active_rules(
                                RulesSource::of(
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.chrome.screen(),
                                ),
                                owners.shell_rules,
                                owners.match_state.sim_runtime.rules(),
                            );
                            crate::app::input::coop_score::cursor_moved(
                                owners.renderer,
                                owners.frontend.scores,
                                owners.frontend.multiplayer_shell_runtime,
                                owners.dialogs,
                                owners.shell_layout,
                                owners.match_state.session,
                                owners.match_state.sim_runtime,
                                owners.match_state.input,
                                rules,
                                owners.strings,
                                &mut sounds,
                            );
                            play_ui_sounds(
                                rules,
                                owners.process_assets.audio_catalog(),
                                &mut owners.audio.sfx_player,
                                sounds,
                            );
                            point
                        };
                        entry::coop_score_mouse(host, MouseButton::Left, true);
                        entry::coop_score_mouse(host, MouseButton::Left, false);
                        let owners = host.owners_mut();
                        let requests = owners.match_state.session.take_network_send_requests();
                        ensure!(
                            matches!(
                                requests.as_slice(),
                                [
                                    NetworkSendRequest::CooperativeOptions(_),
                                    NetworkSendRequest::CooperativeReady
                                ]
                            ),
                            "the master's Continue sent {requests:?}"
                        );
                        ensure!(
                            !owners
                                .match_state
                                .session
                                .cooperative_round_continue_enabled(),
                            "Continue stays enabled once ready"
                        );
                        self.route.push(json!({"frame":frame,"action":"BC6 Continue",
                            "point":point,"requests":requests.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>()}));
                    }
                    1 => {
                        entry::coop_service_event(
                            host,
                            CooperativeRoundEvent::PeerReady { source: 1 },
                        )?;
                        let requests = host
                            .owners_mut()
                            .match_state
                            .session
                            .take_network_send_requests();
                        let Some(NetworkSendRequest::CooperativeOptions(options)) = requests.get(1)
                        else {
                            anyhow::bail!("the all-ready sent {requests:?}");
                        };
                        ensure!(
                            requests.first() == Some(&NetworkSendRequest::CooperativeBegin),
                            "the begin must precede the options: {requests:?}"
                        );
                        let ai: Vec<String> = options
                            .opponents
                            .iter()
                            .map(|ai| {
                                format!("{}:{:?}:{}", ai.raw_slot_index, ai.country, ai.color_index)
                            })
                            .collect();
                        self.route.push(json!({"frame":frame,
                            "action":"controlled guest 0x26: begin, +0x68 and 0x0069B8C0",
                            "ai_rows":ai,"ai_count":options.ai_player_count}));
                    }
                    _ => {
                        let seed = host.owners().match_state.session.network_start_seed();
                        entry::coop_service_event(host, CooperativeRoundEvent::Ack { source: 1 })?;
                        let owners = host.owners_mut();
                        let requests = owners.match_state.session.take_network_send_requests();
                        ensure!(
                            requests.contains(&NetworkSendRequest::CooperativeGo),
                            "the master's last ack sent {requests:?}"
                        );
                        ensure!(
                            *owners.frontend.chrome.screen() == GameScreen::Loading,
                            "the go did not start loading"
                        );
                        ensure!(
                            owners.match_state.session.network_start_seed() == seed,
                            "the continuation changed the agreed seed"
                        );
                        self.route.push(json!({"frame":frame,
                            "action":"controlled guest 0x23: go and the next mission's load",
                            "seed":seed,"max_ahead_frames":owners.match_state.session.network_max_ahead_frames(),
                            "map":owners.match_state.session.network_setup().and_then(|launch| launch.selected_map_file.clone())}));
                        self.phase = LanPhase::CoopNextLoading;
                        return Ok(());
                    }
                }
                self.phase = LanPhase::CoopRound(step + 1);
            }
            LanPhase::CoopNextLoading => {}
            LanPhase::ScoreWait => {
                let owners = host.owners();
                if rendered != PresentedShell::Score
                    || !super::super::score::reveals_settled(&owners.frontend)
                {
                    return Ok(());
                }
                let page = owners
                    .frontend
                    .scores
                    .score_page()
                    .context("the score dialog has no page")?;
                ensure!(
                    page.model.title_key == "GUI:MultiplayerScore",
                    "LAN score title {}",
                    page.model.title_key
                );
                let names: Vec<&str> = page
                    .model
                    .rows
                    .iter()
                    .map(|row| row.name.as_str())
                    .collect();
                let mut expected = [
                    self.inputs["host_name"].as_str().unwrap_or_default(),
                    self.inputs["peer_name"].as_str().unwrap_or_default(),
                ];
                let mut sorted = names.clone();
                sorted.sort_unstable();
                expected.sort_unstable();
                ensure!(sorted == expected, "LAN score rows {names:?}");
                self.route
                    .push(json!({"frame":frame,"action":"score dialog 0x108",
                    "title":page.model.title_key,"rows":names}));
                self.phase = LanPhase::Settle(SETTLE_FRAMES);
            }
            LanPhase::Leaving => {
                let owners = host.owners();
                if owners.match_state.scenario_exit.is_some() && !self.observed_exit_cascade {
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("EXIT runtime")?
                        .simulation;
                    ensure!(
                        sim.quit_requested()
                            && owners.match_state.scenario_outcome.is_none()
                            && !sim.pending_command_snapshot().iter().any(|command| matches!(
                                command.payload,
                                crate::sim::command::Command::ExitMatch
                            )),
                        "LAN return began before local queued EXIT consumed"
                    );
                    self.route.push(
                        json!({"frame":frame,"action":"EXIT consumed","tick":sim.session().tick()}),
                    );
                    self.observed_exit_cascade = true;
                }
                if rendered == PresentedShell::LanLobby && lobby_settled(&owners.frontend) {
                    ensure!(
                        self.observed_exit_cascade,
                        "LAN returned without executed EXIT cascade"
                    );
                    ensure!(
                        owners.match_state.session_mode() == SessionMode::Lan
                            && !owners.loading.is_loading()
                            && owners.match_state.scenario_exit.is_none()
                            && owners.match_state.menus.in_game_menu()
                                == crate::ui::pause_menu::InGameMenuState::Closed,
                        "LAN abort cleanup incomplete"
                    );
                    // Reuse the same fresh-BB cleanup checks as other session returns.
                    self.phase = LanPhase::Returned;
                }
            }
            LanPhase::RandomMap
                if self
                    .random_map_input
                    .as_mut()
                    .context("random map input")?
                    .after_present(host, frame, &mut self.route)? =>
            {
                let owners = host.owners_mut();
                let launch = owners.match_state.session.network_setup().context("BC")?;
                ensure!(
                    launch.selected_map_file.as_deref().is_some_and(|file| {
                        file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
                    }),
                    "Use Map did not select RandMap.Sed: {:?}",
                    launch.selected_map_file
                );
                let metadata = owners
                    .match_state
                    .session
                    .network_map_metadata()
                    .context("published map metadata")?
                    .clone();
                let root = &owners
                    .config
                    .game_config()
                    .context("retail root")?
                    .paths
                    .ra2_dir;
                let sed = std::fs::read(
                    crate::map::source::random_map_dir(root)
                        .join(crate::map::skirmish_scenarios::RANDMAP_SED),
                )?;
                let ares = owners.process_assets.reads_ares_way();
                let mut options = crate::map::rmg::RmgOptions::default();
                options.apply_sed(&crate::rules::ini_parser::IniFile::from_bytes(&sed)?, ares);
                ensure!(
                    metadata.digest == options.native_digest()
                        && metadata.official
                        && metadata.byte_length == sed.len() as i32,
                    "published random-map metadata {metadata:?} is not the record's"
                );
                ensure!(
                    self.drain_requests(owners.frontend.network_setup_protocol)
                        .contains(&NetworkSetupRequest::PublishOptions),
                    "the random map was not published"
                );
                self.route
                    .push(json!({"frame":frame,"action":"random map committed to BC",
                    "digest":metadata.digest,"name":metadata.display_name,
                    "sed_bytes":sed.len(),"seed":options.seed}));
                self.random_map_committed = true;
                self.phase = LanPhase::Host;
            }
            LanPhase::Chat(step) => self.chat_step(host, frame, step)?,
            LanPhase::Ally(step) => self.ally_step(host, frame, step)?,
            LanPhase::Taunt(step) => self.taunt_step(host, frame, step)?,
            LanPhase::ModernRandomMap(step) => self.modern_random_map(host, frame, step)?,
            LanPhase::Settle(n) if n > 0 => self.phase = LanPhase::Settle(n - 1),
            _ => {}
        }
        Ok(())
    }
    /// The three-player captures: Observe and the alliance, which needs a
    /// House left to fight (Can_Ally 0x005015C2..0x00501638).
    fn observe(&self) -> bool {
        matches!(
            self.target,
            LanTarget::HostObserve | LanTarget::HostObserveOffered | LanTarget::IngameAlly
        )
    }
    fn abort_return(&self) -> bool {
        matches!(
            self.target,
            LanTarget::HostAbortReturn
                | LanTarget::HostDiplomacy
                | LanTarget::HostPeerLeft
                | LanTarget::Score
                | LanTarget::IngameChat
                | LanTarget::IngameTaunt
                | LanTarget::IngameAlly
                | LanTarget::HostRandomMap
                | LanTarget::HostObserve
                | LanTarget::HostObserveOffered
                | LanTarget::GuestAbortReturn
                | LanTarget::LoadingTimeoutReturn
                | LanTarget::CoopResult
                | LanTarget::CoopNext
                | LanTarget::CoopRetry
        )
    }
    pub(super) fn observes_every_frame(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.observes_every_frame())
    }
    pub(super) fn owns_simulation_steps(&self, screen: &GameScreen, sim_runtime: &SimHost) -> bool {
        if let Some(live) = &self.live {
            return live.owns_simulation_steps(sim_runtime);
        }
        self.abort_return() && self.phase == LanPhase::Loading && *screen == GameScreen::InGame
    }
    pub(super) fn ready(
        &self,
        frontend: &ShellFrontendView<'_>,
        loading: &ShellLoadingView<'_>,
        match_state: &ShellMatchView<'_>,
    ) -> Result<bool> {
        if let Some(live) = &self.live {
            return Ok(live.ready());
        }
        if self.phase == LanPhase::CoopNextLoading {
            return Ok(*frontend.chrome.screen() == GameScreen::Loading
                && loading.next_native_frame() == Some(CaptureLoadingFrame::First));
        }
        if self.phase == LanPhase::RemoteProgress {
            ensure!(
                *frontend.chrome.screen() == GameScreen::Loading,
                "remote-progress checkpoint missed loading"
            );
            return Ok(true);
        }

        if self.phase == LanPhase::Loading {
            if self.abort_return() || self.target == LanTarget::RemoteLoadingProgress {
                return Ok(false);
            }
            ensure!(
                match_state.session_mode() == SessionMode::Lan,
                "network handoff became offline"
            );
            return Ok(*frontend.chrome.screen() == GameScreen::Loading
                && loading.next_native_frame() == Some(CaptureLoadingFrame::First));
        }
        Ok(self.phase == LanPhase::Settle(0)
            && frontend.shell_exit.is_none()
            && frontend.chrome.first_paint_slide().is_none())
    }
    pub(super) fn measurement_failure(&self) -> Option<String> {
        self.live.as_ref()?.measurement_failure()
    }

    pub(super) fn receipt(
        &self,
        frontend: &ShellFrontendView<'_>,
        loading: &ShellLoadingView<'_>,
        match_state: &ShellMatchView<'_>,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Result<Value> {
        if let Some(live) = &self.live {
            return live.receipt(frontend, match_state, rules);
        }
        let presentation = loading.network_presentation();
        if self.target == LanTarget::HostObserverGo {
            use crate::render::loading_screen_chrome::LoadingArtVariant;
            let loading = presentation.context("actual network loading presentation")?;
            ensure!(
                loading.atlas_ready
                    && loading.art == Some(LoadingArtVariant::Observer)
                    && loading.local_player_index == 0
                    && loading.participants.len() == 3
                    && loading.participants[0].art == Some(LoadingArtVariant::Observer)
                    && loading.participants[1..].iter().all(
                        |row| row.art.is_some() && row.art != Some(LoadingArtVariant::Observer)
                    ),
                "observer loading art or source order differs from admitted roster"
            );
            ensure!(
                loading.participants[0].label == self.human(true)?.name
                    && loading.participants[1].label == self.human(false)?.name
                    && loading.participants[2].label
                        == self.inputs["observer_peer"]["name"]
                            .as_str()
                            .context("second peer")?,
                "loading painter reordered observer source nodes"
            );
        }
        let presentation = presentation.map(|loading|json!({"local_player_index":loading.local_player_index,
            "art":format!("{:?}",loading.art),"atlas_ready":loading.atlas_ready,
            "participants":loading.participants.iter().map(|row|json!({"label":row.label,"art":format!("{:?}",row.art)})).collect::<Vec<_>>()}));
        Ok(
            json!({"target":format!("{:?}",self.target),"route":self.route,
            "service_boundary":"controlled decoded inputs; no transport/backend claim","session":session_receipt(frontend.chrome.screen(), match_state),"before_handoff":self.admitted,"installed_runtime":self.observed_runtime,"observed_exit_cascade":self.observed_exit_cascade,"loading_presentation":presentation}),
        )
    }
}

#[cfg(all(test, tests_app_shell_capture))]
mod tests {
    use super::*;

    #[test]
    fn capture_write_roots_require_the_exact_isolation_marker() {
        let root = std::env::temp_dir().join(format!(
            "vera-capture-marker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        assert!(LanCapture::marked_root(&root).is_err());
        fs::write(root.join(TRANSFER_ROOT_MARKER), b"not an isolated fixture").unwrap();
        assert!(LanCapture::marked_root(&root).is_err());
        fs::write(
            root.join(TRANSFER_ROOT_MARKER),
            b"VERA20k isolated shell capture fixture\n",
        )
        .unwrap();
        assert_eq!(
            LanCapture::marked_root(&root).unwrap(),
            fs::canonicalize(&root).unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn controlled_setup_values_are_bound_to_original_host_output() {
        let capture = LanCapture::new(LanTarget::Guest);
        assert_eq!(capture.inputs["transfer"]["file"], TRANSFER_FILE);
        let packet = |name: &str| {
            crate::util::base64::base64_decode(
                capture.inputs["packets_base64"][name]
                    .as_str()
                    .expect("captured packet"),
            )
            .expect("captured bytes")
        };
        for (name, kind) in [
            ("acceptance", 7u32),
            ("host_details", 3),
            ("roster", 22),
            ("options", 23),
            ("resolved_roster", 22),
            ("go", 11),
        ] {
            let bytes = packet(name);
            assert_eq!(bytes.len(), 455);
            assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), kind);
        }
        let options = packet("options");
        let fields: Vec<_> = options[47..].split(|byte| *byte == b',').collect();
        for (key, index) in [
            ("seed", 0),
            ("speed", 2),
            ("credits", 3),
            ("units", 4),
            ("capacity", 13),
            ("map_bytes", 15),
        ] {
            assert_eq!(
                capture.inputs["host_options"][key].to_string().as_bytes(),
                fields[index]
            );
        }
        assert_eq!(
            capture.inputs["host_options"]["map"]
                .as_str()
                .unwrap()
                .as_bytes(),
            fields[16]
        );
        assert_eq!(
            capture.inputs["host_options"]["digest"]
                .as_str()
                .unwrap()
                .as_bytes(),
            fields[17].split(|byte| *byte == b':').next().unwrap()
        );
        assert_eq!(
            capture.timing().unwrap(),
            i32::from_le_bytes(packet("go")[47..51].try_into().unwrap())
        );
        assert_eq!(
            capture.inputs["host_options"]["observer_row"]
                .as_u64()
                .unwrap(),
            u32::from_le_bytes(packet("acceptance")[0x57..0x5b].try_into().unwrap()) as u64
        );
    }
}
