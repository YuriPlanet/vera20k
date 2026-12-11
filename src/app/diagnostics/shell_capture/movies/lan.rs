//! Production BB/BC/BD checkpoints. These WRITES LAN/MultiPlayer preferences:
//! use an isolated RA2_DIR. Inputs enter the existing UI/service adapters;
//! MatchSession alone owns accepted participants, setup and loading admission.

use super::*;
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
                if matches!(self.target, LanTarget::BattleHost | LanTarget::BattleGuest) {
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
    fn settle(&mut self, state: &mut AppState) {
        MoviesCapture::restore_neutral_pointer(&state.renderer.gpu, &mut state.match_state.input);
        if state.frontend.chrome.shell_route() == ShellRoute::LanLobby {
            lobby::cursor_moved(state);
        } else if state.frontend.chrome.shell_route() == ShellRoute::NetworkSetup {
            setup_input::cursor_moved(state);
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
    fn publish_setup(&self, state: &mut AppState, launch: SkirmishLaunchSession) -> Result<()> {
        let mut vacancies =
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT];
        vacancies[7] = NetworkVacancy::Closed;
        setup::service_event(
            state,
            NetworkSetupEvent::HostSetup(crate::app::shell_network_setup::HostOptions {
                launch,
                vacancies,
                map_metadata: if self.target == LanTarget::CoopGuest {
                    setup::local_map_metadata(
                        state.config.game_config(),
                        state.maps.catalog(),
                        &state.process_assets,
                        COOP_MAP,
                    )?
                } else {
                    self.map_metadata()?
                },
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
        self.assert_guest_order(&state.match_state.session, true)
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
    fn apply_timing(&mut self, state: &mut AppState, host: bool) -> Result<()> {
        let corpus: Value = super::native_corpus("tools/storage_oracle/lan_lobby.json")?;
        let row = corpus["timing"]
            .as_array()
            .context("native timing corpus")?
            .iter()
            .find(|row| row["name"] == "p2_zero")
            .context("native zero-response timing control")?;
        let response = row["responses"][0].as_u64().context("native response")? as u32;
        let protocol = row["protocol"].as_i64().context("native protocol")? as i32;
        setup::service_event(
            state,
            NetworkSetupEvent::Timing {
                protocol,
                response_times: [response, response],
            },
        )?;
        ensure!(
            state.match_state.session.network_max_ahead_frames()
                == Some(row["max_ahead"].as_i64().context("native timing output")? as i32),
            "native timing control diverged"
        );
        self.route.push(json!({"timing_input": {"native_case":"p2_zero", "host":host, "protocol":protocol, "responses":[response,response]}, "final_max_ahead":state.match_state.session.network_max_ahead_frames()}));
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
    fn cooperative_chooser(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let labels = click_cooperative_mode(state)?;
        self.route
            .push(json!({"frame":frame,"action":"Cooperative clicked in 0x6B","rows":labels}));
        if self.target == LanTarget::CoopChooser {
            self.settle(state);
            return Ok(());
        }
        use_soviet_campaign_row(state, &labels)?;
        self.event(frame, "Soviet campaign row used");
        self.phase = LanPhase::ChooserReturn;
        Ok(())
    }

    /// BC after Use Map on the Soviet row: Cooperative on its first map,
    /// the stage's description, Random countries and the published C0.
    fn assert_cooperative_campaign_used(
        &mut self,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        dialogs: &crate::ui::shell::controller::DialogController,
        shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
        maps: &Maps,
        match_state: &MatchState,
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
        let requests = self.drain_requests(&mut frontend.network_setup_protocol);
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
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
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
    fn guest_receives_campaign(&mut self, state: &mut AppState, frame: u32) -> Result<()> {
        let text = format!(
            "C0,1,0,0,0,0,0,0,0,0,0,0,0,0,0,-1,{},{}",
            encode_name(self.human(true)?.name.as_bytes()),
            encode_name(self.human(false)?.name.as_bytes())
        );
        setup::service_event(state, NetworkSetupEvent::CooperativeCampaign(text.clone()))?;
        let rules = active_rules(
            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let view = setup::view(
            &state.renderer,
            &state.frontend,
            &state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
        )
        .context("BD")?;
        let expected = state.strings.label("NAME:COOPDESC21", "NAME:COOPDESC21");
        ensure!(
            view.cooperative && view.cooperative_description.as_deref() == Some(expected.as_str()),
            "BD lacks the received campaign's description"
        );
        ensure!(
            state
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
    fn modern_random_map(&mut self, state: &mut AppState, frame: u32, step: u8) -> Result<()> {
        let shell = &state.frontend.skirmish_shell_state;
        if step == 2 {
            ensure!(
                shell.saved_seed_browser().is_some(),
                "Save Map opened no browser"
            );
            self.settle(state);
            return Ok(());
        }
        let setup = shell.random_map_setup_modal();
        if state.frontend.shell_exit.is_some()
            || !MoviesCapture::slide_settled(&state.frontend, ShellSlideKind::RandomMap)
            || !setup.is_some_and(|setup| setup.statics.is_terminal())
        {
            return Ok(());
        }
        if self.target == LanTarget::ModernRandomMap {
            self.settle(state);
            return Ok(());
        }
        let generated = setup.is_some_and(|setup| setup.generated && !setup.generating);
        let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
            &state.renderer,
            state.frontend.chrome.screen(),
            state.frontend.chrome.shell_route(),
            &state.frontend.skirmish_shell_state,
        );
        if step == 0 {
            random_map_click(state, centre(layout.rect(0x620)), false);
            self.event(frame, "0x105 Generate Map");
            self.phase = LanPhase::ModernRandomMap(1);
        } else if generated {
            random_map_click(state, centre(layout.rect(0x6C3)), false);
            self.event(frame, "0x105 Save Map");
            self.phase = LanPhase::ModernRandomMap(2);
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
        state: &mut AppState,
        rendered: PresentedShell,
        frame: u32,
    ) -> Result<()> {
        if self.target.live() {
            return self
                .live
                .as_mut()
                .context("live LAN configuration")?
                .after_present(state, rendered, frame);
        }
        if frame % 120 == 0 {
            let rules = active_rules(
                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            log::debug!(
                "LAN capture {:?} frame {frame}: phase={:?} rendered={rendered:?} route={:?} slide={:?} wave={} title_terminal={} main={:?}",
                self.target,
                self.phase,
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.slide_active_shell(),
                state.frontend.chrome.first_paint_slide().is_some(),
                state.frontend.chrome.page_title().is_terminal(),
                MainMenuCaptureSnapshot::from_state(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.match_state,
                    rules,
                    &state.settings,
                ),
            );
        }
        ensure!(
            state.frontend.main_menu.shell_error().is_none(),
            "LAN capture encountered shell fallback"
        );
        if self.abort_return()
            && self.target != LanTarget::LoadingTimeoutReturn
            && self.phase == LanPhase::Loading
            && *state.frontend.chrome.screen() == GameScreen::Loading
        {
            let reports = state
                .match_state
                .session
                .take_network_loading_progress_reports();
            // The local terminal report is display100, including random maps
            // whose raw milestones were halved before publication. A peer
            // loading the same map reports the same terminal value.
            if let Some(&terminal) = reports.iter().find(|percent| **percent >= 100) {
                let local = state
                    .match_state
                    .session
                    .network_setup()
                    .context("frozen loading roster")?
                    .local_player_index;
                let peers = state
                    .match_state
                    .session
                    .network_connected_source_indices()
                    .iter()
                    .copied()
                    .filter(|index| *index != local)
                    .collect::<Vec<_>>();
                for index in &peers {
                    ensure!(
                        state
                            .loading
                            .accept_progress(&state.match_state.session, *index, terminal),
                        "controlled peer completion was refused"
                    );
                }
                self.route.push(json!({"frame":frame,
                    "action":"controlled remote loading completion after actual local report",
                    "sources":peers,"percent":terminal,"reports":reports}));
            }
        }
        if self.target == LanTarget::LoadingTimeoutReturn
            && self.phase == LanPhase::Loading
            && *state.frontend.chrome.screen() == GameScreen::Loading
        {
            let reports = state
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
                state
                    .match_state
                    .session
                    .network_connected_source_indices()
                    .len()
                    == 2,
                "timeout disconnect preceded installed runtime"
            );
        }
        match self.phase {
            LanPhase::Main
                if rendered == PresentedShell::MainMenu
                    && steady_main_menu_capture_ready(
                        MainMenuCaptureSnapshot::from_state(
                            &state.platform,
                            &state.renderer,
                            &state.shell_art,
                            &state.frontend,
                            &state.match_state,
                            active_rules(
                                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            ),
                            &state.settings,
                        )
                        .scaled_as_reference(),
                    )? =>
            {
                App::leave_shell_dialog(
                    state,
                    crate::app::frontend::shell_transition::ShellSlideKind::MainMenu,
                    move |state| {
                        crate::app::App::handle_main_menu_shell_action(
                            state,
                            crate::ui::main_menu_shell::MainMenuShellAction::Network,
                        )
                    },
                );
                ensure!(
                    state.frontend.shell_exit.is_some(),
                    "Network must tear down MainMenu"
                );
                self.event(frame, "MainMenu Network");
                self.phase = LanPhase::Lobby;
            }
            LanPhase::Lobby
                if rendered == PresentedShell::LanLobby && lobby_settled(&state.frontend) =>
            {
                ensure!(
                    state.match_state.session_mode() == SessionMode::Lan
                        && state.match_state.session.network_setup().is_none(),
                    "BB acquired a competing setup"
                );
                let name = self.human(!self.target.guest())?.name;
                let rect = lobby::layout(&state.renderer.gpu, state.shell_layout.wide())
                    .rect(crate::ui::lan_shell::NAME)
                    .unwrap_or_default();
                lobby_click(state, rect);
                lobby::key_press(state, Some(KeyCode::Home), None);
                for _ in 0..32 {
                    lobby::key_press(state, Some(KeyCode::Delete), None);
                }
                lobby::key_press(state, None, Some(&name));
                self.event(frame, "BB native-control name input");
                // Set the real BB checkbox through its native icon hit owner.
                // This also makes repeated captures independent of saved preference.
                let want_observer = self.target.host_observer();
                let current = state.frontend.multiplayer_shell_runtime.lan_observer();
                if current != want_observer
                    || (want_observer
                        && !state
                            .frontend
                            .multiplayer_shell_runtime
                            .lan_create_observer())
                {
                    let rect = lobby::layout(&state.renderer.gpu, state.shell_layout.wide())
                        .rect(crate::ui::lan_shell::OBSERVER_TOGGLE)
                        .unwrap_or_default();
                    lobby_click(state, rect);
                    if want_observer
                        && !state
                            .frontend
                            .multiplayer_shell_runtime
                            .lan_create_observer()
                    {
                        let rect = lobby::layout(&state.renderer.gpu, state.shell_layout.wide())
                            .rect(crate::ui::lan_shell::OBSERVER_TOGGLE)
                            .unwrap_or_default();
                        lobby_click(state, rect);
                    }
                }

                match self.target {
                    LanTarget::Lobby => self.settle(state),
                    LanTarget::Back => {
                        lobby_button(state, crate::ui::lan_shell::BACK)?;
                        // The real click completes before restoring the sealed
                        // cursor required by the returning MainMenu snapshot.
                        MoviesCapture::restore_neutral_pointer(
                            &state.renderer.gpu,
                            &mut state.match_state.input,
                        );
                        self.phase = LanPhase::MainReturn;
                    }
                    LanTarget::Chat => {
                        let rect = lobby::layout(&state.renderer.gpu, state.shell_layout.wide())
                            .rect(crate::ui::lan_shell::CHAT)
                            .unwrap_or_default();
                        lobby_click(state, rect);
                        lobby::key_press(state, None, Some("Hello"));
                        lobby::key_press(state, Some(KeyCode::Enter), None);
                        let requests = state
                            .frontend
                            .lan
                            .as_mut()
                            .context("BB")?
                            .take_service_requests();
                        ensure!(requests.iter().any(|r|matches!(r,LanServiceRequest::Chat{text,..} if text==&"Hello\r\n".encode_utf16().collect::<Vec<_>>())),"native chat Enter payload missing");
                        let incoming = "[ControlledPeer] Hello back"
                            .encode_utf16()
                            .collect::<Vec<_>>();
                        let rules = active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        lobby::append_chat(
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &state.match_state,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            LanChatLine {
                                text: incoming.clone(),
                                color: 0x0000_F0F0,
                            },
                        );
                        ensure!(
                            state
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
                        self.settle(state);
                    }
                    target if target.guest() || target == LanTarget::Discovery => {
                        let mut sounds = UiSounds::default();
                        let rules_source =
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
                        lobby::service_event(
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &mut state.match_state,
                            rules_source,
                            &state.shell_rules,
                            &state.process_assets,
                            &state.strings,
                            &mut sounds,
                            LanServiceEvent::Games(vec![LanGameRow {
                                id: 1,
                                name: self.human(true)?.name,
                                open: true,
                            }]),
                        );
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            ),
                            state.process_assets.audio_catalog(),
                            &mut state.audio.sfx_player,
                            sounds,
                        );
                        // The second row: 26 pixels down at 800x600.
                        let layout = lobby::layout(&state.renderer.gpu, state.shell_layout.wide());
                        let rect = layout.rect(crate::ui::lan_shell::GAMES).unwrap_or_default();
                        let down = (26.0 * layout.page.scale.factor()).round() as i32;
                        lobby_click(state, RectPx::new(rect.x + 8, rect.y + down, 4, 4));
                        let mut sounds = UiSounds::default();
                        let rules_source =
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
                        lobby::service_event(
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &mut state.match_state,
                            rules_source,
                            &state.shell_rules,
                            &state.process_assets,
                            &state.strings,
                            &mut sounds,
                            LanServiceEvent::Players {
                                game_id: Some(1),
                                players: vec![LanPlayerRow {
                                    name: self.human(true)?.name,
                                    color: None,
                                    side_icon: None,
                                    host: true,
                                    accepted: true,
                                }],
                            },
                        );
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            ),
                            state.process_assets.audio_catalog(),
                            &mut state.audio.sfx_player,
                            sounds,
                        );
                        ensure!(
                            state
                                .frontend
                                .lan
                                .as_ref()
                                .and_then(|r| r.lobby().selected_game())
                                .is_some_and(|g| g.id == 1),
                            "real game row selection failed"
                        );
                        if target == LanTarget::Discovery {
                            self.settle(state);
                        } else {
                            self.join_requested_at = Some(Instant::now());
                            lobby_button(state, crate::ui::lan_shell::JOIN)?;
                            self.phase = LanPhase::Join;
                        }
                    }
                    LanTarget::ModernCreate => {
                        lobby_button(state, crate::ui::lan_shell::CREATE)?;
                        ensure!(
                            (state.frontend.lan.as_ref()).is_some_and(|lan| lan.creating()),
                            "New did not open Create Game"
                        );
                        self.settle(state);
                    }
                    target if target.modern() => {
                        create_lan_game(state)?;
                        self.phase = LanPhase::Host;
                    }
                    _ => {
                        lobby_button(state, crate::ui::lan_shell::CREATE)?;
                        self.phase = LanPhase::Host;
                    }
                }
            }
            LanPhase::Join => {
                let runtime = state.frontend.lan.as_mut().context("pending join BB")?;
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
                    let mut sounds = UiSounds::default();
                    let rules_source =
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
                    lobby::service_event(
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut sounds,
                        LanServiceEvent::JoinDenied {
                            game_id: 1,
                            reason: 1,
                        },
                    );
                    play_ui_sounds(
                        active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    self.event(frame, "controlled type8 reason1 after real Join");
                    self.phase = LanPhase::JoinDenied;
                    return Ok(());
                }
                let step = lobby::join_accepted(
                    &mut state.frontend,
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
                );
                if let Some(step) = step {
                    App::apply_step(state, step);
                }
                self.event(frame, "controlled type7 acceptance after real Join");
                self.phase = LanPhase::Guest;
            }
            LanPhase::JoinDenied if rendered == PresentedShell::LanLobby => {
                let runtime = state.frontend.lan.as_ref().context("denied BB")?;
                ensure!(
                    runtime.pending_game().is_none()
                        && runtime.modal() == Some("TXT_GAME_FULL")
                        && runtime.lobby().enabled
                        && runtime.lobby().selection_enabled,
                    "native join denial did not release pending request and open CE"
                );
                if self.target == LanTarget::JoinDenied {
                    self.settle(state);
                } else {
                    lobby::key_press(state, Some(KeyCode::Enter), None);
                    self.phase = LanPhase::JoinRecovered;
                }
            }
            LanPhase::JoinTimeout if rendered == PresentedShell::LanLobby => {
                let runtime = state.frontend.lan.as_ref().context("timed join BB")?;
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
                if rendered == PresentedShell::LanLobby && lobby_settled(&state.frontend) =>
            {
                let runtime = state.frontend.lan.as_mut().context("recovered BB")?;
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
                    state.match_state.session.network_setup().is_none()
                        && state.frontend.multiplayer_setup.is_none(),
                    "failed join created an admitted setup"
                );
                self.route.push(json!({"frame":frame,"action":"join returned to enabled BB", "requests":requests.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>()}));
                self.settle(state);
            }
            LanPhase::Host
                if rendered == PresentedShell::NetworkSetup
                    && setup_settled(&state.frontend, &state.shell_layout, true) =>
            {
                self.event(frame, "BC steady");
                if self.target.host_observer() {
                    let launch = state
                        .match_state
                        .session
                        .network_setup()
                        .context("observer BC")?;
                    ensure!(
                        launch.local_player_index == 0
                            && launch.humans[0].raw_slot_index == Some(0)
                            && launch.humans[0].is_observer()
                            && state.match_state.session.network_observer_row() == Some(0),
                        "real BB observer preference did not admit host observer source0/raw0/O0"
                    );
                }

                match self.target {
                    LanTarget::Host | LanTarget::HostObserver | LanTarget::ModernHost => {
                        self.settle(state)
                    }
                    LanTarget::HostBack => {
                        setup_button(state, crate::ui::multiplayer_setup::BACK)?;
                        self.phase = LanPhase::Returned;
                    }
                    LanTarget::HostRandomMap if !self.random_map_committed => {
                        setup_button(state, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.random_map_input = Some(RandomMapInput::new(None));
                        self.phase = LanPhase::RandomMap;
                    }
                    target if target.cooperative_host() && !self.cooperative_committed => {
                        self.offline_selection =
                            Some(offline_selection(&state.frontend.skirmish_shell_state));
                        setup_button(state, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.phase = LanPhase::Chooser;
                    }
                    LanTarget::CoopHost => self.settle(state),
                    LanTarget::ChooseMap
                    | LanTarget::ChooseMapCancel
                    | LanTarget::ModernChooseMap
                    | LanTarget::ModernRandomMap
                    | LanTarget::ModernSeedBrowser => {
                        self.offline_selection =
                            Some(offline_selection(&state.frontend.skirmish_shell_state));
                        setup_button(state, crate::ui::multiplayer_setup::CHOOSE_MAP)?;
                        self.phase = LanPhase::Chooser;
                    }
                    LanTarget::HostSettings => {
                        self.drain_requests(&mut state.frontend.network_setup_protocol);
                        let before = state
                            .match_state
                            .session
                            .network_setup()
                            .context("BC")?
                            .options
                            .short_game;
                        let rules = active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        let layout = setup_input::layout(
                            &state.renderer,
                            &state.frontend,
                            &state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &state.match_state,
                            rules,
                            &state.process_assets,
                            &state.strings,
                        );
                        let icon = crate::ui::skirmish_shell::checkbox_icon_rect(
                            layout.checkboxes[0],
                            layout.page.scale,
                        );
                        setup_click(state, icon);
                        ensure!(
                            state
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
                            self.drain_requests(&mut state.frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::PublishOptions),
                            "checkbox omitted host options publication"
                        );
                        self.event(frame, "BC Short Game checkbox icon clicked");
                        self.phase = LanPhase::SettingsControl(0);
                    }
                    LanTarget::SoloStart => {
                        setup_button(state, crate::ui::multiplayer_setup::START)?;
                        ensure!(
                            state
                                .frontend
                                .multiplayer_setup
                                .as_ref()
                                .context("BC")?
                                .notice
                                .is_none(),
                            "solo start is chat, not modal"
                        );
                        ensure!(
                            !state
                                .frontend
                                .multiplayer_setup
                                .as_ref()
                                .context("BC")?
                                .chat
                                .lines
                                .is_empty(),
                            "solo start lacks native chat warning"
                        );
                        self.settle(state);
                    }
                    _ => {
                        if self.observe() {
                            // Observe needs a third live House; the default
                            // map seats two. Commit a larger one through the
                            // production Use Map owner.
                            let mode_id = state
                                .match_state
                                .session
                                .network_setup()
                                .context("BC")?
                                .mode
                                .id;
                            let index = state
                                .maps
                                .catalog()
                                .shell_maps()
                                .iter()
                                .position(|map| map.player_capacity >= 3)
                                .context("a map for three players")?;
                            crate::app::shell_network_setup::commit_map_selection(
                                state.config.game_config(),
                                &mut state.shell_art,
                                &mut state.frontend,
                                &state.shell_layout,
                                &state.maps,
                                &mut state.match_state,
                                &state.process_assets,
                                mode_id,
                                index,
                                None,
                            )?;
                            let file = state
                                .match_state
                                .session
                                .network_setup()
                                .and_then(|launch| launch.selected_map_file.clone());
                            self.route.push(json!({"frame":frame,
                                "action":"three-player map committed through Use Map","map":file}));
                        }
                        setup::service_event(
                            state,
                            NetworkSetupEvent::ParticipantJoined(self.human(false)?),
                        )?;
                        if self.target == LanTarget::CoopJoin {
                            self.assert_cooperative_join(
                                &mut state.frontend.network_setup_protocol,
                                &state.match_state.session,
                                frame,
                            )?;
                            self.settle(state);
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
                            setup::service_event(
                                state,
                                NetworkSetupEvent::ParticipantJoined(second),
                            )?;
                            setup::service_event(
                                state,
                                NetworkSetupEvent::MapStatus {
                                    index: 2,
                                    status: 1,
                                },
                            )?;
                            let launch = state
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
                            setup::service_event(
                                state,
                                NetworkSetupEvent::PlayerReady {
                                    index: 2,
                                    accepted: true,
                                },
                            )?;
                            let removed = self.human(false)?.name;
                            let before = state
                                .match_state
                                .session
                                .network_setup()
                                .context("three-node BC")?
                                .humans[2]
                                .clone();
                            setup::service_event(
                                state,
                                NetworkSetupEvent::ParticipantLeft { index: 1 },
                            )?;
                            let launch = state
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
                                state.match_state.session.network_player_ready(1)
                                    && state.match_state.session.network_map_status(1) == Some(1),
                                "departure lost surviving peer admission state"
                            );
                            let view = setup::view(
                                &state.renderer,
                                &state.frontend,
                                &state.dialogs,
                                &state.shell_layout,
                                &state.maps,
                                &state.match_state,
                                active_rules(
                                    RulesSource::of(
                                        state.frontend.chrome.shell_route(),
                                        state.frontend.chrome.screen(),
                                    ),
                                    &state.shell_rules,
                                    state.match_state.sim_runtime.rules(),
                                ),
                                &state.process_assets,
                                &state.strings,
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
                                state.frontend.chrome.shell_route() == ShellRoute::NetworkSetup
                                    && state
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
                                "player_left_sound":active_rules(RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()), &state.shell_rules, state.match_state.sim_runtime.rules()).and_then(|rules|rules.general.player_left_sound())}));
                            self.settle(state);
                            return Ok(());
                        }
                        if self.target != LanTarget::HostMissingMap {
                            setup::service_event(
                                state,
                                NetworkSetupEvent::MapStatus {
                                    index: 1,
                                    status: 1,
                                },
                            )?;
                        }
                        setup_button(state, crate::ui::multiplayer_setup::START)?;
                        if self.target == LanTarget::HostMissingMap {
                            self.settle(state);
                        } else {
                            let requests =
                                self.drain_requests(&mut state.frontend.network_setup_protocol);
                            ensure!(
                                requests.contains(&NetworkSetupRequest::RequestAcceptance),
                                "host did not request readiness: {requests:?}; chat {:?}",
                                state
                                    .frontend
                                    .multiplayer_setup
                                    .as_ref()
                                    .map(|setup| &setup.chat.lines)
                            );
                            if self.target == LanTarget::HostReadiness {
                                self.settle(state);
                            } else {
                                self.phase = LanPhase::HostReady;
                            }
                        }
                    }
                }
            }
            LanPhase::HostReady => {
                self.apply_timing(state, true)?;
                setup::service_event(
                    state,
                    NetworkSetupEvent::PlayerReady {
                        index: 1,
                        accepted: true,
                    },
                )?;
                if self.target == LanTarget::HostObserverGo || self.observe() {
                    setup::service_event(
                        state,
                        NetworkSetupEvent::PlayerReady {
                            index: 2,
                            accepted: true,
                        },
                    )?;
                }
                ensure!(
                    *state.frontend.chrome.screen() == GameScreen::MainMenu,
                    "A1 must not auto start"
                );
                setup_button(state, crate::ui::multiplayer_setup::START)?;
                ensure!(
                    self.drain_requests(&mut state.frontend.network_setup_protocol)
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
                        .context("native observer color")? as u8;
                    ensure!(
                        state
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
                self.admitted = Some(session_receipt(state.frontend.chrome.screen(), &state.match_state));
                setup::service_event(state, NetworkSetupEvent::ControlledGoCompleted)?;
                self.phase = LanPhase::Loading;
            }
            LanPhase::SettingsControl(step)
                if rendered == PresentedShell::NetworkSetup
                    && setup_settled(&state.frontend, &state.shell_layout, true) =>
            {
                use crate::ui::multiplayer_setup::{CREDITS, SPEED, SetupColumn, UNITS};
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let view = setup::view(
                    &state.renderer,
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                )
                .context("BC settings view")?;
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let layout = setup_input::layout(
                    &state.renderer,
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                );
                ensure!(!view.locked, "settings driver encountered locked BC");
                if step <= 4 {
                    let candidate = if step < 4 {
                        let column = [
                            SetupColumn::Country,
                            SetupColumn::Color,
                            SetupColumn::Start,
                            SetupColumn::Team,
                        ][usize::from(step)];
                        let row = state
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
                        let launch = state.match_state.session.network_setup();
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
                            (state.match_state.session.network_vacancy(row)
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
                    if let Some((control, index, value)) = candidate {
                        self.drain_requests(&mut state.frontend.network_setup_protocol);
                        let face = layout.control_rect(control).context("combo face")?;
                        let arrow = crate::ui::skirmish_shell::combo_arrow_hit_rect(
                            face,
                            layout.page.scale,
                        );
                        setup_click(state, arrow);
                        ensure!(
                            setup_input::open_list(
                                &state.frontend,
                                &state.dialogs,
                                &state.shell_layout,
                                &state.match_state
                            )
                            .map(|(id, _)| id)
                                == Some(control),
                            "actual combo arrow did not open its popup"
                        );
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
                    self.drain_requests(&mut state.frontend.network_setup_protocol);
                    setup_click(state, RectPx::new(x, y, 1, 1));
                    let options = &state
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
                        !setup_input::slider_held(&state.dialogs),
                        "trackbar capture survived mouse release"
                    );
                    ensure!(
                        self.drain_requests(&mut state.frontend.network_setup_protocol)
                            .contains(&NetworkSetupRequest::PublishOptions),
                        "trackbar omitted options publication"
                    );
                    self.route
                        .push(json!({"frame":frame,"action":"BC trackbar clicked",
                        "control":control,"before":before,"after":actual,"point":[x,y]}));
                    self.phase = LanPhase::SettingsControl(step + 1);
                } else {
                    self.drain_requests(&mut state.frontend.network_setup_protocol);
                    setup_click(state, layout.chat);
                    setup_input::key_press(state, None, Some("Setup ready"));
                    setup_input::key_press(state, Some(KeyCode::Enter), None);
                    let expected = "Setup ready\r\n".encode_utf16().collect::<Vec<_>>();
                    ensure!(
                        self.drain_requests(&mut state.frontend.network_setup_protocol)
                            .contains(&NetworkSetupRequest::Chat(expected)),
                        "BC chat Enter omitted native CRLF service payload"
                    );
                    let chat = &state
                        .frontend
                        .multiplayer_setup
                        .as_ref()
                        .context("BC chat")?
                        .chat;
                    ensure!(
                        crate::app::input::multiplayer_setup::chat_text(
                            &state.frontend,
                            &state.dialogs,
                            &state.shell_layout,
                            &state.match_state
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
                    self.event(frame, "BC chat typed and Enter submitted");
                    self.settle(state);
                }
            }
            LanPhase::SettingsPopup {
                step,
                control,
                index,
                value,
            } if rendered == PresentedShell::NetworkSetup => {
                use crate::ui::multiplayer_setup::SetupColumn;
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let view = setup::view(
                    &state.renderer,
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                )
                .context("presented settings popup")?;
                let open = setup_input::open_list(
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.match_state,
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
                let row_rect = popup.row_rect(index).context("visible popup choice")?;
                setup_click(state, row_rect);
                ensure!(
                    setup_input::open_list(
                        &state.frontend,
                        &state.dialogs,
                        &state.shell_layout,
                        &state.match_state
                    )
                    .is_none(),
                    "choice click did not close popup"
                );
                let (column, row) =
                    SetupColumn::decode(control).context("setup control identity")?;
                let launch = state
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
                        state
                            .match_state
                            .session
                            .network_vacancy(row as u8)
                            .is_none(),
                        "AI row remained vacant"
                    );
                } else {
                    let slot = state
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
                    self.drain_requests(&mut state.frontend.network_setup_protocol)
                        .contains(&NetworkSetupRequest::PublishOptions),
                    "host combo omitted options publication"
                );
                self.phase = LanPhase::SettingsControl(step + 1);
            }
            LanPhase::Guest
                if rendered == PresentedShell::NetworkSetup
                    && setup_settled(&state.frontend, &state.shell_layout, false) =>
            {
                self.assert_guest_order(&state.match_state.session, false)?;
                ensure!(
                    state
                        .match_state
                        .session
                        .network_setup()
                        .context("BD")?
                        .selected_map_file
                        .is_none(),
                    "type7 invented a configured map"
                );
                if self.target == LanTarget::GuestUnconfigured {
                    self.settle(state);
                } else {
                    setup::service_event(
                        state,
                        NetworkSetupEvent::ParticipantJoined(self.human(true)?),
                    )?;
                    self.assert_guest_order(&state.match_state.session, true)?;
                    let launch = self.host_options(
                        &state.maps,
                        &state.match_state.session,
                        &state.process_assets,
                    )?;
                    self.publish_setup(state, launch)?;
                    if self.target == LanTarget::CoopGuest {
                        self.guest_receives_campaign(state, frame)?;
                    }
                    let status = if self.target == LanTarget::NoMap {
                        0
                    } else if self.target.missing_map() {
                        2
                    } else {
                        1
                    };
                    ensure!(
                        state.match_state.session.network_map_status(0) == Some(status),
                        "production map availability did not produce expected K{status}"
                    );
                    let requests = self.drain_requests(&mut state.frontend.network_setup_protocol);
                    ensure!(
                        requests.contains(&NetworkSetupRequest::MapStatus(status)),
                        "production map availability did not publish K{status}"
                    );
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    ensure!(
                        setup::view(
                            &state.renderer,
                            &state.frontend,
                            &state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &state.match_state,
                            rules,
                            &state.process_assets,
                            &state.strings,
                        )
                        .context("configured guest view")?
                        .accept_enabled
                            == (status != 0),
                        "map availability and Accept disagree"
                    );
                    self.event(
                        frame,
                        "controlled host metadata; actual production local map availability",
                    );
                    self.phase = LanPhase::Configured;
                }
            }
            LanPhase::Configured if setup_settled(&state.frontend, &state.shell_layout, false) => match self.target {
                LanTarget::Guest
                | LanTarget::CoopGuest
                | LanTarget::NoMap
                | LanTarget::TransferEligible => self.settle(state),
                LanTarget::StartPrompt | LanTarget::StartPromptAccepted => {
                    self.drain_requests(&mut state.frontend.network_setup_protocol);
                    setup::service_event(state, NetworkSetupEvent::StartPrompt)?;
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let view = setup::view(
                        &state.renderer,
                        &state.frontend,
                        &state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                    )
                    .context("prompted BD")?;
                    ensure!(
                        view.start_requested
                            && view.accept_enabled
                            && !state.match_state.session.network_player_ready(0),
                        "host Start prompt changed readiness or omitted the eligible button prompt"
                    );
                    let expected = state
                        .strings
                        .label("GUI:HostGameStartJoiner", "GUI:HostGameStartJoiner");
                    let actual = state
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
                        self.drain_requests(&mut state.frontend.network_setup_protocol)
                            .is_empty(),
                        "host prompt emitted readiness before Accept"
                    );
                    self.phase = LanPhase::Prompt(Instant::now());
                }
                LanTarget::Kick | LanTarget::HostLeft | LanTarget::ModernHostLeft => {
                    setup::service_event(
                        state,
                        if self.target == LanTarget::Kick {
                            NetworkSetupEvent::Kicked
                        } else {
                            NetworkSetupEvent::HostLeft
                        },
                    )?;
                    self.phase = LanPhase::Returned;
                }
                _ => {
                    self.drain_requests(&mut state.frontend.network_setup_protocol);
                    setup_button(state, crate::ui::multiplayer_setup::ACCEPT)?;
                    ensure!(
                        self.drain_requests(&mut state.frontend.network_setup_protocol)
                            .contains(&NetworkSetupRequest::Ready(true)),
                        "real Accept did not emit A1"
                    );
                    self.phase = LanPhase::Accepted;
                }
            },
            LanPhase::Prompt(started)
                if rendered == PresentedShell::NetworkSetup
                    && setup_settled(&state.frontend, &state.shell_layout, false)
                    && started.elapsed() >= Duration::from_millis(1100) =>
            {
                // Let the production renderer advance its own one-second
                // native Accept flash timer; never set its private phase.
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let view = setup::view(
                    &state.renderer,
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                )
                .context("presented prompt")?;
                ensure!(
                    view.start_requested && view.accept_enabled,
                    "prompt disappeared before presentation"
                );
                self.event(frame, "prompted BD presented with real flash timer");
                if self.target == LanTarget::StartPrompt {
                    self.settle(state);
                } else {
                    setup_button(state, crate::ui::multiplayer_setup::ACCEPT)?;
                    let requests = self.drain_requests(&mut state.frontend.network_setup_protocol);
                    ensure!(
                        requests == vec![NetworkSetupRequest::Ready(true)],
                        "prompted real Accept must emit exactly one A1"
                    );
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let view = setup::view(
                        &state.renderer,
                        &state.frontend,
                        &state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                    )
                    .context("accepted BD")?;
                    ensure!(
                        !view.start_requested && !view.accept_enabled,
                        "Accept retained prompt or remained eligible"
                    );
                    self.phase = LanPhase::Accepted;
                }
            }
            LanPhase::Accepted => {
                ensure!(
                    state.match_state.session.network_player_ready(0),
                    "A1 not owned by session"
                );
                match self.target {
                    LanTarget::Accepted | LanTarget::StartPromptAccepted => self.settle(state),
                    LanTarget::ColorChange => {
                        let mut launch = self.host_options(
                            &state.maps,
                            &state.match_state.session,
                            &state.process_assets,
                        )?;
                        launch.humans[1].slot.color_index = 3;
                        self.publish_setup(state, launch)?;
                        ensure!(
                            state.match_state.session.network_player_ready(0),
                            "color-only update cleared A1"
                        );
                        ensure!(
                            !self
                                .drain_requests(&mut state.frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::Ready(false)),
                            "color-only update emitted A0"
                        );
                        self.settle(state);
                    }
                    LanTarget::HostChange => {
                        let mut launch = self.host_options(
                            &state.maps,
                            &state.match_state.session,
                            &state.process_assets,
                        )?;
                        launch.options.starting_credits = self.inputs["changed_credits"]
                            .as_i64()
                            .context("declared credits")?
                            as i32;
                        self.publish_setup(state, launch)?;
                        ensure!(
                            !state.match_state.session.network_player_ready(0),
                            "material change failed to clear readiness"
                        );
                        ensure!(
                            self.drain_requests(&mut state.frontend.network_setup_protocol)
                                .iter()
                                .filter(|request| **request == NetworkSetupRequest::Ready(false))
                                .count()
                                == 1,
                            "material change must emit exactly one A0"
                        );
                        self.settle(state);
                    }
                    _ => {
                        setup::service_event(
                            state,
                            NetworkSetupEvent::HostGo {
                                agreed_seed: self.seed()?,
                                max_ahead_frames: self.timing()?,
                            },
                        )?;
                        ensure!(
                            self.drain_requests(&mut state.frontend.network_setup_protocol)
                                .contains(&NetworkSetupRequest::PrepareMapForHandoff {
                                    received_budget: self.timing()?
                                }),
                            "GO bypassed map service"
                        );
                        self.admitted =
                            Some(session_receipt(state.frontend.chrome.screen(), &state.match_state));
                        self.apply_timing(state, false)?;
                        if matches!(
                            self.target,
                            LanTarget::GuestGo
                                | LanTarget::GuestAbortReturn
                                | LanTarget::RemoteLoadingProgress
                        ) {
                            setup::service_event(state, NetworkSetupEvent::ControlledGoCompleted)?;
                            self.phase = LanPhase::Loading;
                        } else {
                            // The transport's map preparation for GO: the map
                            // is still missing, so the handoff fails.
                            ensure!(
                                setup::prepare_lan_guest_handoff(state).is_err(),
                                "GO prepared a missing map"
                            );
                            self.phase = LanPhase::Notice;
                        }
                    }
                }
            }
            LanPhase::Notice if rendered == PresentedShell::NetworkSetup => {
                ensure!(
                    state
                        .frontend
                        .multiplayer_setup
                        .as_ref()
                        .context("BD")?
                        .notice
                        .is_some(),
                    "failed GO map lacks CE notice"
                );
                if self.target == LanTarget::GoMapFailureReturn {
                    setup_input::key_press(state, Some(KeyCode::Enter), None);
                    self.phase = LanPhase::Returned;
                } else {
                    self.settle(state);
                }
            }
            LanPhase::Chooser
                if rendered == PresentedShell::NetworkSetup
                    && MoviesCapture::slide_settled(&state.frontend, ShellSlideKind::ChooseMap)
                    && state
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .as_ref()
                        .is_some_and(|modal| modal.statics.is_terminal()) =>
            {
                ensure!(
                    state
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .is_some(),
                    "chooser not active"
                );
                ensure!(
                    self.offline_selection
                        == Some(offline_selection(&state.frontend.skirmish_shell_state)),
                    "LAN Choose Map wrote the offline Skirmish selection"
                );
                if self.target.cooperative_host() {
                    self.cooperative_chooser(state, frame)?;
                } else if matches!(
                    self.target,
                    LanTarget::ChooseMap | LanTarget::ModernChooseMap
                ) {
                    self.settle(state);
                } else if self.target.modern() {
                    let layout = crate::app::frontend::shell_layout::choose_map_layout(
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        state.frontend.chrome.shell_route(),
                        &state.frontend.skirmish_shell_state,
                    );
                    random_map_click(state, centre(layout.rect(0x583)), true);
                    ensure!(
                        state.frontend.shell_exit.is_some(),
                        "Create Random Map did not close the chooser"
                    );
                    self.event(frame, "chooser Create Random Map");
                    self.phase = LanPhase::ModernRandomMap(0);
                } else {
                    state.match_state.input.set_cursor_position(720., 556.);
                    let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                        state.frontend.network_setup_protocol.as_ref(),
                    );
                    let mut sounds = UiSounds::default();
                    let (pressed, leave) = crate::app::shell_skirmish::handle_choose_map_modal_mouse_down(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        App::apply_choose_map_leave(state, leave);
                    }
                    ensure!(pressed, "chooser Cancel press rejected");
                    let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                        state.frontend.network_setup_protocol.as_ref(),
                    );
                    let mut sounds = UiSounds::default();
                    let leave = crate::app::shell_skirmish::handle_choose_map_modal_mouse_up(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        App::apply_choose_map_leave(state, leave);
                    }
                    self.phase = LanPhase::ChooserReturn;
                }
            }
            LanPhase::ChooserReturn
                if rendered == PresentedShell::NetworkSetup
                    && setup_settled(&state.frontend, &state.shell_layout, true) =>
            {
                ensure!(
                    state
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .is_none(),
                    "chooser survived Cancel"
                );
                ensure!(
                    self.offline_selection
                        == Some(offline_selection(&state.frontend.skirmish_shell_state)),
                    "LAN Choose Map Cancel wrote the offline Skirmish selection"
                );
                if self.target.cooperative_host() {
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    self.assert_cooperative_campaign_used(
                        &state.renderer,
                        &mut state.frontend,
                        &state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.match_state,
                        rules,
                        &state.process_assets,
                        &state.strings,
                        frame,
                    )?;
                    self.cooperative_committed = true;
                    self.phase = LanPhase::Host;
                } else {
                    self.settle(state);
                }
            }
            LanPhase::Returned
                if rendered == PresentedShell::LanLobby && lobby_settled(&state.frontend) =>
            {
                ensure!(
                    state.frontend.multiplayer_setup.is_none()
                        && state.frontend.network_setup_protocol.is_none()
                        && state.match_state.session.network_setup().is_none(),
                    "setup owner survived return"
                );
                let bb = state.frontend.lan.as_ref().context("returned BB")?.lobby();
                ensure!(bb.games.is_empty(), "returned BB retained old games");
                if self.target == LanTarget::ModernHostLeft {
                    let key = "VERA:HostLeftRoomClosed";
                    let expected = state.strings.label(key, key);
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
                self.settle(state);
            }
            LanPhase::MainReturn
                if rendered == PresentedShell::MainMenu
                    && steady_main_menu_capture_ready(MainMenuCaptureSnapshot::from_state(
                        &state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.match_state,
                        active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        &state.settings,
                    ))? =>
            {
                ensure!(
                    state.frontend.lan.is_none()
                        && state.match_state.session_mode() != SessionMode::Lan,
                    "LAN survived MainMenu return"
                );
                self.settle(state);
            }
            LanPhase::Loading
                if *state.frontend.chrome.screen() == GameScreen::Loading
                    && self.target == LanTarget::RemoteLoadingProgress
                    && crate::app::loading::pump::next_native_loading_frame(&state.loading)
                        == Some(crate::app::loading::pump::NextLoadingFrame::First) =>
            {
                // The original renderer has now created its immutable source
                // rows. Supply only the remote service milestone, never local progress.
                ensure!(
                    state
                        .loading
                        .accept_progress(&state.match_state.session, 1, 50),
                    "remote loading service input refused"
                );
                ensure!(
                    !state
                        .loading
                        .accept_progress(&state.match_state.session, 0, 50),
                    "local loading progress accepted remote input"
                );
                self.event(
                    frame,
                    "controlled remote source1 progress50; local source0 untouched",
                );
                self.phase = LanPhase::RemoteProgress;
            }
            LanPhase::Loading
                if *state.frontend.chrome.screen() == GameScreen::InGame && self.abort_return() =>
            {
                ensure!(
                    state.match_state.session_mode() == SessionMode::Lan,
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
                    let launch = state
                        .match_state
                        .session
                        .network_setup()
                        .context("frozen launch after timeout")?;
                    let local = launch.local_player_index;
                    ensure!(
                        launch.humans.len() == 2
                            && state.match_state.session.network_connected_source_indices()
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
                    let sim = &state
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
                    let template = state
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
                        state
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
                        "connected_sources":state.match_state.session.network_connected_source_indices(),
                        "disconnected_source":peer,"mapped_house":peer_slot.owner_name,"pending_flag_to_die":true,
                        "message_rows":state.match_state.messages.list().messages().iter().map(|message|&message.text).collect::<Vec<_>>()}));
                }
                let sim = &state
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
                    "map":sim.session().map_name(),"host":state.match_state.session.host()}));
                if self.target.cooperative_continuation() {
                    let runtime = state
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
                    queue_peer_command(
                        &mut state.match_state,
                        1,
                        crate::sim::command::Command::ExitMatch,
                    )?;
                    let tick = sim_tick(&state.match_state.sim_runtime)?;
                    self.route
                        .push(json!({"frame":frame,"action":"controlled peer EXIT","tick":tick}));
                    self.phase = LanPhase::PeerLeaving { tick };
                    return Ok(());
                }
                if self.target == LanTarget::Score {
                    let peer = state
                        .match_state
                        .session
                        .network_source_owner(1)
                        .context("the peer's House")?;
                    let sim = &mut state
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
                    let runtime = state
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
                    return self.chat_step(state, frame, 0);
                }
                if self.target == LanTarget::IngameAlly {
                    self.phase = LanPhase::Ally(0);
                    return self.ally_step(state, frame, 0);
                }
                if self.target == LanTarget::IngameTaunt {
                    self.phase = LanPhase::Taunt(0);
                    return self.taunt_step(state, frame, 0);
                }
                if self.target == LanTarget::HostDiplomacy {
                    super::super::skirmish::press_diplomacy_tab(state)?;
                    let view = diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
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
                    state,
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
                    .after_present(state, &mut self.route, frame)?
                {
                    self.phase = match self.target {
                        LanTarget::HostObserve => LanPhase::Observing,
                        LanTarget::HostObserveOffered => {
                            let rules = active_rules(
                                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            );
                            let layout = crate::app::input::abort::current_abort_layout(
                                &state.platform,
                                &state.renderer,
                                state.frontend.chrome.screen(),
                                &state.match_state.sim_runtime,
                                &state.match_state.match_presentation,
                                &state.match_state.menus,
                                rules,
                                &state.settings,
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
                let sim = &state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .context("Observe lost its installed runtime")?
                    .simulation;
                ensure!(
                    state.match_state.scenario_exit.is_none() && !sim.quit_requested(),
                    "Observe ended the match"
                );
                if sim.local_player_defeated() {
                    let tick = sim.session().tick();
                    let destructs_pending = sim.pending_command_snapshot().iter().any(|command| {
                        matches!(command.payload, crate::sim::command::Command::Destruct)
                    });
                    ensure!(!destructs_pending, "defeat preceded the DESTRUCT execution");
                    // MPlayer_Defeated's local line (4FC271..4FC2DB) names the
                    // House by its own +0x1602A, the host's handle.
                    let template = state
                        .strings
                        .label("TXT_PLAYER_DEFEATED", "TXT_PLAYER_DEFEATED");
                    let line = crate::assets::csf_file::format_csf(
                        &template,
                        &[crate::assets::csf_file::CsfArg::Str(
                            self.inputs["host_name"].as_str().unwrap_or_default(),
                        )],
                    );
                    let rows: Vec<String> = state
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
                        "tick":tick,"latch":state.match_state.menus.modal_latch(),
                        "message_rows":rows}),
                    );
                    self.abort_input = Some(abort_return::AbortReturnInput::begin(
                        state,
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
                    .after_present(state, &mut self.route, frame)?
                {
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let layout = crate::app::input::abort::current_abort_layout(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        &state.match_state.sim_runtime,
                        &state.match_state.match_presentation,
                        &state.match_state.menus,
                        rules,
                        &state.settings,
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
                let sim = &state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .context("the peer's EXIT lost the runtime")?
                    .simulation;
                ensure!(
                    state.match_state.scenario_exit.is_none() && !sim.quit_requested(),
                    "a peer's EXIT ended the local match"
                );
                let peer_name = self.inputs["peer_name"].as_str().unwrap_or_default();
                let peer = state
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
                    state.match_state.session.network_connected_source_indices() == [0],
                    "the peer's connection was not dropped"
                );
                let template = state.strings.label("TXT_LEFT_GAME", "TXT_LEFT_GAME");
                let line = crate::assets::csf_file::format_csf(
                    &template,
                    &[crate::assets::csf_file::CsfArg::Str(peer_name)],
                );
                let rows: Vec<String> = state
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
                let ticked = sim.session().tick();
                super::super::skirmish::press_diplomacy_tab(state)?;
                let view = diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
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
                self.route
                    .push(json!({"frame":frame,"action":"peer EXIT executed",
                    "tick":ticked,"message_rows":rows,"connected":[0],"dialog":0x73}));
                self.phase = LanPhase::Settle(2);
            }
            LanPhase::CoopOutcome => {
                if !crate::app::input::coop_score::active(
                    &state.frontend.chrome,
                    &state.frontend.scores,
                ) {
                    return Ok(());
                }
                ensure!(
                    state.frontend.scores.score_page().is_none(),
                    "the co-op exit opened the score dialog"
                );
                let page = state
                    .frontend
                    .scores.coop_score_page()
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
                let launch = state
                    .match_state
                    .session
                    .network_setup()
                    .context("the round roster")?;
                let round = state
                    .match_state
                    .session
                    .cooperative_round()
                    .context("the round phase")?;
                ensure!(
                    !round.local_ready()
                        && state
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
                        let layout = crate::app::input::coop_score::layout(
                            &state.renderer.gpu,
                            state.shell_layout.wide(),
                        );
                        let rect = layout
                            .control_rect(crate::ui::coop_score_shell::CONTINUE)
                            .context("Continue rect")?;
                        let point = set_window_pointer_to_rect_center(
                            &state.renderer,
                            state.frontend.chrome.screen(),
                            &mut state.match_state.input,
                            rect,
                        );
                        let mut sounds = UiSounds::default();
                        let rules = active_rules(
                            RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        crate::app::input::coop_score::cursor_moved(
                            &state.renderer,
                            &state.frontend.scores,
                            &state.frontend.multiplayer_shell_runtime,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.match_state.session,
                            &state.match_state.sim_runtime,
                            &state.match_state.input,
                            rules,
                            &state.strings,
                            &mut sounds,
                        );
                        play_ui_sounds(
                            active_rules(
                                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            ),
                            state.process_assets.audio_catalog(),
                            &mut state.audio.sfx_player,
                            sounds,
                        );
                        crate::app::online_driver::coop_score_mouse(
                            state,
                            MouseButton::Left,
                            true,
                        );
                        crate::app::online_driver::coop_score_mouse(
                            state,
                            MouseButton::Left,
                            false,
                        );
                        let requests = state.match_state.session.take_network_send_requests();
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
                            !state
                                .match_state
                                .session
                                .cooperative_round_continue_enabled(),
                            "Continue stays enabled once ready"
                        );
                        self.route.push(json!({"frame":frame,"action":"BC6 Continue",
                            "point":point,"requests":requests.iter().map(|r|format!("{r:?}")).collect::<Vec<_>>()}));
                    }
                    1 => {
                        crate::app::online_driver::coop_service_event(
                            state,
                            CooperativeRoundEvent::PeerReady { source: 1 },
                        )?;
                        let requests = state.match_state.session.take_network_send_requests();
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
                        let seed = state.match_state.session.network_start_seed();
                        crate::app::online_driver::coop_service_event(
                            state,
                            CooperativeRoundEvent::Ack { source: 1 },
                        )?;
                        let requests = state.match_state.session.take_network_send_requests();
                        ensure!(
                            requests.contains(&NetworkSendRequest::CooperativeGo),
                            "the master's last ack sent {requests:?}"
                        );
                        ensure!(
                            *state.frontend.chrome.screen() == GameScreen::Loading,
                            "the go did not start loading"
                        );
                        ensure!(
                            state.match_state.session.network_start_seed() == seed,
                            "the continuation changed the agreed seed"
                        );
                        self.route.push(json!({"frame":frame,
                            "action":"controlled guest 0x23: go and the next mission's load",
                            "seed":seed,"max_ahead_frames":state.match_state.session.network_max_ahead_frames(),
                            "map":state.match_state.session.network_setup().and_then(|launch| launch.selected_map_file.clone())}));
                        self.phase = LanPhase::CoopNextLoading;
                        return Ok(());
                    }
                }
                self.phase = LanPhase::CoopRound(step + 1);
            }
            LanPhase::CoopNextLoading => {}
            LanPhase::ScoreWait => {
                if rendered != PresentedShell::Score
                    || !super::super::score::reveals_settled(&state.frontend)
                {
                    return Ok(());
                }
                let page = state
                    .frontend
                    .scores.score_page()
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
                if state.match_state.scenario_exit.is_some() && !self.observed_exit_cascade {
                    let sim = &state
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("EXIT runtime")?
                        .simulation;
                    ensure!(
                        sim.quit_requested()
                            && state.match_state.scenario_outcome.is_none()
                            && !sim
                                .pending_command_snapshot()
                                .iter()
                                .any(|command| matches!(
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
                if rendered == PresentedShell::LanLobby && lobby_settled(&state.frontend) {
                    ensure!(
                        self.observed_exit_cascade,
                        "LAN returned without executed EXIT cascade"
                    );
                    ensure!(
                        state.match_state.session_mode() == SessionMode::Lan
                            && !state.loading.is_loading()
                            && state.match_state.scenario_exit.is_none()
                            && state.match_state.menus.in_game_menu() == crate::ui::pause_menu::InGameMenuState::Closed,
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
                    .after_present(state, frame, &mut self.route)? =>
            {
                let launch = state.match_state.session.network_setup().context("BC")?;
                ensure!(
                    launch.selected_map_file.as_deref().is_some_and(|file| {
                        file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
                    }),
                    "Use Map did not select RandMap.Sed: {:?}",
                    launch.selected_map_file
                );
                let metadata = state
                    .match_state
                    .session
                    .network_map_metadata()
                    .context("published map metadata")?
                    .clone();
                let root = &state
                    .config
                    .game_config()
                    .context("retail root")?
                    .paths
                    .ra2_dir;
                let sed = std::fs::read(
                    crate::map::source::random_map_dir(root)
                        .join(crate::map::skirmish_scenarios::RANDMAP_SED),
                )?;
                let ares = state.process_assets.reads_ares_way();
                let mut options = crate::map::rmg::RmgOptions::default();
                options.apply_sed(&crate::rules::ini_parser::IniFile::from_bytes(&sed)?, ares);
                ensure!(
                    metadata.digest == options.native_digest()
                        && metadata.official
                        && metadata.byte_length == sed.len() as i32,
                    "published random-map metadata {metadata:?} is not the record's"
                );
                ensure!(
                    self.drain_requests(&mut state.frontend.network_setup_protocol)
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
            LanPhase::Chat(step) => self.chat_step(state, frame, step)?,
            LanPhase::Ally(step) => self.ally_step(state, frame, step)?,
            LanPhase::Taunt(step) => self.taunt_step(state, frame, step)?,
            LanPhase::ModernRandomMap(step) => self.modern_random_map(state, frame, step)?,
            LanPhase::Settle(n) if n > 0 => self.phase = LanPhase::Settle(n - 1),
            _ => {}
        }
        Ok(())
    }
    /// One frame of the alliance capture.
    fn ally_step(&mut self, state: &mut AppState, frame: u32, step: u8) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        let allied = |state: &AppState, asker: usize, other: usize| -> Result<bool> {
            let sim = &state
                .match_state
                .sim_runtime
                .runtime()
                .context("running match")?
                .simulation;
            let order = sim.houses().order();
            Ok(crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(sim.house_alliances()),
                sim.interner(),
                order[asker],
                order[other],
            ))
        };
        let row = |state: &AppState| {
            diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
).rows[1]
                .as_ref()
                .and_then(|row| row.allies)
        };
        match step {
            0 => {
                super::super::skirmish::press_diplomacy_tab(state)?;
                self.phase = LanPhase::Ally(1);
            }
            1 => {
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let layout = diplomacy::layout(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &state.match_state.menus,
                    rules,
                    &state.settings,
                )
                .context("0x73 has no hit geometry")?;
                let before = row(state).context("no Allies box on the peer row")?;
                ensure!(
                    before.enabled && !before.checked && !before.partner,
                    "peer Allies box {before:?}"
                );
                let point = click_in_game(state, layout.control_rect(DiplomacyControl::Allies(1)));
                ensure!(
                    row(state) == Some(before),
                    "the box changed before the event executed"
                );
                // The open dialog runs network-modal frames, which hold the
                // queued event; Return lets it execute.
                let back = click_in_game(state, layout.control_rect(DiplomacyControl::Return));
                self.route
                    .push(json!({"frame":frame,"action":"Allies box pressed, Return",
                    "point":point,"return":back}));
                self.phase = LanPhase::Ally(2);
            }
            2 => {
                if !allied(state, 0, 1)? {
                    return Ok(());
                }
                ensure!(!allied(state, 1, 0)?, "the alliance formed both ways");
                queue_peer_command(
                    &mut state.match_state,
                    1,
                    crate::sim::command::Command::Ally { house_index: 0 },
                )?;
                self.route.push(json!({"frame":frame,
                    "action":"ALLY executed; controlled peer ALLY delivered"}));
                self.phase = LanPhase::Ally(3);
            }
            3 => {
                if !allied(state, 1, 0)? {
                    return Ok(());
                }
                let sim = &state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .context("running match")?
                    .simulation;
                let order = sim.houses().order().to_vec();
                let name = |index: usize| {
                    let rules = active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    crate::app::match_protocol::house_ui::house_ui_name(
                        &state.match_state.sim_runtime,
                        rules,
                        &state.strings,
                        order[index],
                    )
                    .unwrap_or_default()
                };
                let template = state.strings.label("TXT_HAS_ALLIED", "TXT_HAS_ALLIED");
                let line = |a: usize, b: usize| {
                    crate::assets::csf_file::format_csf(
                        &template,
                        &[
                            crate::assets::csf_file::CsfArg::Str(&name(a)),
                            crate::assets::csf_file::CsfArg::Str(&name(b)),
                        ],
                    )
                };
                let rows: Vec<String> = state
                    .match_state
                    .messages
                    .list()
                    .messages()
                    .iter()
                    .map(|message| message.text.clone())
                    .collect();
                let squash = |text: &str| text.split_whitespace().collect::<String>();
                let joined = squash(&rows.concat());
                ensure!(
                    joined.contains(&squash(&line(0, 1))) && joined.contains(&squash(&line(1, 0))),
                    "alliance lines missing: {rows:?}"
                );
                self.route
                    .push(json!({"frame":frame,"action":"mutual alliance","rows":rows}));
                super::super::skirmish::press_diplomacy_tab(state)?;
                self.phase = LanPhase::Ally(4);
            }
            4 => {
                let after = row(state).context("no Allies box")?;
                ensure!(after.checked && after.partner, "mutual box {after:?}");
                self.route
                    .push(json!({"frame":frame,"action":"0x73 reopened",
                    "box":{"checked":after.checked,"partner":after.partner}}));
                self.phase = LanPhase::Settle(2);
            }
            _ => {}
        }
        Ok(())
    }
    /// One frame of the in-battle chat capture.
    fn chat_step(&mut self, state: &mut AppState, frame: u32, step: u8) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        use winit::keyboard::{Key, NamedKey};
        let host = self.inputs["host_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let peer = self.inputs["peer_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let rows = |state: &AppState| -> Vec<String> {
            state
                .match_state
                .messages
                .list()
                .messages()
                .iter()
                .map(|message| message.text.clone())
                .collect()
        };
        match step {
            0 => {
                let color = state
                    .match_state
                    .session
                    .network_setup()
                    .and_then(|launch| launch.humans.get(1))
                    .map(|human| i32::from(human.slot.color_index))
                    .context("the peer's colour")?;
                let mut sounds = UiSounds::default();
                let rules_source =
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
                crate::app::input_driver::chat_receive_packet(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut sounds,
                    &state.settings,
                    &peer,
                    color,
                    "gg",
                );
                play_ui_sounds(
                    active_rules(
                        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
                let received = format!("{peer}:gg");
                ensure!(
                    rows(state).last() == Some(&received),
                    "received line missing: {:?}",
                    rows(state)
                );
                super::super::skirmish::press_diplomacy_tab(state)?;
                self.route
                    .push(json!({"frame":frame,"action":"chat packet received","row":received}));
                self.phase = LanPhase::Chat(1);
            }
            1 => {
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let layout = diplomacy::layout(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &state.match_state.menus,
                    rules,
                    &state.settings,
                )
                .context("0x73 has no hit geometry")?;
                let checked = |state: &AppState| {
                    diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
).rows[1]
                        .as_ref()
                        .and_then(|row| row.chat)
                        .map(|chat| chat.checked)
                };
                ensure!(checked(state) == Some(true), "peer chat box not checked");
                let point = click_in_game(state, layout.control_rect(DiplomacyControl::Chat(1)));
                ensure!(
                    checked(state) == Some(false),
                    "the chat box click left it checked"
                );
                click_in_game(state, layout.control_rect(DiplomacyControl::Return));
                self.route
                    .push(json!({"frame":frame,"action":"peer chat box cleared","point":point}));
                self.phase = LanPhase::Chat(2);
            }
            2 => {
                ensure!(
                    state.match_state.menus.in_game_menu() == crate::ui::pause_menu::InGameMenuState::Closed,
                    "0x73 did not close"
                );
                let line = |state: &mut AppState, open: Key, text: &str, send: bool| {
                    chat_key(state, KeyCode::Enter, &open, None);
                    for ch in text.chars() {
                        let unit = ch.to_string();
                        chat_key(
                            state,
                            KeyCode::KeyA,
                            &Key::Character(unit.as_str().into()),
                            Some(&unit),
                        );
                    }
                    if send {
                        chat_key(state, KeyCode::Enter, &Key::Named(NamedKey::Enter), None);
                    }
                };
                let prefix = crate::assets::csf_file::format_csf(
                    &state.strings.label("TXT_FROM", "TXT_FROM"),
                    &[crate::assets::csf_file::CsfArg::Str(&host)],
                );
                // Enter: the chat-mask set, now empty of connected peers.
                line(state, Key::Named(NamedKey::Enter), "hi", true);
                let requests = state.match_state.session.take_network_send_requests();
                ensure!(
                    !requests
                        .iter()
                        .any(|request| matches!(request, NetworkSendRequest::Chat { .. })),
                    "a line went to a cleared listener: {requests:?}"
                );
                let echo = format!("{host}:hi ");
                ensure!(
                    rows(state).last() == Some(&echo),
                    "local echo missing: {:?}",
                    rows(state)
                );
                // `\`: everyone.
                line(state, Key::Character("\\".into()), "all", true);
                let requests = state.match_state.session.take_network_send_requests();
                ensure!(
                    requests.contains(&NetworkSendRequest::Chat {
                        recipients: vec![1],
                        text: "all ".into(),
                    }),
                    "no chat packet to the peer: {requests:?}"
                );
                // VERA's `/pause`: sent as chat like any line, then answered
                // as a command; a LAN match has no shared pause.
                line(state, Key::Character("\\".into()), "/pause", true);
                let requests = state.match_state.session.take_network_send_requests();
                ensure!(
                    requests.contains(&NetworkSendRequest::Chat {
                        recipients: vec![1],
                        text: "/pause ".into(),
                    }),
                    "/pause did not go out as chat: {requests:?}"
                );
                let shown = rows(state);
                let echo = format!("{host}:/pause ");
                let after = shown
                    .iter()
                    .rposition(|row| *row == echo)
                    .map(|at| shown[at + 1..].concat().replace(' ', ""));
                let answer = crate::i18n::tr("VERA:PauseNotAvailable").replace(' ', "");
                ensure!(
                    after == Some(answer),
                    "/pause echo and answer rows: {shown:?}"
                );
                // Backspace: allies, left open for the frame.
                line(state, Key::Named(NamedKey::Backspace), "typing", false);
                let edit = state
                    .match_state
                    .messages
                    .list()
                    .edit_line()
                    .context("no edit line")?;
                ensure!(
                    edit.text == format!("{prefix}typing"),
                    "edit line {:?}",
                    edit.text
                );
                self.route.push(json!({"frame":frame,"action":"chat lines",
                    "rows":rows(state),"edit":edit.text}));
                // The rows type in at one unit per 16 ms; show them whole.
                self.phase = LanPhase::Settle(60);
            }
            _ => {}
        }
        Ok(())
    }
    /// One frame of the taunt capture.
    fn taunt_step(&mut self, state: &mut AppState, frame: u32, step: u8) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        use winit::keyboard::{Key, NamedKey};
        // Whether a taunt is sounding; `None` without an audio device.
        let playing = |state: &AppState| {
            state
                .audio
                .sfx_player
                .as_ref()
                .map(|sfx| sfx.taunt_stream_busy())
        };
        let taunts = |state: &mut AppState| {
            state
                .match_state
                .session
                .take_network_send_requests()
                .into_iter()
                .filter(|request| matches!(request, NetworkSendRequest::Taunt { .. }))
                .collect::<Vec<_>>()
        };
        match step {
            0 => {
                let country = {
                    let runtime = state.match_state.sim_runtime.runtime().context("match")?;
                    let sim = &runtime.simulation;
                    let local = sim.session().current_house().context("local House")?;
                    let name = sim
                        .houses()
                        .get(&local)
                        .and_then(|house| house.country())
                        .map(|country| sim.interner().resolve(country).to_string())
                        .context("local country")?;
                    runtime
                        .resources
                        .rules
                        .country_index(&name)
                        .context("country index")?
                        .0
                };
                // Taunt_1 is F5 (116) in the install's KeyboardMD.ini.
                chat_key(state, KeyCode::F5, &Key::Named(NamedKey::F5), None);
                let sent = taunts(state);
                let byte = ((country as u8) << 4) | 1;
                ensure!(
                    sent == [NetworkSendRequest::Taunt {
                        recipients: vec![1],
                        byte
                    }],
                    "F5 sent {sent:?}"
                );
                let local = playing(state);
                ensure!(local != Some(false), "the local taunt is not playing");
                chat_key(state, KeyCode::F6, &Key::Named(NamedKey::F6), None);
                let refused = taunts(state);
                ensure!(refused.is_empty(), "the 5 s clock let {refused:?} through");
                self.route
                    .push(json!({"frame":frame,"action":"F5 taunt sent",
                    "byte":byte,"local_playing":local,"second_refused":true}));
                self.phase = LanPhase::Taunt(1);
            }
            1 => {
                crate::app::input::taunt::receive(
                    &state.frontend.multiplayer_shell_runtime,
                    state.match_state.session_mode(),
                    &state.match_state.sim_runtime,
                    &state.process_assets,
                    &mut state.audio,
                    0x82,
                );
                let received = playing(state);
                ensure!(received != Some(false), "the received taunt is not playing");
                super::super::skirmish::press_diplomacy_tab(state)?;
                self.route
                    .push(json!({"frame":frame,"action":"taunt received",
                    "byte":0x82,"playing":received}));
                self.phase = LanPhase::Taunt(2);
            }
            2 => {
                ensure!(
                    diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
).taunts == Some(true),
                    "TauntsOn is not shown checked"
                );
                let rules = active_rules(
                    RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let layout = diplomacy::layout(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &state.match_state.menus,
                    rules,
                    &state.settings,
                )
                .context("0x73 has no hit geometry")?;
                // A press on the caption is outside the 18x18 icon.
                let rect = layout.control_rect(DiplomacyControl::Taunts);
                click_in_game(state, RectPx::new(rect.x + 40, rect.y, rect.w - 40, rect.h));
                ensure!(
                    diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
).taunts == Some(true),
                    "a caption press toggled TauntsOn"
                );
                let point = click_in_game(
                    state,
                    crate::ui::skirmish_shell::checkbox_icon_rect(
                        rect,
                        crate::ui::shell::geom::RETAIL_SCALE,
                    ),
                );
                ensure!(
                    diplomacy_view_of(
    &state.frontend,
    &state.maps,
    &state.match_state,
    &state.shell_rules,
    &state.strings,
).taunts
                        == Some(false),
                    "the TauntsOn icon press left it checked"
                );
                if let Some(sfx) = state.audio.sfx_player.as_mut() {
                    sfx.stop_all();
                }
                crate::app::input::taunt::receive(
                    &state.frontend.multiplayer_shell_runtime,
                    state.match_state.session_mode(),
                    &state.match_state.sim_runtime,
                    &state.process_assets,
                    &mut state.audio,
                    0x83,
                );
                ensure!(
                    playing(state) != Some(true),
                    "a taunt played with TauntsOn cleared"
                );
                // A send past the 5 s clock is refused by the player's own
                // TauntsOn.
                let mode = state.match_state.session_mode();
                crate::app::input::taunt::execute(
                    &mut state.frontend.multiplayer_shell_runtime,
                    mode,
                    &mut state.match_state.session,
                    &state.match_state.sim_runtime,
                    state.match_state.messages.chat(),
                    &state.process_assets,
                    &mut state.audio,
                    2,
                    crate::app::match_runtime::frame_pacer::wall_clock_ms() + 60_000,
                );
                let blocked = taunts(state);
                ensure!(blocked.is_empty(), "TauntsOn off sent {blocked:?}");
                self.route.push(
                    json!({"frame":frame,"action":"TauntsOn cleared","caption_press_ignored":true,"send_refused":true,
                    "point":point,"received_refused":true}),
                );
                self.phase = LanPhase::Settle(2);
            }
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
        frontend: &FrontendState,
        loading: &LoadingScreen,
        match_state: &MatchState,
    ) -> Result<bool> {
        if let Some(live) = &self.live {
            return Ok(live.ready());
        }
        if self.phase == LanPhase::CoopNextLoading {
            return Ok(*frontend.chrome.screen() == GameScreen::Loading
                && crate::app::loading::pump::next_native_loading_frame(loading)
                    == Some(crate::app::loading::pump::NextLoadingFrame::First));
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
                && crate::app::loading::pump::next_native_loading_frame(loading)
                    == Some(crate::app::loading::pump::NextLoadingFrame::First));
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
        frontend: &FrontendState,
        loading: &LoadingScreen,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
    ) -> Result<Value> {
        if let Some(live) = &self.live {
            return live.receipt(frontend, match_state, rules);
        }
        let presentation = crate::app::loading::pump::network_loading_presentation(loading);
        if self.target == LanTarget::HostObserverGo {
            use crate::render::loading_screen_chrome::LoadingArtVariant;
            let loading = presentation
                .as_ref()
                .context("actual network loading presentation")?;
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
/// The retail Cooperative game type.
fn cooperative_mode(
    skirmish_modes: &[SkirmishGameMode],
) -> Result<&crate::skirmish_modes::SkirmishGameMode> {
    skirmish_modes
        .iter()
        .find(|mode| mode.class == crate::skirmish_modes::MpModeClass::Cooperative)
        .context("retail Cooperative mode")
}

/// Click Cooperative in the open chooser's game types; `+0x4C` lists the
/// campaigns, whose labels this returns.
fn click_cooperative_mode(state: &mut AppState) -> Result<Vec<String>> {
    let layout = crate::app::frontend::shell_layout::choose_map_layout(
        &state.renderer,
        state.frontend.chrome.screen(),
        state.frontend.chrome.shell_route(),
        &state.frontend.skirmish_shell_state,
    );
    let mode_id = cooperative_mode(state.maps.modes())?.id;
    let modal = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal()
        .context("chooser")?;
    let row = modal
        .mode_rows()
        .iter()
        .position(|mode| mode.id == mode_id)
        .context("Cooperative listed on the network")?;
    let point = list_row_point(modal.mode_geometry(&layout), row, modal.mode_top_index);
    super::super::skirmish::click_chooser(state, point);
    let modal = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal()
        .context("chooser")?;
    ensure!(
        modal.selected_mode.id == mode_id,
        "the game-type click missed Cooperative"
    );
    let labels = modal.row_labels.clone().context("Cooperative rows")?;
    ensure!(
        labels.first().is_some_and(|label| label.starts_with("1. ")),
        "Cooperative rows lack the first campaign: {labels:?}"
    );
    Ok(labels)
}

/// Select the Soviet campaign row, then Use Map.
fn use_soviet_campaign_row(state: &mut AppState, labels: &[String]) -> Result<()> {
    let row = labels
        .iter()
        .position(|label| label.starts_with("2. "))
        .context("the Soviet campaign row")?;
    use_chooser_row(state, row)
}

/// Selects a Cooperative chooser row and presses Use Map.
fn use_chooser_row(state: &mut AppState, row: usize) -> Result<()> {
    let layout = crate::app::frontend::shell_layout::choose_map_layout(
        &state.renderer,
        state.frontend.chrome.screen(),
        state.frontend.chrome.shell_route(),
        &state.frontend.skirmish_shell_state,
    );
    let modal = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal()
        .context("chooser")?;
    let point = list_row_point(modal.map_geometry(&layout), row, modal.map_top_index);
    super::super::skirmish::click_chooser(state, point);
    ensure!(
        state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .as_ref()
            .is_some_and(|modal| modal.highlighted_filtered_index == Some(row)),
        "chooser row {row} was not selected"
    );
    let button = layout.rect(0x6C5);
    super::super::skirmish::click_chooser(
        state,
        (button.x + button.w / 2, button.y + button.h / 2),
    );
    Ok(())
}

/// The middle of a chooser list's row.
fn list_row_point(
    geometry: vera20k_gui::shell::list::ShellListGeometry,
    row: usize,
    top: usize,
) -> (i32, i32) {
    let row_h = geometry.metrics.row_h;
    (
        geometry.content.x + 4,
        geometry.content.y + (row.saturating_sub(top) as i32) * row_h + row_h / 2,
    )
}

fn session_receipt(screen: &GameScreen, match_state: &MatchState) -> Value {
    json!({"mode":format!("{:?}",match_state.session_mode()),"host":match_state.session.host(),
        "setup":match_state.session.network_setup(),"seed":match_state.session.network_start_seed(),
        "max_ahead_frames":match_state.session.network_max_ahead_frames(),
        "setup_capacity":match_state.session.network_setup_capacity(),"observer_row":match_state.session.network_observer_row(),
        "screen":format!("{:?}",*screen)})
}
fn lobby_settled(frontend: &FrontendState) -> bool {
    MoviesCapture::slide_settled(frontend, ShellSlideKind::LanLobby)
        && frontend.chrome.page_title().is_terminal()
}
/// Shared production input sequence for both native LAN movies and real
/// network runs. The generator and its accepted artifacts remain app-owned.
struct RandomMapInput {
    phase: u8,
    players: Option<usize>,
}
impl RandomMapInput {
    fn new(players: Option<usize>) -> Self {
        Self { phase: 0, players }
    }
    fn after_present(
        &mut self,
        state: &mut AppState,
        frame: u32,
        route: &mut Vec<Value>,
    ) -> Result<bool> {
        match self.phase {
            0 if MoviesCapture::slide_settled(&state.frontend, ShellSlideKind::ChooseMap)
                && state
                    .frontend
                    .skirmish_shell_state
                    .choose_map_modal()
                    .as_ref()
                    .is_some_and(|modal| modal.statics.is_terminal()) =>
            {
                random_map_click(state, super::super::skirmish::CREATE_RANDOM_MAP_POINT, true);
                ensure!(
                    state.frontend.shell_exit.is_some(),
                    "Create Random Map did not close chooser"
                );
                route.push(json!({"frame":frame,"action":"chooser Create Random Map"}));
                self.phase = 1;
            }
            1 | 2
                if state.frontend.chrome.first_paint_slide().is_none()
                    && state.frontend.shell_exit.is_none()
                    && state.frontend.chrome.slide_active_shell()
                        == Some(ShellSlideKind::RandomMap)
                    && state
                        .frontend
                        .skirmish_shell_state
                        .random_map_setup_modal()
                        .as_ref()
                        .is_some_and(|modal| modal.statics.is_terminal()) =>
            {
                if self.phase == 1 {
                    if let Some(players) = self.players {
                        ensure!(
                            (2..=crate::map::rmg::MAX_PLAYERS as usize).contains(&players),
                            "random maps support two to thirty starts"
                        );
                        let layout = crate::app::frontend::shell_layout::random_map_setup_layout(
                            &state.renderer,
                            state.frontend.chrome.screen(),
                            state.frontend.chrome.shell_route(),
                            &state.frontend.skirmish_shell_state,
                        );
                        let slider = layout.control_rects[5];
                        let x = (slider.x..slider.x + slider.w)
                            .find(|&x| {
                                crate::ui::skirmish_shell::PLAYERS_RANGE.value_at_in(
                                    x,
                                    slider,
                                    layout.scale,
                                ) == players as i32
                            })
                            .context("random map player slider position")?;
                        random_map_click(state, (x, slider.y + slider.h / 2), false);
                        ensure!(
                            state
                                .frontend
                                .skirmish_shell_state
                                .random_map_setup_modal()
                                .as_ref()
                                .is_some_and(|modal| modal.options.num_players == players as i32),
                            "Players slider did not select the configured count"
                        );
                    }
                    random_map_click(
                        state,
                        super::super::skirmish::RANDOM_MAP_GENERATE_POINT,
                        false,
                    );
                    route.push(json!({"frame":frame,"action":"0x105 Generate Map"}));
                    self.phase = 2;
                } else if state
                    .frontend
                    .skirmish_shell_state
                    .random_map_setup_modal()
                    .as_ref()
                    .is_some_and(|modal| modal.generated && !modal.generating)
                {
                    random_map_click(
                        state,
                        super::super::skirmish::RANDOM_MAP_USE_MAP_POINT,
                        false,
                    );
                    route.push(json!({"frame":frame,"action":"0x105 Use Map"}));
                    self.phase = 3;
                }
            }
            3 if matches!(
                state.frontend.chrome.slide_active_shell(),
                Some(ShellSlideKind::NetworkSetup(_))
            ) && state
                .frontend
                .skirmish_shell_state
                .random_map_setup_modal()
                .is_none()
                && state.frontend.shell_exit.is_none()
                && state.frontend.chrome.first_paint_slide().is_none()
                && state
                    .frontend
                    .multiplayer_setup
                    .as_ref()
                    .is_some_and(|ui| ui.statics.is_terminal()) =>
            {
                ensure!(
                    state
                        .match_state
                        .session
                        .network_setup()
                        .and_then(|launch| launch.selected_map_file.as_deref())
                        .is_some_and(|file| file
                            .eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)),
                    "Use Map did not select RandMap.Sed"
                );
                self.phase = 4;
            }
            _ => {}
        }
        Ok(self.phase == 4)
    }
}

fn centre(rect: RectPx) -> (i32, i32) {
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

/// A press and release at `point` through the chooser's (or `0x105`'s)
/// production handlers, with the pointer moved there first; each step they
/// return is applied at the call, as the routing applies it.
fn random_map_click(state: &mut AppState, point: (i32, i32), chooser: bool) {
    state.match_state.input.set_cursor_position(point.0 as f32, point.1 as f32);
    App::handle_skirmish_shell_mouse_move(state);
    if chooser {
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            state.frontend.network_setup_protocol.as_ref(),
        );
        let mut sounds = UiSounds::default();
        let (_, leave) = crate::app::shell_skirmish::handle_choose_map_modal_mouse_down(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.shell_art,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.dialogs,
            &mut state.maps,
            &state.match_state.input,
            &state.match_state.session,
            setup_open,
            &state.strings,
            &mut sounds,
        );
        play_ui_sounds(
            active_rules(
                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = leave {
            App::apply_choose_map_leave(state, leave);
        }
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            state.frontend.network_setup_protocol.as_ref(),
        );
        let mut sounds = UiSounds::default();
        let leave = crate::app::shell_skirmish::handle_choose_map_modal_mouse_up(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.dialogs,
            &mut state.maps,
            &state.match_state.input,
            &state.match_state.session,
            setup_open,
            &state.strings,
            &mut sounds,
        );
        play_ui_sounds(
            active_rules(
                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = leave {
            App::apply_choose_map_leave(state, leave);
        }
    } else {
        let mut sounds = UiSounds::default();
        crate::app::shell_random_map::handle_random_map_setup_mouse_down(
            &state.platform.window,
            &state.renderer,
            &state.shell_art,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
        );
        let leave = crate::app::shell_random_map::handle_random_map_setup_mouse_up(
            &mut state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            state.frontend.scores.coop_score_page_mut(),
            &mut state.dialogs,
            &mut state.maps,
            &state.match_state.input,
            &state.match_state.session,
            &mut state.match_state.sim_runtime,
            &mut state.process_assets,
            &state.strings,
            &state.random,
            &mut sounds,
        );
        play_ui_sounds(
            active_rules(
                RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = leave {
            App::apply_random_map_leave(state, leave);
        }
    }
}

fn setup_settled(
    frontend: &FrontendState,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    host: bool,
) -> bool {
    MoviesCapture::slide_settled(
        frontend,
        ShellSlideKind::NetworkSetup(crate::app::shell_network_setup::setup_dialog(
            frontend,
            shell_layout,
            host,
            crate::ui::multiplayer_setup::SetupFlavor::Lan,
        )),
    ) && frontend
        .multiplayer_setup
        .as_ref()
        .is_some_and(|ui| ui.statics.is_terminal())
}
fn lobby_click(state: &mut AppState, rect: RectPx) {
    set_window_pointer_to_rect_center(
        &state.renderer,
        state.frontend.chrome.screen(),
        &mut state.match_state.input,
        rect,
    );
    lobby::cursor_moved(state);
    lobby::mouse(state, MouseButton::Left, true);
    lobby::mouse(state, MouseButton::Left, false);
}
/// New, then OK in VERA's Create Game box, keeping the host's last limits.
fn create_lan_game(state: &mut AppState) -> Result<()> {
    lobby_button(state, crate::ui::lan_shell::CREATE)?;
    if state
        .frontend
        .lan
        .as_ref()
        .is_some_and(|runtime| runtime.creating())
    {
        let ok = lobby::create_box_layout(&state.renderer.gpu).ok;
        lobby_click(state, ok);
    }
    Ok(())
}
fn lobby_button(state: &mut AppState, id: u16) -> Result<()> {
    let rect = lobby::layout(&state.renderer.gpu, state.shell_layout.wide())
        .page
        .buttons
        .into_iter()
        .find(|b| b.id == id)
        .context("BB button")?
        .rect;
    lobby_click(state, rect);
    Ok(())
}
fn setup_button(state: &mut AppState, id: u16) -> Result<()> {
    let rules = active_rules(
        RulesSource::of(state.frontend.chrome.shell_route(), state.frontend.chrome.screen()),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let rect = setup_input::layout(
        &state.renderer,
        &state.frontend,
        &state.dialogs,
        &state.shell_layout,
        &state.maps,
        &state.match_state,
        rules,
        &state.process_assets,
        &state.strings,
    )
    .control_rect(id)
    .context("setup button")?;
    setup_click(state, rect);
    Ok(())
}

fn offline_selection(skirmish_shell_state: &SkirmishShellState) -> (i32, usize) {
    let dialog = skirmish_shell_state;
    (dialog.selected_mode().id, dialog.selected_map_idx())
}

#[cfg(all(test, tests_app))]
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

/// One pressed and released key through the in-game key owner.
fn chat_key(
    state: &mut AppState,
    physical: KeyCode,
    logical: &winit::keyboard::Key,
    text: Option<&str>,
) {
    for edge in [
        winit::event::ElementState::Pressed,
        winit::event::ElementState::Released,
    ] {
        crate::app::input_driver::in_game_key_edge(
            state,
            crate::app::types::InGameKeyEdge {
                physical,
                logical,
                unmodified: logical,
                location: winit::keyboard::KeyLocation::Standard,
                state: edge,
                repeat: false,
                text: text.filter(|_| edge.is_pressed()),
            },
            false,
        );
    }
}

fn diplomacy_view_of(
    frontend: &crate::app::frontend::state::FrontendState,
    maps: &crate::app::maps::Maps,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &crate::app::strings::Strings,
) -> crate::ui::shell::diplomacy::DiplomacyView {
    let rules = active_rules(
        RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen()),
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let mode = match_state.session_mode();
    let taunts_on = frontend.multiplayer_shell_runtime.taunts_on(mode);
    let skirmish_map =
        crate::app::frontend::skirmish_shell_render::skirmish_selected_map_name(
            &frontend.skirmish_shell_state,
            maps,
        );
    crate::app::input::diplomacy::view(
        &match_state.session,
        &match_state.sim_runtime,
        &match_state.messages,
        &match_state.match_presentation,
        &match_state.menus,
        maps,
        rules,
        strings,
        taunts_on,
        skirmish_map,
    )
}

fn sim_tick(sim_runtime: &SimHost) -> Result<u64> {
    Ok(sim_runtime
        .runtime()
        .context("installed LAN runtime")?
        .simulation
        .session()
        .tick())
}
